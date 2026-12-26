// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What went wrong, in words for people, with the button that helps.

use crate::{
    goal::stopped,
    turn::{Act, Problem},
};

/// Turns the runtime's message into what happened and what can be done.
pub fn problem(message: &str) -> Problem {
    if let Some(problem) = of_a_goal(message) {
        return problem;
    }
    let known: &[(&[&str], &str, Option<Act>)] = &[
        (
            &["no provider is configured", "provider is not configured"],
            "No model is connected yet.",
            Some(Act::AddProvider),
        ),
        (
            &["provider credentials are required"],
            "This provider needs a key.",
            Some(Act::AddProvider),
        ),
        (
            &["HTTP 401", "HTTP 403"],
            "The provider did not accept the key.",
            Some(Act::AddProvider),
        ),
        (
            &["HTTP 402"],
            "The provider wants a payment first.",
            Some(Act::ChooseModel),
        ),
        (
            &["HTTP 404"],
            "The provider does not know this model.",
            Some(Act::ChooseModel),
        ),
        (
            &["HTTP 429", "provider_limit_reached"],
            "The provider's limit is used up for now.",
            Some(Act::ChooseModel),
        ),
        (
            &["spend_limit_reached"],
            "Your monthly limit for this provider is reached.",
            Some(Act::Usage),
        ),
        (
            &["run_budget_tokens_reached", "run_budget_time_reached"],
            "This run reached the limit you set.",
            Some(Act::Usage),
        ),
        (
            &[
                "context_token_capacity_exceeded",
                "context_capacity_exceeded",
                "context_window_truncated",
            ],
            "This chat no longer fits into the model.",
            Some(Act::NewChat),
        ),
        (
            &["that model has no known context window"],
            "This model can only be used in every chat, not in one.",
            Some(Act::Everywhere),
        ),
        (
            &["context_budget_invalid"],
            "It is not known how much this model can hold.",
            Some(Act::ChooseModel),
        ),
        (
            &["output_limit_truncated"],
            "The answer was cut off at the model's limit.",
            Some(Act::TryAgain),
        ),
        (
            &[
                "the local model add-on is not installed",
                "no supported contained coding representation",
            ],
            "The engine for local models is not installed.",
            Some(Act::ChooseModel),
        ),
        (
            &["local llama.cpp", "local runtime", "local model"],
            "The local model could not start.",
            Some(Act::TryAgain),
        ),
        (
            &[
                "provider request failed",
                "provider stream",
                "provider connection failed",
                "retryable HTTP",
                "HTTP 5",
            ],
            "The model provider cannot be reached.",
            Some(Act::TryAgain),
        ),
        (
            &["the approved file precondition is stale"],
            "It was changed since, so it stayed as it is.",
            None,
        ),
        (
            &["restore is unavailable while"],
            "A run works. Files can be put back when it is done.",
            None,
        ),
        (
            &["wait for it first", "cannot fork a session with"],
            "A run works in this chat. Stop it, or wait until it is done.",
            None,
        ),
        (
            &[
                "message is not in this session",
                "message is not in the fork source",
                "no messages were taken back",
            ],
            "This chat was changed somewhere else in the meantime.",
            None,
        ),
        (
            &["the source conversation"],
            "Nothing was said in this chat yet.",
            None,
        ),
        (
            &["restore requires a retained snapshot"],
            "What was in it before was not kept.",
            None,
        ),
        (
            &["enable the session trajectory module"],
            "No record is kept of what runs do.",
            Some(Act::Record),
        ),
        (
            &["same tool calls four rounds"],
            "The model repeated the same step, so the run was stopped.",
            Some(Act::TryAgain),
        ),
    ];
    for (marks, text, act) in known {
        if marks.iter().any(|mark| message.contains(mark)) {
            return Problem {
                text: (*text).to_owned(),
                act: *act,
            };
        }
    }
    Problem {
        text: plain(message),
        act: Some(Act::TryAgain),
    }
}

/// What stood in the way of work on a goal.
fn of_a_goal(message: &str) -> Option<Problem> {
    let known: &[(&str, &str)] = &[
        (
            "goal cannot be changed while",
            "A run works in this chat. The goal can be changed when it is done.",
        ),
        ("goal is not configured", "This chat has no goal any more."),
        (
            "goal cannot be resumed",
            "This goal cannot go on from here.",
        ),
        ("goal objective exceeds", "The goal is too long."),
        (
            "acceptance_criteria_missing",
            "The goal has no check that shows when it is reached.",
        ),
        (
            "legacy_usage_history_unavailable",
            "This goal is from an older version. Remove it and set it again.",
        ),
    ];
    let text = known
        .iter()
        .find(|(mark, _)| message.contains(mark))
        .map(|(_, text)| (*text).to_owned())
        .or_else(|| {
            // "goal accounting: goal_budget_exhausted", or a code on its own.
            let code = message
                .split(|c: char| !(c.is_ascii_lowercase() || c == '_'))
                .find(|word| word.starts_with("goal_") && word.contains("_"))?;
            let why = stopped(code).filter(|why| *why != "It stopped.")?;
            Some(format!("The goal stopped. {why}"))
        })?;
    Some(Problem { text, act: None })
}

/// A message no one has words for yet: without its code, as a sentence.
pub fn plain(message: &str) -> String {
    let mut text = message.trim();
    if let Some((code, rest)) = text.split_once(": ") {
        let code = code.trim_matches(['[', ']']);
        if code.contains('_') && code.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
            text = rest.trim();
        }
    }
    if text.is_empty() {
        return "Something went wrong.".to_owned();
    }
    let mut letters = text.chars();
    let mut whole: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .collect();
    whole.push_str(letters.as_str());
    if !whole.ends_with(['.', '!', '?']) {
        whole.push('.');
    }
    whole
}
