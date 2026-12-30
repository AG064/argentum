// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the runtime reports about a run, as changes to its [`Turn`].
//!
//! A run that is watched and a run that is opened later go through the same words
//! here, so a chat looks the same in both. Tests compare the two.

use argentum_domain::{
    code::CODE_TOOL,
    helpers::HELPER_TOOL,
    modules::{WEB_FETCH_TOOL, WEB_REQUEST_TOOL, WEB_SEARCH_TOOL},
    reply_steps::{reply_steps, REASONING_STEP_ANCHOR, REASONING_STEP_MARK},
    secret_mask, FileChangeRecord, SteeringNote, ToolCallId, ToolResultState, ToolTrace,
};

use crate::turn::{Call, Change, Key, Look, Outcome, Turn};
use std::collections::{HashMap, HashSet};

/// Follows one run while it works.
#[derive(Clone, Debug, Default)]
pub struct Follow {
    /// The model request, and the piece of its text between tool calls.
    step: usize,
    piece: usize,
    /// The thought of this step, once it has one, and whether it still grows.
    thought: bool,
    thinking: bool,
    thought_ms: u64,
    writing: bool,
    /// Spaces that show only if more follows.
    thought_gap: String,
    text_gap: String,
    tags: Tags,
    /// Descriptions that came before their call started.
    described: HashMap<ToolCallId, String>,
    started: HashSet<ToolCallId>,
}

impl Follow {
    fn key(&self, part: &str) -> Key {
        Key(format!("{}/{part}", self.step))
    }

    /// More of the shown reasoning, with the marks the runtime puts in it.
    pub fn reasoning(&mut self, turn: &mut Turn, text: &str) {
        for (number, section) in text.split(REASONING_STEP_MARK).enumerate() {
            if number == 0 {
                self.section(turn, section);
                continue;
            }
            self.next_step(turn);
            let section = section.trim_start_matches(['\n', '\r', ' ']);
            let rest = match section.strip_prefix(REASONING_STEP_ANCHOR) {
                Some(rest) if rest.starts_with(|c: char| c.is_ascii_digit()) => {
                    rest.split_once('\n').map_or("", |(_, rest)| rest)
                }
                _ => section,
            };
            self.section(turn, rest);
        }
    }

    fn section(&mut self, turn: &mut Turn, mut text: &str) {
        while let Some((before, mark)) = text.split_once(REASONING_STEP_ANCHOR) {
            self.think(turn, before);
            let (mark, rest) = mark.split_once('\n').unwrap_or((mark, ""));
            if let Some(took) = mark.strip_prefix('~') {
                self.thought_ms = self
                    .thought_ms
                    .saturating_add(took.trim().parse().unwrap_or(0));
                self.end_thinking(turn);
            } else if mark.starts_with('@') {
                self.end_thinking(turn);
                self.end_text(turn);
            }
            text = rest;
        }
        self.think(turn, text);
    }

    fn think(&mut self, turn: &mut Turn, text: &str) {
        let Some(text) = held(&mut self.thought_gap, self.thought, text) else {
            return;
        };
        self.thought = true;
        self.thinking = true;
        turn.apply(Change::Think(self.key("think"), text));
    }

    fn end_thinking(&mut self, turn: &mut Turn) {
        if self.thought {
            self.thinking = false;
            let took = u32::try_from((self.thought_ms + 500) / 1000).unwrap_or(u32::MAX);
            turn.apply(Change::ThinkEnded(self.key("think"), took));
        }
    }

    /// More of the reply.
    pub fn text(&mut self, turn: &mut Turn, text: &str) {
        let mut tags = std::mem::take(&mut self.tags);
        tags.feed(text, |thought, part| self.part(turn, thought, part));
        self.tags = tags;
    }

    fn part(&mut self, turn: &mut Turn, thought: bool, text: &str) {
        let name = if thought { "tag" } else { "say" };
        let Some(text) = held(&mut self.text_gap, self.writing, text) else {
            return;
        };
        if self.thinking {
            self.end_thinking(turn);
        }
        self.writing = true;
        let key = self.key(&format!("{name}{}", self.piece));
        turn.apply(if thought {
            Change::Think(key, text)
        } else {
            Change::Say(key, text)
        });
    }

    /// The text up to here is one step. More text starts another.
    fn end_text(&mut self, turn: &mut Turn) {
        let tags = std::mem::take(&mut self.tags);
        tags.finish(|thought, part| self.part(turn, thought, part));
        self.close_piece(turn);
    }

