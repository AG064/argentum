// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A selected part of the chat: quoted, asked about on the side, and copied.

use argentum_view::{desk::Order, jobs::Job};

use super::*;

impl Desk {
    /// Selects a part of the first answer.
    fn selects(&mut self, from: usize, to: usize) -> String {
        let at = [FIRST, self.answer(), 0, 0];
        let (from, to) = (self.letter(at, from), self.letter(at, to));
        self.press(from, 1);
        self.drag(to);
        self.release(to);
        self.selected().expect("a selection")
    }

    fn asked_aside(&mut self) -> Vec<String> {
        let sent = self.sent();
        sent.into_iter()
            .filter_map(|order| match order {
                Order::Job(Job::Ask { question, .. }) => Some(question),
                _ => None,
            })
            .collect()
    }

    fn talks_aside(&mut self) -> bool {
        self.shell(|shell, _, _| shell.desk().aside().is_some())
    }
}

#[test]
fn a_selected_part_is_quoted_under_what_is_written() {
    let mut desk = Desk::new();
    desk.answer();
    desk.write("Look at this");
    let part = desk.selects(0, 12);
    assert_eq!(part.len(), 12);
    desk.click("Quote");
    assert_eq!(desk.written(), format!("Look at this\n\n> {part}\n\n"));
    assert!(desk.spot("Selected text").is_none());
    // Writing goes on right under it.
    desk.types("Why?");
    assert!(desk.written().ends_with("\n\nWhy?"));
}

#[test]
fn the_bar_goes_with_the_selection() {
    let mut desk = Desk::new();
    desk.selects(0, 12);
    assert!(desk.spot("Selected text").is_some());
    desk.keys("escape");
    assert_eq!(desk.selected(), None);
    assert!(desk.spot("Selected text").is_none());

    desk.selects(3, 9);
    desk.click("Copy selected text");
    assert!(desk.spot("Selected text").is_none());
}

#[test]
fn a_quote_can_start_a_new_chat() {
    let mut desk = Desk::new();
    let part = desk.selects(0, 12);
    desk.click("Quote in a new chat");
    assert_eq!(desk.written(), format!("> {part}\n\n"));
    assert!(desk.shell(|shell, _, _| shell.desk().is_home()));
}

#[test]
fn a_part_is_asked_about_beside_the_chat() {
    let mut desk = Desk::new();
    let part = desk.selects(0, 12);
    let prompts = desk.prompts();
    desk.sent();
    desk.click("Ask on the side");
    assert!(desk.spot("Side question").is_some());
    assert!(desk.spot("Ask about the whole chat").is_some());
    // Without words of its own the quote is explained.
    desk.keys("enter");
    assert_eq!(
        desk.asked_aside(),
        [format!("> {part}\n\nExplain this part")]
    );
    assert!(desk.spot("Stop the answer").is_some());
    desk.arrive();
    let answer = desk.shell(|shell, _, _| {
        let talk = shell.desk().aside().expect("a talk");
        assert!(!talk.works());
        talk.turns()[0].0.answer().is_some()
    });
    assert!(answer);

    desk.types("And without a file?");
    desk.keys("enter");
    assert_eq!(desk.asked_aside(), ["And without a file?"]);
    desk.arrive();
    assert_eq!(desk.prompts(), prompts, "the chat stays as it was");

    // The keyboard is in the card, so this closes it and stops nothing.
    desk.keys("escape");
    assert!(!desk.talks_aside());
    desk.types("On");
    assert_eq!(desk.written(), "On");
}

#[test]
fn a_question_on_the_side_that_fails_can_be_asked_again() {
    let mut desk = Desk::new();
    desk.answer();
    desk.keys("ctrl-;");
    desk.types("Does it fail?");
    desk.keys("enter");
    desk.arrive();
    desk.sent();
    // The chat behind it has a button with this name too.
    let again = SPOTS.with_borrow(|spots| {
        let mut found = spots.iter().filter(|(name, _)| name == "Try again");
        found.next_back().expect("a button").1.center()
    });
    desk.press(again, 1);
    desk.release(again);
    assert_eq!(desk.asked_aside(), ["Does it fail?"]);
    // The first press stops the answer, the second one closes the card.
    desk.keys("escape");
    assert!(desk.talks_aside());
    let sent = desk.sent();
    let stops = |order: &Order| matches!(order, Order::Job(Job::LeaveAsk { .. }));
    assert!(sent.iter().any(stops));
    desk.keys("escape");
    assert!(!desk.talks_aside());
}

#[test]
fn a_new_chat_has_nothing_to_ask_about() {
    let mut desk = Desk::new();
    desk.keys("ctrl-;");
    assert!(!desk.talks_aside());
    assert!(desk.spot("Side question").is_none());
}
