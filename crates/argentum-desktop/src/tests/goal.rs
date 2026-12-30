// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The goal of a chat: writing it down, watching it, and saying when it is reached.

use argentum_view::{
    desk::{Order, ToGoal},
    domain::{AppCommand, Goal, GoalLifecycle, VerificationRunnerId},
    goal::Aim,
};

use super::*;

impl Desk {
    fn goal(&mut self) -> Option<Goal> {
        self.shell(|shell, _, _| shell.desk().goal().cloned())
    }

    fn aims(&mut self) -> Vec<Aim> {
        let orders = self.sent().into_iter();
        orders
            .filter_map(|order| match order {
                Order::Goal(ToGoal::Set { aim, .. }) => Some(*aim),
                _ => None,
            })
            .collect()
    }

    /// The run of the sample asks once.
    fn allows(&mut self) {
        self.comes("Allow once");
        self.shell(|shell, _, _| shell.wait_to_answer());
        self.click("Allow once");
    }

    /// Opens what the line on the message box says about the goal.
    fn opens_goal(&mut self) {
        self.write("/goal");
        self.keys("enter");
    }

    fn writes_goal(&mut self) {
        self.click("Add files and more");
        self.click("Goal");
    }
}

#[test]
fn a_goal_is_set_worked_on_and_confirmed() {
    let mut desk = Desk::new();
    desk.writes_goal();
    // Nothing to work towards yet.
    desk.click("Start");
    assert!(desk.aims().is_empty());
    desk.types("The import shows its progress");
    desk.click("Start");
    let aims = desk.aims();
    assert_eq!(aims.len(), 1);
    assert_eq!(aims[0].text, "The import shows its progress");
    assert!(aims[0].checks.is_empty() && aims[0].is_open());
    assert!(desk.spot("Cancel").is_none(), "the dialog is gone");

    desk.allows();
    desk.comes("Confirm");
    desk.click("Not yet");
    desk.arrive();
    assert!(desk.spot("Confirm").is_none());
    assert_eq!(desk.goal().unwrap().lifecycle, GoalLifecycle::Active);
    desk.click("Continue goal");
    desk.allows();
    desk.comes("Confirm");
    desk.click("Confirm");
    desk.arrive();
    assert_eq!(desk.goal().unwrap().lifecycle, GoalLifecycle::Complete);
    desk.click("Remove goal");
    desk.arrive();
    assert!(desk.goal().is_none());
}

#[test]
fn with_checks_the_work_goes_on_by_itself_until_they_pass() {
    let mut desk = Desk::new();
    desk.writes_goal();
    desk.types("Nothing fails");
    assert!(desk.spot("I confirm it myself").is_none());
    desk.click("cargo test");
    desk.click("I confirm it myself");
    desk.click("Start");
    let aim = desk.aims().remove(0);
    assert_eq!(aim.checks, [VerificationRunnerId::CargoTestLocked]);
    assert!(aim.confirm);
    desk.comes("Working on the goal");
    // Nobody wrote what the app asked for, so it is not shown as a message.
    let texts = desk.shell(|shell, _, cx| shell.chat().read(cx).everything());
    assert!(!texts.contains("bounded_goal"), "{texts}");
    desk.allows();
    desk.comes("Confirm");
    assert!(!desk.sees("Every check passes."), "one line says enough");
    desk.opens_goal();
    assert!(desk.sees("Every check passes."));
    desk.click("Confirm");
    desk.arrive();
    assert_eq!(desk.goal().unwrap().lifecycle, GoalLifecycle::Complete);
}

#[test]
fn a_limit_that_cannot_be_read_says_so_and_sends_nothing() {
    let mut desk = Desk::new();
    desk.writes_goal();
    desk.types("Nothing fails");
    desk.shell(|shell, window, cx| shell.go_to_limit(0, window, cx));
    desk.types("soon");
    desk.click("Start");
    assert!(desk.sees("Write it like 60 min"));
    assert!(desk.aims().is_empty());
    // The field that is wrong has the keyboard.
    desk.keys("ctrl-a");
    desk.types("2 h");
    desk.keys("enter");
    let aim = desk.aims().remove(0);
    assert_eq!(aim.whole.seconds, Some(7_200));
}

#[test]
fn escape_leaves_the_dialog_and_tab_stays_inside() {
    let mut desk = Desk::new();
    desk.writes_goal();
    desk.types("Nothing");
    for _ in 0..40 {
        desk.keys("tab");
    }
    assert!(desk.spot("Cancel").is_some());
    desk.keys("escape");
    assert!(desk.spot("Cancel").is_none());
    desk.types("Hello");
    assert_eq!(desk.written(), "Hello");
    assert!(desk.aims().is_empty());
}

