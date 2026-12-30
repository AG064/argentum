// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::working_context::{ContextGroup, GroupBody, HistoryBounds, MAX_GROUP_BYTES};
use argentum_domain::{ConversationRole, ProjectId, RunId, SessionForkSource, SessionId};
use rusqlite::{params, OptionalExtension};

use super::{Store, StoreError};

// Rebuild only the old bounded counter table, atomically, preserving its children.
// Foreign keys must be disabled before BEGIN or DROP would cascade into history.
pub(super) fn upgrade_run_limit(db: &rusqlite::Connection) -> Result<(), StoreError> {
    let schema: String = db.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='context_runs'",
        [],
        |row| row.get(0),
    )?;
    let compact = schema.split_whitespace().collect::<String>();
    // Earlier releases capped a run at 9 and then 33 groups.
    if !["next_ordinal<=9)", "next_ordinal<=33)"]
        .iter()
        .any(|old| compact.contains(old))
    {
        return Ok(());
    }
    db.execute_batch("PRAGMA foreign_keys = OFF;")?;
    let result = (|| {
        let tx = db.unchecked_transaction()?;
        tx.execute_batch("CREATE TABLE context_runs_v20 (
            run_id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            task_id TEXT NOT NULL,
            assistant_complete INTEGER NOT NULL DEFAULT 0,
            next_ordinal INTEGER NOT NULL DEFAULT 0 CHECK(next_ordinal >= 0 AND next_ordinal <= 121),
            user_message_id TEXT NOT NULL UNIQUE REFERENCES conversation_messages(id) ON DELETE CASCADE);
            INSERT INTO context_runs_v20 SELECT run_id,project_id,session_id,task_id,assistant_complete,next_ordinal,user_message_id FROM context_runs;
            DROP TABLE context_runs;
            ALTER TABLE context_runs_v20 RENAME TO context_runs;
            CREATE INDEX idx_context_runs_scope ON context_runs(project_id,session_id);")?;
        let invalid: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_foreign_key_check)",
            [],
            |r| r.get(0),
        )?;
        if invalid {
            return Err(StoreError::InvalidRecord(
                "context migration foreign key check failed".into(),
            ));
        }
        tx.commit()?;
        Ok(())
    })();
    db.execute_batch("PRAGMA foreign_keys = ON;")?;
    result
}

#[derive(Clone)]
pub enum ContextSource {
    Group(ContextGroup),
    Legacy {
        session_id: SessionId,
        message_id: argentum_domain::MessageId,
        run_id: RunId,
        role: ConversationRole,
        text: String,
        complete: bool,
    },
    /// One text for several messages, see [`super::summarized_parts`].
    Summary {
        session_id: SessionId,
        id: uuid::Uuid,
        /// The run of the last message it stands for.
        last_run: RunId,
        text: String,
    },
    Unavailable {
        reason: &'static str,
        source: String,
    },
}

impl ContextSource {
    /// The name a projection of `session` gives this source. One a fork
    /// inherited names its own session first.
    pub fn identity(&self, session: SessionId) -> String {
        let (own, name) = match self {
            Self::Group(group) => (
                group.session_id,
                format!("{}:{}:group", group.run_id, group.ordinal),
            ),
            Self::Legacy {
                session_id,
                message_id,
                role,
                ..
            } => (
                *session_id,
                format!(
                    "{message_id}:0:{}",
                    if *role == ConversationRole::User {
                        "user"
                    } else {
                        "assistant"
                    }
                ),
            ),
            Self::Summary { session_id, id, .. } => (*session_id, format!("{id}:0:part")),
            Self::Unavailable { source, .. } => return source.clone(),
        };
        if own == session {
            name
        } else {
            format!("{own}:{name}")
        }
    }
}

