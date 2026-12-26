// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The microphone and the speakers with a stand-in: it makes no sound and opens no
//! microphone.

use argentum_speech::{Live, Manner as Sound, SpeechError, Stop};
use argentum_view::voice::{Ear, Fix, Heard, Reading, SAMPLE, Voice};

use super::*;

/// Writes down what it is asked for, and goes on until it is stopped.
#[derive(Default)]
pub struct Silent {
    did: Mutex<Vec<String>>,
    /// How many use the microphone and the speakers now, and the most there were.
    open: Mutex<[(usize, usize); 2]>,
    /// The sentences of live talk that are still to come.
    says: Mutex<Vec<&'static str>>,
    broken: AtomicBool,
}

const MICROPHONE: usize = 0;
const SPEAKERS: usize = 1;

impl Silent {
    fn note(&self, what: String) {
        self.did.lock().expect("the notes").push(what);
    }

    fn did(&self) -> Vec<String> {
        self.did.lock().expect("the notes").clone()
    }

    fn uses(&self, which: usize, on: bool) {
        let mut open = self.open.lock().expect("the count");
        let (now, most) = &mut open[which];
        if on {
            *now += 1;
        } else {
            *now -= 1;
        }
        *most = (*most).max(*now);
    }

    fn until(stop: &Stop) {
        while !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(2));
        }
        // Closing takes a moment.
        std::thread::sleep(Duration::from_millis(30));
    }
}

impl Speech for Silent {
    fn voices(&self) -> Result<Vec<String>, SpeechError> {
        Ok(vec!["Test voice".into()])
    }

