// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::*;
use crate::{
    desk::{
        tests::{Stage, NOW},
        News,
    },
    jobs::Report,
};

/// A chat with one message and its answer.
fn talked() -> (Stage, SessionId) {
    let mut stage = Stage::new();
    let run = argentum_domain::RunId::new_v4();
    stage.stored(&[(run, "Read the file")], |_| {});
    let chat = stage.chat();
    (stage, chat)
}

fn asked(desk: &mut Desk) -> Vec<Job> {
    let orders = std::mem::take(&mut desk.out);
    orders
        .into_iter()
        .filter_map(|order| match order {
            Order::Job(job @ (Job::Ask { .. } | Job::LeaveAsk { .. })) => Some(job),
            _ => None,
        })
        .collect()
}

fn hear(desk: &mut Desk, chat: SessionId, id: u64, heard: Heard) {
    desk.news(News::Report(Report::Aside { chat, id, heard }), NOW + 4_000);
}

#[test]
fn a_question_is_answered_beside_the_chat() {
    let (mut stage, chat) = talked();
    let desk = &mut stage.desk;
    let before = desk.entries().len();
    assert!(desk.aside().is_none());
    assert!(desk.open_aside(None));
    assert_eq!(desk.ask_aside("  ", NOW), Err(""));
    desk.ask_aside(" Which file? ", NOW).unwrap();
    assert!(desk.aside().unwrap().works());
    assert_eq!(
        asked(desk),
        [Job::Ask {
            chat,
            id: 1,
            earlier: vec![],
            question: "Which file?".into()
        }]
    );
    assert!(desk.ask_aside("And why?", NOW).is_err());
    assert_eq!(desk.take_aside_redraw(), Redraw::All);
    hear(desk, chat, 1, Heard::Thinking);
    hear(desk, chat, 1, Heard::Text("The ".into()));
    hear(desk, chat, 1, Heard::Again);
    hear(desk, chat, 1, Heard::Text("The first.".into()));
    assert_eq!(desk.take_aside_redraw(), Redraw::Last);
    hear(desk, chat, 1, Heard::Done);
    let talk = desk.aside().unwrap();
    assert!(!talk.works());
    let (turn, model) = &talk.turns()[0];
    assert_eq!(answer(turn), Some("The first."));
    assert_eq!(turn.seconds, 4);
    assert_eq!(Some(model), desk.model_name().as_ref());
    assert_eq!(desk.entries().len(), before);

    // The next one knows the first.
    desk.ask_aside("Sure?", NOW).unwrap();
    let Job::Ask { id, earlier, .. } = &asked(desk)[0] else {
        panic!("a question");
    };
    assert_eq!(*id, 2);
    assert_eq!(
        *earlier,
        [("Which file?".to_owned(), "The first.".to_owned())]
    );
}

#[test]
fn a_part_of_the_chat_can_be_asked_about() {
    let (mut stage, _) = talked();
    let desk = &mut stage.desk;
    desk.open_aside(Some("one line\n\nand another\n"));
    assert_eq!(
        desk.aside().unwrap().quote(),
        Some("one line\n\nand another")
    );
    desk.ask_aside("", NOW).unwrap();
    let Job::Ask { question, .. } = &asked(desk)[0] else {
        panic!("a question");
    };
    assert_eq!(
        question,
        "> one line\n>\n> and another\n\nExplain this part"
    );
    assert_eq!(desk.aside().unwrap().quote(), None);

    desk.stop_aside(NOW);
    desk.open_aside(Some("x"));
    desk.drop_aside_quote();
    assert_eq!(desk.ask_aside("", NOW), Err(""));
    desk.open_aside(Some(&"x".repeat(LONGEST)));
    assert!(desk.ask_aside("Why?", NOW).is_err());
    assert!(desk.aside().unwrap().quote().is_some(), "it can be cut");
}

#[test]
fn what_comes_after_a_stop_is_late() {
    let (mut stage, chat) = talked();
    let desk = &mut stage.desk;
    desk.open_aside(None);
    desk.ask_aside("Which file?", NOW).unwrap();
    hear(desk, chat, 1, Heard::Text("The fi".into()));
    asked(desk);
    desk.stop_aside(NOW + 1_000);
    assert_eq!(asked(desk), [Job::LeaveAsk { chat }]);
    hear(desk, chat, 1, Heard::Text("rst.".into()));
    hear(
        desk,
        chat,
        1,
        Heard::Failed("the question was taken back".into()),
    );
    let (turn, _) = &desk.aside().unwrap().turns()[0];
    assert_eq!(answer(turn), Some("The fi"));
    assert!(turn.problem.is_none());

    desk.close_aside();
    assert!(desk.aside().is_none());
    assert!(asked(desk).is_empty());
    desk.open_aside(None);
    desk.ask_aside("Which file?", NOW).unwrap();
    asked(desk);
    desk.close_aside();
    assert_eq!(asked(desk), [Job::LeaveAsk { chat }]);
}

#[test]
fn a_question_that_failed_is_asked_again_once() {
    let (mut stage, chat) = talked();
    let desk = &mut stage.desk;
    desk.open_aside(Some("a part"));
    desk.ask_aside("Why?", NOW).unwrap();
    asked(desk);
    let why = "the answer needs a tool, and a question on the side has none";
    hear(desk, chat, 1, Heard::Failed(why.into()));
    let problem = desk.aside().unwrap().turns()[0].0.problem.clone().unwrap();
    assert_eq!(problem.act, Some(Act::TryAgain));
    desk.ask_aside_again(NOW);
    let Job::Ask {
        question, earlier, ..
    } = &asked(desk)[0]
    else {
        panic!("a question");
    };
    assert_eq!(question, "> a part\n\nWhy?");
    assert!(earlier.is_empty());
    assert_eq!(desk.aside().unwrap().turns().len(), 1);
}

#[test]
fn each_chat_has_its_own() {
    let (mut stage, chat) = talked();
    stage.desk.open_aside(None);
    stage.desk.ask_aside("Which file?", NOW).unwrap();
    asked(&mut stage.desk);
    stage.desk.go_home();
    assert!(stage.desk.aside().is_none());
    assert!(
        !stage.desk.open_aside(None),
        "there is nothing to ask about"
    );
    // The answer comes in while another page is open, and waits there.
    hear(&mut stage.desk, chat, 1, Heard::Text("The first.".into()));
    hear(&mut stage.desk, chat, 1, Heard::Done);
    stage.desk.open_chat(chat);
    let talk = stage.desk.aside().unwrap();
    assert_eq!(answer(&talk.turns()[0].0), Some("The first."));
}

#[test]
fn what_a_message_quotes_stands_apart_from_what_it_says() {
    let part = |quote, text: &str| (quote, text.to_owned());
    assert_eq!(quotes("Hello\nthere"), [part(false, "Hello\nthere")]);
    let sent = quoted("one\n\ntwo") + "\nWhy?\n> three\nAnd this?";
    assert_eq!(
        quotes(&sent),
        [
            part(true, "one\n\ntwo"),
            part(false, "Why?"),
            part(true, "three"),
            part(false, "And this?"),
        ]
    );
    // A sign of its own is no quote, and a message is never empty.
    assert_eq!(quotes("a >b"), [part(false, "a >b")]);
    assert_eq!(quotes(">b"), [part(false, ">b")]);
    assert_eq!(quotes(">"), [part(false, ">")]);
}
