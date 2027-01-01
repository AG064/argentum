// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Chats, questions and choices: what a click hands to the runtime, and what stays on
//! screen while reports come.

use argentum_sample::Stage;
use argentum_view::{
    access::Mode,
    desk::{News, Order},
    domain::{AppCommand, AppEvent, ApprovalScope, SessionId, UiPreferences},
    jobs::Job,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::*;
use crate::shell::Open;

impl Desk {
    /// What was handed over since the last look, without the text that is only kept.
    pub(super) fn sent(&mut self) -> Vec<Order> {
        let mut sent = self.shell(|shell, _, _| std::mem::take(&mut shell.sent));
        sent.retain(|order| !matches!(order, Order::App(AppCommand::SaveDrafts { .. })));
        sent
    }

    pub(super) fn commands(&mut self) -> Vec<AppCommand> {
        let sent = self.sent().into_iter();
        sent.filter_map(|order| match order {
            Order::App(command) => Some(command),
            _ => None,
        })
        .collect()
    }

    fn first_chat(&mut self) -> SessionId {
        self.shell(|shell, _, _| shell.desk().open().expect("an open chat"))
    }

    fn asks(&mut self) -> bool {
        self.shell(|shell, _, _| shell.desk().ask().is_some())
    }

    pub(super) fn write(&mut self, text: &str) {
        self.shell(|shell, window, cx| {
            shell
                .field()
                .clone()
                .update(cx, |field, cx| field.write(text, window, cx));
            let handle = shell.field().focus_handle(cx);
            window.focus(&handle, cx);
        });
    }

    fn sees_any(&self, part: &str) -> bool {
        SPOTS.with_borrow(|spots| spots.iter().any(|(name, _)| name.contains(part)))
    }
}

/// A window with a test in the place of the runtime.
fn connected() -> (Desk, UnboundedSender<News>, UnboundedReceiver<Order>) {
    let (orders, taken) = unbounded_channel();
    let (news, reports) = unbounded_channel();
    (Desk::with(Source::Host(orders, reports)), news, taken)
}

#[test]
fn each_answer_covers_what_its_button_says() {
    for (button, wider, scope) in [
        ("Allow once", false, Some(ApprovalScope::Once)),
        ("Always allow", false, Some(ApprovalScope::Action)),
        ("Allow in this run", true, Some(ApprovalScope::Run)),
        ("Allow in this chat", true, Some(ApprovalScope::Session)),
        ("Deny", false, None),
    ] {
        let mut desk = Desk::new();
        desk.shell(|shell, _, cx| shell.show_question(cx));
        let id = desk.shell(|shell, _, _| shell.desk().ask().expect("a question").id);
        desk.sent();
        if wider {
            desk.click("Allow more");
        }
        desk.click(button);
        let expected = match scope {
            Some(scope) => AppCommand::ApproveTool {
                approval_id: id,
                scope,
            },
            None => AppCommand::RejectTool { approval_id: id },
        };
        assert_eq!(desk.commands()[0], expected, "{button}");
        assert!(!desk.asks(), "{button}");
    }
}

#[test]
fn a_question_is_not_answered_by_accident() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_question(cx));
    desk.write("Half a thought");
    // The keyboard is still in the message box, so Enter is for what is written. The run
    // takes it after the answer.
    desk.sent();
    desk.keys("enter");
    assert!(desk.sent().is_empty() && desk.asks());
    assert_eq!(desk.written(), "");
    desk.click("Allow once");
    let given =
        |order: &Order| matches!(order, Order::Steer { text, .. } if text == "Half a thought");
    assert!(desk.sent().iter().any(given));

    // A press that was meant for what stood there before does nothing.
    let mut desk = Desk::new();
    desk.write("Show progress");
    desk.keys("enter");
    for _ in 0..200 {
        desk.cx.advance_clock(Duration::from_millis(100));
        desk.draw();
        if desk.asks() {
            break;
        }
    }
    desk.sent();
    desk.click("Allow once");
    assert!(desk.asks() && desk.commands().is_empty());
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    assert_eq!(desk.commands().len(), 1);
}

