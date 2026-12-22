// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Counts a request from what the provider reported for an earlier one.
//!
//! Before a request is sent, its tokens are estimated from its bytes, with a
//! wide margin. After it, the provider reports the real number. The next
//! request of the same model is mostly the same text, so it is counted as the
//! reported number plus the estimate for what was added. That lets a session
//! use its window up to the percentage the owner chose, instead of being
//! compacted at about two thirds of it.

use std::collections::HashMap;

use argentum_domain::context_budget::{estimated_tokens_for_wire_bytes, RequestAccounting};

use super::{RuntimeError, RuntimeService};

/// The method shown with a count that started from reported usage.
pub(super) const REPORTED_USAGE_METHOD: &str =
    "estimated_from_reported_usage_v1_not_tokenizer_upper_bound";

/// Smaller reports say little about a full window.
const MINIMUM_REPORT: u64 = 2_000;

/// One request that was both estimated and reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ReportedCount {
    estimated: u64,
    reported: u64,
}

impl ReportedCount {
    /// `None` when the report is too small or too far from the estimate to be
    /// a count of the same request.
    pub(super) fn new(estimated: u64, reported: u64) -> Option<Self> {
        (reported >= MINIMUM_REPORT
            && reported <= estimated.saturating_mul(2)
            && reported.saturating_mul(4) >= estimated)
            .then_some(Self {
                estimated,
                reported,
            })
    }

    /// The tokens of a request estimated at `estimated`.
    pub(super) fn count(self, estimated: u64) -> u64 {
        if estimated >= self.estimated {
            return self.reported.saturating_add(estimated - self.estimated);
        }
        // Less text than before, so a different mix: a tenth is added.
        let scaled = u128::from(estimated) * u128::from(self.reported) * 11
            / (u128::from(self.estimated) * 10);
        u64::try_from(scaled).unwrap_or(u64::MAX).min(self.reported)
    }
}

/// The last report for each profile and model.
pub(super) type ReportedCounts = HashMap<(String, String), Option<ReportedCount>>;

impl RuntimeService {
    /// Keeps what the provider reported for a request estimated at `estimated`.
    pub(super) fn keep_reported_count(
        &self,
        accounting: &RequestAccounting,
        reported: Option<u64>,
    ) -> Result<(), RuntimeError> {
        let Some(count) =
            reported.and_then(|tokens| ReportedCount::new(accounting.accounted_input, tokens))
        else {
            return Ok(());
        };
        self.reported_counts
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .insert(key(accounting), Some(count));
        Ok(())
    }

    /// Replaces an estimate with a count from the last report for the model.
    /// The first time, that report is read from the project's records.
    pub(super) fn recount_from_reported_usage(
        &self,
        accounting: &mut RequestAccounting,
    ) -> Result<(), RuntimeError> {
        let key = key(accounting);
        let known = self
            .reported_counts
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&key)
            .copied();
        let count = match known {
            Some(count) => count,
            None => {
                let stored = self
                    .store
                    .last_reported_request(self.project_id, &key.0, &key.1)?
                    .and_then(|(wire_bytes, reported)| {
                        ReportedCount::new(estimated_tokens_for_wire_bytes(wire_bytes), reported)
                    });
                self.reported_counts
                    .lock()
                    .map_err(|_| RuntimeError::StateLockPoisoned)?
                    .insert(key, stored);
                stored
            }
        };
        if let Some(count) = count {
            let tokens = count.count(accounting.accounted_input);
            accounting.recount(tokens, REPORTED_USAGE_METHOD);
        }
        Ok(())
    }
}

fn key(accounting: &RequestAccounting) -> (String, String) {
    (accounting.profile_id.clone(), accounting.model.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_counts_the_next_request_plus_what_was_added() {
        let count = ReportedCount::new(145_000, 100_000).expect("usable report");
        assert_eq!(count.count(145_000), 100_000);
        assert_eq!(count.count(155_000), 110_000);
        // Half the text: half the tokens and a tenth on top.
        assert_eq!(count.count(72_500), 55_000);
        // Never more than the larger request took.
        assert_eq!(count.count(144_999), 100_000);
    }

    #[test]
    fn a_report_of_something_else_is_not_used() {
        assert_eq!(ReportedCount::new(100_000, 10), None);
        assert_eq!(ReportedCount::new(100_000, 20_000), None);
        assert_eq!(ReportedCount::new(10_000, 21_000), None);
        assert!(ReportedCount::new(10_000, 20_000).is_some());
    }
}
