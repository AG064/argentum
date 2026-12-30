// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::*;
use argentum_domain::ChangePreview;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalFailureContext {
    pub run_id: RunId,
    pub tool_call_id: Option<argentum_domain::ToolCallId>,
    pub approval_id: argentum_domain::ApprovalId,
}

impl ApprovalFailureContext {
    pub(super) fn new(
        approval: &ApprovalRequest,
        tool_call_id: Option<argentum_domain::ToolCallId>,
    ) -> Self {
        Self {
            run_id: approval.run_id,
            tool_call_id,
            approval_id: approval.id,
        }
    }
}

/// What an approval panel beside an application shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopQuestion {
    pub window: String,
    /// One step on each line. None when the approval must be read in Argentum.
    pub steps: Option<String>,
}

impl DesktopQuestion {
    pub(super) fn of(input: &ToolInput, approval: &ApprovalRequest) -> Option<Self> {
        let ToolInput::DesktopRun { window, .. } = input else {
            return None;
        };
        let steps = approval.target.split_once('\n')?.1;
        // The first use has a notice to read, so it is answered in Argentum.
        let notice = approval.reason.starts_with(DESKTOP_NOTICE);
        Some(Self {
            window: window.clone(),
            steps: (!notice).then(|| steps.to_owned()),
        })
    }
}

pub(super) struct ApprovalChannel {
    pub closed: CancellationToken,
}

/// Lifetime of an existing trusted interactive owner responder, not an approval
/// grant or a transport. Only trusted host wiring creates this nonserializable
/// guard. Dropping it retires unclaimed approvals and wakes their continuations.
pub struct InteractiveApprovalResponder {
    runtime: RuntimeService,
    channel: Arc<ApprovalChannel>,
}

impl Drop for InteractiveApprovalResponder {
    fn drop(&mut self) {
        self.channel.closed.cancel();
        let pending = match self.runtime.pending_approvals.lock() {
            Ok(mut entries) => {
                let ids = entries
                    .iter()
                    .filter_map(|(id, entry)| {
                        Arc::ptr_eq(&entry.responder, &self.channel).then_some(*id)
                    })
                    .collect::<Vec<_>>();
                ids.into_iter()
                    .filter_map(|id| entries.remove(&id))
                    .collect::<Vec<_>>()
            }
            Err(_) => return,
        };
        for entry in pending {
            // Cleanup still signals the waiter if writing an event fails.
            let _ = self.runtime.settle_unavailable_approval(entry);
        }
        let restores = match self.runtime.pending_restores.lock() {
            Ok(mut entries) => {
                let ids = entries
                    .iter()
                    .filter_map(|(id, entry)| {
                        Arc::ptr_eq(&entry.responder, &self.channel).then_some(*id)
                    })
                    .collect::<Vec<_>>();
                ids.into_iter()
                    .filter_map(|id| entries.remove(&id).map(|entry| (id, entry.source_run_id)))
                    .collect::<Vec<_>>()
            }
            Err(_) => return,
        };
        for (approval_id, run_id) in restores {
            // Restores refer to historical runs. Do not rewrite that run's outcome.
            let _ = self.runtime.emit_for_run(
                AppEvent::ApprovalResolved {
                    approval_id,
                    approved: false,
                },
                run_id,
            );
        }
    }
}

pub(super) fn unavailable(
    approval: &ApprovalRequest,
    call_id: Option<argentum_domain::ToolCallId>,
) -> RuntimeError {
    RuntimeError::ApprovalRequired(ApprovalFailureContext::new(approval, call_id))
}

/// A preview is for reading. What is longer is read in the file after the change.
const PREVIEW_BYTES: usize = 16 * 1024;
const PREVIEWS_BYTES: usize = 64 * 1024;

/// The text with what a reader cannot see written out, so that a change never looks
/// other than it is.
fn seen(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, letter) in text.char_indices() {
        let hidden = letter.is_control() && !matches!(letter, '\n' | '\t')
            || argentum_domain::undo::turns_direction(letter)
            || matches!(letter, '\u{200b}' | '\u{2060}' | '\u{feff}');
        // The end of a line in a file from Windows is no letter.
        if letter == '\r' && text[at + 1..].starts_with('\n') {
            continue;
        }
        if hidden {
            out.extend(letter.escape_unicode());
        } else {
            out.push(letter);
        }
    }
    out
}

