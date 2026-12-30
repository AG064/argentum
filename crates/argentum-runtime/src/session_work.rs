// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the runs of a session spent their time and tokens on, from its events.

use std::collections::HashMap;

use argentum_domain::{
    context_summary::{CompactionResult, CompactionStatus, SummaryNarrative},
    session_work::{
        CompactionMark, RequestWork, RunWork, SessionWork, SummarizedPart, WorkKind, WorkPiece,
    },
    AppEvent, ApprovalId, RunId, SessionId,
};
use argentum_store::{SessionEventWindow, StoredEventRecord};
use time::OffsetDateTime;

use super::{RuntimeError, RuntimeService};

fn ms(from: OffsetDateTime, to: OffsetDateTime) -> u64 {
    u64::try_from((to - from).whole_milliseconds()).unwrap_or(0)
}

/// Builds the work of a session from its events, oldest first.
pub(super) fn session_work(session_id: SessionId, window: SessionEventWindow) -> SessionWork {
    let mut runs: Vec<RunWork> = Vec::new();
    let mut requests = Vec::new();
    // A task is accepted before its run is named.
    let mut accepted: Option<OffsetDateTime> = None;
    let mut sent: HashMap<RunId, OffsetDateTime> = HashMap::new();
    let mut asked: HashMap<ApprovalId, (RunId, OffsetDateTime)> = HashMap::new();
    for StoredEventRecord {
        occurred_at: at,
        run_id,
        event,
        ..
    } in window.records
    {
        let run = match &event {
            AppEvent::TaskAccepted(_) => {
                accepted = Some(at);
                continue;
            }
            AppEvent::ApprovalRequested(request) => Some(request.run_id),
            AppEvent::ApprovalResolved { approval_id, .. } => {
                asked.get(approval_id).map(|(run, _)| *run)
            }
            AppEvent::ToolFinished(trace) => Some(trace.run_id),
            AppEvent::RunStatusChanged { run_id, .. }
            | AppEvent::RunError { run_id, .. }
            | AppEvent::ContextRequestAccounted { run_id, .. }
            | AppEvent::ModelUsageUpdated { run_id, .. }
            | AppEvent::CompactionUsageRecorded { run_id, .. } => Some(*run_id),
            _ => run_id,
        };
        let Some(run_id) = run else {
            continue;
        };
        let place = match runs.iter().rposition(|run| run.run_id == run_id) {
            Some(place) => place,
            None => {
                runs.push(RunWork {
                    run_id,
                    began_at: accepted.take().unwrap_or(at),
                    total_ms: 0,
                    ended: false,
                    pieces: Vec::new(),
                });
                runs.len() - 1
            }
        };
        let run = &mut runs[place];
        // Files can be put back long after a run is over. That is not its work.
        if run.ended {
            continue;
        }
        let now = ms(run.began_at, at);
        run.total_ms = run.total_ms.max(now);
        let piece = |what, from_ms, to_ms| WorkPiece {
            what,
            from_ms,
            to_ms,
        };
        match event {
            AppEvent::RunStatusChanged { lifecycle, .. } => run.ended = lifecycle.is_terminal(),
            AppEvent::ApprovalRequested(request) => {
                asked.insert(request.id, (run_id, at));
            }
            AppEvent::ApprovalResolved { approval_id, .. } => {
                if let Some((_, from)) = asked.remove(&approval_id) {
                    let from = ms(run.began_at, from);
                    run.pieces.push(piece(WorkKind::Waiting, from, now));
                }
            }
            AppEvent::ToolFinished(trace) => {
                let took = trace.duration_ms.unwrap_or(0);
                // The end is known to the second and the time it took exactly.
                let from = now.saturating_sub(took);
                run.pieces
                    .push(piece(WorkKind::Tool(trace), from, from + took));
                run.total_ms = run.total_ms.max(from + took);
            }
            AppEvent::ContextRequestAccounted { .. } => {
                sent.insert(run_id, at);
            }
            AppEvent::ModelUsageUpdated {
                profile_id,
                model,
                usage,
                ..
            } => {
                let from = sent.remove(&run_id);
                if let Some(from) = from {
                    let from = ms(run.began_at, from);
                    run.pieces.push(piece(WorkKind::Model, from, now));
                }
                requests.push(RequestWork {
                    run_id,
                    ended_at: at,
                    took_ms: from.map(|from| ms(from, at)),
                    profile_id,
                    model,
                    side: None,
                    input_tokens: usage.input_tokens,
                    cached_input_tokens: usage.cached_input_tokens.unwrap_or(0),
                    output_tokens: usage.output_tokens,
                    reasoning_tokens: usage.reasoning_tokens.unwrap_or(0),
                });
            }
            AppEvent::CompactionUsageRecorded {
                profile_id,
                model,
                usage,
                purpose,
                ..
            } => requests.push(RequestWork {
                run_id,
                ended_at: at,
                took_ms: None,
                profile_id,
                model,
                side: Some(purpose),
                input_tokens: usage.input_tokens.unwrap_or(0),
                cached_input_tokens: usage.cached_input_tokens.unwrap_or(0),
                output_tokens: usage.output_tokens.unwrap_or(0),
                reasoning_tokens: usage.reasoning_tokens.unwrap_or(0),
            }),
            _ => {}
        }
    }
    for run in &mut runs {
        run.pieces.sort_by_key(|piece| (piece.from_ms, piece.to_ms));
    }
    // A compaction the owner asked for has its request and no work of its own.
    runs.retain(|run| !run.pieces.is_empty() || run.total_ms > 0);
    SessionWork {
        session_id,
        runs,
        requests,
        truncated: window.truncated,
    }
}

