// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Messages the owner took back, or keeps from the model. Nothing is deleted: a record
//! names the run, and reading a chat leaves it out. So all of it can be undone.

use argentum_domain::{now, session_work::TakenBack, ProjectId, RunId, SessionId};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{Store, StoreError};

/// A condition for the runs that are still in the chat.
macro_rules! in_chat {
    ($run:literal) => {
        concat!(
            " NOT EXISTS(SELECT 1 FROM run_places p WHERE p.run_id = ",
            $run,
            " AND p.step IS NOT NULL) "
        )
    };
}

/// A condition for the runs that the model reads.
macro_rules! for_model {
    ($run:literal) => {
        concat!(
            " NOT EXISTS(SELECT 1 FROM run_places p WHERE p.run_id = ",
            $run,
            ") "
        )
    };
}

pub(crate) use {for_model, in_chat};

/// A place between two messages: the time and the row of the one before it.
type Cut = (i64, i64);

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    // A record without a step is in the chat. Records are there only as long as they
    // say something.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_places (
            run_id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            left_out INTEGER NOT NULL DEFAULT 0 CHECK(left_out IN (0, 1)),
            step INTEGER,
            cut_time INTEGER,
            cut_row INTEGER,
            changed_at INTEGER NOT NULL,
            CHECK(left_out = 1 OR step IS NOT NULL),
            CHECK((step IS NULL) = (cut_time IS NULL) AND (step IS NULL) = (cut_row IS NULL))
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS idx_run_places_session ON run_places(session_id, step);",
    )?;
    Ok(())
}

/// The runs of a chat that the model does not read.
pub(crate) fn left_out_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Vec<RunId>, StoreError> {
    let mut statement = connection.prepare(
        "SELECT run_id FROM run_places
         WHERE session_id = ?1 AND left_out = 1 AND step IS NULL ORDER BY run_id",
    )?;
    let rows = statement.query_map([session.to_string()], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        row?.parse()
            .map_err(|_| StoreError::InvalidRecord("a run that is left out is invalid".into()))
    })
    .collect()
}

/// What the last step back took, and what stands there now.
pub(crate) fn taken_back_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Option<TakenBack>, StoreError> {
    let Some((_, cut, messages)) = last_step_on(connection, session)? else {
        return Ok(None);
    };
    let at = first_after_on(connection, session, cut)?
        .map(|run| {
            run.parse()
                .map_err(|_| StoreError::InvalidRecord("a run identity is invalid".into()))
        })
        .transpose()?;
    Ok(Some(TakenBack { messages, at }))
}

fn last_step_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Option<(i64, Cut, u32)>, StoreError> {
    Ok(connection
        .query_row(
            "SELECT step, cut_time, cut_row, COUNT(*) FROM run_places
             WHERE session_id = ?1 AND step =
                 (SELECT MAX(step) FROM run_places WHERE session_id = ?1)
             GROUP BY step, cut_time, cut_row",
            [session.to_string()],
            |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?), row.get(3)?)),
        )
        .optional()?)
}

/// The run that comes first after a place in the chat.
fn first_after_on(
    connection: &Connection,
    session: SessionId,
    cut: Cut,
) -> Result<Option<String>, StoreError> {
    Ok(connection
        .query_row(
            concat!(
                "SELECT m.run_id FROM conversation_messages m
                 WHERE m.session_id = ?1 AND (m.created_at, m.rowid) > (?2, ?3) AND",
                in_chat!("m.run_id"),
                "ORDER BY m.created_at, m.rowid LIMIT 1"
            ),
            params![session.to_string(), cut.0, cut.1],
            |row| row.get(0),
        )
        .optional()?)
}

/// Takes everything after a place out of the chat. Returns how many messages that were.
fn take_after(
    connection: &Connection,
    project: ProjectId,
    session: SessionId,
    cut: Cut,
) -> Result<u32, StoreError> {
    let taken = connection.execute(
        concat!(
            "INSERT INTO run_places
                 (run_id, session_id, project_id, step, cut_time, cut_row, changed_at)
             SELECT DISTINCT m.run_id, ?1, ?2,
                 (SELECT COALESCE(MAX(step), 0) + 1 FROM run_places WHERE session_id = ?1),
                 ?3, ?4, ?5
             FROM conversation_messages m
             WHERE m.session_id = ?1 AND m.project_id = ?2
               AND (m.created_at, m.rowid) > (?3, ?4) AND",
            in_chat!("m.run_id"),
            "ON CONFLICT(run_id) DO UPDATE SET step = excluded.step,
                 cut_time = excluded.cut_time, cut_row = excluded.cut_row,
                 changed_at = excluded.changed_at"
        ),
        params![
            session.to_string(),
            project.to_string(),
            cut.0,
            cut.1,
            now().unix_timestamp()
        ],
    )?;
    Ok(u32::try_from(taken).unwrap_or(u32::MAX))
}

