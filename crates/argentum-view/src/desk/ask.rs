// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A request for permission, as a question with honest answers.
//!
//! An answer never promises less than the runtime gives. Its longer approvals cover
//! either exactly this call, or every call that needs the same permission, and the
//! labels say which.

use argentum_domain::{
    modules::{WEB_FETCH_TOOL, WEB_REQUEST_TOOL, WEB_SEARCH_TOOL},
    ApprovalId, ApprovalRequest, ApprovalScope, Capability, RunId, SessionId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Files,
    Web,
    Computer,
    /// Argentum's own settings.
    App,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub label: &'static str,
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
    /// What else belongs to the decision.
    pub notes: Vec<String>,
    /// The answer that stays, if there is an honest one.
    pub always: Option<Offer>,
    /// Wider answers, from the smallest to the largest.
    pub wider: Vec<Offer>,
}

impl Ask {
    pub fn new(request: &ApprovalRequest, chat: Option<SessionId>) -> Self {
        let has = |capability| request.capabilities.contains(&capability);
        let kind = match request.tool_id.as_str() {
            "execute_shell" | "execute_argv" => Kind::Command,
            "ui_update" | "argentum_update" | "argentum_inspect" | "ui_inspect" => Kind::App,
            _ if has(Capability::ControlDesktop) => Kind::Computer,
            WEB_FETCH_TOOL | WEB_SEARCH_TOOL | WEB_REQUEST_TOOL => Kind::Web,
            _ if has(Capability::WriteFiles) => Kind::Files,
            _ => Kind::Other,
        };
        let title = match (kind, request.tool_id.as_str()) {
            (Kind::Command, _) => "Run this command?".to_owned(),
            (Kind::Files, "delete_file") => "Delete this file?".to_owned(),
            (Kind::Files, _) => "Change these files?".to_owned(),
            (Kind::Web, WEB_SEARCH_TOOL) => "Search the web?".to_owned(),
            (Kind::Web, WEB_REQUEST_TOOL) => "Send this web request?".to_owned(),
            (Kind::Web, _) => "Open this website?".to_owned(),
            (Kind::Computer, "desktop_look" | "desktop_list_windows" | "desktop_inspect") => {
                "Look at your open windows?".to_owned()
            }
            (Kind::Computer, "desktop_screenshot") => "Take a picture of a window?".to_owned(),
            (Kind::Computer, _) => "Use this app?".to_owned(),
            (Kind::App, "argentum_inspect" | "ui_inspect") => {
                "Read Argentum's settings?".to_owned()
            }
            (Kind::App, _) => "Change Argentum's settings?".to_owned(),
            (Kind::Other, _) => format!("{}?", request.action.trim_end_matches(['.', '?'])),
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
                    notes.insert(0, "Only the start of this command is shown".to_owned());
                }
            }
        }
        notes.extend(details(&request.reason));
        let every = |scope: ApprovalScope, label, place: &str| {
            let what = match kind {
                Kind::Command => "Every command",
                Kind::Files => "Every change to files",
                Kind::Computer => "Every use of other apps",
                _ => "Everything that needs the same permission",
            };
            Offer {
                label,
                covers: format!("{what} in this {place}, without asking again"),
                scope,
            }
        };
        let always = match kind {
            // Nobody allows for good what they could not read.
            Kind::Command if whole => Some(Offer {
                label: "Always allow",
                covers: "Exactly this command in this project".to_owned(),
                scope: ApprovalScope::Action,
            }),
            Kind::Web => Some(Offer {
                label: "Always allow",
                covers: format!("{} in this project", request.target),
                scope: ApprovalScope::Action,
            }),
            // The same edit does not come twice, so a lasting answer would do nothing.
            _ => None,
        };
        let wider = match kind {
            Kind::Command | Kind::Files | Kind::Computer | Kind::Other => vec![
                every(ApprovalScope::Run, "Allow in this run", "run"),
                every(ApprovalScope::Session, "Allow in this chat", "chat"),
            ],
            // The runtime narrows a longer answer for the web to this address, and each
            // change to the settings is asked for on its own.
            Kind::Web | Kind::App => Vec::new(),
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
        }
    }
}

/// "app; timeout 120000 ms; keeps running ...; environment A, B".
fn limits_as_words(limits: &str) -> Vec<String> {
    let mut notes = Vec::new();
    let mut parts = limits.split("; ");
    match parts.next() {
        Some(folder) if !matches!(folder, "workspace root" | "." | "") => {
            notes.push(format!("In {folder}"));
        }
        _ => {}
    }
    for part in parts {
        if part.starts_with("keeps running") {
            notes.push("Keeps running in the background, up to 30 minutes".to_owned());
        } else if let Some(names) = part.strip_prefix("environment ") {
            if names != "none" {
                notes.push(format!("Sets {names}"));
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
