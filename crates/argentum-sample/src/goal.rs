// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Goals of the sample. One with checks works by itself and passes them, one without
//! ends with the agent saying that it is done.

use std::collections::HashMap;

use argentum_view::{
    desk::{News, ToGoal},
    domain::{
        AppCommand, AppEvent, Goal, GoalCompletionReport, GoalLifecycle, GoalReportStatus, RunId,
        SessionId, Sha256Digest,
        goal_accounting::GoalAccounting,
        goal_supervision::{
            CriterionEvaluation, CriterionEvidenceState, GoalAcceptanceDefinition, GoalCriterion,
            GoalInvocationState, GoalInvocationStatus, VerificationInputScope,
        },
    },
    goal::Aim,
};
use time::Duration;
use uuid::Uuid;

use super::{Script, Stage, at_once};

/// How the runtime asks for work by itself.
const ASKED: &str = r#"{"attempt":0,"instruction":"Work only toward the objective.","kind":"bounded_goal_continuation"}"#;

#[derive(Default)]
pub(super) struct Goals {
    of: HashMap<SessionId, Goal>,
    /// The run that was started last for the goal of a chat.
    runs: HashMap<SessionId, RunId>,
}

impl Goals {
    pub(super) fn works(&mut self, chat: SessionId, run: RunId) {
        self.runs.insert(chat, run);
    }

    pub(super) fn run_of(&self, chat: SessionId) -> Option<RunId> {
        self.runs.get(&chat).copied()
    }
}

fn told(session_id: SessionId, goal: Option<&Goal>) -> (u64, News) {
    at_once(AppEvent::GoalSnapshotLoaded {
        session_id,
        goal: goal.cloned().map(Box::new),
    })
}

impl Stage {
    pub(super) fn goal_of(&self, chat: SessionId) -> Option<(u64, News)> {
        self.goals.of.get(&chat).map(|goal| told(chat, Some(goal)))
    }

    /// The chat that was opened last has the goal a command means.
    pub(super) fn goal_command(&mut self, command: &AppCommand) -> Option<Script> {
        let chat = self.selected?;
        let of = &mut self.goals.of;
        match command {
            AppCommand::ClearGoal => {
                of.remove(&chat);
                return Some(vec![told(chat, None)]);
            }
            AppCommand::PauseGoal => {
                of.get_mut(&chat)?.lifecycle = GoalLifecycle::Paused;
                // The run that works for it ends with that.
                let run = self.goals.runs.remove(&chat);
                let mut script: Script = self.goal_of(chat).into_iter().collect();
                script.extend(run.into_iter().flat_map(|run| self.cancelled(run)));
                let over = GoalInvocationState::Cancelled;
                script.extend(self.goal_works(chat, over, Some("goal_paused")));
                return Some(script);
            }
            AppCommand::ResumeGoal => of.get_mut(&chat)?.lifecycle = GoalLifecycle::Active,
            AppCommand::DismissGoalReport { .. } => of.get_mut(&chat)?.completion_report = None,
            AppCommand::ConfirmGoalReport { .. } => {
                let goal = of.get_mut(&chat)?;
                goal.lifecycle = GoalLifecycle::Complete;
                goal.completion_report = None;
            }
            _ => return None,
        }
        self.goal_of(chat).map(|told| vec![told])
    }

    pub(super) fn goal(&mut self, order: ToGoal) -> Script {
        match order {
            ToGoal::Tell { chat, what } => {
                self.selected = Some(chat);
                self.goal_command(&what).unwrap_or_default()
            }
            ToGoal::Set {
                by,
                chat,
                aim,
                anew,
            } => {
                let mut script = Script::new();
                let chat = chat.unwrap_or_else(|| self.empty_chat(&mut script));
                self.selected = Some(chat);
                if anew {
                    self.goals.of.remove(&chat);
                }
                let goal = self.written(chat, &aim);
                self.goals.of.insert(chat, goal);
                script.extend(self.goal_of(chat));
                script.push((
                    0,
                    News::GoalSet {
                        by,
                        chat: Some(chat),
                        error: None,
                    },
                ));
                script
            }
            ToGoal::Work { chat, .. } => {
                let Some(place) = self.place(chat) else {
                    return Script::new();
                };
                let mut script = Script::new();
                script.extend(self.goal_works(chat, GoalInvocationState::Active, None));
                let ids = (Uuid::new_v4(), Uuid::new_v4());
                self.goals.works(chat, ids.0);
                script.extend(self.send(ids, Some(self.chats[place].id), ASKED, Vec::new(), false));
                script
            }
            ToGoal::Reached { chat, .. } => {
                if let Some(goal) = self.goals.of.get_mut(&chat) {
                    goal.lifecycle = GoalLifecycle::Complete;
                }
                self.goal_of(chat).into_iter().collect()
            }
        }
    }

