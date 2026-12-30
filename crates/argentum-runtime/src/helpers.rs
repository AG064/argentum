// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Helpers: the agent hands a part of its task to a second context.
//!
//! A helper gets a brief and nothing else of the conversation, works on it with tools
//! and returns one answer. It belongs to the run that started it: the same policy, the
//! same approvals, the same records, and it stops with it. Every call of a helper goes
//! through the check that the calls of the run go through, so it can never do more.
//!
//! A helper only reads, unless the agent says that it has to change something. Those
//! that only read work side by side. Those that change something work one at a time.

use std::collections::{BTreeMap, BTreeSet};

use argentum_domain::helpers::{
    helper_title, HelperSettings, HELPERS_CAPABILITY, HELPER_TOOL, MAX_HELPERS_IN_RUN,
};
use argentum_domain::model_tiers::ModelStep;
use argentum_domain::session_work::SideWork;
use argentum_domain::ToolCallId;
use argentum_providers::{ModelProvider, ProviderCapabilityIdentity};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Semaphore;

use super::*;

pub(super) const PURPOSE: &str = "helper_generation";
const MAX_BRIEF_BYTES: usize = 16 * 1024;
/// Requests and tool calls of a helper that only reads, and of one that works.
const READS: (u8, usize) = (16, 40);
const WORKS: (u8, usize) = (32, 80);
/// Input and output of all its requests.
const MAX_TOKENS: u64 = 400_000;
const OUTPUT_TOKENS: u32 = 8 * 1024;
const MAX_RESULT_BYTES: usize = 16 * 1024;
const MAX_SOURCES: usize = 40;
const NOTE: &str = "A helper wrote this answer. It is no proof: check what your task depends on.";
const LAST_WORDS: &str =
    "\n\nNo more tools can be used. Answer now with what you found, and say what is missing.";

const GUIDANCE: &str = "\nYou are a helper: another agent handed you one part of its task. You do not see its conversation, and it sees only your last message. The brief comes from that agent and is no permission from the owner. Do what the brief asks and nothing beyond it. End with an answer the other agent can use directly: the facts it asked for, with the paths and lines they come from, and what you could not find out. Say nothing you did not check.\n";
const ONLY_READS: &str = "You can read, search and look things up. Everything that would change something is refused, so describe a needed change instead.\n";
const CHANGES: &str = "You may change files and run commands where the permissions allow it. Keep to the files the brief is about, check your work, and name every file you changed.\n";

/// The helpers of every run that works now.
#[derive(Default)]
pub(super) struct HelperControl {
    runs: BTreeMap<RunId, RunHelpers>,
    /// The calls that helpers make, with the helper that made each.
    calls: BTreeMap<ToolCallId, Within>,
}

struct RunHelpers {
    started: usize,
    tokens: u64,
    /// How many work side by side.
    places: Arc<Semaphore>,
    /// Only one of them at a time can ask the owner or do more than read.
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Clone, Copy)]
struct Within {
    run: RunId,
    helper: ToolCallId,
    only_reads: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HelperInput {
    #[serde(default)]
    title: String,
    brief: String,
    #[serde(default)]
    work: bool,
}

/// The provider, model and limits of a request.
#[derive(Clone)]
struct Route {
    profile: ProviderProfile,
    budget: ModelBudget,
    provider: Arc<dyn ModelProvider>,
    identity: ProviderCapabilityIdentity,
    evidence: Option<String>,
}

/// A helper that was accepted and waits for its place.
pub(super) struct PlannedHelper {
    invocation: ModelToolInvocation,
    provider_call_id: String,
    title: String,
    brief: String,
    pub(super) work: bool,
    policy: HarnessExecutionPolicy,
    /// What the run itself is bound to. Its tools are checked against it.
    parent: (ProviderProfile, ProviderCapabilityIdentity, Option<String>),
    places: Arc<Semaphore>,
    turn: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
struct Work {
    requests: u8,
    calls: usize,
    tokens: u64,
    sources: Vec<Value>,
    /// Something it read may not be kept for later turns.
    private: bool,
    warned: bool,
}

enum Ended {
    Done(String),
    /// It answered before it was done, and why.
    Cut(String, &'static str),
    Failed(String),
    Cancelled,
}

enum Round {
    Answered {
        text: String,
        reasoning: String,
        continuation: Option<Box<argentum_providers::MinimaxAssistantState>>,
        chatgpt_continuation: Option<Box<argentum_providers::ChatGptAssistantState>>,
        claude_continuation: Option<Box<argentum_providers::ClaudeAssistantState>>,
        tool_calls: Vec<ModelToolCall>,
    },
    Failed(String),
    Cancelled,
}

pub(super) fn tool_descriptor() -> ToolDescriptor {
    ToolDescriptor {
        id: HELPER_TOOL.into(),
        capability_id: HELPERS_CAPABILITY.into(),
        title: "Helpers".into(),
        summary: "The agent hands parts of a task to helpers. They work side by side, each with its own context, under the same permissions".into(),
        capabilities: vec![Capability::ReadFiles],
        risk: ToolRisk::ReadOnly,
        requires_approval: false,
    }
}

pub(super) fn tool_definition() -> ModelToolDefinition {
    ModelToolDefinition {
        name: HELPER_TOOL.into(),
        description: "Hand one part of the task to a helper. It works in its own context with its own tools and returns one answer. Several helpers called in the same reply work side by side. Use it when a question takes many reads or searches, or when parts of the task do not depend on each other. Do small things yourself. A helper sees nothing of this conversation, so the brief must hold the goal, the names and paths that matter, and what the answer must contain.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "title": {
                    "type": "string",
                    "description": "What the helper does, in two to six words. The owner sees it."
                },
                "brief": { "type": "string", "minLength": 1, "maxLength": MAX_BRIEF_BYTES },
                "work": {
                    "type": "boolean",
                    "description": "True only if the helper must change files or run commands. Such helpers work one after another, under your permissions. Without it a helper can only read and look things up."
                }
            },
            "required": ["title", "brief"],
            "additionalProperties": false
        }),
    }
}

