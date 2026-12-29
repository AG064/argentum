// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The commands of the owner around the agent's work, in words for people.

use argentum_domain::hooks::{HookPoint, MAX_HOOK_TIMEOUT_MS};

/// The module they belong to.
pub const HOOKS: &str = argentum_domain::hooks::HOOKS_CAPABILITY;

pub fn when(point: HookPoint) -> &'static str {
    match point {
        HookPoint::RunStart => tr!("When a run starts"),
        HookPoint::BeforeTool => tr!("Before a tool"),
        HookPoint::AfterTool => tr!("After a tool"),
        HookPoint::RunStop => tr!("When a run ends"),
    }
}

/// What follows from a command there, where something does.
pub fn follows(point: HookPoint) -> &'static str {
    match point {
        HookPoint::RunStart => tr!("One that fails stops the run"),
        HookPoint::BeforeTool => tr!("One that fails stops the tool"),
        HookPoint::AfterTool => tr!("The agent reads what it prints"),
        HookPoint::RunStop => "",
    }
}

/// The tools a command can wait for: the name the agent calls it by, and what people
/// read.
pub const TOOLS: [(&str, &str); 16] = [
    ("edit_text", said!("Edits")),
    ("apply_patch", said!("Edits of several files")),
    ("write_text", said!("Written files")),
    ("create_directory", said!("New folders")),
    ("copy_file", said!("Copied files")),
    ("move_file", said!("Moved files")),
    ("delete_file", said!("Deleted files")),
    ("execute_shell", said!("Shell commands")),
    ("execute_argv", said!("Programs")),
    ("verify", said!("Checks")),
    ("inspect_code", said!("Code checks")),
    ("git_write", said!("Commits and branches")),
    ("web_search", said!("Web searches")),
    ("web_fetch", said!("Web pages")),
    ("web_request", said!("Web requests")),
    ("extension", said!("MCP servers")),
];

/// A tool that is not in the list keeps its own name.
pub fn tool(id: &str) -> &str {
    let known = TOOLS.iter().find(|(known, _)| *known == id);
    known.map_or(id, |(_, label)| crate::say::text(label))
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
    // The words of every language count in every language.
    let seconds = match unit.trim() {
        "" | "s" | "sec" | "second" | "seconds" => 1_000,
        "sekunde" | "sekunden" | "\u{441}" | "\u{441}\u{435}\u{43a}" => 1_000,
        "\u{441}\u{435}\u{43a}\u{443}\u{43d}\u{434}" => 1_000,
        "\u{441}\u{435}\u{43a}\u{443}\u{43d}\u{434}\u{430}" => 1_000,
        "\u{441}\u{435}\u{43a}\u{443}\u{43d}\u{434}\u{44b}" => 1_000,
        "m" | "min" | "minute" | "minutes" => 60_000,
        "minuten" | "\u{43c}\u{438}\u{43d}" | "\u{43c}\u{438}\u{43d}\u{443}\u{442}" => 60_000,
        "\u{43c}\u{438}\u{43d}\u{443}\u{442}\u{430}" => 60_000,
        "\u{43c}\u{438}\u{43d}\u{443}\u{442}\u{44b}" => 60_000,
        _ => return None,
    };
    let time = number.parse::<u64>().ok()?.checked_mul(seconds)?;
    (1..=MAX_HOOK_TIMEOUT_MS).contains(&time).then_some(time)
}

/// The same for reading.
pub fn time(milliseconds: u64) -> String {
    match milliseconds {
        time if time % 60_000 == 0 => count!(time / 60_000, "{n} minute", "{n} minutes"),
        time if time % 1_000 == 0 => count!(time / 1_000, "{n} second", "{n} seconds"),
        time => tr!("{time} ms", time),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::say::{speak_here, Language};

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
        for language in Language::ALL {
            speak_here(Some(language));
            for limit in [
                1_000, 2_000, 5_000, 21_000, 30_000, 60_000, 120_000, 300_000,
            ] {
                assert_eq!(time_limit(&time(limit)), Some(limit), "{}", time(limit));
            }
        }
        speak_here(None);
        assert_eq!(time(30_000), "30 seconds");
        assert_eq!(time(60_000), "1 minute");
        assert_eq!(time(1_500), "1500 ms");
        assert_eq!(tool("edit_text"), "Edits");
        assert_eq!(tool("desktop_run"), "desktop_run");
    }
}
