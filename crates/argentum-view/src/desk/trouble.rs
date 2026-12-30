// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What went wrong, in words for people, with the button that helps.

use crate::{
    goal::stopped,
    turn::{Act, Problem},
};

/// What a run failed with when a provider refused a message with a picture and nobody knew
/// whether its model reads any.
pub(super) const PICTURE_REFUSED: &str = "picture_refused";

/// Whether the provider did not take the request as it was.
pub(super) fn is_refused(message: &str) -> bool {
    ["HTTP 400", "HTTP 404", "HTTP 415", "HTTP 422"]
        .iter()
        .any(|code| message.contains(code))
}

/// Turns the runtime's message into what happened and what can be done.
pub fn problem(message: &str) -> Problem {
    Problem {
        from: message.to_owned(),
        ..in_words(message)
    }
}

impl Problem {
    /// Says it in the language that is spoken now. The button stays.
    pub(super) fn say_anew(&mut self) {
        if !self.from.is_empty() {
            self.text = in_words(&self.from).text;
        }
    }
}

fn in_words(message: &str) -> Problem {
    if let Some(problem) = of_a_goal(message) {
        return problem;
    }
    let known: &[(&[&str], &str, Option<Act>)] = &[
        (
            &["no provider is configured", "provider is not configured"],
            tr!("No model is connected yet."),
            Some(Act::AddProvider),
        ),
        (
            &["provider credentials are required"],
            tr!("This provider needs a key."),
            Some(Act::AddProvider),
        ),
        (
            &[PICTURE_REFUSED],
            tr!("The provider refused the picture. This model may not read pictures."),
            Some(Act::ChooseModel),
        ),
        (
            &["pictures, because this model runs without"],
            tr!("This model runs without what it needs to read pictures. Get that in the Marketplace, then start it again."),
            Some(Act::ChooseModel),
        ),
        (
            &["HTTP 401", "HTTP 403"],
            tr!("The provider did not accept the key."),
            Some(Act::AddProvider),
        ),
        (
            &["HTTP 402"],
            tr!("The provider wants a payment first."),
            Some(Act::ChooseModel),
        ),
        (
            &["HTTP 404"],
            tr!("The provider does not know this model."),
            Some(Act::ChooseModel),
        ),
        (
            &["HTTP 429", "provider_limit_reached"],
            tr!("The provider's limit is used up for now."),
            Some(Act::ChooseModel),
        ),
        (
            &["spend_limit_reached"],
            tr!("Your monthly limit for this provider is reached."),
            Some(Act::Usage),
        ),
        (
            &["run_budget_tokens_reached", "run_budget_time_reached"],
            tr!("This run reached the limit you set."),
            Some(Act::Usage),
        ),
        (
            &[
                "context_token_capacity_exceeded",
                "context_capacity_exceeded",
                "context_window_truncated",
            ],
            tr!("This chat no longer fits into the model."),
            Some(Act::NewChat),
        ),
        (
            &["that model has no known context window"],
            tr!("This model can only be used in every chat, not in one."),
            Some(Act::Everywhere),
        ),
        (
            &["context_budget_invalid"],
            tr!("It is not known how much this model can hold."),
            Some(Act::ChooseModel),
        ),
        (
            &["output_limit_truncated"],
            tr!("The answer was cut off at the model's limit."),
            Some(Act::TryAgain),
        ),
        (
            &[
                "the local model add-on is not installed",
                "no supported contained coding representation",
            ],
            tr!("The engine for local models is not installed."),
            Some(Act::ChooseModel),
        ),
        (
            &["local llama.cpp", "local runtime", "local model"],
            tr!("The local model could not start."),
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
            tr!("The model provider cannot be reached."),
            Some(Act::TryAgain),
        ),
        (
            &["the approved file precondition is stale"],
            tr!("It was changed since, so it stayed as it is."),
            None,
        ),
        (
            &["restore is unavailable while"],
            tr!("A run works. Files can be put back when it is done."),
            None,
        ),
        (
            &["wait for it first", "cannot fork a session with"],
            tr!("A run works in this chat. Stop it, or wait until it is done."),
            None,
        ),
        (
            &[
                "message is not in this session",
                "message is not in the fork source",
                "no messages were taken back",
            ],
            tr!("This chat was changed somewhere else in the meantime."),
            None,
        ),
        (
            &["the source conversation"],
            tr!("Nothing was said in this chat yet."),
            None,
        ),
        (
            &["restore requires a retained snapshot"],
            tr!("What was in it before was not kept."),
            None,
        ),
        (
            &["enable the session trajectory module"],
            tr!("No record is kept of what runs do."),
            Some(Act::Record),
        ),
        (
            &["same tool calls four rounds"],
            tr!("The model repeated the same step, so the run was stopped."),
            Some(Act::TryAgain),
        ),
    ];
    for (marks, text, act) in known {
        if marks.iter().any(|mark| message.contains(mark)) {
            return Problem {
                text: (*text).to_owned(),
                act: *act,
                ..Problem::default()
            };
        }
    }
    Problem {
        text: plain(message),
        act: Some(Act::TryAgain),
        ..Problem::default()
    }
}

/// What stood in the way of work on a goal.
fn of_a_goal(message: &str) -> Option<Problem> {
    let known: &[(&str, &str)] = &[
        (
            "goal cannot be changed while",
            tr!("A run works in this chat. The goal can be changed when it is done."),
        ),
        (
            "goal is not configured",
            tr!("This chat has no goal any more."),
        ),
        (
            "goal cannot be resumed",
            tr!("This goal cannot go on from here."),
        ),
        ("goal objective exceeds", tr!("The goal is too long.")),
        (
            "acceptance_criteria_missing",
            tr!("The goal has no check that shows when it is reached."),
        ),
        (
            "legacy_usage_history_unavailable",
            tr!("This goal is from an older version. Remove it and set it again."),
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
            let why = stopped(code).filter(|why| *why != tr!("It stopped."))?;
            Some(tr!("The goal stopped. {why}", why))
        })?;
    Some(Problem {
        text,
        ..Problem::default()
    })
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
        return tr!("Something went wrong.").to_owned();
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
