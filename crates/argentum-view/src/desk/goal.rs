// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of a chat: setting it, working on it, and what is heard about it.
//!
//! With checks the runtime works on a goal by itself, run after run, until they pass.
//! Without them a goal is worked on by the messages that are sent, and the agent says
//! when it takes it for reached.

use argentum_domain::{
    goal_supervision::{GoalInvocationState, GoalInvocationStatus},
    AppCommand, AppEvent, Goal, GoalId, GoalLifecycle, RunId, SessionId,
};
use uuid::Uuid;

use super::{problem, Desk, Order};
use crate::{
    compose::Message,
    goal::{self, Aim, Check, Fact, Shown, Word, MAX_RUNS, MAX_SECONDS},
};

/// What the runtime does with a goal, in the chat it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum ToGoal {
    /// Writes it down. Without a chat a new one is made for it.
    Set {
        by: RunId,
        chat: Option<SessionId>,
        aim: Box<Aim>,
    },
    /// Works on it until the checks pass or the time is over.
    Work {
        chat: SessionId,
        goal: GoalId,
        runs: u32,
        seconds: u64,
    },
    /// The person says that it is reached, after its checks passed.
    Reached { chat: SessionId, goal: GoalId },
}

/// What is known about the goals of the chats that were open.
#[derive(Default)]
pub(super) struct Goals {
    of: std::collections::HashMap<SessionId, Goal>,
    work: std::collections::HashMap<SessionId, GoalInvocationStatus>,
    /// The goal on its way to the runtime.
    setting: Option<RunId>,
    /// Sent messages do not count towards goals.
    left_out: bool,
}

impl Desk {
    pub fn goal(&self) -> Option<&Goal> {
        self.goals.of.get(&self.open?)
    }

    fn goal_work(&self) -> Option<&GoalInvocationStatus> {
        self.goals.work.get(&self.open?)
    }

    /// Whether the runtime works on the goal of this chat by itself. Between two runs
    /// nothing else can start.
    pub(super) fn is_held(&self, chat: SessionId) -> bool {
        let work = self.goals.work.get(&chat);
        work.is_some_and(|work| work.state == GoalInvocationState::Active)
    }

    /// Whether something works in the open chat, or will in a moment.
    pub fn is_busy(&self) -> bool {
        self.goals.setting.is_some()
            || self.working().is_some()
            || self.open.is_some_and(|chat| self.is_held(chat))
    }

    /// How long the run that works has worked, in milliseconds.
    fn running(&self, now: i64) -> Option<u64> {
        let live = self.live.get(&self.working()?)?;
        Some(u64::try_from(now - live.began).unwrap_or(0))
    }

    /// The goal of the open chat, for the row above the message box.
    pub fn goal_shown(&self, now: i64) -> Option<Shown> {
        let goal = self.goal()?;
        let running = self
            .running(now)
            .filter(|_| goal.lifecycle == GoalLifecycle::Active);
        Some(goal::shown(goal, self.goal_work(), running))
    }

    pub fn goal_facts(&self, now: i64) -> Vec<Fact> {
        self.goal().map_or_else(Vec::new, |goal| {
            goal::facts(goal, self.running(now).unwrap_or(0))
        })
    }

    pub fn goal_checks(&self) -> Vec<Check> {
        self.goal()
            .map_or_else(Vec::new, |goal| goal::checks(goal, self.goal_work()))
    }

    /// The goal new messages count towards.
    pub fn counts(&self) -> Option<GoalId> {
        self.goal()
            .filter(|goal| goal.lifecycle == GoalLifecycle::Active && !self.goals.left_out)
            .map(|goal| goal.id)
    }

    /// Messages count towards a goal only while goals are shown.
    pub fn count_goals(&mut self, on: bool) {
        self.goals.left_out = !on;
    }

    /// Sets the goal of this chat and works on it.
    pub fn set_goal(&mut self, aim: Aim) -> bool {
        if aim.text.trim().is_empty() || self.is_busy() || !self.ready {
            return false;
        }
        let by = Uuid::new_v4();
        self.goals.setting = Some(by);
        if self.open.is_none() {
            self.making = Some(by);
        }
        self.notice = None;
        self.dirty.head = true;
        self.out.push(Order::Goal(ToGoal::Set {
            by,
            chat: self.open,
            aim: Box::new(aim),
        }));
        true
    }

    /// What came of setting it.
    pub(super) fn goal_set(
        &mut self,
        by: RunId,
        chat: Option<SessionId>,
        error: Option<String>,
        now: i64,
    ) {
        if self.goals.setting != Some(by) {
            return;
        }
        self.goals.setting = None;
        self.dirty.head = true;
        if let Some(chat) = chat {
            self.made(by, chat);
        } else if self.making == Some(by) {
            self.making = None;
        }
        if let Some(error) = error {
            self.notice = Some(problem(&error));
            return;
        }
        // Somebody who went to another chat meanwhile starts it there later.
        if chat.is_some() && chat == self.open {
            self.work_on_goal(None, now);
        }
    }

