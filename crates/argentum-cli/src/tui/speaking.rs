// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Reads each finished reply aloud in chat, when the owner chose that. Ctrl+C stops it.
//! `/live` sends each spoken phrase as it ends, until `/live` again.

use argentum_domain::modules::{
    ModuleSettings, VoiceChoice, READ_ALOUD_CAPABILITY, VOICE_INPUT_CAPABILITY,
};
use argentum_domain::{AppCommand, HarnessSnapshot};
use argentum_speech::{Live, LiveWish, Stop};
use tokio::sync::mpsc;

use super::{TuiAction, TuiState};

/// What live listening reports.
pub(super) enum Heard {
    Phrase(String),
    /// Why it ended, when the owner did not end it.
    Ended(Option<String>),
}

pub(super) struct Speaking {
    pub(super) heard: mpsc::UnboundedReceiver<Heard>,
    hear: mpsc::UnboundedSender<Heard>,
    input_on: bool,
    live: Option<Live>,
    on: bool,
    choice: VoiceChoice,
    settings_wanted: bool,
    reading: Option<Stop>,
}

impl Default for Speaking {
    fn default() -> Self {
        let (hear, heard) = mpsc::unbounded_channel();
        Self {
            heard,
            hear,
            input_on: false,
            live: None,
            on: false,
            choice: VoiceChoice::default(),
            settings_wanted: false,
            reading: None,
        }
    }
}

impl Drop for Speaking {
    fn drop(&mut self) {
        // The microphone closes with the chat.
        self.stop_live();
        self.stop();
    }
}

impl Speaking {
    /// Whether it was on.
    pub(super) fn stop_live(&mut self) -> bool {
        self.live.take().is_some_and(|live| {
            live.stop.stop();
            true
        })
    }

    /// Turns live listening on or off, and says which.
    fn toggle_live(&mut self) -> &'static str {
        if self.stop_live() {
            return "Live is off. The microphone is closed.";
        }
        if !self.input_on {
            return "Turn on the Voice input module first: argentum harness capability module.voice-input enable";
        }
        self.stop();
        let live = Live::default();
        self.live = Some(live.clone());
        let hear = self.hear.clone();
        std::thread::spawn(move || {
            let ended = argentum_speech::listen_live(&live, &mut |phrase| {
                let _ = hear.send(Heard::Phrase(phrase));
            });
            let why = match ended {
                Err(error) => Some(format!("{error}.")),
                Ok(()) if live.stop.is_stopped() => None,
                Ok(()) => Some("Live stopped after five minutes without a word.".into()),
            };
            let _ = hear.send(Heard::Ended(why));
        });
        "Live is on. Each phrase is sent as you finish it. Say stop to end a run, /live to turn it off."
    }

    pub(super) fn apply_harness(&mut self, snapshot: &HarnessSnapshot) {
        let on = snapshot
            .capabilities
            .iter()
            .any(|item| item.id == READ_ALOUD_CAPABILITY && item.enabled);
        self.input_on = snapshot
            .capabilities
            .iter()
            .any(|item| item.id == VOICE_INPUT_CAPABILITY && item.enabled);
        if !self.input_on {
            self.stop_live();
        }
        self.settings_wanted |= on && !self.on;
        self.on = on;
        if !on {
            self.stop();
        }
    }

    pub(super) fn apply_settings(&mut self, settings: &ModuleSettings) {
        self.choice = VoiceChoice::from_settings(settings);
    }

    pub(super) fn take_command(&mut self) -> Option<AppCommand> {
        std::mem::take(&mut self.settings_wanted).then_some(AppCommand::LoadModuleSettings)
    }

    pub(super) fn wants_replies(&self) -> bool {
        self.on && self.choice.every_reply
    }

    /// Loads the voice while the reply it will read is being written.
    pub(super) fn prepare(&self) {
        if self.wants_replies() {
            let manner = crate::manner(self.choice.clone());
            std::thread::spawn(move || argentum_speech::prepare(&manner));
        }
    }

    pub(super) fn read(&mut self, reply: String) {
        self.stop();
        let stop = Stop::default();
        self.reading = Some(stop.clone());
        let manner = crate::manner(self.choice.clone());
        // Live listening waits, or it would hear the reply.
        let live = self.live.clone();
        if let Some(live) = &live {
            live.hold(true);
        }
        std::thread::spawn(move || {
            // A chat has no place for a speech error: the reply is on the screen.
            let _ = argentum_speech::speak(&reply, &manner, &stop);
            // A reply that was cut off for a newer one leaves the hold to that one.
            if let Some(live) = live.filter(|_| !stop.is_stopped()) {
                live.hold(false);
            }
            stop.stop();
        });
    }

    /// Whether something was being read.
    pub(super) fn stop(&mut self) -> bool {
        self.reading.take().is_some_and(|stop| {
            let reading = !stop.is_stopped();
            stop.stop();
            if let Some(live) = &self.live {
                live.hold(false);
            }
            reading
        })
    }
}

impl TuiState {
    pub(super) fn live_command(&mut self) -> TuiAction {
        self.status = self.speaking.toggle_live().into();
        TuiAction::Redraw
    }

    /// A phrase starts a run, or becomes a note for the one at work. The text
    /// being typed stays as it is.
    pub(super) fn apply_heard(&mut self, heard: Heard) -> TuiAction {
        let phrase = match heard {
            Heard::Ended(why) => {
                if let Some(why) = why {
                    self.speaking.live = None;
                    self.status = why;
                }
                return TuiAction::Redraw;
            }
            // Said before Live was turned off, but handled after it.
            Heard::Phrase(_) if self.speaking.live.is_none() => return TuiAction::Redraw,
            Heard::Phrase(phrase) => phrase,
        };
        match argentum_speech::live_wish(&phrase, self.active_run_id.is_some()) {
            None => TuiAction::Redraw,
            Some(LiveWish::StopRun) => self.handle_slash_command("/stop"),
            Some(LiveWish::Say(words)) => {
                let draft = std::mem::take(&mut self.composer);
                let action = if self.active_run_id.is_some() {
                    self.submit_steering(words)
                } else {
                    self.submit_scoped_prompt(words, None)
                };
                self.composer = draft;
                self.composer_cursor = self.composer.len();
                action
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_read_only_when_the_module_and_the_choice_are_on() {
        let mut speaking = Speaking::default();
        let settings = |value: &str| -> ModuleSettings {
            [(
                "read-aloud".to_owned(),
                [("every-reply".to_owned(), value.to_owned())].into(),
            )]
            .into()
        };
        speaking.apply_settings(&settings("true"));
        assert!(!speaking.wants_replies());
        speaking.on = true;
        assert!(speaking.wants_replies());
        speaking.apply_settings(&settings("false"));
        assert!(!speaking.wants_replies());
        speaking.settings_wanted = true;
        assert!(speaking.take_command().is_some() && speaking.take_command().is_none());
        assert!(speaking.toggle_live().starts_with("Turn on"));
        let live = Live::default();
        live.hold(true);
        speaking.live = Some(live.clone());
        let stop = Stop::default();
        speaking.reading = Some(stop.clone());
        assert!(speaking.stop() && stop.is_stopped() && !speaking.stop());
        assert!(!live.is_held(), "it listens again once nothing is read");
        assert!(speaking.stop_live() && live.stop.is_stopped() && !speaking.stop_live());
    }
}