/// What the prepared change does to each file. A file that only moves or is copied keeps
/// its text, so its names say all there is.
fn previews(input: &ToolInput, patch: &PreparedWorkspacePatch) -> Vec<ChangePreview> {
    if !matches!(
        input,
        ToolInput::WriteText { .. }
            | ToolInput::EditText { .. }
            | ToolInput::ApplyPatch { .. }
            | ToolInput::DeleteFile { .. }
    ) {
        return Vec::new();
    }
    let mut room = PREVIEWS_BYTES;
    let all = patch.mutations.iter().filter_map(|one| {
        let change = argentum_changes::prepare_change(
            &one.relative_path,
            one.before.as_deref(),
            one.after.as_deref(),
            MAX_SNAPSHOT_BYTES,
        )
        .ok()?;
        let diff = load_unified_diff(&change, PREVIEW_BYTES.min(room.max(1))).ok();
        room = room.saturating_sub(diff.as_ref().map_or(0, |diff| diff.text.len()));
        Some(ChangePreview {
            relative_path: seen(&change.relative_path),
            kind: change.kind,
            additions: change.additions,
            removals: change.removals,
            truncated: diff.as_ref().is_some_and(|diff| diff.truncated),
            diff: diff.map(|diff| seen(&diff.text)),
        })
    });
    all.collect()
}

impl RuntimeService {
    pub(super) fn register_pending_restore(
        &self,
        approval: ApprovalRequest,
        pending: PendingRestore,
    ) -> Result<argentum_domain::ApprovalId, RuntimeError> {
        let mut entries = self
            .pending_restores
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        if pending.responder.closed.is_cancelled() {
            return Err(unavailable(&approval, None));
        }
        let (id, run_id) = (approval.id, approval.run_id);
        entries.insert(id, pending);
        self.emit_for_run(AppEvent::ApprovalRequested(approval), run_id)?;
        Ok(id)
    }
    pub(super) fn register_pending_approval(
        &self,
        pending: PendingTool,
        model: bool,
    ) -> Result<(), RuntimeError> {
        let mut entries = self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        if pending.responder.closed.is_cancelled() {
            return Err(unavailable(
                &pending.approval,
                Some(pending.request.call_id),
            ));
        }
        let approval = pending.approval.clone();
        let (approval_id, run_id) = (approval.id, approval.run_id);
        let changes = pending
            .prepared_patch
            .as_ref()
            .map(|patch| previews(&pending.request.input, patch))
            .unwrap_or_default();
        let uses_applications = matches!(
            pending.request.input,
            ToolInput::DesktopLook { .. } | ToolInput::DesktopRun { .. }
        );
        entries.insert(approval.id, pending);
        // Publication precedes any close/approve taking this continuation. This
        // keeps Requested/Waiting before Resolved/terminal events in close races.
        self.emit(AppEvent::ApprovalRequested(approval))?;
        if !changes.is_empty() {
            self.publish_transient(AppEvent::ApprovalPreview {
                approval_id,
                run_id,
                changes,
            });
        }
        if uses_applications {
            argentum_tools::desktop_approval_waits();
        }
        if model {
            self.emit(AppEvent::RunStatusChanged {
                run_id,
                lifecycle: TaskLifecycle::WaitingForApproval,
            })?;
        }
        Ok(())
    }

    /// What to ask beside an application, while that approval waits.
    pub fn desktop_question(&self, id: argentum_domain::ApprovalId) -> Option<DesktopQuestion> {
        let entries = self.pending_approvals.lock().ok()?;
        let pending = entries.get(&id)?;
        DesktopQuestion::of(&pending.request.input, &pending.approval)
    }

