// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner choices for the local llama.cpp runtime, per project: the hardware
//! preset, the KV cache type, flash attention and sampler values. The store
//! keeps the pairs as text. The runtime checks each one when it loads them.
//! A setting never starts a runtime and never grants authority.

use std::collections::BTreeMap;

use argentum_domain::ProjectId;
use rusqlite::{params, OptionalExtension};

use super::{Store, StoreError};

pub type LocalRuntimeSettings = BTreeMap<String, String>;

const MAX_PAIRS: usize = 32;
const MAX_KEY_BYTES: usize = 64;
const MAX_VALUE_BYTES: usize = 256;
const MAX_PAYLOAD_BYTES: usize = 8 * 1024;

pub(crate) fn migrate(connection: &rusqlite::Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS local_runtime_settings (
            project_id TEXT PRIMARY KEY,
            payload TEXT NOT NULL
        );",
    )?;
    Ok(())
}

fn check_pair(key: &str, value: &str) -> Result<(), StoreError> {
    let key_ok = !key.is_empty()
        && key.len() <= MAX_KEY_BYTES
        && key
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
    if !key_ok || value.len() > MAX_VALUE_BYTES || value.chars().any(char::is_control) {
        return Err(StoreError::InvalidRecord(
            "local runtime setting is not valid".into(),
        ));
    }
    Ok(())
}

impl Store {
    pub fn load_local_runtime_settings(
        &self,
        project_id: ProjectId,
    ) -> Result<LocalRuntimeSettings, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection
            .query_row(
                "SELECT payload FROM local_runtime_settings WHERE project_id = ?1",
                [project_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(payload) = payload else {
            return Ok(LocalRuntimeSettings::new());
        };
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "local runtime settings exceed size limit".into(),
            ));
        }
        let settings: LocalRuntimeSettings = serde_json::from_str(&payload)?;
        for (key, value) in &settings {
            check_pair(key, value)?;
        }
        Ok(settings)
    }

    /// Set one pair. An empty value removes it, so the default applies again.
    pub fn save_local_runtime_setting(
        &self,
        project_id: ProjectId,
        key: &str,
        value: &str,
    ) -> Result<LocalRuntimeSettings, StoreError> {
        check_pair(key, value)?;
        let mut settings = self.load_local_runtime_settings(project_id)?;
        if value.is_empty() {
            settings.remove(key);
        } else {
            settings.insert(key.to_owned(), value.to_owned());
        }
        if settings.len() > MAX_PAIRS {
            return Err(StoreError::InvalidRecord(
                "too many local runtime settings".into(),
            ));
        }
        let payload = serde_json::to_string(&settings)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "local runtime settings exceed size limit".into(),
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO local_runtime_settings (project_id, payload) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET payload = excluded.payload",
            params![project_id.to_string(), payload],
        )?;
        Ok(settings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_runtime_settings_persist_per_project_and_empty_value_clears_them() {
        let store = Store::open_in_memory().expect("store");
        let project = uuid::Uuid::new_v4();
        assert!(store
            .load_local_runtime_settings(project)
            .expect("load")
            .is_empty());
        store
            .save_local_runtime_setting(project, "preset", "gpu-8gb")
            .expect("save");
        store
            .save_local_runtime_setting(project, "temperature", "0.4")
            .expect("save");
        let saved = store.load_local_runtime_settings(project).expect("load");
        assert_eq!(saved.get("preset").map(String::as_str), Some("gpu-8gb"));
        store
            .save_local_runtime_setting(project, "temperature", "")
            .expect("clear");
        let saved = store.load_local_runtime_settings(project).expect("load");
        assert!(!saved.contains_key("temperature"));
        assert!(store
            .load_local_runtime_settings(uuid::Uuid::new_v4())
            .expect("other project")
            .is_empty());
        assert!(store
            .save_local_runtime_setting(project, "Bad Key", "x")
            .is_err());
        assert!(store
            .save_local_runtime_setting(project, "preset", "line\nbreak")
            .is_err());
    }
}
