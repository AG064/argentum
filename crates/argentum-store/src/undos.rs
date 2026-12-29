// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What takes an action of the agent back. The runtime writes it from what it saw before
//! and after the action, and it stays when it was used, so the chat can say so.

use argentum_domain::{
    now,
    undo::{ActionKind, ActionUndo},
    ProjectId, SessionId, ToolCallId,
};
use rusqlite::{params, Connection, OptionalExtension, Row};

use super::{run_places::in_chat, Store, StoreError};

/// The most that is kept about one action.
const MAX_STEPS_BYTES: usize = 64 * 1024;

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS action_undos (
            number INTEGER PRIMARY KEY,
            call_id TEXT NOT NULL UNIQUE,
            run_id TEXT NOT NULL,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            what TEXT NOT NULL,
            steps_json TEXT NOT NULL,
            made_at INTEGER NOT NULL,
            undone_at INTEGER
        );
        CREATE INDEX IF NOT EXISTS idx_action_undos_session
            ON action_undos(session_id, number);",
    )?;
    Ok(())
}

type Stored = (String, String, String, String, bool);

fn read(row: &Row<'_>) -> rusqlite::Result<Stored> {
    let undone = row.get(4)?;
    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, undone))
}

fn invalid() -> StoreError {
    StoreError::InvalidRecord("the action to take back is invalid".into())
}

fn undo((call, run, kind, what, undone): Stored) -> Result<ActionUndo, StoreError> {
    Ok(ActionUndo {
        call_id: call.parse().map_err(|_| invalid())?,
        run_id: run.parse().map_err(|_| invalid())?,
        kind: ActionKind::from_id(&kind).ok_or_else(invalid)?,
        what,
        undone,
    })
}

/// What can be taken back in a chat, oldest first. A message that was taken back takes
/// its actions out of the list.
pub(crate) fn undos_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Vec<ActionUndo>, StoreError> {
    let mut statement = connection.prepare(concat!(
        "SELECT u.call_id, u.run_id, u.kind, u.what, u.undone_at IS NOT NULL
         FROM action_undos u
         WHERE u.session_id = ?1 AND",
        in_chat!("u.run_id"),
        "ORDER BY u.number"
    ))?;
    let rows = statement.query_map([session.to_string()], read)?;
    rows.map(|row| undo(row?)).collect()
}

impl Store {
    pub fn action_undos(&self, session: SessionId) -> Result<Vec<ActionUndo>, StoreError> {
        undos_on(&*self.reader()?, session)
    }

    /// Keeps how an action is taken back. `steps` is for the runtime alone.
    pub fn save_action_undo(
        &self,
        project: ProjectId,
        session: SessionId,
        undo: &ActionUndo,
        steps: &str,
    ) -> Result<(), StoreError> {
        if steps.len() > MAX_STEPS_BYTES || undo.what.is_empty() {
            return Err(invalid());
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO action_undos
                 (call_id, run_id, session_id, project_id, kind, what, steps_json, made_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(call_id) DO NOTHING",
            params![
                undo.call_id.to_string(),
                undo.run_id.to_string(),
                session.to_string(),
                project.to_string(),
                undo.kind.id(),
                undo.what,
                steps,
                milliseconds(),
            ],
        )?;
        Ok(())
    }

    /// The action and how it is taken back.
    pub fn action_undo(
        &self,
        project: ProjectId,
        session: SessionId,
        call: ToolCallId,
    ) -> Result<Option<(ActionUndo, String)>, StoreError> {
        let stored = self
            .reader()?
            .query_row(
                "SELECT call_id, run_id, kind, what, undone_at IS NOT NULL, steps_json
                 FROM action_undos
                 WHERE call_id = ?1 AND session_id = ?2 AND project_id = ?3",
                params![call.to_string(), session.to_string(), project.to_string()],
                |row| Ok((read(row)?, row.get::<_, String>(5)?)),
            )
            .optional()?;
        stored
            .map(|(row, steps)| Ok((undo(row)?, steps)))
            .transpose()
    }

    /// Says whether it was not taken back before.
    pub fn mark_action_undone(
        &self,
        project: ProjectId,
        call: ToolCallId,
    ) -> Result<bool, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let changed = connection.execute(
            "UPDATE action_undos SET undone_at = ?3
             WHERE call_id = ?1 AND project_id = ?2 AND undone_at IS NULL",
            params![call.to_string(), project.to_string(), milliseconds()],
        )?;
        Ok(changed == 1)
    }
}

fn milliseconds() -> i64 {
    i64::try_from(now().unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use argentum_domain::RunId;

    use super::*;

    #[test]
    fn an_action_is_kept_with_its_chat_and_taken_back_once() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap();
        let project = opened.snapshot.project.id;
        let session = opened.snapshot.active_session_id.unwrap();
        let other = SessionId::new_v4();
        let make = |kind, what: &str| ActionUndo {
            call_id: ToolCallId::new_v4(),
            run_id: RunId::new_v4(),
            kind,
            what: what.into(),
            undone: false,
        };
        let first = make(ActionKind::Staging, "Staged a.txt");
        let second = make(ActionKind::Commit, "Committed \"One\"");
        for undo in [&first, &second, &first] {
            store
                .save_action_undo(project, session, undo, "{}")
                .unwrap();
        }
        assert_eq!(
            store.action_undos(session).unwrap(),
            [first.clone(), second.clone()]
        );
        assert!(store.action_undos(other).unwrap().is_empty());
        let kept = store.action_undo(project, session, second.call_id).unwrap();
        assert_eq!(kept, Some((second.clone(), "{}".into())));
        // Another chat cannot reach it.
        let away = store.action_undo(project, other, second.call_id).unwrap();
        assert_eq!(away, None);
        assert!(store.mark_action_undone(project, second.call_id).unwrap());
        assert!(!store.mark_action_undone(project, second.call_id).unwrap());
        assert!(store.action_undos(session).unwrap()[1].undone);
        let long = "x".repeat(MAX_STEPS_BYTES + 1);
        assert!(store
            .save_action_undo(project, session, &make(ActionKind::Commit, "C"), &long)
            .is_err());
    }
}
