// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Keeps a refresh from holding Settings for longer than it should.
//!
//! A refresh (the provider's model list, the capability snapshot) is asked of
//! the host and answered later. While it waits, its loading flag shows a
//! spinner, and some controls wait for it. If the host is slow, for example
//! while the local runtime is busy, that wait must end. [`BusyWatch`] is a small
//! state machine over "has this flag been set for too long", ticked once a
//! second by a timer. When it expires, the screen releases its controls and
//! says so in place. The previous list and state stay, and a late answer is
//! still applied when it arrives.

use std::time::{Duration, Instant};

/// How long a refresh may wait before the screen stops waiting for it.
pub const REFRESH_LIMIT: Duration = Duration::from_secs(20);

/// What the screen says when it stops waiting.
pub const REFRESH_TIMED_OUT: &str =
    "Checking is taking longer than 20 seconds. Showing the last known state. Press Refresh to try again.";

#[derive(Debug, Default)]
pub struct BusyWatch {
    since: Option<Instant>,
}

impl BusyWatch {
    /// Record whether the flag is set at `now`. Returns true once, when it has
    /// been set for at least `limit`, and starts counting again after that.
    pub fn observe(&mut self, now: Instant, busy: bool, limit: Duration) -> bool {
        if !busy {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        if now.saturating_duration_since(since) >= limit {
            self.since = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refresh_that_answers_in_time_never_expires() {
        let start = Instant::now();
        let mut watch = BusyWatch::default();
        assert!(!watch.observe(start, true, REFRESH_LIMIT));
        assert!(!watch.observe(start + Duration::from_secs(5), true, REFRESH_LIMIT));
        assert!(!watch.observe(start + Duration::from_secs(6), false, REFRESH_LIMIT));
        // A new refresh starts a new count.
        assert!(!watch.observe(start + Duration::from_secs(30), true, REFRESH_LIMIT));
        assert!(!watch.observe(start + Duration::from_secs(49), true, REFRESH_LIMIT));
    }

    #[test]
    fn a_refresh_that_never_answers_expires_once() {
        let start = Instant::now();
        let mut watch = BusyWatch::default();
        assert!(!watch.observe(start, true, REFRESH_LIMIT));
        assert!(!watch.observe(start + Duration::from_secs(19), true, REFRESH_LIMIT));
        assert!(watch.observe(start + Duration::from_secs(20), true, REFRESH_LIMIT));
        // The screen released its flag, so the watch sees it cleared.
        assert!(!watch.observe(start + Duration::from_secs(21), false, REFRESH_LIMIT));
    }

    #[test]
    fn a_flag_that_stays_set_after_expiry_expires_again_after_another_limit() {
        let start = Instant::now();
        let mut watch = BusyWatch::default();
        assert!(!watch.observe(start, true, REFRESH_LIMIT));
        assert!(watch.observe(start + REFRESH_LIMIT, true, REFRESH_LIMIT));
        assert!(!watch.observe(
            start + REFRESH_LIMIT + Duration::from_secs(1),
            true,
            REFRESH_LIMIT
        ));
        assert!(watch.observe(
            start + REFRESH_LIMIT * 2 + Duration::from_secs(1),
            true,
            REFRESH_LIMIT
        ));
    }

    #[test]
    fn the_message_names_the_limit_and_the_next_step() {
        assert!(REFRESH_TIMED_OUT.contains("20 seconds"));
        assert!(REFRESH_TIMED_OUT.contains("Refresh"));
        assert_eq!(REFRESH_LIMIT, Duration::from_secs(20));
    }
}
