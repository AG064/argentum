// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's run budget: how far one run may go before it stops.
//!
//! A run stops when the tokens it has used reach `max_tokens`, or when it has
//! run for `max_seconds`. Both are the owner's settings. Prompt text, model
//! output and JSONL clients cannot change them: only an owner command in the
//! app or the local CLI can.
//!
//! The number of model requests in a run is still bounded by the stored
//! context of the run, so a run can never grow past that bound whatever the
//! budget says. Cost budgets are not offered yet: Argentum has no price table
//! it can trust, so a cost would be a guess.

use serde::{Deserialize, Serialize};

/// Tokens (input plus output, as the providers report them) one run may use.
pub const DEFAULT_MAX_TOKENS: u64 = 10_000_000;
/// Seconds one run may last: two hours.
pub const DEFAULT_MAX_SECONDS: u64 = 7_200;
/// Percent of the context window at which a session is compacted.
pub const DEFAULT_COMPACT_PERCENT: u8 = 80;
pub const MIN_COMPACT_PERCENT: u8 = 20;
pub const MAX_COMPACT_PERCENT: u8 = 95;
pub const MIN_MAX_TOKENS: u64 = 1_000;
pub const MAX_MAX_TOKENS: u64 = 1_000_000_000;
pub const MIN_MAX_SECONDS: u64 = 60;
pub const MAX_MAX_SECONDS: u64 = 7 * 24 * 3_600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunBudget {
    pub max_tokens: u64,
    pub max_seconds: u64,
    /// Percent of the model's context window at which the older part of a
    /// session is summarized, so the session can go on.
    #[serde(default = "default_compact_percent")]
    pub compact_percent: u8,
}

/// The percentage of its window at which sessions with one model are summarized.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactPoint {
    pub profile_id: String,
    pub model: String,
    pub percent: u8,
}

fn default_compact_percent() -> u8 {
    DEFAULT_COMPACT_PERCENT
}

impl Default for RunBudget {
    fn default() -> Self {
        Self {
            max_tokens: DEFAULT_MAX_TOKENS,
            max_seconds: DEFAULT_MAX_SECONDS,
            compact_percent: DEFAULT_COMPACT_PERCENT,
        }
    }
}

impl RunBudget {
    /// Checks the bounds. The message says which setting is out of range.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(MIN_MAX_TOKENS..=MAX_MAX_TOKENS).contains(&self.max_tokens) {
            return Err("the token budget must be between 1000 and 1000000000");
        }
        if !(MIN_MAX_SECONDS..=MAX_MAX_SECONDS).contains(&self.max_seconds) {
            return Err("the time budget must be between 60 seconds and 7 days");
        }
        if !(MIN_COMPACT_PERCENT..=MAX_COMPACT_PERCENT).contains(&self.compact_percent) {
            return Err("compaction must start between 20 and 95 percent of the context window");
        }
        Ok(())
    }
}

/// Which budget a run reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetKind {
    Tokens,
    Time,
}

impl BudgetKind {
    pub fn stop_reason(self) -> &'static str {
        match self {
            Self::Tokens => "run_budget_tokens_reached",
            Self::Time => "run_budget_time_reached",
        }
    }
}

/// The first budget a run has reached, if any. Tokens are checked first, so
/// the stop reason names the budget the owner is most likely to raise.
pub fn exhausted(budget: &RunBudget, tokens_used: u64, elapsed_seconds: u64) -> Option<BudgetKind> {
    if tokens_used >= budget.max_tokens {
        Some(BudgetKind::Tokens)
    } else if elapsed_seconds >= budget.max_seconds {
        Some(BudgetKind::Time)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_budget_is_valid_and_sane() {
        let budget = RunBudget::default();
        assert!(budget.validate().is_ok());
        assert_eq!(budget.max_seconds, 7_200);
    }

    #[test]
    fn out_of_range_budgets_are_refused_with_the_setting_named() {
        let low_tokens = RunBudget {
            max_tokens: 999,
            ..RunBudget::default()
        };
        assert!(low_tokens.validate().unwrap_err().contains("token"));
        let short_time = RunBudget {
            max_seconds: 59,
            ..RunBudget::default()
        };
        assert!(short_time.validate().unwrap_err().contains("time"));
        let too_long = RunBudget {
            max_seconds: MAX_MAX_SECONDS + 1,
            ..RunBudget::default()
        };
        assert!(too_long.validate().is_err());
        for compact_percent in [19, 96] {
            let out_of_range = RunBudget {
                compact_percent,
                ..RunBudget::default()
            };
            assert!(out_of_range.validate().unwrap_err().contains("compaction"));
        }
    }

    #[test]
    fn a_run_stops_at_the_first_budget_it_reaches() {
        let budget = RunBudget {
            max_tokens: 100,
            max_seconds: 60,
            ..RunBudget::default()
        };
        assert_eq!(exhausted(&budget, 99, 59), None);
        assert_eq!(exhausted(&budget, 100, 0), Some(BudgetKind::Tokens));
        assert_eq!(exhausted(&budget, 5, 60), Some(BudgetKind::Time));
        assert_eq!(
            exhausted(&budget, 100, 60),
            Some(BudgetKind::Tokens),
            "tokens are named first"
        );
        assert_eq!(BudgetKind::Time.stop_reason(), "run_budget_time_reached");
    }
}
