// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Helpers in a chat, and the settings they have.

use argentum_view::{
    desk::Order,
    domain::{AppCommand, helpers::HELPERS_CAPABILITY},
    turn::Step,
};

use super::*;

/// The place of the second answer's work in the chat that used helpers.
const RUN: usize = 1;

#[test]
fn a_helper_is_one_line_that_opens_to_its_own_work() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(4, cx));
    desk.arrive();
    assert!(desk.spot("Helper: Check the tools crate").is_none());
    desk.shell(|shell, _, cx| {
        shell.chat().update(cx, |chat, cx| chat.open_work(RUN, cx));
    });
    for name in ["store", "tools", "view"] {
        let line = format!("Helper: Check the {name} crate");
        assert!(desk.spot(&line).is_some(), "{name}");
    }
    // What the helpers read belongs to them, and not to the agent.
    let all = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.select_all(cx)));
        desk.selected().expect("text")
    };
    let said = "Every list in this crate is used";
    assert!(!all(&mut desk).contains(said));
    desk.click("Helper: Check the tools crate");
    let text = all(&mut desk);
    assert_eq!(text.matches(said).count(), 1);
    assert!(!text.contains("Both can use"), "only one was opened");
    let (line, answer) = (text.find("The tools crate had none"), text.find(said));
    assert!(answer < line, "it reads from top to bottom: {text}");
    desk.click("Helper: Check the tools crate");
    assert!(!all(&mut desk).contains(said));
}

#[test]
fn helpers_work_side_by_side_without_mixing() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_helpers(cx));
    assert!(desk.shell(|shell, _, _| shell.live()));
    let mut last = px(0.);
    for name in ["store", "tools", "view"] {
        let line = format!("Helper: Check the {name} crate");
        let spot = desk.spot(&line).expect("a helper at work");
        assert!(spot.origin.y > last, "{name}");
        last = spot.origin.y;
    }
    let calls = desk.shell(|shell, _, cx| {
        let turn = shell.chat().read(cx).turns()[RUN + 1].clone();
        let helped = turn.steps().iter().filter_map(|(_, step)| match step {
            Step::Helped(helper) => Some(helper.clone()),
            _ => None,
        });
        helped.collect::<Vec<_>>()
    });
    assert_eq!(calls.len(), 3);
    assert!(
        calls
            .iter()
            .all(|helper| helper.is_live() && !helper.steps().is_empty())
    );
}

#[test]
fn the_settings_of_helpers_are_there_while_the_module_is_on() {
    let mut desk = Desk::new();
    desk.page(Place::Models);
    desk.arrive();
    desk.sent();
    assert!(desk.sees("Helpers"));
    assert_eq!(desk.setting("models.helpers-at-once"), Value::is("3"));
    desk.click("2");
    desk.arrive();
    let two = |order: &Order| matches!(order, Order::App(AppCommand::SetModuleSetting { module_id, key, value }) if module_id == "helpers" && key == "at-once" && value == "2");
    assert!(desk.sent().iter().any(two));
    assert_eq!(desk.setting("models.helpers-at-once"), Value::is("2"));

    desk.click("Back to the chat");
    desk.picks_in_menu("Marketplace");
    desk.click("Modules");
    desk.click("Helpers");
    desk.click("Turn Helpers off");
    desk.arrive();
    assert!(!desk.on(HELPERS_CAPABILITY));
    desk.page(Place::Models);
    desk.arrive();
    assert!(!desk.sees("Helpers"));
}