    fn written(&self, session_id: SessionId, aim: &Aim) -> Goal {
        let before = self.goals.of.get(&session_id).cloned();
        let account = before.as_ref().and_then(|goal| goal.accounting.clone());
        let mut account = account.unwrap_or_else(|| GoalAccounting::new(false));
        account.request_limit = aim.whole.requests.map(|most| most as u32);
        account.iteration_limit = aim.whole.runs.map(|most| most as u32);
        account.per_run.token_limit = aim.each.tokens;
        account.per_run.request_limit = aim.each.requests.map(|most| most as u32);
        account.per_run.tool_limit = aim.each.tools.map(|most| most as u32);
        account.per_run.elapsed_seconds = aim.each.seconds;
        let criteria = aim.checks.iter().cloned().map(|runner| GoalCriterion {
            id: Uuid::new_v4(),
            runner,
            registry_version: 1,
            definition_sha256: Sha256Digest("0".repeat(64)),
            input_scope: VerificationInputScope {
                method: "source".into(),
                excluded_components: Vec::new(),
                max_files: 1,
                max_total_bytes: 1,
                max_file_bytes: 1,
                project_inputs: None,
                program_path: None,
            },
        });
        Goal {
            id: before.as_ref().map_or_else(Uuid::new_v4, |goal| goal.id),
            project_id: self.project.id,
            session_id,
            objective: aim.text.clone(),
            lifecycle: GoalLifecycle::Active,
            token_budget: aim.whole.tokens,
            tool_budget: aim.whole.tools.map(|most| most as u32),
            time_budget_seconds: aim.whole.seconds,
            tokens_used: 0,
            tools_used: 0,
            iteration: 0,
            next_action: String::new(),
            verification_history: Vec::new(),
            created_at: self.now,
            updated_at: self.now,
            accounting: Some(account),
            definition_revision: Uuid::new_v4(),
            acceptance: (!aim.checks.is_empty()).then(|| GoalAcceptanceDefinition {
                version: 1,
                criteria: criteria.collect(),
                owner_attestation_required: aim.confirm,
                configured_at: self.now,
            }),
            owner_attestation: None,
            completion: None,
            completion_report: None,
        }
    }

    /// How the work the runtime does by itself stands.
    fn goal_works(
        &self,
        session_id: SessionId,
        state: GoalInvocationState,
        why: Option<&str>,
    ) -> Option<(u64, News)> {
        let goal = self.goals.of.get(&session_id)?;
        let acceptance = goal.acceptance.as_ref()?;
        let evaluated = acceptance.criteria.iter().map(|one| CriterionEvaluation {
            criterion_id: one.id,
            runner: one.runner.clone(),
            state: if state == GoalInvocationState::Active {
                CriterionEvidenceState::Unknown
            } else {
                CriterionEvidenceState::Passed
            },
            evidence_id: None,
            detail: String::new(),
        });
        Some(at_once(AppEvent::GoalInvocationSnapshot {
            session_id,
            invocation: Some(GoalInvocationStatus {
                version: 1,
                id: Uuid::new_v4(),
                goal_id: goal.id,
                project_id: goal.project_id,
                session_id,
                workspace_key: String::new(),
                owner_generation: None,
                owner_claim_retired: false,
                definition_revision: goal.definition_revision,
                criteria_version: acceptance.version,
                accounting_revision: Uuid::new_v4(),
                iteration_limit: 16,
                elapsed_seconds: 3_600,
                started_at: self.now,
                deadline_at: self.now + Duration::HOUR,
                state,
                attempts: Vec::new(),
                evaluated_criteria: evaluated.collect(),
                progress: Vec::new(),
                delivery: None,
                stop_reason: why.map(str::to_owned),
                finished_at: None,
            }),
        }))
    }

    /// What a finished run did for the goal of its chat.
    pub(super) fn goal_after(&mut self, chat: SessionId, run_id: RunId) -> Script {
        let now = self.now;
        let Some(goal) = self.goals.of.get_mut(&chat) else {
            return Script::new();
        };
        if goal.lifecycle != GoalLifecycle::Active {
            return Script::new();
        }
        if let Some(account) = goal.accounting.as_mut() {
            account.counters.elapsed_milliseconds += 125_000;
            account.counters.observed_tokens += 48_200;
            account.counters.iterations += 1;
            account.counters.tool_admissions += 9;
        }
        let asks = goal
            .acceptance
            .as_ref()
            .map(|acceptance| acceptance.owner_attestation_required);
        match asks {
            None => {
                goal.completion_report = Some(GoalCompletionReport {
                    run_id,
                    status: GoalReportStatus::Complete,
                    summary: "The import shows how far it is, and the number never goes back."
                        .into(),
                    reported_at: now,
                });
            }
            Some(true) => {}
            Some(false) => goal.lifecycle = GoalLifecycle::Complete,
        }
        let work = match asks {
            Some(true) => self.goal_works(
                chat,
                GoalInvocationState::ReviewRequired,
                Some("owner_attestation_required"),
            ),
            Some(false) => self.goal_works(chat, GoalInvocationState::Verified, None),
            None => None,
        };
        self.goal_of(chat).into_iter().chain(work).collect()
    }

    /// Puts a goal with some work behind it into a chat, for tests and pictures.
    pub fn give_goal(&mut self, chat: SessionId, aim: &Aim, minutes: u64) -> &mut Goal {
        let mut goal = self.written(chat, aim);
        if let Some(account) = goal.accounting.as_mut() {
            account.counters.elapsed_milliseconds = minutes * 60_000;
            account.counters.observed_tokens = minutes * 101_000;
            account.counters.iterations = 3;
            account.counters.tool_admissions = 41;
        }
        self.goals.of.insert(chat, goal);
        self.goals.of.get_mut(&chat).expect("it was just put there")
    }
}
