// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Dictation, live talk and reading aloud, as the buttons of the window do them.

use argentum_view::{
    desk::{News, Order},
    jobs::{Job, Report},
    settings::Place,
    voice::{Ear, Spoken, Trouble},
};

use super::*;

impl Desk {
    fn jobs(&mut self) -> Vec<Job> {
        let sent = self.shell(|shell, _, _| std::mem::take(&mut shell.sent));
        let jobs = sent.into_iter().filter_map(|order| match order {
            Order::Job(job) => Some(job),
            _ => None,
        });
        jobs.collect()
    }

    fn ear(&mut self) -> Ear {
        self.shell(|shell, _, _| shell.voice().ear())
    }

    fn said(&mut self, report: Report) {
        self.shell(|shell, _, cx| shell.hear(vec![News::Report(report)], cx));
        self.draw();
    }

    fn pass(&mut self, seconds: u64) {
        for _ in 0..seconds * 4 {
            self.cx.advance_clock(Duration::from_millis(250));
            self.draw();
        }
    }
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn a_message_can_be_dictated() {
    let mut desk = Desk::new();
    desk.shell(|shell, window, cx| {
        let field = shell.field().clone();
        field.update(cx, |field, cx| {
            field.write("Look at the import.", window, cx)
        });
    });
    desk.click("Dictate");
    assert!(desk.spot("Send").is_none(), "one way to go on");
    desk.jobs();
    // Enter ends the dictation and sends nothing yet.
    desk.keys("enter");
    assert_eq!(desk.jobs(), [Job::StopListening]);
    assert_eq!(desk.ear(), Ear::Writing);
    desk.pass(2);
    assert_eq!(
        desk.written(),
        "Look at the import. Add a test for an empty file."
    );
    assert_eq!(desk.ear(), Ear::Closed);
    assert!(desk.spot("Send").is_some() && desk.spot("Stop").is_none());

    // What is thrown away does not come.
    desk.click("Dictate");
    desk.keys("escape");
    assert_eq!(desk.ear(), Ear::Closed);
    desk.pass(2);
    assert!(desk.written().ends_with("an empty file."));
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn live_talk_sends_each_sentence_and_can_be_seen() {
    let mut desk = Desk::new();
    desk.jobs();
    desk.click("Talk");
    let Some(Job::TalkLive { id }) = desk.jobs().pop() else {
        panic!("nothing listens");
    };
    assert!(desk.spot("End talk").is_some());
    let words = |words: &str| Report::Phrase {
        id,
        said: Spoken::Words(words.into()),
    };
    desk.said(words("Show progress."));
    assert!(desk.shell(|shell, _, _| shell.live()));
    // It goes into the run that works.
    desk.said(words("And add a test."));
    let sent = desk.shell(|shell, _, _| std::mem::take(&mut shell.sent));
    let texts: Vec<_> = sent
        .iter()
        .filter_map(|order| match order {
            Order::Send { prompt, .. } => Some(prompt.as_str()),
            Order::Steer { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["Show progress.", "And add a test."]);

    // "Stop" ends the run, and the talk goes on.
    let said = Spoken::Stop;
    desk.said(Report::Phrase { id, said });
    assert!(!desk.shell(|shell, _, _| shell.live()));
    assert_eq!(desk.ear(), Ear::Live);

    // Nothing listens behind the settings.
    desk.shell(|shell, window, cx| shell.show_settings(None, window, cx));
    desk.draw();
    assert_eq!(desk.ear(), Ear::Closed);
    assert!(desk.jobs().contains(&Job::StopListening));
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn an_answer_is_read_and_stopped() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.draw();
    desk.jobs();
    desk.click("Read aloud");
    let read = desk.jobs().pop();
    let Some(Job::ReadAloud { id, text, .. }) = read else {
        panic!("{read:?}");
    };
    assert!(!text.is_empty());
    assert!(desk.spot("Stop reading").is_some());
    desk.said(Report::ReadOut { id, trouble: None });
    assert!(desk.spot("Stop reading").is_none());

    desk.click("Read aloud");
    desk.keys("escape");
    assert!(desk.spot("Stop reading").is_none());
    assert!(desk.jobs().contains(&Job::StopReading));

    // A problem stands above the message box, with what helps.
    desk.click("Dictate");
    let Some(Job::Dictate { id }) = desk.jobs().pop() else {
        panic!("nothing listens");
    };
    let words = Err(Trouble {
        text: "The microphone could not be opened".into(),
        fix: Some(argentum_view::voice::Fix::Microphone),
    });
    desk.said(Report::Dictated { id, words });
    assert!(desk.spot("Microphone settings").is_some());
    desk.click("Dismiss");
    assert!(desk.spot("Microphone settings").is_none());
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn a_module_that_is_off_shows_no_button() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.draw();
    for (id, button) in [
        ("module.voice-input", "Dictate"),
        ("module.read-aloud", "Read aloud"),
    ] {
        assert!(desk.spot(button).is_some());
        desk.shell(|shell, _, cx| {
            let command = argentum_view::domain::AppCommand::SetHarnessCapabilityEnabled {
                capability_id: id.into(),
                enabled: false,
            };
            shell.desk().out.push(Order::App(command));
            shell.hear(Vec::new(), cx);
        });
        desk.draw();
        assert!(desk.spot(button).is_none(), "{button}");
    }
    assert!(desk.spot("Talk").is_none());
}

#[test]
#[cfg_attr(not(windows), ignore = "the voice modules are there on Windows only")]
fn a_voice_is_tried_removed_and_fetched_again() {
    let mut desk = Desk::new();
    desk.shell(|shell, window, cx| shell.show_settings(Some(Place::Voice), window, cx));
    desk.draw();
    desk.jobs();
    desk.click("Play");
    assert!(matches!(desk.jobs()[..], [Job::ReadAloud { .. }]));
    desk.click("Stop");
    assert_eq!(desk.jobs(), [Job::StopReading]);

    desk.click("Remove Warden Titan");
    assert_eq!(desk.jobs(), [], "it asks first");
    desk.click("Remove");
    assert!(desk.jobs().contains(&Job::RemoveVoice));
    let named = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            let settings = shell.settings().read(cx);
            settings.book().get("voice.name").word().to_owned()
        })
    };
    assert_eq!(named(&mut desk), "", "the system's voice reads now");

    desk.click("Get");
    assert_eq!(desk.jobs(), [], "it says what comes first");
    desk.click("Get");
    assert_eq!(desk.jobs(), [Job::GetVoice]);
    desk.pass(1);
    desk.click("Cancel");
    desk.pass(6);
    assert!(desk.spot("Get").is_some(), "it is not here");
    desk.click("Get");
    desk.click("Get");
    desk.pass(6);
    assert!(desk.spot("Remove Warden Titan").is_some());
}
