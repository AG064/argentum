// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One connection writes; reads take their own connections, so a read never
//! waits for a write or for another read. The database is in WAL mode, where
//! that is safe. Each read runs in one transaction, so a method that asks
//! several questions sees one state of the data.

use std::ops::Deref;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::{Connection, OpenFlags};

use super::{Store, StoreError, DATABASE_BUSY_TIMEOUT};

/// Read connections kept open between reads. More are opened while that many
/// are busy, and closed afterwards, so a reader never waits for another.
const IDLE_READERS: usize = 4;

pub(super) struct ReadPool {
    path: PathBuf,
    idle: Mutex<Vec<Connection>>,
}

impl ReadPool {
    /// Opens nothing yet: connections are made on the first read.
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            idle: Mutex::new(Vec::new()),
        }
    }

    fn idle(&self) -> MutexGuard<'_, Vec<Connection>> {
        self.idle.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self) -> Result<Connection, StoreError> {
        if let Some(connection) = self.idle().pop() {
            return Ok(connection);
        }
        let connection = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(DATABASE_BUSY_TIMEOUT)?;
        Ok(connection)
    }
}

/// A connection for reading. A store without a pool (in memory, or opened
/// read-only) reads through its only connection.
pub(super) enum Reader<'store> {
    Pooled {
        pool: &'store ReadPool,
        connection: Option<Connection>,
    },
    Writer(MutexGuard<'store, Connection>),
}

impl Deref for Reader<'_> {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        match self {
            Self::Pooled { connection, .. } => connection
                .as_ref()
                .expect("a pooled connection is held until drop"),
            Self::Writer(connection) => connection,
        }
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        let Self::Pooled { pool, connection } = self else {
            return;
        };
        // A connection whose transaction cannot be ended is closed instead.
        if let Some(connection) = connection.take() {
            if connection.execute_batch("ROLLBACK").is_ok() {
                let mut idle = pool.idle();
                if idle.len() < IDLE_READERS {
                    idle.push(connection);
                }
            }
        }
    }
}

impl Store {
    pub(super) fn reader(&self) -> Result<Reader<'_>, StoreError> {
        let Some(pool) = &self.readers else {
            return Ok(Reader::Writer(
                self.connection
                    .lock()
                    .map_err(|_| StoreError::LockPoisoned)?,
            ));
        };
        let connection = pool.take()?;
        connection.execute_batch("BEGIN DEFERRED")?;
        Ok(Reader::Pooled {
            pool,
            connection: Some(connection),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_continue_while_the_writer_is_held() {
        let folder = tempfile::tempdir().expect("folder");
        let store = Store::open(folder.path().join("argentum.db")).expect("store");
        let writer = store.connection.lock().expect("writer");
        writer
            .execute_batch("BEGIN IMMEDIATE; DELETE FROM event_log;")
            .expect("open write");
        // Would deadlock if reads used the writer connection.
        assert!(store.events().expect("read during a write").is_empty());
        writer.execute_batch("ROLLBACK").expect("rollback");
    }

    #[test]
    fn readers_cannot_write_and_see_committed_writes() {
        let folder = tempfile::tempdir().expect("folder");
        let store = Store::open(folder.path().join("argentum.db")).expect("store");
        assert!(store
            .reader()
            .expect("reader")
            .execute("DELETE FROM event_log", [])
            .is_err());
        store
            .connection
            .lock()
            .expect("writer")
            .execute(
                "INSERT INTO layout_profiles (profile_key, payload) VALUES ('a', 'b')",
                [],
            )
            .expect("write");
        let count: i64 = store
            .reader()
            .expect("reader")
            .query_row("SELECT COUNT(*) FROM layout_profiles", [], |row| row.get(0))
            .expect("count");
        assert_eq!(count, 1);
    }
}
