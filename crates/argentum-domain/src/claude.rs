// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How the Claude models of the Messages API take a thinking level.
//!
//! The model list says which models think, but not which of them can stop, so the rules
//! stand here, by the version in the model's ID. A version that is newer than all of them
//! is treated like the newest: it thinks always, and only the effort is chosen.
//! See <https://platform.claude.com/docs/en/build-with-claude/adaptive-thinking>.

use crate::ThinkingMode;

/// How a Claude model takes a thinking level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaudeThinking {
    /// Before 4.6: thinking is asked for with a number of tokens. Nothing is no thinking.
    Budget,
    /// 4.6 to 4.8: thinking is asked for with an effort. Nothing is no thinking.
    Asked,
    /// Thinks unless a request turns it off.
    Stoppable,
    /// Thinks always. The effort is all there is to choose.
    Always,
}

const LEVELS: [ThinkingMode; 4] = [
    ThinkingMode::Low,
    ThinkingMode::Medium,
    ThinkingMode::High,
    ThinkingMode::Max,
];

/// How this model thinks, or `None` for one that does not, and for a name that is not
/// `claude-<family>-<major>[-<minor>][-<date>]`.
#[must_use]
pub fn claude_thinking(model: &str) -> Option<ClaudeThinking> {
    let (family, major, minor) = version(model)?;
    Some(match (family, major, minor) {
        (_, ..=3, _) => return None,
        (_, 4, ..=5) => ClaudeThinking::Budget,
        (_, 4, _) => ClaudeThinking::Asked,
        // Opus 5 can stop too. Without thinking it now and then writes a tool call into its
        // answer, where nothing runs it, so it is kept at a low effort instead.
        ("sonnet", 5, 0) | ("haiku", 5, 5) => ClaudeThinking::Stoppable,
        _ => ClaudeThinking::Always,
    })
}

/// Whether this model thinks however a request is written, so `Off` cannot be offered.
#[must_use]
pub fn claude_always_thinks(model: &str) -> bool {
    claude_thinking(model) == Some(ClaudeThinking::Always)
}

/// The levels that can be chosen for this model.
#[must_use]
pub fn claude_levels(model: &str) -> &'static [ThinkingMode] {
    if claude_thinking(model).is_some() {
        &LEVELS
    } else {
        &[]
    }
}

/// The context window of a Claude model that is out, for the time before the provider's
/// own list has been read. The list wins where it gives less.
#[must_use]
pub fn claude_window(model: &str) -> Option<u64> {
    match version(model)? {
        (_, 4, 5) => Some(200_000),
        (_, 4, 6..) | (_, 5, _) => Some(1_000_000),
        _ => None,
    }
}

fn version(model: &str) -> Option<(&str, u32, u32)> {
    let mut parts = model.strip_prefix("claude-")?.split('-');
    let family = parts.next()?;
    if family.is_empty() || !family.bytes().all(|byte| byte.is_ascii_lowercase()) {
        return None;
    }
    let major = small(parts.next()?)?;
    // `claude-opus-4-20250514` has a date where others have a minor version.
    let minor = parts.next().and_then(small).unwrap_or(0);
    Some((family, major, minor))
}

fn small(text: &str) -> Option<u32> {
    let digits = (1..=2).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_known_for_the_models_that_are_out() {
        for (model, window) in [
            ("claude-haiku-4-5-20251001", Some(200_000)),
            ("claude-sonnet-4-6", Some(1_000_000)),
            ("claude-opus-5", Some(1_000_000)),
            ("claude-fable-5-2", Some(1_000_000)),
            ("claude-opus-4-20250514", None),
            ("claude-opus-6", None),
            ("another-model", None),
        ] {
            assert_eq!(claude_window(model), window, "{model}");
        }
    }

    #[test]
    fn each_model_takes_a_level_its_own_way() {
        use ClaudeThinking::{Always, Asked, Budget, Stoppable};
        for (model, expected) in [
            ("claude-haiku-4-5", Some(Budget)),
            ("claude-haiku-4-5-20251001", Some(Budget)),
            ("claude-opus-4-20250514", Some(Budget)),
            ("claude-opus-4-5", Some(Budget)),
            ("claude-sonnet-4-6", Some(Asked)),
            ("claude-opus-4-8", Some(Asked)),
            ("claude-sonnet-5", Some(Stoppable)),
            ("claude-haiku-5-5", Some(Stoppable)),
            ("claude-opus-5", Some(Always)),
            ("claude-opus-5-6", Some(Always)),
            ("claude-sonnet-5-5", Some(Always)),
            ("claude-sonnet-5-6", Some(Always)),
            ("claude-fable-5", Some(Always)),
            ("claude-fable-5-2", Some(Always)),
            // Not out yet, so nothing is sent that a new model could refuse.
            ("claude-haiku-6", Some(Always)),
            ("claude-opus-10-1", Some(Always)),
            ("claude-3-5-haiku-20241022", None),
            ("claude-instant-1", None),
            ("claude-opus", None),
            ("claude-", None),
            ("claude-Opus-5", None),
            ("claude-opus-five", None),
            ("anthropic/claude-opus-5", None),
            ("deepseek-flash", None),
        ] {
            assert_eq!(claude_thinking(model), expected, "{model}");
            assert_eq!(claude_levels(model).is_empty(), expected.is_none());
        }
    }
}
