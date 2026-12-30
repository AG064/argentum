// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Lists the owner keeps: what is allowed for good, the providers and the projects.

use std::sync::Arc;

use argentum_domain::{code::CODE_CAPABILITY, AppEvent, AuditId, SandboxScope};
use argentum_store::{PairedDeviceRecord, StoreError};

use super::{now, valid_provider_id, RuntimeError, RuntimeService};

impl RuntimeService {
    pub(super) fn publish_standing_approvals(&self) -> Result<(), RuntimeError> {
        let approvals = self.store.standing_approvals(self.project_id, now())?;
        self.publish_transient(AppEvent::StandingApprovalsLoaded { approvals });
        Ok(())
    }

    pub(super) async fn publish_code_servers(&self) -> Result<(), RuntimeError> {
        let running = Arc::clone(&self.code_servers);
        let project = self.workspace.root().to_path_buf();
        let servers = tokio::task::spawn_blocking(move || running.list(&project))
            .await
            .unwrap_or_default();
        self.publish_transient(AppEvent::CodeServersLoaded { servers });
        Ok(())
    }

    /// Ends the language servers when an approval was taken back, or when the settings
    /// no longer let one start.
    pub(super) async fn end_code_servers(&self, takes_back: bool) {
        if self.code_servers.is_idle() {
            return;
        }
        let allowed = !takes_back
            && self.load_execution_policy().is_ok_and(|policy| {
                policy.sandbox_scope != SandboxScope::ReadOnly
                    && self.with_harness(|harness| {
                        harness.capability_is_enabled(&policy, CODE_CAPABILITY)
                    })
            });
        if !allowed {
            self.code_servers.stop_all().await;
        }
    }

    /// Takes back every part of one answer of the owner.
    pub(super) fn revoke_standing_approval(&self, audit_id: AuditId) -> Result<(), RuntimeError> {
        let at = now();
        let approvals = self.store.standing_approvals(self.project_id, at)?;
        let grants = approvals
            .into_iter()
            .filter(|approval| approval.audit_id == audit_id)
            .flat_map(|approval| approval.grant_ids);
        for grant_id in grants {
            if let Some(grant) = self
                .store
                .revoke_approval_grant(self.project_id, grant_id, at)?
            {
                self.emit(AppEvent::ApprovalGrantRevoked {
                    grant_id,
                    revoked_at: grant.revoked_at.unwrap_or(at),
                })?;
            }
        }
        self.publish_standing_approvals()
    }

    /// The devices this install was paired with. Being paired grants nothing.
    pub fn paired_devices(&self) -> Result<Vec<PairedDeviceRecord>, RuntimeError> {
        Ok(self.store.paired_devices()?)
    }

    pub fn save_paired_device(&self, device: &PairedDeviceRecord) -> Result<(), RuntimeError> {
        Ok(self.store.save_paired_device(device)?)
    }

    /// Says whether there was one with this fingerprint.
    pub fn forget_paired_device(&self, fingerprint: &str) -> Result<bool, RuntimeError> {
        Ok(self.store.forget_paired_device(fingerprint)?)
    }

    /// Removes a provider with its limits and the choices that named it. Its key is
    /// kept elsewhere and is not touched here.
    pub(super) fn remove_provider_profile(&self, provider_id: &str) -> Result<(), RuntimeError> {
        let result = (|| {
            if !valid_provider_id(provider_id) {
                return Err(RuntimeError::InvalidProviderId);
            }
            // A run keeps asking the provider it began with.
            if !self
                .active_session_runs
                .lock()
                .map_err(|_| RuntimeError::StateLockPoisoned)?
                .is_empty()
            {
                return Err(RuntimeError::ExecutionPolicyBusy);
            }
            let was_selected = self
                .store
                .selected_provider_profile(self.project_id)?
                .is_some_and(|profile| profile.id == provider_id);
            let profiles = self
                .store
                .remove_provider_profile(self.project_id, provider_id)?;
            let mut tiers = self.store.model_tiers(self.project_id)?;
            let before = tiers.tiers.len();
            tiers.tiers.retain(|tier| tier.profile_id != provider_id);
            if tiers.tiers.len() != before {
                let left = tiers.tiers.clone();
                tiers
                    .steps
                    .retain(|_, name| left.iter().any(|tier| tier.name == *name));
                self.store.save_model_tiers(self.project_id, &tiers)?;
                self.publish_model_tiers(None)?;
            }
            self.clear_profile_model_contexts(provider_id)?;
            self.clear_profile_model_catalog(provider_id)?;
            if was_selected {
                self.clear_session_models()?;
            }
            self.publish_transient(AppEvent::ProviderProfilesSnapshot { profiles });
            self.publish_provider_limits(false)?;
            self.publish_provider_usage()?;
            self.publish_harness_snapshot().map(|_| ())
        })();
        self.publish_profile_command_error(&result);
        result
    }

    /// Whether any project has this provider, so its key is still needed.
    pub fn provider_is_used(&self, provider_id: &str) -> Result<bool, RuntimeError> {
        Ok(self.store.provider_is_used(provider_id)?)
    }

    /// The projects of the owner's list with their newest chats.
    pub fn project_chats(
        &self,
        most: u16,
    ) -> Result<Vec<argentum_domain::ProjectChats>, RuntimeError> {
        Ok(self.store.project_chats(self.project_id, most)?)
    }

