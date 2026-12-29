// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The widgets of every project, in the order they are shown.

use argentum_domain::widgets::{check_widgets, KeptWidget};
use rusqlite::{params, OptionalExtension};

use super::{Store, StoreError};

const MAX_PAYLOAD_BYTES: usize = 4 * 1024 * 1024;

pub(crate) fn migrate(connection: &rusqlite::Connection) -> Result<(), StoreError> {
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS widgets (
            id INTEGER PRIMARY KEY CHECK(id = 1),
            payload TEXT NOT NULL
        );",
    )?;
    Ok(())
}

impl Store {
    /// A widget that can no longer be read, such as one of a newer version, is left out.
    /// The others still show.
    pub fn widgets(&self) -> Result<Vec<KeptWidget>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection
            .query_row("SELECT payload FROM widgets WHERE id = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        let list: Vec<serde_json::Value> = match payload {
            Some(payload) => serde_json::from_str(&payload)?,
            None => Vec::new(),
        };
        let mut widgets: Vec<KeptWidget> = Vec::new();
        for item in list {
            let Ok(kept) = serde_json::from_value(item) else {
                continue;
            };
            widgets.push(kept);
            if check_widgets(&widgets).is_err() {
                widgets.pop();
            }
        }
        Ok(widgets)
    }

    pub fn save_widgets(&self, widgets: &[KeptWidget]) -> Result<(), StoreError> {
        check_widgets(widgets).map_err(StoreError::InvalidRecord)?;
        let payload = serde_json::to_string(widgets)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(StoreError::InvalidRecord(
                "widgets exceed the size limit".into(),
            ));
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO widgets (id, payload) VALUES (1, ?1)
             ON CONFLICT(id) DO UPDATE SET payload = excluded.payload",
            params![payload],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::widgets::{Widget, WidgetAuthor};
    use argentum_domain::ProjectId;

    fn kept(id: &str) -> KeptWidget {
        let widget: Widget = serde_json::from_value(serde_json::json!({
            "id": id, "title": "Build", "parts": [{"kind": "text", "text": "green"}],
        }))
        .expect("a widget");
        KeptWidget {
            widget,
            by: WidgetAuthor::Agent,
            chat: None,
            project: Some(ProjectId::from_u128(1)),
            at: Some((900, 40)),
        }
    }

    #[test]
    fn widgets_are_kept_in_order_and_a_broken_one_hides_no_other() {
        let store = Store::open_in_memory().expect("store");
        assert!(store.widgets().expect("none yet").is_empty());
        let two = [kept("tests"), kept("build")];
        store.save_widgets(&two).expect("saved");
        assert_eq!(store.widgets().expect("both"), two);
        assert!(store.save_widgets(&[kept("a"), kept("a")]).is_err());
        assert_eq!(store.widgets().expect("still both"), two);

        let mut list = serde_json::to_value(&two).expect("a list");
        list[0]["widget"]["parts"][0]["kind"] = "hologram".into();
        store
            .connection
            .lock()
            .expect("the database")
            .execute("UPDATE widgets SET payload = ?1", [list.to_string()])
            .expect("changed");
        assert_eq!(store.widgets().expect("one"), two[1..]);
    }
}
