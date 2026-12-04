// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The limits a run keeps to, and what a run does when a provider says no.
//!
//! - Run budgets: the owner's token and time budget for one run.
//! - Usage limits: a warning when a provider's rate-limit window is nearly
//!   used up, and a stop before the next request when it is used up until a
//!   known reset. The run does not wait on its own: the owner chooses.
//! - Fallback: when the model is overloaded or retired, the run moves once to
//!   another model configured on the same provider profile. A different
//!   provider is never used. Switching model never changes permissions.

use std::time::{SystemTime, UNIX_EPOCH};

use argentum_domain::context_budget::ModelBudget;
use argentum_domain::model_tiers::{ModelStep, StepModelChoice};
use argentum_domain::run_budget::RunBudget;
use argentum_domain::{AppEvent, ProviderProfile, RunId, SessionId};
use argentum_providers::ProviderError;

use super::{retry, RuntimeError, RuntimeService};

/// A warning shows when this share of a window, in percent, is left.
const LIMIT_WARNING_REMAINING_PERCENT: u64 = 10;

/// The one fallback a run may take. The model it moved to, the model it left,
/// and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FallbackChoice {
    pub(super) model: String,
    pub(super) from: String,
    pub(super) reason: &'static str,
}

pub(super) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Why a provider's error should move the run to another model, or `None`
/// when it should not. Only errors that name the model qualify; a generic
/// outage does not, so the run stops as it did before.
pub(super) fn fallback_reason(error: &ProviderError) -> Option<&'static str> {
    match error {
        ProviderError::ApiHttpStatus {
            status: 404,
            safe_detail,
        } => model_is_missing(safe_detail).then_some("model_retired"),
        ProviderError::ApiHttpStatus { status: 529, .. }
        | ProviderError::TransientHttpStatus { status: 529, .. } => Some("model_overloaded"),
        ProviderError::TransientHttpStatus {
            status: 503,
            safe_detail,
            ..
        } => safe_detail
            .to_ascii_lowercase()
            .contains("overload")
            .then_some("model_overloaded"),
        _ => None,
    }
}

fn model_is_missing(detail: &str) -> bool {
    let lower = detail.to_ascii_lowercase();
    lower.contains("model")
        && [
            "not found",
            "not_found",
            "does not exist",
            "retired",
            "deprecated",
            "no longer",
        ]
        .iter()
        .any(|marker| lower.contains(marker))
}

/// The wait a 429 asks for when it is longer than the run will wait. Such a
/// rate limit is offered to the owner instead of being waited for.
pub(super) fn long_rate_limit_wait(error: &ProviderError) -> Option<u64> {
    match error {
        ProviderError::TransientHttpStatus {
            status: 429,
            retry_after_ms: Some(ms),
            ..
        } if u128::from(*ms) > retry::MAX_RETRY_AFTER.as_millis() => Some(*ms),
        _ => None,
    }
}

impl RuntimeService {
    /// The run's budget, as the owner saved it, or the default.
    pub(super) fn run_budget_for_project(&self) -> Result<RunBudget, RuntimeError> {
        Ok(self.store.run_budget(self.project_id)?)
    }

    /// Stops before the next request when the provider reported its window
    /// used up until a known reset. Warns once per run when a window is close
    /// to its end. Reads only the values replies already carried.
    pub(super) fn ensure_provider_window_open(
        &self,
        session_id: SessionId,
        run_id: RunId,
        profile: &ProviderProfile,
        warned: &mut bool,
    ) -> Result<(), RuntimeError> {
        let Some(limits) = argentum_providers::rate_limits::latest_rate_limits(&profile.endpoint)
        else {
            return Ok(());
        };
        let now = unix_now();
        for (name, window) in [("requests", limits.requests), ("tokens", limits.tokens)] {
            let Some(window) = window else {
                continue;
            };
            let (Some(remaining), Some(limit)) = (window.remaining, window.limit) else {
                continue;
            };
            let resets = window.resets_at_unix_seconds.filter(|reset| *reset > now);
            if remaining == 0 {
                // Without a future reset the value may be stale, so the run
                // is not stopped on it.
                if resets.is_some() {
                    self.publish_transient(AppEvent::ProviderLimitReached {
                        session_id,
                        run_id,
                        profile_id: profile.id.clone(),
                        window: name.into(),
                        resets_at_unix_seconds: resets,
                    });
                    return Err(RuntimeError::ProviderLimitReached {
                        profile_id: profile.id.clone(),
                        window: name.into(),
                    });
                }
                continue;
            }
            if !*warned
                && limit > 0
                && remaining.saturating_mul(100)
                    <= limit.saturating_mul(LIMIT_WARNING_REMAINING_PERCENT)
            {
                *warned = true;
                self.publish_transient(AppEvent::ProviderLimitWarning {
                    session_id,
                    run_id,
                    profile_id: profile.id.clone(),
                    window: name.into(),
                    remaining,
                    limit,
                    resets_at_unix_seconds: resets,
                });
            }
        }
        Ok(())
    }

