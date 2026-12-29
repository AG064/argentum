// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A plan before the work, from the switch to the start.

use argentum_view::{
    desk::Order,
    domain::{AppCommand, session_work::CARRY_OUT_PLAN},
};

use super::*;
use crate::shell::Open;

/// What went out, as the messages with whether they only plan, and the switches.
fn told(orders: &[Order]) -> (Vec<(String, bool)>, Vec<bool>) {
    let mut told = (Vec::new(), Vec::new());
    for order in orders {
        match order {
            Order::Send { prompt, plan, .. } => told.0.push((prompt.clone(), *plan)),
            Order::App(AppCommand::SetPlanFirst { on, .. }) => told.1.push(*on),
            _ => {}
        }
    }
    told
}

#[test]
fn a_plan_is_asked_for_read_changed_and_carried_out() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.sent();
    assert!(desk.spot("Plan first").is_none());
    desk.shell(|shell, window, cx| shell.show_open(Open::Modes, window, cx));
    desk.click("Plan first");
    assert_eq!(told(&desk.sent()).1, [true]);
    desk.arrive();
    // The field has the focus again.
    desk.write("Show progress");
    desk.keys("enter");
    assert_eq!(told(&desk.sent()).0, [("Show progress".to_owned(), true)]);
    assert!(desk.spot("Plan ready").is_none());
    desk.arrive();
    // It changed nothing, so nothing was asked.
    assert!(desk.spot("Plan ready").is_some());
    assert!(!desk.sees("Allow once"));

    desk.write("Shorter");
    desk.keys("enter");
    desk.sent();
    assert!(desk.spot("Plan ready").is_none());
    desk.arrive();
    desk.click("Start work");
    let (messages, switches) = told(&desk.sent());
    let carry_out = CARRY_OUT_PLAN.to_owned();
    assert_eq!(
        (messages, switches),
        (vec![(carry_out, false)], vec![false])
    );
    assert!(desk.spot("Plan ready").is_none());
    // Now it works, and asks as it always does.
    desk.comes("Allow once");
}

#[test]
fn a_new_chat_can_plan_first_and_the_chip_turns_it_off() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_home(cx));
    desk.arrive();
    desk.sent();
    desk.shell(|shell, _, cx| shell.turn_plan_first(cx));
    desk.arrive();
    // There is no chat to tell yet.
    assert_eq!(told(&desk.sent()).1, [false; 0]);
    desk.click("Plan first");
    assert!(desk.spot("Plan first").is_none());
    desk.shell(|shell, _, cx| shell.turn_plan_first(cx));
    desk.write("Show progress");
    desk.keys("enter");
    assert_eq!(told(&desk.sent()).0, [("Show progress".to_owned(), true)]);
    desk.arrive();
    assert!(desk.spot("Plan ready").is_some());
    // Another chat works as before.
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    desk.arrive();
    assert!(desk.spot("Plan first").is_none());
}
