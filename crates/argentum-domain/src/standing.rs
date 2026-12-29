// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the owner allowed for longer than one run, as people read it.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::{
    modules::{WEB_FETCH_TOOL, WEB_REQUEST_TOOL, WEB_SEARCH_TOOL},
    AuditId, Capability, GrantId, GrantScope, GrantSubject,
};

/// One answer of the owner that still counts. It can cover several permissions, and
/// revoking it takes back all of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandingApproval {
    pub audit_id: AuditId,
    pub grant_ids: Vec<GrantId>,
    pub capabilities: Vec<Capability>,
    pub scope: GrantScope,
    pub subject: GrantSubject,
    /// The title of the chat it counts in, when it counts in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_title: Option<String>,
    pub created_at: OffsetDateTime,
    /// How many tool calls it let through.
    pub uses: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<OffsetDateTime>,
}

/// What kind of thing an approval lets happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StandingKind {
    Command,
    Website,
    Files,
    Other,
}

impl StandingApproval {
    fn has(&self, capability: Capability) -> bool {
        self.capabilities.contains(&capability)
    }

    pub fn kind(&self) -> StandingKind {
        if let GrantSubject::Action { tool_id, .. } = &self.subject {
            return match tool_id.as_str() {
                "execute_shell" | "execute_argv" | crate::code::CODE_TOOL => StandingKind::Command,
                WEB_FETCH_TOOL | WEB_SEARCH_TOOL | WEB_REQUEST_TOOL => StandingKind::Website,
                _ if self.has(Capability::WriteFiles) => StandingKind::Files,
                _ => StandingKind::Other,
            };
        }
        if self.has(Capability::ControlDesktop) || self.has(Capability::UseExtensions) {
            StandingKind::Other
        } else if self.has(Capability::ExecuteShell) || self.has(Capability::ExecuteCommands) {
            StandingKind::Command
        } else if self.has(Capability::Network) {
            StandingKind::Website
        } else if self.has(Capability::WriteFiles) {
            StandingKind::Files
        } else {
            StandingKind::Other
        }
    }

    /// An approved project check. It is run by the verification tool alone.
    pub fn check(&self) -> Option<&str> {
        match &self.subject {
            GrantSubject::Action {
                tool_id, target, ..
            } if tool_id == "verify" => target.strip_prefix("fixed runners: "),
            _ => None,
        }
    }

    /// The command, the address or the file, or everything it covers.
    pub fn what(&self) -> String {
        if let GrantSubject::Action { target, .. } = &self.subject {
            let command = target
                .rsplit_once("\ncwd ")
                .map_or(target.as_str(), |(command, _)| command);
            return command.to_owned();
        }
        let first = |all: &[(Capability, &'static str)]| {
            all.iter()
                .find(|(capability, _)| self.has(*capability))
                .map(|(_, what)| *what)
        };
        // Named by the widest thing it covers.
        first(&[
            (Capability::ControlDesktop, "Every use of other apps"),
            (Capability::UseExtensions, "Every tool of every server"),
            (Capability::ExecuteShell, "Every command"),
            (Capability::ExecuteCommands, "Every command"),
            (Capability::Network, "Every website"),
            (Capability::WriteFiles, "Every change to files"),
            (Capability::GitWrite, "Every change to Git"),
            (Capability::ExternalProcess, "Every program"),
            (Capability::Verify, "Every check"),
            (Capability::GitRead, "Reading Git"),
            (Capability::ReadFiles, "Reading files"),
        ])
        .unwrap_or("Everything")
        .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sha256Digest;

    fn approval(capabilities: &[Capability], subject: GrantSubject) -> StandingApproval {
        StandingApproval {
            audit_id: AuditId::nil(),
            grant_ids: vec![GrantId::nil()],
            capabilities: capabilities.to_vec(),
            scope: GrantScope::Action,
            subject,
            session_title: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            uses: 0,
            last_used_at: None,
        }
    }

    #[test]
    fn an_approval_says_all_it_covers() {
        let action = |tool: &str, target: &str| GrantSubject::Action {
            tool_id: tool.into(),
            target: target.into(),
            binding: Sha256Digest("a".repeat(64)),
        };
        let shell = [Capability::ExecuteShell, Capability::ExternalProcess];
        let one = approval(
            &shell,
            action(
                "execute_shell",
                "cargo test\ncwd workspace root; timeout 120000 ms",
            ),
        );
        assert_eq!(
            (one.kind(), one.what()),
            (StandingKind::Command, "cargo test".into())
        );
        let site = approval(
            &[Capability::Network],
            action(WEB_FETCH_TOOL, "https://docs.rs/"),
        );
        assert_eq!(site.kind(), StandingKind::Website);
        let check = approval(
            &[Capability::ExternalProcess],
            action("verify", "fixed runners: project:unit"),
        );
        assert_eq!(check.check(), Some("project:unit"));

        // The narrowest name is the wrong one for a wide approval.
        let chat = GrantSubject::Session {
            session_id: AuditId::nil(),
        };
        let wide = approval(&shell, chat.clone());
        assert_eq!(
            (wide.kind(), wide.what()),
            (StandingKind::Command, "Every command".into())
        );
        let apps = approval(
            &[Capability::ExecuteCommands, Capability::ControlDesktop],
            chat,
        );
        assert_eq!(
            (apps.kind(), apps.what()),
            (StandingKind::Other, "Every use of other apps".into())
        );
    }
}
