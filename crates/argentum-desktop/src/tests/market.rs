// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace under a pointer and a keyboard.

use std::time::Duration;

use argentum_view::{market::PROGRAMS, settings::Place};

use super::Desk;

impl Desk {
    pub(super) fn on(&mut self, id: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.shelf().read(cx).is_on(id))
    }

    fn here(&mut self, id: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.shelf().read(cx).have(id).is_some())
    }

    /// Lets what works on something come to its end.
    pub(super) fn arrive(&mut self) {
        for _ in 0..60 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
        }
        self.draw();
    }

    /// Waits until something is said.
    pub(super) fn comes(&mut self, name: &str) {
        for _ in 0..80 {
            if self.sees(name) {
                return;
            }
            self.cx.advance_clock(Duration::from_millis(100));
            self.draw();
        }
        panic!("{name} never came");
    }

    /// Whether the open question has a field of this name.
    fn asks_for(&mut self, name: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.market().read(cx).asks_for(name, cx))
    }

    /// Whether an item is in the list, here or not.
    fn lists(&mut self, id: &'static str) -> bool {
        self.shell(|shell, _, cx| shell.shelf().read(cx).find(id).is_some())
    }

    /// The model the next message goes to.
    fn chosen(&mut self) -> String {
        self.shell(|shell, _, _| shell.desk().model_name().unwrap_or_default())
    }

    fn accent(&mut self) -> gpui::Hsla {
        self.look().accent
    }

    /// Presses a key on what has the keyboard, and lets it go.
    pub(super) fn tap(&mut self, key: &'static str) {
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
    desk.picks_in_menu("Marketplace");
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

    desk.picks_in_menu("Marketplace");
    desk.click("Release checklist");
    assert!(!there(&mut desk));
}

#[test]
#[cfg_attr(not(windows), ignore = "computer use is there on Windows only")]
fn nothing_is_on_before_its_access_was_read() {
    let mut desk = Desk::new();
    let id = "desktop.control";
    desk.picks_in_menu("Marketplace");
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
    desk.picks_in_menu("Marketplace");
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
    desk.picks_in_menu("Marketplace");
    desk.click("Turn on GitHub");
    desk.keys("enter");
    assert!(desk.sees("Enter the GitHub token") && !desk.on(id));
    desk.types("ghp_secret");
    assert!(!desk.sees("Enter the GitHub token"));
    desk.keys("enter");
    assert!(desk.sees("Starting GitHub") && !desk.on(id));
    desk.comes("GitHub is on");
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
fn a_tool_of_a_server_is_left_out_by_itself() {
    let mut desk = Desk::new();
    desk.picks_in_menu("Marketplace");
    desk.click("Context7");
    desk.click("Turn query-docs off");
    assert!(desk.sees("Turn query-docs on") && desk.sees("Turn resolve-library-id off"));
    // It stays out when the server is turned on again.
    desk.click("Turn Context7 off");
    desk.click("Turn Context7 on");
    desk.arrive();
    assert!(desk.on("server.context7") && desk.sees("Turn query-docs on"));
}

#[test]
fn a_search_server_is_the_one_in_the_settings() {
    let mut desk = Desk::new();
    desk.picks_in_menu("Marketplace");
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
    desk.arrive();
    assert!(desk.sees("The server address is missing"));
    desk.click("Turn Web search off");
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
    desk.picks_in_menu("Marketplace");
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
fn what_is_removed_was_asked_about_first() {
    let mut desk = Desk::new();
    let id = "server.context7";
    desk.picks_in_menu("Marketplace");
    desk.click("Context7");
    desk.click("Remove Context7");
    assert!(desk.sees("Remove Context7?"));
    desk.tap("enter");
    assert!(desk.here(id), "Enter is on Cancel");
    desk.click("Remove Context7");
    desk.click("Remove");
    assert!(!desk.here(id) && desk.lists(id));
    assert!(desk.sees("Context7 removed"));
}

#[test]
fn a_theme_is_used_and_taken_back() {
    let mut desk = Desk::new();
    let first = desk.accent();
    desk.picks_in_menu("Marketplace");
    desk.click("Themes");
    desk.click("Use Gruvbox");
    let worn = desk.accent();
    assert!(worn != first && !desk.sees("Use Gruvbox"));
    desk.click("Undo");
    assert_eq!(desk.accent(), first);

    desk.click("Use Gruvbox");
    desk.page(Place::Appearance);
    assert!(desk.sees("Gruvbox") && !desk.sees("Yours"));
}

#[test]
fn a_model_comes_starts_and_chats() {
    let mut desk = Desk::new();
    let id = "model.qwen3.5-9b";
    desk.picks_in_menu("Marketplace");
    desk.click("Models");
    desk.click("Get Qwen3.5 9B");
    assert!(desk.sees("Downloading Qwen3.5 9B") && !desk.here(id));
    desk.click("Cancel Qwen3.5 9B");
    assert!(desk.sees("Get Qwen3.5 9B"));
    desk.arrive();
    assert!(!desk.here(id), "what was stopped does not come");
    desk.click("Get Qwen3.5 9B");
    desk.comes("Qwen3.5 9B is ready");
    assert!(desk.here(id));
    desk.click("Qwen3.5 9B");
    // It shows what would run, and waits for a yes.
    desk.click("Start");
    desk.arrive();
    assert!(desk.sees("Start Qwen3.5-9B-Q4_K_M?"));
    desk.click("Start");
    desk.arrive();
    assert!(desk.sees("Stop"));
    desk.shell(|shell, window, cx| {
        shell.leave_settings(window, cx);
        shell.show_market(crate::market::At::Item(id.into()), window, cx);
    });
    desk.click("Chat");
    assert_eq!(desk.chosen(), "Qwen3.5-9B-Q4_K_M");
    assert!(!desk.shell(|shell, _, _| shell.is_in_market()));
}

#[test]
fn a_model_says_what_it_takes_in_and_comes_with_or_without_pictures() {
    let mut desk = Desk::new();
    let shows = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            let shelf = shell.shelf().read(cx);
            let item = shelf.find("model.qwen3.5-9b").expect("the model");
            shelf.size(item, shelf.chosen(item)).expect("a size")
        })
    };
    desk.picks_in_menu("Marketplace");
    desk.click("Models");
    assert!(desk.sees("Takes text, pictures") && desk.sees("Takes text"));
    desk.click("Qwen3.5 9B");
    let whole = shows(&mut desk);
    desk.click("Read pictures");
    assert!(shows(&mut desk) < whole);
    assert!(desk.sees("Takes text") && !desk.sees("Takes text, pictures"));
    desk.click("Read pictures");
    assert_eq!(shows(&mut desk), whole);

    // The menu of the chat has the same signs.
    desk.shell(|shell, window, cx| {
        shell.show_home(cx);
        shell.show_open(crate::shell::Open::Models, window, cx);
    });
    desk.arrive();
    assert!(desk.sees("Takes text, pictures, files") && desk.sees("Takes text"));
}