#[test]
fn a_new_chat_is_made_with_its_first_message() {
    let mut desk = Desk::new();
    desk.sent();
    desk.write("Show progress");
    desk.keys("enter");
    let sent = desk.sent();
    assert!(
        matches!(&sent[0], Order::Send { chat: None, prompt, .. } if prompt == "Show progress"),
        "{sent:?}"
    );
    assert!(desk.shell(|shell, _, _| shell.desk().open().is_some()));
    assert!(desk.spot("Stop").is_some());
    // The chat before it is still there, and this one is in the list.
    assert!(desk.spot("Slow session import").is_some() && desk.spot("Show progress").is_some());
    desk.sent();
    desk.click("Stop");
    assert!(matches!(&desk.commands()[0], AppCommand::CancelRun { .. }));
    assert!(desk.spot("Stop").is_none());
}

#[test]
fn what_is_written_during_a_run_joins_it_or_waits() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_live(cx));
    desk.sent();
    desk.write("Keep the old format");
    assert!(desk.spot("Stop").is_some() && desk.spot("Add to this run").is_some());
    desk.keys("enter");
    assert!(matches!(&desk.sent()[..], [Order::Steer { .. }]));

    desk.write("Then write the notes");
    desk.keys("ctrl-enter");
    assert!(desk.sent().is_empty(), "it waits for the end of the run");
    let waits = |desk: &mut Desk| desk.shell(|shell, _, _| shell.desk().notes().len());
    assert_eq!(waits(&mut desk), 2);

    // What is being written is not lost for a message that waits.
    desk.write("Wait");
    desk.click("Edit");
    assert_eq!(desk.written(), "Then write the notes");
    let earlier = desk.shell(|shell, _, _| shell.desk().compose.earlier().to_vec());
    assert_eq!(earlier, ["Wait"]);
    assert_eq!(waits(&mut desk), 1);
    desk.keys("ctrl-enter");
    desk.click("Remove");
    assert_eq!(waits(&mut desk), 1);
}

#[test]
fn a_chat_is_exported_to_where_the_person_says() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    let chat = desk.first_chat();
    desk.sent();
    desk.click("More for Slow session import");
    assert!(desk.spot("Export").is_some());
    desk.keys("escape");
    // The system's own window gives the place.
    let place = std::env::temp_dir().join("import");
    desk.shell(|shell, _, cx| shell.export_to(chat, place, cx));
    desk.draw();
    let sent = desk.sent();
    let [
        Order::Job(Job::Export {
            chat: written,
            path,
        }),
    ] = &sent[..]
    else {
        panic!("{sent:?}");
    };
    assert_eq!(*written, chat);
    assert!(path.ends_with("import.json"), "{path:?}");
    assert!(desk.spot("Exported").is_some());
    assert!(desk.spot("Show in folder").is_some());
}

#[test]
fn a_chat_is_renamed_pinned_and_put_away_from_its_menu() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    let chat = desk.first_chat();
    desk.sent();
    desk.click("More for Slow session import");
    desk.click("Rename");
    desk.keys("ctrl-a");
    desk.types("Faster import");
    desk.keys("enter");
    assert_eq!(
        desk.commands(),
        [AppCommand::SetSessionTitle {
            session_id: chat,
            title: "Faster import".into(),
        }]
    );
    assert!(desk.spot("Faster import").is_some());
    assert!(desk.shell(|shell, _, _| shell.open.is_none()));

    desk.click("More for Faster import");
    desk.click("Pin");
    assert!(matches!(
        desk.commands()[..],
        [AppCommand::SetSessionPinned { pinned: true, .. }]
    ));

    desk.click("More for Faster import");
    desk.click("Archive");
    assert!(desk.spot("Faster import").is_none());
    assert!(desk.shell(|shell, _, _| shell.desk().open().is_none()));
    desk.click("Undo");
    assert!(desk.spot("Faster import").is_some());

    // Later it is found below the list.
    desk.shell(|shell, _, cx| shell.show_chat(chat, cx));
    desk.click("More for Faster import");
    desk.click("Archive");
    desk.click("Archived, 1");
    assert!(desk.spot("Faster import").is_some());
}

