// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent did that can be taken back with a click. Files have their own
//! record. Commands, requests to servers and actions in other programs cannot be taken
//! back, so they are never offered.

use serde::{Deserialize, Serialize};

use crate::{RunId, ToolCallId};

/// The longest text that says what was done.
pub const MAX_ACTION_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Staging,
    Commit,
    Branch,
    Worktree,
    /// How Argentum looks.
    Interface,
    /// Chats, models, providers and what the agent may use.
    Argentum,
}

impl ActionKind {
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Staging => "staging",
            Self::Commit => "commit",
            Self::Branch => "branch",
            Self::Worktree => "worktree",
            Self::Interface => "interface",
            Self::Argentum => "argentum",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        [
            Self::Staging,
            Self::Commit,
            Self::Branch,
            Self::Worktree,
            Self::Interface,
            Self::Argentum,
        ]
        .into_iter()
        .find(|kind| kind.id() == id)
    }
}

/// An action that can be taken back, or was.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionUndo {
    pub call_id: ToolCallId,
    pub run_id: RunId,
    pub kind: ActionKind,
    /// What was done, such as `Committed "Add progress"`.
    pub what: String,
    pub undone: bool,
}

/// The actions worth showing. Staging is part of the commit that came after it, until
/// that commit is taken back.
pub fn shown_actions(all: &[ActionUndo]) -> impl DoubleEndedIterator<Item = &ActionUndo> {
    all.iter().enumerate().filter_map(|(at, action)| {
        let committed = action.kind == ActionKind::Staging
            && all[at + 1..]
                .iter()
                .any(|later| later.kind == ActionKind::Commit && !later.undone);
        (!committed).then_some(action)
    })
}

/// Whether a letter turns the direction of the text after it, so that a line reads other
/// than it is written.
pub(crate) const fn turns_direction(letter: char) -> bool {
    matches!(letter, '\u{200e}' | '\u{200f}' | '\u{061c}'
        | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// One line that says what was done, no longer than there is room for.
#[must_use]
pub fn action_words(text: &str) -> String {
    one_line(text, MAX_ACTION_CHARS)
}

/// A text as one line of at most `most` characters, without what a reader cannot see.
pub(crate) fn one_line(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let harmless = |one: &char| !one.is_control() && !turns_direction(*one);
    let line: String = line.chars().filter(harmless).collect();
    if line.chars().count() <= most {
        return line;
    }
    let mut short: String = line.chars().take(most - 1).collect();
    short.truncate(short.trim_end().len());
    short.push('\u{2026}');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_is_part_of_its_commit() {
        let action = |kind, undone| ActionUndo {
            call_id: ToolCallId::new_v4(),
            run_id: RunId::new_v4(),
            kind,
            what: String::new(),
            undone,
        };
        let kinds = |all: &[ActionUndo]| shown_actions(all).map(|one| one.kind).collect::<Vec<_>>();
        use ActionKind::{Branch, Commit, Staging};
        let mut all = vec![
            action(Branch, false),
            action(Staging, false),
            action(Commit, false),
            action(Staging, false),
        ];
        assert_eq!(kinds(&all), [Branch, Commit, Staging]);
        all[2].undone = true;
        assert_eq!(kinds(&all), [Branch, Staging, Commit, Staging]);
        for one in all {
            assert_eq!(ActionKind::from_id(one.kind.id()), Some(one.kind));
        }
    }

    #[test]
    fn what_was_done_is_one_short_line() {
        assert_eq!(action_words("Committed \"a\n b\""), "Committed \"a b\"");
        assert_eq!(action_words("a\u{202e}b\u{7}"), "ab");
        let long = action_words(&"word ".repeat(100));
        assert!(long.chars().count() <= MAX_ACTION_CHARS && long.ends_with('\u{2026}'));
    }
}
