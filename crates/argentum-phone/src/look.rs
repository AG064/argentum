// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How the phone looks and which language it speaks: colors, sizes and the texts that
//! never change, ready for the screen.

use std::collections::BTreeMap;

use argentum_view::{
    domain::{UiBackdrop, UiLanguage, UiMaterial, UiPanes, UiPreferences},
    palette::{self, hex},
    say::{self, Language},
};
use serde::{Deserialize, Serialize};

use crate::{Phone, page::Swatch};

/// How the phone is set up.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct System {
    /// The languages of its owner, the preferred one first.
    pub languages: Vec<String>,
    /// How far its clock is from UTC, in seconds.
    pub offset: i32,
    /// The microphone and a voice are there.
    pub speech: bool,
    /// Whether Android lets Argentum work in other apps. Nothing where it cannot.
    pub control: Option<bool>,
    /// The folder that the screen can share files from.
    pub exports: std::path::PathBuf,
}

#[derive(Debug, PartialEq, Serialize)]
struct Look<'a> {
    colors: BTreeMap<String, String>,
    light: bool,
    /// Four fields of light behind everything, each with its opacity.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<String>,
    material: &'static str,
    /// Panels stand apart from each other.
    apart: bool,
    /// In percent.
    font: u16,
    round: u16,
    /// In hundredths.
    space: u16,
    bubbles: bool,
    calm: bool,
    mono: &'a str,
}

/// The colors of approvals. No theme and no agent can change them.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Trust {
    surface: &'static str,
    line: &'static str,
    text: &'static str,
    #[serde(rename = "text-2")]
    text_2: &'static str,
    code: &'static str,
    yes: &'static str,
    #[serde(rename = "yes-text")]
    yes_text: &'static str,
    other: &'static str,
    mark: &'static str,
    added: &'static str,
    #[serde(rename = "added-back")]
    added_back: &'static str,
    removed: &'static str,
    #[serde(rename = "removed-back")]
    removed_back: &'static str,
}

const TRUST: Trust = Trust {
    surface: "#1C1C21",
    line: "#FFFFFF33",
    text: "#F5F5F6",
    text_2: "#C4C4CA",
    code: "#0C0C0E",
    yes: "#E8E8EA",
    yes_text: "#0B0B0D",
    other: "#2C2C33",
    mark: "#D9B36A",
    added: "#93D5A8",
    added_back: "#93D5A81C",
    removed: "#F0A3A0",
    removed_back: "#F0A3A01C",
};

/// What a theme looks like at a glance.
pub fn swatch(name: impl Into<String>, preferences: &UiPreferences) -> Swatch {
    let all = look(preferences);
    let color = |token: &str| all.colors.get(token).cloned().unwrap_or_default();
    Swatch {
        name: name.into(),
        colors: ["canvas", "surface-1", "surface-2", "text", "accent"].map(color),
        fields: all.fields,
    }
}

fn look(preferences: &UiPreferences) -> Look<'_> {
    let resolved = preferences.resolved_colors();
    let style = preferences.style();
    let (_, _, lightness) = palette::to_hsl(resolved["canvas"]);
    let fields = (style.backdrop == UiBackdrop::Colors).then(|| {
        palette::fields(resolved["canvas"], resolved["accent"], resolved["text-3"])
            .map(|field| hex(palette::lit(field)))
            .to_vec()
    });
    let named = resolved
        .iter()
        .map(|(name, color)| (name.to_string(), hex(*color)));
    let mut colors: BTreeMap<String, String> = named.collect();
    let light = lightness > 0.5;
    for (name, color) in PARTS.into_iter().zip(palette::parts(light)) {
        colors.insert(name.to_owned(), hex(palette::of(color)));
    }
    Look {
        colors,
        light,
        fields: fields.unwrap_or_default(),
        material: match style.material {
            UiMaterial::Solid => "solid",
            UiMaterial::Frosted => "frosted",
            UiMaterial::Glass => "glass",
        },
        apart: style.panes == UiPanes::Separate,
        font: preferences.font_percent,
        round: preferences.radius_percent,
        space: (preferences.density.scale() * 100.).round() as u16,
        bubbles: preferences.user_bubbles,
        calm: preferences.reduced_motion,
        mono: &preferences.font_mono,
    }
}

/// The colours of the parts of a whole.
pub const PARTS: [&str; 4] = ["part-1", "part-2", "part-3", "part-4"];

