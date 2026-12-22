// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speech on an Android phone, with the recognizer and the voices it has. The app
//! accepts only a recognizer that works on the phone itself, so no audio is sent.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use crate::{Live, Manner, SpeechError, Stop};

const POLL: Duration = Duration::from_millis(50);
/// How long the phone gets to turn the last words into text after a stop.
const FINISH_WAIT: Duration = Duration::from_secs(4);

/// The voice functions of the Android app. Each call returns at once.
pub trait Device: Send + Sync {
    /// `what` is one of `voices`, `listen`, `heard`, `finish`, `cancel`, `speak`,
    /// `spoken` and `quiet`. `None` when the app could not be asked.
    fn call(&self, what: &str, text: &str) -> Option<String>;
}

static DEVICE: OnceLock<Arc<dyn Device>> = OnceLock::new();

/// Gives speech its phone. The Android app does this once, at its start.
pub fn connect(device: Arc<dyn Device>) {
    let _ = DEVICE.set(device);
}

#[cfg(not(windows))]
pub(crate) fn device() -> Result<&'static dyn Device, SpeechError> {
    DEVICE
        .get()
        .map(Arc::as_ref)
        .ok_or(SpeechError::Unsupported)
}

fn ask(device: &dyn Device, what: &str, text: &str) -> Result<String, SpeechError> {
    let answer = device.call(what, text).ok_or(SpeechError::Phone(
        "The phone did not answer. Open Argentum again",
    ))?;
    match answer.as_str() {
        "error:allow" => Err(SpeechError::Phone(
            "Allow Argentum to use the microphone, then start again",
        )),
        "error:recognizer" => Err(SpeechError::Phone(
            "This phone cannot recognize speech without sending it away, so voice input is not available. It needs Android 12 or later and an offline speech language",
        )),
        "error:language" => Err(SpeechError::Phone(
            "The offline speech language of this phone is missing. Add it in the settings of your speech service",
        )),
        "error:microphone" => Err(SpeechError::Phone(
            "The microphone could not be used. Another application may have it, or Argentum is not in front",
        )),
        "error:voice" => Err(SpeechError::Phone(
            "This phone has no offline voice to read aloud with",
        )),
        "error:nothing" => Err(SpeechError::NothingHeard),
        error if error.starts_with("error:") => {
            Err(SpeechError::Phone("The speech service of this phone stopped working. Try again"))
        }
        _ => Ok(answer),
    }
}

pub(crate) fn voices(device: &dyn Device) -> Result<Vec<String>, SpeechError> {
    Ok(ask(device, "voices", "")?
        .lines()
        .filter(|name| !name.trim().is_empty())
        .map(str::to_owned)
        .collect())
}

/// One phrase. The phone notices by itself when it ends.
fn phrase(
    device: &dyn Device,
    ended: &dyn Fn() -> bool,
    keep: bool,
) -> Result<String, SpeechError> {
    ask(device, "listen", "")?;
    let mut finish = None;
    loop {
        std::thread::sleep(POLL);
        let heard = ask(device, "heard", "")?;
        if let Some(words) = heard.strip_prefix("words:") {
            let words = words.trim();
            return if words.is_empty() {
                Err(SpeechError::NothingHeard)
            } else {
                Ok(words.to_owned())
            };
        }
        match finish {
            None if ended() => {
                if !keep {
                    let _ = ask(device, "cancel", "");
                    return Err(SpeechError::NothingHeard);
                }
                ask(device, "finish", "")?;
                finish = Some(Instant::now());
            }
            Some(since) if since.elapsed() > FINISH_WAIT => {
                let _ = ask(device, "cancel", "");
                return Err(SpeechError::NothingHeard);
            }
            _ => {}
        }
    }
}

pub(crate) fn listen(
    device: &dyn Device,
    stop: &Stop,
    limit: Duration,
) -> Result<String, SpeechError> {
    let start = Instant::now();
    phrase(
        device,
        &|| stop.is_stopped() || start.elapsed() > limit,
        true,
    )
}