/// Refuses while something in the session still works or waits.
pub(crate) fn settled_on(
    connection: &Connection,
    project: ProjectId,
    session: SessionId,
) -> Result<(), StoreError> {
    let known: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1 AND project_id = ?2)",
        params![session.to_string(), project.to_string()],
        |row| row.get(0),
    )?;
    if !known {
        return Err(StoreError::InvalidRecord(
            "session does not belong to the current project".into(),
        ));
    }
    if super::session_forks::is_busy_on(connection, project, session)? {
        return Err(StoreError::InvalidRecord(
            "the session still works; stop it or wait for it first".into(),
        ));
    }
    Ok(())
}

/// Where the first message of a run stands in the chat.
fn place_on(
    connection: &Connection,
    project: ProjectId,
    session: SessionId,
    run: RunId,
) -> Result<Cut, StoreError> {
    connection
        .query_row(
            concat!(
                "SELECT m.created_at, m.rowid FROM conversation_messages m
                 WHERE m.run_id = ?1 AND m.session_id = ?2 AND m.project_id = ?3 AND",
                in_chat!("m.run_id"),
                "ORDER BY m.created_at, m.rowid LIMIT 1"
            ),
            params![run.to_string(), session.to_string(), project.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| StoreError::InvalidRecord("that message is not in this session".into()))
}

impl Store {
    /// Goes back to before the message that started `run`: it and all later ones leave the
    /// chat. Returns how many messages that were.
    pub fn go_back(
        &self,
        project: ProjectId,
        session: SessionId,
        run: RunId,
    ) -> Result<u32, StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        settled_on(&transaction, project, session)?;
        let (time, row) = place_on(&transaction, project, session, run)?;
        let before: Option<Cut> = transaction
            .query_row(
                concat!(
                    "SELECT m.created_at, m.rowid FROM conversation_messages m
                     WHERE m.session_id = ?1 AND (m.created_at, m.rowid) < (?2, ?3) AND",
                    in_chat!("m.run_id"),
                    "ORDER BY m.created_at DESC, m.rowid DESC LIMIT 1"
                ),
                params![session.to_string(), time, row],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let taken = take_after(
            &transaction,
            project,
            session,
            before.unwrap_or((i64::MIN, i64::MIN)),
        )?;
        transaction.commit()?;
        Ok(taken)
    }

    /// Undoes the last step back. What was written in its place since then is taken back
    /// itself, so doing this again returns to it. Returns how many messages came back.
    pub fn bring_back(&self, project: ProjectId, session: SessionId) -> Result<u32, StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        settled_on(&transaction, project, session)?;
        let Some((step, cut, runs)) = last_step_on(&transaction, session)? else {
            return Err(StoreError::InvalidRecord(
                "no messages were taken back in this session".into(),
            ));
        };
        take_after(&transaction, project, session, cut)?;
        transaction.execute(
            "DELETE FROM run_places WHERE session_id = ?1 AND step = ?2 AND left_out = 0",
            params![session.to_string(), step],
        )?;
        transaction.execute(
            "UPDATE run_places SET step = NULL, cut_time = NULL, cut_row = NULL
             WHERE session_id = ?1 AND step = ?2",
            params![session.to_string(), step],
        )?;
        transaction.commit()?;
        Ok(runs)
    }

    /// Keeps a message and everything done for it from the model, or no longer.
    pub fn keep_from_model(
        &self,
        project: ProjectId,
        session: SessionId,
        run: RunId,
        left_out: bool,
    ) -> Result<(), StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        settled_on(&transaction, project, session)?;
        place_on(&transaction, project, session, run)?;
        if left_out {
            transaction.execute(
                "INSERT INTO run_places (run_id, session_id, project_id, left_out, changed_at)
                 VALUES (?1, ?2, ?3, 1, ?4) ON CONFLICT(run_id) DO NOTHING",
                params![
                    run.to_string(),
                    session.to_string(),
                    project.to_string(),
                    now().unix_timestamp()
                ],
            )?;
        } else {
            transaction.execute(
                "DELETE FROM run_places WHERE run_id = ?1 AND step IS NULL",
                [run.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
