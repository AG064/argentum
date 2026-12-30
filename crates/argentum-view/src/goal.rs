// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of a chat: what is set, how far it is, and what its work says.

use argentum_domain::{
    goal_supervision::{CriterionEvidenceState, GoalInvocationState, GoalInvocationStatus},
    Goal, GoalLifecycle, GoalReportStatus, RunId, VerificationRunnerId,
};
use serde_json::Value;

use crate::{
    panel::short,
    say::{self, Said},
    settings::Unit,
    turn::took,
};

/// More checks than this cannot be asked for at once.
pub const MAX_CHECKS: usize = 4;

/// One press of the button works at most this many runs and this long.
pub const MAX_RUNS: u32 = 16;
pub const MAX_SECONDS: u64 = 86_400;

/// Work that goes on by itself needs a number for every limit. These stand for none.
const NO_TOKENS: u64 = 1_000_000_000_000;
const NO_COUNT: u64 = 100_000;
const NO_SECONDS: u64 = 604_800;

/// What one run of a goal may use when nobody said otherwise. A run that comes near one
/// of these hands over to the next, so they end nothing.
const EACH: Each = Each {
    tokens: Some(10_000_000),
    requests: Some(64),
    tools: Some(512),
    seconds: Some(1_800),
};

/// What the whole goal may use. Nothing where there is no limit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Whole {
    pub seconds: Option<u64>,
    pub tokens: Option<u64>,
    pub requests: Option<u64>,
    pub runs: Option<u64>,
    pub tools: Option<u64>,
}

/// What one run of it may use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Each {
    pub seconds: Option<u64>,
    pub tokens: Option<u64>,
    pub requests: Option<u64>,
    pub tools: Option<u64>,
}

/// A goal as the person writes it down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Aim {
    pub text: String,
    /// What has to pass. With any of these the work goes on by itself until they do.
    pub checks: Vec<VerificationRunnerId>,
    /// The person has the last word, also when the checks pass.
    pub confirm: bool,
    pub whole: Whole,
    pub each: Each,
}

impl Aim {
    pub fn of(goal: &Goal) -> Self {
        let some = |value: Option<u64>, none: u64| value.filter(|value| *value < none);
        let account = goal.accounting.as_ref();
        let each = account.map(|account| &account.per_run);
        let acceptance = goal.acceptance.as_ref();
        let own = |value: Option<u64>, usual: Option<u64>, none: u64| {
            some(value, none).filter(|value| Some(*value) != usual)
        };
        Self {
            text: goal.objective.clone(),
            checks: acceptance.map_or_else(Vec::new, |acceptance| {
                let criteria = acceptance.criteria.iter();
                criteria.map(|criterion| criterion.runner.clone()).collect()
            }),
            confirm: acceptance.is_some_and(|acceptance| acceptance.owner_attestation_required),
            whole: Whole {
                seconds: some(goal.time_budget_seconds, NO_SECONDS),
                tokens: some(goal.token_budget, NO_TOKENS),
                requests: some(
                    account
                        .and_then(|account| account.request_limit)
                        .map(u64::from),
                    NO_COUNT,
                ),
                runs: some(
                    account
                        .and_then(|account| account.iteration_limit)
                        .map(u64::from),
                    NO_COUNT,
                ),
                tools: some(goal.tool_budget.map(u64::from), NO_COUNT),
            },
            each: Each {
                seconds: own(
                    each.and_then(|each| each.elapsed_seconds),
                    EACH.seconds,
                    NO_SECONDS,
                ),
                tokens: own(
                    each.and_then(|each| each.token_limit),
                    EACH.tokens,
                    NO_TOKENS,
                ),
                requests: own(
                    each.and_then(|each| each.request_limit).map(u64::from),
                    EACH.requests,
                    NO_COUNT,
                ),
                tools: own(
                    each.and_then(|each| each.tool_limit).map(u64::from),
                    EACH.tools,
                    NO_COUNT,
                ),
            },
        }
    }

    /// Whether the work goes on by itself.
    pub fn is_checked(&self) -> bool {
        !self.checks.is_empty()
    }

