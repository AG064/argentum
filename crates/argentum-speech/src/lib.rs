// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speech in and out with the engine Windows or Android already has, and on Windows
//! with Argentum's own voice once the owner downloads it. Everything runs on this
//! device: no audio is saved, logged or sent.
//!
//! Every call blocks, so callers use a thread of their own. Nothing here listens
//! until the owner starts it, and listening ends at the limit even if nobody stops it.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

#[cfg(windows)]
mod engine;
#[cfg(any(not(windows), test))]
pub mod phone;
#[cfg(windows)]
mod warden;

/// The longest one recording can be.
pub const LISTEN_LIMIT: Duration = Duration::from_secs(120);
/// The most text read aloud at once.
const MAX_SPOKEN_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpeechError {
    #[error("Voice is available on Windows and Android only for now")]
    Unsupported,
    #[error("Windows has no speech recognition installed. Add a speech language in Windows Settings > Time and language > Speech")]
    NoRecognizer,
    #[error("The microphone could not be opened. Check that one is connected and that Windows Settings > Privacy and security > Microphone lets desktop apps use it")]
    NoMicrophone,
    #[error("Windows has no voice installed to read aloud with")]
    NoVoice,
    #[error("Argentum's own voice could not be started. Remove it and download it again")]
    Voice,
    #[error("The speakers could not be opened. Check that some are connected")]
    NoSpeakers,
    #[error("No speech was recognized")]
    NothingHeard,
    #[error("The recording could not be read. Use a WAV file")]
    BadRecording,
    #[error("Windows speech stopped working. Try again")]
    Engine,
    /// What went wrong on an Android phone.
    #[error("{0}")]
    Phone(&'static str),
}

/// How Argentum sounds. The default is the voice Windows is set to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manner {
    /// A name from [`voices`]. One that is gone falls back to the Windows voice.
    pub voice: String,
    /// -10 to 10, 0 is normal.
    pub speed: i32,
    /// -10 to 10, 0 is normal.
    pub pitch: i32,
}

/// Argentum's own voice, as [`voices`] names it.
pub const OWN_VOICE: &str = "Warden Titan";

/// Where the owner's download of [`OWN_VOICE`] is, or would be.
pub fn set_own_voice_folder(folder: std::path::PathBuf) {
    #[cfg(windows)]
    warden::set_folder(folder);
    #[cfg(not(windows))]
    let _ = folder;
}

/// Whether this build can speak with [`OWN_VOICE`] once it is downloaded.
pub const fn own_voice_supported() -> bool {
    cfg!(windows)
}

/// Loads the voice in `manner` ahead of time, so its first word comes sooner. Only
/// [`OWN_VOICE`] has anything to load.
pub fn prepare(manner: &Manner) {
    #[cfg(windows)]
    if manner.voice == OWN_VOICE && warden::installed() {
        warden::prepare();
    }
    #[cfg(not(windows))]
    let _ = manner;
}

/// Lets go of the files of [`OWN_VOICE`], so they can be removed.
pub fn release_own_voice() {
    #[cfg(windows)]
    warden::unload();
}

/// The names of the voices on this computer, Argentum's own first if it is there.
pub fn voices() -> Result<Vec<String>, SpeechError> {
    #[cfg(windows)]
    {
        let own = warden::installed().then(|| OWN_VOICE.to_owned());
        match engine::voices() {
            Ok(names) => Ok(own.into_iter().chain(names).collect()),
            Err(error) => own.map(|own| vec![own]).ok_or(error),
        }
    }
    #[cfg(not(windows))]
    phone::voices(phone::device()?)
}

/// Ends listening or reading aloud from another thread.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Live listening stops by itself after this long without a word.
pub const LIVE_QUIET_LIMIT: Duration = Duration::from_secs(5 * 60);

/// Steers live listening from another thread.
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub stop: Stop,
    held: Arc<AtomicBool>,
}

impl Live {
    /// Closes the microphone for a while, so Argentum does not hear itself speak.
    pub fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Release);
    }

    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }
}

/// What a phrase heard live asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveWish {
    /// End the run at work.
    StopRun,
    /// Words for the agent: a note for the run at work, or a new message.
    Say(String),
}

/// A phrase heard live. "Stop" on its own ends a run. Nothing else is a command,
/// so no phrase approves or changes anything.
pub fn live_wish(phrase: &str, running: bool) -> Option<LiveWish> {
    let words = phrase.trim();
    let plain = words
        .to_lowercase()
        .replace(|c: char| !c.is_alphanumeric() && c != ' ', "");
    match plain.trim() {
        "" => None,
        "stop" | "stop it" | "stop now" | "cancel" if running => Some(LiveWish::StopRun),
        "stop" | "stop it" | "stop now" | "cancel" => None,
        _ => Some(LiveWish::Say(words.to_owned())),
    }
}

/// Listens to the default microphone and hands over each phrase as it ends, until
/// `live` is stopped or nobody speaks for [`LIVE_QUIET_LIMIT`].
pub fn listen_live(live: &Live, phrase: &mut dyn FnMut(String)) -> Result<(), SpeechError> {
    #[cfg(windows)]
    return engine::listen_live(live, LIVE_QUIET_LIMIT, phrase);
    #[cfg(not(windows))]
    phone::listen_live(phone::device()?, live, LIVE_QUIET_LIMIT, phrase)
}

