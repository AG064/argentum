// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A model for one session, and the local runtime's hardware presets, as the
//! desktop model picker sets them.
//!
//! Rules:
//!
//! - A session model is another model of the session's selected provider
//!   profile. It is held in memory only, and dropped when the session is
//!   archived, when the selected provider or its default model changes, or
//!   when the app closes.
//! - It changes only the model a request names, as a fallback does: the run
//!   keeps its profile, budget, spend limit, goal budgets, approvals and
//!   permissions. Run details journal the model each step used.
//! - Automatic limits narrow to the selected model. Explicit or legacy limits
//!   still require a model that can accommodate the declared run budget.

use argentum_domain::context_budget::ModelBudget;
use argentum_domain::model_tiers::{ModelStep, StepModelChoice};
use argentum_domain::{AppEvent, ProviderProfile, RunId, SessionId};

use super::{RuntimeError, RuntimeService};

impl RuntimeService {
    /// Sets or clears the model one session uses.
    pub(super) fn set_session_model(
        &self,
        session_id: SessionId,
        model: Option<String>,
    ) -> Result<(), RuntimeError> {
        let profile = self
            .store
            .selected_provider_profile(self.project_id)?
            .ok_or(RuntimeError::NoProvider)?;
        let model = model
            .map(|model| model.trim().to_owned())
            .filter(|model| *model != profile.model);
        if let Some(model) = &model {
            if model.chars().any(char::is_control) || !super::valid_provider_model(model) {
                return Err(RuntimeError::InvalidProviderModel);
            }
            if self
                .cached_profile_model_catalog(&profile.id)?
                .is_some_and(|models| !models.iter().any(|entry| entry.id == *model))
            {
                return Err(RuntimeError::InvalidProviderModel);
            }
            if self
                .cached_profile_model_catalog(&profile.id)?
                .is_some_and(|models| {
                    models
                        .iter()
                        .any(|entry| entry.id == *model && entry.lacks_tools())
                })
            {
                return Err(RuntimeError::ProviderModelWithoutTools);
            }
            let budget = self.resolve_model_budget(&profile)?;
            if self
                .selected_session_profile_budget(&profile, &budget, model)
                .is_none()
            {
                return Err(RuntimeError::ContextBudget(
                    "that model has no known context window as large as the selected model's limits",
                ));
            }
        }
        {
            let mut models = self
                .session_models
                .lock()
                .map_err(|_| RuntimeError::StateLockPoisoned)?;
            match &model {
                Some(model) => {
                    models.insert(session_id, (profile.id.clone(), model.clone()));
                }
                None => {
                    models.remove(&session_id);
                }
            }
        }
        self.publish_transient(AppEvent::SessionModelChanged {
            session_id,
            profile_id: profile.id,
            model,
        });
        Ok(())
    }

    /// Drops every session model, as when the default model or provider
    /// changes. Each dropped one is published as cleared.
    pub(super) fn clear_session_models(&self) -> Result<(), RuntimeError> {
        let dropped = std::mem::take(
            &mut *self
                .session_models
                .lock()
                .map_err(|_| RuntimeError::StateLockPoisoned)?,
        );
        for (session_id, (profile_id, _)) in dropped {
            self.publish_transient(AppEvent::SessionModelChanged {
                session_id,
                profile_id,
                model: None,
            });
        }
        Ok(())
    }

    /// Drops one session's model, as when the session is archived.
    pub(super) fn clear_session_model(&self, session_id: SessionId) -> Result<(), RuntimeError> {
        let dropped = self
            .session_models
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .remove(&session_id);
        if let Some((profile_id, _)) = dropped {
            self.publish_transient(AppEvent::SessionModelChanged {
                session_id,
                profile_id,
                model: None,
            });
        }
        Ok(())
    }

