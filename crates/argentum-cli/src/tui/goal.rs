// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of the session: "/goal", its line above the message box, and the work on it,
//! which goes on run after run.

use std::time::Instant;

use argentum_domain::{
    goal_supervision::{GoalInvocationStatus, SupervisionRequest},
    AppCommand, ConversationRole, Goal, GoalId, GoalLifecycle, RunId, TaskLifecycle,
};
use argentum_runtime::{TaskSubmission, TaskSubmissionResult};
use argentum_view::goal::{self, Aim, Asked, Rounds, Shown, Stand, Word, MAX_RUNS, MAX_TEXT};
use tokio::task::JoinSet;

use super::{
    command_task, dispatch_tui_action,
    style::{cells, Row, Tone},
    CommandCompletion, CommandKind, TimelineKind, TuiAction, TuiState,
};
use crate::LocalCommandHandle;

const NONE: &str = "This session has no goal. Write /goal and then what should be reached. \
It has no limit.";

/// What the owner says with "/goal confirm" once every check passed.
const REACHED: &str = "The owner confirmed in the terminal that the goal is reached.";

/// How long the checks may take once more after that, in seconds.
const LAST_CHECK: u64 = 1_800;

#[derive(Default)]
pub(super) struct Goals {
    /// The goal of the session on screen.
    pub(super) now: Option<Goal>,
    work: Option<GoalInvocationStatus>,
    /// The goal whose work goes on by itself, and that messages count towards.
    goes: Option<GoalId>,
    rounds: Rounds,
    run: Option<Working>,
    starts: Option<Start>,
    /// It is taken away once nothing works for it.
    leaves: bool,
    /// The runtime works on it by itself until its checks pass.
    pub(super) supervised: bool,
}

/// The run that works for the goal.
struct Working {
    run: RunId,
    /// The tools that were used for the goal before it.
    tools: u64,
    since: Instant,
}

/// What the work begins with once the goal is set.
struct Start {
    prompt: String,
    /// What was typed. It comes back when the goal is refused.
    typed: Option<String>,
}

/// A run for the goal that is over.
pub(super) struct Over {
    run: RunId,
    tools: u64,
    well: bool,
}

/// The text cut to a width, with dots where something is missing.
fn cut(text: &str, columns: usize) -> String {
    if cells(text) <= columns {
        return text.to_owned();
    }
    let mut row = Row::plain(text);
    row.clip(columns.saturating_sub(3));
    format!("{}...", row.text.trim_end())
}

/// Reads stored messages in their order.
#[derive(Default)]
pub(super) struct Reader {
    /// The app asked for this run by itself.
    own: bool,
}

impl Reader {
    /// Who speaks in the next message, and what is shown of it. What the app asks for by
    /// itself is not from the owner, and the end of such a reply is a report for the app.
    pub(super) fn read(&mut self, role: ConversationRole, text: String) -> (TimelineKind, String) {
        if role == ConversationRole::Assistant {
            let words = self.own.then(|| goal::in_words(&text)).flatten();
            return (TimelineKind::Assistant, words.unwrap_or(text));
        }
        let own = goal::own(&text);
        self.own = own.is_some();
        match own {
            Some(own) => (TimelineKind::System, own.label().to_owned()),
            None => (TimelineKind::User, text),
        }
    }
}

impl TuiState {
    pub(super) fn goal_loaded(&mut self, goal: Option<Goal>) {
        let id = goal.as_ref().map(|goal| goal.id);
        if id != self.goals.now.as_ref().map(|goal| goal.id) {
            self.goals.work = None;
            self.goals.goes = None;
            self.goals.rounds = Rounds::default();
        }
        self.goals.now = goal;
    }

    pub(super) fn goal_worked(&mut self, work: Option<GoalInvocationStatus>) {
        self.goals.work = work;
    }

    /// The goal that messages of the owner count towards.
    pub(super) fn counts_towards(&self) -> Option<GoalId> {
        let goal = self.goals.now.as_ref()?;
        let goes = self.goals.goes == Some(goal.id)
            && goal.lifecycle == GoalLifecycle::Active
            && !Aim::of(goal).is_checked();
        goes.then_some(goal.id)
    }

