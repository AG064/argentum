// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Thinking of the Claude models: what a request asks for, and the signed blocks that go
//! back with the next step of the same answer.
//!
//! A model signs its thinking together with everything that came before it. Between two
//! steps Argentum may shorten old results or read new project rules, and then the blocks no
//! longer match. The requests ask the API to leave such blocks out, because without that
//! it refuses the whole request.
//! See <https://platform.claude.com/docs/en/build-with-claude/preserved-thinking>.

use super::*;
use argentum_domain::{
    claude::{claude_thinking, ClaudeThinking},
    ThinkingMode,
};

/// Lets a request say what happens to blocks that no longer match.
pub(super) const BINDING_BETA: &str = "thinking-binding-controls-2026-08-01";
/// Thinking blocks above this are not kept. The next step then goes without them.
const MAX_KEPT_BYTES: usize = 1024 * 1024;
/// The smallest budget the API takes.
const LEAST_BUDGET: u32 = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) struct WireThinking {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    budget_tokens: Option<u32>,
    /// Without this the newer models send their blocks back without any text.
    #[serde(skip_serializing_if = "Option::is_none")]
    display: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    block_binding: Option<BlockBinding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
struct BlockBinding {
    prefix_mismatch_behavior: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(super) struct OutputConfig {
    effort: &'static str,
}

/// What one request says about thinking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Asks {
    pub(super) thinking: Option<WireThinking>,
    pub(super) output_config: Option<OutputConfig>,
}

impl Asks {
    /// The model may think in this request, so the blocks of earlier steps belong in it.
    pub(super) fn thinks(&self) -> bool {
        self.thinking
            .is_some_and(|thinking| thinking.kind != "disabled")
    }
}

/// `keeps` says that the endpoint is known to take blocks back. `goes_on` says that this
/// request continues an answer whose first step has no thinking to send back.
pub(super) fn asks(
    model: &str,
    mode: ThinkingMode,
    output_limit: u32,
    keeps: bool,
    goes_on: bool,
) -> Asks {
    let Some(kind) = claude_thinking(model) else {
        return Asks::default();
    };
    match (kind, mode) {
        (ClaudeThinking::Budget | ClaudeThinking::Asked, ThinkingMode::Off) => Asks::default(),
        (ClaudeThinking::Budget, _) => {
            // The answer needs room too: thinking counts towards the same limit.
            let budget = budget(mode).min(output_limit / 2);
            if goes_on || budget < LEAST_BUDGET {
                return Asks::default();
            }
            Asks {
                thinking: Some(WireThinking {
                    kind: "enabled",
                    budget_tokens: Some(budget),
                    display: Some("summarized"),
                    block_binding: None,
                }),
                output_config: None,
            }
        }
        (ClaudeThinking::Stoppable, ThinkingMode::Off) => Asks {
            thinking: Some(WireThinking {
                kind: "disabled",
                budget_tokens: None,
                display: None,
                block_binding: None,
            }),
            output_config: None,
        },
        (ClaudeThinking::Asked | ClaudeThinking::Stoppable | ClaudeThinking::Always, _) => Asks {
            thinking: Some(WireThinking {
                kind: "adaptive",
                budget_tokens: None,
                display: Some("summarized"),
                block_binding: keeps.then_some(BlockBinding {
                    prefix_mismatch_behavior: "drop_block",
                }),
            }),
            output_config: Some(OutputConfig {
                effort: effort(mode),
            }),
        },
    }
}

/// A model that cannot stop gets the lowest effort for `Off`.
const fn effort(mode: ThinkingMode) -> &'static str {
    match mode {
        ThinkingMode::Off | ThinkingMode::Low => "low",
        ThinkingMode::Medium => "medium",
        ThinkingMode::High => "high",
        ThinkingMode::Max => "max",
    }
}

/// The API suggests no more than 32,000 for a reply that is streamed.
const fn budget(mode: ThinkingMode) -> u32 {
    match mode {
        ThinkingMode::Off => 0,
        ThinkingMode::Low => 2_048,
        ThinkingMode::Medium => 8_192,
        ThinkingMode::High => 16_384,
        ThinkingMode::Max => 32_000,
    }
}

