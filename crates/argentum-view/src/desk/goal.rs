// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of a chat: setting it, working on it, and what is heard about it.
//!
//! A goal is worked on run after run. With checks the runtime does that until they pass.
//! Without them the next run starts here, until the agent says that the goal is reached
//! or that it needs an answer, a limit is used up, or the person stops it.

use std::collections::{HashMap, HashSet};

use argentum_domain::{
    goal_supervision::{GoalInvocationState, GoalInvocationStatus},
    AppCommand, AppEvent, Goal, GoalId, GoalLifecycle, RunId, SessionId,
};
use uuid::Uuid;

use super::{problem, Desk, Order, Problem};
use crate::{
    compose::Message,
    goal::{self, Aim, Asked, Check, Fact, Rounds, Shown, Stand, Word, MAX_RUNS},
    turn::Outcome,
};

/// What the runtime does with a goal, in the chat it belongs to.
#[derive(Clone, Debug, PartialEq)]
pub enum ToGoal {
    /// Writes it down. Without a chat a new one is made for it.
    Set {
        by: RunId,
        chat: Option<SessionId>,
        aim: Box<Aim>,
        /// It takes the place of the goal the chat had, and counts from nothing.
        anew: bool,
    },
    /// Changes the goal of this chat, whichever chat the runtime has selected.
    Tell { chat: SessionId, what: AppCommand },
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

/// What came of a message that may be meant for the app.
#[derive(Debug, PartialEq)]
pub enum Told {
    /// It is for the agent.
    Message(Message),
    Done,
    /// The goal is to be shown, or written down where there is none.
    Goal,
}

/// A goal on its way to the runtime.
struct Setting {
    by: RunId,
    chat: Option<SessionId>,
    /// What its first run is asked for. Nothing where no run is to start.
    first: Option<Message>,
    /// The message that set it. It goes back into the box when that fails.
    typed: Option<Message>,
}

/// A run that was started here.
struct Ran {
    goal: Option<GoalId>,
    /// The tools that were used for the goal before it.
    tools: u64,
    /// It only plans.
    plan: bool,
    ended: Option<(SessionId, Outcome)>,
}

/// What is known about the goals of the chats that were open.
#[derive(Default)]
pub(super) struct Goals {
    pub(super) of: HashMap<SessionId, Goal>,
    pub(super) work: HashMap<SessionId, GoalInvocationStatus>,
    setting: Option<Setting>,
    runs: HashMap<RunId, Ran>,
    rounds: HashMap<SessionId, Rounds>,
    /// Chats whose goal was paused, before the runtime says so.
    pausing: HashSet<SessionId>,
    /// Chats whose goal goes on as soon as nothing else works there.
    going: HashSet<SessionId>,
    /// Chats whose goal goes away as soon as nothing works there.
    removing: HashSet<SessionId>,
    /// Sent messages do not count towards goals.
    left_out: bool,
}

impl Goals {
    /// Nothing goes on by itself in a project that was left.
    pub(super) fn leave_project(&mut self) {
        self.runs.clear();
        self.rounds.clear();
        self.pausing.clear();
        self.going.clear();
        self.removing.clear();
    }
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

    /// Whether something works in this chat, or will in a moment.
    fn is_busy_in(&self, chat: SessionId) -> bool {
        let setting = self.goals.setting.as_ref();
        self.is_held(chat)
            || self.live.values().any(|live| live.chat == Some(chat))
            || setting.is_some_and(|setting| setting.chat == Some(chat))
    }

    /// Whether this run works for the goal of its chat.
    fn is_for_goal(&self, chat: SessionId, run: RunId) -> bool {
        let goal = self.goals.of.get(&chat).map(|goal| goal.id);
        let ran = self.goals.runs.get(&run).and_then(|ran| ran.goal);
        self.is_held(chat) || (ran.is_some() && ran == goal)
    }

    /// Whether a run for this goal ended well and its last reports are still on their way.
    fn is_between(&self, chat: SessionId, goal: &Goal) -> bool {
        let ended = Some((chat, Outcome::Done));
        let mut runs = self.goals.runs.iter();
        !self.goals.pausing.contains(&chat)
            && runs.any(|(run, ran)| {
                ran.goal == Some(goal.id)
                    && ran.ended == ended
                    && !ran.plan
                    && goal::goes_on(goal, *run)
            })
    }