/// Texts of the screens that do not depend on anything, by the name the screen uses.
fn words() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("add", tr!("Add files and more")),
        ("add-to-run", tr!("Add to this run")),
        ("again", tr!("Try again")),
        ("all-chats", tr!("Archived")),
        ("answered", tr!("Answered")),
        ("app", tr!("Argentum")),
        ("ask-more", tr!("Side question")),
        ("back", tr!("Back")),
        ("bring-back", tr!("Bring back")),
        ("close", tr!("Close")),
        ("context", tr!("Context used")),
        ("continue", tr!("Continue in a new chat")),
        ("copied", tr!("Copied")),
        ("copy", tr!("Copy")),
        ("deny", tr!("Deny")),
        ("dictate", tr!("Dictate")),
        ("dictating", tr!("Dictating")),
        ("discard", tr!("Cancel")),
        ("done", tr!("Done")),
        ("edit", tr!("Edit")),
        ("include", tr!("Include")),
        ("market", tr!("Marketplace")),
        ("menu", tr!("Chats")),
        ("message", tr!("Message Argentum")),
        ("your-answer", tr!("Your answer")),
        ("another-answer", tr!("Another answer")),
        ("recommended", tr!(in "answer", "Recommended")),
        ("several", tr!("Choose one or more")),
        ("answers", tr!("Answers")),
        ("question-before", tr!("Previous question")),
        ("question-after", tr!("Next question")),
        ("question-close", tr!("Close question")),
        ("answers-show", tr!("Show answers")),
        ("answers-fold", tr!("Fold")),
        ("skip", tr!("Skip")),
        ("go-on", tr!("Continue")),
        ("message-menu", tr!("More for this message")),
        ("more", tr!("More")),
        ("needs-you", tr!("Needs you")),
        ("new-chat", tr!("New chat")),
        ("no-output", tr!("No output kept")),
        ("panel", tr!("Work")),
        ("plan-first", tr!("Plan first")),
        ("projects", tr!("Projects")),
        ("quote", tr!("Quote")),
        ("read", tr!("Read aloud")),
        ("remove", tr!("Remove")),
        ("restore", tr!("Restore")),
        ("review", tr!("Review")),
        ("search", tr!("Search")),
        ("send", tr!("Send")),
        ("send-after", tr!("Send after this run")),
        ("settings", tr!("Settings")),
        ("stop", tr!("Stop")),
        ("stop-reading", tr!("Stop reading")),
        ("talk", tr!("Talk")),
        ("to-end", tr!("Go to the end")),
        ("undo", tr!("Undo")),
        ("undone", tr!("Undone")),
        ("working", tr!("Working")),
        ("writing", tr!("Writing")),
    ])
}

impl Phone {
    pub(crate) fn set_system(&mut self, system: System) {
        if self.system != system {
            self.system = system;
            self.listed = true;
        }
    }

    pub(crate) const fn offset(&self) -> i32 {
        self.system.offset
    }

    pub(crate) fn draw_look(&mut self) {
        let language = match self.book.look().language {
            None | Some(UiLanguage::System) => {
                Language::first_of(self.system.languages.iter().map(String::as_str))
            }
            Some(UiLanguage::English) => Language::English,
            Some(UiLanguage::German) => Language::German,
            Some(UiLanguage::Russian) => Language::Russian,
        };
        if say::language() != language || !self.given.contains_key("words") {
            // The host speaks it too, in what it says in words.
            if cfg!(test) {
                say::speak_here(Some(language));
            } else {
                say::speak(language);
            }
            self.desk.say_anew();
            self.listed = true;
            self.give_as("words", &words());
        }
        let look = serde_json::to_string(&look(self.book.look())).unwrap_or_default();
        self.give("look", look);
        if !self.given.contains_key("trust") {
            self.give_as("trust", &TRUST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_with_light_behind_it_comes_with_its_fields() {
        let of = |preset: &str| {
            serde_json::to_value(look(&UiPreferences {
                preset: preset.to_owned(),
                ..UiPreferences::default()
            }))
            .expect("the look")
        };
        let plain = argentum_view::settings::themes()
            .find(|theme| theme.style.backdrop == UiBackdrop::Plain)
            .expect("a theme without light");
        let plain = of(plain.id);
        assert!(plain.get("fields").is_none(), "{plain}");
        let glass = argentum_view::settings::themes()
            .find(|theme| theme.style.backdrop == UiBackdrop::Colors)
            .expect("a theme of glass");
        let glass = of(glass.id);
        let fields = glass["fields"].as_array().expect("fields of light");
        assert_eq!(fields.len(), 4);
        // Every field is see-through, so it carries its opacity.
        assert!(
            fields
                .iter()
                .all(|field| field.as_str().is_some_and(|color| color.len() == 9))
        );
    }

    #[test]
    fn every_color_a_theme_has_reaches_the_screen() {
        let style = UiPreferences::default();
        let all = look(&style);
        for name in [
            "canvas",
            "text",
            "accent",
            "danger",
            "diff-add-bg",
            "border",
        ] {
            assert!(all.colors.contains_key(name), "{name}");
        }
    }
}
