// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::collections::BTreeMap;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::thread;
use std::time::Duration;

use argentum_domain::session_work::CARRY_OUT_PLAN;
use argentum_domain::summary_ask::SummaryAsk;
#[cfg(test)]
use argentum_domain::ConversationRole;
use argentum_domain::{
    AppCommand, AppEvent, ApprovalRequest, ApprovalScope, PlatformAuthoritySnapshot,
    ProviderProfile, RunId, SessionSummary, TaskLifecycle, ToolCallId, ToolResultState,
    WorkspaceSnapshot,
};
use crossterm::{
    cursor::Show,
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use thiserror::Error;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use unicode_segmentation::UnicodeSegmentation;

use crate::{CommandHost, HostError, InProcessClient, LocalCommandHandle};
use argentum_runtime::{SubmissionTarget, TaskSubmission, TaskSubmissionResult};
mod aside;
mod attach;
mod compact;
mod credential_input;
mod goal;
mod question;
mod recap;
mod undo;
pub use attach::{AttachMessage, AttachRequest};
mod local_text;
pub use credential_input::prompt_provider_secret;
mod menu;
mod queue;
mod review;
mod screen;
mod settings;
mod speaking;
mod style;
mod transcript;
mod widgets;
mod worktree;
pub use local_text::run_local_text_session;
mod terminal_diagnostic;
#[cfg(windows)]
mod windows_console;
pub use terminal_diagnostic::run_terminal_diagnostic;
#[cfg(test)]
mod attach_tests;
#[cfg(test)]
mod f20c_tests;
#[cfg(test)]
mod queue_integration;
#[cfg(test)]
mod queue_tests;
pub use queue::{MAX_QUEUE_BYTES, MAX_QUEUE_ENTRIES};

const MAX_COMPOSER_BYTES: usize = 128 * 1024;
const MAX_HISTORY_ENTRIES: usize = 128;
const MAX_TIMELINE_ENTRIES: usize = 128;
const MAX_RENDERED_TEXT_CHARS: usize = 32 * 1024;
const DEFAULT_TERMINAL_WIDTH: u16 = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TuiOptions {
    pub no_color: bool,
    pub force_non_interactive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputEvent {
    Help,
    Access,
    Palette,
    Escape,
    ConfirmAccess(bool),
    Text(String),
    NewLine,
    Enter,
    Backspace,
    Delete,
    Left,
    Right,
    Home,
    End,
    Scroll(i32),
    Latest,
    Paste(String),
    PasteClipboard,
    ClearInput,
    HistoryPrevious,
    HistoryNext,
    Complete,
    CtrlC,
    Eof,
    Resize(u16, u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    Ui(menu::Request),
    HistoryPage {
        cursor: Option<argentum_domain::MessageId>,
        newer: bool,
        latest: bool,
    },
    LocalText(String),
    None,
    Redraw,
    /// Read and prepare files or a clipboard picture, off the input path.
    Attach(AttachRequest),
    Dispatch(AppCommand),
    Submit(Box<TaskSubmission>),
    Steer {
        submission: argentum_runtime::SteeringSubmission,
        draft: String,
    },
    InspectContext(argentum_domain::SessionId),
    CompactContext {
        session: argentum_domain::SessionId,
        operation: RunId,
        /// None turns the summary off.
        ask: Option<SummaryAsk>,
    },
    /// Lets the model read the messages of the newest summary again.
    TakeBackSummary(argentum_domain::SessionId),
    /// Saves the percentage of the window at which sessions are compacted.
    SetCompactPercent(u8),
    /// The same for the model of this session. None is the one of the project.
    SetCompactAtHere(argentum_domain::SessionId, Option<u8>),
    /// Whether the next messages only plan.
    PlanFirst {
        session: argentum_domain::SessionId,
        on: bool,
    },
    /// Has the plan of the session carried out.
    StartWork(argentum_domain::SessionId),
    /// Changes the goal of the session, then starts to work on it.
    Goal(Vec<AppCommand>),
    /// The owner confirms a goal whose checks passed.
    GoalReached(argentum_domain::GoalId),
    /// Asks something that does not become a part of the session.
    AskAside {
        session: argentum_domain::SessionId,
        question: String,
    },
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimelineKind {
    User,
    Assistant,
    Tool,
    Approval,
    System,
}

const STEERING_STATE: &str = "steering";
const FOOTER_QUEUE_ROWS: usize = 5;

/// The first line of a waiting follow-up, shortened for a list.
fn queue_preview(prompt: &str) -> String {
    argentum_domain::drafts::draft_preview(prompt)
}

/// A steering note as the owner's message in the transcript.
fn steering_entry(entry_id: argentum_domain::SteeringEntryId, text: &str) -> TimelineEntry {
    TimelineEntry {
        view_id: entry_id,
        message_id: None,
        kind: TimelineKind::User,
        run_id: None,
        tool_call_id: None,
        text: bounded_text(text),
        detail: String::new(),
        state: STEERING_STATE.into(),
    }
}

/// Puts each run's stored steering notes just before its reply, or after its
/// prompt while the reply is still being written.
fn with_steering(
    entries: Vec<TimelineEntry>,
    steering: &[argentum_domain::SteeringNote],
) -> Vec<TimelineEntry> {
    let mut pending = BTreeMap::<RunId, Vec<TimelineEntry>>::new();
    for note in steering {
        let id = note.entry_id.parse().unwrap_or_else(|_| RunId::new_v4());
        pending
            .entry(note.run_id)
            .or_default()
            .push(steering_entry(id, &note.text));
    }
    let mut out = Vec::with_capacity(entries.len() + steering.len());
    let last_of_run = |run: RunId, from: usize, entries: &[TimelineEntry]| {
        entries[from..]
            .iter()
            .all(|entry| entry.run_id != Some(run))
    };
    for (index, entry) in entries.iter().enumerate() {
        if entry.kind == TimelineKind::Assistant {
            if let Some(notes) = entry.run_id.and_then(|run| pending.remove(&run)) {
                out.extend(notes);
            }
        }
        out.push(entry.clone());
        if let Some(run) = entry.run_id {
            if last_of_run(run, index + 1, &entries) {
                if let Some(notes) = pending.remove(&run) {
                    out.extend(notes);
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone)]
struct TimelineEntry {
    view_id: RunId,
    message_id: Option<argentum_domain::MessageId>,
    kind: TimelineKind,
    run_id: Option<RunId>,
    tool_call_id: Option<ToolCallId>,
    text: String,
    detail: String,
    state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    Access,
    Compact,
    Aside,
    SubmitTask,
    CancelRun,
    Session,
    Goal,
    Supervise,
    Other,
}

#[derive(Debug, Error)]
pub enum TuiError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("terminal session failed: {session}; runtime shutdown also failed: {shutdown}")]
    SessionAndShutdown { session: String, shutdown: String },
    #[error("interactive command task failed: {0}")]
    CommandTask(String),
    #[error("terminal session failed: {session}; command cleanup also failed: {cleanup}")]
    SessionAndCommandCleanup { session: String, cleanup: String },
}

pub struct TuiState {
    speaking: speaking::Speaking,
    settings_busy: bool,
    /// The project's memory notes from the latest snapshot, newest first.
    memory_notes: Vec<argentum_domain::memory::MemoryNote>,
    /// Print the notes when the next snapshot arrives.
    memory_listing: bool,
    /// The project's model tiers from the latest snapshot.
    model_tiers: argentum_domain::model_tiers::ModelTierSettings,
    /// The profile runs use now, for `/tier add` without a profile.
    tier_profile: Option<String>,
    /// The model that makes plans, if it is not the session's own.
    plan_model: Option<argentum_domain::model_tiers::ChosenModel>,
    recaps: recap::Recaps,
    /// What the agent did beyond files, oldest first.
    undos: Vec<argentum_domain::undo::ActionUndo>,
    /// How this session plans before it works.
    plan: Option<(
        argentum_domain::SessionId,
        argentum_domain::session_work::ChatPlan,
    )>,
    /// Print the tiers when the next snapshot arrives.
    tiers_listing: bool,
    next_skill: Option<argentum_workspaces::SelectedSkill>,
    workspace: PathBuf,
    no_color: bool,
    project_name: String,
    project_id: Option<argentum_domain::ProjectId>,
    sessions: Vec<SessionSummary>,
    active_session_id: Option<argentum_domain::SessionId>,
    active_session_title: String,
    provider_label: String,
    model: String,
    /// What the footer shows. Requests keep using `model`.
    model_name: String,
    model_endpoint: String,
    /// The selected model cannot stop thinking.
    thinks_always: bool,
    served_model: Option<String>,
    permission_mode: String,
    goals: goal::Goals,
    asked: question::Asked,
    platform_authority: Option<PlatformAuthoritySnapshot>,
    timeline: Vec<TimelineEntry>,
    /// What each tool call is doing, for the screen only. Never stored.
    tool_activity: std::collections::HashMap<argentum_domain::ToolCallId, String>,
    composer: String,
    composer_cursor: usize,
    /// Files and pictures for the next message, shown as chips.
    pending_files: Vec<attach::PendingFile>,
    clipboard: Arc<dyn crate::clipboard::ClipboardSource>,
    attach_tx: mpsc::UnboundedSender<AttachMessage>,
    attach_rx: mpsc::UnboundedReceiver<AttachMessage>,
    next_attach_job: u64,
    history: Vec<String>,
    history_index: Option<usize>,
    completion_index: usize,
    active_run_id: Option<RunId>,
    manual_compaction: Option<RunId>,
    manual_cancellation: Option<tokio_util::sync::CancellationToken>,
    asides: aside::Asides,
    widgets: widgets::Widgets,
    trees: worktree::Trees,
    /// The list of language servers was asked for here.
    code_servers_asked: bool,
    pending_approval: Option<ApprovalRequest>,
    session_approvals: BTreeMap<argentum_domain::SessionId, ApprovalRequest>,
    /// What each waiting approval would change, for as long as it waits.
    change_previews: BTreeMap<argentum_domain::ApprovalId, Vec<String>>,
    followups: queue::FollowUps,
    pending_steering: BTreeMap<argentum_domain::SteeringEntryId, RunId>,
    observed_runs: BTreeMap<argentum_domain::SessionId, RunId>,
    session_transition: bool,
    quit_armed: bool,
    shutdown_notice: Option<String>,
    status: String,
    progress_tick: u8,
    progress_since: std::cell::Cell<Option<std::time::Instant>>,
    context_use: Option<(argentum_domain::SessionId, u64, u64)>,
    /// The selected profile when it uses OpenCode Go, whose limit windows the
    /// footer shows.
    go_profile: Option<String>,
    /// The windows as one short line, and whether any refuses requests.
    go_usage: Option<(String, bool)>,
    /// The local model that takes memory now, whatever model answers.
    in_memory: Option<argentum_view::jobs::InMemory>,
    /// The account balance as one short amount, "$12.40", for DeepSeek and
    /// OpenRouter.
    usage_balance: Option<String>,
    /// The windows should be read again from the service.
    go_usage_wanted: bool,
    /// The custom usage sources as one short line, "Team 42% \u{b7} Seats $4.50",
    /// and whether any window refuses requests.
    sources_usage: Option<(String, bool)>,
    /// Whether the owner added any custom usage source, and whether they
    /// should be read again, and when they were last read.
    has_usage_sources: bool,
    sources_wanted: bool,
    sources_refresh: argentum_domain::usage_refresh::UsageRefresh,
    /// When the windows were last read, and the owner's refresh time in minutes.
    go_refresh: argentum_domain::usage_refresh::UsageRefresh,
    refresh_minutes: u32,
    interrupt_armed: bool,
    terminal_width: u16,
    coding_preflight_issue: Option<String>,
    diagnostic_active: bool,
    local_text_mode: bool,
    local_text_limit: usize,
    viewport: transcript::Viewport,
    overlay: Option<menu::Overlay>,
    access_review: Option<crate::LocalAccessReview>,
    access_pending: bool,
    queue_continue_requested: bool,
    editor_target: Option<SubmissionTarget>,
    drafts: BTreeMap<SubmissionTarget, (String, usize, Vec<String>)>,
    draft_order: std::collections::VecDeque<SubmissionTarget>,
    streams: BTreeMap<RunId, (argentum_domain::SessionId, TimelineEntry)>,
}

impl TuiState {
    pub fn new(workspace: PathBuf, no_color: bool) -> Self {
        let (attach_tx, attach_rx) = mpsc::unbounded_channel();
        Self {
            pending_files: Vec::new(),
            clipboard: Arc::new(attach::TerminalClipboard),
            attach_tx,
            attach_rx,
            next_attach_job: 0,
            settings_busy: false,
            memory_notes: Vec::new(),
            memory_listing: false,
            model_tiers: Default::default(),
            tier_profile: None,
            plan_model: None,
            recaps: recap::Recaps::default(),
            undos: Vec::new(),
            plan: None,
            tiers_listing: false,
            next_skill: None,
            workspace,
            no_color,
            project_name: String::new(),
            project_id: None,
            sessions: Vec::new(),
            active_session_id: None,
            active_session_title: String::new(),
            provider_label: "not configured".into(),
            model: "unknown".into(),
            model_name: String::new(),
            model_endpoint: String::new(),
            thinks_always: false,
            served_model: None,
            permission_mode: "Guided".into(),
            goals: goal::Goals::default(),
            asked: question::Asked::default(),
            platform_authority: None,
            timeline: Vec::new(),
            tool_activity: std::collections::HashMap::new(),
            composer: String::new(),
            composer_cursor: 0,
            history: Vec::new(),
            history_index: None,
            completion_index: 0,
            active_run_id: None,
            manual_compaction: None,
            manual_cancellation: None,
            asides: aside::Asides::default(),
            widgets: widgets::Widgets::default(),
            trees: worktree::Trees::default(),
            code_servers_asked: false,
            pending_approval: None,
            session_approvals: BTreeMap::new(),
            change_previews: BTreeMap::new(),
            followups: queue::FollowUps::default(),
            pending_steering: BTreeMap::new(),
            observed_runs: BTreeMap::new(),
            session_transition: false,
            quit_armed: false,
            shutdown_notice: None,
            status: "Ready".into(),
            progress_tick: 0,
            progress_since: std::cell::Cell::new(None),
            context_use: None,
            go_profile: None,
            go_usage: None,
            in_memory: None,
            usage_balance: None,
            go_usage_wanted: false,
            sources_usage: None,
            has_usage_sources: false,
            sources_wanted: false,
            sources_refresh: argentum_domain::usage_refresh::UsageRefresh::new(),
            go_refresh: argentum_domain::usage_refresh::UsageRefresh::new(),
            refresh_minutes: argentum_domain::usage_refresh::DEFAULT_REFRESH_MINUTES,
            interrupt_armed: false,
            speaking: speaking::Speaking::default(),
            terminal_width: DEFAULT_TERMINAL_WIDTH,
            coding_preflight_issue: None,
            diagnostic_active: false,
            local_text_mode: false,
            local_text_limit: 4096,
            viewport: transcript::Viewport::default(),
            overlay: None,
            access_review: None,
            access_pending: false,
            queue_continue_requested: false,
            editor_target: None,
            drafts: BTreeMap::new(),
            draft_order: std::collections::VecDeque::new(),
            streams: BTreeMap::new(),
        }
    }

    pub fn set_coding_preflight_issue(&mut self, issue: Option<String>) {
        self.coding_preflight_issue = issue;
    }

    pub fn composer(&self) -> &str {
        &self.composer
    }

    pub fn clear_composer(&mut self) {
        self.composer.clear();
        self.composer_cursor = 0;
        self.history_index = None;
        self.completion_index = 0;
    }

    pub fn active_run_id(&self) -> Option<RunId> {
        self.active_run_id
    }

    pub fn has_pending_approval(&self) -> bool {
        self.pending_approval.is_some()
    }

    pub fn submission_target(&self) -> Option<SubmissionTarget> {
        Some(SubmissionTarget {
            project_id: self.project_id?,
            session_id: self.active_session_id?,
            workspace: self.workspace.clone(),
        })
    }

    pub fn take_ready_submission(&mut self) -> Option<TaskSubmission> {
        if self.access_pending || self.settings_busy {
            return None;
        }
        if self.manual_compaction.is_some() {
            return None;
        }
        if self.session_transition
            || self.quit_armed
            || self.active_run_id.is_some()
            || self.goal_holds()
        {
            return None;
        }
        self.followups.claim(&self.submission_target()?)
    }

    pub fn submission_finished(&mut self, completion: TaskSubmissionResult) {
        let selected = self.followups.target_for_run(completion.run_id).as_ref()
            == self.submission_target().as_ref();
        if let Some(notice) = self.followups.completed(completion) {
            if selected {
                self.status = bounded_text(&notice);
                self.append_system(&notice);
            }
        }
    }

    pub fn queue_description(&self) -> String {
        self.followups.describe()
    }

    fn begin_shutdown(&mut self) {
        self.overlay = None;
        self.asides.stop();
        if let Some(cancellation) = &self.manual_cancellation {
            cancellation.cancel();
        }
        if self.shutdown_notice.is_some() {
            return;
        }
        let (pending, current) = self.followups.stop();
        let steering = self.pending_steering.len();
        let notice = format!("Shutdown: {pending} pending prompts were not executed and are discarded (memory only); {steering} pending steering entries may be lost before inclusion; {current} current submissions remain owned by cancellation/drain.");
        self.status = notice.clone();
        self.shutdown_notice = Some(notice);
    }

    fn events_lost(&mut self, skipped: u64) {
        self.append_system(&format!("Skipped {skipped} events."));
        self.followups
            .uncertain("Host events were lost; queue paused without retry");
    }

    fn take_ready_cancel(&mut self) -> Option<AppCommand> {
        self.followups
            .take_cancel(&self.submission_target()?)
            .map(|run_id| AppCommand::CancelRun { run_id })
    }

    pub fn apply_input(&mut self, input: InputEvent) -> TuiAction {
        if self.overlay.is_some() {
            return self.overlay_input(input);
        }
        match input {
            InputEvent::PasteClipboard if !self.local_text_mode => self.begin_clipboard_paste(),
            InputEvent::PasteClipboard => match credential_input::read_clipboard() {
                Ok(text) => self.apply_input(InputEvent::Paste(normalize_paste(&text))),
                Err(_) => {
                    self.status = "Clipboard unavailable; use terminal paste.".into();
                    TuiAction::Redraw
                }
            },
            InputEvent::ClearInput => {
                self.clear_composer();
                TuiAction::Redraw
            }
            InputEvent::Help | InputEvent::Palette => {
                self.open_commands(false);
                TuiAction::Redraw
            }
            InputEvent::Access => TuiAction::Ui(menu::Request::Open(menu::View::Permissions)),
            InputEvent::Escape
                if self.active_run_id.is_some() || self.manual_compaction.is_some() =>
            {
                self.status = "Interrupt requested".into();
                self.handle_slash_command("/stop")
            }
            InputEvent::Escape => {
                self.close_question();
                TuiAction::Redraw
            }
            InputEvent::ConfirmAccess(_) => TuiAction::Redraw,
            InputEvent::Scroll(rows) => self.scroll_rows(rows),
            InputEvent::Latest => self.jump_latest(),
            InputEvent::Paste(text) => {
                let text = normalize_paste(&text);
                // A drag into the terminal arrives as a paste of paths.
                if !self.local_text_mode {
                    if let Some(paths) =
                        crate::attach_input::pasted_file_paths(&text, &self.workspace)
                    {
                        self.reset_interrupt();
                        // Only pictures attach by themselves. Any other file
                        // could be a secret pasted to ask about its name.
                        if crate::attach_input::all_pictures(&paths) {
                            return self.begin_attach(paths);
                        }
                        self.insert_text(&text);
                        self.status = "Press Enter to send the path as text, or use /attach <path> to attach the file.".into();
                        return TuiAction::Redraw;
                    }
                }
                self.insert_text(&text);
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Text(text) => {
                self.insert_text(&text);
                if self.composer == "/" {
                    self.open_commands(true);
                }
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::NewLine => {
                self.insert_text("\n");
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Enter => {
                self.reset_interrupt();
                self.submit_composer()
            }
            InputEvent::Backspace if self.remove_last_pending_file() => {
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Backspace => {
                let start = self.previous_cursor();
                self.composer.drain(start..self.composer_cursor);
                self.composer_cursor = start;
                self.history_index = None;
                self.completion_index = 0;
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Delete => {
                let end = self.next_cursor();
                self.composer.drain(self.composer_cursor..end);
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Left if self.turn_question(-1) => TuiAction::Redraw,
            InputEvent::Right if self.turn_question(1) => TuiAction::Redraw,
            InputEvent::Left | InputEvent::Right | InputEvent::Home | InputEvent::End => {
                self.composer_cursor = match input {
                    InputEvent::Left => self.previous_cursor(),
                    InputEvent::Right => self.next_cursor(),
                    InputEvent::Home => self.composer[..self.composer_cursor]
                        .rfind('\n')
                        .map_or(0, |n| n + 1),
                    _ => self.composer[self.composer_cursor..]
                        .find('\n')
                        .map_or(self.composer.len(), |n| self.composer_cursor + n),
                };
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::HistoryPrevious => {
                self.history_previous();
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::HistoryNext => {
                self.history_next();
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::Complete => {
                self.complete_slash_command();
                self.reset_interrupt();
                TuiAction::Redraw
            }
            InputEvent::CtrlC => self.handle_ctrl_c(),
            InputEvent::Eof => {
                self.begin_shutdown();
                TuiAction::Exit
            }
            InputEvent::Resize(width, _) => {
                self.terminal_width = width.max(20);
                TuiAction::Redraw
            }
        }
    }

    pub fn apply_event(&mut self, event: AppEvent) {
        if let AppEvent::ContextRequestAccounted {
            session_id,
            accounting,
            ..
        } = &event
        {
            self.context_use = Some((
                *session_id,
                accounting.accounted_input,
                accounting.usable_context,
            ));
        }
        match event {
            AppEvent::GoalSnapshotLoaded { session_id, goal }
                if self.active_session_id == Some(session_id) =>
            {
                self.goal_loaded(goal.map(|goal| *goal));
            }
            AppEvent::GoalInvocationSnapshot {
                session_id,
                invocation: Some(invocation),
            } => {
                self.followups.goal_invocation(session_id, &invocation);
                if self.active_session_id == Some(session_id) {
                    self.status = format!(
                        "Goal supervision {:?}: {}",
                        invocation.state,
                        invocation.stop_reason.as_deref().unwrap_or("active")
                    );
                    self.goal_worked(Some(invocation));
                }
            }
            AppEvent::ContextCompactionCompleted {
                session_id, result, ..
            } if self.active_session_id == Some(session_id) => {
                self.append_system(&format!(
                    "Context compaction {:?}: {}",
                    result.status, result.reason
                ));
            }
            AppEvent::SessionCompacted(mark) if self.active_session_id == Some(mark.session_id) => {
                self.append_system(&argentum_view::panel::summed_up(&mark));
            }
            AppEvent::ContextCompactionProgress {
                session_id, phase, ..
            } if self.active_session_id == Some(session_id) => {
                self.append_system(&format!("Context compaction: {phase}"));
            }
            AppEvent::ModelRequestAttempt {
                session_id,
                attempt,
                max_attempts,
                outcome,
                planned_delay_ms: Some(delay_ms),
                ..
            } if outcome == "retry_scheduled" && self.active_session_id == Some(session_id) => {
                // The next attempt is the one after the failed one.
                self.append_system(&format!(
                    "Retrying in {}s, attempt {} of {}",
                    delay_ms.div_ceil(1_000),
                    attempt.saturating_add(1),
                    max_attempts
                ));
            }
            AppEvent::ModelFallback {
                session_id,
                from_model,
                to_model,
                reason,
                ..
            } if self.active_session_id == Some(session_id) => {
                self.append_system(&format!(
                    "Model {from_model} is unavailable ({}). This run now uses {to_model} on the same provider; permissions are unchanged.",
                    reason.replace('_', " ")
                ));
            }
            AppEvent::ProviderLimitWarning {
                session_id,
                profile_id,
                window,
                remaining,
                limit,
                resets_at_unix_seconds,
                ..
            } if self.active_session_id == Some(session_id) => {
                self.append_system(&format!(
                    "Provider {profile_id} is near its {window} limit: {remaining} of {limit} left{}.",
                    reset_note(resets_at_unix_seconds)
                ));
            }
            AppEvent::ProviderLimitReached {
                session_id,
                profile_id,
                window,
                resets_at_unix_seconds,
                ..
            } if self.active_session_id == Some(session_id) => {
                self.append_system(&format!(
                    "Provider {profile_id} reached its {window} limit{}. The run stopped before its next request. Send your message again after the reset to continue, switch model with /tiers, or stop.",
                    reset_note(resets_at_unix_seconds)
                ));
            }
            AppEvent::PlatformAuthorityChanged(snapshot) => {
                self.platform_authority = Some(snapshot);
            }
            AppEvent::WorkspaceStateLoaded(snapshot) => self.apply_workspace(snapshot),
            AppEvent::ConversationSnapshotLoaded(snapshot) => {
                if self.active_session_id != Some(snapshot.session_id)
                    || self.project_id != Some(snapshot.project_id)
                {
                    return;
                }
                self.show_chat_plan(snapshot.session_id, snapshot.plan);
                let asked = snapshot.questions;
                let last = snapshot.messages.last();
                let last_run = last.map(|message| message.run_id);
                let last = last.map(|message| message.created_at.unix_timestamp());
                self.recap_stored(snapshot.session_id, snapshot.recap, last);
                self.undos = snapshot.undos;
                // After a restart the context meter has no request yet, so it
                // starts from the usage the newest stored reply reported.
                if !self
                    .context_use
                    .is_some_and(|(session, _, _)| session == snapshot.session_id)
                {
                    if let Some((used, window)) = snapshot
                        .messages
                        .iter()
                        .rev()
                        .filter_map(|message| message.usage.as_ref())
                        .find_map(|usage| {
                            usage
                                .context_window_tokens
                                .map(|window| (usage.input_tokens, window))
                        })
                    {
                        self.context_use = Some((snapshot.session_id, used, window));
                    }
                }
                let mut reader = goal::Reader::default();
                let incoming: Vec<_> = snapshot
                    .messages
                    .into_iter()
                    .map(|message| {
                        let (kind, text) = reader.read(message.role, message.text);
                        TimelineEntry {
                            view_id: message.id,
                            message_id: Some(message.id),
                            kind,
                            run_id: Some(message.run_id),
                            tool_call_id: None,
                            text: bounded_text(&text),
                            detail: bounded_text(&argentum_domain::reply_steps::plain_reasoning(
                                &message.reasoning,
                            )),
                            state: format!("{:?}", message.status).to_lowercase(),
                        }
                    })
                    .collect();
                let stored_ids = snapshot
                    .steering
                    .iter()
                    .filter_map(|note| {
                        note.entry_id
                            .parse::<argentum_domain::SteeringEntryId>()
                            .ok()
                    })
                    .collect::<std::collections::HashSet<_>>();
                // Notes seen live that the stored history does not hold yet stay.
                let kept_live = self
                    .timeline
                    .iter()
                    .filter(|entry| {
                        entry.state == STEERING_STATE && !stored_ids.contains(&entry.view_id)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let mut incoming = with_steering(incoming, &snapshot.steering);
                incoming.extend(kept_live);
                self.streams.retain(|run, _| {
                    !incoming.iter().any(|entry| {
                        entry.kind == TimelineKind::Assistant && entry.run_id == Some(*run)
                    })
                });
                if self.viewport.anchor.is_some() {
                    for entry in incoming {
                        if let Some(old) = self
                            .timeline
                            .iter_mut()
                            .find(|old| old.key() == entry.key())
                        {
                            *old = entry;
                        } else {
                            self.viewport.newer = true;
                        }
                    }
                } else {
                    self.replace_messages_preserving_tools(incoming);
                    self.merge_current_streams();
                    self.viewport.older = true;
                }
                self.questions_stored(last_run, &asked);
                self.hold_question();
                self.transcript_changed();
                self.truncate_timeline();
            }
            AppEvent::ActiveRunsSnapshot { runs } => {
                self.observed_runs = runs
                    .into_iter()
                    .map(|run| (run.session_id, run.run_id))
                    .collect();
                self.active_run_id = self
                    .active_session_id
                    .and_then(|id| self.observed_runs.get(&id).copied());
                if self.active_run_id.is_some() {
                    self.status = "Work in progress".into();
                }
            }
            AppEvent::SessionCreated(session) => {
                self.bind_editor(self.project_id.map(|project_id| SubmissionTarget {
                    project_id,
                    session_id: session.id,
                    workspace: self.workspace.clone(),
                }));
                if self.active_session_id != Some(session.id) {
                    self.followups
                        .pause_all("Session changed; use /queue continue after returning");
                    self.active_run_id = self.observed_runs.get(&session.id).copied();
                }
                self.active_session_id = Some(session.id);
                self.pending_approval = self.session_approvals.get(&session.id).cloned();
                self.active_session_title = bounded_text(&session.title);
                self.status = "New session created".into();
            }
            AppEvent::TaskAccepted(task) => {
                self.followups.admitted(task.id, task.session_id);
                if self.active_session_id == Some(task.session_id) {
                    self.status = task.lifecycle.label().into();
                    if let Some(target) = self.submission_target() {
                        self.active_run_id =
                            self.followups.active_run(&target).or(self.active_run_id);
                    }
                }
            }
            AppEvent::RunStatusChanged { run_id, lifecycle } => {
                let target = self.followups.target_for_run(run_id);
                let belongs_here = target
                    .as_ref()
                    .is_some_and(|target| Some(target) == self.submission_target().as_ref())
                    || self.active_run_id == Some(run_id)
                    || self.active_session_id.is_none()
                    || (self.goals.supervised && target.is_none());
                if belongs_here {
                    self.question_over(Some(run_id));
                }
                if lifecycle.is_terminal() {
                    // The run's requests change the OpenCode Go limits.
                    self.go_usage_wanted |= self.go_profile.is_some();
                    self.sources_wanted |= self.has_usage_sources;
                    self.followups.terminal(run_id, lifecycle);
                    self.observed_runs.retain(|_, active| *active != run_id);
                    if self.active_run_id == Some(run_id) {
                        self.active_run_id = None;
                    }
                    if belongs_here {
                        self.status = lifecycle.label().into();
                        self.interrupt_armed = false;
                        if lifecycle == TaskLifecycle::Complete && self.speaking.wants_replies() {
                            let reply = self.timeline.iter().rev().find(|entry| {
                                entry.run_id == Some(run_id)
                                    && entry.kind == TimelineKind::Assistant
                            });
                            if let Some(reply) = reply.map(|entry| entry.text.clone()) {
                                self.speaking.read(reply);
                            }
                        }
                    }
                } else if belongs_here {
                    if self.active_run_id != Some(run_id) {
                        self.speaking.prepare();
                    }
                    self.active_run_id = Some(run_id);
                    if let Some(session) = self.active_session_id {
                        self.observed_runs.insert(session, run_id);
                    }
                    self.status = if lifecycle == TaskLifecycle::Running {
                        "Waiting for model (answer or tool call)".into()
                    } else {
                        lifecycle.label().into()
                    };
                }
            }
            AppEvent::SteeringChanged(steering) => {
                let current = self.run_is_current(steering.run_id);
                match steering.lifecycle {
                    argentum_domain::SteeringLifecycle::Pending => {
                        self.pending_steering
                            .insert(steering.entry_id, steering.run_id);
                    }
                    argentum_domain::SteeringLifecycle::Included
                    | argentum_domain::SteeringLifecycle::NotApplied => {
                        self.pending_steering.remove(&steering.entry_id);
                    }
                }
                if !current {
                    return;
                }
                let message = match steering.lifecycle {
                    argentum_domain::SteeringLifecycle::Pending => format!(
                        "Steering {} pending at position {} ({} bytes)",
                        steering.entry_id, steering.position, steering.text_bytes
                    ),
                    argentum_domain::SteeringLifecycle::Included => format!(
                        "Steering {} included in a model request at position {}. Inclusion does not prove model obedience.",
                        steering.entry_id, steering.position
                    ),
                    argentum_domain::SteeringLifecycle::NotApplied => format!(
                        "Steering {} was not applied: {}",
                        steering.entry_id,
                        steering.reason.as_deref().unwrap_or("run settled")
                    ),
                };
                self.status = bounded_text(&message);
                self.append_system(&message);
            }
            AppEvent::AssistantDelta { run_id, text } => {
                self.remember_stream(run_id, &text);
                if self.run_is_current(run_id) {
                    review::note_output(self);
                    self.status = "Receiving response".into();
                    self.append_assistant_delta(run_id, &text);
                }
            }
            AppEvent::AssistantReasoningDelta { run_id, text } => {
                if self.active_run_id != Some(run_id) && self.active_session_id.is_some() {
                    return;
                }
                // The app splits a reply into steps; the terminal shows the
                // thinking as plain text.
                let text = if text.contains([
                    argentum_domain::REASONING_STEP_MARK,
                    argentum_domain::reply_steps::REASONING_STEP_ANCHOR,
                ]) {
                    argentum_domain::reply_steps::plain_reasoning(&text)
                } else {
                    text
                };
                self.transcript_changed();
                if let Some(entry) = self.timeline.iter_mut().rev().find(|entry| {
                    entry.run_id == Some(run_id) && entry.kind == TimelineKind::Assistant
                }) {
                    append_bounded(&mut entry.detail, &text);
                } else {
                    self.timeline.push(TimelineEntry {
                        view_id: RunId::new_v4(),
                        message_id: None,
                        kind: TimelineKind::Assistant,
                        run_id: Some(run_id),
                        tool_call_id: None,
                        text: String::new(),
                        detail: bounded_text(&text),
                        state: "reasoning".into(),
                    });
                    self.truncate_timeline();
                }
            }
            AppEvent::ModelUsageUpdated {
                session_id,
                usage,
                model,
                ..
            } if self.active_session_id == Some(session_id) => {
                self.served_model = Some(bounded_text(&model));
                self.refresh_model_name();
                if self.active_run_id.is_none() {
                    // The provider's own limits from its latest reply, when it sent them.
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |elapsed| elapsed.as_secs());
                    self.status = match argentum_providers::rate_limits::latest_rate_limits(
                        &self.model_endpoint,
                    ) {
                        Some(limits) => {
                            format!(
                                "Used {} tokens. {}",
                                usage.total_tokens,
                                limits.summary(now)
                            )
                        }
                        None => format!("Used {} tokens", usage.total_tokens),
                    };
                }
            }
            AppEvent::ToolActivity {
                tool_call_id, text, ..
            } => {
                self.tool_activity.insert(tool_call_id, text);
            }
            AppEvent::FileChangeRecorded(record) => {
                if self.run_is_current(record.run_id) {
                    self.transcript_changed();
                    self.timeline.push(TimelineEntry {
                        view_id: RunId::new_v4(),
                        message_id: None,
                        kind: TimelineKind::Tool,
                        run_id: Some(record.run_id),
                        tool_call_id: None,
                        text: bounded_text(&match (record.additions, record.removals) {
                            (added, 0) => format!("+{added}: {}", record.relative_path),
                            (0, removed) => format!("-{removed}: {}", record.relative_path),
                            (added, removed) => {
                                format!("+{added} -{removed}: {}", record.relative_path)
                            }
                        }),
                        detail: String::new(),
                        state: tool_result_label(ToolResultState::Succeeded).into(),
                    });
                    self.truncate_timeline();
                }
            }
            AppEvent::MemorySnapshot { notes, notice, .. } => {
                self.memory_notes = notes;
                if let Some(notice) = notice {
                    self.append_system(&notice);
                }
                if std::mem::take(&mut self.memory_listing) {
                    self.append_system(&memory_listing(&self.memory_notes));
                }
            }
            AppEvent::WidgetsLoaded { widgets, change } => self.widgets_loaded(widgets, change),
            AppEvent::WidgetRead(reading) => self.widget_read(&reading),
            AppEvent::CodeServersLoaded { servers } => {
                if std::mem::take(&mut self.code_servers_asked) {
                    self.append_system(crate::code_servers::list(&servers).trim_end());
                }
            }
            AppEvent::RecapChanged {
                session_id,
                recap,
                problem,
            } => self.recap_changed(session_id, recap, problem),
            AppEvent::WorktreesChanged(worktrees) => self.worktrees_changed(worktrees),
            AppEvent::WorktreeBrought(changes) => self.changes_brought(&changes),
            AppEvent::ActionUndoChanged { session_id, undo } => {
                self.undo_changed(session_id, undo);
            }
            AppEvent::ModelTiersLoaded {
                settings,
                selected_profile_id,
                plan_model,
                recap_after,
                notice,
                ..
            } => {
                self.recaps.after = recap_after;
                self.model_tiers = settings;
                self.plan_model = plan_model;
                self.tier_profile = selected_profile_id;
                if let Some(notice) = notice {
                    self.append_system(&notice);
                }
                if std::mem::take(&mut self.tiers_listing) {
                    self.append_system(&tiers_listing(
                        &self.model_tiers,
                        self.plan_model.as_ref(),
                        self.recaps.after,
                    ));
                }
            }
            AppEvent::PlanUpdated { run_id, steps } => {
                if self.run_is_current(run_id) {
                    self.show_plan(run_id, &steps);
                }
            }
            AppEvent::QuestionAsked {
                run_id, questions, ..
            } => {
                if self.run_is_current(run_id) {
                    self.questions_come(run_id, &questions);
                }
            }
            AppEvent::ToolStarted(trace) => {
                if self.run_is_current(trace.run_id) {
                    self.status = format!("Executing {}", trace.tool_id);
                    self.append_tool(trace, "running");
                }
            }
            AppEvent::ToolFinished(trace) => {
                if self.run_is_current(trace.run_id) {
                    review::note_output(self);
                    self.status = "Waiting for model (answer or tool call)".into();
                    self.finish_tool(trace);
                }
            }
            AppEvent::ApprovalRequested(request) => {
                let review_owns_approval = review::approval(self, &request);
                let origin = self
                    .followups
                    .target_for_run(request.run_id)
                    .map(|target| target.session_id)
                    .or_else(|| {
                        self.observed_runs
                            .iter()
                            .find_map(|(session, run)| (*run == request.run_id).then_some(*session))
                    });
                if let Some(session) = origin {
                    self.session_approvals.insert(session, request.clone());
                    if self.active_session_id != Some(session) {
                        return;
                    }
                }
                self.pending_approval = Some(request.clone());
                self.status = "Approval required".into();
                self.timeline.push(TimelineEntry {
                    view_id: request.id,
                    message_id: None,
                    kind: TimelineKind::Approval,
                    run_id: Some(request.run_id),
                    tool_call_id: None,
                    text: "Approval required".into(),
                    detail: bounded_text(&format!(
                        "{} on {}. {}",
                        request.action, request.target, request.reason
                    )),
                    state: "waiting".into(),
                });
                self.truncate_timeline();
                if !review_owns_approval {
                    settings::approval(self, &request);
                }
            }
            AppEvent::ApprovalPreview {
                approval_id,
                changes,
                ..
            } => {
                let lines = crate::change_preview::lines(&changes);
                settings::preview(self, approval_id, &lines);
                self.change_previews.insert(approval_id, lines);
            }
            AppEvent::ApprovalResolved {
                approval_id,
                approved,
            } => {
                self.change_previews.remove(&approval_id);
                review::approval_resolved(self, approval_id, approved);
                self.session_approvals
                    .retain(|_, request| request.id != approval_id);
                if self.pending_approval.as_ref().map(|request| request.id) != Some(approval_id) {
                    return;
                }
                self.pending_approval = None;
                self.status = if approved {
                    "Approval granted".into()
                } else {
                    "Approval rejected".into()
                };
            }
            AppEvent::RestoreCompleted(result) => {
                if review::restore_completed(self, &result) {
                    self.status = format!("Restored {}", bounded_text(&result.relative_path));
                }
            }
            AppEvent::ProviderProfilesSnapshot { profiles } => {
                self.apply_provider_profiles(&profiles);
            }
            AppEvent::UsageLoaded {
                profile_id,
                report,
                error,
            } => {
                if self.go_profile.as_deref() == Some(profile_id.as_str()) {
                    self.go_refresh.finish(now_seconds(), error.is_empty());
                    // A failed read keeps the last windows and balance.
                    if error.is_empty() {
                        self.usage_balance = report
                            .as_ref()
                            .and_then(|report| report.balance.as_ref())
                            .map(|balance| balance.short.clone())
                            .filter(|short| !short.is_empty());
                        self.go_usage =
                            report
                                .filter(|report| !report.windows.is_empty())
                                .map(|report| {
                                    (
                                        report.compact(),
                                        report.windows.iter().any(|window| window.limited),
                                    )
                                });
                    }
                }
            }
            AppEvent::UsageSourcesLoaded { readings } => {
                let all_read = readings.iter().all(|reading| reading.error.is_empty());
                self.sources_refresh.finish(now_seconds(), all_read);
                // A source that fails keeps its last text; the rest are replaced.
                // The footer shows one item, so no two read the same: the most
                // used window with its source name, or the first balance, and
                // "+N" for the rest. The Usage panel has the full detail.
                if all_read {
                    let mut windows = Vec::new();
                    let mut amounts = Vec::new();
                    for reading in &readings {
                        let Some(report) = reading.report.as_ref() else {
                            continue;
                        };
                        let label = bounded_text(&reading.label);
                        for window in &report.windows {
                            windows.push((
                                window.limited,
                                window.percent,
                                format!("{label} {} {}%", window.name(), window.percent),
                            ));
                        }
                        if let Some(balance) = report.balance.as_ref() {
                            if !balance.short.is_empty() {
                                amounts.push(format!("{label} {}", balance.short));
                            }
                        }
                    }
                    let limited = windows.iter().any(|(limited, _, _)| *limited);
                    let total = windows.len().max(amounts.len());
                    let top = windows
                        .into_iter()
                        .max_by_key(|(limited, percent, _)| (*limited, *percent))
                        .map(|(_, _, text)| text)
                        .or_else(|| amounts.into_iter().next());
                    self.sources_usage = top.map(|text| {
                        let more = total.saturating_sub(1);
                        (
                            if more > 0 {
                                format!("{text} +{more}")
                            } else {
                                text
                            },
                            limited,
                        )
                    });
                }
            }
            AppEvent::UsageSettingsLoaded { settings } => {
                self.refresh_minutes = settings.refresh_minutes;
                let had_sources =
                    std::mem::replace(&mut self.has_usage_sources, !settings.sources.is_empty());
                if !self.has_usage_sources {
                    self.sources_usage = None;
                } else if !had_sources {
                    self.sources_wanted = true;
                }
            }
            AppEvent::ModuleSettingsSnapshot { settings } => {
                self.speaking.apply_settings(&settings);
            }
            AppEvent::HarnessSnapshotLoaded(snapshot) => {
                self.speaking.apply_harness(&snapshot);
                self.permission_mode = snapshot
                    .execution_profiles
                    .iter()
                    .find(|profile| profile.selected)
                    .map(|profile| profile.label.clone())
                    .unwrap_or_else(|| snapshot.selected_execution_profile_id.clone());
            }
            AppEvent::Error { message, .. } => {
                self.status = format!("Error: {}", bounded_text(&message));
                self.append_system(&format!("Error: {message}"));
            }
            AppEvent::RunError {
                session_id,
                message,
                code,
                ..
            } if self.active_session_id == Some(session_id) => {
                let failure = match code.as_deref() {
                    Some(code) if !code.is_empty() => format!("[{code}] {message}"),
                    _ => message,
                };
                self.status = format!("Run failed: {}", bounded_text(&failure));
                self.append_system(&format!("Run failed: {failure}"));
            }
            _ => {}
        }
    }

    pub fn command_started(&mut self, command: &AppCommand) {
        match command {
            AppCommand::SubmitTask { .. } | AppCommand::SubmitTaskWithFiles { .. } => {
                self.status = "Submitting".into();
            }
            AppCommand::CancelRun { .. } => {
                self.status = "Interrupt requested".into();
            }
            AppCommand::NewSession | AppCommand::SelectSession { .. } => {
                self.session_transition = true;
                self.followups
                    .pause_all("Session switch requested; use /queue continue to resume");
                self.status = "Switching session".into();
            }
            _ => {}
        }
    }

    fn command_finished(&mut self, kind: CommandKind, result: &Result<(), String>) {
        if kind == CommandKind::Access {
            self.access_pending = false;
            self.overlay = None;
            self.access_review = None;
        }
        if kind == CommandKind::Compact {
            if self.active_run_id == self.manual_compaction {
                self.active_run_id = None;
            }
            self.manual_compaction = None;
            self.manual_cancellation = None;
        }
        if kind == CommandKind::Aside {
            self.aside_ended();
        }
        if kind == CommandKind::Session {
            self.session_transition = false;
        }
        if let Err(message) = result {
            review::command_failed(self);
            self.status = format!("Command failed: {}", bounded_text(message));
            self.append_system(&format!("Command failed: {message}"));
        }
    }

    fn body_lines(&self, width: u16) -> Vec<String> {
        let width = usize::from(
            if width == 0 {
                self.terminal_width
            } else {
                width
            }
            .max(1),
        );
        let mut lines = Vec::new();
        let _ = self.no_color;
        push_wrapped(&mut lines, "ARGENTUM", width);
        if !self.project_name.is_empty() {
            push_wrapped(
                &mut lines,
                &format!("project: {}", self.project_name),
                width,
            );
        }
        push_wrapped(
            &mut lines,
            &format!("workspace: {}", self.workspace.display()),
            width,
        );
        push_wrapped(
            &mut lines,
            &format!("provider: {}  model: {}", self.provider_label, self.model),
            width,
        );
        push_wrapped(
            &mut lines,
            &format!("permission: {}", self.permission_mode),
            width,
        );
        if self.goals.now.is_some() {
            push_wrapped(&mut lines, &self.goal_in_words(), width);
        }
        if let Some(authority) = self.platform_authority.as_ref() {
            push_wrapped(
                &mut lines,
                &format!(
                    "authority: {} {:?} generation {}",
                    authority.platform(),
                    authority.state(),
                    authority.generation()
                ),
                width,
            );
        }
        let session = if self.active_session_title.is_empty() {
            self.active_session_id
                .map(|id| id.to_string())
                .unwrap_or_else(|| "none".into())
        } else {
            self.active_session_title.clone()
        };
        push_wrapped(&mut lines, &format!("session: {session}"), width);
        push_wrapped(&mut lines, &format!("status: {}", self.status), width);
        lines.push(String::new());

        for entry in &self.timeline {
            let prefix = match entry.kind {
                TimelineKind::User => "you",
                TimelineKind::Assistant => "argentum",
                TimelineKind::Tool => "tool",
                TimelineKind::Approval => "approval",
                TimelineKind::System => "info",
            };
            push_wrapped(
                &mut lines,
                &format!("{prefix}: {}", bounded_text(&entry.text)),
                width,
            );
            if !entry.detail.is_empty() {
                push_wrapped(
                    &mut lines,
                    &format!("  {}", bounded_text(&entry.detail)),
                    width,
                );
            }
            if !entry.state.is_empty() && entry.kind == TimelineKind::Tool {
                push_wrapped(&mut lines, &format!("  state: {}", entry.state), width);
            }
        }

        let (retained, bytes) = self.followups.totals();
        if retained > 0 {
            push_wrapped(&mut lines, &format!("queue: {} pending, {retained}/{MAX_QUEUE_ENTRIES} retained, {bytes}/{MAX_QUEUE_BYTES} bytes; memory only. /queue inspect", self.followups.pending_count()), width);
            if let Some(target) = self.submission_target() {
                let pending = self.followups.pending_list(&target);
                for (index, prompt) in pending.iter().take(FOOTER_QUEUE_ROWS).enumerate() {
                    push_wrapped(
                        &mut lines,
                        &format!("  {}. {}", index + 1, queue_preview(prompt)),
                        width,
                    );
                }
                if pending.len() > FOOTER_QUEUE_ROWS {
                    push_wrapped(
                        &mut lines,
                        &format!(
                            "  and {} more. /queue lists all",
                            pending.len() - FOOTER_QUEUE_ROWS
                        ),
                        width,
                    );
                }
            }
            if let Some(reason) = self
                .submission_target()
                .as_ref()
                .and_then(|target| self.followups.pause_reason(target))
            {
                push_wrapped(
                    &mut lines,
                    &format!("queue paused: {}", bounded_text(reason)),
                    width,
                );
            }
        }
        if let Some(request) = &self.pending_approval {
            push_wrapped(
                &mut lines,
                &format!(
                    "Approval required: {} on {}. Reply y or n.",
                    request.action, request.target
                ),
                width,
            );
        }
        for line in self.question_lines() {
            push_wrapped(&mut lines, &line, width);
        }

        lines
    }

    pub fn render(&self, width: u16) -> String {
        if let Some(rows) = self.overlay_rows(usize::from(width.max(1)), 24) {
            return rows.join("\n");
        }
        let mut lines = self.body_lines(width);
        let width = usize::from(width.max(1));
        lines.push(String::new());
        if let Some(chips) = self.chips_line() {
            push_wrapped(&mut lines, &chips, width);
        }
        let mut composer_lines = self.composer.split('\n');
        if let Some(first) = composer_lines.next() {
            push_wrapped(&mut lines, &format!("> {first}"), width);
        }
        for line in composer_lines {
            push_wrapped(&mut lines, &format!("  {line}"), width);
        }
        push_wrapped(
            &mut lines,
            "Enter submit  Shift+Enter newline  Tab complete  Ctrl+C interrupt",
            width,
        );
        if self.interrupt_armed {
            push_wrapped(&mut lines, "Press Ctrl+C again to exit.", width);
        }
        if self.quit_armed {
            push_wrapped(
                &mut lines,
                "Quit confirmation pending: repeat /quit, or /queue continue to keep working.",
                width,
            );
        }

        let mut output = lines.join("\n");
        output.push('\n');
        output
    }

    fn insert_text(&mut self, text: &str) {
        let available = MAX_COMPOSER_BYTES.saturating_sub(self.composer.len());
        if text.len() > available {
            self.status = "Input exceeds 128 KiB; insertion rejected, draft unchanged".into();
            return;
        }
        self.composer.insert_str(self.composer_cursor, text);
        self.composer_cursor += text.len();
        self.history_index = None;
        self.completion_index = 0;
    }

    fn previous_cursor(&self) -> usize {
        self.composer[..self.composer_cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_cursor(&self) -> usize {
        self.composer[self.composer_cursor..]
            .graphemes(true)
            .next()
            .map_or(self.composer_cursor, |g| self.composer_cursor + g.len())
    }

    fn submit_composer(&mut self) -> TuiAction {
        let prompt = self.composer.clone();
        if prompt.trim().is_empty() && self.pending_files.is_empty() {
            if let Some(action) = self.answer_question("") {
                return action;
            }
            self.status = "Enter a message or /help.".into();
            return TuiAction::Redraw;
        }
        if prompt.starts_with('/') {
            let name = prompt.split_whitespace().next().unwrap_or_default();
            if let Some(c) = menu::COMMANDS.iter().find(|c| c.name == name) {
                if let Some(reason) = self.command_unavailable(c) {
                    self.status = reason.into();
                    return TuiAction::Redraw;
                }
                if prompt.split_whitespace().count() == 1 {
                    if let Some(view) = c.view {
                        self.clear_composer();
                        return TuiAction::Ui(menu::Request::Open(view));
                    }
                }
            }
        }
        if self.local_text_mode {
            if !self.pending_files.is_empty() && !prompt.starts_with('/') {
                return self.submit_with_files(prompt);
            }
            if prompt.starts_with('/') {
                self.clear_composer();
                if prompt.trim() == "/quit" {
                    return TuiAction::Exit;
                }
                if prompt.trim() == "/stop" {
                    return self.handle_ctrl_c();
                }
                self.append_system("Local text-only chat: /quit exits, Ctrl+C cancels. Coding tools and task commands are unavailable. Messages are kept only in this session.");
                return TuiAction::Redraw;
            }
            if self.settings_busy || self.coding_preflight_issue.is_some() {
                self.status = format!(
                    "Draft retained: {}",
                    self.coding_preflight_issue
                        .as_deref()
                        .unwrap_or("wait for settings to finish")
                );
                return TuiAction::Redraw;
            }
            if self.active_run_id.is_some() || prompt.len() > self.local_text_limit {
                self.status = format!("Draft retained: wait or Ctrl+C to cancel. Local text allowance is {} UTF-8 bytes after host context.",self.local_text_limit);
                return TuiAction::Redraw;
            }
            self.clear_composer();
            self.record_user_prompt(&prompt);
            return TuiAction::LocalText(prompt);
        }
        if let Some(request) = self.pending_approval.clone() {
            let approval = match prompt.trim().to_ascii_lowercase().as_str() {
                "y" | "yes" => Some(TuiAction::Dispatch(AppCommand::ApproveTool {
                    approval_id: request.id,
                    scope: ApprovalScope::Once,
                })),
                "n" | "no" => Some(TuiAction::Dispatch(AppCommand::RejectTool {
                    approval_id: request.id,
                })),
                _ => None,
            };
            if let Some(action) = approval {
                self.clear_composer();
                return action;
            }
        }

        if let Some(asked) = argentum_view::goal::asked(&prompt) {
            return self.goal_command(asked, prompt);
        }
        if !prompt.starts_with('/') {
            if let Some(action) = self.answer_question(&prompt) {
                return action;
            }
        }
        if prompt
            .split_whitespace()
            .next()
            .is_some_and(|command| command.eq_ignore_ascii_case("/steer"))
        {
            if self.steering_with_files_refused() {
                return TuiAction::Redraw;
            }
            let text = prompt
                .split_once(char::is_whitespace)
                .map_or("", |(_, text)| text)
                .trim()
                .to_owned();
            return self.submit_steering(text);
        }
        if prompt.starts_with('/') {
            self.clear_composer();
            return self.handle_slash_command(&prompt);
        }
        if !self.pending_files.is_empty() {
            return self.submit_with_files(prompt);
        }
        self.submit_prompt(prompt)
    }

    fn submit_prompt(&mut self, prompt: String) -> TuiAction {
        self.submit_scoped_prompt(prompt, self.counts_towards())
    }

    /// `/queue`: the waiting follow-ups with the numbers `/queue edit N` and
    /// `/queue rm N` use.
    fn list_queue(&mut self) {
        let Some(target) = self.submission_target() else {
            return;
        };
        let pending = self
            .followups
            .pending_list(&target)
            .into_iter()
            .map(queue_preview)
            .collect::<Vec<_>>();
        if pending.is_empty() {
            self.append_system("No follow-ups are waiting.");
            return;
        }
        self.append_system(&format!(
            "{} follow-up(s) waiting. /queue edit N moves one into the composer, /queue rm N removes it.",
            pending.len()
        ));
        for (index, preview) in pending.iter().enumerate() {
            self.append_system(&format!("{}. {preview}", index + 1));
        }
    }

    /// `/queue edit N` moves a waiting follow-up into the composer, after
    /// anything already typed there. `/queue rm N` drops it. The text stays in
    /// the input history, so a removed follow-up can be recalled with Up.
    fn edit_queued_command(&mut self, number: Option<&str>, remove: bool) {
        let verb = if remove { "rm" } else { "edit" };
        let Some(number) = number.and_then(|number| number.parse::<usize>().ok()) else {
            self.status = format!("Usage: /queue {verb} N, where N is the number /queue shows");
            return;
        };
        let Some(target) = self.submission_target() else {
            return;
        };
        let Some(prompt) = self.followups.take_pending(&target, number) else {
            self.status =
                format!("There is no waiting follow-up {number}. Use /queue to list them");
            return;
        };
        if remove {
            self.status = format!("Removed follow-up {number}");
            self.append_system(&format!(
                "Removed follow-up {number}: {}",
                queue_preview(&prompt)
            ));
        } else {
            let joined = if self.composer.trim().is_empty() {
                prompt
            } else {
                format!("{}\n{prompt}", self.composer.trim_end())
            };
            self.composer = joined;
            self.composer_cursor = self.composer.len();
            self.history_index = None;
            self.status = format!("Follow-up {number} is in the composer; Enter sends it");
        }
    }

    /// A steering note the run accepted stays in the transcript as the
    /// owner's message, marked as sent during the run.
    fn record_steering_note(&mut self, entry_id: argentum_domain::SteeringEntryId, text: &str) {
        self.transcript_changed();
        self.timeline.push(steering_entry(entry_id, text));
        self.truncate_timeline();
    }

    fn submit_steering(&mut self, text: String) -> TuiAction {
        if self.local_text_mode {
            self.status = "Steering is unavailable in local text-only chat; draft retained.".into();
            return TuiAction::Redraw;
        }
        if text.trim().is_empty() {
            self.status = "Steering text is required; draft retained.".into();
            return TuiAction::Redraw;
        }
        let Some(run_id) = self.active_run_id else {
            self.status = "No active ordinary run is eligible for steering; draft retained.".into();
            return TuiAction::Redraw;
        };
        let Some(target) = self.submission_target() else {
            self.status = "Workspace/session identity is not loaded; draft retained.".into();
            return TuiAction::Redraw;
        };
        TuiAction::Steer {
            submission: argentum_runtime::SteeringSubmission {
                id: RunId::new_v4(),
                run_id,
                target,
                text,
            },
            draft: self.composer.clone(),
        }
    }

    fn submit_scoped_prompt(
        &mut self,
        prompt: String,
        goal_id: Option<argentum_domain::GoalId>,
    ) -> TuiAction {
        if self.settings_busy {
            self.status = "Settings are being applied; draft retained.".into();
            return TuiAction::Redraw;
        }
        if goal_id.is_none() && self.coding_preflight_issue.is_some() {
            let issue = self
                .coding_preflight_issue
                .as_deref()
                .unwrap_or("the selected provider does not support the coding workflow");
            self.status = format!(
                "Coding workflow unavailable: {issue}. Draft retained; use /setup to choose a supported provider."
            );
            return TuiAction::Redraw;
        }
        if self.manual_compaction.is_some() {
            self.status = "Manual compaction is active; draft retained. Wait or use /stop.".into();
            return TuiAction::Redraw;
        }
        let Some(target) = self.submission_target() else {
            self.status = "Workspace/session identity is not loaded; draft retained".into();
            return TuiAction::Redraw;
        };
        let queued = self.followups.enqueue_with_skill(
            target.clone(),
            prompt.clone(),
            goal_id,
            self.next_skill.clone(),
        );
        match queued {
            Ok(id) => {
                self.next_skill = None;
                self.clear_composer();
                self.record_user_prompt(&prompt);
                if self
                    .active_run_id
                    .is_some_and(|run| self.followups.target_for_run(run).is_none())
                {
                    self.followups.pause(&target, "Waiting behind an untracked run; use /queue continue after checking its settlement");
                }
                self.status = format!(
                    "Accepted {id}; {} pending (memory only)",
                    self.followups.pending_count()
                );
                self.take_ready_submission()
                    .map_or(TuiAction::Redraw, |submission| {
                        TuiAction::Submit(Box::new(submission))
                    })
            }
            Err(reason) => {
                self.status = reason.into();
                self.append_system(reason);
                TuiAction::Redraw
            }
        }
    }

    /// `/memory [add TEXT | edit N TEXT | delete N | export]`. N is the
    /// number `/memory` shows. Every change goes through the runtime, which
    /// refuses a note that looks like it holds a secret.
    fn memory_command(&mut self, prompt: &str) -> TuiAction {
        let rest = prompt
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest)
            .trim();
        let (action, rest) = rest
            .split_once(char::is_whitespace)
            .map_or((rest, ""), |(action, rest)| (action, rest.trim()));
        let note_id = |state: &Self, number: &str| {
            number
                .parse::<usize>()
                .ok()
                .and_then(|number| state.memory_notes.get(number.wrapping_sub(1)))
                .map(|note| note.id)
        };
        match action.to_ascii_lowercase().as_str() {
            "" | "list" => {
                self.memory_listing = true;
                TuiAction::Dispatch(AppCommand::ListMemory)
            }
            "add" if !rest.is_empty() => {
                self.memory_listing = true;
                TuiAction::Dispatch(AppCommand::AddMemoryNote { text: rest.into() })
            }
            "edit" => {
                let (number, text) = rest
                    .split_once(char::is_whitespace)
                    .map_or((rest, ""), |(number, text)| (number, text.trim()));
                match note_id(self, number).filter(|_| !text.is_empty()) {
                    Some(id) => {
                        self.memory_listing = true;
                        TuiAction::Dispatch(AppCommand::UpdateMemoryNote {
                            id,
                            text: text.into(),
                        })
                    }
                    None => {
                        self.append_system("Usage: /memory edit N TEXT, with N from /memory.");
                        TuiAction::Redraw
                    }
                }
            }
            "delete" => match note_id(self, rest) {
                Some(id) => {
                    self.memory_listing = true;
                    TuiAction::Dispatch(AppCommand::DeleteMemoryNote { id })
                }
                None => {
                    self.append_system("Usage: /memory delete N, with N from /memory.");
                    TuiAction::Redraw
                }
            },
            "export" => {
                let mut text = String::from("# Project memory\n");
                for note in &self.memory_notes {
                    text.push_str(&format!("\n- {}", note.text));
                }
                self.append_system(&text);
                TuiAction::Redraw
            }
            _ => {
                self.append_system(
                    "Usage: /memory, /memory add TEXT, /memory edit N TEXT, /memory delete N, /memory export",
                );
                TuiAction::Redraw
            }
        }
    }
    /// Whether the session on screen plans before it works.
    fn plans_first(&self) -> bool {
        self.plan
            .is_some_and(|(session, _)| Some(session) == self.active_session_id)
    }

    /// The session was read again. A plan that is new to this screen is announced.
    fn show_chat_plan(
        &mut self,
        session: argentum_domain::SessionId,
        plan: Option<argentum_domain::session_work::ChatPlan>,
    ) {
        let plan = plan.map(|plan| (session, plan));
        let is_new = self.plan != plan;
        self.plan = plan;
        if is_new && plan.is_some_and(|(_, plan)| plan.ready.is_some()) {
            self.append_system(
                "Plan ready. /plan go starts the work, and another message changes the plan.",
            );
        }
    }

    fn plan_turned(&mut self, on: bool, turned: Result<(), HostError>) {
        match turned {
            Ok(()) if on => self.append_system(
                "Plan first is on. Messages only plan, and nothing is changed until /plan go.",
            ),
            Ok(()) => self.append_system("Plan first is off. Messages start the work."),
            Err(error) => self.append_system(&format!("Not changed: {error}")),
        }
    }

    fn no_plan_started(&mut self, error: Option<HostError>) {
        match error {
            Some(error) => self.append_system(&format!("Not started: {error}")),
            None => self.append_system("There is no plan to carry out. /plan on makes one first."),
        }
    }

    /// `/plan [on | off | go]`.
    fn plan_command(&mut self, what: Option<&str>) -> TuiAction {
        let Some(session) = self.active_session_id else {
            self.append_system("There is no session to plan in yet.");
            return TuiAction::Redraw;
        };
        match what {
            None => TuiAction::PlanFirst {
                session,
                on: !self.plans_first(),
            },
            Some(what @ ("on" | "off")) => TuiAction::PlanFirst {
                session,
                on: what == "on",
            },
            Some("go") if self.active_run_id.is_some() => {
                self.append_system("Stop the run or wait for it first.");
                TuiAction::Redraw
            }
            // What would hold the message back is checked before the planning ends.
            Some("go") if self.settings_busy || self.manual_compaction.is_some() => {
                self.append_system("Wait until the settings are applied and try again.");
                TuiAction::Redraw
            }
            Some("go") => TuiAction::StartWork(session),
            Some(_) => {
                self.append_system("Usage: /plan [on | off | go]");
                TuiAction::Redraw
            }
        }
    }

    /// `/tiers`, `/tier add NAME MODEL [PROFILE]`, `/tier remove NAME`,
    /// `/tier use STEP NAME|selected`, `/tier titles on|off`. Changes go to
    /// the runtime, which checks them and refuses a profile that is not set up.
    fn tier_command(&mut self, prompt: &str) -> TuiAction {
        use argentum_domain::model_tiers::{ModelStep, ModelTier};
        let words: Vec<&str> = prompt.split_whitespace().skip(1).collect();
        let mut settings = self.model_tiers.clone();
        let usage = "Usage: /tiers, /tier add NAME MODEL [PROFILE], /tier remove NAME, /tier use planning|editing|summaries|titles NAME|selected, /tier plans MODEL [PROFILE]|selected, /tier titles on|off";
        match words.as_slice() {
            [] | ["list"] => {
                self.tiers_listing = true;
                return TuiAction::Dispatch(AppCommand::LoadModelTiers);
            }
            ["add", name, model, rest @ ..] if rest.len() <= 1 => {
                let Some(profile_id) = rest
                    .first()
                    .map(|profile| (*profile).to_owned())
                    .or_else(|| self.tier_profile.clone())
                else {
                    self.append_system("Run /tiers first, or name the provider profile.");
                    return TuiAction::Redraw;
                };
                settings.tiers.retain(|tier| tier.name != *name);
                settings.tiers.push(ModelTier {
                    name: (*name).to_owned(),
                    profile_id,
                    model: (*model).to_owned(),
                });
            }
            ["remove", name] => {
                settings.tiers.retain(|tier| tier.name != *name);
                settings.steps.retain(|_, tier| tier != name);
            }
            ["plans", "selected"] => {
                self.tiers_listing = true;
                return TuiAction::Dispatch(AppCommand::SetPlanModel { model: None });
            }
            ["plans", model, rest @ ..] if rest.len() <= 1 => {
                let profile = rest.first().map(|profile| (*profile).to_owned());
                let Some(profile_id) = profile.or_else(|| self.tier_profile.clone()) else {
                    self.append_system("Run /tiers first, or name the provider profile.");
                    return TuiAction::Redraw;
                };
                self.tiers_listing = true;
                return TuiAction::Dispatch(AppCommand::SetPlanModel {
                    model: Some(argentum_domain::model_tiers::ChosenModel {
                        profile_id,
                        model: (*model).to_owned(),
                    }),
                });
            }
            ["titles", switch @ ("on" | "off")] => {
                settings.session_titles = *switch == "on";
            }
            ["use", step, name] => {
                let Some(step) = ModelStep::parse(step) else {
                    self.append_system(usage);
                    return TuiAction::Redraw;
                };
                if *name == "selected" {
                    settings.steps.remove(&step);
                } else {
                    settings.steps.insert(step, (*name).to_owned());
                }
            }
            _ => {
                self.append_system(usage);
                return TuiAction::Redraw;
            }
        }
        self.tiers_listing = true;
        TuiAction::Dispatch(AppCommand::SaveModelTiers { settings })
    }

    fn handle_slash_command(&mut self, prompt: &str) -> TuiAction {
        let mut parts = prompt.split_whitespace();
        let command = parts.next().unwrap_or_default().to_ascii_lowercase();
        if prompt.split_whitespace().count() == 1 {
            if let Some(view) = menu::COMMANDS
                .iter()
                .find(|c| c.name == command)
                .and_then(|c| c.view)
            {
                return TuiAction::Ui(menu::Request::Open(view));
            }
        }
        match command.as_str() {
            "/attach" => self.attach_command(prompt),
            "/detach" => self.detach_command(prompt),
            "/live" => self.live_command(),
            "/steer" => {
                if self.steering_with_files_refused() {
                    return TuiAction::Redraw;
                }
                let text = prompt
                    .split_once(char::is_whitespace)
                    .map_or("", |(_, text)| text)
                    .trim()
                    .to_owned();
                self.submit_steering(text)
            }
            "/goal-run" => {
                let mut arguments = prompt.splitn(3, char::is_whitespace);
                arguments.next();
                let id = arguments
                    .next()
                    .and_then(|value| value.parse::<argentum_domain::GoalId>().ok());
                let task = arguments.next().unwrap_or_default().trim();
                if let Some(id) = id.filter(|_| !task.is_empty()) {
                    self.submit_scoped_prompt(task.to_owned(), Some(id))
                } else {
                    self.append_system("Usage: /goal-run GOAL_ID TASK. Association applies only to this queue entry.");
                    TuiAction::Redraw
                }
            }
            "/help" => {
                self.append_system(
                    "Commands: /help /setup /new /fork /back [N] /bring-back /btw QUESTION /plan [on|off|go] /recap [off|1|4|24] /undo [N] /goal [TEXT|pause|resume|confirm|clear] /skip /worktree [on|off|bring|take-back|remove|always|never] /sessions /resume SESSION_ID /queue [list|edit N|rm N|continue|discard] /steer TEXT /attach PATH /detach [N] /memory /widgets [ID] /code /stop /retry /quit",
                );
                TuiAction::Redraw
            }
            "/setup" => {
                self.append_system("Run 'argentum setup' to review or change onboarding.");
                TuiAction::Redraw
            }
            "/new" => {
                if self.active_run_id.is_some()
                    || self
                        .submission_target()
                        .as_ref()
                        .is_some_and(|target| self.followups.has_in_flight(target))
                {
                    self.status = "Wait for the current run before switching sessions".into();
                    TuiAction::Redraw
                } else {
                    TuiAction::Dispatch(AppCommand::NewSession)
                }
            }
            "/back" => self.go_back(parts.next()),
            "/plan" => self.plan_command(parts.next()),
            "/recap" => self.recap_command(parts.next()),
            "/undo" => self.undo_command(parts.next()),
            "/worktree" => self.worktree_command(prompt),
            "/skip" => self.skip_question(),
            "/bring-back" => match self.active_session_id {
                Some(session_id) if self.active_run_id.is_none() => {
                    self.jump_latest();
                    TuiAction::Dispatch(AppCommand::BringBack { session_id })
                }
                _ => {
                    self.append_system("Stop the run or wait for it first.");
                    TuiAction::Redraw
                }
            },
            "/sessions" => {
                if self.sessions.is_empty() {
                    self.append_system("No sessions are available.");
                } else {
                    let sessions = self
                        .sessions
                        .iter()
                        .map(|session| {
                            let marker = if Some(session.id) == self.active_session_id {
                                "*"
                            } else {
                                " "
                            };
                            format!("{marker} {}  {}", session.id, session.title)
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.append_system(&sessions);
                }
                TuiAction::Redraw
            }
            "/resume" => {
                let Some(value) = parts.next() else {
                    self.append_system("Usage: /resume SESSION_ID");
                    return TuiAction::Redraw;
                };
                match value.parse() {
                    Ok(session_id) => TuiAction::Dispatch(AppCommand::SelectSession { session_id }),
                    Err(_) => {
                        self.append_system("Session ID is not valid.");
                        TuiAction::Redraw
                    }
                }
            }
            "/stop" => {
                if let Some(cancellation) = &self.manual_cancellation {
                    cancellation.cancel();
                }
                if let Some(target) = self.submission_target() {
                    self.followups.request_cancel(&target);
                }
                if let Some(run_id) = self.active_run_id.or(self.manual_compaction) {
                    if let Some(target) = self.submission_target() {
                        let _ = self.followups.take_cancel(&target);
                    }
                    self.stop_run(run_id)
                } else {
                    self.status = if self
                        .submission_target()
                        .as_ref()
                        .is_some_and(|target| self.followups.has_in_flight(target))
                    {
                        "Cancellation requested for the current handoff; later items paused".into()
                    } else {
                        "No run is active; pending items remain paused".into()
                    };
                    TuiAction::Redraw
                }
            }
            "/retry" => {
                let Some(prompt) = self.history.last().cloned() else {
                    self.append_system("There is no previous prompt to retry.");
                    return TuiAction::Redraw;
                };
                self.submit_prompt(prompt)
            }
            "/queue" => {
                match parts.next() {
                    None | Some("list") => self.list_queue(),
                    Some("inspect") => {
                        for line in self.followups.describe().lines() {
                            self.append_system(line);
                        }
                    }
                    Some("edit") => self.edit_queued_command(parts.next(), false),
                    Some("rm") | Some("remove") => self.edit_queued_command(parts.next(), true),
                    Some("continue") => {
                        if let Some(target) = self.submission_target() {
                            match self.followups.continue_selected(&target) {
                                Ok(()) => {
                                    self.quit_armed = false;
                                    self.queue_continue_requested = true;
                                    self.status = "Selected queue continued; waiting for any current submission to settle".into();
                                }
                                Err(reason) => self.status = reason.into(),
                            }
                        }
                    }
                    Some("discard") => {
                        if let Some(target) = self.submission_target() {
                            let count = self.followups.discard_pending(&target);
                            self.status = format!("Discarded {count} pending prompts; admitted work was not cancelled");
                            self.append_system(&self.status.clone());
                        }
                    }
                    _ => {
                        self.status =
                            "Usage: /queue [list|inspect|continue|discard|edit N|rm N]".into()
                    }
                }
                TuiAction::Redraw
            }
            "/memory" => self.memory_command(prompt),
            "/tiers" | "/tier" => self.tier_command(prompt),
            "/context" => {
                if parts.next().is_some() {
                    self.append_system("Usage: /context");
                    TuiAction::Redraw
                } else {
                    self.active_session_id
                        .map_or(TuiAction::Redraw, TuiAction::InspectContext)
                }
            }
            "/thinking" => {
                let requested = parts.next().unwrap_or_default().to_ascii_lowercase();
                match argentum_domain::ThinkingMode::from_id(&requested) {
                    Some(mode) => {
                        self.status = format!("Thinking: {}", mode.id());
                        if mode == argentum_domain::ThinkingMode::Off && self.thinks_always {
                            self.append_system(
                                "This model always thinks. It now uses the lowest level.",
                            );
                        }
                        TuiAction::Dispatch(AppCommand::SetThinkingMode { mode })
                    }
                    None => {
                        self.append_system("Usage: /thinking off, low, medium, high, or max.");
                        TuiAction::Redraw
                    }
                }
            }
            "/btw" => self.aside_command(prompt),
            "/widgets" => self.widgets_command(prompt),
            "/code" => {
                self.code_servers_asked = true;
                TuiAction::Dispatch(AppCommand::ListCodeServers)
            }
            "/compact" => self.compact_command(prompt),
            "/quit" | "/exit" => {
                if self.followups.pending_count() > 0 && !self.quit_armed {
                    self.quit_armed = true;
                    self.followups.pause_all(
                        "Quit requested; repeat /quit to discard pending work, or /queue continue",
                    );
                    self.status = format!(
                        "{} pending prompts are not persisted. Repeat /quit to discard and exit",
                        self.followups.pending_count()
                    );
                    TuiAction::Redraw
                } else {
                    self.begin_shutdown();
                    TuiAction::Exit
                }
            }
            command if menu::COMMANDS.iter().any(|c| c.name == command) => {
                self.append_system(&format!(
                    "Use {command} without arguments, or open /help for its supported syntax."
                ));
                TuiAction::Redraw
            }
            _ => {
                self.append_system(&format!("Unknown command: {command}"));
                TuiAction::Redraw
            }
        }
    }

    fn handle_ctrl_c(&mut self) -> TuiAction {
        if self.active_run_id.is_none() && self.speaking.stop() {
            self.status = "Stopped reading".into();
            return TuiAction::Redraw;
        }
        if self.active_run_id.is_none() && self.asides.stop() {
            self.status = "Stopped the answer on the side".into();
            return TuiAction::Redraw;
        }
        if let Some(cancellation) = &self.manual_cancellation {
            cancellation.cancel();
        }
        if self.interrupt_armed {
            self.begin_shutdown();
            return TuiAction::Exit;
        }
        self.interrupt_armed = true;
        if let Some(target) = self.submission_target() {
            self.followups.request_cancel(&target);
        }
        if let Some(run_id) = self.active_run_id.or(self.manual_compaction) {
            if let Some(target) = self.submission_target() {
                let _ = self.followups.take_cancel(&target);
            }
            self.status = "Interrupt requested".into();
            self.stop_run(run_id)
        } else if self
            .submission_target()
            .as_ref()
            .is_some_and(|target| self.followups.has_in_flight(target))
        {
            self.status =
                "Cancellation requested for the current handoff; later items paused".into();
            TuiAction::Redraw
        } else {
            self.clear_composer();
            self.status = "Input cleared. Press Ctrl+C again to exit.".into();
            TuiAction::Redraw
        }
    }

    /// Stops a run. A goal it worked for would only start the next one.
    fn stop_run(&mut self, run_id: RunId) -> TuiAction {
        if self.is_for_goal(run_id) {
            self.pause_goal()
        } else {
            TuiAction::Dispatch(AppCommand::CancelRun { run_id })
        }
    }

    fn history_previous(&mut self) {
        let Some(last) = self.history.len().checked_sub(1) else {
            return;
        };
        let index = self
            .history_index
            .map_or(last, |index| index.saturating_sub(1));
        self.history_index = Some(index);
        self.composer = self.history[index].clone();
        self.composer_cursor = self.composer.len();
    }

    fn history_next(&mut self) {
        let Some(index) = self.history_index else {
            return;
        };
        if index + 1 >= self.history.len() {
            self.history_index = None;
            self.composer.clear();
        } else {
            self.history_index = Some(index + 1);
            self.composer = self.history[index + 1].clone();
        }
        self.composer_cursor = self.composer.len();
    }

    /// `/back [N]`: takes the last own message, or the Nth last, and all after it back.
    /// Its text comes to the composer, to be sent again. Files stay as they are.
    /// A message the user sent. 1 is the last one.
    fn sent_message(&self, which: usize) -> Option<&TimelineEntry> {
        self.timeline
            .iter()
            .rev()
            .filter(|entry| {
                entry.kind == TimelineKind::User
                    && entry.state != STEERING_STATE
                    && entry.message_id.is_some()
            })
            .nth(which.checked_sub(1)?)
    }

    fn go_back(&mut self, which: Option<&str>) -> TuiAction {
        let which = match which.map(str::parse::<usize>) {
            None => 1,
            Some(Ok(which)) if which > 0 => which,
            Some(_) => {
                self.append_system("Usage: /back [N]. 1 is your last message, 2 the one before.");
                return TuiAction::Redraw;
            }
        };
        if self.active_run_id.is_some() {
            self.append_system("Stop the run or wait for it first.");
            return TuiAction::Redraw;
        }
        let sent = self
            .sent_message(which)
            .and_then(|entry| Some((entry.run_id?, entry.text.clone())));
        let (Some(session_id), Some((run_id, text))) = (self.active_session_id, sent) else {
            self.append_system("There is no such message here.");
            return TuiAction::Redraw;
        };
        // A text that the timeline cut would be sent again without its end.
        let whole = text.chars().count() < MAX_RENDERED_TEXT_CHARS;
        if whole && self.composer.trim().is_empty() {
            self.composer = text;
            self.composer_cursor = self.composer.len();
        }
        self.jump_latest();
        self.append_system("Took it back. Files stay as they are. /bring-back undoes it.");
        TuiAction::Dispatch(AppCommand::GoBack { session_id, run_id })
    }

    fn complete_slash_command(&mut self) {
        if !self.composer.starts_with('/') || self.composer.contains(char::is_whitespace) {
            return;
        }
        let candidates = menu::COMMANDS
            .iter()
            .map(|c| c.name)
            .filter(|command| command.starts_with(&self.composer))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            return;
        }
        self.composer = candidates[self.completion_index % candidates.len()].into();
        self.composer_cursor = self.composer.len();
        self.completion_index = self.completion_index.saturating_add(1);
    }

    fn record_user_prompt(&mut self, prompt: &str) {
        self.transcript_changed();
        if self.history.last().is_none_or(|last| last != prompt) {
            self.history.push(prompt.to_owned());
            if self.history.len() > MAX_HISTORY_ENTRIES {
                self.history.remove(0);
            }
            while self.history.iter().map(String::len).sum::<usize>() > 64 * 1024 {
                self.history.remove(0);
            }
        }
        self.timeline.push(TimelineEntry {
            view_id: RunId::new_v4(),
            message_id: None,
            kind: TimelineKind::User,
            run_id: None,
            tool_call_id: None,
            text: bounded_text(prompt),
            detail: String::new(),
            state: "submitted".into(),
        });
        self.truncate_timeline();
    }

    fn append_assistant_delta(&mut self, run_id: RunId, text: &str) {
        self.transcript_changed();
        if self.viewport.anchor.is_some()
            && self.viewport.newer
            && !self.timeline.iter().any(|e| e.run_id == Some(run_id))
            && !self.local_text_mode
        {
            return;
        }
        if let Some(entry) = self
            .timeline
            .iter_mut()
            .rev()
            .find(|entry| entry.run_id == Some(run_id) && entry.kind == TimelineKind::Assistant)
        {
            if entry
                .text
                .chars()
                .count()
                .saturating_add(text.chars().count())
                > MAX_RENDERED_TEXT_CHARS
            {
                entry.detail =
                    "Display preview is limited; this is not a model output-token limit.".into();
            }
            append_bounded(&mut entry.text, text);
        } else {
            self.timeline.push(TimelineEntry {
                view_id: RunId::new_v4(),
                message_id: None,
                kind: TimelineKind::Assistant,
                run_id: Some(run_id),
                tool_call_id: None,
                text: bounded_text(text),
                detail: String::new(),
                state: "streaming".into(),
            });
            self.truncate_timeline();
        }
    }

    /// `Ran: cargo test`, so the verb reads as the tool's name on screen.
    fn tool_text(&self, trace: &argentum_domain::ToolTrace) -> String {
        let text = self.call_text(trace);
        // Helpers work side by side, so each of their calls says whose it is.
        let helper = trace.within.and_then(|helper| {
            let mut all = self.timeline.iter().rev();
            let entry = all.find(|entry| entry.tool_call_id == Some(helper))?;
            entry.text.lines().next()?.strip_prefix("helper: ")
        });
        match helper {
            Some(title) => format!("[{title}] {text}"),
            None => text,
        }
    }

    fn call_text(&self, trace: &argentum_domain::ToolTrace) -> String {
        match self.tool_activity.get(&trace.id) {
            Some(text) => match text.split_once(' ') {
                Some((verb, rest)) => format!("{verb}: {rest}"),
                None => text.clone(),
            },
            None => format!("{}: {}", trace.tool_id, trace.shown_summary()),
        }
    }

    fn append_tool(&mut self, trace: argentum_domain::ToolTrace, state: &str) {
        self.transcript_changed();
        let text = self.tool_text(&trace);
        self.timeline.push(TimelineEntry {
            view_id: RunId::new_v4(),
            message_id: None,
            kind: TimelineKind::Tool,
            run_id: Some(trace.run_id),
            tool_call_id: Some(trace.id),
            text: bounded_text(&text),
            detail: String::new(),
            state: state.into(),
        });
        self.truncate_timeline();
    }

    fn finish_tool(&mut self, trace: argentum_domain::ToolTrace) {
        self.transcript_changed();
        let text = self.tool_text(&trace);
        self.tool_activity.remove(&trace.id);
        if let Some(entry) = self
            .timeline
            .iter_mut()
            .rev()
            .find(|entry| entry.tool_call_id == Some(trace.id))
        {
            entry.text = bounded_text(&text);
            entry.state = tool_result_label(trace.result).into();
            entry.detail = trace
                .duration_ms
                .map_or_else(String::new, |duration| format!("duration: {duration} ms"));
        } else {
            let state = tool_result_label(trace.result.clone());
            self.append_tool(trace, state);
        }
    }

    /// The agent's stages for a run, as one entry that each update replaces.
    fn show_plan(&mut self, run_id: RunId, steps: &[argentum_domain::PlanStep]) {
        let text = bounded_text(&plan_text(steps));
        self.transcript_changed();
        if let Some(entry) = self.timeline.iter_mut().rev().find(|entry| {
            entry.kind == TimelineKind::System
                && entry.run_id == Some(run_id)
                && entry.state == PLAN_ENTRY_STATE
        }) {
            entry.text = text;
            return;
        }
        self.timeline.push(TimelineEntry {
            view_id: RunId::new_v4(),
            message_id: None,
            kind: TimelineKind::System,
            run_id: Some(run_id),
            tool_call_id: None,
            text,
            detail: String::new(),
            state: PLAN_ENTRY_STATE.into(),
        });
        self.truncate_timeline();
    }

    fn append_system(&mut self, text: &str) {
        self.transcript_changed();
        self.timeline.push(TimelineEntry {
            view_id: RunId::new_v4(),
            message_id: None,
            kind: TimelineKind::System,
            run_id: None,
            tool_call_id: None,
            text: bounded_text(text),
            detail: String::new(),
            state: String::new(),
        });
        self.truncate_timeline();
    }

    fn apply_workspace(&mut self, snapshot: WorkspaceSnapshot) {
        self.bind_editor(
            snapshot
                .active_session_id
                .map(|session_id| SubmissionTarget {
                    project_id: snapshot.project.id,
                    session_id,
                    workspace: snapshot.project.workspace_root.clone(),
                }),
        );
        let changed = self.project_id.is_some()
            && (self.project_id != Some(snapshot.project.id)
                || self.active_session_id != snapshot.active_session_id
                || self.workspace != snapshot.project.workspace_root);
        if changed {
            self.timeline.clear();
            self.viewport = transcript::Viewport::default();
            self.goals = goal::Goals::default();
            self.asked = question::Asked::default();
            self.followups
                .pause_all("Session/workspace changed; use /queue continue after returning");
        }
        self.project_id = Some(snapshot.project.id);
        self.project_name = bounded_text(&snapshot.project.name);
        self.workspace = snapshot.project.workspace_root;
        self.sessions = snapshot.sessions;
        self.active_session_id = snapshot.active_session_id;
        self.pending_approval = self
            .active_session_id
            .and_then(|session| self.session_approvals.get(&session).cloned());
        self.active_run_id = self
            .active_session_id
            .and_then(|session| self.observed_runs.get(&session).copied())
            .or_else(|| {
                self.submission_target()
                    .as_ref()
                    .and_then(|target| self.followups.active_run(target))
            });
        self.active_session_title = self
            .active_session_id
            .and_then(|id| self.sessions.iter().find(|session| session.id == id))
            .map(|session| bounded_text(&session.title))
            .unwrap_or_default();
    }

    fn apply_provider_profiles(&mut self, profiles: &[ProviderProfile]) {
        if let Some(profile) = profiles.iter().find(|profile| {
            if self.local_text_mode {
                profile.id == "llama-cpp"
            } else {
                profile.selected
            }
        }) {
            self.provider_label = if self.local_text_mode {
                "llama.cpp (text-only)".into()
            } else {
                bounded_text(&profile.label)
            };
            let model = bounded_text(&profile.model);
            if self.model != model || self.model_endpoint != profile.endpoint {
                self.served_model = None;
            }
            self.model = model;
            self.thinks_always = profile.kind == argentum_domain::ProviderKind::Anthropic
                && argentum_domain::claude::claude_always_thinks(&profile.model);
            self.model_endpoint.clone_from(&profile.endpoint);
            self.refresh_model_name();
            // Only the selected profile, and only on its official host.
            let go = (!self.local_text_mode
                && argentum_domain::usage_refresh::usage_source(&profile.endpoint).is_some())
            .then(|| profile.id.clone());
            if go != self.go_profile {
                self.go_usage = None;
                self.usage_balance = None;
                self.go_refresh.reset();
                self.go_usage_wanted = go.is_some();
                self.go_profile = go;
            }
        }
    }

    /// The command that reads the OpenCode Go limits again, once, when the
    /// footer needs them: after the profile is selected, after a run ends and
    /// when the owner's refresh time has passed. Never while a read is waiting.
    fn take_go_usage_command(&mut self, now: u64) -> Option<AppCommand> {
        self.go_usage_wanted |=
            self.go_profile.is_some() && self.go_refresh.due(now, self.refresh_minutes);
        if !std::mem::take(&mut self.go_usage_wanted) || !self.go_refresh.begin(now) {
            return None;
        }
        self.go_profile
            .clone()
            .map(|profile_id| AppCommand::LoadUsage { profile_id })
    }

    /// The command that reads the owner's custom usage sources again, once,
    /// when the footer needs them: at the start, after a run ends and when the
    /// owner's refresh time has passed. Never while a read is waiting.
    fn take_usage_sources_command(&mut self, now: u64) -> Option<AppCommand> {
        self.sources_wanted |=
            self.has_usage_sources && self.sources_refresh.due(now, self.refresh_minutes);
        if !std::mem::take(&mut self.sources_wanted)
            || !self.has_usage_sources
            || !self.sources_refresh.begin(now)
        {
            return None;
        }
        Some(AppCommand::LoadUsageSources)
    }

    fn refresh_model_name(&mut self) {
        self.model_name = argentum_domain::model_display_name(
            &self.model_endpoint,
            self.served_model.as_deref().unwrap_or(&self.model),
        );
    }

    fn truncate_timeline(&mut self) {
        while self.timeline.len() > MAX_TIMELINE_ENTRIES
            || self
                .timeline
                .iter()
                .map(|e| e.text.len() + e.detail.len())
                .sum::<usize>()
                > transcript::CACHE_BYTES
        {
            if self.viewport.drop_newer {
                self.timeline.pop();
                self.viewport.newer = true;
            } else {
                self.timeline.remove(0);
                self.viewport.older = true;
            }
            self.viewport.notice =
                "Bounded history cache; older/newer pages load on demand.".into();
        }
        self.viewport.revision = self.viewport.revision.wrapping_add(1);
    }

    fn reset_interrupt(&mut self) {
        self.interrupt_armed = false;
    }

    fn run_is_current(&self, run: RunId) -> bool {
        self.active_session_id.is_none()
            || self.active_run_id == Some(run)
            || self
                .followups
                .target_for_run(run)
                .is_some_and(|target| Some(target.session_id) == self.active_session_id)
            || self
                .active_session_id
                .and_then(|id| self.observed_runs.get(&id).copied())
                == Some(run)
    }

    fn bind_editor(&mut self, target: Option<SubmissionTarget>) {
        if self.editor_target == target {
            return;
        }
        self.next_skill = None;
        if let Some(old) = self.editor_target.take() {
            self.draft_order.retain(|key| *key != old);
            self.draft_order.push_back(old.clone());
            self.drafts.insert(
                old,
                (
                    std::mem::take(&mut self.composer),
                    self.composer_cursor,
                    std::mem::take(&mut self.history),
                ),
            );
        }
        if let Some(key) = &target {
            self.draft_order.retain(|saved| saved != key);
        }
        let (draft, cursor, history) = target
            .as_ref()
            .and_then(|id| self.drafts.remove(id))
            .unwrap_or_default();
        self.composer = draft;
        self.composer_cursor = cursor;
        self.history = history;
        self.history_index = None;
        self.completion_index = 0;
        self.editor_target = target;
        self.timeline.clear();
        self.viewport = transcript::Viewport::default();
        self.overlay = None;
        self.access_review = None;
        while self.drafts.len() > 8 {
            let key = self.draft_order.pop_front().unwrap();
            self.drafts.remove(&key);
            self.status =
                "Oldest cached draft evicted; drafts are memory-only (8 sessions).".into();
        }
    }

    fn remember_stream(&mut self, run: RunId, text: &str) {
        let session = self
            .followups
            .target_for_run(run)
            .map(|t| t.session_id)
            .or_else(|| {
                self.observed_runs
                    .iter()
                    .find_map(|(s, r)| (*r == run).then_some(*s))
            })
            .or_else(|| {
                (self.active_run_id == Some(run))
                    .then_some(self.active_session_id)
                    .flatten()
            });
        let Some(session) = session else {
            return;
        };
        let item = self.streams.entry(run).or_insert_with(|| {
            (
                session,
                TimelineEntry {
                    view_id: run,
                    message_id: None,
                    kind: TimelineKind::Assistant,
                    run_id: Some(run),
                    tool_call_id: None,
                    text: String::new(),
                    detail: String::new(),
                    state: "streaming".into(),
                },
            )
        });
        append_bounded(&mut item.1.text, text);
        while self.streams.len() > 8 {
            let id = *self.streams.keys().next().unwrap();
            self.streams.remove(&id);
        }
    }
    fn merge_current_streams(&mut self) {
        for (_, entry) in self
            .streams
            .values()
            .filter(|(s, _)| Some(*s) == self.active_session_id)
        {
            if !self.timeline.iter().any(|e| e.key() == entry.key()) {
                self.timeline.push(entry.clone());
            }
        }
    }
}

fn now_seconds() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn command_kind(command: &AppCommand) -> CommandKind {
    match command {
        AppCommand::SubmitTask { .. } => CommandKind::SubmitTask,
        AppCommand::CancelRun { .. } => CommandKind::CancelRun,
        AppCommand::NewSession | AppCommand::SelectSession { .. } => CommandKind::Session,
        _ => CommandKind::Other,
    }
}

impl TuiState {
    fn progress_active(&self) -> bool {
        (self.active_run_id.is_some() || self.settings_busy)
            && self.pending_approval.is_none()
            && self.shutdown_notice.is_none()
    }

    #[cfg(test)]
    fn display_status(&self) -> String {
        if self.progress_active() {
            let marker = ['|', '/', '-', '\\'][usize::from(self.progress_tick % 4)];
            format!("[{marker}] {}", self.status)
        } else {
            self.status.clone()
        }
    }
}

fn tool_result_label(result: ToolResultState) -> &'static str {
    match result {
        ToolResultState::Running => "running",
        ToolResultState::Succeeded => "succeeded",
        ToolResultState::Failed => "failed",
        ToolResultState::Cancelled => "cancelled",
        ToolResultState::NotExecuted => "skipped",
    }
}

const PLAN_ENTRY_STATE: &str = "plan";

/// "Plan" with one line per stage: done, current, blocked or still to do.
/// The current stage is the first one that is neither done nor blocked.
fn plan_text(steps: &[argentum_domain::PlanStep]) -> String {
    let current = steps
        .iter()
        .position(|step| !step.complete && !step.blocked);
    let mut text = String::from("Plan");
    for (index, step) in steps.iter().enumerate() {
        let mark = if step.complete {
            "[x]"
        } else if step.blocked {
            "[!]"
        } else if Some(index) == current {
            "[>]"
        } else {
            "[ ]"
        };
        text.push_str(&format!("\n  {mark} {}", step.title));
        if !step.detail.is_empty() && (step.blocked || Some(index) == current) {
            text.push_str(&format!(" ({})", step.detail));
        }
    }
    text
}

/// ", resets in 2 min" when a reset time is known and still ahead, else "".
fn reset_note(resets_at_unix_seconds: Option<u64>) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    match resets_at_unix_seconds {
        Some(reset) if reset > now => {
            let left = reset - now;
            if left < 120 {
                format!(", resets in {left}s")
            } else {
                format!(", resets in {} min", left.div_ceil(60))
            }
        }
        _ => String::new(),
    }
}

fn bounded_text(text: &str) -> String {
    text.chars().take(MAX_RENDERED_TEXT_CHARS).collect()
}

fn append_bounded(target: &mut String, text: &str) {
    let available = MAX_RENDERED_TEXT_CHARS.saturating_sub(target.chars().count());
    target.extend(text.chars().take(available));
}

fn push_wrapped(lines: &mut Vec<String>, text: &str, width: usize) {
    lines.extend(screen::wrap(text, width));
}

pub async fn run_interactive(mut host: CommandHost, options: TuiOptions) -> Result<(), TuiError> {
    if options.force_non_interactive || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return run_line_session(
            host,
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
            options,
        )
        .await;
    }
    host.ask_beside_applications(&tokio::runtime::Handle::current());
    let session_result = run_tty_session(&mut host, options).await;
    finish_session_shutdown(session_result, host.shutdown().await)
}

pub async fn run_line_session<R, W>(
    mut host: CommandHost,
    reader: R,
    writer: W,
    options: TuiOptions,
) -> Result<(), TuiError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // This fallback dispatches through the unprivileged client and has no live
    // owner approval loop. A pipe is not an approval responder.
    host.disconnect_approval_responder();
    let session_result = run_line_session_inner(&host, reader, writer, options).await;
    finish_session_shutdown(session_result, host.shutdown().await)
}

async fn run_line_session_inner<R, W>(
    host: &CommandHost,
    mut reader: R,
    mut writer: W,
    options: TuiOptions,
) -> Result<(), TuiError>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut state = TuiState::new(host.workspace_root().to_path_buf(), options.no_color);
    let mut events = host.subscribe();
    host.publish_initial_state()?;
    drain_events(&mut events, &mut state);
    write_line_render(&mut writer, &state).await?;

    let client = host.client();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 {
            break;
        }
        state.set_coding_preflight_issue(host.selected_provider_coding_issue()?);
        let mut input = line.trim_end_matches(['\r', '\n']).to_owned();
        let continuation = input.ends_with('\\');
        if continuation {
            input.pop();
        }

        if input.is_empty() && !continuation && !state.composer().is_empty() {
            handle_line_action(
                &mut state,
                &client,
                &mut events,
                &mut writer,
                InputEvent::Enter,
            )
            .await?;
        } else {
            handle_line_action(
                &mut state,
                &client,
                &mut events,
                &mut writer,
                InputEvent::Text(input),
            )
            .await?;
            if continuation {
                handle_line_action(
                    &mut state,
                    &client,
                    &mut events,
                    &mut writer,
                    InputEvent::NewLine,
                )
                .await?;
            } else {
                handle_line_action(
                    &mut state,
                    &client,
                    &mut events,
                    &mut writer,
                    InputEvent::Enter,
                )
                .await?;
            }
        }

        if state.status == "Exiting" {
            break;
        }
    }
    Ok(())
}

async fn handle_line_action<W>(
    state: &mut TuiState,
    client: &InProcessClient,
    events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
    writer: &mut W,
    input: InputEvent,
) -> Result<(), TuiError>
where
    W: AsyncWrite + Unpin,
{
    let action = match state.apply_input(input) {
        TuiAction::StartWork(session) => match client.accept_plan(session) {
            Ok(true) => state.submit_prompt(CARRY_OUT_PLAN.to_owned()),
            refused => {
                state.no_plan_started(refused.err());
                TuiAction::Redraw
            }
        },
        action => action,
    };
    match action {
        TuiAction::StartWork(_) => {}
        TuiAction::Goal(_) | TuiAction::GoalReached(_) => {
            state.goal_refused();
            state.clear_composer();
            state.append_system("Work on a goal needs the interactive terminal. Use 'argentum goal set' and 'argentum run --goal' here.");
        }
        TuiAction::PlanFirst { session, on } => {
            state.plan_turned(on, client.plan_first(session, on));
        }
        TuiAction::Ui(_) => state.append_system("Interactive views are available in a native terminal. Use the corresponding argentum inspection command here."),
        TuiAction::HistoryPage { .. } => state.append_system("History paging is available in the interactive terminal."),
        TuiAction::InspectContext(session_id) => {
            append_context_preview(state, client.context_preview(session_id));
        }
        TuiAction::SetCompactPercent(percent) => {
            append_compact_percent(state, percent, client.set_compact_percent(percent));
        }
        TuiAction::SetCompactAtHere(session, percent) => {
            state.compact_point_saved(percent, client.set_compact_at_here(session, percent));
        }
        TuiAction::TakeBackSummary(session) => {
            state.summary_taken_back(client.take_back_last_summary(session));
        }
        TuiAction::AskAside { session, question } => {
            let (earlier, stop) = state.asides.next(session, &question);
            let answer = client.ask_aside(session, &earlier, &question, &stop, |_| ());
            let (answer, result) = aside::heard(answer, &stop).await;
            if let Some(answer) = answer {
                state.aside_answered(&answer);
            }
            state.command_finished(CommandKind::Aside, &result);
        }
        TuiAction::CompactContext {
            session,
            operation,
            ask,
        } => {
            let cancellation = state.manual_cancellation.clone().unwrap_or_default();
            let result = match ask {
                Some(ask) => client.summarize(session, operation, &ask, cancellation).await,
                None => client.compact_context(session, operation, true).await,
            };
            state.manual_compaction = None;
            state.manual_cancellation = None;
            match result {
                Ok(result) => state.append_system(
                    &serde_json::to_string_pretty(&result)
                        .unwrap_or_else(|_| "Compaction result unavailable".into()),
                ),
                Err(error) => state.append_system(&format!("Compaction failed: {error}")),
            }
        }
        TuiAction::Submit(submission) => {
            let completion = dispatch_bound_and_observe(client, events, state, *submission).await;
            state.submission_finished(completion);
        }
        TuiAction::Steer { submission, draft } => {
            let text = submission.text.clone();
            match client.steer_active_run(submission) {
            Ok(receipt) => {
                state.pending_steering.insert(receipt.id, receipt.run_id);
                state.record_steering_note(receipt.id, &text);
                if state.composer == draft {
                    state.clear_composer();
                }
                state.status = format!(
                    "Steering {} accepted at position {}; pending the next safe request boundary",
                    receipt.id, receipt.position
                );
            }
            Err(error) => {
                state.status = format!("Steering rejected: {error}");
                state.append_system(&format!("Steering rejected: {error}"));
            }
            }
        }
        TuiAction::Dispatch(command) => {
            let kind = command_kind(&command);
            state.command_started(&command);
            let result = dispatch_and_observe(client, events, state, command).await;
            state.command_finished(kind, &result);
        }
        TuiAction::Exit => state.status = "Exiting".into(),
        TuiAction::Attach(request) => {
            for message in state.attach_job(request).run_collect() {
                state.apply_attach_message(message);
            }
        }
        TuiAction::LocalText(_) | TuiAction::None | TuiAction::Redraw => {}
    }
    drain_events(events, state);
    while let Some(submission) = state.take_ready_submission() {
        let completion = dispatch_bound_and_observe(client, events, state, submission).await;
        state.submission_finished(completion);
        drain_events(events, state);
    }
    writer
        .write_all(state.render(DEFAULT_TERMINAL_WIDTH).as_bytes())
        .await?;
    writer.flush().await?;
    Ok(())
}

async fn dispatch_and_observe(
    client: &InProcessClient,
    events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
    state: &mut TuiState,
    command: AppCommand,
) -> Result<(), String> {
    let dispatch = client.dispatch(command);
    tokio::pin!(dispatch);
    loop {
        tokio::select! {
            result = &mut dispatch => {
                return result.map_err(|error| error.to_string());
            }
            event = events.recv() => {
                match event {
                    Ok(event) => state.apply_event(event),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        state.append_system(&format!("Skipped {skipped} events."));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {}
                }
            }
        }
    }
}

async fn dispatch_bound_and_observe(
    client: &InProcessClient,
    events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
    state: &mut TuiState,
    submission: TaskSubmission,
) -> TaskSubmissionResult {
    if state.followups.goal_for_run(submission.run_id).is_some() {
        // The scripted transport has no trusted local goal-control handle.
        // Never silently downgrade an explicitly associated entry.
        return TaskSubmissionResult {
            id: submission.id,
            run_id: submission.run_id,
            admitted: false,
            terminal_lifecycle: None,
            result: Err(argentum_runtime::RuntimeError::SubmissionTargetChanged),
        };
    }
    let dispatch = client.submit_bound_task(submission);
    tokio::pin!(dispatch);
    loop {
        tokio::select! {
            result = &mut dispatch => return result,
            event = events.recv() => match event {
                Ok(event) => state.apply_event(event),
                Err(error) => state.followups.uncertain(&format!("Host event stream incomplete: {error}; queue paused")),
            }
        }
    }
}

fn finish_session_shutdown(
    session_result: Result<(), TuiError>,
    shutdown_result: Result<(), HostError>,
) -> Result<(), TuiError> {
    match (session_result, shutdown_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(session_error), Ok(())) => Err(session_error),
        (Ok(()), Err(shutdown_error)) => Err(shutdown_error.into()),
        (Err(session_error), Err(shutdown_error)) => Err(TuiError::SessionAndShutdown {
            session: session_error.to_string(),
            shutdown: shutdown_error.to_string(),
        }),
    }
}

fn drain_events(events: &mut tokio::sync::broadcast::Receiver<AppEvent>, state: &mut TuiState) {
    while let Ok(event) = events.try_recv() {
        state.apply_event(event);
    }
}

async fn write_line_render<W>(writer: &mut W, state: &TuiState) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    writer
        .write_all(state.render(DEFAULT_TERMINAL_WIDTH).as_bytes())
        .await?;
    writer.flush().await
}

async fn run_tty_session(host: &mut CommandHost, options: TuiOptions) -> Result<(), TuiError> {
    let mut state = TuiState::new(host.workspace_root().to_path_buf(), options.no_color);
    let mut events = host.subscribe();
    host.publish_initial_state()?;
    drain_events(&mut events, &mut state);
    let local = host.local_handle();
    state.set_coding_preflight_issue(local.selected_provider_coding_issue()?);
    if let Some(session) = state.active_session_id {
        if let Ok(page) = local.history_page(session, None, false) {
            state.apply_history_page(page, false, true);
        }
    }

    let mut terminal_guard = TerminalGuard::enter()?;
    let mut renderer = TtyRenderer::stdout();
    renderer.render(&state)?;
    let (mut input_receiver, stop_input, input_thread) = spawn_input_reader(None);

    let mut command_tasks = JoinSet::new();
    // The owner's refresh time for the limit windows.
    for command in [
        AppCommand::LoadUsageSettings,
        AppCommand::ListWidgets,
        AppCommand::ListWorktrees,
    ] {
        dispatch_tui_action(
            &mut state,
            &local,
            &mut command_tasks,
            TuiAction::Dispatch(command),
        );
    }

    let session_result = run_tty_event_loop(
        &mut state,
        &mut events,
        &mut input_receiver,
        &local,
        &mut command_tasks,
        &mut |state| renderer.render(state).map_err(TuiError::from),
    )
    .await;

    state.begin_shutdown();

    stop_input.store(true, Ordering::Release);
    let _ = input_thread.join();
    let restore_result = terminal_guard.restore().map_err(TuiError::from);
    if let Some(notice) = &state.shutdown_notice {
        let _ = writeln!(io::stderr(), "{notice}");
    }

    let shutdown_request = host.request_shutdown().map_err(TuiError::from);
    let task_cleanup = drain_command_tasks(&mut command_tasks).await;
    let cleanup_result = combine_tty_results(shutdown_request, task_cleanup);
    combine_tty_results(
        combine_tty_results(session_result, restore_result),
        cleanup_result,
    )
}

async fn run_tty_event_loop<F>(
    state: &mut TuiState,
    events: &mut tokio::sync::broadcast::Receiver<AppEvent>,
    input_receiver: &mut mpsc::UnboundedReceiver<InputEvent>,
    local: &LocalCommandHandle,
    command_tasks: &mut JoinSet<CommandCompletion>,
    render: &mut F,
) -> Result<(), TuiError>
where
    F: FnMut(&TuiState) -> Result<(), TuiError>,
{
    let frame_period = tokio::time::Duration::from_millis(33);
    let mut progress_clock = tokio::time::interval(Duration::from_millis(250));
    progress_clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut memory = crate::local_memory::MemoryWatch::new(local.clone());
    let mut dirty = false;
    let mut next_frame = tokio::time::Instant::now() + frame_period;
    // The first read of the limit windows, if a Go profile is selected.
    let mut refresh_clock = tokio::time::interval(Duration::from_secs(30));
    refresh_clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    for command in [
        state.take_go_usage_command(now_seconds()),
        state.take_usage_sources_command(now_seconds()),
    ]
    .into_iter()
    .flatten()
    {
        dispatch_tui_action(state, local, command_tasks, TuiAction::Dispatch(command));
    }
    loop {
        if dirty && tokio::time::Instant::now() >= next_frame {
            review::revalidate(state, local);
            render(state)?;
            dirty = false;
            next_frame = tokio::time::Instant::now() + frame_period;
        }
        tokio::select! {
            _ = refresh_clock.tick() => {
                // The schedule: read the limit windows again when due.
                for command in [
                    state.take_go_usage_command(now_seconds()),
                    state.take_usage_sources_command(now_seconds()),
                    state.speaking.take_command(),
                ]
                .into_iter()
                .flatten()
                {
                    dispatch_tui_action(state, local, command_tasks, TuiAction::Dispatch(command));
                }
            }
            _ = progress_clock.tick(), if state.progress_active() => {
                state.progress_tick = state.progress_tick.wrapping_add(1);
                dirty = true;
            }
            input = input_receiver.recv() => {
                let Some(input) = input else {
                    state.begin_shutdown();
                    render(state)?;
                    return Ok(());
                };
                if let Some(command) = state.typed(argentum_domain::now().unix_timestamp()) {
                    dispatch_tui_action(state, local, command_tasks, TuiAction::Dispatch(command));
                }
                if matches!(input,InputEvent::Enter) && state.overlay.is_none(){settings::refresh_preflight(state,local).await?;}
                let action = state.apply_input(input);
                let drives_queue = matches!(&action, TuiAction::Submit(_))
                    || matches!(&action, TuiAction::Dispatch(command) if !matches!(command, AppCommand::RequestRestore { .. } | AppCommand::ApproveTool { .. } | AppCommand::RejectTool { .. }))
                    || std::mem::take(&mut state.queue_continue_requested);
                let should_exit = dispatch_tui_action(
                    state,
                    local,
                    command_tasks,
                    action,
                );
                if should_exit {
                    state.begin_shutdown();
                    render(state)?;
                    return Ok(());
                }
                if drives_queue {dispatch_ready(state, local, command_tasks);}
                dirty = true;
            }
            now = memory.next() => {
                dirty |= state.in_memory != now;
                state.in_memory = now;
            }
            heard = state.speaking.heard.recv() => {
                if let Some(heard) = heard {
                    let action = state.apply_heard(heard);
                    dispatch_tui_action(state, local, command_tasks, action);
                    dirty = true;
                }
            }
            message = state.attach_rx.recv() => {
                if let Some(message) = message {
                    let action = state.apply_attach_message(message);
                    dispatch_tui_action(state, local, command_tasks, action);
                    dirty = true;
                }
            }
            event = events.recv() => {
                match event {
                    Ok(event) => {
                        state.apply_event(event);
                        after_events(state, local, command_tasks);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                        state.events_lost(skipped);
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                        state.begin_shutdown();
                        render(state)?;
                        return Err(TuiError::CommandTask("Host event stream closed".into()));
                    }
                }
                dispatch_ready(state, local, command_tasks);
                dirty = true;
            }
            completed = command_tasks.join_next(), if !command_tasks.is_empty() => {
                match completed {
                    Some(Ok(completion)) => {
                        if let Some(result)=completion.settings {if let Some(next)=settings::finish(state,local,result).await{settings::dispatch(state,local,command_tasks,next);}dirty=true;continue;}
                        if let Some(review_result)=completion.review {review::finish(state,local,review_result);dirty=true;continue;}
                        let access_change=completion.kind==CommandKind::Access;
                        let kind = completion.kind;
                        if matches!(kind, CommandKind::SubmitTask | CommandKind::Goal | CommandKind::Supervise) {
                            // What the run told is known before anything follows on it.
                            take_events(state, events);
                            after_events(state, local, command_tasks);
                        }
                        if let Some(detail) = &completion.compaction_detail {
                            if completion.kind == CommandKind::Aside { state.aside_answered(detail); }
                            else { state.append_system(detail); }
                        }
                        if let Some(submission) = completion.submission {
                            let over = state.goal_run_over(&submission);
                            state.submission_finished(submission);
                            if let Some(over) = over {
                                let goal = local.goal_accounting_snapshot().ok().flatten();
                                let action = state.goal_after(&over, goal);
                                dispatch_tui_action(state, local, command_tasks, action);
                            }
                        }
                        else { state.command_finished(kind, &completion.result); }
                        match (kind, &completion.result) {
                            (CommandKind::Goal, Ok(())) => goal::start(state, local, command_tasks),
                            (CommandKind::Goal, Err(_)) => state.goal_refused(),
                            (CommandKind::Supervise, _) => {
                                let action = state.supervision_over();
                                dispatch_tui_action(state, local, command_tasks, action);
                            }
                            _ => {}
                        }
                        if access_change && completion.result.is_ok(){let _=menu::open_view(state,local,menu::View::Status);}
                        dispatch_ready(state, local, command_tasks);
                        dirty = true;
                    }
                    Some(Err(error)) => {
                        state.followups.uncertain("Command handoff is uncertain; queued instructions retained without retry");
                        state.append_system(&format!("Command task failed: {error}. Queue paused; no blind resubmission."));
                        dirty = true;
                    }
                    None => {}
                }
            }
            _ = tokio::time::sleep_until(next_frame), if dirty => {
                review::revalidate(state, local);
                render(state)?;
                dirty = false;
                next_frame = tokio::time::Instant::now() + frame_period;
            }
        }
    }
}

/// Takes every event that came already.
fn take_events(state: &mut TuiState, events: &mut tokio::sync::broadcast::Receiver<AppEvent>) {
    use tokio::sync::broadcast::error::TryRecvError;
    loop {
        match events.try_recv() {
            Ok(event) => state.apply_event(event),
            Err(TryRecvError::Lagged(skipped)) => state.events_lost(skipped),
            Err(TryRecvError::Empty | TryRecvError::Closed) => return,
        }
    }
}

/// Does what the events before asked for.
fn after_events(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    command_tasks: &mut JoinSet<CommandCompletion>,
) {
    if let Some(command) = review::take_command(state) {
        dispatch_tui_action(state, local, command_tasks, TuiAction::Dispatch(command));
    }
    if review::take_refresh(state) {
        review::schedule(state, local, command_tasks);
    }
    for command in [
        state.take_go_usage_command(now_seconds()),
        state.take_usage_sources_command(now_seconds()),
        state.speaking.take_command(),
    ]
    .into_iter()
    .flatten()
    {
        dispatch_tui_action(state, local, command_tasks, TuiAction::Dispatch(command));
    }
}

async fn drain_command_tasks(
    command_tasks: &mut JoinSet<CommandCompletion>,
) -> Result<(), TuiError> {
    let mut first_error = None;
    while let Some(result) = command_tasks.join_next().await {
        match result {
            Ok(completion) => {
                if let Err(error) = completion.result {
                    first_error.get_or_insert(error);
                }
            }
            Err(error) => {
                first_error.get_or_insert_with(|| error.to_string());
            }
        }
    }
    first_error.map_or(Ok(()), |error| Err(TuiError::CommandTask(error)))
}

fn combine_tty_results(
    session_result: Result<(), TuiError>,
    cleanup_result: Result<(), TuiError>,
) -> Result<(), TuiError> {
    match (session_result, cleanup_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Err(session), Err(cleanup)) => Err(TuiError::SessionAndCommandCleanup {
            session: session.to_string(),
            cleanup: cleanup.to_string(),
        }),
    }
}

struct CommandCompletion {
    settings: Option<settings::Completion>,
    review: Option<review::Completion>,
    kind: CommandKind,
    result: Result<(), String>,
    submission: Option<TaskSubmissionResult>,
    compaction_detail: Option<String>,
}

/// Runs a command beside the terminal.
fn command_task(
    tasks: &mut JoinSet<CommandCompletion>,
    kind: CommandKind,
    work: impl std::future::Future<Output = Result<(), String>> + Send + 'static,
) {
    tasks.spawn(async move {
        CommandCompletion {
            settings: None,
            review: None,
            kind,
            result: work.await,
            submission: None,
            compaction_detail: None,
        }
    });
}

fn dispatch_tui_action(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    command_tasks: &mut JoinSet<CommandCompletion>,
    action: TuiAction,
) -> bool {
    match action {
        TuiAction::Ui(request) => {
            match request {
                menu::Request::Settings(action) => {
                    settings::dispatch(state, local, command_tasks, action)
                }
                menu::Request::Open(menu::View::Changes) => {
                    review::begin(state);
                    review::schedule(state, local, command_tasks);
                }
                menu::Request::Review => review::schedule(state, local, command_tasks),
                menu::Request::Open(view) => {
                    if let Err(error) = menu::open_view(state, local, view) {
                        state.info_overlay(view, error.to_string());
                    }
                    if view == menu::View::Model {
                        if let Ok(profiles) = local.provider_profiles() {
                            if let Some(p) = profiles.into_iter().find(|p| {
                                p.selected && p.kind != argentum_domain::ProviderKind::LocalLlamaCpp
                            }) {
                                settings::dispatch(
                                    state,
                                    local,
                                    command_tasks,
                                    settings::Action::Refresh(p.id),
                                );
                            }
                        }
                    }
                }
                menu::Request::ReviewAccess(id) => {
                    if let Err(error) = menu::review_access(state, local, &id) {
                        state.info_overlay(menu::View::Permissions, error.to_string());
                    }
                }
                menu::Request::CommitAccess => {
                    if let Some(review) = state.access_review.take() {
                        if review.review.busy
                            || state.settings_busy
                            || state.active_run_id.is_some()
                            || state.pending_approval.is_some()
                            || state.session_transition
                        {
                            state.info_overlay(
                                menu::View::AccessReview,
                                "Work or approval is active. Cancel and drain, then reopen access."
                                    .into(),
                            );
                            return false;
                        }
                        state.access_pending = true;
                        state.followups.pause_all("Access review completed; /queue continue is required before retained work resumes");
                        let local = local.clone();
                        command_tasks.spawn(async move {
                            CommandCompletion {
                                settings: None,
                                kind: CommandKind::Access,
                                review: None,
                                result: local
                                    .apply_access_review(review)
                                    .await
                                    .map_err(|e| e.to_string()),
                                submission: None,
                                compaction_detail: None,
                            }
                        });
                    }
                }
            }
            false
        }
        TuiAction::HistoryPage {
            cursor,
            newer,
            latest,
        } => {
            if let Some(session) = state.active_session_id {
                match local.history_page(session, cursor, newer) {
                    Ok(page) => state.apply_history_page(page, newer, latest),
                    Err(error) => {
                        state.viewport.notice = format!("History unavailable: {error}");
                        state.viewport.older = false;
                        state.viewport.newer = false;
                    }
                }
            }
            false
        }
        TuiAction::InspectContext(session_id) => {
            append_context_preview(state, local.context_preview(session_id));
            false
        }
        TuiAction::SetCompactPercent(percent) => {
            append_compact_percent(state, percent, local.set_compact_percent(percent));
            false
        }
        TuiAction::SetCompactAtHere(session, percent) => {
            state.compact_point_saved(percent, local.set_compact_at_here(session, percent));
            false
        }
        TuiAction::TakeBackSummary(session) => {
            state.summary_taken_back(local.take_back_last_summary(session));
            false
        }
        TuiAction::AskAside { session, question } => {
            let local = local.clone();
            let (earlier, stop) = state.asides.next(session, &question);
            command_tasks.spawn(async move {
                let answer = local.ask_aside(session, &earlier, &question, &stop, |_| ());
                let (answer, result) = aside::heard(answer, &stop).await;
                CommandCompletion {
                    settings: None,
                    kind: CommandKind::Aside,
                    review: None,
                    result,
                    submission: None,
                    compaction_detail: answer,
                }
            });
            false
        }
        TuiAction::CompactContext {
            session,
            operation,
            ask,
        } => {
            let local = local.clone();
            let cancellation = state.manual_cancellation.clone().unwrap_or_default();
            command_tasks.spawn(async move {
                let outcome = match ask {
                    Some(ask) => {
                        local
                            .summarize(session, operation, &ask, cancellation)
                            .await
                    }
                    None => local.compact_context(session, operation, true).await,
                };
                let detail = outcome
                    .as_ref()
                    .ok()
                    .and_then(|result| serde_json::to_string_pretty(result).ok());
                let result = match outcome {
                    Ok(result)
                        if result.status
                            == argentum_domain::context_summary::CompactionStatus::Failed =>
                    {
                        Err(result.reason)
                    }
                    Ok(_) => Ok(()),
                    Err(error) => Err(error.to_string()),
                };
                CommandCompletion {
                    settings: None,
                    kind: CommandKind::Compact,
                    review: None,
                    result,
                    submission: None,
                    compaction_detail: detail,
                }
            });
            false
        }
        TuiAction::Submit(submission) => {
            let local = local.clone();
            let goal_id = state.followups.goal_for_run(submission.run_id);
            let submission = *submission;
            let heard = state.goal_run_begins(&submission, goal_id);
            state.question_over(None);
            command_tasks.spawn(async move {
                // The run answers what was said about the goal before.
                if let Some(goal_id) = heard {
                    let heard = AppCommand::DismissGoalReport { goal_id };
                    let _ = local.dispatch(heard).await;
                }
                let completion = if let Some(goal_id) = goal_id {
                    local.submit_goal_entry(submission, goal_id).await
                } else {
                    local.submit_bound_task(submission).await
                };
                let result = completion
                    .result
                    .as_ref()
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                CommandCompletion {
                    settings: None,
                    kind: CommandKind::SubmitTask,
                    review: None,
                    result,
                    submission: Some(completion),
                    compaction_detail: None,
                }
            });
            false
        }
        TuiAction::Steer { submission, draft } => {
            let text = submission.text.clone();
            match local.steer_active_run(submission) {
                Ok(receipt) => {
                    state.pending_steering.insert(receipt.id, receipt.run_id);
                    state.record_steering_note(receipt.id, &text);
                    if state.composer == draft {
                        state.clear_composer();
                    }
                    state.status = format!(
                        "Steering {} accepted at position {}; pending the next safe request boundary",
                        receipt.id, receipt.position
                    );
                }
                Err(error) => {
                    state.status = format!("Steering rejected: {error}");
                    state.append_system(&format!("Steering rejected: {error}"));
                }
            }
            false
        }
        TuiAction::Dispatch(AppCommand::SubmitTask { prompt }) => {
            let action = state.submit_prompt(prompt);
            dispatch_tui_action(state, local, command_tasks, action)
        }
        TuiAction::Goal(commands) => {
            goal::set(state, local, command_tasks, commands);
            false
        }
        TuiAction::GoalReached(goal) => {
            goal::reached(state, local, command_tasks, goal);
            false
        }
        // Done at once, so the next message cannot overtake it.
        TuiAction::PlanFirst { session, on } => {
            state.plan_turned(on, local.plan_first(session, on));
            false
        }
        TuiAction::StartWork(session) => match local.accept_plan(session) {
            Ok(true) => {
                let action = state.submit_prompt(CARRY_OUT_PLAN.to_owned());
                dispatch_tui_action(state, local, command_tasks, action)
            }
            refused => {
                state.no_plan_started(refused.err());
                false
            }
        },
        TuiAction::Dispatch(AppCommand::SetSessionArchived {
            session_id,
            archived: true,
        }) => {
            let retained = state.followups.retained_count_for_session(session_id);
            if let Err(error) = local.set_retained_session_work(session_id, retained) {
                state.status = format!("Command failed: {}", bounded_text(&error.to_string()));
                state.append_system(&format!("Command failed: {error}"));
                return false;
            }
            if retained > 0 {
                let message = format!(
                    "Cannot archive session {session_id}: {retained} retained queue item(s); use /queue continue or /queue discard first"
                );
                state.status = message.clone();
                state.append_system(&message);
                return false;
            }
            let command = AppCommand::SetSessionArchived {
                session_id,
                archived: true,
            };
            let kind = command_kind(&command);
            state.command_started(&command);
            let local = local.clone();
            command_tasks.spawn(async move {
                let result = local
                    .dispatch(command)
                    .await
                    .map_err(|error| error.to_string());
                CommandCompletion {
                    settings: None,
                    kind,
                    result,
                    submission: None,
                    compaction_detail: None,
                    review: None,
                }
            });
            false
        }
        TuiAction::Dispatch(command) => {
            let kind = command_kind(&command);
            state.command_started(&command);
            let local = local.clone();
            command_tasks.spawn(async move {
                let result = local
                    .dispatch(command)
                    .await
                    .map_err(|error| error.to_string());
                CommandCompletion {
                    settings: None,
                    kind,
                    result,
                    submission: None,
                    compaction_detail: None,
                    review: None,
                }
            });
            false
        }
        TuiAction::Exit => {
            state.begin_shutdown();
            true
        }
        TuiAction::Attach(request) => {
            let job = state.attach_job(request);
            let sender = state.attach_sender();
            thread::spawn(move || {
                job.run(&mut |message| {
                    let _ = sender.send(message);
                });
            });
            false
        }
        TuiAction::LocalText(_) | TuiAction::None | TuiAction::Redraw => false,
    }
}

fn append_compact_percent(state: &mut TuiState, percent: u8, saved: Result<(), HostError>) {
    match saved {
        Ok(()) => state.append_system(&format!(
            "Sessions in this project are compacted at {percent}% of the context window."
        )),
        Err(error) => state.append_system(&format!("Not saved: {error}")),
    }
}

fn append_context_preview(
    state: &mut TuiState,
    result: Result<argentum_runtime::working_context::ContextPreview, HostError>,
) {
    match result {
        Ok(preview) => match serde_json::to_string_pretty(&preview) {
            Ok(text) => state.append_system(&text),
            Err(_) => state.append_system("Context preview serialization failed."),
        },
        Err(error) => state.append_system(&format!("Context preview failed: {error}")),
    }
}

fn dispatch_ready(
    state: &mut TuiState,
    local: &LocalCommandHandle,
    commands: &mut JoinSet<CommandCompletion>,
) {
    if let Some(command) = state.take_ready_cancel() {
        dispatch_tui_action(state, local, commands, TuiAction::Dispatch(command));
    }
    if let Some(command) = state.take_recap_command(argentum_domain::now().unix_timestamp()) {
        dispatch_tui_action(state, local, commands, TuiAction::Dispatch(command));
    }
    if let Some(submission) = state.take_ready_submission() {
        dispatch_tui_action(
            state,
            local,
            commands,
            TuiAction::Submit(Box::new(submission)),
        );
    }
}

struct TerminalGuard {
    restored: bool,
    alternate_entered: bool,
    #[cfg(windows)]
    modes: windows_console::Modes,
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        #[cfg(windows)]
        let modes = windows_console::Modes::capture()?;
        terminal::enable_raw_mode()?;
        let mut guard = Self {
            restored: false,
            alternate_entered: false,
            #[cfg(windows)]
            modes,
        };
        #[cfg(windows)]
        guard.modes.enable_output()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)?;
        guard.alternate_entered = true;
        if let Err(error) = execute!(
            stdout,
            EnableBracketedPaste,
            event::EnableMouseCapture,
            Show
        ) {
            let _ = guard.restore();
            return Err(error);
        }
        #[cfg(windows)]
        guard.modes.enable_output()?;
        Ok(guard)
    }

    fn restore(&mut self) -> io::Result<()> {
        if self.restored {
            return Ok(());
        }
        let mut stdout = io::stdout();
        let output = if self.alternate_entered {
            execute!(
                stdout,
                Show,
                event::DisableMouseCapture,
                DisableBracketedPaste,
                LeaveAlternateScreen
            )
        } else {
            Ok(())
        };
        let raw = terminal::disable_raw_mode();
        #[cfg(windows)]
        let modes = self.modes.restore();
        #[cfg(not(windows))]
        let modes: io::Result<()> = Ok(());
        let flush = stdout.flush();
        self.restored = true;
        output.and(raw).and(modes).and(flush)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

struct TtyRenderer<W: Write> {
    writer: W,
    previous: Option<screen::Frame>,
    width: Option<u16>,
    height: Option<u16>,
    stats: RenderStats,
}

#[derive(Default, Debug, Clone, serde::Serialize)]
struct RenderStats {
    frames: u64,
    full_clears: u64,
    changed_rows: u64,
    bytes: u64,
    flushes: u64,
}

impl TtyRenderer<io::Stdout> {
    fn stdout() -> Self {
        Self::new(io::stdout())
    }
}

impl<W: Write> TtyRenderer<W> {
    fn new(writer: W) -> Self {
        Self {
            writer,
            previous: None,
            width: None,
            height: None,
            stats: RenderStats::default(),
        }
    }

    fn render(&mut self, state: &TuiState) -> io::Result<()> {
        let (width, height) = terminal::size().unwrap_or((DEFAULT_TERMINAL_WIDTH, 24));
        self.render_at(state, width, height)
    }

    fn render_at(&mut self, state: &TuiState, width: u16, height: u16) -> io::Result<()> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let frame = screen::frame(state, width, height);
        let no_color = state.no_color || std::env::var_os("NO_COLOR").is_some();
        let full_redraw =
            self.previous.is_none() || self.width != Some(width) || self.height != Some(height);
        let mut bytes = Vec::new();
        if full_redraw {
            bytes.extend_from_slice(b"\x1b[2J");
            self.stats.full_clears += 1;
        }
        for (row, line) in frame.rows.iter().enumerate() {
            let styles = &frame.styles[row];
            let unchanged = self.previous.as_ref().is_some_and(|old| {
                old.rows.get(row) == Some(line) && old.styles.get(row) == Some(styles)
            });
            if full_redraw || !unchanged {
                let painted = style::paint(
                    &style::Row {
                        text: line.clone(),
                        spans: styles.clone(),
                    },
                    no_color,
                );
                write!(bytes, "\x1b[{};1H\x1b[2K{}", row + 1, painted)?;
                self.stats.changed_rows += 1;
            }
        }
        if !bytes.is_empty() || self.previous.as_ref().map(|old| old.cursor) != Some(frame.cursor) {
            write!(bytes, "\x1b[{};{}H", frame.cursor.1 + 1, frame.cursor.0 + 1)?;
            // One coherent write and flush, including cursor-only frames.
            self.writer.write_all(&bytes)?;
            self.writer.flush()?;
            self.stats.frames += 1;
            self.stats.bytes += bytes.len() as u64;
            self.stats.flushes += 1;
        }
        self.previous = Some(frame);
        self.width = Some(width);
        self.height = Some(height);
        Ok(())
    }
}

fn spawn_input_reader(
    trace: Option<terminal_diagnostic::Trace>,
) -> (
    mpsc::UnboundedReceiver<InputEvent>,
    Arc<AtomicBool>,
    thread::JoinHandle<()>,
) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let stop = Arc::new(AtomicBool::new(false));
    let thread_stop = Arc::clone(&stop);
    let handle = thread::spawn(move || {
        let mut mapper = KeyMapper::default();
        let mut sequence = 0u64;
        while !thread_stop.load(Ordering::Acquire) {
            match event::poll(Duration::from_millis(100)) {
                Ok(true) => match event::read() {
                    Ok(event) => {
                        sequence += 1;
                        let input = match &event {
                            Event::Key(key)
                                if trace.is_some()
                                    && key.code == KeyCode::F(10)
                                    && key.kind == KeyEventKind::Press =>
                            {
                                Some(InputEvent::Eof)
                            }
                            Event::Key(key) => mapper.map(*key),
                            Event::Resize(w, h) => Some(InputEvent::Resize(*w, *h)),
                            Event::Paste(text) => Some(InputEvent::Paste(normalize_paste(text))),
                            Event::Mouse(mouse) => match mouse.kind {
                                event::MouseEventKind::Down(event::MouseButton::Right) => {
                                    Some(InputEvent::PasteClipboard)
                                }
                                event::MouseEventKind::ScrollUp => Some(InputEvent::Scroll(-3)),
                                event::MouseEventKind::ScrollDown => Some(InputEvent::Scroll(3)),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(trace) = &trace {
                            trace.native(sequence, &event, input.as_ref());
                        }
                        if let Some(input) = input {
                            if sender.send(input).is_err() {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                },
                Ok(false) => {}
                Err(_) => break,
            }
        }
    });
    (receiver, stop, handle)
}

fn normalize_paste(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

fn is_control_key(key: KeyEvent, letter: char) -> bool {
    if key.modifiers.contains(KeyModifiers::ALT) {
        return false;
    }
    let KeyCode::Char(ch) = key.code else {
        return false;
    };
    if ch as u32 == letter.to_ascii_lowercase() as u32 - 'a' as u32 + 1 {
        return true;
    }
    if !key.modifiers.contains(KeyModifiers::CONTROL) {
        return false;
    }
    if ch.eq_ignore_ascii_case(&letter) {
        return true;
    }
    #[cfg(windows)]
    {
        windows_console::control_key_matches(ch, letter)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn map_key_event(key: KeyEvent) -> Option<InputEvent> {
    if matches!(key.kind, KeyEventKind::Release) {
        return None;
    }
    if is_control_key(key, 'c') {
        return (key.kind == KeyEventKind::Press).then_some(InputEvent::CtrlC);
    }
    if is_control_key(key, 'p') {
        return Some(InputEvent::Palette);
    }
    // Alt+V is the way in on Windows and WSL, where the terminal itself takes
    // Ctrl+V.
    if is_control_key(key, 'v')
        || key.code == KeyCode::Insert && key.modifiers.contains(KeyModifiers::SHIFT)
        || matches!(key.code, KeyCode::Char('v' | 'V'))
            && key.modifiers.contains(KeyModifiers::ALT)
            && !key.modifiers.contains(KeyModifiers::CONTROL)
    {
        return Some(InputEvent::PasteClipboard);
    }
    if is_control_key(key, 'u') {
        return Some(InputEvent::ClearInput);
    }
    match key.code {
        KeyCode::F(1) if key.kind == KeyEventKind::Press => Some(InputEvent::Help),
        KeyCode::F(2) if key.kind == KeyEventKind::Press => Some(InputEvent::Access),
        KeyCode::F(8) if key.kind == KeyEventKind::Press => {
            #[cfg(windows)]
            let physical = windows_console::access_confirmation_down();
            #[cfg(not(windows))]
            let physical = false;
            Some(InputEvent::ConfirmAccess(physical))
        }
        KeyCode::Char(character)
            if !key.modifiers.contains(KeyModifiers::CONTROL)
                || key.modifiers.contains(KeyModifiers::ALT) =>
        {
            Some(InputEvent::Text(character.to_string()))
        }
        KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => Some(InputEvent::NewLine),
        KeyCode::Enter if key.kind == KeyEventKind::Press => Some(InputEvent::Enter),
        KeyCode::Backspace => Some(InputEvent::Backspace),
        KeyCode::Delete => Some(InputEvent::Delete),
        KeyCode::Left => Some(InputEvent::Left),
        KeyCode::Right => Some(InputEvent::Right),
        KeyCode::Home => Some(InputEvent::Home),
        KeyCode::End if key.modifiers.contains(KeyModifiers::CONTROL) => Some(InputEvent::Latest),
        KeyCode::End => Some(InputEvent::End),
        KeyCode::PageUp => Some(InputEvent::Scroll(-16)),
        KeyCode::PageDown => Some(InputEvent::Scroll(16)),
        KeyCode::Up => Some(InputEvent::HistoryPrevious),
        KeyCode::Down => Some(InputEvent::HistoryNext),
        KeyCode::Tab => Some(InputEvent::Complete),
        KeyCode::Esc if key.kind == KeyEventKind::Press => Some(InputEvent::Escape),
        _ => None,
    }
}

#[derive(Default)]
struct KeyMapper {
    controls_down: Vec<KeyCode>,
}

impl KeyMapper {
    fn map(&mut self, key: KeyEvent) -> Option<InputEvent> {
        self.map_with_release_records(key, cfg!(windows))
    }

    fn map_with_release_records(&mut self, key: KeyEvent, releases: bool) -> Option<InputEvent> {
        // The locked Windows ReadConsoleInput backend labels every key-down as
        // Press. Latch only discrete controls there, never editing characters.
        // VT backends without release records rely on explicit Repeat kinds.
        let control = matches!(key.code, KeyCode::Enter | KeyCode::Esc) || is_control_key(key, 'c');
        if key.kind == KeyEventKind::Release {
            self.controls_down.retain(|code| *code != key.code);
            return None;
        }
        if releases && control {
            if self.controls_down.contains(&key.code) {
                return None;
            }
            self.controls_down.push(key.code);
        }
        map_key_event(key)
    }
}

/// The notes as `/memory` shows them, numbered for edit and delete.
fn memory_listing(notes: &[argentum_domain::memory::MemoryNote]) -> String {
    if notes.is_empty() {
        return "Project memory is empty. The agent adds notes with its remember tool, or use /memory add TEXT.".into();
    }
    let mut text = format!(
        "Project memory, {} note{}, newest first. Stored with this project's data, not in the repository:",
        notes.len(),
        if notes.len() == 1 { "" } else { "s" }
    );
    for (index, note) in notes.iter().enumerate() {
        text.push_str(&format!(
            "\n{:>3}. {} ({})",
            index + 1,
            note.text,
            note.author.as_str()
        ));
    }
    text
}
/// The tiers as `/tiers` shows them.
fn tiers_listing(
    settings: &argentum_domain::model_tiers::ModelTierSettings,
    plans: Option<&argentum_domain::model_tiers::ChosenModel>,
    recaps: argentum_domain::recap::RecapAfter,
) -> String {
    use argentum_domain::model_tiers::ModelStep;
    let mut text = String::from("Model per task. A tier only picks the model; permissions stay the same. Only tiers on the provider runs use now apply, so a step never sends the conversation to another provider. The model for plans can be on another one, which then reads the conversation while it plans.");
    if settings.tiers.is_empty() {
        text.push_str("\nNo tiers. Add one with /tier add NAME MODEL.");
    }
    for tier in &settings.tiers {
        text.push_str(&format!(
            "\nTier {}: {} on {}",
            tier.name, tier.model, tier.profile_id
        ));
    }
    for step in ModelStep::ALL {
        text.push_str(&format!(
            "\n{}: {}",
            step.as_str(),
            settings
                .steps
                .get(&step)
                .map_or("selected model", String::as_str)
        ));
    }
    match plans {
        Some(plans) => text.push_str(&format!(
            "\nplans: {} on {} (/tier plans selected to stop)",
            plans.model, plans.profile_id
        )),
        None => text.push_str("\nplans: the model of the session"),
    }
    text.push_str(&format!("\nrecaps: {}", recap::when(recaps)));
    text.push_str(if settings.session_titles {
        "
session titles: written by a model after the first reply (/tier titles off to stop)"
    } else {
        "
session titles: from the first prompt (/tier titles on to let a model write them)"
    });
    text
}

#[cfg(test)]
mod tests {
    mod feedback_tests;
    use argentum_domain::ProviderStatus;
    use argentum_providers::{ModelProvider, ModelRequest, ProviderEvent, ProviderRegistry};
    use argentum_runtime::RuntimeService;
    use argentum_security::{ApprovalPolicy, CapabilityBroker};
    use argentum_store::Store;
    use argentum_tools::ToolRegistry;
    use argentum_workspaces::WorkspaceManager;
    use async_trait::async_trait;
    use tokio::sync::mpsc;

    use super::*;

    fn deepseek_profile(model: &str) -> argentum_domain::ProviderProfile {
        argentum_domain::ProviderProfile {
            id: "deepseek".into(),
            label: "DeepSeek".into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: "https://api.deepseek.com/".into(),
            model: model.into(),
            selected: true,
        }
    }

    #[test]
    fn tier_titles_switch_turns_model_written_titles_on_and_off() {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        assert!(!state.model_tiers.session_titles);
        let on = state.tier_command("/tier titles on");
        let TuiAction::Dispatch(AppCommand::SaveModelTiers { settings }) = on else {
            panic!("titles on saves the tiers");
        };
        assert!(settings.session_titles);
        state.model_tiers = settings;
        let off = state.tier_command("/tier titles off");
        let TuiAction::Dispatch(AppCommand::SaveModelTiers { settings }) = off else {
            panic!("titles off saves the tiers");
        };
        assert!(!settings.session_titles);
        assert!(tiers_listing(&settings, None, Default::default())
            .contains("session titles: from the first prompt"));
        assert!(
            tiers_listing(&settings, None, Default::default()).contains("titles: selected model")
        );
    }

    #[test]
    fn a_session_plans_first_and_its_plan_is_carried_out_on_command() {
        use argentum_domain::session_work::ChatPlan;
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        assert!(matches!(
            state.handle_slash_command("/plan"),
            TuiAction::Redraw
        ));
        let session = argentum_domain::SessionId::new_v4();
        state.active_session_id = Some(session);
        let turns = |state: &mut TuiState, text: &str| match state.handle_slash_command(text) {
            TuiAction::PlanFirst { session: at, on } => {
                assert_eq!(at, session);
                on
            }
            _ => panic!("{text} turns nothing"),
        };
        assert!(turns(&mut state, "/plan"));
        let footer = |state: &TuiState| screen::frame(state, 100, 30).rows.join("\n");
        assert!(!footer(&state).contains("plan first"));
        state.show_chat_plan(session, Some(ChatPlan::default()));
        assert!(footer(&state).contains("plan first"));
        assert!(!turns(&mut state, "/plan"));
        assert!(turns(&mut state, "/plan on"));

        let ready = Some(ChatPlan {
            ready: Some(RunId::new_v4()),
        });
        let told = |state: &TuiState| {
            let told = |entry: &&TimelineEntry| entry.text.starts_with("Plan ready");
            state.timeline.iter().filter(told).count()
        };
        state.show_chat_plan(session, ready);
        state.show_chat_plan(session, ready);
        assert_eq!(told(&state), 1);
        assert!(matches!(
            state.handle_slash_command("/plan go"),
            TuiAction::StartWork(at) if at == session
        ));
        state.active_run_id = Some(RunId::new_v4());
        assert!(matches!(
            state.handle_slash_command("/plan go"),
            TuiAction::Redraw
        ));
        // Another session has its own.
        state.active_session_id = Some(argentum_domain::SessionId::new_v4());
        assert!(!footer(&state).contains("plan first"));
    }

    #[test]
    fn a_claude_model_that_cannot_stop_thinking_says_so() {
        let said = |model: &str| {
            let mut state = TuiState::new(PathBuf::from("workspace"), false);
            let mut profile = deepseek_profile(model);
            profile.kind = argentum_domain::ProviderKind::Anthropic;
            state.apply_provider_profiles(&[profile]);
            let before = state.timeline.len();
            assert!(matches!(
                state.handle_slash_command("/thinking off"),
                TuiAction::Dispatch(AppCommand::SetThinkingMode {
                    mode: argentum_domain::ThinkingMode::Off
                })
            ));
            state.timeline.len() > before
        };
        assert!(said("claude-opus-5-6"));
        assert!(!said("claude-opus-4-8"));
    }

    #[test]
    fn the_model_for_plans_is_set_and_taken_back() {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        state.tier_profile = Some("deepseek".into());
        let mut chosen = |text: &str| match state.tier_command(text) {
            TuiAction::Dispatch(AppCommand::SetPlanModel { model }) => model,
            _ => panic!("{text} chooses nothing"),
        };
        let own = chosen("/tier plans deepseek-pro").expect("a model");
        assert_eq!(own.profile_id, "deepseek");
        let other = chosen("/tier plans big openrouter").expect("a model");
        assert_eq!((&*other.model, &*other.profile_id), ("big", "openrouter"));
        assert!(chosen("/tier plans selected").is_none());
        let listing = tiers_listing(&state.model_tiers, Some(&other), Default::default());
        assert!(listing.contains("plans: big on openrouter"));
    }

    #[test]
    fn the_footer_name_follows_the_build_and_never_changes_the_requested_model() {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        state.apply_provider_profiles(&[deepseek_profile("deepseek-flash")]);
        assert_eq!(state.model, "deepseek-flash");
        assert_eq!(state.model_name, "DeepSeek-V4.1-Flash-1017");

        state.served_model = Some("deepseek-served-build".into());
        state.refresh_model_name();
        assert_eq!(state.model_name, "deepseek-served-build");

        state.apply_provider_profiles(&[deepseek_profile("deepseek-flash")]);
        assert_eq!(state.model_name, "deepseek-served-build");

        state.apply_provider_profiles(&[deepseek_profile("deepseek-v4-pro")]);
        assert_eq!(state.served_model, None);
        assert_eq!(state.model_name, "DeepSeek-V4-Pro");
    }
    #[test]
    fn the_footer_says_which_local_model_takes_memory() {
        let mut state = TuiState::new(PathBuf::from("C:\\work"), true);
        state.model = "Qwen3-8B-Q4_K_M.gguf".into();
        let footer = |state: &TuiState, width| {
            let frame = screen::frame(state, width, 24);
            frame.rows.last().cloned().unwrap_or_default()
        };
        assert!(!footer(&state, 100).contains("RAM"));
        let mut now = argentum_view::jobs::InMemory {
            model: state.model.clone(),
            loading: true,
            bytes: None,
        };
        state.in_memory = Some(now.clone());
        assert!(footer(&state, 100).contains(" loading into RAM"));
        now.loading = false;
        now.bytes = Some(5_200_000_000);
        state.in_memory = Some(now);
        assert!(footer(&state, 100).contains(" 5.2 GB in RAM"));
        // It stays loaded when another model answers, and then it has a name.
        state.model = "claude-sonnet-5-6".into();
        let named = footer(&state, 100);
        assert!(named.contains("Qwen3 8B 5.2 GB in RAM"), "{named}");
        let narrow = footer(&state, 48);
        assert!(
            narrow.contains("5.2 GB in RAM") && !narrow.contains("Qwen3"),
            "{narrow}"
        );
    }

    #[test]
    fn the_footer_shows_the_go_limit_windows_for_an_opencode_go_profile() {
        use argentum_domain::{UsageReport, UsageWindow, UsageWindowKind};
        let go = argentum_domain::ProviderProfile {
            id: "opencode-go".into(),
            label: "OpenCode Go".into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: "https://opencode.ai/inference/go/openai/v1/".into(),
            model: "deepseek-v4.1-flash".into(),
            selected: true,
        };
        let window = |kind, percent| {
            let window = UsageWindow::new(kind, percent);
            if kind == UsageWindowKind::Session {
                window.named("5-hour", "5h")
            } else {
                window
            }
        };
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        // Nothing to read, and nothing shown, for a provider without windows.
        let mut local = deepseek_profile("deepseek-flash");
        local.endpoint = "http://127.0.0.1:1234/v1/".into();
        state.apply_provider_profiles(&[local]);
        assert!(state.take_go_usage_command(now_seconds()).is_none());
        assert!(!screen::frame(&state, 120, 30)
            .rows
            .join("\n")
            .contains("5h"));

        // Selecting the Go profile asks once for the windows.
        state.apply_provider_profiles(std::slice::from_ref(&go));
        assert!(matches!(
            state.take_go_usage_command(now_seconds()),
            Some(AppCommand::LoadUsage { profile_id }) if profile_id == "opencode-go"
        ));
        assert!(state.take_go_usage_command(now_seconds()).is_none());
        state.apply_event(AppEvent::UsageLoaded {
            profile_id: "opencode-go".into(),
            report: Some(UsageReport {
                windows: vec![
                    window(UsageWindowKind::Session, 42),
                    window(UsageWindowKind::Weekly, 18),
                    window(UsageWindowKind::Monthly, 6),
                ],
                balance: None,
            }),
            error: String::new(),
        });
        assert!(
            screen::frame(&state, 120, 30)
                .rows
                .join("\n")
                .contains("5h 42% \u{b7} wk 18% \u{b7} mo 6%"),
            "{}",
            screen::frame(&state, 120, 30).rows.join("\n")
        );
        // A narrow terminal keeps the model and drops the windows.
        assert!(!screen::frame(&state, 30, 30)
            .rows
            .join("\n")
            .contains("5h 42%"));

        // A finished run asks again.
        state.apply_event(AppEvent::RunStatusChanged {
            run_id: uuid::Uuid::new_v4(),
            lifecycle: TaskLifecycle::Complete,
        });
        assert!(state.take_go_usage_command(now_seconds()).is_some());

        // Leaving the Go profile clears the windows.
        state.apply_provider_profiles(&[deepseek_profile("deepseek-flash")]);
        assert!(state.go_usage.is_none());
        assert!(!screen::frame(&state, 120, 30)
            .rows
            .join("\n")
            .contains("5h"));
    }

    #[test]
    fn the_footer_shows_the_balance_when_it_fits_and_keeps_it_on_failure() {
        let profile = |id: &str, endpoint: &str| argentum_domain::ProviderProfile {
            id: id.into(),
            label: id.into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: "deepseek-v4-pro".into(),
            selected: true,
        };
        let loaded = |error: &str| AppEvent::UsageLoaded {
            profile_id: "deepseek".into(),
            report: error.is_empty().then(|| argentum_domain::UsageReport {
                windows: Vec::new(),
                balance: Some(argentum_domain::AccountBalance {
                    remaining: "12.40 USD".into(),
                    short: "$12.40".into(),
                    ..Default::default()
                }),
            }),
            error: error.into(),
        };
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        // A custom endpoint is never asked for a balance.
        state.apply_provider_profiles(&[profile("deepseek", "https://proxy.example/v1/")]);
        assert!(state.take_go_usage_command(now_seconds()).is_none());
        state.apply_provider_profiles(&[profile("deepseek", "https://api.deepseek.com/")]);
        assert!(matches!(
            state.take_go_usage_command(now_seconds()),
            Some(AppCommand::LoadUsage { profile_id }) if profile_id == "deepseek"
        ));
        state.apply_event(loaded(""));
        assert!(screen::frame(&state, 120, 30)
            .rows
            .join("\n")
            .contains("bal $12.40"));
        // A narrow terminal drops it; a failed read keeps it.
        assert!(!screen::frame(&state, 30, 30)
            .rows
            .join("\n")
            .contains("bal $12.40"));
        state.apply_event(loaded("timed out"));
        assert_eq!(state.usage_balance.as_deref(), Some("$12.40"));
        // Leaving the provider clears it.
        state.apply_provider_profiles(&[profile("local", "http://127.0.0.1:1234/v1/")]);
        assert!(state.usage_balance.is_none());
    }

    #[test]
    fn the_footer_shows_one_item_for_the_custom_sources_and_counts_the_rest() {
        use argentum_domain::usage_settings::UsageSourceReading;
        use argentum_domain::{UsageReport, UsageWindow, UsageWindowKind};
        let reading = |id: &str, label: &str, windows: Vec<UsageWindow>| UsageSourceReading {
            id: id.into(),
            label: label.into(),
            report: Some(UsageReport {
                windows,
                balance: None,
            }),
            error: String::new(),
        };
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_event(AppEvent::UsageSourcesLoaded {
            readings: vec![
                reading(
                    "usage-1",
                    "Team gateway",
                    vec![
                        UsageWindow::new(UsageWindowKind::Session, 22),
                        UsageWindow::new(UsageWindowKind::Weekly, 64),
                    ],
                ),
                reading(
                    "usage-2",
                    "Lab proxy",
                    vec![UsageWindow::new(UsageWindowKind::Monthly, 40)],
                ),
            ],
        });
        assert_eq!(
            state.sources_usage.as_ref().map(|(text, _)| text.as_str()),
            Some("Team gateway Weekly 64% +2")
        );
        assert!(screen::frame(&state, 120, 30)
            .rows
            .join(
                "
"
            )
            .contains("Team gateway Weekly 64% +2"));
        assert!(!screen::frame(&state, 30, 30)
            .rows
            .join(
                "
"
            )
            .contains("Team gateway"));
    }

    #[test]
    fn the_footer_reads_the_go_limits_on_the_owners_schedule_and_keeps_them_on_failure() {
        use argentum_domain::{UsageReport, UsageWindow, UsageWindowKind};
        let go = argentum_domain::ProviderProfile {
            id: "opencode-go".into(),
            label: "OpenCode Go".into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: "https://opencode.ai/inference/go/openai/v1/".into(),
            model: "deepseek-v4.1-flash".into(),
            selected: true,
        };
        let loaded = |error: &str| AppEvent::UsageLoaded {
            profile_id: "opencode-go".into(),
            report: (error.is_empty()).then(|| UsageReport {
                windows: vec![UsageWindow::new(UsageWindowKind::Weekly, 18)],
                balance: None,
            }),
            error: error.into(),
        };
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_provider_profiles(std::slice::from_ref(&go));
        let start = now_seconds();
        assert!(state.take_go_usage_command(start).is_some());
        // The read is still waiting: no second one, even when due.
        assert!(state.take_go_usage_command(start + 60).is_none());
        state.apply_event(loaded(""));
        assert_eq!(state.go_usage.as_ref().unwrap().0, "wk 18%");
        // The default is every 15 minutes.
        assert!(state.take_go_usage_command(start + 14 * 60).is_none());
        assert!(state.take_go_usage_command(start + 15 * 60 + 1).is_some());
        // A failed read keeps the last windows.
        state.apply_event(loaded("timed out"));
        assert_eq!(state.go_usage.as_ref().unwrap().0, "wk 18%");
        // Off never reads on its own.
        state.apply_event(AppEvent::UsageSettingsLoaded {
            settings: argentum_domain::usage_settings::UsageSettings {
                refresh_minutes: 0,
                ..Default::default()
            },
        });
        assert!(state.take_go_usage_command(start + 10 * 3_600).is_none());
        // A run that ends still asks once.
        state.apply_event(AppEvent::RunStatusChanged {
            run_id: uuid::Uuid::new_v4(),
            lifecycle: TaskLifecycle::Complete,
        });
        assert!(state.take_go_usage_command(start + 10 * 3_600).is_some());
    }

    use crate::HostConfig;

    fn key(code: KeyCode, modifiers: KeyModifiers, kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(code, modifiers, kind)
    }

    #[test]
    fn key_releases_are_ignored_and_repeats_are_preserved() {
        assert_eq!(
            map_key_event(key(
                KeyCode::Char('b'),
                KeyModifiers::NONE,
                KeyEventKind::Press,
            )),
            Some(InputEvent::Text("b".into()))
        );
        assert_eq!(
            map_key_event(key(
                KeyCode::Char('b'),
                KeyModifiers::NONE,
                KeyEventKind::Repeat,
            )),
            Some(InputEvent::Text("b".into()))
        );
        assert_eq!(
            map_key_event(key(
                KeyCode::Char('b'),
                KeyModifiers::NONE,
                KeyEventKind::Release,
            )),
            None
        );
        assert_eq!(
            map_key_event(key(
                KeyCode::Enter,
                KeyModifiers::NONE,
                KeyEventKind::Release
            )),
            None
        );
    }

    #[test]
    fn pasted_crlf_is_normalized_to_multiline_input() {
        assert_eq!(
            normalize_paste("first\r\nsecond\rthird"),
            "first\nsecond\nthird"
        );
    }

    #[test]
    fn native_control_latch_keeps_editing_repeats_and_distinct_taps() {
        let mut mapper = KeyMapper::default();
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        for ch in "abc bookkeeper Привет é".chars() {
            for kind in [KeyEventKind::Press, KeyEventKind::Release] {
                if let Some(input) = mapper.map_with_release_records(
                    key(KeyCode::Char(ch), KeyModifiers::NONE, kind),
                    true,
                ) {
                    state.apply_input(input);
                }
            }
        }
        assert_eq!(state.composer(), "abc bookkeeper Привет é");
        let press = key(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Press);
        assert_eq!(
            mapper.map_with_release_records(press, true),
            Some(InputEvent::Enter)
        );
        for _ in 0..20 {
            assert_eq!(mapper.map_with_release_records(press, true), None);
        }
        mapper.map_with_release_records(
            key(KeyCode::Enter, KeyModifiers::NONE, KeyEventKind::Release),
            true,
        );
        assert_eq!(
            mapper.map_with_release_records(press, true),
            Some(InputEvent::Enter)
        );
        let mut vt_mapper = KeyMapper::default();
        assert_eq!(
            vt_mapper.map_with_release_records(press, false),
            Some(InputEvent::Enter)
        );
        assert_eq!(
            vt_mapper.map_with_release_records(press, false),
            Some(InputEvent::Enter)
        );
        for _ in 0..2 {
            state.apply_input(
                mapper
                    .map_with_release_records(
                        key(KeyCode::Backspace, KeyModifiers::NONE, KeyEventKind::Repeat),
                        true,
                    )
                    .unwrap(),
            );
        }
        assert_eq!(state.composer(), "abc bookkeeper Привет");
        state.apply_input(InputEvent::Left);
        state.apply_input(InputEvent::Text("é".into()));
        assert_eq!(state.composer(), "abc bookkeeper Привеéт");
    }

    #[test]
    fn composer_cursor_edits_graphemes_and_preserves_literal_paste_sequences() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.apply_input(InputEvent::Text("é e\u{301}界".into()));
        state.apply_input(InputEvent::Left);
        state.apply_input(InputEvent::Backspace);
        assert_eq!(state.composer(), "é 界");
        state.apply_input(InputEvent::Delete);
        assert_eq!(state.composer(), "é ");
        state.apply_input(InputEvent::Text(normalize_paste(
            "abc\r\nbookkeeper \\r\\n",
        )));
        assert_eq!(state.composer(), "é abc\nbookkeeper \\r\\n");
        assert_eq!(state.followups.totals(), (0, 0));
    }

    #[test]
    fn unsupported_coding_preflight_preserves_the_draft_before_submission() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.set_coding_preflight_issue(Some(
            "the configured llama.cpp sidecar has no implemented tool-template and parser contract"
                .into(),
        ));
        for character in "bookkeeper".chars() {
            state.apply_input(InputEvent::Text(character.to_string()));
        }
        let action = state.apply_input(InputEvent::Enter);
        assert!(matches!(action, TuiAction::Redraw));
        assert_eq!(state.composer(), "bookkeeper");
    }

    #[test]
    fn renderer_writes_only_changed_lines_and_does_not_flush_unchanged_frames() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        let mut renderer = TtyRenderer::new(Vec::new());
        renderer.render_at(&state, 80, 24).expect("initial frame");
        let first_len = renderer.writer.len();
        renderer.render_at(&state, 80, 24).expect("unchanged frame");
        assert_eq!(renderer.writer.len(), first_len);

        state.apply_input(InputEvent::Text("x".into()));
        renderer.render_at(&state, 80, 24).expect("changed frame");
        let output = String::from_utf8(renderer.writer.clone()).expect("terminal bytes");
        assert_eq!(output.matches("\x1b[2J").count(), 1);
        assert!(output.contains("\x1b[1;"));
    }

    #[test]
    fn compact_at_takes_a_percentage_in_range_only() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        for text in ["/compact at 70", "/compact at 70%"] {
            assert!(matches!(
                state.handle_slash_command(text),
                TuiAction::SetCompactPercent(70)
            ));
        }
        for text in [
            "/compact at",
            "/compact at 5",
            "/compact at 96",
            "/compact at 70 x",
        ] {
            assert!(
                matches!(state.handle_slash_command(text), TuiAction::Redraw),
                "{text}"
            );
        }
    }

    #[test]
    fn going_back_brings_the_text_of_a_message_to_the_composer() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        let session_id = argentum_domain::SessionId::new_v4();
        state.active_session_id = Some(session_id);
        let runs = [RunId::new_v4(), RunId::new_v4()];
        for (run, text) in runs.iter().zip(["first", "second"]) {
            state.timeline.push(TimelineEntry {
                view_id: argentum_domain::MessageId::new_v4(),
                message_id: Some(argentum_domain::MessageId::new_v4()),
                kind: TimelineKind::User,
                run_id: Some(*run),
                tool_call_id: None,
                text: text.into(),
                detail: String::new(),
                state: "complete".into(),
            });
        }
        for wrong in ["/back 0", "/back x", "/back 3"] {
            assert!(matches!(
                state.handle_slash_command(wrong),
                TuiAction::Redraw
            ));
        }
        assert!(state.composer.is_empty());
        let TuiAction::Dispatch(command) = state.handle_slash_command("/back 2") else {
            panic!("a message is taken back");
        };
        assert_eq!(
            command,
            AppCommand::GoBack {
                session_id,
                run_id: runs[0]
            }
        );
        assert_eq!(state.composer, "first");
        assert!(matches!(
            state.handle_slash_command("/bring-back"),
            TuiAction::Dispatch(AppCommand::BringBack { .. })
        ));
        // A run that works must end first.
        state.active_run_id = Some(runs[1]);
        for command in ["/back", "/bring-back"] {
            assert!(matches!(
                state.handle_slash_command(command),
                TuiAction::Redraw
            ));
        }
    }

    #[test]
    fn a_question_on_the_side_keeps_its_own_talk_and_can_be_stopped() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        for text in ["/btw Why?", "/btw", "/btw stop"] {
            assert!(
                matches!(state.handle_slash_command(text), TuiAction::Redraw),
                "{text}"
            );
        }
        let session = argentum_domain::SessionId::new_v4();
        state.active_session_id = Some(session);
        // It can be asked while a run works.
        state.active_run_id = Some(RunId::new_v4());
        let ask = |state: &mut TuiState, text: &str| match state.handle_slash_command(text) {
            TuiAction::AskAside {
                session: asked,
                question,
            } => {
                assert_eq!(asked, session);
                state.asides.next(asked, &question)
            }
            _ => panic!("{text} asks nothing"),
        };
        let (earlier, _) = ask(&mut state, "/btw Why that file?");
        assert!(earlier.is_empty());
        assert!(matches!(
            state.handle_slash_command("/btw And now?"),
            TuiAction::Redraw
        ));
        state.aside_answered("It holds the loop.");
        state.command_finished(CommandKind::Aside, &Ok(()));
        let (earlier, stop) = ask(&mut state, "/btw Which loop?");
        assert!(earlier.len() == 1 && earlier[0].question == "Why that file?");
        assert!(matches!(
            state.handle_slash_command("/btw stop"),
            TuiAction::Redraw
        ));
        assert!(stop.is_cancelled());
        state.command_finished(CommandKind::Aside, &Ok(()));
        assert!(state.history.is_empty() && state.composer.is_empty());
        // Another session has its own talk.
        let other = argentum_domain::SessionId::new_v4();
        assert!(state.asides.next(other, "Why?").0.is_empty());
    }

    #[test]
    fn manual_stop_signal_exists_before_the_host_future_is_polled() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.active_session_id = Some(argentum_domain::SessionId::new_v4());
        let action = state.handle_slash_command("/compact");
        assert!(matches!(action, TuiAction::CompactContext { .. }));
        let signal = state.manual_cancellation.clone().unwrap();
        assert!(!signal.is_cancelled());
        state.handle_slash_command("/stop");
        assert!(signal.is_cancelled());
        assert!(state.take_ready_submission().is_none());
    }

    #[tokio::test]
    async fn line_session_shutdown_unmounts_the_composed_runtime() {
        let workspace = tempfile::tempdir().expect("workspace");
        let host = CommandHost::start_composed(HostConfig::in_memory(workspace.path()))
            .await
            .expect("composed host");
        let observer = host.lifecycle_observer();

        run_line_session(
            host,
            tokio::io::BufReader::new(tokio::io::empty()),
            tokio::io::sink(),
            TuiOptions {
                no_color: true,
                force_non_interactive: true,
            },
        )
        .await
        .expect("line session shutdown");

        assert!(observer
            .harness_lifecycle_snapshot()
            .await
            .expect("line lifecycle")
            .module_ids()
            .is_empty());
    }

    #[tokio::test]
    async fn tty_cleanup_waits_for_spawned_commands_before_shutdown() {
        let (_workspace, mut host) = blocking_composed_host().await;
        let local = host.local_handle();
        let mut events = host.subscribe();
        let mut state = TuiState::new(host.workspace_root().to_path_buf(), true);
        state.apply_event(AppEvent::WorkspaceStateLoaded(
            host.workspace_snapshot().expect("workspace snapshot"),
        ));
        let mut command_tasks = tokio::task::JoinSet::new();

        assert!(!dispatch_tui_action(
            &mut state,
            &local,
            &mut command_tasks,
            TuiAction::Dispatch(AppCommand::SubmitTask {
                prompt: "wait for TTY cleanup".into(),
            }),
        ));
        loop {
            if matches!(
                events.recv().await.expect("run event"),
                AppEvent::AssistantDelta { .. }
            ) {
                break;
            }
        }

        host.request_shutdown().expect("shutdown request");
        drain_command_tasks(&mut command_tasks)
            .await
            .expect("command task cleanup");
        host.shutdown().await.expect("runtime shutdown");
        assert!(host
            .harness_lifecycle_snapshot()
            .await
            .expect("TTY lifecycle")
            .module_ids()
            .is_empty());
    }

    #[tokio::test]
    async fn tty_cleanup_reports_a_late_command_failure() {
        let workspace = tempfile::tempdir().expect("workspace");
        let mut host = CommandHost::start_composed(HostConfig::in_memory(workspace.path()))
            .await
            .expect("composed host");
        host.request_shutdown().expect("shutdown request");
        let local = host.local_handle();
        let mut state = TuiState::new(host.workspace_root().to_path_buf(), true);
        let mut command_tasks = tokio::task::JoinSet::new();

        assert!(!dispatch_tui_action(
            &mut state,
            &local,
            &mut command_tasks,
            TuiAction::Dispatch(AppCommand::NewSession),
        ));
        let error = drain_command_tasks(&mut command_tasks)
            .await
            .expect_err("late command failure");

        assert!(error.to_string().contains("runtime is shutting down"));
        host.shutdown().await.expect("runtime shutdown");
    }

    #[tokio::test]
    async fn retained_nonselected_queue_blocks_archive_and_preserves_controller_state() {
        let workspace = tempfile::tempdir().expect("workspace");
        let mut host = CommandHost::start_composed(HostConfig::in_memory(workspace.path()))
            .await
            .expect("composed host");
        let local = host.local_handle();
        let mut state = TuiState::new(host.workspace_root().to_path_buf(), true);
        let initial = host.workspace_snapshot().expect("initial snapshot");
        let original = initial.active_session_id.expect("original session");
        state.apply_event(AppEvent::WorkspaceStateLoaded(initial));

        local
            .dispatch(AppCommand::NewSession)
            .await
            .expect("new session");
        let candidate = host
            .workspace_snapshot()
            .expect("new session snapshot")
            .active_session_id
            .expect("candidate session");
        local
            .dispatch(AppCommand::SelectSession {
                session_id: original,
            })
            .await
            .expect("select original");
        state.apply_event(AppEvent::WorkspaceStateLoaded(
            host.workspace_snapshot()
                .expect("selected original snapshot"),
        ));

        let target = state.submission_target().expect("selected target");
        let candidate_target = SubmissionTarget {
            session_id: candidate,
            ..target
        };
        let first = state
            .followups
            .enqueue(candidate_target.clone(), "first retained prompt".into())
            .expect("first queue item");
        let second = state
            .followups
            .enqueue(candidate_target.clone(), "second retained prompt".into())
            .expect("second queue item");
        state.followups.pause(&candidate_target, "F04 paused");
        let ids_before = state.followups.pending_ids(&candidate_target);
        let prompts_before = state
            .followups
            .pending_prompts(&candidate_target)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let pause_before = state
            .followups
            .pause_reason(&candidate_target)
            .map(str::to_owned);
        assert_eq!(ids_before, [first, second]);
        assert_eq!(
            prompts_before,
            ["first retained prompt", "second retained prompt"]
        );
        assert_eq!(pause_before.as_deref(), Some("F04 paused"));

        let mut command_tasks = tokio::task::JoinSet::new();
        assert!(!dispatch_tui_action(
            &mut state,
            &local,
            &mut command_tasks,
            TuiAction::Dispatch(AppCommand::SetSessionArchived {
                session_id: candidate,
                archived: true,
            }),
        ));
        assert!(command_tasks.is_empty());
        assert_eq!(state.followups.pending_ids(&candidate_target), ids_before);
        assert_eq!(
            state
                .followups
                .pending_prompts(&candidate_target)
                .into_iter()
                .map(str::to_owned)
                .collect::<Vec<_>>(),
            prompts_before
        );
        assert_eq!(
            state
                .followups
                .pause_reason(&candidate_target)
                .map(str::to_owned),
            pause_before
        );
        assert!(
            !host
                .inspect_session(candidate)
                .expect("candidate row")
                .archived
        );

        let host_error = local
            .dispatch(AppCommand::SetSessionArchived {
                session_id: candidate,
                archived: true,
            })
            .await
            .expect_err("host archive guard");
        assert!(host_error.to_string().contains("admitted or pending work"));
        host.shutdown().await.expect("runtime shutdown");
    }

    async fn blocking_composed_host() -> (tempfile::TempDir, CommandHost) {
        let workspace = tempfile::tempdir().expect("workspace");
        let broker =
            CapabilityBroker::new(workspace.path(), ApprovalPolicy::default()).expect("broker");
        let workspace_manager = WorkspaceManager::new(broker);
        let tools = ToolRegistry::with_builtins(workspace_manager.clone());
        let mut providers = ProviderRegistry::default();
        providers.register(TtyBlockingProvider);
        let runtime = RuntimeService::new_composed(
            Store::open_in_memory().expect("store"),
            providers,
            tools,
            workspace_manager,
        )
        .await
        .expect("composed runtime");
        runtime
            .dispatch(AppCommand::SaveProviderProfile {
                profile: ProviderProfile {
                    id: "tty-blocking".into(),
                    label: "TTY blocking".into(),
                    kind: argentum_domain::ProviderKind::OpenAiCompatible,
                    endpoint: "https://tty-blocking.example.test/v1/".into(),
                    model: "test-model".into(),
                    selected: true,
                },
            })
            .await
            .expect("selected blocking provider");
        runtime
            .declare_model_budget("tty-blocking", [2_000_000, 1_900_000, 8192, 4096, 1024])
            .unwrap();
        (workspace, CommandHost::from_runtime(runtime))
    }

    #[derive(Debug)]
    struct TtyBlockingProvider;

    #[async_trait]
    impl ModelProvider for TtyBlockingProvider {
        fn id(&self) -> &'static str {
            "tty-blocking"
        }

        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                profile_id: self.id().into(),
                kind: argentum_domain::ProviderKind::OpenAiCompatible,
                label: "TTY blocking".into(),
                endpoint: "local".into(),
                connected: true,
                detail: "test".into(),
            }
        }

        async fn stream(
            &self,
            _request: ModelRequest,
            sender: mpsc::Sender<ProviderEvent>,
        ) -> Result<(), argentum_providers::ProviderError> {
            sender
                .send(ProviderEvent::Delta("started".into()))
                .await
                .map_err(|_| argentum_providers::ProviderError::ConsumerClosed)?;
            std::future::pending().await
        }
    }

    #[test]
    fn slash_completion_cycles_only_for_a_command_prefix() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_input(InputEvent::Text("/s".into()));
        state.apply_input(InputEvent::Complete);
        assert_eq!(state.composer(), "/sessions");

        state.clear_composer();
        state.apply_input(InputEvent::Text("plain".into()));
        state.apply_input(InputEvent::Complete);
        assert_eq!(state.composer(), "plain");
    }

    #[test]
    fn line_width_wrapping_preserves_unicode_boundaries() {
        let state = TuiState::new(PathBuf::from("workspace"), true);
        let rendered = state.render(20);
        assert!(rendered.lines().all(|line| line.chars().count() <= 20));
    }

    #[test]
    fn tools_command_is_local_inspection_and_unknown_commands_do_not_submit() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_input(InputEvent::Text("/tools".into()));
        assert_eq!(
            state.apply_input(InputEvent::Enter),
            TuiAction::Ui(menu::Request::Open(menu::View::Tools))
        );
        state.apply_input(InputEvent::Text("/not-a-command".into()));
        assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
        assert!(state.render(80).contains("Unknown command"));
    }

    #[test]
    fn exit_is_an_alias_for_quit() {
        for command in ["/quit", "/exit"] {
            let mut state = TuiState::new(PathBuf::from("workspace"), true);
            state.apply_input(InputEvent::Text(command.into()));
            assert_eq!(
                state.apply_input(InputEvent::Enter),
                TuiAction::Exit,
                "{command}"
            );
        }
    }

    #[test]
    fn first_ctrl_c_without_a_run_clears_and_arms_exit() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_input(InputEvent::Text("draft".into()));

        assert_eq!(state.apply_input(InputEvent::CtrlC), TuiAction::Redraw);
        assert!(state.composer().is_empty());
        assert_eq!(state.apply_input(InputEvent::CtrlC), TuiAction::Exit);
    }

    #[test]
    fn steer_command_rejects_without_an_active_run_and_preserves_the_draft() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.apply_input(InputEvent::Text("/steer revise the answer".into()));

        assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
        assert_eq!(state.composer(), "/steer revise the answer");
        assert!(state.status.contains("No active ordinary run"));
    }

    #[test]
    fn steer_command_binds_the_exact_active_run_without_entering_the_fifo_queue() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.project_id = Some(argentum_domain::ProjectId::new_v4());
        state.active_session_id = Some(argentum_domain::SessionId::new_v4());
        state.active_run_id = Some(RunId::new_v4());
        state.apply_input(InputEvent::Text("/steer revise the answer".into()));

        let action = state.apply_input(InputEvent::Enter);
        let TuiAction::Steer { submission, draft } = action else {
            panic!("expected steering action");
        };
        assert_eq!(submission.run_id, state.active_run_id.unwrap());
        assert_eq!(submission.text, "revise the answer");
        assert_eq!(draft, "/steer revise the answer");
        assert_eq!(state.followups.pending_count(), 0);
        assert_eq!(state.composer(), "/steer revise the answer");
    }

    #[test]
    fn command_palette_steers_the_unsent_draft_and_escape_keeps_it() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        state.project_id = Some(argentum_domain::ProjectId::new_v4());
        state.active_session_id = Some(argentum_domain::SessionId::new_v4());
        state.active_run_id = Some(RunId::new_v4());
        state.apply_input(InputEvent::Text("unsent draft".into()));
        state.open_commands(false);
        assert_eq!(state.overlay_input(InputEvent::Escape), TuiAction::Redraw);
        assert_eq!(state.composer(), "unsent draft");

        state.open_commands(false);
        state.overlay_input(InputEvent::Text("steer".into()));
        let action = state.overlay_input(InputEvent::Enter);
        let TuiAction::Steer { submission, draft } = action else {
            panic!("expected steering action");
        };
        assert_eq!(submission.text, "unsent draft");
        assert_eq!(draft, "unsent draft");
        assert_eq!(state.composer(), "unsent draft");
    }

    #[test]
    fn the_agents_plan_is_one_entry_that_each_update_replaces() {
        let mut state = TuiState::new(PathBuf::from("workspace"), true);
        let run = RunId::new_v4();
        state.active_run_id = Some(run);
        let step = |title: &str, complete: bool, blocked: bool| argentum_domain::PlanStep {
            id: title.into(),
            title: title.into(),
            detail: if blocked {
                "needs a key".into()
            } else {
                String::new()
            },
            complete,
            blocked,
        };
        state.apply_event(AppEvent::PlanUpdated {
            run_id: run,
            steps: vec![step("Read", false, false), step("Fix", false, false)],
        });
        state.apply_event(AppEvent::PlanUpdated {
            run_id: run,
            steps: vec![
                step("Read", true, false),
                step("Fix", false, false),
                step("Ship", false, true),
            ],
        });
        let plans = state
            .timeline
            .iter()
            .filter(|entry| entry.state == PLAN_ENTRY_STATE)
            .collect::<Vec<_>>();
        assert_eq!(plans.len(), 1);
        assert_eq!(
            plans[0].text,
            "Plan\n  [x] Read\n  [>] Fix\n  [!] Ship (needs a key)"
        );
    }
}