    /// The session's own model on the run's profile, if it has one.
    pub(super) fn session_model(
        &self,
        session_id: SessionId,
        profile: &ProviderProfile,
    ) -> Result<Option<String>, RuntimeError> {
        Ok(self
            .session_models
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&session_id)
            .filter(|(profile_id, model)| *profile_id == profile.id && *model != profile.model)
            .map(|(_, model)| model.clone()))
    }

    /// A user-selected model is not a silent fallback. Size automatic limits
    /// for the chosen model instead of requiring its window to be as large as
    /// the provider's default model. Never grow the admitted run limits.
    fn selected_session_profile_budget(
        &self,
        profile: &ProviderProfile,
        budget: &ModelBudget,
        model: &str,
    ) -> Option<(ProviderProfile, ModelBudget)> {
        // A pre-upgrade automatic budget used a v4 ID and had no owner input
        // limit. Recognize it only when its complete values still equal today's
        // automatic settings for this exact profile. Do not rewrite the saved
        // record; an explicit session choice may only make the limits smaller.
        let legacy_auto = budget.revision.get_version_num() == 4
            && budget.input_limit_tokens.is_none()
            && self
                .automatic_model_budget(profile)
                .ok()
                .flatten()
                .is_some_and(|mut candidate| {
                    candidate.revision = budget.revision;
                    &candidate == budget
                });
        if budget.revision.get_version_num() != 8 && !legacy_auto {
            return self.fallback_profile_budget(profile, budget, model);
        }
        let mut selected = profile.clone();
        selected.model = model.to_owned();
        let mut effective = self.automatic_model_budget(&selected).ok()??;
        effective.revision = budget.revision;
        effective.usable_context_tokens = effective
            .usable_context_tokens
            .min(budget.usable_context_tokens);
        effective.maximum_output_tokens = effective
            .maximum_output_tokens
            .min(budget.maximum_output_tokens);
        effective.requested_output_tokens = effective
            .requested_output_tokens
            .min(budget.requested_output_tokens);
        effective.uncertainty_tokens = effective.uncertainty_tokens.min(budget.uncertainty_tokens);
        self.validate_model_budget(&selected, &effective).ok()?;
        Some((selected, effective))
    }

    /// The route for a request in a session with its own model: that model on
    /// the run's own profile, with the run's budget and permissions unchanged.
    pub(super) fn session_model_route(
        &self,
        step: ModelStep,
        profile: &ProviderProfile,
        budget: &ModelBudget,
        model: &str,
    ) -> Result<(ProviderProfile, ModelBudget, StepModelChoice), RuntimeError> {
        let (step_profile, step_budget) = self
            .selected_session_profile_budget(profile, budget, model)
            .ok_or(RuntimeError::ContextBudget(
                "the session's model cannot hold the run's limits",
            ))?;
        Ok((
            step_profile,
            step_budget,
            StepModelChoice {
                step,
                model: model.to_owned(),
                tier: None,
                reason: format!(
                    "this session uses {model} instead of the selected model {}",
                    profile.model
                ),
            },
        ))
    }

    /// Journals a step that used the session's model, so run details name it.
    pub(super) fn record_session_model(
        &self,
        session_id: SessionId,
        run_id: RunId,
        choice: StepModelChoice,
    ) -> Result<(), RuntimeError> {
        self.emit_for_run(
            AppEvent::ModelStepChosen {
                session_id,
                run_id,
                choice,
            },
            run_id,
        )?;
        Ok(())
    }

    pub(super) fn publish_local_presets(&self) -> Result<(), RuntimeError> {
        let settings = self.configured_local_model_settings()?;
        self.publish_transient(AppEvent::LocalPresetsLoaded {
            presets: argentum_providers::LOCAL_PRESETS
                .iter()
                .map(|spec| (spec.id.to_owned(), spec.label.to_owned()))
                .collect(),
            chosen: settings.preset.map(|preset| preset.id().to_owned()),
            suggested: settings.hardware_preset.id().to_owned(),
        });
        Ok(())
    }

    pub(super) fn set_local_preset(&self, preset: Option<String>) -> Result<(), RuntimeError> {
        self.set_local_model_setting("preset", preset.as_deref().unwrap_or_default())?;
        self.publish_local_presets()
    }
}
