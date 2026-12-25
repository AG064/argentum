// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Long tool output is kept in full and read back in pages.
//!
//! Two retention classes follow the existing privacy rules:
//!
//! - `Persistent` output (listings, for example) may already persist. It is
//!   written under the session's data area, never the repository, and is read
//!   back in pages until the session is deleted.
//! - `TurnOnly` output (process and Git output) is private to its turn. It is
//!   kept in memory only, readable by the same run, and dropped when that run
//!   ends. Nothing is written to disk.
//!
//! The output of a finished command is also kept in memory under its call id,
//! so a later turn of the same session can read it again instead of running the
//! command again. It is never written to disk, is gone when Argentum closes, and
//! is read only while the tool that made it is still allowed.
//!
//! Anything that looks like a credential is never kept, in either class. The
//! model then sees only the head and tail, with a note that the rest was not
//! stored.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use argentum_domain::{RunId, SessionId};
use argentum_security::credentials::looks_like_credential;
use thiserror::Error;
use uuid::Uuid;

/// Output longer than this is kept, and the model sees a head and tail.
pub const SPILL_THRESHOLD_BYTES: usize = 32 * 1024;
/// Bytes of the start of the output shown to the model.
pub const HEAD_BYTES: usize = 8 * 1024;
/// Bytes of the end of the output shown to the model.
pub const TAIL_BYTES: usize = 4 * 1024;
/// Bytes of the start of a kept file read shown to the model.
pub const READ_HEAD_BYTES: usize = 32 * 1024;
/// Most bytes one `read_output` call returns.
pub const PAGE_BYTES: usize = 16 * 1024;
/// Most turn-only outputs held in memory at once; the oldest is dropped first.
pub const MAX_TURN_ONLY_OUTPUTS: usize = 64;
/// Most command outputs kept in memory for later turns.
pub const MAX_CALL_OUTPUTS: usize = 64;
/// Most bytes of command output kept in memory for later turns.
pub const MAX_CALL_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
/// Most characters of a command kept with its output.
const MAX_CALL_COMMAND_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputRetention {
    Persistent,
    TurnOnly,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LongOutputError {
    #[error("output handle is not valid")]
    InvalidHandle,
    #[error("output is not available to this run or session")]
    NotFound,
    #[error("output offset is not inside the output")]
    InvalidOffset,
    #[error("output could not be read")]
    Unreadable,
}

/// What the caller shows the model for one piece of output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpillOutcome {
    /// The output is short enough to return as it is.
    Inline,
    /// The output is kept. The model sees `head` and `tail` and the handle.
    Kept {
        handle: String,
        head: String,
        tail: String,
        total_bytes: usize,
        retention: OutputRetention,
    },
    /// The output is not kept; `reason` says why. The model sees head and tail.
    Withheld {
        head: String,
        tail: String,
        total_bytes: usize,
        reason: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputPage {
    pub text: String,
    pub offset: u64,
    pub next_offset: Option<u64>,
    pub total_bytes: u64,
}

#[derive(Debug)]
struct TurnOnlyOutput {
    run_id: RunId,
    handle: String,
    text: String,
}

/// The output of one finished command, for later turns of its session.
#[derive(Debug)]
struct CallOutput {
    session: SessionId,
    handle: String,
    capability: &'static str,
    command: Option<String>,
    text: String,
}

/// Holds long output. `root` is the session data area for persistent output;
/// without it, persistent output is withheld instead of written elsewhere.
#[derive(Debug)]
pub struct LongOutputStore {
    root: Option<PathBuf>,
    turn_only: Mutex<Vec<TurnOnlyOutput>>,
    calls: Mutex<Vec<CallOutput>>,
}

impl LongOutputStore {
    pub fn new(root: Option<PathBuf>) -> Self {
        Self {
            root,
            turn_only: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
        }
    }

    /// Keeps `text` if it is long, and returns what the model should see.
    pub fn spill(
        &self,
        text: &str,
        retention: OutputRetention,
        run_id: RunId,
        session: Option<SessionId>,
    ) -> SpillOutcome {
        if text.len() <= SPILL_THRESHOLD_BYTES {
            return SpillOutcome::Inline;
        }
        self.keep(text, retention, run_id, session, HEAD_BYTES)
    }

    /// Keeps `text` whatever its length. The model sees the first `head_bytes`
    /// of it, the tail, and the handle. File reads show a larger head than
    /// command output, since the read is the content the model asked for.
    pub fn keep(
        &self,
        text: &str,
        retention: OutputRetention,
        run_id: RunId,
        session: Option<SessionId>,
        head_bytes: usize,
    ) -> SpillOutcome {
        let head = head_of(text, head_bytes).to_owned();
        let tail = tail_of(text).to_owned();
        let total_bytes = text.len();
        if looks_like_credential(text) {
            return SpillOutcome::Withheld {
                head,
                tail,
                total_bytes,
                reason: "looks_like_credential",
            };
        }
        let handle = Uuid::new_v4().to_string();
        match retention {
            OutputRetention::TurnOnly => {
                let Ok(mut outputs) = self.turn_only.lock() else {
                    return withheld(head, tail, total_bytes, "store_unavailable");
                };
                outputs.push(TurnOnlyOutput {
                    run_id,
                    handle: handle.clone(),
                    text: text.to_owned(),
                });
                while outputs.len() > MAX_TURN_ONLY_OUTPUTS {
                    outputs.remove(0);
                }
            }
            OutputRetention::Persistent => {
                let (Some(root), Some(session)) = (self.root.as_deref(), session) else {
                    return withheld(head, tail, total_bytes, "no_data_area");
                };
                let directory = root.join(session.to_string());
                if fs::create_dir_all(&directory).is_err()
                    || fs::write(directory.join(format!("{handle}.txt")), text).is_err()
                {
                    return withheld(head, tail, total_bytes, "write_failed");
                }
            }
        }
        SpillOutcome::Kept {
            handle,
            head,
            tail,
            total_bytes,
            retention,
        }
    }

    /// Reads one page of kept output. Turn-only output is readable only by the
    /// run that produced it; persistent output only within its session.
    pub fn read(
        &self,
        handle: &str,
        run_id: RunId,
        session: Option<SessionId>,
        offset: u64,
        length: usize,
    ) -> Result<OutputPage, LongOutputError> {
        if !valid_handle(handle) {
            return Err(LongOutputError::InvalidHandle);
        }
        let text = if let Some(text) = self.turn_only_text(handle, run_id)? {
            text
        } else {
            let (Some(root), Some(session)) = (self.root.as_deref(), session) else {
                return Err(LongOutputError::NotFound);
            };
            let path = root.join(session.to_string()).join(format!("{handle}.txt"));
            fs::read_to_string(path).map_err(|_| LongOutputError::NotFound)?
        };
        page_of(&text, offset, length)
    }

    /// Keeps the output of a finished command in memory for later turns of its
    /// session. Output that looks like a credential is not kept, and neither is
    /// a command that does.
    pub fn keep_call(
        &self,
        session: Option<SessionId>,
        call_id: Uuid,
        capability: &'static str,
        command: Option<&str>,
        text: &str,
    ) {
        let Some(session) = session else { return };
        if text.len() > MAX_CALL_OUTPUT_BYTES / 4 || looks_like_credential(text) {
            return;
        }
        let command = command
            .filter(|command| !looks_like_credential(command))
            .map(|command| command.chars().take(MAX_CALL_COMMAND_CHARS).collect());
        let Ok(mut calls) = self.calls.lock() else {
            return;
        };
        calls.push(CallOutput {
            session,
            handle: call_id.to_string(),
            capability,
            command,
            text: text.to_owned(),
        });
        let bytes = |calls: &[CallOutput]| calls.iter().map(|call| call.text.len()).sum::<usize>();
        if calls.len() > MAX_CALL_OUTPUTS || bytes(&calls) > MAX_CALL_OUTPUT_BYTES {
            // Several go at once, so the shown history does not change every turn.
            while calls.len() > MAX_CALL_OUTPUTS * 3 / 4
                || bytes(&calls) > MAX_CALL_OUTPUT_BYTES / 4 * 3
            {
                calls.remove(0);
            }
        }
    }

    /// Whether a command's output can still be read in `session`, and the
    /// command when it was kept.
    pub fn kept_call(&self, handle: &str, session: SessionId) -> Option<Option<String>> {
        let calls = self.calls.lock().ok()?;
        calls
            .iter()
            .find(|call| call.handle == handle && call.session == session)
            .map(|call| call.command.clone())
    }

    /// Reads one page of a command's output from an earlier turn. `None` means
    /// the handle names no kept command of this session. `allowed` says whether
    /// the tool that made the output is still switched on.
    pub fn read_call(
        &self,
        handle: &str,
        session: Option<SessionId>,
        allowed: impl Fn(&str) -> bool,
        offset: u64,
        length: usize,
    ) -> Option<Result<OutputPage, LongOutputError>> {
        let session = session?;
        let Ok(calls) = self.calls.lock() else {
            return Some(Err(LongOutputError::Unreadable));
        };
        let call = calls
            .iter()
            .find(|call| call.handle == handle && call.session == session)?;
        if !allowed(call.capability) {
            return Some(Err(LongOutputError::NotFound));
        }
        Some(page_of(&call.text, offset, length))
    }

    /// What a finished command wrote, for the owner's own view of the chat. Output that
    /// was not kept is `None`.
    pub fn call_text(&self, call: Uuid, session: SessionId) -> Option<String> {
        let handle = call.to_string();
        let calls = self.calls.lock().ok()?;
        calls
            .iter()
            .find(|kept| kept.handle == handle && kept.session == session)
            .map(|kept| kept.text.clone())
    }

    /// Drops the turn-only output of a run once the run has ended.
    pub fn forget_run(&self, run_id: RunId) {
        if let Ok(mut outputs) = self.turn_only.lock() {
            outputs.retain(|output| output.run_id != run_id);
        }
    }

    fn turn_only_text(
        &self,
        handle: &str,
        run_id: RunId,
    ) -> Result<Option<String>, LongOutputError> {
        let outputs = self
            .turn_only
            .lock()
            .map_err(|_| LongOutputError::Unreadable)?;
        match outputs.iter().find(|output| output.handle == handle) {
            None => Ok(None),
            Some(output) if output.run_id == run_id => Ok(Some(output.text.clone())),
            Some(_) => Err(LongOutputError::NotFound),
        }
    }
}

fn withheld(head: String, tail: String, total_bytes: usize, reason: &'static str) -> SpillOutcome {
    SpillOutcome::Withheld {
        head,
        tail,
        total_bytes,
        reason,
    }
}

/// A handle is a UUID: hexadecimal digits and dashes only, so it cannot
/// name a path outside the session folder.
fn valid_handle(handle: &str) -> bool {
    handle.len() == 36 && handle.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn floor_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn ceil_boundary(text: &str, mut index: usize) -> usize {
    index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

fn head_of(text: &str, head_bytes: usize) -> &str {
    &text[..floor_boundary(text, head_bytes)]
}

fn tail_of(text: &str) -> &str {
    &text[ceil_boundary(text, text.len().saturating_sub(TAIL_BYTES))..]
}

fn page_of(text: &str, offset: u64, length: usize) -> Result<OutputPage, LongOutputError> {
    let total = text.len();
    let start = usize::try_from(offset).map_err(|_| LongOutputError::InvalidOffset)?;
    if start > total {
        return Err(LongOutputError::InvalidOffset);
    }
    let start = floor_boundary(text, start);
    let end = floor_boundary(
        text,
        start.saturating_add(length.min(PAGE_BYTES)).min(total),
    );
    let next_offset = (end < total).then_some(end as u64);
    Ok(OutputPage {
        text: text[start..end].to_owned(),
        offset: start as u64,
        next_offset,
        total_bytes: total as u64,
    })
}

/// The model-facing text for a kept or withheld output: head, a note, tail.
pub fn model_view(head: &str, tail: &str, total_bytes: usize, note: &str) -> String {
    format!("{head}\n[... {total_bytes} bytes in total; {note} ...]\n{tail}")
}

/// Where persistent long output lives for a session data area.
pub fn output_root_under(data_directory: &Path) -> PathBuf {
    data_directory.join("session-output")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_text(marker: &str) -> String {
        format!("{marker}{}end", "x".repeat(SPILL_THRESHOLD_BYTES + 100))
    }

    #[test]
    fn short_output_is_returned_inline() {
        let store = LongOutputStore::new(None);
        assert_eq!(
            store.spill("short", OutputRetention::TurnOnly, Uuid::new_v4(), None),
            SpillOutcome::Inline
        );
    }

    #[test]
    fn a_later_turn_reads_a_command_again_only_in_its_session_and_while_allowed() {
        let store = LongOutputStore::new(None);
        let (session, call) = (Uuid::new_v4(), Uuid::new_v4());
        store.keep_call(
            Some(session),
            call,
            "execution.shell",
            Some("cargo test"),
            "12 passed",
        );
        store.forget_run(Uuid::new_v4());
        let handle = call.to_string();
        assert_eq!(
            store.kept_call(&handle, session),
            Some(Some("cargo test".to_owned()))
        );
        let read = |session, allowed: bool| {
            store.read_call(&handle, Some(session), |_| allowed, 0, PAGE_BYTES)
        };
        assert_eq!(read(session, true).unwrap().unwrap().text, "12 passed");
        assert_eq!(read(session, false), Some(Err(LongOutputError::NotFound)));
        assert_eq!(read(Uuid::new_v4(), true), None);
        assert_eq!(store.kept_call(&handle, Uuid::new_v4()), None);
        // The owner's own view reads it whole, and only in its session.
        assert_eq!(store.call_text(call, session).as_deref(), Some("12 passed"));
        assert_eq!(store.call_text(call, Uuid::new_v4()), None);
    }

    #[test]
    fn command_output_kept_for_later_turns_is_bounded_and_never_a_credential() {
        let store = LongOutputStore::new(None);
        let session = Uuid::new_v4();
        let secret = Uuid::new_v4();
        store.keep_call(
            Some(session),
            secret,
            "execution.shell",
            None,
            "token ghp_0123456789abcdefABCDEF0123456789abcd",
        );
        assert_eq!(store.kept_call(&secret.to_string(), session), None);
        let calls = (0..=MAX_CALL_OUTPUTS)
            .map(|_| Uuid::new_v4())
            .collect::<Vec<_>>();
        for call in &calls {
            store.keep_call(Some(session), *call, "git.read", None, "clean");
        }
        assert_eq!(store.kept_call(&calls[0].to_string(), session), None);
        let last = calls.last().unwrap().to_string();
        assert_eq!(store.kept_call(&last, session), Some(None));
        assert!(store.calls.lock().unwrap().len() <= MAX_CALL_OUTPUTS);
    }

    #[test]
    fn persistent_output_is_written_under_the_session_area_and_read_in_pages() {
        let root = tempfile::tempdir().expect("data area");
        let store = LongOutputStore::new(Some(root.path().join("session-output")));
        let session = Uuid::new_v4();
        let run = Uuid::new_v4();
        let text = long_text("listing-start-");

        let SpillOutcome::Kept {
            handle,
            head,
            tail,
            total_bytes,
            retention,
        } = store.spill(&text, OutputRetention::Persistent, run, Some(session))
        else {
            panic!("persistent output is kept");
        };
        assert_eq!(retention, OutputRetention::Persistent);
        assert_eq!(total_bytes, text.len());
        assert!(head.starts_with("listing-start-"));
        assert!(tail.ends_with("end"));

        let file = root
            .path()
            .join("session-output")
            .join(session.to_string())
            .join(format!("{handle}.txt"));
        assert_eq!(fs::read_to_string(&file).expect("file written"), text);

        // Another run in the same session can page it.
        let first = store
            .read(&handle, Uuid::new_v4(), Some(session), 0, 1024)
            .expect("page");
        assert_eq!(first.text.len(), 1024);
        assert_eq!(first.next_offset, Some(1024));
        let mut collected = String::new();
        let mut next = Some(0);
        while let Some(offset) = next {
            let page = store
                .read(&handle, Uuid::new_v4(), Some(session), offset, usize::MAX)
                .expect("page");
            assert!(page.text.len() <= PAGE_BYTES);
            collected.push_str(&page.text);
            next = page.next_offset;
        }
        assert_eq!(collected, text, "pages join back into the whole output");

        // Another session cannot read it.
        assert_eq!(
            store.read(&handle, run, Some(Uuid::new_v4()), 0, 10),
            Err(LongOutputError::NotFound)
        );
    }

    #[test]
    fn turn_only_output_never_touches_disk_and_only_its_run_can_read_it() {
        let root = tempfile::tempdir().expect("data area");
        let store = LongOutputStore::new(Some(root.path().join("session-output")));
        let run = Uuid::new_v4();
        let text = long_text("stdout-start-");

        let SpillOutcome::Kept {
            handle, retention, ..
        } = store.spill(&text, OutputRetention::TurnOnly, run, None)
        else {
            panic!("turn-only output is kept in memory");
        };
        assert_eq!(retention, OutputRetention::TurnOnly);
        assert!(!root.path().join("session-output").exists());

        let page = store
            .read(&handle, run, None, 0, 8)
            .expect("same run pages it");
        assert_eq!(page.text, "stdout-s");

        assert_eq!(
            store.read(&handle, Uuid::new_v4(), None, 0, 8),
            Err(LongOutputError::NotFound),
            "another run cannot read it"
        );

        store.forget_run(run);
        assert_eq!(
            store.read(&handle, run, None, 0, 8),
            Err(LongOutputError::NotFound),
            "the output is dropped when its run ends"
        );
    }

    #[test]
    fn credential_looking_output_is_never_written_or_kept() {
        let root = tempfile::tempdir().expect("data area");
        let store = LongOutputStore::new(Some(root.path().join("session-output")));
        let session = Uuid::new_v4();
        let run = Uuid::new_v4();
        let text = format!(
            "api_key = \"{}\"\n{}",
            "sk-live-0123456789abcdefghijklmnop",
            "x".repeat(SPILL_THRESHOLD_BYTES)
        );
        assert!(
            looks_like_credential(&text),
            "fixture must look like a credential"
        );

        for retention in [OutputRetention::Persistent, OutputRetention::TurnOnly] {
            let outcome = store.spill(&text, retention, run, Some(session));
            let SpillOutcome::Withheld { reason, .. } = outcome else {
                panic!("credential-looking output is withheld: {outcome:?}");
            };
            assert_eq!(reason, "looks_like_credential");
        }
        assert!(!root.path().join("session-output").exists());
    }

    #[test]
    fn persistent_output_without_a_data_area_is_withheld_not_written_elsewhere() {
        let store = LongOutputStore::new(None);
        let outcome = store.spill(
            &long_text("list-"),
            OutputRetention::Persistent,
            Uuid::new_v4(),
            Some(Uuid::new_v4()),
        );
        assert!(matches!(
            outcome,
            SpillOutcome::Withheld {
                reason: "no_data_area",
                ..
            }
        ));
    }

    #[test]
    fn handles_are_checked_and_pages_keep_utf8_boundaries() {
        let store = LongOutputStore::new(None);
        let run = Uuid::new_v4();
        assert_eq!(
            store.read("../../etc/passwd", run, None, 0, 10),
            Err(LongOutputError::InvalidHandle)
        );

        let text = format!("{}é{}", "a".repeat(SPILL_THRESHOLD_BYTES), "b".repeat(10));
        let SpillOutcome::Kept { handle, .. } =
            store.spill(&text, OutputRetention::TurnOnly, run, None)
        else {
            panic!("kept");
        };
        // Offset lands inside the two-byte character; the page starts before it.
        let split = text.find('é').expect("accent") + 1;
        let page = store
            .read(&handle, run, None, split as u64, 4)
            .expect("page");
        assert!(page.offset as usize <= split);
        assert!(page.text.is_char_boundary(0));
    }
}
