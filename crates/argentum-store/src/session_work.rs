// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The events that say what a session spent its time and tokens on.

use argentum_domain::{ProjectId, RunId, SessionId};
use rusqlite::params;
use time::OffsetDateTime;

use super::{SessionEventWindow, Store, StoreError, StoredEventRecord};

/// The newest events that are read. A long session shows its end.
pub const MAX_SESSION_WORK_EVENTS: usize = 3_000;

const KINDS: &str = r#"["task_accepted","run_status_changed","run_error","tool_finished",
    "approval_requested","approval_resolved","context_request_accounted",
    "model_usage_updated","compaction_usage_recorded"]"#;

impl Store {
    pub fn session_work_window(
        &self,
        project_id: ProjectId,
        session_id: SessionId,
    ) -> Result<SessionEventWindow, StoreError> {
        let connection = self.reader()?;
        let mut statement = connection.prepare(
            "SELECT id, created_at, run_id, payload FROM event_log
             WHERE session_id = ?1 AND project_id = ?2
               AND event_type IN (SELECT value FROM json_each(?3))
             ORDER BY id DESC LIMIT ?4",
        )?;
        let limit = MAX_SESSION_WORK_EVENTS as i64 + 1;
        let rows = statement.query_map(
            params![session_id.to_string(), project_id.to_string(), KINDS, limit],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                ))
            },
        )?;
        let mut records = Vec::new();
        let mut read = 0;
        for row in rows {
            let (sequence, created_at, run_id, payload) = row?;
            read += 1;
            let Ok(event) = serde_json::from_str(&payload) else {
                // Written by a newer version. The rest still says enough.
                continue;
            };
            records.push(StoredEventRecord {
                sequence: u64::try_from(sequence)
                    .map_err(|_| StoreError::InvalidRecord("event sequence is invalid".into()))?,
                occurred_at: OffsetDateTime::from_unix_timestamp(created_at)
                    .map_err(|_| StoreError::InvalidRecord("event timestamp is invalid".into()))?,
                run_id: run_id.and_then(|run| run.parse::<RunId>().ok()),
                event,
            });
        }
        let truncated = read > MAX_SESSION_WORK_EVENTS;
        records.truncate(MAX_SESSION_WORK_EVENTS);
        records.reverse();
        Ok(SessionEventWindow { records, truncated })
    }
}
