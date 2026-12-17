// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Files attached to a message. They are read once when the owner attaches
//! them and kept with the session, so the chat shows the same chips after a
//! restart and a larger preview can be opened. They go when the message does.

use argentum_domain::attachments::{
    AttachmentContent, AttachmentKind, AttachmentMeta, MessageAttachment, MAX_ATTACHMENTS,
    MAX_ATTACHMENT_BYTES, MAX_MESSAGE_ATTACHMENT_BYTES,
};
use argentum_domain::{MessageId, ProjectId, SessionId};
use rusqlite::{params, Connection};

use super::{Store, StoreError};

/// A file with the bytes to keep. `text` is a PDF's extracted text.
#[derive(Debug, Clone)]
pub struct StoredAttachment {
    pub meta: AttachmentMeta,
    pub bytes: Vec<u8>,
    pub text: Option<String>,
}

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS message_attachments (
             message_id TEXT NOT NULL REFERENCES conversation_messages(id) ON DELETE CASCADE,
             ordinal INTEGER NOT NULL CHECK(ordinal >= 0),
             name TEXT NOT NULL,
             kind TEXT NOT NULL CHECK(kind IN ('image', 'text', 'pdf', 'other')),
             size INTEGER NOT NULL,
             language TEXT NOT NULL DEFAULT '',
             pages INTEGER NOT NULL DEFAULT 0,
             preview TEXT NOT NULL DEFAULT '',
             readable INTEGER NOT NULL DEFAULT 0,
             data BLOB NOT NULL,
             extracted_text TEXT,
             PRIMARY KEY(message_id, ordinal)
         );",
    )?;
    Ok(())
}

fn kind_from_row(id: &str) -> Result<AttachmentKind, StoreError> {
    AttachmentKind::from_id(id)
        .ok_or_else(|| StoreError::InvalidRecord("attachment kind is invalid".into()))
}