    fn close_piece(&mut self, turn: &mut Turn) {
        self.text_gap.clear();
        if std::mem::take(&mut self.writing) {
            turn.apply(Change::ThinkEnded(
                self.key(&format!("tag{}", self.piece)),
                0,
            ));
            turn.apply(Change::SayEnded(self.key(&format!("say{}", self.piece))));
            self.piece += 1;
        }
    }

    fn next_step(&mut self, turn: &mut Turn) {
        if self.thinking {
            self.end_thinking(turn);
        }
        self.end_text(turn);
        self.step += 1;
        self.piece = 0;
        self.thought = false;
        self.thinking = false;
        self.thought_ms = 0;
        self.thought_gap.clear();
    }

    pub fn described(&mut self, call: ToolCallId, text: &str) {
        self.described.insert(call, text.to_owned());
    }

    pub fn started(&mut self, turn: &mut Turn, trace: &ToolTrace) {
        if self.thinking {
            self.end_thinking(turn);
        }
        if self.started.insert(trace.id) {
            let described = self.described.remove(&trace.id);
            start(place(turn, trace), trace, described.as_deref());
        }
    }

    pub fn finished(&mut self, turn: &mut Turn, trace: &ToolTrace) {
        if trace.result == ToolResultState::Running {
            return self.started(turn, trace);
        }
        self.started(turn, trace);
        finish(place(turn, trace), trace);
    }

    pub fn told(&mut self, turn: &mut Turn, id: &str, text: &str) {
        turn.apply(Change::Told(told_key(id), text.to_owned()));
    }
}

/// Where a call belongs: in the helper that made it, or in the run itself.
fn place<'a>(turn: &'a mut Turn, trace: &ToolTrace) -> &'a mut Turn {
    let helper = trace.within.map(|helper| Key(helper.to_string()));
    match helper.filter(|helper| turn.helper(helper).is_some()) {
        Some(helper) => turn.helper(&helper).expect("it was there"),
        None => turn,
    }
}

fn told_key(id: &str) -> Key {
    Key(format!("told {id}"))
}

/// Text to show now. Spaces at the start never show, and spaces at the end wait until
/// more text follows.
fn held(gap: &mut String, begun: bool, text: &str) -> Option<String> {
    if text.trim().is_empty() {
        if begun {
            gap.push_str(text);
        }
        return None;
    }
    let mut whole = std::mem::take(gap);
    whole.push_str(if begun { text } else { text.trim_start() });
    let end = whole.trim_end().len();
    *gap = whole.split_off(end);
    Some(whole)
}

/// Some models write their thinking into the reply, between tags.
#[derive(Clone, Debug, Default)]
struct Tags {
    thinking: bool,
    /// The start of what may become a tag.
    held: String,
}

impl Tags {
    const OPEN: &'static str = "<think>";
    const CLOSE: &'static str = "</think>";

    fn feed(&mut self, text: &str, mut out: impl FnMut(bool, &str)) {
        self.held.push_str(text);
        loop {
            // A closing tag without an opening one is not text either.
            let open = self.held.find(Self::OPEN).filter(|_| !self.thinking);
            let close = self.held.find(Self::CLOSE);
            let (at, tag) = match (open, close) {
                (Some(open), Some(close)) if close < open => (close, Self::CLOSE),
                (Some(open), _) => (open, Self::OPEN),
                (None, Some(close)) => (close, Self::CLOSE),
                (None, None) => break,
            };
            if at > 0 {
                out(self.thinking, &self.held[..at]);
            }
            self.held.drain(..at + tag.len());
            self.thinking = tag == Self::OPEN;
        }
        // What is left may end in the start of a tag.
        let keep = (1..Self::CLOSE.len())
            .rev()
            .filter(|length| *length <= self.held.len())
            .map(|length| self.held.len() - length)
            .find(|at| {
                self.held.is_char_boundary(*at) && {
                    let end = &self.held[*at..];
                    Self::OPEN.starts_with(end) || Self::CLOSE.starts_with(end)
                }
            })
            .unwrap_or(self.held.len());
        if keep > 0 {
            out(self.thinking, &self.held[..keep]);
            self.held.drain(..keep);
        }
    }

