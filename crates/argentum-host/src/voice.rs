// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The microphone and the speakers. The speech engine of this computer does the work,
//! and nothing that is said or read leaves it.

use std::{path::PathBuf, sync::Arc};

use argentum_speech::{
    LISTEN_LIMIT, Live, LiveWish, Manner as Sound, OWN_VOICE, SpeechError, Stop, live_wish,
};
use argentum_update::{addon, voice as files};
use argentum_view::{
    domain::{
        AppCommand,
        modules::{READ_ALOUD, SETTING_VOICE},
    },
    jobs::{Job, Report},
    voice::{Fix, Manner, OwnVoice, Spoken, Stage, Trouble},
};
use tokio_util::sync::CancellationToken;

use super::{
    Desk,
    jobs::{Tools, apart, plain},
};

/// What hears and speaks. Tests have one that makes no sound and opens no microphone.
pub trait Speech: Send + Sync {
    fn voices(&self) -> Result<Vec<String>, SpeechError>;
    fn listen(&self, stop: &Stop) -> Result<String, SpeechError>;
    fn talk(&self, live: &Live, phrase: &mut dyn FnMut(String)) -> Result<(), SpeechError>;
    fn speak(&self, text: &str, sound: &Sound, stop: &Stop) -> Result<(), SpeechError>;
    fn prepare(&self, sound: &Sound);
}

/// The speech engine of this computer.
pub struct Computer;

impl Speech for Computer {
    fn voices(&self) -> Result<Vec<String>, SpeechError> {
        argentum_speech::voices()
    }

    fn listen(&self, stop: &Stop) -> Result<String, SpeechError> {
        argentum_speech::listen(stop, LISTEN_LIMIT)
    }

    fn talk(&self, live: &Live, phrase: &mut dyn FnMut(String)) -> Result<(), SpeechError> {
        argentum_speech::listen_live(live, phrase)
    }

    fn speak(&self, text: &str, sound: &Sound, stop: &Stop) -> Result<(), SpeechError> {
        argentum_speech::speak(text, sound, stop)
    }

    fn prepare(&self, sound: &Sound) {
        argentum_speech::prepare(sound);
    }
}

/// What is open now. Each has the number the window gave it.
#[derive(Default)]
pub(super) struct Sounds {
    ear: Option<(u64, Live)>,
    mouth: Option<(u64, Stop)>,
    coming: Option<CancellationToken>,
}

impl Sounds {
    fn close_ear(&mut self) {
        if let Some((_, live)) = self.ear.take() {
            live.stop.stop();
        }
    }

    fn close_mouth(&mut self) {
        if let Some((_, stop)) = self.mouth.take() {
            stop.stop();
        }
    }

    /// The microphone hears nothing while something is read.
    fn hold(&self, held: bool) {
        if let Some((_, live)) = &self.ear {
            live.hold(held);
        }
    }

    pub(super) fn close(&mut self) {
        self.close_ear();
        self.close_mouth();
        if let Some(coming) = self.coming.take() {
            coming.cancel();
        }
    }

    /// Notes in the order of the window what starts and what is stopped, before any of
    /// it runs. Else a stop could come before the start it is meant for.
    pub(super) fn expect(&mut self, job: &Job) {
        match job {
            Job::Dictate { id } | Job::TalkLive { id } => {
                self.close_ear();
                self.ear = Some((*id, Live::default()));
            }
            Job::StopListening => self.close_ear(),
            Job::ReadAloud { id, .. } => {
                self.close_mouth();
                self.mouth = Some((*id, Stop::default()));
                self.hold(true);
            }
            Job::StopReading => {
                self.close_mouth();
                self.hold(false);
            }
            _ => {}
        }
    }
}

impl Tools {
    /// The microphone that was opened under this number, until it is closed.
    fn ear(&self, id: u64) -> Option<Live> {
        let state = self.state();
        let ear = state.sounds.ear.as_ref();
        ear.filter(|(open, _)| *open == id)
            .map(|(_, live)| live.clone())
    }

    fn mouth(&self, id: u64) -> Option<Stop> {
        let state = self.state();
        let mouth = state.sounds.mouth.as_ref();
        mouth
            .filter(|(open, _)| *open == id)
            .map(|(_, stop)| stop.clone())
    }