    /// Whether nothing else may start now.
    pub(super) fn goal_holds(&self) -> bool {
        self.goals.starts.is_some() || self.goals.supervised
    }

    /// Whether this run works for the goal, so that stopping it pauses the goal.
    pub(super) fn is_for_goal(&self, run: RunId) -> bool {
        let active = |goal: &Goal| goal.lifecycle == GoalLifecycle::Active;
        self.goals.now.as_ref().is_some_and(active)
            && (self.goals.supervised || self.goals.run.as_ref().is_some_and(|one| one.run == run))
    }

    /// Stops the work on the goal, with the run that does it.
    pub(super) fn pause_goal(&mut self) -> TuiAction {
        self.goals.goes = None;
        TuiAction::Dispatch(AppCommand::PauseGoal)
    }

    // What the owner asks for

    pub(super) fn goal_command(&mut self, asked: Asked, typed: String) -> TuiAction {
        if let Asked::Aim(text) = asked {
            return self.aim_at(text, typed);
        }
        self.clear_composer();
        let Some(goal) = self.goals.now.as_ref() else {
            self.append_system(NONE);
            return TuiAction::Redraw;
        };
        let (id, active) = (goal.id, goal.lifecycle == GoalLifecycle::Active);
        match asked {
            Asked::Pause if active => return self.pause_goal(),
            Asked::Pause => self.append_system("Nothing works on the goal."),
            Asked::GoOn => return self.go_on(),
            Asked::Confirm => match self.goal_shown().and_then(|shown| shown.word) {
                Some(Word::Reached(_)) => {
                    return TuiAction::Dispatch(AppCommand::ConfirmGoalReport { goal_id: id });
                }
                Some(Word::Passes) => return TuiAction::GoalReached(id),
                _ => self.append_system("The agent has not said yet that the goal is reached."),
            },
            Asked::Remove => return self.remove_goal(active),
            Asked::Show | Asked::Aim(_) => {
                let words = self.goal_in_words();
                self.append_system(&words);
            }
        }
        TuiAction::Redraw
    }

    fn remove_goal(&mut self, active: bool) -> TuiAction {
        if self.goals.supervised || self.goals.run.is_some() {
            self.goals.leaves = true;
            return if active {
                self.pause_goal()
            } else {
                TuiAction::Redraw
            };
        }
        if self.active_run_id.is_some() {
            self.append_system("A run is still working. Wait for it or use /stop.");
            return TuiAction::Redraw;
        }
        TuiAction::Dispatch(AppCommand::ClearGoal)
    }

    /// Why no work on a goal can start now.
    fn no_goal_now(&self) -> Option<String> {
        let Some(target) = self.submission_target() else {
            return Some("No session is open yet. Your text is kept.".into());
        };
        if let Some(issue) = &self.coding_preflight_issue {
            return Some(format!("The model cannot work here: {issue}"));
        }
        if self.settings_busy || self.access_pending {
            return Some("Settings are being applied. Your text is kept.".into());
        }
        if self.active_run_id.is_some()
            || self.manual_compaction.is_some()
            || self.session_transition
            || self.goal_holds()
            || self.followups.has_in_flight(&target)
        {
            return Some(
                "A run is still working. Wait for it or use /stop. Your text is kept.".into(),
            );
        }
        if !self.followups.pending_list(&target).is_empty() {
            return Some(
                "Messages are still waiting. Use /queue continue or /queue discard first.".into(),
            );
        }
        None
    }

    /// Works towards this from now on, without a limit. A goal from before is over.
    fn aim_at(&mut self, text: String, typed: String) -> TuiAction {
        let mut why = self.no_goal_now();
        if text.len() > MAX_TEXT {
            why = Some("A goal can be up to 16 KB long. Your text is kept.".into());
        } else if !self.pending_files.is_empty() {
            why = Some("A goal takes no files. Send them with a message, or use /detach.".into());
        }
        if let Some(why) = why {
            self.status = why;
            return TuiAction::Redraw;
        }
        let mut commands = Vec::new();
        if self.goals.now.is_some() {
            commands.push(AppCommand::ClearGoal);
        }
        commands.push(AppCommand::SetGoal {
            objective: text.clone(),
            token_budget: None,
            tool_budget: None,
            time_budget_seconds: None,
        });
        self.clear_composer();
        self.goals.starts = Some(Start {
            prompt: text,
            typed: Some(typed),
        });
        TuiAction::Goal(commands)
    }

