// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Helpers: parts of a task that the agent hands to a second context. A helper gets a
//! brief instead of the conversation, can do no more than the run it belongs to, and
//! gives back only its answer.

use crate::{
    model_tiers::ChosenModel,
    modules::{ModuleSettings, HELPERS},
};

pub const HELPERS_CAPABILITY: &str = "module.helpers";
pub const SETTING_AT_ONCE: &str = "at-once";
pub const SETTING_MODEL: &str = "model";

/// The tool that starts one.
pub const HELPER_TOOL: &str = "helper";

/// The most that work side by side. Each one is a request of its own to the provider.
pub const MAX_HELPERS_AT_ONCE: usize = 4;
/// The most that one run can start.
pub const MAX_HELPERS_IN_RUN: usize = 8;
/// The longest name of what a helper is for.
pub const MAX_HELPER_TITLE_CHARS: usize = 60;

/// How helpers work in a project, from the saved settings of their module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperSettings {
    /// How many work side by side.
    pub at_once: usize,
    /// Their model, or the one of the chat. It can be on another provider, which then
    /// reads the brief and what the helper reads.
    pub model: Option<ChosenModel>,
}

impl HelperSettings {
    pub fn from_settings(settings: &ModuleSettings) -> Self {
        let value = |key| settings.get(HELPERS.id).and_then(|values| values.get(key));
        let at_once = value(SETTING_AT_ONCE).and_then(|number| number.parse().ok());
        Self {
            at_once: at_once.unwrap_or(3).clamp(1, MAX_HELPERS_AT_ONCE),
            model: value(SETTING_MODEL).and_then(|model| ChosenModel::read(model)),
        }
    }
}

/// What a helper is for, in one short line. Without a title it is the start of the brief.
#[must_use]
pub fn helper_title(title: &str, brief: &str) -> String {
    let words = |text: &str| crate::undo::one_line(text, MAX_HELPER_TITLE_CHARS);
    let title = words(title);
    if title.is_empty() {
        words(brief)
    } else {
        title
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_from_the_module() {
        use crate::modules::validate_setting;
        let with = |at_once: &str, model: &str| {
            let store = |key: &str, value| {
                let kept = validate_setting(HELPERS.id, key, value).unwrap();
                (key.to_owned(), kept)
            };
            let values = [store(SETTING_AT_ONCE, at_once), store(SETTING_MODEL, model)];
            HelperSettings::from_settings(&[(HELPERS.id.to_owned(), values.into())].into())
        };
        let nothing = HelperSettings::from_settings(&ModuleSettings::new());
        assert_eq!((nothing.at_once, &nothing.model), (3, &None));
        assert_eq!(with("", ""), nothing);
        let chosen = with("4", "openrouter/z-ai/glm-5");
        assert_eq!(chosen.at_once, 4);
        assert_eq!(
            chosen.model,
            Some(ChosenModel {
                profile_id: "openrouter".into(),
                model: "z-ai/glm-5".into()
            })
        );
        for (key, wrong) in [
            (SETTING_AT_ONCE, "0"),
            (SETTING_AT_ONCE, "5"),
            (SETTING_MODEL, "glm-5"),
            (SETTING_MODEL, "/glm-5"),
            (SETTING_MODEL, "openrouter/two words"),
        ] {
            assert!(validate_setting(HELPERS.id, key, wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_title_is_one_short_line() {
        assert_eq!(helper_title(" Find\n the import ", "b"), "Find the import");
        assert_eq!(helper_title(" ", "Look at\nx.rs"), "Look at x.rs");
        let long = helper_title("", &"word ".repeat(40));
        assert!(long.chars().count() <= MAX_HELPER_TITLE_CHARS && long.ends_with('\u{2026}'));
    }
}