    /// Whether a goal keeps limits that setting its text and budgets does not change.
    pub fn had_limits(goal: &Goal) -> bool {
        goal.accounting.as_ref().is_some_and(|account| {
            account.owner_removed_aggregate_limits
                || account.request_limit.is_some()
                || account.iteration_limit.is_some()
                || account.per_run != Default::default()
        })
    }

    /// Whether no whole amount was limited.
    pub fn is_open(&self) -> bool {
        self.whole == Whole::default()
    }

    /// The nine limits as they are stored, or nothing when none of them is needed. A
    /// goal that had some before always needs them.
    pub fn limits(&self, had: bool) -> Option<[u64; 9]> {
        let (whole, each) = (self.whole, self.each);
        let needed = had
            || self.is_checked()
            || whole.requests.is_some()
            || whole.runs.is_some()
            || each != Each::default();
        needed.then(|| {
            let capped = |value: Option<u64>, usual: Option<u64>, most: u64| {
                value.or(usual).unwrap_or(most).clamp(1, most)
            };
            [
                capped(whole.tokens, None, NO_TOKENS),
                capped(whole.requests, None, NO_COUNT),
                capped(whole.runs, None, NO_COUNT),
                capped(whole.tools, None, NO_COUNT),
                capped(whole.seconds, None, NO_SECONDS),
                capped(each.tokens, EACH.tokens, 10_000_000),
                capped(each.requests, EACH.requests, NO_COUNT),
                capped(each.tools, EACH.tools, NO_COUNT),
                capped(each.seconds, EACH.seconds, NO_SECONDS),
            ]
        })
    }
}

/// An amount a goal can be limited by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Amount {
    pub name: Said,
    pub unit: Unit,
    /// It limits every single run instead of the whole goal.
    pub of_run: bool,
    pub example: Said,
    /// In the unit it is written in.
    most: u64,
}

const fn amount(
    name: &'static str,
    unit: Unit,
    of_run: bool,
    example: &'static str,
    most: u64,
) -> Amount {
    Amount {
        name: Said::new(name),
        unit,
        of_run,
        example: Said::new(example),
        most,
    }
}

/// Everything that can be limited. The first two are what most people want.
pub const AMOUNTS: [Amount; 9] = [
    amount(
        said!("Time"),
        Unit::Minutes,
        false,
        said!("60 min"),
        NO_SECONDS / 60,
    ),
    amount(
        said!("Tokens"),
        Unit::Tokens,
        false,
        said!("2 million"),
        NO_TOKENS,
    ),
    amount(said!("Runs"), Unit::Count, false, "10", NO_COUNT),
    amount(said!("Requests"), Unit::Count, false, "200", NO_COUNT),
    amount(said!("Tool calls"), Unit::Count, false, "500", NO_COUNT),
    amount(
        said!("Time"),
        Unit::Minutes,
        true,
        said!("30 min"),
        NO_SECONDS / 60,
    ),
    amount(
        said!("Tokens"),
        Unit::Tokens,
        true,
        said!("1 million"),
        10_000_000,
    ),
    amount(said!("Requests"), Unit::Count, true, "64", NO_COUNT),
    amount(said!("Tool calls"), Unit::Count, true, "512", NO_COUNT),
];

impl Amount {
    pub fn show(&self, value: u64) -> String {
        self.unit.show(i64::try_from(value).unwrap_or(i64::MAX))
    }

    /// The name of its field. A bare number there is one of these.
    pub fn label(&self) -> &'static str {
        match self.unit {
            Unit::Minutes => tr!("Time in minutes"),
            _ => self.name.now(),
        }
    }

    /// What was typed. An empty field is no limit.
    pub fn read(&self, typed: &str) -> Result<Option<u64>, String> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Ok(None);
        }
        let number = self.unit.read(&typed);
        let number = number.and_then(|number| u64::try_from(number).ok());
        match number {
            Some(number) if (1..=self.most).contains(&number) => Ok(Some(number)),
            Some(number) if number > self.most => {
                Err(tr!("{amount} is the most", amount = self.show(self.most)))
            }
            _ => Err(tr!("Write it like {example}", example = self.example.now())),
        }
    }
}