/// Whether this build can listen and read aloud at all.
pub const fn supported() -> bool {
    cfg!(any(windows, target_os = "android"))
}

/// Listens to the default microphone until `stop` or the limit, then returns the words.
pub fn listen(stop: &Stop, limit: Duration) -> Result<String, SpeechError> {
    #[cfg(windows)]
    return engine::listen(stop, limit.min(LISTEN_LIMIT));
    #[cfg(not(windows))]
    phone::listen(phone::device()?, stop, limit.min(LISTEN_LIMIT))
}

/// The words in a WAV recording the owner chose.
pub fn transcribe_wave(path: &std::path::Path) -> Result<String, SpeechError> {
    #[cfg(windows)]
    return engine::transcribe_wave(path);
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(SpeechError::Unsupported)
    }
}

/// Reads a reply aloud on the default speakers until it ends or `stop`.
pub fn speak(markdown: &str, manner: &Manner, stop: &Stop) -> Result<(), SpeechError> {
    let text = spoken_text(markdown);
    if text.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        if manner.voice == OWN_VOICE && warden::installed() {
            let (said, heard) = warden::speak(&text, manner, stop);
            // The Windows voice reads what this one could not begin.
            if said.is_ok() || heard {
                return said;
            }
        }
        engine::speak(&text, manner, stop)
    }
    #[cfg(not(windows))]
    phone::speak(phone::device()?, &text, manner, stop)
}

/// What is worth hearing of a reply: its words, without markup, code or addresses.
pub fn spoken_text(markdown: &str) -> String {
    let mut spoken = String::new();
    let mut fence = None;
    for line in markdown.lines() {
        let trimmed = line.trim();
        let marker = ["```", "~~~"]
            .into_iter()
            .find(|marker| trimmed.starts_with(marker));
        if let Some(marker) = marker {
            match fence {
                None => {
                    fence = Some(marker);
                    spoken.push_str("Code is shown in the chat.\n");
                }
                Some(open) if open == marker => fence = None,
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() || trimmed.chars().all(|c| "-=|:*_ ".contains(c)) {
            continue;
        }
        let line = trimmed
            .trim_start_matches(['#', '>', '-', '*', '+', ' '])
            .replace(['|', '`', '*'], " ");
        let words = without_addresses(&line);
        if !words.is_empty() {
            spoken.push_str(&words);
            spoken.push('\n');
        }
    }
    match spoken.char_indices().nth(MAX_SPOKEN_CHARS) {
        Some((end, _)) => format!(
            "{}\nThe rest is in the chat.",
            &spoken[..spoken[..end].rfind(char::is_whitespace).unwrap_or(end)]
        ),
        None => spoken.trim_end().to_owned(),
    }
}

/// Keeps the words of `[words](address)` and says "link" for a bare address.
fn without_addresses(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(middle) = rest.find("](") {
        let Some(end) = rest[middle..].find(')') else {
            break;
        };
        let Some(start) = rest[..middle].rfind('[') else {
            break;
        };
        out.push_str(rest[..start].trim_end_matches('!'));
        out.push_str(&rest[start + 1..middle]);
        rest = &rest[middle + end + 1..];
    }
    out.push_str(rest);
    out.split_whitespace()
        .map(|word| if word.contains("://") { "link" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_is_read_without_markup_code_or_addresses() {
        assert_eq!(
            spoken_text(
                "## Done\n\n- Fixed **two** bugs in `main.rs`\n- See [the guide](https://x.example/a) or https://y.example\n\n```rust\nfn main() {}\n```\n| a | b |\n|---|---|\nBye"
            ),
            "Done\nFixed two bugs in main.rs\nSee the guide or link\nCode is shown in the chat.\na b\nBye"
        );
        assert_eq!(spoken_text("---\n\n"), "");
        assert_eq!(spoken_text("array[0] and f(x)"), "array[0] and f(x)");
        assert_eq!(spoken_text("a ]( b [c](d)"), "a ]( b [c](d)");
    }

    #[test]
    fn only_stop_is_a_command_when_heard_live() {
        assert_eq!(live_wish("Stop.", true), Some(LiveWish::StopRun));
        assert_eq!(live_wish("stop it", true), Some(LiveWish::StopRun));
        assert_eq!(live_wish("Stop.", false), None);
        assert_eq!(live_wish(" ... ", true), None);
        for words in ["Stop the server", "Approve", "Yes, allow it"] {
            assert_eq!(
                live_wish(words, true),
                Some(LiveWish::Say(words.to_owned())),
                "words for the agent, never an answer to an approval"
            );
        }
    }

    #[test]
    fn a_very_long_reply_is_cut_at_a_word() {
        let spoken = spoken_text(&"żółw ".repeat(9_000));
        assert!(spoken.ends_with("żółw\nThe rest is in the chat."));
        assert!(spoken.chars().count() < MAX_SPOKEN_CHARS + 40);
    }
}
