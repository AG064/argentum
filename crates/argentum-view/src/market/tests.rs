// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    modules::{DESKTOP_CAPABILITY, FIRST_PARTY_MODULES},
    Capability, UiPatch, UiPreferences,
};

use super::*;

fn shelf() -> Shelf {
    Shelf::new(catalog())
}

fn turn_on(shelf: &mut Shelf, id: &str, variant: &str) {
    let review = shelf.review(id, variant).unwrap();
    shelf.turn_on(&review, true, By::Owner).unwrap();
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
        assert_eq!(item.colors.is_some(), item.kind == Kind::Theme, "{id}");
        assert_eq!(item.choice.is_empty(), item.variants.len() == 1, "{id}");
        for one in &item.variants {
            // What runs says what it reaches. What is downloaded can be checked.
            assert_eq!(item.kind.has_switch(), !one.access.is_empty(), "{id}");
            assert_eq!(item.kind == Kind::Model, one.fits.is_some(), "{id}");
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
            assert_eq!(tools, theirs, "{}", module.id);
        }
    }
}

#[test]
fn a_theme_can_be_read_and_used() {
    for item in catalog() {
        let Some([background, text, accent]) = item.colors else {
            continue;
        };
        let colors = crate::palette::theme(background, text, accent);
        let patch = UiPatch {
            colors: colors
                .into_iter()
                .map(|(token, color)| (token, Some(color)))
                .collect(),
            ..UiPatch::default()
        };
        assert!(
            UiPreferences::default().with_patch(&patch).is_ok(),
            "{}",
            item.name
        );
    }
}

#[test]
fn what_is_downloaded_arrives_and_stays_off() {
    let mut shelf = shelf();
    let size = 10_060_420;
    shelf
        .get("server.github", "windows-x64", By::Owner)
        .unwrap();
    assert!(shelf.have("server.github").is_none());
    assert!(!shelf.arrived("server.github", 60_420));
    assert_eq!(shelf.loading("server.github").unwrap().done, 60_420);
    let review = shelf.review("server.github", "windows-x64").unwrap();
    assert_eq!(
        shelf.turn_on(&review, true, By::Owner),
        Err(Refused::NotHere)
    );
    assert!(shelf.arrived("server.github", size));
    assert!(shelf.loading("server.github").is_none());
    assert!(!shelf.is_on("server.github"));

    // One that was stopped leaves nothing.
    shelf.get("local-models", "vulkan-x64", By::Owner).unwrap();
    shelf.cancel("local-models");
    assert!(!shelf.arrived("local-models", size));
    assert!(shelf.have("local-models").is_none());
}

#[test]
fn nothing_is_on_before_its_access_was_read_and_its_key_is_there() {
    let mut shelf = shelf();
    let id = "module.web-search";
    let review = shelf.review(id, "tavily").unwrap();
    assert_eq!(review.compared.new.len(), review.access.len());
    assert_eq!(
        shelf.turn_on(&review, false, By::Owner),
        Err(Refused::Missing)
    );
    let mut other = review.clone();
    other.access.pop();
    assert_eq!(shelf.turn_on(&other, true, By::Owner), Err(Refused::Access));
    assert!(!shelf.is_on(id) && shelf.have(id).is_none());
    shelf.turn_on(&review, true, By::Owner).unwrap();
    assert!(shelf.is_on(id));

    // Off and on again asks nothing new.
    shelf.turn_off(id);
    assert!(shelf.is_agreed(id));
    // Another service is another thing to agree to, and its key is another key.
    assert!(shelf.review(id, "brave").unwrap().need.is_some());
    turn_on(&mut shelf, id, "brave");
    assert_eq!(shelf.have(id).unwrap().variant, "brave");
    assert!(shelf.is_answered(id, "tavily"));

    // Without its key it does not run.
    shelf.answer(id, "brave", false);
    assert!(!shelf.is_on(id) && !shelf.is_agreed(id));
}

#[test]
fn another_variant_waits_beside_the_one_that_runs() {
    let mut shelf = shelf();
    let id = "server.github";
    turn_on(&mut shelf, id, "remote");
    shelf.get(id, "windows-x64", By::Owner).unwrap();
    assert!(shelf.arrived(id, u64::MAX));
    assert!(shelf.is_on(id) && shelf.have(id).unwrap().variant == "remote");
    turn_on(&mut shelf, id, "windows-x64");
    let have = shelf.have(id).unwrap();
    assert!(have.on && have.variant == "windows-x64" && have.version == "2.4.2");

    // Another size of a model takes the place of the first.
    let id = "model.qwen3.5-4b";
    for size in ["Q3_K_M", "Q4_K_M"] {
        shelf.get(id, size, By::Owner).unwrap();
        assert!(shelf.arrived(id, u64::MAX));
        let have = shelf.have(id).unwrap();
        assert_eq!((have.variant.as_ref(), have.ready.len()), (size, 1));
    }
}

