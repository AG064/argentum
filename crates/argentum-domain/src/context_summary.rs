// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Lossy derived context only. Source receipts remain the outcome authority.
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_SUMMARY_BYTES: usize = 8192;
pub const MAX_CHECKPOINT_BYTES: usize = 96 * 1024;
/// Sources one summary covers at the base history bounds. Up to this many, a
/// summary names each source itself and the names count against its bound.
pub const BASE_COVERAGE: usize = 96;
/// Sources one summary may name when a large context window scales the
/// history bounds. See [`crate::working_context::HistoryBounds`]. A session is
/// not limited by it: older names are carried forward as a count and digest,
/// see [`CarriedSources`].
pub const MAX_COVERAGE: usize = BASE_COVERAGE * 4;
pub const MAX_NARRATIVE_TEXT_BYTES: usize = 2048;
pub const MAX_NARRATIVE_ITEMS: usize = 24;

/// Bounded transport facts only. No provider text, reasoning or credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryTransportObservation {
    pub envelope_ms: u64,
    pub execution_budget_ms: u64,
    pub elapsed_ms: u64,
    pub first_event_ms: Option<u64>,
    #[serde(default)]
    pub transport_content_bytes: Option<u64>,
    #[serde(default)]
    pub retained_content_bytes: Option<u64>,
    pub terminal_event_seen: bool,
    pub valid_usage_observed: bool,
    pub usage_invalid: bool,
    pub primary_stop: String,
    pub cancellation_source: String,
    pub worker_result: String,
    pub drain_result: String,
    pub worker_settled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompactionStatus {
    Success,
    NoOp,
    Failed,
    Deactivated,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactionResult {
    pub status: CompactionStatus,
    pub reason: String,
    pub checkpoint_id: Option<Uuid>,
    pub source_references: Vec<String>,
    pub before: Option<crate::context_budget::RequestAccounting>,
    pub after: Option<crate::context_budget::RequestAccounting>,
    pub summarizer_accounting: Option<crate::context_budget::RequestAccounting>,
    /// None means unknown, not zero. This usage belongs only to summarization.
    pub observed_usage: Option<crate::goal_accounting::ObservedUsage>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryNarrative {
    pub objective: String,
    pub decisions_constraints: Vec<String>,
    pub observed_changes_verification: Vec<String>,
    pub unresolved_work: Vec<String>,
    pub source_references: Vec<String>,
}

impl SummaryNarrative {
    pub fn validate(&self, expected_sources: &[SourceCoverage]) -> Result<(), &'static str> {
        let text_groups = [
            &self.decisions_constraints,
            &self.observed_changes_verification,
            &self.unresolved_work,
        ];
        if self.objective.is_empty()
            || self.objective.len() > MAX_NARRATIVE_TEXT_BYTES
            || self.objective.contains('\0')
        {
            return Err("summary format, length or source references are invalid: objective bound");
        }
        if text_groups.iter().any(|group| {
            group.len() > MAX_NARRATIVE_ITEMS
                || group.iter().any(|text| {
                    text.is_empty() || text.len() > MAX_NARRATIVE_TEXT_BYTES || text.contains('\0')
                })
        }) {
            return Err(
                "summary format, length or source references are invalid: narrative item bound",
            );
        }
        if self.source_references.len() != expected_sources.len() {
            return Err(
                "summary format, length or source references are invalid: source reference count",
            );
        }
        if self
            .source_references
            .iter()
            .zip(expected_sources)
            .any(|(reference, source)| reference != &source.identity)
        {
            return Err("summary format, length or source references are invalid: source reference identity or order");
        }
        // The host fills in the names of a large coverage, so they do not take
        // the room of the text the model wrote.
        let host_names = if expected_sources.len() > BASE_COVERAGE {
            serde_json::to_vec(&self.source_references)
                .map_err(|_| "summary serialization failed")?
                .len()
        } else {
            0
        };
        if serde_json::to_vec(self)
            .map_err(|_| "summary serialization failed")?
            .len()
            .saturating_sub(host_names)
            > MAX_SUMMARY_BYTES
        {
            return Err(
                "summary format, length or source references are invalid: canonical byte bound",
            );
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceCoverage {
    pub identity: String,
    /// Digest of the permitted reconstructed source, including historical anchors.
    pub projection_sha256: String,
}

/// Sources an earlier summary covered, whose text lives on only in the summary
/// that replaced it. Their names are kept as a count and a digest, so a session
/// can be compacted again and again without the checkpoint growing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarriedSources {
    /// Stored sources of the session before the first one named.
    pub count: u64,
    /// A digest over the names carried so far.
    pub chain_sha256: String,
    /// The context access rules the carried text was read under. When they
    /// change, the summary no longer applies.
    pub access_sha256: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SummaryCheckpoint {
    pub version: u16,
    pub id: Uuid,
    pub project_id: Uuid,
    pub session_id: Uuid,
    pub budget_revision: Uuid,
    pub input_binding_sha256: String,
    /// Sources rolled into this summary by an earlier one. Version 2 only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<CarriedSources>,
    pub sources: Vec<SourceCoverage>,
    pub narrative: SummaryNarrative,
    /// Generated by the host from already validated source projections, not by
    /// the summarizer. Contains no original read content or process output. When
    /// they do not all fit, only the newest are kept.
    pub evidence_anchors: Vec<serde_json::Value>,
}

impl SummaryCheckpoint {
    pub fn validate(&self) -> Result<(), &'static str> {
        let digest =
            |text: &str| text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit());
        let source_id = |text: &str| {
            let mut parts: Vec<_> = text.split(':').collect();
            // A source a fork inherited names its session first.
            if parts.len() == 4 {
                if parts[0].parse::<Uuid>().map_or(true, |id| id.is_nil()) {
                    return false;
                }
                parts.remove(0);
            }
            parts.len() == 3
                && parts[0].parse::<Uuid>().is_ok_and(|id| !id.is_nil())
                && parts[1]
                    .parse::<u32>()
                    .is_ok_and(|ordinal| ordinal < crate::working_context::MAX_RUN_GROUPS)
                && matches!(parts[2], "group" | "user" | "assistant" | "part")
        };
        let mut identities = BTreeSet::new();
        let carried_is_valid = match &self.carried {
            None => self.version == 1,
            Some(carried) => {
                self.version == 2
                    && carried.count > 0
                    && digest(&carried.chain_sha256)
                    && digest(&carried.access_sha256)
            }
        };
        if !carried_is_valid
            || self.id.is_nil()
            || self.project_id.is_nil()
            || self.session_id.is_nil()
            || self.budget_revision.is_nil()
            || !digest(&self.input_binding_sha256)
            || self.sources.is_empty()
            || self.sources.len() > MAX_COVERAGE
            || self.evidence_anchors.len() > MAX_COVERAGE
            || self.sources.iter().any(|source| {
                source.identity.len() > 128
                    || !source_id(&source.identity)
                    || !digest(&source.projection_sha256)
                    || !identities.insert(&source.identity)
            })
            || serde_json::to_vec(self)
                .map_err(|_| "checkpoint serialization failed")?
                .len()
                > MAX_CHECKPOINT_BYTES
        {
            return Err("invalid summary checkpoint or conflicting source coverage");
        }
        self.narrative.validate(&self.sources)
    }
}

impl std::fmt::Debug for SummaryCheckpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SummaryCheckpoint")
            .field("id", &self.id)
            .field("session_id", &self.session_id)
            .field("sources", &self.sources.len())
            .finish()
    }
}
