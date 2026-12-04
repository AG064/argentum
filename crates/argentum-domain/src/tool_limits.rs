// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Tool limits that grow with the model's context window.
//!
//! One struct holds every limit a tool can be given per call. The values are
//! derived from the context window of the active model, then optionally
//! overridden by the user (from the workspace settings file or the command
//! line). Overrides are checked against fixed floors and ceilings, so a
//! setting can never push a tool past what the protocol allows.
//!
//! Nothing in this module grants permission. It only sizes work that policy
//! has already allowed.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Context window at or below which the smallest limits apply.
pub const TOOL_LIMITS_FLOOR_CONTEXT_TOKENS: u64 = 8_192;
/// Context window at or above which the largest limits apply.
pub const TOOL_LIMITS_FULL_CONTEXT_TOKENS: u64 = 128_000;

/// Lines a single `read_text` call may return, smallest and largest.
pub const READ_LINES_MIN: u16 = 200;
pub const READ_LINES_MAX: u16 = 2_000;

/// Bytes a single `write_text` call may carry, smallest and largest.
pub const WRITE_BYTES_MIN: usize = 64 * 1024;
pub const WRITE_BYTES_MAX: usize = 1024 * 1024;

/// Files a single workspace search may consider, smallest and largest.
pub const SEARCH_FILES_MIN: u64 = 4_096;
pub const SEARCH_FILES_MAX: u64 = 65_536;

/// Every limit a tool call is sized with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolLimits {
    pub read_lines: u16,
    pub write_bytes: usize,
    pub search_files: u64,
}

/// Largest settings file read for tool limits. A file that is bigger is refused.
pub const TOOL_LIMITS_FILE_MAX_BYTES: usize = 4 * 1024;
/// Name of the settings file, kept in the argentum data directory.
pub const TOOL_LIMITS_FILE_NAME: &str = "tool-limits.json";

/// Optional user overrides. `None` means "follow the context window".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolLimitOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_lines: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_files: Option<u64>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ToolLimitError {
    #[error("read_lines must be between {READ_LINES_MIN} and {READ_LINES_MAX}, got {0}")]
    ReadLines(u64),
    #[error("write_bytes must be between {WRITE_BYTES_MIN} and {WRITE_BYTES_MAX}, got {0}")]
    WriteBytes(u64),
    #[error("search_files must be between {SEARCH_FILES_MIN} and {SEARCH_FILES_MAX}, got {0}")]
    SearchFiles(u64),
    #[error("tool limit value is not a number: {0}")]
    NotANumber(String),
    #[error("unknown tool limit name: {0}")]
    UnknownName(String),
    #[error("tool limits file is not valid: {0}")]
    Settings(String),
}

impl ToolLimits {
    /// Limits for a model with the given context window in tokens. An unknown
    /// window gets the floor, so a model of unknown size is never sent large
    /// results.
    pub fn for_context_window(context_window_tokens: Option<u64>) -> Self {
        let fraction = match context_window_tokens {
            None => 0.0,
            Some(tokens) => {
                let span = TOOL_LIMITS_FULL_CONTEXT_TOKENS - TOOL_LIMITS_FLOOR_CONTEXT_TOKENS;
                let above = tokens.saturating_sub(TOOL_LIMITS_FLOOR_CONTEXT_TOKENS);
                (above.min(span) as f64) / (span as f64)
            }
        };
        Self {
            read_lines: interpolate_u64(
                u64::from(READ_LINES_MIN),
                u64::from(READ_LINES_MAX),
                fraction,
            ) as u16,
            write_bytes: interpolate_u64(WRITE_BYTES_MIN as u64, WRITE_BYTES_MAX as u64, fraction)
                as usize,
            search_files: interpolate_u64(SEARCH_FILES_MIN, SEARCH_FILES_MAX, fraction),
        }
    }

    /// Applies user overrides on top of the context-window limits. Each
    /// override must lie inside its fixed range; an out-of-range value is an
    /// error, never silently clamped.
    pub fn with_overrides(self, overrides: ToolLimitOverrides) -> Result<Self, ToolLimitError> {
        if let Some(lines) = overrides.read_lines {
            if !(READ_LINES_MIN..=READ_LINES_MAX).contains(&lines) {
                return Err(ToolLimitError::ReadLines(u64::from(lines)));
            }
        }
        if let Some(bytes) = overrides.write_bytes {
            if !(WRITE_BYTES_MIN..=WRITE_BYTES_MAX).contains(&bytes) {
                return Err(ToolLimitError::WriteBytes(bytes as u64));
            }
        }
        if let Some(files) = overrides.search_files {
            if !(SEARCH_FILES_MIN..=SEARCH_FILES_MAX).contains(&files) {
                return Err(ToolLimitError::SearchFiles(files));
            }
        }
        Ok(Self {
            read_lines: overrides.read_lines.unwrap_or(self.read_lines),
            write_bytes: overrides.write_bytes.unwrap_or(self.write_bytes),
            search_files: overrides.search_files.unwrap_or(self.search_files),
        })
    }

