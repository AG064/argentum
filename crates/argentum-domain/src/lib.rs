// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

mod ui;

pub use ui::*;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

pub mod added;
pub mod app_control;
pub mod attachments;
mod authority;
pub mod claude;
pub mod code;
pub mod context_budget;
pub mod context_summary;
pub mod desktop;
pub mod environment;
pub mod extensions;
pub mod final_result;
pub mod goal_accounting;
pub mod reply_steps;
pub use reply_steps::{REASONING_STEP_BREAK, REASONING_STEP_MARK};
pub use standing::{StandingApproval, StandingKind};
pub mod drafts;
pub mod goal_supervision;
pub mod helpers;
pub mod hooks;
pub mod imports;
pub mod learning;
pub mod memory;
pub mod model_inputs;
pub mod model_names;
pub mod model_tiers;
pub mod module_cards;
pub mod modules;
pub mod process_job_contract;
pub mod questions;
pub mod recap;
pub mod recovery;
pub mod run_budget;
pub mod secret_mask;
pub mod session_work;
mod standing;
pub mod summary_ask;
pub mod supplemental;
pub mod text_contract;
pub mod tool_limits;
pub mod undo;
pub mod usage_refresh;
pub mod usage_settings;
pub mod verification_inputs;
pub mod widgets;
pub mod working_context;
pub mod worktrees;

pub use authority::{
    is_valid_capability_id, AuthorityProjectionError, PlatformAuthoritySnapshot,
    PlatformAuthorityState, PlatformAuthorityTier, PlatformCapabilityProbeSnapshot,
};

pub type ProjectId = Uuid;
pub type SessionId = Uuid;
pub type TaskId = Uuid;
pub type RunId = Uuid;
pub type MessageId = Uuid;
pub type ApprovalId = Uuid;
pub type ToolCallId = Uuid;
pub type GoalId = Uuid;
pub type ChangeSetId = Uuid;
pub type FileChangeId = Uuid;
pub type ChangeOperationId = Uuid;
pub type GrantId = Uuid;
pub type AuditId = Uuid;
pub type VerificationId = Uuid;

