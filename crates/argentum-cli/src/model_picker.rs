// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::ProviderModel;
use thiserror::Error;

pub const MAX_VISIBLE_MODELS: usize = 64;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ModelPickerError {
    #[error("model selection must not be empty")]
    Empty,
    #[error("model selection index must be a positive number")]
    InvalidIndex,
    #[error("model selection index is outside the displayed catalog")]
    IndexOutOfRange,
    #[error("model is not present in the provider catalog")]
    UnknownModel,
    #[error("manual model entry is unavailable while a catalog is active")]
    ManualNotAllowed,
    #[error("model must be at most 256 characters and contain no control characters")]
    InvalidManualModel,
}

pub fn bounded_models(models: &[ProviderModel]) -> Vec<ProviderModel> {
    models.iter().take(MAX_VISIBLE_MODELS).cloned().collect()
}

/// The models with the free ones first, each group in its original order. A
/// model is free only when the provider's list prices it at zero.
pub fn free_first(models: &[ProviderModel]) -> Vec<ProviderModel> {
    let (free, paid): (Vec<_>, Vec<_>) = models.iter().cloned().partition(ProviderModel::is_free);
    free.into_iter().chain(paid).collect()
}

/// Only the models the provider's list prices at zero.
pub fn only_free(models: &[ProviderModel]) -> Vec<ProviderModel> {
    models
        .iter()
        .filter(|model| model.is_free())
        .cloned()
        .collect()
}

/// Short notes shown after a model in a list: `free`, `no tools`.
pub fn model_notes(model: &ProviderModel) -> Vec<&'static str> {
    let mut notes = Vec::new();
    if model.is_free() {
        notes.push("free");
    }
    if model.lacks_tools() {
        notes.push("no tools");
    }
    notes
}

/// The note printed once under a list that contains free models.
pub const FREE_MODELS_NOTE: &str =
    "Free models have daily request limits, and some free providers may keep prompts.";

pub fn filter_models(models: &[ProviderModel], query: &str) -> Vec<ProviderModel> {
    let query = query.trim().to_ascii_lowercase();
    // Free models first, so they are not cut off by the visible-model bound.
    bounded_models(&free_first(models))
        .into_iter()
        .filter(|model| {
            query.is_empty()
                || model.id.to_ascii_lowercase().contains(&query)
                || model.label.to_ascii_lowercase().contains(&query)
        })
        .collect()
}

pub fn select_model(
    models: &[ProviderModel],
    input: &str,
    allow_manual: bool,
) -> Result<String, ModelPickerError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ModelPickerError::Empty);
    }
    if let Ok(index) = input.parse::<usize>() {
        if index == 0 {
            return Err(ModelPickerError::InvalidIndex);
        }
        return bounded_models(models)
            .get(index - 1)
            .map(|model| model.id.clone())
            .ok_or(ModelPickerError::IndexOutOfRange);
    }
    if let Some(model) = bounded_models(models)
        .into_iter()
        .find(|model| model.id == input)
    {
        return Ok(model.id);
    }
    if !allow_manual {
        return Err(if models.is_empty() {
            ModelPickerError::UnknownModel
        } else {
            ModelPickerError::ManualNotAllowed
        });
    }
    if input.chars().count() > 256 || input.chars().any(char::is_control) {
        return Err(ModelPickerError::InvalidManualModel);
    }
    Ok(input.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, free: Option<bool>, tools: Option<bool>) -> ProviderModel {
        ProviderModel {
            id: id.into(),
            label: id.into(),
            free,
            supports_tools: tools,
            ..ProviderModel::default()
        }
    }

    #[test]
    fn free_models_come_first_in_their_original_order() {
        let models = [
            model("paid-a", Some(false), None),
            model("free-a", Some(true), None),
            model("unknown", None, None),
            model("free-b", Some(true), None),
        ];
        let ids = |list: Vec<ProviderModel>| list.into_iter().map(|m| m.id).collect::<Vec<_>>();
        assert_eq!(
            ids(free_first(&models)),
            ["free-a", "free-b", "paid-a", "unknown"]
        );
        assert_eq!(ids(only_free(&models)), ["free-a", "free-b"]);
        assert_eq!(ids(filter_models(&models, ""))[0], "free-a");
    }

    #[test]
    fn free_models_survive_the_visible_bound() {
        let mut models = (0..MAX_VISIBLE_MODELS + 10)
            .map(|index| model(&format!("paid-{index}"), Some(false), None))
            .collect::<Vec<_>>();
        models.push(model("late-free", Some(true), None));
        let shown = filter_models(&models, "");
        assert_eq!(shown.len(), MAX_VISIBLE_MODELS);
        assert_eq!(shown[0].id, "late-free");
    }

    #[test]
    fn notes_mark_free_and_toolless_models_only_when_listed() {
        assert_eq!(
            model_notes(&model("a", Some(true), Some(false))),
            ["free", "no tools"]
        );
        assert!(model_notes(&model("b", None, None)).is_empty());
        assert!(model_notes(&model("c", Some(false), Some(true))).is_empty());
    }
}
