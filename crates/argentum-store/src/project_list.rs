// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which projects and providers the owner sees.
//!
//! A project taken off the list keeps its chats and settings. Opening its folder puts
//! it back.

use argentum_domain::{ProjectChats, ProviderProfile, Session, SessionSummary};
use rusqlite::{params, Connection, OptionalExtension};

use super::{ensure_column, load_provider_profiles, ProjectId, Store, StoreError};

pub(super) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    ensure_column(connection, "projects", "unlisted_at", "INTEGER")
}

impl Store {
    /// The projects of the owner's list with their newest chats, the project that was
    /// used last first. The one that is open is always among them.
    ///
    /// A chat that nothing was written to, or that was put away, is left out.
    pub fn project_chats(
        &self,
        current: ProjectId,
        most: u16,
    ) -> Result<Vec<ProjectChats>, StoreError> {
        let connection = self.reader()?;
        let mut statement = connection.prepare(
            "SELECT p.id, p.payload FROM projects p
             WHERE p.unlisted_at IS NULL OR p.id = ?1
             ORDER BY (SELECT MAX(s.last_activity_at) FROM sessions s
                       WHERE s.project_id = p.id) DESC, p.id",
        )?;
        let projects = statement
            .query_map([current.to_string()], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut statement = connection.prepare(
            "SELECT payload, pinned_at IS NOT NULL FROM sessions
             WHERE project_id = ?1 AND archived_at IS NULL
                   AND EXISTS(SELECT 1 FROM conversation_messages m
                              WHERE m.session_id = sessions.id)
             ORDER BY (pinned_at IS NOT NULL) DESC, last_activity_at DESC, id
             LIMIT ?2",
        )?;
        let mut list = Vec::new();
        for (id, payload) in projects {
            // A project that this version cannot read is no reason to show none.
            let Ok(project) = serde_json::from_str::<argentum_domain::Project>(&payload) else {
                continue;
            };
            let mut rows = statement.query(params![id, most])?;
            let mut chats = Vec::new();
            while let Some(row) = rows.next()? {
                let payload: String = row.get(0)?;
                let mut chat = SessionSummary::from(&serde_json::from_str::<Session>(&payload)?);
                chat.pinned = row.get(1)?;
                chats.push(chat);
            }
            list.push(ProjectChats {
                name: project.name,
                workspace_root: project.workspace_root.display().to_string(),
                chats,
            });
        }
        Ok(list)
    }

    /// Puts a project on the list or takes it off, by its folder. Says whether there is
    /// such a project.
    pub fn set_project_listed(
        &self,
        workspace_root: &str,
        listed: bool,
        now: time::OffsetDateTime,
    ) -> Result<bool, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let mut statement = connection.prepare("SELECT id, payload FROM projects")?;
        let mut rows = statement.query([])?;
        let mut found = None;
        while let Some(row) = rows.next()? {
            let payload: String = row.get(1)?;
            let known =
                serde_json::from_str::<argentum_domain::Project>(&payload).is_ok_and(|project| {
                    project.workspace_root.display().to_string() == workspace_root
                });
            if known {
                found = Some(row.get::<_, String>(0)?);
                break;
            }
        }
        drop(rows);
        drop(statement);
        let Some(id) = found else {
            return Ok(false);
        };
        connection.execute(
            "UPDATE projects SET unlisted_at = ?1 WHERE id = ?2",
            params![(!listed).then(|| now.unix_timestamp()), id],
        )?;
        Ok(true)
    }

    /// Removes a provider from this project, with the limits that were set for it. When
    /// it was the selected one, the first of the others takes its place. The last one
    /// stays, since a project needs a provider.
    pub fn remove_provider_profile(
        &self,
        project_id: ProjectId,
        profile_id: &str,
    ) -> Result<Vec<ProviderProfile>, StoreError> {
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction()?;
        let project = project_id.to_string();
        let selected = transaction
            .query_row(
                "SELECT selected FROM provider_profiles WHERE project_id = ?1 AND profile_id = ?2",
                params![project, profile_id],
                |row| row.get::<_, bool>(0),
            )
            .optional()?;
        let Some(selected) = selected else {
            return Err(StoreError::InvalidRecord(
                "provider profile does not belong to the current project".into(),
            ));
        };
        for table in [
            "provider_profiles",
            "model_budgets",
            "provider_spend_limits",
        ] {
            transaction.execute(
                &format!("DELETE FROM {table} WHERE project_id = ?1 AND profile_id = ?2"),
                params![project, profile_id],
            )?;
        }
        let mut profiles = load_provider_profiles(&transaction, project_id)?;
        let Some(first) = profiles.first_mut() else {
            // Dropping the transaction puts it back.
            return Err(StoreError::InvalidRecord(
                "the last provider cannot be removed".into(),
            ));
        };
        if selected {
            transaction.execute(
                "UPDATE provider_profiles SET selected = 1 WHERE project_id = ?1 AND profile_id = ?2",
                params![project, first.id],
            )?;
            first.selected = true;
        }
        transaction.commit()?;
        Ok(profiles)
    }

