// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Commands behind the shell's optional modules, and the agent's view of the UI.
//!
//! The agent reads the interface with `ui_inspect` and changes it with `ui_update`.
//! Both go through the tool boundary like any other tool. `ui_update` waits for one
//! explicit approval, and the patch it applies is the same validated [`UiPatch`] the
//! settings page sends. Presentation cannot grant authority: a module being on does
//! not enable the capability behind it, and the approval prompt can be neither
//! hidden nor restyled.

use std::collections::BTreeMap;

use argentum_domain::{
    AppCommand, AppEvent, BrowserPage, BrowserPageState, GitDiffSnapshot, GitStatusSnapshot,
    GitViewState, SessionId, SurfaceId, UiBackdrop, UiChangeSource, UiChatList, UiLanguage,
    UiMaterial, UiPanelSide, UiPanes, UiPatch, UiPreferences, UI_CHAT_WIDTH_RANGE, UI_COLOR_TOKENS,
    UI_FONT_PERCENT_RANGE, UI_PANEL_WIDTH_RANGE, UI_PRESETS, UI_RADIUS_PERCENT_RANGE,
    UI_SIDEBAR_WIDTH_RANGE,
};

use super::{RuntimeError, RuntimeService};

const GIT_CAPABILITY: &str = "git.read";
const BROWSER_CAPABILITY: &str = "browser.reader";
const GIT_BLOCKED_MESSAGE: &str = "Git runs as an external process, and the current execution profile does not allow it. Turn on Git inspection in the permissions.";
const BROWSER_BLOCKED_MESSAGE: &str = "Turn on the Page reader module to open web pages.";

/// JSON schema for `ui_update`. Enumerations come from the same tables validation
/// uses, so the model is told exactly what will be accepted.
pub(super) fn ui_update_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            // Every request carries this text, so the long list of themes is not in it.
            "preset": { "type": "string", "description": "An id from ui_inspect." },
            "colors": {
                "type": "object",
                "description": "Tokens from ui_inspect to #RRGGBB or #RRGGBBAA, or null to remove one.",
                "additionalProperties": { "type": ["string", "null"] }
            },
            "font_percent": { "type": "integer", "minimum": UI_FONT_PERCENT_RANGE.0, "maximum": UI_FONT_PERCENT_RANGE.1 },
            "radius_percent": { "type": "integer", "minimum": UI_RADIUS_PERCENT_RANGE.0, "maximum": UI_RADIUS_PERCENT_RANGE.1 },
            "density": { "type": "string", "enum": ["compact", "comfortable", "spacious"] },
            "font_ui": { "type": "string" },
            "font_mono": { "type": "string" },
            "sidebar_width": { "type": "integer", "minimum": UI_SIDEBAR_WIDTH_RANGE.0, "maximum": UI_SIDEBAR_WIDTH_RANGE.1 },
            "panel_width": { "type": "integer", "minimum": UI_PANEL_WIDTH_RANGE.0, "maximum": UI_PANEL_WIDTH_RANGE.1 },
            "chat_width": { "type": "integer", "minimum": UI_CHAT_WIDTH_RANGE.0, "maximum": UI_CHAT_WIDTH_RANGE.1 },
            "panel_side": { "type": "string", "enum": ["left", "right"] },
            "user_bubbles": { "type": "boolean" },
            "reduced_motion": { "type": "boolean" },
            "material": { "type": "string", "enum": words(UiMaterial::ALL, UiMaterial::id) },
            "backdrop": { "type": "string", "enum": words(UiBackdrop::ALL, UiBackdrop::id) },
            "panes": { "type": "string", "enum": words(UiPanes::ALL, UiPanes::id) },
            "language": { "type": "string", "enum": words(UiLanguage::ALL, UiLanguage::id) },
            "chat_list": { "type": "string", "enum": words(UiChatList::ALL, UiChatList::id) },
            "modules": {
                "type": "object",
                "description": "IDs from ui_inspect to on or off.",
                "additionalProperties": { "type": "boolean" }
            },
            "module_profile": { "type": "string", "enum": ["focused", "standard", "review", "trace", "full"] },
            "reset": { "type": "boolean", "description": "Back to defaults first." }
        },
        "additionalProperties": false
    })
}

fn words<T: Copy>(all: &[T], id: fn(T) -> &'static str) -> Vec<&'static str> {
    all.iter().copied().map(id).collect()
}

fn module_region(surface: SurfaceId) -> &'static str {
    match surface {
        SurfaceId::Conversation => "main",
        SurfaceId::Approvals => "overlay",
        SurfaceId::Sessions => "sidebar",
        SurfaceId::ContextMeter => "composer",
        SurfaceId::Reasoning => "message",
        SurfaceId::Goal => "above-composer",
        SurfaceId::CommandPalette => "overlay",
        SurfaceId::StatusBar => "bottom",
        _ if surface.is_inspector() => "side-panel",
        _ => "none",
    }
}