    fn finish(self, mut out: impl FnMut(bool, &str)) {
        if !self.held.is_empty() {
            out(self.thinking, &self.held);
        }
    }
}

/// A run that ended, from what was stored about it.
pub struct Stored<'a> {
    pub prompt: &'a str,
    pub reasoning: &'a str,
    pub text: &'a str,
    /// Finished calls of this run, oldest first.
    pub traces: &'a [&'a ToolTrace],
    pub told: &'a [&'a SteeringNote],
    pub outcome: Outcome,
    pub seconds: u32,
}

impl Stored<'_> {
    pub fn turn(&self) -> Turn {
        let mut turn = Turn::new(self.prompt);
        let mut follow = Follow::default();
        let steps = reply_steps(self.reasoning, self.text);
        // What helpers called shows in them, not beside them.
        let helpers: HashSet<ToolCallId> = self
            .traces
            .iter()
            .filter(|trace| trace.tool_id == HELPER_TOOL)
            .map(|trace| trace.id)
            .collect();
        let in_helper =
            |trace: &ToolTrace| trace.within.is_some_and(|helper| helpers.contains(&helper));
        let play = |follow: &mut Follow, turn: &mut Turn, trace: &ToolTrace| {
            follow.started(turn, trace);
            for inner in self.traces {
                if inner.within == Some(trace.id) {
                    follow.finished(turn, inner);
                }
            }
            follow.finished(turn, trace);
        };
        let placed: HashSet<&str> = steps
            .iter()
            .flat_map(|step| &step.tools)
            .map(|tool| tool.call_id.as_str())
            .collect();
        // Calls from before their place was stored, and what was added to the run,
        // stand before the text of the last step.
        let last = steps.len().saturating_sub(1);
        let mut early = Some(
            self.traces
                .iter()
                .filter(|trace| !in_helper(trace))
                .filter(|trace| !placed.contains(trace.id.to_string().as_str())),
        );
        for (number, step) in steps.iter().enumerate() {
            if number > 0 {
                follow.next_step(&mut turn);
            }
            follow.think(&mut turn, &step.reasoning);
            follow.thought_ms = step.thought_ms.unwrap_or(0);
            follow.end_thinking(&mut turn);
            if number == last {
                for trace in early.take().into_iter().flatten() {
                    play(&mut follow, &mut turn, trace);
                }
                for note in self.told {
                    follow.told(&mut turn, &note.entry_id, &note.text);
                }
            }
            let mut from = 0;
            for tool in &step.tools {
                let to = tool.offset.clamp(from, step.answer.len());
                follow.text(&mut turn, &step.answer[from..to]);
                follow.end_text(&mut turn);
                from = to;
                if let Some(trace) = self
                    .traces
                    .iter()
                    .find(|trace| trace.id.to_string() == tool.call_id)
                {
                    play(&mut follow, &mut turn, trace);
                }
            }
            follow.text(&mut turn, &step.answer[from..]);
            follow.end_text(&mut turn);
        }
        turn.apply(Change::Ended(self.outcome, self.seconds));
        turn
    }
}

/// Ties the changes that were recorded for a run to its edits, oldest first.
pub fn record<'a>(turn: &mut Turn, changes: impl IntoIterator<Item = &'a FileChangeRecord>) {
    for change in changes {
        turn.record(
            &change.id.to_string(),
            &change.relative_path,
            change.additions,
            change.removals,
        );
    }
}

const EDITS: [&str; 7] = [
    "write_text",
    "edit_text",
    "apply_patch",
    "move_file",
    "copy_file",
    "delete_file",
    "create_directory",
];

/// Typed text and pressed keys never show.
fn private(tool: &str) -> bool {
    matches!(
        tool,
        "desktop_run"
            | "desktop_action"
            | "desktop_type_text"
            | "desktop_type"
            | "desktop_keys"
            | "desktop_key"
    )
}

/// The files in what an edit says it will do or did: a word and a quoted path a line.
fn files(summary: &str) -> Vec<String> {
    let summary = summary
        .strip_prefix("Line replacement: ")
        .unwrap_or(summary);
    summary
        .lines()
        .filter_map(|line| {
            let rest = [
                "Create", "Created", "Modify", "Modified", "Delete", "Deleted",
            ]
            .iter()
            .find_map(|word| line.strip_prefix(&format!("{word} \"")))?;
            let mut path = String::new();
            let mut letters = rest.chars();
            while let Some(letter) = letters.next() {
                match letter {
                    '"' => return Some(path),
                    '\\' => path.push(match letters.next()? {
                        'n' => '\n',
                        't' => '\t',
                        other => other,
                    }),
                    other => path.push(other),
                }
            }
            None
        })
        .collect()
}

