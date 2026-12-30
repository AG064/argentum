// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::path::PathBuf;

use argentum_domain::{
    MessageId, ProjectId, RunId, Session, SessionForkCutoff, SessionForkPreview,
    SessionForkSnapshot, SessionForkSource, SessionId, MAX_SESSION_FORK_MESSAGES,
    MAX_SESSION_FORK_METADATA_BYTES, MAX_SESSION_FORK_SOURCES, SESSION_FORK_WARNING,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

use super::{
    append_event_on, insert_session, new_session_record,
    run_places::{for_model, in_chat},
    validate_session_title, Store, StoreError,
};

pub const SESSION_FORK_VERSION: u16 = 1;

#[derive(Debug, Clone)]
pub struct SessionForkPlan {
    pub project_id: ProjectId,
    pub source_session_id: SessionId,
    pub source_title: String,
    pub destination_title: String,
    pub cutoff: SessionForkCutoff,
    pub sources: Vec<SessionForkSource>,
    pub source_message_ids: Vec<MessageId>,
    pub omitted_older_sources: u64,
}

impl SessionForkPlan {
    pub fn preview(&self, workspace: PathBuf) -> SessionForkPreview {
        SessionForkPreview {
            project_id: self.project_id,
            source_session_id: self.source_session_id,
            source_title: self.source_title.clone(),
            destination_title: self.destination_title.clone(),
            workspace,
            cutoff: self.cutoff.clone(),
            omitted_older_sources: self.omitted_older_sources,
            warning: SESSION_FORK_WARNING.to_owned(),
        }
    }
}

impl Store {
    pub fn session_fork_plan(
        &self,
        project_id: ProjectId,
        source_session_id: SessionId,
        title: &str,
        through: Option<RunId>,
    ) -> Result<SessionForkPlan, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        build_session_fork_plan_on(&connection, project_id, source_session_id, title, through)
    }

    pub fn create_session_fork_with_event(
        &self,
        workspace_key: &str,
        project_id: ProjectId,
        source_session_id: SessionId,
        title: &str,
        expected_last_message_id: Option<MessageId>,
        through: Option<RunId>,
    ) -> Result<(Session, SessionForkSnapshot), StoreError> {
        if workspace_key.is_empty() || workspace_key.len() > 32 * 1024 {
            return Err(StoreError::InvalidRecord(
                "invalid fork workspace identity".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (session, snapshot) = create_session_fork_on(
            &transaction,
            workspace_key,
            project_id,
            source_session_id,
            title,
            expected_last_message_id,
            through,
        )?;
        transaction.commit()?;
        Ok((session, snapshot))
    }

    pub fn session_fork_snapshot(
        &self,
        project_id: ProjectId,
        child_session_id: SessionId,
    ) -> Result<Option<SessionForkSnapshot>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        load_session_fork_on(&connection, project_id, child_session_id)
    }
}

pub(crate) fn create_session_fork_on(
    connection: &Connection,
    workspace_key: &str,
    project_id: ProjectId,
    source_session_id: SessionId,
    title: &str,
    expected_last_message_id: Option<MessageId>,
    through: Option<RunId>,
) -> Result<(Session, SessionForkSnapshot), StoreError> {
    let plan =
        build_session_fork_plan_on(connection, project_id, source_session_id, title, through)?;
    if expected_last_message_id.is_some_and(|expected| expected != plan.cutoff.last_message_id) {
        return Err(StoreError::InvalidRecord(
            "fork source changed after preview; review the latest settled cutoff again".into(),
        ));
    }
    let session = new_session_record(project_id, title);
    let snapshot = SessionForkSnapshot {
        version: SESSION_FORK_VERSION,
        project_id,
        child_session_id: session.id,
        source_session_id,
        source_title_at_fork: plan.source_title,
        destination_title: plan.destination_title,
        cutoff: plan.cutoff,
        sources: plan.sources,
        source_message_ids: plan.source_message_ids,
        omitted_older_sources: plan.omitted_older_sources,
        created_at: session.created_at,
    };
    let payload = serde_json::to_string(&snapshot)?;
    if payload.len() > MAX_SESSION_FORK_METADATA_BYTES {
        return Err(StoreError::InvalidRecord(
            "fork lineage metadata exceeds its configured capacity".into(),
        ));
    }
    insert_session(connection, &session)?;
    connection.execute(
        "INSERT INTO session_forks (
            child_session_id, project_id, source_session_id, created_at, payload
         ) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            session.id.to_string(),
            project_id.to_string(),
            source_session_id.to_string(),
            snapshot.created_at.unix_timestamp(),
            payload,
        ],
    )?;
    append_event_on(
        connection,
        Some(workspace_key),
        Some(project_id),
        Some(session.id),
        None,
        &argentum_domain::AppEvent::SessionForked(snapshot.brief()),
    )?;
    Ok((session, snapshot))
}

