// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Owner hooks of one project. Stored only here, in the owner's local
//! database. Nothing else writes this table: the runtime changes it only for a
//! command that carries local owner authority.

use argentum_domain::hooks::{validate_hooks, AgentHook};
use argentum_domain::ProjectId;
use rusqlite::{params, OptionalExtension};

use super::{Store, StoreError};

const MAX_PAYLOAD_BYTES: usize = 32 * 1024;

pub(crate) fn migrate(connection: &rusqlite::Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS agent_hooks (
            project_id TEXT PRIMARY KEY,
            payload TEXT NOT NULL
        );",
    )?;
    Ok(())
}

impl Store {
    /// The owner's hooks for a project, in the order they run.
    pub fn load_agent_hooks(&self, project_id: ProjectId) -> Result<Vec<AgentHook>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection
            .query_row(
                "SELECT payload FROM agent_hooks WHERE project_id = ?1",
                [project_id.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(payload) = payload else {
            return Ok(Vec::new());
        };
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "agent hooks exceed size limit".into(),
            ));
        }
        let hooks: Vec<AgentHook> = serde_json::from_str(&payload)?;
        validate_hooks(&hooks).map_err(StoreError::InvalidRecord)?;
        Ok(hooks)
    }

    /// Replace the project's hook list. The list is checked first, and an
    /// empty list removes the row.
    pub fn save_agent_hooks(
        &self,
        project_id: ProjectId,
        hooks: &[AgentHook],
    ) -> Result<(), StoreError> {
        validate_hooks(hooks).map_err(StoreError::InvalidRecord)?;
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        if hooks.is_empty() {
            connection.execute(
                "DELETE FROM agent_hooks WHERE project_id = ?1",
                [project_id.to_string()],
            )?;
            return Ok(());
        }
        let payload = serde_json::to_string(hooks)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "agent hooks exceed size limit".into(),
            ));
        }
        connection.execute(
            "INSERT INTO agent_hooks (project_id, payload) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET payload = excluded.payload",
            params![project_id.to_string(), payload],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::hooks::HookPoint;

    fn hook(id: &str) -> AgentHook {
        AgentHook {
            id: id.into(),
            point: HookPoint::RunStart,
            tool: None,
            program: "check".into(),
            args: Vec::new(),
            timeout_ms: 1000,
        }
    }

    #[test]
    fn hooks_are_stored_in_order_and_checked() {
        let store = Store::open_in_memory().expect("store");
        let project = uuid::Uuid::new_v4();
        assert!(store.load_agent_hooks(project).expect("empty").is_empty());
        let saved = vec![hook("first"), hook("second")];
        store.save_agent_hooks(project, &saved).expect("save");
        assert_eq!(store.load_agent_hooks(project).expect("load"), saved);
        assert!(store
            .load_agent_hooks(uuid::Uuid::new_v4())
            .expect("other")
            .is_empty());
        let mut bad = hook("third");
        bad.program = String::new();
        assert!(store.save_agent_hooks(project, &[bad]).is_err());
        store.save_agent_hooks(project, &[]).expect("clear");
        assert!(store.load_agent_hooks(project).expect("cleared").is_empty());
    }
}
