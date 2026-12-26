// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::collections::{BTreeMap, BTreeSet};

use argentum_domain::{
    ApprovalMode, HarnessAvailability, HarnessCapabilityKind, HarnessCapabilityState,
    HarnessExecutionPolicy, HarnessExecutionProfileSummary, HarnessProfileSummary,
    HarnessReadiness, HarnessSnapshot, HarnessSurfaceState, LayoutProfile, SandboxScope, SurfaceId,
    CUSTOM_EXECUTION_PROFILE_ID, DEFAULT_EXECUTION_PROFILE_ID, INSPECTOR_SURFACE_ORDER,
    LEGACY_GUIDED_EXECUTION_PROFILE_ID, LEGACY_READ_ONLY_EXECUTION_PROFILE_ID,
};
use thiserror::Error;

mod first_party;
mod lifecycle;
mod service_host;
mod services;

pub use service_host::{ServiceHost, ServiceHostError, ServiceModuleStatus, ServiceRunLease};

pub use services::{
    ResolvedComposition, ServiceCatalog, ServiceCompositionError, ServiceContract, ServiceModule,
    ServiceRequirement,
};

pub use argentum_lifecycle::{EffectDisposer, EffectFailure, ModuleState};
pub use argentum_lifecycle::{LifecycleSnapshot, MountContext, MountFuture};
pub use first_party::{
    first_party_review_diff_module, FIRST_PARTY_REVIEW_DIFF_MODULE_ID, REVIEW_DIFF_CAPABILITY_ID,
};
pub use lifecycle::{
    ComposableHarness, ComposableHarnessError, HarnessModuleHandle, HarnessModuleRegistration,
};

pub const DEFAULT_PROFILE_ID: &str = "standard";
pub const CUSTOM_PROFILE_ID: &str = "custom";
const DEVELOPER_PROFILE_ID: &str = argentum_domain::DEVELOPER_EXECUTION_PROFILE_ID;
/// These have every tool of Argentum and of the modules that are on. Changing
/// one tool does not end them.
const FULL_SETS: [&str; 2] = [FULL_ACCESS_PROFILE_ID, DEVELOPER_PROFILE_ID];
/// Profiles an agent works under. Which modules are on is a separate choice of
/// the owner, so choosing one of these leaves it alone.
const KEEPS_MODULES: [&str; 5] = [
    "guided",
    "supervised",
    "automatic",
    FULL_ACCESS_PROFILE_ID,
    DEVELOPER_PROFILE_ID,
];
/// Switches that give the agent no tool to act with, or that have an owner
/// decision of their own. Turning one on says nothing about approvals.
const NOT_A_TOOL: [&str; 4] = [
    argentum_domain::modules::VOICE_INPUT_CAPABILITY,
    argentum_domain::modules::READ_ALOUD_CAPABILITY,
    argentum_domain::modules::LEARNING_CAPABILITY,
    "verification.supplemental-rust",
];
/// What the Verification profile can take on and stay the narrow set it is:
/// reading, targeted edits and the fixed checks.
const STAYS_VERIFICATION: [&str; 12] = [
    "tool.list-directory",
    "tool.file-metadata",
    "tool.read-text",
    "tool.read-binary-metadata",
    "tool.search-text",
    "tool.search-filenames",
    "tool.read-output",
    "tool.ui-inspect",
    "tool.app-inspect",
    "tool.edit-text",
    "model.delegate-readonly",
    "verification.runner",
];
const FULL_ACCESS_PROFILE_ID: &str = "full-access";