#[test]
fn without_what_runs_it_no_other_model_takes_its_place() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, _| {
        let local = shell.desk().providers().into_iter().find(|one| one.local);
        let local = local.expect("the models of this computer");
        let model = local.models[0].id.clone();
        shell.desk().go_home();
        shell.desk().choose_model(&local.id, &model);
    });
    desk.shell(|shell, window, cx| {
        let at = crate::market::At::Item(argentum_view::market::ENGINE.into());
        shell.show_market(at, window, cx);
    });
    desk.click("Remove Local models");
    desk.click("Remove");
    desk.keys("escape escape");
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
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn a_module_that_is_off_leaves_nothing_behind() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert!(desk.sees("Dictate") && desk.sees("Read aloud"));
    desk.picks_in_menu("Marketplace");
    desk.click("Installed, 2 updates");
    for name in ["Voice input", "Read aloud"] {
        desk.click(&format!("Turn {name} off"));
        assert!(desk.sees(name), "it stays while the list is open");
    }
    desk.click("Discover");
    desk.click("Installed, 2 updates");
    assert!(!desk.sees("Voice input"));
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert!(!desk.sees("Dictate") && !desk.sees("Read aloud"));
    desk.page(Place::Agent);
    assert!(!desk.sees("Voice"));
}

#[test]
fn hugging_face_is_asked_only_by_its_button() {
    let mut desk = Desk::new();
    let name = "Devstral-Small-2-24B-Instruct-2512";
    desk.picks_in_menu("Marketplace");
    desk.keys("ctrl-f");
    desk.types("devstral");
    assert!(desk.sees("Nothing found") && !desk.sees("Searching"));
    desk.click("Search Hugging Face");
    assert!(desk.sees("Searching"));
    desk.arrive();
    assert!(desk.sees(name));
    // Its sizes are read when it is opened.
    desk.click(name);
    assert!(desk.sees("Looking at its files"));
    desk.arrive();
    assert!(desk.sees("Q3_K_M") && desk.sees("Q4_K_M") && desk.sees("Get"));
    desk.keys("escape ctrl-f");
    desk.types("x");
    assert!(!desk.sees(name));
}

#[test]
fn an_own_server_arrives_off() {
    let mut desk = Desk::new();
    let id = "own.server.notes";
    desk.picks_in_menu("Marketplace");
    desk.click("Add your own");
    desk.click("Add");
    assert!(desk.sees("Enter a name"));
    desk.types("Notes");
    desk.keys("tab");
    desk.types("http://notes.example.com");
    desk.keys("enter");
    assert!(desk.sees(if PROGRAMS {
        "Enter an https address or a program"
    } else {
        "Enter an https address"
    }));
    desk.keys("ctrl-a");
    desk.types("https://notes.example.com/mcp");
    desk.keys("enter");
    desk.arrive();
    assert!(desk.here(id) && !desk.on(id));
    desk.click("Turn Notes on");
    assert!(desk.sees("Turn on Notes?"));
    desk.click("Turn on");
    desk.arrive();
    assert!(desk.on(id));
}

