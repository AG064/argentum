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
    assert_eq!(used(&goal, 200_000).as_deref(), Some("3 min"));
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
fn a_goal_says_what_it_needs() {
    let mut goal = goal("Import\n  faster");
    let waits = shown(&goal, None, None);
    assert_eq!(
        (waits.text.as_str(), waits.stand),
        ("Import faster", Stand::Waits)
    );
    assert_eq!(waits.word, None);
    assert_eq!(shown(&goal, None, Some(5)).stand, Stand::Working);

    goal.accounting.as_mut().unwrap().stop_reason = Some("goal_deadline_exceeded".into());
    let word = shown(&goal, None, None).word;
    assert_eq!(word, Some(Word::Stopped("The time is used up.".into())));

    goal.completion_report = Some(GoalCompletionReport {
        run_id: Uuid::new_v4(),
        status: GoalReportStatus::NeedsInput,
        summary: " Which format? ".into(),
        reported_at: OffsetDateTime::UNIX_EPOCH,
    });
    let word = shown(&goal, None, None).word;
    assert_eq!(word, Some(Word::Asks("Which format?".into())));
    // While it works, what was said before does not matter.
    assert_eq!(shown(&goal, None, Some(5)).word, None);
    goal.lifecycle = GoalLifecycle::Paused;
    assert_eq!(shown(&goal, None, None).stand, Stand::Paused);
    goal.lifecycle = GoalLifecycle::Complete;
    assert_eq!(shown(&goal, None, None).stand, Stand::Reached);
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
