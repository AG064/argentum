// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Models by task on the Providers page: which model each step of a run uses.
//!
//! These are the tiers `/tiers` edits in `argentum chat`, loaded and saved with
//! the same commands, so the two always agree. The page offers only models of
//! the provider in use. A tier picks a model and grants nothing.

use std::cell::RefCell;

use argentum_domain::model_tiers::{ModelStep, ModelTier, ModelTierSettings};
use argentum_domain::AppCommand;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{App, MainWindow, TierStepView};

/// Names of the tiers this page makes. One that no step uses is removed.
const OWN_PREFIX: &str = "app-";

thread_local! {
    static SETTINGS: RefCell<Option<ModelTierSettings>> = const { RefCell::new(None) };
    /// Provider profiles as `(id, label)`, as last loaded.
    static PROFILES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// The settings with `step` using `model` of `profile_id`, or the selected
/// model for `None`. A tier that already names that model is reused, and tiers
/// made in `argentum chat` are kept as they are.
pub(crate) fn with_choice(
    settings: &ModelTierSettings,
    step: ModelStep,
    profile_id: &str,
    model: Option<&str>,
) -> Result<ModelTierSettings, &'static str> {
    let mut next = settings.clone();
    next.steps.remove(&step);
    let existing = model.and_then(|model| {
        next.tiers
            .iter()
            .find(|tier| tier.profile_id == profile_id && tier.model == model)
            .map(|tier| tier.name.clone())
    });
    if let Some(name) = &existing {
        next.steps.insert(step, name.clone());
    }
    next.tiers.retain(|tier| {
        !tier.name.starts_with(OWN_PREFIX) || next.steps.values().any(|name| *name == tier.name)
    });
    if let (Some(model), None) = (model, existing) {
        let base = format!("{OWN_PREFIX}{}", step.as_str());
        let mut name = base.clone();
        let mut number = 2;
        while next.tier(&name).is_some() {
            name = format!("{base}-{number}");
            number += 1;
        }
        next.tiers.push(ModelTier {
            name: name.clone(),
            profile_id: profile_id.to_owned(),
            model: model.to_owned(),
        });
        next.steps.insert(step, name);
    }
    next.validate()?;
    Ok(next)
}

fn dispatch_load(dispatch: &dyn Fn(AppCommand), window: &MainWindow) {
    // Nothing can be changed until the stored tiers arrive.
    SETTINGS.with(|saved| *saved.borrow_mut() = None);
    let app = window.global::<App>();
    app.set_tiers_loaded(false);
    app.set_tiers_pending(false);
    app.set_tiers_error(SharedString::default());
    app.set_tiers_notice(SharedString::default());
    refresh(window);
    dispatch(AppCommand::LoadModelTiers);
}

pub(crate) fn connect(window: &MainWindow, dispatch: std::rc::Rc<dyn Fn(AppCommand)>) {
    let app = window.global::<App>();
    let weak = window.as_weak();
    let load = dispatch.clone();
    app.on_load_model_tiers(move || {
        if let Some(window) = weak.upgrade() {
            dispatch_load(load.as_ref(), &window);
        }
    });
    let weak = window.as_weak();
    let titles = dispatch.clone();
    app.on_set_session_titles(move |on| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        if window.get_running() || app.get_tiers_pending() {
            return;
        }
        let Some(mut next) = SETTINGS.with(|saved| saved.borrow().clone()) else {
            return;
        };
        next.session_titles = on;
        app.set_tiers_notice(SharedString::default());
        app.set_tiers_error(SharedString::default());
        app.set_tiers_pending(true);
        titles(AppCommand::SaveModelTiers { settings: next });
    });
    let weak = window.as_weak();
    app.on_set_step_model(move |step, model| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let profile_id = window.get_provider_id();
        let Some(step) = ModelStep::parse(&step) else {
            return;
        };
        if window.get_running() || app.get_tiers_pending() || profile_id.is_empty() {
            return;
        }
        let model = (!model.is_empty()).then_some(model.as_str());
        let Some(next) = SETTINGS.with(|saved| {
            saved
                .borrow()
                .as_ref()
                .map(|settings| with_choice(settings, step, &profile_id, model))
        }) else {
            return;
        };
        app.set_tiers_notice(SharedString::default());
        match next {
            Ok(settings) => {
                app.set_tiers_error(SharedString::default());
                app.set_tiers_pending(true);
                dispatch(AppCommand::SaveModelTiers { settings });
            }
            Err(reason) => app.set_tiers_error(
                format!("Not saved: {reason}. Remove a tier with /tier remove in argentum chat.")
                    .into(),
            ),
        }
    });
}

