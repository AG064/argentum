// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A plan before the work.
//!
//! While a session plans first, its messages start runs that only read: every tool
//! that could change something is refused where all tool calls are checked, whatever
//! the permissions say, and the reply of such a run is the plan. The owner then starts
//! the work, which is an ordinary run.
//!
//! The owner can choose another model for plans, also one of another provider. That
//! provider then reads the session, as it would if it were the selected one.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use argentum_domain::context_budget::ModelBudget;
use argentum_domain::model_tiers::{ChosenModel, ModelStep, StepModelChoice};
use argentum_domain::session_work::ChatPlan;
use argentum_domain::{ProviderProfile, RunId, SessionId, ToolDescriptor, ToolRisk};
use argentum_providers::{ModelToolCall, ModelToolDefinition, ModelToolResult};

use super::{memory, plan, RuntimeError, RuntimeService};

pub(super) const GUIDANCE: &str = "\nThe owner wants a plan before any work. This run only plans: it can read, search and look things up, and every tool that would change files, run commands or act anywhere is refused. Read what the plan depends on. If a choice is the owner's and changes the plan, ask it with ask_user. Otherwise end with the plan itself as your reply: what will change and where, the steps in order, how the result will be checked, and what is still uncertain. Keep it as short as the task allows. Do not write that anything was done. The owner then starts the work, asks for another plan, or leaves it.\n";

/// The runs that only plan now, with the model that was chosen for plans if it is not
/// the session's own.
pub(super) type Planning = Arc<Mutex<BTreeMap<RunId, Option<ChosenModel>>>>;

/// Ends the planning of a run however the run ends.
pub(super) struct PlanGuard {
    planning: Planning,
    run: RunId,
}

impl Drop for PlanGuard {
    fn drop(&mut self) {
        if let Ok(mut planning) = self.planning.lock() {
            planning.remove(&self.run);
        }
    }
}

/// What a run that plans can use: what only reads, and nothing it does not know.
pub(super) fn only_reads(descriptor: &ToolDescriptor) -> bool {
    matches!(descriptor.risk, ToolRisk::ReadOnly | ToolRisk::GitRead)
}

impl RuntimeService {
    /// How a session plans, or nothing while its messages start the work.
    pub fn chat_plan(&self, session_id: SessionId) -> Result<Option<ChatPlan>, RuntimeError> {
        Ok(self.store.chat_plan(session_id)?)
    }

    /// Turns planning on or off for a session. A run that works keeps what it began as.
    pub fn set_plan_first(&self, session_id: SessionId, on: bool) -> Result<(), RuntimeError> {
        self.store.set_plan_first(self.project_id, session_id, on)?;
        self.publish_conversation_snapshot(session_id)?;
        Ok(())
    }

    /// Ends the planning of a session, if it has a plan that can be carried out. The
    /// message [`argentum_domain::session_work::CARRY_OUT_PLAN`] then starts the work.
    pub fn accept_plan(&self, session_id: SessionId) -> Result<bool, RuntimeError> {
        let plan = self.chat_plan(session_id)?;
        if plan.and_then(|plan| plan.ready).is_none() {
            return Ok(false);
        }
        self.set_plan_first(session_id, false)?;
        Ok(true)
    }

    pub(super) fn set_plan_model(&self, model: Option<ChosenModel>) -> Result<(), RuntimeError> {
        let notice = match &model {
            Some(model) if self.chosen_profile(model)?.is_none() => (
                "The model for plans is on a provider that is not set up.".to_owned(),
                true,
            ),
            _ => match self.store.save_plan_model(self.project_id, model.as_ref()) {
                Ok(()) => ("The model for plans was changed.".to_owned(), false),
                Err(argentum_store::StoreError::InvalidRecord(reason)) => (reason, true),
                Err(error) => return Err(error.into()),
            },
        };
        self.publish_model_tiers(Some(notice))
    }

    /// The profile that a chosen model is on, with that model.
    pub(super) fn chosen_profile(
        &self,
        model: &ChosenModel,
    ) -> Result<Option<ProviderProfile>, RuntimeError> {
        Ok(self
            .store
            .provider_profiles(self.project_id)?
            .into_iter()
            .find(|profile| profile.id == model.profile_id)
            .map(|profile| ProviderProfile {
                model: model.model.clone(),
                selected: true,
                ..profile
            }))
    }

    /// Limits for a chosen model. The profile's own stored limits belong to
    /// its default model and stay as they are.
    pub(super) fn chosen_budget(
        &self,
        profile: &ProviderProfile,
    ) -> Result<ModelBudget, RuntimeError> {
        if let Ok(Some(stored)) = self.store.model_budget(self.project_id, profile) {
            if self.validate_model_budget(profile, &stored).is_ok() {
                return Ok(stored);
            }
        }
        let mut budget =
            self.automatic_model_budget(profile)?
                .ok_or(RuntimeError::ContextBudget(
                    "the context size of the chosen model is not known",
                ))?;
        // The same model has the same limits, so a later check finds them unchanged.
        budget.revision = uuid::Uuid::from_u128(1);
        self.validate_model_budget(profile, &budget)?;
        Ok(budget)
    }