    fn listen(&self, stop: &Stop) -> Result<String, SpeechError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(SpeechError::NoMicrophone);
        }
        self.uses(MICROPHONE, true);
        self.note("listens".into());
        Self::until(stop);
        self.uses(MICROPHONE, false);
        Ok("Add a test.".into())
    }

    fn talk(&self, live: &Live, phrase: &mut dyn FnMut(String)) -> Result<(), SpeechError> {
        self.uses(MICROPHONE, true);
        self.note("talks".into());
        while !live.stop.is_stopped() {
            let next = if live.is_held() {
                None
            } else {
                self.says.lock().expect("the sentences").pop()
            };
            if let Some(next) = next {
                phrase(next.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        phrase("Said too late".into());
        self.uses(MICROPHONE, false);
        Ok(())
    }

    fn speak(&self, text: &str, sound: &Sound, stop: &Stop) -> Result<(), SpeechError> {
        self.uses(SPEAKERS, true);
        self.note(format!("{}: {text}", sound.voice));
        Self::until(stop);
        self.uses(SPEAKERS, false);
        Ok(())
    }

    fn prepare(&self, _: &Sound) {}
}

/// A window's voice with the real host.
struct Spoken {
    room: Room,
    voice: Voice,
    heard: Vec<Heard>,
}

impl Spoken {
    fn new() -> Self {
        let mut voice = Voice::default();
        voice.allow(true, true);
        Self {
            room: Room::empty(),
            voice,
            heard: Vec::new(),
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, is: impl Fn(&Self) -> bool) {
        let began = Instant::now();
        while !is(self) {
            self.room.desk.out.append(&mut self.voice.out);
            self.room.pump();
            for report in std::mem::take(&mut self.room.reports) {
                self.heard.extend(self.voice.hear(&report));
            }
            assert!(began.elapsed() < TIME, "waited for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn silent(&self) -> Arc<Silent> {
        self.room.silent.clone()
    }
}

#[test]
fn what_is_dictated_comes_back_as_words() {
    let mut spoken = Spoken::new();
    let silent = spoken.silent();
    spoken.voice.dictate(0);
    let open = silent.clone();
    spoken.until("the microphone", move |_| open.did() == ["listens"]);
    spoken.voice.dictate(0);
    spoken.until("the words", |spoken| spoken.voice.ear() == Ear::Closed);
    assert_eq!(spoken.heard, [Heard::Write("Add a test.".into())]);

    // Started and stopped in one breath: the stop is not lost.
    for _ in 0..20 {
        spoken.voice.dictate(0);
        spoken.voice.close_ear();
    }
    spoken.voice.dictate(0);
    spoken.voice.dictate(0);
    spoken.until("the end", |spoken| spoken.voice.ear() == Ear::Closed);
    let most = silent.open.lock().expect("the count")[MICROPHONE];
    assert_eq!(most, (0, 1), "there is one microphone");

    silent.broken.store(true, Ordering::SeqCst);
    spoken.voice.dictate(0);
    spoken.until("the reason", |spoken| spoken.voice.trouble().is_some());
    let trouble = spoken.voice.trouble().expect("a reason");
    assert_eq!(trouble.text, "The microphone could not be opened");
    assert_eq!(trouble.fix, Some(Fix::Microphone));
}

#[test]
fn live_talk_does_not_hear_what_is_read() {
    let mut spoken = Spoken::new();
    let silent = spoken.silent();
    spoken.voice.talk();
    silent
        .says
        .lock()
        .expect("the sentences")
        .push("Run the tests.");
    spoken.until("a sentence", |spoken| spoken.voice.to_send().is_some());
    assert_eq!(spoken.voice.to_send().as_deref(), Some("Run the tests."));
    spoken.voice.sent();

    spoken.voice.read(Reading::Sample, SAMPLE);
    let reads = silent.clone();
    spoken.until("the voice", move |_| reads.did().len() == 2);
    silent
        .says
        .lock()
        .expect("the sentences")
        .push("Hello, I am Argentum.");
    std::thread::sleep(Duration::from_millis(60));
    spoken.until("nothing", |_| true);
    assert_eq!(spoken.voice.to_send(), None, "it heard itself");
    // It listens again after that.
    spoken.voice.stop_reading();
    spoken.until("the sentence", |spoken| spoken.voice.to_send().is_some());

    spoken.voice.sent();
    spoken.voice.talk();
    let closed = silent.clone();
    spoken.until("the end", move |_| {
        closed.open.lock().expect("the count")[MICROPHONE].0 == 0
    });
    spoken.until("nothing", |_| true);
    assert_eq!(spoken.voice.to_send(), None, "it was said after the end");
    assert_eq!((spoken.voice.trouble(), spoken.heard.len()), (None, 0));
}

#[test]
fn one_voice_speaks_and_closing_ends_it() {
    let mut spoken = Spoken::new();
    let silent = spoken.silent();
    for ix in 0..5 {
        let what = Reading::Reply(uuid::Uuid::new_v4());
        spoken.voice.read(what, &format!("Answer {ix}"));
    }
    let reads = silent.clone();
    spoken.until("the last answer", move |_| {
        reads.did().last().is_some_and(|last| last == ": Answer 4")
    });
    assert_eq!(silent.open.lock().expect("the count")[SPEAKERS], (1, 1));
    spoken.voice.dictate(0);
    let open = silent.clone();
    spoken.until("the microphone", move |_| {
        open.open.lock().expect("the count")[MICROPHONE].0 == 1
    });
    spoken.voice.read(Reading::Sample, SAMPLE);
    spoken.until("the sample", |spoken| spoken.voice.ear() == Ear::Closed);
    spoken.voice.talk();
    spoken.voice.out.clear();
    // The window closes in the middle of it.
    let began = Instant::now();
    spoken.room.host.take().expect("open").close();
    assert!(began.elapsed() < Duration::from_secs(20));
    let open = *silent.open.lock().expect("the count");
    assert_eq!((open[MICROPHONE].0, open[SPEAKERS].0), (0, 0));
}

#[test]
fn the_voices_of_this_computer_are_listed() {
    let mut room = Room::empty();
    room.does(Job::LoadVoices);
    assert_eq!(room.known.voices, ["Test voice"]);
    let own = room.known.own_voice.as_ref();
    assert_eq!(own.is_some(), argentum_speech::own_voice_supported());
    if let Some(own) = own {
        assert_eq!(own.stage, argentum_view::voice::Stage::Absent);
        assert!(own.bytes > 100_000_000 && !own.license.is_empty());
    }
}