/// One block of a reply, as it has to go back.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum KeptBlock {
    Thinking {
        thinking: String,
        signature: String,
    },
    Redacted {
        data: String,
    },
    Text(String),
    /// A tool call, by its ID.
    Call(String),
}

/// Only the kind. What a model thinks does not belong in a log.
impl std::fmt::Debug for KeptBlock {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Thinking { .. } => "Thinking",
            Self::Redacted { .. } => "Redacted",
            Self::Text(_) => "Text",
            Self::Call(_) => "Call",
        })
    }
}

/// The blocks of one reply that called tools, in their order. It lives as long as the
/// answer it belongs to and is never written to disk.
#[derive(Clone, PartialEq, Eq)]
pub struct ClaudeAssistantState {
    provider: uuid::Uuid,
    model: String,
    blocks: Vec<KeptBlock>,
    calls: Vec<ModelToolCall>,
    bytes: usize,
}

impl std::fmt::Debug for ClaudeAssistantState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ClaudeAssistantState")
            .field("model", &self.model)
            .field("blocks", &self.blocks.len())
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

impl ClaudeAssistantState {
    /// `None` when the reply has nothing to send back: no thinking, no calls, a block
    /// without a signature, or more than is kept.
    pub(super) fn new(
        provider: uuid::Uuid,
        model: &str,
        blocks: Vec<KeptBlock>,
        calls: &[ModelToolCall],
    ) -> Option<Self> {
        let mut bytes = 0_usize;
        let mut thought = false;
        for block in &blocks {
            bytes = bytes.saturating_add(match block {
                KeptBlock::Thinking { signature, .. } if signature.is_empty() => return None,
                KeptBlock::Thinking {
                    thinking,
                    signature,
                } => {
                    thought = true;
                    thinking.len() + signature.len()
                }
                KeptBlock::Redacted { data } => {
                    thought = true;
                    data.len()
                }
                // These are counted with the exchange.
                KeptBlock::Text(_) | KeptBlock::Call(_) => 0,
            });
        }
        (thought && !calls.is_empty() && bytes <= MAX_KEPT_BYTES).then(|| Self {
            provider,
            model: model.to_owned(),
            blocks,
            calls: calls.to_vec(),
            bytes,
        })
    }

    #[must_use]
    pub fn retained_bytes(&self) -> usize {
        self.bytes
    }

    /// Whether this is what `provider` itself got for exactly this text and these calls.
    fn belongs(&self, provider: uuid::Uuid, model: &str, exchange: &ModelToolExchange) -> bool {
        let text = self
            .blocks
            .iter()
            .filter_map(|block| match block {
                KeptBlock::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>();
        self.provider == provider
            && self.model == model
            && self.calls == exchange.calls
            && text == exchange.assistant_content
    }

    fn opens_with_thinking(&self) -> bool {
        matches!(
            self.blocks.first(),
            Some(KeptBlock::Thinking { .. } | KeptBlock::Redacted { .. })
        )
    }
}

/// The kept blocks of `exchange`, if `provider` may send them back.
pub(super) fn kept<'a>(
    exchange: &'a ModelToolExchange,
    provider: Option<uuid::Uuid>,
    model: &str,
) -> Option<&'a [KeptBlock]> {
    let state = exchange.claude_continuation.as_deref()?;
    state
        .belongs(provider?, model, exchange)
        .then_some(state.blocks.as_slice())
}

/// Whether the request continues an answer that did not begin with thinking. A model with
/// a budget must not be asked to think in the middle of such an answer.
pub(super) fn goes_on_without(
    exchanges: &[ModelToolExchange],
    provider: Option<uuid::Uuid>,
    model: &str,
) -> bool {
    exchanges.first().is_some_and(|first| {
        kept(first, provider, model).is_none()
            || !first
                .claude_continuation
                .as_deref()
                .is_some_and(ClaudeAssistantState::opens_with_thinking)
    })
}