    /// Whether something works in the open chat, or will in a moment.
    pub fn is_busy(&self) -> bool {
        self.goals.setting.is_some()
            || self.working().is_some()
            || self.open.is_some_and(|chat| self.is_held(chat))
    }

    /// How long the run that works for the goal has worked, in milliseconds.
    fn running(&self, now: i64) -> Option<u64> {
        let run = self.working()?;
        if !self.is_for_goal(self.open?, run) {
            return None;
        }
        Some(u64::try_from(now - self.live.get(&run)?.began).unwrap_or(0))
    }

    /// The goal of the open chat, for the line on the message box.
    pub fn goal_shown(&self, now: i64) -> Option<Shown> {
        let chat = self.open?;
        let goal = self
            .goal()
            .filter(|_| !self.goals.removing.contains(&chat))?;
        let running = self
            .running(now)
            .filter(|_| goal.lifecycle == GoalLifecycle::Active);
        let mut shown = goal::shown(goal, self.goal_work(), running);
        let idle = self.goals.rounds.get(&chat).copied().unwrap_or_default();
        // It goes on when the run that works now is over, or when all of the last one is here.
        let next = shown.stand == Stand::Waits && self.is_between(chat, goal);
        let goes = self.goals.going.contains(&chat) || next;
        if goes && shown.stand != Stand::Reached {
            (shown.stand, shown.word) = (Stand::Working, None);
        }
        if shown.stand == Stand::Waits && shown.word.is_none() && idle.is_idle() {
            let why = goal::stopped("insufficient_progress");
            shown.word = why.map(|why| Word::Stopped(why.to_owned()));
        }
        Some(shown)
    }

    pub fn goal_facts(&self, now: i64) -> Vec<Fact> {
        self.goal().map_or_else(Vec::new, |goal| {
            goal::facts(goal, self.running(now).unwrap_or(0))
        })
    }