pub(crate) fn migrate(connection: &Connection) -> Result<(), StoreError> {
    const TABLE: &str = "CREATE TABLE IF NOT EXISTS session_forks (
            child_session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            source_session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE RESTRICT,
            created_at INTEGER NOT NULL,
            payload TEXT NOT NULL CHECK(length(CAST(payload AS BLOB)) <= 1048576),
            CHECK(child_session_id <> source_session_id)
        );
        CREATE INDEX IF NOT EXISTS idx_session_forks_source
            ON session_forks(project_id, source_session_id, created_at);";
    // Through 0.1.10 the names of the messages of a long session did not fit.
    let is_small: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master
                       WHERE type = 'table' AND name = 'session_forks' AND sql LIKE '%<= 65536%')",
        [],
        |row| row.get(0),
    )?;
    if is_small {
        connection.execute_batch(&format!(
            "ALTER TABLE session_forks RENAME TO session_forks_small;
             DROP INDEX IF EXISTS idx_session_forks_source;
             {TABLE}
             INSERT INTO session_forks (
                 child_session_id, project_id, source_session_id, created_at, payload
             ) SELECT child_session_id, project_id, source_session_id, created_at, payload
               FROM session_forks_small;
             DROP TABLE session_forks_small;"
        ))?;
    } else {
        connection.execute_batch(TABLE)?;
    }
    Ok(())
}

/// Whether something in the session still works, waits, or was not finished writing.
pub(crate) fn is_busy_on(
    connection: &Connection,
    project_id: ProjectId,
    session_id: SessionId,
) -> Result<bool, StoreError> {
    Ok(connection.query_row(
        "SELECT
            EXISTS(SELECT 1 FROM runtime_run_ownership
                   WHERE project_id = ?1 AND session_id = ?2 AND state = 'active')
            OR EXISTS(SELECT 1 FROM command_identities
                      WHERE project_id = ?1 AND session_id = ?2
                        -- These wait for each other already.
                        AND command_kind NOT IN (
                            'set_session_title', 'set_session_pinned', 'set_session_archived',
                            'select_session', 'go_back', 'bring_back', 'keep_from_model')
                        AND state IN ('accepted', 'executing'))
            OR EXISTS(SELECT 1 FROM goal_invocations
                      WHERE project_id = ?1 AND session_id = ?2 AND state = 'active')
            OR EXISTS(SELECT 1 FROM change_operations
                      WHERE project_id = ?1 AND session_id = ?2 AND state = 'prepared')",
        params![project_id.to_string(), session_id.to_string()],
        |row| row.get(0),
    )?)
}

