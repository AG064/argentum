// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    goal_accounting::GoalAccounting,
    goal_supervision::{GoalAcceptanceDefinition, GoalCriterion, VerificationInputScope},
    GoalCompletionReport, Sha256Digest,
};
use time::OffsetDateTime;
use uuid::Uuid;

use super::*;

pub(crate) fn goal(text: &str) -> Goal {
    let at = OffsetDateTime::UNIX_EPOCH;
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

pub(crate) fn criterion(runner: VerificationRunnerId) -> GoalCriterion {
    GoalCriterion {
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
    }
}

/// Stores the limits as the runtime does.
fn stored(aim: &Aim) -> Goal {
    let mut goal = goal(&aim.text);
    goal.time_budget_seconds = aim.whole.seconds;
    goal.token_budget = aim.whole.tokens;
    goal.tool_budget = aim.whole.tools.map(|tools| tools as u32);
    if let Some(limits) = aim.limits(false) {
        let account = goal.accounting.as_mut().unwrap();
        goal.token_budget = Some(limits[0]);
        account.request_limit = Some(limits[1] as u32);
        account.iteration_limit = Some(limits[2] as u32);
        goal.tool_budget = Some(limits[3] as u32);
        goal.time_budget_seconds = Some(limits[4]);
        account.per_run.token_limit = Some(limits[5]);
        account.per_run.request_limit = Some(limits[6] as u32);
        account.per_run.tool_limit = Some(limits[7] as u32);
        account.per_run.elapsed_seconds = Some(limits[8]);
        account.per_run.validate().expect("limits the store takes");
    }
    if !aim.checks.is_empty() {
        goal.acceptance = Some(GoalAcceptanceDefinition {
            version: 1,
            criteria: aim.checks.iter().cloned().map(criterion).collect(),
            owner_attestation_required: aim.confirm,
            configured_at: OffsetDateTime::UNIX_EPOCH,
        });
    }
    goal
}

#[test]
fn a_goal_comes_back_as_it_was_written() {
    let plain = Aim {
        text: "Import faster".into(),
        ..Aim::default()
    };
    assert_eq!(plain.limits(false), None);
    assert!(plain.limits(true).is_some());
    assert_eq!(Aim::of(&stored(&plain)), plain);

    let checked = Aim {
        checks: vec![VerificationRunnerId::CargoTestLocked],
        confirm: true,
        ..plain.clone()
    };
    // Every limit has a number, and none of them is shown as one that was set.
    assert!(checked
        .limits(false)
        .unwrap()
        .iter()
        .all(|limit| *limit > 0));
    assert_eq!(Aim::of(&stored(&checked)), checked);

    let all = Aim {
        whole: Whole {
            seconds: Some(3_600),
            tokens: Some(5_000_000),
            requests: Some(256),
            runs: Some(12),
            tools: Some(700),
        },
        each: Each {
            seconds: Some(300),
            tokens: Some(500_000),
            requests: Some(32),
            tools: Some(200),
        },
        ..checked
    };
    assert_eq!(Aim::of(&stored(&all)), all);
}

#[test]
fn how_far_a_goal_is_fits_into_one_glance() {
    let mut goal = goal("Import faster");
    assert_eq!(used(&goal, 0), None);
    assert_eq!(used(&goal, 42_000).as_deref(), Some("42s of work"));
    assert_eq!(used(&goal, 200_000).as_deref(), Some("3m 20s of work"));
    goal.time_budget_seconds = Some(3_600);
    let account = goal.accounting.as_mut().unwrap();
    account.counters.elapsed_milliseconds = 660_000;
    assert_eq!(used(&goal, 70_000).as_deref(), Some("12 of 60 min"));
    goal.time_budget_seconds = Some(14_400);
    assert_eq!(used(&goal, 4_800_000).as_deref(), Some("1.5 of 4 h"));
    goal.time_budget_seconds = None;
    goal.token_budget = Some(5_000_000);
    goal.accounting.as_mut().unwrap().counters.observed_tokens = 1_200_000;
    assert_eq!(used(&goal, 0).as_deref(), Some("1.2M of 5M tokens"));
    let facts: Vec<_> = facts(&goal, 0)
        .into_iter()
        .map(|fact| format!("{} {}", fact.name, fact.value))
        .collect();
    assert_eq!(
        facts,
        ["Time 11 min", "Tokens 1.2M of 5M", "Runs 0", "Tool calls 0"]
    );
}

#[test]
fn a_request_that_was_stopped_counts_for_a_limit_and_is_not_shown_without_one() {
    let mut goal = goal("Import faster");
    let account = goal.accounting.as_mut().unwrap();
    account.counters.observed_tokens = 48_200;
    account.counters.owner_accepted_tokens = 65_536;
    let tokens = |goal: &Goal| facts(goal, 0)[1].value.clone();
    assert_eq!(tokens(&goal), "48k");
    goal.token_budget = Some(1_000_000);
    assert_eq!(tokens(&goal), "114k of 1M");
}

#[test]
fn a_message_says_what_it_wants_with_the_goal() {
    let aim = |text: &str| Some(Asked::Aim(text.into()));
    assert_eq!(asked("/goal Import faster"), aim("Import faster"));
    assert_eq!(asked("./goal  Import\nfaster "), aim("Import\nfaster"));
    assert_eq!(asked("/Goal\nImport faster"), aim("Import faster"));
    assert_eq!(asked("/goal pause the import"), aim("pause the import"));
    assert_eq!(asked(" /goal "), Some(Asked::Show));
    assert_eq!(asked("/goal Pause"), Some(Asked::Pause));
    assert_eq!(asked("./goal resume"), Some(Asked::GoOn));
    assert_eq!(asked("/goal confirm"), Some(Asked::Confirm));
    assert_eq!(asked("/goal clear"), Some(Asked::Remove));
    for text in [
        "goal",
        "/goals",
        "/goal-run 1 a",
        "../goal a",
        "Say /goal",
        "",
    ] {
        assert_eq!(asked(text), None, "{text}");
    }
}

#[test]
fn every_limit_ends_the_work() {
    let run = Uuid::new_v4();
    let mut goal = goal("Import faster");
    assert!(goes_on(&goal, run) && spent(&goal).is_none());
    let counters = &mut goal.accounting.as_mut().unwrap().counters;
    counters.elapsed_milliseconds = 60_000;
    counters.owner_accepted_tokens = 10;
    counters.request_attempts = 3;
    counters.tool_admissions = 4;
    counters.iterations = 5;
    assert!(goes_on(&goal, run));
    let full = |change: &dyn Fn(&mut Goal)| {
        let mut goal = goal.clone();
        change(&mut goal);
        assert!(!goes_on(&goal, run));
        spent(&goal).map(|reason| stopped(reason).unwrap())
    };
    let ends = |text| Some(text);
    let time = full(&|goal| goal.time_budget_seconds = Some(60));
    assert_eq!(time, ends("The time is used up."));
    let tokens = full(&|goal| goal.token_budget = Some(10));
    assert_eq!(tokens, ends("The tokens are used up."));
    let tools = full(&|goal| goal.tool_budget = Some(4));
    assert_eq!(tools, ends("The tool calls are used up."));
    let requests = full(&|goal| goal.accounting.as_mut().unwrap().request_limit = Some(3));
    assert_eq!(requests, ends("The requests are used up."));
    let runs = full(&|goal| goal.accounting.as_mut().unwrap().iteration_limit = Some(5));
    assert_eq!(runs, ends("The runs are used up."));
    // What is not known, or belongs to somebody else to decide, ends it too.
    let unknown = full(&|goal| {
        let account = goal.accounting.as_mut().unwrap();
        account.counters.unresolved_tokens = 1;
    });
    assert_eq!(unknown, None);
    full(&|goal| goal.lifecycle = GoalLifecycle::Paused);
    full(&|goal| goal.accounting = None);
}

#[test]
fn a_goal_says_what_it_needs() {
    let mut goal = goal("Import\n  faster");
    let waits = shown(&goal, None, None);
    assert_eq!(
        (waits.text.as_str(), waits.stand),
        ("Import faster", Stand::Waits)
    );
    assert_eq!(waits.word, None);
    assert_eq!(shown(&goal, None, Some(5)).stand, Stand::Working);

    // Every run that ends as it should leaves this.
    let ends = |goal: &mut Goal, reason: &str| {
        goal.accounting.as_mut().unwrap().stop_reason = Some(reason.into());
    };
    ends(&mut goal, "task_finished_goal_not_verified");
    assert_eq!(shown(&goal, None, None).word, None);
    ends(&mut goal, "failed");
    let failed = Word::Stopped("The last run failed.".into());
    assert_eq!(shown(&goal, None, None).word, Some(failed));
    ends(&mut goal, "goal_deadline_exceeded");
    let stopped = shown(&goal, None, None);
    let why = Word::Stopped("The time is used up.".into());
    assert_eq!(stopped.word, Some(why));
    assert_eq!(
        (stopped.name(), stopped.line()),
        ("Goal stopped", "The time is used up.")
    );

    goal.completion_report = Some(GoalCompletionReport {
        run_id: Uuid::new_v4(),
        status: GoalReportStatus::NeedsInput,
        summary: " Which format? ".into(),
        reported_at: OffsetDateTime::UNIX_EPOCH,
    });
    let asks = shown(&goal, None, None);
    assert_eq!(asks.word, Some(Word::Asks("Which format?".into())));
    assert_eq!(
        (asks.name(), asks.line()),
        ("Goal needs your answer", "Which format?")
    );
    // While it works, what was said before does not matter.
    let works = shown(&goal, None, Some(5));
    assert_eq!((works.word.as_ref(), works.line()), (None, "Import faster"));
    let report = goal.completion_report.as_mut().unwrap();
    report.status = GoalReportStatus::Complete;
    let done = shown(&goal, None, None);
    assert_eq!(
        (done.name(), done.line()),
        ("Goal reached?", "Import faster")
    );
    goal.completion_report = None;
    goal.accounting.as_mut().unwrap().stop_reason = None;
    goal.lifecycle = GoalLifecycle::Paused;
    let paused = shown(&goal, None, None);
    assert_eq!(
        (paused.stand, paused.name()),
        (Stand::Paused, "Paused goal")
    );
    goal.lifecycle = GoalLifecycle::Complete;
    let reached = shown(&goal, None, None);
    assert_eq!(
        (reached.stand, reached.name()),
        (Stand::Reached, "Goal reached")
    );
}

#[test]
fn messages_the_app_wrote_are_known() {
    let asked = r#"{"attempt":1,"instruction":"Work","kind":"bounded_goal_continuation","objective":"Import"}"#;
    assert_eq!(own(asked), Some(Own::Work));
    assert_eq!(own(&format!("{asked}\nA check failed.\n")), Some(Own::Work));
    assert_eq!(
        own("Execute current declared goal verification; no model dispatch."),
        Some(Own::Check)
    );
    assert_eq!(own(GO_ON), Some(Own::Work));
    assert_eq!(own("Go on with the goal."), Some(Own::Work));
    assert_eq!(own("Go on with the goal. Mind the tests."), None);
    assert_eq!(own("What does bounded_goal_continuation mean?"), None);
    assert_eq!(
        own(r#"{"kind":"other","text":"bounded_goal_continuation"}"#),
        None
    );
}

#[test]
fn a_report_for_the_app_becomes_words() {
    let report = r#"{"status":"continue","remaining":["Write the test"],"summary":"The import uses one transaction."}"#;
    let words = "The import uses one transaction.\n\nStill to do:\n\n- Write the test";
    assert_eq!(in_words(report).as_deref(), Some(words));
    assert_eq!(
        in_words(&format!(
            "I changed the import.\n\n```json\n{report}\n```\n"
        )),
        Some(format!("I changed the import.\n\n{words}"))
    );
    assert_eq!(
        in_words(r#"{"status":"ready","remaining":[]}"#).as_deref(),
        Some("Done, the checks come next.")
    );
    assert_eq!(in_words("Use {braces} as you like."), None);
    assert_eq!(in_words(r#"{"status":"ready""#), None);
}

#[test]
fn an_amount_is_read_as_people_write_it() {
    let read = |amount: usize, typed: &str| AMOUNTS[amount].read(typed);
    assert_eq!(read(0, ""), Ok(None));
    assert_eq!(read(0, "90 min"), Ok(Some(90)));
    assert_eq!(read(0, "2 h"), Ok(Some(120)));
    assert_eq!(read(1, "1.5 Million"), Ok(Some(1_500_000)));
    assert_eq!(read(1, "500k"), Ok(Some(500_000)));
    assert_eq!(read(2, "0"), Err("Write it like 10".into()));
    assert_eq!(read(3, "many"), Err("Write it like 200".into()));
    assert_eq!(read(6, "11 million"), Err("10 million is the most".into()));

    let mut aim = Aim::default();
    for (ix, amount) in AMOUNTS.iter().enumerate() {
        assert_eq!(aim.amount(ix), None);
        let value = amount.read(amount.example.now()).unwrap();
        aim.limit(ix, value);
        assert_eq!(aim.amount(ix), value, "{}", amount.name.now());
        assert_eq!(amount.read(&amount.show(value.unwrap())), Ok(value));
    }
    assert_eq!(aim.whole.seconds, Some(3_600));
    assert_eq!(aim.each.seconds, Some(1_800));
    assert!(aim.is_detailed());
    aim = Aim::default();
    aim.limit(0, Some(5));
    aim.limit(1, Some(5));
    assert!(!aim.is_detailed());
}