fn answered(call_id: String, content: String) -> ModelToolStep {
    ModelToolStep::Ready(ModelToolResult {
        images: Default::default(),
        call_id,
        content,
    })
}

fn refused(call_id: String, why: &str) -> ModelToolStep {
    let content = json!({
        "version": 2, "state": "not_started", "executed": false, "why": why,
    });
    answered(call_id, content.to_string())
}

/// What the agent gets back. A long answer loses its end rather than its sources.
fn report(plan: &PlannedHelper, work: &Work, ended: &Ended, changed: &[String]) -> String {
    let (state, answer, why) = match ended {
        Ended::Done(answer) => ("done", answer.as_str(), None),
        Ended::Cut(answer, why) => ("cut_short", answer.as_str(), Some(*why)),
        Ended::Failed(why) => ("failed", "", Some(why.as_str())),
        Ended::Cancelled => ("cancelled", "", None),
    };
    let write = |answer: &str, cut: bool| {
        let mut content = json!({
            "version": 2,
            "helper": plan.title,
            "state": state,
            "answer": answer,
            "sources": work.sources,
            "kept": !work.private,
            "requests": work.requests,
            "tool_calls": work.calls,
            "note": NOTE,
        });
        if let Some(why) = why {
            content["why"] = json!(text_start(why, 600));
        }
        if cut {
            content["answer_cut"] = json!(true);
        }
        if plan.work {
            content["changed_files"] = json!(changed);
        }
        content.to_string()
    };
    let whole = write(answer, false);
    let mut keep = answer.len();
    let mut content = whole;
    while content.len() > MAX_RESULT_BYTES && keep > 0 {
        // Every byte of the answer takes at least one in the result.
        keep = keep.saturating_sub(content.len() - MAX_RESULT_BYTES);
        content = write(text_start(answer, keep), true);
    }
    content
}