    /// Sets one limit from a `name=value` pair, as written on the command line
    /// (for example `read-lines=1500`). Names use dashes or underscores.
    pub fn parse_override(pair: &str) -> Result<ToolLimitOverrides, ToolLimitError> {
        let (name, value) = pair
            .split_once('=')
            .ok_or_else(|| ToolLimitError::UnknownName(pair.to_owned()))?;
        let name = name.trim().replace('-', "_");
        let value = value.trim();
        let number = |text: &str| {
            text.parse::<u64>()
                .map_err(|_| ToolLimitError::NotANumber(text.to_owned()))
        };
        let mut overrides = ToolLimitOverrides::default();
        match name.as_str() {
            "read_lines" => {
                let parsed = number(value)?;
                let lines = u16::try_from(parsed).map_err(|_| ToolLimitError::ReadLines(parsed))?;
                overrides.read_lines = Some(lines);
            }
            "write_bytes" => overrides.write_bytes = Some(number(value)? as usize),
            "search_files" => overrides.search_files = Some(number(value)?),
            _ => return Err(ToolLimitError::UnknownName(name)),
        }
        Ok(overrides)
    }
}

impl ToolLimitOverrides {
    /// Reads overrides from the text of a settings file. Unknown keys, a file
    /// over [`TOOL_LIMITS_FILE_MAX_BYTES`] and out-of-range values are refused,
    /// so a bad file fails when it is read, not in the middle of a run.
    pub fn from_settings_json(text: &str) -> Result<Self, ToolLimitError> {
        if text.len() > TOOL_LIMITS_FILE_MAX_BYTES {
            return Err(ToolLimitError::Settings("the file is too large".into()));
        }
        let overrides: Self = serde_json::from_str(text)
            .map_err(|error| ToolLimitError::Settings(error.to_string()))?;
        ToolLimits::for_context_window(None).with_overrides(overrides)?;
        Ok(overrides)
    }

    /// Combines two sets of overrides. A value set in `later` replaces the
    /// value in `self`; a value `later` leaves unset keeps `self`'s.
    pub fn merged_with(self, later: Self) -> Self {
        Self {
            read_lines: later.read_lines.or(self.read_lines),
            write_bytes: later.write_bytes.or(self.write_bytes),
            search_files: later.search_files.or(self.search_files),
        }
    }
}