impl Aim {
    fn place(&mut self, amount: usize) -> &mut Option<u64> {
        let (whole, each) = (&mut self.whole, &mut self.each);
        match amount {
            0 => &mut whole.seconds,
            1 => &mut whole.tokens,
            2 => &mut whole.runs,
            3 => &mut whole.requests,
            4 => &mut whole.tools,
            5 => &mut each.seconds,
            6 => &mut each.tokens,
            7 => &mut each.requests,
            _ => &mut each.tools,
        }
    }

    /// One of the [`AMOUNTS`], in the unit it is written in.
    pub fn amount(&self, amount: usize) -> Option<u64> {
        let value = (*self.clone().place(amount))?;
        Some(match AMOUNTS[amount].unit {
            Unit::Minutes => value.div_ceil(60),
            _ => value,
        })
    }

    pub fn limit(&mut self, amount: usize, value: Option<u64>) {
        *self.place(amount) = match AMOUNTS[amount].unit {
            Unit::Minutes => value.map(|minutes| minutes * 60),
            _ => value,
        };
    }

    /// Whether anything besides time and tokens is limited.
    pub fn is_detailed(&self) -> bool {
        (2..AMOUNTS.len()).any(|amount| self.amount(amount).is_some())
    }
}

// Written into the message box

/// What a message asks the app to do with the goal of its chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// Nothing stands behind the word.
    Show,
    Pause,
    GoOn,
    /// It is reached, says the person.
    Confirm,
    Remove,
    /// This is the goal from now on.
    Aim(String),
}

/// How the message begins that sets a goal.
pub const WORD: &str = "/goal";

/// The runtime takes no longer goal, in bytes.
pub const MAX_TEXT: usize = 16 * 1024;

/// "/goal" or "./goal" and what is wanted.
pub fn asked(text: &str) -> Option<Asked> {
    let text = text.trim();
    let text = text.strip_prefix('.').unwrap_or(text);
    let (word, rest) = text
        .split_once(char::is_whitespace)
        .map_or((text, ""), |(word, rest)| (word, rest.trim()));
    if !word.eq_ignore_ascii_case(WORD) {
        return None;
    }
    Some(match rest.to_ascii_lowercase().as_str() {
        "" | "status" | "show" => Asked::Show,
        "pause" | "stop" => Asked::Pause,
        "resume" | "continue" => Asked::GoOn,
        "confirm" => Asked::Confirm,
        "clear" | "remove" => Asked::Remove,
        _ => Asked::Aim(rest.to_owned()),
    })
}

// Going on by itself

/// What the next run on a goal without checks is asked for. The chat shows it as the work
/// of the app, not as a message.
pub const GO_ON: &str = "Go on with the goal. Look at what is done, then do the next step. \
Report the status of the goal when it is reached, or when you cannot go on without an answer. \
Write in the language of the goal.";

/// The same, as earlier versions asked for it.
const GO_ON_BEFORE: &str = "Go on with the goal.";

/// A limit of the whole goal that is used up, as the runtime calls it.
pub fn spent(goal: &Goal) -> Option<&'static str> {
    let account = goal.accounting.as_ref()?;
    let counters = &account.counters;
    let full = |used: u64, most: Option<u64>| most.is_some_and(|most| used >= most);
    let count = |most: Option<u32>| most.map(u64::from);
    if full(
        counters.elapsed_milliseconds / 1_000,
        goal.time_budget_seconds,
    ) {
        Some("goal_deadline_exceeded")
    } else if full(counters.effective_tokens(), goal.token_budget) {
        Some("goal_budget_exhausted")
    } else if full(
        counters.request_attempts.into(),
        count(account.request_limit),
    ) {
        Some("goal_request_limit")
    } else if full(counters.tool_admissions.into(), count(goal.tool_budget)) {
        Some("goal_tool_limit")
    } else if full(counters.iterations.into(), count(account.iteration_limit)) {
        Some("goal_iteration_limit")
    } else {
        None
    }
}

