// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One summary for a message the owner chose and everything after it.
//!
//! The messages before it stay as they are, so the model still reads the start of the
//! session word for word. A long part takes several requests: each one gets the summary
//! so far and the next messages.

use argentum_domain::context_summary::{
    CompactionResult, CompactionStatus, SourceCoverage, SummaryNarrative, MAX_SUMMARY_BYTES,
};
use argentum_domain::session_work::SummarizedPart;
use argentum_domain::{AppEvent, RunId};
use argentum_store::{NewPart, MAX_PART_TEXT_BYTES};
use uuid::Uuid;

use super::{
    coverage_limit, ensure_compaction_runtime_evidence, fallback_allowed, nameable, newest_anchors,
    no_op, public_failure_reason, working_context, RuntimeError, RuntimeService, SummaryReply,
    SummaryWork, MAX_SUMMARY_PASSES, SIDE_SUMMARY_FAILED,
};
use crate::instructions::InstructionRun;

/// Bytes of proof kept beside the summary, so that it stays well under its bound.
const ANCHOR_BYTES: usize = MAX_PART_TEXT_BYTES - MAX_SUMMARY_BYTES - 4 * 1024;

/// What the summary of a part came to.
struct Told {
    narrative: SummaryNarrative,
    anchors: Vec<serde_json::Value>,
    reply: SummaryReply,
}

/// Why there is no summary.
enum Untold {
    /// The side model for summaries failed, this one.
    Side(String),
    Other(RuntimeError),
}

impl<E: Into<RuntimeError>> From<E> for Untold {
    fn from(error: E) -> Self {
        Self::Other(error.into())
    }
}

impl RuntimeService {
    pub(super) async fn summarize_from(
        &self,
        work: SummaryWork<'_>,
        first: RunId,
        instruction_run: &mut InstructionRun,
    ) -> Result<CompactionResult, RuntimeError> {
        let _activity = self.free_context()?;
        let done = Box::pin(self.summarize_from_with(&work, first, true, instruction_run)).await;
        let from_model = match done {
            Ok(result) => return Ok(result),
            Err(Untold::Other(error)) => return Err(error),
            Err(Untold::Side(model)) => model,
        };
        self.emit_for_run(
            AppEvent::ModelFallback {
                session_id: work.session,
                run_id: work.operation,
                from_model,
                to_model: work.profile.model.clone(),
                reason: "the side model for summaries failed, so the selected model was used"
                    .into(),
            },
            work.operation,
        )?;
        // The record of it changed the session, so everything is read again.
        match Box::pin(self.summarize_from_with(&work, first, false, instruction_run)).await {
            Ok(result) => Ok(result),
            Err(Untold::Other(error)) => Err(error),
            Err(Untold::Side(_)) => Err(RuntimeError::ContextCompaction(SIDE_SUMMARY_FAILED)),
        }
    }

    async fn summarize_from_with(
        &self,
        work: &SummaryWork<'_>,
        first: RunId,
        use_side: bool,
        instruction_run: &mut InstructionRun,
    ) -> Result<CompactionResult, Untold> {
        let still_wanted =
            || !work.cancellation.is_cancelled() && !self.shutdown_cancellation.is_cancelled();
        if !still_wanted() {
            return Err(RuntimeError::ContextCompaction("cancelled").into());
        }
        let policy = self.load_execution_policy()?;
        self.name_context_access(&policy)?;
        let snapshot = self.store.summary_snapshot(self.project_id, work.session)?;
        let runs = self.store.runs_from(self.project_id, work.session, first)?;
        let Some(last) = runs.last().copied() else {
            return Ok(no_op("That message is already part of a summary"));
        };
        let byte_budget = working_context::history_budget(
            work.base.system.as_deref().unwrap_or(""),
            &work.base.prompt,
            &work.base.tool_exchanges,
            work.bounds,
        )?;
        let capabilities = self.providers.resolve_capabilities(work.profile)?;
        let projected = self.project_working_context(
            work.session,
            None,
            byte_budget,
            capabilities.capabilities.structured_tools
                == argentum_providers::CapabilitySupport::Supported,
            work.bounds,
        )?;
        let groups = projected.groups;
        let Some(start) = groups
            .iter()
            .position(|group| group.place.is_some_and(|run| runs.contains(&run)))
        else {
            return Ok(no_op("There is nothing to summarize from that message on"));
        };
        if projected.preview.unsummarized_sources > 0
            && start == usize::from(groups[0].host_summary)
        {
            return Ok(no_op(
                "The model cannot read everything after that message at once; choose a later one",
            ));
        }
        let history = |groups: &[working_context::ProjectedGroup]| {
            groups.iter().map(|group| group.message.clone()).collect()
        };
        let mut request = work.base.clone();
        request.history = history(&groups);
        let before = self.accounted(work, &request).await?;
        let dense = before.accounted_input / 2 > work.budget.usable_context_tokens;

        let told = match self
            .tell_part(work, &groups[start..], dense, use_side, instruction_run)
            .await
        {
            Ok(told) => told,
            Err(Untold::Other(
                error @ (RuntimeError::ContextCompaction(_) | RuntimeError::Provider(_)),
            )) if still_wanted() => {
                return Ok(CompactionResult {
                    status: CompactionStatus::Failed,
                    reason: public_failure_reason(&error),
                    checkpoint_id: None,
                    source_references: Vec::new(),
                    before: Some(before),
                    after: None,
                    summarizer_accounting: None,
                    observed_usage: None,
                });
            }
            Err(error) => return Err(error),
        };
        let id = Uuid::new_v4();
        let text = working_context::part_text(id, runs.len(), &told.narrative, &told.anchors);
        request.history = history(&groups[..start]);
        request
            .history
            .push(working_context::part_message(text.clone()));
        let after = self.accounted(work, &request).await?;
        let mut result = CompactionResult {
            status: CompactionStatus::Failed,
            reason: public_failure_reason(&RuntimeError::ContextCompaction(
                "the summary is not shorter than the messages",
            )),
            checkpoint_id: None,
            source_references: Vec::new(),
            before: Some(before),
            after: Some(after),
            summarizer_accounting: Some(told.reply.accounting),
            observed_usage: told.reply.usage,
        };
        let input = |side: &Option<argentum_domain::context_budget::RequestAccounting>| {
            side.as_ref().map(|side| side.accounted_input)
        };
        if input(&result.after) >= input(&result.before) {
            return Ok(result);
        }
        // Counting tokens can take a while. Look again before anything changes.
        if work.provider.capability_runtime_evidence().await? != work.runtime_evidence
            || self.providers.resolve_capabilities(work.profile)?.identity != work.identity
            || self.context_system_for_policy(instruction_run, &self.instruction_policy()?, None)?
                != work.base.system.clone().unwrap_or_default()
            || !self.route_is_current(None, work.profile, work.budget)?
        {
            return Err(
                RuntimeError::ContextCompaction("profile, policy or instructions changed").into(),
            );
        }
        self.store.ensure_run_generation(work.operation)?;
        let instruction_check = instruction_run.check();
        self.store
            .summarize_part_if(
                snapshot.token,
                &NewPart {
                    id,
                    project: self.project_id,
                    session: work.session,
                    runs: &runs,
                    access: &self.context_access_digest(&policy),
                    text: &text,
                },
                || {
                    still_wanted()
                        && instruction_check
                            .changed(&self.workspace)
                            .is_ok_and(|changed| !changed)
                },
            )
            .map_err(|_| {
                RuntimeError::ContextCompaction("storage or snapshot conflict prevented activation")
            })?;
        result.status = CompactionStatus::Success;
        result.reason = "Summarized that message and all after it; the originals are kept".into();
        result.checkpoint_id = Some(id);
        self.mark_part(
            work.session,
            &result,
            &told.narrative,
            SummarizedPart {
                first,
                last,
                messages: u32::try_from(runs.len()).unwrap_or(u32::MAX),
            },
        );
        Ok(result)
    }

