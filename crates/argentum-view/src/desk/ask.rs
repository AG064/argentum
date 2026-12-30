// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A request for permission, as a question with honest answers.
//!
//! An answer never promises less than the runtime gives. Its longer approvals cover
//! either exactly this call, or every call that needs the same permission, and the
//! labels say which.

use super::changing::{changing, Changing};
use crate::say::{of_core, of_step, of_use};
use argentum_domain::{
    code::CODE_TOOL,
    modules::{WEB_FETCH_TOOL, WEB_REQUEST_TOOL, WEB_SEARCH_TOOL},
    ApprovalId, ApprovalRequest, ApprovalScope, Capability, ChangePreview, FileChangeKind, RunId,
    SessionId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Files,
    Web,
    Computer,
    /// Argentum's own settings.
    App,
    /// A tool of a connected server.
    Server,
    /// A language server of this computer.
    Code,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub label: &'static str,
    /// How long it counts, in a word or two.
    pub time: &'static str,
    /// What the answer covers, when it is more than this one call.
    pub covers: String,
    pub scope: ApprovalScope,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub id: ApprovalId,
    pub run: RunId,
    pub chat: Option<SessionId>,
    pub kind: Kind,
    pub title: String,
    /// The command, the files or the address, exactly.
    pub what: String,
    /// What would become of each file, where that is known.
    pub changes: Vec<Changing>,
    /// What else belongs to the decision.
    pub notes: Vec<String>,
    /// The answer that stays, if there is an honest one.
    pub always: Option<Offer>,
    /// Wider answers, from the smallest to the largest.
    pub wider: Vec<Offer>,
    /// What was asked for, to be put into words again.
    request: ApprovalRequest,
    previews: Vec<ChangePreview>,
}

