// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Questions of the agent to the owner: a few at once, each with answers to choose from.

use serde::{Deserialize, Serialize};

pub const MAX_QUESTIONS: usize = 4;
pub const MAX_CHOICES: usize = 6;

/// How the agent marks the answer it would take, at the start or the end of it.
const RECOMMENDED: [&str; 4] = [
    "(recommended)",
    "(empfohlen)",
    "(\u{440}\u{435}\u{43a}\u{43e}\u{43c}\u{435}\u{43d}\u{434}\u{443}\u{435}\u{442}\u{441}\u{44f})",
    "(\u{440}\u{435}\u{43a}\u{43e}\u{43c}\u{435}\u{43d}\u{434}\u{443}\u{44e})",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedChoice {
    pub text: String,
    /// The agent would take this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
}

impl AskedChoice {
    /// The answer as the agent wrote it, without the mark that it recommends it.
    #[must_use]
    pub fn read(written: &str) -> Self {
        let text = written.trim();
        let small = text.to_lowercase();
        for mark in RECOMMENDED {
            // The marks keep their length in small letters, so the places are the same.
            let rest = if small.starts_with(mark) {
                text.get(mark.len()..)
            } else if small.ends_with(mark) {
                text.get(..text.len() - mark.len())
            } else {
                None
            };
            let rest = rest.map(|rest| rest.trim_matches([' ', ':', '-', '\u{2013}', '\u{2014}']));
            if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
                return Self {
                    text: rest.to_owned(),
                    recommended: true,
                };
            }
        }
        Self {
            text: text.to_owned(),
            recommended: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskedQuestion {
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<AskedChoice>,
    /// More than one of the answers can be chosen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub several: bool,
}

/// The questions of a record. Before version 0.2.0 it held one, with plain answers.
#[must_use]
pub fn recorded(
    question: &str,
    choices: &[String],
    questions: &[AskedQuestion],
) -> Vec<AskedQuestion> {
    if questions.is_empty() {
        vec![AskedQuestion {
            text: question.to_owned(),
            choices: choices
                .iter()
                .map(|choice| AskedChoice::read(choice))
                .collect(),
            several: false,
        }]
    } else {
        questions.to_vec()
    }
}

/// What stands in the chat for the questions, as Markdown. The answer that is recommended
/// comes first and has no mark, which would be in one language only.
#[must_use]
pub fn in_chat(questions: &[AskedQuestion]) -> String {
    let choice = |choice: &AskedChoice| format!("- {}", choice.text);
    if let [one] = questions {
        let choices: Vec<_> = one.choices.iter().map(choice).collect();
        return if choices.is_empty() {
            one.text.clone()
        } else {
            format!("{}\n\n{}", one.text, choices.join("\n"))
        };
    }
    let all = questions.iter().enumerate().map(|(ix, question)| {
        let mut text = format!("{}. {}", ix + 1, question.text.replace('\n', "\n   "));
        for one in &question.choices {
            text.push_str("\n   ");
            text.push_str(&choice(one));
        }
        text
    });
    all.collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(text: &str, choices: &[&str]) -> AskedQuestion {
        AskedQuestion {
            text: text.into(),
            choices: choices
                .iter()
                .map(|choice| AskedChoice::read(choice))
                .collect(),
            several: false,
        }
    }

    #[test]
    fn the_mark_of_a_recommended_answer_is_taken_off() {
        for written in [
            "(Recommended) SQLite",
            "SQLite (recommended)",
            "(Recommended): SQLite",
            " SQLite - (Recommended) ",
            "SQLite (\u{420}\u{435}\u{43a}\u{43e}\u{43c}\u{435}\u{43d}\u{434}\u{443}\u{435}\u{442}\u{441}\u{44f})",
        ] {
            let choice = AskedChoice::read(written);
            assert_eq!((choice.text.as_str(), choice.recommended), ("SQLite", true));
        }
        let plain = AskedChoice::read("The recommended one");
        assert_eq!(
            (plain.text.as_str(), plain.recommended),
            ("The recommended one", false)
        );
        // Nothing but the mark stays what it is.
        assert_eq!(AskedChoice::read("(Recommended)").text, "(Recommended)");
        // A letter that gets longer when it is made small moves nothing.
        assert_eq!(
            AskedChoice::read("\u{130}\u{130} (recommended)").text,
            "\u{130}\u{130}"
        );
    }

    #[test]
    fn questions_stand_in_the_chat_as_a_list() {
        assert_eq!(
            in_chat(&[question("Which database?", &["SQLite", "Postgres"])]),
            "Which database?\n\n- SQLite\n- Postgres"
        );
        assert_eq!(in_chat(&[question("Go on?", &[])]), "Go on?");
        assert_eq!(
            in_chat(&[
                question("Which database?", &["(Recommended) SQLite", "Postgres"]),
                question("What\nis it called?", &[]),
            ]),
            "1. Which database?\n   - SQLite\n   - Postgres\n2. What\n   is it called?"
        );
    }

    #[test]
    fn older_records_hold_one_question() {
        let choices = ["Yes (Recommended)".to_owned(), "No".to_owned()];
        let old = recorded("Go on?", &choices, &[]);
        assert_eq!(old, [question("Go on?", &["(Recommended) Yes", "No"])]);
        let new = [question("A", &[]), question("B", &[])];
        assert_eq!(recorded("A", &[], &new), new);
    }
}