    async fn accounted(
        &self,
        work: &SummaryWork<'_>,
        request: &argentum_providers::ModelRequest,
    ) -> Result<argentum_domain::context_budget::RequestAccounting, RuntimeError> {
        let mut accounting = self.account_context_request(work.profile, work.budget, request)?;
        let validation = work.provider.validate_request(request).await?;
        ensure_compaction_runtime_evidence(&validation, &work.runtime_evidence)?;
        self.apply_provider_request_validation(work.budget, &mut accounting, &validation)?;
        Ok(accounting)
    }

    /// Has the model go through the messages, with as many requests as that takes.
    async fn tell_part(
        &self,
        work: &SummaryWork<'_>,
        groups: &[working_context::ProjectedGroup],
        dense: bool,
        use_side: bool,
        instruction_run: &mut InstructionRun,
    ) -> Result<Told, Untold> {
        let mut told: Option<Told> = None;
        let mut next = 0;
        for _ in 0..MAX_SUMMARY_PASSES {
            let mut window: Vec<_> = told
                .iter()
                .map(|told| working_context::earlier_summary(&told.narrative))
                .collect();
            let earlier = window.len();
            window.extend_from_slice(&groups[next..]);
            let carry = earlier > 0;
            let named = nameable(&window, carry, coverage_limit(work.budget, work.bounds));
            let input = self
                .widest_request(work, &window[..named], carry, dense, 0, use_side)
                .await?;
            let reply = Box::pin(self.ask_for_summary(work, &input, instruction_run)).await?;
            self.emit_summary_usage(
                work.session,
                work.operation,
                reply.usage.as_ref(),
                &reply.accounting,
            )?;
            let read = match reply.text {
                Ok(ref text) => self.read_summary(work, &input.coverage, text, instruction_run),
                Err(error) if input.side && fallback_allowed(&error) => {
                    Err(RuntimeError::ContextCompaction(SIDE_SUMMARY_FAILED))
                }
                Err(error) => return Err(error.into()),
            };
            let narrative = match read {
                Ok(narrative) => narrative,
                Err(error) if input.side && fallback_allowed(&error) => {
                    return Err(Untold::Side(input.prepared.request().model.clone()));
                }
                Err(error) => return Err(error.into()),
            };
            let mut anchors = told.map_or_else(Vec::new, |told| told.anchors);
            anchors.extend(input.anchors);
            let named: &[SourceCoverage] = &[];
            told = Some(Told {
                narrative,
                anchors: newest_anchors(named, &anchors, ANCHOR_BYTES)?,
                reply: SummaryReply {
                    text: Ok(String::new()),
                    ..reply
                },
            });
            next += input.covered_groups - earlier;
            if next == groups.len() {
                return Ok(told.ok_or(RuntimeError::ContextCompaction("no summary candidate"))?);
            }
        }
        Err(RuntimeError::ContextCompaction(
            "the part is too long for one summary; choose a later message",
        )
        .into())
    }
}