#[test]
fn an_own_program_is_told_its_key_by_name() {
    if !PROGRAMS {
        return;
    }
    let mut desk = Desk::new();
    let variable = "Variable the program reads the key from";
    desk.picks_in_menu("Marketplace");
    desk.click("Add your own");
    desk.types("Tickets");
    desk.keys("tab");
    desk.types("https://tickets.example.com");
    desk.keys("tab");
    desk.types("secret");
    assert!(!desk.asks_for(variable), "an address needs no name for it");
    desk.keys("shift-tab ctrl-a");
    desk.types("C:/tools/tickets.exe");
    assert!(desk.asks_for(variable));
    desk.keys("enter");
    assert!(desk.sees("Enter a name in capitals, such as API_KEY"));
    desk.types("TICKETS_KEY");
    desk.keys("enter");
    desk.arrive();
    assert!(desk.here("own.server.tickets"));
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn settings_and_marketplace_lead_to_each_other() {
    let mut desk = Desk::new();
    desk.picks_in_menu("Marketplace");
    desk.click("Read aloud");
    desk.click("Settings");
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()) || desk.sees("Back to Marketplace"));
    desk.page(Place::Models);
    desk.click("This computer");
    desk.click("Get more models");
    assert!(desk.shell(|shell, _, _| shell.is_in_market()));
    assert!(desk.sees("Qwen3.5 9B"));
    desk.page(Place::LocalModels);
    desk.click("Remove gemma-4-12b-it-Q4_K_M");
    assert!(
        desk.sees("Remove gemma-4-12b-it-Q4_K_M?"),
        "getting it back is a download"
    );
    desk.click("Remove");
    assert!(!desk.sees("Remove gemma-4-12b-it-Q4_K_M"));
}

#[test]
fn the_speed_of_a_model_is_measured_here_and_shared_only_after_it_was_shown() {
    let mut desk = Desk::new();
    desk.page(Place::LocalModels);
    assert!(!desk.sees("Share"));
    desk.click("Measure speed");
    assert!(desk.sees("Measuring") && desk.sees("Stop"));
    desk.click("Cancel");
    desk.wait(3_000);
    assert!(desk.sees("Running") && desk.sees("Measure speed"));

    desk.click("Measure speed");
    desk.wait(3_000);
    assert!(desk.sees("11.4 tokens/s"));
    desk.click("Share");
    // All that the form would hold.
    for said in [
        "Share this speed?",
        "Model: unsloth/Qwen3-Coder-Next-GGUF",
        "Size: UD-Q2_K_XL",
        "Graphics card: NVIDIA GeForce RTX 2070",
        "Memory: 48 GB",
        "Speed: 11.4 tokens/s",
    ] {
        assert!(desk.sees(said), "{said}");
    }
    desk.click("Open GitHub");
    assert!(!desk.sees("Share this speed?"));

    // Another start says nothing about the speed.
    desk.click("Stop");
    assert!(!desk.sees("11.4 tokens/s") && !desk.sees("Measure speed"));
}

#[test]
fn a_module_takes_what_needs_it_along_and_brings_it_back() {
    let mut desk = Desk::new();
    let all = [
        "extension.external",
        "server.context7",
        "skill.webapp-testing",
    ];
    desk.picks_in_menu("Marketplace");
    desk.click("MCP servers and skills");
    desk.click("Turn MCP servers and skills off");
    assert!(all.into_iter().all(|id| !desk.on(id)));
    assert!(desk.sees("MCP servers and skills turned off, with 3 others"));
    desk.click("Undo");
    desk.arrive();
    assert!(all.into_iter().all(|id| desk.on(id)));
}

#[test]
fn undo_leaves_alone_what_went_off_later() {
    let mut desk = Desk::new();
    desk.picks_in_menu("Marketplace");
    desk.click("Installed, 2 updates");
    desk.click("Turn MCP servers and skills off");
    assert!(desk.on("module.web-fetch"));
    desk.click("Turn Web pages off");
    desk.click("Undo");
    desk.arrive();
    assert!(desk.on("extension.external") && desk.on("server.context7"));
    assert!(!desk.on("module.web-fetch"));
    // Turned on again by hand, there is nothing left to undo.
    desk.click("Turn MCP servers and skills off");
    desk.click("Turn MCP servers and skills on");
    assert!(desk.spot("Undo").is_none());
    assert!(desk.on("extension.external") && !desk.on("server.context7"));
}
