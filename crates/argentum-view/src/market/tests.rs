// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::collections::BTreeMap;

use argentum_domain::{
    added::{AddedItem, AddedKind, AddedState},
    code::CODE_CAPABILITY,
    modules::{DESKTOP_CAPABILITY, FIRST_PARTY_MODULES},
    AppCommand, AppEvent, Capability, HarnessExecutionPolicy, LayoutProfile,
};
use argentum_harness::{HarnessFacts, HarnessRegistry};

use super::*;
use crate::{
    desk::Order,
    jobs::{Added, Engine, Fit, FoundModel, Job, LocalModel, ModelFacts, ModelFile, Report, Step},
    known::Known,
};
use argentum_domain::added::AddedProblem;

/// The shelf with a runtime beside it that does what it is told.
struct Desk {
    shelf: Shelf,
    known: Known,
    harness: HarnessRegistry,
    policy: HarnessExecutionPolicy,
    settings: argentum_domain::modules::ModuleSettings,
    added: Added,
}

impl Desk {
    fn new() -> Self {
        let mut desk = Self {
            shelf: Shelf::new(catalog()),
            known: Known::default(),
            harness: HarnessRegistry::built_in().unwrap(),
            policy: HarnessExecutionPolicy::default(),
            settings: BTreeMap::new(),
            added: Added::default(),
        };
        desk.tell();
        desk
    }

    /// Reports the state of the modules, and gives what the shelf wants for it.
    fn tell(&mut self) -> Vec<Order> {
        let snapshot = self.harness.snapshot(
            &LayoutProfile::default(),
            &self.policy,
            &HarnessFacts::default(),
        );
        self.known.take(&AppEvent::HarnessSnapshotLoaded(snapshot));
        self.known.take(&AppEvent::ModuleSettingsSnapshot {
            settings: self.settings.clone(),
        });
        self.shelf.see(&self.known)
    }

    fn set(&mut self, id: &str, on: bool) {
        self.policy = self
            .harness
            .set_capability_enabled(&self.policy, id, on)
            .unwrap();
    }

    /// Does what was ordered, one after the other.
    fn act(&mut self, orders: Vec<Order>) -> Vec<Job> {
        let mut jobs = Vec::new();
        for order in orders {
            match order {
                Order::App(AppCommand::SetHarnessCapabilityEnabled {
                    capability_id,
                    enabled,
                }) => self.set(&capability_id, enabled),
                Order::App(AppCommand::SetModuleSetting {
                    module_id,
                    key,
                    value,
                }) => {
                    let values = self.settings.entry(module_id).or_default();
                    values.insert(key, value);
                }
                Order::Job(job) => {
                    self.job(&job);
                    jobs.push(job);
                }
                other => panic!("{other:?}"),
            }
        }
        self.tell();
        jobs
    }

    fn job(&mut self, job: &Job) {
        let items = &mut self.added.items;
        match job {
            Job::PutItem {
                item,
                variant,
                key,
                on,
                ..
            } => {
                let one = item.variant(variant).unwrap();
                let had = items.iter().find(|state| state.item.id == item.id);
                let has_key = key.is_some() || had.is_some_and(|state| state.has_key);
                items.retain(|state| state.item.id != item.id);
                items.push(AddedState {
                    item: AddedItem {
                        id: item.id.to_string(),
                        kind: if item.kind == Kind::Skill {
                            AddedKind::Skill
                        } else {
                            AddedKind::Server
                        },
                        name: item.name.to_string(),
                        variant: variant.clone(),
                        version: one.version.to_string(),
                        source: item.line.to_string(),
                        key_name: one
                            .need
                            .as_ref()
                            .map_or_else(String::new, |need| need.name.to_string()),
                        place: "x.x".into(),
                        digest: None,
                        on: *on,
                        files: Vec::new(),
                        tools: Vec::new(),
                        agreed: if *on {
                            agreed_to(&one.access)
                        } else {
                            Vec::new()
                        },
                    },
                    on: *on,
                    problem: None,
                    has_key,
                });
                if *on {
                    self.set(EXTENSIONS, true);
                }
            }
            Job::TurnOff { item } => {
                for state in items.iter_mut().filter(|state| state.item.id == *item) {
                    state.on = false;
                }
            }
            Job::RemoveItem { item } => items.retain(|state| state.item.id != *item),
            _ => return,
        }
        self.shelf.hear(&Report::Added(self.added.clone()));
        self.shelf.hear(&Report::Done(job.clone()));
    }

    fn turn_on(&mut self, id: &str, variant: &str, typed: Option<&str>) -> Vec<Job> {
        let review = self.shelf.review(id, variant).unwrap();
        let orders = self.shelf.turn_on(&review, typed, By::Owner).unwrap();
        self.act(orders)
    }

    fn turn_off(&mut self, id: &str) -> Vec<Job> {
        let orders = self.shelf.turn_off(id, By::Owner).unwrap();
        self.act(orders)
    }

    /// What is on this computer.
    fn engine(&mut self, version: Option<&str>, models: &[&str]) {
        let models: Vec<_> = models.iter().map(|name| (*name, None)).collect();
        self.runs(version, &models);
    }

    /// The same with the size of what lets each read pictures.
    fn models(&mut self, models: &[(&str, Option<u64>)]) {
        self.runs(Some("b12650"), models);
    }

