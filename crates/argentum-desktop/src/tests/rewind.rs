// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Sent messages: written anew, brought back, left out, and gone on from.

use argentum_view::{
    desk::{Order, Rewind},
    domain::AppCommand,
    panel::Tab,
};

use super::*;

impl Desk {
    /// A chat with two messages, and the pointer over the chat.
    fn chat_of_two() -> Self {
        let mut desk = Self::new();
        desk.shell(|shell, _, cx| shell.show_session(1, cx));
        desk.arrive();
        assert_eq!(desk.prompts().len(), 2);
        desk
    }

    pub(super) fn prompts(&mut self) -> Vec<String> {
        self.shell(|shell, _, cx| {
            let chat = shell.chat().read(cx);
            chat.turns()
                .iter()
                .map(|turn| turn.prompt.clone())
                .collect()
        })
    }

    fn is_writing_anew(&mut self) -> bool {
        self.shell(|shell, _, _| shell.desk().rewriting().is_some())
    }
}

#[test]
fn a_sent_message_is_edited_in_the_message_box_and_escape_leaves_it() {
    let mut desk = Desk::chat_of_two();
    let asked = desk.prompts();
    desk.write("A thought");
    // The last message stands lowest, and the first one with this name is an older one.
    desk.shell(|shell, window, cx| shell.rewrite(1, window, cx));
    assert_eq!(desk.written(), asked[1]);
    assert!(desk.spot("Editing a sent message").is_some());
    assert!(desk.spot("Put 3 files back").is_some());
    desk.types("!");
    assert_eq!(desk.written(), format!("{}!", asked[1]));
    desk.keys("escape");
    assert_eq!(desk.written(), "A thought");
    assert!(!desk.is_writing_anew());
    assert_eq!(desk.prompts(), asked);

    desk.shell(|shell, window, cx| shell.rewrite(1, window, cx));
    desk.click("Stop editing");
    assert!(!desk.is_writing_anew());
}

#[test]
fn a_message_sent_anew_replaces_the_rest_and_all_of_it_can_return() {
    let mut desk = Desk::chat_of_two();
    let asked = desk.prompts();
    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.go_to(0, cx)));
    desk.click("Edit and send again");
    assert_eq!(desk.written(), asked[0]);
    desk.keys("ctrl-a");
    desk.write("Only count the rows");
    desk.sent();
    desk.keys("enter");
    let sent = desk.sent();
    let back = sent.iter().find_map(|order| match order {
        Order::Send { back, .. } => back.clone(),
        _ => None,
    });
    let Some(Rewind { files, .. }) = back else {
        panic!("{sent:?}");
    };
    assert!(!files.is_empty());
    assert_eq!(desk.prompts(), ["Only count the rows"]);
    // Nothing returns under a run.
    assert!(!desk.sees("Bring back"));

    desk.comes("Allow once");
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    desk.arrive();
    let name = desk.shell(|shell, _, _| {
        let before = shell.desk().before().expect("something was taken back");
        assert_eq!(before.messages, 2);
        shell.returns_for_test()
    });
    desk.click(&name);
    desk.arrive();
    assert_eq!(desk.prompts(), asked);
}

#[test]
fn a_message_is_left_out_of_what_the_model_reads() {
    let mut desk = Desk::chat_of_two();
    let asked = desk.prompts();
    desk.shell(|shell, _, cx| shell.show_panel(Some(Tab::Context), cx));
    desk.arrive();
    let used =
        |desk: &mut Desk| desk.shell(|shell, _, _| shell.desk().filled().unwrap().unwrap().used);
    let before = used(&mut desk);
    desk.sent();
    let first = asked[0].lines().next().unwrap();
    desk.click(&format!("Leave out {first}"));
    let sent = desk.sent();
    let left_out = |order: &Order| {
        matches!(
            order,
            Order::App(AppCommand::KeepFromModel { left_out: true, .. })
        )
    };
    assert!(sent.iter().any(left_out), "{sent:?}");
    desk.arrive();
    assert!(used(&mut desk) < before);
    // The ring beside the message box says the same.
    desk.shell(|shell, _, _| {
        let (ring, _) = shell.desk().meter().unwrap();
        assert_eq!(ring, shell.desk().filled().unwrap().unwrap().used);
    });
    desk.click(&format!("Include {first}"));
    desk.arrive();
    assert_eq!(used(&mut desk), before);
}

#[test]
fn a_new_chat_goes_on_and_leads_back() {
    let mut desk = Desk::chat_of_two();
    let chat = desk.shell(|shell, _, _| shell.desk().open());
    desk.click("Continue in a new chat");
    desk.arrive();
    let child = desk.shell(|shell, _, _| shell.desk().open());
    assert_ne!(child, chat);
    desk.shell(|shell, _, _| {
        let desk = shell.desk();
        let row = desk.open().and_then(|chat| desk.row(chat)).unwrap();
        assert_eq!(row.name(), "Slow session import 2");
    });
    desk.click("Continued from Slow session import");
    desk.arrive();
    assert_eq!(desk.shell(|shell, _, _| shell.desk().open()), chat);
}