/// Whether the next run starts by itself after this one, which ended well. With checks
/// the runtime decides that.
pub fn goes_on(goal: &Goal, run: RunId) -> bool {
    let ends = goal
        .completion_report
        .as_ref()
        .is_some_and(|report| report.run_id == run && report.status != GoalReportStatus::Partial);
    let knows = goal.accounting.as_ref().is_some_and(|account| {
        account.counters.unresolved_tokens == 0 && account.counters.overrun_tokens == 0
    });
    goal.lifecycle == GoalLifecycle::Active
        && !Aim::of(goal).is_checked()
        && knows
        && !ends
        && spent(goal).is_none()
}

/// How many tools were used for a goal so far.
pub fn tools(goal: &Goal) -> u64 {
    goal.accounting
        .as_ref()
        .map_or(0, |account| account.counters.tool_admissions.into())
}

/// Runs that follow each other by themselves. Two that used no tool are enough to see
/// that the agent only talks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    idle: u8,
}

impl Rounds {
    /// A run ended. These are the tools that were used for the goal before and after it.
    pub fn ended(&mut self, before: u64, after: u64) {
        self.idle = if after > before {
            0
        } else {
            self.idle.saturating_add(1)
        };
    }

    pub fn is_idle(self) -> bool {
        self.idle >= 2
    }
}

/// What the agent or the checks have to say about a goal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Word {
    /// The agent says it is reached. The person confirms or does not.
    Reached(String),
    /// More is left to do.
    Left(String),
    /// The agent needs an answer to go on.
    Asks(String),
    /// Every check passes, and the person has the last word.
    Passes,
    /// The work stopped, and why.
    Stopped(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    /// Runs work on it now.
    Working,
    /// Nothing works on it.
    Waits,
    Paused,
    Reached,
}

/// A goal as the line on the message box shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub stand: Stand,
    /// "2m 5s", or "12 of 60 min" where there is a limit.
    pub used: Option<String>,
    pub word: Option<Word>,
    /// Whether the work can go on as it is.
    pub goes: bool,
}

impl Shown {
    /// How it stands, in a word or two.
    pub fn name(&self) -> &'static str {
        match (&self.word, self.stand) {
            (_, Stand::Reached) => tr!("Goal reached"),
            (Some(Word::Reached(_) | Word::Passes), _) => tr!("Goal reached?"),
            (Some(Word::Asks(_)), _) => tr!("Goal needs your answer"),
            (Some(Word::Stopped(_)), _) => tr!("Goal stopped"),
            (_, Stand::Paused) => tr!("Paused goal"),
            _ => tr!("Goal"),
        }
    }

    /// What stands behind it in the line: the goal, or what matters more now.
    pub fn line(&self) -> &str {
        match &self.word {
            Some(Word::Asks(text) | Word::Stopped(text)) if !text.is_empty() => text,
            _ => &self.text,
        }
    }
}

impl Word {
    /// It in a sentence.
    pub fn said(&self) -> String {
        match self {
            Self::Reached(text) => tr!("The agent says it is done. {text}", text),
            Self::Left(text) => tr!("Not done yet. {text}", text),
            Self::Asks(text) => text.clone(),
            Self::Passes => tr!("Every check passes.").to_owned(),
            Self::Stopped(why) => why.clone(),
        }
    }
}

/// What a goal has used and may use, one line each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub name: &'static str,
    pub value: String,
}

/// A check of a goal and how it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    /// Nothing until it ran on the files as they are.
    pub passes: Option<bool>,
}

/// How long a goal was worked on. `running` are the milliseconds of the run that works.
pub fn worked(goal: &Goal, running: u64) -> u64 {
    let account = goal.accounting.as_ref();
    account
        .map_or(0, |account| account.counters.elapsed_milliseconds)
        .saturating_add(running)
}

/// The seconds the work on a goal may take when it starts now.
pub fn seconds_left(goal: &Goal) -> u64 {
    let spent = worked(goal, 0) / 1_000;
    let most = Aim::of(goal).whole.seconds;
    most.map_or(MAX_SECONDS, |most| most.saturating_sub(spent))
        .clamp(1, MAX_SECONDS)
}