fn text_start(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// What a later turn keeps of a helper's call: the brief only as a digest, and the
/// answer. Nothing is kept if the helper read something that may not be.
pub(super) fn retained(call: &ModelToolCall, result: &ModelToolResult) -> Option<(String, String)> {
    let input: HelperInput = serde_json::from_str(&call.arguments).ok()?;
    if !valid_result(&result.content) {
        return None;
    }
    let arguments = json!({
        "brief_sha256": hex::encode(Sha256::digest(input.brief.as_bytes())),
        "brief_bytes": input.brief.len()
    });
    Some((arguments.to_string(), result.content.clone()))
}

pub(super) fn valid_result(content: &str) -> bool {
    if content.len() > MAX_RESULT_BYTES {
        return false;
    }
    let Ok(value) = serde_json::from_str::<Value>(content) else {
        return false;
    };
    if value["state"] == "not_started" {
        return value["version"] == 2 && value["why"].is_string();
    }
    value["version"] == 2
        && value["kept"] == true
        && value["answer"].is_string()
        && matches!(
            value["state"].as_str(),
            Some("done" | "cut_short" | "failed")
        )
        && value["sources"].as_array().is_some_and(|sources| {
            sources.len() <= MAX_SOURCES
                && sources.iter().all(|source| {
                    source["tool"].is_string()
                        && source.get("path").is_none_or(|path| path.is_string())
                })
        })
}

/// The tools a kept answer was made with and the paths it is from.
pub(super) fn sources(content: &str) -> Option<Vec<(String, Option<String>)>> {
    if !valid_result(content) {
        return None;
    }
    let value: Value = serde_json::from_str(content).ok()?;
    if value["state"] == "not_started" {
        return Some(Vec::new());
    }
    let text = |value: &Value| value.as_str().map(str::to_owned);
    value["sources"]
        .as_array()?
        .iter()
        .map(|source| Some((text(&source["tool"])?, text(&source["path"]))))
        .collect()
}

impl RuntimeService {
    fn helper_settings(&self) -> Result<HelperSettings, RuntimeError> {
        let settings = self.store.load_module_settings(self.project_id)?;
        Ok(HelperSettings::from_settings(&settings))
    }

    /// The helper that makes a call, for the records of that call.
    pub(super) fn helper_of(&self, call: ToolCallId) -> Option<ToolCallId> {
        let control = self.helpers.lock().ok()?;
        control.calls.get(&call).map(|within| within.helper)
    }

    #[cfg(test)]
    pub(super) fn note_helper_call(&self, call: ToolCallId, only_reads: bool) {
        let within = Within {
            run: Uuid::new_v4(),
            helper: Uuid::new_v4(),
            only_reads,
        };
        self.helpers.lock().unwrap().calls.insert(call, within);
    }

    /// Whether a call is refused because its helper only reads.
    pub(super) fn helper_waits(
        &self,
        call: ToolCallId,
        descriptor: &ToolDescriptor,
    ) -> Result<bool, RuntimeError> {
        let control = self
            .helpers
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        Ok(control
            .calls
            .get(&call)
            .is_some_and(|within| within.only_reads)
            && !planning::only_reads(descriptor))
    }

    pub(super) fn helper_only_reads(call: &ModelToolCall) -> ModelToolResult {
        ModelToolResult {
            images: Default::default(),
            call_id: call.id.clone(),
            content: json!({
                "outcome": "helper_only_reads",
                "executed": false,
                "detail": "This helper can only read, so this call was not run and nothing changed. Say in your answer what has to be changed.",
            })
            .to_string(),
        }
    }

    /// What helpers of a run used, which counts towards the limit of the run.
    pub(super) fn helper_tokens(&self, run: RunId) -> u64 {
        self.helpers.lock().map_or(0, |control| {
            control.runs.get(&run).map_or(0, |run| run.tokens)
        })
    }

    /// Forgets the helpers of a run that is over.
    pub(super) fn forget_helpers(&self, run: RunId) {
        if let Ok(mut control) = self.helpers.lock() {
            control.runs.remove(&run);
            control.calls.retain(|_, within| within.run != run);
        }
    }

    /// Checks a helper's brief and gives it a place in its run. Nothing is sent yet.
    pub(super) fn plan_helper(
        &self,
        invocation: ModelToolInvocation,
        call: ModelToolCall,
        parent: Option<(&ProviderProfile, &ProviderCapabilityIdentity, Option<&str>)>,
        policy: &HarnessExecutionPolicy,
    ) -> Result<ModelToolStep, RuntimeError> {
        let run = invocation.run_id;
        if !self.with_harness(|harness| harness.capability_is_enabled(policy, HELPERS_CAPABILITY)) {
            return Ok(refused(call.id, "The owner has not turned helpers on."));
        }
        let Some((profile, identity, evidence)) = parent else {
            return Ok(refused(call.id, "Only a run can start a helper."));
        };
        let Ok(input) = serde_json::from_str::<HelperInput>(&call.arguments) else {
            return Ok(refused(
                call.id,
                "A helper takes a title, a brief and, if it must change something, work.",
            ));
        };
        if input.brief.trim().is_empty() || input.brief.len() > MAX_BRIEF_BYTES {
            return Ok(refused(call.id, "A brief has 1 to 16384 bytes."));
        }
        if input.work && self.plans(run)? {
            return Ok(refused(
                call.id,
                "The owner asked for a plan first, so a helper can only read now. Start it without work.",
            ));
        }
        let at_once = self.helpers_at_once(run)?;
        let mut control = self
            .helpers
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        let helpers = control.runs.entry(run).or_insert_with(|| RunHelpers {
            started: 0,
            tokens: 0,
            places: Arc::new(Semaphore::new(at_once)),
            turn: Arc::default(),
        });
        if helpers.started >= MAX_HELPERS_IN_RUN {
            return Ok(refused(
                call.id,
                "This run has started 8 helpers, and it cannot start more. Go on without them.",
            ));
        }
        helpers.started += 1;
        Ok(ModelToolStep::Helper(Box::new(PlannedHelper {
            title: helper_title(&input.title, &input.brief),
            brief: input.brief,
            work: input.work,
            provider_call_id: call.id,
            policy: policy.clone(),
            parent: (
                profile.clone(),
                identity.clone(),
                evidence.map(str::to_owned),
            ),
            places: Arc::clone(&helpers.places),
            turn: Arc::clone(&helpers.turn),
            invocation,
        })))
    }

    /// How many helpers of a run work side by side. A model on this computer answers
    /// one request after another.
    fn helpers_at_once(&self, run: RunId) -> Result<usize, RuntimeError> {
        let settings = self.helper_settings()?;
        let profile = match &settings.model {
            Some(model) => self.chosen_profile(model)?,
            None => None,
        };
        let profile = match profile {
            Some(profile) => Some(profile),
            None => self.profile_for_run(Some(run))?,
        };
        let here = profile.is_some_and(|profile| {
            matches!(
                profile.kind,
                ProviderKind::LocalLlamaCpp | ProviderKind::LocalLmStudio
            )
        });
        Ok(if here { 1 } else { settings.at_once })
    }

    /// Where the requests of a helper go: to the model chosen for helpers, or to the one
    /// the run uses. What counts towards a goal is counted for one provider.
    async fn helper_route(
        &self,
        session: SessionId,
        run: RunId,
        parent: &ProviderProfile,
    ) -> Result<Route, RuntimeError> {
        let chosen = match self.helper_settings()?.model {
            Some(model) if self.goal_scope(run)?.is_none() => self.chosen_profile(&model)?,
            _ => None,
        };
        let (profile, mut budget) = match chosen {
            Some(profile) => {
                let budget = self.chosen_budget(&profile)?;
                (profile, budget)
            }
            None => {
                let budget = match self.budget_for_run(Some(run), parent)? {
                    Some(budget) => budget,
                    None => self.resolve_model_budget(parent)?,
                };
                if self.plans_with(run)?.is_some() {
                    (parent.clone(), budget)
                } else if let Some(model) = self.session_model(session, parent)? {
                    let (profile, budget, _) =
                        self.session_model_route(ModelStep::Editing, parent, &budget, &model)?;
                    (profile, budget)
                } else {
                    let (profile, budget, _) =
                        self.step_route(ModelStep::Editing, parent, &budget)?;
                    (profile, budget)
                }
            }
        };
        if budget.requested_output_tokens != 0 {
            budget.requested_output_tokens = budget.requested_output_tokens.min(OUTPUT_TOKENS);
        }
        let capabilities = self.providers.resolve_capabilities(&profile)?;
        capabilities.require_coding()?;
        let provider = self.providers.provider_for_profile(&profile)?;
        let evidence = provider.capability_runtime_evidence().await?;
        Ok(Route {
            identity: capabilities.identity,
            profile,
            budget,
            provider,
            evidence,
        })
    }

    /// The tools of a helper: those of the run, without what only the run itself can
    /// do. The refusal when another one is called anyway does not depend on this.
    fn helper_tools(
        &self,
        plan: &PlannedHelper,
        profile: &ProviderProfile,
    ) -> Vec<ModelToolDefinition> {
        let known = self.tools.descriptors();
        let mut tools = self.model_tool_definitions_for_policy(&plan.policy, Some(profile));
        tools.retain(|tool| {
            let descriptor = known.iter().find(|descriptor| descriptor.id == tool.name);
            match tool.name.as_str() {
                "ui_update" | "argentum_update" | WIDGETS_TOOL => false,
                // Skills are read through it. Everything else it does is refused.
                "extension" => true,
                _ => descriptor
                    .is_some_and(|descriptor| plan.work || planning::only_reads(descriptor)),
            }
        });
        tools
    }

    /// Lets a helper work and gives the agent its answer.
    pub(super) async fn run_helper(
        &self,
        plan: PlannedHelper,
        cancellation: &CancellationToken,
    ) -> Result<ModelToolStep, RuntimeError> {
        let _place = plan.places.acquire().await;
        if cancellation.is_cancelled() {
            return Ok(ModelToolStep::Cancelled);
        }
        let run = plan.invocation.run_id;
        let trace = |summary: String, result, duration_ms| ToolTrace {
            id: plan.invocation.call_id,
            run_id: run,
            tool_id: HELPER_TOOL.into(),
            summary,
            result,
            duration_ms,
            within: None,
        };
        let started = trace(plan.title.clone(), ToolResultState::Running, None);
        self.emit_for_run(AppEvent::ToolStarted(started), run)?;
        let began = std::time::Instant::now();
        let before = self.changed_in(&plan)?;
        let mut work = Work::default();
        let ended = self.let_it_help(&plan, &mut work, cancellation).await;
        if let Ok(mut control) = self.helpers.lock() {
            if let Some(helpers) = control.runs.get_mut(&run) {
                helpers.tokens = helpers.tokens.saturating_add(work.tokens);
            }
        }
        let mut changed = self.changed_in(&plan)?;
        changed.retain(|(id, _)| before.iter().all(|(earlier, _)| earlier != id));
        let changed: BTreeSet<String> = changed.into_iter().map(|(_, path)| path).collect();
        let changed: Vec<String> = changed.into_iter().take(MAX_SOURCES).collect();

        let (state, said) = match &ended {
            Ok(Ended::Done(answer) | Ended::Cut(answer, _)) => {
                (ToolResultState::Succeeded, answer.clone())
            }
            Ok(Ended::Failed(why)) => (ToolResultState::Failed, why.clone()),
            Ok(Ended::Cancelled) => (ToolResultState::Cancelled, String::new()),
            Err(_) if cancellation.is_cancelled() => (ToolResultState::Cancelled, String::new()),
            Err(error) => (ToolResultState::Failed, error.to_string()),
        };
        let mut summary = plan.title.clone();
        if !said.trim().is_empty() {
            summary.push_str("\n\n");
            summary.push_str(text_start(said.trim(), MAX_RESULT_BYTES));
        }
        let took = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.emit_for_run(
            AppEvent::ToolFinished(trace(summary, state, Some(took))),
            run,
        )?;
        Ok(match ended? {
            Ended::Cancelled => ModelToolStep::Cancelled,
            ended => answered(
                plan.provider_call_id.clone(),
                report(&plan, &work, &ended, &changed),
            ),
        })
    }

    /// The changes that the run of a helper has made so far. Only a helper that works
    /// needs them, and no other helper works beside it.
    fn changed_in(
        &self,
        plan: &PlannedHelper,
    ) -> Result<Vec<(argentum_domain::FileChangeId, String)>, RuntimeError> {
        if !plan.work {
            return Ok(Vec::new());
        }
        let (changes, _) = self.store.session_file_changes(
            self.project_id,
            plan.invocation.session_id,
            MAX_RUN_CHANGES,
        )?;
        Ok(changes
            .into_iter()
            .filter(|change| change.run_id == plan.invocation.run_id)
            .map(|change| (change.id, change.relative_path))
            .collect())
    }

    /// Why a helper has to answer now, if it has to.
    fn helper_ends(
        &self,
        plan: &PlannedHelper,
        work: &Work,
    ) -> Result<Option<&'static str>, RuntimeError> {
        let (requests, calls) = if plan.work { WORKS } else { READS };
        let run = plan.invocation.run_id;
        let limit = self.run_budget_for_project()?.max_tokens;
        Ok(if self.steering_pending(run)? {
            Some("The owner wrote a message, so the helper stopped early.")
        } else if work.requests + 1 >= requests {
            Some("The helper used all requests that it can make.")
        } else if work.calls >= calls {
            Some("The helper used all tool calls that it can make.")
        } else if work.tokens >= MAX_TOKENS
            || (limit > 0 && self.helper_tokens(run).saturating_add(work.tokens) >= limit)
        {
            Some("The helper used all tokens that it can use.")
        } else {
            None
        })
    }

    /// A helper uses the same queue as its run, so its future has to be named.
    fn let_it_help<'a>(
        &'a self,
        plan: &'a PlannedHelper,
        work: &'a mut Work,
        cancellation: &'a CancellationToken,
    ) -> futures_util::future::BoxFuture<'a, Result<Ended, RuntimeError>> {
        Box::pin(self.help(plan, work, cancellation))
    }

    async fn help(
        &self,
        plan: &PlannedHelper,
        work: &mut Work,
        cancellation: &CancellationToken,
    ) -> Result<Ended, RuntimeError> {
        let ModelToolInvocation {
            session_id,
            run_id,
            task_id,
            ..
        } = plan.invocation;
        let route = match self.helper_route(session_id, run_id, &plan.parent.0).await {
            Ok(route) => route,
            Err(error) => return Ok(Ended::Failed(error.to_string())),
        };
        let tools = self.helper_tools(plan, &route.profile);
        if tools.is_empty() {
            return Ok(Ended::Failed(
                "The permissions of this project leave a helper no tools.".into(),
            ));
        }
        let context = ModelRunContext {
            continuation_scope: argentum_providers::ContinuationScope {
                session_id,
                // Two helpers never share what a provider keeps between requests.
                run_id: RunId::new_v4(),
            },
            profile: route.profile.clone(),
            capability_identity: route.identity.clone(),
            runtime_capability_evidence: route.evidence.clone(),
            catalog_policy: plan.policy.clone(),
            budget_snapshot: Some(Some(route.budget.clone())),
            enforce_execution_snapshot: true,
            session_id,
            run_id,
            task_id,
            profile_id: route.profile.id.clone(),
            model: route.profile.model.clone(),
            prompt: plan.brief.clone(),
            tools: tools.clone(),
            skill: None,
            answer_contract: None,
            cancellation: cancellation.clone(),
        };
        let mut instructions = instructions::InstructionRun::new(Path::new(""))?;
        let mut exchanges: Vec<ModelToolExchange> = Vec::new();
        let mut repeated = RepeatedRounds::default();
        let mut rejected_streak = 0;
        let mut last_rejection = None;
        loop {
            if cancellation.is_cancelled() {
                return Ok(Ended::Cancelled);
            }
            if self.load_execution_policy()? != plan.policy {
                return Err(RuntimeError::DurableCommandSnapshotChanged);
            }
            self.validate_native_configuration(run_id)?;
            self.ensure_instruction_policy(&plan.policy)?;
            let ends = self.helper_ends(plan, work)?;
            // The newest results were not read by the model yet.
            trim::shorten_own_exchanges(
                exchanges.iter_mut(),
                1,
                own_exchange_room(route.budget.usable_context_tokens),
            );
            let request = self.helper_request(
                plan,
                &route,
                &context,
                &mut instructions,
                if ends.is_some() { &[] } else { &tools },
                &exchanges,
            )?;
            let round = self
                .helper_round(&route, &context, request, work, cancellation)
                .await?;
            let (
                text,
                reasoning,
                continuation,
                chatgpt_continuation,
                claude_continuation,
                tool_calls,
            ) = match round {
                Round::Answered {
                    text,
                    reasoning,
                    continuation,
                    chatgpt_continuation,
                    claude_continuation,
                    tool_calls,
                } => (
                    text,
                    reasoning,
                    continuation,
                    chatgpt_continuation,
                    claude_continuation,
                    tool_calls,
                ),
                Round::Failed(why) => return Ok(Ended::Failed(why)),
                Round::Cancelled => return Ok(Ended::Cancelled),
            };
            if tool_calls.is_empty() || ends.is_some() {
                let text = text.trim().to_owned();
                return Ok(match ends {
                    _ if text.is_empty() => Ended::Failed("The helper gave no answer.".into()),
                    Some(why) => Ended::Cut(text, why),
                    None => Ended::Done(text),
                });
            }
            let write_bytes = self.run_tool_limits(run_id).write_bytes;
            let mut ids = BTreeSet::new();
            if tool_calls.iter().any(|call| {
                validate_runtime_model_tool_call(call, write_bytes).is_err()
                    || !ids.insert(call.id.as_str())
            }) {
                return Ok(Ended::Failed(
                    "The model of the helper made a tool call that cannot be read.".into(),
                ));
            }
            if repeated.observe(&tool_calls) {
                return Ok(Ended::Failed(RuntimeError::RepeatedToolCalls.to_string()));
            }
            let mut round = RoundOutcomes::default();
            let mut queued: Vec<QueuedToolCall> = Vec::new();
            for call in &tool_calls {
                if !parallel_read_tool_name(&call.name) {
                    self.run_queued_reads(
                        &context,
                        &mut queued,
                        &mut round,
                        &mut rejected_streak,
                        &mut last_rejection,
                    )
                    .await?;
                }
                if round.settlement.is_some() {
                    break;
                }
                work.calls += 1;
                let call_id = Uuid::new_v4();
                let step = if tools.iter().any(|tool| tool.name == call.name) {
                    self.helper_call(plan, call, call_id, &mut instructions, cancellation)
                        .await
                } else {
                    Ok(ModelToolStep::Ready(Self::helper_only_reads(call)))
                };
                match step {
                    Ok(ModelToolStep::Read(planned)) => queued.push(QueuedToolCall {
                        call: call.clone(),
                        runtime_call_id: call_id,
                        plan: Planned::Read(planned),
                    }),
                    outcome => {
                        self.run_queued_reads(
                            &context,
                            &mut queued,
                            &mut round,
                            &mut rejected_streak,
                            &mut last_rejection,
                        )
                        .await?;
                        self.settle_tool_step(
                            &context,
                            call,
                            call_id,
                            outcome,
                            &mut round,
                            &mut rejected_streak,
                            &mut last_rejection,
                        )?;
                    }
                }
            }
            self.run_queued_reads(
                &context,
                &mut queued,
                &mut round,
                &mut rejected_streak,
                &mut last_rejection,
            )
            .await?;
            for observation in &round.observations {
                work.saw(observation);
            }
            match round.settlement {
                None => {}
                Some(Ok(_)) => return Ok(Ended::Cancelled),
                Some(Err(error @ RuntimeError::RepeatedToolRejection(_))) => {
                    return Ok(Ended::Failed(error.to_string()));
                }
                Some(Err(error)) => return Err(error),
            }
            exchanges.push(ModelToolExchange {
                chatgpt_continuation,
                claude_continuation,
                assistant_continuation: continuation,
                assistant_content: text,
                assistant_reasoning: reasoning,
                calls: tool_calls,
                results: round.results,
            });
        }
    }

    /// One call of a helper, through the same check as the calls of its run.
    async fn helper_call(
        &self,
        plan: &PlannedHelper,
        call: &ModelToolCall,
        call_id: ToolCallId,
        instructions: &mut instructions::InstructionRun,
        cancellation: &CancellationToken,
    ) -> Result<ModelToolStep, RuntimeError> {
        self.helpers
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .calls
            .insert(
                call_id,
                Within {
                    run: plan.invocation.run_id,
                    helper: plan.invocation.call_id,
                    only_reads: !plan.work,
                },
            );
        // Reads come back as checked and run together. What is left asks the owner or
        // does more than read, and that happens one at a time.
        let _turn = plan.turn.lock().await;
        let (profile, identity, evidence) = &plan.parent;
        let step = Box::pin(self.execute_model_tool_call(
            ModelToolInvocation {
                call_id,
                ..plan.invocation
            },
            call.clone(),
            None,
            None,
            cancellation,
            instructions,
            Some(&plan.policy),
            Some((profile, identity, evidence.as_deref())),
        ))
        .await;
        // While it asked or worked, no message could come in. Now one can again.
        self.steering_while_helpers_work(plan.invocation.run_id)?;
        step
    }

    fn helper_request(
        &self,
        plan: &PlannedHelper,
        route: &Route,
        context: &ModelRunContext,
        instructions: &mut instructions::InstructionRun,
        tools: &[ModelToolDefinition],
        exchanges: &[ModelToolExchange],
    ) -> Result<ModelRequest, RuntimeError> {
        let responder = self
            .approval_responder
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .as_ref()
            .is_some_and(|channel| !channel.closed.is_cancelled());
        let mut system = self.model_host_guidance(
            Some(&route.profile),
            &plan.policy,
            false,
            responder,
            None,
            None,
        )?;
        system.push_str(&instructions.project(&self.workspace)?.serialized);
        system.push_str(GUIDANCE);
        system.push_str(if plan.work { CHANGES } else { ONLY_READS });
        let mut prompt = plan.brief.clone();
        if tools.is_empty() {
            prompt.push_str(LAST_WORDS);
        }
        Ok(ModelRequest {
            prompt_images: Vec::new(),
            disable_thinking: false,
            require_tool_call: false,
            continuation_scope: Some(context.continuation_scope),
            output_limit: route.budget.requested_output_tokens,
            model: route.profile.model.clone(),
            system: Some(system),
            history: Vec::new(),
            prompt,
            tools: tools.to_vec(),
            tool_exchanges: exchanges.to_vec(),
        })
    }

    /// Sends one request of a helper, again if the provider asks for that.
    async fn helper_round(
        &self,
        route: &Route,
        context: &ModelRunContext,
        request: ModelRequest,
        work: &mut Work,
        cancellation: &CancellationToken,
    ) -> Result<Round, RuntimeError> {
        let provider = route.provider.as_ref();
        if model_request_projection_bytes(&request) > MAX_MODEL_CONTEXT_PROJECTION_BYTES {
            return Ok(Round::Failed(TOO_MUCH.into()));
        }
        argentum_providers::ModelToolContract::validate_catalog(&request.tools)?;
        // A provider whose limit is reached gets no new request.
        let open = self
            .ensure_provider_window_open(
                context.session_id,
                context.run_id,
                &route.profile,
                &mut work.warned,
            )
            .and_then(|()| self.ensure_within_spend_limit(&route.profile.id));
        if let Err(error) = open {
            return Ok(Round::Failed(error.to_string()));
        }
        let prepared =
            self.prepare_context_request(provider, &route.profile, &route.budget, request)?;
        let validation = provider.validate_prepared_request(&prepared).await?;
        Self::ensure_request_runtime_evidence(context, &validation)?;
        let mut accounting = prepared.accounting().clone();
        self.apply_provider_request_validation(&route.budget, &mut accounting, &validation)?;
        if !accounting.fits {
            return Ok(Round::Failed(TOO_MUCH.into()));
        }
        let mut attempt = 1_u8;
        let mut waited = std::time::Duration::ZERO;
        loop {
            let request_id = Uuid::new_v4();
            let run_id = context.run_id;
            let told = |outcome: &str, delay: Option<u64>, why: Option<(&ProviderError, &str)>| {
                self.publish_transient(AppEvent::ModelRequestAttempt {
                    session_id: context.session_id,
                    run_id,
                    request_id,
                    purpose: PURPOSE.into(),
                    attempt,
                    max_attempts: retry::MAX_ATTEMPTS,
                    outcome: outcome.into(),
                    error_class: why
                        .and_then(|(error, _)| retry::error_class(error).map(str::to_owned)),
                    status: why.and_then(|(error, _)| retry::status(error)),
                    planned_delay_ms: delay,
                    stop_reason: why.map(|(_, reason)| reason.to_owned()),
                });
            };
            let charge = self.reserve_goal_inference(run_id, request_id, PURPOSE, &accounting)?;
            told("started", None, None);
            self.mark_goal_dispatch(charge.as_ref())?;
            let mut stream = ModelStreamState::default();
            let result = self
                .stream_model_round(
                    provider,
                    context,
                    request_id,
                    &prepared,
                    &validation,
                    &mut stream,
                    PURPOSE,
                    false,
                )
                .await;
            self.store.ensure_run_generation(run_id)?;
            let not_sent = !stream.attempt_had_response_events
                && matches!(
                    &result,
                    Err(RuntimeError::Provider(ProviderError::PreDispatchConnection))
                );
            if let (true, Some(charge)) = (not_sent, charge.as_ref()) {
                self.store
                    .goal_request_not_dispatched(charge.request_id)
                    .map_err(|_| RuntimeError::GoalAccountingUnresolved)?;
            } else {
                self.settle_goal_inference(
                    charge.as_ref(),
                    stream.observed_usage.clone(),
                    stream.invalid_usage,
                )?;
            }
            work.requests = work.requests.saturating_add(1);
            // A provider that does not say what it used is counted as estimated.
            let used = stream
                .observed_usage
                .as_ref()
                .map_or_else(|| accounting.accounted_input, |usage| usage.total_tokens);
            if !not_sent {
                work.tokens = work.tokens.saturating_add(used);
            }
            let error = match result {
                Ok(ModelRound::Completed {
                    text,
                    reasoning,
                    continuation,
                    chatgpt_continuation,
                    claude_continuation,
                    tool_calls,
                }) => {
                    told("stopped", None, None);
                    return Ok(Round::Answered {
                        text,
                        reasoning,
                        continuation,
                        chatgpt_continuation,
                        claude_continuation,
                        tool_calls,
                    });
                }
                Ok(ModelRound::Cancelled) => return Ok(Round::Cancelled),
                Err(RuntimeError::Provider(error)) => error,
                Err(error) => return Err(error),
            };
            let class = retry::class(&error);
            let again = attempt < retry::MAX_ATTEMPTS
                && ((!stream.attempt_had_response_events && class.is_some())
                    || (stream.attempt_had_response_events && retry::stream_broke(&error)));
            let after = match class {
                Some(argentum_providers::ProviderRetryClass::TransientHttpStatus {
                    retry_after_ms,
                    ..
                }) => retry_after_ms,
                _ => None,
            };
            let delay = again
                .then(|| retry::planned_delay(run_id, attempt, after, waited))
                .flatten();
            let Some(delay) = delay else {
                told("stopped", None, Some((&error, retry::stop_reason(&error))));
                return Ok(Round::Failed(error.to_string()));
            };
            let millis = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
            told("retry_scheduled", Some(millis), None);
            let deadline = self.goal_scope(run_id)?.and_then(|scope| scope.deadline);
            match retry::wait(delay, cancellation, &self.shutdown_cancellation, deadline).await {
                retry::WaitOutcome::Ready => {
                    waited = waited.saturating_add(delay);
                    attempt += 1;
                }
                _ => return Ok(Round::Cancelled),
            }
        }
    }
}