    /// The folder of Argentum's own voice, where this computer can speak with it.
    pub(super) fn voice_folder(&self) -> Option<PathBuf> {
        let data = self.data.as_ref();
        data.filter(|_| argentum_speech::own_voice_supported())
            .map(|data| files::folder(data))
    }
}

fn trouble(error: SpeechError) -> Trouble {
    let (text, fix) = match error {
        SpeechError::Unsupported => (tr!("Voice needs Windows for now"), None),
        SpeechError::NoRecognizer => (
            tr!("Windows has no speech recognition installed"),
            Some(Fix::Speech),
        ),
        SpeechError::NoMicrophone => (
            tr!("The microphone could not be opened"),
            Some(Fix::Microphone),
        ),
        SpeechError::NoVoice => (tr!("Windows has no voice installed"), Some(Fix::Speech)),
        SpeechError::Voice => (
            tr!("The voice could not be started. Remove it and get it again"),
            Some(Fix::Voice),
        ),
        SpeechError::NoSpeakers => (tr!("The speakers could not be opened"), None),
        SpeechError::NothingHeard => (tr!("Nothing was heard"), None),
        SpeechError::BadRecording => (tr!("The recording could not be read"), None),
        SpeechError::Engine => (tr!("Speech stopped working. Try again"), None),
        SpeechError::Phone(why) => (why, None),
    };
    Trouble {
        text: text.to_owned(),
        fix,
    }
}

fn sound(manner: Manner) -> Sound {
    Sound {
        voice: manner.voice,
        speed: manner.speed,
        pitch: manner.pitch,
    }
}

/// Runs the speech engine beside the work that must not wait for it.
async fn beside<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SpeechError> + Send + 'static,
) -> Result<T, SpeechError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.unwrap_or(Err(SpeechError::Engine))
}

impl Desk {
    pub(super) async fn voice_job(self: &Arc<Self>, job: Job) -> Result<(), String> {
        let speech = self.tools.speech.clone();
        match job {
            Job::LoadVoices => {
                self.tell_own_voice(None);
                self.tell_voices().await;
            }
            Job::Dictate { id } => {
                // One microphone: the one before this has to be closed first.
                let _ear = self.tools.ear_free.lock().await;
                let words = match self.tools.ear(id) {
                    Some(live) => beside(move || speech.listen(&live.stop)).await,
                    None => Ok(String::new()),
                };
                let words = match words {
                    Err(SpeechError::NothingHeard) => Ok(String::new()),
                    words => words.map_err(trouble),
                };
                self.report(Report::Dictated { id, words });
            }
            Job::TalkLive { id } => {
                let _ear = self.tools.ear_free.lock().await;
                let trouble = match self.tools.ear(id) {
                    Some(live) => self.talk(id, live).await,
                    None => None,
                };
                self.report(Report::TalkEnded { id, trouble });
            }
            Job::ReadAloud { id, text, manner } => {
                let _mouth = self.tools.mouth_free.lock().await;
                let read = match self.tools.mouth(id) {
                    Some(stop) => beside(move || speech.speak(&text, &sound(manner), &stop)).await,
                    None => Ok(()),
                };
                {
                    // What is read next by now keeps the microphone closed.
                    let mut state = self.tools.state();
                    if state
                        .sounds
                        .mouth
                        .as_ref()
                        .is_some_and(|(now, _)| *now == id)
                    {
                        state.sounds.mouth = None;
                        state.sounds.hold(false);
                    }
                }
                let trouble = read.err().map(trouble);
                self.report(Report::ReadOut { id, trouble });
            }
            Job::PrepareVoice(manner) => {
                let ready = move || {
                    speech.prepare(&sound(manner));
                    Ok(())
                };
                // It starts with its first word otherwise.
                let _ = beside(ready).await;
            }
            Job::GetVoice => return self.get_voice().await,
            Job::RemoveVoice => return self.remove_voice().await,
            Job::LeaveVoice => {
                if let Some(coming) = self.tools.state().sounds.coming.take() {
                    coming.cancel();
                }
            }
            // Said when it came in.
            _ => {}
        }
        Ok(())
    }

