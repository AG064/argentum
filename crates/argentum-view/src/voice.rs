// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speaking a message and hearing a reply.
//!
//! Dictated words land in the message box and are not sent. Only live talk, which the
//! owner starts for that, sends each sentence as it ends. No spoken word approves or
//! changes anything: "stop" ends a run, and all others are words for the agent.

use argentum_domain::{modules::VoiceChoice, RunId};

use crate::{
    desk::{Desk, Order},
    jobs::{Job, Report},
    turn::{Outcome, Phase, Step, Turn},
};

/// Read when a voice is tried out.
pub const SAMPLE: &str = "Hello, I am Argentum. The tests passed, and two files changed.";

/// How something is read aloud.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Manner {
    /// Empty for the voice the system is set to.
    pub voice: String,
    pub speed: i32,
    pub pitch: i32,
}

/// What somebody said while talking live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spoken {
    /// Only "stop", or a word like it.
    Stop,
    Words(String),
}

/// Where a problem with the voice can be solved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// The page of the system for the microphone, and the one for speech.
    Microphone,
    Speech,
    /// Argentum's own settings of the voice.
    Voice,
}

impl Fix {
    pub fn label(self) -> &'static str {
        match self {
            Self::Microphone => tr!("Microphone settings"),
            Self::Speech => tr!("Speech settings"),
            Self::Voice => tr!("Voice settings"),
        }
    }

    /// The page of Windows. Nothing for a page of Argentum.
    pub const fn page(self) -> Option<&'static str> {
        match self {
            Self::Microphone => Some("ms-settings:privacy-microphone"),
            Self::Speech => Some("ms-settings:speech"),
            Self::Voice => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trouble {
    pub text: String,
    pub fix: Option<Fix>,
}

/// Argentum's own voice, which is a download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnVoice {
    pub name: String,
    pub bytes: u64,
    /// Where it comes from, and under which license.
    pub from: String,
    pub license: String,
    pub stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Absent,
    /// How many bytes are here.
    Coming(u64),
    Here,
}

/// What the microphone is open for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ear {
    #[default]
    Closed,
    /// A message is dictated, since then in milliseconds.
    Dictating(i64),
    /// The microphone is closed, and the last words are being written down.
    Writing,
    /// Every sentence is sent.
    Live,
}

/// What is read aloud: the reply of a run, or the sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Reply(RunId),
    Sample,
}

/// What the window does with something heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// Goes to the end of the message that is being written.
    Write(String),
    StopRun,
    /// Nothing to act on, only to say.
    Tell(&'static str),
}

/// What the voice does now. The window acts on it, and the host does the work.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voice {
    listens: bool,
    speaks: bool,
    choice: VoiceChoice,
    ear: Ear,
    /// The work the open microphone belongs to. A report of an earlier one is late.
    ear_id: u64,
    reading: Option<(u64, Reading)>,
    last: u64,
    /// The run whose reply may be read when it ends.
    follows: Option<RunId>,
    /// Sentences that were said live and are not sent yet.
    waiting: Vec<String>,
    trouble: Option<Trouble>,
    /// What the host has to do.
    pub out: Vec<Order>,
}

impl Voice {
    pub const fn listens(&self) -> bool {
        self.listens
    }

    pub const fn speaks(&self) -> bool {
        self.speaks
    }

    pub const fn ear(&self) -> Ear {
        self.ear
    }

    pub fn reading(&self) -> Option<Reading> {
        self.reading.map(|(_, what)| what)
    }

    pub const fn trouble(&self) -> Option<&Trouble> {
        self.trouble.as_ref()
    }

    pub fn close_trouble(&mut self) {
        self.trouble = None;
    }