/// What a finished call did.
pub(crate) fn called(trace: &ToolTrace) -> Call {
    call(trace, None)
}

fn call(trace: &ToolTrace, described: Option<&str>) -> Call {
    let target = trace.summary.lines().next().unwrap_or_default().trim();
    // `Searched for "x"` says more than the folder it searched.
    let quoted = described.and_then(|text| {
        let (_, text) = text.split_once('"')?;
        Some(text.strip_suffix('"').unwrap_or(text).to_owned())
    });
    match trace.tool_id.as_str() {
        "read_text" | "file_metadata" | "read_binary_metadata" => {
            Call::Look(Look::Read, target.to_owned())
        }
        "list_directory" if matches!(target, "" | ".") => {
            Call::Look(Look::List, tr!("The project folder").to_owned())
        }
        "list_directory" => Call::Look(Look::List, target.to_owned()),
        "search_text" | "search_filenames" => Call::Look(
            Look::Search,
            quoted.unwrap_or_else(|| {
                if matches!(target, "" | ".") {
                    tr!("The project folder").to_owned()
                } else {
                    target.to_owned()
                }
            }),
        ),
        WEB_SEARCH_TOOL => Call::Look(Look::WebSearch, quoted.unwrap_or_else(|| target.to_owned())),
        WEB_FETCH_TOOL => Call::Look(
            Look::Web,
            described
                .and_then(|text| text.strip_prefix("Read "))
                .filter(|text| !text.is_empty())
                .unwrap_or(target)
                .to_owned(),
        ),
        "execute_shell" | "execute_argv" => Call::Run(command(&trace.summary)),
        HELPER_TOOL => Call::Help(target.to_owned()),
        // While it works, its summary is only the server that is asked.
        CODE_TOOL => {
            let ended = trace.summary.contains("\n\n").then_some(target);
            let what = described.or(ended).unwrap_or(tr!("Checked code"));
            Call::Check(what.to_owned())
        }
        tool if EDITS.contains(&tool) => {
            let first = files(&trace.summary).into_iter().next();
            Call::Edit(first.unwrap_or_else(|| target.to_owned()))
        }
        tool => {
            let (name, detail) = other(tool, target);
            if tool.starts_with("desktop_") {
                Call::App(name, detail)
            } else {
                Call::Other(name, detail)
            }
        }
    }
}

fn start(turn: &mut Turn, trace: &ToolTrace, described: Option<&str>) {
    let key = Key(trace.id.to_string());
    let call = call(trace, described);
    let edits = matches!(call, Call::Edit(_));
    turn.apply(Change::CallStarted(key.clone(), call));
    if edits {
        // Every file of the call takes its place at once.
        for path in files(&trace.summary).into_iter().skip(1) {
            turn.apply(Change::Edited {
                key: key.clone(),
                path,
                added: 0,
                removed: 0,
                diff: String::new(),
            });
        }
    }
}

/// The whole command, with what looks like a secret hidden. The runtime writes the
/// folder and the limits on the last line.
pub(crate) fn command(summary: &str) -> String {
    let command = summary
        .rfind("\ncwd ")
        .map_or(summary, |end| &summary[..end]);
    secret_mask::mask_command(command)
}

