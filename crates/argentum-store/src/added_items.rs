// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The servers and skills the owner added to a project.

use argentum_domain::added::{AddedItem, MAX_ADDED_ITEMS, MAX_ADDED_ITEM_BYTES};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{ProjectId, Store, StoreError};

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    connection.execute_batch(&format!(
        "CREATE TABLE IF NOT EXISTS added_items (
            project_id TEXT NOT NULL REFERENCES projects(id),
            id TEXT NOT NULL,
            payload TEXT NOT NULL CHECK(length(payload) <= {MAX_ADDED_ITEM_BYTES}),
            PRIMARY KEY(project_id, id)
        );"
    ))?;
    Ok(())
}

fn read(payload: &str) -> Result<AddedItem, StoreError> {
    let item: AddedItem = serde_json::from_str(payload)?;
    if !item.is_valid() {
        return Err(StoreError::InvalidRecord("invalid added item".into()));
    }
    Ok(item)
}

impl Store {
    /// In the order they were added.
    pub fn added_items(&self, project_id: ProjectId) -> Result<Vec<AddedItem>, StoreError> {
        let connection = self.reader()?;
        let mut statement = connection
            .prepare("SELECT payload FROM added_items WHERE project_id = ?1 ORDER BY rowid")?;
        let payloads = statement
            .query_map([project_id.to_string()], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        payloads.iter().map(|payload| read(payload)).collect()
    }

    pub fn added_item(
        &self,
        project_id: ProjectId,
        id: &str,
    ) -> Result<Option<AddedItem>, StoreError> {
        let connection = self.reader()?;
        let payload = connection
            .query_row(
                "SELECT payload FROM added_items WHERE project_id = ?1 AND id = ?2",
                params![project_id.to_string(), id],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        payload.as_deref().map(read).transpose()
    }

    /// Adds an item or replaces the one with the same id, which keeps its place.
    pub fn save_added_item(
        &self,
        project_id: ProjectId,
        item: &AddedItem,
    ) -> Result<(), StoreError> {
        let payload = serde_json::to_string(item)?;
        if !item.is_valid() || payload.len() > MAX_ADDED_ITEM_BYTES {
            return Err(StoreError::InvalidRecord("invalid added item".into()));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let project = project_id.to_string();
        let others: i64 = transaction.query_row(
            "SELECT count(*) FROM added_items WHERE project_id = ?1 AND id <> ?2",
            params![project, item.id],
            |row| row.get(0),
        )?;
        if others >= MAX_ADDED_ITEMS as i64 {
            return Err(StoreError::InvalidRecord(format!(
                "a project can have {MAX_ADDED_ITEMS} servers and skills"
            )));
        }
        transaction.execute(
            "INSERT INTO added_items (project_id, id, payload) VALUES (?1, ?2, ?3)
             ON CONFLICT(project_id, id) DO UPDATE SET payload = excluded.payload",
            params![project, item.id, payload],
        )?;
        transaction.commit()?;
        Ok(())
    }

    /// Says whether there was such an item.
    pub fn remove_added_item(&self, project_id: ProjectId, id: &str) -> Result<bool, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let removed = connection.execute(
            "DELETE FROM added_items WHERE project_id = ?1 AND id = ?2",
            params![project_id.to_string(), id],
        )?;
        Ok(removed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::{added::AddedKind, Project};

    fn project(store: &Store) -> Project {
        let folder = tempfile::tempdir().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap();
        opened.snapshot.project
    }

    fn item(id: &str) -> AddedItem {
        AddedItem {
            id: id.into(),
            kind: AddedKind::Skill,
            name: id.into(),
            variant: String::new(),
            version: String::new(),
            source: String::new(),
            key_name: String::new(),
            place: "notes".into(),
            digest: None,
            on: false,
            files: Vec::new(),
            tools: Vec::new(),
            agreed: Vec::new(),
        }
    }

    #[test]
    fn items_belong_to_a_project_keep_their_order_and_can_go() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().join("argentum.db")).unwrap();
        let (one, other) = (project(&store), project(&store));
        store.save_added_item(one.id, &item("skill.b")).unwrap();
        store.save_added_item(one.id, &item("skill.a")).unwrap();
        let mut changed = item("skill.b");
        changed.on = true;
        store.save_added_item(one.id, &changed).unwrap();

        let ids = |project| -> Vec<String> {
            let items = store.added_items(project).unwrap();
            items.into_iter().map(|item| item.id).collect()
        };
        assert_eq!(ids(one.id), ["skill.b", "skill.a"]);
        assert!(ids(other.id).is_empty());
        assert!(store.added_item(one.id, "skill.b").unwrap().unwrap().on);
        assert!(store.added_item(other.id, "skill.b").unwrap().is_none());

        assert!(store.remove_added_item(one.id, "skill.b").unwrap());
        assert!(!store.remove_added_item(one.id, "skill.b").unwrap());
        assert_eq!(ids(one.id), ["skill.a"]);
    }

    #[test]
    fn a_project_has_room_for_only_so_many() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(folder.path().join("argentum.db")).unwrap();
        let project = project(&store);
        for ix in 0..MAX_ADDED_ITEMS {
            let next = item(&format!("skill.{ix}"));
            store.save_added_item(project.id, &next).unwrap();
        }
        assert!(store
            .save_added_item(project.id, &item("skill.more"))
            .is_err());
        // One that is there can still be changed.
        store.save_added_item(project.id, &item("skill.0")).unwrap();
    }
}
