// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A question on the side.
//!
//! The model reads the chat and answers one question about it. Neither the
//! question nor the answer becomes a part of the chat, and nothing is done: a
//! tool call in the reply is dropped, never run. That is why it can be asked
//! while a run works in the same chat.
//!
//! The request has the same start as the chat's own requests, with the same
//! tool list, so a provider that caches the start of a request reads it from
//! there.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use argentum_domain::model_tiers::ModelStep;
use argentum_domain::session_work::SideWork;
use argentum_domain::{
    goal_accounting::ObservedUsage, AppEvent, ProviderKind, ProviderProfile, RunId, SessionId,
};
use argentum_providers::{
    ModelMessage, ModelMessageRole, ModelProvider, ModelRequest, ModelToolExchange,
    PreparedProviderRequest, ProviderEvent, ProviderRequestValidation, ProviderRetryClass,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::{instructions, retry, trim, working_context, RuntimeError, RuntimeService};

/// The longest question, in bytes.
pub const MAX_ASIDE_BYTES: usize = 16 * 1024;
/// How many earlier questions of the same talk go along.
const MAX_EARLIER: usize = 8;
/// An answer that grew longer than this is cut there.
const MAX_ANSWER_BYTES: usize = 256 * 1024;
/// How long the model may say nothing.
const SILENCE: Duration = Duration::from_secs(120);

const RULES: &str = "This is a question on the side about the conversation above. Answer it now, shortly and directly, from what is already here. No tool can be used for it and nothing can be done: do not call tools and do not promise work. If the conversation does not hold the answer, say so. The work of the conversation goes on without this question.";

/// One question with its answer.
#[derive(Clone, PartialEq, Eq)]
pub struct AsideTurn {
    pub question: String,
    pub answer: String,
}

/// What comes in while the model answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsideNews<'a> {
    /// The model thinks before it says something.
    Thinking,
    Text(&'a str),
    /// The connection broke. The answer starts again.
    Again,
}

/// How a question on the side ended.
#[derive(Clone, PartialEq, Eq)]
pub struct AsideAnswer {
    pub text: String,
    pub model: String,
    pub tokens: Option<u64>,
}

/// What a run has said and done so far. It is not stored as a part of the
/// context until the run is over.
pub(super) struct RunSoFar {
    run_id: RunId,
    messages: Vec<ModelMessage>,
}

pub(super) type RunsSoFar = Arc<Mutex<BTreeMap<SessionId, RunSoFar>>>;

fn message(role: ModelMessageRole, content: String) -> ModelMessage {
    ModelMessage {
        role,
        content,
        tool_exchange: None,
    }
}

/// What came in for one request.
#[derive(Default)]
struct Heard {
    text: String,
    usage: Option<ObservedUsage>,
    bad_usage: bool,
    wanted_tool: bool,
    completed: bool,
}

impl RuntimeService {
    /// Keeps what a run sends to the model, for a question asked meanwhile.
    pub(super) fn keep_run_so_far(
        &self,
        session_id: SessionId,
        run_id: RunId,
        earlier: &[ModelMessage],
        prompt: &str,
        exchanges: &[ModelToolExchange],
    ) {
        let mut messages = earlier.to_vec();
        messages.push(message(ModelMessageRole::User, prompt.to_owned()));
        messages.extend(exchanges.iter().map(|exchange| ModelMessage {
            role: ModelMessageRole::Assistant,
            content: String::new(),
            tool_exchange: Some(exchange.clone()),
        }));
        // These belong to the requests of the run alone.
        for exchange in messages
            .iter_mut()
            .filter_map(|message| message.tool_exchange.as_mut())
        {
            exchange.assistant_continuation = None;
            exchange.chatgpt_continuation = None;
            exchange.claude_continuation = None;
        }
        if let Ok(mut runs) = self.runs_so_far.lock() {
            runs.insert(session_id, RunSoFar { run_id, messages });
        }
    }

    pub(super) fn forget_run_so_far(&self, session_id: SessionId, run_id: RunId) {
        if let Ok(mut runs) = self.runs_so_far.lock() {
            if runs
                .get(&session_id)
                .is_some_and(|run| run.run_id == run_id)
            {
                runs.remove(&session_id);
            }
        }
    }

    /// Asks the model of a chat something about it. The question and the answer
    /// are not stored; only what the request used is.
    pub async fn ask_aside(
        &self,
        session_id: SessionId,
        earlier: &[AsideTurn],
        question: &str,
        cancellation: &CancellationToken,
        mut tell: impl FnMut(AsideNews<'_>) + Send,
    ) -> Result<AsideAnswer, RuntimeError> {
        let question = question.trim();
        if question.is_empty() || question.len() > MAX_ASIDE_BYTES {
            return Err(RuntimeError::Aside(
                "a question on the side has 1 to 16384 bytes",
            ));
        }
        let selected = self
            .store
            .selected_provider_profile(self.project_id)?
            .ok_or(RuntimeError::NoProvider)?;
        self.ensure_within_spend_limit(&selected.id)?;
        let selected_budget = self.resolve_model_budget(&selected)?;
        let (profile, budget) = match self.session_model(session_id, &selected)? {
            Some(model) => {
                let (profile, budget, _) = self.session_model_route(
                    ModelStep::Planning,
                    &selected,
                    &selected_budget,
                    &model,
                )?;
                (profile, budget)
            }
            None => (selected.clone(), selected_budget),
        };
        let provider = self.providers.provider_for_profile(&selected)?;
        let provider = self.provider_for_route(&provider, &selected, &profile)?;
        argentum_providers::set_thinking_mode(self.store.load_ui_preferences()?.thinking);

        let request = self.aside_request(session_id, earlier, question, &profile, &budget)?;
        let mut prepared =
            self.prepare_context_request(provider.as_ref(), &profile, &budget, request)?;
        let mut validation = provider.validate_prepared_request(&prepared).await?;
        let mut accounting = prepared.accounting().clone();
        self.apply_provider_request_validation(&budget, &mut accounting, &validation)?;
        if !accounting.fits {
            let (shorter, _) = trim::trim_old_tool_output(prepared.request())
                .ok_or(RuntimeError::ContextTokenCapacity)?;
            prepared =
                self.prepare_context_request(provider.as_ref(), &profile, &budget, shorter)?;
            validation = provider.validate_prepared_request(&prepared).await?;
            accounting = prepared.accounting().clone();
            self.apply_provider_request_validation(&budget, &mut accounting, &validation)?;
            if !accounting.fits {
                return Err(RuntimeError::ContextTokenCapacity);
            }
        }

        self.side_answer(
            (session_id, SideWork::Aside),
            &profile,
            provider,
            (Arc::new(prepared), validation),
            cancellation,
            &mut tell,
        )
        .await
    }

    /// Sends a request that is no part of a run, and counts what it used. A connection
    /// that breaks is tried again.
    pub(super) async fn side_answer(
        &self,
        (session_id, purpose): (SessionId, SideWork),
        profile: &ProviderProfile,
        provider: Arc<dyn ModelProvider>,
        (prepared, validation): (Arc<PreparedProviderRequest>, ProviderRequestValidation),
        cancellation: &CancellationToken,
        tell: &mut (impl FnMut(AsideNews<'_>) + Send),
    ) -> Result<AsideAnswer, RuntimeError> {
        // It is no run. The number only tells the records of one answer apart.
        let number = RunId::new_v4();
        let mut attempt: u8 = 1;
        let mut waited = Duration::ZERO;
        loop {
            let (heard, result) = self
                .hear_aside(
                    provider.clone(),
                    prepared.clone(),
                    validation.clone(),
                    cancellation,
                    tell,
                )
                .await;
            if let (Some(usage), false) = (heard.usage.as_ref(), heard.bad_usage) {
                self.emit_scoped(
                    AppEvent::CompactionUsageRecorded {
                        session_id,
                        run_id: number,
                        profile_id: profile.id.clone(),
                        model: profile.model.clone(),
                        usage: usage.clone(),
                        purpose,
                    },
                    Some(session_id),
                    None,
                )?;
            }
            let error = match result {
                Ok(()) if !heard.text.trim().is_empty() => {
                    return Ok(AsideAnswer {
                        text: heard.text.trim().to_owned(),
                        model: profile.model.clone(),
                        tokens: heard.usage.map(|usage| usage.total_tokens),
                    });
                }
                Ok(()) if heard.wanted_tool => {
                    return Err(RuntimeError::Aside(
                        "the answer needs a tool, and a question on the side has none",
                    ));
                }
                Ok(()) => return Err(RuntimeError::Aside("the model gave no answer")),
                Err(error) => error,
            };
            let planned = match &error {
                RuntimeError::Provider(why) if attempt < retry::MAX_ATTEMPTS => retry::class(why)
                    .and_then(|class| {
                        let after = match class {
                            ProviderRetryClass::TransientHttpStatus { retry_after_ms, .. } => {
                                retry_after_ms
                            }
                            _ => None,
                        };
                        retry::planned_delay(number, attempt, after, waited)
                    }),
                _ => None,
            };
            let Some(delay) = planned else {
                return Err(error);
            };
            match retry::wait(delay, cancellation, &self.shutdown_cancellation, None).await {
                retry::WaitOutcome::Ready => {
                    attempt += 1;
                    waited += delay;
                    tell(AsideNews::Again);
                }
                _ => return Err(RuntimeError::Aside("the question was taken back")),
            }
        }
    }

    /// The chat as its next request would hold it, with the question at the end.
    fn aside_request(
        &self,
        session_id: SessionId,
        earlier: &[AsideTurn],
        question: &str,
        profile: &argentum_domain::ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
    ) -> Result<ModelRequest, RuntimeError> {
        let policy = self.load_execution_policy()?;
        let mut system = self.model_host_guidance(
            Some(profile),
            &policy,
            false,
            false,
            None,
            Some((session_id, None)),
        )?;
        self.ensure_instruction_policy(&policy)?;
        let mut instructions = instructions::InstructionRun::new(std::path::Path::new(""))?;
        let there = self.near_folder_of(session_id);
        system.push_str(&instructions.project(&there.workspace)?.serialized);

        let with_tools = matches!(
            profile.kind,
            ProviderKind::OpenAiCompatible | ProviderKind::LocalLmStudio
        );
        let (running, mut added) = {
            let runs = self
                .runs_so_far
                .lock()
                .map_err(|_| RuntimeError::StateLockPoisoned)?;
            match runs.get(&session_id) {
                Some(run) => (Some(run.run_id), run.messages.clone()),
                None => (None, Vec::new()),
            }
        };
        if !with_tools {
            added.retain(|message| message.tool_exchange.is_none());
        }
        for turn in earlier.iter().rev().take(MAX_EARLIER).rev() {
            added.push(message(ModelMessageRole::User, turn.question.clone()));
            added.push(message(ModelMessageRole::Assistant, turn.answer.clone()));
        }
        let added_bytes = serde_json::to_vec(&added)
            .map_err(|_| RuntimeError::ContextCapacity)?
            .len();
        let prompt = format!("{RULES}\n\n{question}");
        let bounds = self.history_bounds(session_id, profile, Some(budget));
        let room = working_context::history_budget(&system, &prompt, &[], bounds)?
            .checked_sub(added_bytes)
            .ok_or(RuntimeError::ContextCapacity)?;
        let mut history = self
            .project_working_context(session_id, running, room, with_tools, bounds)?
            .messages;
        let excess = (history.len() + added.len()).saturating_sub(bounds.messages);
        history.drain(..excess.min(history.len()));
        history.extend(added);
        Ok(ModelRequest {
            prompt_images: Vec::new(),
            disable_thinking: false,
            require_tool_call: false,
            continuation_scope: None,
            output_limit: budget.requested_output_tokens,
            model: profile.model.clone(),
            system: Some(system),
            history,
            prompt,
            tools: if with_tools {
                self.model_tool_definitions()?
            } else {
                Vec::new()
            },
            tool_exchanges: Vec::new(),
        })
    }

    /// Sends one request and hears it out.
    async fn hear_aside(
        &self,
        provider: Arc<dyn ModelProvider>,
        prepared: Arc<PreparedProviderRequest>,
        validation: ProviderRequestValidation,
        cancellation: &CancellationToken,
        tell: &mut (impl FnMut(AsideNews<'_>) + Send),
    ) -> (Heard, Result<(), RuntimeError>) {
        let (sender, mut receiver) = mpsc::channel(64);
        // It also ends when the one who asked goes away and this is dropped.
        let stop = cancellation.child_token();
        let _stops = stop.clone().drop_guard();
        let work = tokio::spawn(async move {
            provider
                .stream_prepared_validated_with_cancellation(&prepared, &validation, sender, stop)
                .await
        });
        let mut heard = Heard::default();
        let failed = loop {
            let event = tokio::select! {
                biased;
                _ = self.shutdown_cancellation.cancelled() => {
                    break Some("the question was taken back");
                }
                _ = cancellation.cancelled() => break Some("the question was taken back"),
                event = tokio::time::timeout(SILENCE, receiver.recv()) => event,
            };
            match event {
                Err(_) => break Some("the model did not answer in time"),
                Ok(None) => break None,
                Ok(Some(event)) => heard.take(event, tell),
            }
        };
        if let Some(why) = failed {
            work.abort();
            return (heard, Err(RuntimeError::Aside(why)));
        }
        let result = match work.await {
            Ok(Ok(())) if heard.completed => Ok(()),
            Ok(Ok(())) => Err(RuntimeError::Aside("the answer broke off")),
            Ok(Err(error)) => Err(RuntimeError::Provider(error)),
            Err(_) => Err(RuntimeError::Aside("the request failed")),
        };
        (heard, result)
    }
}

impl Heard {
    fn take(&mut self, event: ProviderEvent, tell: &mut impl FnMut(AsideNews<'_>)) {
        match event {
            ProviderEvent::Delta(text) => {
                let room = MAX_ANSWER_BYTES.saturating_sub(self.text.len());
                let mut end = text.len().min(room);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                if end > 0 {
                    self.text.push_str(&text[..end]);
                    tell(AsideNews::Text(&text[..end]));
                }
            }
            ProviderEvent::ReasoningDelta(_) if self.text.is_empty() => tell(AsideNews::Thinking),
            ProviderEvent::ToolCall(_) => self.wanted_tool = true,
            ProviderEvent::UsageObservation(usage) if usage.validate().is_ok() => {
                self.usage = Some(usage);
            }
            ProviderEvent::UsageObservation(_) => self.bad_usage = true,
            ProviderEvent::UsageUncertain => self.bad_usage = true,
            ProviderEvent::Completed => self.completed = true,
            _ => {}
        }
    }
}