    fn go_on(&mut self) -> TuiAction {
        let why = self.no_goal_now();
        let Some(goal) = self.goals.now.as_ref() else {
            return TuiAction::Redraw;
        };
        let spent = goal::spent(goal).and_then(goal::stopped).map(str::to_owned);
        let why = if goal.lifecycle == GoalLifecycle::Complete {
            Some("The goal is reached. Write /goal and what comes next.".into())
        } else {
            why.or(spent)
        };
        if let Some(why) = why {
            self.append_system(&why);
            return TuiAction::Redraw;
        }
        // Whoever goes on after a request that never said what it used accepts that it
        // counts in full.
        let unknown = goal
            .accounting
            .as_ref()
            .is_some_and(|account| account.counters.unresolved_tokens > 0);
        let mut commands = Vec::new();
        if goal.lifecycle != GoalLifecycle::Active || unknown {
            commands.push(AppCommand::ResumeGoal);
        }
        if goal.completion_report.is_some() {
            commands.push(AppCommand::DismissGoalReport { goal_id: goal.id });
        }
        self.goals.starts = Some(Start {
            prompt: goal::GO_ON.into(),
            typed: None,
        });
        TuiAction::Goal(commands)
    }

    // How it stands

    fn goal_running(&self) -> Option<u64> {
        let goal = self.goals.now.as_ref()?;
        let run = self.goals.run.as_ref()?;
        let running = u64::try_from(run.since.elapsed().as_millis()).unwrap_or(u64::MAX);
        (goal.lifecycle == GoalLifecycle::Active).then_some(running)
    }

    pub(super) fn goal_shown(&self) -> Option<Shown> {
        let goal = self.goals.now.as_ref()?;
        let running = self.goal_running();
        let mut shown = goal::shown(goal, self.goals.work.as_ref(), running);
        if self.goals.supervised && shown.stand != Stand::Reached {
            (shown.stand, shown.word) = (Stand::Working, None);
        }
        if shown.stand == Stand::Waits && shown.word.is_none() && self.goals.rounds.is_idle() {
            let why = goal::stopped("insufficient_progress");
            shown.word = why.map(|why| Word::Stopped(why.to_owned()));
        }
        Some(shown)
    }

    /// The goal in one line above the message box, with the command that comes next.
    pub(super) fn goal_row(&self, columns: usize) -> Option<Row> {
        let shown = self.goal_shown()?;
        let next = match (&shown.word, shown.stand) {
            (Some(Word::Reached(_) | Word::Passes), _) => Some("/goal confirm"),
            (_, Stand::Reached) => Some("/goal clear"),
            (Some(Word::Asks(_)), _) | (_, Stand::Working) => None,
            _ => shown.goes.then_some("/goal resume"),
        };
        let end: Vec<&str> = shown.used.as_deref().into_iter().chain(next).collect();
        let end = end.join("  ");
        let name = shown.name();
        let line = shown.line().split_whitespace().collect::<Vec<_>>();
        let mut row = Row::toned(name, Tone::Strong);
        let room = columns.saturating_sub(cells(name) + cells(&end) + 4);
        if room >= 8 {
            let line = cut(&line.join(" "), room);
            row.push("  ", Tone::Plain);
            row.push(&line, Tone::Muted);
            row.push(&" ".repeat(room - cells(&line) + 2), Tone::Plain);
            row.push(&end, Tone::Faint);
        }
        Some(row)
    }

