// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Files and pictures on the next message in the terminal: pasted from the
//! clipboard (Ctrl+V or Alt+V), dragged in as a path, or named with
//! `/attach`. They show as chips above the composer and go out with the next
//! message. Reading and preparing a file can take a moment, so it runs on its
//! own thread and the answer comes back as an `AttachOutcome`.

use super::*;
use crate::attach_input::{self, picture_attachment};
use crate::clipboard::{Clipboard, ClipboardSource, SystemClipboard};
use argentum_domain::attachments::{self as att, AttachmentKind, FileAttachment};

/// The message sent when only files are attached and the owner typed nothing.
/// The runtime refuses an empty prompt.
pub(super) const DEFAULT_PROMPT: &str = "Look at the attached files.";

/// The longest file name a chip shows, in characters.
const CHIP_NAME_CHARS: usize = 28;

/// What to attach. `job` numbers the request so its answer finds its chips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachRequest {
    pub job: u64,
    /// Files named by the owner, already made absolute, or `None` for the
    /// clipboard. When the clipboard holds neither a file nor a picture, its
    /// text is pasted instead.
    pub paths: Option<Vec<PathBuf>>,
}

/// What a running job tells the screen. A chip shows as "preparing" from
/// `Started` until `Finished`.
#[derive(Debug)]
pub enum AttachMessage {
    /// The names of what is being prepared, once they are known.
    Started {
        job: u64,
        names: Vec<String>,
    },
    Finished {
        job: u64,
        outcome: AttachOutcome,
    },
}

/// One request, with what it needs, ready to run on a thread.
pub(super) struct AttachJob {
    request: AttachRequest,
    clipboard: Arc<dyn ClipboardSource>,
}

/// What an `AttachJob` found.
#[derive(Debug, Default)]
pub struct AttachOutcome {
    files: Vec<FileAttachment>,
    notices: Vec<String>,
    /// The clipboard held no file and no picture: paste its text.
    text_fallback: bool,
}

impl AttachJob {
    /// Reads and prepares the files, telling `send` what is under way.
    /// Slow for a large picture or on WSL: never call it on the input path.
    pub(super) fn run(self, send: &mut dyn FnMut(AttachMessage)) {
        let job = self.request.job;
        let mut outcome = AttachOutcome::default();
        let paths = match self.request.paths {
            Some(paths) => paths,
            None => match self.clipboard.read() {
                Clipboard::Nothing => {
                    outcome.text_fallback = true;
                    send(AttachMessage::Finished { job, outcome });
                    return;
                }
                Clipboard::Files(paths) => {
                    let names = paths
                        .iter()
                        .map(|path| {
                            path.file_name()
                                .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
                        })
                        .collect();
                    send(AttachMessage::Started { job, names });
                    paths
                }
                Clipboard::Picture(picture) => {
                    send(AttachMessage::Started {
                        job,
                        names: vec!["pasted-image.png".into()],
                    });
                    match picture.prepare("pasted-image.png") {
                        Ok(prepared) => outcome.files.push(picture_attachment(prepared)),
                        Err(reason) => outcome.notices.push(reason),
                    }
                    send(AttachMessage::Finished { job, outcome });
                    return;
                }
            },
        };
        let read = attach_input::read_attachments(&paths);
        outcome.files = read.files;
        if !read.notice.is_empty() {
            outcome.notices.push(read.notice);
        }
        send(AttachMessage::Finished { job, outcome });
    }

    /// Runs the job and gives back everything it said, for the line-by-line
    /// terminal and tests.
    pub(super) fn run_collect(self) -> Vec<AttachMessage> {
        let mut messages = Vec::new();
        self.run(&mut |message| messages.push(message));
        messages
    }
}

/// A file waiting for the next message.
pub(super) struct PendingFile {
    /// The prepared file, or `None` while it is still being prepared.
    pub file: Option<FileAttachment>,
    pub name: String,
    pub kind: AttachmentKind,
    pub size: u64,
    /// The job still preparing this chip.
    pub job: Option<u64>,
}

