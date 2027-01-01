// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The message box: one button that talks, sends or stops, and the model beside it.

use argentum_view::{
    desk::{News, Order},
    domain::AppCommand,
    jobs::{InMemory, Job, Report},
    voice::Ear,
};

use super::*;
use crate::shell::Open;

impl Desk {
    fn listens(&mut self) -> bool {
        self.shell(|shell, _, _| shell.voice().ear() != Ear::Closed)
    }

    /// The buttons that could stand at the end of the message box.
    fn main(&mut self) -> Vec<&'static str> {
        self.draw();
        let all = ["Talk", "Send", "Stop", "Add to this run"];
        all.into_iter()
            .filter(|name| self.spot(name).is_some())
            .collect()
    }

    /// The models that were chosen: for the chats, and for the plans.
    fn picked(&mut self) -> (Vec<String>, Vec<Option<String>>) {
        let mut chosen = (Vec::new(), Vec::new());
        for order in self.sent() {
            match order {
                Order::App(
                    AppCommand::SelectProviderModel { model, .. }
                    | AppCommand::ActivateProviderModel { model, .. },
                ) => chosen.0.push(model),
                Order::App(AppCommand::SetSessionModel { model, .. }) => chosen.0.extend(model),
                Order::App(AppCommand::SetPlanModel { model }) => {
                    chosen.1.push(model.map(|one| one.model));
                }
                _ => {}
            }
        }
        chosen
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn one_button_talks_sends_or_stops() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_home(cx));
    assert_eq!(desk.main(), ["Talk"]);
    let place = desk.spot("Talk");
    // Enter has nothing to send, and never opens the microphone.
    desk.keys("enter");
    desk.write("  ");
    desk.keys("enter ctrl-a");
    assert!(!desk.listens());
    desk.write("Show progress");
    assert_eq!(desk.main(), ["Send"]);
    assert_eq!(desk.spot("Send"), place, "it stands where it stood");
    desk.keys("ctrl-a backspace");
    assert_eq!(desk.main(), ["Talk"]);

    desk.write("Show progress");
    desk.click("Send");
    assert_eq!(desk.main(), ["Stop"]);
    assert_eq!(
        desk.spot("Stop").map(|spot| spot.size),
        place.map(|spot| spot.size)
    );
    desk.write("And add a test");
    assert_eq!(desk.main(), ["Stop", "Add to this run"]);
    desk.keys("ctrl-a backspace");
    desk.click("Stop");
    assert_eq!(desk.main(), ["Talk"]);
    desk.sent();
    desk.click("Talk");
    assert!(desk.listens());
    let sent = desk.sent();
    assert!(
        sent.iter()
            .any(|order| matches!(order, Order::Job(Job::TalkLive { .. }))),
        "{sent:?}"
    );
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn a_late_press_neither_listens_nor_stops() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| {
        shell.rests = Duration::from_millis(500);
        shell.show_home(cx);
    });
    desk.write("Show progress");
    // The second press of a double click lands on what stands there now.
    desk.click("Send");
    desk.click("Stop");
    assert!(desk.shell(|shell, _, _| shell.live()));
    // The run ends right before the press that was to stop it.
    desk.keys("escape");
    desk.click("Talk");
    assert!(!desk.listens());
    desk.cx.advance_clock(Duration::from_millis(600));
    desk.click("Talk");
    assert!(desk.listens());
}

#[test]
fn a_local_model_in_memory_is_seen_and_unloaded_at_the_message_box() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    let name = "Qwen3-Coder-Next-UD-Q2_K_XL";
    let words = format!("{name} is loaded and uses 24.1 GB of RAM");
    // The chat uses another model, and the status bar is off.
    assert!(desk.spot(&words).is_some());
    assert!(desk.spot("24.1 GB in RAM").is_none());
    desk.click(&words);
    assert_eq!(desk.shell(|shell, _, _| shell.open), Some(Open::Memory));
    desk.sent();
    desk.click("Unload");
    let sent = desk.sent();
    assert!(
        sent.iter()
            .any(|order| matches!(order, Order::Job(Job::StopModel))),
        "{sent:?}"
    );
    desk.arrive();
    assert!(desk.spot(&words).is_none());
    assert_eq!(desk.shell(|shell, _, _| shell.open), None);

    let loads = Report::InMemory(Some(InMemory {
        model: format!("{name}.gguf"),
        loading: true,
        bytes: None,
    }));
    desk.shell(|shell, _, cx| shell.hear(vec![News::Report(loads)], cx));
    desk.click(&format!("{name} is loading into RAM"));
    desk.sent();
    desk.click("Stop");
    let sent = desk.sent();
    assert!(
        sent.iter()
            .any(|order| matches!(order, Order::Job(Job::LeaveModel))),
        "{sent:?}"
    );
}

#[test]
fn without_a_microphone_the_button_only_sends() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| {
        let command = AppCommand::SetHarnessCapabilityEnabled {
            capability_id: "module.voice-input".into(),
            enabled: false,
        };
        shell.desk().out.push(Order::App(command));
        shell.hear(Vec::new(), cx);
        shell.show_home(cx);
    });
    assert_eq!(desk.main(), ["Send"]);
}

#[test]
fn the_model_that_is_shown_is_the_one_the_menu_changes() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    let own = "DeepSeek-V4.1-Flash-1017";
    assert!(desk.spot(own).is_some());
    desk.shell(|shell, _, cx| {
        let settings = shell.settings().clone();
        settings.update(cx, |settings, cx| {
            settings.plan_with(Some(("anthropic", "claude-sonnet-5-6")), cx);
        });
    });
    desk.arrive();
    // It makes plans only.
    assert!(desk.spot(own).is_some());
    desk.shell(|shell, _, cx| shell.turn_plan_first(cx));
    desk.arrive();
    desk.sent();
    assert!(desk.spot(own).is_none() && desk.spot("Claude Sonnet 5.6").is_some());

    desk.shell(|shell, window, cx| shell.show_open(Open::Models, window, cx));
    desk.arrive();
    desk.click("Claude Opus 5.6");
    assert_eq!(
        desk.picked(),
        (Vec::new(), vec![Some("claude-opus-5-6".to_owned())])
    );
    // The chat's own model makes the plans again.
    desk.shell(|shell, window, cx| shell.show_open(Open::Models, window, cx));
    desk.arrive();
    desk.click("DeepSeek V4.1 Flash");
    assert_eq!(desk.picked(), (Vec::new(), vec![None]));
    desk.arrive();
    // Without one for plans, a choice is for the chat.
    desk.shell(|shell, window, cx| shell.show_open(Open::Models, window, cx));
    desk.arrive();
    desk.click("DeepSeek V4.1 Pro");
    assert_eq!(desk.picked(), (vec!["deepseek-pro".to_owned()], Vec::new()));
}