/// The amount that says most about how far a goal is. Without a limit it is the time.
pub fn used(goal: &Goal, running: u64) -> Option<String> {
    let aim = Aim::of(goal);
    let spent = worked(goal, running) / 1_000;
    if let Some(most) = aim.whole.seconds {
        return Some(of_time(spent, most));
    }
    if let Some(most) = aim.whole.tokens {
        return Some(tr!(
            "{used} of {most} tokens",
            used = short(tokens(goal)),
            most = short(most)
        ));
    }
    if let Some(most) = aim.whole.runs {
        return Some(count!(
            most,
            "{used} of {n} run",
            "{used} of {n} runs",
            used = goal.iteration
        ));
    }
    (spent > 0).then(|| {
        let time = took(u32::try_from(spent).unwrap_or(u32::MAX));
        tr!("{time} of work", time)
    })
}

/// The tokens of a goal. A limit counts a request that was stopped with the most it could
/// have used. Without one only what the provider reported matters.
fn tokens(goal: &Goal) -> u64 {
    let Some(account) = &goal.accounting else {
        return goal.tokens_used;
    };
    let counters = &account.counters;
    if Aim::of(goal).whole.tokens.is_some() {
        return counters.effective_tokens();
    }
    counters
        .observed_tokens
        .saturating_add(counters.later_usage_excess_tokens)
}

/// "12 of 60 min", "1 of 4 h".
fn of_time(spent: u64, most: u64) -> String {
    let spent = spent.min(most);
    if most >= 7_200 && most.is_multiple_of(3_600) {
        let tenths = spent / 360;
        let whole = most / 3_600;
        return match tenths % 10 {
            0 => tr!("{used} of {most} h", used = tenths / 10, most = whole),
            tenth => tr!(
                "{used} of {most} h",
                used = say::tenth(tenths / 10, tenth),
                most = whole
            ),
        };
    }
    tr!(
        "{used} of {most} min",
        used = spent / 60,
        most = most.div_ceil(60)
    )
}

fn span(seconds: u64) -> String {
    match seconds / 60 {
        minutes @ 0..=59 => tr!("{minutes} min", minutes),
        minutes if minutes % 60 == 0 => tr!("{hours} h", hours = minutes / 60),
        minutes => tr!(
            "{hours} h {minutes} min",
            hours = minutes / 60,
            minutes = minutes % 60
        ),
    }
}

/// Everything a goal has used, with the limits that were set.
pub fn facts(goal: &Goal, running: u64) -> Vec<Fact> {
    let whole = Aim::of(goal).whole;
    let counters = goal.accounting.as_ref().map(|account| &account.counters);
    let count = |used: u64, most: Option<u64>| match most {
        Some(most) => tr!("{used} of {most}", used, most),
        None => used.to_string(),
    };
    let spent = worked(goal, running) / 1_000;
    let mut facts = vec![
        Fact {
            name: tr!("Time"),
            value: whole
                .seconds
                .map_or_else(|| span(spent), |most| of_time(spent, most)),
        },
        Fact {
            name: tr!("Tokens"),
            value: match whole.tokens {
                Some(most) => tr!(
                    "{used} of {most}",
                    used = short(tokens(goal)),
                    most = short(most)
                ),
                None => short(tokens(goal)),
            },
        },
        Fact {
            name: tr!("Runs"),
            value: count(
                counters
                    .map_or(goal.iteration, |counters| counters.iterations)
                    .into(),
                whole.runs,
            ),
        },
        Fact {
            name: tr!("Tool calls"),
            value: count(
                counters
                    .map_or(goal.tools_used, |counters| counters.tool_admissions)
                    .into(),
                whole.tools,
            ),
        },
    ];
    if let Some(counters) = counters.filter(|_| whole.requests.is_some()) {
        facts.push(Fact {
            name: tr!("Requests"),
            value: count(counters.request_attempts.into(), whole.requests),
        });
    }
    facts
}

/// The checks of a goal, as they stood when they ran last.
pub fn checks(goal: &Goal, work: Option<&GoalInvocationStatus>) -> Vec<Check> {
    let Some(acceptance) = goal.acceptance.as_ref() else {
        return Vec::new();
    };
    let work =
        work.filter(|work| work.goal_id == goal.id && work.criteria_version == acceptance.version);
    let state = |runner: &VerificationRunnerId| {
        let known = work?.evaluated_criteria.iter();
        known
            .filter(|known| known.runner == *runner)
            .map(|known| known.state)
            .next_back()
    };
    acceptance
        .criteria
        .iter()
        .map(|criterion| Check {
            name: check_name(&criterion.runner),
            passes: if goal.lifecycle == GoalLifecycle::Complete && goal.completion.is_some() {
                Some(true)
            } else {
                match state(&criterion.runner) {
                    Some(CriterionEvidenceState::Passed) => Some(true),
                    Some(CriterionEvidenceState::Failed) => Some(false),
                    _ => None,
                }
            },
        })
        .collect()
}

