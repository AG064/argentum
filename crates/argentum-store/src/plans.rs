// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which sessions plan first, whose plan is ready, and the model that makes plans.

use argentum_domain::{
    model_tiers::ChosenModel, session_work::ChatPlan, ProjectId, RunId, SessionId,
};
use rusqlite::{params, Connection, OptionalExtension};

use super::{run_places::in_chat, Store, StoreError};

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    // A session is here only while it plans first.
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS plan_sessions (
            session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            ready_run TEXT
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS plan_models (
            project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
            profile_id TEXT NOT NULL,
            model TEXT NOT NULL
        ) WITHOUT ROWID;",
    )?;
    Ok(())
}

/// A plan that was taken back with its message is not ready any more.
pub(crate) fn chat_plan_on(
    connection: &Connection,
    session: SessionId,
) -> Result<Option<ChatPlan>, StoreError> {
    let stored: Option<Option<String>> = connection
        .query_row(
            concat!(
                "SELECT CASE WHEN",
                in_chat!("s.ready_run"),
                "THEN s.ready_run END FROM plan_sessions s WHERE s.session_id = ?1"
            ),
            [session.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    stored
        .map(|ready| {
            let ready = ready.map(|run| run.parse()).transpose();
            Ok(ChatPlan {
                ready: ready.map_err(|_| {
                    StoreError::InvalidRecord("the run of a plan is invalid".into())
                })?,
            })
        })
        .transpose()
}

impl Store {
    pub fn chat_plan(&self, session: SessionId) -> Result<Option<ChatPlan>, StoreError> {
        chat_plan_on(&*self.reader()?, session)
    }

    /// Says whether that changed anything.
    pub fn set_plan_first(
        &self,
        project: ProjectId,
        session: SessionId,
        on: bool,
    ) -> Result<bool, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let changed = if on {
            let known = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1 AND project_id = ?2)",
                params![session.to_string(), project.to_string()],
                |row| row.get::<_, bool>(0),
            )?;
            if !known {
                return Err(StoreError::InvalidRecord(
                    "this session is not in the open project".into(),
                ));
            }
            connection.execute(
                "INSERT INTO plan_sessions (session_id, project_id) VALUES (?1, ?2)
                 ON CONFLICT(session_id) DO NOTHING",
                params![session.to_string(), project.to_string()],
            )?
        } else {
            connection.execute(
                "DELETE FROM plan_sessions WHERE session_id = ?1 AND project_id = ?2",
                params![session.to_string(), project.to_string()],
            )?
        };
        Ok(changed > 0)
    }

    /// The run whose reply is the plan now, or none while a new one is made. A session
    /// that no longer plans first keeps none.
    pub fn set_plan_ready(&self, session: SessionId, run: Option<RunId>) -> Result<(), StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        connection.execute(
            "UPDATE plan_sessions SET ready_run = ?2 WHERE session_id = ?1",
            params![session.to_string(), run.map(|run| run.to_string())],
        )?;
        Ok(())
    }

    /// The model that makes plans. One that cannot be read counts as not chosen.
    pub fn plan_model(&self, project: ProjectId) -> Result<Option<ChosenModel>, StoreError> {
        let stored = self
            .reader()?
            .query_row(
                "SELECT profile_id, model FROM plan_models WHERE project_id = ?1",
                [project.to_string()],
                |row| {
                    Ok(ChosenModel {
                        profile_id: row.get(0)?,
                        model: row.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(stored.filter(|model| model.validate().is_ok()))
    }

    pub fn save_plan_model(
        &self,
        project: ProjectId,
        model: Option<&ChosenModel>,
    ) -> Result<(), StoreError> {
        if let Some(model) = model {
            model
                .validate()
                .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        }
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        match model {
            Some(model) => connection.execute(
                "INSERT INTO plan_models (project_id, profile_id, model) VALUES (?1, ?2, ?3)
                 ON CONFLICT(project_id) DO UPDATE SET profile_id = ?2, model = ?3",
                params![project.to_string(), model.profile_id, model.model],
            )?,
            None => connection.execute(
                "DELETE FROM plan_models WHERE project_id = ?1",
                [project.to_string()],
            )?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        now, ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId,
    };

    use super::*;

    #[test]
    fn a_plan_is_ready_until_it_is_taken_back_or_planning_ends() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap();
        let project = opened.snapshot.project.id;
        let session = opened.snapshot.active_session_id.unwrap();
        let shown = || store.conversation_snapshot(project, session).unwrap().plan;
        assert_eq!(shown(), None);
        // Nothing is ready in a session that does not plan.
        let run = RunId::new_v4();
        store.set_plan_ready(session, Some(run)).unwrap();
        assert_eq!(shown(), None);
        assert!(store.set_plan_first(project, session, true).unwrap());
        assert!(!store.set_plan_first(project, session, true).unwrap());
        assert_eq!(shown(), Some(ChatPlan::default()));
        for (role, text) in [
            (ConversationRole::User, "Make it fast"),
            (ConversationRole::Assistant, "1. Measure"),
        ] {
            store
                .append_conversation_message(&ConversationMessage {
                    id: MessageId::new_v4(),
                    project_id: project,
                    session_id: session,
                    run_id: run,
                    role,
                    text: text.into(),
                    reasoning: String::new(),
                    usage: None,
                    profile_id: String::new(),
                    model: String::new(),
                    status: ConversationMessageStatus::Complete,
                    created_at: now(),
                })
                .unwrap();
        }
        store.set_plan_ready(session, Some(run)).unwrap();
        assert_eq!(shown(), Some(ChatPlan { ready: Some(run) }));
        store.go_back(project, session, run).unwrap();
        assert_eq!(shown(), Some(ChatPlan::default()));
        store.bring_back(project, session).unwrap();
        assert_eq!(shown(), Some(ChatPlan { ready: Some(run) }));
        assert!(store.set_plan_first(project, session, false).unwrap());
        assert_eq!(shown(), None);
        assert!(store
            .set_plan_first(project, SessionId::new_v4(), true)
            .is_err());
    }

    #[test]
    fn the_model_for_plans_is_kept_per_project_and_checked() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let project = store
            .resolve_workspace(folder.path())
            .unwrap()
            .snapshot
            .project
            .id;
        let model = |profile: &str, model: &str| ChosenModel {
            profile_id: profile.into(),
            model: model.into(),
        };
        assert_eq!(store.plan_model(project).unwrap(), None);
        for one in [model("deepseek", "big"), model("openrouter", "a/b")] {
            store.save_plan_model(project, Some(&one)).unwrap();
            assert_eq!(store.plan_model(project).unwrap(), Some(one));
        }
        for wrong in [model("", "big"), model("deepseek", "two words")] {
            assert!(store.save_plan_model(project, Some(&wrong)).is_err());
        }
        store.save_plan_model(project, None).unwrap();
        assert_eq!(store.plan_model(project).unwrap(), None);
    }
}