fn hex(color: argentum_domain::UiColor) -> String {
    if color.a == 255 {
        format!("#{:02X}{:02X}{:02X}", color.r, color.g, color.b)
    } else {
        format!(
            "#{:02X}{:02X}{:02X}{:02X}",
            color.r, color.g, color.b, color.a
        )
    }
}

/// The patch that takes `next` back to `previous`. It names only what
/// changed, so undoing an older change leaves later changes in place. A preset
/// change restores every custom color, since a preset replaces them.
fn inverse_patch(previous: &UiPreferences, next: &UiPreferences) -> UiPatch {
    let preset_changed = previous.preset != next.preset;
    let mut colors: BTreeMap<String, Option<String>> = previous
        .colors
        .iter()
        .filter(|(token, value)| preset_changed || next.colors.get(*token) != Some(*value))
        .map(|(token, value)| (token.clone(), Some(value.clone())))
        .collect();
    for token in next.colors.keys() {
        if !previous.colors.contains_key(token) {
            colors.insert(token.clone(), None);
        }
    }
    fn changed<T: PartialEq + Clone>(previous: &T, next: &T) -> Option<T> {
        (previous != next).then(|| previous.clone())
    }
    UiPatch {
        preset: preset_changed.then(|| previous.preset.clone()),
        colors,
        font_percent: changed(&previous.font_percent, &next.font_percent),
        radius_percent: changed(&previous.radius_percent, &next.radius_percent),
        density: changed(&previous.density, &next.density),
        font_ui: changed(&previous.font_ui, &next.font_ui),
        font_mono: changed(&previous.font_mono, &next.font_mono),
        sidebar_width: changed(&previous.sidebar_width, &next.sidebar_width),
        panel_width: changed(&previous.panel_width, &next.panel_width),
        chat_width: changed(&previous.chat_width, &next.chat_width),
        panel_side: changed(&previous.panel_side, &next.panel_side),
        user_bubbles: changed(&previous.user_bubbles, &next.user_bubbles),
        reduced_motion: changed(&previous.reduced_motion, &next.reduced_motion),
        material: changed(&previous.style().material, &next.style().material),
        backdrop: changed(&previous.style().backdrop, &next.style().backdrop),
        panes: changed(&previous.style().panes, &next.style().panes),
        language: changed(&previous.language, &next.language)
            .map(|language| language.unwrap_or(UiLanguage::System)),
        chat_list: changed(&previous.chat_list, &next.chat_list)
            .map(|list| list.unwrap_or(UiChatList::Folder)),
        ..UiPatch::default()
    }
}

/// The sign of computer use wears the color of the theme.
pub(super) fn dress_the_sign(preferences: &UiPreferences) {
    if let Some(color) = preferences.resolved_colors().get("accent") {
        argentum_tools::desktop_use_wears(*color);
    }
}

impl RuntimeService {
    pub(super) fn publish_ui_preferences(&self) -> Result<(), RuntimeError> {
        let preferences = self.store.load_ui_preferences()?;
        dress_the_sign(&preferences);
        self.publish_transient(AppEvent::UiPreferencesLoaded {
            preferences: Box::new(preferences),
            source: UiChangeSource::User,
            summary: String::new(),
            undo: None,
        });
        Ok(())
    }

    fn resolve_patch_modules(
        &self,
        patch: &UiPatch,
    ) -> Result<Option<argentum_domain::LayoutProfile>, RuntimeError> {
        if patch.modules.is_empty() && patch.module_profile.is_none() {
            return Ok(None);
        }
        let mut layout = self.load_harness_layout()?;
        if let Some(profile) = &patch.module_profile {
            layout = self.with_harness(|harness| harness.apply_profile(&layout, profile))?;
        }
        for (module, enabled) in &patch.modules {
            let surface = SurfaceId::from_id(module)
                .ok_or_else(|| RuntimeError::UiPreferences(format!("unknown module '{module}'")))?;
            layout = self.with_harness(|harness| {
                harness.set_surface_visibility(&layout, surface, *enabled)
            })?;
        }
        Ok(Some(layout))
    }