#[test]
fn a_goal_is_paused_changed_and_taken_away() {
    let mut desk = Desk::new();
    let mut aim = Aim {
        text: "Nothing fails".into(),
        checks: vec![VerificationRunnerId::CargoTestLocked],
        ..Aim::default()
    };
    aim.limit(0, Some(60));
    desk.shell(|shell, _, cx| {
        shell.show_session(1, cx);
        shell.give_goal(&aim, 12, |_| {}, cx);
    });
    desk.arrive();
    // Nothing works for it, so it can go on or be left alone.
    assert!(desk.spot("Goal. Nothing fails, 12 of 60 min").is_some());
    assert!(desk.spot("Continue goal").is_some() && desk.spot("Pause goal").is_none());
    desk.write("/goal pause");
    desk.keys("enter");
    desk.arrive();
    assert_eq!(desk.goal().unwrap().lifecycle, GoalLifecycle::Paused);
    assert!(
        desk.spot("Paused goal. Nothing fails, 12 of 60 min")
            .is_some()
    );
    desk.click("Edit goal");
    desk.keys("end");
    desk.types(" anymore");
    desk.sent();
    desk.click("Start");
    let changed = desk.aims().remove(0);
    assert_eq!(changed.text, "Nothing fails anymore");
    assert_eq!((changed.checks, changed.whole), (aim.checks, aim.whole));
    assert_eq!(desk.goal().unwrap().lifecycle, GoalLifecycle::Active);

    // While a run works for it, it stays as it is.
    assert!(desk.spot("Edit goal").is_none() && desk.spot("Remove goal").is_none());
    desk.click("Pause goal");
    desk.arrive();
    desk.click("Remove goal");
    desk.arrive();
    assert!(desk.goal().is_none());
    // It comes back as it was, and does nothing on its own.
    desk.comes("Undo");
    desk.click("Undo");
    desk.arrive();
    let back = desk.goal().unwrap();
    assert_eq!(back.objective, "Nothing fails anymore");
}

#[test]
fn a_message_that_starts_with_goal_sets_one_without_limits() {
    let mut desk = Desk::new();
    desk.write("./goal The import shows its progress");
    desk.keys("enter");
    let aim = desk.aims().remove(0);
    assert_eq!(aim.text, "The import shows its progress");
    assert!(aim.is_open() && aim.checks.is_empty());
    assert_eq!(desk.written(), "");
    desk.allows();
    desk.comes("Confirm");
    desk.write("/goal clear");
    desk.keys("enter");
    desk.arrive();
    assert!(desk.goal().is_none());

    // Alone it opens the dialog. From the list it is written out, for the goal to follow.
    desk.write("/goal");
    desk.keys("escape enter");
    assert!(desk.spot("Cancel").is_some());
    desk.keys("escape");
    desk.write("/go");
    desk.keys("tab");
    assert_eq!(desk.written(), "/goal ");
}

fn changed_back() -> Aim {
    Aim {
        text: "Nothing fails".into(),
        ..Aim::default()
    }
}

/// Parts that are hidden do nothing in the background either.
#[test]
fn hidden_goals_add_nothing() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| {
        shell.show_session(2, cx);
        shell.give_goal(&changed_back(), 12, |_| {}, cx);
    });
    desk.arrive();
    let counts = |desk: &mut Desk| {
        desk.types("Go on");
        desk.keys("enter");
        let orders = desk.sent().into_iter();
        let sent = orders.filter_map(|order| match order {
            Order::Send { goal, .. } => Some(goal),
            _ => None,
        });
        let sent = sent.collect::<Vec<_>>();
        desk.allows();
        desk.arrive();
        sent
    };
    assert!(counts(&mut desk)[0].is_some());
    desk.page(Place::Shown);
    desk.click("Goal");
    desk.keys("escape escape");
    assert!(desk.spot("Continue goal").is_none());
    assert!(counts(&mut desk)[0].is_none());
    desk.click("Add files and more");
    assert!(desk.spot("Goal").is_none());
}

#[test]
fn the_search_sets_a_goal_too() {
    let mut desk = Desk::new();
    desk.keys("ctrl-k");
    desk.types("goal");
    desk.click("Goal");
    assert!(desk.spot("Start").is_some());
    desk.keys("escape");
    let orders = desk.sent();
    let asked = |command: &AppCommand| matches!(command, AppCommand::InspectVerificationRunners);
    assert!(
        orders
            .iter()
            .any(|order| matches!(order, Order::App(command) if asked(command)))
    );
}
