// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace under a pointer and a keyboard.

use argentum_view::settings::Place;

use super::Desk;

impl Desk {
    fn on(&mut self, id: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.shelf().read(cx).is_on(id))
    }

    fn here(&mut self, id: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.shelf().read(cx).have(id).is_some())
    }

    fn arrive(&mut self) {
        self.shell(|shell, _, cx| {
            shell
                .market()
                .clone()
                .update(cx, |market, cx| market.finish_loading(cx));
        });
    }

    /// The model the next message goes to.
    fn chosen(&mut self) -> String {
        self.shell(|shell, _, _| shell.desk().model_name().unwrap_or_default())
    }

    fn accent(&mut self) -> gpui::Hsla {
        self.look().accent
    }

    /// Presses a key on what has the keyboard, and lets it go.
    fn tap(&mut self, key: &'static str) {
        let keystroke = gpui::Keystroke::parse(key).expect("a key");
        self.event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        self.event(gpui::KeyUpEvent { keystroke });
    }

    pub(super) fn sees(&self, name: &str) -> bool {
        self.spot(name).is_some()
    }
}

#[test]
fn it_opens_beside_the_chats_and_goes_back_step_by_step() {
    let mut desk = Desk::new();
    let there = |desk: &mut Desk| desk.shell(|shell, _, _| shell.is_in_market());
    desk.click("Marketplace");
    assert!(there(&mut desk));
    // The sidebar stays.
    assert!(desk.sees("Release checklist"));
    desk.click("Themes");
    assert!(desk.sees("Dracula") && !desk.sees("GitHub"));
    desk.click("Dracula");
    assert!(desk.sees("Back to Marketplace") && !desk.sees("Nord"));
    desk.keys("escape");
    assert!(desk.sees("Nord"));
    desk.keys("escape");
    assert!(desk.sees("GitHub"));
    desk.keys("escape");
    assert!(!there(&mut desk));
    desk.types("hello");
    assert_eq!(desk.written(), "hello");

    desk.click("Marketplace");
    desk.click("Release checklist");
    assert!(!there(&mut desk));
}

#[test]
fn nothing_is_on_before_its_access_was_read() {
    let mut desk = Desk::new();
    let id = "desktop.control";
    desk.click("Marketplace");
    desk.click("Turn on Computer use");
    assert!(desk.sees("Turn on Computer use?") && !desk.on(id));
    desk.keys("escape");
    assert!(!desk.sees("Turn on Computer use?") && !desk.on(id));

    desk.click("Turn on Computer use");
    // The keyboard is on Cancel, so Enter turns nothing on.
    desk.tap("enter");
    assert!(!desk.on(id) && !desk.sees("Turn on Computer use?"));
    desk.click("Turn on Computer use");
    desk.click("Turn on");
    assert!(desk.on(id));

    // What was read once is not asked again.
    desk.click("Computer use");
    desk.click("Turn Computer use off");
    assert!(!desk.on(id));
    desk.click("Turn on");
    assert!(desk.on(id) && !desk.sees("Turn on Computer use?"));
}

#[test]
fn tab_stays_inside_a_question() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.click("Turn on GitHub");
    let inside = |desk: &mut Desk| {
        desk.shell(|shell, window, cx| shell.market().read(cx).asks_with_the_keyboard(window, cx))
    };
    assert!(inside(&mut desk));
    for keys in ["tab", "shift-tab"] {
        for _ in 0..7 {
            desk.keys(keys);
            assert!(inside(&mut desk), "{keys}");
        }
    }
    desk.keys("escape");
    assert!(!inside(&mut desk));
}

#[test]
fn a_key_is_needed_and_never_shown() {
    let mut desk = Desk::new();
    let id = "server.github";
    desk.click("Marketplace");
    desk.click("Turn on GitHub");
    desk.keys("enter");
    assert!(desk.sees("Enter the GitHub token") && !desk.on(id));
    desk.types("ghp_secret");
    assert!(!desk.sees("Enter the GitHub token"));
    desk.keys("enter");
    assert!(desk.on(id));

    desk.click("GitHub");
    assert!(desk.sees("Replace"));
    let seen = crate::kit::SPOTS.with_borrow(|spots| {
        let mut names = spots.iter().map(|(name, _)| name.to_string());
        names.any(|name| name.contains("ghp_"))
    });
    assert!(!seen);

    desk.click("Remove the GitHub token");
    assert!(!desk.on(id), "it cannot run without it");
    desk.click("Turn GitHub on");
    assert!(desk.sees("Turn on GitHub?"), "and asks for it again");
}

