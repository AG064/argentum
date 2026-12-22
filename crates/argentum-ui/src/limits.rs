// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Limits page: tool limits and the run budget, as the owner sets them.
//!
//! Values are checked here against the same ranges the runtime and the
//! `argentum` command use, so a bad value is shown next to the page and
//! nothing is sent. The runtime checks them again before saving. A limit only
//! sizes work that policy has already allowed; nothing here grants anything.

use argentum_domain::run_budget::{
    RunBudget, MAX_COMPACT_PERCENT, MAX_MAX_SECONDS, MIN_COMPACT_PERCENT, MIN_MAX_SECONDS,
};
use argentum_domain::tool_limits::{ToolLimitError, ToolLimitOverrides, ToolLimits};
use argentum_domain::AppCommand;
use slint::{ComponentHandle, SharedString};

use crate::{App, MainWindow};

const READ_LINES_TEXT: &str = "Lines per read must be a whole number from 200 to 2000.";
const WRITE_BYTES_TEXT: &str = "Bytes per write must be a whole number from 65536 to 1048576.";
const SEARCH_FILES_TEXT: &str = "Files per search must be a whole number from 4096 to 65536.";
const TOKENS_TEXT: &str = "Tokens per run must be a whole number from 1000 to 1000000000.";
const MINUTES_TEXT: &str = "Minutes per run must be a whole number from 1 to 10080 (7 days).";
const COMPACT_TEXT: &str = "Compact at must be a whole number from 20 to 95.";

/// Reads the page's fields. An empty tool limit follows the model's context
/// window; the run budget needs both values.
pub(crate) fn parse(
    read_lines: &str,
    write_bytes: &str,
    search_files: &str,
    budget_tokens: &str,
    budget_minutes: &str,
    compact_percent: &str,
) -> Result<(ToolLimitOverrides, RunBudget), &'static str> {
    let optional = |text: &str, message: &'static str| -> Result<Option<u64>, &'static str> {
        let text = text.trim();
        if text.is_empty() {
            return Ok(None);
        }
        text.parse::<u64>().map(Some).map_err(|_| message)
    };
    let overrides = ToolLimitOverrides {
        read_lines: optional(read_lines, READ_LINES_TEXT)?
            .map(|lines| u16::try_from(lines).map_err(|_| READ_LINES_TEXT))
            .transpose()?,
        write_bytes: optional(write_bytes, WRITE_BYTES_TEXT)?
            .map(|bytes| usize::try_from(bytes).map_err(|_| WRITE_BYTES_TEXT))
            .transpose()?,
        search_files: optional(search_files, SEARCH_FILES_TEXT)?,
    };
    ToolLimits::for_context_window(None)
        .with_overrides(overrides)
        .map_err(|error| match error {
            ToolLimitError::ReadLines(_) => READ_LINES_TEXT,
            ToolLimitError::WriteBytes(_) => WRITE_BYTES_TEXT,
            _ => SEARCH_FILES_TEXT,
        })?;
    let max_tokens = budget_tokens
        .trim()
        .parse::<u64>()
        .map_err(|_| TOKENS_TEXT)?;
    let max_seconds = budget_minutes
        .trim()
        .parse::<u64>()
        .ok()
        .and_then(|minutes| minutes.checked_mul(60))
        .ok_or(MINUTES_TEXT)?;
    let compact_percent = compact_percent
        .trim()
        .trim_end_matches('%')
        .trim_end()
        .parse::<u8>()
        .ok()
        .filter(|percent| (MIN_COMPACT_PERCENT..=MAX_COMPACT_PERCENT).contains(percent))
        .ok_or(COMPACT_TEXT)?;
    let budget = RunBudget {
        max_tokens,
        max_seconds,
        compact_percent,
    };
    if budget.validate().is_err() {
        return Err(
            if (MIN_MAX_SECONDS..=MAX_MAX_SECONDS).contains(&max_seconds) {
                TOKENS_TEXT
            } else {
                MINUTES_TEXT
            },
        );
    }
    Ok((overrides, budget))
}

fn optional_text<T: ToString>(value: Option<T>) -> SharedString {
    value
        .map(|value| value.to_string())
        .unwrap_or_default()
        .into()
}

/// What `--tool-limit` set when Argentum started, or "" when nothing.
fn command_line_text(command_line: ToolLimitOverrides) -> String {
    let mut parts = Vec::new();
    if let Some(lines) = command_line.read_lines {
        parts.push(format!("lines per read {lines}"));
    }
    if let Some(bytes) = command_line.write_bytes {
        parts.push(format!("bytes per write {bytes}"));
    }
    if let Some(files) = command_line.search_files {
        parts.push(format!("files per search {files}"));
    }
    if parts.is_empty() {
        return String::new();
    }
    format!(
        "Argentum was started with --tool-limit: {}. Until it closes, these replace the values saved here.",
        parts.join(", ")
    )
}

fn show_budget(app: &App, budget: RunBudget) {
    app.set_limits_budget_tokens(budget.max_tokens.to_string().into());
    app.set_limits_budget_minutes(budget.max_seconds.div_ceil(60).to_string().into());
    app.set_limits_compact_percent(budget.compact_percent.to_string().into());
    app.set_compact_percent(i32::from(budget.compact_percent));
}