impl std::fmt::Debug for ContextSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Group(group) => formatter.debug_tuple("Group").field(group).finish(),
            Self::Legacy {
                session_id,
                message_id,
                run_id,
                role,
                text,
                complete,
            } => formatter
                .debug_struct("Legacy")
                .field("session_id", session_id)
                .field("message_id", message_id)
                .field("run_id", run_id)
                .field("role", role)
                .field("text_bytes", &text.len())
                .field("complete", complete)
                .finish(),
            Self::Summary {
                session_id,
                id,
                last_run,
                text,
            } => formatter
                .debug_struct("Summary")
                .field("session_id", session_id)
                .field("id", id)
                .field("last_run", last_run)
                .field("text_bytes", &text.len())
                .finish(),
            Self::Unavailable { reason, source } => formatter
                .debug_struct("Unavailable")
                .field("reason", reason)
                .field("source", source)
                .finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::working_context::{
        Observation, ObservationState, Retention, PROJECTION_VERSION,
    };
    use argentum_domain::{now, ConversationMessage, ConversationMessageStatus};
    use uuid::Uuid;

    fn start(store: &Store, root: &std::path::Path) -> ContextGroup {
        let state = store.resolve_workspace(root).unwrap().snapshot;
        let group = ContextGroup {
            version: PROJECTION_VERSION,
            project_id: state.project.id,
            session_id: state.active_session_id.unwrap(),
            task_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            ordinal: 0,
            body: GroupBody::User {
                text: "same prompt".into(),
            },
        };
        store
            .append_conversation_message(&ConversationMessage {
                id: Uuid::new_v4(),
                project_id: group.project_id,
                session_id: group.session_id,
                run_id: group.run_id,
                role: ConversationRole::User,
                text: "same prompt".into(),
                reasoning: String::new(),
                usage: None,
                profile_id: String::new(),
                model: String::new(),
                status: ConversationMessageStatus::Complete,
                created_at: now(),
            })
            .unwrap();
        group
    }

    #[test]
    fn reliability_old_counter_migration_preserves_history_and_foreign_keys() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("migration.db");
        let store = Store::open(&path).unwrap();
        let mut group = start(&store, root.path());
        store.append_context_group(&group).unwrap();
        {
            let db = store.connection.lock().unwrap();
            // Reproduce the precise prior schema in this disposable database.
            db.execute_batch("PRAGMA foreign_keys=OFF; BEGIN;
                CREATE TABLE old_context_runs (run_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,task_id TEXT NOT NULL,assistant_complete INTEGER NOT NULL DEFAULT 0,next_ordinal INTEGER NOT NULL DEFAULT 0 CHECK(next_ordinal >= 0 AND next_ordinal <= 9),user_message_id TEXT NOT NULL UNIQUE REFERENCES conversation_messages(id) ON DELETE CASCADE);
                INSERT INTO old_context_runs SELECT * FROM context_runs; DROP TABLE context_runs; ALTER TABLE old_context_runs RENAME TO context_runs;
                CREATE INDEX idx_context_runs_scope ON context_runs(project_id,session_id); PRAGMA user_version=19; COMMIT; PRAGMA foreign_keys=ON;") .unwrap();
        }
        drop(store);
        let store = Store::open(&path).unwrap();
        assert!(
            matches!(&store.context_sources(group.project_id,group.session_id).unwrap().sources[0],ContextSource::Group(g) if g==&group)
        );
        for ordinal in 1..32 {
            group.ordinal = ordinal;
            group.body = GroupBody::Exchange {
                text: "more".into(),
                text_retention: Retention::Retained,
                observations: vec![Observation {
                    provider_call_id: format!("call-{ordinal}"),
                    runtime_call_id: Some(Uuid::new_v4()),
                    tool: "read_text".into(),
                    arguments: "{}".into(),
                    retention: Retention::OmittedPolicy,
                    state: ObservationState::ResultAvailable,
                    receipt: None,
                    result: None,
                    change: None,
                }],
            };
            store.append_context_group(&group).unwrap();
        }
        group.ordinal = 32;
        group.body = GroupBody::Assistant {
            text: "finished".into(),
        };
        store.append_context_group(&group).unwrap();
        let db = store.connection.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM context_groups", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            33
        );
        assert_eq!(
            db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
    }

    #[test]
    fn reliability_33_group_migration_allows_a_120_round_run() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("migration.db");
        let store = Store::open(&path).unwrap();
        let mut group = start(&store, root.path());
        store.append_context_group(&group).unwrap();
        {
            let db = store.connection.lock().unwrap();
            // Reproduce the precise prior schema in this disposable database.
            db.execute_batch("PRAGMA foreign_keys=OFF; BEGIN;
                CREATE TABLE old_context_runs (run_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,task_id TEXT NOT NULL,assistant_complete INTEGER NOT NULL DEFAULT 0,next_ordinal INTEGER NOT NULL DEFAULT 0 CHECK(next_ordinal >= 0 AND next_ordinal <= 33),user_message_id TEXT NOT NULL UNIQUE REFERENCES conversation_messages(id) ON DELETE CASCADE);
                INSERT INTO old_context_runs SELECT * FROM context_runs; DROP TABLE context_runs; ALTER TABLE old_context_runs RENAME TO context_runs;
                CREATE INDEX idx_context_runs_scope ON context_runs(project_id,session_id); PRAGMA user_version=19; COMMIT; PRAGMA foreign_keys=ON;") .unwrap();
        }
        drop(store);
        let store = Store::open(&path).unwrap();
        assert!(
            matches!(&store.context_sources(group.project_id,group.session_id).unwrap().sources[0],ContextSource::Group(g) if g==&group)
        );
        for ordinal in 1..120 {
            group.ordinal = ordinal;
            group.body = GroupBody::Exchange {
                text: "more".into(),
                text_retention: Retention::Retained,
                observations: vec![Observation {
                    provider_call_id: format!("call-{ordinal}"),
                    runtime_call_id: Some(Uuid::new_v4()),
                    tool: "read_text".into(),
                    arguments: "{}".into(),
                    retention: Retention::OmittedPolicy,
                    state: ObservationState::ResultAvailable,
                    receipt: None,
                    result: None,
                    change: None,
                }],
            };
            store.append_context_group(&group).unwrap();
        }
        group.ordinal = 120;
        group.body = GroupBody::Assistant {
            text: "finished".into(),
        };
        store.append_context_group(&group).unwrap();
        let db = store.connection.lock().unwrap();
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM context_groups", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            121
        );
        assert_eq!(
            db.query_row("PRAGMA foreign_keys", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            db.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| r
                .get::<_, i64>(
                0
            ))
            .unwrap(),
            0
        );
    }

    #[test]
    fn groups_restart_without_legacy_overlap_or_text_deduplication() {
        let root = tempfile::tempdir().unwrap();
        let db = root.path().join("context.db");
        let store = Store::open(&db).unwrap();
        let mut group = start(&store, root.path());
        store.append_context_group(&group).unwrap();
        store.append_context_group(&group).unwrap();
        group.ordinal = 1;
        group.body = GroupBody::Exchange {
            text: String::new(),
            text_retention: Retention::Retained,
            observations: vec![Observation {
                provider_call_id: "fixture-call".into(),
                runtime_call_id: Some(Uuid::new_v4()),
                tool: "read_text".into(),
                arguments: "{}".into(),
                retention: Retention::Retained,
                state: ObservationState::ResultAvailable,
                receipt: None,
                change: None,
                result: Some("original-only-canary".into()),
            }],
        };
        store.append_context_group(&group).unwrap();
        let next = start(&store, root.path());
        store.append_context_group(&next).unwrap();
        drop(store);
        let store = Store::open(&db).unwrap();
        for _ in 0..2 {
            let window = store
                .context_sources(group.project_id, group.session_id)
                .unwrap();
            assert_eq!(window.total_sources, 3);
            assert_eq!(window.sources.len(), 3);
            assert!(window
                .sources
                .iter()
                .all(|item| matches!(item, ContextSource::Group(_))));
            assert!(matches!(&window.sources[1], ContextSource::Group(value) if value == &group));
        }
        group.ordinal = 3;
        assert!(store.append_context_group(&group).is_err());
        assert!(store
            .context_sources(Uuid::new_v4(), group.session_id)
            .is_err());
    }

    #[test]
    fn corrupt_group_is_explicitly_unavailable_and_legacy_remains_legacy() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let group = start(&store, root.path());
        assert!(matches!(
            store
                .context_sources(group.project_id, group.session_id)
                .unwrap()
                .sources[0],
            ContextSource::Legacy { .. }
        ));
        store.append_context_group(&group).unwrap();
        store
            .connection
            .lock()
            .unwrap()
            .execute("UPDATE context_groups SET payload = '{}'", [])
            .unwrap();
        assert!(matches!(
            store
                .context_sources(group.project_id, group.session_id)
                .unwrap()
                .sources[0],
            ContextSource::Unavailable {
                reason: "invalid_context_group",
                ..
            }
        ));
    }

    #[test]
    fn conflicting_source_does_not_overwrite_committed_body() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let mut group = start(&store, root.path());
        store.append_context_group(&group).unwrap();
        group.body = GroupBody::User {
            text: "different".into(),
        };
        assert!(store.append_context_group(&group).is_err());
        let window = store
            .context_sources(group.project_id, group.session_id)
            .unwrap();
        assert!(
            matches!(&window.sources[0], ContextSource::Group(value) if matches!(&value.body, GroupBody::User { text } if text == "same prompt"))
        );
    }

    #[test]
    fn context_privacy_errors_do_not_echo_corrupt_receipt_fields() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let group = start(&store, root.path());
        let call_id = Uuid::new_v4();
        store.connection.lock().unwrap().execute(
            "INSERT INTO execution_audit(id, project_id, session_id, run_id, tool_call_id, recorded_at, payload)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)",
            params![Uuid::new_v4().to_string(), group.project_id.to_string(), group.session_id.to_string(), group.run_id.to_string(), call_id.to_string(),
                "{\"outcome\":\"PRIVATE_DIAGNOSTIC_CANARY\"}"],
        ).unwrap();
        let message = store
            .context_execution_receipt(
                group.project_id,
                group.session_id,
                group.run_id,
                call_id,
                "read_text",
            )
            .unwrap_err()
            .to_string();
        assert!(!message.contains("PRIVATE_DIAGNOSTIC_CANARY"));
        store
            .connection
            .lock()
            .unwrap()
            .execute(
                "UPDATE conversation_messages SET text = 'PRIVATE_DIAGNOSTIC_CANARY'",
                [],
            )
            .unwrap();
        let sources = store
            .context_sources(group.project_id, group.session_id)
            .unwrap();
        assert!(!format!("{sources:?}").contains("PRIVATE_DIAGNOSTIC_CANARY"));
    }

    #[test]
    fn group_limit_rejection_is_atomic_and_session_deletion_cascades() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let mut group = start(&store, root.path());
        store.append_context_group(&group).unwrap();
        group.ordinal = 1;
        group.body = GroupBody::Exchange {
            text: String::new(),
            text_retention: Retention::Retained,
            observations: (0..8)
                .map(|index| Observation {
                    provider_call_id: format!("call-{index}"),
                    runtime_call_id: Some(Uuid::new_v4()),
                    tool: "read_text".into(),
                    arguments: "{}".into(),
                    retention: Retention::Retained,
                    result: Some("\"".repeat(64 * 1024)),
                    state: ObservationState::ResultAvailable,
                    receipt: None,
                    change: None,
                })
                .collect(),
        };
        assert!(
            group.validate().is_ok(),
            "individual fields fit, but serialized group does not"
        );
        assert!(store.append_context_group(&group).is_err());
        let window = store
            .context_sources(group.project_id, group.session_id)
            .unwrap();
        assert_eq!(window.total_sources, 1);
        assert_eq!(window.inconsistent_source_runs, 0);
        let connection = store.connection.lock().unwrap();
        connection
            .execute(
                "DELETE FROM sessions WHERE id = ?1",
                [group.session_id.to_string()],
            )
            .unwrap();
        for table in ["context_runs", "context_groups", "conversation_messages"] {
            assert_eq!(
                connection
                    .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                        .get::<_, u64>(0))
                    .unwrap(),
                0
            );
        }
    }

    #[test]
    fn oversized_legacy_body_is_not_allocated_and_checkpoint_loss_is_visible() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let group = start(&store, root.path());
        store
            .connection
            .lock()
            .unwrap()
            .execute(
                "UPDATE conversation_messages SET text = CAST(zeroblob(1048576) AS TEXT)",
                [],
            )
            .unwrap();
        let window = store
            .context_sources(group.project_id, group.session_id)
            .unwrap();
        assert!(matches!(
            &window.sources[0],
            ContextSource::Unavailable {
                reason: "source_body_limit",
                ..
            }
        ));
        store
            .connection
            .lock()
            .unwrap()
            .execute("UPDATE conversation_messages SET text = 'same prompt'", [])
            .unwrap();
        store.append_context_group(&group).unwrap();
        store
            .connection
            .lock()
            .unwrap()
            .execute("DELETE FROM context_groups", [])
            .unwrap();
        let window = store
            .context_sources(group.project_id, group.session_id)
            .unwrap();
        assert!(window.sources.is_empty());
        assert_eq!(window.inconsistent_source_runs, 1);
        assert_eq!(window.missing_checkpoint_groups, 1);
    }
}

