// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's run budget for each project: the tokens and seconds one run may
//! use. A project without a saved row uses the default budget.

use argentum_domain::run_budget::RunBudget;
use rusqlite::{params, Connection, OptionalExtension};

use super::{ProjectId, Store, StoreError};

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS run_budgets (
             project_id TEXT NOT NULL PRIMARY KEY,
             max_tokens INTEGER NOT NULL CHECK(max_tokens > 0),
             max_seconds INTEGER NOT NULL CHECK(max_seconds > 0),
             FOREIGN KEY(project_id) REFERENCES projects(id) ON DELETE CASCADE
         );",
    )?;
    let has_percent: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('run_budgets') WHERE name = 'compact_percent')",
        [],
        |row| row.get(0),
    )?;
    if !has_percent {
        connection.execute_batch(
            "ALTER TABLE run_budgets ADD COLUMN compact_percent INTEGER NOT NULL DEFAULT 80;",
        )?;
    }
    Ok(())
}

impl Store {
    /// Saves the project's run budget after checking its bounds.
    pub fn set_run_budget(
        &self,
        project_id: ProjectId,
        budget: &RunBudget,
    ) -> Result<(), StoreError> {
        budget
            .validate()
            .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO run_budgets (project_id, max_tokens, max_seconds, compact_percent)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(project_id) DO UPDATE SET
                 max_tokens = ?2, max_seconds = ?3, compact_percent = ?4",
            params![
                project_id.to_string(),
                i64::try_from(budget.max_tokens)
                    .map_err(|_| StoreError::InvalidRecord("token budget is too large".into()))?,
                i64::try_from(budget.max_seconds)
                    .map_err(|_| StoreError::InvalidRecord("time budget is too large".into()))?,
                budget.compact_percent,
            ],
        )?;
        Ok(())
    }

    /// The project's run budget, or the default when none was saved.
    pub fn run_budget(&self, project_id: ProjectId) -> Result<RunBudget, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let saved = connection
            .query_row(
                "SELECT max_tokens, max_seconds, compact_percent FROM run_budgets WHERE project_id = ?1",
                params![project_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, u8>(2)?,
                    ))
                },
            )
            .optional()?;
        Ok(match saved {
            Some((tokens, seconds, compact_percent)) => RunBudget {
                max_tokens: u64::try_from(tokens).unwrap_or(0),
                max_seconds: u64::try_from(seconds).unwrap_or(0),
                compact_percent,
            },
            None => RunBudget::default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_budget_replaces_the_default_and_invalid_ones_are_refused() {
        let workspace = tempfile::tempdir().expect("workspace");
        let store = Store::open_in_memory().expect("store");
        let project_id = store
            .resolve_workspace(workspace.path())
            .expect("resolution")
            .snapshot
            .project
            .id;
        assert_eq!(store.run_budget(project_id).unwrap(), RunBudget::default());

        let custom = RunBudget {
            max_tokens: 50_000,
            max_seconds: 600,
            compact_percent: 65,
        };
        store.set_run_budget(project_id, &custom).unwrap();
        assert_eq!(store.run_budget(project_id).unwrap(), custom);

        let invalid = RunBudget {
            max_tokens: 0,
            max_seconds: 600,
            ..RunBudget::default()
        };
        assert!(store.set_run_budget(project_id, &invalid).is_err());
        assert_eq!(store.run_budget(project_id).unwrap(), custom);
    }
}