    /// Hands over every sentence until the owner ends it or is quiet for long.
    async fn talk(self: &Arc<Self>, id: u64, live: Live) -> Option<Trouble> {
        let (desk, open) = (self.clone(), live.clone());
        let ended = beside(move || {
            desk.tools.speech.clone().talk(&open, &mut |phrase| {
                // Said before the owner ended it, but written down after.
                if open.stop.is_stopped() {
                    return;
                }
                // The window knows whether a run is there to be stopped.
                let said = match live_wish(&phrase, true) {
                    Some(LiveWish::StopRun) => Spoken::Stop,
                    Some(LiveWish::Say(words)) => Spoken::Words(words),
                    None => return,
                };
                desk.report(Report::Phrase { id, said });
            })
        })
        .await;
        match ended {
            Err(error) => Some(trouble(error)),
            Ok(()) if live.stop.is_stopped() => None,
            Ok(()) => Some(Trouble {
                text: tr!("Live talk ended after five minutes without a word").to_owned(),
                fix: None,
            }),
        }
    }

    /// Says whether Argentum's own voice is here, or how much of it is.
    fn tell_own_voice(&self, coming: Option<u64>) {
        let Some(folder) = self.tools.voice_folder() else {
            return self.report(Report::OwnVoice(None));
        };
        let stage = match coming {
            Some(bytes) => Stage::Coming(bytes),
            // Its download says how far it is.
            None if self.tools.state().sounds.coming.is_some() => return,
            None if files::installed(&folder) => Stage::Here,
            None => Stage::Absent,
        };
        self.report(Report::OwnVoice(Some(OwnVoice {
            name: OWN_VOICE.to_owned(),
            bytes: files::total_size_bytes(),
            from: files::SOURCE.to_owned(),
            license: files::LICENSE.to_owned(),
            stage,
        })));
    }

    async fn get_voice(self: &Arc<Self>) -> Result<(), String> {
        let folder = self
            .tools
            .voice_folder()
            .ok_or(tr!("This voice needs Windows."))?;
        let stop = self.tools.closing.child_token();
        {
            let mut state = self.tools.state();
            if state.sounds.coming.is_some() {
                return Ok(());
            }
            state.sounds.coming = Some(stop.clone());
        }
        self.tell_own_voice(Some(0));
        let mut last = 0;
        let work = async {
            let source = addon::Network::new().map_err(plain)?;
            let got = files::install(&folder, &source, |_, received, total| {
                // Told in half percents.
                let part = received.saturating_mul(200) / total.unwrap_or_default().max(1);
                if part > last {
                    last = part;
                    self.tell_own_voice(Some(received));
                }
            });
            got.await.map_err(plain)
        };
        let got = tokio::select! {
            got = work => Some(got),
            () = stop.cancelled() => None,
        };
        self.tools.state().sounds.coming = None;
        self.tell_own_voice(None);
        match got {
            Some(Ok(())) => {
                self.tell_voices().await;
                self.app(AppCommand::SetModuleSetting {
                    module_id: READ_ALOUD.id.to_owned(),
                    key: SETTING_VOICE.to_owned(),
                    value: OWN_VOICE.to_owned(),
                })
                .await;
                Ok(())
            }
            Some(Err(why)) => Err(why),
            // The owner stopped it, and nothing of it is kept.
            None => Ok(()),
        }
    }

    async fn remove_voice(self: &Arc<Self>) -> Result<(), String> {
        let folder = self
            .tools
            .voice_folder()
            .ok_or(tr!("This voice needs Windows."))?;
        self.tools.state().sounds.close_mouth();
        let removed = {
            // Its files cannot go while it speaks.
            let _mouth = self.tools.mouth_free.lock().await;
            apart(move || argentum_cli::voice_setup::remove(&folder).map_err(plain)).await
        };
        self.tell_own_voice(None);
        self.tell_voices().await;
        removed
    }

    async fn tell_voices(&self) {
        let speech = self.tools.speech.clone();
        // A computer without a voice has an empty list.
        let voices = apart(move || Ok(speech.voices().unwrap_or_default())).await;
        self.report(Report::Voices(voices.unwrap_or_default()));
    }
}