#[test]
fn the_agent_changes_nothing() {
    let mut shelf = shelf();
    let review = shelf.review("module.hooks", "built-in").unwrap();
    assert_eq!(shelf.turn_on(&review, true, By::Agent), Err(Refused::Owner));
    let get = shelf.get("theme.nord", "colors", By::Agent);
    assert_eq!(get, Err(Refused::Owner));
    let own = shelf.add_server("Mine", "https://example.com/mcp", By::Agent);
    assert_eq!(own, Err(Refused::Owner));
    turn_on(&mut shelf, "module.hooks", "built-in");
    assert_eq!(shelf.remove("module.hooks", By::Agent), Err(Refused::Owner));
    assert!(shelf.is_on("module.hooks"));
}

#[test]
fn a_server_brings_its_module_and_goes_with_it() {
    let mut shelf = shelf();
    let parent = EXTENSIONS;
    let review = shelf.review("server.context7", "remote").unwrap();
    assert_eq!(review.parent.as_deref(), Some("MCP servers and skills"));
    shelf.turn_on(&review, false, By::Owner).unwrap();
    assert!(shelf.is_on(parent) && shelf.is_on("server.context7"));
    assert_eq!(shelf.modules().collect::<Vec<_>>(), [parent]);
    assert_eq!(shelf.turn_off(parent), 1);
    assert!(!shelf.is_on("server.context7"));
    shelf.take_back();
    assert!(shelf.is_on(parent) && shelf.is_on("server.context7"));
    shelf.turn_off(parent);
    // On its own the module brings no server back.
    turn_on(&mut shelf, parent, "built-in");
    assert!(!shelf.is_on("server.context7"));
}

#[test]
fn an_update_that_reaches_more_waits_for_its_review() {
    let mut shelf = shelf();
    let id = "server.context7";
    turn_on(&mut shelf, id, "remote");
    let mut release = Release {
        version: "2".into(),
        bytes: None,
        access: shelf.have(id).unwrap().agreed.clone(),
    };
    shelf.offer(id, release.clone());
    assert!(shelf.is_plain_update(id));
    shelf.update(id, None, By::Owner).unwrap();
    assert_eq!(shelf.have(id).unwrap().version, "2");
    assert!(shelf.updates().is_empty());

    release.version = "3".into();
    let files = entry(Area::Files, "Reads this project", false);
    release.access.push(files.clone());
    release.access.retain(|entry| entry.area != Area::Sends);
    shelf.offer(id, release);
    assert_eq!(shelf.update(id, None, By::Owner), Err(Refused::Access));
    assert!(shelf.is_on(id) && shelf.have(id).unwrap().version == "2");
    let review = shelf.update_review(id).unwrap();
    assert_eq!(review.compared.new, [files]);
    assert_eq!(review.compared.gone.len(), 1);
    shelf.update(id, Some(&review), By::Owner).unwrap();
    let have = shelf.have(id).unwrap();
    assert!(have.on && have.version == "3" && have.agreed == review.access);
}

#[test]
fn the_old_version_works_until_the_new_one_is_here() {
    let mut shelf = shelf();
    let id = "local-models";
    shelf.get(id, "vulkan-x64", By::Owner).unwrap();
    shelf.arrived(id, u64::MAX);
    turn_on(&mut shelf, id, "vulkan-x64");
    let access = shelf.have(id).unwrap().agreed.clone();
    let release = |version: &'static str| Release {
        version: version.into(),
        bytes: Some(100),
        access: access.clone(),
    };
    shelf.offer(id, release("b2"));
    shelf.update(id, None, By::Owner).unwrap();
    assert!(!shelf.arrived(id, 50));
    let have = shelf.have(id).unwrap();
    assert!(have.on && have.version == "b12650" && have.update.is_some());
    // A newer one that turns up meanwhile is not taken for the one that was read.
    shelf.offer(id, release("b3"));
    assert!(shelf.arrived(id, 50));
    let have = shelf.have(id).unwrap();
    assert!(have.on && have.version == "b2");
    assert_eq!(have.update.as_ref().unwrap().version, "b3");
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
    assert_eq!(names("dark", Some(Kind::Theme)).len(), 6);
    assert!(names("zzz", None).is_empty());
    assert!(names("", None).is_empty());
}

#[test]
fn what_a_project_could_use_is_suggested_until_it_is_here() {
    let mut shelf = shelf();
    let signs = [Sign::GitHub];
    assert_eq!(shelf.suggested(&signs)[0].name, "GitHub");
    turn_on(&mut shelf, "server.github", "remote");
    assert!(shelf.suggested(&signs).is_empty());
}

