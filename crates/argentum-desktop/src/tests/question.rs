// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent asks, and the ways to answer it.

use argentum_view::domain::{
    AppEvent, TaskLifecycle,
    questions::{AskedChoice, AskedQuestion},
};

use super::*;

fn asked(text: &str, choices: &[&str], several: bool) -> AskedQuestion {
    let choices = choices.iter().map(|choice| AskedChoice::read(choice));
    AskedQuestion {
        text: text.into(),
        choices: choices.collect(),
        several,
    }
}

fn three() -> Vec<AskedQuestion> {
    vec![
        asked(
            "Which table?",
            &["(Recommended) sessions", "archive"],
            false,
        ),
        asked("What about broken rows?", &["Skip them", "Stop"], false),
        asked("Which columns can go?", &["one", "two", "three"], true),
    ]
}

impl Desk {
    fn hears(&mut self, event: AppEvent) {
        self.shell(|shell, _, cx| {
            shell.hear_one(argentum_view::desk::News::Event(Box::new(event)), cx)
        });
        self.draw();
    }

    /// The run ends with these questions.
    fn ends_with(&mut self, questions: Vec<AskedQuestion>) {
        self.shell(|shell, _, cx| shell.show_live(cx));
        let run_id = self.shell(|shell, _, _| shell.desk().working().expect("a run"));
        self.hears(AppEvent::QuestionAsked {
            run_id,
            question: questions[0].text.clone(),
            choices: Vec::new(),
            questions,
        });
        self.hears(AppEvent::RunStatusChanged {
            run_id,
            lifecycle: TaskLifecycle::Complete,
        });
        self.sent();
    }

    fn answered(&mut self) -> String {
        self.went().expect("a message").0
    }

    fn has_keyboard(&mut self) -> bool {
        self.shell(|shell, window, cx| shell.field().focus_handle(cx).is_focused(window))
    }
}

#[test]
fn questions_are_answered_with_the_mouse_one_by_one() {
    let mut desk = Desk::new();
    desk.write("");
    desk.ends_with(three());
    // It takes no keyboard from where somebody writes.
    assert!(desk.has_keyboard());
    assert!(desk.spot("Question 1 of 3").is_some());
    desk.click("Continue");
    assert!(desk.spot("Question 1 of 3").is_some(), "no answer yet");
    desk.click("archive");
    desk.click("sessions, recommended");
    desk.click("Continue");
    assert!(desk.spot("Question 2 of 3").is_some() && desk.spot("archive").is_none());
    desk.click("Previous question");
    assert!(desk.spot("sessions, recommended").is_some());
    desk.click("Next question");
    desk.click("Skip");
    assert!(desk.spot("Question 3 of 3").is_some());
    for answer in ["one", "two", "three", "two"] {
        desk.click(answer);
    }
    assert!(desk.spot("Continue").is_none());
    desk.click("Send");
    assert_eq!(
        desk.answered(),
        "> Which table?\nsessions\n\n> What about broken rows?\nYou decide.\n\n\
         > Which columns can go?\none\nthree"
    );
    assert!(desk.spot("Skip").is_none());
}

#[test]
fn questions_are_answered_with_the_keyboard() {
    let mut desk = Desk::new();
    desk.write("");
    desk.ends_with(three());
    // A number in the message box is an answer.
    desk.types("2");
    desk.keys("enter");
    assert!(desk.spot("Question 2 of 3").is_some());
    assert_eq!(desk.written(), "");
    assert!(desk.has_keyboard() && desk.went().is_none());

    desk.click("Skip them");
    desk.keys("2");
    desk.tap("enter");
    assert!(desk.spot("Question 3 of 3").is_some());
    // The keyboard went along. Down and Enter take the second one, and the last number
    // leads to the line for something else.
    desk.keys("down");
    desk.tap("space");
    desk.keys("1 4");
    desk.types("four");
    desk.keys("enter");
    assert_eq!(
        desk.answered(),
        "> Which table?\narchive\n\n> What about broken rows?\nStop\n\n\
         > Which columns can go?\none\ntwo\nfour"
    );
    assert!(desk.has_keyboard());
}

#[test]
fn a_question_is_folded_closed_or_answered_with_another_message() {
    let mut desk = Desk::new();
    desk.write("");
    desk.ends_with(three());
    desk.click("archive");
    desk.click("Fold");
    assert!(desk.spot("archive").is_none());
    assert!(desk.spot("Question 1 of 3").is_some());
    desk.click("Show answers");
    assert!(desk.spot("archive").is_some());
    desk.write("Leave the rest as it is");
    desk.keys("enter");
    assert_eq!(
        desk.answered(),
        "> Which table?\narchive\n\nLeave the rest as it is"
    );

    let mut desk = Desk::new();
    desk.write("");
    desk.ends_with(three());
    desk.click("Close question");
    assert!(desk.spot("Skip").is_none() && desk.has_keyboard());
    desk.write("2");
    desk.keys("enter");
    assert_eq!(desk.answered(), "2");
}

#[test]
fn a_question_without_choices_is_answered_in_the_message_box() {
    let mut desk = Desk::new();
    desk.write("");
    // Without voice the empty message box has a Send of its own.
    let sends = desk.spot("Send").is_some();
    desk.ends_with(vec![asked("What should it be called?", &[], false)]);
    assert!(desk.spot("Fold").is_none());
    assert_eq!(desk.spot("Send").is_some(), sends);
    desk.types("import");
    desk.keys("enter");
    assert_eq!(desk.answered(), "import");

    let mut desk = Desk::new();
    desk.ends_with(vec![asked("What should it be called?", &[], false)]);
    desk.click("Skip");
    assert_eq!(desk.answered(), "You decide.");
}
