// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the older messages of a session were summed up, and with which words.
//! A checkpoint holds only the newest summary. These records keep every place,
//! so the chat can show them for as long as the session is there.

use argentum_domain::{session_work::CompactionMark, ProjectId, SessionId};
use rusqlite::{params, Connection};

use super::{Store, StoreError};

const MAX_PAYLOAD_BYTES: usize = 32 * 1024;

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_compactions (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            created_at INTEGER NOT NULL,
            payload TEXT NOT NULL CHECK(length(CAST(payload AS BLOB)) <= 32768)
        );
        CREATE INDEX IF NOT EXISTS idx_session_compactions
            ON session_compactions(session_id, created_at);",
    )?;
    Ok(())
}

/// The marks made from `from` on and before `until`, in seconds since 1970.
pub(crate) fn between_on(
    connection: &Connection,
    project: ProjectId,
    session: SessionId,
    from: i64,
    until: i64,
) -> Result<Vec<CompactionMark>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT payload FROM session_compactions
         WHERE session_id = ?1 AND project_id = ?2
           AND created_at >= ?3 AND created_at < ?4
         ORDER BY created_at, rowid",
    )?;
    let rows = statement.query_map(
        params![session.to_string(), project.to_string(), from, until],
        |row| row.get::<_, String>(0),
    )?;
    let mut marks = Vec::new();
    for row in rows {
        // A mark this version cannot read only loses its line in the chat.
        if let Ok(mark) = serde_json::from_str::<CompactionMark>(&row?) {
            marks.push(mark);
        }
    }
    Ok(marks)
}

impl Store {
    pub fn record_compaction(
        &self,
        project: ProjectId,
        mark: &CompactionMark,
    ) -> Result<(), StoreError> {
        let payload = serde_json::to_string(mark)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "compaction record exceeds its size limit".into(),
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let stored = connection.execute(
            "INSERT OR REPLACE INTO session_compactions
                 (id, session_id, project_id, created_at, payload)
             SELECT ?1, id, project_id, ?4, ?5 FROM sessions
             WHERE id = ?2 AND project_id = ?3",
            params![
                mark.id.to_string(),
                mark.session_id.to_string(),
                project.to_string(),
                mark.created_at.unix_timestamp(),
                payload
            ],
        )?;
        if stored != 1 {
            return Err(StoreError::InvalidRecord(
                "session does not belong to the current project".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::session_work::SummaryText;
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::*;

    #[test]
    fn marks_stay_with_their_session_and_come_in_order() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let project = store
            .resolve_workspace(folder.path())
            .unwrap()
            .snapshot
            .project;
        let session = store
            .workspace_snapshot(project.id)
            .unwrap()
            .active_session_id
            .unwrap();
        let mark = |second| CompactionMark {
            id: Uuid::new_v4(),
            session_id: session,
            run_id: None,
            created_at: OffsetDateTime::from_unix_timestamp(second).unwrap(),
            before_tokens: Some(148_000),
            after_tokens: Some(31_000),
            summary: SummaryText {
                objective: "Make the import fast".into(),
                ..SummaryText::default()
            },
        };
        let marks = [mark(10), mark(20), mark(30)];
        for mark in marks.iter().rev() {
            store.record_compaction(project.id, mark).unwrap();
        }
        let read = |from, until| {
            let connection = store.reader().unwrap();
            between_on(&connection, project.id, session, from, until).unwrap()
        };
        assert_eq!(read(0, i64::MAX), marks);
        // Two pages next to each other never show the same mark.
        assert_eq!(read(20, i64::MAX), marks[1..]);
        assert_eq!(read(0, 20), marks[..1]);
        let mut foreign = mark(40);
        foreign.session_id = SessionId::new_v4();
        assert!(store.record_compaction(project.id, &foreign).is_err());
    }
}