pub fn check_name(runner: &VerificationRunnerId) -> String {
    match runner {
        VerificationRunnerId::CargoFmtCheck => "cargo fmt".into(),
        VerificationRunnerId::CargoCheckLocked => "cargo check".into(),
        VerificationRunnerId::CargoTestLocked => "cargo test".into(),
        VerificationRunnerId::CargoClippyStrict => "cargo clippy".into(),
        VerificationRunnerId::Project(name) => name.clone(),
    }
}

/// How a goal stands and what was said about it.
pub fn shown(goal: &Goal, work: Option<&GoalInvocationStatus>, running: Option<u64>) -> Shown {
    let work = work.filter(|work| work.goal_id == goal.id);
    let working =
        running.is_some() || work.is_some_and(|work| work.state == GoalInvocationState::Active);
    let stand = match goal.lifecycle {
        GoalLifecycle::Complete => Stand::Reached,
        _ if working => Stand::Working,
        GoalLifecycle::Paused => Stand::Paused,
        _ => Stand::Waits,
    };
    let report = goal.completion_report.as_ref().map(|report| {
        let summary = report.summary.trim().to_owned();
        match report.status {
            GoalReportStatus::Complete => Word::Reached(summary),
            GoalReportStatus::Partial => Word::Left(summary),
            GoalReportStatus::NeedsInput => Word::Asks(summary),
        }
    });
    let why = || {
        let reason = work
            .filter(|work| work.state.is_terminal())
            .and_then(|work| work.stop_reason.as_deref())
            .or_else(|| goal.accounting.as_ref()?.stop_reason.as_deref())?;
        if reason == "owner_attestation_required" {
            return Some(Word::Passes);
        }
        stopped(reason).map(|why| Word::Stopped(why.to_owned()))
    };
    let spent = spent(goal);
    let full = || Some(Word::Stopped(stopped(spent?)?.to_owned()));
    let word = match stand {
        Stand::Reached | Stand::Working => None,
        Stand::Waits | Stand::Paused => report.or_else(full).or_else(why),
    };
    Shown {
        text: goal
            .objective
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
        stand,
        used: used(goal, running.unwrap_or(0)),
        word,
        goes: spent.is_none(),
    }
}

/// Why the work on a goal stopped. Nothing where the person stopped it.
pub fn stopped(reason: &str) -> Option<&'static str> {
    Some(match reason {
        // A run that ended as it should, and what the person did.
        "task_finished_goal_not_verified"
        | "scheduled_native_handoff"
        | "goal_paused"
        | "cancelled"
        | "shutdown"
        | "completed"
        | "verified" => return None,
        "failed" => tr!("The last run failed."),
        "session_switched" => tr!("It stopped when another chat was opened."),
        "goal_deadline_exceeded"
        | "invocation_deadline"
        | "goal_invocation_deadline"
        | "invocation_time_reserve"
        | "run_budget_time_reached" => tr!("The time is used up."),
        "goal_budget_exhausted" | "run_budget_tokens_reached" => tr!("The tokens are used up."),
        "goal_request_limit" => tr!("The requests are used up."),
        "goal_tool_limit" => tr!("The tool calls are used up."),
        "goal_iteration_limit" => tr!("The runs are used up."),
        "iteration_limit" | "goal_invocation_iteration_limit" => {
            tr!("The checks did not pass after 16 runs.")
        }
        "insufficient_progress" => tr!("Two runs in a row changed nothing."),
        "criteria_failed" => tr!("A check does not pass."),
        "delivery_configuration_changed" => tr!("The model or its settings changed."),
        "completion_source_changed"
        | "completion_evidence_or_outputs_changed"
        | "source_changed_during_verification"
        | "verification_source_changed"
        | "verification_stale"
        | "installed_dependencies_changed_during_verification"
        | "installed_dependency_revision_changed" => tr!("Files changed while the checks ran."),
        "verification_cancelled" => tr!("A check was stopped."),
        "verification_unavailable"
        | "verification_unknown"
        | "verification_input_unavailable"
        | "verification_execution_failed"
        | "input_scope_unavailable" => tr!("A check could not run."),
        "approval_denied" => tr!("A step was not allowed."),
        "approval_required" => tr!("A step needs your permission."),
        "provider_failure" => tr!("The model provider did not answer."),
        "provider_limit_reached" => tr!("The provider's limit is used up for now."),
        "context_capacity_exceeded" | "context_token_capacity_exceeded" => {
            tr!("This chat no longer fits into the model.")
        }
        "goal_usage_overrun" => tr!("The last run used more than was left."),
        "goal_usage_unresolved" | "goal_accounting_unresolved" => {
            tr!("It is not known what the last request used.")
        }
        "tool_loop_repeated" | "tool_loop_limit" | "repeated_tool_rejection" => {
            tr!("The model repeated the same step.")
        }
        "goal_unfinished_run" | "goal_host_interrupted" | "interrupted" => {
            tr!("Argentum closed while it worked.")
        }
        _ => tr!("It stopped."),
    })
}

