// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The search over the whole window.

use argentum_view::domain::AppCommand;

use super::*;

impl Desk {
    fn is_searching(&mut self) -> bool {
        self.shell(|shell, _, _| shell.is_searching())
    }

    fn looks_for(&mut self, text: &str) {
        self.keys("ctrl-k");
        self.types(text);
        self.cx.advance_clock(Duration::from_millis(100));
        self.draw();
    }
}

#[test]
fn a_chat_is_opened_by_its_name_or_what_was_said_in_it() {
    let mut desk = Desk::new();
    desk.looks_for("retry");
    desk.keys("enter");
    assert!(!desk.is_searching());
    let title = desk.shell(|shell, _, _| shell.desk().title().to_owned());
    assert_eq!(title, "Retry for the provider check");

    // Only one chat talks about bars.
    desk.sent();
    desk.looks_for("progress bar");
    let looks = |order: &argentum_view::desk::Order| matches!(order, argentum_view::desk::Order::App(AppCommand::ListSessions { query, .. }) if query == "progress bar");
    assert!(desk.sent().iter().any(looks));
    desk.keys("enter");
    let title = desk.shell(|shell, _, _| shell.desk().title().to_owned());
    assert_eq!(title, "Slow session import");
}

#[test]
fn the_arrows_mark_and_escape_goes_back_to_the_text() {
    let mut desk = Desk::new();
    desk.write("Half a thought");
    desk.picks_in_menu("Search");
    assert!(desk.is_searching());
    desk.keys("down down up escape");
    assert!(!desk.is_searching());
    desk.types("!");
    assert_eq!(desk.written(), "Half a thought!");
    // The second of the last chats.
    desk.keys("ctrl-k down enter");
    let title = desk.shell(|shell, _, _| shell.desk().title().to_owned());
    assert_eq!(title, "Retry for the provider check");
    desk.keys("ctrl-k ctrl-k");
    assert!(!desk.is_searching());
}

#[test]
fn it_reaches_settings_the_marketplace_and_actions_from_anywhere() {
    let mut desk = Desk::new();
    desk.looks_for("permissions");
    desk.click("Permissions");
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()));
    // A setting is found with its control, from inside the settings too.
    desk.looks_for("text size");
    desk.keys("enter");
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()));
    let sought = desk.shell(|shell, _, cx| {
        let field = shell.settings().read(cx).find_field().clone();
        field.read(cx).text().to_owned()
    });
    assert_eq!(sought, "Text size");
    desk.looks_for("web search");
    desk.click("Web search");
    assert!(desk.shell(|shell, _, _| shell.is_in_market()));
    desk.looks_for("new chat");
    desk.keys("enter");
    assert!(desk.shell(|shell, _, _| !shell.is_in_market() && shell.desk().is_home()));
    desk.looks_for("choose a model");
    desk.keys("enter");
    assert!(desk.sees("Claude Opus 5.6"));
    desk.looks_for("zzzz");
    desk.keys("enter");
    assert!(desk.is_searching(), "there is nothing to open");
}

#[test]
fn it_stays_closed_before_there_is_a_project() {
    let mut desk = Desk::never_used();
    desk.keys("ctrl-k");
    assert!(!desk.is_searching());
}

#[test]
fn a_window_without_the_search_has_no_way_into_it() {
    let mut desk = Desk::new();
    desk.click("Argentum menu");
    assert!(desk.spot("Search").is_some());
    desk.set("shown.command-palette", false);
    assert!(desk.spot("Search").is_none() && desk.spot("Marketplace").is_some());
    desk.keys("escape");
    assert!(desk.spot("Marketplace").is_none());
    desk.keys("ctrl-k");
    assert!(!desk.is_searching());
    desk.set("shown.command-palette", true);
    desk.keys("ctrl-k");
    assert!(desk.is_searching());
}