    pub(super) fn set_project_listed(
        &self,
        workspace_root: &str,
        listed: bool,
    ) -> Result<(), RuntimeError> {
        if !self
            .store
            .set_project_listed(workspace_root, listed, now())?
        {
            return Err(StoreError::InvalidRecord("there is no such project".into()).into());
        }
        self.publish_provider_usage()
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        model_tiers::{ModelStep, ModelTier, ModelTierSettings},
        AppCommand, ApprovalGrantRecord, Capability, GrantId, GrantIssuer, GrantScope,
        GrantSubject, ProviderKind, ProviderProfile, RunId,
    };

    use super::*;
    use crate::tests::{drain_events, runtime_with_providers};
    use argentum_providers::ProviderRegistry;

    fn profile(id: &str, selected: bool) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            label: id.into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: format!("https://{id}.example.test/v1/"),
            model: "model".into(),
            selected,
        }
    }

    #[tokio::test]
    async fn one_answer_is_taken_back_whole() {
        let (runtime, mut events) = runtime_with_providers(ProviderRegistry::default());
        let audit_id = AuditId::new_v4();
        for capability in [Capability::ExecuteShell, Capability::ExternalProcess] {
            runtime
                .store
                .save_approval_grant(
                    runtime.project_id,
                    &ApprovalGrantRecord {
                        id: GrantId::new_v4(),
                        audit_id,
                        capability,
                        scope: GrantScope::Workspace,
                        subject: GrantSubject::Workspace {
                            project_id: runtime.project_id,
                        },
                        created_at: now(),
                        expires_at: None,
                        issuer: GrantIssuer::User,
                        reason: "User approved this".into(),
                        revoked_at: None,
                    },
                )
                .unwrap();
        }
        let listed = |events: Vec<AppEvent>| {
            events.into_iter().rev().find_map(|event| match event {
                AppEvent::StandingApprovalsLoaded { approvals } => Some(approvals),
                _ => None,
            })
        };
        runtime
            .dispatch(AppCommand::ListStandingApprovals)
            .await
            .unwrap();
        let before = listed(drain_events(&mut events)).unwrap();
        assert_eq!(before.len(), 1);
        assert_eq!(before[0].what(), "Every command");
        // Another approval's ID takes nothing back.
        for (id, left) in [(AuditId::new_v4(), 1), (audit_id, 0)] {
            runtime
                .dispatch(AppCommand::RevokeStandingApproval { audit_id: id })
                .await
                .unwrap();
            assert_eq!(listed(drain_events(&mut events)).unwrap().len(), left);
        }
    }

    #[tokio::test]
    async fn a_removed_provider_leaves_nothing_that_names_it() {
        let (runtime, mut events) = runtime_with_providers(ProviderRegistry::default());
        for profile in [profile("stays", false), profile("goes", true)] {
            runtime
                .dispatch(AppCommand::SaveProviderProfile { profile })
                .await
                .unwrap();
        }
        let tier = |name: &str, profile_id: &str| ModelTier {
            name: name.into(),
            profile_id: profile_id.into(),
            model: "model".into(),
        };
        let settings = ModelTierSettings {
            tiers: vec![tier("fast", "goes"), tier("smart", "stays")],
            steps: [
                (ModelStep::Planning, "smart".to_owned()),
                (ModelStep::Titles, "fast".to_owned()),
            ]
            .into(),
            session_titles: true,
        };
        runtime
            .dispatch(AppCommand::SaveModelTiers { settings })
            .await
            .unwrap();

        // While something runs the providers stay as they are.
        let remove = || AppCommand::RemoveProviderProfile {
            provider_id: "goes".into(),
        };
        runtime
            .active_session_runs
            .lock()
            .unwrap()
            .insert(runtime.session_id(), RunId::new_v4());
        assert!(matches!(
            runtime.dispatch(remove()).await,
            Err(RuntimeError::ExecutionPolicyBusy)
        ));
        runtime.active_session_runs.lock().unwrap().clear();

        drain_events(&mut events);
        runtime.dispatch(remove()).await.unwrap();
        let events = drain_events(&mut events);
        let profiles = events.iter().rev().find_map(|event| match event {
            AppEvent::ProviderProfilesSnapshot { profiles } => Some(profiles.clone()),
            _ => None,
        });
        let profiles = profiles.unwrap();
        assert!(profiles.iter().all(|profile| profile.id != "goes"));
        assert_eq!(
            profiles.iter().filter(|profile| profile.selected).count(),
            1
        );
        let left = runtime.store.model_tiers(runtime.project_id).unwrap();
        assert_eq!(left.tiers, [tier("smart", "stays")]);
        assert_eq!(left.steps.len(), 1);
        assert!(left.session_titles);
        assert!(!runtime.provider_is_used("goes").unwrap());
        assert!(runtime.dispatch(remove()).await.is_err());
    }

    #[tokio::test]
    async fn an_unknown_project_is_not_taken_off_the_list() {
        let (runtime, _events) = runtime_with_providers(ProviderRegistry::default());
        let hide = AppCommand::SetProjectListed {
            workspace_root: "nowhere".into(),
            listed: false,
        };
        assert!(runtime.dispatch(hide).await.is_err());
    }
}
