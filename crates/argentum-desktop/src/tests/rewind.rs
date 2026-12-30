// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Sent messages: written anew, brought back, left out, and gone on from.

use argentum_view::{
    desk::{Order, Rewind},
    domain::{AppCommand, run_budget::DEFAULT_COMPACT_PERCENT, summary_ask::SummaryPart},
    jobs::Job,
    panel::Tab,
    settings::Place,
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

impl Desk {
    fn summed(&mut self) -> Vec<(SummaryPart, Option<String>)> {
        let sent = self.sent();
        let asks = sent.into_iter().filter_map(|order| match order {
            Order::Job(Job::SumUp { ask, .. }) => Some((ask.part, ask.note)),
            _ => None,
        });
        asks.collect()
    }

    fn lines_of_summaries(&mut self) -> usize {
        self.shell(|shell, _, _| shell.desk().marks().len())
    }
}

#[test]
fn messages_are_summed_up_from_the_menu_of_one_and_that_is_undone() {
    let mut desk = Desk::chat_of_two();
    let runs = desk.shell(|shell, _, _| {
        let entries = shell.desk().entries().iter();
        entries.map(|entry| entry.run).collect::<Vec<_>>()
    });
    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.go_to(0, cx)));
    desk.click("More for this message");
    // Nothing stands before the first message.
    assert!(!desk.sees("Summarize up to here"));
    assert!(desk.sees("Summarize from here on"));
    desk.keys("escape");
    assert!(!desk.sees("Summarize from here on"));

    desk.shell(|shell, window, cx| shell.ask_to_sum_at(1, true, window, cx));
    assert!(desk.sees("Summarize up to here"));
    desk.keys("escape");
    assert!(!desk.sees("Summarize up to here"));
    assert!(desk.summed().is_empty());

    desk.shell(|shell, window, cx| shell.ask_to_sum_at(1, false, window, cx));
    desk.types(&"x".repeat(2_001));
    assert!(desk.sees("This is too long. Shorten it."));
    desk.click("Summarize");
    assert!(desk.summed().is_empty());
    desk.keys("ctrl-a");
    desk.types("The numbers");
    desk.keys("enter");
    let asked = desk.summed();
    let note = Some("The numbers".to_owned());
    assert_eq!(asked, [(SummaryPart::From(runs[1]), note)]);
    desk.arrive();
    assert_eq!(desk.lines_of_summaries(), 1);

    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.go_to_end(cx)));
    desk.comes("Undo");
    desk.click("Undo");
    let sent = desk.sent();
    let back = |order: &Order| matches!(order, Order::App(AppCommand::TakeBackSummary { .. }));
    assert!(sent.iter().any(back), "{sent:?}");
    desk.arrive();
    assert_eq!(desk.lines_of_summaries(), 0);
}

#[test]
fn a_model_gets_a_percentage_of_its_own_and_loses_it() {
    let mut desk = Desk::new();
    desk.page(Place::Models);
    let model = desk.shell(|shell, _, cx| {
        let settings = shell.settings().read(cx);
        let mut models = settings.known().without_compact_point();
        let (value, name, _) = models.next().expect("a model");
        (value, name.to_owned())
    });
    let points = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            let points = shell.settings().read(cx).known().compact_points();
            points.collect::<Vec<_>>()
        })
    };
    desk.comes("With one model at");
    desk.click("With one model at");
    desk.click(&model.1);
    desk.arrive();
    let all = points(&mut desk);
    assert_eq!(
        (all.len(), &all[0].0, all[0].2),
        (1, &model.0, DEFAULT_COMPACT_PERCENT)
    );

    let row = format!("With {} at: {DEFAULT_COMPACT_PERCENT}%", all[0].1);
    desk.comes(&row);
    desk.click(&row);
    desk.keys("ctrl-a");
    desk.types("10");
    desk.keys("enter");
    assert!(desk.sees("From 20% to 95%"));
    desk.keys("ctrl-a");
    desk.types("60%");
    desk.keys("enter");
    desk.arrive();
    assert_eq!(points(&mut desk)[0].2, 60);

    // What was typed is taken when the page is left. Only an active window tells a field
    // that it lost the keyboard.
    desk.shell(|_, window, _| window.activate_window());
    let row = format!("With {} at: 60%", all[0].1);
    desk.click(&row);
    desk.keys("ctrl-a");
    desk.types("70");
    desk.click("Back to the chat");
    desk.arrive();
    desk.page(Place::Models);
    assert_eq!(points(&mut desk)[0].2, 70);
    desk.comes("Own value for a model");
    desk.click(&format!("Remove {}", all[0].1));
    desk.arrive();
    assert!(points(&mut desk).is_empty());
}