pub(crate) fn loaded(
    window: &MainWindow,
    tool_limits: ToolLimitOverrides,
    command_line: ToolLimitOverrides,
    run_budget: RunBudget,
    can_save_tool_limits: bool,
) {
    let app = window.global::<App>();
    let saving = app.get_limits_pending();
    app.set_limits_read_lines(optional_text(tool_limits.read_lines));
    app.set_limits_write_bytes(optional_text(tool_limits.write_bytes));
    app.set_limits_search_files(optional_text(tool_limits.search_files));
    show_budget(&app, run_budget);
    app.set_limits_command_line(command_line_text(command_line).into());
    app.set_limits_can_save_tool_limits(can_save_tool_limits);
    app.set_limits_pending(false);
    app.set_limits_error(SharedString::default());
    app.set_limits_notice(if saving {
        "Saved. New runs use these limits.".into()
    } else {
        SharedString::default()
    });
}

pub(crate) fn load(window: &MainWindow) {
    let app = window.global::<App>();
    app.set_limits_error(SharedString::default());
    app.set_limits_notice(SharedString::default());
    crate::dispatch_now(AppCommand::LoadLimits);
}

pub(crate) fn save(window: &MainWindow) {
    let app = window.global::<App>();
    if app.get_limits_pending() {
        return;
    }
    app.set_limits_notice(SharedString::default());
    match parse(
        app.get_limits_read_lines().as_str(),
        app.get_limits_write_bytes().as_str(),
        app.get_limits_search_files().as_str(),
        app.get_limits_budget_tokens().as_str(),
        app.get_limits_budget_minutes().as_str(),
        app.get_limits_compact_percent().as_str(),
    ) {
        Ok((tool_limits, run_budget)) => {
            app.set_limits_error(SharedString::default());
            app.set_limits_pending(true);
            crate::dispatch_now(AppCommand::SaveLimits {
                tool_limits,
                run_budget,
            });
        }
        Err(message) => app.set_limits_error(message.into()),
    }
}

/// Fills the defaults in. Nothing is saved until the owner saves.
pub(crate) fn use_defaults(window: &MainWindow) {
    let app = window.global::<App>();
    if app.get_limits_can_save_tool_limits() {
        app.set_limits_read_lines(SharedString::default());
        app.set_limits_write_bytes(SharedString::default());
        app.set_limits_search_files(SharedString::default());
    }
    show_budget(&app, RunBudget::default());
    app.set_limits_error(SharedString::default());
    app.set_limits_notice("Defaults filled in. Save to use them.".into());
}

/// A save the runtime refused, shown on the page. Only while a save is
/// waiting; returns whether the page took the error.
pub(crate) fn failed(window: &MainWindow, message: &str) -> bool {
    let app = window.global::<App>();
    if !app.get_limits_pending() {
        return false;
    }
    app.set_limits_pending(false);
    app.set_limits_error(format!("Not saved: {message}").into());
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::tool_limits::{
        READ_LINES_MAX, READ_LINES_MIN, SEARCH_FILES_MAX, SEARCH_FILES_MIN, WRITE_BYTES_MAX,
        WRITE_BYTES_MIN,
    };

    #[test]
    fn the_page_uses_the_same_ranges_as_the_command_line() {
        let ok = parse("", "", "", "10000000", "120", "80").expect("defaults");
        assert_eq!(ok.0, ToolLimitOverrides::default());
        assert_eq!(ok.1, RunBudget::default());
        let set = parse(" 1500 ", "131072", "8192", "200000", "30", " 65% ").expect("set");
        assert_eq!(
            set.0,
            ToolLimitOverrides {
                read_lines: Some(1_500),
                write_bytes: Some(131_072),
                search_files: Some(8_192),
            }
        );
        assert_eq!(set.1.max_seconds, 1_800);
        assert_eq!(set.1.compact_percent, 65);
        for percent in ["", "19", "96", "80.5", "300"] {
            assert_eq!(parse("", "", "", "1000", "1", percent), Err(COMPACT_TEXT));
        }
        for (fields, message) in [
            (
                [&*(READ_LINES_MIN - 1).to_string(), "", "", "1000", "1"],
                READ_LINES_TEXT,
            ),
            (["9000000", "", "", "1000", "1"], READ_LINES_TEXT),
            (["", "lots", "", "1000", "1"], WRITE_BYTES_TEXT),
            (
                ["", &(WRITE_BYTES_MAX + 1).to_string(), "", "1000", "1"],
                WRITE_BYTES_TEXT,
            ),
            (
                ["", "", &(SEARCH_FILES_MIN - 1).to_string(), "1000", "1"],
                SEARCH_FILES_TEXT,
            ),
            (["", "", "", "999", "1"], TOKENS_TEXT),
            (["", "", "", "", "1"], TOKENS_TEXT),
            (["", "", "", "1000", "0"], MINUTES_TEXT),
            (["", "", "", "1000", "10081"], MINUTES_TEXT),
            (["", "", "", "1000", "1.5"], MINUTES_TEXT),
        ] {
            assert_eq!(
                parse(fields[0], fields[1], fields[2], fields[3], fields[4], "80"),
                Err(message)
            );
        }
        // The edges are accepted.
        assert!(parse(
            &READ_LINES_MAX.to_string(),
            &WRITE_BYTES_MIN.to_string(),
            &SEARCH_FILES_MAX.to_string(),
            "1000000000",
            "10080",
            "95",
        )
        .is_ok());
    }

    #[test]
    fn command_line_values_are_named() {
        assert_eq!(command_line_text(ToolLimitOverrides::default()), "");
        assert!(command_line_text(ToolLimitOverrides {
            read_lines: Some(1_500),
            ..ToolLimitOverrides::default()
        })
        .contains("lines per read 1500"));
    }
}