    /// Trusted host wiring only. This declares a live interactive responder; it
    /// does not mint authority and is deliberately absent from AppCommand/JSONL.
    /// Headless entry points leave the responder disconnected.
    pub fn connect_interactive_approval_responder(
        &self,
    ) -> Result<InteractiveApprovalResponder, RuntimeError> {
        let mut current = self
            .approval_responder
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        if current
            .as_ref()
            .is_some_and(|channel| !channel.closed.is_cancelled())
        {
            return Err(RuntimeError::ExecutionPolicyBusy);
        }
        let channel = Arc::new(ApprovalChannel {
            closed: CancellationToken::new(),
        });
        *current = Some(channel.clone());
        Ok(InteractiveApprovalResponder {
            runtime: self.clone(),
            channel,
        })
    }

    pub(super) fn require_approval_responder(
        &self,
        approval: &ApprovalRequest,
        call_id: Option<argentum_domain::ToolCallId>,
    ) -> Result<Arc<ApprovalChannel>, RuntimeError> {
        self.approval_responder
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .as_ref()
            .filter(|channel| !channel.closed.is_cancelled())
            .cloned()
            .ok_or_else(|| unavailable(approval, call_id))
    }

    pub(super) fn settle_unavailable_approval(
        &self,
        pending: PendingTool,
    ) -> Result<(), RuntimeError> {
        let PendingTool {
            request,
            approval,
            continuation,
            ..
        } = pending;
        let cancelled = self
            .cancellation_tokens
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&request.run_id)
            .is_some_and(CancellationToken::is_cancelled);
        let context = ApprovalFailureContext::new(&approval, Some(request.call_id));
        let mut first_error = None;
        for event in [
            AppEvent::ApprovalResolved {
                approval_id: approval.id,
                approved: false,
            },
            AppEvent::ToolFinished(ToolTrace {
                id: request.call_id,
                run_id: request.run_id,
                tool_id: approval.tool_id,
                summary: "Approval responder unavailable".into(),
                result: if cancelled {
                    ToolResultState::Cancelled
                } else {
                    ToolResultState::Failed
                },
                duration_ms: Some(0),
                within: None,
            }),
        ] {
            if let Err(error) = self.emit_for_run(event, request.run_id) {
                first_error.get_or_insert(error);
            }
        }
        match continuation {
            PendingToolContinuation::Model { sender, .. } => {
                let _ = sender.send(if cancelled {
                    ModelToolStep::Cancelled
                } else {
                    ModelToolStep::Failed(RuntimeError::ApprovalRequired(context))
                });
            }
            PendingToolContinuation::Supervisor { sender, .. } => {
                let error = if cancelled {
                    ProviderError::RequestCancelled.into()
                } else {
                    RuntimeError::ApprovalRequired(context)
                };
                let _ = sender.send(Err(error));
            }
            PendingToolContinuation::Manual => {
                let result = if cancelled {
                    self.emit(AppEvent::RunStatusChanged {
                        run_id: request.run_id,
                        lifecycle: TaskLifecycle::Cancelled,
                    })
                } else {
                    self.fail_run(request.run_id, &RuntimeError::ApprovalRequired(context))
                };
                if let Err(error) = result {
                    first_error.get_or_insert(error);
                }
                if let Err(error) = self.retire_run_approval_grants(request.run_id) {
                    first_error.get_or_insert(error);
                }
                self.clear_run_state(
                    request.run_id,
                    self.session_for_run(request.run_id)
                        .unwrap_or_else(|| self.session_id()),
                );
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    pub(super) fn retire_run_approval_grants(&self, run_id: RunId) -> Result<(), RuntimeError> {
        for grant in self.store.run_grants(self.project_id, run_id)?.into_iter().filter(|grant|
            grant.revoked_at.is_none() && grant.scope == GrantScope::Run
            && matches!(&grant.subject, GrantSubject::Run { run_id: subject } if *subject == run_id)) {
            let at = now();
            if self.store.revoke_approval_grant(self.project_id, grant.id, at)?.is_some() {
                self.emit_for_run(AppEvent::ApprovalGrantRevoked { grant_id: grant.id, revoked_at: at }, run_id)?;
            }
        }
        Ok(())
    }
}
