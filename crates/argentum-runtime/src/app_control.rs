// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How the agent operates Argentum itself.
//!
//! `argentum_inspect` reads what can be changed. `argentum_update` changes it, and
//! a change to capabilities, the provider or a model waits for the owner in every
//! permission profile. Renaming, pinning and archiving sessions waits too, except
//! where the owner chose not to be asked. An approval needs local owner authority, so neither model output nor a remote client can
//! answer it. It is for one request: no longer approval covers a later one.
//!
//! The policy of a run never changes while it runs. An approved change to
//! capabilities, the model or the provider is therefore kept in memory and made
//! when no run is active any more.

use argentum_domain::app_control::{AppPatch, AppSessionPatch};
use argentum_domain::{
    AppEvent, HarnessAvailability, HarnessExecutionPolicy, RunId, SandboxScope,
    SessionArchiveFilter, SessionId, Sha256Digest, TaskLifecycle, ToolCallId,
};
use argentum_security::execution_policy_digest;

use super::{valid_provider_id, valid_provider_model, RuntimeError, RuntimeService};

/// Turning external extensions off also stops them, which only Settings does.
const OWNER_ONLY_CAPABILITY: &str = "extension.external";
const MAX_LISTED_SESSIONS: u16 = 50;
const MAX_LISTED_MODELS: usize = 60;

/// An approved change that waits for its run to end.
pub(super) struct PendingAppChange {
    run_id: RunId,
    session_id: SessionId,
    /// The call that asked for it, with all that it asked for.
    call_id: ToolCallId,
    asked: AppPatch,
    /// How the sessions were before the part that is done already.
    sessions_before: Vec<AppSessionPatch>,
    patch: AppPatch,
    /// The policy the owner saw when approving.
    policy: Sha256Digest,
}

pub(super) fn app_inspect_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": { "sessions": { "type": "boolean", "description": "Also list sessions. Asks the user." } },
        "additionalProperties": false
    })
}

/// Short, because it goes with every request. `AppPatch::validate` has the limits
/// and answers a wrong call with the reason.
pub(super) fn app_update_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "capabilities": { "type": "object", "description": "Ids mapped to on or off.", "additionalProperties": { "type": "boolean" } },
            "session_model": { "type": "string", "description": "For this session only, or `default`." },
            "provider": { "type": "string" },
            "model": { "type": "string", "description": "For every session." },
            "sessions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "This session if left out." },
                        "title": { "type": "string" },
                        "pinned": { "type": "boolean" },
                        "archived": { "type": "boolean" }
                    },
                    "additionalProperties": false
                }
            }
        },
        "additionalProperties": false
    })
}

fn rejected(reason: impl Into<String>) -> RuntimeError {
    RuntimeError::AppChangeRejected(reason.into())
}

impl RuntimeService {
    /// Never holds keys, addresses, paths or conversation text.
    pub(super) fn app_manifest(
        &self,
        session_id: SessionId,
        sessions: bool,
    ) -> Result<serde_json::Value, RuntimeError> {
        let snapshot = self.harness_snapshot()?;
        let capabilities = snapshot
            .capabilities
            .iter()
            .filter(|item| item.configurable)
            .map(|item| {
                let mut value = serde_json::json!({
                    "id": item.id, "label": item.label, "on": item.enabled,
                    "about": item.detail,
                });
                if item.availability != HarnessAvailability::Available {
                    value["unavailable"] = item.unavailable_reason.clone().into();
                }
                if !item.dependencies.is_empty() {
                    value["needs"] = item.dependencies.clone().into();
                }
                value
            })
            .collect::<Vec<_>>();
        let profiles = self.store.provider_profiles(self.project_id)?;
        let usage = self.store.provider_usage(self.project_id)?;
        let mut providers = Vec::new();
        for profile in &profiles {
            let models = self
                .cached_profile_model_catalog(&profile.id)?
                .unwrap_or_default();
            let used = usage.iter().find(|row| row.profile_id == profile.id);
            providers.push(serde_json::json!({
                "id": profile.id, "label": profile.label,
                "selected": profile.selected, "model": profile.model,
                "models": models.iter().take(MAX_LISTED_MODELS).map(|model| serde_json::json!({
                    "id": model.id, "context": model.context_window_tokens, "free": model.free,
                })).collect::<Vec<_>>(),
                "more_models": models.len().saturating_sub(MAX_LISTED_MODELS),
                "tokens_total": used.map_or(0, |row| row.total_tokens),
                "tokens_this_month": used.map_or(0, |row| row.month_tokens),
                "monthly_limit": used.and_then(|row| row.monthly_limit),
            }));
        }
        let session_model = profiles
            .iter()
            .find(|profile| profile.selected)
            .map(|profile| self.session_model(session_id, profile))
            .transpose()?
            .flatten();
        let mut manifest = serde_json::json!({
            "about": "Argentum itself. Use argentum_update to change what is listed here, and ui_update for its look. The user approves changes to capabilities, providers and models.",
            "capabilities": capabilities,
            "permission_profile": snapshot.selected_execution_profile_id,
            "providers": providers,
            "this_session": { "id": session_id, "model": session_model },
            "only_the_user_can": [
                "add providers and API keys (Settings > Providers)",
                "choose a permission profile, answer approvals and revoke them (Settings > Permissions)",
                "change module settings and hooks, and allow external extensions (Settings > Capabilities)",
                "change the workspace folder",
            ],
        });
        if sessions {
            let list =
                self.list_sessions("", SessionArchiveFilter::All, MAX_LISTED_SESSIONS, None)?;
            manifest["sessions"] = list
                .rows
                .iter()
                .map(|row| {
                    serde_json::json!({
                        "id": row.id, "title": row.title,
                        "pinned": row.pinned, "archived": row.archived,
                    })
                })
                .collect();
            manifest["more_sessions"] = list.has_more.into();
        }
        Ok(manifest)
    }

