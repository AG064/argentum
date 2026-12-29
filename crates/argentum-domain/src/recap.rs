// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A recap: a few sentences that tell the owner where a session stands.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::RunId;

/// The longest recap, in bytes. It is read at a glance.
pub const MAX_RECAP_BYTES: usize = 4 * 1024;

/// Where a session stood after a run. The model never reads it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recap {
    /// The last run it knows of.
    pub after: RunId,
    pub text: String,
    /// The model that wrote it.
    pub model: String,
    pub made_at: OffsetDateTime,
}

impl Recap {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.text.trim().is_empty() || self.text.len() > MAX_RECAP_BYTES {
            return Err("a recap has 1 to 4096 bytes");
        }
        if self.text.chars().any(|c| c.is_control() && c != '\n') {
            return Err("a recap is plain text");
        }
        Ok(())
    }
}

impl std::fmt::Debug for Recap {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Recap")
            .field("after", &self.after)
            .field("made_at", &self.made_at)
            .finish_non_exhaustive()
    }
}

/// How long nothing was said in a session before the owner gets a recap on coming back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u16", into = "u16")]
pub struct RecapAfter(u16);

impl RecapAfter {
    /// Recaps are made only when they are asked for.
    pub const NEVER: Self = Self(0);
    /// What can be chosen, in hours. Zero is never.
    pub const CHOICES: [u16; 4] = [0, 1, 4, 24];

    pub fn hours(hours: u16) -> Option<Self> {
        Self::CHOICES.contains(&hours).then_some(Self(hours))
    }

    pub fn get(self) -> u16 {
        self.0
    }

    /// Whether that much time has passed.
    pub fn is_due(self, last: OffsetDateTime, now: OffsetDateTime) -> bool {
        self != Self::NEVER && now - last >= time::Duration::hours(i64::from(self.0))
    }
}

impl Default for RecapAfter {
    fn default() -> Self {
        Self(4)
    }
}

impl TryFrom<u16> for RecapAfter {
    type Error = &'static str;

    fn try_from(hours: u16) -> Result<Self, Self::Error> {
        Self::hours(hours).ok_or("a recap comes after 1, 4 or 24 hours, or never")
    }
}

impl From<RecapAfter> for u16 {
    fn from(after: RecapAfter) -> Self {
        after.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recap_is_due_after_the_chosen_time_and_never_when_off() {
        let last = OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let after = |hours: i64| last + time::Duration::hours(hours);
        let four = RecapAfter::default();
        assert!(!four.is_due(last, after(3)));
        assert!(four.is_due(last, after(4)));
        assert!(!RecapAfter::NEVER.is_due(last, after(10_000)));
        // A clock that was set back is no reason for one.
        assert!(!four.is_due(last, after(-10)));
        assert_eq!(RecapAfter::hours(5), None);
        assert!(serde_json::from_str::<RecapAfter>("5").is_err());
        assert_eq!(serde_json::to_string(&four).unwrap(), "4");
    }
}