    /// Goes on with a goal that waits, was paused or had stopped.
    pub fn go_on(&mut self, now: i64) {
        let Some(goal) = self.goal() else { return };
        if self.is_busy() || goal.lifecycle == GoalLifecycle::Complete {
            return;
        }
        let paused = goal.lifecycle != GoalLifecycle::Active;
        let reported = goal.completion_report.is_some().then_some(goal.id);
        if paused {
            self.out.push(Order::App(AppCommand::ResumeGoal));
        }
        if let Some(goal_id) = reported {
            self.out
                .push(Order::App(AppCommand::DismissGoalReport { goal_id }));
        }
        self.work_on_goal(Some("Go on with the goal."), now);
    }

    fn work_on_goal(&mut self, more: Option<&str>, now: i64) {
        let (Some(chat), Some(goal)) = (self.open, self.goal()) else {
            return;
        };
        let aim = Aim::of(goal);
        if !aim.is_checked() {
            let id = goal.id;
            let text = more.map_or(aim.text, str::to_owned);
            self.start_for(Message::from(text.as_str()), Some(id), now);
            return;
        }
        let spent = goal::worked(goal, 0) / 1_000;
        let left = aim
            .whole
            .seconds
            .map_or(MAX_SECONDS, |most| most.saturating_sub(spent));
        let order = Order::Goal(ToGoal::Work {
            chat,
            goal: goal.id,
            runs: MAX_RUNS,
            seconds: left.clamp(1, MAX_SECONDS),
        });
        self.notice = None;
        self.out.push(order);
    }

    /// Stops the work on the goal. Messages no longer count towards it.
    pub fn pause_goal(&mut self) {
        if self.goal().is_some() {
            self.out.push(Order::App(AppCommand::PauseGoal));
        }
    }

    /// Takes the goal away. What was done for it stays.
    pub fn remove_goal(&mut self) {
        if self.goal().is_some() {
            self.out.push(Order::App(AppCommand::ClearGoal));
        }
    }

    /// Answers whether the goal is reached.
    pub fn answer_goal(&mut self, reached: bool, now: i64) {
        let (Some(chat), Some(goal), Some(shown)) = (self.open, self.goal(), self.goal_shown(now))
        else {
            return;
        };
        let goal = goal.id;
        match (shown.word, reached) {
            (Some(Word::Passes), true) => {
                self.out.push(Order::Goal(ToGoal::Reached { chat, goal }));
            }
            (Some(Word::Reached(_)), true) => self
                .out
                .push(Order::App(AppCommand::ConfirmGoalReport { goal_id: goal })),
            (Some(Word::Reached(_) | Word::Left(_) | Word::Asks(_)), false) => self
                .out
                .push(Order::App(AppCommand::DismissGoalReport { goal_id: goal })),
            (Some(Word::Passes | Word::Stopped(_)), false) => {
                self.goals.work.remove(&chat);
                self.dirty.head = true;
            }
            _ => {}
        }
    }

    /// Whether a goal of this chat waits for an answer of the person.
    pub(super) fn goal_needs_you(&self, chat: SessionId) -> bool {
        let Some(goal) = self.goals.of.get(&chat) else {
            return false;
        };
        let live = self.live.values().any(|live| live.chat == Some(chat));
        !live
            && matches!(
                goal::shown(goal, self.goals.work.get(&chat), None).word,
                Some(Word::Reached(_) | Word::Asks(_) | Word::Passes)
            )
    }

    pub(super) fn goal_event(&mut self, event: &AppEvent, now: i64) {
        match event {
            AppEvent::GoalSnapshotLoaded { session_id, goal } => {
                match goal {
                    Some(goal) => {
                        let goal = Goal::clone(goal);
                        self.goals.of.insert(*session_id, goal);
                    }
                    None => {
                        self.goals.of.remove(session_id);
                        self.goals.work.remove(session_id);
                    }
                }
                self.dirty.head = true;
                self.dirty.list = true;
            }
            AppEvent::GoalInvocationSnapshot {
                session_id,
                invocation,
            } => {
                let Some(work) = invocation else {
                    self.goals.work.remove(session_id);
                    return;
                };
                let over = work.state.is_terminal();
                self.goals.work.insert(*session_id, work.clone());
                self.dirty.head = true;
                self.dirty.list = true;
                if over && self.open == Some(*session_id) {
                    self.send_waiting(now);
                }
            }
            _ => {}
        }
    }

    /// The runtime never began to work on it.
    pub(super) fn goal_refused(&mut self, chat: SessionId, error: &str) {
        self.dirty.head = true;
        if self.open == Some(chat) {
            self.notice = Some(problem(error));
        }
    }
}