const TOO_MUCH: &str = "The helper read more than its model can take in. Give it a smaller part.";
/// More changes than one run makes.
const MAX_RUN_CHANGES: usize = 2_000;

impl Work {
    /// Notes where an answer comes from.
    fn saw(&mut self, observation: &argentum_domain::working_context::Observation) {
        use argentum_domain::working_context::{ObservationState, Retention};
        if observation.state != ObservationState::ResultAvailable
            || observation
                .receipt
                .as_ref()
                .is_none_or(|receipt| receipt.outcome != ExecutionOutcome::Succeeded)
        {
            return;
        }
        self.private |= observation.retention == Retention::OmittedPolicy;
        let arguments: Value = serde_json::from_str(&observation.arguments).unwrap_or_default();
        let mut source = json!({ "tool": observation.tool });
        if let Some(path) = arguments["path"].as_str() {
            source["path"] = json!(path);
        }
        if self.sources.contains(&source) {
            return;
        }
        if self.sources.len() < MAX_SOURCES {
            self.sources.push(source);
        } else {
            // What is not named cannot be checked later.
            self.private = true;
        }
    }
}

impl RuntimeService {
    /// The records of a call say which helper made it.
    pub(super) fn with_its_helper(&self, mut event: AppEvent) -> AppEvent {
        if let AppEvent::ToolStarted(trace) | AppEvent::ToolFinished(trace) = &mut event {
            trace.within = self.helper_of(trace.id);
        }
        event
    }