impl RuntimeService {
    /// What the runs of a session spent their time and tokens on. It belongs to
    /// the session record, so it is not read while the record is turned off.
    pub fn session_work(&self, session_id: SessionId) -> Result<SessionWork, RuntimeError> {
        if !self
            .trajectory_enabled
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Err(RuntimeError::TrajectoryDisabled);
        }
        let window = self
            .store
            .session_work_window(self.project_id, session_id)?;
        Ok(session_work(session_id, window))
    }

    /// Keeps the place where older messages were summed up, for the chat. The
    /// summary itself is already in use, so a record that fails costs only its line.
    pub(super) fn mark_compaction(
        &self,
        session_id: SessionId,
        run_id: Option<RunId>,
        before: Option<RunId>,
        result: &CompactionResult,
    ) {
        if result.status != CompactionStatus::Success {
            return;
        }
        let Some(checkpoint) = self
            .store
            .summary_snapshot(self.project_id, session_id)
            .ok()
            .and_then(|snapshot| snapshot.checkpoint)
        else {
            return;
        };
        let tokens = |accounting: &Option<argentum_domain::context_budget::RequestAccounting>| {
            accounting
                .as_ref()
                .map(|accounting| accounting.accounted_input)
        };
        let mark = CompactionMark {
            id: checkpoint.id,
            session_id,
            run_id,
            before,
            created_at: OffsetDateTime::now_utc(),
            before_tokens: tokens(&result.before),
            after_tokens: tokens(&result.after),
            summary: (&checkpoint.narrative).into(),
            part: None,
            in_use: false,
            until: None,
        };
        self.keep_mark(mark);
    }

    /// The same for a summary of the messages from one on.
    pub(super) fn mark_part(
        &self,
        session_id: SessionId,
        result: &CompactionResult,
        narrative: &SummaryNarrative,
        part: SummarizedPart,
    ) {
        let Some(id) = result.checkpoint_id else {
            return;
        };
        self.keep_mark(CompactionMark {
            id,
            session_id,
            run_id: None,
            before: None,
            created_at: OffsetDateTime::now_utc(),
            before_tokens: result.before.as_ref().map(|side| side.accounted_input),
            after_tokens: result.after.as_ref().map(|side| side.accounted_input),
            summary: narrative.into(),
            part: Some(part),
            in_use: false,
            until: None,
        });
    }

    fn keep_mark(&self, mut mark: CompactionMark) {
        if self.store.record_compaction(self.project_id, &mark).is_ok() {
            mark.in_use = true;
            self.publish_transient(AppEvent::SessionCompacted(Box::new(mark)));
        }
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        ApprovalRequest, ApprovalScope, Capability, ModelUsage, Sha256Digest, TaskLifecycle,
        ToolCallId, ToolResultState, ToolTrace,
    };

    use super::*;

    fn record(second: i64, run_id: Option<RunId>, event: AppEvent) -> StoredEventRecord {
        StoredEventRecord {
            sequence: 1,
            occurred_at: OffsetDateTime::from_unix_timestamp(1_700_000_000 + second).unwrap(),
            run_id,
            event,
        }
    }

    #[test]
    fn a_run_says_what_its_time_went_to() {
        let (session, run) = (SessionId::new_v4(), RunId::new_v4());
        let status = |second, lifecycle| {
            let run_id = run;
            record(
                second,
                Some(run),
                AppEvent::RunStatusChanged { run_id, lifecycle },
            )
        };
        let approval = ApprovalRequest {
            id: ApprovalId::new_v4(),
            run_id: run,
            tool_id: "execute_shell".into(),
            action: "Run".into(),
            target: "cargo test".into(),
            binding: Sha256Digest("0".into()),
            reason: String::new(),
            capabilities: vec![Capability::ExecuteShell],
            scope: ApprovalScope::Once,
            expires_at: None,
        };
        let tool = ToolTrace {
            id: ToolCallId::new_v4(),
            run_id: run,
            tool_id: "execute_shell".into(),
            summary: "cargo test".into(),
            result: ToolResultState::Succeeded,
            duration_ms: Some(2_500),
            within: None,
        };
        let usage = AppEvent::ModelUsageUpdated {
            session_id: session,
            run_id: run,
            profile_id: "p".into(),
            model: "m".into(),
            usage: ModelUsage {
                input_tokens: 900,
                output_tokens: 40,
                total_tokens: 940,
                reasoning_tokens: None,
                cached_input_tokens: Some(700),
                context_window_tokens: None,
                turn_total: None,
            },
        };
        let records = vec![
            status(0, TaskLifecycle::Running),
            record(4, Some(run), usage),
            record(4, Some(run), AppEvent::ApprovalRequested(approval.clone())),
            record(
                10,
                None,
                AppEvent::ApprovalResolved {
                    approval_id: approval.id,
                    approved: true,
                },
            ),
            record(13, Some(run), AppEvent::ToolFinished(tool.clone())),
            status(15, TaskLifecycle::Complete),
            // A file that is put back later belongs to no run's time.
            record(900, Some(run), AppEvent::ApprovalRequested(approval)),
        ];
        let work = session_work(
            session,
            SessionEventWindow {
                records,
                truncated: false,
            },
        );
        assert_eq!(work.runs.len(), 1);
        let run = &work.runs[0];
        assert!(run.ended);
        assert_eq!(run.total_ms, 15_000);
        assert_eq!(
            run.pieces,
            [
                WorkPiece {
                    what: WorkKind::Waiting,
                    from_ms: 4_000,
                    to_ms: 10_000
                },
                WorkPiece {
                    what: WorkKind::Tool(tool),
                    from_ms: 10_500,
                    to_ms: 13_000
                },
            ]
        );
        assert_eq!(work.requests.len(), 1);
        assert_eq!(work.requests[0].cached_input_tokens, 700);
        // Its start was not recorded, so nothing is said about its time.
        assert_eq!(work.requests[0].took_ms, None);
    }
}