impl Store {
    /// Keeps the files of a message already saved. The files must be within
    /// the same limits the runtime checks.
    pub fn save_message_attachments(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        message_id: MessageId,
        files: &[StoredAttachment],
    ) -> Result<(), StoreError> {
        if files.len() > MAX_ATTACHMENTS
            || files
                .iter()
                .any(|file| file.bytes.len() > MAX_ATTACHMENT_BYTES)
            || files.iter().map(|file| file.bytes.len()).sum::<usize>()
                > MAX_MESSAGE_ATTACHMENT_BYTES
        {
            return Err(StoreError::InvalidRecord(
                "attachments exceed the size limits".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction()?;
        let owned: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_messages
                 WHERE id = ?1 AND project_id = ?2 AND session_id = ?3)",
            params![
                message_id.to_string(),
                project_id.to_string(),
                session_id.to_string()
            ],
            |row| row.get(0),
        )?;
        if !owned {
            return Err(StoreError::InvalidRecord(
                "attachment message is outside this session".into(),
            ));
        }
        for (ordinal, file) in files.iter().enumerate() {
            transaction.execute(
                "INSERT INTO message_attachments (
                     message_id, ordinal, name, kind, size, language, pages, preview,
                     readable, data, extracted_text
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    message_id.to_string(),
                    ordinal as i64,
                    file.meta.name,
                    file.meta.kind.id(),
                    file.bytes.len() as i64,
                    file.meta.language,
                    i64::from(file.meta.pages),
                    file.meta.preview,
                    file.meta.readable,
                    file.bytes,
                    file.text,
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// What the chat shows of the files of these messages, without their bytes.
    pub fn message_attachment_metas(
        &self,
        messages: &[MessageId],
    ) -> Result<Vec<MessageAttachment>, StoreError> {
        let connection = self.reader()?;
        attachment_metas_on(&connection, messages)
    }

    /// One file of a message, as stored, for a larger preview. The message
    /// must belong to the project and session.
    pub fn message_attachment_content(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        message_id: MessageId,
        ordinal: u32,
    ) -> Result<Option<AttachmentContent>, StoreError> {
        let connection = self.reader()?;
        let mut statement = connection.prepare(
            "SELECT a.name, a.kind, a.size, a.language, a.pages, a.preview, a.readable,
                    a.data, a.extracted_text
             FROM message_attachments a
             JOIN conversation_messages m ON m.id = a.message_id
             WHERE a.message_id = ?1 AND a.ordinal = ?2
               AND m.project_id = ?3 AND m.session_id = ?4",
        )?;
        let mut rows = statement.query(params![
            message_id.to_string(),
            i64::from(ordinal),
            project_id.to_string(),
            session_id.to_string()
        ])?;
        let Some(row) = rows.next()? else {
            return Ok(None);
        };
        Ok(Some(AttachmentContent {
            meta: AttachmentMeta {
                name: row.get(0)?,
                kind: kind_from_row(&row.get::<_, String>(1)?)?,
                size: row.get::<_, i64>(2)?.max(0) as u64,
                language: row.get(3)?,
                pages: row.get::<_, i64>(4)?.max(0) as u32,
                preview: row.get(5)?,
                readable: row.get(6)?,
            },
            bytes: row.get(7)?,
            text: row.get(8)?,
        }))
    }
}

pub(super) fn attachment_metas_on(
    connection: &Connection,
    messages: &[MessageId],
) -> Result<Vec<MessageAttachment>, StoreError> {
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let ids = serde_json::to_string(&messages.iter().map(ToString::to_string).collect::<Vec<_>>())?;
    let mut statement = connection.prepare(
        "SELECT message_id, ordinal, name, kind, size, language, pages, preview, readable
         FROM message_attachments
         WHERE message_id IN (SELECT value FROM json_each(?1))
         ORDER BY message_id, ordinal",
    )?;
    let mut rows = statement.query(params![ids])?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(MessageAttachment {
            message_id: row.get::<_, String>(0)?.parse().map_err(|_| {
                StoreError::InvalidRecord("attachment message ID is invalid".into())
            })?,
            ordinal: row.get::<_, i64>(1)?.max(0) as u32,
            meta: AttachmentMeta {
                name: row.get(2)?,
                kind: kind_from_row(&row.get::<_, String>(3)?)?,
                size: row.get::<_, i64>(4)?.max(0) as u64,
                language: row.get(5)?,
                pages: row.get::<_, i64>(6)?.max(0) as u32,
                preview: row.get(7)?,
                readable: row.get(8)?,
            },
        });
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::attachments::describe;
    use argentum_domain::{ConversationMessage, ConversationMessageStatus, ConversationRole};
    use time::OffsetDateTime;
    use uuid::Uuid;

    fn stored(name: &str, bytes: &[u8]) -> StoredAttachment {
        StoredAttachment {
            meta: describe(name, bytes, None, None),
            bytes: bytes.to_vec(),
            text: None,
        }
    }

    fn user_message(project: ProjectId, session: SessionId) -> ConversationMessage {
        ConversationMessage {
            id: Uuid::new_v4(),
            project_id: project,
            session_id: session,
            run_id: Uuid::new_v4(),
            role: ConversationRole::User,
            text: "look".into(),
            reasoning: String::new(),
            usage: None,
            profile_id: String::new(),
            model: String::new(),
            status: ConversationMessageStatus::Complete,
            created_at: OffsetDateTime::now_utc(),
        }
    }

    fn open_with_session(
        store: Store,
        workspace: &std::path::Path,
    ) -> (Store, ProjectId, SessionId) {
        let resolution = store.resolve_workspace(workspace).expect("resolution");
        let project = resolution.snapshot.project.id;
        let session = resolution.snapshot.active_session_id.expect("session");
        (store, project, session)
    }

    /// A store with one session and one user message.
    fn fixture() -> (Store, tempfile::TempDir, ProjectId, SessionId, MessageId) {
        let directory = tempfile::tempdir().expect("dir");
        let workspace = directory.path().join("workspace");
        std::fs::create_dir(&workspace).expect("workspace");
        let (store, project, session) =
            open_with_session(Store::open_in_memory().expect("store"), &workspace);
        let message = user_message(project, session);
        store
            .append_conversation_message(&message)
            .expect("message");
        (store, directory, project, session, message.id)
    }

    #[test]
    fn files_are_kept_in_order_and_read_back() {
        let (store, _directory, project, session, message) = fixture();
        let files = vec![
            stored("a.rs", b"fn main() {}\n"),
            stored("b.zip", &[0x50, 0x4B, 3, 4, 0]),
        ];
        store
            .save_message_attachments(project, session, message, &files)
            .expect("save");
        let metas = store.message_attachment_metas(&[message]).expect("metas");
        assert_eq!(metas.len(), 2);
        assert_eq!(metas[0].ordinal, 0);
        assert_eq!(metas[0].meta.name, "a.rs");
        assert_eq!(metas[0].meta.language, "Rust");
        assert_eq!(metas[1].meta.kind, AttachmentKind::Other);
        let content = store
            .message_attachment_content(project, session, message, 0)
            .expect("content")
            .expect("present");
        assert_eq!(content.bytes, b"fn main() {}\n");
        assert!(store
            .message_attachment_content(project, session, message, 5)
            .expect("content")
            .is_none());
    }

    #[test]
    fn another_session_cannot_read_or_attach() {
        let (store, _directory, project, session, message) = fixture();
        let other = SessionId::new_v4();
        assert!(store
            .save_message_attachments(project, other, message, &[stored("a.txt", b"x")])
            .is_err());
        store
            .save_message_attachments(project, session, message, &[stored("a.txt", b"x")])
            .expect("save");
        assert!(store
            .message_attachment_content(project, other, message, 0)
            .expect("content")
            .is_none());
    }

    #[test]
    fn too_many_or_too_large_files_are_refused() {
        let (store, _directory, project, session, message) = fixture();
        let many = vec![stored("a.txt", b"x"); MAX_ATTACHMENTS + 1];
        assert!(store
            .save_message_attachments(project, session, message, &many)
            .is_err());
        let mut large = stored("a.txt", b"x");
        large.bytes = vec![b'x'; MAX_ATTACHMENT_BYTES + 1];
        assert!(store
            .save_message_attachments(project, session, message, &[large])
            .is_err());
    }

    #[test]
    fn files_survive_reopening_and_go_with_their_message() {
        let directory = tempfile::tempdir().expect("dir");
        let workspace = directory.path().join("workspace");
        std::fs::create_dir(&workspace).expect("workspace");
        let path = directory.path().join("store.db");
        let (project, session, message);
        {
            let (store, p, s) = open_with_session(Store::open(&path).expect("store"), &workspace);
            (project, session) = (p, s);
            let saved = user_message(project, session);
            message = saved.id;
            store.append_conversation_message(&saved).expect("message");
            let mut pdf = stored("r.pdf", b"%PDF-1.4");
            pdf.text = Some("Hello".into());
            store
                .save_message_attachments(project, session, message, &[pdf])
                .expect("save");
        }
        let store = Store::open(&path).expect("reopen");
        let content = store
            .message_attachment_content(project, session, message, 0)
            .expect("content")
            .expect("present");
        assert_eq!(content.text.as_deref(), Some("Hello"));
        assert_eq!(content.meta.kind, AttachmentKind::Pdf);
        assert_eq!(
            store
                .message_attachment_metas(&[message])
                .expect("metas")
                .len(),
            1
        );
    }
}