const MAX_REGISTRATIONS: usize = 128;
const MAX_ID_BYTES: usize = 64;
const MAX_LABEL_BYTES: usize = 80;
const MAX_DETAIL_BYTES: usize = 512;
const MAX_DEPENDENCIES: usize = 16;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HarnessError {
    #[error("harness ID must use 1 to 64 lowercase ASCII letters, digits, dots, or hyphens")]
    InvalidId,
    #[error("harness label must use 1 to 80 printable characters")]
    InvalidLabel,
    #[error("harness detail must not exceed 512 bytes")]
    InvalidDetail,
    #[error("harness registration limit reached")]
    RegistrationLimit,
    #[error("harness registration '{0}' already exists")]
    DuplicateRegistration(String),
    #[error("harness capability '{capability}' depends on unknown capability '{dependency}'")]
    MissingDependency {
        capability: String,
        dependency: String,
    },
    #[error("harness capability dependency cycle includes '{0}'")]
    DependencyCycle(String),
    #[error("harness profile '{0}' is not selectable")]
    UnknownProfile(String),
    #[error("surface '{0}' is not registered")]
    UnknownSurface(&'static str),
    #[error("surface '{0}' is not available in this build")]
    UnavailableSurface(&'static str),
    #[error("surface '{0}' has lifecycle-controlled visibility")]
    FixedSurface(&'static str),
    #[error("surface '{0}' is not an inspector surface")]
    InvalidInspectorSurface(&'static str),
    #[error("inspector surface '{0}' is not enabled")]
    InspectorSurfaceDisabled(&'static str),
    #[error("profile '{profile}' tries to show unavailable surface '{surface}'")]
    InvalidProfileSurface {
        profile: String,
        surface: &'static str,
    },
    #[error("harness capability dependencies are limited to 16 entries")]
    DependencyLimit,
    #[error("harness capability '{0}' is not registered")]
    UnknownCapability(String),
    #[error("harness capability '{0}' is not available in this build")]
    UnavailableCapability(String),
    #[error("harness capability '{0}' has fixed enablement")]
    FixedCapability(String),
    #[error("harness capability '{capability}' requires enabled capability '{dependency}'")]
    CapabilityDependencyRequired {
        capability: String,
        dependency: String,
    },
    #[error("execution profile '{0}' is not selectable")]
    UnknownExecutionProfile(String),
    #[error("execution profile '{profile}' references invalid capability '{capability}'")]
    InvalidExecutionProfileCapability { profile: String, capability: String },
}

#[derive(Debug, Clone, Default)]
pub struct HarnessFacts {
    readiness: BTreeMap<String, HarnessReadiness>,
}

impl HarnessFacts {
    pub fn with_readiness(
        mut self,
        capability_id: impl Into<String>,
        readiness: HarnessReadiness,
    ) -> Self {
        self.readiness.insert(capability_id.into(), readiness);
        self
    }
}

#[derive(Debug, Clone)]
pub struct CapabilityRegistration {
    pub id: String,
    pub label: String,
    pub kind: HarnessCapabilityKind,
    pub available: bool,
    pub enabled: bool,
    pub configurable: bool,
    pub readiness: HarnessReadiness,
    pub detail: String,
    pub unavailable_reason: String,
    pub dependencies: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SurfaceRegistration {
    pub id: SurfaceId,
    pub available: bool,
    pub configurable: bool,
    pub detail: String,
    pub unavailable_reason: String,
}

#[derive(Debug, Clone)]
pub struct ProfileRegistration {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub order: u16,
    pub visibility: BTreeMap<SurfaceId, bool>,
}

#[derive(Debug, Clone)]
pub struct ExecutionProfileRegistration {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub order: u16,
    pub sandbox_scope: SandboxScope,
    pub approval_mode: ApprovalMode,
    pub capability_enabled: BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Default)]
pub struct HarnessRegistry {
    capabilities: BTreeMap<String, CapabilityRegistration>,
    surfaces: BTreeMap<SurfaceId, SurfaceRegistration>,
    profiles: BTreeMap<String, ProfileRegistration>,
    execution_profiles: BTreeMap<String, ExecutionProfileRegistration>,
}

impl HarnessRegistry {
    pub fn built_in() -> Result<Self, HarnessError> {
        let mut registry = Self::default();
        for capability in built_in_capabilities() {
            registry.register_capability(capability)?;
        }
        for surface in built_in_surfaces() {
            registry.register_surface(surface)?;
        }
        for profile in built_in_profiles() {
            registry.register_profile(profile)?;
        }
        for profile in built_in_execution_profiles() {
            registry.register_execution_profile(profile)?;
        }
        registry.validate()?;
        Ok(registry)
    }

    pub fn register_capability(
        &mut self,
        registration: CapabilityRegistration,
    ) -> Result<(), HarnessError> {
        validate_id(&registration.id)?;
        validate_label(&registration.label)?;
        validate_detail(&registration.detail)?;
        validate_detail(&registration.unavailable_reason)?;
        if registration.dependencies.len() > MAX_DEPENDENCIES {
            return Err(HarnessError::DependencyLimit);
        }
        for dependency in &registration.dependencies {
            validate_id(dependency)?;
        }
        if self.capabilities.len() >= MAX_REGISTRATIONS {
            return Err(HarnessError::RegistrationLimit);
        }
        let id = registration.id.clone();
        if self.capabilities.contains_key(&id) {
            return Err(HarnessError::DuplicateRegistration(id));
        }
        self.capabilities.insert(id, registration);
        Ok(())
    }

    pub fn register_surface(
        &mut self,
        registration: SurfaceRegistration,
    ) -> Result<(), HarnessError> {
        validate_detail(&registration.detail)?;
        validate_detail(&registration.unavailable_reason)?;
        if self.surfaces.len() >= MAX_REGISTRATIONS {
            return Err(HarnessError::RegistrationLimit);
        }
        let id = registration.id;
        if self.surfaces.contains_key(&id) {
            return Err(HarnessError::DuplicateRegistration(
                id.label().to_ascii_lowercase(),
            ));
        }
        self.surfaces.insert(id, registration);
        Ok(())
    }

    pub fn register_profile(
        &mut self,
        registration: ProfileRegistration,
    ) -> Result<(), HarnessError> {
        validate_id(&registration.id)?;
        validate_label(&registration.label)?;
        validate_detail(&registration.detail)?;
        if self.profiles.len() >= MAX_REGISTRATIONS {
            return Err(HarnessError::RegistrationLimit);
        }
        for (surface, visible) in &registration.visibility {
            let Some(surface_registration) = self.surfaces.get(surface) else {
                return Err(HarnessError::UnknownSurface(surface.label()));
            };
            if *visible && !surface_registration.available {
                return Err(HarnessError::InvalidProfileSurface {
                    profile: registration.id.clone(),
                    surface: surface.label(),
                });
            }
        }
        let id = registration.id.clone();
        if self.profiles.contains_key(&id) {
            return Err(HarnessError::DuplicateRegistration(id));
        }
        self.profiles.insert(id, registration);
        Ok(())
    }

    pub fn register_execution_profile(
        &mut self,
        registration: ExecutionProfileRegistration,
    ) -> Result<(), HarnessError> {
        validate_id(&registration.id)?;
        validate_label(&registration.label)?;
        validate_detail(&registration.detail)?;
        if self.execution_profiles.len() >= MAX_REGISTRATIONS {
            return Err(HarnessError::RegistrationLimit);
        }
        for capability_id in registration.capability_enabled.keys() {
            let Some(capability) = self.capabilities.get(capability_id) else {
                return Err(HarnessError::InvalidExecutionProfileCapability {
                    profile: registration.id.clone(),
                    capability: capability_id.clone(),
                });
            };
            if !capability.available || !capability.configurable {
                return Err(HarnessError::InvalidExecutionProfileCapability {
                    profile: registration.id.clone(),
                    capability: capability_id.clone(),
                });
            }
        }
        let id = registration.id.clone();
        if self.execution_profiles.contains_key(&id) {
            return Err(HarnessError::DuplicateRegistration(id));
        }
        self.execution_profiles.insert(id, registration);
        Ok(())
    }

    pub fn validate(&self) -> Result<(), HarnessError> {
        for (id, capability) in &self.capabilities {
            for dependency in &capability.dependencies {
                if !self.capabilities.contains_key(dependency) {
                    return Err(HarnessError::MissingDependency {
                        capability: id.clone(),
                        dependency: dependency.clone(),
                    });
                }
            }
        }

        let mut visiting = BTreeSet::new();
        let mut visited = BTreeSet::new();
        for id in self.capabilities.keys() {
            self.visit_capability(id, &mut visiting, &mut visited)?;
        }
        Ok(())
    }

    pub fn snapshot(
        &self,
        layout: &LayoutProfile,
        execution_policy: &HarnessExecutionPolicy,
        facts: &HarnessFacts,
    ) -> HarnessSnapshot {
        let execution_policy = self.reconcile_execution_policy(execution_policy);
        let selected_profile_id = if self.profiles.contains_key(&layout.harness_profile_id) {
            layout.harness_profile_id.clone()
        } else {
            CUSTOM_PROFILE_ID.to_owned()
        };

        let mut profiles = self
            .profiles
            .values()
            .map(|profile| HarnessProfileSummary {
                id: profile.id.clone(),
                label: profile.label.clone(),
                detail: profile.detail.clone(),
                selected: profile.id == selected_profile_id,
                selectable: true,
            })
            .collect::<Vec<_>>();
        profiles.sort_by_key(|profile| {
            self.profiles
                .get(&profile.id)
                .map_or(u16::MAX, |definition| definition.order)
        });
        profiles.push(HarnessProfileSummary {
            id: CUSTOM_PROFILE_ID.to_owned(),
            label: "Custom".to_owned(),
            detail: "Individual surface visibility saved for this workspace.".to_owned(),
            selected: selected_profile_id == CUSTOM_PROFILE_ID,
            selectable: false,
        });

        let selected_execution_profile_id = if self
            .execution_profiles
            .contains_key(&execution_policy.profile_id)
        {
            execution_policy.profile_id.clone()
        } else {
            CUSTOM_EXECUTION_PROFILE_ID.to_owned()
        };
        let mut execution_profiles = self
            .execution_profiles
            .values()
            .map(|profile| HarnessExecutionProfileSummary {
                id: profile.id.clone(),
                label: profile.label.clone(),
                detail: profile.detail.clone(),
                selected: profile.id == selected_execution_profile_id,
                selectable: true,
            })
            .collect::<Vec<_>>();
        execution_profiles.sort_by_key(|profile| {
            self.execution_profiles
                .get(&profile.id)
                .map_or(u16::MAX, |definition| definition.order)
        });
        execution_profiles.push(HarnessExecutionProfileSummary {
            id: CUSTOM_EXECUTION_PROFILE_ID.to_owned(),
            label: "Custom".to_owned(),
            detail: if execution_policy.runs_without_asking() {
                "Runs what you turned on without asking. File tools stay in the workspace; programs and applications have your account's access."
            } else {
                "Your own set of tools. Turn a tool on to run what is on without asking."
            }
            .to_owned(),
            selected: selected_execution_profile_id == CUSTOM_EXECUTION_PROFILE_ID,
            selectable: false,
        });

        let capabilities = self
            .capabilities
            .values()
            .map(|capability| self.capability_state(capability, &execution_policy, facts))
            .collect();
        let surfaces = self
            .surfaces
            .values()
            .map(|surface| HarnessSurfaceState {
                id: surface.id,
                label: surface.id.label().to_owned(),
                availability: availability(surface.available),
                visible: surface.available
                    && layout.visible.get(&surface.id).copied().unwrap_or(false),
                configurable: surface.available && surface.configurable,
                detail: surface.detail.clone(),
                unavailable_reason: if surface.available {
                    String::new()
                } else {
                    surface.unavailable_reason.clone()
                },
            })
            .collect();

        HarnessSnapshot {
            diagnostics: None,
            local_backend: None,
            modules: Vec::new(),
            selected_profile_id,
            profiles,
            selected_execution_profile_id,
            execution_profiles,
            capabilities,
            surfaces,
        }
    }

    pub fn apply_profile(
        &self,
        layout: &LayoutProfile,
        profile_id: &str,
    ) -> Result<LayoutProfile, HarnessError> {
        let profile_id = profile_id.trim();
        let Some(profile) = self.profiles.get(profile_id) else {
            return Err(HarnessError::UnknownProfile(profile_id.to_owned()));
        };
        let mut resolved = layout.clone();
        resolved.harness_profile_id = profile.id.clone();
        for surface in self.surfaces.values() {
            if !surface.available {
                resolved.visible.insert(surface.id, false);
            } else if surface.configurable {
                resolved.visible.insert(
                    surface.id,
                    profile
                        .visibility
                        .get(&surface.id)
                        .copied()
                        .unwrap_or(false),
                );
            }
        }
        resolved.active_inspector = self.first_enabled_inspector(&resolved);
        resolved.inspector_collapsed = matches!(profile.id.as_str(), "focused" | "standard")
            || resolved.active_inspector.is_none();
        Ok(resolved)
    }

    fn first_enabled_inspector(&self, layout: &LayoutProfile) -> Option<SurfaceId> {
        INSPECTOR_SURFACE_ORDER.into_iter().find(|surface| {
            self.surfaces
                .get(surface)
                .is_some_and(|registration| registration.available)
                && layout.visible.get(surface).copied().unwrap_or(false)
        })
    }

    pub fn set_surface_visibility(
        &self,
        layout: &LayoutProfile,
        surface: SurfaceId,
        visible: bool,
    ) -> Result<LayoutProfile, HarnessError> {
        let Some(registration) = self.surfaces.get(&surface) else {
            return Err(HarnessError::UnknownSurface(surface.label()));
        };
        if !registration.available {
            return Err(HarnessError::UnavailableSurface(surface.label()));
        }
        if !registration.configurable {
            return Err(HarnessError::FixedSurface(surface.label()));
        }
        let mut resolved = layout.clone();
        resolved.harness_profile_id = CUSTOM_PROFILE_ID.to_owned();
        resolved.visible.insert(surface, visible);
        Ok(self.reconcile_layout(&resolved))
    }

    pub fn set_inspector_surface(
        &self,
        layout: &LayoutProfile,
        surface: Option<SurfaceId>,
    ) -> Result<LayoutProfile, HarnessError> {
        let Some(surface) = surface else {
            let mut resolved = layout.clone();
            resolved.inspector_collapsed = true;
            return Ok(resolved);
        };
        if !surface.is_inspector() {
            return Err(HarnessError::InvalidInspectorSurface(surface.label()));
        }
        let Some(registration) = self.surfaces.get(&surface) else {
            return Err(HarnessError::UnknownSurface(surface.label()));
        };
        if !registration.available {
            return Err(HarnessError::UnavailableSurface(surface.label()));
        }
        if !layout.visible.get(&surface).copied().unwrap_or(false) {
            return Err(HarnessError::InspectorSurfaceDisabled(surface.label()));
        }

        let mut resolved = layout.clone();
        resolved.active_inspector = Some(surface);
        resolved.inspector_collapsed = false;
        Ok(resolved)
    }

    pub fn reconcile_layout(&self, layout: &LayoutProfile) -> LayoutProfile {
        let mut resolved = layout.clone();
        for surface in self.surfaces.values() {
            if !surface.available {
                resolved.visible.insert(surface.id, false);
            } else if !surface.configurable {
                resolved
                    .visible
                    .insert(surface.id, matches!(surface.id, SurfaceId::Conversation));
            }
        }
        if let Some(profile) = self.profiles.get(&resolved.harness_profile_id) {
            let matches_profile = self.surfaces.values().all(|surface| {
                !surface.configurable
                    || resolved.visible.get(&surface.id).copied().unwrap_or(false)
                        == profile
                            .visibility
                            .get(&surface.id)
                            .copied()
                            .unwrap_or(false)
            });
            if !matches_profile {
                resolved.harness_profile_id = CUSTOM_PROFILE_ID.to_owned();
            }
        } else {
            resolved.harness_profile_id = CUSTOM_PROFILE_ID.to_owned();
        }
        let active_is_eligible = resolved.active_inspector.is_some_and(|surface| {
            surface.is_inspector()
                && self
                    .surfaces
                    .get(&surface)
                    .is_some_and(|registration| registration.available)
                && resolved.visible.get(&surface).copied().unwrap_or(false)
        });
        if !active_is_eligible {
            resolved.active_inspector = self.first_enabled_inspector(&resolved);
        }
        if resolved.active_inspector.is_none() {
            resolved.inspector_collapsed = true;
        }
        resolved
    }

    pub fn apply_execution_profile(
        &self,
        policy: &HarnessExecutionPolicy,
        profile_id: &str,
    ) -> Result<HarnessExecutionPolicy, HarnessError> {
        let profile_id = match profile_id.trim() {
            LEGACY_READ_ONLY_EXECUTION_PROFILE_ID => "observe",
            LEGACY_GUIDED_EXECUTION_PROFILE_ID => DEFAULT_EXECUTION_PROFILE_ID,
            profile_id => profile_id,
        };
        let Some(profile) = self.execution_profiles.get(profile_id) else {
            return Err(HarnessError::UnknownExecutionProfile(profile_id.to_owned()));
        };
        let mut resolved = policy.clone();
        resolved.profile_id = profile.id.clone();
        resolved.source_profile_id = Some(profile.id.clone());
        resolved.sandbox_scope = profile.sandbox_scope;
        resolved.approval_mode = profile.approval_mode;
        for capability in self.capabilities.values().filter(|item| item.configurable) {
            let on = if is_module(&capability.id) {
                KEEPS_MODULES.contains(&profile.id.as_str())
                    && self.capability_is_enabled(policy, &capability.id)
            } else if FULL_SETS.contains(&profile.id.as_str()) {
                capability.available
            } else {
                profile
                    .capability_enabled
                    .get(&capability.id)
                    .copied()
                    .unwrap_or(false)
            };
            resolved
                .capability_enabled
                .insert(capability.id.clone(), on);
        }
        Ok(self.reconcile_execution_policy(&resolved))
    }

    /// The owner's own switch. Turning a tool on makes a Custom set that runs
    /// what is on without asking, inside the workspace. Turning one off never
    /// takes a question away, and neither does turning a module on. A request of the agent goes through
    /// `set_capability_enabled`, so approving one tool cannot end the questions
    /// for all others.
    pub fn owner_set_capability_enabled(
        &self,
        policy: &HarnessExecutionPolicy,
        capability_id: &str,
        enabled: bool,
    ) -> Result<HarnessExecutionPolicy, HarnessError> {
        let id = capability_id.trim();
        let turned_on = enabled && !self.capability_is_enabled(policy, id);
        let mut resolved = self.set_capability_enabled(policy, id, enabled)?;
        let narrow = resolved.source_profile_id.as_deref() == Some("verification")
            && STAYS_VERIFICATION.contains(&id);
        if turned_on
            && !narrow
            && !is_module(id)
            && resolved.profile_id == CUSTOM_EXECUTION_PROFILE_ID
            && !NOT_A_TOOL.contains(&id)
        {
            resolved.source_profile_id = Some(CUSTOM_EXECUTION_PROFILE_ID.to_owned());
            resolved.sandbox_scope = SandboxScope::WorkspaceWrite;
            resolved.approval_mode = ApprovalMode::Never;
        }
        Ok(resolved)
    }

    /// Changes one capability and keeps how the policy asks.
    pub fn set_capability_enabled(
        &self,
        policy: &HarnessExecutionPolicy,
        capability_id: &str,
        enabled: bool,
    ) -> Result<HarnessExecutionPolicy, HarnessError> {
        let capability_id = capability_id.trim();
        let Some(capability) = self.capabilities.get(capability_id) else {
            return Err(HarnessError::UnknownCapability(capability_id.to_owned()));
        };
        // Turning off a capability this build cannot offer narrows nothing, so
        // only enabling one is refused.
        if !capability.available && enabled {
            return Err(HarnessError::UnavailableCapability(
                capability_id.to_owned(),
            ));
        }
        if !capability.configurable {
            return Err(HarnessError::FixedCapability(capability_id.to_owned()));
        }

        let mut resolved = self.reconcile_execution_policy(policy);
        if resolved.source_profile_id.is_none()
            && resolved.profile_id != CUSTOM_EXECUTION_PROFILE_ID
        {
            resolved.source_profile_id = Some(resolved.profile_id.clone());
        }
        // Full Access and Developer are about approvals and reach. Which
        // capabilities are on is a separate choice, so changing one does not end them.
        // For the profiles an agent works under, the same holds for modules.
        let profile = resolved.profile_id.as_str();
        let stays = FULL_SETS.contains(&profile)
            || (is_module(capability_id) && KEEPS_MODULES.contains(&profile));
        if !stays {
            resolved.profile_id = CUSTOM_EXECUTION_PROFILE_ID.to_owned();
        }
        resolved
            .capability_enabled
            .insert(capability_id.to_owned(), enabled);

        if enabled {
            for dependency in &capability.dependencies {
                if !self.capability_is_enabled(&resolved, dependency) {
                    return Err(HarnessError::CapabilityDependencyRequired {
                        capability: capability_id.to_owned(),
                        dependency: dependency.clone(),
                    });
                }
            }
        } else if let Some(dependent) = self.capabilities.values().find(|candidate| {
            candidate
                .dependencies
                .iter()
                .any(|item| item == capability_id)
                && self.capability_is_enabled(&resolved, &candidate.id)
        }) {
            return Err(HarnessError::CapabilityDependencyRequired {
                capability: dependent.id.clone(),
                dependency: capability_id.to_owned(),
            });
        }
        Ok(resolved)
    }

    pub fn reconcile_execution_policy(
        &self,
        policy: &HarnessExecutionPolicy,
    ) -> HarnessExecutionPolicy {
        if matches!(
            policy.profile_id.as_str(),
            LEGACY_READ_ONLY_EXECUTION_PROFILE_ID | LEGACY_GUIDED_EXECUTION_PROFILE_ID
        ) {
            let profile_id = if policy.profile_id == LEGACY_READ_ONLY_EXECUTION_PROFILE_ID {
                "observe"
            } else {
                DEFAULT_EXECUTION_PROFILE_ID
            };
            let profile = &self.execution_profiles[profile_id];
            return HarnessExecutionPolicy {
                profile_id: profile.id.clone(),
                source_profile_id: Some(profile.id.clone()),
                sandbox_scope: profile.sandbox_scope,
                approval_mode: profile.approval_mode,
                capability_enabled: profile.capability_enabled.clone(),
            };
        }

        let mut resolved = policy.clone();
        if resolved.sandbox_scope == SandboxScope::Unrestricted
            && resolved.profile_id != FULL_ACCESS_PROFILE_ID
        {
            resolved.sandbox_scope = SandboxScope::WorkspaceWrite;
            resolved.approval_mode = ApprovalMode::OnRisk;
        }
        resolved.capability_enabled.retain(|id, _| {
            self.capabilities
                .get(id)
                .is_some_and(|capability| capability.available && capability.configurable)
        });
        // A project saved before the interface tools existed has no entry for them.
        // Changing the interface follows the write tool, so Read Only stays read only.
        let write_enabled = resolved
            .capability_enabled
            .get("tool.write-text")
            .copied()
            .unwrap_or(true);
        for capability in self.capabilities.values().filter(|item| item.configurable) {
            resolved
                .capability_enabled
                .entry(capability.id.clone())
                .or_insert(
                    if matches!(capability.id.as_str(), "tool.ui-update" | "tool.app-update") {
                        write_enabled
                    } else {
                        capability.enabled
                    },
                );
        }

        loop {
            let blocked = self
                .capabilities
                .values()
                .filter(|capability| capability.configurable)
                .filter(|capability| self.capability_is_enabled(&resolved, &capability.id))
                .find(|capability| {
                    capability
                        .dependencies
                        .iter()
                        .any(|dependency| !self.capability_is_enabled(&resolved, dependency))
                })
                .map(|capability| capability.id.clone());
            let Some(blocked) = blocked else {
                break;
            };
            resolved.capability_enabled.insert(blocked, false);
        }

        if let Some(profile) = self.execution_profiles.get(&resolved.profile_id) {
            let matches_profile = resolved.sandbox_scope == profile.sandbox_scope
                && resolved.approval_mode == profile.approval_mode
                && (FULL_SETS.contains(&profile.id.as_str())
                    || self
                        .capabilities
                        .values()
                        .filter(|capability| capability.configurable)
                        .filter(|capability| {
                            !(is_module(&capability.id)
                                && KEEPS_MODULES.contains(&profile.id.as_str()))
                        })
                        .all(|capability| {
                            self.capability_is_enabled(&resolved, &capability.id)
                                == profile
                                    .capability_enabled
                                    .get(&capability.id)
                                    .copied()
                                    .unwrap_or(false)
                        }));
            if !matches_profile {
                resolved.profile_id = CUSTOM_EXECUTION_PROFILE_ID.to_owned();
            }
        } else {
            resolved.profile_id = CUSTOM_EXECUTION_PROFILE_ID.to_owned();
        }
        resolved
    }

    pub fn capability_is_enabled(
        &self,
        policy: &HarnessExecutionPolicy,
        capability_id: &str,
    ) -> bool {
        let Some(capability) = self.capabilities.get(capability_id) else {
            return false;
        };
        capability.available
            && if capability.configurable {
                policy
                    .capability_enabled
                    .get(capability_id)
                    .copied()
                    .unwrap_or(capability.enabled)
            } else {
                capability.enabled
            }
    }

    fn capability_state(
        &self,
        capability: &CapabilityRegistration,
        execution_policy: &HarnessExecutionPolicy,
        facts: &HarnessFacts,
    ) -> HarnessCapabilityState {
        let enabled = self.capability_is_enabled(execution_policy, &capability.id);
        let mut readiness = if capability.available {
            facts
                .readiness
                .get(&capability.id)
                .copied()
                .unwrap_or(capability.readiness)
        } else {
            HarnessReadiness::Unavailable
        };
        if enabled {
            for dependency in &capability.dependencies {
                let Some(dependency) = self.capabilities.get(dependency) else {
                    readiness = HarnessReadiness::Blocked;
                    break;
                };
                if !dependency.available
                    || !self.capability_is_enabled(execution_policy, &dependency.id)
                {
                    readiness = HarnessReadiness::Blocked;
                    break;
                }
            }
        }
        HarnessCapabilityState {
            id: capability.id.clone(),
            label: capability.label.clone(),
            kind: capability.kind,
            availability: availability(capability.available),
            readiness,
            enabled,
            configurable: capability.available && capability.configurable,
            detail: capability.detail.clone(),
            unavailable_reason: if capability.available {
                String::new()
            } else {
                capability.unavailable_reason.clone()
            },
            dependencies: capability.dependencies.clone(),
        }
    }

    fn visit_capability(
        &self,
        id: &str,
        visiting: &mut BTreeSet<String>,
        visited: &mut BTreeSet<String>,
    ) -> Result<(), HarnessError> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_owned()) {
            return Err(HarnessError::DependencyCycle(id.to_owned()));
        }
        if let Some(capability) = self.capabilities.get(id) {
            for dependency in &capability.dependencies {
                self.visit_capability(dependency, visiting, visited)?;
            }
        }
        visiting.remove(id);
        visited.insert(id.to_owned());
        Ok(())
    }
}

use argentum_domain::modules::is_module_capability as is_module;

fn availability(available: bool) -> HarnessAvailability {
    if available {
        HarnessAvailability::Available
    } else {
        HarnessAvailability::Unavailable
    }
}

fn validate_id(id: &str) -> Result<(), HarnessError> {
    if id.is_empty()
        || id.len() > MAX_ID_BYTES
        || !id.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')
        })
    {
        return Err(HarnessError::InvalidId);
    }
    Ok(())
}

fn validate_label(label: &str) -> Result<(), HarnessError> {
    if label.trim().is_empty()
        || label.len() > MAX_LABEL_BYTES
        || label.chars().any(char::is_control)
    {
        return Err(HarnessError::InvalidLabel);
    }
    Ok(())
}

fn validate_detail(detail: &str) -> Result<(), HarnessError> {
    if detail.len() > MAX_DETAIL_BYTES || detail.chars().any(char::is_control) {
        return Err(HarnessError::InvalidDetail);
    }
    Ok(())
}

fn built_in_capabilities() -> Vec<CapabilityRegistration> {
    vec![
        available_capability(
            "approval.write",
            "Execution authorization",
            HarnessCapabilityKind::Security,
            "Execution decisions are bound to the selected profile, persisted grants, and trusted local authority.",
            vec![],
        ),
        available_capability(
            "changes.accounting",
            "Changed-file accounting",
            HarnessCapabilityKind::Review,
            "Durable per-file records and bounded snapshots are committed for successful workspace writes.",
            vec!["approval.write"],
        ),
        configurable_capability(
            "execution.argv",
            "Argument-vector process execution",
            HarnessCapabilityKind::Execution,
            "Bounded child processes run from an explicit program and argument vector.",
            vec!["approval.write"],
        ),
        configurable_capability(
            "execution.shell",
            "Shell execution",
            HarnessCapabilityKind::Execution,
            "Bounded shell commands are distinct from argument-vector execution and carry higher risk.",
            vec!["approval.write"],
        ),
        unavailable_capability(
            "execution.terminal",
            "Persistent terminal",
            HarnessCapabilityKind::Execution,
            "No PTY or persistent terminal backend is registered.",
        ),
        external_extension_capability(),
        available_capability(
            "goal.session",
            "Session goals",
            HarnessCapabilityKind::Agent,
            "One optional durable goal contract can be attached to a session.",
            vec!["session.history"],
        ),
        unavailable_capability(
            "integration.browser",
            "Browser control",
            HarnessCapabilityKind::Integration,
            "No direct browser registration. Extensions-enabled builds support the separately owner-reviewed first-party local Playwright adapter through extension.external; inspect its active definition and dependencies.",
        ),
        available_capability(
            "model.reasoning",
            "Provider reasoning",
            HarnessCapabilityKind::Provider,
            "Provider-reported reasoning is separated from visible answer text.",
            vec!["model.streaming"],
        ),
        available_capability(
            "model.streaming",
            "Streamed model turns",
            HarnessCapabilityKind::Provider,
            "The selected exact provider profile streams through CommandHost.",
            vec!["provider.profiles"],
        ),
        disabled_configurable_capability(
            "model.delegate-readonly",
            "Read-only delegated investigation",
            HarnessCapabilityKind::Agent,
            "Lets the agent hand one investigation to a subagent that can only read and search files, and gets a short report back. Works with OpenAI-compatible providers.",
            vec!["model.streaming", "tool.read-text"],
        ),
        available_capability(
            "model.usage",
            "Reported model usage",
            HarnessCapabilityKind::Provider,
            "Token usage and context limits are shown only when reported or verified.",
            vec!["model.streaming"],
        ),
        available_capability(
            "provider.catalogs",
            "Provider model catalogs",
            HarnessCapabilityKind::Provider,
            "Bounded model lists are resolved for one exact provider profile.",
            vec!["provider.profiles"],
        ),
        available_capability(
            "provider.profiles",
            "Provider profiles",
            HarnessCapabilityKind::Provider,
            "Workspace-scoped provider profiles and exact model selection are durable.",
            vec![],
        ),
        first_party::review_diff_capability(),
        available_capability(
            "session.history",
            "Durable session history",
            HarnessCapabilityKind::Session,
            "Ordered user and assistant messages restore across process restarts.",
            vec![],
        ),
        configurable_capability("tool.list-directory", "List directory", HarnessCapabilityKind::Tool, "Bounded directory listings are available.", vec![]),
        configurable_capability("tool.file-metadata", "File metadata", HarnessCapabilityKind::Tool, "Bounded file metadata inspection is available.", vec![]),
        configurable_capability("tool.read-text", "Read text", HarnessCapabilityKind::Tool, "Bounded UTF-8 text reads are available.", vec![]),
        configurable_capability("tool.read-output", "Read long output", HarnessCapabilityKind::Tool, "Pages of tool output kept because it was long can be read back by the run or session that produced it.", vec![]),
        configurable_capability("tool.read-binary-metadata", "Binary metadata", HarnessCapabilityKind::Tool, "Binary files can be inspected without returning raw binary content.", vec![]),
        configurable_capability("tool.search-text", "Search text", HarnessCapabilityKind::Tool, "Bounded workspace text search is available.", vec![]),
        configurable_capability("tool.search-filenames", "Search filenames", HarnessCapabilityKind::Tool, "Bounded workspace filename search is available.", vec![]),
        configurable_capability("tool.create-directory", "Create directory", HarnessCapabilityKind::Tool, "Authorized workspace directory creation is available.", vec!["changes.accounting"]),
        configurable_capability("tool.apply-patch", "Apply patch", HarnessCapabilityKind::Tool, "Exact-image multi-file patches apply transactionally with rollback.", vec!["changes.accounting"]),
        configurable_capability("tool.write-text", "Write text", HarnessCapabilityKind::Tool, "Authorized exact-image UTF-8 writes are available.", vec!["changes.accounting"]),
        configurable_capability("tool.edit-text", "Edit guarded text", HarnessCapabilityKind::Tool, "Authorized revision-bound unique text replacement is available with exact matching by default and explicit uniform line-ending preservation.", vec!["changes.accounting"]),
        configurable_capability("tool.move-file", "Move file", HarnessCapabilityKind::Tool, "Authorized file moves are available.", vec!["changes.accounting"]),
        configurable_capability("tool.copy-file", "Copy file", HarnessCapabilityKind::Tool, "Authorized file copies are available.", vec!["changes.accounting"]),
        configurable_capability("tool.delete-file", "Delete file", HarnessCapabilityKind::Tool, "Authorized exact-image file deletion is available.", vec!["changes.accounting"]),
        unavailable_capability(
            "tool.network",
            "Network tool",
            HarnessCapabilityKind::Tool,
            "No general network tool is on by default. The Web request module offers one HTTP request tool, and the Web fetch and Web search modules are separate, with their own switches. Each request asks for approval per method and host.",
        ),
        configurable_capability(
            "git.read",
            "Git inspection",
            HarnessCapabilityKind::Execution,
            "Fixed read-only Git operations are available.",
            vec![],
        ),
        if PREVIEW_MODULES {
            disabled_configurable_capability(
                "browser.reader",
                "Page reader",
                HarnessCapabilityKind::Integration,
                "Lets you open a web page as text in the Browser module. It runs no scripts and keeps no cookies. Only a direct click fetches anything, and the agent cannot use it.",
                vec![],
            )
        } else {
            unavailable_capability(
                "browser.reader",
                "Page reader",
                HarnessCapabilityKind::Integration,
                "Coming soon, with the Browser module.",
            )
        },
        configurable_capability(
            "tool.ui-inspect",
            "Interface awareness",
            HarnessCapabilityKind::Tool,
            "The agent can read which modules are on and how the interface is laid out and themed.",
            vec![],
        ),
        configurable_capability(
            "tool.ui-update",
            "Interface changes",
            HarnessCapabilityKind::Tool,
            "The agent can change modules, layout, and theme, one approval at a time unless you chose not to be asked. Presentation only.",
            vec!["approval.write"],
        ),
        configurable_capability(
            "tool.app-inspect",
            "Argentum awareness",
            HarnessCapabilityKind::Tool,
            "The agent can read which capabilities, providers and models Argentum has, and how many tokens were used. Listing sessions asks first unless you chose not to be asked. It never sees keys.",
            vec![],
        ),
        configurable_capability(
            "tool.app-update",
            "Argentum changes",
            HarnessCapabilityKind::Tool,
            "The agent can ask to turn capabilities on or off, switch the provider or model, and rename, pin or archive sessions. You approve changes to capabilities, providers and models, also under Full Access.",
            vec!["approval.write"],
        ),
        configurable_capability(
            "git.write",
            "Git mutation",
            HarnessCapabilityKind::Execution,
            "A fixed allowlist of local Git mutation operations is available.",
            vec!["approval.write"],
        ),
        configurable_capability(
            "verification.runner",
            "Verification runners",
            HarnessCapabilityKind::Review,
            "Fixed fmt, check, test, and clippy runners produce durable evidence.",
            vec![],
        ),
        optional_rust_check_capability(),
        desktop_control_capability(),
    ]
    .into_iter()
    .chain(agent_module_capabilities())
    .collect()
}

/// One switch per agent module, off by default. The detail names the
/// permissions its tools need, so the owner reads them before turning it on.
fn agent_module_capabilities() -> impl Iterator<Item = CapabilityRegistration> {
    argentum_domain::modules::FIRST_PARTY_MODULES
        .iter()
        .filter(|module| !module.existing_capability)
        .map(|module| {
            let permissions = module
                .permissions
                .iter()
                .map(|permission| permission.label())
                .collect::<Vec<_>>()
                .join(", ");
            let needs = if let Some(access) = module.access {
                format!("Reaches: {access}.")
            } else if permissions.is_empty() {
                "Needs no permission beyond the model provider you chose.".to_owned()
            } else {
                format!("Needs: {permissions}.")
            };
            let mut capability = disabled_configurable_capability(
                module.capability_id,
                module.label,
                HarnessCapabilityKind::Integration,
                &format!("{} {needs}", module.summary),
                vec!["approval.write"],
            );
            if [
                argentum_domain::modules::VOICE_INPUT_CAPABILITY,
                argentum_domain::modules::READ_ALOUD_CAPABILITY,
            ]
            .contains(&module.capability_id)
                && !cfg!(any(windows, target_os = "android"))
            {
                capability.available = false;
                capability.unavailable_reason =
                    "Available on Windows and Android only for now.".into();
            }
            capability
        })
}

/// The systems the agent can use applications on.
#[cfg(feature = "desktop-control")]
const APPLICATIONS_CAN_BE_USED: bool = cfg!(any(windows, target_os = "android"));

#[cfg(feature = "desktop-control")]
const PHONE_USE: &str = "Lets the agent read and use the applications on this phone. Also turn on Argentum phone use under Accessibility in Android settings. What applications show goes to the model you chose. Full Access, Developer and your own Custom set do not ask. Other profiles ask at the first use in a workspace and before pressing or typing. A sign with a Stop button shows while it is in use. No pictures of the screen, password fields, Android settings or password managers.";
#[cfg(feature = "desktop-control")]
const WINDOWS_USE: &str = "Lets the agent read windows and use controls in your Windows applications. It reads the text in open windows, which goes to the model you chose, and presses, clicks and types with your rights. Full Access, Developer and your own Custom set do not ask. Other profiles ask at the first use in a workspace and before pressing, clicking or typing. No focus stealing, clipboard or password fields.";
// A longer text stops Argentum at its start, so no system builds with one, also
// not the one that shows the other text.
#[cfg(feature = "desktop-control")]
const _: () = assert!(PHONE_USE.len() <= MAX_DETAIL_BYTES && WINDOWS_USE.len() <= MAX_DETAIL_BYTES);

fn desktop_control_capability() -> CapabilityRegistration {
    #[cfg(feature = "desktop-control")]
    {
        let (label, summary) = if cfg!(target_os = "android") {
            ("Phone use", PHONE_USE)
        } else {
            ("Windows desktop control", WINDOWS_USE)
        };
        let mut capability = disabled_configurable_capability(
            "desktop.control",
            label,
            HarnessCapabilityKind::Tool,
            summary,
            vec!["approval.write"],
        );
        capability.available = APPLICATIONS_CAN_BE_USED;
        if !APPLICATIONS_CAN_BE_USED {
            capability.unavailable_reason =
                "Using applications works on Windows and Android only; this build targets another OS.".into();
        }
        capability
    }
    #[cfg(not(feature = "desktop-control"))]
    {
        unavailable_capability(
            "desktop.control",
            "Windows desktop control",
            HarnessCapabilityKind::Tool,
            "This build omits the optional desktop-control feature; use an explicitly selected desktop-control build.",
        )
    }
}

fn optional_rust_check_capability() -> CapabilityRegistration {
    let mut registration=configurable_capability(
            "verification.supplemental-rust",
            "Isolated supplemental Rust checks",
            HarnessCapabilityKind::Execution,
            "Owner-enabled model-authored Rust assertions in a Windows LPAC byte-copy, not arbitrary host commands or independent proof of task correctness.",
            vec!["verification.runner"],
        );
    registration.enabled = false;
    registration.available = cfg!(windows);
    if !cfg!(windows) {
        registration.unavailable_reason =
            "Supplemental Rust checks need a Windows AppContainer; this build targets another OS."
                .into();
    }
    registration
}

fn available_capability(
    id: &str,
    label: &str,
    kind: HarnessCapabilityKind,
    detail: &str,
    dependencies: Vec<&str>,
) -> CapabilityRegistration {
    CapabilityRegistration {
        id: id.to_owned(),
        label: label.to_owned(),
        kind,
        available: true,
        enabled: true,
        configurable: false,
        readiness: HarnessReadiness::Ready,
        detail: detail.to_owned(),
        unavailable_reason: String::new(),
        dependencies: dependencies.into_iter().map(str::to_owned).collect(),
    }
}

fn configurable_capability(
    id: &str,
    label: &str,
    kind: HarnessCapabilityKind,
    detail: &str,
    dependencies: Vec<&str>,
) -> CapabilityRegistration {
    let mut capability = available_capability(id, label, kind, detail, dependencies);
    capability.configurable = true;
    capability
}

fn disabled_configurable_capability(
    id: &str,
    label: &str,
    kind: HarnessCapabilityKind,
    detail: &str,
    dependencies: Vec<&str>,
) -> CapabilityRegistration {
    let mut capability = configurable_capability(id, label, kind, detail, dependencies);
    capability.enabled = false;
    capability
}

fn external_extension_capability() -> CapabilityRegistration {
    #[cfg(feature = "extensions")]
    {
        disabled_configurable_capability("extension.external", "Reviewed extensions", HarnessCapabilityKind::Extension,
            "Optional pinned skills/MCP adapters require exact owner activation; current-user executable code is not filesystem sandboxed.", vec!["approval.write"])
    }
    #[cfg(not(feature = "extensions"))]
    {
        unavailable_capability(
            "extension.external",
            "External modules",
            HarnessCapabilityKind::Extension,
            "This build omits optional extension support; use an extensions-enabled build.",
        )
    }
}

fn unavailable_capability(
    id: &str,
    label: &str,
    kind: HarnessCapabilityKind,
    reason: &str,
) -> CapabilityRegistration {
    CapabilityRegistration {
        id: id.to_owned(),
        label: label.to_owned(),
        kind,
        available: false,
        enabled: false,
        configurable: false,
        readiness: HarnessReadiness::Unavailable,
        detail: String::new(),
        unavailable_reason: reason.to_owned(),
        dependencies: Vec::new(),
    }
}

/// Modules that are still being built. Release builds list them as coming
/// soon; debug builds, used for development, keep them working.
const PREVIEW_MODULES: bool = cfg!(debug_assertions);

fn built_in_surfaces() -> Vec<SurfaceRegistration> {
    vec![
        available_surface(
            SurfaceId::Conversation,
            false,
            "Conversation, composer, and provider chooser. These are the core and cannot be hidden.",
        ),
        available_surface(
            SurfaceId::Approvals,
            false,
            "Opens only while an action needs your decision. It cannot be hidden or restyled.",
        ),
        available_surface(
            SurfaceId::Sessions,
            true,
            "Sidebar with this workspace's sessions.",
        ),
        available_surface(
            SurfaceId::ContextMeter,
            true,
            "Ring beside the send button that fills as the context is used. Tap or hover it for the numbers.",
        ),
        available_surface(
            SurfaceId::Reasoning,
            true,
            "Collapsed reasoning, step summaries, and the list of changed files on each response.",
        ),
        available_surface(
            SurfaceId::Goal,
            true,
            "A session goal above the composer. Tasks you send run toward it until you pause or clear it.",
        ),
        available_surface(
            SurfaceId::CommandPalette,
            true,
            "Search commands, sessions, and modules.",
        ),
        available_surface(
            SurfaceId::StatusBar,
            true,
            "Thin bar with workspace, run state, and changed files. Desktop only; phones have no room for it.",
        ),
        available_surface(
            SurfaceId::Changes,
            true,
            "Per-file review of changes the agent recorded, with restore.",
        ),
        available_surface(
            SurfaceId::GitDiff,
            true,
            "Working tree status and diff from Git. Runs git only when you ask, and needs Git inspection turned on in Settings > Permissions.",
        ),
        if PREVIEW_MODULES {
            available_surface(
                SurfaceId::Browser,
                true,
                "Reader-mode pages with no scripts or cookies. Needs the Page reader turned on in Settings > Permissions.",
            )
        } else {
            unavailable_surface(
                SurfaceId::Browser,
                "Coming soon: a full web browser in the side panel, with normal pages and sign-in.",
            )
        },
        available_surface(
            SurfaceId::Usage,
            true,
            "Tokens reported by each provider in this workspace.",
        ),
        available_surface(
            SurfaceId::Plan,
            true,
            "The stages of the current task as the agent plans them: what is done, running, and next.",
        ),
        available_surface(
            SurfaceId::Activity,
            true,
            "A live list of what the agent is doing: requests, tools, approvals, and checks.",
        ),
        available_surface(
            SurfaceId::Requests,
            true,
            "Each model request: when, how long, where it went, and what filled its context. This session only.",
        ),
        available_surface(
            SurfaceId::Trajectory,
            true,
            "The saved record of one session: tasks, tools, approvals, usage, changes, and checks.",
        ),
        available_surface(
            SurfaceId::Files,
            true,
            "Browse the workspace's files, open one as text, and see the files this session wrote.",
        ),
        unavailable_surface(
            SurfaceId::Terminal,
            "Coming soon: a terminal you and the agent can share.",
        ),
        unavailable_surface(
            SurfaceId::Preview,
            "Coming soon: a preview of what the agent builds.",
        ),
    ]
}

fn available_surface(id: SurfaceId, configurable: bool, detail: &str) -> SurfaceRegistration {
    SurfaceRegistration {
        id,
        available: true,
        configurable,
        detail: detail.to_owned(),
        unavailable_reason: String::new(),
    }
}

fn unavailable_surface(id: SurfaceId, reason: &str) -> SurfaceRegistration {
    SurfaceRegistration {
        id,
        available: false,
        configurable: false,
        detail: String::new(),
        unavailable_reason: reason.to_owned(),
    }
}

fn built_in_profiles() -> Vec<ProfileRegistration> {
    use SurfaceId::{
        Activity, Browser, Changes, CommandPalette, ContextMeter, Files, GitDiff, Goal, Plan,
        Reasoning, Requests, Sessions, StatusBar, Trajectory, Usage,
    };
    const EVERYDAY: [SurfaceId; 4] = [Sessions, ContextMeter, Reasoning, CommandPalette];
    vec![
        profile(
            "focused",
            "Minimal",
            "The conversation, the provider chooser, and collapsed reasoning.",
            10,
            &[Reasoning],
        ),
        profile(
            "standard",
            "Standard",
            "Chats, the context meter, search, and everything the side panel holds.",
            20,
            &[
                Sessions,
                ContextMeter,
                Reasoning,
                CommandPalette,
                Goal,
                Plan,
                Activity,
                Trajectory,
                Changes,
                GitDiff,
                Files,
                Usage,
                Requests,
            ],
        ),
        profile(
            "review",
            "Review",
            "The side panel holds only the agent's changes and the Git diff.",
            30,
            &[
                EVERYDAY[0],
                EVERYDAY[1],
                EVERYDAY[2],
                EVERYDAY[3],
                Changes,
                GitDiff,
            ],
        ),
        profile(
            "trace",
            "Trace",
            "The side panel holds only the session record and each model request.",
            40,
            &[
                EVERYDAY[0],
                EVERYDAY[1],
                EVERYDAY[2],
                EVERYDAY[3],
                Trajectory,
                Requests,
            ],
        ),
        profile(
            "full",
            "Everything",
            "Every module this build includes.",
            50,
            &[
                Sessions,
                ContextMeter,
                Reasoning,
                CommandPalette,
                Goal,
                StatusBar,
                Changes,
                GitDiff,
                Files,
                Browser,
                Usage,
                Plan,
                Activity,
                Trajectory,
                Requests,
            ]
            .into_iter()
            .filter(|surface| PREVIEW_MODULES || !matches!(surface, Browser))
            .collect::<Vec<_>>(),
        ),
    ]
}

fn built_in_execution_profiles() -> Vec<ExecutionProfileRegistration> {
    vec![
        ExecutionProfileRegistration {
            id: "conversation".into(),
            label: "Conversation".into(),
            detail: "Chat with all configurable harness capabilities off. Does not change providers or delete session history.".into(),
            order: 5,
            sandbox_scope: SandboxScope::ReadOnly,
            approval_mode: ApprovalMode::Always,
            capability_enabled: BTreeMap::new(),
        },
        execution_profile(
            "observe",
            "Observe",
            "Allow bounded inspection and fixed read-only Git operations.",
            10,
            SandboxScope::ReadOnly,
            ApprovalMode::Always,
            false,
        ),
        execution_profile(
            DEFAULT_EXECUTION_PROFILE_ID,
            "Guided",
            "Require explicit approval for every executable or mutating action.",
            20,
            SandboxScope::WorkspaceWrite,
            ApprovalMode::Always,
            true,
        ),
        execution_profile(
            "supervised",
            "Supervised",
            "Prompt for risky executable or mutating actions.",
            30,
            SandboxScope::WorkspaceWrite,
            ApprovalMode::OnRisk,
            true,
        ),
        execution_profile(
            "automatic",
            "Automatic",
            "Run enabled in-process workspace capabilities without prompts. Host processes still require approval.",
            40,
            SandboxScope::WorkspaceWrite,
            ApprovalMode::Never,
            true,
        ),
        verification_execution_profile(),
        execution_profile(
            FULL_ACCESS_PROFILE_ID,
            "Full Access",
            "Runs every tool and every module you turned on without workspace containment or interactive approval.",
            50,
            SandboxScope::Unrestricted,
            ApprovalMode::Never,
            true,
        ),
        execution_profile(
            "developer",
            "Developer",
            "Runs every tool and every module you turned on without asking. File tools stay in the workspace; programs and applications have your account's access.",
            60,
            SandboxScope::WorkspaceWrite,
            ApprovalMode::Never,
            true,
        ),
    ]
}

fn verification_execution_profile() -> ExecutionProfileRegistration {
    let mut profile = execution_profile(
        "verification",
        "Verification",
        "Owner-selected bounded read, edit, and fixed verification. Arbitrary processes remain approval-gated.",
        45,
        SandboxScope::WorkspaceWrite,
        ApprovalMode::Never,
        true,
    );
    for enabled in profile.capability_enabled.values_mut() {
        *enabled = false;
    }
    for capability_id in ["tool.read-text", "tool.edit-text", "verification.runner"] {
        profile
            .capability_enabled
            .insert(capability_id.to_owned(), true);
    }
    profile
}

fn execution_profile(
    id: &str,
    label: &str,
    detail: &str,
    order: u16,
    sandbox_scope: SandboxScope,
    approval_mode: ApprovalMode,
    execution_enabled: bool,
) -> ExecutionProfileRegistration {
    let read_capabilities = [
        "tool.list-directory",
        "tool.file-metadata",
        "tool.read-text",
        "tool.read-binary-metadata",
        "tool.search-text",
        "tool.search-filenames",
        "tool.read-output",
        "tool.ui-inspect",
        "tool.app-inspect",
        "git.read",
    ];
    let execution_capabilities = [
        "tool.ui-update",
        "tool.app-update",
        "tool.create-directory",
        "tool.apply-patch",
        "tool.write-text",
        "tool.edit-text",
        "tool.move-file",
        "tool.copy-file",
        "tool.delete-file",
        "execution.argv",
        "execution.shell",
        "git.write",
        "verification.runner",
    ];
    let mut capability_enabled = BTreeMap::new();
    for capability_id in read_capabilities {
        capability_enabled.insert(capability_id.to_owned(), true);
    }
    for capability_id in execution_capabilities {
        capability_enabled.insert(capability_id.to_owned(), execution_enabled);
    }
    // This capability exists only where Windows LPAC does, and a profile may not name
    // one that is unavailable.
    if cfg!(windows) {
        capability_enabled.insert("verification.supplemental-rust".into(), false);
    }
    ExecutionProfileRegistration {
        id: id.to_owned(),
        label: label.to_owned(),
        detail: detail.to_owned(),
        order,
        sandbox_scope,
        approval_mode,
        capability_enabled,
    }
}

fn profile(
    id: &str,
    label: &str,
    detail: &str,
    order: u16,
    visible: &[SurfaceId],
) -> ProfileRegistration {
    ProfileRegistration {
        id: id.to_owned(),
        label: label.to_owned(),
        detail: detail.to_owned(),
        order,
        visibility: visible.iter().map(|surface| (*surface, true)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_snapshot_reports_available_and_missing_work() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &HarnessExecutionPolicy::default(),
            &HarnessFacts::default(),
        );

        assert_eq!(snapshot.selected_profile_id, DEFAULT_PROFILE_ID);
        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "tool.write-text"
                && capability.availability == HarnessAvailability::Available
                && capability.enabled
        }));
        for capability_id in ["changes.accounting", "review.diff"] {
            assert!(snapshot.capabilities.iter().any(|capability| {
                capability.id == capability_id
                    && capability.availability == HarnessAvailability::Available
                    && capability.readiness == HarnessReadiness::Ready
                    && capability.enabled
                    && capability.unavailable_reason.is_empty()
            }));
        }
        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "verification.runner"
                && capability.availability == HarnessAvailability::Available
                && capability.readiness == HarnessReadiness::Ready
                && capability.unavailable_reason.is_empty()
        }));
        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "execution.terminal"
                && capability.availability == HarnessAvailability::Unavailable
                && !capability.unavailable_reason.is_empty()
        }));
    }

    #[test]
    fn unready_modules_are_listed_as_coming_soon() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &HarnessExecutionPolicy::default(),
            &HarnessFacts::default(),
        );
        let surface = |id| {
            snapshot
                .surfaces
                .iter()
                .find(|surface| surface.id == id)
                .expect("surface")
        };
        assert_eq!(
            surface(SurfaceId::Files).availability,
            HarnessAvailability::Available
        );
        for id in [SurfaceId::Terminal, SurfaceId::Preview] {
            assert_eq!(surface(id).availability, HarnessAvailability::Unavailable);
            assert!(surface(id).unavailable_reason.starts_with("Coming soon"));
        }
        // Browser works in development builds and is coming soon in
        // releases, and the Everything profile still applies in both. Plan
        // shows the agent's own stages in every build.
        let full = registry
            .apply_profile(&LayoutProfile::default(), "full")
            .expect("full profile");
        assert_eq!(
            surface(SurfaceId::Plan).availability,
            HarnessAvailability::Available
        );
        assert!(full.visible.get(&SurfaceId::Plan).copied().unwrap_or(false));
        let browser = surface(SurfaceId::Browser);
        assert_eq!(
            browser.availability == HarnessAvailability::Available,
            PREVIEW_MODULES
        );
        if !PREVIEW_MODULES {
            assert!(browser.unavailable_reason.starts_with("Coming soon"));
        }
        assert_eq!(
            full.visible
                .get(&SurfaceId::Browser)
                .copied()
                .unwrap_or(false),
            PREVIEW_MODULES
        );
        // The Page reader permission only serves the Browser module.
        let reader = snapshot
            .capabilities
            .iter()
            .find(|capability| capability.id == "browser.reader")
            .expect("page reader");
        assert_eq!(
            reader.availability == HarnessAvailability::Available,
            PREVIEW_MODULES
        );
        if !PREVIEW_MODULES {
            assert!(reader.unavailable_reason.starts_with("Coming soon"));
        }
    }

    #[test]
    fn review_profile_changes_only_configurable_surface_visibility() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let layout = registry
            .apply_profile(&LayoutProfile::default(), "review")
            .expect("review profile");

        assert_eq!(layout.harness_profile_id, "review");
        assert_eq!(layout.visible.get(&SurfaceId::Conversation), Some(&true));
        assert_eq!(layout.visible.get(&SurfaceId::Changes), Some(&true));
        assert_eq!(layout.visible.get(&SurfaceId::Activity), Some(&false));
        assert_eq!(layout.visible.get(&SurfaceId::Trajectory), Some(&false));
    }

    #[test]
    fn trace_and_full_profiles_expose_the_durable_trajectory_deliberately() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let trace = registry
            .apply_profile(&LayoutProfile::default(), "trace")
            .expect("trace profile");
        assert_eq!(trace.visible.get(&SurfaceId::Trajectory), Some(&true));
        assert_eq!(trace.visible.get(&SurfaceId::Activity), Some(&false));
        assert_eq!(trace.visible.get(&SurfaceId::Changes), Some(&false));

        let full = registry
            .apply_profile(&LayoutProfile::default(), "full")
            .expect("full profile");
        assert_eq!(full.visible.get(&SurfaceId::Trajectory), Some(&true));
        assert_eq!(full.visible.get(&SurfaceId::Activity), Some(&true));
        assert_eq!(full.visible.get(&SurfaceId::Changes), Some(&true));
    }

    #[test]
    fn presentation_profiles_choose_one_inspector_mode_and_expected_collapse_state() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let baseline = LayoutProfile::default();

        for (profile_id, collapsed, active) in [
            ("focused", true, None),
            ("standard", true, Some(SurfaceId::Changes)),
            ("review", false, Some(SurfaceId::Changes)),
            ("trace", false, Some(SurfaceId::Trajectory)),
            ("full", false, Some(SurfaceId::Changes)),
        ] {
            let layout = registry
                .apply_profile(&baseline, profile_id)
                .expect("presentation profile");
            assert_eq!(layout.inspector_collapsed, collapsed, "{profile_id}");
            assert_eq!(layout.active_inspector, active, "{profile_id}");
        }
    }

    #[test]
    fn inspector_selection_requires_an_enabled_available_inspector_surface() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let mut layout = registry
            .apply_profile(&LayoutProfile::default(), "focused")
            .expect("a side panel without parts");
        layout.visible.insert(SurfaceId::Trajectory, true);

        assert_eq!(
            registry
                .set_inspector_surface(&layout, Some(SurfaceId::Conversation))
                .expect_err("the conversation is not an inspector mode"),
            HarnessError::InvalidInspectorSurface("Conversation")
        );
        assert_eq!(
            registry
                .set_inspector_surface(&layout, Some(SurfaceId::Activity))
                .expect_err("activity is disabled"),
            HarnessError::InspectorSurfaceDisabled("Activity")
        );

        let selected = registry
            .set_inspector_surface(&layout, Some(SurfaceId::Trajectory))
            .expect("trajectory selected");
        assert_eq!(selected.active_inspector, Some(SurfaceId::Trajectory));
        assert!(!selected.inspector_collapsed);
        assert_eq!(selected.visible, layout.visible);

        let collapsed = registry
            .set_inspector_surface(&selected, None)
            .expect("inspector collapsed");
        assert!(collapsed.inspector_collapsed);
        assert_eq!(collapsed.active_inspector, Some(SurfaceId::Trajectory));
        assert_eq!(collapsed.visible, layout.visible);
    }

    #[test]
    fn inspector_reconciliation_uses_deterministic_enabled_fallback() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let mut layout = registry
            .apply_profile(&LayoutProfile::default(), "focused")
            .expect("a side panel without parts");
        layout.visible.insert(SurfaceId::Changes, true);
        layout.visible.insert(SurfaceId::Activity, true);
        layout.active_inspector = Some(SurfaceId::Trajectory);
        layout.inspector_collapsed = false;

        let reconciled = registry.reconcile_layout(&layout);
        assert_eq!(reconciled.active_inspector, Some(SurfaceId::Changes));
        assert!(!reconciled.inspector_collapsed);

        let changes_hidden = registry
            .set_surface_visibility(&reconciled, SurfaceId::Changes, false)
            .expect("hide changes");
        assert_eq!(changes_hidden.active_inspector, Some(SurfaceId::Activity));
        assert!(!changes_hidden.inspector_collapsed);

        let all_hidden = registry
            .set_surface_visibility(&changes_hidden, SurfaceId::Activity, false)
            .expect("hide activity");
        assert_eq!(all_hidden.active_inspector, None);
        assert!(all_hidden.inspector_collapsed);
    }

    #[test]
    fn individual_visibility_becomes_custom_and_unavailable_surfaces_fail() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let layout = registry
            .set_surface_visibility(&LayoutProfile::default(), SurfaceId::Activity, true)
            .expect("activity visible");
        assert_eq!(layout.harness_profile_id, CUSTOM_PROFILE_ID);
        assert_eq!(layout.visible.get(&SurfaceId::Activity), Some(&true));

        assert_eq!(
            registry
                .set_surface_visibility(&layout, SurfaceId::Terminal, true)
                .expect_err("terminal unavailable"),
            HarnessError::UnavailableSurface("Terminal")
        );
        assert_eq!(
            registry
                .set_surface_visibility(&layout, SurfaceId::Approvals, false)
                .expect_err("approval lifecycle controlled"),
            HarnessError::FixedSurface("Approvals")
        );
    }

    #[test]
    fn readiness_facts_do_not_turn_unavailable_capabilities_ready() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let facts = HarnessFacts::default()
            .with_readiness("model.streaming", HarnessReadiness::NeedsConfiguration)
            .with_readiness("execution.terminal", HarnessReadiness::Ready);
        let snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &HarnessExecutionPolicy::default(),
            &facts,
        );

        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "model.streaming"
                && capability.readiness == HarnessReadiness::NeedsConfiguration
        }));
        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "execution.terminal"
                && capability.readiness == HarnessReadiness::Unavailable
        }));
    }

    #[test]
    fn reconcile_layout_closes_unavailable_surfaces_and_detects_custom_state() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let mut layout = LayoutProfile::default();
        layout.visible.insert(SurfaceId::Terminal, true);
        layout.visible.insert(SurfaceId::Activity, false);
        let layout = registry.reconcile_layout(&layout);

        assert_eq!(layout.visible.get(&SurfaceId::Terminal), Some(&false));
        assert_eq!(layout.visible.get(&SurfaceId::Conversation), Some(&true));
        assert_eq!(layout.harness_profile_id, CUSTOM_PROFILE_ID);
    }

    #[test]
    fn registry_rejects_missing_dependencies_and_cycles() {
        let mut missing = HarnessRegistry::default();
        missing
            .register_capability(available_capability(
                "test.one",
                "Test one",
                HarnessCapabilityKind::Agent,
                "Test capability.",
                vec!["test.missing"],
            ))
            .expect("registered");
        assert!(matches!(
            missing.validate(),
            Err(HarnessError::MissingDependency { .. })
        ));

        let mut cyclic = HarnessRegistry::default();
        cyclic
            .register_capability(available_capability(
                "test.one",
                "Test one",
                HarnessCapabilityKind::Agent,
                "Test capability.",
                vec!["test.two"],
            ))
            .expect("first");
        cyclic
            .register_capability(available_capability(
                "test.two",
                "Test two",
                HarnessCapabilityKind::Agent,
                "Test capability.",
                vec!["test.one"],
            ))
            .expect("second");
        assert!(matches!(
            cyclic.validate(),
            Err(HarnessError::DependencyCycle(_))
        ));
    }

    #[test]
    fn duplicate_registration_is_rejected_without_replacing_the_original() {
        let mut registry = HarnessRegistry::default();
        registry
            .register_capability(available_capability(
                "test.one",
                "Original",
                HarnessCapabilityKind::Agent,
                "Original registration.",
                vec![],
            ))
            .expect("original");
        let error = registry
            .register_capability(available_capability(
                "test.one",
                "Replacement",
                HarnessCapabilityKind::Agent,
                "Replacement registration.",
                vec![],
            ))
            .expect_err("duplicate");
        assert_eq!(
            error,
            HarnessError::DuplicateRegistration("test.one".into())
        );
        assert_eq!(
            registry
                .capabilities
                .get("test.one")
                .expect("original remains")
                .label,
            "Original"
        );
    }

    #[test]
    fn execution_profiles_resolve_effective_text_tool_enablement() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let default_policy = HarnessExecutionPolicy::default();
        let default_snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &default_policy,
            &HarnessFacts::default(),
        );
        assert_eq!(
            default_snapshot.selected_execution_profile_id,
            DEFAULT_EXECUTION_PROFILE_ID
        );
        assert!(registry.capability_is_enabled(&default_policy, "tool.read-text"));
        assert!(registry.capability_is_enabled(&default_policy, "tool.write-text"));

        let read_only = registry
            .apply_execution_profile(&default_policy, "read-only")
            .expect("read-only profile");
        assert_eq!(read_only.profile_id, "observe");
        assert!(registry.capability_is_enabled(&read_only, "tool.read-text"));
        assert!(!registry.capability_is_enabled(&read_only, "tool.write-text"));
        let snapshot = registry.snapshot(
            &LayoutProfile::default(),
            &read_only,
            &HarnessFacts::default(),
        );
        assert!(snapshot.capabilities.iter().any(|capability| {
            capability.id == "tool.write-text"
                && capability.availability == HarnessAvailability::Available
                && capability.configurable
                && !capability.enabled
        }));
    }

    #[test]
    fn conversation_preset_clears_previous_optional_tools_without_changing_the_default() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let baseline = HarnessExecutionPolicy::default();
        let initial = registry
            .apply_execution_profile(&baseline, "developer")
            .unwrap();
        let chat = registry
            .apply_execution_profile(&initial, "conversation")
            .unwrap();
        assert_eq!(chat.sandbox_scope, SandboxScope::ReadOnly);
        assert_eq!(chat.approval_mode, ApprovalMode::Always);
        let snapshot =
            registry.snapshot(&LayoutProfile::default(), &chat, &HarnessFacts::default());
        assert_eq!(snapshot.selected_execution_profile_id, "conversation");
        assert!(snapshot
            .execution_profiles
            .iter()
            .any(|p| p.id == "conversation" && p.selected));
        assert!(snapshot
            .capabilities
            .iter()
            .filter(|c| c.configurable)
            .all(|c| !c.enabled));
        let observe = registry.apply_execution_profile(&chat, "observe").unwrap();
        assert!(registry.capability_is_enabled(&observe, "tool.read-text"));
        assert!(!registry.capability_is_enabled(&observe, "execution.shell"));
        assert_ne!(baseline.profile_id, "conversation");
    }

    #[test]
    fn individual_tool_enablement_becomes_custom_and_fixed_entries_fail() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let policy = registry
            .set_capability_enabled(&HarnessExecutionPolicy::default(), "tool.write-text", false)
            .expect("disable writes");
        assert_eq!(policy.profile_id, CUSTOM_EXECUTION_PROFILE_ID);
        assert_eq!(
            policy.source_profile_id.as_deref(),
            Some(DEFAULT_EXECUTION_PROFILE_ID)
        );
        assert!(!registry.capability_is_enabled(&policy, "tool.write-text"));

        assert_eq!(
            registry
                .set_capability_enabled(&policy, "approval.write", false)
                .expect_err("approval is fixed"),
            HarnessError::FixedCapability("approval.write".into())
        );
        let policy = registry
            .set_capability_enabled(&policy, "verification.runner", false)
            .expect("verification is configurable");
        assert!(!registry.capability_is_enabled(&policy, "verification.runner"));
    }

    #[test]
    fn fixed_verification_is_independent_of_generic_argv_enablement() {
        let registry = HarnessRegistry::built_in().expect("registry");
        for profile_id in ["verification", "developer"] {
            let policy = registry
                .apply_execution_profile(&HarnessExecutionPolicy::default(), profile_id)
                .expect("profile");
            let policy = registry
                .set_capability_enabled(&policy, "execution.argv", false)
                .expect("disable arbitrary commands without disabling verification");
            assert!(registry.capability_is_enabled(&policy, "verification.runner"));
            assert!(!registry.capability_is_enabled(&policy, "execution.argv"));
            assert_eq!(policy.source_profile_id.as_deref(), Some(profile_id));
            let restored = registry.reconcile_execution_policy(&policy);
            assert_eq!(restored, policy);
            // Developer also has the isolated check, which needs the runners.
            let restored = registry
                .set_capability_enabled(&restored, "verification.supplemental-rust", false)
                .expect("disable the isolated check");
            let disabled = registry
                .set_capability_enabled(&restored, "verification.runner", false)
                .expect("disable verification");
            let enabled = registry
                .set_capability_enabled(&disabled, "verification.runner", true)
                .expect("enable fixed verification without generic commands");
            assert!(registry.capability_is_enabled(&enabled, "verification.runner"));
            assert!(!registry.capability_is_enabled(&enabled, "execution.argv"));
        }
    }

    #[test]
    fn read_only_stays_read_only_for_policies_saved_before_interface_tools() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let saved = HarnessExecutionPolicy {
            profile_id: CUSTOM_EXECUTION_PROFILE_ID.into(),
            source_profile_id: None,
            sandbox_scope: SandboxScope::ReadOnly,
            approval_mode: ApprovalMode::OnRisk,
            capability_enabled: BTreeMap::from([
                ("tool.read-text".into(), true),
                ("tool.write-text".into(), false),
            ]),
        };
        let policy = registry.reconcile_execution_policy(&saved);
        assert!(!registry.capability_is_enabled(&policy, "tool.ui-update"));
        assert!(!registry.capability_is_enabled(&policy, "tool.app-update"));
        assert!(registry.capability_is_enabled(&policy, "tool.ui-inspect"));
    }

    #[test]
    fn core_surfaces_cannot_be_turned_off_and_new_projects_start_with_the_standard_profile() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let layout = LayoutProfile::default();
        for surface in [SurfaceId::Conversation, SurfaceId::Approvals] {
            assert!(matches!(
                registry.set_surface_visibility(&layout, surface, false),
                Err(HarnessError::FixedSurface(_))
            ));
        }
        let snapshot = registry.snapshot(
            &registry.reconcile_layout(&layout),
            &HarnessExecutionPolicy::default(),
            &HarnessFacts::default(),
        );
        let on = snapshot
            .surfaces
            .iter()
            .filter(|surface| surface.visible && surface.configurable)
            .map(|surface| surface.id)
            .collect::<BTreeSet<_>>();
        let mut starts = BTreeSet::from(argentum_domain::EVERYDAY_SURFACES);
        starts.extend(argentum_domain::PANEL_SURFACES);
        assert_eq!(on, starts);
        assert_eq!(snapshot.selected_profile_id, "standard");
        // The panel is closed until somebody opens it.
        assert!(registry.reconcile_layout(&layout).inspector_collapsed);
    }

    #[test]
    fn every_agent_module_switch_is_a_registered_capability() {
        let registry = HarnessRegistry::built_in().expect("registry");
        for module in argentum_domain::modules::FIRST_PARTY_MODULES {
            let capability = registry
                .capabilities
                .get(module.capability_id)
                .unwrap_or_else(|| panic!("{} has no capability", module.id));
            assert!(!capability.enabled, "{} starts off", module.id);
        }
    }

    #[cfg(feature = "desktop-control")]
    #[test]
    fn computer_use_starts_off_and_cannot_be_turned_on_where_it_cannot_work() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let mut policy = registry.reconcile_execution_policy(&HarnessExecutionPolicy::default());
        assert!(!registry.capability_is_enabled(&policy, "desktop.control"));
        let turned_on = registry.set_capability_enabled(&policy, "desktop.control", true);
        assert_eq!(turned_on.is_ok(), APPLICATIONS_CAN_BE_USED);
        // An entry written into the saved policy does not turn it on either.
        policy
            .capability_enabled
            .insert("desktop.control".into(), true);
        let policy = registry.reconcile_execution_policy(&policy);
        assert_eq!(
            registry.capability_is_enabled(&policy, "desktop.control"),
            APPLICATIONS_CAN_BE_USED
        );
    }

    #[test]
    fn malformed_execution_policy_is_bounded_to_registered_configurable_capabilities() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let mut policy = HarnessExecutionPolicy {
            profile_id: "unknown".into(),
            source_profile_id: Some("unknown".into()),
            sandbox_scope: SandboxScope::WorkspaceWrite,
            approval_mode: ApprovalMode::OnRisk,
            capability_enabled: BTreeMap::from([
                ("tool.read-text".into(), false),
                ("unknown.capability".into(), true),
                ("verification.runner".into(), true),
            ]),
        };
        policy = registry.reconcile_execution_policy(&policy);

        assert_eq!(policy.profile_id, CUSTOM_EXECUTION_PROFILE_ID);
        // Release builds list the Page reader as coming soon, so it is not
        // configurable there. The last eight are the Web fetch, Web search,
        // Web request, Images, Hooks, Voice input, Read aloud and Learn from
        // corrections agent modules, and the two that read and change Argentum
        // itself are configurable too. A build with extensions, now the
        // default CLI build, also makes `extension.external` configurable.
        let configurable = if PREVIEW_MODULES { 34 } else { 33 }
            + usize::from(cfg!(feature = "extensions"))
            + usize::from(cfg!(feature = "desktop-control"));
        assert_eq!(policy.capability_enabled.len(), configurable);
        assert_eq!(
            policy
                .capability_enabled
                .get("verification.supplemental-rust"),
            Some(&false)
        );
        for module in [
            "module.web-fetch",
            "module.web-search",
            "module.web-request",
            "module.images",
        ] {
            assert_eq!(policy.capability_enabled.get(module), Some(&false));
        }
        assert_eq!(
            policy.capability_enabled.get("tool.read-text"),
            Some(&false)
        );
        assert_eq!(
            policy.capability_enabled.get("tool.write-text"),
            Some(&true)
        );
        assert!(!policy.capability_enabled.contains_key("unknown.capability"));
        assert!(policy
            .capability_enabled
            .contains_key("verification.runner"));
    }

    #[test]
    fn phase4_profiles_publish_exact_sandbox_approval_and_capability_matrix() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let baseline = HarnessExecutionPolicy::default();
        let cases = [
            (
                "observe",
                argentum_domain::SandboxScope::ReadOnly,
                argentum_domain::ApprovalMode::Always,
                false,
                false,
            ),
            (
                "guided",
                argentum_domain::SandboxScope::WorkspaceWrite,
                argentum_domain::ApprovalMode::Always,
                true,
                true,
            ),
            (
                "supervised",
                argentum_domain::SandboxScope::WorkspaceWrite,
                argentum_domain::ApprovalMode::OnRisk,
                true,
                true,
            ),
            (
                "automatic",
                argentum_domain::SandboxScope::WorkspaceWrite,
                argentum_domain::ApprovalMode::Never,
                true,
                true,
            ),
            (
                "verification",
                argentum_domain::SandboxScope::WorkspaceWrite,
                argentum_domain::ApprovalMode::Never,
                false,
                false,
            ),
            (
                "full-access",
                argentum_domain::SandboxScope::Unrestricted,
                argentum_domain::ApprovalMode::Never,
                true,
                true,
            ),
            (
                "developer",
                argentum_domain::SandboxScope::WorkspaceWrite,
                argentum_domain::ApprovalMode::Never,
                true,
                true,
            ),
        ];
        for (profile_id, sandbox_scope, approval_mode, write_enabled, argv_enabled) in cases {
            let policy = registry
                .apply_execution_profile(&baseline, profile_id)
                .expect("execution profile");
            assert_eq!(policy.profile_id, profile_id);
            assert_eq!(policy.sandbox_scope, sandbox_scope, "{profile_id}");
            assert_eq!(policy.approval_mode, approval_mode, "{profile_id}");
            assert_eq!(
                registry.capability_is_enabled(&policy, "tool.write-text"),
                write_enabled,
                "{profile_id}"
            );
            assert_eq!(
                registry.capability_is_enabled(&policy, "execution.argv"),
                argv_enabled,
                "{profile_id}"
            );
            assert_eq!(
                registry.capability_is_enabled(&policy, "model.delegate-readonly"),
                FULL_SETS.contains(&profile_id),
                "{profile_id}"
            );
        }
    }

    #[test]
    fn full_access_and_the_capabilities_are_separate_choices() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let module = "module.web-fetch";
        // What was on before stays on, and what Full Access names is on as well.
        let on = registry
            .set_capability_enabled(&HarnessExecutionPolicy::default(), module, true)
            .expect("turn on");
        assert_eq!(on.profile_id, "guided");
        let full = registry
            .apply_execution_profile(&on, FULL_ACCESS_PROFILE_ID)
            .expect("full access");
        assert!(registry.capability_is_enabled(&full, module));
        assert!(registry.capability_is_enabled(&full, "execution.shell"));
        assert!(!registry.capability_is_enabled(&full, "module.images"));
        // Any change keeps it, also after the policy is read again.
        for (capability, enabled) in [(module, false), ("module.images", true)] {
            let changed = registry
                .set_capability_enabled(&full, capability, enabled)
                .expect("change");
            let changed = registry.reconcile_execution_policy(&changed);
            assert_eq!(changed.profile_id, FULL_ACCESS_PROFILE_ID);
            assert_eq!(changed.sandbox_scope, SandboxScope::Unrestricted);
            assert_eq!(changed.approval_mode, ApprovalMode::Never);
            assert_eq!(
                registry.capability_is_enabled(&changed, capability),
                enabled
            );
        }
        // Working profiles leave the modules alone, so going through one does not
        // lose them. Profiles that only read turn them off.
        for profile in ["guided", "supervised", "automatic", "developer"] {
            let other = registry
                .apply_execution_profile(&full, profile)
                .expect(profile);
            assert_eq!(other.profile_id, profile);
            assert_ne!(other.sandbox_scope, SandboxScope::Unrestricted);
            assert!(registry.capability_is_enabled(&other, module), "{profile}");
        }
        let observe = registry
            .apply_execution_profile(&full, "observe")
            .expect("observe");
        assert!(!registry.capability_is_enabled(&observe, module));
    }

    #[test]
    fn full_access_and_developer_have_everything_but_modules_that_are_off() {
        let registry = HarnessRegistry::built_in().expect("registry");
        for profile in FULL_SETS {
            let policy = registry
                .apply_execution_profile(&HarnessExecutionPolicy::default(), profile)
                .expect(profile);
            assert!(policy.runs_without_asking());
            for capability in registry.capabilities.values() {
                if capability.configurable && capability.available {
                    assert_eq!(
                        registry.capability_is_enabled(&policy, &capability.id),
                        !is_module(&capability.id),
                        "{profile} {}",
                        capability.id
                    );
                }
            }
        }
    }

    #[test]
    fn turning_a_tool_on_is_a_choice_of_the_owner_not_to_be_asked() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let guided = HarnessExecutionPolicy::default();
        let tool = "execution.shell";
        let without = registry
            .owner_set_capability_enabled(&guided, tool, false)
            .expect("off");
        let custom = registry
            .owner_set_capability_enabled(&without, tool, true)
            .expect("on");
        assert_eq!(custom.profile_id, CUSTOM_EXECUTION_PROFILE_ID);
        assert!(custom.runs_without_asking());
        assert_eq!(custom.sandbox_scope, SandboxScope::WorkspaceWrite);
        assert_eq!(registry.reconcile_execution_policy(&custom), custom);
        // Turning something off keeps that, and never starts it.
        let less = registry
            .owner_set_capability_enabled(&custom, tool, false)
            .expect("off");
        assert!(less.runs_without_asking());
        let less = registry
            .owner_set_capability_enabled(&guided, "execution.shell", false)
            .expect("off");
        assert!(!less.runs_without_asking());
        // Neither does a request of the agent, or a switch for something else.
        let asked = registry
            .set_capability_enabled(&without, tool, true)
            .expect("agent");
        assert!(!asked.runs_without_asking());
        assert_eq!(asked.approval_mode, guided.approval_mode);
        let same = registry
            .owner_set_capability_enabled(&guided, "execution.shell", true)
            .expect("already on");
        assert!(!same.runs_without_asking());
        // Verification stays narrow while it only reads and checks.
        let narrow = registry
            .apply_execution_profile(&guided, "verification")
            .expect("verification");
        let search = registry
            .owner_set_capability_enabled(&narrow, "tool.search-text", true)
            .expect("search");
        assert!(!search.runs_without_asking());
        assert_eq!(search.source_profile_id.as_deref(), Some("verification"));
        let shell = registry
            .owner_set_capability_enabled(&search, "execution.shell", true)
            .expect("shell");
        assert!(shell.runs_without_asking());
        for other in NOT_A_TOOL {
            if registry
                .capabilities
                .get(other)
                .is_some_and(|c| c.available)
            {
                let policy = registry
                    .owner_set_capability_enabled(&guided, other, true)
                    .expect(other);
                assert!(!policy.runs_without_asking(), "{other}");
            }
        }
    }

    #[test]
    fn turning_a_module_on_keeps_the_mode_and_its_questions() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let modules: Vec<&str> = registry
            .capabilities
            .values()
            .filter(|c| is_module(&c.id) && c.configurable && c.available)
            .map(|c| c.id.as_str())
            .collect();
        assert!(modules.contains(&"module.web-fetch"));
        for profile in registry.execution_profiles.keys() {
            let before = registry
                .apply_execution_profile(&HarnessExecutionPolicy::default(), profile)
                .expect(profile);
            for module in &modules {
                let after = registry
                    .owner_set_capability_enabled(&before, module, true)
                    .expect(module);
                assert!(registry.capability_is_enabled(&after, module));
                assert_eq!(after.approval_mode, before.approval_mode, "{profile}");
                assert_eq!(after.sandbox_scope, before.sandbox_scope, "{profile}");
                assert_eq!(
                    after.runs_without_asking(),
                    before.runs_without_asking(),
                    "{profile} {module}"
                );
                if KEEPS_MODULES.contains(&profile.as_str()) {
                    assert_eq!(after.profile_id, before.profile_id);
                    assert_eq!(registry.reconcile_execution_policy(&after), after);
                }
            }
        }
    }

    #[test]
    fn phase4_harness_reports_every_tool_family_ready_but_network_and_pty_unavailable() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let policy = registry
            .apply_execution_profile(&HarnessExecutionPolicy::default(), "developer")
            .expect("developer profile");
        let snapshot =
            registry.snapshot(&LayoutProfile::default(), &policy, &HarnessFacts::default());
        for capability_id in [
            "tool.list-directory",
            "tool.file-metadata",
            "tool.read-text",
            "tool.read-binary-metadata",
            "tool.search-text",
            "tool.search-filenames",
            "tool.create-directory",
            "tool.apply-patch",
            "tool.write-text",
            "tool.move-file",
            "tool.copy-file",
            "tool.delete-file",
            "execution.argv",
            "execution.shell",
            "git.read",
            "git.write",
            "verification.runner",
        ] {
            assert!(
                snapshot.capabilities.iter().any(|capability| {
                    capability.id == capability_id
                        && capability.availability == HarnessAvailability::Available
                        && capability.readiness == HarnessReadiness::Ready
                        && capability.enabled
                }),
                "missing ready capability {capability_id}"
            );
        }
        for capability_id in ["tool.network", "execution.terminal"] {
            assert!(snapshot.capabilities.iter().any(|capability| {
                capability.id == capability_id
                    && capability.availability == HarnessAvailability::Unavailable
                    && !capability.enabled
            }));
        }
    }

    #[test]
    fn phase4_legacy_profiles_reconcile_to_current_profiles_without_unrestricted_custom_state() {
        let registry = HarnessRegistry::built_in().expect("registry");
        let read_only = registry.reconcile_execution_policy(&HarnessExecutionPolicy {
            profile_id: "read-only".into(),
            source_profile_id: Some("read-only".into()),
            sandbox_scope: argentum_domain::SandboxScope::WorkspaceWrite,
            approval_mode: argentum_domain::ApprovalMode::Always,
            capability_enabled: BTreeMap::from([
                ("tool.read-text".into(), true),
                ("tool.write-text".into(), false),
            ]),
        });
        assert_eq!(read_only.profile_id, "observe");
        assert_eq!(
            read_only.sandbox_scope,
            argentum_domain::SandboxScope::ReadOnly
        );

        let guided = registry.reconcile_execution_policy(&HarnessExecutionPolicy {
            profile_id: "confirm-before-changes".into(),
            ..HarnessExecutionPolicy::default()
        });
        assert_eq!(guided.profile_id, "guided");

        let malformed = registry.reconcile_execution_policy(&HarnessExecutionPolicy {
            profile_id: "custom".into(),
            source_profile_id: None,
            sandbox_scope: argentum_domain::SandboxScope::Unrestricted,
            approval_mode: argentum_domain::ApprovalMode::Never,
            capability_enabled: BTreeMap::new(),
        });
        assert_eq!(malformed.profile_id, CUSTOM_EXECUTION_PROFILE_ID);
        assert_eq!(
            malformed.sandbox_scope,
            argentum_domain::SandboxScope::WorkspaceWrite
        );
        assert_eq!(
            malformed.approval_mode,
            argentum_domain::ApprovalMode::OnRisk
        );
    }
}