/// A tool without a step of its own kind: what was done, and to what.
fn other(tool: &str, target: &str) -> (String, String) {
    if private(tool) {
        return (
            tr!("Used an app").to_owned(),
            app(target).unwrap_or_else(|| tr!("What was typed is hidden").to_owned()),
        );
    }
    if let Some((server, what)) = target.split_once(": ").filter(|_| tool == "extension") {
        return match what {
            "its tools" | "its resources" => (tr!("Looked at {server}", server), String::new()),
            what => (tr!("Used {server}", server), what.to_owned()),
        };
    }
    let name = match tool {
        "git_read" => tr!("Looked at Git"),
        "git_write" => tr!("Changed Git"),
        WEB_REQUEST_TOOL => tr!("Sent a web request"),
        "verify" | "start_verification" | "poll_process_job" | "check_rust" => tr!("Ran checks"),
        "cancel_process_job" => tr!("Stopped the checks"),
        "ui_inspect" | "argentum_inspect" => tr!("Read Argentum's settings"),
        "ui_update" | "argentum_update" => tr!("Changed Argentum's settings"),
        "read_output" => tr!("Read more of an output"),
        "desktop_look" if target == "apps on this phone" => tr!("Looked at your apps"),
        "desktop_look" if target.starts_with("app ") => tr!("Read an app"),
        "desktop_look" if target.starts_with("window ") => tr!("Read a window"),
        "desktop_look" | "desktop_list_windows" | "desktop_inspect" => {
            tr!("Looked at the open windows")
        }
        "desktop_screenshot" => tr!("Took a picture of a window"),
        "extension" => tr!("Looked at the connected servers"),
        _ => "",
    };
    if name.is_empty() {
        // An unknown tool goes by its own name.
        let mut words = tool.replace(['_', '.', '-'], " ");
        if let Some(first) = words.get(..1).map(str::to_uppercase) {
            words.replace_range(..1, &first);
        }
        return (words, target.to_owned());
    }
    let detail = match tool {
        "git_read" | "git_write" => git(target),
        WEB_REQUEST_TOOL => target.to_owned(),
        "desktop_look" => app(target).unwrap_or_default(),
        _ => String::new(),
    };
    (name.to_owned(), detail)
}

/// The name of an app or a window, out of `window "Notes"`.
fn app(target: &str) -> Option<String> {
    let name = target
        .strip_prefix("app ")
        .or_else(|| target.strip_prefix("window "))?;
    serde_json::from_str(name).ok()
}

/// "Git branch switch; name=main" as "branch switch, main".
fn git(target: &str) -> String {
    let target = target.strip_prefix("Git ").unwrap_or(target);
    let mut parts = target.split("; ");
    let mut text = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        if let Some(("name" | "path" | "revision", value)) = part.split_once('=') {
            if value != "all" {
                text.push_str(", ");
                text.push_str(value);
            }
        }
    }
    text
}

/// How a call ended.
pub(crate) fn outcome(trace: &ToolTrace) -> Outcome {
    match trace.result {
        ToolResultState::Succeeded | ToolResultState::Running => Outcome::Done,
        ToolResultState::Cancelled => Outcome::Stopped,
        ToolResultState::NotExecuted => Outcome::Skipped,
        // A call the person refused never started.
        ToolResultState::Failed if trace.duration_ms == Some(0) => Outcome::Skipped,
        ToolResultState::Failed => Outcome::Failed,
    }
}

fn finish(turn: &mut Turn, trace: &ToolTrace) {
    let key = Key(trace.id.to_string());
    let outcome = outcome(trace);
    if trace.tool_id == HELPER_TOOL {
        // What it does stands first, and then what came of it.
        if let Some((_, answer)) = trace.summary.split_once("\n\n") {
            turn.apply(Change::Answered(key.clone(), answer.trim().to_owned()));
        }
    } else if trace.tool_id == CODE_TOOL {
        if let Some((_, found)) = trace.summary.split_once("\n\n") {
            turn.apply(Change::CallNote(key.clone(), found.trim().to_owned()));
        }
    } else if outcome == Outcome::Failed {
        if let Some(why) = why(trace) {
            turn.apply(Change::CallNote(key.clone(), why));
        }
    }
    turn.apply(Change::CallEnded {
        key,
        outcome,
        seconds: trace
            .duration_ms
            .map(|ms| u32::try_from((ms + 500) / 1000).unwrap_or(u32::MAX)),
    });
}

/// Why a call failed. The runtime writes it after what the call was.
fn why(trace: &ToolTrace) -> Option<String> {
    let text = match trace.tool_id.as_str() {
        "execute_shell" | "execute_argv" => {
            let limits = &trace.summary[trace.summary.rfind("\ncwd ")?..];
            let after = limits.split_once("; environment ")?.1;
            // The names of the environment end at the first space without a comma.
            let mut end = 0;
            for word in after.split_inclusive(' ') {
                end += word.len();
                if !word.trim_end().ends_with(',') {
                    break;
                }
            }
            after[end..].trim()
        }
        tool if EDITS.contains(&tool) => trace.summary.rsplit_once("\" ")?.1.trim(),
        _ if private(&trace.tool_id) => return None,
        _ => trace.summary.trim(),
    };
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests;