    /// Checks everything without saving, so a bad patch is rejected before anyone
    /// is asked to approve it.
    pub(super) fn validate_agent_ui_patch(&self, patch: &UiPatch) -> Result<(), RuntimeError> {
        if patch.first_run_complete.is_some() {
            return Err(RuntimeError::UiPreferences(
                "first-run state is not something the agent can change".to_owned(),
            ));
        }
        if patch.describe() == "no change" {
            return Err(RuntimeError::UiPreferences(
                "the patch does not change anything".to_owned(),
            ));
        }
        self.store
            .load_ui_preferences()?
            .with_patch(patch)
            .map_err(|error| RuntimeError::UiPreferences(error.to_string()))?;
        self.resolve_patch_modules(patch)?;
        Ok(())
    }

    /// Applies a patch from any source. Modules and appearance are resolved first,
    /// so a failure in either leaves both unchanged.
    /// Gives the patch that takes the change back.
    pub(super) fn apply_ui_patch(
        &self,
        patch: &UiPatch,
        source: UiChangeSource,
    ) -> Result<UiPatch, RuntimeError> {
        let previous = self.store.load_ui_preferences()?;
        let next = previous
            .with_patch(patch)
            .map_err(|error| RuntimeError::UiPreferences(error.to_string()))?;
        let previous_layout = self.load_harness_layout()?;
        let next_layout = self.resolve_patch_modules(patch)?;

        let mut undo = inverse_patch(&previous, &next);
        if let Some(layout) = &next_layout {
            for surface in SurfaceId::ALL {
                let before = previous_layout
                    .visible
                    .get(&surface)
                    .copied()
                    .unwrap_or(false);
                let after = layout.visible.get(&surface).copied().unwrap_or(false);
                if before != after {
                    undo.modules.insert(surface.id().to_owned(), before);
                }
            }
        }

        if next != previous {
            self.store.save_ui_preferences(&next)?;
            dress_the_sign(&next);
        }
        if let Some(layout) = next_layout {
            self.save_and_publish_harness_layout(layout)?;
        }
        self.publish_transient(AppEvent::UiPreferencesLoaded {
            preferences: Box::new(next),
            source,
            summary: patch.describe(),
            undo: Some(Box::new(undo.clone())),
        });
        Ok(undo)
    }

    /// Whether the interface still is as `patch` made it.
    pub(super) fn ui_patch_holds(&self, patch: &UiPatch) -> Result<bool, RuntimeError> {
        let now = self.store.load_ui_preferences()?;
        let same = now.with_patch(patch).is_ok_and(|next| next == now);
        let layout = self.load_harness_layout()?;
        let modules = self.resolve_patch_modules(patch)?;
        Ok(same && modules.is_none_or(|next| next.visible == layout.visible))
    }

    /// What the agent sees when it inspects the interface. Presentation facts only:
    /// no conversation text, paths, provider endpoints, or credentials.
    pub(super) fn ui_manifest(&self) -> Result<serde_json::Value, RuntimeError> {
        let preferences = self.store.load_ui_preferences()?;
        let layout = self.load_harness_layout()?;
        let snapshot = self.harness_snapshot()?;
        let colors = preferences.resolved_colors();
        let modules = snapshot
            .surfaces
            .iter()
            .map(|surface| {
                serde_json::json!({
                    "id": surface.id.id(),
                    "label": surface.label,
                    "region": module_region(surface.id),
                    "on": surface.visible,
                    "changeable": surface.configurable,
                    "available": surface.availability == argentum_domain::HarnessAvailability::Available,
                    "detail": if surface.unavailable_reason.is_empty() { &surface.detail } else { &surface.unavailable_reason },
                })
            })
            .collect::<Vec<_>>();
        let tokens = UI_COLOR_TOKENS
            .iter()
            .map(|token| {
                serde_json::json!({
                    "id": token.id,
                    "role": token.role,
                    "value": colors.get(token.id).copied().map(hex),
                    "overridden": preferences.colors.contains_key(token.id),
                })
            })
            .collect::<Vec<_>>();
        let presets = UI_PRESETS
            .iter()
            .map(|preset| serde_json::json!({ "id": preset.id, "label": preset.label, "detail": preset.detail }))
            .collect::<Vec<_>>();
        let profiles = snapshot
            .profiles
            .iter()
            .filter(|profile| profile.selectable)
            .map(|profile| serde_json::json!({ "id": profile.id, "label": profile.label, "detail": profile.detail }))
            .collect::<Vec<_>>();
        Ok(serde_json::json!({
            "about": "Argentum's native interface. The core is the conversation, composer, provider chooser, and approval prompt. Everything else is an optional module. Use ui_update to change anything marked changeable. Each change asks the user to approve it.",
            "layout": {
                "regions": {
                    "sidebar": "Left column with the chats, under their folders or by day (chat_list). Search, Marketplace and Settings are in the menu under Argentum, top left.",
                    "main": "Conversation with the composer below it, and the folder and branch under that. Empty sessions center the composer.",
                    "side-panel": "Resizable tabbed column. Holds every module with this region.",
                    "bottom": "Status bar, when on.",
                    "overlay": "Settings, command palette, provider menu, and approval prompt.",
                },
                "panel_side": match preferences.panel_side {
                    UiPanelSide::Left => "left",
                    UiPanelSide::Right => "right",
                },
                "panel_open": !layout.inspector_collapsed,
                "active_panel": layout.active_inspector.map(SurfaceId::id),
                "sidebar_width": preferences.sidebar_width,
                "panel_width": preferences.panel_width,
                "chat_width": preferences.chat_width,
            },
            "language": preferences.language.unwrap_or(UiLanguage::System).id(),
            "chat_list": preferences.chat_list.unwrap_or(UiChatList::Folder).id(),
            "modules": modules,
            "module_profile": snapshot.selected_profile_id,
            "module_profiles": profiles,
            "theme": {
                "preset": preferences.preset,
                "presets": presets,
                "density": preferences.density.id(),
                "font_percent": preferences.font_percent,
                "radius_percent": preferences.radius_percent,
                "font_ui": preferences.font_ui,
                "font_mono": preferences.font_mono,
                "user_bubbles": preferences.user_bubbles,
                "reduced_motion": preferences.reduced_motion,
                "material": preferences.style().material.id(),
                "backdrop": preferences.style().backdrop.id(),
                "panes": preferences.style().panes.id(),
                "tokens": tokens,
            },
            "rules": [
                "Colors must stay legible. Text below 4.5:1 contrast on its background is rejected, and nothing changes.",
                "The approval prompt uses fixed colors and cannot be hidden, moved, or restyled.",
                "Modules change what is shown. They never grant permissions, and this tool cannot change permissions.",
                "The language of the interface can be chosen. Its text cannot be changed.",
            ],
        }))
    }

