// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Context windows from the last model list of each provider, so that a new
//! process knows them without asking the provider again. `binding` names the
//! provider kind and endpoint they came from.

use rusqlite::{params, Connection, OptionalExtension};

use super::{ProjectId, Store, StoreError};

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS project_model_windows (
             project_id TEXT NOT NULL,
             profile_id TEXT NOT NULL,
             binding TEXT NOT NULL,
             model TEXT NOT NULL,
             tokens INTEGER NOT NULL,
             output_tokens INTEGER,
             PRIMARY KEY(project_id, profile_id, binding, model),
             FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
         );",
    )?;
    // Databases made before the output limit was stored get the column here.
    let has_output = {
        let mut statement = connection.prepare("PRAGMA table_info(project_model_windows)")?;
        let names = statement
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        names.iter().any(|name| name == "output_tokens")
    };
    if !has_output {
        connection
            .execute_batch("ALTER TABLE project_model_windows ADD COLUMN output_tokens INTEGER;")?;
    }
    Ok(())
}

impl Store {
    /// Replaces what is known about one profile's models: the context window
    /// and, when the provider's list gives one, the largest output.
    pub fn save_model_windows(
        &self,
        project_id: ProjectId,
        profile_id: &str,
        binding: &str,
        windows: &[(&str, u64, Option<u64>)],
    ) -> Result<(), StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction()?;
        transaction.execute(
            "DELETE FROM project_model_windows WHERE project_id = ?1 AND profile_id = ?2",
            params![project_id.to_string(), profile_id],
        )?;
        for (model, tokens, output) in windows {
            let Ok(tokens) = i64::try_from(*tokens) else {
                continue;
            };
            let output = output.and_then(|output| i64::try_from(output).ok());
            transaction.execute(
                "INSERT OR REPLACE INTO project_model_windows VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    project_id.to_string(),
                    profile_id,
                    binding,
                    model,
                    tokens,
                    output
                ],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn model_window(
        &self,
        project_id: ProjectId,
        profile_id: &str,
        binding: &str,
        model: &str,
    ) -> Result<Option<u64>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let tokens: Option<i64> = connection
            .query_row(
                "SELECT tokens FROM project_model_windows
                 WHERE project_id = ?1 AND profile_id = ?2 AND binding = ?3 AND model = ?4",
                params![project_id.to_string(), profile_id, binding, model],
                |row| row.get(0),
            )
            .optional()?;
        Ok(tokens.and_then(|tokens| u64::try_from(tokens).ok()))
    }

    /// The largest output the last model list gave for this model, if it gave one.
    pub fn model_output_limit(
        &self,
        project_id: ProjectId,
        profile_id: &str,
        binding: &str,
        model: &str,
    ) -> Result<Option<u64>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let tokens: Option<Option<i64>> = connection
            .query_row(
                "SELECT output_tokens FROM project_model_windows
                 WHERE project_id = ?1 AND profile_id = ?2 AND binding = ?3 AND model = ?4",
                params![project_id.to_string(), profile_id, binding, model],
                |row| row.get(0),
            )
            .optional()?;
        Ok(tokens
            .flatten()
            .and_then(|tokens| u64::try_from(tokens).ok()))
    }
}