/// The first and last source a summary covers, by the names a projection
/// gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoveredSpan {
    pub first: String,
    pub last: String,
}

/// Which sources after the covered ones are read when not all fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UncoveredPick {
    /// The newest, for a request to the model.
    Newest,
    /// The oldest, for the next summary.
    Oldest,
}

/// How many windows of sources the first summary of a session reaches back.
const OLDEST_PICK_WINDOWS: u64 = 4;

/// The most that is read of what a fork goes on from.
const MAX_FORK_BYTES: usize = 8 * 1024 * 1024;

/// Kind, run, status, source, task, ordinal and consistency of one source.
type SourceKey = (String, String, String, String, String, u32, bool);

#[derive(Debug, Clone)]
pub struct ContextSourceWindow {
    pub sources: Vec<ContextSource>,
    pub total_sources: u64,
    pub omitted_older: u64,
    /// How many of `sources`, from the first, the summary covers.
    pub covered: usize,
    /// Stored sources before the first one here.
    pub before: u64,
    /// Stored sources left out after the covered ones: between them and the
    /// newest, or behind the oldest picked.
    pub gap: u64,
    pub runs_without_completed_assistant: u64,
    pub first_source: Option<String>,
    pub last_source: Option<String>,
    pub inconsistent_source_runs: u64,
    pub missing_checkpoint_groups: u64,
}