    /// Makes a run one that plans, if its session plans first. Work on a goal that goes
    /// on by itself was started by the owner and is never held back.
    pub(super) fn begin_planning(
        &self,
        session_id: SessionId,
        run_id: RunId,
        goes_on: bool,
    ) -> Result<Option<PlanGuard>, RuntimeError> {
        if goes_on || self.store.chat_plan(session_id)?.is_none() {
            return Ok(None);
        }
        self.store.set_plan_ready(session_id, None)?;
        // What counts towards a goal is counted for one provider.
        let own = if self.goal_scope(run_id)?.is_some() {
            None
        } else {
            self.store.plan_model(self.project_id)?
        };
        self.planning
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .insert(run_id, own);
        Ok(Some(PlanGuard {
            planning: Arc::clone(&self.planning),
            run: run_id,
        }))
    }

    pub(super) fn plans(&self, run_id: RunId) -> Result<bool, RuntimeError> {
        Ok(self
            .planning
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .contains_key(&run_id))
    }

    /// The model for plans, in a run that plans with it.
    pub(super) fn plans_with(&self, run_id: RunId) -> Result<Option<ChosenModel>, RuntimeError> {
        Ok(self
            .planning
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&run_id)
            .cloned()
            .flatten())
    }

    /// Where a run that has its own model for plans goes.
    pub(super) fn route_for_plans(
        &self,
        run_id: RunId,
    ) -> Result<(ProviderProfile, ModelBudget), RuntimeError> {
        let profile = self
            .profile_for_run(Some(run_id))?
            .ok_or(RuntimeError::PlanModelMissing)?;
        let budget = self.chosen_budget(&profile)?;
        Ok((profile, budget))
    }

    /// The provider and default model of a run as they are set now.
    pub(super) fn profile_for_run(
        &self,
        run_id: Option<RunId>,
    ) -> Result<Option<ProviderProfile>, RuntimeError> {
        match run_id
            .map(|run| self.plans_with(run))
            .transpose()?
            .flatten()
        {
            Some(model) => self.chosen_profile(&model),
            None => Ok(self.store.selected_provider_profile(self.project_id)?),
        }
    }

    /// The limits that belong to it.
    pub(super) fn budget_for_run(
        &self,
        run_id: Option<RunId>,
        profile: &ProviderProfile,
    ) -> Result<Option<ModelBudget>, RuntimeError> {
        match run_id
            .map(|run| self.plans_with(run))
            .transpose()?
            .flatten()
        {
            Some(_) => self.chosen_budget(profile).map(Some),
            None => Ok(self.store.model_budget(self.project_id, profile)?),
        }
    }

    /// Whether a request still goes where it was prepared for. A session, a step or a
    /// fallback can use another model of the same provider within the same limits.
    pub(super) fn route_is_current(
        &self,
        run_id: Option<RunId>,
        profile: &ProviderProfile,
        budget: &ModelBudget,
    ) -> Result<bool, RuntimeError> {
        let Some(current) = self.profile_for_run(run_id)? else {
            return Ok(false);
        };
        let Some(limits) = self.budget_for_run(run_id, &current)? else {
            return Ok(false);
        };
        if current.model == profile.model {
            return Ok(current == *profile && limits == *budget);
        }
        let there = ProviderProfile {
            model: profile.model.clone(),
            ..current
        };
        Ok(there == *profile && limits.revision == budget.revision)
    }

    pub(super) fn plan_step(model: &str) -> StepModelChoice {
        StepModelChoice {
            step: ModelStep::Planning,
            model: model.to_owned(),
            tier: None,
            reason: "the model for plans".into(),
        }
    }

    /// Leaves out what a run that plans cannot use. The refusal when a tool is called
    /// anyway does not depend on this.
    pub(super) fn tools_for_run(
        &self,
        run_id: RunId,
        mut tools: Vec<ModelToolDefinition>,
    ) -> Result<Vec<ModelToolDefinition>, RuntimeError> {
        if self.plans(run_id)? {
            let known = self.tools.descriptors();
            tools.retain(|tool| match tool.name.as_str() {
                plan::ASK_TOOL_ID | argentum_domain::helpers::HELPER_TOOL => true,
                // Skills are read through it. Everything else it does is refused.
                "extension" => true,
                name => known
                    .iter()
                    .any(|descriptor| descriptor.id == name && only_reads(descriptor)),
            });
        }
        Ok(tools)
    }

    /// Whether a tool that the runtime carries out itself is refused in this run.
    pub(super) fn own_tool_waits(&self, run_id: RunId, name: &str) -> Result<bool, RuntimeError> {
        Ok(matches!(
            name,
            memory::REMEMBER_TOOL_ID | plan::PLAN_TOOL_ID | super::goal_report::TOOL_ID
        ) && self.plans(run_id)?)
    }

    pub(super) fn tool_waits(
        &self,
        run_id: RunId,
        descriptor: &ToolDescriptor,
    ) -> Result<bool, RuntimeError> {
        Ok(!only_reads(descriptor) && self.plans(run_id)?)
    }

    pub(super) fn waits_for_work(call: &ModelToolCall) -> ModelToolResult {
        ModelToolResult {
            images: Default::default(),
            call_id: call.id.clone(),
            content: serde_json::json!({
                "outcome": "only_planning",
                "executed": false,
                "detail": "The owner asked for a plan first, so this call was not run and nothing changed. Put it into the plan as a step. Finish with the plan as your reply.",
            })
            .to_string(),
        }
    }
}
