// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's Limits page: tool limits and the run budget.
//!
//! Tool limits are kept in `tool-limits.json` in the data folder, beside the
//! database and never in the workspace, which is the same file the CLI reads
//! when a host starts. The run budget is kept per project in the store. Both
//! are checked against the same bounds the CLI uses before anything is saved.
//! Nothing here grants a permission: limits only size work that policy has
//! already allowed.

use std::path::PathBuf;

use argentum_domain::run_budget::RunBudget;
use argentum_domain::tool_limits::{ToolLimitOverrides, ToolLimits, TOOL_LIMITS_FILE_NAME};
use argentum_domain::AppEvent;

use super::{RuntimeError, RuntimeService};

/// Where the tool limits in effect came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ToolLimitSources {
    /// The values in `tool-limits.json`, as last read or saved.
    pub file: ToolLimitOverrides,
    /// The values given with `--tool-limit`. They replace the file's.
    pub command_line: ToolLimitOverrides,
}

impl ToolLimitSources {
    pub(crate) fn in_effect(&self) -> ToolLimitOverrides {
        self.file.merged_with(self.command_line)
    }

    pub(crate) fn check(&self) -> Result<(), RuntimeError> {
        for overrides in [self.file, self.command_line] {
            check_tool_limits(overrides)?;
        }
        Ok(())
    }
}

fn check_tool_limits(overrides: ToolLimitOverrides) -> Result<(), RuntimeError> {
    ToolLimits::for_context_window(None)
        .with_overrides(overrides)
        .map(|_| ())
        .map_err(|error| RuntimeError::ToolLimits(error.to_string()))
}

impl RuntimeService {
    /// The settings file in the data folder, or `None` for an in-memory store.
    fn tool_limits_path(&self) -> Option<PathBuf> {
        self.store
            .path()
            .and_then(std::path::Path::parent)
            .map(|folder| folder.join(TOOL_LIMITS_FILE_NAME))
    }

    fn tool_limit_sources(&self) -> Result<ToolLimitSources, RuntimeError> {
        Ok(*self
            .tool_limit_overrides
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?)
    }

    pub(super) fn publish_limits(&self) -> Result<(), RuntimeError> {
        let sources = self.tool_limit_sources()?;
        self.publish_transient(AppEvent::LimitsLoaded {
            tool_limits: sources.file,
            command_line: sources.command_line,
            run_budget: self.run_budget_for_project()?,
            compact_at: self.store.compact_points(self.project_id)?,
            can_save_tool_limits: self.tool_limits_path().is_some(),
        });
        Ok(())
    }

    /// Saves when sessions are compacted and keeps the rest of the run budget.
    pub fn set_compact_percent(&self, percent: u8) -> Result<(), RuntimeError> {
        let budget = RunBudget {
            compact_percent: percent,
            ..self.run_budget_for_project()?
        };
        budget
            .validate()
            .map_err(|message| RuntimeError::ToolLimits(message.to_owned()))?;
        self.store.set_run_budget(self.project_id, &budget)?;
        Ok(())
    }

    /// The percentage at which a session with this model is summarized: its own, or the
    /// one of the project.
    pub(super) fn compact_percent(
        &self,
        profile: &argentum_domain::ProviderProfile,
    ) -> Result<u8, RuntimeError> {
        let own = self
            .store
            .compact_point(self.project_id, &profile.id, &profile.model)?;
        Ok(match own {
            Some(percent) => percent,
            None => self.run_budget_for_project()?.compact_percent,
        })
    }

    /// The same for the model that a session uses now. Returns its name.
    pub fn set_compact_at_here(
        &self,
        session: argentum_domain::SessionId,
        percent: Option<u8>,
    ) -> Result<String, RuntimeError> {
        let profile = self
            .store
            .selected_provider_profile(self.project_id)?
            .ok_or(RuntimeError::NoProvider)?;
        let model = self
            .session_model(session, &profile)?
            .unwrap_or(profile.model);
        self.set_compact_at(&profile.id, &model, percent)?;
        Ok(model)
    }

    pub fn set_compact_at(
        &self,
        profile_id: &str,
        model: &str,
        percent: Option<u8>,
    ) -> Result<(), RuntimeError> {
        self.store
            .set_compact_point(self.project_id, profile_id, model, percent)?;
        self.publish_limits()
    }

    /// Checks both settings first, so a bad value saves nothing. Then writes
    /// the tool limits file whole, through a temporary file, and stores the
    /// run budget. New runs use the new values; a run already working keeps
    /// the limits it started with.
    pub(super) fn save_limits(
        &self,
        tool_limits: ToolLimitOverrides,
        run_budget: RunBudget,
    ) -> Result<(), RuntimeError> {
        check_tool_limits(tool_limits)?;
        run_budget
            .validate()
            .map_err(|message| RuntimeError::ToolLimits(message.to_owned()))?;
        let sources = self.tool_limit_sources()?;
        if tool_limits != sources.file {
            let path = self.tool_limits_path().ok_or_else(|| {
                RuntimeError::ToolLimits(
                    "there is no data folder to save tool limits in".to_owned(),
                )
            })?;
            write_tool_limits_file(&path, tool_limits)?;
            self.set_tool_limit_sources(tool_limits, sources.command_line)?;
        }
        self.store.set_run_budget(self.project_id, &run_budget)?;
        self.publish_limits()
    }
}

fn write_tool_limits_file(
    path: &std::path::Path,
    overrides: ToolLimitOverrides,
) -> Result<(), RuntimeError> {
    let failed = |error: &dyn std::fmt::Display| {
        RuntimeError::ToolLimits(format!("could not save {TOOL_LIMITS_FILE_NAME}: {error}"))
    };
    let mut text = serde_json::to_string_pretty(&overrides).map_err(|error| failed(&error))?;
    text.push('\n');
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text).map_err(|error| failed(&error))?;
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        failed(&error)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_line_values_replace_the_file_values_in_effect() {
        let sources = ToolLimitSources {
            file: ToolLimitOverrides {
                read_lines: Some(1_000),
                search_files: Some(8_192),
                ..ToolLimitOverrides::default()
            },
            command_line: ToolLimitOverrides {
                read_lines: Some(1_500),
                ..ToolLimitOverrides::default()
            },
        };
        assert_eq!(
            sources.in_effect(),
            ToolLimitOverrides {
                read_lines: Some(1_500),
                write_bytes: None,
                search_files: Some(8_192),
            }
        );
        assert!(sources.check().is_ok());
        let bad = ToolLimitSources {
            command_line: ToolLimitOverrides {
                read_lines: Some(9_000),
                ..ToolLimitOverrides::default()
            },
            ..sources
        };
        assert!(bad.check().is_err());
    }

    #[test]
    fn the_saved_file_reads_back_with_the_cli_parser() {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join(TOOL_LIMITS_FILE_NAME);
        let overrides = ToolLimitOverrides {
            read_lines: Some(1_200),
            write_bytes: None,
            search_files: Some(16_384),
        };
        write_tool_limits_file(&path, overrides).expect("saved");
        let text = std::fs::read_to_string(&path).expect("read back");
        assert_eq!(
            ToolLimitOverrides::from_settings_json(&text).expect("valid file"),
            overrides
        );
        assert!(!path.with_extension("json.tmp").exists());
    }
}
