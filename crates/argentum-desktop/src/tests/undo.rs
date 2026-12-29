// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent did in Git, taken back with a click at the end of its run.

use argentum_view::{desk::Order, domain::AppCommand};

use super::*;

const STAGED: &str = "Undo: Staged import.rs and 2 more";
const COMMITTED: &str = "Undo: Committed \"Show how far the import is\"";

#[test]
fn a_commit_is_taken_back_from_the_end_of_its_run() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.sent();
    // Staging is part of the commit, so there is one thing to undo.
    assert!(desk.spot(STAGED).is_none());
    desk.click(COMMITTED);
    let undone = |order: &Order| matches!(order, Order::App(AppCommand::UndoAction { .. }));
    assert_eq!(desk.sent().iter().filter(|order| undone(order)).count(), 1);
    desk.arrive();
    // The commit is gone, and what was staged for it can be taken back next.
    desk.click(STAGED);
    assert_eq!(desk.sent().iter().filter(|order| undone(order)).count(), 1);
    desk.arrive();
    assert!(desk.spot(STAGED).is_none() && desk.spot(COMMITTED).is_none());
}

#[test]
fn nothing_is_taken_back_while_the_agent_works() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.write("Go on");
    desk.keys("enter");
    desk.sent();
    if desk.spot(COMMITTED).is_some() {
        desk.click(COMMITTED);
    }
    let undone = |order: &Order| matches!(order, Order::App(AppCommand::UndoAction { .. }));
    assert!(!desk.sent().iter().any(undone));
}