#[test]
fn a_search_server_is_the_one_in_the_settings() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.click("Web search");
    desk.click("Brave Search");
    desk.click("Switch");
    desk.types("key");
    desk.keys("enter");
    let service = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            let shelf = shell.shelf().read(cx);
            shelf.have("module.web-search").unwrap().variant.to_string()
        })
    };
    assert_eq!(service(&mut desk), "brave");
    desk.click("SearXNG");
    desk.click("Switch");
    // Another service is read again. Its address was typed before.
    desk.click("Turn on");
    assert_eq!(service(&mut desk), "searxng");

    desk.shell(|shell, _, cx| {
        shell.settings().clone().update(cx, |settings, cx| {
            settings.set_search_address(String::new(), cx)
        });
    });
    assert!(!desk.on("module.web-search"), "it has nothing to ask");
    desk.click("Turn on");
    for wrong in ["enter", "h t t p : / / a . b enter"] {
        desk.keys(wrong);
        assert!(desk.sees("Turn on Web search?"), "{wrong}");
    }
    desk.keys("ctrl-a");
    desk.types("https://find.example.com");
    desk.keys("enter");
    assert!(desk.on("module.web-search"));
    let address = desk.setting("web.search-address");
    assert_eq!(address.word(), "https://find.example.com");
}

#[test]
fn an_update_that_reaches_more_is_read_first() {
    let mut desk = Desk::new();
    let version = |desk: &mut Desk, id: &'static str| {
        desk.shell(|shell, _, cx| shell.shelf().read(cx).have(id).unwrap().version.to_string())
    };
    let (plain, more) = ("skill.frontend-design", "skill.webapp-testing");
    let old = version(&mut desk, plain);
    desk.click("Marketplace");
    desk.click("Installed, 2 updates");
    desk.click("Update Frontend design");
    assert_eq!(version(&mut desk, plain), old, "it is still coming");
    desk.arrive();
    assert_ne!(version(&mut desk, plain), old);

    desk.click("Review Web app testing");
    assert!(desk.sees("Update Web app testing?"));
    desk.click("Not now");
    assert_eq!(version(&mut desk, more), old);
    assert!(desk.on(more), "the old one goes on");
    desk.click("Review Web app testing");
    desk.click("Update");
    desk.arrive();
    assert_ne!(version(&mut desk, more), old);
    assert!(desk.on(more) && desk.sees("Installed"));
}

#[test]
fn what_is_removed_from_it_comes_back() {
    let mut desk = Desk::new();
    let id = "server.context7";
    desk.click("Marketplace");
    desk.click("Context7");
    desk.click("Remove Context7");
    assert!(!desk.here(id));
    desk.click("Undo");
    assert!(desk.on(id));
}

#[test]
fn a_theme_is_used_taken_back_and_kept_when_it_is_removed() {
    let mut desk = Desk::new();
    let first = desk.accent();
    desk.click("Marketplace");
    desk.click("Themes");
    desk.click("Use Gruvbox");
    let worn = desk.accent();
    assert!(worn != first && !desk.sees("Use Gruvbox"));
    desk.click("Undo");
    assert_eq!(desk.accent(), first);

    desk.click("Use Gruvbox");
    desk.page(Place::Appearance);
    assert!(desk.sees("Gruvbox") && !desk.sees("Yours"));
    desk.click("More themes");
    desk.click("Gruvbox");
    desk.click("Remove Gruvbox");
    assert_eq!(desk.accent(), worn, "nothing changes under the reader");
    desk.page(Place::Appearance);
    assert!(desk.sees("Yours") && !desk.sees("Gruvbox"));
}

#[test]
fn a_model_comes_and_chats_and_no_other_takes_its_place() {
    let mut desk = Desk::new();
    let id = "model.qwen3.5-9b";
    desk.click("Marketplace");
    desk.click("Models");
    desk.click("Get Qwen3.5 9B");
    assert!(desk.sees("Downloading Qwen3.5 9B") && !desk.here(id));
    desk.click("Cancel Qwen3.5 9B");
    assert!(desk.sees("Get Qwen3.5 9B"));
    desk.click("Get Qwen3.5 9B");
    desk.arrive();
    assert!(desk.here(id));
    desk.click("Qwen3.5 9B");
    // Two buttons have this name: one in the sidebar and one here.
    desk.shell(|shell, window, cx| {
        shell
            .market()
            .clone()
            .update(cx, |market, cx| market.chat_with(id, window, cx))
    });
    assert_eq!(desk.chosen(), "Qwen3.5 9B");
    assert!(!desk.shell(|shell, _, _| shell.is_in_market()));

    // Without what runs it, nothing is sent to someone else.
    desk.click("Marketplace");
    desk.click("Installed, 2 updates");
    desk.click("Turn Local models off");
    desk.keys("escape");
    desk.types("hello");
    desk.keys("enter");
    assert_eq!(desk.written(), "hello");
    assert_eq!(desk.chosen(), "");
    assert!(desk.sees("Claude Opus 5.6"), "the choice is open");
    desk.click("Claude Opus 5.6");
    desk.keys("escape");
    desk.shell(|shell, window, cx| {
        let field = gpui::Focusable::focus_handle(shell.field().read(cx), cx);
        window.focus(&field, cx);
    });
    desk.keys("enter");
    assert_eq!(desk.written(), "");
}