    /// The policy after the capability changes of `patch`.
    fn app_patch_policy(
        &self,
        patch: &AppPatch,
    ) -> Result<(HarnessExecutionPolicy, HarnessExecutionPolicy), RuntimeError> {
        let current = self.load_execution_policy()?;
        let mut requested = current.clone();
        // What others need goes on first, and off last.
        let mut left = patch.capabilities.iter().collect::<Vec<_>>();
        while !left.is_empty() {
            let mut failed = None;
            let before = left.len();
            left.retain(|(id, on)| {
                match self
                    .with_harness(|harness| harness.set_capability_enabled(&requested, id, **on))
                {
                    Ok(next) => {
                        requested = next;
                        false
                    }
                    Err(error) => {
                        failed = Some(error);
                        true
                    }
                }
            });
            if left.len() == before {
                return Err(failed.map_or_else(|| rejected("unknown capability"), Into::into));
            }
        }
        Ok((current, requested))
    }

    pub(super) fn validate_app_patch(
        &self,
        patch: &AppPatch,
        session_id: SessionId,
    ) -> Result<(), RuntimeError> {
        patch.validate().map_err(rejected)?;
        if patch.capabilities.contains_key(OWNER_ONLY_CAPABILITY) {
            return Err(rejected(
                "external extensions are allowed or stopped only by the user, in Settings > Capabilities",
            ));
        }
        let (current, requested) = self.app_patch_policy(patch)?;
        if patch.capabilities.iter().any(|(id, on)| {
            self.with_harness(|harness| harness.capability_is_enabled(&current, id)) == *on
        }) {
            return Err(rejected("a capability already is as requested"));
        }
        debug_assert!(patch.capabilities.is_empty() || current != requested);

        let profiles = self.store.provider_profiles(self.project_id)?;
        let selected = profiles.iter().find(|profile| profile.selected);
        let target = match &patch.provider {
            Some(id) => Some(
                profiles
                    .iter()
                    .find(|profile| valid_provider_id(id) && profile.id == *id)
                    .ok_or_else(|| rejected("no provider with that id is set up"))?,
            ),
            None => selected,
        };
        let session_model = patch
            .session_model
            .as_ref()
            .filter(|model| *model != "default");
        for (model, profile) in [(&patch.model, target)]
            .into_iter()
            .filter_map(|(model, profile)| model.as_ref().map(|model| (model, profile)))
            .chain(session_model.map(|model| (model, selected)))
        {
            let profile = profile.ok_or(RuntimeError::NoProvider)?;
            if !valid_provider_model(model) {
                return Err(RuntimeError::InvalidProviderModel);
            }
            let known = self.cached_profile_model_catalog(&profile.id)?;
            if known.is_some_and(|models| {
                !models
                    .iter()
                    .any(|entry| entry.id == *model && !entry.lacks_tools())
            }) {
                return Err(rejected(
                    "the provider does not list that model, or it cannot use tools",
                ));
            }
        }
        for change in &patch.sessions {
            let id = change.id.unwrap_or(session_id);
            self.inspect_session(id)?;
            if change.archived == Some(true) && id == session_id {
                return Err(rejected("a session cannot archive itself"));
            }
        }
        Ok(())
    }