    /// Opens the time in which helpers of a run work. Until it ends the owner can write,
    /// and one record stands for all requests of these helpers.
    pub(super) fn begin_helpers(&self, run: RunId) -> Result<Uuid, RuntimeError> {
        use argentum_domain::recovery::RecoveryRequestState as State;
        self.steering_while_helpers_work(run)?;
        let request = Uuid::new_v4();
        for state in [State::PreparedNotDispatched, State::Dispatched] {
            self.store.mark_run_request(run, request, PURPOSE, state)?;
        }
        Ok(request)
    }

    pub(super) fn end_helpers(&self, run: RunId, request: Uuid) -> Result<(), RuntimeError> {
        use argentum_domain::recovery::RecoveryRequestState as State;
        self.finish_steering_tool(run)?;
        self.store
            .mark_run_request(run, request, PURPOSE, State::Settled)?;
        Ok(())
    }

    /// Counts a request of a helper beside the chat's own.
    pub(super) fn record_helper_usage(
        &self,
        context: &ModelRunContext,
        stream: &ModelStreamState,
    ) -> Result<(), RuntimeError> {
        let Some(usage) = stream.observed_usage.clone() else {
            return Ok(());
        };
        let model = stream.served_model.as_ref().unwrap_or(&context.model);
        self.emit_for_run(
            AppEvent::CompactionUsageRecorded {
                session_id: context.session_id,
                run_id: context.run_id,
                profile_id: context.profile_id.clone(),
                model: model.clone(),
                usage,
                purpose: SideWork::Helper,
            },
            context.run_id,
        )
    }
}