impl Ask {
    pub fn new(request: &ApprovalRequest, chat: Option<SessionId>) -> Self {
        let has = |capability| request.capabilities.contains(&capability);
        let kind = match request.tool_id.as_str() {
            "execute_shell" | "execute_argv" => Kind::Command,
            "ui_update" | "argentum_update" | "argentum_inspect" | "ui_inspect" => Kind::App,
            "extension" => Kind::Server,
            _ if has(Capability::ControlDesktop) => Kind::Computer,
            WEB_FETCH_TOOL | WEB_SEARCH_TOOL | WEB_REQUEST_TOOL => Kind::Web,
            CODE_TOOL => Kind::Code,
            _ if has(Capability::WriteFiles) => Kind::Files,
            _ => Kind::Other,
        };
        let title = match (kind, request.tool_id.as_str()) {
            (Kind::Command, _) => tr!("Run this command?").to_owned(),
            (Kind::Files, "delete_file") => tr!("Delete this file?").to_owned(),
            (Kind::Files, _) => tr!("Change these files?").to_owned(),
            (Kind::Web, WEB_SEARCH_TOOL) => tr!("Search the web?").to_owned(),
            (Kind::Web, WEB_REQUEST_TOOL) => tr!("Send this web request?").to_owned(),
            (Kind::Web, _) => tr!("Open this website?").to_owned(),
            (Kind::Computer, "desktop_look" | "desktop_list_windows" | "desktop_inspect") => {
                match request.target.as_str() {
                    "apps on this phone" => tr!("See which apps you have?").to_owned(),
                    one if one.starts_with("app ") => tr!("Read this app?").to_owned(),
                    one if one.starts_with("window ") => tr!("Read this window?").to_owned(),
                    _ => tr!("Look at your open windows?").to_owned(),
                }
            }
            (Kind::Computer, "desktop_screenshot") => tr!("Take a picture of a window?").to_owned(),
            (Kind::Computer, _) => tr!("Use this app?").to_owned(),
            (Kind::App, "argentum_inspect" | "ui_inspect") => {
                tr!("Read Argentum's settings?").to_owned()
            }
            (Kind::App, _) => tr!("Change Argentum's settings?").to_owned(),
            (Kind::Server, _) => match request.target.split_once(": ") {
                Some((server, _)) => tr!("Use {server}?", server),
                None => tr!("Use a connected server?").to_owned(),
            },
            (Kind::Code, _) => tr!("Use this language server?").to_owned(),
            (Kind::Other, _) => match request.action.as_str() {
                "Change local Git state" => tr!("Make this change in Git?").to_owned(),
                "Run an owner-approved registered verification command" => {
                    tr!("Run this check?").to_owned()
                }
                "Start fixed verification" => tr!("Run these checks?").to_owned(),
                "Run isolated supplemental Rust assertions" => {
                    tr!("Run a Rust check that the agent wrote?").to_owned()
                }
                action => format!("{}?", action.trim_end_matches(['.', '?'])),
            },
        };
        let mut notes = Vec::new();
        let mut what = request.target.clone();
        let mut whole = true;
        if kind == Kind::Command {
            if let Some((command, limits)) = request.target.rsplit_once("\ncwd ") {
                what = command.to_owned();
                notes = limits_as_words(limits);
            }
            if let Some(cut) = what.rfind("\n[") {
                // The runtime shows the start of a very long command. That is said where
                // it is seen without reading to the end.
                if what[cut..].ends_with(" more bytes not shown]") {
                    what.truncate(cut);
                    whole = false;
                    notes.insert(0, tr!("Only the start of this command is shown").to_owned());
                }
            }
        }
        match kind {
            Kind::App => what = what.lines().map(of_step).collect::<Vec<_>>().join("\n"),
            // The title says it all.
            Kind::Computer if matches!(&*what, "apps on this phone" | "open windows") => {
                what.clear();
            }
            Kind::Computer => what = what.lines().map(of_use).collect::<Vec<_>>().join("\n"),
            _ => {}
        }
        let mut reason = details(&request.reason);
        let mut tool = String::new();
        if kind == Kind::Server {
            tool = what
                .split_once(": ")
                .map_or("", |(_, tool)| tool)
                .to_owned();
            what = tool.clone();
            // The input is part of what is read, not a note beside it.
            if let Some(at) = reason.iter().position(|line| line.starts_with(INPUT)) {
                let input = reason.remove(at);
                if let Some(input) = shown(&input[INPUT.len()..]) {
                    what = format!("{what}\n{input}");
                }
            }
        }
        notes.extend(reason.iter().map(|line| match kind {
            Kind::Web => of_the_web(line),
            _ => of_core(line),
        }));
        let every = |scope: ApprovalScope| {
            let what = match kind {
                Kind::Command => tr!("Every command"),
                Kind::Files => tr!("Every change to files"),
                Kind::Computer => tr!("Every use of other apps"),
                Kind::Server => tr!("Every tool of every server"),
                _ => tr!("Everything that needs the same permission"),
            };
            let (label, time, covers) = if scope == ApprovalScope::Run {
                (
                    tr!("Allow in this run"),
                    tr!("This run"),
                    tr!("{what} in this run, without asking again", what),
                )
            } else {
                (
                    tr!("Allow in this chat"),
                    tr!("This chat"),
                    tr!("{what} in this chat, without asking again", what),
                )
            };
            Offer {
                label,
                time,
                covers,
                scope,
            }
        };
        let always = match kind {
            // Nobody allows for good what they could not read.
            Kind::Command if whole => Some(Offer {
                label: tr!("Always allow"),
                time: tr!("Always"),
                covers: tr!("Exactly this command in this project").to_owned(),
                scope: ApprovalScope::Action,
            }),
            Kind::Web => Some(Offer {
                label: tr!("Always allow"),
                time: tr!("Always"),
                covers: tr!("{target} in this project", target = request.target),
                scope: ApprovalScope::Action,
            }),
            Kind::Server if !tool.is_empty() => Some(Offer {
                label: tr!("Always allow"),
                time: tr!("Always"),
                covers: tr!("{tool} in this project, with any input", tool),
                scope: ApprovalScope::Action,
            }),
            Kind::Code => Some(Offer {
                label: tr!("Always allow"),
                time: tr!("Always"),
                covers: tr!("{target} in this project", target = request.target),
                scope: ApprovalScope::Action,
            }),
            // The same edit does not come twice, so a lasting answer would do nothing.
            _ => None,
        };
        let wider = match kind {
            // Without a permission there is nothing that a longer answer could keep.
            Kind::Other if request.capabilities.is_empty() => Vec::new(),
            Kind::Command | Kind::Files | Kind::Computer | Kind::Server | Kind::Other => {
                vec![every(ApprovalScope::Run), every(ApprovalScope::Session)]
            }
            // The runtime narrows a longer answer for the web to this address, and each
            // change to the settings is asked for on its own. What starts a language
            // server for a chat would allow every program with it.
            Kind::Web | Kind::App | Kind::Code => Vec::new(),
        };
        Self {
            id: request.id,
            run: request.run_id,
            chat,
            kind,
            title,
            what,
            notes,
            always,
            wider,
            request: request.clone(),
            changes: Vec::new(),
            previews: Vec::new(),
        }
    }