    /// What the approval says beyond the list of changes.
    pub(super) fn app_patch_notice(&self, patch: &AppPatch) -> Result<String, RuntimeError> {
        let (current, requested) = self.app_patch_policy(patch)?;
        let snapshot = self.harness_snapshot()?;
        let mut notes = snapshot
            .capabilities
            .iter()
            .filter(|item| patch.capabilities.get(&item.id) == Some(&true))
            .map(|item| format!("{}: {}", item.label, item.detail))
            .collect::<Vec<_>>();
        if current.sandbox_scope == SandboxScope::Unrestricted
            && requested.sandbox_scope != SandboxScope::Unrestricted
        {
            notes.push(
                "This ends Full Access: commands and changes ask again, inside the workspace."
                    .into(),
            );
        }
        if !notes.is_empty() && requested.runs_without_asking() {
            notes.push(
                "You chose not to be asked, so what this turns on works without asking.".into(),
            );
        }
        for item in &snapshot.capabilities {
            let on = |policy| {
                self.with_harness(|harness| harness.capability_is_enabled(policy, &item.id))
            };
            if !patch.capabilities.contains_key(&item.id) && on(&current) != on(&requested) {
                notes.push(format!(
                    "This also turns {} {}.",
                    if on(&requested) { "on" } else { "off" },
                    item.label
                ));
            }
        }
        if patch.provider.is_some() {
            notes.push(
                "Later messages of every session, with their history, go to that provider.".into(),
            );
        }
        if patch.waits_for_the_turn() {
            notes.push("It takes effect when this turn ends.".into());
        }
        Ok(notes.join("\n"))
    }

    /// Runs only for a request the owner approved.
    pub(super) fn apply_app_patch(
        &self,
        (session_id, run_id, call_id): (SessionId, RunId, ToolCallId),
        patch: &AppPatch,
    ) -> Result<String, RuntimeError> {
        self.validate_app_patch(patch, session_id)?;
        let sessions_before = self.sessions_before(session_id, &patch.sessions)?;
        for change in &patch.sessions {
            self.organize_session(
                change.id.unwrap_or(session_id),
                change.title.clone(),
                change.pinned,
                change.archived,
            )?;
        }
        if !patch.waits_for_the_turn() {
            let back = AppPatch {
                sessions: sessions_before,
                ..AppPatch::default()
            };
            let place = (session_id, run_id, call_id);
            self.keep_app_undo(place, patch, Some(back));
            return Ok(format!("Done:\n{}", patch.describe()));
        }
        let policy = execution_policy_digest(&self.load_execution_policy()?);
        self.pending_app_changes
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .push(PendingAppChange {
                run_id,
                session_id,
                call_id,
                asked: patch.clone(),
                sessions_before,
                patch: AppPatch {
                    sessions: Vec::new(),
                    ..patch.clone()
                },
                policy,
            });
        Ok(format!(
            "Approved:\n{}\nIt takes effect when this turn ends, and not before. Finish your answer and tell the user that it is ready from their next message.",
            patch.describe()
        ))
    }

