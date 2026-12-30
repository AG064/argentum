// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Messages that one summary stands for, in the middle or at the end of a session.
//!
//! The summary of a whole start of a session is a checkpoint. This one is only a short
//! text that the model reads in the place of the last message of its part. Nothing is
//! deleted: without the record the model reads the messages again. A part also counts
//! only as long as the model may read all of its messages. So going back to one of them,
//! or keeping one from the model, brings the others back in full. The same goes for the
//! access rules: a summary is read under the ones it was made under, and under others the
//! messages themselves are, each checked on its own.

use argentum_domain::{ProjectId, RunId, SessionId};
use rusqlite::{params, Connection, TransactionBehavior};
use uuid::Uuid;

use super::{ContextCommitToken, Store, StoreError};

pub const MAX_PART_TEXT_BYTES: usize = 32 * 1024;

/// A condition for the runs that the model reads itself and not through a summary.
macro_rules! not_in_part {
    ($run:literal) => {
        concat!(
            " NOT EXISTS(SELECT 1 FROM summarized_runs s
                 JOIN whole_parts w ON w.id = s.part_id WHERE s.run_id = ",
            $run,
            ") "
        )
    };
}

pub(crate) use not_in_part;

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    // A part inside a newer one is not read, and comes back when the newer one goes.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS summarized_parts (
            number INTEGER PRIMARY KEY AUTOINCREMENT,
            id TEXT NOT NULL UNIQUE,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            last_run TEXT NOT NULL,
            access TEXT NOT NULL,
            text TEXT NOT NULL CHECK(length(CAST(text AS BLOB)) <= 32768)
        );
        CREATE INDEX IF NOT EXISTS idx_summarized_parts ON summarized_parts(session_id);
        CREATE TABLE IF NOT EXISTS summarized_runs (
            part_id TEXT NOT NULL REFERENCES summarized_parts(id) ON DELETE CASCADE,
            run_id TEXT NOT NULL,
            PRIMARY KEY(part_id, run_id)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS idx_summarized_runs ON summarized_runs(run_id);
        CREATE TABLE IF NOT EXISTS context_access (
            project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
            access TEXT NOT NULL
        ) WITHOUT ROWID;
        CREATE VIEW IF NOT EXISTS whole_parts AS
            SELECT p.number, p.id, p.session_id, p.project_id, p.last_run, p.text
            FROM summarized_parts p
            JOIN context_access a ON a.project_id = p.project_id AND a.access = p.access
            WHERE NOT EXISTS(SELECT 1 FROM summarized_runs s
                JOIN run_places q ON q.run_id = s.run_id WHERE s.part_id = p.id);
        CREATE VIEW IF NOT EXISTS shown_parts AS
            SELECT p.number, p.id, p.session_id, p.project_id, p.last_run, p.text
            FROM whole_parts p
            WHERE NOT EXISTS(SELECT 1 FROM summarized_runs s
                JOIN whole_parts n ON n.id = s.part_id
                WHERE s.run_id = p.last_run AND n.number > p.number);",
    )?;
    Ok(())
}

/// The parts of a session that the model reads now.
pub(crate) fn shown_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Vec<Uuid>, StoreError> {
    let mut statement =
        connection.prepare("SELECT id FROM shown_parts WHERE session_id = ?1 ORDER BY number")?;
    let rows = statement.query_map([session.to_string()], |row| row.get::<_, String>(0))?;
    rows.map(|row| {
        row?.parse()
            .map_err(|_| StoreError::InvalidRecord("a summary identity is invalid".into()))
    })
    .collect()
}

/// One text that stands for some messages.
pub struct NewPart<'a> {
    pub id: Uuid,
    pub project: ProjectId,
    pub session: SessionId,
    /// In their order. It stands where the last one does.
    pub runs: &'a [RunId],
    /// The access rules it was made under, see [`Store::set_context_access`].
    pub access: &'a str,
    pub text: &'a str,
}