    /// What a yes would do to the files, as the runtime worked it out.
    pub(super) fn show(&mut self, previews: Vec<ChangePreview>) {
        self.changes = changing(&previews);
        if let ([one], Kind::Files) = (&previews[..], self.kind) {
            self.title = match one.kind {
                FileChangeKind::Added => tr!("Create this file?"),
                FileChangeKind::Modified => tr!("Change this file?"),
                FileChangeKind::Deleted => tr!("Delete this file?"),
            }
            .to_owned();
        }
        self.previews = previews;
    }

    /// The same question in the language that is spoken now.
    pub(super) fn anew(&self) -> Self {
        let mut ask = Self::new(&self.request, self.chat);
        ask.show(self.previews.clone());
        ask
    }
}

/// What a tool of the web says it does, with the whole address or the words.
fn of_the_web(line: &str) -> String {
    if let Some(address) = line.strip_prefix("Read ") {
        return tr!("Read {what}", what = address.trim_end_matches('.'));
    }
    if let Some(words) = line.strip_prefix("Search for ") {
        return tr!(
            "Search the web for {what}",
            what = words.trim_end_matches('.')
        );
    }
    line.to_owned()
}

/// What the runtime puts before the input of a server's tool, on a line of its own.
const INPUT: &str = "Input: ";

/// The input of a tool, one line for each value where it has names.
fn shown(input: &str) -> Option<String> {
    let input = input.trim();
    let Ok(serde_json::Value::Object(values)) = serde_json::from_str(input) else {
        // Too long to be whole: it is shown as it is.
        return (!input.is_empty() && input != "null").then(|| input.to_owned());
    };
    let line = |(name, value): (&String, &serde_json::Value)| match value {
        // A name that could pass for something else is shown as it was sent.
        serde_json::Value::String(text) if !text.contains(char::is_control) => {
            format!("{name}: {text}")
        }
        value => format!("{name}: {value}"),
    };
    let lines: Vec<String> = values.iter().map(line).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// "app; timeout 120000 ms; keeps running ...; environment A, B".
fn limits_as_words(limits: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let mut parts = limits.split("; ");
    match parts.next() {
        Some(folder) if !matches!(folder, "workspace root" | "." | "") => {
            notes.push(tr!("In {folder}", folder));
        }
        _ => {}
    }
    for part in parts {
        if part.starts_with("keeps running") {
            notes.push(tr!("Keeps running in the background, up to 30 minutes").to_owned());
        } else if let Some(names) = part.strip_prefix("environment ") {
            if names != "none" {
                notes.push(tr!("Sets {names}", names));
            }
        } else if !part.starts_with("timeout ") {
            // Nothing the runtime adds later may go missing.
            notes.push(part.to_owned());
        }
    }
    notes
}

/// The reason without the sentence that only repeats the action.
fn details(reason: &str) -> Vec<String> {
    let mut rest = String::new();
    for line in reason.lines() {
        let line = match line.find("Argentum requested permission to ") {
            Some(at) => {
                let (before, after) = line.split_at(at);
                let after = after.split_once(". ").map_or("", |(_, after)| after);
                format!("{before}{after}")
            }
            None => line.to_owned(),
        };
        rest.push_str(line.trim());
        rest.push('\n');
    }
    rest.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| match line.find("A longer approval allows ") {
            Some(at) => line[..at].trim().to_owned(),
            None => line.to_owned(),
        })
        .filter(|line| !line.is_empty())
        .collect()
}