#[test]
fn a_menu_closes_by_its_own_button_and_by_escape() {
    let mut desk = Desk::new();
    let open = |desk: &mut Desk| desk.shell(|shell, _, _| shell.open);
    let name = desk.shell(|shell, _, _| shell.desk().model_name().expect("a model"));
    desk.click(&name);
    assert_eq!(open(&mut desk), Some(Open::Models));
    desk.click(&name);
    assert_eq!(
        open(&mut desk),
        None,
        "the press outside does not open it again"
    );
    desk.click(&name);
    desk.keys("escape");
    assert_eq!(open(&mut desk), None);
    desk.types("hello");
    assert_eq!(desk.written(), "hello");
}

#[test]
fn a_model_and_its_thinking_are_chosen_in_the_message_box() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    let chat = desk.first_chat();
    let name = desk.shell(|shell, _, _| shell.desk().model_name().expect("a model"));
    desk.click(&name);
    desk.sent();
    // Another model of the same provider is for this chat.
    desk.click("DeepSeek V4.1 Pro");
    assert_eq!(
        desk.commands(),
        [AppCommand::SetSessionModel {
            session_id: chat,
            model: Some("deepseek-pro".into()),
        }]
    );
    let name = desk.shell(|shell, _, _| shell.desk().model_name().expect("a model"));
    assert_eq!(name, "DeepSeek V4.1 Pro");
    // A real click into local models must still leave a way back to hosted ones.
    desk.click(&name);
    desk.arrive();
    let (local, model, label) = desk.shell(|shell, _, _| {
        let state = shell.desk();
        let local = state
            .providers()
            .into_iter()
            .find(|p| p.local)
            .expect("a local provider");
        let model = local.models.first().expect("a local model").id.clone();
        let label = state.short_name(&local.id, &model, false);
        (local.id, model, label)
    });
    desk.sent();
    desk.click(&label);
    assert_eq!(
        desk.commands(),
        [AppCommand::ActivateProviderModel {
            provider_id: local.clone(),
            model: model.clone()
        }]
    );
    let local_button = desk.shell(|shell, _, _| {
        let state = shell.desk();
        assert_eq!(state.profile().map(|p| &p.id), Some(&local));
        assert_eq!(state.model(), Some(model.as_str()));
        state.model_name().expect("the selected local model")
    });
    desk.click(&local_button);
    desk.click("Claude Opus 5.6");
    assert!(matches!(
        &desk.commands()[..],
        [AppCommand::ActivateProviderModel { provider_id, model }]
            if provider_id == "anthropic" && model == "claude-opus-5-6"
    ));
    desk.click("Claude Opus 5.6");
    desk.click("Low");
    assert!(matches!(
        desk.commands()[..],
        [AppCommand::SetThinkingMode { .. }]
    ));
}

#[test]
fn a_mode_that_asks_nothing_needs_a_yes_first() {
    let mut desk = Desk::new();
    let mode = |desk: &mut Desk| desk.shell(|shell, _, _| shell.desk().mode());
    assert_eq!(mode(&mut desk), Some(Mode::Guided));
    desk.sent();
    desk.click("Guided");
    desk.click("Full access");
    assert!(desk.commands().is_empty());
    desk.click("Cancel");
    assert_eq!(mode(&mut desk), Some(Mode::Guided));
    desk.click("Guided");
    desk.click("Full access");
    desk.click("Turn on");
    assert_eq!(mode(&mut desk), Some(Mode::FullAccess));
    desk.click("Full access");
    desk.click("Observe");
    assert_eq!(mode(&mut desk), Some(Mode::Observe));
}