    /// Whether the line about the goal changes with every second.
    pub fn goal_ticks(&self) -> bool {
        self.goal()
            .is_some_and(|goal| goal.lifecycle == GoalLifecycle::Active)
            && self.running(0).is_some()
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

    /// Whether a message can set a goal.
    pub(super) fn takes_goals(&self) -> bool {
        !self.goals.left_out && self.rewriting().is_none()
    }

    /// Does what a message asks for that is not for the agent, such as "/goal". While
    /// goals are hidden everything is for the agent.
    pub fn heed(&mut self, message: Message, now: i64) -> Told {
        let asked = goal::asked(&message.text).filter(|_| self.takes_goals());
        let Some(asked) = asked else {
            return match self.heed_question(message, now) {
                Some(message) => Told::Message(message),
                None => Told::Done,
            };
        };
        if !matches!(asked, Asked::Show | Asked::Aim(_)) && self.goal().is_none() {
            self.notice = Some(Problem {
                text: tr!("This chat has no goal.").into(),
                ..Problem::default()
            });
            self.dirty.head = true;
            return Told::Done;
        }
        match asked {
            Asked::Show => return Told::Goal,
            Asked::Pause => self.pause_goal(),
            Asked::GoOn => self.go_on(now),
            Asked::Confirm => self.answer_goal(true, now),
            Asked::Remove => self.remove_goal(),
            Asked::Aim(_) if self.is_busy() => {
                self.add(message, None);
            }
            Asked::Aim(text) => self.aim_at(text, message),
        }
        Told::Done
    }

    /// Starts a message that waited. One that sets a goal does that now.
    pub(super) fn start_waiting(&mut self, message: Message, now: i64) {
        match goal::asked(&message.text) {
            Some(Asked::Aim(text)) if !self.goals.left_out => self.aim_at(text, message),
            _ => self.start(message, now),
        }
    }

    /// Works towards this from now on, without a limit. A goal from before is over.
    fn aim_at(&mut self, text: String, typed: Message) {
        let aim = Aim {
            text: text.clone(),
            ..Aim::default()
        };
        let first = Message {
            text,
            ..typed.clone()
        };
        self.put_goal(aim, true, Some(first), Some(typed));
    }

    /// Sets the goal of this chat and works on it.
    pub fn set_goal(&mut self, aim: Aim) -> bool {
        let first = Message::from(aim.text.as_str());
        self.put_goal(aim, false, Some(first), None)
    }

    /// Brings a goal back that was taken away. Nothing starts.
    pub fn return_goal(&mut self, aim: Aim) -> bool {
        self.put_goal(aim, false, None, None)
    }

    fn put_goal(
        &mut self,
        aim: Aim,
        anew: bool,
        first: Option<Message>,
        typed: Option<Message>,
    ) -> bool {
        if aim.text.trim().is_empty() || self.is_busy() || !self.ready {
            return false;
        }
        let by = Uuid::new_v4();
        self.goals.setting = Some(Setting {
            by,
            chat: self.open,
            first,
            typed,
        });
        if let Some(chat) = self.open {
            self.goals.rounds.remove(&chat);
            self.goals.pausing.remove(&chat);
        } else {
            self.making = Some(by);
        }
        self.notice = None;
        self.dirty.head = true;
        self.out.push(Order::Goal(ToGoal::Set {
            by,
            chat: self.open,
            aim: Box::new(aim),
            anew,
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
        let Some(setting) = self.goals.setting.take_if(|setting| setting.by == by) else {
            return;
        };
        self.dirty.head = true;
        if let Some(chat) = chat {
            self.made(by, chat);
        } else if self.making == Some(by) {
            self.making = None;
        }
        if let Some(error) = error {
            self.notice = Some(problem(&error));
            if let Some(typed) = setting.typed.filter(|_| chat == self.open) {
                self.compose.give_back(typed);
            }
            return;
        }
        if let (Some(chat), Some(first)) = (chat, setting.first) {
            self.work_on(chat, first, now);
        }
    }

    fn tell_goal(&mut self, chat: SessionId, what: AppCommand) {
        self.out.push(Order::Goal(ToGoal::Tell { chat, what }));
    }

    /// Goes on with a goal that waits, was paused or had stopped.
    pub fn go_on(&mut self, now: i64) {
        let (Some(chat), Some(goal)) = (self.open, self.goal()) else {
            return;
        };
        let paused = goal.lifecycle != GoalLifecycle::Active;
        let works = self.is_busy();
        if goal.lifecycle == GoalLifecycle::Complete || (works && !paused) {
            return;
        }
        // Whoever goes on after a request that never said what it used accepts that it
        // counts in full.
        let unknown = goal
            .accounting
            .as_ref()
            .is_some_and(|account| account.counters.unresolved_tokens > 0);
        self.goals.rounds.remove(&chat);
        self.goals.pausing.remove(&chat);
        if paused || unknown {
            self.tell_goal(chat, AppCommand::ResumeGoal);
        }
        self.has_heard(chat);
        if works {
            self.goals.going.insert(chat);
        } else {
            self.work_on(chat, goal::GO_ON.into(), now);
        }
    }

    /// What was said about the goal is answered with the run that starts now.
    fn has_heard(&mut self, chat: SessionId) {
        let Some(goal) = self.goals.of.get_mut(&chat) else {
            return;
        };
        let goal_id = goal.id;
        if goal.completion_report.take().is_some() {
            self.tell_goal(chat, AppCommand::DismissGoalReport { goal_id });
        }
    }

    /// Starts to work on the goal of a chat, which may not be the open one.
    fn work_on(&mut self, chat: SessionId, first: Message, now: i64) {
        let Some(goal) = self.goals.of.get(&chat) else {
            return;
        };
        if !Aim::of(goal).is_checked() {
            self.start_in(chat, first, Some(goal.id), now);
            return;
        }
        let order = Order::Goal(ToGoal::Work {
            chat,
            goal: goal.id,
            runs: MAX_RUNS,
            seconds: goal::seconds_left(goal),
        });
        self.notice = None;
        self.out.push(order);
    }

    /// Stops the work on the goal, with the run that does it. Messages no longer count
    /// towards it.
    pub fn pause_goal(&mut self) {
        let active = self
            .goal()
            .is_some_and(|goal| goal.lifecycle == GoalLifecycle::Active);
        if let Some(chat) = self.open.filter(|_| active) {
            self.goals.going.remove(&chat);
            if self.goals.pausing.insert(chat) {
                self.tell_goal(chat, AppCommand::PauseGoal);
            }
            self.dirty.head = true;
        }
    }

    /// The person stopped a run. A goal it worked for would only start the next one.
    pub(super) fn stopped_for_goal(&mut self, run: RunId) {
        if self.open.is_some_and(|chat| self.is_for_goal(chat, run)) {
            self.pause_goal();
        }
    }

    /// Takes the goal away. What was done for it stays. A run that works for it stops
    /// first, and any other goes on.
    pub fn remove_goal(&mut self) {
        let Some(chat) = self.open.filter(|_| self.goal().is_some()) else {
            return;
        };
        self.dirty.head = true;
        self.goals.removing.insert(chat);
        if let Some(run) = self.working() {
            self.stopped_for_goal(run);
        } else if self.is_held(chat) {
            self.pause_goal();
        }
        self.remove_when_quiet(chat);
    }

    fn remove_when_quiet(&mut self, chat: SessionId) -> bool {
        let goes = self.goals.removing.contains(&chat) && !self.is_busy_in(chat);
        if goes {
            self.tell_goal(chat, AppCommand::ClearGoal);
        }
        goes
    }

    // One run after the other

    pub(super) fn goal_runs(&mut self, run: RunId, goal: Option<GoalId>, plan: bool, own: bool) {
        let chat = self.live.get(&run).and_then(|live| live.chat);
        let known = chat.and_then(|chat| self.goals.of.get(&chat));
        let tools = known.map_or(0, goal::tools);
        let ran = Ran {
            goal,
            tools,
            plan,
            ended: None,
        };
        self.goals.runs.insert(run, ran);
        if let Some(chat) = chat.filter(|_| goal.is_some()) {
            if !own {
                self.goals.rounds.remove(&chat);
            }
            self.has_heard(chat);
        }
    }

    pub(super) fn goal_run_over(&mut self, run: RunId, chat: SessionId, outcome: Outcome) {
        if let Some(ran) = self.goals.runs.get_mut(&run) {
            ran.ended = Some((chat, outcome));
        }
    }

    /// Everything about a run arrived. The goal of its chat goes on, after a message that
    /// waits.
    pub(super) fn goal_after(&mut self, run: RunId, now: i64) {
        let Some(ran) = self.goals.runs.remove(&run) else {
            return;
        };
        let Some((chat, outcome)) = ran.ended else {
            return;
        };
        if self.remove_when_quiet(chat) {
            return;
        }
        let Some(goal) = self.goals.of.get(&chat) else {
            return;
        };
        let rounds = self.goals.rounds.entry(chat).or_default();
        if outcome == Outcome::Done && ran.goal == Some(goal.id) {
            rounds.ended(ran.tools, goal::tools(goal));
        }
        let ended_well =
            outcome == Outcome::Done && !ran.plan && !self.questions.contains_key(&chat);
        let goes = (self.goals.going.remove(&chat) || ended_well)
            && !self.goals.left_out
            && !rounds.is_idle()
            && goal::goes_on(goal, run)
            && !self.goals.pausing.contains(&chat)
            && !self.is_busy_in(chat);
        self.dirty.head = true;
        if !goes {
            return;
        }
        let goal = goal.id;
        let waits = self.notes.get_mut(&chat).and_then(|notes| {
            let at = notes.iter().position(|note| note.into.is_none())?;
            Some(notes.remove(at).message())
        });
        match waits {
            Some(message) if self.open == Some(chat) => self.start_waiting(message, now),
            Some(message) => self.start_in(chat, message, Some(goal), now),
            None => self.start_in(chat, goal::GO_ON.into(), Some(goal), now),
        }
    }

    /// The runtime did not do what was asked of a goal.
    pub(super) fn goal_failed(&mut self, order: &AppCommand) {
        match order {
            AppCommand::PauseGoal => self.goals.pausing.clear(),
            AppCommand::ClearGoal => self.goals.removing.clear(),
            _ => {}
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
            (Some(Word::Reached(_)), true) => {
                self.tell_goal(chat, AppCommand::ConfirmGoalReport { goal_id: goal });
            }
            (Some(Word::Reached(_) | Word::Left(_) | Word::Asks(_)), false) => {
                self.tell_goal(chat, AppCommand::DismissGoalReport { goal_id: goal });
            }
            (Some(Word::Passes | Word::Stopped(_)), false) => {
                self.goals.work.remove(&chat);
                self.goals.rounds.remove(&chat);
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
                let active = goal
                    .as_ref()
                    .is_some_and(|goal| goal.lifecycle == GoalLifecycle::Active);
                if !active {
                    self.goals.pausing.remove(session_id);
                }
                match goal {
                    Some(goal) => {
                        let goal = Goal::clone(goal);
                        self.goals.of.insert(*session_id, goal);
                    }
                    None => {
                        self.goals.of.remove(session_id);
                        self.goals.work.remove(session_id);
                        self.goals.rounds.remove(session_id);
                        self.goals.removing.remove(session_id);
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
                if over && !self.remove_when_quiet(*session_id) && self.open == Some(*session_id) {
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