#[test]
fn an_own_server_is_added_off_and_goes_whole() {
    let mut shelf = shelf();
    let refused = |shelf: &mut Shelf, name: &str, at: &str| shelf.add_server(name, at, By::Owner);
    for at in [
        "http://example.com/mcp",
        "https://user:pass@example.com",
        "https://",
        "ftp://example.com",
        "",
        "a\nb",
    ] {
        assert_eq!(
            refused(&mut shelf, "Mine", at),
            Err(Refused::Address),
            "{at:?}"
        );
    }
    assert_eq!(
        refused(&mut shelf, "GitHub", "https://example.com"),
        Err(Refused::Name)
    );
    let id = shelf
        .add_server("build bot", "http://localhost:8080/mcp", By::Owner)
        .unwrap();
    assert!(!shelf.is_on(&id));
    let review = shelf.review(&id, "own").unwrap();
    assert_eq!(review.access[0].what, "localhost:8080");
    assert_eq!(shelf.find(&id).unwrap().mark, "Bu");
    shelf.turn_on(&review, false, By::Owner).unwrap();
    shelf.remove(&id, By::Owner).unwrap();
    assert!(shelf.find(&id).is_none());

    let skill = shelf.add_skill("A:\\skills\\release notes\\", By::Owner);
    let skill = shelf.find(&skill.unwrap()).unwrap();
    assert_eq!(
        (skill.name.as_ref(), skill.kind),
        ("release notes", Kind::Skill)
    );
    assert_eq!(
        shelf.clone().add_skill("notes", By::Owner),
        Err(Refused::Address)
    );
}

#[test]
fn removing_forgets_the_key_and_the_yes() {
    let mut shelf = shelf();
    let id = "server.github";
    turn_on(&mut shelf, id, "remote");
    shelf.remove(id, By::Owner).unwrap();
    assert!(!shelf.is_answered(id, "remote"));
    assert!(shelf.review(id, "remote").unwrap().need.is_some());
    assert!(shelf.find(id).is_some());
    shelf.take_back();
    assert!(shelf.is_on(id) && shelf.is_answered(id, "remote"));
}

#[test]
fn what_another_site_lists_shows_only_there_until_it_is_here() {
    let mut shelf = shelf();
    let mut other = shelf.find("model.qwen3.5-4b").unwrap().clone();
    other.id = "found.devstral".into();
    other.name = "Devstral Small 2".into();
    other.found = true;
    shelf.list(vec![other.clone(), other]);
    assert!(shelf.search("devstral", None).is_empty());
    shelf.get("found.devstral", "Q4_K_M", By::Owner).unwrap();
    shelf.arrived("found.devstral", u64::MAX);
    assert_eq!(shelf.search("devstral", None).len(), 1);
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
    let database = need("server.postgres", "pypi");
    assert!(database.accepts("postgres://localhost/shop"));
    assert!(!database.accepts("postgres://") && !database.accepts("shop"));
    let key = need("module.web-search", "brave");
    assert!(key.accepts("anything") && !key.accepts("two words") && !key.accepts(" "));
}

#[test]
fn undo_brings_back_only_what_that_change_took() {
    let mut shelf = shelf();
    for (id, variant) in [
        ("module.hooks", "built-in"),
        ("server.context7", "remote"),
        ("skill.frontend-design", "own"),
    ] {
        let variant = shelf.find(id).unwrap().variant(variant).map_or_else(
            || shelf.find(id).unwrap().best().id.clone(),
            |one| one.id.clone(),
        );
        shelf.get(id, &variant, By::Owner).unwrap();
        shelf.arrived(id, u64::MAX);
        turn_on(&mut shelf, id, &variant);
    }
    // Another module went off after it: that one stays off.
    assert_eq!(shelf.turn_off(EXTENSIONS), 2);
    shelf.turn_off("module.hooks");
    assert!(shelf.can_take_back());
    shelf.take_back();
    assert!(shelf.is_on("server.context7") && shelf.is_on("skill.frontend-design"));
    assert!(!shelf.is_on("module.hooks") && !shelf.can_take_back());

    // One of its own was changed after it: nothing comes back.
    shelf.turn_off(EXTENSIONS);
    shelf.remove("server.context7", By::Owner).unwrap();
    shelf.take_back();
    assert!(!shelf.is_on(EXTENSIONS) && !shelf.is_on("server.context7"));
    assert!(!shelf.is_on("skill.frontend-design"));

    // Removed, and then its module went off: it does not come back without it.
    turn_on(&mut shelf, EXTENSIONS, "built-in");
    turn_on(&mut shelf, "server.context7", "remote");
    shelf.remove("server.context7", By::Owner).unwrap();
    shelf.turn_off(EXTENSIONS);
    assert!(!shelf.can_take_back());
    shelf.take_back();
    assert!(shelf.have("server.context7").is_none());
}
