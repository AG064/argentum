// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the owner asks of one summary of a session: which messages it stands for, and what
//! it should keep in more detail than the rest.

use serde::{Deserialize, Serialize};

use crate::RunId;

pub const MAX_NOTE_BYTES: usize = 2_000;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryAsk {
    /// What to keep in more detail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "SummaryPart::is_older")]
    pub part: SummaryPart,
}

/// The messages one summary stands for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SummaryPart {
    /// All but the newest ones.
    #[default]
    Older,
    /// All before the message that started this run.
    Before(RunId),
    /// The message that started this run, and all after it.
    From(RunId),
}

impl SummaryPart {
    #[must_use]
    pub const fn is_older(&self) -> bool {
        matches!(self, Self::Older)
    }
}

impl SummaryAsk {
    /// A note of nothing but spaces is none.
    #[must_use]
    pub fn new(note: &str, part: SummaryPart) -> Self {
        let note = note.trim();
        Self {
            note: (!note.is_empty()).then(|| note.to_owned()),
            part,
        }
    }

    /// The message says what is wrong with it.
    pub fn check(&self) -> Result<(), &'static str> {
        match &self.note {
            Some(note) if note.len() > MAX_NOTE_BYTES => {
                Err("the note for the summary is longer than 2000 bytes")
            }
            Some(note) if note.trim().is_empty() => Err("the note for the summary is empty"),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_short_and_says_something() {
        assert_eq!(
            SummaryAsk::new(" \n ", SummaryPart::Older),
            SummaryAsk::default()
        );
        let ask = SummaryAsk::new("  the API names ", SummaryPart::Older);
        assert_eq!(ask.note.as_deref(), Some("the API names"));
        assert!(ask.check().is_ok());
        assert!(
            SummaryAsk::new(&"x".repeat(MAX_NOTE_BYTES + 1), SummaryPart::Older)
                .check()
                .is_err()
        );
    }

    #[test]
    fn a_command_from_before_asks_for_the_older_messages() {
        let ask: SummaryAsk = serde_json::from_str("{}").unwrap();
        assert_eq!(ask, SummaryAsk::default());
        let run = RunId::nil();
        let ask = SummaryAsk::new("names", SummaryPart::From(run));
        let text = serde_json::to_string(&ask).unwrap();
        assert_eq!(serde_json::from_str::<SummaryAsk>(&text).unwrap(), ask);
    }
}