    pub(super) fn publish_usage_settings(&self) -> Result<(), RuntimeError> {
        self.publish_transient(AppEvent::UsageSettingsLoaded {
            settings: self.store.usage_settings()?,
        });
        Ok(())
    }

    pub(super) fn publish_composer_drafts(&self) -> Result<(), RuntimeError> {
        self.publish_transient(AppEvent::DraftsLoaded {
            drafts: self.store.composer_drafts(self.project_id)?,
        });
        Ok(())
    }

    /// Saves the composer drafts. Text holding a key-shaped string, such as
    /// a pasted API key, is dropped first and never reaches the store.
    pub(super) fn save_composer_drafts(
        &self,
        mut drafts: argentum_domain::drafts::ComposerDrafts,
    ) -> Result<(), RuntimeError> {
        drafts.retain_allowed(argentum_security::credentials::has_key_shaped_string);
        self.store.save_composer_drafts(self.project_id, &drafts)?;
        Ok(())
    }

    pub(super) fn publish_provider_usage(&self) -> Result<(), RuntimeError> {
        let profiles = self.store.provider_profiles(self.project_id)?;
        let mut rows = self.store.provider_usage(self.project_id)?;
        for row in &mut rows {
            // The provider's own limits, from its latest reply in this process.
            row.rate_limits = profiles
                .iter()
                .find(|profile| profile.id == row.profile_id)
                .and_then(|profile| {
                    argentum_providers::rate_limits::latest_rate_limits(&profile.endpoint)
                });
        }
        self.publish_transient(AppEvent::ProviderUsageLoaded {
            rows,
            daily: self.store.usage_by_day(self.project_id, 30)?,
            projects: self.store.projects_overview(self.project_id)?,
        });
        Ok(())
    }

    /// A module being on grants nothing. Its own capability in the execution policy
    /// is what lets the action run.
    pub(super) fn module_capability_enabled(
        &self,
        capability_id: &str,
    ) -> Result<bool, RuntimeError> {
        let policy = self.load_execution_policy()?;
        Ok(self.with_harness(|harness| harness.capability_is_enabled(&policy, capability_id)))
    }

