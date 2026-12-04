// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's usage settings: model prices typed by the owner and what the
//! status bar shows. One document for this computer, not per project.

use argentum_domain::usage_settings::UsageSettings;
use rusqlite::{params, Connection, OptionalExtension};

use super::{Store, StoreError};

const MAX_PAYLOAD_BYTES: usize = 64 * 1024;

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS usage_settings (
             id INTEGER PRIMARY KEY CHECK(id = 1),
             payload TEXT NOT NULL
         );",
    )?;
    Ok(())
}

impl Store {
    /// Saves the settings after checking their bounds.
    pub fn save_usage_settings(&self, settings: &UsageSettings) -> Result<(), StoreError> {
        settings
            .validate()
            .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        let payload = serde_json::to_string(settings)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "usage settings exceed size limit".into(),
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO usage_settings (id, payload) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET payload = excluded.payload",
            params![payload],
        )?;
        Ok(())
    }

    /// The saved settings. A missing or invalid document reads as the
    /// defaults, so a bad record cannot leave the status bar unusable.
    pub fn usage_settings(&self) -> Result<UsageSettings, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection
            .query_row(
                "SELECT payload FROM usage_settings WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(payload
            .filter(|payload| payload.len() <= MAX_PAYLOAD_BYTES)
            .and_then(|payload| serde_json::from_str::<UsageSettings>(&payload).ok())
            .filter(|settings| settings.validate().is_ok())
            .unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::usage_settings::{ModelPrice, StatusBarItem};

    #[test]
    fn settings_are_saved_and_invalid_ones_are_refused() {
        let store = Store::open_in_memory().expect("store");
        assert_eq!(store.usage_settings().unwrap(), UsageSettings::default());
        let mut settings = UsageSettings {
            status_bar: vec![StatusBarItem::Cost],
            ..UsageSettings::default()
        };
        settings.set_price(
            "deepseek-v4-pro",
            Some(ModelPrice {
                model: "deepseek-v4-pro".into(),
                input: 270_000,
                cached_input: Some(70_000),
                output: 1_100_000,
            }),
        );
        store.save_usage_settings(&settings).unwrap();
        assert_eq!(store.usage_settings().unwrap(), settings);

        let mut invalid = settings.clone();
        invalid.currency = String::new();
        assert!(store.save_usage_settings(&invalid).is_err());
        assert_eq!(store.usage_settings().unwrap(), settings);
    }
}
