// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The approvals that still count, with how often each was used.
//!
//! The grant history also holds one record for every tool call a mode let through, so
//! a page of it says little about what the owner allowed for good. This reads those
//! alone, however long the history is.

use std::collections::BTreeMap;

use argentum_domain::{
    ApprovalGrantRecord, GrantId, GrantIssuer, GrantSubject, SessionId, StandingApproval,
};
use rusqlite::params;
use time::OffsetDateTime;

use super::{validate_approval_grant, ProjectId, Store, StoreError};

/// More than an owner approves by hand. The newest are kept.
const MAX_STANDING_GRANTS: i64 = 2_000;

impl Store {
    pub fn standing_approvals(
        &self,
        project_id: ProjectId,
        now: OffsetDateTime,
    ) -> Result<Vec<StandingApproval>, StoreError> {
        let connection = self.reader()?;
        let project = project_id.to_string();
        let mut statement = connection.prepare(
            "SELECT payload FROM approval_grants
             WHERE project_id = ?1 AND revoked_at IS NULL
               AND scope IN ('action', 'session', 'workspace', 'persistent_profile')
             ORDER BY created_at DESC, rowid ASC LIMIT ?2",
        )?;
        let payloads = statement.query_map(params![project, MAX_STANDING_GRANTS], |row| {
            row.get::<_, String>(0)
        })?;
        // One answer of the owner is one approval, also when it covers several
        // permissions.
        let mut approvals: Vec<StandingApproval> = Vec::new();
        for payload in payloads {
            let grant = serde_json::from_str::<ApprovalGrantRecord>(&payload?)?;
            validate_approval_grant(project_id, &grant)?;
            if grant.issuer != GrantIssuer::User
                || grant.revoked_at.is_some()
                || grant.expires_at.is_some_and(|end| end <= now)
            {
                continue;
            }
            let known = approvals
                .iter_mut()
                .find(|known| known.audit_id == grant.audit_id && known.subject == grant.subject);
            if let Some(known) = known {
                known.grant_ids.push(grant.id);
                known.capabilities.push(grant.capability);
                continue;
            }
            approvals.push(StandingApproval {
                audit_id: grant.audit_id,
                grant_ids: vec![grant.id],
                capabilities: vec![grant.capability],
                scope: grant.scope,
                subject: grant.subject,
                session_title: None,
                created_at: grant.created_at,
                uses: 0,
                last_used_at: None,
            });
        }
        drop(statement);

        let mut statement =
            connection.prepare("SELECT title FROM sessions WHERE project_id = ?1 AND id = ?2")?;
        let mut titles: BTreeMap<SessionId, Option<String>> = BTreeMap::new();
        for approval in &mut approvals {
            let GrantSubject::Session { session_id } = approval.subject else {
                continue;
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = titles.entry(session_id) {
                let mut rows = statement.query(params![project, session_id.to_string()])?;
                let title = rows
                    .next()?
                    .map(|row| row.get::<_, String>(0))
                    .transpose()?;
                entry.insert(title);
            }
            approval.session_title = titles.get(&session_id).cloned().flatten();
        }
        drop(statement);
        // An approval of a chat that is gone can never be used again.
        approvals.retain(|approval| {
            !matches!(approval.subject, GrantSubject::Session { .. })
                || approval.session_title.is_some()
        });
        if approvals.is_empty() {
            return Ok(approvals);
        }

        let mut used: BTreeMap<GrantId, usize> = BTreeMap::new();
        for (ix, approval) in approvals.iter().enumerate() {
            used.extend(approval.grant_ids.iter().map(|id| (*id, ix)));
        }
        let mut statement = connection.prepare(
            "SELECT a.rowid, a.recorded_at, g.value
             FROM execution_audit a, json_each(a.payload, '$.grant_ids') g
             WHERE a.project_id = ?1
             ORDER BY a.rowid",
        )?;
        let mut rows = statement.query([&project])?;
        // The record each approval was counted for last: several of its grants in one
        // record are one use.
        let mut counted: Vec<Option<i64>> = vec![None; approvals.len()];
        while let Some(row) = rows.next()? {
            let (record, at): (i64, i64) = (row.get(0)?, row.get(1)?);
            let grant: String = row.get(2)?;
            let Some(ix) = grant.parse().ok().and_then(|id: GrantId| used.get(&id)) else {
                continue;
            };
            if counted[*ix].replace(record) == Some(record) {
                continue;
            }
            let approval = &mut approvals[*ix];
            approval.uses = approval.uses.saturating_add(1);
            let at = OffsetDateTime::from_unix_timestamp(at).ok();
            approval.last_used_at = approval.last_used_at.max(at);
        }
        Ok(approvals)
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        ApprovalMode, AuditId, Capability, ExecutionAuditRecord, ExecutionOutcome, GrantScope,
        RunId, SandboxScope, Sha256Digest, ToolCallId,
    };
    use time::Duration;

    use super::*;

    fn grant(
        audit_id: AuditId,
        capability: Capability,
        scope: GrantScope,
        subject: GrantSubject,
        issuer: GrantIssuer,
    ) -> ApprovalGrantRecord {
        ApprovalGrantRecord {
            id: GrantId::new_v4(),
            audit_id,
            capability,
            scope,
            subject,
            created_at: OffsetDateTime::now_utc(),
            expires_at: None,
            issuer,
            reason: "User approved this".into(),
            revoked_at: None,
        }
    }

    #[test]
    fn only_what_still_counts_is_listed_with_its_uses() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let snapshot = store.resolve_workspace(directory.path()).unwrap().snapshot;
        let project = snapshot.project.id;
        let session = snapshot.sessions[0].id;
        let binding = Sha256Digest("a".repeat(64));
        let command = GrantSubject::Action {
            tool_id: "execute_shell".into(),
            target: "cargo test\ncwd workspace root; timeout 120000 ms".into(),
            binding,
        };
        let one = AuditId::new_v4();
        let both = [Capability::ExecuteShell, Capability::ExternalProcess].map(|capability| {
            grant(
                one,
                capability,
                GrantScope::Action,
                command.clone(),
                GrantIssuer::User,
            )
        });
        let chat = grant(
            AuditId::new_v4(),
            Capability::WriteFiles,
            GrantScope::Session,
            GrantSubject::Session {
                session_id: session,
            },
            GrantIssuer::User,
        );
        for grant in both.iter().chain([&chat]) {
            store.save_approval_grant(project, grant).unwrap();
        }
        // What a mode let through, however much of it, hides nothing.
        for _ in 0..30 {
            let call = ToolCallId::new_v4();
            let policy = grant(
                AuditId::new_v4(),
                Capability::ReadFiles,
                GrantScope::ToolCall,
                GrantSubject::ToolCall { tool_call_id: call },
                GrantIssuer::Policy,
            );
            store.save_approval_grant(project, &policy).unwrap();
        }
        let at = OffsetDateTime::now_utc();
        for ago in [3, 1] {
            let started = at - Duration::hours(ago);
            store
                .record_execution_audit(&ExecutionAuditRecord {
                    id: AuditId::new_v4(),
                    project_id: project,
                    session_id: session,
                    run_id: RunId::new_v4(),
                    tool_call_id: ToolCallId::new_v4(),
                    tool_id: "execute_shell".into(),
                    profile_id: "supervised".into(),
                    sandbox_scope: SandboxScope::WorkspaceWrite,
                    approval_mode: ApprovalMode::OnRisk,
                    capabilities: vec![Capability::ExecuteShell, Capability::ExternalProcess],
                    grant_ids: both.iter().map(|grant| grant.id).collect(),
                    target: "cargo test".into(),
                    outcome: ExecutionOutcome::Succeeded,
                    started_at: started,
                    finished_at: started,
                    exit_code: Some(0),
                    stdout_sha256: None,
                    stderr_sha256: None,
                    stdout_bytes: 0,
                    stderr_bytes: 0,
                    stdout_truncated: false,
                    stderr_truncated: false,
                    changed_paths: Vec::new(),
                })
                .unwrap();
        }

        let listed = store.standing_approvals(project, at).unwrap();
        assert_eq!(listed.len(), 2);
        let shell = listed.iter().find(|one| one.subject == command).unwrap();
        assert_eq!(shell.grant_ids.len(), 2);
        assert_eq!(shell.uses, 2);
        assert_eq!(
            shell.last_used_at.unwrap().unix_timestamp(),
            (at - Duration::hours(1)).unix_timestamp()
        );
        let in_chat = listed.iter().find(|one| one.subject != command).unwrap();
        assert_eq!(in_chat.session_title.as_deref(), Some("New session"));
        assert_eq!((in_chat.uses, in_chat.last_used_at), (0, None));

        for grant in &both {
            store.revoke_approval_grant(project, grant.id, at).unwrap();
        }
        assert_eq!(store.standing_approvals(project, at).unwrap().len(), 1);
    }
}
