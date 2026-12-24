// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speaking a message and hearing a reply. Both use the speech engine of this
//! computer and both need their module on. Words land in the message box and are
//! not sent. Only Live, which the owner starts for that, sends each phrase as it
//! ends. No spoken word approves or changes anything.

use std::cell::RefCell;
use std::time::Duration;

use argentum_domain::modules::{
    ModuleSettings, VoiceChoice, READ_ALOUD, READ_ALOUD_CAPABILITY, VOICE_INPUT_CAPABILITY,
};
use argentum_domain::{
    AppCommand, ConversationMessage, ConversationRole, HarnessSnapshot, RunId, TaskLifecycle,
};
use argentum_speech::{Live, LiveWish, Manner, SpeechError, Stop, LISTEN_LIMIT};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{App, MainWindow};

/// The id a sample is read under, in place of a reply's.
const SAMPLE_ID: &str = "sample";
const SAMPLE: &str = "Hello, I am Argentum. The tests passed, and two files changed.";

#[derive(Default)]
struct Voice {
    listening: Option<Stop>,
    live: Option<Live>,
    /// Heard live while a message was on its way, so its run can get them.
    waiting: Vec<String>,
    clock: Option<Timer>,
    reading: Option<Stop>,
    choice: VoiceChoice,
    /// A finished run whose reply is still to be read.
    due: Option<RunId>,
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
    if read_aloud && !app.get_read_aloud_on() {
        crate::dispatch_now(AppCommand::LoadModuleSettings);
    }
    app.set_voice_input_on(voice_input);
    app.set_read_aloud_on(read_aloud);
    VOICE.with_borrow(|voice| {
        if let Some(stop) = voice.listening.as_ref().filter(|_| !voice_input) {
            stop.stop();
        }
        if let Some(live) = voice.live.as_ref().filter(|_| !voice_input) {
            live.stop.stop();
        }
        if let Some(stop) = voice.reading.as_ref().filter(|_| !read_aloud) {
            stop.stop();
        }
    });
}

/// Shows the saved choices, and uses them from the next reply on.
pub(crate) fn apply_settings(window: &MainWindow, settings: &ModuleSettings) {
    let choice = VoiceChoice::from_settings(settings);
    let app = window.global::<App>();
    app.set_voice_name(choice.voice.as_str().into());
    app.set_voice_speed(choice.speed);
    app.set_voice_pitch(choice.pitch);
    app.set_voice_every_reply(choice.every_reply);
    VOICE.with_borrow_mut(|voice| voice.choice = choice);
}

/// Work began, so its reply will be read soon if the owner chose that. Loads the voice
/// meanwhile, once for each run.
pub(crate) fn prepare(window: &MainWindow) {
    if window.get_running() || !window.global::<App>().get_read_aloud_on() {
        return;
    }
    let choice = VOICE.with_borrow(|voice| voice.choice.clone());
    if choice.every_reply {
        std::thread::spawn(move || argentum_speech::prepare(&manner(&choice)));
    }
}

fn manner(choice: &VoiceChoice) -> Manner {
    Manner {
        voice: choice.voice.clone(),
        speed: choice.speed,
        pitch: choice.pitch,
    }
}

/// A run of the open session ended. Its reply is read if the owner chose that.
pub(crate) fn run_ended(
    window: &MainWindow,
    run: RunId,
    lifecycle: TaskLifecycle,
    messages: &[std::sync::Arc<ConversationMessage>],
) {
    let wanted = lifecycle == TaskLifecycle::Complete
        && window.global::<App>().get_read_aloud_on()
        && VOICE.with_borrow(|voice| voice.choice.every_reply);
    VOICE.with_borrow_mut(|voice| voice.due = wanted.then_some(run));
    read_due(window, messages);
}

/// The stored reply may arrive after the run ended, so both look for it.
pub(crate) fn read_due(window: &MainWindow, messages: &[std::sync::Arc<ConversationMessage>]) {
    let Some(run) = VOICE.with_borrow(|voice| voice.due) else {
        return;
    };
    let reply = messages.iter().rev().find(|message| {
        message.run_id == run && matches!(message.role, ConversationRole::Assistant)
    });
    if let Some(reply) = reply {
        VOICE.with_borrow_mut(|voice| voice.due = None);
        let id = SharedString::from(reply.id.to_string());
        if window.global::<App>().get_reading_id() != id {
            toggle_reading(window, id, reply.text.as_str().into());
        }
    }
}