pub(crate) fn listen_live(
    device: &dyn Device,
    live: &Live,
    quiet: Duration,
    heard: &mut dyn FnMut(String),
) -> Result<(), SpeechError> {
    let mut last = Instant::now();
    while !live.stop.is_stopped() && last.elapsed() < quiet {
        if live.is_held() {
            std::thread::sleep(POLL);
            last = Instant::now();
            continue;
        }
        match phrase(device, &|| live.stop.is_stopped() || live.is_held(), false) {
            Ok(words) => {
                last = Instant::now();
                heard(words);
            }
            Err(SpeechError::NothingHeard) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(crate) fn speak(
    device: &dyn Device,
    text: &str,
    manner: &Manner,
    stop: &Stop,
) -> Result<(), SpeechError> {
    let request = format!(
        "{}\n{}\n{}\n{text}",
        manner.speed.clamp(-10, 10),
        manner.pitch.clamp(-10, 10),
        manner.voice.replace('\n', " ")
    );
    ask(device, "speak", &request)?;
    while ask(device, "spoken", "")? != "done" {
        if stop.is_stopped() {
            let _ = ask(device, "quiet", "");
            return Ok(());
        }
        std::thread::sleep(POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers `heard` and `spoken` from a list, and notes what was asked.
    struct Phone {
        answers: Mutex<Vec<&'static str>>,
        asked: Mutex<Vec<String>>,
    }

    fn phone(answers: &[&'static str]) -> Phone {
        Phone {
            answers: Mutex::new(answers.iter().rev().copied().collect()),
            asked: Mutex::default(),
        }
    }

    impl Device for Phone {
        fn call(&self, what: &str, text: &str) -> Option<String> {
            self.asked.lock().unwrap().push(format!("{what} {text}"));
            Some(match what {
                "heard" | "spoken" => {
                    let next = self.answers.lock().unwrap().pop();
                    next.unwrap_or("wait").into()
                }
                "voices" => "Ada\n\nBen\n".into(),
                _ => "ok".into(),
            })
        }
    }

    #[test]
    fn a_phrase_is_returned_and_a_stop_still_gets_the_last_words() {
        let stop = Stop::default();
        let limit = Duration::from_secs(5);
        let heard = listen(&phone(&["wait", "words: open the clock "]), &stop, limit);
        assert_eq!(heard, Ok("open the clock".into()));
        stop.stop();
        let device = phone(&["wait", "words:last words"]);
        assert_eq!(listen(&device, &stop, limit), Ok("last words".into()));
        assert!(device.asked.lock().unwrap().contains(&"finish ".to_owned()));
        assert_eq!(
            listen(&phone(&["error:nothing"]), &stop, limit),
            Err(SpeechError::NothingHeard)
        );
        assert!(matches!(
            listen(&phone(&["error:allow"]), &stop, limit),
            Err(SpeechError::Phone(_))
        ));
    }

    #[test]
    fn live_goes_on_after_silence_and_ends_with_a_stop() {
        let live = Live::default();
        let device = phone(&["words:one", "error:nothing", "words:two"]);
        let mut words = Vec::new();
        let ended = listen_live(&device, &live, Duration::from_secs(5), &mut |phrase| {
            words.push(phrase);
            if words.len() == 2 {
                live.stop.stop();
            }
        });
        assert_eq!(ended, Ok(()));
        assert_eq!(words, ["one", "two"]);
        // Held: the microphone stays closed, and silence does not count.
        let live = Live::default();
        live.hold(true);
        let device = phone(&[]);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(200));
                live.stop.stop();
            });
            listen_live(&device, &live, Duration::from_millis(80), &mut |_| {}).unwrap();
        });
        assert!(device.asked.lock().unwrap().is_empty());
    }

    #[test]
    fn a_reply_is_read_in_the_chosen_manner_until_it_ends_or_is_stopped() {
        let manner = Manner {
            voice: "Ada".into(),
            speed: 40,
            pitch: -2,
        };
        let stop = Stop::default();
        let device = phone(&["wait", "done"]);
        assert_eq!(speak(&device, "Hello\nthere", &manner, &stop), Ok(()));
        assert_eq!(
            device.asked.lock().unwrap()[0],
            "speak 10\n-2\nAda\nHello\nthere"
        );
        stop.stop();
        let device = phone(&[]);
        assert_eq!(speak(&device, "Hello", &manner, &stop), Ok(()));
        assert_eq!(device.asked.lock().unwrap().last().unwrap(), "quiet ");
        assert_eq!(voices(&device), Ok(vec!["Ada".into(), "Ben".into()]));
    }
}
