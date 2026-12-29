// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which chats work in a worktree of their own, and what is needed to find it again.

use std::path::{Path, PathBuf};

use argentum_domain::{ProjectId, SessionId};
use rusqlite::{params, Connection, OptionalExtension, Row};

use super::{Store, StoreError};

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    // A chat without a row works in the folder of the project.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_worktrees (
            session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            starts_from TEXT,
            top TEXT,
            inside TEXT NOT NULL DEFAULT '',
            branch TEXT,
            base TEXT,
            brought_before TEXT,
            brought_after TEXT,
            brought_base TEXT,
            CHECK((top IS NULL) = (branch IS NULL) AND (top IS NULL) = (base IS NULL)),
            CHECK((brought_before IS NULL) = (brought_after IS NULL)),
            CHECK((brought_before IS NULL) = (brought_base IS NULL))
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS worktree_choices (
            project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
            always INTEGER NOT NULL CHECK(always IN (0, 1))
        ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// What is kept about the worktree of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredWorktree {
    pub session: SessionId,
    pub title: String,
    /// The chat whose files it starts with, instead of those of the project.
    pub starts_from: Option<SessionId>,
    /// Nothing until it is made.
    pub made: Option<StoredPlace>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPlace {
    /// The whole checkout.
    pub top: PathBuf,
    /// The project's folder in it. Empty where that is the same.
    pub inside: String,
    pub branch: String,
    /// The commit that the project has seen last. What changed since then is new to it.
    pub base: String,
    pub brought: Option<StoredBrought>,
}

/// How the last changes are taken out of the project again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBrought {
    pub before: String,
    pub after: String,
    /// The base from before.
    pub base: String,
}

impl StoredPlace {
    /// The folder the chat works in.
    pub fn folder(&self) -> PathBuf {
        if self.inside.is_empty() {
            self.top.clone()
        } else {
            self.top.join(&self.inside)
        }
    }

    pub fn is_away(&self) -> bool {
        !self.top.join(".git").is_file()
    }
}

const COLUMNS: &str = "session_id, starts_from, top, inside, branch, base,
    brought_before, brought_after, brought_base,
    (SELECT title FROM sessions WHERE id = session_id)";

type Texts = [Option<String>; 10];

fn read(row: &Row<'_>) -> rusqlite::Result<Texts> {
    let mut all = Texts::default();
    for (place, text) in all.iter_mut().enumerate() {
        *text = row.get(place)?;
    }
    Ok(all)
}

fn worktree(texts: Texts) -> Result<StoredWorktree, StoreError> {
    let invalid = || StoreError::InvalidRecord("the worktree of a chat is invalid".into());
    let id = |text: String| text.parse().map_err(|_| invalid());
    let [session, starts_from, top, inside, branch, base, before, after, was, title] = texts;
    let brought = match (before, after, was) {
        (Some(before), Some(after), Some(base)) => Some(StoredBrought {
            before,
            after,
            base,
        }),
        _ => None,
    };
    let made = match (top, branch, base) {
        (Some(top), Some(branch), Some(base)) => Some(StoredPlace {
            top: top.into(),
            inside: inside.unwrap_or_default(),
            branch,
            base,
            brought,
        }),
        _ => None,
    };
    Ok(StoredWorktree {
        session: id(session.ok_or_else(invalid)?)?,
        title: title.unwrap_or_default(),
        starts_from: starts_from.map(id).transpose()?,
        made,
    })
}

fn path_text(path: &Path) -> Result<&str, StoreError> {
    path.to_str().ok_or_else(|| {
        StoreError::InvalidRecord("the folder has a name that cannot be stored".into())
    })
}

impl Store {
    /// The chats of a project that work in a worktree.
    pub fn session_worktrees(&self, project: ProjectId) -> Result<Vec<StoredWorktree>, StoreError> {
        let reader = self.reader()?;
        let mut statement = reader.prepare(&format!(
            "SELECT {COLUMNS} FROM session_worktrees WHERE project_id = ?1 ORDER BY session_id"
        ))?;
        let rows = statement.query_map([project.to_string()], read)?;
        rows.map(|row| worktree(row?)).collect()
    }

