// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's corrections and workflow versions. One record for every project,
//! so a correction made in one helps in the next.

use argentum_domain::learning::LearningState;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{Store, StoreError};

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS learning_state (
             singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
             payload TEXT NOT NULL
         );",
    )?;
    Ok(())
}

fn read(connection: &Connection) -> Result<LearningState, StoreError> {
    connection
        .query_row(
            "SELECT payload FROM learning_state WHERE singleton = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map_or_else(
            || Ok(LearningState::default()),
            |payload| Ok(serde_json::from_str(&payload)?),
        )
}

impl Store {
    pub fn learning_state(&self) -> Result<LearningState, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        read(&connection)
    }

    /// Changes the record in one step. A refused change leaves it as it was.
    pub fn change_learning<T>(
        &self,
        change: impl FnOnce(&mut LearningState) -> Result<T, &'static str>,
    ) -> Result<T, StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = read(&transaction)?;
        let value =
            change(&mut state).map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        transaction.execute(
            "INSERT INTO learning_state (singleton, payload) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET payload = excluded.payload",
            params![serde_json::to_string(&state)?],
        )?;
        transaction.commit()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_kept_and_a_refused_one_is_not() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.learning_state().unwrap(), LearningState::default());
        let id = store
            .change_learning(|state| state.add_revision("Read CI", false, vec![], 7))
            .unwrap();
        let refused = store.change_learning(|state| {
            state.revisions.clear();
            Err::<(), _>("no")
        });
        assert!(matches!(refused, Err(StoreError::InvalidRecord(reason)) if reason == "no"));
        assert_eq!(
            store.learning_state().unwrap().revision(id).unwrap().text,
            "Read CI"
        );
    }
}