/// Continuation in the retained historical change journal, not file authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangePageCursor {
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub stamp: i64,
    pub sequence: i64,
    pub id: Uuid,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePageItem {
    pub id: Uuid,
    pub file_change_id: Option<FileChangeId>,
    pub operation_id: Option<ChangeOperationId>,
    pub path: String,
    pub kind: String,
    pub state: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePage {
    pub run_id: RunId,
    pub items: Vec<ChangePageItem>,
    pub next_cursor: Option<ChangePageCursor>,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Sha256Digest(pub String);

/// Exact local review data, never an approval or a model-facing action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationRunnerReview {
    pub runner: VerificationRunnerId,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub timeout_ms: u64,
    pub output_limit: u64,
    pub definition_sha256: Sha256Digest,
    pub binding: Sha256Digest,
    pub input_scope: goal_supervision::VerificationInputScope,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxScope {
    ReadOnly,
    #[default]
    WorkspaceWrite,
    Unrestricted,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    #[default]
    Always,
    OnRisk,
    OnFailure,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolRisk {
    ReadOnly,
    Mutation,
    Process,
    Shell,
    GitRead,
    GitMutation,
    Verification,
}

impl ToolRisk {
    pub const fn requires_risk_approval(self) -> bool {
        !matches!(self, Self::ReadOnly | Self::GitRead)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchFile {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<Sha256Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GitOperation {
    Status {
        short: bool,
    },
    Diff {
        cached: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    Log {
        max_count: u16,
    },
    Show {
        revision: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    BranchList,
    BranchCreate {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_point: Option<String>,
    },
    BranchSwitch {
        name: String,
    },
    WorktreeList,
    WorktreeCreate {
        path: String,
        branch: String,
        create_branch: bool,
    },
    Add {
        paths: Vec<String>,
    },
    Commit {
        message: String,
    },
    Restore {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
}

impl GitOperation {
    pub const fn risk(&self) -> ToolRisk {
        match self {
            Self::Status { .. }
            | Self::Diff { .. }
            | Self::Log { .. }
            | Self::Show { .. }
            | Self::BranchList
            | Self::WorktreeList => ToolRisk::GitRead,
            Self::BranchCreate { .. }
            | Self::BranchSwitch { .. }
            | Self::WorktreeCreate { .. }
            | Self::Add { .. }
            | Self::Commit { .. }
            | Self::Restore { .. } => ToolRisk::GitMutation,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum VerificationRunnerId {
    CargoFmtCheck,
    CargoCheckLocked,
    CargoTestLocked,
    CargoClippyStrict,
    Project(String),
}

impl Serialize for VerificationRunnerId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.id())
    }
}

impl<'de> Deserialize<'de> for VerificationRunnerId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "cargo-fmt-check" => Ok(Self::CargoFmtCheck),
            "cargo-check-locked" => Ok(Self::CargoCheckLocked),
            "cargo-test-locked" => Ok(Self::CargoTestLocked),
            "cargo-clippy-strict" => Ok(Self::CargoClippyStrict),
            value
                if value
                    .strip_prefix("project:")
                    .is_some_and(|id| !id.is_empty()) =>
            {
                Ok(Self::Project(value[8..].to_owned()))
            }
            _ => Err(serde::de::Error::custom("unknown verification runner ID")),
        }
    }
}

impl std::str::FromStr for VerificationRunnerId {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "cargo-fmt-check" => Ok(Self::CargoFmtCheck),
            "cargo-check-locked" => Ok(Self::CargoCheckLocked),
            "cargo-test-locked" => Ok(Self::CargoTestLocked),
            "cargo-clippy-strict" => Ok(Self::CargoClippyStrict),
            value
                if value
                    .strip_prefix("project:")
                    .is_some_and(|id| !id.is_empty()) =>
            {
                Ok(Self::Project(value[8..].to_owned()))
            }
            _ => Err(()),
        }
    }
}

impl VerificationRunnerId {
    pub fn id(&self) -> String {
        match self {
            Self::CargoFmtCheck => "cargo-fmt-check".into(),
            Self::CargoCheckLocked => "cargo-check-locked".into(),
            Self::CargoTestLocked => "cargo-test-locked".into(),
            Self::CargoClippyStrict => "cargo-clippy-strict".into(),
            Self::Project(id) => format!("project:{id}"),
        }
    }

    pub fn project_id(&self) -> Option<&str> {
        match self {
            Self::Project(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationRunnerInspection {
    pub id: String,
    pub origin: String,
    pub available: bool,
    pub approval_required: bool,
    pub reason: Option<String>,
    pub definition_sha256: Option<Sha256Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_scope: Option<goal_supervision::VerificationInputScope>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextSearchMode {
    #[default]
    Literal,
    Regex,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ToolInput {
    ListDirectory {
        path: String,
        max_entries: u16,
    },
    FileMetadata {
        path: String,
    },
    ReadText {
        path: String,
        #[serde(default)]
        start_byte: Option<u64>,
        #[serde(default)]
        end_byte: Option<u64>,
        #[serde(default)]
        start_line: Option<u64>,
        #[serde(default)]
        line_count: Option<u16>,
        #[serde(default)]
        expected_sha256: Option<Sha256Digest>,
    },
    ReadBinaryMetadata {
        path: String,
    },
    SearchText {
        path: String,
        query: String,
        max_results: u16,
        #[serde(default)]
        mode: TextSearchMode,
        #[serde(default)]
        before_context: u8,
        #[serde(default)]
        after_context: u8,
        /// Index of the first file of this page, in the search's fixed file
        /// order. Zero starts at the beginning; a later page starts at the
        /// `next_file_offset` the previous page reported.
        #[serde(default)]
        file_offset: u64,
    },
    SearchFilenames {
        path: String,
        pattern: String,
        max_results: u16,
    },
    CreateDirectory {
        path: String,
    },
    ApplyPatch {
        files: Vec<PatchFile>,
    },
    WriteText {
        path: String,
        content: String,
    },
    EditText {
        path: String,
        expected_sha256: Sha256Digest,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        old_text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        new_text: Option<String>,
        #[serde(
            default,
            skip_serializing_if = "crate::text_contract::TextNewlineMode::is_exact"
        )]
        newline_mode: crate::text_contract::TextNewlineMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start_line: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        line_count: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replacement_lines: Option<Vec<String>>,
    },
    MoveFile {
        from: String,
        to: String,
    },
    CopyFile {
        from: String,
        to: String,
    },
    DeleteFile {
        path: String,
    },
    ExecuteArgv {
        program: String,
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        timeout_ms: u64,
        #[serde(default)]
        environment: BTreeMap<String, String>,
        /// Same rule as `ExecuteShell`: a process still running at its time
        /// limit keeps running as an owned job, under the same approval.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        background: bool,
    },
    ExecuteShell {
        command: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        timeout_ms: u64,
        #[serde(default)]
        environment: BTreeMap<String, String>,
        /// When true, a command still running at its time limit keeps running
        /// in the background under the same approval, and the result carries a
        /// job handle for the owned poll and cancel tools.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        background: bool,
    },
    Git {
        operation: GitOperation,
    },
    Verify {
        runners: Vec<VerificationRunnerId>,
    },
    StartVerification {
        runner: VerificationRunnerId,
    },
    CheckRust {
        package: String,
        #[serde(default)]
        profile: supplemental::RustCheckProfile,
        test_source: supplemental::RustCheckSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replaces_check_id: Option<Uuid>,
    },
    PollProcessJob {
        job_id: String,
        stdout_cursor: u64,
        stderr_cursor: u64,
        wait_ms: u64,
    },
    CancelProcessJob {
        job_id: String,
    },
    ReadOutput {
        handle: String,
        offset: u64,
        length: u32,
    },
    Extension {
        operation: extensions::ExtensionOperation,
    },
    DesktopListWindows {
        max_windows: u16,
    },
    DesktopInspect {
        window: Box<desktop::DesktopWindowIdentity>,
        max_depth: u8,
        max_elements: u16,
    },
    DesktopInvoke {
        window: Box<desktop::DesktopWindowIdentity>,
        element: Box<desktop::DesktopElementIdentity>,
    },
    DesktopTypeText {
        window: Box<desktop::DesktopWindowIdentity>,
        element: Box<desktop::DesktopElementIdentity>,
        text: String,
        #[serde(default)]
        mode: desktop::DesktopTextMode,
    },
    DesktopPressKeys {
        window: Box<desktop::DesktopWindowIdentity>,
        element: Box<desktop::DesktopElementIdentity>,
        keys: Vec<String>,
    },
    DesktopScreenshot {
        window: Box<desktop::DesktopWindowIdentity>,
    },
    /// The windows that can be used, or what one window shows.
    DesktopLook {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
    },
    /// Several steps in one application, and what changed.
    DesktopRun {
        window: String,
        steps: Vec<desktop::DesktopStep>,
    },
    InspectUi,
    UpdateUi {
        patch: Box<UiPatch>,
    },
    /// What the agent can see and change in Argentum itself.
    InspectApp {
        #[serde(default)]
        sessions: bool,
    },
    UpdateApp {
        patch: Box<app_control::AppPatch>,
    },
    /// A tool offered by an optional agent module. The arguments are the
    /// normal form returned by the module's parser. See `modules.rs`.
    Module {
        tool: String,
        arguments: serde_json::Value,
    },
}

/// A picture attached to a task: a PNG or JPEG file, base64 encoded.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageAttachment {
    /// File name, for display only.
    pub name: String,
    pub data_base64: String,
}

impl std::fmt::Debug for ImageAttachment {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ImageAttachment")
            .field("name", &self.name)
            .field("encoded_bytes", &self.data_base64.len())
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolRequest {
    pub call_id: ToolCallId,
    pub run_id: RunId,
    pub input: ToolInput,
}

pub fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskLifecycle {
    Draft,
    Queued,
    Planning,
    Running,
    WaitingForApproval,
    Reviewing,
    Verifying,
    Complete,
    Paused,
    Interrupted,
    Cancelled,
    Failed,
}

impl TaskLifecycle {
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Complete | Self::Interrupted | Self::Cancelled | Self::Failed
        )
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Draft => "Draft",
            Self::Queued => "Queued",
            Self::Planning => "Planning",
            Self::Running => "Running",
            Self::WaitingForApproval => "Approval needed",
            Self::Reviewing => "Reviewing",
            Self::Verifying => "Verifying",
            Self::Complete => "Completed",
            Self::Paused => "Paused",
            Self::Interrupted => "Interrupted",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Failed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Capability {
    ReadFiles,
    WriteFiles,
    ExecuteCommands,
    ExecuteShell,
    GitRead,
    GitWrite,
    Verify,
    Network,
    ExternalProcess,
    UseExtensions,
    ControlDesktop,
}

impl Capability {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ReadFiles => "Read files",
            Self::WriteFiles => "Write files",
            Self::ExecuteCommands => "Execute commands",
            Self::ExecuteShell => "Execute shell commands",
            Self::GitRead => "Read Git state",
            Self::GitWrite => "Change Git state",
            Self::Verify => "Run verification",
            Self::Network => "Network",
            Self::ExternalProcess => "External process",
            Self::UseExtensions => "Use reviewed extension tools",
            Self::ControlDesktop => "Control the Windows desktop",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SurfaceId {
    Conversation,
    Plan,
    Changes,
    Files,
    Terminal,
    Preview,
    Activity,
    Trajectory,
    Approvals,
    Sessions,
    GitDiff,
    Browser,
    Usage,
    ContextMeter,
    Reasoning,
    Goal,
    StatusBar,
    CommandPalette,
    Requests,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessCapabilityKind {
    Agent,
    Provider,
    Session,
    Tool,
    Security,
    Review,
    Execution,
    Integration,
    Extension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessAvailability {
    Available,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HarnessReadiness {
    Ready,
    NeedsConfiguration,
    NotVerified,
    Blocked,
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessCapabilityState {
    pub id: String,
    pub label: String,
    pub kind: HarnessCapabilityKind,
    pub availability: HarnessAvailability,
    pub readiness: HarnessReadiness,
    pub enabled: bool,
    pub configurable: bool,
    pub detail: String,
    pub unavailable_reason: String,
    pub dependencies: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessSurfaceState {
    pub id: SurfaceId,
    pub label: String,
    pub availability: HarnessAvailability,
    pub visible: bool,
    pub configurable: bool,
    pub detail: String,
    pub unavailable_reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessProfileSummary {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub selected: bool,
    pub selectable: bool,
}

pub const DEFAULT_EXECUTION_PROFILE_ID: &str = "guided";
pub const CUSTOM_EXECUTION_PROFILE_ID: &str = "custom";
pub const DEVELOPER_EXECUTION_PROFILE_ID: &str = "developer";
pub const LEGACY_READ_ONLY_EXECUTION_PROFILE_ID: &str = "read-only";
pub const LEGACY_GUIDED_EXECUTION_PROFILE_ID: &str = "confirm-before-changes";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessExecutionPolicy {
    #[serde(default = "default_execution_profile_id")]
    pub profile_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_profile_id: Option<String>,
    #[serde(default)]
    pub sandbox_scope: SandboxScope,
    #[serde(default)]
    pub approval_mode: ApprovalMode,
    #[serde(default = "default_execution_capabilities")]
    pub capability_enabled: BTreeMap<String, bool>,
}

impl HarnessExecutionPolicy {
    /// The owner chose that enabled tools run without a question: Full Access,
    /// Developer, or a Custom set the owner put together by turning a tool on. A Custom set
    /// that only came from another profile, such as one saved before 0.1.9,
    /// does not count, because nobody chose that for it.
    pub fn runs_without_asking(&self) -> bool {
        self.approval_mode == ApprovalMode::Never
            && match self.sandbox_scope {
                SandboxScope::Unrestricted => true,
                SandboxScope::WorkspaceWrite => {
                    self.profile_id == DEVELOPER_EXECUTION_PROFILE_ID
                        || self.profile_id == CUSTOM_EXECUTION_PROFILE_ID
                            && self.source_profile_id.as_deref()
                                == Some(CUSTOM_EXECUTION_PROFILE_ID)
                }
                SandboxScope::ReadOnly => false,
            }
    }
}

impl Default for HarnessExecutionPolicy {
    fn default() -> Self {
        Self {
            profile_id: default_execution_profile_id(),
            source_profile_id: Some(default_execution_profile_id()),
            sandbox_scope: SandboxScope::WorkspaceWrite,
            approval_mode: ApprovalMode::Always,
            capability_enabled: default_execution_capabilities(),
        }
    }
}

fn default_execution_profile_id() -> String {
    DEFAULT_EXECUTION_PROFILE_ID.to_owned()
}

fn default_execution_capabilities() -> BTreeMap<String, bool> {
    BTreeMap::from([
        ("tool.list-directory".to_owned(), true),
        ("tool.file-metadata".to_owned(), true),
        ("tool.read-text".to_owned(), true),
        ("tool.read-binary-metadata".to_owned(), true),
        ("tool.search-text".to_owned(), true),
        ("tool.search-filenames".to_owned(), true),
        ("tool.create-directory".to_owned(), true),
        ("tool.apply-patch".to_owned(), true),
        ("tool.write-text".to_owned(), true),
        ("tool.edit-text".to_owned(), true),
        ("tool.move-file".to_owned(), true),
        ("tool.copy-file".to_owned(), true),
        ("tool.delete-file".to_owned(), true),
        ("execution.argv".to_owned(), true),
        ("execution.shell".to_owned(), true),
        ("git.read".to_owned(), true),
        ("git.write".to_owned(), true),
        ("verification.runner".to_owned(), true),
    ])
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessExecutionProfileSummary {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub selected: bool,
    pub selectable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessSnapshot {
    #[serde(default)]
    pub diagnostics: Option<DiagnosticSnapshot>,
    #[serde(default)]
    pub local_backend: Option<HarnessBackendState>,
    #[serde(default)]
    pub modules: Vec<HarnessModuleState>,
    pub selected_profile_id: String,
    pub profiles: Vec<HarnessProfileSummary>,
    #[serde(default = "default_execution_profile_id")]
    pub selected_execution_profile_id: String,
    #[serde(default)]
    pub execution_profiles: Vec<HarnessExecutionProfileSummary>,
    pub capabilities: Vec<HarnessCapabilityState>,
    pub surfaces: Vec<HarnessSurfaceState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModulePreference {
    pub installed: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticRecord {
    pub sequence: u64,
    pub occurred_at: OffsetDateTime,
    pub code: String,
    pub component: String,
    pub line: Option<u32>,
    pub level: String,
    pub run_id: Option<RunId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticSnapshot {
    pub records: Vec<DiagnosticRecord>,
    pub recorded: u64,
    pub dropped: u64,
    pub evicted: u64,
    pub degraded: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum ModelDiagnosticPhase {
    ArtifactPreparing,
    ArtifactReady,
    Preparing,
    Prepared,
    Loading,
    Ready,
    Unloading,
    Unloaded,
    Failed,
}

impl ModelDiagnosticPhase {
    pub const fn code(self) -> &'static str {
        match self {
            Self::ArtifactPreparing => "model_artifact_preparing",
            Self::ArtifactReady => "model_artifact_ready",
            Self::Preparing => "model_preparing",
            Self::Prepared => "model_prepared",
            Self::Loading => "model_loading",
            Self::Ready => "model_ready",
            Self::Unloading => "model_unloading",
            Self::Unloaded => "model_unloaded",
            Self::Failed => "model_failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessBackendState {
    pub id: String,
    pub enabled: bool,
    pub changing: bool,
    pub recovery_pending: bool,
    pub toggle_supported: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessModuleState {
    pub id: String,
    pub label: String,
    pub installed: bool,
    pub enabled: bool,
    pub recovery_pending: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModuleAction {
    Install,
    Enable,
    Disable,
    Remove,
}

impl SurfaceId {
    pub const ALL: [SurfaceId; 19] = [
        Self::Conversation,
        Self::Plan,
        Self::Changes,
        Self::Files,
        Self::Terminal,
        Self::Preview,
        Self::Activity,
        Self::Trajectory,
        Self::Approvals,
        Self::Sessions,
        Self::GitDiff,
        Self::Browser,
        Self::Usage,
        Self::ContextMeter,
        Self::Reasoning,
        Self::Goal,
        Self::StatusBar,
        Self::CommandPalette,
        Self::Requests,
    ];

    /// Stable identifier used by the shell, the CLI, and the agent's UI tools.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Conversation => "conversation",
            Self::Plan => "plan",
            Self::Changes => "changes",
            Self::Files => "files",
            Self::Terminal => "terminal",
            Self::Preview => "preview",
            Self::Activity => "activity",
            Self::Trajectory => "trajectory",
            Self::Approvals => "approvals",
            Self::Sessions => "sessions",
            Self::GitDiff => "git",
            Self::Browser => "browser",
            Self::Usage => "usage",
            Self::ContextMeter => "context-meter",
            Self::Reasoning => "reasoning",
            Self::Goal => "goal",
            Self::StatusBar => "status-bar",
            Self::CommandPalette => "command-palette",
            Self::Requests => "requests",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|surface| surface.id() == id)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Conversation => "Conversation",
            Self::Plan => "Plan",
            Self::Changes => "Changes",
            Self::Files => "Files",
            Self::Terminal => "Terminal",
            Self::Preview => "Preview",
            Self::Activity => "Activity",
            Self::Trajectory => "Trajectory",
            Self::Approvals => "Approvals",
            Self::Sessions => "Sessions",
            Self::GitDiff => "Git diff",
            Self::Browser => "Browser",
            Self::Usage => "Usage",
            Self::ContextMeter => "Context meter",
            Self::Reasoning => "Reasoning",
            Self::Goal => "Goal",
            Self::StatusBar => "Status bar",
            Self::CommandPalette => "Command palette",
            Self::Requests => "Requests",
        }
    }

    pub const fn is_inspector(self) -> bool {
        matches!(
            self,
            Self::Changes
                | Self::GitDiff
                | Self::Browser
                | Self::Usage
                | Self::Plan
                | Self::Activity
                | Self::Trajectory
                | Self::Requests
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Density {
    Compact,
    Comfortable,
}

/// Version 2 shows chats, the context meter, reasoning and search from the start,
/// version 3 also what the side panel holds.
const LAYOUT_VERSION: u8 = 3;

/// The parts around the conversation that a project shows from the start.
pub const EVERYDAY_SURFACES: [SurfaceId; 4] = [
    SurfaceId::Sessions,
    SurfaceId::ContextMeter,
    SurfaceId::Reasoning,
    SurfaceId::CommandPalette,
];

/// The parts of the side panel. They are there from the start, and the panel itself is
/// closed until somebody opens it.
pub const PANEL_SURFACES: [SurfaceId; 9] = [
    SurfaceId::Goal,
    SurfaceId::Plan,
    SurfaceId::Activity,
    SurfaceId::Trajectory,
    SurfaceId::Changes,
    SurfaceId::GitDiff,
    SurfaceId::Files,
    SurfaceId::Usage,
    SurfaceId::Requests,
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LayoutProfile {
    pub layout_version: u8,
    pub harness_profile_id: String,
    pub density: Density,
    pub visible: BTreeMap<SurfaceId, bool>,
    pub widths: BTreeMap<SurfaceId, u32>,
    pub inspector_collapsed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_inspector: Option<SurfaceId>,
}

#[derive(Deserialize)]
struct LayoutProfileWire {
    #[serde(default)]
    layout_version: u8,
    #[serde(default = "legacy_harness_profile_id")]
    harness_profile_id: String,
    density: Density,
    visible: BTreeMap<SurfaceId, bool>,
    widths: BTreeMap<SurfaceId, u32>,
    #[serde(default)]
    inspector_collapsed: Option<bool>,
    #[serde(default)]
    active_inspector: Option<SurfaceId>,
}

impl<'de> Deserialize<'de> for LayoutProfile {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let wire = LayoutProfileWire::deserialize(deserializer)?;
        // A layout saved by another version can name a surface that is no
        // longer an inspector here. Dropping it keeps the rest of the layout;
        // refusing it would stop the app from starting at all.
        let saved_inspector = wire
            .active_inspector
            .filter(|surface| surface.is_inspector());

        let legacy = wire.inspector_collapsed.is_none();
        let active_inspector = if legacy {
            first_visible_inspector(&wire.visible)
        } else {
            saved_inspector
        };
        let inspector_collapsed = wire
            .inspector_collapsed
            .unwrap_or_else(|| active_inspector.is_none());

        // Older versions started with almost everything hidden, so there it says nothing
        // about what someone wants. These are shown once, and then stay as they are set.
        let mut visible = wire.visible;
        let mut harness_profile_id = wire.harness_profile_id;
        if wire.layout_version < 3 {
            for surface in PANEL_SURFACES {
                visible.insert(surface, true);
            }
        }
        if wire.layout_version < 2 {
            for surface in EVERYDAY_SURFACES {
                visible.insert(surface, true);
            }
            if harness_profile_id == "focused" {
                harness_profile_id = default_harness_profile_id();
            }
        }

        Ok(Self {
            layout_version: LAYOUT_VERSION,
            harness_profile_id,
            density: wire.density,
            visible,
            widths: wire.widths,
            inspector_collapsed,
            active_inspector,
        })
    }
}

/// The order inspector surfaces appear in the side panel.
pub const INSPECTOR_SURFACE_ORDER: [SurfaceId; 9] = [
    SurfaceId::Changes,
    SurfaceId::GitDiff,
    SurfaceId::Browser,
    SurfaceId::Usage,
    SurfaceId::Plan,
    SurfaceId::Activity,
    SurfaceId::Trajectory,
    SurfaceId::Requests,
    SurfaceId::Goal,
];

/// Migration of layouts saved before the active surface was recorded. Only the
/// surfaces that were inspectors then take part, so `Plan`, which every old layout
/// had on, does not open by itself.
fn first_visible_inspector(visible: &BTreeMap<SurfaceId, bool>) -> Option<SurfaceId> {
    [
        SurfaceId::Changes,
        SurfaceId::Activity,
        SurfaceId::Trajectory,
    ]
    .into_iter()
    .find(|surface| visible.get(surface).copied().unwrap_or(false))
}

impl Default for LayoutProfile {
    fn default() -> Self {
        let visible = SurfaceId::ALL
            .into_iter()
            .map(|surface| {
                let shown = surface == SurfaceId::Conversation
                    || EVERYDAY_SURFACES.contains(&surface)
                    || PANEL_SURFACES.contains(&surface);
                (surface, shown)
            })
            .collect();

        let mut widths = BTreeMap::new();
        widths.insert(SurfaceId::Plan, 320);
        widths.insert(SurfaceId::Changes, 400);
        widths.insert(SurfaceId::Files, 360);
        widths.insert(SurfaceId::Terminal, 420);
        widths.insert(SurfaceId::Preview, 420);
        widths.insert(SurfaceId::Activity, 360);
        widths.insert(SurfaceId::Trajectory, 400);
        widths.insert(SurfaceId::Approvals, 380);

        Self {
            layout_version: LAYOUT_VERSION,
            harness_profile_id: default_harness_profile_id(),
            density: Density::Comfortable,
            visible,
            widths,
            inspector_collapsed: true,
            active_inspector: None,
        }
    }
}

/// A layout saved before profiles were recorded.
fn legacy_harness_profile_id() -> String {
    "standard".to_owned()
}

/// New projects start with the parts almost everyone uses.
fn default_harness_profile_id() -> String {
    "standard".to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    pub workspace_root: PathBuf,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub project_id: ProjectId,
    pub title: String,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: SessionId,
    pub title: String,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    /// Distinct files this session changed, across all of its runs.
    #[serde(default)]
    pub files_changed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SessionArchiveFilter {
    #[default]
    Active,
    Archived,
    All,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionListRow {
    pub id: SessionId,
    pub title: String,
    pub created_at: OffsetDateTime,
    pub last_activity_at: OffsetDateTime,
    pub pinned: bool,
    pub archived: bool,
    pub selected: bool,
    /// Distinct files this session changed, across all of its runs.
    #[serde(default)]
    pub files_changed: u32,
    /// A short piece of a message that matched the search, when the session
    /// matched by its messages rather than by its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionListSnapshot {
    pub project_id: ProjectId,
    pub rows: Vec<SessionListRow>,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
    pub query: String,
    pub filter: SessionArchiveFilter,
    pub limit: u16,
}

fn default_session_list_limit() -> u16 {
    20
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionListQuery {
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub filter: SessionArchiveFilter,
    #[serde(default = "default_session_list_limit")]
    pub limit: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

pub const SESSION_FORK_WARNING: &str = "This forks conversation context only. Workspace files are shared and are not restored or copied.";

/// How much a fork refers to. Of a longer session it takes the newest part.
pub const MAX_SESSION_FORK_SOURCES: usize = 1024;
pub const MAX_SESSION_FORK_MESSAGES: usize = 16 * 1024;
pub const MAX_SESSION_FORK_METADATA_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionForkSource {
    ContextGroup {
        run_id: RunId,
        ordinal: u32,
        /// The session it was written in, when that is not the one that was forked:
        /// a fork of a fork refers to the first one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
    },
    LegacyMessage {
        message_id: MessageId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
    },
}

impl SessionForkSource {
    /// The session it was written in, for a fork of `forked`.
    #[must_use]
    pub fn session(&self, forked: SessionId) -> SessionId {
        match self {
            Self::ContextGroup { session_id, .. } | Self::LegacyMessage { session_id, .. } => {
                session_id.unwrap_or(forked)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionForkCutoff {
    pub last_message_id: MessageId,
    pub last_source: SessionForkSource,
    pub source_count: usize,
    pub message_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionForkPreview {
    pub project_id: ProjectId,
    pub source_session_id: SessionId,
    pub source_title: String,
    pub destination_title: String,
    pub workspace: PathBuf,
    pub cutoff: SessionForkCutoff,
    pub omitted_older_sources: u64,
    pub warning: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionForkSnapshot {
    pub version: u16,
    pub project_id: ProjectId,
    pub child_session_id: SessionId,
    pub source_session_id: SessionId,
    pub source_title_at_fork: String,
    pub destination_title: String,
    pub cutoff: SessionForkCutoff,
    pub sources: Vec<SessionForkSource>,
    pub source_message_ids: Vec<MessageId>,
    pub omitted_older_sources: u64,
    pub created_at: OffsetDateTime,
}

impl SessionForkSnapshot {
    /// Without the names of all messages, for reports. The cutoff says how many it were.
    #[must_use]
    pub fn brief(&self) -> Self {
        Self {
            version: self.version,
            project_id: self.project_id,
            child_session_id: self.child_session_id,
            source_session_id: self.source_session_id,
            source_title_at_fork: self.source_title_at_fork.clone(),
            destination_title: self.destination_title.clone(),
            cutoff: self.cutoff.clone(),
            sources: Vec::new(),
            source_message_ids: Vec::new(),
            omitted_older_sources: self.omitted_older_sources,
            created_at: self.created_at,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalLifecycle {
    Active,
    Paused,
    BudgetLimited,
    Complete,
}

impl GoalLifecycle {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "Active",
            Self::Paused => "Paused",
            Self::BudgetLimited => "Budget limited",
            Self::Complete => "Complete",
        }
    }

    /// Stable lower-case identifier for UI logic. Display text uses `label`.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Paused => "paused",
            Self::BudgetLimited => "budget-limited",
            Self::Complete => "complete",
        }
    }

    pub const fn can_resume(self) -> bool {
        matches!(self, Self::Paused | Self::Complete)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalVerification {
    pub run_id: RunId,
    pub passed: bool,
    pub summary: String,
    pub recorded_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Goal {
    pub id: GoalId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub objective: String,
    pub lifecycle: GoalLifecycle,
    pub token_budget: Option<u64>,
    pub tool_budget: Option<u32>,
    pub time_budget_seconds: Option<u64>,
    pub tokens_used: u64,
    pub tools_used: u32,
    pub iteration: u32,
    pub next_action: String,
    pub verification_history: Vec<GoalVerification>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
    #[serde(default)]
    pub accounting: Option<goal_accounting::GoalAccounting>,
    #[serde(default)]
    pub definition_revision: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<goal_supervision::GoalAcceptanceDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_attestation: Option<goal_supervision::GoalOwnerAttestation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion: Option<goal_supervision::GoalCompletionReceipt>,
    /// The model's claim that the objective is achieved. It is untrusted
    /// text and never changes the lifecycle; the owner confirms or dismisses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_report: Option<GoalCompletionReport>,
}

/// Largest summary a model may attach to a goal completion report.
pub const MAX_GOAL_COMPLETION_REPORT_BYTES: usize = 1024;

/// Where a goal stands, as the agent reports it at the end of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalReportStatus {
    /// The objective is fully achieved.
    #[default]
    Complete,
    /// Some of it is done and the rest is left.
    Partial,
    /// The agent cannot go on without the owner's answer.
    NeedsInput,
}

impl GoalReportStatus {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Partial => "partial",
            Self::NeedsInput => "needs_input",
        }
    }
}

/// A model-authored report on a goal-bound run: done, partly done, or
/// waiting for the owner. It is a claim until the owner settles it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GoalCompletionReport {
    pub run_id: RunId,
    /// Reports saved before this field existed were completion reports.
    #[serde(default)]
    pub status: GoalReportStatus,
    pub summary: String,
    pub reported_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummaryView {
    pub name: String,
    pub description: String,
    pub relative_path: String,
    pub digest: String,
    pub valid: bool,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInspectionView {
    pub name: String,
    pub description: String,
    pub relative_path: String,
    pub digest: String,
    pub body: String,
    pub valid: bool,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordLine {
    pub label: String,
    pub detail: String,
}

impl RecordLine {
    pub fn new(label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
        }
    }
}

impl From<&Session> for SessionSummary {
    fn from(session: &Session) -> Self {
        Self {
            id: session.id,
            title: session.title.clone(),
            created_at: session.created_at,
            updated_at: session.updated_at,
            pinned: false,
            archived: false,
            files_changed: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSnapshot {
    pub project: Project,
    pub sessions: Vec<SessionSummary>,
    pub active_session_id: Option<SessionId>,
}

pub const ONBOARDING_SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuidanceLevel {
    Guided,
    Expert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingStep {
    Guidance,
    Provider,
    Model,
    Workspace,
    Permission,
    Review,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingCredentialState {
    NotRequired,
    Missing,
    Configured,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingConnectionState {
    NotTested,
    Testing,
    Reachable,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnboardingSnapshot {
    pub version: u16,
    pub step: OnboardingStep,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<GuidanceLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_profile_id: Option<String>,
    pub credential_state: OnboardingCredentialState,
    pub connection_state: OnboardingConnectionState,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnboardingAction {
    Begin,
    SelectGuidance { level: GuidanceLevel },
    SelectProvider { provider_id: String },
    SelectModel { provider_id: String, model: String },
    SelectWorkspace { workspace: PathBuf },
    SelectPermission { profile_id: String },
    ConfirmReview,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OnboardingError {
    #[error("onboarding step is {actual:?}; expected {expected:?}")]
    InvalidStep {
        actual: OnboardingStep,
        expected: OnboardingStep,
    },
    #[error("onboarding {field} must not be empty")]
    EmptyField { field: &'static str },
    #[error("onboarding {field} is too long")]
    ValueTooLong { field: &'static str },
    #[error("onboarding {field} contains a control character")]
    ControlCharacter { field: &'static str },
    #[error("onboarding provider does not match the selected provider")]
    ProviderMismatch,
    #[error("onboarding cannot be completed before the review step")]
    Incomplete,
    #[error("onboarding snapshot version is unsupported")]
    UnsupportedVersion,
}

impl OnboardingSnapshot {
    pub fn initial() -> Self {
        Self {
            version: ONBOARDING_SCHEMA_VERSION,
            step: OnboardingStep::Guidance,
            guidance: None,
            provider_id: None,
            model: None,
            workspace: None,
            permission_profile_id: None,
            credential_state: OnboardingCredentialState::NotRequired,
            connection_state: OnboardingConnectionState::NotTested,
            complete: false,
        }
    }

    pub fn legacy_complete(
        provider_id: impl Into<String>,
        model: impl Into<String>,
        workspace: PathBuf,
        permission_profile_id: impl Into<String>,
    ) -> Self {
        Self {
            version: ONBOARDING_SCHEMA_VERSION,
            step: OnboardingStep::Complete,
            guidance: Some(GuidanceLevel::Expert),
            provider_id: Some(provider_id.into()),
            model: Some(model.into()),
            workspace: Some(workspace),
            permission_profile_id: Some(permission_profile_id.into()),
            credential_state: OnboardingCredentialState::NotRequired,
            connection_state: OnboardingConnectionState::NotTested,
            complete: true,
        }
    }

    pub fn normalized(mut self) -> Result<Self, OnboardingError> {
        self.validate_values()?;
        if self.version != ONBOARDING_SCHEMA_VERSION {
            return Err(OnboardingError::UnsupportedVersion);
        }
        if self.complete
            && (self.guidance.is_none()
                || self.provider_id.is_none()
                || self.model.is_none()
                || self.workspace.is_none()
                || self.permission_profile_id.is_none()
                || matches!(
                    self.credential_state,
                    OnboardingCredentialState::Missing | OnboardingCredentialState::Unavailable
                ))
        {
            return Err(OnboardingError::Incomplete);
        }
        self.step = self.derived_step();
        Ok(self)
    }

    pub fn apply(&mut self, action: OnboardingAction) -> Result<(), OnboardingError> {
        match action {
            OnboardingAction::Begin => {
                *self = Self::initial();
            }
            OnboardingAction::SelectGuidance { level } => {
                self.require_step(OnboardingStep::Guidance)?;
                self.guidance = Some(level);
                self.provider_id = None;
                self.model = None;
                self.workspace = None;
                self.permission_profile_id = None;
                self.complete = false;
                self.credential_state = OnboardingCredentialState::NotRequired;
                self.connection_state = OnboardingConnectionState::NotTested;
                self.recompute_step();
            }
            OnboardingAction::SelectProvider { provider_id } => {
                self.require_step(OnboardingStep::Provider)?;
                validate_text("provider ID", &provider_id, 64)?;
                self.provider_id = Some(provider_id.trim().to_owned());
                self.model = None;
                self.workspace = None;
                self.permission_profile_id = None;
                self.complete = false;
                self.credential_state = OnboardingCredentialState::NotRequired;
                self.connection_state = OnboardingConnectionState::NotTested;
                self.recompute_step();
            }
            OnboardingAction::SelectModel { provider_id, model } => {
                self.require_step(OnboardingStep::Model)?;
                if self.provider_id.as_deref() != Some(provider_id.trim()) {
                    return Err(OnboardingError::ProviderMismatch);
                }
                validate_text("model", &model, 256)?;
                self.model = Some(model.trim().to_owned());
                self.workspace = None;
                self.permission_profile_id = None;
                self.complete = false;
                self.connection_state = OnboardingConnectionState::NotTested;
                self.recompute_step();
            }
            OnboardingAction::SelectWorkspace { workspace } => {
                self.require_step(OnboardingStep::Workspace)?;
                validate_path(&workspace)?;
                self.workspace = Some(workspace);
                self.permission_profile_id = None;
                self.complete = false;
                self.recompute_step();
            }
            OnboardingAction::SelectPermission { profile_id } => {
                self.require_step(OnboardingStep::Permission)?;
                validate_text("permission profile ID", &profile_id, 64)?;
                self.permission_profile_id = Some(profile_id.trim().to_owned());
                self.complete = false;
                self.recompute_step();
            }
            OnboardingAction::ConfirmReview => {
                self.require_step(OnboardingStep::Review)?;
                if self.provider_id.is_none()
                    || self.model.is_none()
                    || self.workspace.is_none()
                    || self.permission_profile_id.is_none()
                {
                    return Err(OnboardingError::Incomplete);
                }
                self.complete = true;
                self.step = OnboardingStep::Complete;
            }
        }
        self.validate_values()
    }

    pub fn derived_step(&self) -> OnboardingStep {
        if self.complete {
            OnboardingStep::Complete
        } else if self.guidance.is_none() {
            OnboardingStep::Guidance
        } else if self.provider_id.is_none() {
            OnboardingStep::Provider
        } else if self.model.is_none() {
            OnboardingStep::Model
        } else if self.workspace.is_none() {
            OnboardingStep::Workspace
        } else if self.permission_profile_id.is_none() {
            OnboardingStep::Permission
        } else {
            OnboardingStep::Review
        }
    }

    fn require_step(&self, expected: OnboardingStep) -> Result<(), OnboardingError> {
        if self.step == expected {
            Ok(())
        } else {
            Err(OnboardingError::InvalidStep {
                actual: self.step,
                expected,
            })
        }
    }

    fn recompute_step(&mut self) {
        self.step = self.derived_step();
    }

    fn validate_values(&self) -> Result<(), OnboardingError> {
        if let Some(provider_id) = &self.provider_id {
            validate_text("provider ID", provider_id, 64)?;
        }
        if let Some(model) = &self.model {
            validate_text("model", model, 256)?;
        }
        if let Some(workspace) = &self.workspace {
            validate_path(workspace)?;
        }
        if let Some(profile_id) = &self.permission_profile_id {
            validate_text("permission profile ID", profile_id, 64)?;
        }
        Ok(())
    }
}

fn validate_text(
    field: &'static str,
    value: &str,
    max_chars: usize,
) -> Result<(), OnboardingError> {
    if value.trim().is_empty() {
        return Err(OnboardingError::EmptyField { field });
    }
    if value.chars().count() > max_chars {
        return Err(OnboardingError::ValueTooLong { field });
    }
    if value.chars().any(char::is_control) {
        return Err(OnboardingError::ControlCharacter { field });
    }
    Ok(())
}

fn validate_path(path: &Path) -> Result<(), OnboardingError> {
    let value = path.to_string_lossy();
    if value.trim().is_empty() {
        return Err(OnboardingError::EmptyField { field: "workspace" });
    }
    if value.chars().count() > 4096 {
        return Err(OnboardingError::ValueTooLong { field: "workspace" });
    }
    if value.chars().any(char::is_control) {
        return Err(OnboardingError::ControlCharacter { field: "workspace" });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationMessageStatus {
    Complete,
    Interrupted,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub id: MessageId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub role: ConversationRole,
    pub text: String,
    #[serde(default)]
    pub reasoning: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<ModelUsage>,
    #[serde(default)]
    pub profile_id: String,
    #[serde(default)]
    pub model: String,
    pub status: ConversationMessageStatus,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSnapshot {
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub messages: Vec<ConversationMessage>,
    /// Finished tool calls for these messages' runs, oldest first, so a chat
    /// reopened later still shows what each run did.
    #[serde(default)]
    pub tool_traces: Vec<ToolTrace>,
    /// Notes the user sent while these messages' runs were working and that
    /// reached the model, oldest first, so the chat shows where steering went.
    #[serde(default)]
    pub steering: Vec<SteeringNote>,
    /// Files attached to these messages, by message and position.
    #[serde(default)]
    pub attachments: Vec<attachments::MessageAttachment>,
    /// Where older messages were summed up for the model while these messages
    /// were written, oldest first.
    #[serde(default)]
    pub compactions: Vec<session_work::CompactionMark>,
    /// Runs that stay in the chat but that the model no longer reads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<RunId>,
    /// What the last step back took, while it can come back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_back: Option<session_work::TakenBack>,
    /// Where the session stands while its messages make a plan first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<session_work::ChatPlan>,
    /// Where the session stands, in a few sentences, while nothing was said since. It is
    /// for the owner. The model does not read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recap: Option<recap::Recap>,
    /// What the last run asked, while nothing was said since.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub questions: Vec<questions::AskedQuestion>,
    /// What the agent did beyond files and can be taken back, or was. Oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undos: Vec<undo::ActionUndo>,
    /// The session this one goes on from. Its messages come first here, with its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<session_work::Continues>,
    /// Tokens by model over every stored reply of this session, not only the
    /// loaded page. History a fork inherited is not counted: it was used in
    /// the source session.
    #[serde(default)]
    pub usage_totals: Vec<SessionModelUsage>,
    /// Whether the session has messages older than the first one here, which
    /// a reader asks for a page at a time.
    #[serde(default)]
    pub has_older: bool,
}

/// One model's tokens over every stored reply of a session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionModelUsage {
    /// The model ID, or empty when the reply did not record one.
    pub model: String,
    pub input_tokens: u64,
    /// The part of `input_tokens` read from the prompt cache.
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    /// Input and output of every request, or the provider's own total when a
    /// reply recorded only its latest request.
    pub total_tokens: u64,
}

impl SessionModelUsage {
    /// Adds one reply: every request of its turn when recorded, else the
    /// latest request.
    pub fn add_reply(&mut self, usage: &ModelUsage) {
        let (input, cached, output, total) = match usage.turn_total {
            Some(turn) => (
                turn.input_tokens,
                turn.cached_input_tokens,
                turn.output_tokens,
                turn.input_tokens.saturating_add(turn.output_tokens),
            ),
            None => (
                usage.input_tokens,
                usage.cached_input_tokens.unwrap_or(0),
                usage.output_tokens,
                usage.total_tokens,
            ),
        };
        self.input_tokens = self.input_tokens.saturating_add(input);
        self.cached_input_tokens = self.cached_input_tokens.saturating_add(cached);
        self.output_tokens = self.output_tokens.saturating_add(output);
        self.total_tokens = self.total_tokens.saturating_add(total);
    }
}

/// A steering note that was added to a run's request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteeringNote {
    pub run_id: RunId,
    pub entry_id: String,
    pub position: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: TaskId,
    pub session_id: SessionId,
    pub prompt: String,
    pub lifecycle: TaskLifecycle,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub complete: bool,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub task_id: TaskId,
    pub lifecycle: TaskLifecycle,
    pub steps: Vec<PlanStep>,
    pub started_at: Option<OffsetDateTime>,
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveRunState {
    pub session_id: SessionId,
    pub run_id: RunId,
    pub lifecycle: TaskLifecycle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolDescriptor {
    pub id: String,
    pub capability_id: String,
    pub title: String,
    pub summary: String,
    pub capabilities: Vec<Capability>,
    pub risk: ToolRisk,
    pub requires_approval: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolTrace {
    pub id: ToolCallId,
    pub run_id: RunId,
    pub tool_id: String,
    pub summary: String,
    pub result: ToolResultState,
    pub duration_ms: Option<u64>,
    /// The helper that made this call. Without one the run made it itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<ToolCallId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolResultState {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    NotExecuted,
}

/// One line of plain text, short enough for an activity list.
fn activity_text(text: &str) -> String {
    const MAX_CHARS: usize = 120;
    let line = text.trim().lines().next().unwrap_or("").trim();
    let multiline = text.trim().lines().nth(1).is_some();
    let mut shown: String = line
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_CHARS)
        .collect();
    if multiline || line.chars().count() > MAX_CHARS {
        shown.push_str("...");
    }
    shown
}

/// "Ran `cargo test`", with values that look like secrets hidden.
fn command_activity(command: &str) -> String {
    format!(
        "Ran `{}`",
        activity_text(&secret_mask::mask_command(command))
    )
}

impl ToolTrace {
    /// What a recorded command call ran, for the owner's screen, or `None` for
    /// any other tool. The record keeps the command, then a line with its
    /// folder and limits, which is left out here.
    #[must_use]
    pub fn command_activity(&self) -> Option<String> {
        if !matches!(self.tool_id.as_str(), "execute_shell" | "execute_argv") {
            return None;
        }
        let command = match self.summary.rfind("\ncwd ") {
            Some(end) => &self.summary[..end],
            None => &self.summary,
        };
        Some(command_activity(command))
    }

    /// The record's text for the owner's screen, with a command's secrets hidden.
    #[must_use]
    pub fn shown_summary(&self) -> String {
        self.command_activity()
            .unwrap_or_else(|| self.summary.clone())
    }
}

impl ToolInput {
    /// What this call does, for the owner's screen. Values in a command or web
    /// address that look like secrets are hidden.
    #[must_use]
    pub fn activity(&self) -> String {
        let path = activity_text;
        match self {
            Self::ListDirectory { path: target, .. } if matches!(target.as_str(), "" | ".") => {
                "Listed the project folder".to_owned()
            }
            Self::ListDirectory { path: target, .. } => format!("Listed {}", path(target)),
            Self::FileMetadata { path: target, .. }
            | Self::ReadBinaryMetadata { path: target, .. } => {
                format!("Inspected {}", path(target))
            }
            Self::ReadText { path: target, .. } => format!("Read {}", path(target)),
            Self::SearchText { query, .. } => format!("Searched for \"{}\"", path(query)),
            Self::SearchFilenames { pattern, .. } => {
                format!("Looked for files matching \"{}\"", path(pattern))
            }
            Self::CreateDirectory { path: target, .. } => format!("Created {}", path(target)),
            Self::ApplyPatch { .. } => "Applied a patch".to_owned(),
            Self::WriteText { path: target, .. } => format!("Wrote {}", path(target)),
            Self::EditText { path: target, .. } => format!("Edited {}", path(target)),
            Self::MoveFile { from, to, .. } => format!("Moved {} to {}", path(from), path(to)),
            Self::CopyFile { from, to, .. } => format!("Copied {} to {}", path(from), path(to)),
            Self::DeleteFile { path: target, .. } => format!("Deleted {}", path(target)),
            Self::ExecuteArgv { program, args, .. } => {
                format!(
                    "Ran `{}`",
                    path(&secret_mask::mask_arguments(program, args))
                )
            }
            Self::ExecuteShell { command, .. } => command_activity(command),
            Self::Git { operation } => {
                let debug = format!("{operation:?}");
                let name = debug
                    .split(|character: char| !character.is_alphanumeric())
                    .next()
                    .unwrap_or("command")
                    .to_ascii_lowercase();
                format!("Git {name}")
            }
            Self::Verify { .. } | Self::StartVerification { .. } => "Ran verification".to_owned(),
            Self::CheckRust { .. } => "Ran Rust checks".to_owned(),
            Self::PollProcessJob { .. } => "Checked a running job".to_owned(),
            Self::CancelProcessJob { .. } => "Cancelled a running job".to_owned(),
            Self::InspectUi => "Read the interface settings".to_owned(),
            Self::UpdateUi { .. } => "Changed the interface".to_owned(),
            Self::InspectApp { .. } => "Read Argentum's settings".to_owned(),
            Self::UpdateApp { .. } => "Changed Argentum's settings".to_owned(),
            Self::Module { tool, arguments } if tool == modules::WEB_FETCH_TOOL => format!(
                "Read {}",
                path(&secret_mask::mask_command(
                    arguments
                        .get("url")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                ))
            ),
            Self::Module { tool, arguments } if tool == modules::WEB_REQUEST_TOOL => format!(
                "Sent a {} request to {}",
                arguments
                    .get("method")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("GET"),
                path(&secret_mask::mask_command(
                    arguments
                        .get("url")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                ))
            ),
            Self::Module { tool, arguments } if tool == modules::WEB_SEARCH_TOOL => format!(
                "Searched the web for \"{}\"",
                path(
                    arguments
                        .get("query")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                )
            ),
            Self::Module { tool, arguments } if tool == code::CODE_TOOL => {
                code::CodeCall::read(arguments)
                    .map_or_else(|_| "Checked code".to_owned(), |call| path(&call.words()))
            }
            _ => "Used a tool".to_owned(),
        }
    }
}

pub type SteeringEntryId = Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SteeringLifecycle {
    Pending,
    Included,
    NotApplied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteeringStatus {
    pub version: u16,
    pub entry_id: SteeringEntryId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub position: u64,
    pub text_bytes: u32,
    pub lifecycle: SteeringLifecycle,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: ApprovalId,
    pub run_id: RunId,
    pub tool_id: String,
    pub action: String,
    pub target: String,
    pub binding: Sha256Digest,
    pub reason: String,
    pub capabilities: Vec<Capability>,
    /// Scope requested by the runtime for this decision. The owner may narrow
    /// it but never silently widen it.
    #[serde(default)]
    pub scope: ApprovalScope,
    pub expires_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalScope {
    #[default]
    Once,
    Action,
    ToolCall,
    Run,
    Session,
    Workspace,
    PersistentProfile,
}

impl ApprovalScope {
    pub const fn id(&self) -> &'static str {
        match self {
            Self::Once => "once",
            Self::Action => "action",
            Self::ToolCall => "tool-call",
            Self::Run => "run",
            Self::Session => "session",
            Self::Workspace => "workspace",
            Self::PersistentProfile => "persistent-profile",
        }
    }

    pub fn from_id(value: &str) -> Option<Self> {
        match value {
            "once" => Some(Self::Once),
            "action" => Some(Self::Action),
            "tool-call" => Some(Self::ToolCall),
            "run" => Some(Self::Run),
            "session" => Some(Self::Session),
            "workspace" => Some(Self::Workspace),
            "persistent-profile" => Some(Self::PersistentProfile),
            _ => None,
        }
    }
}

impl ApprovalScope {
    pub const fn grant_scope(self) -> GrantScope {
        match self {
            Self::Once | Self::ToolCall => GrantScope::ToolCall,
            Self::Action => GrantScope::Action,
            Self::Run => GrantScope::Run,
            Self::Session => GrantScope::Session,
            Self::Workspace => GrantScope::Workspace,
            Self::PersistentProfile => GrantScope::PersistentProfile,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantScope {
    Action,
    ToolCall,
    Run,
    Session,
    Workspace,
    PersistentProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GrantSubject {
    Action {
        tool_id: String,
        target: String,
        binding: Sha256Digest,
    },
    ToolCall {
        tool_call_id: ToolCallId,
    },
    Run {
        run_id: RunId,
    },
    Session {
        session_id: SessionId,
    },
    Workspace {
        project_id: ProjectId,
    },
    PersistentProfile {
        profile_id: String,
    },
}

impl GrantSubject {
    pub const fn scope(&self) -> GrantScope {
        match self {
            Self::Action { .. } => GrantScope::Action,
            Self::ToolCall { .. } => GrantScope::ToolCall,
            Self::Run { .. } => GrantScope::Run,
            Self::Session { .. } => GrantScope::Session,
            Self::Workspace { .. } => GrantScope::Workspace,
            Self::PersistentProfile { .. } => GrantScope::PersistentProfile,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantIssuer {
    User,
    Policy,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalGrantRecord {
    pub id: GrantId,
    pub audit_id: AuditId,
    pub capability: Capability,
    pub scope: GrantScope,
    pub subject: GrantSubject,
    pub created_at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<OffsetDateTime>,
    pub issuer: GrantIssuer,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalGrantHistoryCoverage {
    pub limit: u64,
    pub returned: u64,
    pub total_count: u64,
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionOutcome {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    TimedOut,
    SpawnFailed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionAuditRecord {
    pub id: AuditId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub tool_call_id: ToolCallId,
    pub tool_id: String,
    pub profile_id: String,
    pub sandbox_scope: SandboxScope,
    pub approval_mode: ApprovalMode,
    pub capabilities: Vec<Capability>,
    pub grant_ids: Vec<GrantId>,
    pub target: String,
    pub outcome: ExecutionOutcome,
    pub started_at: OffsetDateTime,
    pub finished_at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_sha256: Option<Sha256Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stderr_sha256: Option<Sha256Digest>,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub changed_paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationState {
    Passed,
    Failed,
    Cancelled,
    TimedOut,
    SpawnFailed,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationEvidence {
    pub id: VerificationId,
    pub run_id: RunId,
    pub runner: VerificationRunnerId,
    pub registry_version: u16,
    #[serde(default)]
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub state: VerificationState,
    pub started_at: OffsetDateTime,
    pub duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub revision_before: Sha256Digest,
    pub revision_after: Sha256Digest,
    pub stdout_sha256: Sha256Digest,
    pub stderr_sha256: Sha256Digest,
    pub stdout_bytes: u64,
    pub stderr_bytes: u64,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    #[serde(default)]
    pub workspace_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition_sha256: Option<Sha256Digest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_scope: Option<goal_supervision::VerificationInputScope>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_before: Option<goal_supervision::VerificationInputSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_after: Option<goal_supervision::VerificationInputSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated_outputs: Option<goal_supervision::VerificationGeneratedOutputs>,
}

impl VerificationEvidence {
    pub fn matches_input_contract(
        &self,
        registry_version: u16,
        definition: &Sha256Digest,
        scope: &goal_supervision::VerificationInputScope,
        workspace_key: &str,
    ) -> bool {
        self.registry_version == registry_version
            && self.definition_sha256.as_ref() == Some(definition)
            && self.input_scope.as_ref() == Some(scope)
            && self.workspace_key == workspace_key
    }

    pub fn has_current_input_snapshot(
        &self,
        current: &goal_supervision::VerificationInputSnapshot,
    ) -> bool {
        self.input_before.as_ref() == Some(current)
            && self.input_after.as_ref() == Some(current)
            && self.revision_before == current.digest
            && self.revision_after == current.digest
    }

    pub fn matches_generated_snapshot(
        &self,
        current: &Option<Vec<goal_supervision::VerificationTreeIdentity>>,
    ) -> bool {
        match (&self.generated_outputs, current) {
            (None, None) => true,
            (Some(recorded), Some(current)) => &recorded.after == current,
            _ => false,
        }
    }

    pub fn is_fresh_for(&self, revision: &Sha256Digest) -> bool {
        self.state == VerificationState::Passed
            // A source-only caller cannot certify separately declared outputs.
            && self.generated_outputs.is_none()
            && self.revision_before == self.revision_after
            && &self.revision_after == revision
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSet {
    pub run_id: RunId,
    pub files_changed: u32,
    pub additions: u32,
    pub removals: u32,
    pub verification_ready: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeKind {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeOrigin {
    ToolCall,
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSnapshotRef {
    pub digest: Sha256Digest,
    pub size_bytes: u64,
    pub retained: bool,
}

/// Durability of a file change's recorded numeric line counts.
///
/// Consumers must read this instead of inferring meaning from the numeric
/// `additions` and `removals` values. A zero numeric count alone cannot
/// distinguish a genuine zero-line change from a change whose counts could
/// not be derived.
///
/// * `Computed` means the stored `additions` and `removals` were derived at
///   preparation time from the required admitted readable snapshots, and a
///   genuine zero result is included.
/// * `Unavailable` means a required existing image could not be read as text
///   because its bytes were not retained, it contained NUL bytes, or it was
///   not valid UTF-8. Real absence in creation or deletion is not missing
///   evidence and does not produce this state.
/// * `Unknown` means the provenance of the numeric counts was not recorded,
///   for example a record written before this metadata existed. It is the
///   safe default for missing serialized metadata, regardless of the numeric
///   values, today's files or current retention flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineCountAvailability {
    Computed,
    Unavailable,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChangeRecord {
    pub id: FileChangeId,
    pub change_set_id: ChangeSetId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub revision: u64,
    pub relative_path: String,
    pub kind: FileChangeKind,
    pub origin: FileChangeOrigin,
    pub before: Option<FileSnapshotRef>,
    pub after: Option<FileSnapshotRef>,
    pub additions: u32,
    pub removals: u32,
    /// Provenance of the numeric `additions`/`removals` values. Additive and
    /// backward compatible: records written before this field existed decode
    /// as `Unknown` rather than inferring anything from the numbers.
    #[serde(default)]
    pub line_count_availability: LineCountAvailability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<FileChangeId>,
    pub created_at: OffsetDateTime,
}

/// One entry of a workspace folder, for the Files panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceEntry {
    /// Relative to the workspace root, with forward slashes.
    pub path: String,
    pub name: String,
    pub directory: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeSetSnapshot {
    pub id: ChangeSetId,
    pub project_id: ProjectId,
    pub session_id: SessionId,
    pub run_id: RunId,
    pub revision: u64,
    pub files: Vec<FileChangeRecord>,
    pub additions: u32,
    pub removals: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnifiedDiffSnapshot {
    pub file_change_id: FileChangeId,
    pub relative_path: String,
    pub text: String,
    pub line_count: u32,
    pub byte_count: u64,
    pub truncated: bool,
    pub available: bool,
    pub unavailable_reason: String,
}

/// What a tool is about to do to one file, for whoever decides about it. It is worked out
/// from the very change that is made after a yes, and it is never stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangePreview {
    pub relative_path: String,
    pub kind: FileChangeKind,
    pub additions: u32,
    pub removals: u32,
    /// The difference. There is none for a file that is not text or is too large.
    pub diff: Option<String>,
    /// Only the start of the difference is here.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreResult {
    pub run_id: RunId,
    pub source_file_change_id: FileChangeId,
    pub restore_file_change_id: FileChangeId,
    pub relative_path: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeRecoveryState {
    Prepared,
    Applied,
    Finalized,
    NotApplied,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRecoveryEntry {
    pub operation_id: ChangeOperationId,
    pub relative_path: String,
    pub pre_image_digest: Option<Sha256Digest>,
    pub proposed_post_image_digest: Option<Sha256Digest>,
    pub current_digest: Option<Sha256Digest>,
    pub created_at: OffsetDateTime,
    pub state: ChangeRecoveryState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRecoverySnapshot {
    pub operations: Vec<ChangeRecoveryEntry>,
    pub recovery_required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderKind {
    OpenAiCompatible,
    Anthropic,
    LocalLmStudio,
    LocalLlamaCpp,
    Unknown,
}

pub const DEFAULT_PROVIDER_ID: &str = "llama-cpp";
pub const DEFAULT_LLAMA_CPP_ENDPOINT: &str = "local://llama-cpp/";
pub const DEFAULT_LLAMA_CPP_MODEL: &str = "Qwen3.5-0.8B-Q8_0.gguf";
pub const DEFAULT_LM_STUDIO_ENDPOINT: &str = "http://127.0.0.1:1234/v1/";
pub const DEFAULT_MODEL: &str = DEFAULT_LLAMA_CPP_MODEL;
pub const HOSTED_CREDENTIAL_PROVIDER_IDS: [&str; 35] = [
    "openai",
    "minimax",
    "deepseek",
    "google-gemini",
    "openrouter",
    "groq",
    "mistral",
    "xai",
    "together",
    "fireworks",
    "cerebras",
    "perplexity",
    "cohere",
    "moonshot",
    "zai",
    "qwen",
    "github-models",
    "opencode-zen",
    "opencode-go",
    "deepinfra",
    "novita",
    "sambanova",
    "nvidia",
    "huggingface",
    "chutes",
    "venice",
    "avian",
    "requesty",
    "vercel-ai-gateway",
    "anthropic",
    "azure-openai",
    "nebius",
    "hyperbolic",
    "siliconflow",
    "featherless",
];

pub fn is_supported_hosted_credential_provider_id(profile_id: &str) -> bool {
    HOSTED_CREDENTIAL_PROVIDER_IDS.contains(&profile_id)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderProfile {
    pub id: String,
    pub label: String,
    pub kind: ProviderKind,
    pub endpoint: String,
    pub model: String,
    pub selected: bool,
}

impl ProviderProfile {
    pub fn default_llama_cpp() -> Self {
        Self {
            id: DEFAULT_PROVIDER_ID.into(),
            label: "llama.cpp".into(),
            kind: ProviderKind::LocalLlamaCpp,
            endpoint: DEFAULT_LLAMA_CPP_ENDPOINT.into(),
            model: DEFAULT_LLAMA_CPP_MODEL.into(),
            selected: true,
        }
    }

    pub fn default_lm_studio() -> Self {
        Self {
            id: DEFAULT_PROVIDER_ID.into(),
            label: "LM Studio".into(),
            kind: ProviderKind::LocalLmStudio,
            endpoint: DEFAULT_LM_STUDIO_ENDPOINT.into(),
            model: DEFAULT_MODEL.into(),
            selected: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderStatus {
    #[serde(default)]
    pub profile_id: String,
    pub kind: ProviderKind,
    pub label: String,
    pub endpoint: String,
    pub connected: bool,
    pub detail: String,
}

/// The name a provider publishes for what actually runs behind a model ID.
///
/// Some providers keep one stable ID and upgrade what is behind it, and report only
/// that ID at runtime. Only those need an entry here, each checked against the
/// provider's own release notes: DeepSeek at <https://api-docs.deepseek.com/updates>.
/// An entry goes stale when the provider ships a new build, so update it with them.
/// Every other model is already known by its ID or by the name its server reports.
/// The endpoint must match exactly, so a custom route cannot borrow a name.
fn published_model_name(endpoint: &str, model: &str) -> Option<&'static str> {
    let host = endpoint
        .strip_prefix("https://")?
        .split(['/', '?', '#'])
        .next()?;
    match (host, model) {
        (
            "api.deepseek.com",
            "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp",
        ) => Some("DeepSeek-V4.1-Flash-1017"),
        ("api.deepseek.com", "deepseek-v4-pro") => Some("DeepSeek-V4-Pro"),
        _ => None,
    }
}

/// What to call a model on screen. Requests always keep using the model ID.
#[must_use]
pub fn model_display_name(endpoint: &str, model: &str) -> String {
    published_model_name(endpoint, model).map_or_else(|| model.to_owned(), str::to_owned)
}

const DEEPSEEK_EFFORT_LEVELS: [ThinkingMode; 3] =
    [ThinkingMode::Low, ThinkingMode::High, ThinkingMode::Max];
const OPENCODE_GO_DEEPSEEK_EFFORT_LEVELS: [ThinkingMode; 2] =
    [ThinkingMode::High, ThinkingMode::Max];
const OPENAI_EFFORT_LEVELS: [ThinkingMode; 4] = [
    ThinkingMode::Low,
    ThinkingMode::Medium,
    ThinkingMode::High,
    ThinkingMode::Max,
];

/// The thinking effort levels a model is known to accept when its provider's model
/// list does not report them. A live list that reports levels wins over this table.
///
/// DeepSeek: `GET /models` reports `effort.supported_levels` of `low`, `high` and
/// `max` for `deepseek-flash` and `deepseek-v4-pro`
/// (<https://api-docs.deepseek.com/api/list-models>), and the retired
/// `deepseek-v4-flash` names are served by the same model
/// (<https://api-docs.deepseek.com/quick_start/pricing>). OpenCode Go keeps the
/// two levels Argentum offered before, because its documentation for DeepSeek
/// effort levels has not been checked. Its model list reports no levels, so every
/// `deepseek-` model there gets them, the same rule that decides whether the
/// reasoning field is sent. New IDs such as `deepseek-v4.1-flash-fast` then work
/// without a code change; OpenCode's model data lists all of them as reasoning
/// models (<https://models.dev/api.json>, provider `opencode-go`). OpenAI's `GET /models` reports no
/// levels; each GPT-5.6 model page lists `none`, `low`, `medium`, `high`,
/// `xhigh` and `max` (<https://developers.openai.com/api/docs/models/gpt-5.6>).
/// `none` is the Off mode, and `xhigh` is not offered. Anthropic's levels go by the
/// model's version, see [`claude`]. The endpoint must match exactly.
#[must_use]
pub fn known_thinking_levels(endpoint: &str, model: &str) -> &'static [ThinkingMode] {
    let Some(rest) = endpoint.strip_prefix("https://") else {
        return &[];
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let path = path.split(['?', '#']).next().unwrap_or_default();
    match (host, path.trim_end_matches('/'), model) {
        (
            "api.deepseek.com",
            _,
            "deepseek-flash"
            | "deepseek-v4-pro"
            | "deepseek-v4-flash"
            | "deepseek-v4-flash-vision-exp",
        ) => &DEEPSEEK_EFFORT_LEVELS,
        ("opencode.ai", "inference/go/openai/v1", model) if model.starts_with("deepseek-") => {
            &OPENCODE_GO_DEEPSEEK_EFFORT_LEVELS
        }
        ("api.openai.com", "v1", "gpt-5.6" | "gpt-5.6-sol" | "gpt-5.6-terra" | "gpt-5.6-luna") => {
            &OPENAI_EFFORT_LEVELS
        }
        ("api.anthropic.com", "v1", model) => claude::claude_levels(model),
        _ => &[],
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderModel {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u64>,
    /// Effort levels Argentum can send for this model, lowest first. Empty means
    /// the model has no thinking control here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thinking_levels: Vec<ThinkingMode>,
    /// What the model takes in, by its provider's list or documentation, or by the files
    /// of a local model. `None` when neither says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<model_inputs::ModelInput>>,
    /// The release date the provider publishes for the build behind this ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_date: Option<String>,
    /// The canonical ID the provider names for the build behind this ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canonical_id: Option<String>,
    /// The largest output the provider's list allows for this model, in tokens.
    /// `None` when the list does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_output_tokens: Option<u64>,
    /// Whether the provider's list prices this model at zero for input and
    /// output. `None` when the list gives no usable price. Never inferred from
    /// the model ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<bool>,
    /// Whether the provider's list says the model accepts tool calls.
    /// `None` when the list does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub supports_tools: Option<bool>,
}

impl ProviderModel {
    /// A model the list says cannot call tools, so it cannot run coding tools.
    #[must_use]
    pub fn lacks_tools(&self) -> bool {
        self.supports_tools == Some(false)
    }

    /// Whether the model reads pictures. `None` when it is not known.
    #[must_use]
    pub fn reads_pictures(&self) -> Option<bool> {
        let inputs = self.inputs.as_ref()?;
        Some(inputs.contains(&model_inputs::ModelInput::Image))
    }

    /// Whether the list prices this model at zero.
    #[must_use]
    pub fn is_free(&self) -> bool {
        self.free == Some(true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderPresetSummary {
    pub id: String,
    pub label: String,
    pub kind: ProviderKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    pub default_model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    pub docs_url: String,
    pub local: bool,
    pub supported: bool,
    pub group: String,
    pub notes: String,
    /// Run against a real Argentum session. Others are listed but untested.
    #[serde(default)]
    pub tested: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopToolSummary {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub risk: String,
    pub requires_approval: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCatalogSource {
    #[default]
    Live,
    Cached,
    /// Argentum's own list, used when the provider's list cannot be fetched.
    Known,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window_tokens: Option<u64>,
    /// Every request in the turn, summed. The fields above describe only the
    /// latest request, which is what the context meter needs. Older records
    /// have no total.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_total: Option<UsageTotal>,
}

/// Reported tokens summed over the requests of one turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageTotal {
    pub requests: u32,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
}

impl UsageTotal {
    pub fn add(&mut self, usage: &ModelUsage) {
        self.requests = self.requests.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(usage.input_tokens);
        self.cached_input_tokens = self
            .cached_input_tokens
            .saturating_add(usage.cached_input_tokens.unwrap_or(0));
        self.output_tokens = self.output_tokens.saturating_add(usage.output_tokens);
    }
}

impl ModelUsage {
    /// What the turn consumed: the turn total when recorded, else this request.
    pub fn consumed(&self) -> UsageTotal {
        self.turn_total.unwrap_or_else(|| {
            let mut total = UsageTotal::default();
            total.add(self);
            total
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryKind {
    Task,
    Plan,
    Lifecycle,
    Tool,
    Approval,
    Usage,
    Change,
    Verification,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrajectoryState {
    Neutral,
    Active,
    Attention,
    Success,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectoryEntry {
    pub sequence: u64,
    pub run_id: Option<RunId>,
    pub kind: TrajectoryKind,
    pub state: TrajectoryState,
    pub title: String,
    pub detail: String,
    pub occurred_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrajectorySnapshot {
    pub session_id: SessionId,
    pub entries: Vec<TrajectoryEntry>,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum AppCommand {
    NewSession,
    ForkSession {
        source_session_id: SessionId,
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_last_message_id: Option<MessageId>,
        /// The new session goes on after this run. Without it, after the last one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        through_run_id: Option<RunId>,
    },
    /// Takes the message that started a run back, and everything after it.
    GoBack {
        session_id: SessionId,
        run_id: RunId,
    },
    /// Returns what the last step back took. What was written since is taken back itself.
    BringBack {
        session_id: SessionId,
    },
    /// Keeps a message and everything done for it from the model, or no longer.
    KeepFromModel {
        session_id: SessionId,
        run_id: RunId,
        left_out: bool,
    },
    /// Whether messages in this session make a plan first. A run that plans changes
    /// nothing, whatever the permissions are, and its reply is the plan.
    SetPlanFirst {
        session_id: SessionId,
        on: bool,
    },
    /// Has a model sum up where a session stands. Without `asked` it is made only if
    /// nothing was said for as long as the owner chose, and nothing is told otherwise.
    MakeRecap {
        session_id: SessionId,
        #[serde(default)]
        asked: bool,
    },
    /// The owner has read the recap.
    CloseRecap {
        session_id: SessionId,
    },
    /// Takes back one action of the agent beyond its edits. Only the owner can.
    UndoAction {
        session_id: SessionId,
        call_id: ToolCallId,
    },
    /// Which chats work in a worktree of their own. The answer is
    /// [`AppEvent::WorktreesChanged`].
    ListWorktrees,
    /// Gives a chat a worktree with its first message, or takes that back before it.
    SetChatWorktree {
        session_id: SessionId,
        on: bool,
    },
    /// Whether new chats of the project get a worktree by themselves.
    SetWorktreesAlways {
        on: bool,
    },
    /// Writes into the project what changed in the worktree of a chat since the last time.
    BringWorktree {
        session_id: SessionId,
    },
    /// Takes what was brought last out of the project again.
    TakeBackWorktree {
        session_id: SessionId,
    },
    /// Removes the folder of a worktree. Its branch and its changes stay.
    RemoveWorktree {
        session_id: SessionId,
    },
    SelectSession {
        session_id: SessionId,
    },
    ListSessions {
        #[serde(default)]
        query: String,
        #[serde(default)]
        filter: SessionArchiveFilter,
        #[serde(default = "default_session_list_limit")]
        limit: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cursor: Option<String>,
    },
    InspectSession {
        session_id: SessionId,
    },
    SetSessionTitle {
        session_id: SessionId,
        title: String,
    },
    SetSessionPinned {
        session_id: SessionId,
        pinned: bool,
    },
    SetSessionArchived {
        session_id: SessionId,
        archived: bool,
    },
    SetGoal {
        objective: String,
        token_budget: Option<u64>,
        tool_budget: Option<u32>,
        time_budget_seconds: Option<u64>,
    },
    PauseGoal,
    ResumeGoal,
    ClearGoal,
    ConfigureGoalLimits {
        goal_id: GoalId,
        limits: [u64; 9],
    },
    ConfigureGoalCriteria {
        goal_id: GoalId,
        runners: Vec<VerificationRunnerId>,
        owner_attestation_required: bool,
    },
    AttestGoal {
        goal_id: GoalId,
        summary: String,
    },
    SuperviseGoal {
        goal_id: GoalId,
        iteration_limit: u32,
        elapsed_seconds: u64,
    },
    DeliverGoal {
        goal_id: GoalId,
        iteration_limit: u32,
        elapsed_seconds: u64,
    },
    ListToolCatalog,
    ListSkillCatalog,
    InspectSkill {
        name: String,
    },
    LoadAccounting,
    LoadRunDiagnostics {
        run_id: RunId,
    },
    LoadRunResult {
        run_id: RunId,
    },
    LoadInstructions {
        directory: String,
    },
    LoadContextSnapshot,
    CompactContext {
        deactivate: bool,
        #[serde(default)]
        ask: summary_ask::SummaryAsk,
    },
    /// Lets the model read the messages again that one summary stands for.
    TakeBackSummary {
        session_id: SessionId,
        summary_id: uuid::Uuid,
    },
    /// Where summaries start for one model. `None` is where they start for the others.
    SetCompactAt {
        profile_id: String,
        model: String,
        percent: Option<u8>,
    },
    ListExtensions,
    ProbeProvider {
        provider_id: String,
    },
    ListProviderProfiles,
    SaveProviderProfile {
        profile: ProviderProfile,
    },
    AddProviderPreset {
        preset_id: String,
    },
    /// Remove a provider from this project. The last one stays.
    RemoveProviderProfile {
        provider_id: String,
    },
    SelectProviderProfile {
        provider_id: String,
    },
    ListProviderModels {
        provider_id: String,
    },
    ListProviderPresets,
    /// Update one profile's default model without changing which provider is active.
    SelectProviderModel {
        provider_id: String,
        model: String,
    },
    /// Choose the provider and its default model together for this project.
    ActivateProviderModel {
        provider_id: String,
        model: String,
    },
    /// Uses another model of the selected provider for one session only.
    /// `None` goes back to the selected model. Held in memory and dropped when
    /// the session is archived, the provider or default model changes, or the
    /// app closes. It never changes permissions or the workspace policy.
    SetSessionModel {
        session_id: SessionId,
        model: Option<String>,
    },
    /// Publishes the local runtime's hardware presets and the chosen one.
    LoadLocalPresets,
    /// Publishes the composer drafts kept for this project.
    LoadDrafts,
    /// Saves the composer drafts. Text that holds a key-shaped string is
    /// dropped before it is saved.
    SaveDrafts {
        drafts: drafts::ComposerDrafts,
    },
    /// Chooses a local runtime hardware preset. `None` uses the one this
    /// computer suits.
    SetLocalPreset {
        preset: Option<String>,
    },
    SaveProviderBudget {
        profile_id: String,
        limits: [u64; 5],
    },
    /// Drops the saved budget, so the model's bundled defaults apply again.
    ResetProviderBudget {
        profile_id: String,
    },
    SaveProviderContext {
        profile_id: String,
        context_tokens: u32,
    },
    LoadOnboarding,
    BeginOnboarding,
    SetOnboardingGuidance {
        guidance: GuidanceLevel,
    },
    SetOnboardingProvider {
        provider_id: String,
    },
    SetOnboardingModel {
        provider_id: String,
        model: String,
    },
    SetOnboardingWorkspace {
        workspace: PathBuf,
    },
    SetOnboardingPermission {
        profile_id: String,
    },
    CompleteOnboarding,
    ListHarnessState,
    LoadBrowserStatus,
    LoadDesktopStatus,
    SetLocalBackendEnabled {
        enabled: bool,
    },
    SetHarnessModule {
        module_id: String,
        action: ModuleAction,
    },
    SelectHarnessProfile {
        profile_id: String,
    },
    SetSurfaceVisibility {
        surface: SurfaceId,
        visible: bool,
    },
    SetInspectorSurface {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        surface: Option<SurfaceId>,
    },
    SelectExecutionProfile {
        profile_id: String,
    },
    SetHarnessCapabilityEnabled {
        capability_id: String,
        enabled: bool,
    },
    /// Change one owner setting of an agent module. Needs local owner
    /// authority. An empty value removes the setting.
    SetModuleSetting {
        module_id: String,
        key: String,
        value: String,
    },
    /// Add an owner hook. Needs local owner authority, as for any change to
    /// module settings. Hooks never come from the repository or a remote client.
    AddAgentHook {
        hook: hooks::AgentHook,
    },
    /// Remove an owner hook by id. Needs local owner authority.
    RemoveAgentHook {
        hook_id: String,
    },
    /// Read the owner hooks of this project. Publishes `AgentHooksSnapshot`.
    ListAgentHooks,
    /// Look which language servers are on this computer. Starts none and publishes
    /// `CodeServersLoaded`.
    ListCodeServers,
    ListApprovalGrants,
    RevokeApprovalGrant {
        grant_id: GrantId,
    },
    /// Read what the owner allowed for longer than one run and did not take back.
    /// Publishes `StandingApprovalsLoaded`.
    ListStandingApprovals,
    /// Take back one answer of the owner, with every permission it covers.
    RevokeStandingApproval {
        audit_id: AuditId,
    },
    ListExecutionAudit {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<RunId>,
    },
    ListVerificationRunners,
    InspectVerificationRunners,
    ReviewProjectVerification {
        runner: VerificationRunnerId,
    },
    ApproveProjectVerification {
        runner: VerificationRunnerId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_binding: Option<Sha256Digest>,
    },
    LoadVerificationEvidence {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_id: Option<RunId>,
    },
    LoadTrajectory {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session_id: Option<SessionId>,
    },
    LoadChangeSet {
        run_id: RunId,
    },
    /// Every file change of a session, across all of its runs.
    LoadSessionChanges {
        session_id: SessionId,
    },
    /// One folder of the workspace, for the Files panel. `path` is relative
    /// to the workspace root; "" or "." is the root.
    ListWorkspaceDirectory {
        path: String,
    },
    /// The start of one text file of the workspace, for the Files panel.
    PreviewWorkspaceFile {
        path: String,
    },
    LoadUnifiedDiff {
        file_change_id: FileChangeId,
    },
    RequestRestore {
        file_change_id: FileChangeId,
    },
    LoadChangeRecovery,
    RetryChangeRecovery {
        operation_id: ChangeOperationId,
    },
    RequestRecoveryRestore {
        operation_id: ChangeOperationId,
    },
    SubmitTask {
        prompt: String,
    },
    SubmitTaskWithSkill {
        prompt: String,
        skill: String,
    },
    /// A task with pictures attached. Needs the Images module and a model
    /// that reads images. The pictures are not saved in the session.
    SubmitTaskWithImages {
        prompt: String,
        images: Vec<ImageAttachment>,
    },
    /// A task with files attached: pictures, text, code and PDFs. The files
    /// are saved with the session. Pictures also need the Images module and a
    /// model that reads images.
    SubmitTaskWithFiles {
        prompt: String,
        files: Vec<attachments::FileAttachment>,
    },
    SubmitTaskWithAnswerSchema {
        prompt: String,
        answer_schema: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expected_sha256: Option<Sha256Digest>,
    },
    /// Owner composer submission explicitly associated with the selected
    /// session's goal. The runtime rejects it when that goal is no longer
    /// the current active goal, so a cleared or replaced goal is never
    /// substituted.
    SubmitGoalTask {
        goal_id: GoalId,
        prompt: String,
    },
    /// Owner accepts the model's completion report and marks the goal complete.
    ConfirmGoalReport {
        goal_id: GoalId,
    },
    /// Owner rejects the model's completion report. The goal stays active.
    DismissGoalReport {
        goal_id: GoalId,
    },
    RequestTool {
        request: ToolRequest,
    },
    CancelRun {
        run_id: RunId,
    },
    /// Text for the active run, applied at its next model request. The same
    /// limits as `/steer` in the terminal apply.
    SteerRun {
        run_id: RunId,
        text: String,
    },
    ApproveTool {
        approval_id: ApprovalId,
        scope: ApprovalScope,
    },
    RejectTool {
        approval_id: ApprovalId,
    },
    ToggleSurface {
        surface: SurfaceId,
    },
    LoadUiPreferences,
    SetThinkingMode {
        mode: ui::ThinkingMode,
    },
    UpdateUiPreferences {
        patch: Box<UiPatch>,
    },
    LoadProviderUsage,
    /// Lists what can be imported from Claude Code, Codex and OpenCode.
    /// Reads only.
    ScanImports,
    /// Imports the ticked items of a fresh scan. MCP servers become drafts
    /// that are off, skills and commands become project skills. Grants nothing.
    ImportItems {
        ids: Vec<String>,
    },
    /// Lists the project's memory notes.
    ListMemory,
    /// The saved settings of every module. The owner's alone.
    LoadModuleSettings,
    /// Learning from corrections. The owner's alone, and local.
    LoadLearning,
    AddCorrection {
        correction: String,
        /// The commands that were right.
        expected: Vec<String>,
    },
    RemoveCorrection {
        case_id: i64,
    },
    /// A new version of the workflow. Without text the model proposes one.
    DraftWorkflow {
        text: Option<String>,
    },
    CompareWorkflow {
        revision_id: i64,
    },
    ApproveWorkflow {
        revision_id: i64,
        accept_regressions: bool,
    },
    RollBackWorkflow,
    /// The owner adds, edits or deletes a memory note. A note that looks like
    /// it holds a secret is refused.
    AddMemoryNote {
        text: String,
    },
    UpdateMemoryNote {
        id: i64,
        text: String,
    },
    DeleteMemoryNote {
        id: i64,
    },
    /// Reads a provider profile's account balance from the provider, when the
    /// owner asks. Only DeepSeek and OpenRouter report one.
    LoadProviderBalance {
        profile_id: String,
    },
    /// Reads what a provider profile reports about usage (allowance windows,
    /// an account balance, or both), when the owner opens Usage or a run
    /// finishes. Only providers with a known usage address report any.
    LoadUsage {
        profile_id: String,
    },
    /// Reads every custom usage source the owner added, each with its own
    /// saved key, on its own host.
    LoadUsageSources,
    /// Puts a project on the owner's list or takes it off. Its chats and settings
    /// stay, and opening its folder puts it back.
    SetProjectListed {
        workspace_root: String,
        listed: bool,
    },
    /// Sets a provider profile's monthly token limit, or clears it with
    /// `None`. New requests stop once the month's reported tokens reach it.
    SetProviderSpendLimit {
        profile_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        monthly_tokens: Option<u64>,
    },
    /// Sets the project's run budget: the tokens and seconds one run may use.
    /// The owner's setting; prompts, model output and JSONL clients cannot set it.
    SetRunBudget {
        budget: run_budget::RunBudget,
    },
    /// Reads the owner's limits: the tool limits in the data folder and the
    /// project's run budget.
    LoadLimits,
    /// Saves the owner's limits. Tool limits go to `tool-limits.json` in the
    /// data folder, never the workspace, and the run budget to the project.
    /// Values outside their ranges are refused. The owner's setting; prompts,
    /// model output and JSONL clients cannot set it, and it grants nothing.
    SaveLimits {
        tool_limits: tool_limits::ToolLimitOverrides,
        run_budget: run_budget::RunBudget,
    },
    /// Reads the owner's usage settings: prices and the status bar.
    LoadUsageSettings,
    /// Saves the owner's usage settings. Prices are typed by the owner, never
    /// fetched. The owner's setting; prompts and JSONL clients cannot set it.
    SaveUsageSettings {
        settings: usage_settings::UsageSettings,
    },
    /// Model per task: reads the project's tiers.
    LoadModelTiers,
    /// Replaces the project's tiers and the tier each step uses. The owner's
    /// setting; it changes which model answers, never what is allowed.
    SaveModelTiers {
        settings: model_tiers::ModelTierSettings,
    },
    /// The model that makes plans in this project, or the chat's own. Unlike a tier it
    /// can be on another provider, which then reads the chat.
    SetPlanModel {
        model: Option<model_tiers::ChosenModel>,
    },
    /// After how long the owner gets a recap on coming back to a session.
    SetRecapAfter {
        after: recap::RecapAfter,
    },
    RefreshGitStatus,
    LoadGitFileDiff {
        path: String,
    },
    BrowserNavigate {
        url: String,
    },
    /// Asks for the widgets of this project. Prompts, model output and JSONL clients
    /// can send none of the widget commands: the agent has a tool of its own, whose
    /// calls are approved.
    ListWidgets,
    /// Keeps a widget as the owner wrote it, or brings one back.
    SaveWidget {
        kept: Box<widgets::KeptWidget>,
    },
    MoveWidget {
        id: String,
        place: widgets::WidgetPlace,
        /// The widget it stands in front of. Without one it goes to the end.
        before: Option<String>,
        /// Where one that floats stands, in thousandths of the free room.
        at: Option<(u16, u16)>,
    },
    ShowWidgetEverywhere {
        id: String,
        on: bool,
    },
    RemoveWidget {
        id: String,
    },
    /// Reads the source of a widget, if that is allowed.
    RefreshWidget {
        id: String,
    },
    /// The owner's yes to exactly the command or page that a widget shows. Needs local
    /// authority, and ends when the widget reads something else.
    AllowWidget {
        id: String,
        source: widgets::WidgetSource,
    },
    SetLayout {
        profile: LayoutProfile,
    },
    ResetLayout,
}

#[deprecated(note = "use AppCommand; commands are shared by every frontend")]
pub type UiCommand = AppCommand;

/// Timing for one local model response. The server fields come from the
/// local llama.cpp server's own report. The first-token and total times are
/// measured by Argentum on this computer. A value nobody measured or reported
/// stays `None` and is shown as unavailable, never estimated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalResponseTiming {
    /// Prompt tokens the server processed in prefill.
    pub prompt_tokens: Option<u64>,
    pub prefill_ms: Option<f64>,
    pub prefill_tokens_per_second: Option<f64>,
    /// From sending the request to the first reasoning or answer text.
    pub first_token_ms: Option<f64>,
    pub output_tokens: Option<u64>,
    pub generation_ms: Option<f64>,
    pub generation_tokens_per_second: Option<f64>,
    /// From sending the request to the end of the response.
    pub total_ms: Option<f64>,
}

impl Eq for LocalResponseTiming {}

impl LocalResponseTiming {
    /// One line for people. Missing values read as unavailable.
    pub fn summary_line(&self) -> String {
        fn seconds(ms: Option<f64>) -> String {
            ms.map_or_else(
                || "unavailable".into(),
                |ms| format!("{:.2} s", ms / 1000.0),
            )
        }
        fn rate(value: Option<f64>) -> String {
            value.map_or_else(
                || "unavailable".into(),
                |value| format!("{value:.1} tokens/s"),
            )
        }
        fn count(value: Option<u64>) -> String {
            value.map_or_else(|| "unavailable".into(), |value| value.to_string())
        }
        format!(
            "Local model timing: prefill {} tokens in {} ({}); first token {}; output {} tokens, generation {} ({}); total {}",
            count(self.prompt_tokens),
            seconds(self.prefill_ms),
            rate(self.prefill_tokens_per_second),
            seconds(self.first_token_ms),
            count(self.output_tokens),
            seconds(self.generation_ms),
            rate(self.generation_tokens_per_second),
            seconds(self.total_ms),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppEvent {
    ExtensionOperationRecorded {
        run_id: RunId,
        receipt: Box<extensions::ExtensionOperationReceipt>,
    },
    SummaryTransportObserved {
        session_id: SessionId,
        run_id: RunId,
        request_id: Uuid,
        observation: context_summary::SummaryTransportObservation,
    },
    ContextCompactionCompleted {
        session_id: SessionId,
        operation_id: RunId,
        result: Box<context_summary::CompactionResult>,
    },
    /// The tokens one request beside the replies reported, such as the summary
    /// of a compaction, kept so usage totals and run details include it.
    CompactionUsageRecorded {
        session_id: SessionId,
        run_id: RunId,
        profile_id: String,
        /// The model that made the summary request, so side-work usage is
        /// attributed to its own model. Empty in events written before this.
        #[serde(default)]
        model: String,
        usage: goal_accounting::ObservedUsage,
        #[serde(default)]
        purpose: session_work::SideWork,
    },
    ContextCompactionProgress {
        session_id: SessionId,
        operation_id: RunId,
        phase: String,
    },
    GoalRequestAccounting {
        session_id: SessionId,
        run_id: RunId,
        charge: Box<goal_accounting::RequestCharge>,
        persistence: String,
    },
    ContextRequestAccounted {
        session_id: SessionId,
        run_id: RunId,
        request_id: Uuid,
        purpose: String,
        accounting: context_budget::RequestAccounting,
    },
    /// The older messages of a session were summed up for the model. Stored on
    /// its own, so it can be shown in the chat at any time.
    SessionCompacted(Box<session_work::CompactionMark>),
    /// Which model a step of a run used, and why. Journaled for run details.
    ModelStepChosen {
        session_id: SessionId,
        run_id: RunId,
        choice: model_tiers::StepModelChoice,
    },
    ModelRequestAttempt {
        session_id: SessionId,
        run_id: RunId,
        request_id: Uuid,
        purpose: String,
        attempt: u8,
        max_attempts: u8,
        outcome: String,
        error_class: Option<String>,
        status: Option<u16>,
        planned_delay_ms: Option<u64>,
        stop_reason: Option<String>,
    },
    /// A provider's rate limit is close to its end. Shown once per run.
    ProviderLimitWarning {
        session_id: SessionId,
        run_id: RunId,
        profile_id: String,
        window: String,
        remaining: u64,
        limit: u64,
        resets_at_unix_seconds: Option<u64>,
    },
    /// A provider's rate limit is used up, so the run stopped before its next
    /// request. The owner can wait for the reset and continue, switch model,
    /// or stop. Waiting still keeps to the goal budgets, the spend limit and
    /// approvals.
    ProviderLimitReached {
        session_id: SessionId,
        run_id: RunId,
        profile_id: String,
        window: String,
        resets_at_unix_seconds: Option<u64>,
    },
    /// The run moved to another model configured on the same provider, because
    /// its model was overloaded or retired. Permissions do not change.
    ModelFallback {
        session_id: SessionId,
        run_id: RunId,
        from_model: String,
        to_model: String,
        reason: String,
    },
    /// A model-written session title was not used, so the title from the
    /// first prompt stays. `reason` is fixed text and names no content.
    SessionTitleKept {
        session_id: SessionId,
        run_id: RunId,
        reason: String,
    },
    /// Timing for one completed local model response.
    LocalResponseTiming {
        session_id: SessionId,
        run_id: RunId,
        request_id: Uuid,
        timing: Box<LocalResponseTiming>,
    },
    /// An action can be taken back now, or was.
    ActionUndoChanged {
        session_id: SessionId,
        undo: undo::ActionUndo,
    },
    /// Which chats work in a worktree of their own.
    WorktreesChanged(worktrees::Worktrees),
    /// Changes went from a worktree into the project, or out of it again.
    WorktreeBrought(worktrees::BroughtChanges),
    SteeringChanged(SteeringStatus),
    PlatformAuthorityChanged(PlatformAuthoritySnapshot),
    WorkspaceStateLoaded(WorkspaceSnapshot),
    ConversationSnapshotLoaded(ConversationSnapshot),
    /// The recap of a session was made or closed, or one that was asked for failed.
    RecapChanged {
        session_id: SessionId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recap: Option<recap::Recap>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    GoalSnapshotLoaded {
        session_id: SessionId,
        goal: Option<Box<Goal>>,
    },
    GoalInvocationSnapshot {
        session_id: SessionId,
        invocation: Option<goal_supervision::GoalInvocationStatus>,
    },
    ToolCatalogSnapshot {
        tools: Vec<ToolDescriptor>,
    },
    SkillCatalogSnapshot {
        skills: Vec<SkillSummaryView>,
        complete: bool,
    },
    SkillInspectionSnapshot {
        inspection: SkillInspectionView,
    },
    ModuleSettingsSnapshot {
        settings: modules::ModuleSettings,
    },
    LearningSnapshot {
        state: Box<learning::LearningState>,
        /// Model requests the next comparison can take at most.
        most_requests: u64,
        notice: Option<String>,
        refused: bool,
        /// The model operation still running. Cancelling this run stops it.
        operation: Option<RunId>,
    },
    MemorySnapshot {
        notes: Vec<memory::MemoryNote>,
        /// What the last change did, or why it was refused.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<String>,
        /// True when the last change was refused and nothing changed.
        #[serde(default)]
        refused: bool,
    },
    ImportScanSnapshot {
        items: Vec<imports::ImportItemView>,
        problems: Vec<String>,
        /// Filled after an import, one entry per ticked item.
        results: Vec<imports::ImportResultView>,
    },
    AccountingSnapshot {
        session_id: SessionId,
        goal_id: Option<GoalId>,
        objective: String,
        state: String,
        summary: String,
        counters: String,
        available: String,
        runs: Vec<RecordLine>,
        requests: Vec<RecordLine>,
        runs_truncated: bool,
        requests_truncated: bool,
    },
    RunDiagnosticsSnapshot {
        run_id: RunId,
        state: String,
        summary: String,
        records: Vec<RecordLine>,
        error: String,
    },
    RunResultSnapshot {
        run_id: RunId,
        result: Option<Box<final_result::FinalRunResult>>,
        error: String,
    },
    InstructionsSnapshot {
        summary: String,
        documents: Vec<RecordLine>,
        selections: Vec<RecordLine>,
        error: String,
    },
    ContextSnapshotLoaded {
        summary: String,
        records: Vec<RecordLine>,
        error: String,
    },
    ExtensionStatusSnapshot {
        entries: Vec<RecordLine>,
        receipts: Vec<RecordLine>,
        receipts_truncated: bool,
        error: String,
    },
    ActiveRunsSnapshot {
        runs: Vec<ActiveRunState>,
    },
    ProjectCreated(Project),
    SessionCreated(Session),
    SessionForked(SessionForkSnapshot),
    SessionMetadataChanged {
        session_id: SessionId,
        title: String,
        pinned: bool,
        archived: bool,
    },
    SessionListLoaded(SessionListSnapshot),
    SessionRowUpdated(SessionListRow),
    TaskAccepted(Task),
    AnswerContractAccepted {
        run_id: RunId,
        source: final_result::AnswerContractSource,
        validator_version: u16,
    },
    AnswerContractEvaluated {
        run_id: RunId,
        evaluation: final_result::AnswerContractEvaluation,
    },
    PlanUpdated {
        run_id: RunId,
        steps: Vec<PlanStep>,
    },
    /// The agent asked the owner something, and the run ends to wait for
    /// the answer, which arrives as the owner's next message.
    QuestionAsked {
        run_id: RunId,
        /// The first question, and its answers to choose from.
        question: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
        /// All of them. A record from before version 0.2.0 has only the first.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        questions: Vec<questions::AskedQuestion>,
    },
    RunStatusChanged {
        run_id: RunId,
        lifecycle: TaskLifecycle,
    },
    AssistantDelta {
        run_id: RunId,
        text: String,
    },
    AssistantReasoningDelta {
        run_id: RunId,
        text: String,
    },
    ModelUsageUpdated {
        session_id: SessionId,
        run_id: RunId,
        profile_id: String,
        model: String,
        usage: ModelUsage,
    },
    ToolStarted(ToolTrace),
    ToolFinished(ToolTrace),
    ApprovalRequested(ApprovalRequest),
    ApprovalResolved {
        approval_id: ApprovalId,
        approved: bool,
    },
    ApprovalGrantIssued(ApprovalGrantRecord),
    ApprovalGrantRevoked {
        grant_id: GrantId,
        revoked_at: OffsetDateTime,
    },
    ApprovalGrantsSnapshot {
        grants: Vec<ApprovalGrantRecord>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        coverage: Option<ApprovalGrantHistoryCoverage>,
    },
    StandingApprovalsLoaded {
        approvals: Vec<StandingApproval>,
    },
    CodeServersLoaded {
        servers: Vec<code::CodeServer>,
    },
    AgentHooksSnapshot {
        hooks: Vec<hooks::AgentHook>,
    },
    ExecutionAuditRecorded(ExecutionAuditRecord),
    ExecutionAuditSnapshot {
        records: Vec<ExecutionAuditRecord>,
    },
    ChangeSetReady(ChangeSet),
    /// A plain description of a tool call for the owner's screen. Never stored, because
    /// it can include command text that the audit trail deliberately leaves out.
    ToolActivity {
        run_id: RunId,
        tool_call_id: ToolCallId,
        text: String,
    },
    FileChangeRecorded(FileChangeRecord),
    ChangeSetSnapshotLoaded(ChangeSetSnapshot),
    /// One folder of the workspace: folders first, then files, by name.
    WorkspaceDirectoryLoaded {
        path: String,
        entries: Vec<WorkspaceEntry>,
        truncated: bool,
    },
    /// A file's text, or why it cannot be shown.
    WorkspaceFilePreviewLoaded {
        path: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// Every file change of a session, oldest first. `truncated` is true when
    /// older changes were left out to stay within the limit.
    SessionChangesLoaded {
        session_id: SessionId,
        files: Vec<FileChangeRecord>,
        truncated: bool,
    },
    UnifiedDiffLoaded(UnifiedDiffSnapshot),
    /// Comes right after the approval it belongs to.
    ApprovalPreview {
        approval_id: ApprovalId,
        run_id: RunId,
        changes: Vec<ChangePreview>,
    },
    RestoreCompleted(RestoreResult),
    ChangeRecoverySnapshotLoaded(ChangeRecoverySnapshot),
    ChangeRecoveryResolved {
        operation_id: ChangeOperationId,
        state: ChangeRecoveryState,
    },
    VerificationCompleted {
        run_id: RunId,
        passed: bool,
        summary: String,
    },
    VerificationEvidenceRecorded(VerificationEvidence),
    SupplementalCheckRecorded(supplemental::SupplementalCheckReceipt),
    VerificationEvidenceSnapshot {
        evidence: Vec<VerificationEvidence>,
        /// Freshness computed by the runtime against the current workspace
        /// input contract, in the same order as `evidence`.
        #[serde(default)]
        freshness: Vec<bool>,
    },
    VerificationRunnersSnapshot {
        runners: Vec<VerificationRunnerId>,
    },
    VerificationRunnerInspectionSnapshot {
        runners: Vec<VerificationRunnerInspection>,
    },
    VerificationRunnerReviewSnapshot {
        review: VerificationRunnerReview,
    },
    ProviderStatus(ProviderStatus),
    ProviderCredentialStatus {
        provider_id: String,
        configured: bool,
    },
    ProviderProfilesSnapshot {
        profiles: Vec<ProviderProfile>,
    },
    ProviderModelsSnapshot {
        provider_id: String,
        models: Vec<ProviderModel>,
        selected_model: String,
        #[serde(default)]
        source: ProviderCatalogSource,
    },
    ProviderPresetsSnapshot {
        presets: Vec<ProviderPresetSummary>,
    },
    ProviderBudgetSnapshot {
        profile_id: String,
        budget: Option<context_budget::ModelBudget>,
        error: String,
        save_completed: bool,
    },
    ProviderContextSnapshot {
        profile_id: String,
        available: bool,
        context_tokens: u32,
        choices: Vec<u32>,
        error: String,
        save_completed: bool,
    },
    BrowserStatusSnapshot {
        extensions_built: bool,
        configured: bool,
        saved_active: bool,
        definition_ready: bool,
        readiness_detail: String,
        allowed_tools: Vec<String>,
        qualification: String,
    },
    DesktopStatusSnapshot {
        built: bool,
        available: bool,
        capability_enabled: bool,
        capability_availability: String,
        reason: String,
        tools: Vec<DesktopToolSummary>,
    },
    OnboardingSnapshotLoaded(OnboardingSnapshot),
    TrajectoryEntryRecorded {
        session_id: SessionId,
        entry: TrajectoryEntry,
    },
    TrajectorySnapshotLoaded(TrajectorySnapshot),
    HarnessSnapshotLoaded(HarnessSnapshot),
    LayoutChanged(LayoutProfile),
    UiPreferencesLoaded {
        preferences: Box<UiPreferences>,
        source: UiChangeSource,
        summary: String,
        undo: Option<Box<UiPatch>>,
    },
    /// A provider's account balance, `None` when it reports none, or why it
    /// could not be read.
    ProviderBalanceLoaded {
        profile_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        balance: Option<AccountBalance>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        error: String,
    },
    /// What a provider reports about usage: allowance windows, an account
    /// balance, or both, in one report. `report` is `None` when the provider
    /// reports none (another provider, or a key the provider does not give
    /// usage to), and `error` says why a read failed.
    UsageLoaded {
        profile_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        report: Option<UsageReport>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        error: String,
    },
    /// The latest read of every custom usage source the owner added.
    UsageSourcesLoaded {
        readings: Vec<usage_settings::UsageSourceReading>,
    },
    UsageSettingsLoaded {
        settings: usage_settings::UsageSettings,
    },
    /// The owner's limits as runs use them now.
    LimitsLoaded {
        /// Models that are summarized at a point of their own.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        compact_at: Vec<run_budget::CompactPoint>,
        /// The values saved in `tool-limits.json`. An unset value follows the
        /// model's context window.
        tool_limits: tool_limits::ToolLimitOverrides,
        /// Values given with `--tool-limit` when Argentum started. They
        /// replace the saved ones until it closes.
        command_line: tool_limits::ToolLimitOverrides,
        run_budget: run_budget::RunBudget,
        /// False when there is no data folder to save tool limits in, as with
        /// an in-memory store.
        can_save_tool_limits: bool,
    },
    DraftsLoaded {
        drafts: drafts::ComposerDrafts,
    },
    /// The model a session uses instead of the selected one, or `None` when it
    /// uses the selected model.
    SessionModelChanged {
        session_id: SessionId,
        profile_id: String,
        model: Option<String>,
    },
    /// The local runtime's hardware presets as `(id, label)`, the one the
    /// owner chose, and the one this computer suits.
    LocalPresetsLoaded {
        presets: Vec<(String, String)>,
        chosen: Option<String>,
        suggested: String,
    },
    ModelTiersLoaded {
        settings: model_tiers::ModelTierSettings,
        /// Profiles a tier can use, as `(id, label)`.
        profiles: Vec<(String, String)>,
        /// The profile runs use now. Only tiers on it apply inside a run.
        #[serde(default)]
        selected_profile_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan_model: Option<model_tiers::ChosenModel>,
        #[serde(default)]
        recap_after: recap::RecapAfter,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<String>,
        #[serde(default)]
        refused: bool,
    },
    ProviderUsageLoaded {
        rows: Vec<ProviderUsageRow>,
        #[serde(default)]
        daily: Vec<UsageDayRow>,
        #[serde(default)]
        projects: Vec<ProjectOverview>,
    },
    GitStatusLoaded(GitStatusSnapshot),
    GitDiffLoaded(GitDiffSnapshot),
    BrowserPageLoaded(BrowserPage),
    /// The widgets of this project in their order, and what was changed last.
    WidgetsLoaded {
        widgets: Vec<widgets::KeptWidget>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        change: Option<widgets::WidgetChange>,
    },
    WidgetRead(Box<widgets::WidgetReading>),
    Error {
        message: String,
        recoverable: bool,
    },
    RunError {
        session_id: SessionId,
        run_id: RunId,
        message: String,
        recoverable: bool,
        /// A stable run failure code (see `final_result::run_failure`). Absent on older records.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
}

impl AppEvent {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::ContextCompactionCompleted { .. } => "context_compaction_completed",
            Self::CompactionUsageRecorded { .. } => "compaction_usage_recorded",
            Self::SummaryTransportObserved { .. } => "summary_transport_observed",
            Self::ContextCompactionProgress { .. } => "context_compaction_progress",
            Self::GoalRequestAccounting { .. } => "goal_request_accounting",
            Self::ContextRequestAccounted { .. } => "context_request_accounted",
            Self::ModelRequestAttempt { .. } => "model_request_attempt",
            Self::ProviderLimitWarning { .. } => "provider_limit_warning",
            Self::ProviderLimitReached { .. } => "provider_limit_reached",
            Self::ModelFallback { .. } => "model_fallback",
            Self::SessionTitleKept { .. } => "session_title_kept",
            Self::SessionCompacted(_) => "session_compacted",
            Self::LocalResponseTiming { .. } => "local_response_timing",
            Self::ModelStepChosen { .. } => "model_step_chosen",
            Self::SteeringChanged(_) => "steering_changed",
            Self::PlatformAuthorityChanged(_) => "platform_authority_changed",
            Self::WorkspaceStateLoaded(_) => "workspace_state_loaded",
            Self::ConversationSnapshotLoaded(_) => "conversation_snapshot_loaded",
            Self::RecapChanged { .. } => "recap_changed",
            Self::ActionUndoChanged { .. } => "action_undo_changed",
            Self::WorktreesChanged(_) => "worktrees_changed",
            Self::WorktreeBrought(_) => "worktree_brought",
            Self::GoalSnapshotLoaded { .. } => "goal_snapshot_loaded",
            Self::GoalInvocationSnapshot { .. } => "goal_invocation_snapshot",
            Self::ToolCatalogSnapshot { .. } => "tool_catalog_snapshot",
            Self::SkillCatalogSnapshot { .. } => "skill_catalog_snapshot",
            Self::ImportScanSnapshot { .. } => "import_scan_snapshot",
            Self::MemorySnapshot { .. } => "memory_snapshot",
            Self::LearningSnapshot { .. } => "learning_snapshot",
            Self::ModuleSettingsSnapshot { .. } => "module_settings_snapshot",
            Self::SkillInspectionSnapshot { .. } => "skill_inspection_snapshot",
            Self::AccountingSnapshot { .. } => "accounting_snapshot",
            Self::RunDiagnosticsSnapshot { .. } => "run_diagnostics_snapshot",
            Self::RunResultSnapshot { .. } => "run_result_snapshot",
            Self::InstructionsSnapshot { .. } => "instructions_snapshot",
            Self::ContextSnapshotLoaded { .. } => "context_snapshot_loaded",
            Self::ExtensionStatusSnapshot { .. } => "extension_status_snapshot",
            Self::ActiveRunsSnapshot { .. } => "active_runs_snapshot",
            Self::ProjectCreated(_) => "project_created",
            Self::SessionCreated(_) => "session_created",
            Self::SessionForked(_) => "session_forked",
            Self::SessionMetadataChanged { .. } => "session_metadata_changed",
            Self::SessionListLoaded(_) => "session_list_loaded",
            Self::SessionRowUpdated(_) => "session_row_updated",
            Self::TaskAccepted(_) => "task_accepted",
            Self::AnswerContractAccepted { .. } => "answer_contract_accepted",
            Self::AnswerContractEvaluated { .. } => "answer_contract_evaluated",
            Self::PlanUpdated { .. } => "plan_updated",
            Self::QuestionAsked { .. } => "question_asked",
            Self::RunStatusChanged { .. } => "run_status_changed",
            Self::AssistantDelta { .. } => "assistant_delta",
            Self::AssistantReasoningDelta { .. } => "assistant_reasoning_delta",
            Self::UiPreferencesLoaded { .. } => "ui_preferences_loaded",
            Self::ProviderUsageLoaded { .. } => "provider_usage_loaded",
            Self::ModelTiersLoaded { .. } => "model_tiers_loaded",
            Self::UsageSettingsLoaded { .. } => "usage_settings_loaded",
            Self::LimitsLoaded { .. } => "limits_loaded",
            Self::SessionModelChanged { .. } => "session_model_changed",
            Self::DraftsLoaded { .. } => "drafts_loaded",
            Self::LocalPresetsLoaded { .. } => "local_presets_loaded",
            Self::ProviderBalanceLoaded { .. } => "provider_balance_loaded",
            Self::UsageLoaded { .. } => "usage_loaded",
            Self::UsageSourcesLoaded { .. } => "usage_sources_loaded",
            Self::GitStatusLoaded(_) => "git_status_loaded",
            Self::GitDiffLoaded(_) => "git_diff_loaded",
            Self::BrowserPageLoaded(_) => "browser_page_loaded",
            Self::WidgetsLoaded { .. } => "widgets_loaded",
            Self::WidgetRead(_) => "widget_read",
            Self::ModelUsageUpdated { .. } => "model_usage_updated",
            Self::ToolStarted(_) => "tool_started",
            Self::ToolFinished(_) => "tool_finished",
            Self::ExtensionOperationRecorded { .. } => "extension_operation_recorded",
            Self::ApprovalRequested(_) => "approval_requested",
            Self::ApprovalResolved { .. } => "approval_resolved",
            Self::ApprovalGrantIssued(_) => "approval_grant_issued",
            Self::ApprovalGrantRevoked { .. } => "approval_grant_revoked",
            Self::ApprovalGrantsSnapshot { .. } => "approval_grants_snapshot",
            Self::StandingApprovalsLoaded { .. } => "standing_approvals_loaded",
            Self::CodeServersLoaded { .. } => "code_servers_loaded",
            Self::AgentHooksSnapshot { .. } => "agent_hooks_snapshot",
            Self::ExecutionAuditRecorded(_) => "execution_audit_recorded",
            Self::ExecutionAuditSnapshot { .. } => "execution_audit_snapshot",
            Self::ChangeSetReady(_) => "change_set_ready",
            Self::ToolActivity { .. } => "tool_activity",
            Self::FileChangeRecorded(_) => "file_change_recorded",
            Self::ChangeSetSnapshotLoaded(_) => "change_set_snapshot_loaded",
            Self::SessionChangesLoaded { .. } => "session_changes_loaded",
            Self::WorkspaceDirectoryLoaded { .. } => "workspace_directory_loaded",
            Self::WorkspaceFilePreviewLoaded { .. } => "workspace_file_preview_loaded",
            Self::UnifiedDiffLoaded(_) => "unified_diff_loaded",
            Self::ApprovalPreview { .. } => "approval_preview",
            Self::RestoreCompleted(_) => "restore_completed",
            Self::ChangeRecoverySnapshotLoaded(_) => "change_recovery_snapshot_loaded",
            Self::ChangeRecoveryResolved { .. } => "change_recovery_resolved",
            Self::VerificationCompleted { .. } => "verification_completed",
            Self::VerificationEvidenceRecorded(_) => "verification_evidence_recorded",
            Self::SupplementalCheckRecorded(_) => "supplemental_check_recorded",
            Self::VerificationEvidenceSnapshot { .. } => "verification_evidence_snapshot",
            Self::VerificationRunnersSnapshot { .. } => "verification_runners_snapshot",
            Self::VerificationRunnerInspectionSnapshot { .. } => {
                "verification_runner_inspection_snapshot"
            }
            Self::VerificationRunnerReviewSnapshot { .. } => "verification_runner_review_snapshot",
            Self::ProviderStatus(_) => "provider_status",
            Self::ProviderCredentialStatus { .. } => "provider_credential_status",
            Self::ProviderProfilesSnapshot { .. } => "provider_profiles_snapshot",
            Self::ProviderModelsSnapshot { .. } => "provider_models_snapshot",
            Self::ProviderPresetsSnapshot { .. } => "provider_presets_snapshot",
            Self::ProviderBudgetSnapshot { .. } => "provider_budget_snapshot",
            Self::ProviderContextSnapshot { .. } => "provider_context_snapshot",
            Self::BrowserStatusSnapshot { .. } => "browser_status_snapshot",
            Self::DesktopStatusSnapshot { .. } => "desktop_status_snapshot",
            Self::OnboardingSnapshotLoaded(_) => "onboarding_snapshot_loaded",
            Self::TrajectoryEntryRecorded { .. } => "trajectory_entry_recorded",
            Self::TrajectorySnapshotLoaded(_) => "trajectory_snapshot_loaded",
            Self::HarnessSnapshotLoaded(_) => "harness_snapshot_loaded",
            Self::LayoutChanged(_) => "layout_changed",
            Self::Error { .. } => "error",
            Self::RunError { .. } => "run_error",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_page_cursor_requires_typed_scope_and_rejects_overflow() {
        let cursor = ChangePageCursor {
            project_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            stamp: 1000,
            sequence: 7,
            id: Uuid::new_v4(),
        };
        let text = serde_json::to_string(&cursor).unwrap();
        assert!(text.len() <= 512);
        assert_eq!(
            serde_json::from_str::<ChangePageCursor>(&text).unwrap(),
            cursor
        );
        let value = serde_json::to_value(&cursor).unwrap();
        for field in [
            "project_id",
            "session_id",
            "run_id",
            "stamp",
            "sequence",
            "id",
        ] {
            let mut missing = value.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<ChangePageCursor>(missing).is_err());
        }
        let mut extra = value.clone();
        extra["workspace"] = serde_json::json!("foreign");
        assert!(serde_json::from_value::<ChangePageCursor>(extra).is_err());
        for field in ["stamp", "sequence"] {
            let mut overflow = value.clone();
            overflow[field] = serde_json::json!(u64::MAX);
            assert!(serde_json::from_value::<ChangePageCursor>(overflow).is_err());
        }
    }

    #[test]
    fn default_local_profile_uses_current_compact_qwen() {
        let profile = ProviderProfile::default_llama_cpp();

        assert_eq!(DEFAULT_LLAMA_CPP_MODEL, "Qwen3.5-0.8B-Q8_0.gguf");
        assert_eq!(profile.model, DEFAULT_LLAMA_CPP_MODEL);
        assert_eq!(profile.endpoint, "local://llama-cpp/");
    }

    #[test]
    fn provider_status_deserializes_legacy_protocol_without_profile_id() {
        let status: ProviderStatus = serde_json::from_value(serde_json::json!({
            "kind": "LocalLmStudio",
            "label": "LM Studio",
            "endpoint": "http://127.0.0.1:1234/v1/",
            "connected": false,
            "detail": "Model: local-model"
        }))
        .expect("legacy provider status");

        assert!(status.profile_id.is_empty());
    }

    #[test]
    fn provider_credential_status_event_serializes_without_a_secret_field() {
        let event = AppEvent::ProviderCredentialStatus {
            provider_id: "deepseek".into(),
            configured: true,
        };

        let json = serde_json::to_string(&event).expect("serialize status");

        assert!(json.contains("deepseek"));
        assert!(json.contains("\"configured\":true"));
        assert!(!json.contains("api_key"));
        assert!(!json.contains("credential_value"));
        assert!(!json.contains("deepseek-secret-fixture"));
    }

    #[test]
    fn legacy_change_set_ready_event_remains_decodable() {
        let run_id = Uuid::new_v4();
        let event: AppEvent = serde_json::from_value(serde_json::json!({
            "ChangeSetReady": {
                "run_id": run_id,
                "files_changed": 0,
                "additions": 0,
                "removals": 0,
                "verification_ready": false
            }
        }))
        .expect("legacy change summary event");

        assert!(matches!(
            event,
            AppEvent::ChangeSetReady(ChangeSet {
                run_id: stored_run_id,
                files_changed: 0,
                additions: 0,
                removals: 0,
                verification_ready: false,
            }) if stored_run_id == run_id
        ));
    }

    #[test]
    fn file_change_events_are_metadata_only() {
        let private_bytes = b"private-file-snapshot-should-never-serialize";
        let event = AppEvent::FileChangeRecorded(FileChangeRecord {
            id: Uuid::new_v4(),
            change_set_id: Uuid::new_v4(),
            project_id: Uuid::new_v4(),
            session_id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            revision: 1,
            relative_path: "src/lib.rs".into(),
            kind: FileChangeKind::Modified,
            origin: FileChangeOrigin::ToolCall,
            before: Some(FileSnapshotRef {
                digest: Sha256Digest("11".repeat(32)),
                size_bytes: private_bytes.len() as u64,
                retained: true,
            }),
            after: Some(FileSnapshotRef {
                digest: Sha256Digest("22".repeat(32)),
                size_bytes: 3,
                retained: true,
            }),
            additions: 1,
            removals: 1,
            line_count_availability: LineCountAvailability::Unknown,
            restored_from: None,
            created_at: now(),
        });

        let encoded = serde_json::to_vec(&event).expect("file change event JSON");
        assert!(!encoded
            .windows(private_bytes.len())
            .any(|window| window == private_bytes));
        assert!(!String::from_utf8(encoded)
            .expect("event utf-8")
            .contains("blob_bytes"));
    }

    #[test]
    fn conversation_message_deserializes_without_additive_model_metadata() {
        let message: ConversationMessage = serde_json::from_value(serde_json::json!({
            "id": Uuid::new_v4(),
            "project_id": Uuid::new_v4(),
            "session_id": Uuid::new_v4(),
            "run_id": Uuid::new_v4(),
            "role": "assistant",
            "text": "legacy answer",
            "status": "complete",
            "created_at": now(),
        }))
        .expect("legacy conversation message");

        assert!(message.reasoning.is_empty());
        assert!(message.usage.is_none());
        assert!(message.profile_id.is_empty());
        assert!(message.model.is_empty());
    }

    #[test]
    fn additive_run_events_preserve_session_and_run_identity() {
        let session_id = Uuid::new_v4();
        let run_id = Uuid::new_v4();
        let events = [
            AppEvent::ActiveRunsSnapshot {
                runs: vec![ActiveRunState {
                    session_id,
                    run_id,
                    lifecycle: TaskLifecycle::WaitingForApproval,
                }],
            },
            AppEvent::RunError {
                session_id,
                run_id,
                message: "bounded failure".into(),
                recoverable: true,
                code: Some("runtime_failure".into()),
            },
        ];

        for event in events {
            let encoded = serde_json::to_vec(&event).expect("serialize event");
            let decoded: AppEvent = serde_json::from_slice(&encoded).expect("deserialize event");
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn model_catalog_reasoning_and_usage_events_are_additive_and_profile_scoped() {
        let session_id = Uuid::new_v4();
        let run_id = Uuid::new_v4();
        let events = [
            AppEvent::ProviderModelsSnapshot {
                provider_id: "deepseek".into(),
                models: vec![ProviderModel {
                    inputs: None,
                    release_date: None,
                    canonical_id: None,
                    id: "deepseek-chat".into(),
                    label: "DeepSeek Chat".into(),
                    context_window_tokens: Some(65_536),
                    thinking_levels: Vec::new(),
                    maximum_output_tokens: None,
                    free: None,
                    supports_tools: None,
                }],
                selected_model: "deepseek-chat".into(),
                source: ProviderCatalogSource::Live,
            },
            AppEvent::AssistantReasoningDelta {
                run_id,
                text: "bounded reasoning".into(),
            },
            AppEvent::ModelUsageUpdated {
                session_id,
                run_id,
                profile_id: "deepseek".into(),
                model: "deepseek-chat".into(),
                usage: ModelUsage {
                    input_tokens: 10,
                    output_tokens: 5,
                    total_tokens: 15,
                    reasoning_tokens: Some(2),
                    cached_input_tokens: Some(3),
                    context_window_tokens: Some(65_536),
                    turn_total: None,
                },
            },
        ];

        for event in &events {
            let value = serde_json::to_value(event).expect("serialized event");
            let parsed = serde_json::from_value::<AppEvent>(value).expect("parsed event");
            assert_eq!(&parsed, event);
        }
        assert_eq!(events[0].kind(), "provider_models_snapshot");
        assert_eq!(events[1].kind(), "assistant_reasoning_delta");
        assert_eq!(events[2].kind(), "model_usage_updated");
    }

    #[test]
    fn trajectory_command_and_snapshot_are_additive_and_session_scoped() {
        let session_id = Uuid::new_v4();
        let run_id = Uuid::new_v4();
        let command = AppCommand::LoadTrajectory {
            session_id: Some(session_id),
        };
        let event = AppEvent::TrajectorySnapshotLoaded(TrajectorySnapshot {
            session_id,
            entries: vec![TrajectoryEntry {
                sequence: 7,
                run_id: Some(run_id),
                kind: TrajectoryKind::Lifecycle,
                state: TrajectoryState::Success,
                title: "Complete".into(),
                detail: "Run lifecycle changed.".into(),
                occurred_at: now(),
            }],
            truncated: false,
        });

        let command_value = serde_json::to_value(&command).expect("serialized command");
        assert_eq!(command_value["kind"], "load_trajectory");
        assert_eq!(command_value["session_id"], session_id.to_string());
        assert_eq!(
            serde_json::from_value::<AppCommand>(command_value).expect("parsed command"),
            command
        );

        let event_value = serde_json::to_value(&event).expect("serialized event");
        assert_eq!(
            serde_json::from_value::<AppEvent>(event_value).expect("parsed event"),
            event
        );
        assert_eq!(event.kind(), "trajectory_snapshot_loaded");
    }

    #[test]
    fn inspector_surface_command_round_trips_additively() {
        for value in [
            serde_json::json!({
                "kind": "set_inspector_surface",
                "surface": "Trajectory"
            }),
            serde_json::json!({"kind": "set_inspector_surface"}),
        ] {
            let command = serde_json::from_value::<AppCommand>(value.clone())
                .expect("inspector surface command");
            let encoded = serde_json::to_value(command).expect("serialized command");
            assert_eq!(encoded, value);
        }
    }

    #[test]
    fn legacy_layouts_default_to_the_standard_harness_profile() {
        let value = serde_json::json!({
            "density": "Comfortable",
            "visible": {
                "Conversation": true,
                "Plan": true,
                "Changes": false,
                "Files": false,
                "Terminal": false,
                "Preview": false,
                "Activity": false,
                "Approvals": false
            },
            "widths": {}
        });
        let layout: LayoutProfile = serde_json::from_value(value).expect("legacy layout");
        assert_eq!(layout.harness_profile_id, "standard");
    }

    #[test]
    fn legacy_layouts_keep_what_used_to_be_permanent() {
        let layout: LayoutProfile = serde_json::from_value(serde_json::json!({
            "density": "Comfortable",
            "visible": { "Conversation": true },
            "widths": {}
        }))
        .expect("legacy layout");
        for surface in EVERYDAY_SURFACES {
            assert_eq!(layout.visible.get(&surface), Some(&true), "{surface:?}");
        }
        // A new project starts with them too, and what is then hidden stays hidden.
        let mut fresh = LayoutProfile::default();
        assert_eq!(fresh.harness_profile_id, "standard");
        assert_eq!(fresh.visible.get(&SurfaceId::Sessions), Some(&true));
        fresh.visible.insert(SurfaceId::Sessions, false);
        let saved = serde_json::to_string(&fresh).expect("save");
        let reloaded: LayoutProfile = serde_json::from_str(&saved).expect("reload");
        assert_eq!(reloaded, fresh);
    }

    /// Before 0.2.0 a new project showed only the conversation. Hiding was not a choice.
    #[test]
    fn a_layout_of_an_older_version_shows_the_everyday_parts_once() {
        let mut older = serde_json::to_value(LayoutProfile::default()).expect("a layout");
        let fields = older.as_object_mut().expect("fields");
        fields.remove("layout_version");
        fields.insert("harness_profile_id".into(), "focused".into());
        for (_, shown) in fields["visible"].as_object_mut().expect("surfaces") {
            *shown = false.into();
        }
        let layout: LayoutProfile = serde_json::from_value(older).expect("an older layout");
        assert_eq!(layout.harness_profile_id, "standard");
        for (surface, shown) in &layout.visible {
            let starts = EVERYDAY_SURFACES.contains(surface) || PANEL_SURFACES.contains(surface);
            assert_eq!(*shown, starts, "{surface:?}");
        }
        // What was hidden in a layout that already had the everyday parts was a choice.
        let mut second = serde_json::to_value(LayoutProfile::default()).expect("a layout");
        second["layout_version"] = 2.into();
        second["visible"]["Sessions"] = false.into();
        second["visible"]["Files"] = false.into();
        let layout: LayoutProfile = serde_json::from_value(second).expect("the second layout");
        assert!(!layout.visible[&SurfaceId::Sessions]);
        assert!(layout.visible[&SurfaceId::Files]);
    }

    #[test]
    fn surface_ids_round_trip() {
        for surface in SurfaceId::ALL {
            assert_eq!(SurfaceId::from_id(surface.id()), Some(surface));
        }
        assert_eq!(SurfaceId::from_id("approval-bypass"), None);
    }

    #[test]
    fn legacy_layouts_migrate_the_first_visible_inspector_surface() {
        let layout: LayoutProfile = serde_json::from_value(serde_json::json!({
            "density": "Comfortable",
            "visible": {
                "Conversation": true,
                "Plan": true,
                "Changes": false,
                "Activity": true,
                "Trajectory": true
            },
            "widths": {}
        }))
        .expect("legacy layout");

        let migrated = serde_json::to_value(layout).expect("migrated layout");
        assert_eq!(migrated["inspector_collapsed"], false);
        assert_eq!(migrated["active_inspector"], "Activity");
    }

    #[test]
    fn persisted_layout_drops_a_non_inspector_active_surface() {
        let layout = serde_json::from_value::<LayoutProfile>(serde_json::json!({
            "harness_profile_id": "custom",
            "density": "Comfortable",
            "visible": {
                "Conversation": true,
                "Plan": true,
                "Changes": true
            },
            "widths": {},
            "inspector_collapsed": false,
            "active_inspector": "Conversation"
        }))
        .expect("a layout from another version still loads");

        assert_eq!(layout.active_inspector, None);
        assert_eq!(layout.harness_profile_id, "custom");
        assert_eq!(layout.visible.get(&SurfaceId::Plan), Some(&true));
    }

    #[test]
    fn legacy_harness_snapshots_default_to_confirm_before_changes() {
        let snapshot: HarnessSnapshot = serde_json::from_value(serde_json::json!({
            "selected_profile_id": "standard",
            "profiles": [],
            "capabilities": [],
            "surfaces": []
        }))
        .expect("legacy harness snapshot");

        assert_eq!(
            snapshot.selected_execution_profile_id,
            DEFAULT_EXECUTION_PROFILE_ID
        );
        assert!(snapshot.execution_profiles.is_empty());
    }

    #[test]
    fn onboarding_normalization_rejects_incomplete_completed_snapshots() {
        let mut snapshot = OnboardingSnapshot::initial();
        snapshot.complete = true;
        snapshot.step = OnboardingStep::Complete;

        assert_eq!(snapshot.normalized(), Err(OnboardingError::Incomplete));

        let mut missing_credential = OnboardingSnapshot::legacy_complete(
            "openai",
            "gpt-test",
            PathBuf::from("A:\\workspace"),
            DEFAULT_EXECUTION_PROFILE_ID,
        );
        missing_credential.credential_state = OnboardingCredentialState::Missing;
        assert_eq!(
            missing_credential.normalized(),
            Err(OnboardingError::Incomplete)
        );
    }

    #[test]
    fn phase4_legacy_execution_policy_defaults_to_guided_security() {
        let policy: HarnessExecutionPolicy = serde_json::from_value(serde_json::json!({
            "profile_id": "confirm-before-changes",
            "capability_enabled": {
                "tool.read-text": true,
                "tool.write-text": true
            }
        }))
        .expect("legacy execution policy");

        assert_eq!(policy.sandbox_scope, SandboxScope::WorkspaceWrite);
        assert_eq!(policy.approval_mode, ApprovalMode::Always);
    }

    #[test]
    fn f12b_legacy_search_text_input_defaults_to_literal_without_context() {
        let input: ToolInput = serde_json::from_value(serde_json::json!({
            "kind": "search_text",
            "path": ".",
            "query": "a.b",
            "max_results": 8
        }))
        .expect("legacy search input");
        assert!(matches!(
            input,
            ToolInput::SearchText {
                mode: TextSearchMode::Literal,
                before_context: 0,
                after_context: 0,
                ..
            }
        ));
    }

    #[test]
    fn f12c_read_text_keeps_legacy_byte_inputs_and_adds_explicit_line_inputs() {
        let legacy: ToolInput = serde_json::from_value(serde_json::json!({
            "kind": "read_text",
            "path": "src/lib.rs",
            "start_byte": 0
        }))
        .expect("legacy byte read input");
        assert!(matches!(
            legacy,
            ToolInput::ReadText {
                start_byte: Some(0),
                end_byte: None,
                start_line: None,
                line_count: None,
                expected_sha256: None,
                ..
            }
        ));

        let historical_default: ToolInput = serde_json::from_value(serde_json::json!({
            "kind": "read_text",
            "path": "src/lib.rs"
        }))
        .expect("historical default read input");
        assert!(matches!(
            historical_default,
            ToolInput::ReadText {
                start_byte: None,
                end_byte: None,
                start_line: None,
                line_count: None,
                expected_sha256: None,
                ..
            }
        ));

        let line_input: ToolInput = serde_json::from_value(serde_json::json!({
            "kind": "read_text",
            "path": "src/lib.rs",
            "start_line": 4505,
            "line_count": 5,
            "expected_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        }))
        .expect("line read input");
        assert!(matches!(
            line_input,
            ToolInput::ReadText {
                start_byte: None,
                end_byte: None,
                start_line: Some(4505),
                line_count: Some(5),
                expected_sha256: Some(_),
                ..
            }
        ));
    }

    #[test]
    fn phase4_policy_and_grant_contract_round_trip() {
        let created_at = now();
        let record = ApprovalGrantRecord {
            id: Uuid::new_v4(),
            audit_id: Uuid::new_v4(),
            capability: Capability::ExecuteCommands,
            scope: GrantScope::Run,
            subject: GrantSubject::Run {
                run_id: Uuid::new_v4(),
            },
            created_at,
            expires_at: Some(created_at + time::Duration::minutes(5)),
            issuer: GrantIssuer::User,
            reason: "Run the selected verification command".into(),
            revoked_at: None,
        };

        let encoded = serde_json::to_value(&record).expect("serialized grant");
        assert_eq!(encoded["scope"], "run");
        assert_eq!(encoded["capability"], "ExecuteCommands");
        assert_eq!(
            serde_json::from_value::<ApprovalGrantRecord>(encoded).expect("parsed grant"),
            record
        );
        assert_eq!(ApprovalScope::Once.grant_scope(), GrantScope::ToolCall);
        assert_eq!(ApprovalScope::Action.grant_scope(), GrantScope::Action);
    }

    #[test]
    fn phase4_git_input_is_fixed_and_rejects_publication_operations() {
        let input = ToolInput::Git {
            operation: GitOperation::Status { short: true },
        };
        let encoded = serde_json::to_value(input).expect("serialized Git input");
        assert_eq!(encoded["kind"], "git");
        assert_eq!(encoded["operation"]["kind"], "status");

        for forbidden in ["push", "force_push", "delete_branch", "tag", "remote"] {
            let value = serde_json::json!({
                "kind": "git",
                "operation": { "kind": forbidden }
            });
            assert!(
                serde_json::from_value::<ToolInput>(value).is_err(),
                "{forbidden} must not be representable"
            );
        }
    }

    #[test]
    fn phase4_verification_evidence_has_a_stable_audit_safe_shape() {
        let evidence = VerificationEvidence {
            id: Uuid::new_v4(),
            run_id: Uuid::new_v4(),
            runner: VerificationRunnerId::CargoTestLocked,
            registry_version: 1,
            program: "cargo".into(),
            args: vec!["test".into(), "--workspace".into(), "--locked".into()],
            state: VerificationState::Passed,
            started_at: now(),
            duration_ms: 42,
            exit_code: Some(0),
            revision_before: Sha256Digest("before".into()),
            revision_after: Sha256Digest("before".into()),
            stdout_sha256: Sha256Digest("stdout".into()),
            stderr_sha256: Sha256Digest("stderr".into()),
            stdout_bytes: 12,
            stderr_bytes: 0,
            stdout_truncated: false,
            stderr_truncated: false,
            workspace_key: String::new(),
            definition_sha256: None,
            input_scope: None,
            input_before: None,
            input_after: None,
            generated_outputs: None,
        };

        let event = AppEvent::VerificationEvidenceRecorded(evidence.clone());
        let encoded = serde_json::to_value(&event).expect("serialized evidence event");
        assert!(!encoded.to_string().contains("stdout_text"));
        assert_eq!(event.kind(), "verification_evidence_recorded");
        assert_eq!(
            serde_json::from_value::<AppEvent>(encoded).expect("parsed evidence event"),
            AppEvent::VerificationEvidenceRecorded(evidence)
        );
    }
}

#[cfg(test)]
mod model_name_tests {
    use super::{
        known_thinking_levels, model_display_name, ProviderCatalogSource, ProviderModel,
        ThinkingMode,
    };

    #[test]
    fn a_stable_id_shows_the_build_behind_it() {
        for id in [
            "deepseek-flash",
            "deepseek-v4-flash",
            "deepseek-v4-flash-vision-exp",
        ] {
            assert_eq!(
                model_display_name("https://api.deepseek.com/", id),
                "DeepSeek-V4.1-Flash-1017"
            );
        }
        assert_eq!(
            model_display_name("https://api.deepseek.com", "deepseek-v4-pro"),
            "DeepSeek-V4-Pro"
        );
    }

    #[test]
    fn other_models_and_routes_keep_their_own_name() {
        for (endpoint, model) in [
            ("https://api.openai.com/v1/", "gpt-5.6-2026-09-01"),
            ("https://api.minimax.io/v1/", "MiniMax-M2.7"),
            ("https://api.deepseek.com/", "future-model"),
            ("http://api.deepseek.com/", "deepseek-flash"),
            ("https://api.deepseek.com.example/", "deepseek-flash"),
            ("https://api.deepseek.com@example.com/", "deepseek-flash"),
            ("https://proxy.example/deepseek/", "deepseek-flash"),
        ] {
            assert_eq!(model_display_name(endpoint, model), model);
        }
    }

    #[test]
    fn known_thinking_levels_match_the_documented_routes_only() {
        use ThinkingMode::{High, Low, Max};
        for model in [
            "deepseek-flash",
            "deepseek-v4-pro",
            "deepseek-v4-flash",
            "deepseek-v4-flash-vision-exp",
        ] {
            assert_eq!(
                known_thinking_levels("https://api.deepseek.com/", model),
                [Low, High, Max]
            );
        }
        for model in [
            "deepseek-v4.1-flash",
            "deepseek-v4.1-flash-fast",
            "deepseek-v4.1-flash-ultra-fast",
            "deepseek-v4-pro",
        ] {
            assert_eq!(
                known_thinking_levels("https://opencode.ai/inference/go/openai/v1/", model),
                [High, Max]
            );
        }
        for model in ["gpt-5.6", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"] {
            assert_eq!(
                known_thinking_levels("https://api.openai.com/v1/", model),
                [Low, ThinkingMode::Medium, High, Max]
            );
        }
        for (endpoint, model) in [
            ("https://api.deepseek.com/", "future-model"),
            ("http://api.deepseek.com/", "deepseek-flash"),
            ("https://api.deepseek.com.example/", "deepseek-flash"),
            ("https://api.deepseek.com@example.com/", "deepseek-flash"),
            ("https://proxy.example/deepseek/", "deepseek-flash"),
            ("https://opencode.ai/inference/go/openai/v1/", "glm-5.3"),
            ("https://opencode.ai/other/", "deepseek-v4-pro"),
            ("https://api.openai.com/v1/", "gpt-4.1"),
            ("https://api.openai.com/v2/", "gpt-5.6"),
            ("http://api.openai.com/v1/", "gpt-5.6"),
            ("https://proxy.example/v1/", "gpt-5.6"),
        ] {
            assert!(
                known_thinking_levels(endpoint, model).is_empty(),
                "{endpoint} {model}"
            );
        }
    }

    #[test]
    fn provider_models_without_levels_still_load() {
        let model: ProviderModel =
            serde_json::from_str(r#"{"id":"deepseek-flash","label":"Flash"}"#).unwrap();
        assert!(model.thinking_levels.is_empty());
        let encoded = serde_json::to_value(ProviderModel {
            thinking_levels: vec![ThinkingMode::Low, ThinkingMode::Max],
            ..model
        })
        .unwrap();
        assert_eq!(
            encoded["thinking_levels"],
            serde_json::json!(["low", "max"])
        );
        assert_eq!(
            serde_json::to_value(ProviderCatalogSource::Known).unwrap(),
            "known"
        );
    }
}

#[cfg(test)]
mod activity_tests {
    use super::{activity_text, ToolInput};

    #[test]
    fn activity_is_one_short_line_without_control_characters() {
        assert_eq!(activity_text("  cargo test\nsecond line"), "cargo test...");
        assert_eq!(activity_text("a\u{1b}[31mb"), "a[31mb");
        let long = activity_text(&"x".repeat(500));
        assert_eq!(long.chars().count(), 123);
        assert_eq!(
            ToolInput::InspectUi.activity(),
            "Read the interface settings"
        );
    }
}