fn interpolate_u64(min: u64, max: u64, fraction: f64) -> u64 {
    let span = (max - min) as f64;
    min + (span * fraction.clamp(0.0, 1.0)).round() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_window_gets_the_floor() {
        let limits = ToolLimits::for_context_window(None);
        assert_eq!(limits.read_lines, READ_LINES_MIN);
        assert_eq!(limits.write_bytes, WRITE_BYTES_MIN);
        assert_eq!(limits.search_files, SEARCH_FILES_MIN);
    }

    #[test]
    fn small_and_full_windows_hit_the_bounds() {
        assert_eq!(
            ToolLimits::for_context_window(Some(TOOL_LIMITS_FLOOR_CONTEXT_TOKENS)),
            ToolLimits::for_context_window(None)
        );
        let full = ToolLimits::for_context_window(Some(TOOL_LIMITS_FULL_CONTEXT_TOKENS));
        assert_eq!(full.read_lines, READ_LINES_MAX);
        assert_eq!(full.write_bytes, WRITE_BYTES_MAX);
        assert_eq!(full.search_files, SEARCH_FILES_MAX);
        assert_eq!(
            ToolLimits::for_context_window(Some(10_000_000)),
            full,
            "windows past the full size do not grow the limits"
        );
    }

    #[test]
    fn limits_grow_monotonically_with_the_window() {
        let mut previous = ToolLimits::for_context_window(Some(0));
        for tokens in (0..=200_000).step_by(4_000) {
            let current = ToolLimits::for_context_window(Some(tokens));
            assert!(current.read_lines >= previous.read_lines);
            assert!(current.write_bytes >= previous.write_bytes);
            assert!(current.search_files >= previous.search_files);
            previous = current;
        }
    }

    #[test]
    fn overrides_inside_range_replace_only_their_limit() {
        let base = ToolLimits::for_context_window(None);
        let applied = base
            .with_overrides(ToolLimitOverrides {
                read_lines: Some(1_500),
                ..ToolLimitOverrides::default()
            })
            .expect("in range");
        assert_eq!(applied.read_lines, 1_500);
        assert_eq!(applied.write_bytes, base.write_bytes);
        assert_eq!(applied.search_files, base.search_files);
    }

    #[test]
    fn overrides_outside_range_are_rejected_not_clamped() {
        let base = ToolLimits::for_context_window(None);
        assert_eq!(
            base.with_overrides(ToolLimitOverrides {
                read_lines: Some(READ_LINES_MAX + 1),
                ..ToolLimitOverrides::default()
            }),
            Err(ToolLimitError::ReadLines(u64::from(READ_LINES_MAX + 1)))
        );
        assert_eq!(
            base.with_overrides(ToolLimitOverrides {
                write_bytes: Some(WRITE_BYTES_MAX + 1),
                ..ToolLimitOverrides::default()
            }),
            Err(ToolLimitError::WriteBytes((WRITE_BYTES_MAX + 1) as u64))
        );
        assert_eq!(
            base.with_overrides(ToolLimitOverrides {
                search_files: Some(SEARCH_FILES_MIN - 1),
                ..ToolLimitOverrides::default()
            }),
            Err(ToolLimitError::SearchFiles(SEARCH_FILES_MIN - 1))
        );
    }

    #[test]
    fn command_line_pairs_parse_with_dashes_or_underscores() {
        let parsed = ToolLimits::parse_override("read-lines=1500").expect("parses");
        assert_eq!(parsed.read_lines, Some(1_500));
        let parsed = ToolLimits::parse_override("write_bytes=131072").expect("parses");
        assert_eq!(parsed.write_bytes, Some(131_072));
        assert_eq!(
            ToolLimits::parse_override("read-lines=lots"),
            Err(ToolLimitError::NotANumber("lots".into()))
        );
        assert_eq!(
            ToolLimits::parse_override("speed=9"),
            Err(ToolLimitError::UnknownName("speed".into()))
        );
        assert_eq!(
            ToolLimits::parse_override("read-lines"),
            Err(ToolLimitError::UnknownName("read-lines".into()))
        );
    }

    #[test]
    fn settings_file_sets_only_the_limits_it_names() {
        let overrides =
            ToolLimitOverrides::from_settings_json(r#"{"read_lines": 1500, "search_files": 8192}"#)
                .expect("valid settings");
        assert_eq!(overrides.read_lines, Some(1_500));
        assert_eq!(overrides.write_bytes, None);
        assert_eq!(overrides.search_files, Some(8_192));
    }

    #[test]
    fn settings_file_refuses_unknown_keys_bad_values_and_large_files() {
        assert!(matches!(
            ToolLimitOverrides::from_settings_json(r#"{"read_lines": 1500, "speed": 9}"#),
            Err(ToolLimitError::Settings(_))
        ));
        assert_eq!(
            ToolLimitOverrides::from_settings_json(r#"{"read_lines": 9000}"#),
            Err(ToolLimitError::ReadLines(9_000))
        );
        assert!(matches!(
            ToolLimitOverrides::from_settings_json("{"),
            Err(ToolLimitError::Settings(_))
        ));
        let padding = " ".repeat(TOOL_LIMITS_FILE_MAX_BYTES);
        assert!(matches!(
            ToolLimitOverrides::from_settings_json(&format!("{{{padding}}}")),
            Err(ToolLimitError::Settings(_))
        ));
    }

    #[test]
    fn later_overrides_replace_only_the_values_they_set() {
        let file = ToolLimitOverrides {
            read_lines: Some(1_000),
            write_bytes: Some(131_072),
            search_files: None,
        };
        let flags = ToolLimitOverrides {
            read_lines: Some(1_500),
            ..ToolLimitOverrides::default()
        };
        assert_eq!(
            file.merged_with(flags),
            ToolLimitOverrides {
                read_lines: Some(1_500),
                write_bytes: Some(131_072),
                search_files: None,
            }
        );
    }
}