    /// The model a run moves to when its model fails for a reason that
    /// qualifies. Candidates are the selected model and the models of the
    /// owner's tiers on the same profile. A run takes one fallback at most.
    pub(super) fn fallback_candidate(
        &self,
        profile: &ProviderProfile,
        budget: &ModelBudget,
        current: &str,
        already_fell_back: bool,
    ) -> Result<Option<String>, RuntimeError> {
        if already_fell_back {
            return Ok(None);
        }
        let settings = self.store.model_tiers(self.project_id)?;
        let mut candidates = vec![profile.model.clone()];
        candidates.extend(
            settings
                .tiers
                .iter()
                .filter(|tier| tier.profile_id == profile.id)
                .map(|tier| tier.model.clone()),
        );
        Ok(candidates.into_iter().find(|model| {
            model != current
                && !model.is_empty()
                && self
                    .fallback_profile_budget(profile, budget, model)
                    .is_some()
        }))
    }

    /// The profile and budget for a fallback model. The model must have a known
    /// context window that holds the run's limits, as a tier's model must.
    pub(super) fn fallback_profile_budget(
        &self,
        profile: &ProviderProfile,
        budget: &ModelBudget,
        model: &str,
    ) -> Option<(ProviderProfile, ModelBudget)> {
        let mut step_profile = profile.clone();
        step_profile.model = model.to_owned();
        let window = argentum_providers::bundled_context_window(&step_profile).or(self
            .profile_catalog_context_limit(profile, model)
            .ok()
            .flatten());
        if !window.is_some_and(|window| window >= budget.usable_context_tokens) {
            return None;
        }
        let mut step_budget = budget.clone();
        step_budget.model = model.to_owned();
        self.validate_model_budget(&step_profile, &step_budget)
            .ok()?;
        Some((step_profile, step_budget))
    }

    /// The route for a request after a fallback: the fallback model on the
    /// run's own profile, with the run's budget and permissions unchanged.
    pub(super) fn fallback_route(
        &self,
        step: ModelStep,
        profile: &ProviderProfile,
        budget: &ModelBudget,
        choice: &FallbackChoice,
    ) -> Result<(ProviderProfile, ModelBudget, StepModelChoice), RuntimeError> {
        let (step_profile, step_budget) = self
            .fallback_profile_budget(profile, budget, &choice.model)
            .ok_or(RuntimeError::ContextBudget(
                "the fallback model cannot hold the run's limits",
            ))?;
        Ok((
            step_profile,
            step_budget,
            StepModelChoice {
                step,
                model: choice.model.clone(),
                tier: None,
                reason: format!(
                    "fallback after {}: {} was replaced by {}",
                    choice.reason, choice.from, choice.model
                ),
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_missing_model_or_an_overload_moves_the_run() {
        let retired = ProviderError::ApiHttpStatus {
            status: 404,
            safe_detail:
                "; provider detail: code=model_not_found, message=The model does not exist".into(),
        };
        assert_eq!(fallback_reason(&retired), Some("model_retired"));
        let wrong_path = ProviderError::ApiHttpStatus {
            status: 404,
            safe_detail: "; provider detail: message=no route for this path".into(),
        };
        assert_eq!(fallback_reason(&wrong_path), None);
        let overloaded = ProviderError::TransientHttpStatus {
            status: 529,
            retry_after_ms: None,
            safe_detail: String::new(),
        };
        assert_eq!(fallback_reason(&overloaded), Some("model_overloaded"));
        let plain_503 = ProviderError::TransientHttpStatus {
            status: 503,
            retry_after_ms: None,
            safe_detail: String::new(),
        };
        assert_eq!(fallback_reason(&plain_503), None);
        let auth = ProviderError::ApiHttpStatus {
            status: 401,
            safe_detail: String::new(),
        };
        assert_eq!(fallback_reason(&auth), None);
    }

    #[test]
    fn a_rate_limit_wait_longer_than_two_minutes_is_not_waited_for() {
        let long = ProviderError::TransientHttpStatus {
            status: 429,
            retry_after_ms: Some(120_001),
            safe_detail: String::new(),
        };
        assert_eq!(long_rate_limit_wait(&long), Some(120_001));
        let short = ProviderError::TransientHttpStatus {
            status: 429,
            retry_after_ms: Some(120_000),
            safe_detail: String::new(),
        };
        assert_eq!(long_rate_limit_wait(&short), None);
        let server = ProviderError::TransientHttpStatus {
            status: 503,
            retry_after_ms: Some(900_000),
            safe_detail: String::new(),
        };
        assert_eq!(long_rate_limit_wait(&server), None);
    }
}