    fn job(&mut self, job: Job) {
        self.out.push(Order::Job(job));
    }

    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }

    fn manner(&self) -> Manner {
        Manner {
            voice: self.choice.voice.clone(),
            speed: self.choice.speed,
            pitch: self.choice.pitch,
        }
    }

    /// Takes which modules are on. One that was turned off ends what it did.
    pub fn allow(&mut self, listens: bool, speaks: bool) {
        self.listens = listens;
        self.speaks = speaks;
        if !listens {
            self.close_ear();
        }
        if !speaks {
            self.stop_reading();
        }
    }

    /// Takes how Argentum sounds, from the next reply on.
    pub fn choose(&mut self, choice: VoiceChoice) {
        self.choice = choice;
    }

    /// Another project is open. The host has let go of everything.
    pub fn start_over(&mut self) {
        *self = Self {
            last: self.last,
            ..Self::default()
        };
    }

    // Listening

    /// Starts to write down what is said, or ends it and keeps the words.
    pub fn dictate(&mut self, now: i64) {
        match self.ear {
            Ear::Dictating(_) => {
                self.ear = Ear::Writing;
                self.job(Job::StopListening);
            }
            Ear::Closed if self.listens => {
                self.open_ear(Ear::Dictating(now));
                self.job(Job::Dictate { id: self.ear_id });
            }
            _ => {}
        }
    }

    /// Starts to send every sentence, or ends it.
    pub fn talk(&mut self) {
        match self.ear {
            Ear::Live => self.close_ear(),
            Ear::Closed if self.listens => {
                self.open_ear(Ear::Live);
                self.job(Job::TalkLive { id: self.ear_id });
            }
            _ => {}
        }
    }

    fn open_ear(&mut self, ear: Ear) {
        // Else the microphone would hear the reply that is read.
        self.stop_reading();
        self.trouble = None;
        self.waiting.clear();
        self.ear_id = self.next();
        self.ear = ear;
    }

    /// Closes the microphone. What was dictated is thrown away.
    pub fn close_ear(&mut self) {
        if self.ear != Ear::Closed {
            self.ear = Ear::Closed;
            self.waiting.clear();
            self.job(Job::StopListening);
        }
    }

    /// The sentences that were said live and wait to be sent, as one message.
    pub fn to_send(&self) -> Option<String> {
        (!self.waiting.is_empty()).then(|| self.waiting.join(" "))
    }

    /// They were taken.
    pub fn sent(&mut self) {
        self.waiting.clear();
    }

    // Reading aloud

    /// Reads something, or stops when it is what is being read.
    pub fn read(&mut self, what: Reading, text: &str) {
        let same = self.reading() == Some(what);
        self.stop_reading();
        if same || !self.speaks {
            return;
        }
        match self.ear {
            // The words so far are kept.
            Ear::Dictating(now) => self.dictate(now),
            Ear::Closed | Ear::Writing | Ear::Live => {}
        }
        self.trouble = None;
        let id = self.next();
        self.reading = Some((id, what));
        self.job(Job::ReadAloud {
            id,
            text: text.to_owned(),
            manner: self.manner(),
        });
    }

    pub fn stop_reading(&mut self) {
        if self.reading.take().is_some() {
            self.job(Job::StopReading);
        }
    }

    const fn reads_replies(&self) -> bool {
        self.speaks && self.choice.every_reply
    }

    /// Follows the run of the open chat, and reads its reply if every reply is wanted.
    pub fn watch(&mut self, desk: &Desk) {
        let now = desk.working();
        if let Some(before) = self.follows.filter(|before| now != Some(*before)) {
            let at = desk.entries().iter().position(|entry| entry.run == before);
            let turn = at.and_then(|ix| desk.turn(ix));
            match turn.as_deref().map(reply) {
                Some(Reply::Is(text)) => {
                    // Nobody is talked over while they dictate.
                    if self.reads_replies() && !matches!(self.ear, Ear::Dictating(_) | Ear::Writing)
                    {
                        self.read(Reading::Reply(before), text);
                    }
                }
                Some(Reply::Later) if now.is_none() => return,
                _ => {}
            }
        }
        if self.follows != now {
            self.follows = now;
            if now.is_some() && self.reads_replies() {
                self.job(Job::PrepareVoice(self.manner()));
            }
        }
    }

    // What the host says

    pub fn hear(&mut self, report: &Report) -> Option<Heard> {
        match report {
            Report::Dictated { id, words } if *id == self.ear_id => match self.ear {
                Ear::Dictating(_) | Ear::Writing => {
                    self.ear = Ear::Closed;
                    match words {
                        Ok(words) if words.trim().is_empty() => {
                            Some(Heard::Tell(tr!("Nothing was heard")))
                        }
                        Ok(words) => Some(Heard::Write(words.trim().to_owned())),
                        Err(trouble) => {
                            self.trouble = Some(trouble.clone());
                            None
                        }
                    }
                }
                Ear::Closed | Ear::Live => None,
            },
            Report::Phrase { id, said } if *id == self.ear_id && self.ear == Ear::Live => {
                match said {
                    Spoken::Stop => {
                        self.waiting.clear();
                        Some(Heard::StopRun)
                    }
                    Spoken::Words(words) => {
                        self.waiting.push(words.clone());
                        None
                    }
                }
            }
            Report::TalkEnded { id, trouble } if *id == self.ear_id && self.ear == Ear::Live => {
                self.ear = Ear::Closed;
                self.trouble.clone_from(trouble);
                None
            }
            Report::ReadOut { id, trouble } => {
                if self.reading.is_some_and(|(reading, _)| reading == *id) {
                    self.reading = None;
                    self.trouble.clone_from(trouble);
                }
                None
            }
            _ => None,
        }
    }
}