    /// Everything about the goal, one line each.
    pub(super) fn goal_in_words(&self) -> String {
        let (Some(goal), Some(shown)) = (self.goals.now.as_ref(), self.goal_shown()) else {
            return NONE.into();
        };
        let mut lines = vec![shown.name().to_owned(), goal.objective.clone()];
        lines.extend(shown.word.as_ref().map(Word::said));
        let facts = goal::facts(goal, self.goal_running().unwrap_or(0));
        let facts: Vec<String> = facts
            .into_iter()
            .map(|fact| format!("{} {}", fact.name, fact.value))
            .collect();
        if !facts.is_empty() {
            lines.push(facts.join(" \u{b7} "));
        }
        for check in goal::checks(goal, self.goals.work.as_ref()) {
            let state = match check.passes {
                Some(true) => "passed",
                Some(false) => "failed",
                None => "not run yet",
            };
            lines.push(format!("{}: {state}", check.name));
        }
        lines.push("/goal pause, /goal resume, /goal confirm, or /goal clear".into());
        lines.join("\n")
    }

    // One run after the other

    /// A run was handed over. Says which report of the goal it answers.
    pub(super) fn goal_run_begins(
        &mut self,
        submission: &TaskSubmission,
        goal: Option<GoalId>,
    ) -> Option<GoalId> {
        let known = self.goals.now.as_mut().filter(|one| Some(one.id) == goal)?;
        self.goals.run = Some(Working {
            run: submission.run_id,
            tools: goal::tools(known),
            since: Instant::now(),
        });
        if goal::own(&submission.prompt).is_none() {
            self.goals.rounds = Rounds::default();
        }
        known.completion_report.take().map(|_| known.id)
    }

    pub(super) fn goal_run_over(&mut self, ended: &TaskSubmissionResult) -> Option<Over> {
        let run = self.goals.run.take_if(|one| one.run == ended.run_id)?;
        Some(Over {
            run: run.run,
            tools: run.tools,
            well: ended.result.is_ok() && ended.terminal_lifecycle == Some(TaskLifecycle::Complete),
        })
    }

    /// Everything about a run for the goal arrived. The work goes on, after a message that
    /// waits.
    pub(super) fn goal_after(&mut self, over: &Over, goal: Option<Goal>) -> TuiAction {
        if std::mem::take(&mut self.goals.leaves) {
            return TuiAction::Dispatch(AppCommand::ClearGoal);
        }
        let Some(goal) = goal.filter(|goal| Some(goal.session_id) == self.active_session_id) else {
            return TuiAction::Redraw;
        };
        if over.well {
            self.goals.rounds.ended(over.tools, goal::tools(&goal));
        }
        self.goals.now = Some(goal);
        let (Some(id), Some(target)) = (self.counts_towards(), self.submission_target()) else {
            return TuiAction::Redraw;
        };
        let goal = self.goals.now.as_ref().expect("it counts");
        if !over.well || self.quit_armed || goal::spent(goal).is_some() {
            return TuiAction::Redraw;
        }
        if self.followups.goes_for_goal(&target, id) {
            return self.next_run();
        }
        let goes = goal::goes_on(goal, over.run)
            && !self.goals.rounds.is_idle()
            && !self.has_question(over.run);
        if goes {
            self.work_on(id, goal::GO_ON)
        } else {
            TuiAction::Redraw
        }
    }

    /// Starts a run for the goal. What is being typed stays.
    fn work_on(&mut self, goal: GoalId, prompt: &str) -> TuiAction {
        let Some(target) = self.submission_target() else {
            return TuiAction::Redraw;
        };
        let queued = self
            .followups
            .enqueue_with_skill(target, prompt.to_owned(), Some(goal), None);
        if let Err(why) = queued {
            self.append_system(why);
            return TuiAction::Redraw;
        }
        match goal::own(prompt) {
            Some(own) => self.append_system(own.label()),
            None => self.record_user_prompt(prompt),
        }
        self.next_run()
    }

    fn next_run(&mut self) -> TuiAction {
        self.take_ready_submission()
            .map_or(TuiAction::Redraw, |submission| {
                TuiAction::Submit(Box::new(submission))
            })
    }

    /// The goal was not set or could not go on.
    pub(super) fn goal_refused(&mut self) {
        let typed = self.goals.starts.take().and_then(|start| start.typed);
        if let Some(typed) = typed.filter(|_| self.composer.is_empty()) {
            self.composer_cursor = typed.len();
            self.composer = typed;
        }
    }