/// What a fork goes on from: the newest part of what the model reads in the source,
/// through one run or through the last. A source that is a fork itself passes on
/// what it goes on from.
fn build_session_fork_plan_on(
    connection: &Connection,
    project_id: ProjectId,
    source_session_id: SessionId,
    title: &str,
    through: Option<RunId>,
) -> Result<SessionForkPlan, StoreError> {
    validate_session_title(title)?;
    let source = connection
        .query_row(
            "SELECT title, archived_at IS NOT NULL
             FROM sessions WHERE id = ?1 AND project_id = ?2",
            params![source_session_id.to_string(), project_id.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, bool>(1)?)),
        )
        .optional()?
        .ok_or_else(|| {
            StoreError::InvalidRecord("fork source does not belong to the current project".into())
        })?;
    if source.1 {
        return Err(StoreError::InvalidRecord(
            "archived fork sources must be unarchived first".into(),
        ));
    }
    if is_busy_on(connection, project_id, source_session_id)? {
        return Err(StoreError::InvalidRecord(
            "cannot fork a session with admitted, unresolved, or pending work".into(),
        ));
    }

    let mut messages: Vec<(MessageId, String)> = Vec::new();
    let mut sources = Vec::new();
    let mut omitted = 0;
    if let Some(parent) = load_session_fork_on(connection, project_id, source_session_id)? {
        let mut run_of = connection.prepare(
            "SELECT run_id FROM conversation_messages WHERE id = ?1 AND project_id = ?2",
        )?;
        for id in &parent.source_message_ids {
            let run = run_of
                .query_row(params![id.to_string(), project_id.to_string()], |row| {
                    row.get(0)
                })
                .optional()?;
            messages.extend(run.map(|run| (*id, run)));
        }
        omitted = parent.omitted_older_sources;
        sources = parent
            .sources
            .into_iter()
            .map(|source| pass_on(source, parent.source_session_id))
            .collect();
    }
    // Everything a run did goes along with its message.
    let end = through.and_then(|run| {
        let run = run.to_string();
        messages.iter().rposition(|(_, known)| *known == run)
    });
    let last_row = match (through, end) {
        (None, _) => i64::MAX,
        (Some(_), Some(end)) => {
            messages.truncate(end + 1);
            sources.retain(|source| match source {
                SessionForkSource::ContextGroup { run_id, .. } => {
                    let run = run_id.to_string();
                    messages.iter().any(|(_, known)| *known == run)
                }
                SessionForkSource::LegacyMessage { message_id, .. } => {
                    messages.iter().any(|(known, _)| known == message_id)
                }
            });
            i64::MIN
        }
        (Some(run), None) => connection
            .query_row(
                concat!(
                    "SELECT MAX(m.rowid) FROM conversation_messages m
                     WHERE m.run_id = ?1 AND m.session_id = ?2 AND m.project_id = ?3 AND",
                    in_chat!("m.run_id")
                ),
                params![
                    run.to_string(),
                    source_session_id.to_string(),
                    project_id.to_string()
                ],
                |row| row.get::<_, Option<i64>>(0),
            )?
            .ok_or_else(|| {
                StoreError::InvalidRecord("that message is not in the fork source".into())
            })?,
    };

    let mut statement = connection.prepare(concat!(
        "SELECT m.id, m.run_id FROM conversation_messages m
         WHERE m.project_id = ?1 AND m.session_id = ?2 AND m.rowid <= ?3 AND",
        for_model!("m.run_id"),
        "ORDER BY m.created_at DESC, m.rowid DESC
         LIMIT ?4"
    ))?;
    let rows = statement.query_map(
        params![
            project_id.to_string(),
            source_session_id.to_string(),
            last_row,
            MAX_SESSION_FORK_MESSAGES as i64
        ],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
    )?;
    let mut own = Vec::new();
    for row in rows {
        let (id, run) = row?;
        let id = id.parse().map_err(|_| {
            StoreError::InvalidRecord("fork source message identity is invalid".into())
        })?;
        own.push((id, run));
    }
    messages.extend(own.into_iter().rev());
    if messages.is_empty() {
        return Err(StoreError::InvalidRecord(
            "the source conversation is empty; use a new session instead".into(),
        ));
    }
    messages.drain(..messages.len().saturating_sub(MAX_SESSION_FORK_MESSAGES));

    // A run whose steps were not all stored is no source of a request either.
    let own_sources = concat!(
        "SELECT c.rowid AS source_order, g.ordinal AS ordinal, 'group' AS kind,
            r.run_id AS source_id
        FROM context_runs r
        JOIN context_groups g ON g.run_id = r.run_id
        JOIN conversation_messages c ON c.id = r.user_message_id
        WHERE r.project_id = ?1 AND r.session_id = ?2 AND c.rowid <= ?3
          AND r.next_ordinal = (SELECT COUNT(*) FROM context_groups x WHERE x.run_id = r.run_id)
          AND r.next_ordinal = (SELECT COALESCE(MAX(ordinal) + 1, 0) FROM context_groups x
                                WHERE x.run_id = r.run_id) AND",
        for_model!("r.run_id"),
        "UNION ALL
        SELECT c.rowid, 0, 'legacy', c.id
        FROM conversation_messages c
        WHERE c.project_id = ?1 AND c.session_id = ?2 AND c.rowid <= ?3
          AND NOT EXISTS(SELECT 1 FROM context_runs r WHERE r.run_id = c.run_id) AND",
        for_model!("c.run_id")
    );
    let count: u64 = connection.query_row(
        &format!("SELECT COUNT(*) FROM ({own_sources})"),
        params![
            project_id.to_string(),
            source_session_id.to_string(),
            last_row
        ],
        |row| row.get(0),
    )?;
    let mut statement = connection.prepare(&format!(
        "SELECT ordinal, kind, source_id FROM ({own_sources})
         ORDER BY source_order DESC, ordinal DESC LIMIT ?4"
    ))?;
    let rows = statement.query_map(
        params![
            project_id.to_string(),
            source_session_id.to_string(),
            last_row,
            MAX_SESSION_FORK_SOURCES as i64
        ],
        |row| {
            Ok((
                row.get::<_, u32>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        },
    )?;
    let mut own = Vec::new();
    for row in rows {
        let (ordinal, kind, source_id) = row?;
        own.push(if kind == "group" {
            SessionForkSource::ContextGroup {
                run_id: source_id.parse().map_err(|_| {
                    StoreError::InvalidRecord("fork context run identity is invalid".into())
                })?,
                ordinal,
                session_id: None,
            }
        } else {
            SessionForkSource::LegacyMessage {
                message_id: source_id.parse().map_err(|_| {
                    StoreError::InvalidRecord("fork legacy message identity is invalid".into())
                })?,
                session_id: None,
            }
        });
    }
    omitted += count - own.len() as u64;
    if count > own.len() as u64 {
        // What the source goes on from is older than all of this.
        omitted += sources.len() as u64;
        sources.clear();
    }
    sources.extend(own.into_iter().rev());
    let excess = sources.len().saturating_sub(MAX_SESSION_FORK_SOURCES);
    sources.drain(..excess);
    omitted += excess as u64;
    let Some(last_source) = sources.last().cloned() else {
        return Err(StoreError::InvalidRecord(
            "the source conversation has no durable context; use a new session instead".into(),
        ));
    };
    let source_message_ids: Vec<_> = messages.into_iter().map(|(id, _)| id).collect();
    let cutoff = SessionForkCutoff {
        last_message_id: *source_message_ids
            .last()
            .expect("non-empty source messages"),
        last_source,
        source_count: sources.len(),
        message_count: source_message_ids.len(),
    };
    Ok(SessionForkPlan {
        project_id,
        source_session_id,
        source_title: source.0,
        destination_title: title.to_owned(),
        cutoff,
        sources,
        source_message_ids,
        omitted_older_sources: omitted,
    })
}

/// A source of a fork, for a fork of that fork.
fn pass_on(source: SessionForkSource, forked: SessionId) -> SessionForkSource {
    let written_in = Some(source.session(forked));
    match source {
        SessionForkSource::ContextGroup {
            run_id, ordinal, ..
        } => SessionForkSource::ContextGroup {
            run_id,
            ordinal,
            session_id: written_in,
        },
        SessionForkSource::LegacyMessage { message_id, .. } => SessionForkSource::LegacyMessage {
            message_id,
            session_id: written_in,
        },
    }
}

pub(crate) fn load_session_fork_on(
    connection: &Connection,
    project_id: ProjectId,
    child_session_id: SessionId,
) -> Result<Option<SessionForkSnapshot>, StoreError> {
    let payload = connection
        .query_row(
            "SELECT CASE WHEN length(CAST(payload AS BLOB)) <= ?3 THEN payload END
             FROM session_forks WHERE project_id = ?1 AND child_session_id = ?2",
            params![
                project_id.to_string(),
                child_session_id.to_string(),
                MAX_SESSION_FORK_METADATA_BYTES as i64
            ],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten();
    let Some(payload) = payload else {
        return Ok(None);
    };
    let snapshot: SessionForkSnapshot = serde_json::from_str(&payload)?;
    if snapshot.version != SESSION_FORK_VERSION
        || snapshot.project_id != project_id
        || snapshot.child_session_id != child_session_id
        || snapshot.sources.len() > MAX_SESSION_FORK_SOURCES
        || snapshot.source_message_ids.len() > MAX_SESSION_FORK_MESSAGES
        || snapshot.sources.len() != snapshot.cutoff.source_count
        || snapshot.source_message_ids.len() != snapshot.cutoff.message_count
    {
        return Err(StoreError::InvalidRecord(
            "stored session fork lineage is invalid".into(),
        ));
    }
    Ok(Some(snapshot))
}

#[cfg(test)]
mod tests {
    use argentum_domain::working_context::{
        ContextGroup, GroupBody, Observation, ObservationState, Retention, PROJECTION_VERSION,
    };
    use argentum_domain::{now, ConversationMessage, ConversationMessageStatus, ConversationRole};

    use super::*;

    fn message(
        project_id: ProjectId,
        session_id: SessionId,
        run_id: RunId,
        role: ConversationRole,
        text: &str,
    ) -> ConversationMessage {
        ConversationMessage {
            id: MessageId::new_v4(),
            project_id,
            session_id,
            run_id,
            role,
            text: text.into(),
            reasoning: String::new(),
            usage: None,
            profile_id: if role == ConversationRole::Assistant {
                "fixture".into()
            } else {
                String::new()
            },
            model: if role == ConversationRole::Assistant {
                "fixture".into()
            } else {
                String::new()
            },
            status: ConversationMessageStatus::Complete,
            created_at: now(),
        }
    }

    fn settled_pair(
        store: &Store,
        project_id: ProjectId,
        session_id: SessionId,
        user: &str,
        assistant: &str,
    ) -> (MessageId, MessageId) {
        let run_id = RunId::new_v4();
        let user = message(project_id, session_id, run_id, ConversationRole::User, user);
        let assistant = message(
            project_id,
            session_id,
            run_id,
            ConversationRole::Assistant,
            assistant,
        );
        let ids = (user.id, assistant.id);
        store.append_conversation_message(&user).expect("user");
        store
            .append_conversation_message(&assistant)
            .expect("assistant");
        ids
    }

    #[test]
    fn fork_pins_the_settled_boundary_without_selecting_or_copying_later_messages() {
        let directory = tempfile::tempdir().expect("directory");
        let store = Store::open_in_memory().expect("store");
        let resolution = store
            .resolve_workspace(directory.path())
            .expect("workspace");
        let project_id = resolution.snapshot.project.id;
        let source_session_id = resolution.snapshot.active_session_id.expect("session");
        let (_, cutoff_message) = settled_pair(
            &store,
            project_id,
            source_session_id,
            "first user",
            "first assistant",
        );
        let preview = store
            .session_fork_plan(project_id, source_session_id, "Branch", None)
            .expect("preview");
        assert_eq!(preview.cutoff.last_message_id, cutoff_message);
        let (_, fork) = store
            .create_session_fork_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                "Branch",
                Some(cutoff_message),
                None,
            )
            .expect("fork");
        assert_eq!(
            store
                .workspace_snapshot(project_id)
                .expect("snapshot")
                .active_session_id,
            Some(source_session_id)
        );
        settled_pair(
            &store,
            project_id,
            source_session_id,
            "later user",
            "later assistant",
        );
        let child = store
            .conversation_snapshot(project_id, fork.child_session_id)
            .expect("child conversation");
        let text = child
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(text.contains("first user"));
        assert!(text.contains("first assistant"));
        assert!(!text.contains("later user"));
        assert!(!text.contains("later assistant"));
        // They stay messages of the session they were written in.
        assert!(child
            .messages
            .iter()
            .all(|message| message.session_id == source_session_id));
    }

    #[test]
    fn fork_rejects_working_archived_and_stale_sources() {
        let directory = tempfile::tempdir().expect("directory");
        let store = Store::open_in_memory().expect("store");
        let resolution = store
            .resolve_workspace(directory.path())
            .expect("workspace");
        let project_id = resolution.snapshot.project.id;
        let source_session_id = resolution.snapshot.active_session_id.expect("session");
        let run_id = RunId::new_v4();
        store
            .append_conversation_message(&message(
                project_id,
                source_session_id,
                run_id,
                ConversationRole::User,
                "pending",
            ))
            .expect("pending user");
        {
            let connection = store.connection.lock().expect("connection");
            let turn = |on: bool| connection.pragma_update(None, "foreign_keys", on);
            turn(false).expect("no checks");
            connection
                .execute(
                    "INSERT INTO runtime_run_ownership VALUES (?1, ?2, ?3, 1, 'active', 0, '{}')",
                    params![
                        run_id.to_string(),
                        project_id.to_string(),
                        source_session_id.to_string()
                    ],
                )
                .expect("a run that works");
            turn(true).expect("checks");
        }
        assert!(store
            .session_fork_plan(project_id, source_session_id, "Rejected", None)
            .unwrap_err()
            .to_string()
            .contains("unresolved"));
        assert!(store
            .go_back(project_id, source_session_id, run_id)
            .unwrap_err()
            .to_string()
            .contains("still works"));
        store
            .connection
            .lock()
            .expect("connection")
            .execute("UPDATE runtime_run_ownership SET state = 'failed'", [])
            .expect("the run ends");
        // A message whose run failed has no reply, and is passed on like any other.
        assert!(store
            .session_fork_plan(project_id, source_session_id, "Unanswered", None)
            .is_ok());
        store
            .append_conversation_message(&message(
                project_id,
                source_session_id,
                run_id,
                ConversationRole::Assistant,
                "settled",
            ))
            .expect("settled assistant");
        let plan = store
            .session_fork_plan(project_id, source_session_id, "Child", None)
            .expect("plan");
        settled_pair(
            &store,
            project_id,
            source_session_id,
            "changed",
            "changed answer",
        );
        assert!(store
            .create_session_fork_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                "Child",
                Some(plan.cutoff.last_message_id),
                None,
            )
            .unwrap_err()
            .to_string()
            .contains("changed after preview"));
        let latest = store
            .session_fork_plan(project_id, source_session_id, "Child", None)
            .expect("latest plan");
        let (_, fork) = store
            .create_session_fork_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                "Child",
                Some(latest.cutoff.last_message_id),
                None,
            )
            .expect("child");
        store
            .select_session(project_id, fork.child_session_id)
            .expect("select child");
        store
            .set_session_archived_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                true,
            )
            .expect("archive");
        assert!(store
            .session_fork_plan(project_id, source_session_id, "Archived", None)
            .unwrap_err()
            .to_string()
            .contains("unarchived"));
    }

    #[test]
    fn fork_creation_rolls_back_if_its_event_cannot_be_persisted() {
        let directory = tempfile::tempdir().expect("directory");
        let store = Store::open_in_memory().expect("store");
        let resolution = store
            .resolve_workspace(directory.path())
            .expect("workspace");
        let project_id = resolution.snapshot.project.id;
        let source_session_id = resolution.snapshot.active_session_id.expect("session");
        settled_pair(&store, project_id, source_session_id, "user", "assistant");
        let before = store.workspace_snapshot(project_id).expect("before");
        store
            .connection
            .lock()
            .expect("connection")
            .execute_batch(
                "CREATE TRIGGER fail_fork_event
                 BEFORE INSERT ON event_log
                 WHEN NEW.event_type = 'session_forked'
                 BEGIN
                     SELECT RAISE(FAIL, 'fork event rejected');
                 END;",
            )
            .expect("trigger");
        assert!(store
            .create_session_fork_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                "Must roll back",
                None,
                None,
            )
            .is_err());
        assert_eq!(store.workspace_snapshot(project_id).expect("after"), before);
    }

    #[test]
    fn fork_projects_exact_tool_groups_and_keeps_not_executed_history_historical() {
        let directory = tempfile::tempdir().expect("directory");
        let store = Store::open_in_memory().expect("store");
        let resolution = store
            .resolve_workspace(directory.path())
            .expect("workspace");
        let project_id = resolution.snapshot.project.id;
        let source_session_id = resolution.snapshot.active_session_id.expect("session");
        let task_id = argentum_domain::TaskId::new_v4();
        let run_id = RunId::new_v4();
        let user = message(
            project_id,
            source_session_id,
            run_id,
            ConversationRole::User,
            "use a tool",
        );
        store.append_conversation_message(&user).expect("user");
        for (ordinal, body) in [
            (
                0,
                GroupBody::User {
                    text: "use a tool".into(),
                },
            ),
            (
                1,
                GroupBody::Exchange {
                    text: "I will try the write".into(),
                    text_retention: Retention::Retained,
                    observations: vec![Observation {
                        provider_call_id: "call-1".into(),
                        runtime_call_id: None,
                        tool: "write_text".into(),
                        state: ObservationState::NotAttempted,
                        receipt: None,
                        change: None,
                        arguments: "{}".into(),
                        retention: Retention::MetadataOnly,
                        result: None,
                    }],
                },
            ),
            (
                2,
                GroupBody::Assistant {
                    text: "tool was not executed".into(),
                },
            ),
        ] {
            store
                .append_context_group(&ContextGroup {
                    version: PROJECTION_VERSION,
                    project_id,
                    session_id: source_session_id,
                    task_id,
                    run_id,
                    ordinal,
                    body,
                })
                .expect("context group");
        }
        store
            .append_conversation_message(&message(
                project_id,
                source_session_id,
                run_id,
                ConversationRole::Assistant,
                "tool was not executed",
            ))
            .expect("assistant");
        let plan = store
            .session_fork_plan(project_id, source_session_id, "Tool history", None)
            .expect("plan");
        let (_, fork) = store
            .create_session_fork_with_event(
                &resolution.workspace_key,
                project_id,
                source_session_id,
                "Tool history",
                Some(plan.cutoff.last_message_id),
                None,
            )
            .expect("fork");
        settled_pair(
            &store,
            project_id,
            source_session_id,
            "later parent",
            "later parent answer",
        );

        let window = store
            .context_sources(project_id, fork.child_session_id)
            .expect("fork context");
        assert_eq!(window.sources.len(), 3);
        assert!(window.sources.iter().all(|source| match source {
            crate::ContextSource::Group(group) => group.run_id == run_id,
            _ => false,
        }));
        let snapshot = store
            .conversation_snapshot(project_id, fork.child_session_id)
            .expect("fork transcript");
        let rendered = snapshot
            .messages
            .iter()
            .map(|message| message.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(rendered, "use a tool\ntool was not executed");
    }
}