#[test]
fn what_a_step_did_is_read_when_it_opens() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    desk.sent();
    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.open_all(0, cx)));
    let sent = desk.sent();
    let count = |is: fn(&Order) -> bool| sent.iter().filter(|order| is(order)).count();
    assert_eq!(count(|order| matches!(order, Order::Output { .. })), 1);
    assert_eq!(
        count(|order| matches!(order, Order::App(AppCommand::LoadUnifiedDiff { .. }))),
        1
    );
    desk.shell(|shell, _, cx| {
        let turn = shell.chat().read(cx).turns()[0].clone();
        assert!(turn.steps().iter().any(
            |(_, step)| matches!(step, Step::Ran { output, .. } if output.contains("218 passed"))
        ));
        assert!(turn.steps().iter().any(
            |(_, step)| matches!(step, Step::Edited { diff, .. } if diff.contains("transaction"))
        ));
    });
}

#[test]
fn older_messages_come_in_front_and_nothing_moves() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let before = desk.letter([FIRST, step, 0, 0], 3);
    desk.press(before, 2);
    desk.release(before);
    let word = desk.selected();
    assert!(word.is_some());
    desk.shell(|shell, _, cx| {
        shell.chat().update(cx, |chat, cx| {
            let first = chat.turns()[0].clone();
            chat.older(vec![(first.clone(), "Model".into()); 3], cx);
            assert_eq!(chat.turns().len(), 4);
        });
    });
    let after = desk.letter([FIRST, step, 0, 0], 3);
    assert_eq!(after, before, "the text under the eye moved");
    assert_eq!(desk.selected(), word);
}

// With a runtime

#[test]
fn the_window_says_why_it_could_not_start() {
    let (mut desk, news, mut taken) = connected();
    assert!(desk.spot("Message").is_none(), "nothing to write to yet");
    news.send(News::NotStarted("Argentum is already open.".into()))
        .unwrap();
    desk.draw();
    desk.click("Try again");
    assert_eq!(taken.try_recv().ok(), Some(Order::Again));
    assert!(desk.spot("Try again").is_none(), "it is being tried");

    news.send(News::Ready).unwrap();
    desk.draw();
    assert!(desk.spot("Send").is_some());
    assert!(matches!(
        taken.try_recv(),
        Ok(Order::App(AppCommand::LoadUiPreferences))
    ));
}

#[test]
fn samples_never_mix_with_real_data() {
    let (mut desk, news, _taken) = connected();
    news.send(News::Ready).unwrap();
    desk.draw();
    for name in ["Slow session import", "Speak"] {
        assert!(desk.spot(name).is_none(), "{name}");
    }
    assert!(!desk.sees_any("tokens"));
    // Without a model the choice opens, and it is empty.
    desk.write("hello");
    desk.keys("enter");
    assert_eq!(desk.written(), "hello");
    assert!(desk.spot("Claude Opus 5.6").is_none());
    desk.keys("escape ctrl-,");
    // Every page is there, and says nothing the runtime did not report.
    for (place, sample) in [
        (Place::Models, "DeepSeek"),
        (Place::Usage, "Release checklist"),
        (Place::Approvals, "Revoke docs.rs"),
        (Place::Memory, "Forget: Use rebase for pull requests"),
        (Place::Devices, "Forget Pixel 9"),
        (Place::LocalModels, "Remove gemma-4-12b-it-Q4_K_M"),
    ] {
        desk.page(place);
        assert!(desk.spot(sample).is_none(), "{sample}");
    }
}

#[test]
fn a_change_of_the_look_is_stored_once_when_the_hand_rests() {
    let (mut desk, news, mut taken) = connected();
    news.send(News::Ready).unwrap();
    news.send(News::Event(Box::new(AppEvent::UiPreferencesLoaded {
        preferences: Box::default(),
        source: argentum_view::domain::UiChangeSource::User,
        summary: String::new(),
        undo: None,
    })))
    .unwrap();
    desk.draw();
    while taken.try_recv().is_ok() {}
    desk.page(Place::Appearance);
    while taken.try_recv().is_ok() {}
    let track = desk.spot("Text size").expect("the slider");
    desk.press(track.center(), 1);
    for step in 1..6 {
        desk.drag(track.center() + point(px(8. * step as f32), px(0.)));
    }
    desk.release(track.center());
    assert!(taken.try_recv().is_err());
    desk.cx.advance_clock(Duration::from_millis(400));
    desk.draw();
    let Ok(Order::App(AppCommand::UpdateUiPreferences { patch })) = taken.try_recv() else {
        panic!("the look is stored");
    };
    assert_eq!(
        patch.font_percent.map(i64::from),
        desk.setting("look.text-size").amount()
    );
    assert!(taken.try_recv().is_err(), "once");
}