    /// Drops what a cancelled run left, then makes the approved changes once no
    /// run is active.
    pub(super) fn settle_app_changes(&self, run_id: RunId, lifecycle: Option<TaskLifecycle>) {
        let waiting = self.pending_app_changes.lock().is_ok_and(|mut pending| {
            if lifecycle == Some(TaskLifecycle::Cancelled) {
                pending.retain(|change| change.run_id != run_id);
            }
            !pending.is_empty()
        });
        if !waiting || self.shutdown_cancellation.is_cancelled() {
            return;
        }
        if let Ok(_guard) = self.authority_admission.try_lock() {
            self.make_app_changes();
            return;
        }
        // The owner is changing something at this moment. Wait for that.
        let service = self.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _guard = service.authority_admission.lock().await;
                service.make_app_changes();
            });
        }
    }

    fn make_app_changes(&self) {
        // Kept while another run or approval is open. The end of that run comes
        // back here.
        if self.ensure_execution_policy_mutable().is_err() {
            return;
        }
        let changes = self
            .pending_app_changes
            .lock()
            .map(|mut pending| std::mem::take(&mut *pending))
            .unwrap_or_default();
        for change in changes {
            if let Err(error) = self.make_app_change(&change) {
                self.publish_transient(AppEvent::Error {
                    message: format!(
                        "An approved change was not made: {}. {error}",
                        change.patch.describe().replace('\n', ", ")
                    ),
                    recoverable: true,
                });
            }
        }
    }

    fn make_app_change(&self, change: &PendingAppChange) -> Result<(), RuntimeError> {
        let patch = &change.patch;
        self.validate_app_patch(patch, change.session_id)?;
        let back = self.app_patch_back(change)?;
        if !patch.capabilities.is_empty() {
            let (current, requested) = self.app_patch_policy(patch)?;
            // The owner approved a change to the policy shown then, not to another.
            if execution_policy_digest(&current) != change.policy {
                return Err(rejected("the permissions changed after the approval"));
            }
            self.save_and_publish_execution_policy(requested)?;
        }
        if let Some(provider) = &patch.provider {
            self.select_provider_profile(provider.clone())?;
            self.clear_session_models()?;
        }
        if let Some(model) = &patch.model {
            let provider = self
                .store
                .selected_provider_profile(self.project_id)?
                .ok_or(RuntimeError::NoProvider)?;
            self.select_provider_model(provider.id, model.clone())?;
            self.clear_session_models()?;
        }
        if let Some(model) = &patch.session_model {
            let model = Some(model.clone()).filter(|model| model != "default");
            self.set_session_model(change.session_id, model)?;
        }
        if patch.provider.is_some() || patch.model.is_some() {
            self.publish_harness_snapshot()?;
        }
        let place = (change.session_id, change.run_id, change.call_id);
        self.keep_app_undo(place, &change.asked, back);
        Ok(())
    }

    /// The patch that makes things as they are now, before `change` is made. Nothing
    /// where that would take more than a patch, or give the agent more than it has
    /// afterwards: a capability that it turned off is turned on in the settings.
    fn app_patch_back(&self, change: &PendingAppChange) -> Result<Option<AppPatch>, RuntimeError> {
        let patch = &change.patch;
        let mut back = AppPatch {
            sessions: change.sessions_before.clone(),
            ..AppPatch::default()
        };
        if !patch.capabilities.is_empty() {
            if patch.capabilities.values().any(|on| !on) {
                return Ok(None);
            }
            let (current, requested) = self.app_patch_policy(patch)?;
            back.capabilities = patch
                .capabilities
                .keys()
                .map(|id| (id.clone(), false))
                .collect();
            let undone = self.with_harness(|harness| {
                back.capabilities.keys().try_fold(requested, |policy, id| {
                    harness.set_capability_enabled(&policy, id, false)
                })
            });
            if undone.ok().as_ref() != Some(&current) {
                return Ok(None);
            }
        }
        let selected = self.store.selected_provider_profile(self.project_id)?;
        if patch.provider.is_some() || patch.model.is_some() {
            let Some(before) = &selected else {
                return Ok(None);
            };
            back.provider = Some(before.id.clone());
            back.model = Some(before.model.clone()).filter(|model| !model.is_empty());
        }
        if patch.session_model.is_some() {
            let Some(profile) = &selected else {
                return Ok(None);
            };
            let before = self.session_model(change.session_id, profile)?;
            back.session_model = Some(before.unwrap_or_else(|| "default".into()));
        }
        Ok(Some(back))
    }

    /// Whether things still are as a change of the agent made them.
    pub(super) fn app_patch_holds(
        &self,
        session_id: SessionId,
        made: &AppPatch,
    ) -> Result<bool, RuntimeError> {
        let policy = self.load_execution_policy()?;
        let kept = made.capabilities.iter().all(|(id, on)| {
            self.with_harness(|harness| harness.capability_is_enabled(&policy, id)) == *on
        });
        if !kept || !self.sessions_before(session_id, &made.sessions)?.is_empty() {
            return Ok(false);
        }
        let selected = self.store.selected_provider_profile(self.project_id)?;
        let Some(profile) = selected else {
            return Ok(made.provider.is_none()
                && made.model.is_none()
                && made.session_model.is_none());
        };
        let own = self.session_model(session_id, &profile)?;
        let own = own.unwrap_or_else(|| profile.model.clone());
        let same = |id: &String| *id == own || (id == "default" && own == profile.model);
        Ok(made.provider.as_ref().is_none_or(|id| *id == profile.id)
            && made.model.as_ref().is_none_or(|id| *id == profile.model)
            && made.session_model.as_ref().is_none_or(same))
    }

    /// The owner takes a change of the agent back.
    pub(super) fn take_app_patch_back(
        &self,
        session_id: SessionId,
        patch: &AppPatch,
    ) -> Result<(), RuntimeError> {
        if !patch.capabilities.is_empty() {
            let (current, requested) = self.app_patch_policy(patch)?;
            if argentum_security::execution_policy_is_elevation(&current, &requested) {
                return Err(rejected("this is changed in the permissions"));
            }
            self.save_and_publish_execution_policy(requested)?;
        }
        for change in &patch.sessions {
            self.organize_session(
                change.id.unwrap_or(session_id),
                change.title.clone(),
                change.pinned,
                change.archived,
            )?;
        }
        if let Some(provider) = &patch.provider {
            self.select_provider_profile(provider.clone())?;
            if let Some(model) = &patch.model {
                self.select_provider_model(provider.clone(), model.clone())?;
            }
            self.clear_session_models()?;
            self.publish_harness_snapshot()?;
        }
        if let Some(model) = &patch.session_model {
            let model = Some(model.clone()).filter(|model| model != "default");
            self.set_session_model(session_id, model)?;
        }
        Ok(())
    }
}
