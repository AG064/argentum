// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Recaps of sessions, and after how long one is made by itself.
//!
//! A recap says where a session stood after one run. It is shown while that run is the
//! last one, and the model never reads it.

use argentum_domain::{
    recap::{Recap, RecapAfter},
    ProjectId, RunId, SessionId,
};
use rusqlite::{params, Connection, OptionalExtension};
use time::OffsetDateTime;

use super::{Store, StoreError};

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_recaps (
            session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            after_run TEXT NOT NULL,
            text TEXT NOT NULL,
            model TEXT NOT NULL,
            made_at INTEGER NOT NULL,
            closed INTEGER NOT NULL DEFAULT 0 CHECK(closed IN (0, 1))
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS recap_settings (
            id INTEGER PRIMARY KEY CHECK(id = 1),
            after_hours INTEGER NOT NULL
        );",
    )?;
    Ok(())
}

/// The recap that was made after this run, and whether the owner closed it.
fn made_after(
    connection: &Connection,
    session: SessionId,
    run: RunId,
) -> Result<Option<(Recap, bool)>, StoreError> {
    let stored = connection
        .query_row(
            "SELECT text, model, made_at, closed FROM session_recaps
             WHERE session_id = ?1 AND after_run = ?2",
            params![session.to_string(), run.to_string()],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, bool>(3)?,
                ))
            },
        )
        .optional()?;
    stored
        .map(|(text, model, made_at, closed)| {
            let made_at = OffsetDateTime::from_unix_timestamp(made_at)
                .map_err(|_| StoreError::InvalidRecord("the time of a recap is invalid".into()))?;
            let recap = Recap {
                after: run,
                text,
                model,
                made_at,
            };
            Ok((recap, closed))
        })
        .transpose()
}

/// The recap to show after this run. One that cannot be shown safely is left out.
pub(crate) fn recap_on(
    connection: &Connection,
    session: SessionId,
    last: Option<RunId>,
) -> Result<Option<Recap>, StoreError> {
    let Some(last) = last else { return Ok(None) };
    Ok(made_after(connection, session, last)?
        .filter(|(recap, closed)| !closed && recap.validate().is_ok())
        .map(|(recap, _)| recap))
}

impl Store {
    /// Whether a recap was already made after this run, also when it was closed since.
    pub fn has_recap(&self, session: SessionId, after: RunId) -> Result<bool, StoreError> {
        Ok(made_after(&*self.reader()?, session, after)?.is_some())
    }

    /// Keeps it in place of the one before.
    pub fn save_recap(
        &self,
        project: ProjectId,
        session: SessionId,
        recap: &Recap,
    ) -> Result<(), StoreError> {
        recap
            .validate()
            .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let kept = connection.execute(
            "INSERT INTO session_recaps
                 (session_id, project_id, after_run, text, model, made_at, closed)
             SELECT id, project_id, ?3, ?4, ?5, ?6, 0 FROM sessions
             WHERE id = ?1 AND project_id = ?2
             ON CONFLICT(session_id) DO UPDATE SET
                 after_run = ?3, text = ?4, model = ?5, made_at = ?6, closed = 0",
            params![
                session.to_string(),
                project.to_string(),
                recap.after.to_string(),
                recap.text,
                recap.model,
                recap.made_at.unix_timestamp(),
            ],
        )?;
        if kept == 0 {
            return Err(StoreError::InvalidRecord(
                "this session is not in the open project".into(),
            ));
        }
        Ok(())
    }

    /// The owner has read it. It does not come back by itself.
    pub fn close_recap(&self, project: ProjectId, session: SessionId) -> Result<(), StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "UPDATE session_recaps SET closed = 1 WHERE session_id = ?1 AND project_id = ?2",
            params![session.to_string(), project.to_string()],
        )?;
        Ok(())
    }

    /// After how long a recap is made. A value that cannot be read counts as not set.
    pub fn recap_after(&self) -> Result<RecapAfter, StoreError> {
        let hours: Option<i64> = self
            .reader()?
            .query_row(
                "SELECT after_hours FROM recap_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(hours
            .and_then(|hours| u16::try_from(hours).ok())
            .and_then(RecapAfter::hours)
            .unwrap_or_default())
    }

    pub fn save_recap_after(&self, after: RecapAfter) -> Result<(), StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO recap_settings (id, after_hours) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET after_hours = ?1",
            [after.get()],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        now, ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId,
    };

    use super::*;

    #[test]
    fn a_recap_is_shown_until_something_new_is_said_or_it_is_closed() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap();
        let project = opened.snapshot.project.id;
        let session = opened.snapshot.active_session_id.unwrap();
        let shown = || store.conversation_snapshot(project, session).unwrap().recap;
        let say = |run: RunId| {
            for role in [ConversationRole::User, ConversationRole::Assistant] {
                store
                    .append_conversation_message(&ConversationMessage {
                        id: MessageId::new_v4(),
                        project_id: project,
                        session_id: session,
                        run_id: run,
                        role,
                        text: "words".into(),
                        reasoning: String::new(),
                        usage: None,
                        profile_id: String::new(),
                        model: String::new(),
                        status: ConversationMessageStatus::Complete,
                        created_at: now(),
                    })
                    .unwrap();
            }
        };
        let recap = |after: RunId, text: &str| Recap {
            after,
            text: text.into(),
            model: "small".into(),
            made_at: OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap(),
        };
        let (one, two) = (RunId::new_v4(), RunId::new_v4());
        assert_eq!(shown(), None);
        say(one);
        let first = recap(one, "It works now.");
        store.save_recap(project, session, &first).unwrap();
        assert_eq!(shown(), Some(first.clone()));

        // It says where the chat stood before the next message.
        say(two);
        assert_eq!(shown(), None);
        assert!(!store.has_recap(session, two).unwrap());
        store.go_back(project, session, two).unwrap();
        assert_eq!(shown(), Some(first));
        store.bring_back(project, session).unwrap();

        let second = recap(two, "Both are done.");
        store.save_recap(project, session, &second).unwrap();
        assert_eq!(shown(), Some(second.clone()));
        store.close_recap(project, session).unwrap();
        assert_eq!(shown(), None);
        assert!(store.has_recap(session, two).unwrap(), "it was made");
        // Asked for again, it is back.
        store.save_recap(project, session, &second).unwrap();
        assert_eq!(shown(), Some(second));

        for wrong in [recap(two, ""), recap(two, &"a".repeat(5000))] {
            assert!(store.save_recap(project, session, &wrong).is_err());
        }
        let elsewhere = SessionId::new_v4();
        assert!(store
            .save_recap(project, elsewhere, &recap(two, "x"))
            .is_err());
    }

    #[test]
    fn the_time_for_recaps_is_kept() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.recap_after().unwrap(), RecapAfter::default());
        for hours in [0, 1, 24] {
            let after = RecapAfter::hours(hours).unwrap();
            store.save_recap_after(after).unwrap();
            assert_eq!(store.recap_after().unwrap(), after);
        }
        store
            .connection
            .lock()
            .unwrap()
            .execute("UPDATE recap_settings SET after_hours = -5", [])
            .unwrap();
        assert_eq!(store.recap_after().unwrap(), RecapAfter::default());
    }
}