    fn runs(&mut self, version: Option<&str>, models: &[(&str, Option<u64>)]) {
        let model = |(name, pictures): &(&str, Option<u64>)| LocalModel {
            name: (*name).to_owned(),
            bytes: 1_000,
            pictures: *pictures,
            context: 8_192,
            fit: Fit::Graphics,
        };
        self.shelf.hear(&Report::Engine(Engine {
            version: version.map(str::to_owned),
            models: models.iter().map(model).collect(),
            ..Engine::default()
        }));
    }
}

fn shelf() -> Shelf {
    Shelf::new(catalog())
}

fn entry(area: Area, what: &'static str, asks: bool) -> Entry {
    Entry {
        area,
        what: what.into(),
        asks,
    }
}

#[test]
fn every_item_is_there_once_and_complete() {
    let items = catalog();
    for (ix, item) in items.iter().enumerate() {
        let id = &item.id;
        assert!(items[..ix].iter().all(|other| other.id != *id), "{id}");
        assert!(
            items[..ix].iter().all(|other| other.name != item.name),
            "{id}"
        );
        assert!(!item.name.is_empty() && !item.mark.is_empty(), "{id}");
        assert!(!item.variants.is_empty(), "{id}");
        assert!(!item.line.ends_with('.') && item.line.len() <= 42, "{id}");
        assert!(item.about.is_empty() || item.about.ends_with('.'), "{id}");
        assert_eq!(item.line.is_empty(), item.kind == Kind::Theme, "{id}");
        assert_eq!(item.preset.is_some(), item.kind == Kind::Theme, "{id}");
        assert_eq!(item.choice.is_empty(), item.variants.len() == 1, "{id}");
        for one in &item.variants {
            // What runs says what it reaches. What is downloaded can be checked.
            let runs = item.has_switch() || item.id == ENGINE;
            assert_eq!(runs, !one.access.is_empty(), "{id}");
            assert_eq!(item.kind == Kind::Model, one.fits.is_some(), "{id}");
            assert_eq!(item.kind == Kind::Model, one.file().is_some(), "{id}");
            let fetched = matches!(one.run, Run::Engine | Run::Hub { .. } | Run::Files { .. });
            assert_eq!(fetched, one.bytes.is_some(), "{id}");
            check_run(one);
            if let Some(sum) = &one.sha256 {
                assert!(sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(one.bytes.is_some(), "{id}");
            }
            assert!(item.kind != Kind::Model || one.sha256.is_some(), "{id}");
            let secret = one.need.as_ref().is_some_and(|need| need.secret);
            let keys: Vec<_> = one.access.iter().filter(|e| e.area == Area::Keys).collect();
            assert_eq!(secret, !keys.is_empty(), "{id} {}", one.id);
            if secret {
                assert_eq!(
                    Some(&keys[0].what),
                    one.need.as_ref().map(|need| &need.name)
                );
            }
        }
        let parent = item.parent.as_deref();
        assert!(parent.is_none_or(|parent| items.iter().any(|one| one.id == parent)));
        let source = item.source.as_deref().unwrap_or("https://");
        assert!(source.starts_with("https://"), "{id}");
    }
}

/// What is fetched has an address, a checksum and a path that stays in its folder.
fn check_run(one: &Variant) {
    match &one.run {
        Run::Files { base, files } => {
            assert!(host(base).is_some() && base.ends_with('/'));
            assert!(files.iter().any(|(path, _)| path == "SKILL.md"));
            for (path, sum) in files {
                assert!(sum.len() == 64 && sum.chars().all(|c| c.is_ascii_hexdigit()));
                assert!(
                    !path.contains("..") && !path.contains(['\\', ':', ' ']),
                    "{path}"
                );
            }
        }
        Run::Packed(files) => {
            assert!(files.iter().any(|(path, _)| path == "SKILL.md"));
            for (path, text) in files {
                assert!(path.split('/').all(|part| !part.starts_with('.')), "{path}");
                // The same on every system, so that its checksum is the same too.
                assert!(!text.is_empty() && !text.contains('\r'), "{path}");
            }
        }
        Run::Remote(address) => {
            let named = one.access.iter().any(|entry| {
                entry.area == Area::Sites && Some(entry.what.as_ref()) == host(address).as_deref()
            });
            assert!(named, "{address} is not in what it reaches");
        }
        Run::Node { package, day, .. } => {
            assert!(package.ends_with(&format!("@{}", one.version)) && day.len() == 10);
        }
        Run::Hub { repo, file } => {
            assert!(repo.contains('/') && file.ends_with(&format!("{}.gguf", one.name)));
        }
        _ => {}
    }
}

#[test]
fn a_module_says_what_its_manifest_says() {
    let items = catalog();
    let find = |id: &str| items.iter().find(|item| item.id == id);
    assert!(find(DESKTOP_CAPABILITY).is_some());
    for module in FIRST_PARTY_MODULES {
        let item = find(module.capability_id).unwrap_or_else(|| panic!("no {}", module.id));
        assert_eq!(item.kind, Kind::Module);
        for variant in &item.variants {
            let has = |area| variant.access.iter().any(|entry| entry.area == area);
            for permission in module.permissions {
                let shown = match permission {
                    Capability::Network => has(Area::Sites),
                    Capability::ExecuteCommands
                    | Capability::ExternalProcess
                    | Capability::UseExtensions => has(Area::Programs),
                    other => panic!("{} needs {other:?}, which no area shows", module.id),
                };
                assert!(shown, "{} hides {permission:?}", module.id);
            }
            assert!(
                module.access.is_none()
                    || has(Area::Device)
                    || has(Area::Files)
                    || has(Area::Sends)
            );
            let tools: Vec<_> = variant
                .access
                .iter()
                .filter(|entry| entry.area == Area::Tools)
                .map(|entry| (entry.what.as_ref(), entry.asks))
                .collect();
            let theirs: Vec<_> = module
                .tools
                .iter()
                .map(|tool| (tool.title, tool.requires_approval))
                .collect();
            if module.id == argentum_domain::modules::HELPERS.id {
                // The run itself offers its tool, so the manifest has none.
                assert!(theirs.is_empty() && matches!(tools[..], [(_, false)]));
                continue;
            }
            assert_eq!(tools, theirs, "{}", module.id);
        }
    }
}

#[test]
fn every_theme_has_a_page() {
    let items = catalog();
    for preset in crate::settings::themes() {
        let item = items.iter().find(|item| item.preset == Some(preset.id));
        let item = item.unwrap_or_else(|| panic!("{} is missing", preset.id));
        assert_eq!(item.name, preset.label);
        // Whoever made it is named. The rest are ours.
        assert_eq!(item.source.is_some(), item.publisher != "Argentum");
    }
}

#[test]
fn asking_less_often_counts_as_more_access() {
    let asked = [entry(Area::Tools, "Write", true)];
    let free = [entry(Area::Tools, "Write", false)];
    assert_eq!(compare(&asked, &free).new, free);
    assert!(compare(&free, &asked).new.is_empty());
    assert!(compare(&asked, &free).gone.is_empty());
}

#[test]
fn the_suggested_size_is_the_largest_that_fits() {
    let items = catalog();
    let best = |id: &str| {
        let item = items.iter().find(|item| item.id == id).unwrap();
        item.best().name.clone()
    };
    assert_eq!(best("model.qwen3.5-9b"), "Q4_K_M");
    assert_eq!(best("model.qwen3-coder-next"), "UD-Q2_K_XL");
    assert_eq!(best("module.web-search"), "SearXNG");
}

#[test]
fn search_finds_by_name_purpose_and_maker() {
    let shelf = shelf();
    let names = |text: &str, kind| {
        let found = shelf.search(text, kind);
        found
            .into_iter()
            .map(|item| item.name.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(names("github", None)[0], "GitHub");
    assert!(names("tavily", None).contains(&"Web search".to_owned()));
    assert_eq!(names("web s", None)[0], "Web search");
    assert_eq!(names("nord", Some(Kind::Theme)), ["Nord"]);
    assert_eq!(names("glass", Some(Kind::Theme)).len(), 2);
    assert!(names("light", Some(Kind::Theme)).len() >= 5);
    assert!(names("zzz", None).is_empty());
    assert!(names("", None).is_empty());
}

#[test]
fn an_engine_is_a_download_and_other_modules_come_along() {
    for item in catalog() {
        if item.kind == Kind::Module {
            assert_eq!(item.comes_along(), item.id != ENGINE, "{}", item.id);
        }
    }
}

#[test]
fn sizes_are_short() {
    for (bytes, text) in [
        (19_564, "20 KB"),
        (10_060_420, "10.1 MB"),
        (7_121_861_440, "7.1 GB"),
        (159_159_000, "159 MB"),
    ] {
        assert_eq!(size(bytes), text);
    }
}

#[test]
fn a_key_or_an_address_has_its_form() {
    let shelf = shelf();
    let need = |id: &str, variant: &str| {
        let item = shelf.find(id).unwrap();
        item.variant(variant).unwrap().need.clone().unwrap()
    };
    let server = need("module.web-search", "searxng");
    assert!(
        server.accepts("https://search.example.com") && server.accepts("http://localhost:8080")
    );
    for wrong in [
        "",
        "search",
        "http://search.example.com",
        "https://me:secret@example.com",
    ] {
        assert!(!server.accepts(wrong), "{wrong}");
    }
    let key = need("module.web-search", "brave");
    assert!(key.accepts("anything") && !key.accepts("two words") && !key.accepts(" "));
}

#[test]
fn a_module_follows_the_runtime() {
    let mut desk = Desk::new();
    let id = "module.hooks";
    assert!(!desk.shelf.is_on(id) && desk.shelf.have(id).is_none());
    // Turned on somewhere else, such as by a command.
    desk.set(id, true);
    desk.tell();
    assert!(desk.shelf.is_on(id));
    desk.set(id, false);
    desk.tell();
    assert!(!desk.shelf.is_on(id) && desk.shelf.is_agreed(id));

    // A press shows at once, and an older report does not take it back.
    let review = desk.shelf.review(id, "built-in").unwrap();
    let orders = desk.shelf.turn_on(&review, None, By::Owner).unwrap();
    assert!(desk.shelf.is_on(id));
    desk.tell();
    assert!(desk.shelf.is_on(id));
    // Unless it was refused.
    desk.shelf.forget(&orders[0]);
    desk.tell();
    assert!(!desk.shelf.is_on(id));
}

#[test]
fn a_search_service_needs_its_key_or_address() {
    let mut desk = Desk::new();
    let id = "module.web-search";
    let review = desk.shelf.review(id, "tavily").unwrap();
    assert_eq!(review.compared.new.len(), review.access.len());
    let none = desk.shelf.turn_on(&review, None, By::Owner);
    assert_eq!(none, Err(Refused::Missing));
    let mut other = review.clone();
    other.access.pop();
    let less = desk.shelf.turn_on(&other, Some("key"), By::Owner);
    assert_eq!(less, Err(Refused::Access));
    assert!(!desk.shelf.is_on(id));

    let jobs = desk.turn_on(id, "tavily", Some(" key "));
    let [Job::SaveSearchKey { service, key }] = &jobs[..] else {
        panic!("{jobs:?}");
    };
    assert_eq!((service.as_str(), key.reveal()), ("tavily", "key"));
    assert_eq!(desk.settings["web-search"]["search-service"], "tavily");
    assert!(desk.shelf.is_on(id));
    assert_eq!(desk.shelf.have(id).unwrap().variant, "tavily");

    // Off and on again asks nothing new.
    desk.turn_off(id);
    assert!(desk.shelf.is_agreed(id) && !desk.shelf.is_on(id));
    desk.turn_on(id, "tavily", None);

    // Another service is another thing to agree to, with another key.
    assert!(desk.shelf.review(id, "brave").unwrap().need.is_some());
    let jobs = desk.turn_on(id, "searxng", Some("http://localhost:8080"));
    assert!(jobs.is_empty());
    let set = &desk.settings["web-search"];
    assert_eq!(set["search-address"], "http://localhost:8080");
    assert_eq!(set["search-service"], "searxng");
    assert_eq!(desk.shelf.have(id).unwrap().variant, "searxng");
    assert!(desk.shelf.is_answered(id, "tavily") && desk.shelf.is_answered(id, "searxng"));

    // A key that is gone is said, and removing it turns off what needs it.
    desk.turn_on(id, "tavily", None);
    desk.shelf.hear(&Report::SearchKeys(Vec::new()));
    assert_eq!(desk.shelf.problem(id), Some(AddedProblem::NoKey));
    desk.shelf.hear(&Report::SearchKeys(vec!["tavily".into()]));
    assert_eq!(desk.shelf.problem(id), None);
    let orders = desk.shelf.forget_key(id, "tavily", By::Owner).unwrap();
    let jobs = desk.act(orders);
    assert!(matches!(&jobs[..], [Job::RemoveSearchKey { service }] if service == "tavily"));
    assert!(!desk.shelf.is_on(id) && !desk.shelf.is_agreed(id));
}

#[test]
fn the_agent_changes_nothing() {
    let mut desk = Desk::new();
    let shelf = &mut desk.shelf;
    let review = shelf.review("module.hooks", "built-in").unwrap();
    assert_eq!(shelf.turn_on(&review, None, By::Agent), Err(Refused::Owner));
    let get = shelf.get(ENGINE, "vulkan-x64", By::Agent);
    assert_eq!(get, Err(Refused::Owner));
    let own = shelf.add_server("Mine", "https://example.com/mcp", None, By::Agent);
    assert_eq!(own.unwrap_err(), Refused::Owner);
    desk.turn_on("server.context7", "remote", None);
    let shelf = &mut desk.shelf;
    let id = "server.context7";
    assert_eq!(shelf.turn_off(id, By::Agent), Err(Refused::Owner));
    assert_eq!(shelf.remove(id, "remote", By::Agent), Err(Refused::Owner));
    assert_eq!(
        shelf.set_tool(id, "x", false, By::Agent),
        Err(Refused::Owner)
    );
    let key = shelf.save_key("server.github", "remote", "key", By::Agent);
    assert_eq!(key, Err(Refused::Owner));
    assert!(shelf.is_on(id));
}

#[test]
fn a_server_brings_its_module_and_comes_back_with_it() {
    let mut desk = Desk::new();
    let (id, parent) = ("server.context7", EXTENSIONS);
    let review = desk.shelf.review(id, "remote").unwrap();
    assert_eq!(review.parent.as_deref(), Some("MCP servers and skills"));
    let orders = desk.shelf.turn_on(&review, None, By::Owner).unwrap();
    // It connects first, and is on when that worked.
    assert!(!desk.shelf.is_on(id));
    assert_eq!(desk.shelf.loading(id).unwrap().step, Step::Starting);
    desk.act(orders);
    assert!(desk.shelf.is_on(parent) && desk.shelf.is_on(id));
    assert!(desk.shelf.loading(id).is_none());

    let jobs = desk.turn_off(parent);
    assert!(jobs.is_empty() && desk.shelf.took() == 1);
    assert!(!desk.shelf.is_on(id) && !desk.shelf.is_on(parent));
    for state in &mut desk.added.items {
        state.on = false;
    }
    let orders = desk.shelf.take_back();
    let jobs = desk.act(orders);
    assert!(matches!(&jobs[..], [Job::PutItem { on: true, .. }]));
    assert!(desk.shelf.is_on(parent) && desk.shelf.is_on(id));
    assert!(desk.shelf.take_back().is_empty());

    // The owner changed it since: nothing comes back.
    desk.turn_off(parent);
    let gone = desk.shelf.remove(id, "remote", By::Owner).unwrap();
    desk.act(gone);
    assert!(desk.shelf.take_back().is_empty());
}

/// A list that was asked for before the click still says what was true then.
#[test]
fn servers_are_read_again_once_their_module_is_really_off() {
    let mut desk = Desk::new();
    let id = "server.context7";
    desk.turn_on(id, "remote", None);
    let before = Report::Added(desk.added.clone());
    desk.shelf.turn_off(EXTENSIONS, By::Owner).unwrap();
    assert!(desk.tell().is_empty() && !desk.shelf.is_on(id));
    desk.shelf.hear(&before);
    assert!(desk.shelf.is_on(id));
    desk.set(EXTENSIONS, false);
    let wants = desk.tell();
    assert!(matches!(&wants[..], [Order::Job(Job::LoadAdded)]));
    assert!(desk.tell().is_empty());
}

#[test]
fn what_did_not_work_is_said_and_changes_nothing() {
    let mut desk = Desk::new();
    let id = "server.github";
    let review = desk.shelf.review(id, "remote").unwrap();
    let orders = desk.shelf.turn_on(&review, Some("token"), By::Owner);
    let [Order::Job(job)] = &orders.unwrap()[..] else {
        panic!("one job");
    };
    let failed = Report::Failed {
        job: job.clone(),
        why: "The key was refused".into(),
    };
    assert_eq!(desk.shelf.hear(&failed), None);
    assert_eq!(desk.shelf.failed(id), Some("The key was refused"));
    assert!(desk.shelf.loading(id).is_none() && desk.shelf.have(id).is_none());
    // Trying again starts over.
    let review = desk.shelf.review(id, "remote").unwrap();
    desk.shelf
        .turn_on(&review, Some("token"), By::Owner)
        .unwrap();
    assert_eq!(desk.shelf.failed(id), None);
    let orders = desk.shelf.cancel(id);
    assert!(matches!(&orders[..], [Order::Job(Job::LeaveItem { item })] if item == id));
    assert!(desk.shelf.cancel(id).is_empty());
}

#[test]
fn a_skill_that_comes_along_is_turned_on_and_written_again() {
    let mut desk = Desk::new();
    let id = "skill.review-changes";
    let item = desk.shelf.find(id).unwrap().clone();
    // Nothing is downloaded, so the first thing to do is to turn it on.
    assert_eq!(
        desk.shelf.stands_in_list(&item, ""),
        Stand::Does(Act::TurnOn)
    );
    desk.turn_on(id, "folder", None);
    assert!(desk.shelf.is_on(id));

    // Somebody deleted its files.
    desk.added.items[0].on = false;
    desk.added.items[0].problem = Some(AddedProblem::Missing);
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    let (_, fix) = desk.shelf.stuck(&item).unwrap();
    assert!(matches!(fix, Some(Fix::Get)));
    let orders = desk.shelf.get(id, "folder", By::Owner).unwrap();
    assert!(matches!(
        &orders[..],
        [Order::Job(Job::PutItem { on: false, .. })]
    ));
}

#[test]
fn an_update_that_reaches_more_waits_for_its_review() {
    let mut desk = Desk::new();
    let id = "skill.frontend-design";
    let get = desk.shelf.get(id, "folder", By::Owner).unwrap();
    desk.act(get);
    assert!(!desk.shelf.is_on(id) && desk.shelf.have(id).is_some());
    desk.turn_on(id, "folder", None);
    assert!(desk.shelf.updates().is_empty());

    // An older version with the same access.
    desk.added.items[0].item.version = "1234567".into();
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    assert_eq!(desk.shelf.updates().len(), 1);
    assert!(desk.shelf.is_plain_update(id));
    let orders = desk.shelf.update(id, None, By::Owner).unwrap();
    // The old one works until the new one is here.
    assert!(desk.shelf.is_on(id));
    desk.act(orders);
    assert!(desk.shelf.updates().is_empty() && desk.shelf.is_on(id));

    // One that could do less.
    desk.added.items[0].item.version = "1234567".into();
    desk.added.items[0].item.agreed.clear();
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    assert!(!desk.shelf.is_plain_update(id));
    assert_eq!(desk.shelf.update(id, None, By::Owner), Err(Refused::Access));
    let review = desk.shelf.update_review(id).unwrap();
    assert_eq!(review.compared.new.len(), 1);
    let orders = desk.shelf.update(id, Some(&review), By::Owner).unwrap();
    desk.act(orders);
    assert!(desk.shelf.updates().is_empty());
}

#[test]
fn models_and_their_engine_are_what_is_on_this_computer() {
    let mut desk = Desk::new();
    let id = "model.qwen3.5-4b";
    let orders = desk.shelf.get(id, "Q4_K_M", By::Owner).unwrap();
    // It brings what runs it.
    let jobs = desk.act(orders);
    assert!(
        matches!(&jobs[..], [Job::GetEngine, Job::GetModel { file, .. }]
        if file == "Qwen3.5-4B-Q4_K_M.gguf")
    );
    desk.shelf.hear(&Report::Coming {
        item: id.into(),
        step: Step::Downloading,
        done: 500,
        total: 1_000,
    });
    assert_eq!(desk.shelf.loading(id).unwrap().part(), Some(0.5));
    assert!(desk.shelf.have(ENGINE).is_none());

    desk.engine(Some("b12650"), &["Qwen3.5-4B-Q4_K_M.gguf", "mine.gguf"]);
    let done = desk.shelf.hear(&Report::Done(jobs[1].clone()));
    assert_eq!(done.as_deref(), Some("Qwen3.5 4B is ready"));
    assert!(desk.shelf.have(ENGINE).unwrap().update.is_none());
    assert_eq!(desk.shelf.have(id).unwrap().variant, "Q4_K_M");
    let mine = desk.shelf.find("file.mine.gguf").unwrap();
    assert_eq!((mine.name.as_ref(), mine.own), ("mine", true));

    // Another size stands beside the first, and a newer engine is offered.
    desk.engine(
        Some("b9000"),
        &["Qwen3.5-4B-Q4_K_M.gguf", "Qwen3.5-4B-Q3_K_M.gguf"],
    );
    let have = desk.shelf.have(id).unwrap();
    assert_eq!((have.variant.as_ref(), have.ready.len()), ("Q3_K_M", 2));
    assert!(desk.shelf.have(ENGINE).unwrap().update.is_some());
    assert!(desk.shelf.find("file.mine.gguf").is_none());
    assert!(desk.shelf.is_plain_update(ENGINE));

    let orders = desk.shelf.remove(id, "Q3_K_M", By::Owner).unwrap();
    assert!(
        matches!(&orders[..], [Order::Job(Job::DeleteModel { name })]
        if name == "Qwen3.5-4B-Q3_K_M.gguf")
    );
    desk.engine(None, &[]);
    assert!(desk.shelf.have(id).is_none() && desk.shelf.have(ENGINE).is_none());
}

#[test]
fn a_model_comes_with_what_reads_pictures_unless_the_owner_wants_text_only() {
    let mut desk = Desk::new();
    let (id, size, file) = ("model.qwen3.5-4b", "Q4_K_M", "Qwen3.5-4B-Q4_K_M.gguf");
    let of = |desk: &Desk| {
        let item = desk.shelf.find(id).unwrap();
        let variant = item.variant(size).unwrap();
        (
            desk.shelf.reads_pictures(item, variant),
            desk.shelf.size(item, variant).unwrap() - variant.bytes.unwrap(),
        )
    };
    let part = 672_423_616;
    assert_eq!(of(&desk), (Some(true), part));

    // The choice is kept until it is fetched.
    let set = |desk: &mut Desk, on| desk.shelf.set_pictures(id, size, on, By::Owner);
    assert_eq!(set(&mut desk, false), Ok(Vec::new()));
    assert_eq!(of(&desk), (Some(false), 0));
    let asks = |orders: &[Order]| match orders.last() {
        Some(Order::Job(Job::GetModel { pictures, .. })) => pictures.clone(),
        other => panic!("{other:?}"),
    };
    let orders = desk.shelf.get(id, size, By::Owner).unwrap();
    assert_eq!(asks(&orders), None);
    desk.engine(Some("b12650"), &[file]);
    desk.act(orders);
    assert_eq!(of(&desk), (Some(false), 0));

    // One that is here gets the missing file, and only that is new.
    let orders = set(&mut desk, true).unwrap();
    assert_eq!(asks(&orders).unwrap().len(), 64);
    desk.act(orders);
    desk.models(&[(file, Some(part))]);
    assert_eq!(of(&desk), (Some(true), part));
    assert_eq!(set(&mut desk, true), Ok(Vec::new()));
    let orders = set(&mut desk, false).unwrap();
    assert!(matches!(
        &orders[..],
        [Order::Job(Job::LeavePictures { file: left, .. })] if left == file
    ));
    assert_eq!(
        desk.shelf.set_pictures(id, size, true, By::Agent),
        Err(Refused::Owner)
    );
    // Nothing to choose where the model reads text only.
    let coder = "model.qwen3-coder-next";
    let refused = desk.shelf.set_pictures(coder, "Q4_K_M", true, By::Owner);
    assert_eq!(refused, Err(Refused::Unknown));

    // A file nobody describes says it by what lies beside it.
    desk.models(&[("mine.gguf", Some(7)), ("other.gguf", None)]);
    for (name, reads) in [("mine", true), ("other", false)] {
        let item = desk.shelf.find(&format!("file.{name}.gguf")).unwrap();
        assert_eq!(desk.shelf.reads_pictures(item, item.best()), Some(reads));
        assert!(desk.shelf.picture_choice(item, item.best()).is_none());
    }
}

#[test]
fn the_last_word_of_what_was_stopped_is_not_heard() {
    let mut desk = Desk::new();
    let id = "model.qwen3.5-4b";
    let get = |desk: &mut Desk| {
        let orders = desk.shelf.get(id, "Q4_K_M", By::Owner).unwrap();
        desk.act(orders).pop().unwrap()
    };
    desk.engine(Some("b12650"), &[]);
    let first = get(&mut desk);
    let stop = desk.shelf.cancel(id);
    assert!(matches!(&stop[..], [Order::Job(Job::LeaveItem { item })] if item == id));
    assert!(desk.shelf.loading(id).is_none() && desk.shelf.cancel(id).is_empty());
    // It is started again before the first one has ended.
    let second = get(&mut desk);
    let stopped = |job: &Job| Report::Failed {
        job: job.clone(),
        why: "Stopped.".into(),
    };
    assert_eq!(desk.shelf.hear(&stopped(&first)), None);
    assert!(desk.shelf.loading(id).is_some() && desk.shelf.failed(id).is_none());
    // The second one ended before it was stopped, and that is not said either.
    desk.shelf.cancel(id);
    assert_eq!(desk.shelf.hear(&Report::Done(second)), None);
    // From then on every end is heard again.
    let third = get(&mut desk);
    desk.shelf.hear(&stopped(&third));
    assert_eq!(desk.shelf.failed(id), Some("Stopped."));
}

#[test]
fn the_model_that_runs_is_known() {
    let mut desk = Desk::new();
    desk.engine(Some("b12650"), &["Qwen3.5-4B-Q4_K_M.gguf"]);
    assert!(!desk.shelf.is_running("Qwen3.5-4B-Q4_K_M.gguf"));
    desk.shelf.hear(&Report::Engine(Engine {
        version: Some("b12650".into()),
        running: Some("Qwen3.5-4B-Q4_K_M.gguf".into()),
        ..Engine::default()
    }));
    assert!(desk.shelf.is_running("Qwen3.5-4B-Q4_K_M.gguf"));
    assert!(!desk.shelf.is_running("other.gguf"));
}

#[test]
fn only_what_works_on_this_system_is_offered() {
    let all = catalog();
    let offered = offered();
    let programs = |items: &[Item]| {
        let variants = items.iter().flat_map(|item| &item.variants);
        variants
            .filter(|one| matches!(one.run, Run::Node { .. } | Run::Program(_)))
            .count()
    };
    assert!(programs(&all) > 0);
    assert_eq!(programs(&offered) > 0, PROGRAMS);
    let has = |id: &str| offered.iter().any(|item| item.id == id);
    assert_eq!(has(ENGINE), cfg!(windows));
    assert_eq!(has("model.qwen3.5-4b"), cfg!(windows));
    assert_eq!(has(CODE_CAPABILITY), PROGRAMS);
    assert!(has("server.context7") && has("module.web-search") && has("theme.gruvbox"));
    assert!(offered.iter().all(|item| !item.variants.is_empty()));
}

#[test]
fn how_a_model_fits_is_that_of_this_computer() {
    let mut desk = Desk::new();
    let engine = Engine {
        fits: BTreeMap::from([("Qwen3.5-9B-Q4_K_M.gguf".to_owned(), Fit::TooLarge)]),
        ..Engine::default()
    };
    desk.shelf.hear(&Report::Engine(engine));
    let item = desk.shelf.find("model.qwen3.5-9b").unwrap();
    assert_eq!(item.variant("Q4_K_M").unwrap().fits, Some(Fits::TooLarge));
    assert_eq!(item.best().id, "Q3_K_M");
    let get = desk.shelf.get("model.qwen3.5-9b", "Q4_K_M", By::Owner);
    assert_eq!(get, Err(Refused::Unknown));
}

#[test]
fn what_a_project_could_use_is_suggested_until_it_is_here() {
    let mut desk = Desk::new();
    assert!(desk.shelf.suggested().is_empty());
    desk.added.signs = vec![Sign::GitHub];
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    assert_eq!(desk.shelf.suggested()[0].name, "GitHub");
    desk.turn_on("server.github", "remote", Some("token"));
    assert!(desk.shelf.suggested().is_empty());
}

#[test]
fn an_own_server_is_added_off_and_goes_whole() {
    let mut desk = Desk::new();
    let add = |desk: &mut Desk, name: &str, at: &str, key| {
        let added = desk.shelf.add_server(name, at, key, By::Owner);
        added.map(|(_, orders)| orders)
    };
    for at in [
        "http://example.com/mcp",
        "https://user:pass@example.com",
        "https://",
        "ftp://example.com",
        "",
        "a\nb",
    ] {
        let refused = add(&mut desk, "Mine", at, None);
        assert_eq!(refused, Err(Refused::Address), "{at:?}");
    }
    let taken = add(&mut desk, "GitHub", "https://example.com", None);
    assert_eq!(taken, Err(Refused::Name));
    let program = r"C:\tools\x.exe";
    if !PROGRAMS {
        let refused = add(&mut desk, "Tool", program, None);
        assert_eq!(refused, Err(Refused::Address));
    }
    for name in ["", "my key", "lower", "1X"] {
        let refused = add(&mut desk, "Tool", program, Some((name, "k")));
        let why = if PROGRAMS {
            Refused::Key
        } else {
            Refused::Address
        };
        assert_eq!(refused, Err(why), "{name}");
    }
    let (id, orders) = desk
        .shelf
        .add_server("build bot", "http://localhost:8080/mcp", None, By::Owner)
        .unwrap();
    assert_eq!(desk.shelf.loading(&id).unwrap().step, Step::Adding);
    desk.act(orders);
    assert!(!desk.shelf.is_on(&id) && desk.shelf.have(&id).is_some());
    let review = desk.shelf.review(&id, "own").unwrap();
    assert_eq!(review.access[0].what, "localhost:8080");
    assert_eq!(desk.shelf.find(&id).unwrap().mark, "Bu");
    desk.turn_on(&id, "own", None);

    // A window that starts later knows it from what is stored.
    let mut later = Desk::new();
    later.shelf.hear(&Report::Added(desk.added.clone()));
    let item = later.shelf.find(&id).unwrap();
    assert_eq!(item, desk.shelf.find(&id).unwrap());
    assert!(later.shelf.is_on(&id) && later.shelf.updates().is_empty());

    let orders = desk.shelf.remove(&id, "own", By::Owner).unwrap();
    desk.act(orders);
    assert!(desk.shelf.find(&id).is_none());

    if !PROGRAMS {
        return;
    }
    // A program with a key is told it by name.
    let key = Some(("API_KEY", "secret"));
    let orders = add(&mut desk, "Tool", r"C:\tools\x.exe --quiet", key).unwrap();
    desk.act(orders);
    let mut later = Desk::new();
    later.shelf.hear(&Report::Added(desk.added.clone()));
    let id = "own.server.tool";
    assert_eq!(later.shelf.find(id), desk.shelf.find(id));
    assert!(later.shelf.is_answered(id, "own"));
}

#[test]
fn a_skill_of_the_project_is_listed_and_not_ours_to_delete() {
    let mut desk = Desk::new();
    let (id, _) = desk
        .shelf
        .add_skill("A:\\skills\\release notes\\", By::Owner)
        .unwrap();
    let skill = desk.shelf.find(&id).unwrap();
    assert_eq!(skill.name, "release notes");
    let refused = desk.shelf.add_skill("notes", By::Owner);
    assert_eq!(refused.unwrap_err(), Refused::Address);

    desk.added.skills.push(crate::jobs::ProjectSkill {
        name: "Checks".into(),
        about: "How this project is checked".into(),
    });
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    let id = "project.skill.checks";
    let have = desk.shelf.have(id).unwrap();
    assert!(!have.on && have.of_project && !desk.shelf.can_remove(id));
    assert_eq!(desk.shelf.here(Kind::Skill).len(), 2);
    let jobs = desk.turn_on(id, "own", None);
    assert!(matches!(&jobs[..], [Job::PutItem { on: true, .. }]));
    // Added now, so it is no longer among those nobody agreed to.
    desk.added.skills.clear();
    desk.shelf.hear(&Report::Added(desk.added.clone()));
    assert!(desk.shelf.is_on(id));
}

#[test]
fn hugging_face_is_asked_and_what_it_lists_can_be_had() {
    let mut desk = Desk::new();
    let ask = desk.shelf.ask_hub(" devstral ");
    assert!(matches!(&ask[..], [Order::Job(Job::FindModels { text })] if text == "devstral"));
    assert!(desk.shelf.hub().unwrap().found.is_none());
    let found = |repo: &str| FoundModel {
        repo: repo.into(),
        license: "apache-2.0".into(),
        gated: false,
        pictures: repo.contains("Devstral").then_some(true),
    };
    let models = vec![
        found("unsloth/Devstral-Small-2-GGUF"),
        found("unsloth/Qwen3.5-4B-GGUF"),
    ];
    // An answer to an older question is dropped.
    desk.shelf.hear(&Report::Found {
        text: "dev".into(),
        models: models.clone(),
    });
    assert!(desk.shelf.hub().unwrap().found.is_none());
    desk.shelf.hear(&Report::Found {
        text: "devstral".into(),
        models,
    });
    let ids = desk.shelf.hub().unwrap().found.clone().unwrap().unwrap();
    // One that is in the list is that one.
    assert_eq!(ids[1], "model.qwen3.5-4b");
    let id = ids[0].clone();
    assert_eq!(desk.shelf.find(&id).unwrap().name, "Devstral-Small-2");
    assert!(desk.shelf.search("devstral", None).is_empty());
    let item = desk.shelf.find(&id).unwrap();
    let reads = desk.shelf.reads_pictures(item, item.best());
    assert_eq!(reads, Some(true));

    let look = desk.shelf.look_at(&id);
    assert!(matches!(&look[..], [Order::Job(Job::LookAtModel { .. })]));
    desk.shelf.hear(&Report::Model(ModelFacts {
        repo: "unsloth/Devstral-Small-2-GGUF".into(),
        license: "Apache-2.0".into(),
        files: vec![ModelFile {
            name: "Q4_K_M".into(),
            file: "Devstral-Q4_K_M.gguf".into(),
            bytes: 14_000,
            sha256: "0".repeat(64),
            fit: Fit::Shared,
            pictures: None,
        }],
    }));
    let item = desk.shelf.find(&id).unwrap();
    // Its files say more than the kind of model its page names.
    let reads = desk.shelf.reads_pictures(item, item.best());
    assert_eq!(reads, Some(false));
    assert!(desk.shelf.look_at(&id).is_empty(), "it was read");
    let orders = desk.shelf.get(&id, "Q4_K_M", By::Owner).unwrap();
    assert_eq!(orders.len(), 2);
    desk.engine(Some("b12650"), &["Devstral-Q4_K_M.gguf"]);
    assert!(desk.shelf.have(&id).is_some());
    assert_eq!(desk.shelf.search("devstral", None).len(), 1);

    desk.shelf.ask_hub("x");
    desk.shelf.hear(&Report::Failed {
        job: Job::FindModels { text: "x".into() },
        why: "No connection".into(),
    });
    let found = desk.shelf.hub().unwrap().found.clone();
    assert_eq!(found, Some(Err("No connection".into())));
}

#[test]
fn a_theme_is_always_there() {
    let shelf = shelf();
    assert_eq!(
        shelf.here(Kind::Theme).len(),
        crate::settings::themes().count()
    );
    assert!(!shelf.can_remove("theme.nord"));
}

#[test]
fn what_was_agreed_to_is_kept_in_the_same_words_in_every_language() {
    use crate::say::{speak_here, Language};
    let all: Vec<Vec<Entry>> = catalog()
        .iter()
        .flat_map(|item| item.variants.iter().map(|variant| variant.access.clone()))
        .collect();
    speak_here(Some(Language::English));
    let english: Vec<_> = all.iter().map(|access| agreed_to(access)).collect();
    for language in Language::ALL {
        speak_here(Some(language));
        for (access, kept) in all.iter().zip(&english) {
            assert_eq!(&agreed_to(access), kept);
            let read: Vec<_> = kept.iter().filter_map(shelf::entry_of).collect();
            assert_eq!(&read, access, "{}", language.tag());
        }
    }
    speak_here(None);
}
