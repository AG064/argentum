// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The status bar, what is left on an account, and when that is read.

use argentum_view::{desk::Order, domain::AppCommand, panel::Tab};

use super::*;

impl Desk {
    fn turn(&mut self, setting: &'static str) {
        self.set(setting, true);
    }

    /// The names of what is on screen that hold these words.
    fn with_words(&mut self, words: &str) -> Vec<String> {
        self.draw();
        let spots = SPOTS.with_borrow(Clone::clone);
        let names = spots.into_iter().map(|(name, _)| name.to_string());
        names.filter(|name| name.contains(words)).collect()
    }

    fn reads(&mut self) -> usize {
        let sent = self.sent();
        let reads = sent
            .iter()
            .filter(|order| matches!(order, Order::App(AppCommand::LoadUsage { .. })));
        reads.count()
    }
}

#[test]
fn the_status_bar_shows_the_numbers_that_are_chosen() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    assert!(desk.with_words("tokens left").is_empty());
    desk.turn("shown.status-bar");
    let left = desk.with_words("k tokens left");
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(desk.with_words("% from cache").is_empty());
    for item in ["bar.cost", "bar.limits", "bar.cache_hits"] {
        desk.turn(item);
    }
    // A change of a setting is stored after a moment, and then the numbers come.
    desk.arrive();
    assert_eq!(desk.with_words("% from cache"), ["78% from cache"]);
    let money = desk.with_words("$18.40 left");
    assert_eq!(money, ["31% of limit, $18.40 left", "$18.40 left"]);
    // A local model that takes memory is there too, whichever numbers are chosen.
    desk.click("24.1 GB in RAM");
    assert_eq!(
        desk.shell(|shell, _, _| shell.open),
        Some(crate::shell::Open::Memory)
    );
    desk.click("24.1 GB in RAM");
    assert_eq!(desk.shell(|shell, _, _| shell.open), None);
    // A number opens what tells more about it, and closes it again.
    let left = left[0].clone();
    desk.click(&left);
    assert_eq!(
        desk.shell(|shell, _, _| shell.desk().side().tab()),
        Some(Tab::Context)
    );
    desk.click(&left);
    assert_eq!(desk.shell(|shell, _, _| shell.desk().side().tab()), None);
}

#[test]
fn the_numbers_stand_side_by_side_in_a_window_of_any_size() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    for item in [
        "shown.status-bar",
        "bar.cost",
        "bar.limits",
        "bar.cache_hits",
    ] {
        desk.turn(item);
    }
    desk.arrive();
    let left = desk.with_words("k tokens left").remove(0);
    let names = [&left, "78% from cache", "$18.40 left", "24.1 GB in RAM"];
    for (width, is_below) in [(1280., false), (520., true), (1280., false)] {
        desk.shell(|_, window, _| window.resize(size(px(width), px(760.))));
        desk.draw();
        desk.draw();
        let meter = desk.spot("Guided").expect("the access chip");
        let first = desk.spot(names[0]).expect("the first number");
        for name in names {
            let spot = desk.spot(name).expect("a number");
            assert_eq!(spot.center().y, first.center().y, "{name} at {width}");
        }
        assert_eq!(first.top() >= meter.bottom(), is_below, "at {width}");
    }
}

#[test]
fn what_is_left_is_read_at_first_and_after_a_run() {
    let mut desk = Desk::new();
    assert_eq!(desk.reads(), 1);
    // The place of the month tells the money that is left too.
    assert_eq!(desk.with_words("$18.40 left").len(), 1);
    desk.types("Go on");
    desk.click("Send");
    desk.comes("Allow once");
    assert_eq!(desk.reads(), 0);
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    desk.arrive();
    assert!(!desk.shell(|shell, _, _| shell.live()));
    assert_eq!(desk.reads(), 1);
}

#[test]
fn the_page_of_a_provider_tells_what_is_left() {
    let mut desk = Desk::new();
    desk.sent();
    desk.shell(|shell, window, cx| {
        shell.show_settings(Some(Place::Models), window, cx);
        let settings = shell.settings().clone();
        settings.update(cx, |settings, cx| {
            settings.show_provider("deepseek", window, cx);
        });
    });
    desk.draw();
    assert_eq!(desk.reads(), 1);
    let left = desk.shell(|shell, _, cx| {
        let known = shell.settings().read(cx).known();
        known.left("deepseek", 0).expect("a balance")
    });
    assert_eq!(left.balance.expect("a balance").remaining, "18.40 USD");
}
