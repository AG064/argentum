// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Puts the module cards on the Modules page and filters them by the search text.

use argentum_domain::module_cards::{module_cards, ModuleCard, ModuleCardKind};
use argentum_domain::HarnessSnapshot;
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{App, MainWindow, ModuleCardView};

fn view(card: ModuleCard, query: &str) -> ModuleCardView {
    let service = card.kind == ModuleCardKind::Service;
    ModuleCardView {
        shown: card.matches(query),
        id: card.id.into(),
        kind: if service { "service" } else { "capability" }.into(),
        label: card.label.into(),
        summary: card.summary.into(),
        publisher: card.publisher.into(),
        version: card.version.into(),
        access: card.access.into(),
        tools: card.tools.join("; ").into(),
        settings: card.settings.join(", ").into(),
        reason: card.reason.into(),
        installed: card.installed,
        available: card.available,
        on: card.enabled,
        removable: service,
        recovery: card.recovery_pending,
    }
}

fn show(window: &MainWindow, cards: &[ModuleCard]) {
    let app = window.global::<App>();
    let query = app.get_module_query();
    let views = cards
        .iter()
        .map(|card| view(card.clone(), &query))
        .collect::<Vec<_>>();
    app.set_module_matches(views.iter().filter(|card| card.shown).count() as i32);
    app.set_module_cards(ModelRc::new(VecModel::from(views)));
}

/// The search asks for the cards of the snapshot it was last given.
pub(crate) fn apply(window: &MainWindow, snapshot: &HarnessSnapshot) {
    let cards = module_cards(snapshot);
    show(window, &cards);
    let weak = window.as_weak();
    window.global::<App>().on_search_modules(move |query| {
        if let Some(window) = weak.upgrade() {
            window.global::<App>().set_module_query(query);
            show(&window, &cards);
        }
    });
}

#[cfg(test)]
mod tests {
    use argentum_domain::module_cards::{module_cards, ModuleCardKind};
    use argentum_domain::modules::FIRST_PARTY_MODULES;
    use argentum_domain::HarnessSnapshot;
    use argentum_domain::{HarnessModuleState, LayoutProfile};
    use argentum_harness::{HarnessFacts, HarnessRegistry};

    fn snapshot() -> HarnessSnapshot {
        let harness = HarnessRegistry::built_in().unwrap();
        let mut snapshot = harness.snapshot(
            &LayoutProfile::default(),
            &argentum_domain::HarnessExecutionPolicy::default(),
            &HarnessFacts::default(),
        );
        snapshot.modules = vec![HarnessModuleState {
            id: "first-party.activity".into(),
            label: "Activity".into(),
            installed: false,
            enabled: false,
            recovery_pending: false,
            detail: "Live list".into(),
        }];
        snapshot
    }

    #[test]
    fn every_agent_module_has_a_card_that_states_its_access_and_starts_off() {
        let cards = module_cards(&snapshot());
        for module in FIRST_PARTY_MODULES {
            let card = cards
                .iter()
                .find(|card| card.id == module.capability_id)
                .expect("card");
            assert!(!card.enabled && card.installed && !card.access.is_empty());
            assert!(card.kind == ModuleCardKind::Capability);
        }
        let service = cards
            .iter()
            .find(|card| card.kind == ModuleCardKind::Service)
            .expect("service");
        assert!(!service.installed && service.available);
    }

    #[test]
    fn a_search_needs_every_word() {
        let cards = module_cards(&snapshot());
        let found = |query: &str| {
            cards
                .iter()
                .filter(|card| card.matches(query))
                .map(|card| card.label.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(found("").len(), cards.len());
        assert_eq!(found("SEARXNG search"), ["Web search"]);
        assert!(found("nothing like this").is_empty());
    }
}
