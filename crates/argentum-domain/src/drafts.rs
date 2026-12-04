// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Composer drafts kept for the owner: the unsent text of each session, and
//! recent text that was cleared without being sent, so it can be brought
//! back. Drafts stay on this computer. Text that holds a key-shaped string is
//! never saved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// The most cleared drafts kept, newest first.
pub const MAX_RECENT_DRAFTS: usize = 20;
/// The most sessions with an unsent draft kept.
pub const MAX_SESSION_DRAFTS: usize = 100;
/// The longest draft kept, in bytes. Longer text is not kept.
pub const MAX_DRAFT_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComposerDrafts {
    /// The unsent text of each session other than the one on screen.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sessions: BTreeMap<SessionId, String>,
    /// Text cleared without being sent, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
}

impl ComposerDrafts {
    /// Checks the bounds a saved document must keep.
    ///
    /// # Errors
    ///
    /// Returns the first bound the drafts break.
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.recent.len() > MAX_RECENT_DRAFTS {
            return Err("too many recent drafts");
        }
        if self.sessions.len() > MAX_SESSION_DRAFTS {
            return Err("too many session drafts");
        }
        if self
            .recent
            .iter()
            .chain(self.sessions.values())
            .any(|draft| draft.trim().is_empty() || draft.len() > MAX_DRAFT_BYTES)
        {
            return Err("a draft is empty or too long");
        }
        Ok(())
    }

    /// Keeps `text` as the newest cleared draft. Blank or overlong text is not
    /// kept; the same text moves to the front instead of appearing twice; the
    /// oldest drafts past the limit are dropped.
    pub fn remember_cleared(&mut self, text: &str) {
        if !keepable(text) {
            return;
        }
        self.recent.retain(|draft| draft != text);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(MAX_RECENT_DRAFTS);
    }

    /// Keeps the unsent text of a session, or forgets it when blank.
    pub fn keep_for_session(&mut self, session_id: SessionId, text: &str) {
        if !keepable(text) {
            self.sessions.remove(&session_id);
            return;
        }
        if !self.sessions.contains_key(&session_id) && self.sessions.len() >= MAX_SESSION_DRAFTS {
            // The map is ordered by ID, not age, so the dropped one is arbitrary
            // but bounded; a session's text is also in the recent list when
            // it was cleared.
            if let Some(first) = self.sessions.keys().next().copied() {
                self.sessions.remove(&first);
            }
        }
        self.sessions.insert(session_id, text.to_owned());
    }

    /// Takes a session's unsent text out, for the composer.
    pub fn take_for_session(&mut self, session_id: SessionId) -> Option<String> {
        self.sessions.remove(&session_id)
    }

    /// Drops every draft that `forbidden` matches, such as text holding a
    /// key-shaped string.
    pub fn retain_allowed(&mut self, forbidden: impl Fn(&str) -> bool) {
        self.recent.retain(|draft| !forbidden(draft));
        self.sessions.retain(|_, draft| !forbidden(draft));
    }
}

fn keepable(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= MAX_DRAFT_BYTES
}

/// The first line of a draft, shortened, for a menu row.
#[must_use]
pub fn draft_preview(text: &str) -> String {
    const LIMIT: usize = 80;
    let line = text.trim().lines().next().unwrap_or_default().trim();
    if line.chars().count() > LIMIT {
        let cut: String = line.chars().take(LIMIT - 3).collect();
        format!("{}...", cut.trim_end())
    } else if text.trim().lines().nth(1).is_some() {
        format!("{line} ...")
    } else {
        line.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleared_drafts_are_kept_newest_first_without_repeats() {
        let mut drafts = ComposerDrafts::default();
        drafts.remember_cleared("   ");
        assert!(drafts.recent.is_empty());
        for index in 0..25 {
            drafts.remember_cleared(&format!("draft {index}"));
        }
        assert_eq!(drafts.recent.len(), MAX_RECENT_DRAFTS);
        assert_eq!(drafts.recent[0], "draft 24");
        drafts.remember_cleared("draft 10");
        assert_eq!(drafts.recent[0], "draft 10");
        assert_eq!(drafts.recent.iter().filter(|d| *d == "draft 10").count(), 1);
        drafts.remember_cleared(&"x".repeat(MAX_DRAFT_BYTES + 1));
        assert_eq!(drafts.recent[0], "draft 10");
        assert!(drafts.validate().is_ok());
    }

    #[test]
    fn session_drafts_are_kept_taken_and_bounded() {
        let mut drafts = ComposerDrafts::default();
        let session = SessionId::new_v4();
        drafts.keep_for_session(session, "half a question");
        assert_eq!(
            drafts.take_for_session(session).as_deref(),
            Some("half a question")
        );
        assert!(drafts.take_for_session(session).is_none());
        drafts.keep_for_session(session, "kept");
        drafts.keep_for_session(session, " ");
        assert!(drafts.sessions.is_empty());
        for _ in 0..(MAX_SESSION_DRAFTS + 5) {
            drafts.keep_for_session(SessionId::new_v4(), "text");
        }
        assert_eq!(drafts.sessions.len(), MAX_SESSION_DRAFTS);
        assert!(drafts.validate().is_ok());
    }

    #[test]
    fn forbidden_drafts_are_dropped_and_bad_documents_refused() {
        let mut drafts = ComposerDrafts::default();
        drafts.remember_cleared("plain");
        drafts.remember_cleared("SYNTHETIC_SECRET");
        drafts.keep_for_session(SessionId::new_v4(), "SYNTHETIC_SECRET too");
        drafts.retain_allowed(|text| text.contains("SYNTHETIC_SECRET"));
        assert_eq!(drafts.recent, ["plain"]);
        assert!(drafts.sessions.is_empty());
        let bad = ComposerDrafts {
            recent: vec![String::new()],
            ..ComposerDrafts::default()
        };
        assert!(bad.validate().is_err());
        assert!(serde_json::from_str::<ComposerDrafts>(r#"{"other":1}"#).is_err());
    }

    #[test]
    fn previews_show_the_first_line_shortened() {
        assert_eq!(draft_preview("  Fix the build  "), "Fix the build");
        assert_eq!(draft_preview("First line\nsecond"), "First line ...");
        let long = "a".repeat(200);
        let preview = draft_preview(&long);
        assert!(preview.ends_with("...") && preview.chars().count() == 80);
    }
}