pub(crate) fn loaded(
    window: &MainWindow,
    settings: &ModelTierSettings,
    profiles: &[(String, String)],
    notice: Option<&str>,
    refused: bool,
) {
    SETTINGS.with(|saved| *saved.borrow_mut() = Some(settings.clone()));
    PROFILES.with(|saved| *saved.borrow_mut() = profiles.to_vec());
    let app = window.global::<App>();
    app.set_tiers_loaded(true);
    app.set_tiers_pending(false);
    app.set_session_titles(settings.session_titles);
    let notice = notice.unwrap_or_default();
    app.set_tiers_error(if refused { notice } else { "" }.into());
    app.set_tiers_notice(if refused { "" } else { notice }.into());
    refresh(window);
}

/// A failed load or save, shown on the page.
pub(crate) fn failed(window: &MainWindow, message: &str) {
    let app = window.global::<App>();
    app.set_tiers_pending(false);
    app.set_tiers_notice(SharedString::default());
    app.set_tiers_error(message.into());
}

/// Rebuilds the rows for the provider in use.
pub(crate) fn refresh(window: &MainWindow) {
    let profile_id = window.get_provider_id();
    let models = window.get_provider_models();
    let listed = window.get_provider_models_provider_id() == profile_id;
    let settings = SETTINGS.with(|saved| saved.borrow().clone().unwrap_or_default());
    let rows = ModelStep::ALL
        .into_iter()
        .rev()
        .map(|step| {
            let (title, detail) = match step {
                ModelStep::Summaries => (
                    "Compaction summaries",
                    "Writes the summary when a long conversation is compacted.",
                ),
                ModelStep::Editing => (
                    "Editing",
                    "Every request after the first, where the agent reads and edits.",
                ),
                ModelStep::Planning => ("Planning", "The first request of a run."),
                ModelStep::Titles => (
                    "Session titles",
                    "Writes a session's title after its first reply, when model-written titles are on.",
                ),
            };
            let mut model = String::new();
            let mut note = String::new();
            match settings.tier_for(step) {
                Some(tier) if tier.profile_id == profile_id.as_str() => model = tier.model.clone(),
                Some(tier) => {
                    let provider = PROFILES.with(|profiles| {
                        profiles
                            .borrow()
                            .iter()
                            .find(|(id, _)| *id == tier.profile_id)
                            .map_or_else(|| tier.profile_id.clone(), |(_, label)| label.clone())
                    });
                    note = format!(
                        "Tier {} is on {provider}, another provider, so runs here use the selected model.",
                        tier.name
                    );
                }
                None => {}
            }
            let current = if model.is_empty() {
                "Same as selected model".to_owned()
            } else {
                listed
                    .then(|| {
                        (0..models.row_count())
                            .filter_map(|index| models.row_data(index))
                            .find(|row| row.id == model.as_str())
                            .map(|row| row.label.to_string())
                    })
                    .flatten()
                    .unwrap_or_else(|| model.clone())
            };
            TierStepView {
                id: step.as_str().into(),
                title: title.into(),
                detail: detail.into(),
                current: current.into(),
                model: model.into(),
                note: note.into(),
            }
        })
        .collect::<Vec<_>>();
    window
        .global::<App>()
        .set_tier_steps(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_keeps_chat_tiers_and_reuses_a_matching_one() {
        let chat = ModelTier {
            name: "cheap".into(),
            profile_id: "deepseek".into(),
            model: "small".into(),
        };
        let settings = ModelTierSettings {
            tiers: vec![chat.clone()],
            steps: [(ModelStep::Summaries, "cheap".to_owned())].into(),
            session_titles: false,
        };
        // The same model for another step uses the same tier.
        let both =
            with_choice(&settings, ModelStep::Editing, "deepseek", Some("small")).expect("valid");
        assert_eq!(both.tiers, std::slice::from_ref(&chat));
        assert_eq!(both.steps.len(), 2);
        // Another model gets the page's own tier, replaced on the next change.
        let own = with_choice(&both, ModelStep::Editing, "deepseek", Some("a")).expect("valid");
        let again = with_choice(&own, ModelStep::Editing, "deepseek", Some("b")).expect("valid");
        assert_eq!(again.tiers.len(), 2);
        assert_eq!(again.tiers[1].name, "app-editing");
        assert_eq!(again.tiers[1].model, "b");
        // Resetting removes the step and the page's tier, not the chat tier.
        let reset = with_choice(&again, ModelStep::Editing, "deepseek", None).expect("valid");
        assert_eq!(reset, settings);
    }

    #[test]
    fn a_full_tier_list_is_refused_rather_than_overwritten() {
        let settings = ModelTierSettings {
            tiers: (0..argentum_domain::model_tiers::MAX_TIERS)
                .map(|index| ModelTier {
                    name: format!("t{index}"),
                    profile_id: "deepseek".into(),
                    model: format!("m{index}"),
                })
                .collect(),
            steps: Default::default(),
            session_titles: false,
        };
        assert!(with_choice(&settings, ModelStep::Summaries, "deepseek", Some("new")).is_err());
    }
}