impl Store {
    /// Names the access rules that the messages of a project are read under now.
    pub fn set_context_access(&self, project: ProjectId, access: &str) -> Result<(), StoreError> {
        let same: bool = self.reader()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM context_access WHERE project_id = ?1 AND access = ?2)",
            params![project.to_string(), access],
            |row| row.get(0),
        )?;
        if same {
            return Ok(());
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO context_access (project_id, access) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET access = excluded.access",
            params![project.to_string(), access],
        )?;
        Ok(())
    }

    /// Puts one text in the place of some messages. Nothing may have changed in the session
    /// since `expected` was read.
    pub fn summarize_part_if(
        &self,
        expected: ContextCommitToken,
        part: &NewPart<'_>,
        still_active: impl Fn() -> bool,
    ) -> Result<(), StoreError> {
        let NewPart {
            id,
            project,
            session,
            runs,
            access,
            text,
        } = *part;
        let last = runs
            .last()
            .ok_or_else(|| StoreError::InvalidRecord("a summary needs messages".into()))?;
        if text.len() > MAX_PART_TEXT_BYTES || access.is_empty() || access.len() > 64 {
            return Err(StoreError::InvalidRecord(
                "the summary exceeds its size limit".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if super::context_summary::token(self, &transaction)? != expected || !still_active() {
            return Err(StoreError::InvalidRecord(
                "the session changed while its messages were summarized".into(),
            ));
        }
        for run in runs {
            let here: bool = transaction.query_row(
                concat!(
                    "SELECT EXISTS(SELECT 1 FROM conversation_messages m
                     WHERE m.run_id = ?1 AND m.session_id = ?2 AND m.project_id = ?3 AND",
                    super::run_places::in_chat!("m.run_id"),
                    ")"
                ),
                params![run.to_string(), session.to_string(), project.to_string()],
                |row| row.get(0),
            )?;
            if !here {
                return Err(StoreError::InvalidRecord(
                    "that message is not in this session".into(),
                ));
            }
        }
        transaction.execute(
            "INSERT INTO summarized_parts (id, session_id, project_id, last_run, access, text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id.to_string(),
                session.to_string(),
                project.to_string(),
                last.to_string(),
                access,
                text
            ],
        )?;
        for run in runs {
            transaction.execute(
                "INSERT OR IGNORE INTO summarized_runs (part_id, run_id) VALUES (?1, ?2)",
                params![id.to_string(), run.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// The runs of a session from one on, oldest first, that the model reads, with those
    /// that it reads through a summary. There are none when that run itself is summarized.
    pub fn runs_from(
        &self,
        project: ProjectId,
        session: SessionId,
        first: RunId,
    ) -> Result<Vec<RunId>, StoreError> {
        let connection = self.reader()?;
        if super::compaction_marks::is_summarized_on(&connection, session, first)? {
            return Ok(Vec::new());
        }
        let mut statement = connection.prepare(concat!(
            "SELECT m.run_id, MIN(m.rowid) AS place FROM conversation_messages m
             WHERE m.session_id = ?1 AND m.project_id = ?2 AND",
            super::run_places::for_model!("m.run_id"),
            "GROUP BY m.run_id HAVING place >= (SELECT MIN(f.rowid) FROM conversation_messages f
                 WHERE f.run_id = ?3 AND f.session_id = ?1)
             ORDER BY place"
        ))?;
        let rows = statement.query_map(
            params![session.to_string(), project.to_string(), first.to_string()],
            |row| row.get::<_, String>(0),
        )?;
        rows.map(|row| {
            row?.parse()
                .map_err(|_| StoreError::InvalidRecord("a run identity is invalid".into()))
        })
        .collect()
    }

    /// Lets the model read the messages again that one summary stands for, the one of the
    /// start of a session or the one of a part. Only a summary that the model reads itself
    /// can go: messages that another one took in as well would not come back.
    pub fn take_back_summary(
        &self,
        project: ProjectId,
        session: SessionId,
        id: Uuid,
    ) -> Result<(), StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        super::run_places::settled_on(&transaction, project, session)?;
        if !super::compaction_marks::is_read_on(&transaction, session, id)? {
            return Err(StoreError::InvalidRecord(
                "the model does not read that summary now".into(),
            ));
        }
        let part = transaction.execute(
            "DELETE FROM summarized_parts WHERE id = ?1 AND session_id = ?2",
            params![id.to_string(), session.to_string()],
        )?;
        if part == 0 {
            transaction.execute(
                "UPDATE context_checkpoints SET payload = NULL WHERE session_id = ?1",
                [session.to_string()],
            )?;
        }
        super::compaction_marks::forget_on(&transaction, id)?;
        transaction.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
