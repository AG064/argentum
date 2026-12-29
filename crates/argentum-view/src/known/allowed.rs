// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was allowed for good, and the checks of the project.

use argentum_domain::{
    AppCommand, AuditId, GrantSubject, SessionId, StandingApproval, StandingKind,
    VerificationRunnerId,
};
use time::OffsetDateTime;

use super::Known;
use crate::{
    approvals::{program, Allowed, Where},
    desk::Order,
    goal::check_name,
    say::of_core,
};

/// A check the project brings. It runs only when the owner approved it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub runner: VerificationRunnerId,
    /// The answers that let it run. Empty when it still has to be looked at.
    pub approved: Vec<AuditId>,
    /// Why it cannot run here.
    pub missing: Option<String>,
}

/// What can show that a goal is reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proof {
    pub name: String,
    pub runner: VerificationRunnerId,
    /// It still has to be looked at and approved.
    pub waits: bool,
}

impl Known {
    /// The checks a goal can be reached by, in this project and on this computer.
    pub fn proofs(&self) -> Vec<Proof> {
        let own = self.checks();
        let runners = self.runners.iter().filter(|runner| runner.available);
        runners
            .filter_map(|runner| {
                let id: VerificationRunnerId = runner.id.parse().ok()?;
                Some(Proof {
                    name: check_name(&id),
                    waits: own
                        .iter()
                        .any(|check| check.runner == id && check.approved.is_empty()),
                    runner: id,
                })
            })
            .collect()
    }

    /// Everything that no longer asks, checks aside.
    pub fn allowed(&self, open: Option<SessionId>, now: OffsetDateTime) -> Vec<Allowed> {
        self.standing
            .iter()
            .filter(|approval| approval.check().is_none())
            .map(|approval| {
                let kind = approval.kind();
                let what = match approval.subject {
                    // Exactly what was approved.
                    GrantSubject::Action { .. } => approval.what(),
                    _ => of_core(&approval.what()),
                };
                let since = approval.last_used_at.unwrap_or(approval.created_at);
                Allowed {
                    id: approval.audit_id,
                    place: place(approval, open),
                    kind,
                    // A wide approval is no program.
                    program: match approval.subject {
                        GrantSubject::Action { .. } if kind == StandingKind::Command => {
                            program(&what)
                        }
                        _ => String::new(),
                    },
                    what,
                    days: u32::try_from((now - since).whole_days()).unwrap_or(0),
                    uses: u32::try_from(approval.uses).unwrap_or(u32::MAX),
                }
            })
            .collect()
    }

    pub fn checks(&self) -> Vec<Check> {
        self.runners
            .iter()
            .filter(|runner| runner.approval_required)
            .filter_map(|runner| {
                let name = runner.id.strip_prefix("project:")?;
                let approved = self
                    .standing
                    .iter()
                    .filter(|approval| approval.check() == Some(runner.id.as_str()));
                Some(Check {
                    name: name.to_owned(),
                    runner: VerificationRunnerId::Project(name.to_owned()),
                    approved: approved.map(|approval| approval.audit_id).collect(),
                    missing: runner
                        .reason
                        .as_deref()
                        .filter(|_| !runner.available)
                        .map(not_here),
                })
            })
            .collect()
    }

    /// Takes approvals back. They count as gone from here on.
    pub fn revoke(&mut self, ids: &[AuditId]) -> Vec<Order> {
        self.standing
            .retain(|approval| !ids.contains(&approval.audit_id));
        ids.iter()
            .map(|id| Order::App(AppCommand::RevokeStandingApproval { audit_id: *id }))
            .collect()
    }
}

fn place(approval: &StandingApproval, open: Option<SessionId>) -> Where {
    match &approval.subject {
        GrantSubject::Session { session_id } if Some(*session_id) == open => Where::Chat,
        GrantSubject::Session { .. } => {
            Where::OtherChat(approval.session_title.clone().unwrap_or_default())
        }
        _ => Where::Project,
    }
}
/// Why a check cannot run.
fn not_here(reason: &str) -> String {
    let program = reason
        .strip_prefix("executable '")
        .and_then(|reason| reason.strip_suffix("' is unavailable on the trusted PATH"));
    match program {
        Some(program) => tr!("{program} is not on this computer", program),
        None => reason.to_owned(),
    }
}