/// Something the app asked a run to do, where the person wrote nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Own {
    Work,
    Check,
}

impl Own {
    pub fn label(self) -> &'static str {
        match self {
            Self::Work => tr!("Working on the goal"),
            Self::Check => tr!("Checking the goal"),
        }
    }
}

/// Whether the app itself wrote this message.
pub fn own(prompt: &str) -> Option<Own> {
    if prompt.starts_with("Execute current declared goal verification;") {
        return Some(Own::Check);
    }
    if prompt == GO_ON || prompt == GO_ON_BEFORE {
        return Some(Own::Work);
    }
    let first = prompt.lines().next()?;
    if !first.starts_with('{') || !first.contains(CONTINUES) {
        return None;
    }
    let asked: Value = serde_json::from_str(first).ok()?;
    (asked.get("kind").and_then(Value::as_str) == Some(CONTINUES)).then_some(Own::Work)
}

/// How the runtime marks what it asks for by itself.
const CONTINUES: &str = "bounded_goal_continuation";

/// What a run on a goal wrote, in words. Its last lines are a report for the app.
/// Nothing while there is only a report that is not complete yet.
pub fn in_words(text: &str) -> Option<String> {
    let start = text.match_indices('{').map(|(at, _)| at).find(|at| {
        text[..*at].trim_end_matches([' ', '\t']).is_empty()
            || text[..*at].trim_end_matches([' ', '\t']).ends_with('\n')
    })?;
    let (said, report) = text.split_at(start);
    let report = report.trim_end().trim_end_matches("```").trim_end();
    let said = said.trim_end();
    let said = said
        .strip_suffix("```json")
        .or_else(|| said.strip_suffix("```"))
        .unwrap_or(said)
        .trim_end();
    let report: Value = serde_json::from_str(report).ok()?;
    let status = report.get("status")?.as_str()?;
    if !matches!(status, "ready" | "continue" | "blocked") {
        return None;
    }
    let left = report.get("remaining")?.as_array()?;
    let summary = report.get("summary").and_then(Value::as_str).unwrap_or("");
    let mut words = said.to_owned();
    let mut add = |part: &str| {
        if !words.is_empty() {
            words.push_str("\n\n");
        }
        words.push_str(part);
    };
    if !summary.trim().is_empty() {
        add(summary.trim());
    }
    let left: Vec<_> = left
        .iter()
        .filter_map(Value::as_str)
        .map(|item| format!("- {}", item.trim()))
        .collect();
    if !left.is_empty() {
        add(&tr!("Still to do:\n\n{join}", join = left.join("\n")));
    }
    if words.is_empty() {
        words = match status {
            "ready" => tr!("Done, the checks come next."),
            "blocked" => tr!("It cannot go on."),
            _ => tr!("More is left to do."),
        }
        .to_owned();
    }
    Some(words)
}

#[cfg(test)]
pub(crate) mod tests;
