// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where a chat stands, asked for and on coming back.

use argentum_view::{desk::Order, domain::AppCommand};

use super::*;

/// The recaps that were asked for, and whether the owner did.
fn asked(orders: &[Order]) -> Vec<bool> {
    let asked = orders.iter().filter_map(|order| match order {
        Order::App(AppCommand::MakeRecap { asked, .. }) => Some(*asked),
        _ => None,
    });
    asked.collect()
}

#[test]
fn a_recap_is_asked_for_read_and_closed() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.sent();
    assert!(desk.spot("Recap").is_none());
    desk.keys("ctrl-k");
    desk.types("recap");
    desk.keys("enter");
    assert_eq!(asked(&desk.sent()), [true]);
    assert!(desk.spot("Recap").is_some(), "it says that it is written");
    assert!(desk.spot("Dismiss").is_none());
    desk.arrive();
    desk.click("Dismiss");
    assert!(desk.spot("Recap").is_none());
    let closed = |order: &Order| matches!(order, Order::App(AppCommand::CloseRecap { .. }));
    assert!(desk.sent().iter().any(closed));
}

#[test]
fn the_next_message_ends_a_recap() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.keys("ctrl-k");
    desk.types("recap");
    desk.keys("enter");
    desk.arrive();
    assert!(desk.spot("Dismiss").is_some());
    desk.write("Go on");
    desk.keys("enter");
    assert!(desk.spot("Recap").is_none());
}

#[test]
fn the_time_away_is_a_setting() {
    let mut desk = Desk::new();
    desk.page(Place::Models);
    desk.arrive();
    desk.sent();
    assert_eq!(desk.setting("models.recaps"), Value::is("4"));
    desk.click("1 day");
    desk.arrive();
    let day = |order: &Order| matches!(order, Order::App(AppCommand::SetRecapAfter { after }) if after.get() == 24);
    assert!(desk.sent().iter().any(day));
    assert_eq!(desk.setting("models.recaps"), Value::is("24"));
}
