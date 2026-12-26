// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Going back in a chat with the real runtime, and files that go with it.

use argentum_view::{compose::Message, domain::ApprovalScope};

use super::*;

impl Room {
    fn note(&self) -> PathBuf {
        self.root.path().join("project").join("note.txt")
    }

    /// Lets the model write `words` to the note.
    #[track_caller]
    fn writes(&mut self, words: &str) {
        self.say(&format!("Write the note: {words}."));
        self.allows();
        assert_eq!(std::fs::read_to_string(self.note()).unwrap(), words);
    }

    #[track_caller]
    fn allows(&mut self) {
        self.until("the question", |desk| desk.ask().is_some());
        let ask = self.desk.ask().expect("a question").id;
        self.desk.answer(ask, Some(ApprovalScope::Action));
        self.ended();
        self.until("the changes", |desk| {
            let last = desk.entries().last().expect("a run").run;
            !desk.changed_by(last).is_empty()
        });
    }

    fn prompts(&self) -> Vec<String> {
        (0..self.desk.entries().len())
            .map(|ix| self.desk.turn(ix).expect("a run").prompt.clone())
            .collect()
    }

    #[track_caller]
    fn sends_anew(&mut self, ix: usize, text: &str) {
        self.until("rest", |desk| desk.can_rewrite(ix));
        self.desk.rewrite(ix);
        assert!(self.desk.send(Message::from(text), 0));
        self.pump();
    }
}

#[test]
fn a_message_sent_anew_takes_its_files_along_and_all_of_it_returns() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.writes("one");
    room.writes("two");
    room.say("Hello");
    room.ended();

    // The second message is sent anew: the note is as the first left it.
    room.sends_anew(1, "Say what is there");
    room.ended();
    assert_eq!(std::fs::read_to_string(room.note()).unwrap(), "one");
    let request = model.asked().pop().expect("a request").to_string();
    assert!(request.contains("Write the note: one."), "{request}");
    assert!(!request.contains("Write the note: two."), "{request}");
    assert!(!request.contains("Hello"), "{request}");
    let now = ["Write the note: one.", "Say what is there"];
    assert_eq!(room.prompts(), now);
    room.until("a way back", |desk| {
        desk.can_bring_back()
            && desk
                .before()
                .is_some_and(|before| (before.ix, before.messages) == (Some(1), 2))
    });

    // And back. Both the messages and the note are as they were.
    room.desk.bring_back();
    room.until("the messages", |desk| desk.entries().len() == 3);
    room.until("the files", |desk| desk.can_bring_back());
    assert_eq!(std::fs::read_to_string(room.note()).unwrap(), "two");
    assert_eq!(room.prompts()[2], "Hello");

    // Then forward again, as often as one likes.
    room.desk.bring_back();
    room.until("the other messages", |desk| desk.entries().len() == 2);
    room.until("the files", |desk| desk.can_bring_back());
    assert_eq!(room.prompts(), now);
    assert_eq!(std::fs::read_to_string(room.note()).unwrap(), "one");
    assert!(room.refused.is_empty(), "{:?}", room.refused);
}

#[test]
fn nothing_is_sent_when_a_file_was_changed_by_hand() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.writes("one");
    room.writes("two");
    std::fs::write(room.note(), "mine").unwrap();
    let asked = model.asked().len();
    room.sends_anew(1, "Something else");
    room.until("the reason", |desk| {
        let why = desk.notice();
        why.is_some_and(|why| why.text.starts_with("Nothing was sent. note.txt"))
    });
    room.until("the chat", |desk| desk.entries().len() == 2);
    assert_eq!(std::fs::read_to_string(room.note()).unwrap(), "mine");
    assert_eq!(room.desk.compose.text(), "Something else");
    assert_eq!(model.asked().len(), asked);
    assert!(room.desk.before().is_none());

    // Without the files it goes.
    room.desk.rewrite_files(false);
    let message = room.desk.compose.take().expect("a message");
    assert!(room.desk.send(message, 0));
    room.pump();
    room.ended();
    assert_eq!(room.prompts()[1], "Something else");
    assert_eq!(std::fs::read_to_string(room.note()).unwrap(), "mine");
}

#[test]
fn a_message_is_left_out_and_read_again() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("The first thing");
    room.ended();
    room.say("The second thing");
    room.ended();
    let chat = room.desk.open().expect("a chat");
    room.until("rest", |desk| desk.can_leave_out(0));
    room.desk.leave_out(0, true);
    room.say("And a third");
    room.ended();
    let request = model.asked().pop().expect("a request").to_string();
    assert!(!request.contains("The first thing"), "{request}");
    assert!(request.contains("The second thing"), "{request}");

    // It is still in the chat, also later.
    let mut room = room.again();
    room.desk.open_chat(chat);
    room.until("the chat", |desk| desk.entries().len() == 3);
    assert!(room.desk.is_left_out(0));
    room.until("rest", |desk| desk.can_leave_out(0));
    room.desk.leave_out(0, false);
    room.say("And a fourth");
    room.ended();
    let request = model.asked().pop().expect("a request").to_string();
    assert!(request.contains("The first thing"), "{request}");
}

#[test]
fn a_new_chat_goes_on_after_a_message() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("The first thing");
    room.ended();
    room.say("The second thing");
    room.ended();
    let chat = room.desk.open().expect("a chat");
    room.until("rest", |desk| desk.can_continue(0));
    room.desk.continue_from(0);
    room.until("the new chat", |desk| {
        desk.open().is_some_and(|open| open != chat) && desk.entries().len() == 1
    });
    assert_eq!(room.prompts(), ["The first thing"]);
    let (from, ix) = room.desk.continues().expect("where it is from");
    assert_eq!((from.session_id, ix), (chat, 0));
    room.say("Another second thing");
    room.ended();
    let request = model.asked().pop().expect("a request").to_string();
    assert!(request.contains("The first thing"), "{request}");
    assert!(!request.contains("The second thing"), "{request}");

    // The first chat is as it was.
    room.desk.open_chat(chat);
    room.until("the first chat", |desk| desk.entries().len() == 2);
    assert_eq!(room.prompts(), ["The first thing", "The second thing"]);
}
