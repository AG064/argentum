// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The cards of the Modules screen: the built-in catalog joined with the state the
//! saved policy gives. The app and the CLI show the same cards. A card only
//! describes. The policy decides.

use serde::Serialize;

use crate::modules::FIRST_PARTY_MODULES;
use crate::{HarnessAvailability, HarnessCapabilityState, HarnessSnapshot};

/// On a phone the same capability uses the applications of the phone.
const PHONE: bool = cfg!(target_os = "android");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModuleCardKind {
    /// A switch in the saved policy. It comes with Argentum and cannot be removed.
    Capability,
    /// A part of the app that can be installed and removed.
    Service,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModuleCard {
    pub id: String,
    pub kind: ModuleCardKind,
    pub label: String,
    pub summary: String,
    pub publisher: String,
    pub version: String,
    /// What it can reach, shown before it is turned on.
    pub access: String,
    pub tools: Vec<String>,
    pub settings: Vec<String>,
    pub installed: bool,
    pub available: bool,
    pub enabled: bool,
    pub recovery_pending: bool,
    /// Why it cannot be turned on here.
    pub reason: String,
}

impl ModuleCard {
    fn new(id: &str, kind: ModuleCardKind, label: &str, summary: &str) -> Self {
        Self {
            id: id.into(),
            kind,
            label: label.into(),
            summary: summary.into(),
            publisher: "Argentum".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            access: String::new(),
            tools: Vec::new(),
            settings: Vec::new(),
            installed: true,
            available: true,
            enabled: false,
            recovery_pending: false,
            reason: String::new(),
        }
    }

    fn with_state(mut self, state: Option<&HarnessCapabilityState>) -> Self {
        match state {
            Some(state) => {
                self.available =
                    state.availability == HarnessAvailability::Available && state.configurable;
                self.enabled = state.enabled;
                self.reason.clone_from(&state.unavailable_reason);
            }
            None => {
                self.available = false;
                self.reason = "This build does not include it.".into();
            }
        }
        self
    }

    /// Whether every word of the search is somewhere on the card.
    pub fn matches(&self, query: &str) -> bool {
        let text = format!(
            "{} {} {} {}",
            self.label,
            self.summary,
            self.tools.join(" "),
            self.access
        )
        .to_lowercase();
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| text.contains(word))
    }
}

pub fn module_cards(snapshot: &HarnessSnapshot) -> Vec<ModuleCard> {
    let state = |id: &str| snapshot.capabilities.iter().find(|item| item.id == id);
    let mut cards = Vec::new();
    for module in FIRST_PARTY_MODULES {
        let mut card = ModuleCard::new(
            module.capability_id,
            ModuleCardKind::Capability,
            module.label,
            module.summary,
        );
        let access = module
            .permissions
            .iter()
            .map(|permission| permission.label())
            .collect::<Vec<_>>();
        card.access = if let Some(access) = module.access {
            access.into()
        } else if access.is_empty() {
            "Nothing beyond the model provider you chose".into()
        } else {
            access.join(", ")
        };
        card.tools = module
            .tools
            .iter()
            .map(|tool| {
                if tool.requires_approval {
                    format!("{}, asks first", tool.title)
                } else {
                    tool.title.to_owned()
                }
            })
            .collect();
        card.settings = module
            .settings
            .iter()
            .map(|setting| setting.label.to_owned())
            .collect();
        cards.push(card.with_state(state(module.capability_id)));
    }
    if let Some(desktop) = state("desktop.control") {
        let mut card = ModuleCard::new(
            "desktop.control",
            ModuleCardKind::Capability,
            if PHONE { "Phone use" } else { "Computer use" },
            &desktop.detail,
        );
        card.access = if PHONE {
            "Reads the text of one application at a time and presses its controls"
        } else {
            "Reads the text of your open windows and works in your applications with your account's rights"
        }
        .into();
        card.tools = vec![
            if PHONE {
                "Look at an application"
            } else {
                "Look at the desktop"
            }
            .into(),
            "Use an application, asks first".into(),
        ];
        cards.push(card.with_state(Some(desktop)));
    }
    for module in &snapshot.modules {
        let mut card = ModuleCard::new(
            &module.id,
            ModuleCardKind::Service,
            &module.label,
            &module.detail,
        );
        card.access = "Data Argentum already keeps on this computer".into();
        card.installed = module.installed;
        card.enabled = module.enabled;
        card.recovery_pending = module.recovery_pending;
        cards.push(card);
    }
    cards
}
