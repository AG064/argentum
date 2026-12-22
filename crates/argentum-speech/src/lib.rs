// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speech in and out with the engine Windows already has. Everything runs on this
//! computer: no audio is saved, logged or sent, and there is nothing to download.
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

/// The longest one recording can be.
pub const LISTEN_LIMIT: Duration = Duration::from_secs(120);
/// The most text read aloud at once.
const MAX_SPOKEN_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SpeechError {
    #[error("Voice is available on Windows only for now")]
    Unsupported,
    #[error("Windows has no speech recognition installed. Add a speech language in Windows Settings > Time and language > Speech")]
    NoRecognizer,
    #[error("The microphone could not be opened. Check that one is connected and that Windows Settings > Privacy and security > Microphone lets desktop apps use it")]
    NoMicrophone,
    #[error("Windows has no voice installed to read aloud with")]
    NoVoice,
    #[error("No speech was recognized")]
    NothingHeard,
    #[error("The recording could not be read. Use a WAV file")]
    BadRecording,
    #[error("Windows speech stopped working. Try again")]
    Engine,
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

/// Whether this build can listen and read aloud at all.
pub const fn supported() -> bool {
    cfg!(windows)
}

/// Listens to the default microphone until `stop` or the limit, then returns the words.
pub fn listen(stop: &Stop, limit: Duration) -> Result<String, SpeechError> {
    #[cfg(windows)]
    return engine::listen(stop, limit.min(LISTEN_LIMIT));
    #[cfg(not(windows))]
    {
        let _ = (stop, limit);
        Err(SpeechError::Unsupported)
    }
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
pub fn speak(markdown: &str, stop: &Stop) -> Result<(), SpeechError> {
    let text = spoken_text(markdown);
    if text.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    return engine::speak(&text, stop);
    #[cfg(not(windows))]
    {
        let _ = stop;
        Err(SpeechError::Unsupported)
    }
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
    fn a_very_long_reply_is_cut_at_a_word() {
        let spoken = spoken_text(&"żółw ".repeat(9_000));
        assert!(spoken.ends_with("żółw\nThe rest is in the chat."));
        assert!(spoken.chars().count() < MAX_SPOKEN_CHARS + 40);
    }
}