    /// The runtime no longer works on it by itself.
    pub(super) fn supervision_over(&mut self) -> TuiAction {
        self.goals.supervised = false;
        if std::mem::take(&mut self.goals.leaves) {
            TuiAction::Dispatch(AppCommand::ClearGoal)
        } else {
            TuiAction::Redraw
        }
    }
}

/// Sets the goal, or makes it go on. The work starts when that is done.
pub(super) fn set(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    tasks: &mut JoinSet<CommandCompletion>,
    commands: Vec<AppCommand>,
) {
    state.status = "Starting on the goal".into();
    let local = local.clone();
    command_task(tasks, CommandKind::Goal, async move {
        for command in commands {
            local
                .dispatch(command)
                .await
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    });
}

/// The goal is set, so the work on it starts.
pub(super) fn start(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    tasks: &mut JoinSet<CommandCompletion>,
) {
    let Some(first) = state.goals.starts.take() else {
        return;
    };
    let goal = local.goal_accounting_snapshot().ok().flatten();
    let Some(goal) = goal.filter(|goal| Some(goal.session_id) == state.active_session_id) else {
        return;
    };
    let id = goal.id;
    state.goal_loaded(Some(goal.clone()));
    state.goals.goes = Some(id);
    state.goals.rounds = Rounds::default();
    if !Aim::of(&goal).is_checked() {
        let action = state.work_on(id, &first.prompt);
        dispatch_tui_action(state, local, tasks, action);
        return;
    }
    // With checks the runtime goes on by itself until they pass.
    let request = SupervisionRequest {
        goal_id: id,
        iteration_limit: MAX_RUNS,
        elapsed_seconds: goal::seconds_left(&goal),
        pause_on_session_switch: true,
    };
    supervise(state, local, tasks, request, true);
}

/// The owner says that a goal whose checks passed is reached. They run once more for that.
pub(super) fn reached(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    tasks: &mut JoinSet<CommandCompletion>,
    goal_id: GoalId,
) {
    match local.attest_goal_acceptance(goal_id, REACHED) {
        Ok(_) => {
            let request = SupervisionRequest {
                goal_id,
                iteration_limit: 1,
                elapsed_seconds: LAST_CHECK,
                pause_on_session_switch: true,
            };
            supervise(state, local, tasks, request, false);
        }
        Err(error) => state.append_system(&format!("Not confirmed: {error}")),
    }
}

/// `works` has the model work on the goal, otherwise only its checks run.
fn supervise(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    tasks: &mut JoinSet<CommandCompletion>,
    request: SupervisionRequest,
    works: bool,
) {
    state.goals.supervised = true;
    let local = local.clone();
    command_task(tasks, CommandKind::Supervise, async move {
        let ended = if works {
            local.deliver_goal(request).await
        } else {
            local.supervise_goal(request).await
        };
        ended.map(drop).map_err(|error| error.to_string())
    });
}

#[cfg(test)]
pub(super) mod tests {
    use std::path::PathBuf;

    use argentum_domain::{
        goal_accounting::GoalAccounting, GoalCompletionReport, GoalReportStatus,
    };
    use uuid::Uuid;

    use super::*;
    use crate::tui::InputEvent;

    pub(in crate::tui) fn goal(text: &str) -> Goal {
        let at = argentum_domain::now();
        Goal {
            id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            objective: text.into(),
            lifecycle: GoalLifecycle::Active,
            token_budget: None,
            tool_budget: None,
            time_budget_seconds: None,
            tokens_used: 0,
            tools_used: 0,
            iteration: 0,
            next_action: String::new(),
            verification_history: Vec::new(),
            created_at: at,
            updated_at: at,
            accounting: Some(GoalAccounting::new(false)),
            definition_revision: Uuid::new_v4(),
            acceptance: None,
            owner_attestation: None,
            completion: None,
            completion_report: None,
        }
    }

    fn with(goal: Option<Goal>) -> TuiState {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.active_session_id = goal.as_ref().map(|goal| goal.session_id);
        state.goal_loaded(goal);
        state
    }

    fn write(state: &mut TuiState, text: &str) -> TuiAction {
        state.apply_input(InputEvent::Text(text.into()));
        state.apply_input(InputEvent::Enter)
    }

    fn row(state: &TuiState) -> String {
        state.goal_row(80).expect("a line").text
    }

    #[test]
    fn the_line_says_how_the_goal_stands_and_what_comes_next() {
        assert!(with(None).goal_row(80).is_none());
        let mut aim = goal("Import 100,000 rows\nin under 3 seconds");
        let mut state = with(Some(aim.clone()));
        let line = row(&state);
        assert!(line.starts_with("Goal  Import 100,000 rows in under 3 seconds"));
        assert!(
            line.ends_with("/goal resume") && cells(&line) == 80,
            "{line}"
        );

        aim.completion_report = Some(GoalCompletionReport {
            run_id: Uuid::new_v4(),
            summary: "It takes 2.6 seconds.".into(),
            status: GoalReportStatus::Complete,
            reported_at: argentum_domain::now(),
        });
        state.goal_loaded(Some(aim.clone()));
        assert!(row(&state).ends_with("/goal confirm"), "{}", row(&state));
        let id = aim.id;
        assert!(matches!(
            write(&mut state, "/goal confirm"),
            TuiAction::Dispatch(AppCommand::ConfirmGoalReport { goal_id }) if goal_id == id
        ));

        aim.lifecycle = GoalLifecycle::Complete;
        state.goal_loaded(Some(aim));
        assert!(row(&state).ends_with("/goal clear"), "{}", row(&state));
        assert!(matches!(
            write(&mut state, "/goal clear"),
            TuiAction::Dispatch(AppCommand::ClearGoal)
        ));
        // It stays one line that fits, however narrow the terminal is.
        for columns in 1..120 {
            let line = state.goal_row(columns).expect("a line").text;
            assert!(cells(&line) <= columns.max(cells("Goal reached")), "{line}");
        }
    }

    #[test]
    fn what_cannot_be_done_is_said_and_nothing_is_lost() {
        let mut state = with(None);
        for words in ["/goal", "/goal pause", "/goal resume", "/goal clear"] {
            assert!(matches!(write(&mut state, words), TuiAction::Redraw));
            assert_eq!(state.timeline.last().unwrap().text, NONE);
        }
        // No session is open, so the text stays in the message box.
        assert!(matches!(
            write(&mut state, "/goal Make it fast"),
            TuiAction::Redraw
        ));
        assert_eq!(state.composer, "/goal Make it fast");
        assert!(state.status.contains("No session is open"));
        state.clear_composer();

        let mut aim = goal("Make it fast");
        aim.lifecycle = GoalLifecycle::Paused;
        let mut state = with(Some(aim));
        write(&mut state, "/goal pause");
        assert_eq!(
            state.timeline.last().unwrap().text,
            "Nothing works on the goal."
        );
        write(&mut state, "/goal confirm");
        assert!(state.timeline.last().unwrap().text.contains("not said yet"));
        write(&mut state, "./goal");
        let words = &state.timeline.last().unwrap().text;
        assert!(words.contains("Make it fast") && words.contains("/goal resume"));
    }

    #[test]
    fn stored_messages_of_the_app_are_not_shown_as_the_owners() {
        let mut reader = Reader::default();
        let mut read = |role, text: &str| reader.read(role, text.into());
        let report = r#"{"status":"ready","summary":"All rows go in at once.","remaining":[]}"#;
        assert_eq!(
            read(ConversationRole::User, "Hello"),
            (TimelineKind::User, "Hello".into())
        );
        // An answer to the owner stays as it is.
        assert_eq!(read(ConversationRole::Assistant, report).1, report);
        let (kind, text) = read(ConversationRole::User, goal::GO_ON);
        assert!(kind == TimelineKind::System && text != goal::GO_ON);
        assert_eq!(
            read(ConversationRole::Assistant, report).1,
            "All rows go in at once."
        );
    }
}