    /// Whether any project still has this provider, so its key is still needed.
    pub fn provider_is_used(&self, profile_id: &str) -> Result<bool, StoreError> {
        Ok(self.reader()?.query_row(
            "SELECT EXISTS(SELECT 1 FROM provider_profiles WHERE profile_id = ?1)",
            [profile_id],
            |row| row.get(0),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        ConversationMessage, ConversationMessageStatus, ConversationRole, ProviderKind, RunId,
    };

    use super::*;

    fn profile(id: &str, selected: bool) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            label: id.to_uppercase(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: format!("https://{id}.example.test/v1/"),
            model: "model".into(),
            selected,
        }
    }

    #[test]
    fn a_project_leaves_the_list_and_comes_back_when_it_is_opened() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = Store::open_in_memory().unwrap();
        let current = store
            .resolve_workspace(one.path())
            .unwrap()
            .snapshot
            .project;
        let other = store
            .resolve_workspace(two.path())
            .unwrap()
            .snapshot
            .project;
        let names = || -> Vec<String> {
            let list = store.projects_overview(current.id).unwrap();
            list.into_iter().map(|one| one.workspace_root).collect()
        };
        let folder = other.workspace_root.display().to_string();
        let now = time::OffsetDateTime::now_utc();
        assert!(names().contains(&folder));
        assert!(store.set_project_listed(&folder, false, now).unwrap());
        assert!(!names().contains(&folder));
        assert_eq!(names().len(), 1);
        assert!(!store.set_project_listed("nowhere", false, now).unwrap());

        // Nothing of it is gone.
        let again = store.resolve_workspace(two.path()).unwrap().snapshot;
        assert_eq!(again.project.id, other.id);
        assert!(names().contains(&folder));

        store.set_project_listed(&folder, false, now).unwrap();
        store.set_project_listed(&folder, true, now).unwrap();
        assert!(names().contains(&folder));

        // The one that is open always shows.
        let folder = current.workspace_root.display().to_string();
        store.set_project_listed(&folder, false, now).unwrap();
        assert!(names().contains(&folder));
    }

    #[test]
    fn chats_are_listed_with_their_folder_unless_nothing_stands_in_them() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let store = Store::open_in_memory().unwrap();
        let current = store.resolve_workspace(one.path()).unwrap();
        let current = current.snapshot.project;
        let resolved = store.resolve_workspace(two.path()).unwrap();
        let (key, other) = (resolved.workspace_key, resolved.snapshot.project);
        let chat = |project: ProjectId, title: &str, written: bool| {
            let chat = store.create_session(project, title).unwrap().id;
            if written {
                let message = ConversationMessage {
                    id: RunId::new_v4(),
                    project_id: project,
                    session_id: chat,
                    run_id: RunId::new_v4(),
                    role: ConversationRole::User,
                    text: "Hello".into(),
                    reasoning: String::new(),
                    usage: None,
                    profile_id: String::new(),
                    model: String::new(),
                    status: ConversationMessageStatus::Complete,
                    created_at: time::OffsetDateTime::now_utc(),
                };
                store.append_conversation_message(&message).unwrap();
            }
            chat
        };
        chat(current.id, "Here", true);
        chat(other.id, "There", true);
        let away = chat(other.id, "Put away", true);
        chat(other.id, "Empty", false);
        store
            .set_session_archived_with_event(&key, other.id, away, true)
            .unwrap();
        let listed = || -> Vec<(String, Vec<String>)> {
            let all = store.project_chats(current.id, 40).unwrap();
            all.into_iter()
                .map(|folder| {
                    let titles = folder.chats.into_iter().map(|chat| chat.title);
                    (folder.workspace_root, titles.collect())
                })
                .collect()
        };
        let folder = |project: &argentum_domain::Project, chats: &[&str]| {
            let titles = chats.iter().map(|title| (*title).to_owned());
            let root = project.workspace_root.display().to_string();
            (root, titles.collect::<Vec<_>>())
        };
        let (here, there) = (folder(&current, &["Here"]), folder(&other, &["There"]));
        let list = listed();
        assert_eq!(list.len(), 2);
        assert!(list.contains(&here) && list.contains(&there));

        // A folder that was taken off the list takes its chats along.
        let now = time::OffsetDateTime::now_utc();
        store.set_project_listed(&there.0, false, now).unwrap();
        assert_eq!(listed(), [here]);
    }

    #[test]
    fn a_removed_provider_takes_its_limits_along_and_another_is_selected() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let project = store
            .resolve_workspace(directory.path())
            .unwrap()
            .snapshot
            .project
            .id;
        store
            .save_provider_profile(project, &profile("one", false))
            .unwrap();
        store
            .save_provider_profile(project, &profile("two", true))
            .unwrap();
        store
            .set_provider_spend_limit(project, "two", Some(1_000))
            .unwrap();
        let before = store.provider_profiles(project).unwrap().len();

        let left = store.remove_provider_profile(project, "two").unwrap();
        assert_eq!(left.len(), before - 1);
        assert_eq!(left.iter().filter(|one| one.selected).count(), 1);
        assert_eq!(store.provider_profiles(project).unwrap(), left);
        assert!(!store.provider_is_used("two").unwrap());
        assert!(store
            .provider_usage(project)
            .unwrap()
            .iter()
            .all(|row| row.profile_id != "two"));
        assert!(store.remove_provider_profile(project, "two").is_err());

        for one in &left[1..] {
            store.remove_provider_profile(project, &one.id).unwrap();
        }
        assert!(store.remove_provider_profile(project, &left[0].id).is_err());
        assert_eq!(store.provider_profiles(project).unwrap().len(), 1);
    }
}
