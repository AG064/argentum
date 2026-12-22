// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speaking a message and hearing a reply. Both use the speech engine of this
//! computer and both need their module on. Words only land in the message box:
//! nothing spoken is sent, approved or changed by voice.

use std::cell::RefCell;
use std::time::Duration;

use argentum_domain::modules::{READ_ALOUD_CAPABILITY, VOICE_INPUT_CAPABILITY};
use argentum_domain::HarnessSnapshot;
use argentum_speech::{SpeechError, Stop, LISTEN_LIMIT};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use crate::{App, MainWindow};

#[derive(Default)]
struct Voice {
    listening: Option<Stop>,
    clock: Option<Timer>,
    reading: Option<Stop>,
}

thread_local! {
    // The window lives on one thread, and so does what it is listening to.
    static VOICE: RefCell<Voice> = RefCell::default();
}

/// Turning a module off, here or anywhere else, ends what it was doing.
pub(crate) fn apply(window: &MainWindow, snapshot: &HarnessSnapshot) {
    let on = |id: &str| {
        snapshot
            .capabilities
            .iter()
            .any(|item| item.id == id && item.enabled)
    };
    let app = window.global::<App>();
    let (voice_input, read_aloud) = (on(VOICE_INPUT_CAPABILITY), on(READ_ALOUD_CAPABILITY));
    app.set_voice_input_on(voice_input);
    app.set_read_aloud_on(read_aloud);
    VOICE.with_borrow(|voice| {
        if let Some(stop) = voice.listening.as_ref().filter(|_| !voice_input) {
            stop.stop();
        }
        if let Some(stop) = voice.reading.as_ref().filter(|_| !read_aloud) {
            stop.stop();
        }
    });
}

pub(crate) fn connect(window: &MainWindow) {
    let weak = window.as_weak();
    window.global::<App>().on_toggle_voice(move || {
        if let Some(window) = weak.upgrade() {
            toggle_listening(&window);
        }
    });
    let weak = window.as_weak();
    window.global::<App>().on_read_aloud(move |id, text| {
        if let Some(window) = weak.upgrade() {
            toggle_reading(&window, id, text);
        }
    });
}

fn toggle_listening(window: &MainWindow) {
    let app = window.global::<App>();
    let running = VOICE.with_borrow(|voice| voice.listening.clone());
    if let Some(stop) = running {
        stop.stop();
        app.set_voice_state("working".into());
        return;
    }
    if !app.get_voice_input_on() {
        return;
    }
    // Otherwise the microphone would hear the reply being read.
    stop_reading();
    let stop = Stop::default();
    app.set_voice_state("listening".into());
    app.set_voice_seconds(0);
    app.set_voice_notice(SharedString::default());
    let clock = Timer::default();
    let weak = window.as_weak();
    clock.start(TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(window) = weak.upgrade() {
            let app = window.global::<App>();
            app.set_voice_seconds(app.get_voice_seconds() + 1);
        }
    });
    VOICE.with_borrow_mut(|voice| {
        voice.listening = Some(stop.clone());
        voice.clock = Some(clock);
    });
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let heard = argentum_speech::listen(&stop, LISTEN_LIMIT);
        let _ = weak.upgrade_in_event_loop(move |window| finish_listening(&window, heard));
    });
}

fn finish_listening(window: &MainWindow, heard: Result<String, SpeechError>) {
    VOICE.with_borrow_mut(|voice| {
        voice.listening = None;
        voice.clock = None;
    });
    let app = window.global::<App>();
    app.set_voice_state("idle".into());
    match heard {
        Ok(words) => {
            app.set_draft(with_words(&app.get_draft(), &words).into());
            app.set_voice_notice("Added to your message. Not sent.".into());
        }
        Err(error) => app.set_voice_notice(format!("{error}.").into()),
    }
}

/// The message with the spoken words at its end, on the same line.
fn with_words(draft: &str, words: &str) -> String {
    if draft.is_empty() || draft.ends_with(char::is_whitespace) {
        format!("{draft}{words}")
    } else {
        format!("{draft} {words}")
    }
}

fn stop_reading() {
    VOICE.with_borrow(|voice| {
        if let Some(stop) = &voice.reading {
            stop.stop();
        }
    });
}

fn toggle_reading(window: &MainWindow, id: SharedString, text: SharedString) {
    let app = window.global::<App>();
    let same = app.get_reading_id() == id;
    stop_reading();
    app.set_reading_id(SharedString::default());
    if same || !app.get_read_aloud_on() || app.get_voice_state() != "idle" {
        return;
    }
    let stop = Stop::default();
    VOICE.with_borrow_mut(|voice| voice.reading = Some(stop.clone()));
    app.set_reading_id(id.clone());
    app.set_voice_notice(SharedString::default());
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let read = argentum_speech::speak(&text, &stop);
        let _ = weak.upgrade_in_event_loop(move |window| finish_reading(&window, &id, read));
    });
}

fn finish_reading(window: &MainWindow, id: &str, read: Result<(), SpeechError>) {
    let app = window.global::<App>();
    // Another reply may be read by now.
    if app.get_reading_id() == id {
        app.set_reading_id(SharedString::default());
        VOICE.with_borrow_mut(|voice| voice.reading = None);
    }
    if let Err(error) = read {
        app.set_voice_notice(format!("{error}.").into());
    }
}

#[cfg(test)]
pub(crate) fn spoken_words_join_the_message_and_send_nothing(window: &MainWindow) {
    let app = window.global::<App>();
    assert_eq!(with_words("", "hello"), "hello");
    assert_eq!(with_words("line\n", "hello"), "line\nhello");
    app.set_draft("Check".into());
    app.set_voice_state("listening".into());
    finish_listening(window, Ok("the tests".into()));
    assert_eq!(app.get_draft(), "Check the tests");
    assert_eq!(app.get_voice_state(), "idle");
    finish_listening(window, Err(SpeechError::NothingHeard));
    assert_eq!(app.get_draft(), "Check the tests");
    assert_eq!(app.get_voice_notice(), "No speech was recognized.");
    // Off: the button does nothing, so the microphone cannot open.
    app.set_voice_input_on(false);
    toggle_listening(window);
    assert_eq!(app.get_voice_state(), "idle");
    assert!(VOICE.with_borrow(|voice| voice.listening.is_none()));
    app.set_read_aloud_on(false);
    toggle_reading(window, "m1".into(), "text".into());
    assert!(app.get_reading_id().is_empty());
    app.set_reading_id("m2".into());
    finish_reading(window, "m1", Ok(()));
    assert_eq!(app.get_reading_id(), "m2");
    app.set_reading_id(SharedString::default());
    app.set_draft(SharedString::default());
    app.set_voice_notice(SharedString::default());
}