/// The paths of the owner's `/attach` words, relative ones taken from the
/// workspace root.
pub(super) fn paths_from_words(arguments: &str, workspace: &Path) -> Vec<PathBuf> {
    attach_input::split_path_words(arguments)
        .iter()
        .filter_map(|word| attach_input::word_to_path(word, workspace))
        .collect()
}

use std::path::Path;

/// The system clipboard for the terminal: files and pictures through the
/// shared reader, text through the terminal's own text reader.
pub(super) struct TerminalClipboard;

impl ClipboardSource for TerminalClipboard {
    fn read(&self) -> Clipboard {
        SystemClipboard.read()
    }

    fn read_text(&self) -> Result<String, String> {
        credential_input::read_clipboard()
            .map(|text| text.to_string())
            .map_err(|error| error.to_string())
    }
}

fn compact_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn chip_name(name: &str) -> String {
    let name = att::sanitize_name(name);
    if name.chars().count() <= CHIP_NAME_CHARS {
        return name;
    }
    let mut short: String = name.chars().take(CHIP_NAME_CHARS - 1).collect();
    short.push('\u{2026}');
    short
}

impl TuiState {
    /// Replaces the clipboard the paste keys read. For tests, which must
    /// never touch the real clipboard.
    pub fn set_clipboard(&mut self, source: Arc<dyn ClipboardSource>) {
        self.clipboard = source;
    }

    pub(super) fn attach_job(&self, request: AttachRequest) -> AttachJob {
        AttachJob {
            request,
            clipboard: self.clipboard.clone(),
        }
    }

    pub(super) fn attach_sender(&self) -> mpsc::UnboundedSender<AttachMessage> {
        self.attach_tx.clone()
    }

    /// The names of the pending files, as the chips show them.
    pub fn pending_file_names(&self) -> Vec<String> {
        self.pending_files
            .iter()
            .map(|pending| pending.name.clone())
            .collect()
    }