/// The reader moved to another session: what was due there is not read here.
pub(crate) fn forget_due() {
    VOICE.with_borrow_mut(|voice| voice.due = None);
}

fn load_voices(window: &MainWindow) {
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let names = argentum_speech::voices().unwrap_or_default();
        let _ = weak.upgrade_in_event_loop(move |window| {
            let names = names
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>();
            window
                .global::<App>()
                .set_voice_names(ModelRc::new(VecModel::from(names)));
        });
    });
}

pub(crate) fn connect(window: &MainWindow, dispatch: impl Fn(AppCommand) + 'static) {
    let app = window.global::<App>();
    let weak = window.as_weak();
    app.on_voice_list(move || {
        if let Some(window) = weak.upgrade() {
            load_voices(&window);
        }
    });
    app.on_voice_set(move |key, value| {
        dispatch(AppCommand::SetModuleSetting {
            module_id: READ_ALOUD.id.into(),
            key: key.into(),
            value: value.into(),
        });
    });
    let weak = window.as_weak();
    app.on_voice_sample(move || {
        if let Some(window) = weak.upgrade() {
            toggle_reading(&window, SAMPLE_ID.into(), SAMPLE.into());
        }
    });
    let weak = window.as_weak();
    window.global::<App>().on_toggle_voice(move || {
        if let Some(window) = weak.upgrade() {
            toggle_listening(&window);
        }
    });
    let weak = window.as_weak();
    window.global::<App>().on_toggle_live(move || {
        if let Some(window) = weak.upgrade() {
            toggle_live(&window);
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

fn toggle_live(window: &MainWindow) {
    let app = window.global::<App>();
    if let Some(live) = VOICE.with_borrow(|voice| voice.live.clone()) {
        live.stop.stop();
        return;
    }
    if !app.get_voice_input_on() || app.get_voice_state() != "idle" {
        return;
    }
    stop_reading();
    let live = Live::default();
    app.set_voice_state("live".into());
    app.set_voice_notice(SharedString::default());
    VOICE.with_borrow_mut(|voice| voice.live = Some(live.clone()));
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let phrase_window = weak.clone();
        let ended = argentum_speech::listen_live(&live, &mut |phrase| {
            let live = live.clone();
            let _ = phrase_window.upgrade_in_event_loop(move |window| {
                // Said before the owner pressed Stop, but handled after it.
                if !live.stop.is_stopped() {
                    heard_live(&window, &phrase);
                }
            });
        });
        let quiet = !live.stop.is_stopped();
        let _ = weak.upgrade_in_event_loop(move |window| finish_live(&window, ended, quiet));
    });
}

/// A phrase starts a run, or becomes a note for the one at work.
fn heard_live(window: &MainWindow, phrase: &str) {
    let app = window.global::<App>();
    let running = window.get_running();
    match argentum_speech::live_wish(phrase, running) {
        None => {}
        Some(LiveWish::StopRun) => {
            VOICE.with_borrow_mut(|voice| voice.waiting.clear());
            app.invoke_cancel_run(app.get_active_run_id());
        }
        Some(LiveWish::Say(words)) if window.get_submission_pending() && !running => {
            let first = VOICE.with_borrow_mut(|voice| {
                voice.waiting.push(words);
                voice.waiting.len() == 1
            });
            if first {
                wait_for_submission(window);
            }
        }
        Some(LiveWish::Say(words)) if running => {
            app.invoke_steer_run(app.get_active_run_id(), words.into());
        }
        Some(LiveWish::Say(words)) => app.invoke_submit_task(words.into()),
    }
}

fn wait_for_submission(window: &MainWindow) {
    let weak = window.as_weak();
    Timer::single_shot(Duration::from_millis(100), move || {
        if let Some(window) = weak.upgrade() {
            if window.get_submission_pending() && !window.get_running() {
                wait_for_submission(&window);
            } else {
                submission_settled(&window);
            }
        }
    });
}

/// The message on its way became a run, or did not. What was said meanwhile goes on.
fn submission_settled(window: &MainWindow) {
    let waiting = VOICE.with_borrow_mut(|voice| {
        let live = voice
            .live
            .as_ref()
            .is_some_and(|live| !live.stop.is_stopped());
        let waiting = std::mem::take(&mut voice.waiting);
        if live {
            waiting
        } else {
            Vec::new()
        }
    });
    if !waiting.is_empty() {
        heard_live(window, &waiting.join(" "));
    }
}

fn finish_live(window: &MainWindow, ended: Result<(), SpeechError>, quiet: bool) {
    VOICE.with_borrow_mut(|voice| {
        voice.live = None;
        voice.waiting.clear();
    });
    let app = window.global::<App>();
    app.set_voice_state("idle".into());
    match ended {
        Err(error) => app.set_voice_notice(format!("{error}.").into()),
        Ok(()) if quiet => {
            app.set_voice_notice("Live stopped after five minutes without a word.".into());
        }
        Ok(()) => {}
    }
}

/// While a reply is read, live listening waits, or it would hear the reply.
fn hold_live(held: bool) {
    VOICE.with_borrow(|voice| {
        if let Some(live) = &voice.live {
            live.hold(held);
        }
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
    let state = app.get_voice_state();
    if same || !app.get_read_aloud_on() || (state != "idle" && state != "live") {
        return;
    }
    hold_live(true);
    let stop = Stop::default();
    let manner = VOICE.with_borrow_mut(|voice| {
        voice.reading = Some(stop.clone());
        manner(&voice.choice)
    });
    app.set_reading_id(id.clone());
    app.set_voice_notice(SharedString::default());
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let read = argentum_speech::speak(&text, &manner, &stop);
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
    if app.get_reading_id().is_empty() {
        hold_live(false);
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
    toggle_live(window);
    assert!(VOICE.with_borrow(|voice| voice.live.is_none()));
    // Live: words said while a message is on its way wait for its run, and none
    // are kept once live has ended.
    let live = Live::default();
    VOICE.with_borrow_mut(|voice| voice.live = Some(live.clone()));
    let sent = std::rc::Rc::new(RefCell::new(Vec::new()));
    let record = sent.clone();
    app.on_submit_task(move |text| record.borrow_mut().push(text.to_string()));
    window.set_submission_pending(true);
    heard_live(window, "and then");
    heard_live(window, "close it");
    assert!(sent.borrow().is_empty());
    window.set_submission_pending(false);
    submission_settled(window);
    assert_eq!(*sent.borrow(), ["and then close it"]);
    window.set_submission_pending(true);
    heard_live(window, "too late");
    live.stop.stop();
    window.set_submission_pending(false);
    submission_settled(window);
    assert_eq!(sent.borrow().len(), 1);
    finish_live(window, Ok(()), true);
    assert!(app.get_voice_notice().contains("five minutes"));
    app.set_read_aloud_on(false);
    toggle_reading(window, "m1".into(), "text".into());
    assert!(app.get_reading_id().is_empty());
    apply_settings(
        window,
        &[(
            READ_ALOUD.id.to_owned(),
            [("voice", "Zira"), ("speed", "3"), ("every-reply", "true")]
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .into(),
        )]
        .into(),
    );
    assert_eq!(
        (app.get_voice_name().as_str(), app.get_voice_speed()),
        ("Zira", 3)
    );
    assert!(app.get_voice_every_reply());
    // The module is off, so a finished run reads nothing.
    let run = RunId::new_v4();
    run_ended(window, run, TaskLifecycle::Complete, &[]);
    assert!(VOICE.with_borrow(|voice| voice.due.is_none()));
    // On: the reply is due until it is stored, and only after a finished run.
    app.set_read_aloud_on(true);
    run_ended(window, run, TaskLifecycle::Failed, &[]);
    assert!(VOICE.with_borrow(|voice| voice.due.is_none()));
    run_ended(window, run, TaskLifecycle::Complete, &[]);
    assert_eq!(VOICE.with_borrow(|voice| voice.due), Some(run));
    forget_due();
    assert!(VOICE.with_borrow(|voice| voice.due.is_none()));
    app.set_read_aloud_on(false);
    apply_settings(window, &ModuleSettings::new());
    app.set_reading_id("m2".into());
    finish_reading(window, "m1", Ok(()));
    assert_eq!(app.get_reading_id(), "m2");
    app.set_reading_id(SharedString::default());
    app.set_draft(SharedString::default());
    app.set_voice_notice(SharedString::default());
}