    pub fn session_worktree(
        &self,
        project: ProjectId,
        session: SessionId,
    ) -> Result<Option<StoredWorktree>, StoreError> {
        let stored = self
            .reader()?
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM session_worktrees
                     WHERE session_id = ?1 AND project_id = ?2"
                ),
                params![session.to_string(), project.to_string()],
                read,
            )
            .optional()?;
        stored.map(worktree).transpose()
    }

    /// Gives a chat a worktree with its first message, or takes that back. A chat that
    /// began keeps where it works, since its changes are there.
    pub fn want_session_worktree(
        &self,
        project: ProjectId,
        session: SessionId,
        starts_from: Option<SessionId>,
        on: bool,
    ) -> Result<bool, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let (session, project) = (session.to_string(), project.to_string());
        let known = connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_messages m WHERE m.session_id = s.id),
                        EXISTS(SELECT 1 FROM session_worktrees w
                               WHERE w.session_id = s.id AND w.top IS NOT NULL)
                 FROM sessions s WHERE s.id = ?1 AND s.project_id = ?2",
                params![session, project],
                |row| Ok((row.get::<_, bool>(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?;
        let (began, made) = known.ok_or_else(|| {
            StoreError::InvalidRecord("this chat is not in the open project".into())
        })?;
        // One that goes on from another chat has messages from the start. A chat whose
        // worktree could not be made may still work in the project.
        if if on {
            began && starts_from.is_none()
        } else {
            made
        } {
            return Err(StoreError::InvalidRecord(
                "a chat keeps the place where it began".into(),
            ));
        }
        let changed = if on {
            connection.execute(
                "INSERT INTO session_worktrees (session_id, project_id, starts_from)
                 VALUES (?1, ?2, ?3) ON CONFLICT(session_id) DO NOTHING",
                params![session, project, starts_from.map(|from| from.to_string())],
            )?
        } else {
            connection.execute(
                "DELETE FROM session_worktrees WHERE session_id = ?1 AND top IS NULL",
                params![session],
            )?
        };
        Ok(changed > 0)
    }

    /// Keeps where the worktree of a chat is, and all that belongs to it.
    pub fn save_session_worktree(
        &self,
        session: SessionId,
        place: &StoredPlace,
    ) -> Result<(), StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let brought = place.brought.as_ref();
        let changed = connection.execute(
            "UPDATE session_worktrees SET top = ?2, inside = ?3, branch = ?4, base = ?5,
                 brought_before = ?6, brought_after = ?7, brought_base = ?8
             WHERE session_id = ?1",
            params![
                session.to_string(),
                path_text(&place.top)?,
                place.inside,
                place.branch,
                place.base,
                brought.map(|brought| &brought.before),
                brought.map(|brought| &brought.after),
                brought.map(|brought| &brought.base),
            ],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidRecord(
                "this chat has no worktree".into(),
            ));
        }
        Ok(())
    }

    /// Whether new chats of a project get a worktree by themselves.
    pub fn worktrees_always(&self, project: ProjectId) -> Result<bool, StoreError> {
        let always = self
            .reader()?
            .query_row(
                "SELECT always FROM worktree_choices WHERE project_id = ?1",
                [project.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(always.unwrap_or(false))
    }

    pub fn set_worktrees_always(&self, project: ProjectId, on: bool) -> Result<(), StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "INSERT INTO worktree_choices (project_id, always) VALUES (?1, ?2)
             ON CONFLICT(project_id) DO UPDATE SET always = ?2",
            params![project.to_string(), on],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        now, ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId, RunId,
    };

    use super::*;

    fn opened() -> (tempfile::TempDir, Store, ProjectId, SessionId) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap().snapshot;
        let session = opened.active_session_id.unwrap();
        (folder, store, opened.project.id, session)
    }

    fn place(top: &Path) -> StoredPlace {
        StoredPlace {
            top: top.to_path_buf(),
            inside: String::new(),
            branch: "argentum/calm-cobalt".into(),
            base: "a".repeat(40),
            brought: None,
        }
    }

    fn say_something(store: &Store, project: ProjectId, session: SessionId) {
        store
            .append_conversation_message(&ConversationMessage {
                id: MessageId::new_v4(),
                project_id: project,
                session_id: session,
                run_id: RunId::new_v4(),
                role: ConversationRole::User,
                text: "Go".into(),
                reasoning: String::new(),
                usage: None,
                profile_id: String::new(),
                model: String::new(),
                status: ConversationMessageStatus::Complete,
                created_at: now(),
            })
            .unwrap();
    }

    #[test]
    fn a_chat_gets_a_worktree_before_its_first_message_only() {
        let (folder, store, project, session) = opened();
        assert_eq!(store.session_worktree(project, session).unwrap(), None);
        assert!(store
            .want_session_worktree(project, session, None, true)
            .unwrap());
        // Once more changes nothing, and it can be taken back.
        assert!(!store
            .want_session_worktree(project, session, None, true)
            .unwrap());
        assert!(store
            .want_session_worktree(project, session, None, false)
            .unwrap());
        assert!(store.session_worktrees(project).unwrap().is_empty());
        store
            .want_session_worktree(project, session, None, true)
            .unwrap();

        let made = place(folder.path());
        store.save_session_worktree(session, &made).unwrap();
        let stored = store.session_worktree(project, session).unwrap().unwrap();
        assert_eq!(stored.made.as_ref(), Some(&made));
        assert!(made.is_away(), "no Git file is there");
        assert_eq!(store.session_worktrees(project).unwrap(), [stored]);
        // One that is made stays, whatever is asked for.
        let late = store.want_session_worktree(project, session, None, false);
        assert!(late.unwrap_err().to_string().contains("keeps the place"));

        say_something(&store, project, session);
        let late = store.want_session_worktree(project, session, None, false);
        assert!(late.unwrap_err().to_string().contains("keeps the place"));
    }

    #[test]
    fn a_chat_whose_worktree_could_not_be_made_may_work_in_the_project() {
        let (_folder, store, project, session) = opened();
        let wants = |on| store.want_session_worktree(project, session, None, on);
        assert!(wants(true).unwrap());
        say_something(&store, project, session);
        assert!(wants(false).unwrap());
        // It began, so it stays there from now on.
        let late = wants(true).unwrap_err();
        assert!(late.to_string().contains("keeps the place"));
        assert_eq!(store.session_worktree(project, session).unwrap(), None);
    }

    #[test]
    fn what_was_brought_is_kept_and_forgotten_again() {
        let (folder, store, project, session) = opened();
        let nowhere = store.save_session_worktree(session, &place(folder.path()));
        assert!(nowhere.is_err(), "the chat has none");
        store
            .want_session_worktree(project, session, Some(session), true)
            .unwrap();
        let mut made = place(folder.path());
        made.inside = "apps/one".into();
        made.brought = Some(StoredBrought {
            before: "c".repeat(40),
            after: "d".repeat(40),
            base: "e".repeat(40),
        });
        store.save_session_worktree(session, &made).unwrap();
        let stored = store.session_worktree(project, session).unwrap().unwrap();
        assert_eq!(stored.starts_from, Some(session));
        assert_eq!(stored.made.as_ref(), Some(&made));
        assert!(made.folder().ends_with("apps/one"));
        made.brought = None;
        store.save_session_worktree(session, &made).unwrap();
        let stored = store.session_worktree(project, session).unwrap().unwrap();
        assert_eq!(stored.made, Some(made));
    }

    #[test]
    fn new_chats_get_one_only_where_the_owner_wants_that() {
        let (_folder, store, project, _) = opened();
        assert!(!store.worktrees_always(project).unwrap());
        store.set_worktrees_always(project, true).unwrap();
        assert!(store.worktrees_always(project).unwrap());
        store.set_worktrees_always(project, false).unwrap();
        assert!(!store.worktrees_always(project).unwrap());
    }
}
