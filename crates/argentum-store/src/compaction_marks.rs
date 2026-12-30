// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the older messages of a session were summed up, and with which words.
//! A checkpoint holds only the newest summary. These records keep every place,
//! so the chat can show them for as long as the session is there.

use argentum_domain::{session_work::CompactionMark, ProjectId, RunId, SessionId};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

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

impl super::Store {
    /// The summaries of a session, oldest first.
    pub fn summaries(
        &self,
        project: ProjectId,
        session: SessionId,
    ) -> Result<Vec<CompactionMark>, StoreError> {
        between_on(&*self.reader()?, project, session, i64::MIN, i64::MAX)
    }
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
    if marks.is_empty() {
        return Ok(marks);
    }
    let parts = super::summarized_parts::shown_on(connection, session)?;
    // The messages of a part that is not read are in the chat as before, so a line that
    // says something else about them would be wrong.
    marks.retain(|mark| mark.part.is_none() || parts.contains(&mark.id));
    let start = start_summary_on(connection, session)?;
    for mark in &mut marks {
        mark.in_use = is_read_on(connection, session, mark.id)?;
        mark.until = match (&mark.part, &start) {
            _ if !mark.in_use => None,
            (Some(part), _) => Some(part.last),
            (None, Some(start)) => run_at_on(connection, start.through)?,
            (None, None) => None,
        };
    }
    Ok(marks)
}

fn run_at_on(connection: &Connection, place: Option<i64>) -> Result<Option<RunId>, StoreError> {
    let Some(place) = place else {
        return Ok(None);
    };
    let run = connection
        .query_row(
            "SELECT run_id FROM conversation_messages WHERE rowid = ?1",
            [place],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    Ok(run.and_then(|run| run.parse().ok()))
}

/// Whether the model reads this summary itself, and not another one that took it in.
pub(crate) fn is_read_on(
    connection: &Connection,
    session: SessionId,
    id: Uuid,
) -> Result<bool, StoreError> {
    let start = start_summary_on(connection, session)?;
    if start.as_ref().is_some_and(|start| start.id == id) {
        return Ok(true);
    }
    Ok(
        super::summarized_parts::shown_on(connection, session)?.contains(&id)
            && place_on(connection, &id.to_string())? > start.and_then(|start| start.through),
    )
}

/// Whether the model reads this run through a summary.
pub(crate) fn is_summarized_on(
    connection: &Connection,
    session: SessionId,
    run: RunId,
) -> Result<bool, StoreError> {
    let in_part: bool = connection.query_row(
        concat!("SELECT NOT", super::summarized_parts::not_in_part!("?1")),
        [run.to_string()],
        |row| row.get(0),
    )?;
    let start = start_summary_on(connection, session)?;
    Ok(in_part || place_on(connection, &run.to_string())? <= start.and_then(|start| start.through))
}

/// The summary of the start of a session that the model reads.
struct Start {
    id: Uuid,
    /// The place of the last message it stands for, if that is one of this session.
    through: Option<i64>,
}

fn start_summary_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Option<Start>, StoreError> {
    let found = connection
        .query_row(
            "SELECT payload FROM context_checkpoints WHERE session_id = ?1",
            [session.to_string()],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    let Some(checkpoint) = found.and_then(|text| {
        serde_json::from_str::<argentum_domain::context_summary::SummaryCheckpoint>(&text).ok()
    }) else {
        return Ok(None);
    };
    // The name of a source begins with its run, its message or its part. One that a new
    // session took over names the old session first, and has no place in this one.
    let last = checkpoint.sources.last();
    let named = last.and_then(|source| source.identity.split(':').next());
    Ok(Some(Start {
        id: checkpoint.id,
        through: match named {
            Some(name) => place_on(connection, name)?,
            None => None,
        },
    }))
}

/// The row of the first message of a run, or of a message, or of the last message of a part.
fn place_on(connection: &Connection, name: &str) -> Result<Option<i64>, StoreError> {
    Ok(connection.query_row(
        "SELECT MIN(rowid) FROM conversation_messages
         WHERE id = ?1 OR run_id = ?1
            OR run_id = (SELECT last_run FROM summarized_parts WHERE id = ?1)",
        [name],
        |row| row.get(0),
    )?)
}

/// Removes the line of a summary that was taken back.
pub(crate) fn forget_on(connection: &Connection, id: Uuid) -> Result<(), StoreError> {
    connection.execute(
        "DELETE FROM session_compactions WHERE id = ?1",
        [id.to_string()],
    )?;
    Ok(())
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
            before: None,
            created_at: OffsetDateTime::from_unix_timestamp(second).unwrap(),
            before_tokens: Some(148_000),
            after_tokens: Some(31_000),
            summary: SummaryText {
                objective: "Make the import fast".into(),
                ..SummaryText::default()
            },
            part: None,
            in_use: false,
            until: None,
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