enum Reply<'a> {
    Is(&'a str),
    /// The run is over, and its last words are still on their way.
    Later,
    None,
}

fn reply(turn: &Turn) -> Reply<'_> {
    match turn.phase {
        Phase::Working | Phase::Waiting => Reply::Later,
        Phase::Ended(Outcome::Done) => match turn.answer().map(|number| &turn.steps()[number].1) {
            Some(Step::Said { text, .. }) if turn.is_report(text) => Reply::None,
            Some(Step::Said { text, .. }) => Reply::Is(text),
            _ => Reply::Later,
        },
        Phase::Ended(_) => Reply::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice() -> Voice {
        Voice {
            listens: true,
            speaks: true,
            ..Voice::default()
        }
    }

    fn jobs(voice: &mut Voice) -> Vec<Job> {
        let orders = std::mem::take(&mut voice.out);
        let jobs = orders.into_iter().map(|order| match order {
            Order::Job(job) => job,
            other => panic!("only jobs: {other:?}"),
        });
        jobs.collect()
    }

    fn trouble() -> Trouble {
        Trouble {
            text: "The microphone could not be opened".into(),
            fix: Some(Fix::Microphone),
        }
    }

    #[test]
    fn dictated_words_go_to_the_message_and_nowhere_else() {
        let mut voice = voice();
        voice.dictate(5);
        assert_eq!(voice.ear(), Ear::Dictating(5));
        assert_eq!(jobs(&mut voice), [Job::Dictate { id: 1 }]);
        voice.dictate(9);
        assert_eq!(voice.ear(), Ear::Writing);
        assert_eq!(jobs(&mut voice), [Job::StopListening]);
        // A third press in the meantime does nothing.
        voice.dictate(9);
        assert_eq!(jobs(&mut voice), []);
        let words = Ok(" Add a test. ".to_owned());
        let heard = voice.hear(&Report::Dictated { id: 1, words });
        assert_eq!(heard, Some(Heard::Write("Add a test.".into())));
        assert_eq!((voice.ear(), voice.to_send()), (Ear::Closed, None));
        assert_eq!(jobs(&mut voice), []);
    }

    #[test]
    fn words_that_were_thrown_away_do_not_come_back() {
        let mut voice = voice();
        voice.dictate(0);
        voice.close_ear();
        assert_eq!(voice.ear(), Ear::Closed);
        assert_eq!(
            jobs(&mut voice),
            [Job::Dictate { id: 1 }, Job::StopListening]
        );
        let late = |id| Report::Dictated {
            id,
            words: Ok("Delete it".into()),
        };
        assert_eq!(voice.hear(&late(1)), None);
        // Nor do they land in the next message.
        voice.dictate(0);
        assert_eq!(voice.hear(&late(1)), None);
        assert_eq!(voice.ear(), Ear::Dictating(0));
        assert_eq!(voice.hear(&late(2)), Some(Heard::Write("Delete it".into())));
    }

    #[test]
    fn a_microphone_that_does_not_open_says_why() {
        let mut voice = voice();
        voice.dictate(0);
        let id = 1;
        let words = Err(trouble());
        assert_eq!(voice.hear(&Report::Dictated { id, words }), None);
        assert_eq!(voice.ear(), Ear::Closed);
        assert_eq!(voice.trouble(), Some(&trouble()));
        // The next try starts without it.
        voice.dictate(0);
        assert_eq!(voice.trouble(), None);
        let words = Ok("  ".into());
        let heard = voice.hear(&Report::Dictated { id: 2, words });
        assert_eq!(heard, Some(Heard::Tell("Nothing was heard")));
    }

    #[test]
    fn live_talk_keeps_what_was_said_until_it_is_sent() {
        let mut voice = voice();
        voice.talk();
        assert_eq!(jobs(&mut voice), [Job::TalkLive { id: 1 }]);
        let say = |words: &str| Report::Phrase {
            id: 1,
            said: Spoken::Words(words.into()),
        };
        assert_eq!(voice.hear(&say("Run the tests.")), None);
        assert_eq!(voice.hear(&say("Then commit.")), None);
        assert_eq!(
            voice.to_send().as_deref(),
            Some("Run the tests. Then commit.")
        );
        voice.sent();
        assert_eq!(voice.to_send(), None);

        // "Stop" ends the run, and with it what was not sent yet.
        voice.hear(&say("One more thing."));
        let said = Spoken::Stop;
        let heard = voice.hear(&Report::Phrase { id: 1, said });
        assert_eq!(heard, Some(Heard::StopRun));
        assert_eq!(voice.to_send(), None);

        // What is heard after the end is not sent.
        voice.talk();
        assert_eq!(jobs(&mut voice), [Job::StopListening]);
        assert_eq!(voice.hear(&say("Too late")), None);
        assert_eq!(voice.to_send(), None);
    }

    #[test]
    fn live_talk_that_ends_by_itself_says_so() {
        let mut voice = voice();
        voice.talk();
        voice.hear(&Report::TalkEnded {
            id: 1,
            trouble: Some(trouble()),
        });
        assert_eq!(voice.ear(), Ear::Closed);
        assert_eq!(voice.trouble(), Some(&trouble()));
        voice.close_trouble();
        assert_eq!(voice.trouble(), None);
    }

    #[test]
    fn one_thing_is_read_at_a_time() {
        let mut voice = voice();
        let (one, two) = (
            Reading::Reply(RunId::new_v4()),
            Reading::Reply(RunId::new_v4()),
        );
        voice.read(one, "One");
        voice.read(two, "Two");
        assert_eq!(voice.reading(), Some(two));
        let read = |id, text: &str| Job::ReadAloud {
            id,
            text: text.into(),
            manner: Manner::default(),
        };
        assert_eq!(
            jobs(&mut voice),
            [read(1, "One"), Job::StopReading, read(2, "Two")]
        );
        // The first one ends late. The second goes on.
        let ended = |id| Report::ReadOut { id, trouble: None };
        voice.hear(&ended(1));
        assert_eq!(voice.reading(), Some(two));
        // The same again stops it.
        voice.read(two, "Two");
        assert_eq!(voice.reading(), None);
        assert_eq!(jobs(&mut voice), [Job::StopReading]);
        voice.read(Reading::Sample, SAMPLE);
        voice.hear(&ended(3));
        assert_eq!(voice.reading(), None);
    }

    #[test]
    fn listening_and_reading_make_room_for_each_other() {
        let mut voice = voice();
        voice.read(Reading::Sample, SAMPLE);
        jobs(&mut voice);
        voice.dictate(0);
        assert_eq!(jobs(&mut voice), [Job::StopReading, Job::Dictate { id: 2 }]);
        // The words so far are kept when something is read.
        voice.read(Reading::Sample, SAMPLE);
        assert_eq!(voice.ear(), Ear::Writing);
        assert!(matches!(
            jobs(&mut voice)[..],
            [Job::StopListening, Job::ReadAloud { id: 3, .. }]
        ));
        let words = Ok("Hello".into());
        let heard = voice.hear(&Report::Dictated { id: 2, words });
        assert_eq!(heard, Some(Heard::Write("Hello".into())));
        assert_eq!(voice.reading(), Some(Reading::Sample));
    }

    #[test]
    fn a_module_that_is_off_does_nothing_and_ends_what_it_did() {
        let mut voice = Voice::default();
        voice.dictate(0);
        voice.talk();
        voice.read(Reading::Sample, SAMPLE);
        assert_eq!(voice.out, []);

        let mut voice = self::voice();
        voice.talk();
        voice.read(Reading::Sample, SAMPLE);
        jobs(&mut voice);
        voice.allow(false, false);
        assert_eq!(jobs(&mut voice), [Job::StopListening, Job::StopReading]);
        assert_eq!((voice.ear(), voice.reading()), (Ear::Closed, None));
    }

    #[test]
    fn the_settings_of_the_voice_are_used() {
        let mut voice = voice();
        voice.choose(VoiceChoice {
            voice: "Microsoft David".into(),
            speed: 3,
            pitch: -2,
            every_reply: false,
        });
        voice.read(Reading::Sample, SAMPLE);
        let manner = Manner {
            voice: "Microsoft David".into(),
            speed: 3,
            pitch: -2,
        };
        assert!(
            matches!(&jobs(&mut voice)[..], [Job::ReadAloud { manner: used, .. }] if *used == manner)
        );
    }
}
