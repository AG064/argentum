// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Composer drafts kept for the owner, one document per project.

use argentum_domain::drafts::ComposerDrafts;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use super::{Store, StoreError};

const MAX_PAYLOAD_BYTES: usize = 2 * 1024 * 1024;

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS composer_drafts (
             project_id TEXT PRIMARY KEY,
             payload TEXT NOT NULL
         );",
    )?;
    Ok(())
}

impl Store {
    /// Saves a project's drafts after checking their bounds. Empty drafts
    /// remove the document.
    pub fn save_composer_drafts(
        &self,
        project_id: Uuid,
        drafts: &ComposerDrafts,
    ) -> Result<(), StoreError> {
        drafts
            .validate()
            .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        if drafts.sessions.is_empty() && drafts.recent.is_empty() {
            connection.execute(
                "DELETE FROM composer_drafts WHERE project_id = ?1",
                params![project_id.to_string()],
            )?;
            return Ok(());
        }
        let payload = serde_json::to_string(drafts)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord("drafts exceed size limit".into()));
        }
        connection.execute(
            "INSERT INTO composer_drafts (project_id, payload) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET payload = excluded.payload",
            params![project_id.to_string(), payload],
        )?;
        Ok(())
    }

    /// A project's drafts. A missing or invalid document reads as none.
    pub fn composer_drafts(&self, project_id: Uuid) -> Result<ComposerDrafts, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection
            .query_row(
                "SELECT payload FROM composer_drafts WHERE project_id = ?1",
                params![project_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(payload
            .filter(|payload| payload.len() <= MAX_PAYLOAD_BYTES)
            .and_then(|payload| serde_json::from_str::<ComposerDrafts>(&payload).ok())
            .filter(|drafts| drafts.validate().is_ok())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_round_trip_per_project_and_empty_drafts_remove_the_document() {
        let store = Store::open_in_memory().expect("store");
        let project = Uuid::new_v4();
        let other = Uuid::new_v4();
        let mut drafts = ComposerDrafts::default();
        drafts.remember_cleared("half a question");
        drafts.keep_for_session(Uuid::new_v4(), "unsent");
        store.save_composer_drafts(project, &drafts).expect("save");
        assert_eq!(store.composer_drafts(project).expect("load"), drafts);
        assert_eq!(
            store.composer_drafts(other).expect("load"),
            ComposerDrafts::default()
        );
        store
            .save_composer_drafts(project, &ComposerDrafts::default())
            .expect("clear");
        assert_eq!(
            store.composer_drafts(project).expect("load"),
            ComposerDrafts::default()
        );
        let bad = ComposerDrafts {
            recent: vec!["  ".into()],
            ..ComposerDrafts::default()
        };
        assert!(store.save_composer_drafts(project, &bad).is_err());
    }
}