#[test]
fn closing_during_a_run_is_said_first() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_live(cx));
    let closes = |desk: &mut Desk| desk.shell(|shell, _, cx| shell.may_close(cx));
    assert!(!closes(&mut desk));
    assert!(desk.spot("Closing stops the work").is_some());
    assert!(closes(&mut desk), "the second time it is meant");

    let mut desk = Desk::new();
    assert!(closes(&mut desk));
}

#[test]
fn reports_of_another_chat_stay_out_of_this_one() {
    let mut desk = Desk::new();
    desk.write("Show progress");
    desk.keys("enter");
    desk.shell(|shell, _, cx| shell.show_session(3, cx));
    let prompt = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            let turns = shell.chat().read(cx).turns();
            (turns.len(), turns[0].prompt.clone())
        })
    };
    let before = prompt(&mut desk);
    for _ in 0..30 {
        desk.cx.advance_clock(Duration::from_millis(300));
        desk.draw();
    }
    assert_eq!(prompt(&mut desk), before);
    // Its question waits there, and the list says so.
    assert!(!desk.asks());
    assert_eq!(
        desk.shell(|shell, _, _| shell.desk().elsewhere().map(|row| row.title.clone())),
        Some("Show progress".into())
    );
}

/// A long chat is read from its end, and the pages before it come as they are needed.
#[test]
fn the_top_of_a_chat_asks_for_what_stood_before() {
    let (mut desk, news, mut taken) = connected();
    let stage = Stage::new(UiPreferences::default());
    for (_, mut report) in stage.start() {
        if let News::Event(event) = &mut report
            && let AppEvent::ConversationSnapshotLoaded(page) = &mut **event
        {
            page.has_older = true;
        }
        news.send(report).unwrap();
    }
    desk.draw();
    for _ in 0..6 {
        desk.event(ScrollEvent {
            position: point(px(760.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(900.))),
            ..ScrollEvent::default()
        });
    }
    let sent: Vec<Order> = std::iter::from_fn(|| taken.try_recv().ok()).collect();
    assert_eq!(
        sent.iter()
            .filter(|order| matches!(order, Order::Older { .. }))
            .count(),
        1,
        "{sent:?}"
    );
}

#[test]
fn every_setting_stands_on_the_page_that_the_search_names() {
    use argentum_view::settings::{Book, SETTINGS};
    let mut desk = Desk::new();
    let mut places: Vec<Place> = Vec::new();
    for setting in SETTINGS {
        if !places.contains(&setting.place) {
            places.push(setting.place);
        }
    }
    let book = Book::default();
    for place in places.into_iter().filter(|place| book.has_place(*place)) {
        desk.page(place);
    }
    let missing: Vec<_> = SETTINGS
        .iter()
        .filter(|setting| book.is_shown(setting) && book.has_place(setting.place))
        .map(|setting| setting.id)
        // It has pictures in place of a row.
        .filter(|id| *id != "look.theme")
        .filter(|id| !crate::settings::DRAWN.with_borrow(|drawn| drawn.contains(id)))
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn an_answer_without_its_steps_still_says_how_it_ended() {
    let mut desk = Desk::new();
    // An answer that went well needs no line about its work.
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    desk.draw();
    assert!(desk.sees_any("Worked for"));
    desk.set("shown.reasoning", false);
    assert!(!desk.sees_any("Worked for"));
    // One that is on its way says so.
    desk.write("Show progress");
    desk.keys("enter");
    desk.cx.advance_clock(Duration::from_millis(300));
    desk.draw();
    assert!(desk.sees("Working"));
}
