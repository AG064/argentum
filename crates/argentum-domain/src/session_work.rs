// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a session did and when: where older messages were summed up, what the
//! time of each run went to, and what each model request used.
//!
//! All of it is read from stored events. Nothing here is an estimate, and what
//! was not recorded is left out.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{context_summary::SummaryNarrative, RunId, SessionId, ToolTrace};

/// A place in a session where the model got a summary instead of the older
/// messages. The messages themselves stay.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionMark {
    /// The summary that was made here.
    pub id: Uuid,
    pub session_id: SessionId,
    /// The run that needed room, or nothing when the owner asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<RunId>,
    /// The run of the message that the owner wanted all before it summed up for. The place
    /// is in front of that message then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<RunId>,
    pub created_at: OffsetDateTime,
    /// Tokens the next request had before, and has now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_tokens: Option<u64>,
    pub summary: SummaryText,
    /// The messages it stands for, when those are not all that came before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<SummarizedPart>,
    /// The model reads this summary now, so taking it back changes something. It is worked
    /// out when a session is read and never stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub in_use: bool,
    /// The run of the last message that the model reads through this summary, worked out
    /// like `in_use`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<RunId>,
}

/// The messages in the middle or at the end of a session that one summary stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummarizedPart {
    /// The runs that its first and its last message started.
    pub first: RunId,
    pub last: RunId,
    pub messages: u32,
}

/// The message that starts the work on a plan. It stands in the session like any other.
pub const CARRY_OUT_PLAN: &str = "Carry out this plan.";

/// A session whose messages make a plan first.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatPlan {
    /// The run whose reply is a finished plan that nobody has acted on yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<RunId>,
}

/// What a summary says, without the names of its sources.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryText {
    pub objective: String,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub open: Vec<String>,
}

impl From<&SummaryNarrative> for SummaryText {
    fn from(narrative: &SummaryNarrative) -> Self {
        Self {
            objective: narrative.objective.clone(),
            decisions: narrative.decisions_constraints.clone(),
            done: narrative.observed_changes_verification.clone(),
            open: narrative.unresolved_work.clone(),
        }
    }
}

impl std::fmt::Debug for SummaryText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SummaryText(..)")
    }
}

impl std::fmt::Debug for CompactionMark {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CompactionMark")
            .field("id", &self.id)
            .field("before_tokens", &self.before_tokens)
            .field("after_tokens", &self.after_tokens)
            .finish_non_exhaustive()
    }
}

/// A file to put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum PutBack {
    /// To the state before this change and every later change to the same file.
    Change(crate::FileChangeId),
    /// To the state before a write that was cut off.
    Interrupted(crate::ChangeOperationId),
}

/// The recorded work of a session, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionWork {
    pub session_id: SessionId,
    pub runs: Vec<RunWork>,
    pub requests: Vec<RequestWork>,
    /// There is more before the first run here.
    pub truncated: bool,
}

/// One run and what its time went to. Times are milliseconds since it began.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunWork {
    pub run_id: RunId,
    pub began_at: OffsetDateTime,
    /// How long it took, or how long it was at its last record while it works.
    pub total_ms: u64,
    pub ended: bool,
    pub pieces: Vec<WorkPiece>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkPiece {
    pub what: WorkKind,
    pub from_ms: u64,
    pub to_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkKind {
    /// A model request, from sending it to its last word.
    Model,
    /// A request that summed up older messages.
    Summary,
    /// The run waited for the owner's answer.
    Waiting,
    Tool(ToolTrace),
}

/// What a model request was for that is not a part of a run's own work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SideWork {
    /// It summed up older messages.
    #[default]
    Summary,
    /// It gave the session its title.
    Title,
    /// It wrote or tried a workflow from the owner's corrections.
    Learning,
    /// It answered a question on the side.
    Aside,
    /// It wrote a recap.
    Recap,
    /// A helper sent it.
    Helper,
}

/// One model request that reported what it used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestWork {
    pub run_id: RunId,
    pub ended_at: OffsetDateTime,
    /// How long it took, where its start was recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    pub profile_id: String,
    pub model: String,
    /// What it was for, when it was not a part of the run's own work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<SideWork>,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    /// The part of the output that was reasoning.
    pub reasoning_tokens: u64,
}

/// Messages that were taken back, and can still return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakenBack {
    /// How many messages the owner had sent there.
    pub messages: u32,
    /// The run that stands in their place now. Nothing means the end of the chat.
    pub at: Option<RunId>,
}

/// The session that another one goes on from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Continues {
    pub session_id: SessionId,
    pub title: String,
}