impl Store {
    pub fn context_edit_reference(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        run_id: RunId,
        path: &str,
        digest: &str,
        file_change_id: Option<argentum_domain::FileChangeId>,
    ) -> Result<Option<argentum_domain::working_context::ObservedChange>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection.query_row(
            "SELECT CASE WHEN length(CAST(payload AS BLOB)) <= 16384 THEN payload END FROM file_changes
             WHERE project_id = ?1 AND session_id = ?2 AND run_id = ?3 AND relative_path = ?4 AND (?5 IS NULL OR id = ?5)
             ORDER BY revision DESC, rowid DESC LIMIT 1",
            params![project_id.to_string(), session_id.to_string(), run_id.to_string(), path, file_change_id.map(|id| id.to_string())], |row| row.get(0),
        ).optional()?;
        let Some(payload) = payload else {
            return Ok(None);
        };
        let record: argentum_domain::FileChangeRecord = serde_json::from_str(&payload)
            .map_err(|_| StoreError::InvalidRecord("invalid context change reference".into()))?;
        if record.project_id != project_id
            || record.session_id != session_id
            || record.run_id != run_id
            || record.relative_path != path
        {
            return Err(StoreError::InvalidRecord(
                "context change reference scope mismatch".into(),
            ));
        }
        let Some(after) = record.after.filter(|after| after.digest.0 == digest) else {
            return Ok(None);
        };
        Ok(Some(argentum_domain::working_context::ObservedChange {
            file_change_id: record.id,
            change_set_id: record.change_set_id,
            revision: record.revision,
            before_sha256: record.before.map(|before| before.digest),
            after_sha256: after.digest,
        }))
    }

    pub fn context_verification_reference(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        run_id: RunId,
        id: argentum_domain::VerificationId,
    ) -> Result<Option<argentum_domain::VerificationEvidence>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection.query_row(
            "SELECT CASE WHEN length(CAST(payload AS BLOB)) <= 16384 THEN payload END FROM verification_evidence
             WHERE id = ?1 AND project_id = ?2 AND session_id = ?3 AND run_id = ?4",
            params![id.to_string(), project_id.to_string(), session_id.to_string(), run_id.to_string()], |row| row.get(0),
        ).optional()?;
        let Some(payload) = payload else {
            return Ok(None);
        };
        let record: argentum_domain::VerificationEvidence = serde_json::from_str(&payload)
            .map_err(|_| {
                StoreError::InvalidRecord("invalid context verification reference".into())
            })?;
        super::validate_verification_evidence(&record)?;
        if record.id != id || record.run_id != run_id {
            return Err(StoreError::InvalidRecord(
                "context verification scope mismatch".into(),
            ));
        }
        Ok(Some(record))
    }

    pub fn context_execution_receipt(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        run_id: RunId,
        call_id: argentum_domain::ToolCallId,
        tool: &str,
    ) -> Result<Option<argentum_domain::working_context::ObservationReceipt>, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let payload: Option<String> = connection.query_row(
            "SELECT CASE WHEN length(CAST(payload AS BLOB)) <= 131072 THEN payload END
             FROM execution_audit WHERE project_id = ?1 AND session_id = ?2 AND run_id = ?3 AND tool_call_id = ?4
             ORDER BY recorded_at DESC, rowid DESC LIMIT 1",
            params![project_id.to_string(), session_id.to_string(), run_id.to_string(), call_id.to_string()],
            |row| row.get(0),
        ).optional()?;
        let Some(payload) = payload else {
            return Ok(None);
        };
        let record: argentum_domain::ExecutionAuditRecord = serde_json::from_str(&payload)
            .map_err(|_| StoreError::InvalidRecord("invalid context execution receipt".into()))?;
        super::validate_execution_audit(&record)?;
        if record.project_id != project_id
            || record.session_id != session_id
            || record.run_id != run_id
            || record.tool_call_id != call_id
            || record.tool_id != tool
        {
            return Err(StoreError::InvalidRecord(
                "context execution receipt scope mismatch".into(),
            ));
        }
        Ok(Some(argentum_domain::working_context::ObservationReceipt {
            audit_id: record.id,
            outcome: record.outcome,
            exit_code: record.exit_code,
        }))
    }

    /// Commit a whole validated group. Exact source retries are harmless;
    /// conflicting payloads for a committed identity fail without overwriting it.
    pub fn append_context_group(&self, group: &ContextGroup) -> Result<(), StoreError> {
        group
            .validate()
            .map_err(|reason| StoreError::InvalidRecord(reason.into()))?;
        let payload = serde_json::to_string(group)?;
        if payload.len() > MAX_GROUP_BYTES {
            return Err(StoreError::InvalidRecord(
                "context group exceeds byte bound".into(),
            ));
        }
        let mut connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let transaction = connection.transaction()?;
        let user_id: Option<String> = transaction
            .query_row(
                "SELECT c.id FROM conversation_messages c JOIN sessions s ON s.id = c.session_id
             WHERE c.project_id = ?1 AND c.session_id = ?2 AND c.run_id = ?3
               AND c.role = 'user' AND s.project_id = c.project_id",
                params![
                    group.project_id.to_string(),
                    group.session_id.to_string(),
                    group.run_id.to_string()
                ],
                |row| row.get(0),
            )
            .optional()?;
        let user_id = user_id.ok_or_else(|| {
            StoreError::InvalidRecord("context run has no scoped user source".into())
        })?;
        if let GroupBody::User { text } = &group.body {
            let matches_source: bool = transaction.query_row(
                "SELECT text = ?2 OR (
                        EXISTS(SELECT 1 FROM message_attachments WHERE message_id = ?1)
                        AND substr(?2, 1, length(text)) = text
                     ) FROM conversation_messages WHERE id = ?1",
                params![user_id, text],
                |row| row.get(0),
            )?;
            if !matches_source {
                return Err(StoreError::InvalidRecord(
                    "context user does not match its source".into(),
                ));
            }
            transaction.execute(
                "INSERT INTO context_runs(run_id, project_id, session_id, task_id, user_message_id)
                 VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(run_id) DO NOTHING",
                params![
                    group.run_id.to_string(),
                    group.project_id.to_string(),
                    group.session_id.to_string(),
                    group.task_id.to_string(),
                    user_id
                ],
            )?;
        }
        let bound: bool = transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM context_runs WHERE run_id = ?1 AND project_id = ?2 AND session_id = ?3 AND task_id = ?4)",
            params![group.run_id.to_string(), group.project_id.to_string(), group.session_id.to_string(), group.task_id.to_string()],
            |row| row.get(0),
        )?;
        if !bound {
            return Err(StoreError::InvalidRecord(
                "context source scope mismatch".into(),
            ));
        }
        let existing: Option<String> = transaction
            .query_row(
                "SELECT CASE WHEN length(CAST(payload AS BLOB)) <= ?3 THEN payload END
             FROM context_groups WHERE run_id = ?1 AND ordinal = ?2",
                params![
                    group.run_id.to_string(),
                    group.ordinal,
                    MAX_GROUP_BYTES as i64
                ],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(existing) = existing {
            if existing != payload {
                return Err(StoreError::InvalidRecord(
                    "conflicting context source identity".into(),
                ));
            }
        } else {
            let (next, complete): (u32, bool) = transaction.query_row(
                "SELECT next_ordinal, assistant_complete FROM context_runs WHERE run_id = ?1",
                [group.run_id.to_string()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            if next != group.ordinal || complete {
                return Err(StoreError::InvalidRecord(
                    "context group sequence gap or completed source".into(),
                ));
            }
            transaction.execute(
                "INSERT INTO context_groups(run_id, ordinal, payload) VALUES (?1, ?2, ?3)",
                params![group.run_id.to_string(), group.ordinal, payload],
            )?;
            transaction.execute(
                "UPDATE context_runs SET next_ordinal = ?2 WHERE run_id = ?1",
                params![group.run_id.to_string(), group.ordinal + 1],
            )?;
        }
        if matches!(
            group.body,
            GroupBody::Assistant { .. } | GroupBody::AssistantOmitted { .. }
        ) {
            transaction.execute(
                "UPDATE context_runs SET assistant_complete = 1 WHERE run_id = ?1",
                [group.run_id.to_string()],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Source-bounded reader shared by request construction and inspection.
    /// CASE bounds each body in SQLite before Rust allocates a String.
    pub fn context_sources(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
    ) -> Result<ContextSourceWindow, StoreError> {
        self.context_sources_before_run(project_id, session_id, None, HistoryBounds::default())
    }

    pub fn context_sources_before_run(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        exclude_run: Option<RunId>,
        bounds: HistoryBounds,
    ) -> Result<ContextSourceWindow, StoreError> {
        self.context_sources_around(
            project_id,
            session_id,
            exclude_run,
            bounds,
            None,
            UncoveredPick::Newest,
        )
    }

    /// The sources a summary covers, all of them, followed by as many of the
    /// later ones as the bounds allow. A summary can so be checked against its
    /// sources however much the session has grown since.
    pub fn context_sources_around(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        exclude_run: Option<RunId>,
        bounds: HistoryBounds,
        span: Option<&CoveredSpan>,
        pick: UncoveredPick,
    ) -> Result<ContextSourceWindow, StoreError> {
        let direct = |span: Option<(Option<&str>, &str)>| {
            self.context_sources_direct(project_id, session_id, exclude_run, bounds, span, pick)
        };
        let Some(fork) = self.session_fork_snapshot(project_id, session_id)? else {
            return direct(span.map(|span| (Some(span.first.as_str()), span.last.as_str())));
        };
        let mut inherited = self.context_sources_for_fork(&fork)?;
        let position = |name: &str| {
            inherited
                .sources
                .iter()
                .position(|source| source.identity(session_id) == name)
        };
        let first = span.and_then(|span| position(&span.first));
        let last = span.and_then(|span| position(&span.last));
        let mut child = match (span, first, last) {
            (None, ..) | (_, Some(_), Some(_)) => direct(None)?,
            (Some(span), Some(_), None) => direct(Some((None, &span.last)))?,
            (Some(span), None, _) => direct(Some((Some(&span.first), &span.last)))?,
        };
        let mut before = fork.omitted_older_sources;
        let mut covered = 0;
        let mut gap = child.gap;
        let sources = match (span, first, last) {
            (Some(_), Some(first), Some(last)) if first <= last => {
                before += first as u64;
                let mut later = inherited.sources.split_off(last + 1);
                let mut kept = inherited.sources.split_off(first);
                covered = kept.len();
                if pick == UncoveredPick::Newest && child.before > 0 {
                    // The newest sources do not reach back to the inherited
                    // ones, so those are part of what is left out.
                    gap += child.before + later.len() as u64;
                    later.clear();
                }
                kept.append(&mut later);
                kept.append(&mut child.sources);
                kept
            }
            (Some(_), Some(first), None) if child.covered > 0 => {
                before += first as u64;
                let mut kept = inherited.sources.split_off(first);
                covered = kept.len() + child.covered;
                kept.append(&mut child.sources);
                kept
            }
            (Some(_), None, _) if child.covered > 0 => {
                before += inherited.sources.len() as u64 + child.before;
                covered = child.covered;
                child.sources
            }
            _ => {
                let mut sources = inherited.sources;
                sources.append(&mut child.sources);
                let excess = sources.len().saturating_sub(bounds.sources);
                match pick {
                    UncoveredPick::Newest => {
                        sources.drain(..excess);
                        before += child.before + excess as u64;
                    }
                    UncoveredPick::Oldest => {
                        sources.truncate(sources.len() - excess);
                        gap += excess as u64;
                    }
                }
                sources
            }
        };
        let total_sources = inherited.total_sources.saturating_add(child.total_sources);
        Ok(ContextSourceWindow {
            total_sources,
            omitted_older: before.saturating_add(gap),
            covered,
            before,
            gap,
            first_source: inherited.first_source.or(child.first_source),
            last_source: child.last_source.or(inherited.last_source),
            runs_without_completed_assistant: child.runs_without_completed_assistant,
            inconsistent_source_runs: inherited
                .inconsistent_source_runs
                .saturating_add(child.inconsistent_source_runs),
            missing_checkpoint_groups: inherited
                .missing_checkpoint_groups
                .saturating_add(child.missing_checkpoint_groups),
            sources,
        })
    }

    /// The session's own sources. `span` names the first and last source a
    /// summary covers; no first name means from the session's start.
    fn context_sources_direct(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
        exclude_run: Option<RunId>,
        bounds: HistoryBounds,
        span: Option<(Option<&str>, &str)>,
        pick: UncoveredPick,
    ) -> Result<ContextSourceWindow, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        // One read snapshot, including metadata counts and selected bodies.
        let connection = connection.unchecked_transaction()?;
        let belongs: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1 AND project_id = ?2)",
            params![session_id.to_string(), project_id.to_string()],
            |row| row.get(0),
        )?;
        if !belongs {
            return Err(StoreError::InvalidRecord(
                "context session scope mismatch".into(),
            ));
        }
        let source_sql = concat!(
            "SELECT c.rowid AS source_order, g.ordinal AS ordinal, 'group' AS kind,
                CASE WHEN length(CAST(r.run_id AS BLOB)) = 36 THEN r.run_id ELSE '' END AS run_id, '' AS status,
                CASE WHEN length(CAST(r.task_id AS BLOB)) = 36 THEN r.task_id ELSE '' END AS task_id,
                CASE WHEN length(CAST(r.run_id AS BLOB)) = 36 THEN r.run_id ELSE '' END AS source_id,
                (r.next_ordinal = (SELECT COUNT(*) FROM context_groups x WHERE x.run_id = r.run_id)
                 AND r.next_ordinal = (SELECT COALESCE(MAX(ordinal) + 1, 0) FROM context_groups x WHERE x.run_id = r.run_id)) AS consistent
            FROM context_runs r JOIN context_groups g ON g.run_id = r.run_id
            JOIN conversation_messages c ON c.id = r.user_message_id
            WHERE r.project_id = ?1 AND r.session_id = ?2 AND (?3 IS NULL OR r.run_id <> ?3) AND",
            super::run_places::for_model!("r.run_id"),
            "AND",
            super::summarized_parts::not_in_part!("r.run_id"),
            "UNION ALL
            SELECT c.rowid, 0, CASE c.role WHEN 'user' THEN 'user' WHEN 'assistant' THEN 'assistant' ELSE 'invalid' END,
                CASE WHEN length(CAST(c.run_id AS BLOB)) = 36 THEN c.run_id ELSE '' END,
                CASE c.status WHEN 'complete' THEN 'complete' WHEN 'failed' THEN 'failed' WHEN 'interrupted' THEN 'interrupted' ELSE 'invalid' END,
                '', CASE WHEN length(CAST(c.id AS BLOB)) = 36 THEN c.id ELSE '' END, 1
            FROM conversation_messages c
            WHERE c.project_id = ?1 AND c.session_id = ?2 AND (?3 IS NULL OR c.run_id <> ?3)
            AND NOT EXISTS(SELECT 1 FROM context_runs r WHERE r.run_id = c.run_id) AND",
            super::run_places::for_model!("c.run_id"),
            "AND",
            super::summarized_parts::not_in_part!("c.run_id"),
            "UNION ALL
            SELECT (SELECT MIN(c.rowid) FROM conversation_messages c WHERE c.run_id = p.last_run),
                0, 'part', p.last_run, 'complete', '', p.id, 1
            FROM shown_parts p
            WHERE p.project_id = ?1 AND p.session_id = ?2 AND (?3 IS NULL OR p.last_run <> ?3)"
        );
        let total_sources: u64 = connection.query_row(
            &format!("SELECT COUNT(*) FROM ({source_sql})"),
            params![
                project_id.to_string(),
                session_id.to_string(),
                exclude_run.map(|id| id.to_string())
            ],
            |row| row.get(0),
        )?;
        let range_edge = |direction: &str| -> Result<Option<String>, StoreError> {
            Ok(connection
                .query_row(
                    &format!(
                        "SELECT source_id || ':' || ordinal || ':' || kind FROM ({source_sql})
                 ORDER BY source_order {direction}, ordinal {direction} LIMIT 1"
                    ),
                    params![
                        project_id.to_string(),
                        session_id.to_string(),
                        exclude_run.map(|id| id.to_string())
                    ],
                    |row| row.get(0),
                )
                .optional()?)
        };
        let first_source = range_edge("ASC")?;
        let last_source = range_edge("DESC")?;
        // Keys are unique and ordered by the message that started the run, then
        // by the step inside it.
        let position = |name: &str| -> Result<Option<(i64, i64)>, StoreError> {
            Ok(connection
                .query_row(
                    &format!(
                        "SELECT source_order, ordinal FROM ({source_sql})
                         WHERE source_id || ':' || ordinal || ':' || kind = ?4"
                    ),
                    params![
                        project_id.to_string(),
                        session_id.to_string(),
                        exclude_run.map(|id| id.to_string()),
                        name
                    ],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?)
        };
        let count_before = |(order, ordinal): (i64, i64)| -> Result<u64, StoreError> {
            Ok(connection.query_row(
                &format!(
                    "SELECT COUNT(*) FROM ({source_sql})
                     WHERE (source_order, ordinal) < (?4, ?5)"
                ),
                params![
                    project_id.to_string(),
                    session_id.to_string(),
                    exclude_run.map(|id| id.to_string()),
                    order,
                    ordinal
                ],
                |row| row.get(0),
            )?)
        };
        const START: (i64, i64) = (i64::MIN, i64::MIN);
        let covered_range = match span {
            None => None,
            Some((first, last)) => {
                let first = match first {
                    Some(name) => position(name)?,
                    None => Some(START),
                };
                first
                    .zip(position(last)?)
                    .filter(|(first, last)| first <= last)
            }
        };
        let read_keys = |from: (i64, i64),
                         after: (i64, i64),
                         direction: &str,
                         limit: u64,
                         offset: u64|
         -> Result<Vec<SourceKey>, StoreError> {
            let mut statement = connection.prepare(&format!(
                "SELECT kind, run_id, status, source_id, task_id, ordinal, consistent
             FROM ({source_sql})
             WHERE (source_order, ordinal) >= (?4, ?5) AND (source_order, ordinal) > (?6, ?7)
             ORDER BY source_order {direction}, ordinal {direction} LIMIT ?8 OFFSET ?9"
            ))?;
            let rows = statement.query_map(
                params![
                    project_id.to_string(),
                    session_id.to_string(),
                    exclude_run.map(|id| id.to_string()),
                    from.0,
                    from.1,
                    after.0,
                    after.1,
                    i64::try_from(limit).unwrap_or(i64::MAX),
                    i64::try_from(offset).unwrap_or(i64::MAX)
                ],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, u32>(5)?,
                        row.get::<_, bool>(6)?,
                    ))
                },
            )?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        };
        let load = |keys: Vec<SourceKey>,
                    mut room: usize|
         -> Result<Vec<ContextSource>, StoreError> {
            let mut sources = Vec::new();
            for (kind, run, status, source_id, task_id, ordinal, consistent) in keys {
                let source_key = format!("{source_id}:{ordinal}:{kind}");
                if !consistent {
                    sources.push(ContextSource::Unavailable {
                        reason: "context_source_checkpoint_gap",
                        source: source_key,
                    });
                    continue;
                }
                // Sorting and LIMIT above touch keys only, not historical payloads.
                let (size, body): (usize, Option<String>) = if kind == "group" {
                    connection.query_row(
                    "SELECT length(CAST(payload AS BLOB)), CASE WHEN length(CAST(payload AS BLOB)) <= ?3 THEN payload END
                     FROM context_groups WHERE run_id = ?1 AND ordinal = ?2",
                    params![run, ordinal, room as i64],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?
                } else if kind == "part" {
                    connection.query_row(
                    "SELECT length(CAST(text AS BLOB)), CASE WHEN length(CAST(text AS BLOB)) <= ?2 THEN text END
                     FROM summarized_parts WHERE id = ?1",
                    params![source_id, room as i64],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?
                } else {
                    connection.query_row(
                    "SELECT length(CAST(text AS BLOB)), CASE WHEN length(CAST(text AS BLOB)) <= ?4 THEN text END
                     FROM conversation_messages WHERE id = ?1 AND project_id = ?2 AND session_id = ?3",
                    params![source_id, project_id.to_string(), session_id.to_string(), room as i64],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?
                };
                let Some(body) = body else {
                    if size > MAX_GROUP_BYTES {
                        sources.push(ContextSource::Unavailable {
                            reason: "source_body_limit",
                            source: source_key,
                        });
                    }
                    break;
                };
                room = room.saturating_sub(body.len());
                let source = if kind == "group" {
                    match serde_json::from_str::<ContextGroup>(&body) {
                        Ok(group)
                            if group.validate().is_ok()
                                && group.project_id == project_id
                                && group.session_id == session_id
                                && group.run_id.to_string() == run
                                && group.task_id.to_string() == task_id
                                && group.ordinal == ordinal =>
                        {
                            ContextSource::Group(group)
                        }
                        _ => ContextSource::Unavailable {
                            reason: "invalid_context_group",
                            source: source_key,
                        },
                    }
                } else if kind == "part" {
                    ContextSource::Summary {
                        session_id,
                        id: source_id.parse().map_err(|_| {
                            StoreError::InvalidRecord("a summary identity is invalid".into())
                        })?,
                        last_run: run.parse().map_err(|_| {
                            StoreError::InvalidRecord("a run identity is invalid".into())
                        })?,
                        text: body,
                    }
                } else {
                    let run_id = run.parse().map_err(|_| {
                        StoreError::InvalidRecord("invalid legacy context run".into())
                    })?;
                    let message_id = source_id.parse().map_err(|_| {
                        StoreError::InvalidRecord("invalid legacy context message id".into())
                    })?;
                    let role = super::parse_conversation_role(&kind)?;
                    let complete = super::parse_conversation_status(&status)?
                        == argentum_domain::ConversationMessageStatus::Complete;
                    ContextSource::Legacy {
                        session_id,
                        message_id,
                        run_id,
                        role,
                        text: body,
                        complete,
                    }
                };
                sources.push(source);
            }
            Ok(sources)
        };
        let mut sources = Vec::new();
        let mut before = 0;
        let mut after = START;
        if let Some((first, last)) = covered_range {
            before = count_before(first)?;
            let covered = count_before(last)? + 1 - before;
            // Each body keeps its own bound; the span itself is bounded by the
            // number of sources a summary can name.
            sources = load(read_keys(first, START, "ASC", covered, 0)?, usize::MAX / 2)?;
            if sources.len() as u64 != covered {
                sources.clear();
            }
            after = last;
        }
        let covered = sources.len();
        let uncovered = total_sources
            .saturating_sub(before)
            .saturating_sub(covered as u64);
        let mut gap = 0;
        if covered_range.is_some() && covered == 0 {
            // The summary's own sources cannot be read, so it cannot apply.
            before = total_sources;
        } else {
            match pick {
                UncoveredPick::Newest => {
                    let mut newest = load(
                        read_keys(START, after, "DESC", bounds.sources as u64, 0)?,
                        bounds.bytes,
                    )?;
                    newest.reverse();
                    let left_out = uncovered.saturating_sub(newest.len() as u64);
                    if covered > 0 {
                        gap = left_out;
                    } else {
                        before = left_out;
                    }
                    sources.append(&mut newest);
                }
                UncoveredPick::Oldest => {
                    // Without a summary, a very long session starts a few
                    // windows back instead of at its first message.
                    let skipped = if covered > 0 {
                        0
                    } else {
                        uncovered.saturating_sub(bounds.sources as u64 * OLDEST_PICK_WINDOWS)
                    };
                    let mut oldest = load(
                        read_keys(START, after, "ASC", bounds.sources as u64, skipped)?,
                        bounds.bytes,
                    )?;
                    before += skipped;
                    gap = uncovered
                        .saturating_sub(skipped)
                        .saturating_sub(oldest.len() as u64);
                    sources.append(&mut oldest);
                }
            }
        }
        let runs_without_completed_assistant = connection.query_row(
            "SELECT COUNT(*) FROM context_runs WHERE project_id = ?1 AND session_id = ?2 AND assistant_complete = 0 AND (?3 IS NULL OR run_id <> ?3)",
            params![project_id.to_string(), session_id.to_string(), exclude_run.map(|id| id.to_string())], |row| row.get(0),
        )?;
        let (inconsistent_source_runs, missing_checkpoint_groups) = connection.query_row(
            "SELECT COUNT(*), COALESCE(SUM(MAX(next_ordinal - actual, 0)), 0) FROM (
                SELECT r.next_ordinal, (SELECT COUNT(*) FROM context_groups g WHERE g.run_id = r.run_id) AS actual,
                    (SELECT COALESCE(MAX(ordinal) + 1, 0) FROM context_groups g WHERE g.run_id = r.run_id) AS last_ordinal
                FROM context_runs r WHERE project_id = ?1 AND session_id = ?2 AND (?3 IS NULL OR run_id <> ?3)
             ) WHERE next_ordinal <> actual OR next_ordinal <> last_ordinal",
            params![project_id.to_string(), session_id.to_string(), exclude_run.map(|id| id.to_string())],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(ContextSourceWindow {
            omitted_older: total_sources.saturating_sub(sources.len() as u64),
            covered,
            before,
            gap,
            sources,
            total_sources,
            runs_without_completed_assistant,
            first_source,
            last_source,
            inconsistent_source_runs,
            missing_checkpoint_groups,
        })
    }

    fn context_sources_for_fork(
        &self,
        fork: &argentum_domain::SessionForkSnapshot,
    ) -> Result<ContextSourceWindow, StoreError> {
        let connection = self
            .connection
            .lock()
            .map_err(|_| StoreError::LockPoisoned)?;
        let connection = connection.unchecked_transaction()?;
        let mut sources = Vec::with_capacity(fork.sources.len());
        // The newest are the ones that count when not all of them fit.
        let mut room = MAX_FORK_BYTES;
        for source in fork.sources.iter().rev() {
            let session = source.session(fork.source_session_id);
            let loaded = match source {
                SessionForkSource::ContextGroup {
                    run_id, ordinal, ..
                } => {
                    let payload = connection
                        .query_row(
                            "SELECT CASE WHEN length(CAST(g.payload AS BLOB)) <= ?5 THEN g.payload END
                             FROM context_groups g
                             JOIN context_runs r ON r.run_id = g.run_id
                             WHERE r.project_id = ?1 AND r.session_id = ?2
                               AND r.run_id = ?3 AND g.ordinal = ?4",
                            params![
                                fork.project_id.to_string(),
                                session.to_string(),
                                run_id.to_string(),
                                ordinal,
                                MAX_GROUP_BYTES.min(room) as i64
                            ],
                            |row| row.get::<_, Option<String>>(0),
                        )
                        .optional()?
                        .flatten();
                    match payload {
                        Some(payload) => {
                            room = room.saturating_sub(payload.len());
                            match serde_json::from_str::<ContextGroup>(&payload) {
                                Ok(group)
                                    if group.validate().is_ok()
                                        && group.project_id == fork.project_id
                                        && group.session_id == session
                                        && group.run_id == *run_id
                                        && group.ordinal == *ordinal =>
                                {
                                    ContextSource::Group(group)
                                }
                                _ => ContextSource::Unavailable {
                                    reason: "fork_source_invalid",
                                    source: format!("{}:{ordinal}:group", run_id),
                                },
                            }
                        }
                        None => ContextSource::Unavailable {
                            reason: "fork_source_unavailable",
                            source: format!("{}:{ordinal}:group", run_id),
                        },
                    }
                }
                SessionForkSource::LegacyMessage { message_id, .. } => {
                    let row = connection
                        .query_row(
                            "SELECT run_id, role, status,
                                    CASE WHEN length(CAST(text AS BLOB)) <= ?4 THEN text END
                             FROM conversation_messages
                             WHERE id = ?1 AND project_id = ?2 AND session_id = ?3",
                            params![
                                message_id.to_string(),
                                fork.project_id.to_string(),
                                session.to_string(),
                                MAX_GROUP_BYTES.min(room) as i64
                            ],
                            |row| {
                                Ok((
                                    row.get::<_, String>(0)?,
                                    row.get::<_, String>(1)?,
                                    row.get::<_, String>(2)?,
                                    row.get::<_, Option<String>>(3)?,
                                ))
                            },
                        )
                        .optional()?;
                    match row {
                        Some((run_id, role, status, Some(text))) => {
                            room = room.saturating_sub(text.len());
                            ContextSource::Legacy {
                                session_id: session,
                                message_id: *message_id,
                                run_id: run_id.parse().map_err(|_| {
                                    StoreError::InvalidRecord(
                                        "fork legacy run identity is invalid".into(),
                                    )
                                })?,
                                role: super::parse_conversation_role(&role)?,
                                text,
                                complete: super::parse_conversation_status(&status)?
                                    == argentum_domain::ConversationMessageStatus::Complete,
                            }
                        }
                        _ => ContextSource::Unavailable {
                            reason: "fork_source_unavailable",
                            source: format!("{message_id}:0:legacy"),
                        },
                    }
                }
            };
            sources.push(loaded);
        }
        sources.reverse();
        let first_source = fork.sources.first().map(fork_source_identity);
        let last_source = fork.sources.last().map(fork_source_identity);
        Ok(ContextSourceWindow {
            total_sources: fork.sources.len() as u64,
            omitted_older: fork.omitted_older_sources,
            covered: 0,
            before: 0,
            gap: 0,
            first_source,
            last_source,
            runs_without_completed_assistant: 0,
            inconsistent_source_runs: 0,
            missing_checkpoint_groups: 0,
            sources,
        })
    }
}

fn fork_source_identity(source: &SessionForkSource) -> String {
    match source {
        SessionForkSource::ContextGroup {
            run_id, ordinal, ..
        } => {
            format!("{run_id}:{ordinal}:group")
        }
        SessionForkSource::LegacyMessage { message_id, .. } => {
            format!("{message_id}:0:legacy")
        }
    }
}