#[test]
fn a_module_that_is_off_leaves_nothing_behind() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert!(desk.sees("Speak") && desk.sees("Read aloud"));
    desk.click("Marketplace");
    desk.click("Installed, 2 updates");
    for name in ["Voice input", "Read aloud"] {
        desk.click(&format!("Turn {name} off"));
        assert!(desk.sees(name), "it stays while the list is open");
    }
    desk.click("Discover");
    desk.click("Installed, 2 updates");
    assert!(!desk.sees("Voice input"));
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert!(!desk.sees("Speak") && !desk.sees("Read aloud"));
    desk.page(Place::Agent);
    assert!(!desk.sees("Voice"));
}

#[test]
fn hugging_face_is_asked_only_by_its_button() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.keys("ctrl-f");
    desk.types("devstral");
    assert!(desk.sees("Nothing found") && !desk.sees("Searching"));
    desk.click("Search Hugging Face");
    desk.shell(|shell, _, cx| {
        shell
            .market()
            .clone()
            .update(cx, |market, cx| market.search_hub(cx));
    });
    assert!(desk.sees("Devstral Small 2 24B"));
    desk.keys("ctrl-f");
    desk.types("x");
    assert!(!desk.sees("Devstral Small 2 24B"));
}

#[test]
fn an_own_server_arrives_off() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.click("Add your own");
    desk.click("Add");
    assert!(desk.sees("Enter a name"));
    desk.types("Notes");
    desk.keys("tab");
    desk.types("http://notes.example.com");
    desk.keys("enter");
    assert!(desk.sees("Enter an https address or a program"));
    desk.keys("tab ctrl-a");
    desk.types("https://notes.example.com/mcp");
    desk.keys("enter");
    assert!(desk.here("own.server.notes") && !desk.on("own.server.notes"));
    desk.click("Turn Notes on");
    assert!(desk.sees("Turn on Notes?"));
    desk.click("Turn on");
    assert!(desk.on("own.server.notes"));
}

#[test]
fn settings_and_marketplace_lead_to_each_other() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.click("Read aloud");
    desk.click("Settings");
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()) || desk.sees("Back to Marketplace"));
    desk.page(Place::Models);
    desk.click("This computer");
    desk.click("Get more models");
    assert!(desk.shell(|shell, _, _| shell.is_in_market()));
    assert!(desk.sees("Qwen3.5 9B"));
    desk.page(Place::LocalModels);
    desk.click("Remove Gemma 4 12B");
    assert!(!desk.here("model.gemma-4-12b"));
    desk.click("Undo");
    assert!(desk.here("model.gemma-4-12b"));
}

#[test]
fn a_module_takes_what_needs_it_along_and_brings_it_back() {
    let mut desk = Desk::new();
    let all = [
        "extension.external",
        "server.context7",
        "skill.webapp-testing",
    ];
    desk.click("Marketplace");
    desk.click("MCP servers and skills");
    desk.click("Turn MCP servers and skills off");
    assert!(all.into_iter().all(|id| !desk.on(id)));
    assert!(desk.sees("MCP servers and skills turned off, with 3 others"));
    desk.click("Undo");
    assert!(all.into_iter().all(|id| desk.on(id)));
}

#[test]
fn undo_leaves_alone_what_went_off_later() {
    let mut desk = Desk::new();
    desk.click("Marketplace");
    desk.click("Installed, 2 updates");
    desk.click("Turn MCP servers and skills off");
    assert!(desk.on("module.web-fetch"));
    desk.click("Turn Web pages off");
    desk.click("Undo");
    assert!(desk.on("extension.external") && desk.on("server.context7"));
    assert!(!desk.on("module.web-fetch"));
    // Turned on again by hand, there is nothing left to undo.
    desk.click("Turn MCP servers and skills off");
    desk.click("Turn MCP servers and skills on");
    assert!(desk.spot("Undo").is_none());
    assert!(desk.on("extension.external") && !desk.on("server.context7"));
}
