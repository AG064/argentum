// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The commands of the owner around the agent's work, in words for people.

use argentum_domain::hooks::{HookPoint, MAX_HOOK_TIMEOUT_MS};

/// The module they belong to.
pub const HOOKS: &str = argentum_domain::hooks::HOOKS_CAPABILITY;

pub const fn when(point: HookPoint) -> &'static str {
    match point {
        HookPoint::RunStart => "When a run starts",
        HookPoint::BeforeTool => "Before a tool",
        HookPoint::AfterTool => "After a tool",
        HookPoint::RunStop => "When a run ends",
    }
}

/// What follows from a command there, where something does.
pub const fn follows(point: HookPoint) -> &'static str {
    match point {
        HookPoint::RunStart => "One that fails stops the run",
        HookPoint::BeforeTool => "One that fails stops the tool",
        HookPoint::AfterTool => "The agent reads what it prints",
        HookPoint::RunStop => "",
    }
}

/// The tools a command can wait for: the name the agent calls it by, and what people
/// read.
pub const TOOLS: [(&str, &str); 16] = [
    ("edit_text", "Edits"),
    ("apply_patch", "Edits of several files"),
    ("write_text", "Written files"),
    ("create_directory", "New folders"),
    ("copy_file", "Copied files"),
    ("move_file", "Moved files"),
    ("delete_file", "Deleted files"),
    ("execute_shell", "Shell commands"),
    ("execute_argv", "Programs"),
    ("verify", "Checks"),
    ("inspect_code", "Code checks"),
    ("git_write", "Commits and branches"),
    ("web_search", "Web searches"),
    ("web_fetch", "Web pages"),
    ("web_request", "Web requests"),
    ("extension", "MCP servers"),
];

/// A tool that is not in the list keeps its own name.
pub fn tool(id: &str) -> &str {
    let known = TOOLS.iter().find(|(known, _)| *known == id);
    known.map_or(id, |(_, label)| label)
}

/// A time as it is typed, such as "30", "30 seconds" or "2 minutes". Nothing typed is
/// the usual one.
pub fn time_limit(typed: &str) -> Option<u64> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() {
        return Some(argentum_domain::hooks::DEFAULT_HOOK_TIMEOUT_MS);
    }
    let end = typed.find(|c: char| !c.is_ascii_digit());
    let (number, unit) = typed.split_at(end.unwrap_or(typed.len()));
    let seconds = match unit.trim() {
        "" | "s" | "sec" | "second" | "seconds" => 1_000,
        "m" | "min" | "minute" | "minutes" => 60_000,
        _ => return None,
    };
    let time = number.parse::<u64>().ok()?.checked_mul(seconds)?;
    (1..=MAX_HOOK_TIMEOUT_MS).contains(&time).then_some(time)
}

/// The same for reading.
pub fn time(milliseconds: u64) -> String {
    let (number, unit) = match milliseconds {
        time if time % 60_000 == 0 => (time / 60_000, "minute"),
        time if time % 1_000 == 0 => (time / 1_000, "second"),
        time => return format!("{time} ms"),
    };
    format!("{number} {unit}{}", if number == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_limit_is_read_as_it_is_typed() {
        for (typed, time) in [
            ("", Some(30_000)),
            ("5", Some(5_000)),
            ("90 seconds", Some(90_000)),
            ("2 minutes", Some(120_000)),
            ("5m", Some(300_000)),
            ("0", None),
            ("6 min", None),
            ("soon", None),
            ("-1", None),
        ] {
            assert_eq!(time_limit(typed), time, "{typed}");
        }
        assert_eq!(time(30_000), "30 seconds");
        assert_eq!(time(60_000), "1 minute");
        assert_eq!(time(1_500), "1500 ms");
        assert_eq!(tool("edit_text"), "Edits");
        assert_eq!(tool("desktop_run"), "desktop_run");
    }
}