    /// Runs only from a direct user action in the Git module.
    /// What a window shows of the files and of Git, where the chat works. Without a chat
    /// this is the project's folder.
    pub async fn look(
        &self,
        chat: Option<SessionId>,
        what: AppCommand,
    ) -> Result<AppEvent, RuntimeError> {
        let there = chat.map_or_else(|| Ok(self.at_home()), |chat| self.in_folder_of(chat));
        match what {
            AppCommand::ListWorkspaceDirectory { path } => there?.workspace_directory(&path),
            AppCommand::PreviewWorkspaceFile { path } => there?.workspace_file(&path),
            AppCommand::RefreshGitStatus => {
                let status = self.git_status(there).await?;
                Ok(AppEvent::GitStatusLoaded(status))
            }
            AppCommand::LoadGitFileDiff { path } => {
                let diff = self.git_file_diff(there?, path).await?;
                Ok(AppEvent::GitDiffLoaded(diff))
            }
            _ => Err(RuntimeError::LocalAuthorityRequired),
        }
    }

    async fn git_status(
        &self,
        there: Result<Self, RuntimeError>,
    ) -> Result<GitStatusSnapshot, RuntimeError> {
        let empty = |state, message: String| GitStatusSnapshot {
            state,
            message,
            branch: String::new(),
            files: Vec::new(),
            truncated: false,
        };
        if !self.module_capability_enabled(GIT_CAPABILITY)? {
            return Ok(empty(GitViewState::Blocked, GIT_BLOCKED_MESSAGE.to_owned()));
        }
        let there = match there {
            Ok(there) => there,
            Err(error) => return Ok(empty(GitViewState::Failed, error.to_string())),
        };
        let root = there.workspace.root().to_path_buf();
        let snapshot = tokio::task::spawn_blocking(move || argentum_gitview::status(&root))
            .await
            .unwrap_or_else(|_| {
                empty(
                    GitViewState::Failed,
                    "Git status did not finish.".to_owned(),
                )
            });
        if let Ok(mut known) = self.git_known_paths.lock() {
            *known = snapshot
                .files
                .iter()
                .map(|file| (file.path.clone(), file.status.clone()))
                .collect();
        }
        Ok(snapshot)
    }

    /// `path` must come from the last status, so nothing outside what Git already
    /// listed can reach the command line.
    async fn git_file_diff(
        &self,
        there: Self,
        path: String,
    ) -> Result<GitDiffSnapshot, RuntimeError> {
        let failed = |state, message: &str, path: &str| GitDiffSnapshot {
            state,
            message: message.to_owned(),
            path: path.to_owned(),
            diff: String::new(),
            truncated: false,
        };
        if !self.module_capability_enabled(GIT_CAPABILITY)? {
            return Ok(failed(GitViewState::Blocked, GIT_BLOCKED_MESSAGE, &path));
        }
        let status = self
            .git_known_paths
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&path)
            .cloned();
        let Some(status) = status else {
            return Ok(failed(
                GitViewState::Failed,
                "That file is no longer in the status list. Refresh and try again.",
                &path,
            ));
        };
        let root = there.workspace.root().to_path_buf();
        let requested = path.clone();
        let snapshot = tokio::task::spawn_blocking(move || {
            argentum_gitview::file_diff(&root, &requested, status == "?")
        })
        .await;
        Ok(snapshot
            .unwrap_or_else(|_| failed(GitViewState::Failed, "Git diff did not finish.", &path)))
    }

    /// Runs only from a direct user action in the Browser module. Page content stays
    /// in a transient event and is never stored or sent to a model.
    pub(super) async fn browser_navigate(&self, url: String) -> Result<(), RuntimeError> {
        if !self.module_capability_enabled(BROWSER_CAPABILITY)? {
            self.publish_transient(AppEvent::BrowserPageLoaded(BrowserPage {
                state: BrowserPageState::Blocked,
                message: BROWSER_BLOCKED_MESSAGE.to_owned(),
                asked: url.clone(),
                url,
                title: String::new(),
                blocks: Vec::new(),
                truncated: false,
            }));
            return Ok(());
        }
        let page = argentum_browser::fetch(&url).await;
        self.publish_transient(AppEvent::BrowserPageLoaded(page));
        Ok(())
    }
}

#[cfg(test)]
mod inverse_tests {
    use super::*;

    #[test]
    fn an_undo_names_only_what_changed() {
        let previous = UiPreferences::default();
        let mut next = previous.clone();
        next.font_percent = previous.font_percent + 10;
        let undo = inverse_patch(&previous, &next);
        assert_eq!(undo.font_percent, Some(previous.font_percent));
        assert_eq!(undo.radius_percent, None);
        assert_eq!(undo.density, None);
        assert!(undo.colors.is_empty());
        assert_eq!(undo.preset, None);
        // Undoing it after a later change keeps the later change.
        let mut later = next.clone();
        later.radius_percent = previous.radius_percent + 20;
        let restored = later.with_patch(&undo).unwrap();
        assert_eq!(restored.font_percent, previous.font_percent);
        assert_eq!(restored.radius_percent, later.radius_percent);
    }
}