    /// The chips line: `[Image #1 shot.png 340 KB] [File #2 main.rs 2 KB]`.
    pub(super) fn chips_line(&self) -> Option<String> {
        if self.pending_files.is_empty() {
            return None;
        }
        Some(
            self.pending_files
                .iter()
                .enumerate()
                .map(|(index, pending)| {
                    let label = if pending.kind == AttachmentKind::Image {
                        "Image"
                    } else {
                        "File"
                    };
                    format!(
                        "[{label} #{} {} {}]",
                        index + 1,
                        chip_name(&pending.name),
                        if pending.job.is_some() {
                            "preparing".to_owned()
                        } else {
                            compact_size(pending.size)
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    /// Starts reading the clipboard. Files and a picture attach; with neither,
    /// its text is pasted.
    pub(super) fn begin_clipboard_paste(&mut self) -> TuiAction {
        self.status = "Reading the clipboard".into();
        self.next_attach_job += 1;
        TuiAction::Attach(AttachRequest {
            job: self.next_attach_job,
            paths: None,
        })
    }

    /// Whether any chip is still being prepared.
    pub(super) fn files_preparing(&self) -> bool {
        self.pending_files
            .iter()
            .any(|pending| pending.job.is_some())
    }

    fn add_placeholders(&mut self, job: u64, names: Vec<String>) {
        for name in names {
            let is_picture = name.rsplit_once('.').is_some_and(|(_, e)| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
                )
            });
            let kind = if is_picture {
                AttachmentKind::Image
            } else {
                AttachmentKind::Other
            };
            self.pending_files.push(PendingFile {
                file: None,
                name,
                kind,
                size: 0,
                job: Some(job),
            });
        }
    }

    /// Starts attaching files by path.
    pub(super) fn begin_attach(&mut self, paths: Vec<PathBuf>) -> TuiAction {
        if self.local_text_mode {
            self.status = "Attachments are unavailable in local text-only chat.".into();
            return TuiAction::Redraw;
        }
        self.status = if paths.len() == 1 {
            "Reading the file".into()
        } else {
            format!("Reading {} files", paths.len())
        };
        self.next_attach_job += 1;
        let job = self.next_attach_job;
        let names = paths
            .iter()
            .map(|path| {
                path.file_name()
                    .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
            })
            .collect();
        self.add_placeholders(job, names);
        TuiAction::Attach(AttachRequest {
            job,
            paths: Some(paths),
        })
    }

    /// Shows what a running job says: a chip appears as "preparing", then
    /// is replaced by the prepared file. A chip the owner removed meanwhile
    /// cancels its job's result. Returns the action that follows: pasting
    /// clipboard text can in turn name files.
    pub(super) fn apply_attach_message(&mut self, message: AttachMessage) -> TuiAction {
        match message {
            AttachMessage::Started { job, names } => {
                self.add_placeholders(job, names);
                self.status = "Preparing the attachment".into();
                TuiAction::Redraw
            }
            AttachMessage::Finished { job, outcome } => self.finish_attach(job, outcome),
        }
    }

    fn finish_attach(&mut self, job: u64, outcome: AttachOutcome) -> TuiAction {
        if outcome.text_fallback {
            return match self.clipboard.read_text() {
                Ok(text) => self.apply_input(InputEvent::Paste(normalize_paste(&text))),
                Err(_) => {
                    self.status =
                        "Clipboard has no file, picture or text. Use terminal paste.".into();
                    TuiAction::Redraw
                }
            };
        }
        let first = self
            .pending_files
            .iter()
            .position(|pending| pending.job == Some(job));
        let Some(first) = first else {
            // Every chip of this job was removed: the result is dropped.
            self.status = "Attachment cancelled.".into();
            return TuiAction::Redraw;
        };
        self.pending_files
            .retain(|pending| pending.job != Some(job));
        let first = first.min(self.pending_files.len());
        let tail = self.pending_files.split_off(first);
        let mut notices = outcome.notices;
        let mut added = 0usize;
        for file in outcome.files {
            match self.add_pending_file(file) {
                Ok(()) => added += 1,
                Err(reason) => notices.push(reason),
            }
        }
        self.pending_files.extend(tail);
        notices.dedup();
        self.status = match (added, notices.is_empty()) {
            (0, true) => "Nothing was attached.".into(),
            (_, true) => format!(
                "Attached {added} file{}. Enter sends them with your message; /detach removes them.",
                if added == 1 { "" } else { "s" }
            ),
            (0, false) => bounded_text(&notices.join(" ")),
            (_, false) => bounded_text(&format!(
                "Attached {added}, left out: {}",
                notices.join(" ")
            )),
        };
        TuiAction::Redraw
    }

    fn add_pending_file(&mut self, file: FileAttachment) -> Result<(), String> {
        use base64::Engine;
        let name = att::sanitize_name(&file.name);
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&file.data_base64)
            .map_err(|_| format!("{name} could not be read."))?;
        let meta = att::describe(&file.name, &bytes, file.pdf_text.as_deref(), file.pdf_pages);
        if meta.kind == AttachmentKind::Other {
            return Err(format!(
                "{name} is not text, a picture or a PDF, so it was not attached."
            ));
        }
        if let Some(reason) = att::refusal_for(&meta) {
            return Err(reason);
        }
        let mut sizes: Vec<u64> = self
            .pending_files
            .iter()
            .filter(|p| p.job.is_none())
            .map(|p| p.size)
            .collect();
        sizes.push(meta.size);
        att::check_limits(&sizes)?;
        self.pending_files.push(PendingFile {
            file: Some(file),
            name: meta.name.clone(),
            kind: meta.kind,
            size: meta.size,
            job: None,
        });
        Ok(())
    }

    /// `/attach PATH...`
    pub(super) fn attach_command(&mut self, prompt: &str) -> TuiAction {
        let arguments = prompt
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest);
        let paths = paths_from_words(arguments, &self.workspace);
        if paths.is_empty() {
            self.append_system(
                "Usage: /attach PATH... Attaches files to your next message. Quote a path that has spaces. Ctrl+V or Alt+V attaches copied files and pictures.",
            );
            return TuiAction::Redraw;
        }
        self.begin_attach(paths)
    }

    /// `/detach` removes every pending file, `/detach N` removes chip number N.
    pub(super) fn detach_command(&mut self, prompt: &str) -> TuiAction {
        let argument = prompt
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest.trim());
        if self.pending_files.is_empty() {
            self.status = "No attachments to remove.".into();
            return TuiAction::Redraw;
        }
        if argument.is_empty() {
            let count = self.pending_files.len();
            self.pending_files.clear();
            self.status = format!(
                "Removed {count} attachment{}.",
                if count == 1 { "" } else { "s" }
            );
            return TuiAction::Redraw;
        }
        match argument.trim_start_matches('#').parse::<usize>() {
            Ok(number) if (1..=self.pending_files.len()).contains(&number) => {
                let removed = self.pending_files.remove(number - 1);
                self.status = format!("Removed {}.", chip_name(&removed.name));
            }
            _ => {
                self.status = format!(
                    "Use /detach, or /detach N with N from 1 to {}.",
                    self.pending_files.len()
                );
            }
        }
        TuiAction::Redraw
    }

    /// Backspace on an empty composer takes off the last chip.
    pub(super) fn remove_last_pending_file(&mut self) -> bool {
        if !self.composer.is_empty() {
            return false;
        }
        match self.pending_files.pop() {
            Some(removed) => {
                self.status = format!("Removed {}.", chip_name(&removed.name));
                true
            }
            None => false,
        }
    }

    /// Sends the message with its files. The files are cleared only here,
    /// once the command is handed on.
    pub(super) fn submit_with_files(&mut self, prompt: String) -> TuiAction {
        if self.local_text_mode {
            self.status =
                "Attachments are unavailable in local text-only chat; draft and attachments kept."
                    .into();
            return TuiAction::Redraw;
        }
        if self.settings_busy {
            self.status = "Settings are being applied; draft and attachments kept.".into();
            return TuiAction::Redraw;
        }
        if let Some(issue) = self.coding_preflight_issue.as_deref() {
            self.status = format!(
                "Coding workflow unavailable: {issue}. Draft and attachments kept; use /setup to choose a supported provider."
            );
            return TuiAction::Redraw;
        }
        if self.manual_compaction.is_some() {
            self.status =
                "Manual compaction is active; draft and attachments kept. Wait or use /stop."
                    .into();
            return TuiAction::Redraw;
        }
        let Some(target) = self.submission_target() else {
            self.status =
                "Workspace/session identity is not loaded; draft and attachments kept".into();
            return TuiAction::Redraw;
        };
        if self.files_preparing() {
            self.status =
                "Attachments are still being prepared; wait a moment. Draft and attachments kept."
                    .into();
            return TuiAction::Redraw;
        }
        if self.active_run_id.is_some() || self.followups.has_in_flight(&target) {
            self.status = "A run is still working. Attachments go out with the next message once it finishes; draft and attachments kept.".into();
            return TuiAction::Redraw;
        }
        let text = prompt.trim().to_owned();
        let text = if text.is_empty() {
            DEFAULT_PROMPT.to_owned()
        } else {
            text
        };
        let files: Vec<FileAttachment> = self
            .pending_files
            .drain(..)
            .filter_map(|pending| pending.file)
            .collect();
        let note = att::attachment_note(
            &files
                .iter()
                .map(|file| att::sanitize_name(&file.name))
                .collect::<Vec<_>>(),
        );
        self.next_skill = None;
        self.clear_composer();
        self.record_user_prompt(&format!("{text}{note}"));
        TuiAction::Dispatch(AppCommand::SubmitTaskWithFiles {
            prompt: text,
            files,
        })
    }

    /// `/steer` cannot carry files, so it is refused while some are pending.
    pub(super) fn steering_with_files_refused(&mut self) -> bool {
        if self.pending_files.is_empty() {
            return false;
        }
        self.status = "Steering cannot carry attachments. Use /detach first, or send them with a new message once the run finishes; draft and attachments kept.".into();
        true
    }
}
