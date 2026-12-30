// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use argentum_domain::{ProviderKind, ProviderProfile, ProviderStatus};
use argentum_platform::{AuthorityDependentService, PlatformError};
use argentum_security::SecretValue;
mod chatgpt;
pub mod chatgpt_auth;
mod chatgpt_identity;
mod chatgpt_vault;
mod custom_usage;
mod go_usage;
mod usage_route;
use async_trait::async_trait;
use bytes::Bytes;
pub use chatgpt::ChatGptAssistantState;
use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_ENCODING, CONTENT_TYPE, RETRY_AFTER};
use reqwest_eventsource::Event;
use serde::{Deserialize, Serialize};
use sse::EventStream;
use thiserror::Error;
use tokio::sync::mpsc;
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;
use url::Url;

mod android_local;
mod anthropic;
pub use anthropic::{AnthropicProvider, ClaudeAssistantState};
mod capabilities;
pub use capabilities::{
    CapabilitySupport, ProviderCapabilities, ProviderCapabilityIdentity,
    ProviderCapabilityResolution,
};
mod local_backend;
pub mod rate_limits;
pub use local_backend::{
    AndroidForegroundStop, AndroidLlamaCppBackend, LlamaCppSidecarBackend, LocalBackendLease,
    LocalBackendStatus, LocalInferenceBackend,
};
mod local_presets;
pub use local_presets::{
    default_preset_for_memory, hardware_default_preset, sampler_defaults_for_model,
    sampler_family_for_model, FlashAttention, KvCacheType, LocalModelSettings, LocalPreset,
    LocalRuntimeTuning, PresetSpec, SamplerFamily, SamplerValues, LOCAL_MODEL_SETTING_KEYS,
    LOCAL_PRESETS,
};
mod local_fit;
pub use local_fit::{
    estimated_kv_cache_bytes, launcher_context_tokens, launcher_fit_target_mib, local_model_fit,
    LocalModelFit, LocalModelFitEstimate, MemoryFacts,
};
mod listed_inputs;
mod local_models;
mod local_speed;
pub use local_speed::{LocalSpeedMeasurement, SPEED_OUTPUT_TOKENS, SPEED_PROMPT};
mod minimax_continuation;
pub use minimax_continuation::{ContinuationScope, MinimaxAssistantState};
mod request_compression;
mod sidecar_protocol;
mod sse;
pub use sidecar_protocol::{
    parse_sidecar_context, sidecar_context_for_limit, SIDECAR_CONTEXT_TOKENS,
    SIDECAR_CONTEXT_VARIANTS,
};
mod local_runtime;
mod runtime_bundles;

pub use android_local::AndroidLlamaCppProvider;
#[cfg(test)]
mod tls_contract_tests;
mod token_count;
mod tool_contract;
mod usage_accounting;
pub use local_models::{
    android_local_model_offers, download_local_model, local_model_adapters,
    local_model_adapters_path, local_model_offers, LocalLlamaCppProvider, LocalModelAdapter,
    LocalModelComponentKind, LocalModelOffer, LOCAL_MODEL_ADAPTERS_SUFFIX,
};
#[cfg(feature = "test-support")]
pub use local_runtime::{
    local_runtime_recording_test_fixture, local_runtime_test_fixture, LocalRuntimeTestControl,
};
pub use local_runtime::{
    LocalRuntimeAuxiliaryFile, LocalRuntimeClient, LocalRuntimeConfig, LocalRuntimeLaunchApproval,
    LocalRuntimeLaunchPlan, LocalRuntimeModule, PreparedLocalRuntime, SidecarLease,
};
pub use runtime_bundles::{
    install_local_runtime, local_runtime_bundle_path, local_runtime_offers,
    runtime_bundle_is_valid, LocalRuntimeOffer,
};
pub use tool_contract::ModelToolContract;

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("context_budget_invalid: {0}")]
    ContextBudgetInvalid(&'static str),
    #[error("context_accounting_unsupported: {0}")]
    ContextAccountingUnsupported(&'static str),
    #[error("provider request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("provider endpoint is invalid: {0}")]
    Endpoint(#[from] url::ParseError),
    #[error("provider returned an invalid response: {0}")]
    InvalidResponse(String),
    #[error("{0}")]
    ResponseTruncated(Box<ResponseTruncation>),
    #[error("local model request is invalid: {0}")]
    InvalidRequest(&'static str),
    #[error("provider returned an error: {0}")]
    Api(String),
    #[error("provider returned HTTP {status}{safe_detail}")]
    ApiHttpStatus { status: u16, safe_detail: String },
    #[error("provider connection failed before dispatch")]
    PreDispatchConnection,
    #[error("provider returned retryable HTTP {status}{safe_detail}")]
    TransientHttpStatus {
        status: u16,
        retry_after_ms: Option<u64>,
        safe_detail: String,
    },
    #[error("provider stream could not be created")]
    StreamSetup,
    #[error("provider stream failed")]
    Stream,
    #[error("provider stream consumer closed")]
    ConsumerClosed,
    #[error("provider request was cancelled")]
    RequestCancelled,
    #[error("prepared provider request does not match the selected provider binding")]
    PreparedRequestBindingMismatch,
    #[error("provider connectivity probe is not supported for {provider}")]
    ProbeUnsupported { provider: &'static str },
    #[error("provider probe returned HTTP {status}")]
    ProbeHttpStatus { status: u16 },
    #[error("provider probe timed out after {timeout_ms} ms")]
    ProbeTimeout { timeout_ms: u64 },
    #[error("provider probe response exceeded {limit_bytes} bytes")]
    ProbeResponseTooLarge { limit_bytes: usize },
    #[error("provider probe endpoint is unsafe: {reason}")]
    UnsafeProbeEndpoint { reason: &'static str },
    #[error("provider is not configured: {provider_id}")]
    ProviderNotConfigured { provider_id: String },
    #[error("provider profile {field} is invalid: {reason}")]
    InvalidProfile {
        field: &'static str,
        reason: &'static str,
    },
    #[error("provider credentials are required for {provider_id}")]
    CredentialsRequired { provider_id: String },
    /// A ChatGPT plan sign-in exists but cannot be used. `reason` is fixed
    /// text that says what to do and never holds a token.
    #[error("ChatGPT sign-in needs attention: {reason}")]
    ChatGptSignIn { reason: &'static str },
    #[error("hosted provider endpoint is not approved for {provider_id}")]
    UnsafeHostedEndpoint { provider_id: String },
    #[error("provider kind is not usable for {provider_id}")]
    UnsupportedProviderKind { provider_id: String },
    #[error("local llama.cpp runtime is unavailable: {reason}")]
    LocalRuntimeUnavailable { reason: &'static str },
    #[error("local llama.cpp model could not be loaded")]
    LocalModelLoadFailed,
    #[error("local llama.cpp does not support {capability}")]
    LocalCapabilityUnsupported { capability: &'static str },
    #[error("local model download failed")]
    LocalModelDownloadFailed,
    #[error("local model download exceeded its {timeout_ms}ms deadline")]
    LocalModelDownloadDeadline { timeout_ms: u64 },
    #[error("local model download exceeded its size limit of {limit_bytes} bytes")]
    LocalModelDownloadTooLarge { limit_bytes: u64 },
    #[error("local model download failed its integrity check")]
    LocalModelIntegrityMismatch,
    #[error("local model download destination is invalid")]
    LocalModelDownloadDestinationInvalid,
    #[error("local runtime download failed")]
    LocalRuntimeDownloadFailed,
    #[error("local runtime download exceeded its {timeout_ms}ms deadline")]
    LocalRuntimeDownloadDeadline { timeout_ms: u64 },
    #[error("local runtime download exceeded its size limit of {limit_bytes} bytes")]
    LocalRuntimeDownloadTooLarge { limit_bytes: u64 },
    #[error("local runtime bundle failed its integrity check")]
    LocalRuntimeIntegrityMismatch,
    #[error("local runtime bundle or destination is invalid")]
    LocalRuntimeBundleInvalid,
    #[error("the local model add-on is not installed")]
    LocalRuntimeNotInstalled,
    #[error("local runtime model selection is invalid")]
    LocalRuntimeModelInvalid,
    #[error("local runtime launch requires exact local-user approval")]
    LocalRuntimeApprovalRequired,
    #[error("local runtime launch approval was denied")]
    LocalRuntimeApprovalDenied,
    #[error("local runtime launch approval is stale")]
    LocalRuntimeApprovalStale,
    #[error("local runtime launch was cancelled")]
    LocalRuntimeCancelled,
    #[error("local runtime launch failed during {stage}")]
    LocalRuntimeLaunchFailed { stage: &'static str },
    #[error("local model file {file} cannot be used: {reason}")]
    LocalRuntimeFileRejected { file: String, reason: String },
    #[error("local runtime could not start ({stage}): {detail}")]
    LocalRuntimeStartFailed { stage: &'static str, detail: String },
    #[error("local runtime lifecycle operation failed")]
    LocalRuntimeLifecycleFailed,
    #[error("the local model is not running, or it was started for another model or context size; start it again")]
    LocalRuntimeLeaseStale,
    #[error("local inference backend is being reconfigured")]
    LocalBackendBusy,
    #[error("coding_capability_unavailable: {reason}")]
    CodingCapabilityUnavailable { reason: &'static str },
}

/// What the provider and the request budget show about a reply that stopped
/// early. A value the provider did not supply stays `None` and is shown as
/// unavailable, never estimated.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResponseTruncation {
    /// The finish or stop reason the provider supplied, such as `length`.
    pub finish_reason: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// The total context limit Argentum applied to the request.
    pub context_limit_tokens: Option<u64>,
    pub requested_output_tokens: Option<u32>,
    pub maximum_output_tokens: Option<u32>,
    /// Reasoning tokens the provider counted within the output tokens.
    pub reasoning_tokens: Option<u64>,
}

/// The limit that stopped a truncated reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TruncationCause {
    /// Reasoning counted for the whole output limit, so no visible text was
    /// left. Raising the output limit is the remedy.
    ReasoningOnly,
    OutputLimit,
    ContextWindow,
    Unknown,
}

impl ResponseTruncation {
    /// Names the limit only when the provider's reason or the token counts
    /// show it. Otherwise the cause is unknown.
    pub fn cause(&self) -> TruncationCause {
        match self.finish_reason.as_deref() {
            Some("max_tokens" | "max_output_tokens") => return TruncationCause::OutputLimit,
            Some("model_context_window_exceeded" | "context_length_exceeded") => {
                return TruncationCause::ContextWindow;
            }
            _ => {}
        }
        if let (Some(output), Some(reasoning)) = (self.output_tokens, self.reasoning_tokens) {
            let stopped_by_output = matches!(
                self.finish_reason.as_deref(),
                None | Some("length" | "max_tokens" | "max_output_tokens")
            );
            if stopped_by_output && output > 0 && reasoning >= output {
                return TruncationCause::ReasoningOnly;
            }
        }
        if let (Some(output), Some(requested)) = (self.output_tokens, self.requested_output_tokens)
        {
            if output >= u64::from(requested) {
                return TruncationCause::OutputLimit;
            }
        }
        if let (Some(input), Some(output), Some(limit)) = (
            self.input_tokens,
            self.output_tokens,
            self.context_limit_tokens,
        ) {
            if input.saturating_add(output) >= limit {
                return TruncationCause::ContextWindow;
            }
        }
        TruncationCause::Unknown
    }
}

impl std::fmt::Display for ResponseTruncation {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fn shown<T: std::fmt::Display>(value: Option<T>) -> String {
            value.map_or_else(|| "unavailable".to_owned(), |value| value.to_string())
        }
        let finish = shown(self.finish_reason.as_deref());
        let input = shown(self.input_tokens);
        let output = shown(self.output_tokens);
        let context = shown(self.context_limit_tokens);
        let requested = shown(self.requested_output_tokens);
        let maximum = shown(self.maximum_output_tokens);
        match self.cause() {
            TruncationCause::ReasoningOnly => write!(
                formatter,
                "response truncated: reasoning used the whole output limit. Reasoning tokens {} used all {output} output tokens of the requested output limit {requested} (maximum output limit {maximum}), so no visible text was written. Raise the output limit to let the reply follow the reasoning. Provider finish reason {finish}; input tokens {input}. Partial tool calls were not executed",
                shown(self.reasoning_tokens)
            ),
            TruncationCause::OutputLimit => write!(
                formatter,
                "response truncated: the output limit was reached. Output tokens {output} of requested output limit {requested} (maximum output limit {maximum}); input tokens {input}; provider finish reason {finish}. Raise the output limit to allow a longer reply. Partial tool calls were not executed"
            ),
            TruncationCause::ContextWindow => write!(
                formatter,
                "response truncated: the context window was reached. Input tokens {input} and output tokens {output} reached the context limit {context}; requested output limit {requested}; provider finish reason {finish}. Shorten the prompt or history, or raise the context limit. Partial tool calls were not executed"
            ),
            TruncationCause::Unknown => write!(
                formatter,
                "response truncated: cause unknown. The provider did not supply enough to tell the output limit from the context window. Provider finish reason {finish}; input tokens {input}; output tokens {output}; context limit {context}; requested output limit {requested}; maximum output limit {maximum}. Partial tool calls were not executed"
            ),
        }
    }
}

impl ProviderError {
    /// Adds the budget limits Argentum applied to the request. Other errors
    /// are returned unchanged.
    pub fn with_budget_limits(
        self,
        requested_output_tokens: u32,
        maximum_output_tokens: u32,
        context_limit_tokens: u64,
    ) -> Self {
        match self {
            Self::ResponseTruncated(mut report) => {
                report.requested_output_tokens = Some(requested_output_tokens);
                report.maximum_output_tokens = Some(maximum_output_tokens);
                report.context_limit_tokens = Some(context_limit_tokens);
                Self::ResponseTruncated(report)
            }
            other => other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderRetryClass {
    PreDispatchConnection,
    TransientHttpStatus {
        status: u16,
        retry_after_ms: Option<u64>,
    },
}

impl ProviderError {
    pub fn retry_class(&self) -> Option<ProviderRetryClass> {
        match self {
            Self::PreDispatchConnection => Some(ProviderRetryClass::PreDispatchConnection),
            Self::TransientHttpStatus {
                status,
                retry_after_ms,
                ..
            } => Some(ProviderRetryClass::TransientHttpStatus {
                status: *status,
                retry_after_ms: *retry_after_ms,
            }),
            _ => None,
        }
    }
}

impl From<reqwest_eventsource::Error> for ProviderError {
    fn from(_error: reqwest_eventsource::Error) -> Self {
        Self::Stream
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelRequest {
    #[serde(skip)]
    pub continuation_scope: Option<ContinuationScope>,
    /// A response constraint only. It enables no tool or execution authority.
    #[serde(skip_serializing_if = "tool_requirement_absent")]
    pub require_tool_call: bool,
    pub output_limit: u32,
    pub model: String,
    pub system: Option<String>,
    pub history: Vec<ModelMessage>,
    pub prompt: String,
    /// Pictures the owner attached to this prompt, sent with it on routes
    /// that have an image representation. Transient: never saved in history.
    #[serde(skip)]
    pub prompt_images: Vec<ModelImage>,
    pub tools: Vec<ModelToolDefinition>,
    pub tool_exchanges: Vec<ModelToolExchange>,
    /// Asks for an answer without thinking, on providers that have a switch
    /// for it, whatever the owner's thinking mode is. Host work such as a
    /// compaction summary sets it, so thinking cannot use up its output limit.
    #[serde(skip_serializing_if = "tool_requirement_absent")]
    pub disable_thinking: bool,
}

fn tool_requirement_absent(value: &bool) -> bool {
    !value
}

/// One logical request prepared under an exact provider and budget binding.
///
/// Construction is controlled by the provider registry. This value contains
/// no credential, permission, reservation, or authority to dispatch.
pub struct PreparedProviderRequest {
    request: ModelRequest,
    accounting: argentum_domain::context_budget::RequestAccounting,
    transport: PreparedTransport,
}

enum PreparedTransport {
    Raw,
    Compatible(PreparedCompatibleRequest),
    Responses(PreparedCompatibleRequest),
    Messages(PreparedCompatibleRequest),
}

struct PreparedCompatibleRequest {
    provider_binding: uuid::Uuid,
    profile_id: String,
    endpoint: String,
    model: String,
    output_limit: u32,
    budget_revision: uuid::Uuid,
    body: Bytes,
}

impl std::fmt::Debug for PreparedProviderRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (transport, body_bytes) = match &self.transport {
            PreparedTransport::Raw => ("raw", None),
            PreparedTransport::Compatible(prepared) => {
                ("compatible_http", Some(prepared.body.len()))
            }
            PreparedTransport::Responses(prepared) => ("responses_http", Some(prepared.body.len())),
            PreparedTransport::Messages(prepared) => ("messages_http", Some(prepared.body.len())),
        };
        formatter
            .debug_struct("PreparedProviderRequest")
            .field("profile_id", &self.accounting.profile_id)
            .field("model", &self.accounting.model)
            .field("budget_revision", &self.accounting.budget_revision)
            .field("transport", &transport)
            .field("body_bytes", &body_bytes)
            .finish_non_exhaustive()
    }
}

impl PreparedProviderRequest {
    fn raw(
        request: ModelRequest,
        accounting: argentum_domain::context_budget::RequestAccounting,
    ) -> Self {
        Self {
            request,
            accounting,
            transport: PreparedTransport::Raw,
        }
    }

    pub fn request(&self) -> &ModelRequest {
        &self.request
    }

    pub fn accounting(&self) -> &argentum_domain::context_budget::RequestAccounting {
        &self.accounting
    }

    pub fn with_profile_catalog_context(
        mut self,
        limit: Option<u64>,
        source: Option<argentum_domain::ProviderCatalogSource>,
    ) -> Self {
        self.accounting.profile_catalog_context_limit = limit;
        self.accounting.profile_catalog_source = source;
        self
    }

    #[cfg(feature = "test-support")]
    pub fn encoded_body_for_test(&self) -> Option<&[u8]> {
        match &self.transport {
            PreparedTransport::Raw => None,
            PreparedTransport::Compatible(prepared) => Some(&prepared.body),
            PreparedTransport::Responses(prepared) => Some(&prepared.body),
            PreparedTransport::Messages(prepared) => Some(&prepared.body),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ModelMessageRole {
    User,
    Assistant,
}

// The owner's thinking mode. One process serves one owner, and the wire builder and
// its accounting must read the same value.
static THINKING_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Sets the thinking mode every provider with effort levels reads when it
/// builds a request.
pub fn set_thinking_mode(mode: argentum_domain::ThinkingMode) {
    let value = match mode {
        argentum_domain::ThinkingMode::Off => 0,
        argentum_domain::ThinkingMode::High => 1,
        argentum_domain::ThinkingMode::Max => 2,
        argentum_domain::ThinkingMode::Low => 3,
        argentum_domain::ThinkingMode::Medium => 4,
    };
    THINKING_MODE.store(value, std::sync::atomic::Ordering::Relaxed);
}

fn thinking_mode() -> argentum_domain::ThinkingMode {
    match THINKING_MODE.load(std::sync::atomic::Ordering::Relaxed) {
        1 => argentum_domain::ThinkingMode::High,
        2 => argentum_domain::ThinkingMode::Max,
        3 => argentum_domain::ThinkingMode::Low,
        4 => argentum_domain::ThinkingMode::Medium,
        _ => argentum_domain::ThinkingMode::Off,
    }
}

/// The `reasoning_effort` value DeepSeek takes for a mode: `low`, `high` or `max`.
/// DeepSeek has no medium level, so Medium sends `high`.
/// Off sends `thinking: {"type": "disabled"}` and no effort.
/// See <https://api-docs.deepseek.com/api/create-chat-completion>.
fn deepseek_reasoning_effort() -> Option<&'static str> {
    match thinking_mode() {
        argentum_domain::ThinkingMode::Off => None,
        argentum_domain::ThinkingMode::Low => Some("low"),
        argentum_domain::ThinkingMode::Medium | argentum_domain::ThinkingMode::High => Some("high"),
        argentum_domain::ThinkingMode::Max => Some("max"),
    }
}

/// The effort word OpenAI takes for a mode, in Chat Completions'
/// `reasoning_effort` and in the Responses API's `reasoning.effort`. Off is
/// `none`. See <https://developers.openai.com/api/reference/resources/chat>.
const fn openai_effort(mode: argentum_domain::ThinkingMode) -> &'static str {
    match mode {
        argentum_domain::ThinkingMode::Off => "none",
        argentum_domain::ThinkingMode::Low => "low",
        argentum_domain::ThinkingMode::Medium => "medium",
        argentum_domain::ThinkingMode::High => "high",
        argentum_domain::ThinkingMode::Max => "max",
    }
}

/// The effort word a generic OpenAI-compatible route takes for a mode. Those
/// routes are only known to take `low`, `medium` and `high`, so Max sends `high`.
/// Off sends nothing.
const fn generic_effort(mode: argentum_domain::ThinkingMode) -> Option<&'static str> {
    use argentum_domain::ThinkingMode;
    match mode {
        ThinkingMode::Off => None,
        ThinkingMode::Low => Some("low"),
        ThinkingMode::Medium => Some("medium"),
        ThinkingMode::High | ThinkingMode::Max => Some("high"),
    }
}

/// Models whose provider's list says they do not reason, for the rest of the
/// process. Keyed by the route's endpoint and the model ID. Filled only from
/// a list that names `supported_parameters` without `reasoning` (OpenRouter).
static LISTED_WITHOUT_REASONING: std::sync::Mutex<std::collections::BTreeSet<(String, String)>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Models a route refused for `reasoning_effort` with a 400 that named the
/// field. In-memory only, for the rest of the process. Never persisted.
static REFUSED_REASONING_EFFORT: std::sync::Mutex<std::collections::BTreeSet<(String, String)>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// A bound on each memory set, so a long-running process cannot grow them
/// without limit.
const MAX_REASONING_MEMORY_ENTRIES: usize = 1_024;

fn reasoning_memory_key(endpoint: &Url, model: &str) -> (String, String) {
    (endpoint.as_str().to_owned(), model.to_owned())
}

fn remember_reasoning_memory(
    memory: &std::sync::Mutex<std::collections::BTreeSet<(String, String)>>,
    endpoint: &Url,
    model: &str,
) {
    let mut memory = memory
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if memory.len() < MAX_REASONING_MEMORY_ENTRIES {
        memory.insert(reasoning_memory_key(endpoint, model));
    }
}

/// Whether the model's list or an earlier refusal says it does not reason, so
/// no effort field is sent to it.
fn reasoning_is_refused(endpoint: &Url, model: &str) -> bool {
    let key = reasoning_memory_key(endpoint, model);
    let listed = LISTED_WITHOUT_REASONING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(&key);
    listed
        || REFUSED_REASONING_EFFORT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&key)
}

/// The `reasoning_effort` an OpenAI-compatible chat request sends for a mode.
///
/// DeepSeek, MiniMax and OpenRouter have their own fields, set by their own
/// builders, so they get nothing here. OpenAI's models with documented levels
/// keep their table, where Off is `none`. `generic` is true for a plain
/// OpenAI-compatible route; there, a model is sent the field unless its list or
/// an earlier refusal says it does not reason. Off sends nothing.
fn chat_reasoning_effort_for(
    endpoint: &Url,
    model: &str,
    mode: argentum_domain::ThinkingMode,
    generic: bool,
) -> Option<&'static str> {
    if is_deepseek_route(endpoint, model)
        || is_minimax_continuation_origin(endpoint)
        || is_openrouter_route(endpoint)
    {
        return None;
    }
    if is_openai_route(endpoint)
        && !argentum_domain::known_thinking_levels(endpoint.as_str(), model).is_empty()
    {
        return Some(openai_effort(mode));
    }
    if !generic || reasoning_is_refused(endpoint, model) {
        return None;
    }
    generic_effort(mode)
}

/// The `reasoning_effort` for the owner's thinking mode, or for no thinking when
/// `disable_thinking` is set (such as a compaction summary).
fn chat_reasoning_effort(
    endpoint: &Url,
    model: &str,
    disable_thinking: bool,
    generic: bool,
) -> Option<&'static str> {
    chat_reasoning_effort_for(
        endpoint,
        model,
        if disable_thinking {
            argentum_domain::ThinkingMode::Off
        } else {
            thinking_mode()
        },
        generic,
    )
}

/// The `reasoning` field for a request on OpenRouter, or `None` on any other
/// route. Off sends nothing, so the model keeps its own default. A request that
/// asks for no thinking, such as a compaction summary, sends effort `none`. A
/// model its list says does not reason gets nothing.
fn openrouter_reasoning(
    endpoint: &Url,
    model: &str,
    disable_thinking: bool,
) -> Option<OpenRouterReasoning> {
    if !is_openrouter_route(endpoint) || reasoning_is_refused(endpoint, model) {
        return None;
    }
    openrouter_reasoning_for(if disable_thinking {
        None
    } else {
        Some(thinking_mode())
    })
}

/// Sets the reasoning fields of a chat request body, from the owner's mode and
/// what the route and model are known to accept. A field the builder already
/// set (DeepSeek's effort) is kept, unless the model refused the field earlier.
fn apply_chat_reasoning(
    body: &mut ChatCompletionRequest,
    endpoint: &Url,
    model: &str,
    disable_thinking: bool,
    generic: bool,
) {
    body.reasoning = openrouter_reasoning(endpoint, model, disable_thinking);
    if reasoning_is_refused(endpoint, model) {
        body.reasoning_effort = None;
        return;
    }
    body.reasoning_effort = body.reasoning_effort.or(chat_reasoning_effort(
        endpoint,
        model,
        disable_thinking,
        generic,
    ));
}

fn openrouter_reasoning_for(
    mode: Option<argentum_domain::ThinkingMode>,
) -> Option<OpenRouterReasoning> {
    use argentum_domain::ThinkingMode;
    let effort = match mode {
        None => "none",
        Some(ThinkingMode::Off) => return None,
        Some(ThinkingMode::Low) => "low",
        Some(ThinkingMode::Medium) => "medium",
        Some(ThinkingMode::High) => "high",
        Some(ThinkingMode::Max) => "max",
    };
    Some(OpenRouterReasoning { effort })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelMessage {
    pub role: ModelMessageRole,
    pub content: String,
    /// A complete historical protocol group. Never executable or authoritative.
    pub tool_exchange: Option<ModelToolExchange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelToolResult {
    /// Transient broker-validated image data, never reconstructed from history.
    #[serde(skip)]
    pub images: Vec<ModelImage>,
    pub call_id: String,
    pub content: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ModelImage {
    data_url: String,
    media_type: &'static str,
    /// What the model needs to look at it, estimated from its size.
    tokens: u64,
    pub sha256: String,
    pub origin: String,
    extension_binding: Option<ExtensionImageBinding>,
}
#[derive(Clone, PartialEq, Eq)]
pub struct ExtensionImageBinding {
    pub namespace: String,
    pub revision: uuid::Uuid,
    pub run_id: uuid::Uuid,
    pub context_id: uuid::Uuid,
}
/// Largest picture the owner can attach to one message.
pub const MAX_ATTACHED_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Most pictures on one message.
pub const MAX_ATTACHED_IMAGES: usize = argentum_domain::attachments::MAX_PICTURES;

/// Media type and dimensions from a PNG or JPEG header, without decoding.
fn attached_image_header(bytes: &[u8]) -> Option<(&'static str, u32, u32)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
        let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
        return Some(("image/png", width, height));
    }
    if !(bytes.starts_with(&[0xff, 0xd8]) && bytes.ends_with(&[0xff, 0xd9])) {
        return None;
    }
    // Walk the JPEG segments to the first start-of-frame marker.
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xff {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xff {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        if length < 2 {
            return None;
        }
        let start_of_frame = matches!(marker, 0xc0..=0xcf) && !matches!(marker, 0xc4 | 0xc8 | 0xcc);
        if start_of_frame {
            if at + 9 > bytes.len() {
                return None;
            }
            let height = u32::from(u16::from_be_bytes([bytes[at + 5], bytes[at + 6]]));
            let width = u32::from(u16::from_be_bytes([bytes[at + 7], bytes[at + 8]]));
            return Some(("image/jpeg", width, height));
        }
        at += 2 + length;
    }
    None
}

impl std::fmt::Debug for ModelImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelImage")
            .field("bytes", &self.data_url.len())
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}
impl ModelImage {
    pub fn from_png(
        bytes: &[u8],
        expected_sha256: &str,
        origin: String,
    ) -> Result<Self, ProviderError> {
        if bytes.len() > 128 * 1024
            || bytes.len() < 24
            || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || &bytes[12..16] != b"IHDR"
        {
            return Err(ProviderError::InvalidRequest("image must be a bounded PNG"));
        }
        let width = u32::from_be_bytes(bytes[16..20].try_into().expect("checked PNG header"));
        let height = u32::from_be_bytes(bytes[20..24].try_into().expect("checked PNG header"));
        if width == 0 || height == 0 || width > 1200 || height > 800 {
            return Err(ProviderError::InvalidRequest(
                "PNG viewport exceeds admitted dimensions",
            ));
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_limits(png::Limits {
            bytes: 4 * 1024 * 1024,
        });
        let mut reader = decoder
            .read_info()
            .map_err(|_| ProviderError::InvalidRequest("PNG header or CRC is invalid"))?;
        if reader.info().bit_depth != png::BitDepth::Eight
            || reader.info().animation_control.is_some()
        {
            return Err(ProviderError::InvalidRequest(
                "only static 8-bit screenshot PNG is supported",
            ));
        }
        let size = reader
            .output_buffer_size()
            .filter(|size| *size <= 4 * 1024 * 1024)
            .ok_or(ProviderError::InvalidRequest(
                "PNG decoded size exceeds limit",
            ))?;
        reader
            .next_frame(&mut vec![0; size])
            .map_err(|_| ProviderError::InvalidRequest("PNG pixels or CRC are invalid"))?;
        reader
            .finish()
            .map_err(|_| ProviderError::InvalidRequest("PNG end or CRC is invalid"))?;
        use sha2::Digest;
        let hash = hex::encode(sha2::Sha256::digest(bytes));
        if hash != expected_sha256 {
            return Err(ProviderError::InvalidRequest(
                "image artifact identity changed",
            ));
        }
        let parsed = Url::parse(&origin)?;
        if !matches!(parsed.scheme(), "http" | "https")
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.origin().ascii_serialization() != origin
        {
            return Err(ProviderError::InvalidRequest("image origin is invalid"));
        }
        use base64::Engine;
        Ok(Self {
            data_url: format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            ),
            media_type: "image/png",
            tokens: argentum_domain::context_budget::picture_tokens(width, height),
            sha256: hash,
            origin,
            extension_binding: None,
        })
    }

    /// A picture the owner attached to a message: PNG or JPEG, at most
    /// `MAX_ATTACHED_IMAGE_BYTES`, with sane dimensions. Its origin is
    /// `owner-attachment`.
    pub fn from_attachment(bytes: &[u8]) -> Result<Self, ProviderError> {
        if bytes.len() > MAX_ATTACHED_IMAGE_BYTES {
            return Err(ProviderError::InvalidRequest(
                "an attached image is larger than 5 MiB",
            ));
        }
        let (media_type, width, height) = attached_image_header(bytes).ok_or(
            ProviderError::InvalidRequest("an attached image must be a PNG or JPEG file"),
        )?;
        if width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(ProviderError::InvalidRequest(
                "an attached image is wider or taller than 8192 pixels",
            ));
        }
        use base64::Engine;
        use sha2::Digest;
        Ok(Self {
            data_url: format!(
                "data:{media_type};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            ),
            media_type,
            tokens: argentum_domain::context_budget::picture_tokens(width, height),
            sha256: hex::encode(sha2::Sha256::digest(bytes)),
            origin: "owner-attachment".into(),
            extension_binding: None,
        })
    }

    pub fn media_type(&self) -> &'static str {
        self.media_type
    }

    /// The base64 payload without the `data:` prefix.
    pub fn base64_data(&self) -> &str {
        self.data_url.split_once(',').map_or("", |(_, data)| data)
    }
    pub fn bind_extension(mut self, binding: ExtensionImageBinding) -> Self {
        self.extension_binding = Some(binding);
        self
    }
    pub fn extension_binding(&self) -> Option<&ExtensionImageBinding> {
        self.extension_binding.as_ref()
    }
    pub fn data_url(&self) -> &str {
        &self.data_url
    }
}

impl ModelRequest {
    /// The serialized `body` of this request without the data of its pictures,
    /// and what those pictures are. A picture that a route leaves out of the
    /// body is not counted.
    fn text_and_pictures<'a>(
        &self,
        body: &'a [u8],
    ) -> (
        std::borrow::Cow<'a, [u8]>,
        argentum_domain::context_budget::PictureData,
    ) {
        let exchanges = self
            .history
            .iter()
            .filter_map(|message| message.tool_exchange.as_ref())
            .chain(&self.tool_exchanges);
        let images = exchanges
            .flat_map(|exchange| &exchange.results)
            .flat_map(|result| &result.images)
            .chain(&self.prompt_images);
        let mut text = std::borrow::Cow::Borrowed(body);
        let mut pictures = argentum_domain::context_budget::PictureData::default();
        for image in images {
            let data = image.base64_data();
            let found = std::str::from_utf8(&text)
                .ok()
                .and_then(|text| text.find(data));
            if let Some(start) = found {
                text.to_mut().drain(start..start + data.len());
                pictures.bytes += data.len() as u64;
                pictures.tokens += image.tokens;
            }
        }
        (text, pictures)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ModelToolExchange {
    #[serde(skip)]
    pub chatgpt_continuation: Option<Box<ChatGptAssistantState>>,
    #[serde(skip)]
    pub assistant_continuation: Option<Box<MinimaxAssistantState>>,
    #[serde(skip)]
    pub claude_continuation: Option<Box<ClaudeAssistantState>>,
    pub assistant_content: String,
    #[serde(skip)]
    pub assistant_reasoning: String,
    pub calls: Vec<ModelToolCall>,
    pub results: Vec<ModelToolResult>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub total_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub context_window_tokens: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProviderModel {
    pub id: String,
    pub label: String,
    pub context_window_tokens: Option<u64>,
    /// Effort levels the provider reports for this model, lowest first.
    pub thinking_levels: Vec<argentum_domain::ThinkingMode>,
    /// What the model takes in, by its provider's list or documentation, or by the files
    /// of a local model. `None` when neither says.
    pub inputs: Option<Vec<argentum_domain::model_inputs::ModelInput>>,
    /// The release date the provider publishes for the build behind this id.
    pub release_date: Option<String>,
    /// The canonical id the provider names for the build behind this id.
    pub canonical_id: Option<String>,
    /// The largest output the list allows, in tokens. `None` when it does not say.
    pub maximum_output_tokens: Option<u64>,
    /// `Some(true)` only when the list prices input and output at zero.
    /// `None` when the list gives no usable price.
    pub free: Option<bool>,
    /// Whether the list says the model accepts tool calls. `None` when it does not say.
    pub supports_tools: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderRequestValidation {
    pub exact_input_tokens: Option<u64>,
    pub context_tokens: Option<u64>,
    pub output_limit: u32,
    pub representation_fingerprint: Option<String>,
    pub runtime_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderGroup {
    Hosted,
    Aggregator,
    Local,
    Custom,
    Unsupported,
}

impl ProviderGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hosted => "hosted",
            Self::Aggregator => "aggregator",
            Self::Local => "local",
            Self::Custom => "custom",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderPreset {
    ChatGpt,
    OpenAiCompatible,
    MiniMax,
    OpenAi,
    DeepSeek,
    LlamaCpp,
    LmStudio,
    Catalog(&'static ProviderPresetInfo),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderPresetInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: ProviderKind,
    pub default_endpoint: Option<&'static str>,
    pub default_model: &'static str,
    pub credential_profile_id: Option<&'static str>,
    pub api_key_env: Option<&'static str>,
    pub docs_url: &'static str,
    pub local: bool,
    pub supported: bool,
    pub group: ProviderGroup,
    pub notes: &'static str,
}

// One explicit constructor keeps every catalog row readable and const-evaluable.
#[allow(clippy::too_many_arguments)]
const fn preset(
    id: &'static str,
    label: &'static str,
    kind: ProviderKind,
    default_endpoint: Option<&'static str>,
    default_model: &'static str,
    credential_profile_id: Option<&'static str>,
    api_key_env: Option<&'static str>,
    docs_url: &'static str,
    local: bool,
    supported: bool,
    group: ProviderGroup,
    notes: &'static str,
) -> ProviderPresetInfo {
    ProviderPresetInfo {
        id,
        label,
        kind,
        default_endpoint,
        default_model,
        credential_profile_id,
        api_key_env,
        docs_url,
        local,
        supported,
        group,
        notes,
    }
}

/// Whether this build can run a model on an Android device.
pub const ON_DEVICE_ENGINE_INCLUDED: bool = argentum_android_inference::ENGINE_INCLUDED;

pub const PROVIDER_CATALOG: [ProviderPresetInfo; 43] = [
    preset(
        "openai-compatible",
        "OpenAI compatible",
        ProviderKind::OpenAiCompatible,
        None,
        "model",
        None,
        None,
        "https://platform.openai.com/docs/api-reference/chat",
        false,
        true,
        ProviderGroup::Custom,
        "Your own server, such as llama-server. You give its address, model, and context size.",
    ),
    preset(
        "minimax",
        "MiniMax",
        ProviderKind::OpenAiCompatible,
        Some("https://api.minimax.io/v1/"),
        "MiniMax-M2.7",
        Some("minimax"),
        Some("MINIMAX_API_KEY"),
        "https://platform.minimax.io/docs",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "openai",
        "OpenAI API",
        ProviderKind::OpenAiCompatible,
        Some("https://api.openai.com/v1/"),
        "gpt-5.6",
        Some("openai"),
        Some("OPENAI_API_KEY"),
        "https://platform.openai.com/docs",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "deepseek",
        "DeepSeek",
        ProviderKind::OpenAiCompatible,
        Some("https://api.deepseek.com/"),
        "deepseek-flash",
        Some("deepseek"),
        Some("DEEPSEEK_API_KEY"),
        "https://api-docs.deepseek.com",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "llama-cpp",
        "llama.cpp",
        ProviderKind::LocalLlamaCpp,
        Some("local://llama-cpp/"),
        "Qwen3.5-0.8B-Q8_0.gguf",
        None,
        None,
        "https://github.com/ggml-org/llama.cpp",
        true,
        true,
        ProviderGroup::Local,
        "",
    ),
    preset(
        "lm-studio",
        "LM Studio",
        ProviderKind::LocalLmStudio,
        Some("http://127.0.0.1:1234/v1/"),
        "local-model",
        None,
        None,
        "https://lmstudio.ai/docs",
        true,
        true,
        ProviderGroup::Local,
        "",
    ),
    preset(
        "chatgpt",
        "ChatGPT plan",
        ProviderKind::OpenAiCompatible,
        Some("https://api.openai.com/v1/"),
        "gpt-6-luna",
        None,
        None,
        "https://chatgpt.com",
        false,
        true,
        ProviderGroup::Hosted,
        "Uses browser sign-in instead of an API key.",
    ),
    preset(
        "anthropic",
        "Anthropic",
        ProviderKind::Anthropic,
        Some("https://api.anthropic.com/v1/"),
        "claude-sonnet-5-5",
        Some("anthropic"),
        Some("ANTHROPIC_API_KEY"),
        "https://docs.claude.com/en/api/messages",
        false,
        true,
        ProviderGroup::Hosted,
        "Uses the native Messages API.",
    ),
    preset(
        "google-gemini",
        "Google Gemini",
        ProviderKind::OpenAiCompatible,
        Some("https://generativelanguage.googleapis.com/v1beta/openai/"),
        "gemini-4-argon",
        Some("google-gemini"),
        Some("GEMINI_API_KEY"),
        "https://ai.google.dev/gemini-api/docs/openai",
        false,
        true,
        ProviderGroup::Hosted,
        "Uses the Gemini OpenAI-compatible endpoint.",
    ),
    preset(
        "openrouter",
        "OpenRouter",
        ProviderKind::OpenAiCompatible,
        Some("https://openrouter.ai/api/v1/"),
        "openai/gpt-5.6",
        Some("openrouter"),
        Some("OPENROUTER_API_KEY"),
        "https://openrouter.ai/docs",
        false,
        true,
        ProviderGroup::Aggregator,
        "Model IDs use the vendor/model form.",
    ),
    preset(
        "groq",
        "Groq",
        ProviderKind::OpenAiCompatible,
        Some("https://api.groq.com/openai/v1/"),
        "openai/gpt-oss-120b",
        Some("groq"),
        Some("GROQ_API_KEY"),
        "https://console.groq.com/docs",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "mistral",
        "Mistral",
        ProviderKind::OpenAiCompatible,
        Some("https://api.mistral.ai/v1/"),
        "devstral-latest",
        Some("mistral"),
        Some("MISTRAL_API_KEY"),
        "https://docs.mistral.ai",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "xai",
        "xAI",
        ProviderKind::OpenAiCompatible,
        Some("https://api.x.ai/v1/"),
        "grok-4.6",
        Some("xai"),
        Some("XAI_API_KEY"),
        "https://docs.x.ai",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "together",
        "Together AI",
        ProviderKind::OpenAiCompatible,
        Some("https://api.together.xyz/v1/"),
        "Qwen/Qwen3-Coder-Next-FP8",
        Some("together"),
        Some("TOGETHER_API_KEY"),
        "https://docs.together.ai",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "fireworks",
        "Fireworks AI",
        ProviderKind::OpenAiCompatible,
        Some("https://api.fireworks.ai/inference/v1/"),
        "accounts/fireworks/models/kimi-k3",
        Some("fireworks"),
        Some("FIREWORKS_API_KEY"),
        "https://docs.fireworks.ai",
        false,
        true,
        ProviderGroup::Aggregator,
        "Model IDs use the accounts/fireworks/models form.",
    ),
    preset(
        "cerebras",
        "Cerebras",
        ProviderKind::OpenAiCompatible,
        Some("https://api.cerebras.ai/v1/"),
        "gpt-oss-120b",
        Some("cerebras"),
        Some("CEREBRAS_API_KEY"),
        "https://inference-docs.cerebras.ai",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "perplexity",
        "Perplexity",
        ProviderKind::OpenAiCompatible,
        Some("https://api.perplexity.ai/"),
        "sonar-pro",
        Some("perplexity"),
        Some("PERPLEXITY_API_KEY"),
        "https://docs.perplexity.ai",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "cohere",
        "Cohere",
        ProviderKind::OpenAiCompatible,
        Some("https://api.cohere.com/compatibility/v1/"),
        "command-a-plus-05-2026",
        Some("cohere"),
        Some("COHERE_API_KEY"),
        "https://docs.cohere.com/docs/compatibility-api",
        false,
        true,
        ProviderGroup::Hosted,
        "Uses the Cohere compatibility API.",
    ),
    preset(
        "moonshot",
        "Moonshot AI",
        ProviderKind::OpenAiCompatible,
        Some("https://api.moonshot.ai/v1/"),
        "kimi-k3",
        Some("moonshot"),
        Some("MOONSHOT_API_KEY"),
        "https://platform.moonshot.ai/docs",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "zai",
        "Z.AI (GLM)",
        ProviderKind::OpenAiCompatible,
        Some("https://api.z.ai/api/paas/v4/"),
        "glm-5.3",
        Some("zai"),
        Some("ZAI_API_KEY"),
        "https://docs.z.ai",
        false,
        true,
        ProviderGroup::Hosted,
        "International endpoint; mainland accounts use open.bigmodel.cn.",
    ),
    preset(
        "qwen",
        "Qwen (DashScope)",
        ProviderKind::OpenAiCompatible,
        Some("https://dashscope-intl.aliyuncs.com/compatible-mode/v1/"),
        "qwen3.8-max",
        Some("qwen"),
        Some("DASHSCOPE_API_KEY"),
        "https://www.alibabacloud.com/help/en/model-studio/compatibility-of-openai-with-dashscope",
        false,
        true,
        ProviderGroup::Hosted,
        "International DashScope endpoint; mainland accounts use dashscope.aliyuncs.com.",
    ),
    preset(
        "github-models",
        "GitHub Models",
        ProviderKind::OpenAiCompatible,
        Some("https://models.github.ai/inference/"),
        "openai/gpt-4.1",
        Some("github-models"),
        Some("GITHUB_TOKEN"),
        "https://docs.github.com/en/github-models",
        false,
        true,
        ProviderGroup::Aggregator,
        "Uses a GitHub token with the models:read permission.",
    ),
    preset(
        "opencode-zen",
        "OpenCode Zen",
        ProviderKind::OpenAiCompatible,
        Some("https://opencode.ai/inference/openai/v1/"),
        "claude-sonnet-5-5",
        Some("opencode-zen"),
        Some("OPENCODE_API_KEY"),
        "https://opencode.ai/docs/providers/",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "opencode-go",
        "OpenCode Go",
        ProviderKind::OpenAiCompatible,
        Some("https://opencode.ai/inference/go/openai/v1/"),
        "deepseek-v4.1-flash",
        Some("opencode-go"),
        Some("OPENCODE_API_KEY"),
        "https://opencode.ai/docs/go/",
        false,
        true,
        ProviderGroup::Aggregator,
        "Subscription with monthly limits per model. DeepSeek models need the Global region in your OpenCode privacy settings.",
    ),
    preset(
        "deepinfra",
        "DeepInfra",
        ProviderKind::OpenAiCompatible,
        Some("https://api.deepinfra.com/v1/openai/"),
        "deepseek-ai/DeepSeek-V4-Flash",
        Some("deepinfra"),
        Some("DEEPINFRA_API_KEY"),
        "https://deepinfra.com/docs/openai_api",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "novita",
        "Novita AI",
        ProviderKind::OpenAiCompatible,
        Some("https://api.novita.ai/openai/v1/"),
        "deepseek/deepseek-v4.1-flash-1017",
        Some("novita"),
        Some("NOVITA_API_KEY"),
        "https://novita.ai/docs/guides/llm-api",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "sambanova",
        "SambaNova",
        ProviderKind::OpenAiCompatible,
        Some("https://api.sambanova.ai/v1/"),
        "gpt-oss-120b",
        Some("sambanova"),
        Some("SAMBANOVA_API_KEY"),
        "https://docs.sambanova.ai/",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "nvidia",
        "NVIDIA NIM",
        ProviderKind::OpenAiCompatible,
        Some("https://integrate.api.nvidia.com/v1/"),
        "deepseek-ai/deepseek-v4.1-flash",
        Some("nvidia"),
        Some("NVIDIA_API_KEY"),
        "https://docs.api.nvidia.com/",
        false,
        true,
        ProviderGroup::Hosted,
        "",
    ),
    preset(
        "huggingface",
        "Hugging Face",
        ProviderKind::OpenAiCompatible,
        Some("https://router.huggingface.co/v1/"),
        "deepseek-ai/DeepSeek-V4.1-Flash",
        Some("huggingface"),
        Some("HF_TOKEN"),
        "https://huggingface.co/docs/inference-providers",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "chutes",
        "Chutes",
        ProviderKind::OpenAiCompatible,
        Some("https://llm.chutes.ai/v1/"),
        "deepseek-ai/DeepSeek-V4.1-Flash-1017",
        Some("chutes"),
        Some("CHUTES_API_KEY"),
        "https://chutes.ai/docs",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "venice",
        "Venice",
        ProviderKind::OpenAiCompatible,
        Some("https://api.venice.ai/api/v1/"),
        "qwen3-coder-480b-a35b-instruct-turbo",
        Some("venice"),
        Some("VENICE_API_KEY"),
        "https://docs.venice.ai/",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "avian",
        "Avian",
        ProviderKind::OpenAiCompatible,
        Some("https://api.avian.io/v1/"),
        "deepseek/deepseek-v4.1-flash",
        Some("avian"),
        Some("AVIAN_API_KEY"),
        "https://avian.io/docs",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "requesty",
        "Requesty",
        ProviderKind::OpenAiCompatible,
        Some("https://router.requesty.ai/v1/"),
        "moonshot/kimi-k3.1-pro",
        Some("requesty"),
        Some("REQUESTY_API_KEY"),
        "https://docs.requesty.ai/",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "vercel-ai-gateway",
        "Vercel AI Gateway",
        ProviderKind::OpenAiCompatible,
        Some("https://ai-gateway.vercel.sh/v1/"),
        "deepseek/deepseek-v4-flash",
        Some("vercel-ai-gateway"),
        Some("AI_GATEWAY_API_KEY"),
        "https://vercel.com/docs/ai-gateway",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "ollama",
        "Ollama",
        ProviderKind::OpenAiCompatible,
        Some("http://127.0.0.1:11434/v1/"),
        "gpt-oss:20b",
        None,
        None,
        "https://docs.ollama.com/api/openai-compatibility",
        true,
        true,
        ProviderGroup::Local,
        "Local server; no credential is required.",
    ),
    preset(
        "vllm",
        "vLLM",
        ProviderKind::OpenAiCompatible,
        Some("http://127.0.0.1:8000/v1/"),
        "local-model",
        None,
        None,
        "https://docs.vllm.ai/en/latest/serving/openai_compatible_server.html",
        true,
        true,
        ProviderGroup::Local,
        "Local server; use provider save when it does not listen on port 8000.",
    ),
    preset(
        "azure-openai",
        "Azure OpenAI",
        ProviderKind::OpenAiCompatible,
        None,
        "gpt-5.6",
        Some("azure-openai"),
        Some("AZURE_OPENAI_API_KEY"),
        "https://learn.microsoft.com/azure/ai-foundry/openai/api-version-lifecycle",
        false,
        true,
        ProviderGroup::Hosted,
        "Give your resource endpoint, such as https://NAME.openai.azure.com/openai/v1/. The model is your deployment name.",
    ),
    preset(
        "nebius",
        "Nebius Token Factory",
        ProviderKind::OpenAiCompatible,
        Some("https://api.tokenfactory.nebius.com/v1/"),
        "openai/gpt-oss-120b",
        Some("nebius"),
        Some("NEBIUS_API_KEY"),
        "https://docs.tokenfactory.nebius.com/",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "hyperbolic",
        "Hyperbolic",
        ProviderKind::OpenAiCompatible,
        Some("https://api.hyperbolic.xyz/v1/"),
        "openai/gpt-oss-120b",
        Some("hyperbolic"),
        Some("HYPERBOLIC_API_KEY"),
        "https://docs.hyperbolic.xyz/docs/inference-api",
        false,
        true,
        ProviderGroup::Aggregator,
        "",
    ),
    preset(
        "siliconflow",
        "SiliconFlow",
        ProviderKind::OpenAiCompatible,
        Some("https://api.siliconflow.com/v1/"),
        "Qwen/Qwen3-Coder-480B-A35B-Instruct",
        Some("siliconflow"),
        Some("SILICONFLOW_API_KEY"),
        "https://docs.siliconflow.com/",
        false,
        true,
        ProviderGroup::Aggregator,
        "International endpoint; mainland accounts use api.siliconflow.cn.",
    ),
    preset(
        "featherless",
        "Featherless",
        ProviderKind::OpenAiCompatible,
        Some("https://api.featherless.ai/v1/"),
        "Qwen/Qwen3-Coder-30B-A3B-Instruct",
        Some("featherless"),
        Some("FEATHERLESS_API_KEY"),
        "https://featherless.ai/docs/getting-started",
        false,
        true,
        ProviderGroup::Aggregator,
        "Model IDs use the Hugging Face owner/model form.",
    ),
    preset(
        "amazon-bedrock",
        "Amazon Bedrock",
        ProviderKind::Unknown,
        None,
        "n/a",
        None,
        None,
        "https://docs.aws.amazon.com/bedrock/",
        false,
        false,
        ProviderGroup::Unsupported,
        "Requires AWS SigV4 credentials; not an OpenAI-compatible endpoint.",
    ),
    preset(
        "google-vertex",
        "Google Vertex AI",
        ProviderKind::Unknown,
        None,
        "n/a",
        None,
        None,
        "https://cloud.google.com/vertex-ai/generative-ai/docs",
        false,
        false,
        ProviderGroup::Unsupported,
        "Requires Google service-account credentials; not an OpenAI-compatible endpoint.",
    ),
];

pub fn provider_presets() -> &'static [ProviderPresetInfo] {
    &PROVIDER_CATALOG
}

pub fn provider_preset(id: &str) -> Option<ProviderPresetInfo> {
    provider_catalog_entry(id).copied()
}

/// Providers a real Argentum session has been run against. Everything else is in the
/// catalog but untested, and the app keeps it on a separate Testing tab.
pub const TESTED_PROVIDER_IDS: [&str; 3] = ["deepseek", "opencode-go", "openrouter"];

#[must_use]
pub fn provider_tested(id: &str) -> bool {
    TESTED_PROVIDER_IDS.contains(&id)
}

pub fn provider_credential_environment() -> Vec<(&'static str, &'static str)> {
    PROVIDER_CATALOG
        .iter()
        .filter(|preset| preset.supported && preset.credential_profile_id.is_some())
        .filter_map(|preset| preset.api_key_env.map(|variable| (preset.id, variable)))
        .collect()
}

fn provider_catalog_entry(id: &str) -> Option<&'static ProviderPresetInfo> {
    PROVIDER_CATALOG
        .iter()
        .find(|preset| preset.id == id.trim())
}

pub fn provider_profile_from_preset(
    id: &str,
    endpoint: Option<&str>,
    model: Option<&str>,
) -> Result<ProviderProfile, ProviderError> {
    let info = provider_catalog_entry(id).ok_or_else(|| ProviderError::InvalidProfile {
        field: "id",
        reason: "unknown provider preset",
    })?;
    if !info.supported {
        return Err(ProviderError::UnsupportedProviderKind {
            provider_id: info.id.into(),
        });
    }
    ProviderPreset::Catalog(info).profile(endpoint, model)
}

impl ProviderPreset {
    fn id(self) -> &'static str {
        match self {
            Self::ChatGpt => "chatgpt",
            Self::OpenAiCompatible => "openai-compatible",
            Self::MiniMax => "minimax",
            Self::OpenAi => "openai",
            Self::DeepSeek => "deepseek",
            Self::LlamaCpp => "llama-cpp",
            Self::LmStudio => "lm-studio",
            Self::Catalog(info) => info.id,
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        match id.trim() {
            "chatgpt" => Some(Self::ChatGpt),
            "openai-compatible" => Some(Self::OpenAiCompatible),
            "minimax" => Some(Self::MiniMax),
            "openai" => Some(Self::OpenAi),
            "deepseek" => Some(Self::DeepSeek),
            "llama-cpp" => Some(Self::LlamaCpp),
            "lm-studio" => Some(Self::LmStudio),
            other => provider_catalog_entry(other).map(Self::Catalog),
        }
    }

    pub fn info(self) -> ProviderPresetInfo {
        *provider_catalog_entry(self.id()).expect("provider preset is catalogued")
    }

    fn is_hosted(self) -> bool {
        let info = self.info();
        !info.local && info.credential_profile_id.is_some()
    }

    pub fn profile(
        self,
        endpoint: Option<&str>,
        model: Option<&str>,
    ) -> Result<ProviderProfile, ProviderError> {
        let info = self.info();
        let endpoint =
            endpoint
                .or(info.default_endpoint)
                .ok_or_else(|| ProviderError::InvalidProfile {
                    field: "endpoint",
                    reason: if info.id == "openai-compatible" {
                        "generic OpenAI-compatible preset requires an explicit endpoint"
                    } else {
                        "this provider preset requires an explicit endpoint"
                    },
                })?;
        normalize_provider_profile(ProviderProfile {
            id: info.id.into(),
            label: info.label.into(),
            kind: info.kind,
            endpoint: endpoint.into(),
            model: model.unwrap_or(info.default_model).into(),
            selected: false,
        })
    }

    pub fn build_provider(
        self,
        profile: &ProviderProfile,
        api_key: Option<SecretValue>,
    ) -> Result<Arc<dyn ModelProvider>, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        let info = self.info();
        if profile.id != info.id {
            return Err(ProviderError::InvalidProfile {
                field: "id",
                reason: "profile identity does not match the provider preset",
            });
        }
        if profile.kind != info.kind {
            return Err(ProviderError::InvalidProfile {
                field: "kind",
                reason: "profile kind does not match the provider preset",
            });
        }
        if info.id == "chatgpt" {
            return Err(ProviderError::CredentialsRequired {
                provider_id: "chatgpt".into(),
            });
        }
        if self.is_hosted() {
            if api_key.is_none() {
                return Err(ProviderError::CredentialsRequired {
                    provider_id: profile.id,
                });
            }
            validate_hosted_credential_origin(&profile)?;
        }

        match info.kind {
            ProviderKind::LocalLlamaCpp => {
                Ok(Arc::new(LocalLlamaCppProvider::unconfigured(profile.model)))
            }
            ProviderKind::LocalLmStudio => Ok(Arc::new(LocalLmStudioProvider::new(
                &profile.endpoint,
                &profile.model,
            )?)),
            ProviderKind::OpenAiCompatible => Ok(Arc::new(
                OpenAiCompatibleProvider::new(
                    &profile.endpoint,
                    &profile.model,
                    api_key,
                    ProviderKind::OpenAiCompatible,
                    info.label,
                )?
                .with_hidden_tagged_reasoning(matches!(
                    info.id,
                    "minimax" | "deepseek" | "opencode-go" | "opencode-zen"
                )),
            )),
            ProviderKind::Anthropic => {
                let api_key = api_key.ok_or_else(|| ProviderError::CredentialsRequired {
                    provider_id: profile.id.clone(),
                })?;
                Ok(Arc::new(AnthropicProvider::new(
                    &profile.endpoint,
                    &profile.model,
                    api_key,
                )?))
            }
            ProviderKind::Unknown => Err(ProviderError::UnsupportedProviderKind {
                provider_id: profile.id,
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderEvent {
    /// Exact serialized PNG input, after the one HTTP send returned admitted
    /// SSE headers. This is not proof that a model perceived the pixels.
    ImageInputAccepted {
        sha256: String,
        encoded_bytes: u64,
    },
    ChatGptContinuation(Box<ChatGptAssistantState>),
    UsageObservation(argentum_domain::goal_accounting::ObservedUsage),
    UsageUncertain,
    /// The model name a response reported. Display only, never a routing input.
    ServedModel(String),
    Delta(String),
    ReasoningDelta(String),
    ToolCall(ModelToolCall),
    AssistantContinuation(Box<MinimaxAssistantState>),
    ClaudeContinuation(Box<ClaudeAssistantState>),
    Usage(ModelUsage),
    /// The local llama.cpp server's own timing for this response. Sent once,
    /// after the answer, and only when the server reports it.
    LocalTiming(argentum_domain::LocalResponseTiming),
    Completed,
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    fn id(&self) -> &'static str;

    fn status(&self) -> ProviderStatus;

    async fn probe(&self) -> Result<ProviderStatus, ProviderError> {
        Err(ProviderError::ProbeUnsupported {
            provider: self.id(),
        })
    }

    async fn list_models(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        Err(ProviderError::ProbeUnsupported {
            provider: self.id(),
        })
    }

    /// What the provider reports about usage: allowance windows, an account
    /// balance, or both, in one report. `None` for a provider with no known
    /// usage address, for a custom endpoint, and for a key the provider gives
    /// no usage to (an OpenCode Go key without an allowance, or a MiniMax key
    /// that is not a coding plan key).
    async fn usage_report(&self) -> Result<Option<argentum_domain::UsageReport>, ProviderError> {
        Ok(None)
    }

    /// Validate an assembled request and any required already-active runtime
    /// state without beginning inference. A contained sidecar may use its
    /// authenticated local metadata/token-count IPC, never a hosted inference call.
    async fn validate_request(
        &self,
        request: &ModelRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        validate_model_tool_payload(request)?;
        Ok(ProviderRequestValidation {
            exact_input_tokens: None,
            context_tokens: None,
            output_limit: request.output_limit,
            representation_fingerprint: None,
            runtime_fingerprint: None,
        })
    }

    /// Prepare immutable request structure and exact accounting without
    /// granting permission to dispatch it. Compatible HTTP implementations
    /// override this to retain their single encoded application body.
    fn prepare_request(
        &self,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: ModelRequest,
    ) -> Result<PreparedProviderRequest, ProviderError> {
        let accounting = account_chat_request(profile, budget, &request)?;
        Ok(PreparedProviderRequest::raw(request, accounting))
    }

    /// Revalidate provider-specific state for an already structurally checked
    /// request. The default preserves existing raw-provider behavior.
    async fn validate_prepared_request(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        self.validate_request(prepared.request()).await
    }

    /// Identity of already-active local runtime evidence, when such evidence
    /// is required by this adapter. Hosted adapters return no local identity.
    async fn capability_runtime_evidence(&self) -> Result<Option<String>, ProviderError> {
        Ok(None)
    }

    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError>;

    async fn stream_with_cancellation(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        if cancellation.is_cancelled() {
            return Err(ProviderError::RequestCancelled);
        }
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(ProviderError::RequestCancelled),
            result = self.stream(request, sender) => result,
        }
    }

    /// Dispatch a request only if its provider-specific final validation still
    /// matches. Hosted adapters use their ordinary cancellation path because
    /// they have no local loaded-runtime snapshot to pin.
    async fn stream_validated_with_cancellation(
        &self,
        request: ModelRequest,
        _expected: &ProviderRequestValidation,
        sender: mpsc::Sender<ProviderEvent>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        self.stream_with_cancellation(request, sender, cancellation)
            .await
    }

    /// Dispatch an already prepared request. Dynamic admission remains owned
    /// by the caller and is required for every physical attempt.
    async fn stream_prepared_validated_with_cancellation(
        &self,
        prepared: &PreparedProviderRequest,
        expected: &ProviderRequestValidation,
        sender: mpsc::Sender<ProviderEvent>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        self.stream_validated_with_cancellation(
            prepared.request().clone(),
            expected,
            sender,
            cancellation,
        )
        .await
    }

    #[cfg(feature = "test-support")]
    fn build_prepared_transport_request_for_test(
        &self,
        _prepared: &PreparedProviderRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        Err(ProviderError::PreparedRequestBindingMismatch)
    }

    #[cfg(feature = "test-support")]
    fn build_legacy_transport_request_for_test(
        &self,
        _request: ModelRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        Err(ProviderError::PreparedRequestBindingMismatch)
    }
}

#[derive(Clone)]
pub struct OpenAiCompatibleProvider {
    client: reqwest::Client,
    probe_client: reqwest::Client,
    endpoint: Url,
    model: String,
    api_key: Option<SecretValue>,
    kind: ProviderKind,
    label: &'static str,
    probe_timeout: Duration,
    hide_tagged_reasoning: bool,
    sidecar_protocol: bool,
    sidecar_context_tokens: u32,
    preparation_binding: uuid::Uuid,
    #[cfg(any(test, feature = "test-support"))]
    test_completion_endpoint: Option<Url>,
}

const DEFAULT_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// A custom usage source may be slower than a provider's own endpoint.
const USAGE_SOURCE_TIMEOUT: Duration = Duration::from_secs(10);
const MODEL_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const LOCAL_SIDECAR_CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_PROBE_BODY_BYTES: usize = 256 * 1024;
/// Model lists of routers are long: OpenRouter's has 1 MB, Requesty's 1.3 MB (2026-12-30).
const MAX_MODEL_LIST_BYTES: usize = 8 * 1024 * 1024;
/// How many times the time of a short question a model list may take.
const MODEL_LIST_PATIENCE: u32 = 4;
/// The most models of one server that are asked about one by one, and how many at a time.
const MAX_MODEL_QUESTIONS: usize = 64;
const MODEL_QUESTIONS_AT_ONCE: usize = 8;
const MAX_PROBE_MODELS: usize = 4_096;
const MAX_PROBE_MODEL_ID_BYTES: usize = 1_024;
const MAX_STREAM_EVENT_BYTES: usize = 256 * 1024;
const MAX_TRUNCATED_USAGE_FRAMES: usize = 8;
const MAX_PROVIDER_ERROR_BODY_BYTES: usize = 16 * 1024;
const MAX_PROVIDER_ERROR_CODE_BYTES: usize = 64;
const MAX_PROVIDER_ERROR_MESSAGE_BYTES: usize = 512;
const MAX_PROVIDER_ERROR_REQUEST_ID_BYTES: usize = 128;
const MAX_TOOL_EXCHANGES: usize = argentum_domain::working_context::MAX_RUN_GROUPS as usize - 1;
/// The most history any window is given. The runtime applies the smaller share
/// that belongs to the model in use.
const MAX_HISTORY_MESSAGES: usize = argentum_domain::working_context::MAX_HISTORY_MESSAGES
    * argentum_domain::working_context::MAX_HISTORY_SCALE;
const MAX_TOOL_CALLS_PER_RESPONSE: usize = 8;
const MAX_TOOL_CALL_ID_BYTES: usize = 256;
const MAX_TOOL_NAME_BYTES: usize = 64;
/// Hard memory bound on one streamed tool call's arguments. It is the largest
/// size any run can allow: six times the largest write, because JSON escapes
/// each content byte as at most six characters, plus 64 KiB for the other
/// fields. Each run's own limit is enforced later by the runtime.
const MAX_TOOL_ARGUMENT_BYTES: usize =
    6 * argentum_domain::tool_limits::WRITE_BYTES_MAX + 64 * 1024;
const MAX_TOOL_RESULT_BYTES: usize = 64 * 1024;
const MAX_VISIBLE_RESPONSE_BYTES: usize = 512 * 1024;
const MAX_REASONING_RESPONSE_BYTES: usize = 512 * 1024;

impl std::fmt::Debug for OpenAiCompatibleProvider {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenAiCompatibleProvider")
            .field("endpoint", &public_endpoint(&self.endpoint))
            .field("model", &self.model)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl OpenAiCompatibleProvider {
    /// Test-only transport seam. The logical origin, wire protocol and body
    /// binding remain canonical MiniMax; only credential-free HTTP is local.
    #[cfg(feature = "test-support")]
    pub fn minimax_loopback_for_test(endpoint: &str, model: &str) -> Result<Self, ProviderError> {
        let endpoint = Url::parse(endpoint)?;
        if endpoint.scheme() != "http"
            || endpoint.host_str() != Some("127.0.0.1")
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(ProviderError::InvalidRequest(
                "synthetic transport must be literal HTTP loopback",
            ));
        }
        let mut provider = Self::new(
            "https://api.minimax.io/v1/",
            model,
            None,
            ProviderKind::OpenAiCompatible,
            "MiniMax",
        )?
        .with_hidden_tagged_reasoning(true);
        provider.client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        provider.test_completion_endpoint = Some(endpoint);
        Ok(provider)
    }
    pub fn new(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: Option<SecretValue>,
        kind: ProviderKind,
        label: &'static str,
    ) -> Result<Self, ProviderError> {
        let mut endpoint = Url::parse(endpoint.as_ref())?;
        if !endpoint.path().ends_with('/') {
            endpoint.set_path(&format!("{}/", endpoint.path()));
        }
        // Only establishing the connection is bounded. Without it an unreachable
        // server, common on a phone that changes networks, held a run for the
        // system TCP timeout. Streamed replies can still take as long as needed.
        let mut client = reqwest::Client::builder().connect_timeout(MODEL_CONNECT_TIMEOUT);
        let mut probe_client = reqwest::Client::builder();
        if is_opencode_go_route(&endpoint) {
            // OpenCode Go asks each client to identify itself.
            client = client.user_agent(ARGENTUM_USER_AGENT);
            probe_client = probe_client.user_agent(ARGENTUM_USER_AGENT);
        }
        if is_openrouter_route(&endpoint) {
            // The attribution headers go to openrouter.ai only. A redirect is
            // not permission to send them, or the key, to another host.
            client = client
                .default_headers(openrouter_attribution_headers())
                .redirect(reqwest::redirect::Policy::none());
            probe_client = probe_client.default_headers(openrouter_attribution_headers());
        }
        if is_minimax_continuation_origin(&endpoint) {
            // Returned private provider state is bound to this origin. A
            // redirect is not permission to disclose it at a different one.
            client = client.redirect(reqwest::redirect::Policy::none());
        }
        Ok(Self {
            client: client.build()?,
            probe_client: probe_client
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(DEFAULT_PROBE_TIMEOUT)
                .build()?,
            endpoint,
            model: model.into(),
            api_key,
            kind,
            label,
            probe_timeout: DEFAULT_PROBE_TIMEOUT,
            hide_tagged_reasoning: false,
            sidecar_protocol: false,
            sidecar_context_tokens: SIDECAR_CONTEXT_TOKENS,
            preparation_binding: uuid::Uuid::new_v4(),
            #[cfg(any(test, feature = "test-support"))]
            test_completion_endpoint: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn new_local_sidecar(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: SecretValue,
    ) -> Result<Self, ProviderError> {
        Self::new_local_sidecar_with_context(endpoint, model, api_key, SIDECAR_CONTEXT_TOKENS)
    }

    pub(crate) fn new_local_sidecar_with_context(
        endpoint: impl AsRef<str>,
        model: impl Into<String>,
        api_key: SecretValue,
        context_tokens: u32,
    ) -> Result<Self, ProviderError> {
        if !SIDECAR_CONTEXT_VARIANTS.contains(&context_tokens) {
            return Err(ProviderError::ContextBudgetInvalid(
                "unsupported local context variant",
            ));
        }
        let mut provider = Self::new(
            endpoint,
            model,
            Some(api_key),
            ProviderKind::LocalLlamaCpp,
            "llama.cpp",
        )?;
        provider.client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(LOCAL_SIDECAR_CONNECT_TIMEOUT)
            .pool_max_idle_per_host(0)
            .http1_only()
            .build()?;
        provider.probe_client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(LOCAL_SIDECAR_CONNECT_TIMEOUT)
            .pool_max_idle_per_host(0)
            .http1_only()
            .build()?;
        provider.sidecar_protocol = true;
        provider.sidecar_context_tokens = context_tokens;
        Ok(provider)
    }

    fn with_hidden_tagged_reasoning(mut self, hidden: bool) -> Self {
        self.hide_tagged_reasoning = hidden;
        self
    }

    fn supports_minimax_reasoning_protocol(&self) -> bool {
        is_minimax_continuation_origin(&self.endpoint)
    }

    fn supports_deepseek_protocol(&self) -> bool {
        is_deepseek_route(&self.endpoint, &self.model)
    }

    /// A plain OpenAI-compatible route, where `reasoning_effort` is sent to any
    /// model unless its list or a refusal says it does not reason. Local runtimes
    /// (llama.cpp, LM Studio) and sidecars keep their own thinking switches.
    fn generic_chat_route(&self) -> bool {
        self.kind == ProviderKind::OpenAiCompatible && !self.sidecar_protocol
    }

    fn prepare_compatible_request(
        &self,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: ModelRequest,
    ) -> Result<PreparedProviderRequest, ProviderError> {
        if self.sidecar_protocol {
            return Ok(PreparedProviderRequest::raw(
                request.clone(),
                sidecar_protocol::account_request(profile, budget, &request)?,
            ));
        }
        let mut profile_endpoint = Url::parse(&profile.endpoint)?;
        if !profile_endpoint.path().ends_with('/') {
            profile_endpoint.set_path(&format!("{}/", profile_endpoint.path()));
        }
        if profile_endpoint != self.endpoint
            || profile.model != self.model
            || request.model != profile.model
        {
            return Err(ProviderError::PreparedRequestBindingMismatch);
        }
        for exchange in request.tool_exchanges.iter().chain(
            request
                .history
                .iter()
                .filter_map(|message| message.tool_exchange.as_ref()),
        ) {
            if let Some(state) = &exchange.assistant_continuation {
                state.validate_provider(self.preparation_binding)?;
            }
        }
        let (body, accounting) = prepare_compatible_wire(profile, budget, &request)?;
        Ok(PreparedProviderRequest {
            transport: PreparedTransport::Compatible(PreparedCompatibleRequest {
                provider_binding: self.preparation_binding,
                profile_id: profile.id.clone(),
                endpoint: self.endpoint.to_string(),
                model: request.model.clone(),
                output_limit: request.output_limit,
                budget_revision: budget.revision,
                body,
            }),
            request,
            accounting,
        })
    }

    fn prepared_compatible_body(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<Bytes, ProviderError> {
        let PreparedTransport::Compatible(compatible) = &prepared.transport else {
            return Err(ProviderError::PreparedRequestBindingMismatch);
        };
        if compatible.provider_binding != self.preparation_binding
            || compatible.endpoint != self.endpoint.as_str()
            || compatible.model != prepared.request.model
            || compatible.output_limit != prepared.request.output_limit
            || compatible.profile_id != prepared.accounting.profile_id
            || compatible.budget_revision != prepared.accounting.budget_revision
            || Some(compatible.body.len() as u64) != prepared.accounting.wire_bytes()
        {
            return Err(ProviderError::PreparedRequestBindingMismatch);
        }
        Ok(compatible.body.clone())
    }

    /// PERF04 measurement seam for the accepted pre-reuse transport path.
    ///
    /// This is available only when explicit test support is enabled. It builds
    /// the same reqwest request as dispatch did before prepared-body reuse and
    /// returns only the synthetic encoded body and content type.
    #[cfg(feature = "test-support")]
    fn build_legacy_transport_request(
        &self,
        request: ModelRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        validate_model_tool_payload(&request)?;
        let selected_model = if request.model.is_empty() {
            self.model.clone()
        } else {
            request.model.clone()
        };
        let reasoning_model = selected_model.clone();
        let disable_thinking = request.disable_thinking;
        let mut body = build_chat_request_inner(
            ModelRequest {
                model: selected_model,
                ..request
            },
            self.supports_minimax_reasoning_protocol(),
            self.supports_deepseek_protocol(),
            self.sidecar_protocol,
        )?;
        apply_chat_reasoning(
            &mut body,
            &self.endpoint,
            &reasoning_model,
            disable_thinking,
            self.generic_chat_route(),
        );
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let built = self
            .client
            .post(self.completion_url()?)
            .headers(headers)
            .json(&body)
            .build()?;
        let content_type = built
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = built
            .body()
            .and_then(reqwest::Body::as_bytes)
            .ok_or(ProviderError::StreamSetup)?
            .to_vec();
        Ok((body, content_type))
    }

    fn initial_reasoning_details_mode(&self) -> ReasoningDetailsMode {
        if self.supports_minimax_reasoning_protocol() {
            ReasoningDetailsMode::Incremental
        } else {
            ReasoningDetailsMode::Unknown
        }
    }

    fn completion_url(&self) -> Result<Url, ProviderError> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(endpoint) = &self.test_completion_endpoint {
            return Ok(endpoint.join("chat/completions")?);
        }
        Ok(self.endpoint.join("chat/completions")?)
    }

    fn models_url(&self) -> Result<Url, ProviderError> {
        // Go lists its models apart from any one API format.
        let endpoint = if is_opencode_go_route(&self.endpoint) {
            self.endpoint.join("/inference/go/v1/models")?
        } else {
            self.endpoint.join("models")?
        };
        if !matches!(endpoint.scheme(), "http" | "https") {
            return Err(ProviderError::UnsafeProbeEndpoint {
                reason: "only HTTP and HTTPS endpoints are supported",
            });
        }
        if endpoint.host_str().is_none() {
            return Err(ProviderError::UnsafeProbeEndpoint {
                reason: "the endpoint must include a host",
            });
        }
        if !endpoint.username().is_empty() || endpoint.password().is_some() {
            return Err(ProviderError::UnsafeProbeEndpoint {
                reason: "embedded URL credentials are not allowed",
            });
        }
        Ok(endpoint)
    }

    fn map_probe_request_error(&self, error: reqwest::Error) -> ProviderError {
        if error.is_timeout() {
            return ProviderError::ProbeTimeout {
                timeout_ms: duration_millis(self.probe_timeout),
            };
        }
        ProviderError::Http(error.without_url())
    }

    async fn read_probe_body(&self, response: reqwest::Response) -> Result<Vec<u8>, ProviderError> {
        self.read_body(response, MAX_PROBE_BODY_BYTES).await
    }

    async fn read_body(
        &self,
        response: reqwest::Response,
        limit_bytes: usize,
    ) -> Result<Vec<u8>, ProviderError> {
        if response
            .content_length()
            .is_some_and(|length| length > limit_bytes as u64)
        {
            return Err(ProviderError::ProbeResponseTooLarge { limit_bytes });
        }

        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| self.map_probe_request_error(error))?;
            if body.len().saturating_add(chunk.len()) > limit_bytes {
                return Err(ProviderError::ProbeResponseTooLarge { limit_bytes });
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn probe_openai(&self) -> Result<ProviderStatus, ProviderError> {
        let mut request = self
            .probe_client
            .get(self.models_url()?)
            .timeout(self.probe_timeout * MODEL_LIST_PATIENCE);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose());
        }

        let response = request
            .send()
            .await
            .map_err(|error| self.map_probe_request_error(error))?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::ProbeHttpStatus {
                status: status.as_u16(),
            });
        }

        let body = self.read_body(response, MAX_MODEL_LIST_BYTES).await?;
        let _ = parse_models_response(&body)?;

        let mut status = self.status();
        status.connected = true;
        status.detail = reachable_detail(&self.model);
        Ok(status)
    }

    /// Reads a usage report with the probe client, its timeout and its bounded
    /// body. The key goes only into the authorization header. A refusal that
    /// means the key has nothing to report gives no report and no error.
    async fn fetch_usage(
        &self,
        source: argentum_domain::usage_refresh::UsageSource,
        url: Url,
        fallback_reply: bool,
    ) -> Result<Option<argentum_domain::UsageReport>, ProviderError> {
        let Some(api_key) = &self.api_key else {
            return Err(ProviderError::InvalidResponse(
                "no key is saved for this provider".into(),
            ));
        };
        let response = self
            .probe_client
            .get(url)
            .timeout(self.probe_timeout)
            .bearer_auth(api_key.expose())
            .send()
            .await
            .map_err(|error| self.map_probe_request_error(error))?;
        let status = response.status();
        if usage_route::refusal_means_nothing(source, status.as_u16()) {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(ProviderError::ProbeHttpStatus {
                status: status.as_u16(),
            });
        }
        let body = self.read_probe_body(response).await?;
        let report = if fallback_reply {
            usage_route::parse_fallback(source, &body)?
        } else {
            usage_route::parse(source, &body)?
        };
        Ok((!report.is_empty()).then_some(report))
    }

    async fn list_openai_models(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        let mut request = self
            .probe_client
            .get(self.models_url()?)
            .timeout(self.probe_timeout * MODEL_LIST_PATIENCE);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose());
        }
        let response = request
            .send()
            .await
            .map_err(|error| self.map_probe_request_error(error))?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::ProbeHttpStatus {
                status: status.as_u16(),
            });
        }
        let body = self.read_body(response, MAX_MODEL_LIST_BYTES).await?;
        let mut models = parse_models_response(&body)?;
        if is_openrouter_route(&self.endpoint) {
            record_listed_reasoning(&self.endpoint, &body);
        }
        self.ask_about_inputs(&mut models).await;
        Ok(models)
    }

    /// Asks what the models take in where the list leaves it out and the same server has
    /// another place that says it. A question that fails leaves the model not known.
    async fn ask_about_inputs(&self, models: &mut Vec<ProviderModel>) {
        if models.iter().all(|model| model.inputs.is_some()) {
            return;
        }
        if is_xai_route(&self.endpoint) {
            let Some(entries) = self.xai_language_models().await else {
                return;
            };
            for model in models.iter_mut().filter(|model| model.inputs.is_none()) {
                model.inputs = entries
                    .iter()
                    .find(|entry| listed_inputs::is_named(entry, &model.id))
                    .and_then(listed_inputs::inputs);
            }
        } else if is_ollama_server(&self.endpoint) {
            let questions = models.iter().take(MAX_MODEL_QUESTIONS);
            let questions: Vec<_> = questions
                .map(|model| self.ollama_model(&model.id))
                .collect();
            let answers: Vec<_> = futures_util::stream::iter(questions)
                .buffered(MODEL_QUESTIONS_AT_ONCE)
                .collect()
                .await;
            for (model, answer) in models.iter_mut().zip(&answers) {
                model.inputs = answer.as_ref().and_then(listed_inputs::ollama_inputs);
            }
            let mut answers = answers.into_iter();
            models.retain(|_| {
                let answer = answers.next().flatten();
                answer.is_none_or(|answer| listed_inputs::ollama_writes_text(&answer))
            });
        }
    }

    async fn ask(&self, request: reqwest::RequestBuilder) -> Option<Vec<u8>> {
        let mut request = request.timeout(self.probe_timeout);
        if let Some(api_key) = &self.api_key {
            request = request.bearer_auth(api_key.expose());
        }
        let response = request.send().await.ok()?;
        if !response.status().is_success() {
            return None;
        }
        self.read_body(response, MAX_MODEL_LIST_BYTES).await.ok()
    }

    /// <https://docs.x.ai/developers/rest-api-reference/inference/models>
    async fn xai_language_models(&self) -> Option<Vec<listed_inputs::Entry>> {
        #[derive(Deserialize)]
        struct Answer {
            models: Vec<listed_inputs::Entry>,
        }
        let url = self.endpoint.join("language-models").ok()?;
        let body = self.ask(self.probe_client.get(url)).await?;
        let answer: Answer = serde_json::from_slice(&body).ok()?;
        Some(answer.models)
    }

    /// <https://docs.ollama.com/api-reference/show-model-details>
    async fn ollama_model(&self, id: &str) -> Option<listed_inputs::Entry> {
        let url = self.endpoint.join("/api/show").ok()?;
        let question = serde_json::json!({ "model": id });
        let body = self
            .ask(self.probe_client.post(url).json(&question))
            .await?;
        serde_json::from_slice(&body).ok()
    }

    async fn stream_openai(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        validate_model_tool_payload(&request)?;
        let selected_model = if request.model.is_empty() {
            self.model.clone()
        } else {
            request.model.clone()
        };
        let context_window_tokens = profile_id_for_endpoint(&self.endpoint)
            .and_then(|profile_id| canonical_context_window(profile_id, &selected_model));
        let session_id = request.continuation_scope.map(|scope| scope.session_id);
        let reasoning_model = selected_model.clone();
        let disable_thinking = request.disable_thinking;
        let mut body = build_chat_request_inner(
            ModelRequest {
                model: selected_model,
                ..request
            },
            self.supports_minimax_reasoning_protocol(),
            self.supports_deepseek_protocol(),
            self.sidecar_protocol,
        )?;
        apply_chat_reasoning(
            &mut body,
            &self.endpoint,
            &reasoning_model,
            disable_thinking,
            self.generic_chat_route(),
        );
        let body = Bytes::from(
            serde_json::to_vec(&body)
                .map_err(|_| ProviderError::InvalidRequest("wire encoding failed"))?,
        );
        self.stream_openai_body(body, context_window_tokens, session_id, sender)
            .await
    }

    /// Sends a chat body. A route that refuses `reasoning_effort` with a 400 that
    /// names the field gets one more send without it, and the model keeps that
    /// memory for the rest of the process. Any other error is returned as it is.
    /// A 400 comes before any event is sent, so nothing reaches the consumer twice.
    async fn stream_openai_body(
        &self,
        body: Bytes,
        context_window_tokens: Option<u64>,
        session_id: Option<uuid::Uuid>,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let result = self
            .stream_openai_body_once(
                body.clone(),
                context_window_tokens,
                session_id,
                sender.clone(),
            )
            .await;
        let refused_effort = matches!(
            &result,
            Err(ProviderError::ApiHttpStatus { status: 400, safe_detail })
                if safe_detail.to_ascii_lowercase().contains("reasoning_effort")
        );
        if !refused_effort {
            return result;
        }
        let Some((model, stripped)) = without_reasoning_effort(&body) else {
            return result;
        };
        remember_reasoning_memory(&REFUSED_REASONING_EFFORT, &self.endpoint, &model);
        self.stream_openai_body_once(stripped, context_window_tokens, session_id, sender)
            .await
    }

    async fn stream_openai_body_once(
        &self,
        body: Bytes,
        context_window_tokens: Option<u64>,
        session_id: Option<uuid::Uuid>,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        if is_opencode_go_route(&self.endpoint) {
            // Go routes and caches by this. It says nothing about who is asking.
            let session = session_id.unwrap_or(self.preparation_binding).to_string();
            headers.insert(
                OPENCODE_SESSION_HEADER,
                HeaderValue::from_str(&session).map_err(|_| ProviderError::StreamSetup)?,
            );
        }
        let build_request = |payload: Bytes, gzipped: bool| {
            let mut headers = headers.clone();
            if gzipped {
                headers.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
            }
            let mut request_builder = self
                .client
                .post(self.completion_url()?)
                .headers(headers)
                .body(payload);
            if let Some(api_key) = &self.api_key {
                request_builder = request_builder.bearer_auth(api_key.expose());
            }
            Ok::<_, ProviderError>(request_builder)
        };
        // Only allowlisted hosts get gzip. Accounting already counted the plain
        // body, so this changes bytes on the wire and nothing else.
        let gzipped = if request_compression::may_gzip_request(&self.endpoint, body.len()) {
            request_compression::gzip(&body)
        } else {
            None
        };
        let gzipped_sent = gzipped.is_some();
        let payload = gzipped.map_or_else(|| body.clone(), Bytes::from);
        // The stream never reconnects. Retry ownership belongs to the runtime,
        // where accounting and cancellation are visible.
        let mut source =
            EventStream::open(build_request(payload, gzipped_sent)?, self.endpoint.clone());
        let mut pending_event = None;
        if gzipped_sent {
            // A host that refuses the encoding gets one plain send, and this
            // endpoint stays plain for the rest of the process.
            let first = source.next().await;
            if request_compression::is_encoding_refusal(first.as_ref()) {
                request_compression::remember_refusal(&self.endpoint);
                source = EventStream::open(build_request(body, false)?, self.endpoint.clone());
            } else {
                pending_event = first;
            }
        }
        let mut response_opened = false;
        let mut saw_terminal_chunk = false;
        let mut response_truncated = false;
        let mut truncated_usage_frames = 0_usize;
        let mut reasoning_filter = TaggedReasoningFilter::new(
            self.hide_tagged_reasoning || self.supports_minimax_reasoning_protocol(),
        );
        let mut explicit_reasoning =
            ExplicitReasoningAccumulator::new(self.initial_reasoning_details_mode());
        let mut explicit_reasoning_tags = ReasoningTagFilter::default();
        let mut usage = usage_accounting::StreamUsage::default();
        let mut local_timing = None;
        let mut tool_calls = ToolCallAccumulator::default();
        let mut served_model_sent = false;
        let deepseek_thinking =
            self.supports_deepseek_protocol() && deepseek_reasoning_effort().is_some();
        let mut continuation = if self.supports_minimax_reasoning_protocol() {
            Some(minimax_continuation::Accumulator::new(
                self.endpoint.as_str(),
                &self.model,
                self.preparation_binding,
            )?)
        } else if deepseek_thinking {
            Some(
                minimax_continuation::Accumulator::new(
                    self.endpoint.as_str(),
                    &self.model,
                    self.preparation_binding,
                )?
                .for_deepseek(),
            )
        } else {
            None
        };
        // Reasoning state is only read back when a reply ends in tool calls.
        // Keep the first reason it could not be kept, and decide at the end.
        let mut continuation_error = None;
        while let Some(event) =
            request_compression::next_event(&mut pending_event, &mut source).await
        {
            match event.map_err(|error| *error) {
                Ok(Event::Open) => {
                    response_opened = true;
                }
                Ok(Event::Message(message)) => {
                    if message.data.trim() == "[DONE]" {
                        break;
                    }
                    if message.data.len() > MAX_STREAM_EVENT_BYTES {
                        return Err(ProviderError::InvalidResponse(
                            "provider stream event exceeded the safety limit".into(),
                        ));
                    }
                    let chunk = parse_chat_completion_chunk(&message.data)?;
                    if !served_model_sent {
                        if let Some(model) = chunk.model.as_deref().filter(|model| {
                            !model.is_empty()
                                && model.len() <= 128
                                && !model.chars().any(char::is_control)
                        }) {
                            served_model_sent = true;
                            sender
                                .send(ProviderEvent::ServedModel(model.to_owned()))
                                .await
                                .map_err(|_| ProviderError::ConsumerClosed)?;
                        }
                    }
                    if response_truncated {
                        truncated_usage_frames += 1;
                        if truncated_usage_frames > MAX_TRUNCATED_USAGE_FRAMES {
                            return Err(ProviderError::InvalidResponse(
                                "terminal usage frames exceeded the safety limit".into(),
                            ));
                        }
                        if !chunk.choices.is_empty() {
                            return Err(ProviderError::InvalidResponse(
                                "provider returned completion data after truncation".into(),
                            ));
                        }
                    }
                    if continuation.is_some()
                        && chunk
                            .model
                            .as_deref()
                            .is_some_and(|model| model != self.model)
                    {
                        return Err(ProviderError::InvalidResponse(
                            "MiniMax response model binding changed".into(),
                        ));
                    }
                    if chunk.choices.len() > 1 {
                        return Err(ProviderError::InvalidResponse(
                            "provider returned multiple completion choices".into(),
                        ));
                    }
                    if let Some(timing) = chunk
                        .timings
                        .as_ref()
                        .and_then(local_speed::llama_cpp_timing)
                    {
                        local_timing = Some(timing);
                    }
                    if let Some(chunk_usage) = chunk.usage {
                        let final_report = chunk.choices.is_empty()
                            || chunk
                                .choices
                                .iter()
                                .any(|choice| choice.finish_reason.is_some());
                        match usage.accept(chunk_usage, final_report) {
                            Ok(Some(observed)) => sender
                                .send(ProviderEvent::UsageObservation(observed))
                                .await
                                .map_err(|_| ProviderError::ConsumerClosed)?,
                            Ok(None) => {}
                            Err(error) => {
                                sender
                                    .send(ProviderEvent::UsageUncertain)
                                    .await
                                    .map_err(|_| ProviderError::ConsumerClosed)?;
                                return Err(error);
                            }
                        }
                    }
                    for choice in chunk.choices {
                        if let Some(Err(error)) = continuation.as_mut().map(|state| {
                            state.push(
                                chunk.id.as_deref(),
                                &choice.delta,
                                choice.finish_reason.as_deref(),
                            )
                        }) {
                            continuation = None;
                            continuation_error = Some(error);
                        }
                        if let Some(finish_reason) = choice.finish_reason.as_deref() {
                            match finish_reason {
                                "stop" | "tool_calls" => saw_terminal_chunk = true,
                                "length" => {
                                    saw_terminal_chunk = true;
                                    response_truncated = true;
                                }
                                "content_filter" => {
                                    return Err(ProviderError::InvalidResponse(
                                        "provider response was filtered".into(),
                                    ));
                                }
                                _ => {
                                    return Err(ProviderError::InvalidResponse(
                                        "provider returned an unsupported finish reason".into(),
                                    ));
                                }
                            }
                        }
                        let reasoning = merge_explicit_reasoning(
                            choice.delta.reasoning_content.or(choice.delta.reasoning),
                            choice.delta.reasoning_details,
                        )?;
                        if let Some(reasoning) = reasoning {
                            let delta = match reasoning {
                                ReasoningFragment::Delta(delta) => {
                                    explicit_reasoning.push_delta(&delta)?
                                }
                                ReasoningFragment::Details(value) => {
                                    explicit_reasoning.push_details(&value)?
                                }
                            };
                            let delta = explicit_reasoning_tags.push(&delta);
                            if !delta.is_empty() {
                                sender
                                    .send(ProviderEvent::ReasoningDelta(delta))
                                    .await
                                    .map_err(|_| ProviderError::ConsumerClosed)?;
                            }
                        }
                        if let Some(content) = choice.delta.content {
                            let split = reasoning_filter.push(&content)?;
                            if !split.reasoning.is_empty() {
                                sender
                                    .send(ProviderEvent::ReasoningDelta(split.reasoning))
                                    .await
                                    .map_err(|_| ProviderError::ConsumerClosed)?;
                            }
                            if !split.visible.is_empty() {
                                sender
                                    .send(ProviderEvent::Delta(split.visible))
                                    .await
                                    .map_err(|_| ProviderError::ConsumerClosed)?;
                            }
                        }
                        tool_calls.push(choice.delta.tool_calls)?;
                    }
                }
                Err(reqwest_eventsource::Error::StreamEnded) if saw_terminal_chunk => break,
                Err(reqwest_eventsource::Error::InvalidStatusCode(status, response)) => {
                    let retry_after_ms = parse_retry_after(response.headers().get(RETRY_AFTER));
                    let safe_detail =
                        read_safe_provider_error_detail(response, self.api_key.as_ref()).await;
                    if matches!(status.as_u16(), 429 | 503)
                        || (status.as_u16() == 529 && self.supports_minimax_reasoning_protocol())
                    {
                        return Err(transient_status_error(
                            status.as_u16(),
                            retry_after_ms,
                            safe_detail,
                        ));
                    }
                    return Err(ProviderError::ApiHttpStatus {
                        status: status.as_u16(),
                        safe_detail,
                    });
                }
                Err(reqwest_eventsource::Error::Transport(_)) if !response_opened => {
                    return Err(ProviderError::PreDispatchConnection);
                }
                Err(error) => return Err(error.into()),
            }
        }
        if !saw_terminal_chunk {
            return Err(ProviderError::InvalidResponse(
                "provider stream ended without a terminal finish reason".into(),
            ));
        }
        if response_truncated {
            // A terminal length frame can precede the provider's usage-only
            // frame. Retain trustworthy accounting, but never complete partial
            // calls, publish reusable continuation state, or report success.
            let report = match usage.complete_components(context_window_tokens) {
                Some(usage) => {
                    let report = ResponseTruncation {
                        finish_reason: Some("length".into()),
                        input_tokens: Some(usage.input_tokens),
                        output_tokens: Some(usage.output_tokens),
                        reasoning_tokens: usage.reasoning_tokens,
                        context_limit_tokens: context_window_tokens,
                        ..ResponseTruncation::default()
                    };
                    sender
                        .send(ProviderEvent::Usage(usage))
                        .await
                        .map_err(|_| ProviderError::ConsumerClosed)?;
                    report
                }
                None => ResponseTruncation {
                    finish_reason: Some("length".into()),
                    context_limit_tokens: context_window_tokens,
                    ..ResponseTruncation::default()
                },
            };
            return Err(ProviderError::ResponseTruncated(Box::new(report)));
        }
        let trailing = reasoning_filter.finish()?;
        let explicit_trailing = explicit_reasoning_tags.finish()?;
        if !explicit_trailing.is_empty() {
            sender
                .send(ProviderEvent::ReasoningDelta(explicit_trailing))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        if !trailing.reasoning.is_empty() {
            sender
                .send(ProviderEvent::ReasoningDelta(trailing.reasoning))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        if !trailing.visible.is_empty() {
            sender
                .send(ProviderEvent::Delta(trailing.visible))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        let calls = tool_calls.finish()?;
        let completed_continuation = settle_continuation(continuation, continuation_error, &calls)?;
        for call in calls {
            sender
                .send(ProviderEvent::ToolCall(call))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        if let Some(timing) = local_timing {
            sender
                .send(ProviderEvent::LocalTiming(timing))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        if let Some(usage) = usage.complete_components(context_window_tokens) {
            sender
                .send(ProviderEvent::Usage(usage))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        if let Some(state) = completed_continuation {
            sender
                .send(ProviderEvent::AssistantContinuation(Box::new(state)))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        sender
            .send(ProviderEvent::Completed)
            .await
            .map_err(|_| ProviderError::ConsumerClosed)
    }
}

/// The reasoning state of a finished reply. A reply that ends in tool calls
/// needs it, because the next request must send it back, so a problem with it
/// fails the run with the reason. A final answer never sends it back, so a
/// problem only drops the state and the answer is kept.
fn settle_continuation(
    continuation: Option<minimax_continuation::Accumulator>,
    error: Option<ProviderError>,
    calls: &[ModelToolCall],
) -> Result<Option<MinimaxAssistantState>, ProviderError> {
    let result = match (continuation, error) {
        (_, Some(error)) => Err(error),
        (Some(state), None) => state.finish(calls).map(Some),
        (None, None) => Ok(None),
    };
    match result {
        Err(_) if calls.is_empty() => Ok(None),
        result => result,
    }
}

const ARGENTUM_USER_AGENT: &str = concat!("argentum/", env!("CARGO_PKG_VERSION"));
const OPENCODE_SESSION_HEADER: &str = "x-opencode-session";

/// OpenRouter's API. Only this host gets the app attribution headers.
fn is_openrouter_route(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("openrouter.ai")
        && endpoint.port_or_known_default() == Some(443)
        && endpoint.path().trim_end_matches('/') == "/api/v1"
}

/// The two optional attribution headers OpenRouter documents
/// (<https://openrouter.ai/docs/api-reference/overview>). They name the app and
/// nothing about the user, the machine or the conversation.
fn openrouter_attribution_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-title", HeaderValue::from_static("Argentum"));
    headers.insert(
        "http-referer",
        HeaderValue::from_static("https://ag064.eu/argentum"),
    );
    headers
}

fn is_opencode_go_route(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("opencode.ai")
        && endpoint.port_or_known_default() == Some(443)
        && endpoint.path().trim_end_matches('/') == "/inference/go/openai/v1"
}

/// DeepSeek itself, or DeepSeek's models through OpenCode Go. Both take the same
/// thinking settings and need reasoning replayed across tool calls.
fn is_deepseek_route(endpoint: &Url, model: &str) -> bool {
    let direct = endpoint.scheme() == "https"
        && endpoint.host_str() == Some("api.deepseek.com")
        && endpoint.port_or_known_default() == Some(443);
    direct || (is_opencode_go_route(endpoint) && model.starts_with("deepseek-"))
}

fn is_xai_route(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("api.x.ai")
        && endpoint.port_or_known_default() == Some(443)
        && endpoint.path().trim_end_matches('/') == "/v1"
}

/// A server of Ollama: the port it uses everywhere, or its own hosted one.
fn is_ollama_server(endpoint: &Url) -> bool {
    let path = endpoint.path().trim_end_matches('/') == "/v1";
    let hosted = endpoint.scheme() == "https" && endpoint.host_str() == Some("ollama.com");
    path && (hosted || endpoint.port() == Some(11_434))
}

/// OpenAI's own API, where Chat Completions takes `reasoning_effort`.
fn is_openai_route(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("api.openai.com")
        && endpoint.port_or_known_default() == Some(443)
        && endpoint.path().trim_end_matches('/') == "/v1"
}

fn is_minimax_continuation_origin(endpoint: &Url) -> bool {
    endpoint.scheme() == "https"
        && endpoint.host_str() == Some("api.minimax.io")
        && endpoint.port_or_known_default() == Some(443)
        && endpoint.path().trim_end_matches('/') == "/v1"
}

/// The same chat body without `reasoning_effort`, and the model it was for.
/// `None` when the body has no such field.
fn without_reasoning_effort(body: &Bytes) -> Option<(String, Bytes)> {
    let mut value: serde_json::Value = serde_json::from_slice(body).ok()?;
    let object = value.as_object_mut()?;
    object.get("reasoning_effort")?;
    let model = object.get("model")?.as_str()?.to_owned();
    object.remove("reasoning_effort");
    let stripped = serde_json::to_vec(&value).ok()?;
    Some((model, Bytes::from(stripped)))
}

/// Remembers which OpenRouter models its list says do not reason. A model that
/// now lists `reasoning`, or has effort levels, is taken off the memory again.
/// A list without `supported_parameters` says nothing, so nothing changes.
fn record_listed_reasoning(endpoint: &Url, body: &[u8]) {
    let Ok(response) = serde_json::from_slice::<ModelsResponse>(body) else {
        return;
    };
    let mut listed = LISTED_WITHOUT_REASONING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for model in response.data.iter().take(MAX_PROBE_MODELS) {
        if model.supported_parameter_names().is_none() {
            continue;
        }
        let key = reasoning_memory_key(endpoint, &model.id);
        if model.thinking_levels().is_empty() {
            if listed.len() < MAX_REASONING_MEMORY_ENTRIES {
                listed.insert(key);
            }
        } else {
            listed.remove(&key);
        }
    }
}

#[async_trait]
impl ModelProvider for OpenAiCompatibleProvider {
    fn prepare_request(
        &self,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: ModelRequest,
    ) -> Result<PreparedProviderRequest, ProviderError> {
        self.prepare_compatible_request(profile, budget, request)
    }

    async fn validate_request(
        &self,
        request: &ModelRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        if self.sidecar_protocol {
            return self.validate_sidecar_request(request).await;
        }
        validate_model_tool_payload(request)?;
        Ok(ProviderRequestValidation {
            exact_input_tokens: None,
            context_tokens: None,
            output_limit: request.output_limit,
            representation_fingerprint: None,
            runtime_fingerprint: None,
        })
    }

    async fn validate_prepared_request(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        if self.sidecar_protocol {
            return self.validate_request(prepared.request()).await;
        }
        let _ = self.prepared_compatible_body(prepared)?;
        Ok(ProviderRequestValidation {
            exact_input_tokens: None,
            context_tokens: None,
            output_limit: prepared.request.output_limit,
            representation_fingerprint: None,
            runtime_fingerprint: None,
        })
    }
    fn id(&self) -> &'static str {
        match self.kind {
            ProviderKind::OpenAiCompatible => "openai-compatible",
            ProviderKind::Anthropic => "anthropic-compatible",
            ProviderKind::LocalLmStudio => "lm-studio",
            ProviderKind::LocalLlamaCpp => "llama-cpp",
            ProviderKind::Unknown => "unknown-compatible",
        }
    }

    fn status(&self) -> ProviderStatus {
        ProviderStatus {
            profile_id: self.id().into(),
            kind: self.kind,
            label: self.label.into(),
            endpoint: public_endpoint(&self.endpoint),
            connected: false,
            detail: configured_model_detail(&self.model),
        }
    }

    async fn probe(&self) -> Result<ProviderStatus, ProviderError> {
        self.probe_openai().await
    }

    async fn list_models(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        self.list_openai_models().await
    }

    async fn usage_report(&self) -> Result<Option<argentum_domain::UsageReport>, ProviderError> {
        let Some(source) = usage_route::for_endpoint(&self.endpoint) else {
            return Ok(None);
        };
        let url = usage_route::url(source, &self.endpoint)?;
        match self.fetch_usage(source, url, false).await {
            // A key that cannot read the account credits can still read its own
            // spending limit and use.
            Err(ProviderError::ProbeHttpStatus {
                status: 401 | 403 | 404,
            }) => match usage_route::fallback_url(source, &self.endpoint)? {
                Some(fallback) => self.fetch_usage(source, fallback, true).await,
                None => Err(ProviderError::ProbeHttpStatus { status: 403 }),
            },
            other => other,
        }
    }

    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.stream_openai(request, sender).await
    }

    async fn stream_prepared_validated_with_cancellation(
        &self,
        prepared: &PreparedProviderRequest,
        _expected: &ProviderRequestValidation,
        sender: mpsc::Sender<ProviderEvent>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        if cancellation.is_cancelled() {
            return Err(ProviderError::RequestCancelled);
        }
        if self.sidecar_protocol {
            return self
                .stream_validated_with_cancellation(
                    prepared.request().clone(),
                    _expected,
                    sender,
                    cancellation,
                )
                .await;
        }
        let body = self.prepared_compatible_body(prepared)?;
        let context_window_tokens = profile_id_for_endpoint(&self.endpoint)
            .and_then(|profile_id| canonical_context_window(profile_id, &prepared.request.model));
        let session_id = prepared
            .request
            .continuation_scope
            .map(|scope| scope.session_id);
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => Err(ProviderError::RequestCancelled),
            result = self.stream_openai_body(body, context_window_tokens, session_id, sender) => result,
        }
    }

    #[cfg(feature = "test-support")]
    fn build_prepared_transport_request_for_test(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        let body = self.prepared_compatible_body(prepared)?;
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let built = self
            .client
            .post(self.completion_url()?)
            .headers(headers)
            .body(body)
            .build()?;
        let content_type = built
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let body = built
            .body()
            .and_then(reqwest::Body::as_bytes)
            .ok_or(ProviderError::StreamSetup)?
            .to_vec();
        Ok((body, content_type))
    }

    #[cfg(feature = "test-support")]
    fn build_legacy_transport_request_for_test(
        &self,
        request: ModelRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        self.build_legacy_transport_request(request)
    }
}

pub struct LocalLmStudioProvider {
    inner: OpenAiCompatibleProvider,
}

impl LocalLmStudioProvider {
    pub fn new(endpoint: impl AsRef<str>, model: impl Into<String>) -> Result<Self, ProviderError> {
        Ok(Self {
            inner: OpenAiCompatibleProvider::new(
                endpoint,
                model,
                None,
                ProviderKind::LocalLmStudio,
                "LM Studio",
            )?,
        })
    }

    fn native_models_url(&self) -> Result<Url, ProviderError> {
        let mut endpoint = self.inner.endpoint.clone();
        endpoint.set_path("/api/v1/models");
        endpoint.set_query(None);
        endpoint.set_fragment(None);
        if !matches!(endpoint.scheme(), "http" | "https") || endpoint.host_str().is_none() {
            return Err(ProviderError::UnsafeProbeEndpoint {
                reason: "the LM Studio endpoint must use HTTP or HTTPS with a host",
            });
        }
        Ok(endpoint)
    }

    async fn list_native_models(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        let response = match self
            .inner
            .probe_client
            .get(self.native_models_url()?)
            .timeout(self.inner.probe_timeout)
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => response,
            Ok(_) | Err(_) => return self.inner.list_openai_models().await,
        };
        let body = self.inner.read_body(response, MAX_MODEL_LIST_BYTES).await?;
        match parse_lm_studio_models_response(&body) {
            Ok(models) => Ok(models),
            Err(ProviderError::InvalidResponse(_)) => self.inner.list_openai_models().await,
            Err(error) => Err(error),
        }
    }
}

#[async_trait]
impl ModelProvider for LocalLmStudioProvider {
    fn prepare_request(
        &self,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: ModelRequest,
    ) -> Result<PreparedProviderRequest, ProviderError> {
        self.inner.prepare_request(profile, budget, request)
    }

    async fn validate_prepared_request(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        self.inner.validate_prepared_request(prepared).await
    }

    fn id(&self) -> &'static str {
        self.inner.id()
    }

    fn status(&self) -> ProviderStatus {
        self.inner.status()
    }

    async fn probe(&self) -> Result<ProviderStatus, ProviderError> {
        self.inner.probe().await
    }

    async fn list_models(&self) -> Result<Vec<ProviderModel>, ProviderError> {
        self.list_native_models().await
    }

    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.inner.stream(request, sender).await
    }

    async fn stream_prepared_validated_with_cancellation(
        &self,
        prepared: &PreparedProviderRequest,
        expected: &ProviderRequestValidation,
        sender: mpsc::Sender<ProviderEvent>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        self.inner
            .stream_prepared_validated_with_cancellation(prepared, expected, sender, cancellation)
            .await
    }

    #[cfg(feature = "test-support")]
    fn build_prepared_transport_request_for_test(
        &self,
        prepared: &PreparedProviderRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        self.inner
            .build_prepared_transport_request_for_test(prepared)
    }

    #[cfg(feature = "test-support")]
    fn build_legacy_transport_request_for_test(
        &self,
        request: ModelRequest,
    ) -> Result<(Vec<u8>, Option<String>), ProviderError> {
        self.inner.build_legacy_transport_request(request)
    }
}

#[derive(Clone, Default)]
pub struct ProviderRegistry {
    providers: Arc<BTreeMap<String, Arc<dyn ModelProvider>>>,
    credentials: ProviderCredentials,
    chatgpt_auth: Option<chatgpt_auth::ChatGptAuth>,
    local_runtime: Option<Arc<LocalRuntimeModule>>,
    android_inference: Option<Arc<AsyncMutex<argentum_android_inference::AndroidInferenceModule>>>,
    local_backend: local_backend::LocalBackendSlot,
    backend_changes: Arc<AsyncMutex<()>>,
    android_foreground_stop: Arc<RwLock<Option<AndroidForegroundStop>>>,
}

impl std::fmt::Debug for ProviderRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderRegistry")
            .field("providers", &self.providers.keys().collect::<Vec<_>>())
            .field("credentials", &self.credentials)
            .field("local_runtime_configured", &self.local_backend.configured())
            .finish()
    }
}

impl ProviderRegistry {
    fn annotate_capability_status(
        &self,
        profile: &ProviderProfile,
        mut status: ProviderStatus,
    ) -> ProviderStatus {
        if let Ok(resolution) = self.resolve_capabilities(profile) {
            let coding = if resolution.supports_coding() {
                "supported by the configured adapter; runtime validation is required at dispatch"
            } else {
                resolution.detail
            };
            if !status.detail.is_empty() {
                status.detail.push_str("; ");
            }
            status.detail.push_str("Coding workflow: ");
            status.detail.push_str(coding);
        }
        status
    }

    /// Resolve configured adapter capabilities without contacting a provider or
    /// starting/loading a local backend. Dispatch performs the runtime checks.
    pub fn resolve_capabilities(
        &self,
        profile: &ProviderProfile,
    ) -> Result<ProviderCapabilityResolution, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        Ok(capabilities::resolve_provider_capabilities(
            &profile,
            self.local_backend.identity(),
        ))
    }

    pub fn cached_local_model_identity(
        &self,
        profile: &ProviderProfile,
    ) -> Option<(String, String)> {
        if profile.kind != ProviderKind::LocalLlamaCpp
            || self.local_backend.identity().backend_id != Some("llama.cpp.sidecar")
        {
            return None;
        }
        self.local_runtime
            .as_ref()?
            .cached_model_identity(&profile.model)
    }

    pub fn account_request(
        &self,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: &ModelRequest,
    ) -> Result<argentum_domain::context_budget::RequestAccounting, ProviderError> {
        let resolution = self.resolve_capabilities(profile)?;
        if resolution.capabilities.context_accounting != CapabilitySupport::Supported {
            return Err(ProviderError::ContextAccountingUnsupported(
                resolution.detail,
            ));
        }
        if resolution.identity.local_backend_id == Some("llama.cpp.sidecar") {
            return sidecar_protocol::account_request(profile, budget, request);
        }
        if profile.id == "chatgpt" {
            return chatgpt::ChatGptProvider::account_request(profile, budget, request);
        }
        account_chat_request(profile, budget, request)
    }

    pub fn prepare_request(
        &self,
        provider: &dyn ModelProvider,
        profile: &ProviderProfile,
        budget: &argentum_domain::context_budget::ModelBudget,
        request: ModelRequest,
    ) -> Result<PreparedProviderRequest, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        let resolution = self.resolve_capabilities(&profile)?;
        if resolution.capabilities.context_accounting != CapabilitySupport::Supported {
            return Err(ProviderError::ContextAccountingUnsupported(
                resolution.detail,
            ));
        }
        if resolution.identity.local_backend_id == Some("llama.cpp.sidecar") {
            let accounting = sidecar_protocol::account_request(&profile, budget, &request)?;
            return Ok(PreparedProviderRequest::raw(request, accounting));
        }
        provider.prepare_request(&profile, budget, request)
    }
    pub fn with_credentials(credentials: ProviderCredentials) -> Self {
        Self {
            providers: Arc::default(),
            credentials,
            chatgpt_auth: None,
            local_runtime: None,
            android_inference: None,
            local_backend: local_backend::LocalBackendSlot::default(),
            backend_changes: Arc::default(),
            android_foreground_stop: Arc::default(),
        }
    }

    pub fn with_local_runtime(mut self, runtime: Arc<LocalRuntimeModule>) -> Self {
        self.local_runtime = Some(runtime);
        self.configure_builtin_backend();
        self
    }

    pub fn with_chatgpt_auth(
        mut self,
        store: Arc<dyn argentum_platform::SecretStore>,
    ) -> Result<Self, ProviderError> {
        self.chatgpt_auth = Some(chatgpt_auth::ChatGptAuth::new(store).map_err(|_| {
            ProviderError::CredentialsRequired {
                provider_id: "chatgpt".into(),
            }
        })?);
        Ok(self)
    }

    pub fn with_android_inference(
        mut self,
        runtime: Arc<AsyncMutex<argentum_android_inference::AndroidInferenceModule>>,
    ) -> Self {
        self.android_inference = Some(runtime);
        self.configure_builtin_backend();
        self
    }

    pub fn local_runtime_configured(&self) -> bool {
        self.local_backend.configured()
    }

    pub fn local_backend_status(&self) -> LocalBackendStatus {
        self.local_backend.status()
    }

    pub fn set_android_foreground_stop(
        &self,
        stop: AndroidForegroundStop,
    ) -> Result<(), ProviderError> {
        *self
            .android_foreground_stop
            .write()
            .map_err(|_| ProviderError::LocalRuntimeLifecycleFailed)? = Some(stop);
        Ok(())
    }

    pub fn builtin_local_backend_id(&self) -> Option<&'static str> {
        if self.android_inference.is_some() {
            Some("llama.cpp.android")
        } else if self.local_runtime.is_some() {
            Some("llama.cpp.sidecar")
        } else {
            None
        }
    }

    pub async fn local_backend_lease(&self, id: &str) -> Result<LocalBackendLease, ProviderError> {
        self.local_backend.lease(id).await
    }

    pub async fn set_builtin_backend_enabled(&self, enabled: bool) -> Result<(), ProviderError> {
        let _change = self.backend_changes.lock().await;
        if let Some(runtime) = &self.android_inference {
            let status = self.local_backend.status();
            let worker_started = runtime.lock().await.is_running();
            if status.configured == enabled
                && !status.recovery_pending
                && !status.changing
                && (!enabled || worker_started)
            {
                return Ok(());
            }
            if !enabled {
                return self
                    .local_backend
                    .replace(None, CancellationToken::new())
                    .await;
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = runtime;
                return Err(ProviderError::LocalCapabilityUnsupported {
                    capability: "Android worker restart on this target",
                });
            }
            #[cfg(target_os = "android")]
            {
                self.local_backend
                    .shutdown(CancellationToken::new())
                    .await?;
                runtime
                    .lock()
                    .await
                    .restart()
                    .map_err(android_local::map_inference_error)?;
                let replacement = Arc::new(AndroidLlamaCppBackend {
                    runtime: runtime.clone(),
                    sidecar: self.local_runtime.clone(),
                    foreground_stop: self.android_foreground_stop.clone(),
                });
                if let Err(error) = self
                    .local_backend
                    .replace(Some(replacement), CancellationToken::new())
                    .await
                {
                    runtime
                        .lock()
                        .await
                        .shutdown()
                        .await
                        .map_err(android_local::map_inference_error)?;
                    return Err(error);
                }
                return Ok(());
            }
        }
        let runtime = self
            .local_runtime
            .as_ref()
            .ok_or(ProviderError::ProviderNotConfigured {
                provider_id: "local-backend".into(),
            })?;
        let status = self.local_backend.status();
        if status.configured == enabled && !status.recovery_pending && !status.changing {
            return Ok(());
        }
        let replacement: Option<Arc<dyn LocalInferenceBackend>> = if enabled {
            Some(Arc::new(LlamaCppSidecarBackend(runtime.clone())))
        } else {
            None
        };
        self.local_backend
            .replace(replacement, CancellationToken::new())
            .await
    }

    fn configure_builtin_backend(&mut self) {
        if let Some(runtime) = &self.android_inference {
            self.local_backend =
                local_backend::LocalBackendSlot::new(Arc::new(AndroidLlamaCppBackend {
                    runtime: runtime.clone(),
                    sidecar: self.local_runtime.clone(),
                    foreground_stop: self.android_foreground_stop.clone(),
                }));
        } else if let Some(runtime) = &self.local_runtime {
            self.local_backend = local_backend::LocalBackendSlot::new(Arc::new(
                LlamaCppSidecarBackend(runtime.clone()),
            ));
        }
    }

    /// Configure a trusted backend before sharing the registry with a host.
    pub fn with_local_backend(mut self, backend: Arc<dyn LocalInferenceBackend>) -> Self {
        self.local_runtime = None;
        self.android_inference = None;
        self.local_backend = local_backend::LocalBackendSlot::new(backend);
        self
    }

    /// Drain active calls, retire the old backend and publish its replacement.
    /// All registry clones share this slot. This does not install or activate artifacts.
    /// Supply a dormant replacement; its caller retains ownership until accepted.
    /// Drive this future to completion so shutdown can finish or retain recovery state.
    pub async fn replace_local_backend(
        &self,
        backend: Option<Arc<dyn LocalInferenceBackend>>,
        cancellation: CancellationToken,
    ) -> Result<(), ProviderError> {
        let _change = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err(ProviderError::RequestCancelled),
            guard = self.backend_changes.lock() => guard,
        };
        self.local_backend.replace(backend, cancellation).await
    }

    pub async fn shutdown(&self, cancellation: CancellationToken) -> Result<(), ProviderError> {
        let _change = self.backend_changes.lock().await;
        self.local_backend.shutdown(cancellation).await
    }

    pub fn set_credential(
        &self,
        profile_id: impl AsRef<str>,
        api_key: SecretValue,
    ) -> Result<(), ProviderError> {
        self.credentials.insert(profile_id, api_key)
    }

    pub fn clear_credential(&self, profile_id: &str) -> bool {
        self.credentials.remove(profile_id)
    }

    pub fn credential_configured(&self, profile_id: &str) -> bool {
        if profile_id == "chatgpt" {
            return self
                .chatgpt_auth
                .as_ref()
                .is_some_and(|auth| auth.configured());
        }
        self.credentials.contains_profile(profile_id)
    }

    /// Reads one custom usage source the owner added, with the key saved for
    /// its slot when there is one. The key goes only into the authorization
    /// header of this one request, to the exact address the owner entered. No
    /// redirect is followed, and the reply is bounded to 1 MiB.
    pub async fn read_usage_source(
        &self,
        source: &argentum_domain::usage_settings::UsageSourceConfig,
    ) -> Result<argentum_domain::UsageReport, ProviderError> {
        let url = custom_usage::checked_url(source)?;
        let mut client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(USAGE_SOURCE_TIMEOUT)
            .user_agent(ARGENTUM_USER_AGENT);
        if custom_usage::is_loopback(&url) {
            client = client.no_proxy();
        }
        let mut request = client
            .build()?
            .get(url)
            .timeout(USAGE_SOURCE_TIMEOUT)
            .header(reqwest::header::ACCEPT, "application/json");
        if let Some(key) = self.credentials.for_profile(&source.id) {
            request = request.bearer_auth(key.expose());
        }
        let timeout_error = |error: reqwest::Error| {
            if error.is_timeout() {
                ProviderError::ProbeTimeout {
                    timeout_ms: duration_millis(USAGE_SOURCE_TIMEOUT),
                }
            } else {
                ProviderError::Http(error.without_url())
            }
        };
        let response = request.send().await.map_err(timeout_error)?;
        let status = response.status();
        if !status.is_success() {
            return Err(ProviderError::ProbeHttpStatus {
                status: status.as_u16(),
            });
        }
        let limit = custom_usage::MAX_SOURCE_BODY_BYTES;
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(ProviderError::ProbeResponseTooLarge { limit_bytes: limit });
        }
        let mut body = Vec::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(timeout_error)?;
            if body.len().saturating_add(chunk.len()) > limit {
                return Err(ProviderError::ProbeResponseTooLarge { limit_bytes: limit });
            }
            body.extend_from_slice(&chunk);
        }
        custom_usage::parse(&body)
    }

    pub fn register<P>(&mut self, provider: P)
    where
        P: ModelProvider + 'static,
    {
        let mut providers = (*self.providers).clone();
        providers.insert(provider.id().to_owned(), Arc::new(provider));
        self.providers = Arc::new(providers);
    }

    pub fn statuses(&self) -> Vec<ProviderStatus> {
        self.providers
            .values()
            .map(|provider| sanitize_provider_status(provider.status()))
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn ModelProvider>> {
        self.providers.get(id).cloned()
    }

    pub fn status(&self, id: &str) -> Option<ProviderStatus> {
        self.providers
            .get(id)
            .map(|provider| sanitize_provider_status(provider.status()))
    }

    pub async fn probe(&self, id: &str) -> Result<ProviderStatus, ProviderError> {
        let provider =
            self.providers
                .get(id)
                .ok_or_else(|| ProviderError::ProviderNotConfigured {
                    provider_id: display_provider_id(id),
                })?;
        provider.probe().await.map(sanitize_provider_status)
    }

    pub fn provider_for_profile(
        &self,
        profile: &ProviderProfile,
    ) -> Result<Arc<dyn ModelProvider>, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        if profile.id == "chatgpt" {
            return Ok(Arc::new(chatgpt::ChatGptProvider::new(
                &profile,
                self.chatgpt_auth
                    .clone()
                    .ok_or_else(|| ProviderError::CredentialsRequired {
                        provider_id: "chatgpt".into(),
                    })?,
            )?));
        }
        match profile.kind {
            ProviderKind::LocalLlamaCpp => match self.get(&profile.id) {
                Some(provider) => Ok(provider),
                None => self.local_backend.bind(&profile),
            },
            ProviderKind::LocalLmStudio => {
                if profile.id == "lm-studio" {
                    ProviderPreset::LmStudio.build_provider(&profile, None)
                } else {
                    Ok(Arc::new(LocalLmStudioProvider::new(
                        &profile.endpoint,
                        &profile.model,
                    )?))
                }
            }
            ProviderKind::OpenAiCompatible => match self.get(&profile.id) {
                Some(provider) => Ok(provider),
                None => {
                    if let Some(preset) = ProviderPreset::parse(&profile.id) {
                        return preset
                            .build_provider(&profile, self.credentials.for_profile(&profile.id));
                    }
                    let api_key = self.credentials.for_profile(&profile.id);
                    if is_canonical_hosted_profile_id(&profile.id) && api_key.is_none() {
                        return Err(ProviderError::CredentialsRequired {
                            provider_id: profile.id,
                        });
                    }
                    if api_key.is_some() && is_canonical_hosted_profile_id(&profile.id) {
                        validate_hosted_credential_origin(&profile)?;
                    }
                    let hide_tagged_reasoning = matches!(
                        profile.id.as_str(),
                        "minimax" | "deepseek" | "opencode-go" | "opencode-zen"
                    );
                    Ok(Arc::new(
                        OpenAiCompatibleProvider::new(
                            &profile.endpoint,
                            &profile.model,
                            api_key,
                            ProviderKind::OpenAiCompatible,
                            "OpenAI compatible",
                        )?
                        .with_hidden_tagged_reasoning(hide_tagged_reasoning),
                    ))
                }
            },
            ProviderKind::Anthropic => match self.get(&profile.id) {
                Some(provider) => Ok(provider),
                None => match ProviderPreset::parse(&profile.id) {
                    Some(preset) if preset.info().kind == ProviderKind::Anthropic => {
                        preset.build_provider(&profile, self.credentials.for_profile(&profile.id))
                    }
                    _ => Err(ProviderError::CredentialsRequired {
                        provider_id: profile.id,
                    }),
                },
            },
            ProviderKind::Unknown => {
                self.get(&profile.id)
                    .ok_or_else(|| ProviderError::UnsupportedProviderKind {
                        provider_id: profile.id,
                    })
            }
        }
    }

    pub fn status_for_profile(
        &self,
        profile: &ProviderProfile,
    ) -> Result<ProviderStatus, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        if !matches!(
            profile.kind,
            ProviderKind::LocalLmStudio | ProviderKind::LocalLlamaCpp
        ) {
            if let Some(provider) = self.get(&profile.id) {
                let mut status = sanitize_provider_status(provider.status());
                status.profile_id = profile.id.clone();
                status.kind = profile.kind;
                status.label = profile.label.clone();
                status.endpoint = profile.endpoint.clone();
                return Ok(self.annotate_capability_status(&profile, status));
            }
        }
        if profile.kind == ProviderKind::LocalLlamaCpp {
            let provider = self.provider_for_profile(&profile)?;
            let mut status = sanitize_provider_status(provider.status());
            status.profile_id = profile.id.clone();
            status.kind = profile.kind;
            status.label = profile.label.clone();
            status.endpoint = profile.endpoint.clone();
            return Ok(self.annotate_capability_status(&profile, status));
        }
        let detail = match profile.kind {
            ProviderKind::OpenAiCompatible
                if profile.id == "chatgpt" && !self.credential_configured("chatgpt") =>
            {
                "ChatGPT browser sign-in required; no API key".into()
            }
            ProviderKind::Anthropic => "Credentials required; profile saved".into(),
            ProviderKind::OpenAiCompatible
                if is_canonical_hosted_profile_id(&profile.id)
                    && !self.credentials.contains_profile(&profile.id) =>
            {
                "Credentials required; profile saved".into()
            }
            ProviderKind::Unknown => "Provider type unavailable".into(),
            _ => configured_model_detail(&profile.model),
        };
        Ok(self.annotate_capability_status(
            &profile,
            ProviderStatus {
                profile_id: profile.id.clone(),
                kind: profile.kind,
                label: profile.label.clone(),
                endpoint: profile.endpoint.clone(),
                connected: false,
                detail,
            },
        ))
    }

    pub async fn probe_profile(
        &self,
        profile: &ProviderProfile,
    ) -> Result<ProviderStatus, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        let provider = self.provider_for_profile(&profile)?;
        let mut status = sanitize_provider_status(provider.probe().await?);
        status.kind = profile.kind;
        status.profile_id = profile.id.clone();
        status.label = profile.label.clone();
        status.endpoint = profile.endpoint.clone();
        Ok(self.annotate_capability_status(&profile, status))
    }

    pub async fn list_models_for_profile(
        &self,
        profile: &ProviderProfile,
    ) -> Result<Vec<ProviderModel>, ProviderError> {
        let profile = normalize_provider_profile(profile.clone())?;
        let provider = self.provider_for_profile(&profile)?;
        let raw = provider.list_models().await?;
        let mut models = if profile.id == "chatgpt" {
            if raw.len() > MAX_PROBE_MODELS {
                return Err(ProviderError::InvalidResponse(
                    "ChatGPT catalogue exceeded the safety limit".into(),
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            let mut ordered = Vec::new();
            for model in raw {
                for model in sanitize_provider_models(vec![model])? {
                    if seen.insert(model.id.clone()) {
                        ordered.push(model);
                    }
                }
            }
            ordered
        } else {
            sanitize_provider_models(raw)?
        };
        if profile.id == "openai" {
            models.retain(|model| is_supported_openai_chat_model(&model.id));
            if models.is_empty() {
                return Err(ProviderError::InvalidResponse(
                    "OpenAI catalog contained no supported chat models".into(),
                ));
            }
        }
        let endpoint = Url::parse(&profile.endpoint).ok();
        for model in &mut models {
            if model.inputs.is_none() {
                model.inputs = documented_inputs(&profile.endpoint, &model.id);
            }
            model.context_window_tokens = match (
                model.context_window_tokens,
                canonical_context_window(&profile.id, &model.id),
            ) {
                (Some(live), Some(ceiling)) => Some(live.min(ceiling)),
                (live, ceiling) => live.or(ceiling),
            };
            // ChatGPT's levels come from its own catalogue, and its request
            // builder sends only the effort words that catalogue lists.
            // Local runtimes keep their own thinking switches, so they offer none here.
            if profile.id != "chatgpt" {
                model.thinking_levels = match profile.kind {
                    ProviderKind::OpenAiCompatible => {
                        sendable_thinking_levels(endpoint.as_ref(), &profile.endpoint, model)
                    }
                    ProviderKind::Anthropic => {
                        argentum_domain::claude::claude_levels(&model.id).to_vec()
                    }
                    _ => Vec::new(),
                };
            }
        }
        Ok(models)
    }

    pub fn first(&self) -> Option<Arc<dyn ModelProvider>> {
        self.providers.values().next().cloned()
    }
}

#[async_trait]
impl AuthorityDependentService for ProviderRegistry {
    fn service_id(&self) -> &str {
        "provider.local-runtime"
    }

    async fn retire(&mut self, cancellation: &CancellationToken) -> Result<(), PlatformError> {
        self.shutdown(cancellation.clone()).await.map_err(|_| {
            PlatformError::AuthorityDependentCleanup {
                service_id: self.service_id().into(),
            }
        })
    }
}

#[derive(Clone, Default)]
pub struct ProviderCredentials {
    api_keys: Arc<RwLock<BTreeMap<String, SecretValue>>>,
}

impl std::fmt::Debug for ProviderCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderCredentials")
            .field(
                "profile_ids",
                &self
                    .api_keys
                    .read()
                    .map(|keys| keys.keys().cloned().collect::<Vec<_>>())
                    .unwrap_or_default(),
            )
            .finish()
    }
}

impl ProviderCredentials {
    pub fn from_profile_api_keys(
        values: impl IntoIterator<Item = (String, SecretValue)>,
    ) -> Result<Self, ProviderError> {
        let credentials = Self::default();
        for (profile_id, api_key) in values {
            credentials.insert(profile_id, api_key)?;
        }
        Ok(credentials)
    }

    pub fn insert(
        &self,
        profile_id: impl AsRef<str>,
        api_key: SecretValue,
    ) -> Result<(), ProviderError> {
        let profile_id = normalize_profile_id(profile_id.as_ref())?;
        if api_key.expose().trim().is_empty() {
            return Err(ProviderError::CredentialsRequired {
                provider_id: profile_id,
            });
        }
        self.api_keys
            .write()
            .map_err(|_| ProviderError::InvalidResponse("credential state is unavailable".into()))?
            .insert(profile_id, api_key);
        Ok(())
    }

    pub fn contains_profile(&self, profile_id: &str) -> bool {
        self.api_keys
            .read()
            .map(|keys| keys.contains_key(profile_id))
            .unwrap_or(false)
    }

    fn for_profile(&self, profile_id: &str) -> Option<SecretValue> {
        self.api_keys
            .read()
            .ok()
            .and_then(|keys| keys.get(profile_id).cloned())
    }

    pub fn remove(&self, profile_id: &str) -> bool {
        self.api_keys
            .write()
            .ok()
            .and_then(|mut keys| keys.remove(profile_id))
            .is_some()
    }
}

fn is_canonical_hosted_profile_id(profile_id: &str) -> bool {
    provider_catalog_entry(profile_id)
        .is_some_and(|preset| preset.credential_profile_id.is_some() && !preset.local)
}

fn validate_hosted_credential_origin(profile: &ProviderProfile) -> Result<(), ProviderError> {
    let Some(preset) = provider_catalog_entry(&profile.id) else {
        return Ok(());
    };
    let Some(default_endpoint) = preset.default_endpoint else {
        return validate_resource_credential_origin(profile, preset);
    };
    let expected = Url::parse(default_endpoint).map_err(|_| ProviderError::InvalidProfile {
        field: "endpoint",
        reason: "the provider preset endpoint is invalid",
    })?;
    let endpoint = Url::parse(&profile.endpoint).map_err(|_| ProviderError::InvalidProfile {
        field: "endpoint",
        reason: "use a valid HTTP or HTTPS URL",
    })?;
    if endpoint.scheme() != "https"
        || endpoint.host_str() != expected.host_str()
        || endpoint.port().is_some()
    {
        return Err(ProviderError::UnsafeHostedEndpoint {
            provider_id: profile.id.clone(),
        });
    }
    Ok(())
}

/// Hosts a resource-specific provider endpoint may use, as `.suffix` matches.
fn resource_endpoint_rule(provider_id: &str) -> Option<(&'static [&'static str], &'static str)> {
    match provider_id {
        "azure-openai" => Some((
            &[
                ".openai.azure.com",
                ".services.ai.azure.com",
                ".cognitiveservices.azure.com",
            ],
            "/openai/v1/",
        )),
        _ => None,
    }
}

/// A hosted preset without a fixed origin still only sends its key to the
/// provider's own resource hosts, over HTTPS on the default port.
fn validate_resource_credential_origin(
    profile: &ProviderProfile,
    preset: &ProviderPresetInfo,
) -> Result<(), ProviderError> {
    if preset.credential_profile_id.is_none() || preset.local {
        return Ok(());
    }
    let unsafe_endpoint = || ProviderError::UnsafeHostedEndpoint {
        provider_id: profile.id.clone(),
    };
    let (suffixes, path) = resource_endpoint_rule(&profile.id).ok_or_else(unsafe_endpoint)?;
    let endpoint = Url::parse(&profile.endpoint).map_err(|_| ProviderError::InvalidProfile {
        field: "endpoint",
        reason: "use a valid HTTP or HTTPS URL",
    })?;
    let host = endpoint.host_str().unwrap_or_default().to_ascii_lowercase();
    let host_allowed = suffixes.iter().any(|suffix| {
        host.strip_suffix(suffix).is_some_and(|resource| {
            !resource.is_empty()
                && resource
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '-')
        })
    });
    if endpoint.scheme() != "https"
        || endpoint.port().is_some()
        || !host_allowed
        || endpoint.path() != path
    {
        return Err(unsafe_endpoint());
    }
    Ok(())
}

/// Whether a provider's error text says the account is out of spend, plan or
/// quota. Such a 429 is never retried: retrying would not free the account and
/// would only send more requests.
pub fn is_spend_or_plan_limit(safe_detail: &str) -> bool {
    let lower = safe_detail.to_ascii_lowercase();
    [
        "quota",
        "billing",
        "insufficient",
        "credit",
        "spend",
        "payment",
        "subscription",
        "plan",
        "usage limit",
        "balance",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// The error for a transient HTTP status: retryable, unless it is a 429 that
/// reports a spend or plan limit, which is an ordinary API error.
pub(crate) fn transient_status_error(
    status: u16,
    retry_after_ms: Option<u64>,
    safe_detail: String,
) -> ProviderError {
    if status == 429 && is_spend_or_plan_limit(&safe_detail) {
        return ProviderError::ApiHttpStatus {
            status,
            safe_detail,
        };
    }
    ProviderError::TransientHttpStatus {
        status,
        retry_after_ms,
        safe_detail,
    }
}

fn parse_retry_after(value: Option<&HeaderValue>) -> Option<u64> {
    let value = value?.to_str().ok()?.trim();
    if value.is_empty() || value.len() > 10 {
        return None;
    }
    value
        .parse::<u64>()
        .ok()
        .and_then(|seconds| seconds.checked_mul(1_000))
}

async fn read_safe_provider_error_detail(
    response: reqwest::Response,
    api_key: Option<&SecretValue>,
) -> String {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_PROVIDER_ERROR_BODY_BYTES as u64)
    {
        return String::new();
    }
    let mut body = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else {
            return String::new();
        };
        if body.len().saturating_add(chunk.len()) > MAX_PROVIDER_ERROR_BODY_BYTES {
            return String::new();
        }
        body.extend_from_slice(&chunk);
    }
    safe_provider_error_detail(&body, api_key)
}

fn safe_provider_error_detail(body: &[u8], api_key: Option<&SecretValue>) -> String {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
        return String::new();
    };
    let Some(root) = value.as_object() else {
        return String::new();
    };
    let nested = root
        .get("error")
        .and_then(serde_json::Value::as_object)
        .or_else(|| root.get("base_resp").and_then(serde_json::Value::as_object));

    let code = first_provider_error_value(nested, root, &["code", "status_code", "error_code"])
        .and_then(|value| bounded_provider_identifier(value, MAX_PROVIDER_ERROR_CODE_BYTES));
    let message =
        first_provider_error_value(nested, root, &["message", "msg", "status_msg", "error_msg"])
            .or_else(|| root.get("error").filter(|value| value.is_string()))
            .and_then(serde_json::Value::as_str)
            .and_then(|value| {
                bounded_provider_message(value, api_key, MAX_PROVIDER_ERROR_MESSAGE_BYTES)
            });
    let request_id =
        first_provider_error_value(nested, root, &["request_id", "trace_id", "requestId"])
            .and_then(|value| {
                bounded_provider_identifier(value, MAX_PROVIDER_ERROR_REQUEST_ID_BYTES)
            });

    let mut fields = Vec::new();
    if let Some(code) = code {
        fields.push(format!("code={code}"));
    }
    if let Some(message) = message {
        fields.push(format!("message={message}"));
    }
    if let Some(request_id) = request_id {
        fields.push(format!("request_id={request_id}"));
    }
    if fields.is_empty() {
        String::new()
    } else {
        format!("; provider detail: {}", fields.join(", "))
    }
}

fn first_provider_error_value<'a>(
    nested: Option<&'a serde_json::Map<String, serde_json::Value>>,
    root: &'a serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<&'a serde_json::Value> {
    keys.iter()
        .find_map(|key| nested.and_then(|object| object.get(*key)))
        .or_else(|| keys.iter().find_map(|key| root.get(*key)))
}

fn bounded_provider_identifier(value: &serde_json::Value, limit: usize) -> Option<String> {
    let value = match value {
        serde_json::Value::String(value) => value.trim().to_owned(),
        serde_json::Value::Number(value) => value.to_string(),
        _ => return None,
    };
    if value.is_empty()
        || value.len() > limit
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.' | ':')
        })
    {
        return None;
    }
    Some(value)
}

fn bounded_provider_message(
    value: &str,
    api_key: Option<&SecretValue>,
    limit: usize,
) -> Option<String> {
    let redacted = api_key
        .filter(|secret| !secret.expose().is_empty())
        .map_or_else(
            || value.to_owned(),
            |secret| value.replace(secret.expose(), "[REDACTED]"),
        );
    let mut normalized = String::new();
    let mut pending_space = false;
    for character in redacted.chars() {
        if character.is_control() || character.is_whitespace() {
            pending_space = !normalized.is_empty();
            continue;
        }
        if pending_space {
            normalized.push(' ');
            pending_space = false;
        }
        normalized.push(character);
    }
    let normalized = normalized.trim();
    if normalized.is_empty() {
        return None;
    }
    if normalized.len() <= limit {
        return Some(normalized.to_owned());
    }
    let mut end = limit.saturating_sub(3).min(normalized.len());
    while !normalized.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    Some(format!("{}...", &normalized[..end]))
}

fn normalize_profile_id(profile_id: &str) -> Result<String, ProviderError> {
    let profile_id = profile_id.trim().to_owned();
    if profile_id.is_empty()
        || profile_id.len() > 64
        || !profile_id.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
    {
        return Err(ProviderError::InvalidProfile {
            field: "id",
            reason: "use 1 to 64 ASCII letters, digits, dots, hyphens, or underscores",
        });
    }
    Ok(profile_id)
}

pub fn normalize_provider_profile(
    mut profile: ProviderProfile,
) -> Result<ProviderProfile, ProviderError> {
    profile.id = normalize_profile_id(&profile.id)?;

    profile.label = profile.label.trim().to_owned();
    if profile.label.is_empty()
        || profile.label.chars().count() > 80
        || profile.label.chars().any(char::is_control)
    {
        return Err(ProviderError::InvalidProfile {
            field: "label",
            reason: "use 1 to 80 printable characters",
        });
    }

    profile.model = profile.model.trim().to_owned();
    if profile.model.is_empty()
        || profile.model.chars().count() > 256
        || profile.model.chars().any(char::is_control)
    {
        return Err(ProviderError::InvalidProfile {
            field: "model",
            reason: "use 1 to 256 printable characters",
        });
    }

    if profile.kind == ProviderKind::Unknown {
        return Err(ProviderError::InvalidProfile {
            field: "kind",
            reason: "select llama.cpp, OpenAI compatible, or Anthropic",
        });
    }

    if profile.endpoint.len() > 2_048 {
        return Err(ProviderError::InvalidProfile {
            field: "endpoint",
            reason: "must not exceed 2048 bytes",
        });
    }
    let mut endpoint =
        Url::parse(profile.endpoint.trim()).map_err(|_| ProviderError::InvalidProfile {
            field: "endpoint",
            reason: "use a valid HTTP or HTTPS URL",
        })?;
    let valid_local_endpoint = profile.kind == ProviderKind::LocalLlamaCpp
        && endpoint.scheme() == "local"
        && endpoint.host_str() == Some("llama-cpp")
        && endpoint.path() == "/";
    let valid_http_endpoint = profile.kind != ProviderKind::LocalLlamaCpp
        && matches!(endpoint.scheme(), "http" | "https")
        && endpoint.host_str().is_some();
    if !valid_local_endpoint && !valid_http_endpoint {
        return Err(ProviderError::InvalidProfile {
            field: "endpoint",
            reason: "use the local llama.cpp URI or an HTTP or HTTPS URL with a host",
        });
    }
    if !endpoint.username().is_empty() || endpoint.password().is_some() {
        return Err(ProviderError::InvalidProfile {
            field: "endpoint",
            reason: "URL credentials are not allowed",
        });
    }
    if endpoint.query().is_some() || endpoint.fragment().is_some() {
        return Err(ProviderError::InvalidProfile {
            field: "endpoint",
            reason: "query strings and fragments are not allowed",
        });
    }
    if !endpoint.path().ends_with('/') {
        endpoint.set_path(&format!("{}/", endpoint.path()));
    }
    profile.endpoint = endpoint.to_string();
    if profile.id == "chatgpt" {
        chatgpt::valid_profile(&profile)?;
    }
    Ok(profile)
}

#[derive(Debug, Serialize)]
struct ChatCompletionRequest {
    max_tokens: i64,
    model: String,
    messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<ChatToolDefinition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_choice: Option<&'static str>,
    stream_options: ChatStreamOptions,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_split: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<DeepSeekThinking>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<OpenRouterReasoning>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_template_kwargs: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parallel_tool_calls: Option<bool>,
}

/// OpenRouter's request field for reasoning effort.
/// See <https://openrouter.ai/docs/use-cases/reasoning-tokens>.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct OpenRouterReasoning {
    effort: &'static str,
}

#[derive(Debug, Serialize)]
struct DeepSeekThinking {
    #[serde(rename = "type")]
    kind: &'static str,
}

fn build_chat_request_inner(
    request: ModelRequest,
    minimax: bool,
    deepseek: bool,
    sidecar: bool,
) -> Result<ChatCompletionRequest, ProviderError> {
    let effort = deepseek.then(deepseek_reasoning_effort).flatten();
    build_chat_request_with_effort(request, minimax, deepseek, sidecar, effort)
}

/// llama.cpp turns a tool's schema into the grammar its output must follow. A
/// rule about which fields go together, beside the fields themselves, makes it
/// drop the fields, and the model then calls the tool with none. The fields
/// and which are required are enough here: Argentum checks every call against
/// the whole schema before it runs.
fn plain_object_schema(schema: &mut serde_json::Value) {
    if let Some(schema) = schema.as_object_mut() {
        if schema.contains_key("properties") {
            for rule in ["oneOf", "anyOf", "allOf", "not"] {
                schema.remove(rule);
            }
        }
    }
}

fn build_chat_request_with_effort(
    request: ModelRequest,
    minimax: bool,
    deepseek: bool,
    sidecar: bool,
    effort: Option<&'static str>,
) -> Result<ChatCompletionRequest, ProviderError> {
    let effort = effort.filter(|_| !request.disable_thinking);
    // A thinking response with tool calls must be replayed with its reasoning. Earlier
    // turns have none retained, so they travel as labelled context, as MiniMax's do.
    let replay_reasoning = minimax || effort.is_some();
    validate_model_tool_payload(&request)?;
    let mut continuation_ids = std::collections::BTreeSet::new();
    for exchange in request.tool_exchanges.iter().chain(
        request
            .history
            .iter()
            .filter_map(|message| message.tool_exchange.as_ref()),
    ) {
        if exchange.chatgpt_continuation.is_some() {
            return Err(ProviderError::PreparedRequestBindingMismatch);
        }
        if let Some(state) = &exchange.assistant_continuation {
            if !replay_reasoning
                || !continuation_ids.insert(state.validate_scope(
                    request.continuation_scope,
                    &request.model,
                    &exchange.calls,
                )?)
            {
                return Err(ProviderError::PreparedRequestBindingMismatch);
            }
        }
    }
    if (!sidecar && request.output_limit == 0) || request.model.is_empty() {
        return Err(ProviderError::InvalidRequest(
            "model and positive output limit are required",
        ));
    }
    if request.require_tool_call && (sidecar || request.tools.is_empty()) {
        return Err(ProviderError::InvalidRequest(
            "required tool response needs a compatible hosted tool catalog",
        ));
    }
    Ok(ChatCompletionRequest {
        tool_choice: request.require_tool_call.then_some("required"),
        max_tokens: if sidecar && request.output_limit == 0 {
            -1
        } else {
            i64::from(request.output_limit)
        },
        model: request.model,
        messages: build_messages(
            request.system,
            request.history,
            request.prompt,
            &request.prompt_images,
            request.tool_exchanges,
            replay_reasoning,
        ),
        tools: request
            .tools
            .into_iter()
            .map(|mut tool| {
                if sidecar {
                    plain_object_schema(&mut tool.parameters);
                }
                ChatToolDefinition::from(tool)
            })
            .collect(),
        stream_options: ChatStreamOptions {
            include_usage: true,
        },
        reasoning_split: minimax.then_some(true),
        thinking: deepseek.then_some(DeepSeekThinking {
            kind: if effort.is_some() {
                "enabled"
            } else {
                "disabled"
            },
        }),
        reasoning_effort: effort,
        reasoning: None,
        stream: true,
        chat_template_kwargs: sidecar.then(|| serde_json::json!({"enable_thinking":false})),
        parallel_tool_calls: sidecar.then_some(false),
    })
}

/// Uses exactly the chat-completions wire builder used by dispatch. This route
/// accepts text and complete tool groups only; no opaque/media item is free.
pub fn account_chat_request(
    profile: &ProviderProfile,
    budget: &argentum_domain::context_budget::ModelBudget,
    request: &ModelRequest,
) -> Result<argentum_domain::context_budget::RequestAccounting, ProviderError> {
    if matches!(
        profile.kind,
        ProviderKind::OpenAiCompatible | ProviderKind::LocalLmStudio
    ) {
        return prepare_compatible_wire(profile, budget, request).map(|(_, accounting)| accounting);
    }
    budget
        .validate(profile)
        .map_err(ProviderError::ContextBudgetInvalid)?;
    let bundled_limit = bundled_context_window(profile);
    if bundled_limit.is_some_and(|limit| budget.usable_context_tokens > limit) {
        return Err(ProviderError::ContextBudgetInvalid(
            "owner context declaration exceeds bundled model-bound context metadata",
        ));
    }
    if profile.kind == ProviderKind::LocalLlamaCpp {
        if request.model != profile.model || request.output_limit != budget.requested_output_tokens
        {
            return Err(ProviderError::ContextBudgetInvalid(
                "model or output control binding mismatch",
            ));
        }
        if profile.endpoint != "local://llama-cpp/" || profile.model != "Qwen3.5-0.8B-Q4_0.gguf" {
            return Err(ProviderError::ContextAccountingUnsupported(
                "this contained model/configuration has no implemented representation accounting contract",
            ));
        }
        if budget.usable_context_tokens
            > u64::from(argentum_android_inference::ANDROID_CONTEXT_TOKENS)
            || budget.maximum_output_tokens
                > argentum_android_inference::ANDROID_MAX_GENERATED_TOKENS as u32
        {
            return Err(ProviderError::ContextBudgetInvalid(
                "owner declaration exceeds the contained engine context or output control",
            ));
        }
        let native = android_local::build_native_request(request)?;
        let message_bytes = native
            .message_bytes
            .checked_sub(native.catalog_bytes)
            .ok_or(ProviderError::InvalidRequest(
                "native representation accounting mismatch",
            ))?;
        let estimated_message_tokens = native
            .estimated_input_tokens
            .saturating_sub(native.estimated_catalog_tokens);
        let mut accounting =
            argentum_domain::context_budget::RequestAccounting::from_estimated_tokens(
                budget,
                estimated_message_tokens,
                native.estimated_catalog_tokens,
            )
            .map_err(ProviderError::InvalidRequest)?;
        accounting.serialized_message_bytes = message_bytes;
        accounting.serialized_catalog_bytes = native.catalog_bytes;
        accounting.serialized_envelope_bytes = native.envelope_bytes;
        accounting.method =
            "estimated_utf8_final_native_messages_v1_with_owner_uncertainty_not_tokenizer_upper_bound"
                .into();
        accounting.capacity_source =
            "contained_engine_4096_and_trusted_owner_exact_profile_declaration".into();
        accounting.bundled_model_context_limit = Some(u64::from(
            argentum_android_inference::ANDROID_CONTEXT_TOKENS,
        ));
        accounting.message_components.insert(
            "estimated_final_native_role_tokens_excluding_catalog".into(),
            estimated_message_tokens,
        );
        accounting.message_components.insert(
            "estimated_embedded_structured_tool_catalog_tokens".into(),
            native.estimated_catalog_tokens,
        );
        return Ok(accounting);
    }
    if profile.kind == ProviderKind::Anthropic {
        return anthropic::prepare_messages_wire(profile, budget, request, None)
            .map(|(_, accounting)| accounting);
    }
    Err(ProviderError::ContextAccountingUnsupported(
        "this route has no model-bound request accounting/output control contract",
    ))
}

/// Keys of message components that measure part of the system message. They
/// are already counted in `host_guidance_and_fresh_instructions`, so a sum of
/// components skips them.
pub const WITHIN_SYSTEM_PREFIX: &str = "within_system:";

/// The repository instruction documents and a selected skill inside the system
/// message, in UTF-8 bytes of their text, for the context breakdown. They are
/// found by the fixed headings the runtime writes before each.
pub(crate) fn system_parts(system: Option<&str>) -> Vec<(&'static str, u64)> {
    const INSTRUCTIONS: &str = "Repository instruction documents (JSON):\n";
    const SKILL: &str = "\n\nRepository-authored procedural context follows.";
    let Some(system) = system else {
        return Vec::new();
    };
    let skill_start = system.find(SKILL).unwrap_or(system.len());
    let instructions = system[..skill_start]
        .find(INSTRUCTIONS)
        .map_or(0, |start| skill_start - start - INSTRUCTIONS.len());
    vec![
        ("within_system:project_instructions", instructions as u64),
        ("within_system:skill", (system.len() - skill_start) as u64),
    ]
}

fn prepare_compatible_wire(
    profile: &ProviderProfile,
    budget: &argentum_domain::context_budget::ModelBudget,
    request: &ModelRequest,
) -> Result<(Bytes, argentum_domain::context_budget::RequestAccounting), ProviderError> {
    if request
        .tool_exchanges
        .iter()
        .chain(
            request
                .history
                .iter()
                .filter_map(|message| message.tool_exchange.as_ref()),
        )
        .any(|exchange| {
            exchange
                .results
                .iter()
                .any(|result| !result.images.is_empty())
        })
    {
        return Err(ProviderError::InvalidRequest(
            "this route has no qualified image input representation",
        ));
    }
    budget
        .validate(profile)
        .map_err(ProviderError::ContextBudgetInvalid)?;
    let bundled_limit = bundled_context_window(profile);
    if bundled_limit.is_some_and(|limit| budget.usable_context_tokens > limit) {
        return Err(ProviderError::ContextBudgetInvalid(
            "owner context declaration exceeds bundled model-bound context metadata",
        ));
    }
    if !matches!(
        profile.kind,
        ProviderKind::OpenAiCompatible | ProviderKind::LocalLmStudio
    ) {
        return Err(ProviderError::ContextAccountingUnsupported(
            "this route has no model-bound request accounting/output control contract",
        ));
    }
    if request.model != profile.model || request.output_limit != budget.requested_output_tokens {
        return Err(ProviderError::ContextBudgetInvalid(
            "model or output control binding mismatch",
        ));
    }
    let endpoint = Url::parse(&profile.endpoint)?;
    let minimax = is_minimax_continuation_origin(&endpoint);
    let deepseek = is_deepseek_route(&endpoint, &profile.model);
    let deepseek_thinking = deepseek && deepseek_reasoning_effort().is_some();
    for exchange in request.tool_exchanges.iter().chain(
        request
            .history
            .iter()
            .filter_map(|message| message.tool_exchange.as_ref()),
    ) {
        if let Some(state) = &exchange.assistant_continuation {
            if !minimax && !deepseek_thinking {
                return Err(ProviderError::PreparedRequestBindingMismatch);
            }
            state.validate(profile, request.continuation_scope, &exchange.calls)?;
        }
    }
    if (minimax || deepseek_thinking)
        && request
            .tool_exchanges
            .iter()
            .any(|exchange| exchange.assistant_continuation.is_none())
    {
        return Err(ProviderError::InvalidRequest(
            "completed assistant continuation is unavailable",
        ));
    }
    let mut body = build_chat_request_inner(request.clone(), minimax, deepseek, false)?;
    apply_chat_reasoning(
        &mut body,
        &endpoint,
        &profile.model,
        request.disable_thinking,
        profile.kind == ProviderKind::OpenAiCompatible,
    );
    let messages = serde_json::to_vec(&body.messages)
        .map_err(|_| ProviderError::InvalidRequest("message accounting failed"))?
        .len() as u64;
    let catalog = if body.tools.is_empty() {
        0
    } else {
        serde_json::to_vec(&body.tools)
            .map_err(|_| ProviderError::InvalidRequest("catalog accounting failed"))?
            .len() as u64
    };
    let encoded = serde_json::to_vec(&body)
        .map_err(|_| ProviderError::InvalidRequest("wire encoding failed"))?;
    let total = encoded.len() as u64;
    let envelope = total
        .checked_sub(messages)
        .and_then(|n| n.checked_sub(catalog))
        .ok_or(ProviderError::InvalidRequest("wire accounting overflow"))?;
    // OpenAI's own models are counted with their tokenizer. Every other
    // endpoint keeps the byte-based estimate, labelled as an estimate.
    let (text, pictures) = request.text_and_pictures(&encoded);
    let sizes = [messages, catalog, envelope];
    let counted =
        token_count::tokenizer_for(&budget.endpoint, &budget.model).and_then(|tokenizer| {
            token_count::count_body_tokens(tokenizer, &text).map(|count| (tokenizer, count))
        });
    let mut accounting = match counted {
        Some((tokenizer, count)) => {
            argentum_domain::context_budget::RequestAccounting::from_counted_wire_text(
                budget,
                &text,
                count,
                pictures,
                sizes,
                tokenizer.method(pictures.bytes > 0),
            )
        }
        None => argentum_domain::context_budget::RequestAccounting::from_wire_text(
            budget, &text, pictures, sizes,
        ),
    }
    .map_err(ProviderError::InvalidRequest)?;
    let system_end = usize::from(request.system.is_some());
    let history_end = system_end
        + request
            .history
            .iter()
            .map(|message| {
                message.tool_exchange.as_ref().map_or(1, |exchange| {
                    if (minimax || deepseek_thinking) && exchange.assistant_continuation.is_none() {
                        1
                    } else {
                        1 + exchange.results.len()
                    }
                })
            })
            .sum::<usize>();
    let task_end = history_end + 1;
    if task_end > body.messages.len() {
        return Err(ProviderError::InvalidRequest(
            "message component accounting mismatch",
        ));
    }
    let mut content_bytes = 0_u64;
    for (name, range) in [
        ("host_guidance_and_fresh_instructions", 0..system_end),
        ("historical_projection", system_end..history_end),
        ("current_task", history_end..task_end),
        ("current_complete_exchanges", task_end..body.messages.len()),
    ] {
        let mut bytes = 0_u64;
        for message in &body.messages[range] {
            bytes = bytes
                .checked_add(
                    serde_json::to_vec(message)
                        .map_err(|_| ProviderError::InvalidRequest("component accounting failed"))?
                        .len() as u64,
                )
                .ok_or(ProviderError::InvalidRequest(
                    "component accounting overflow",
                ))?;
        }
        content_bytes = content_bytes
            .checked_add(bytes)
            .ok_or(ProviderError::InvalidRequest(
                "component accounting overflow",
            ))?;
        accounting.message_components.insert(name.into(), bytes);
    }
    for (name, bytes) in system_parts(request.system.as_deref()) {
        accounting.message_components.insert(name.into(), bytes);
    }
    accounting.message_components.insert(
        "message_array_overhead".into(),
        messages
            .checked_sub(content_bytes)
            .ok_or(ProviderError::InvalidRequest(
                "component accounting overflow",
            ))?,
    );
    accounting.bundled_model_context_limit = bundled_limit;
    if accounting.wire_bytes() != Some(total) {
        return Err(ProviderError::InvalidRequest(
            "prepared body accounting mismatch",
        ));
    }
    Ok((Bytes::from(encoded), accounting))
}

/// Existing bundled hosted metadata is only an additional ceiling. It does not
/// establish usable input/output capacity, and is never a local runtime size.
pub fn bundled_context_window(profile: &ProviderProfile) -> Option<u64> {
    if !matches!(
        profile.kind,
        ProviderKind::OpenAiCompatible | ProviderKind::Anthropic
    ) {
        return None;
    }
    let endpoint = Url::parse(&profile.endpoint).ok()?;
    if endpoint.scheme() != "https" || endpoint.port_or_known_default() != Some(443) {
        return None;
    }
    if profile.kind == ProviderKind::Anthropic {
        return (endpoint.host_str() == Some("api.anthropic.com"))
            .then(|| argentum_domain::claude::claude_window(&profile.model))
            .flatten();
    }
    canonical_context_window(profile_id_for_endpoint(&endpoint)?, &profile.model)
}

#[derive(Debug, Serialize)]
struct ChatStreamOptions {
    include_usage: bool,
}

#[derive(Debug, Serialize)]
struct ChatMessage {
    role: &'static str,
    content: Option<ChatContent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ChatToolCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_details: Option<Vec<minimax_continuation::ReasoningDetail>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

/// A chat message body: plain text, or text and images as content parts.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum ChatContent {
    Text(String),
    Parts(Vec<serde_json::Value>),
}

impl ChatContent {
    #[cfg(test)]
    fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Parts(_) => None,
        }
    }
}

impl ChatMessage {
    fn user_with_images(text: String, images: &[ModelImage]) -> Self {
        if images.is_empty() {
            return Self::text("user", text);
        }
        let mut parts = vec![serde_json::json!({"type": "text", "text": text})];
        parts.extend(images.iter().map(|image| {
            serde_json::json!({"type": "image_url", "image_url": {"url": image.data_url()}})
        }));
        let mut message = Self::text("user", String::new());
        message.content = Some(ChatContent::Parts(parts));
        message
    }

    fn text(role: &'static str, content: String) -> Self {
        Self {
            role,
            content: Some(ChatContent::Text(content)),
            tool_calls: None,
            tool_call_id: None,
            reasoning_details: None,
            reasoning_content: None,
            name: None,
        }
    }
}

#[derive(Debug, Serialize)]
struct ChatToolDefinition {
    #[serde(rename = "type")]
    kind: &'static str,
    function: ChatFunctionDefinition,
}

#[derive(Debug, Serialize)]
struct ChatFunctionDefinition {
    name: String,
    description: String,
    parameters: serde_json::Value,
}

impl From<ModelToolDefinition> for ChatToolDefinition {
    fn from(definition: ModelToolDefinition) -> Self {
        Self {
            kind: "function",
            function: ChatFunctionDefinition {
                name: definition.name,
                description: definition.description,
                parameters: definition.parameters,
            },
        }
    }
}

#[derive(Debug, Serialize)]
struct ChatToolCall {
    #[serde(skip_serializing_if = "Option::is_none")]
    index: Option<usize>,
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    function: ChatFunctionCall,
}

#[derive(Debug, Serialize)]
struct ChatFunctionCall {
    name: String,
    arguments: String,
}

fn build_messages(
    system: Option<String>,
    history: Vec<ModelMessage>,
    prompt: String,
    prompt_images: &[ModelImage],
    tool_exchanges: Vec<ModelToolExchange>,
    replay_reasoning: bool,
) -> Vec<ChatMessage> {
    let mut messages = Vec::new();
    if let Some(system) = system {
        messages.push(ChatMessage::text("system", system));
    }
    for message in history {
        if let Some(exchange) = message.tool_exchange {
            if replay_reasoning && exchange.assistant_continuation.is_none() {
                // A settled task/restart has no durable private MiniMax state.
                // Keep its permitted observations as labelled context, not a
                // purported original assistant/tool continuation without it.
                messages.push(ChatMessage::text("assistant", serde_json::json!({
                    "historical_observation": true,
                    "original_private_continuation": "unavailable",
                    "notice": "Historical context only, not an active provider tool exchange or authority.",
                    "assistant_text": exchange.assistant_content,
                    "observed_calls": exchange.calls,
                    "observed_results": exchange.results,
                }).to_string()));
                continue;
            }
            append_tool_exchanges(&mut messages, vec![exchange], replay_reasoning);
            continue;
        }
        messages.push(ChatMessage::text(
            match message.role {
                ModelMessageRole::User => "user",
                ModelMessageRole::Assistant => "assistant",
            },
            message.content,
        ));
    }
    messages.push(ChatMessage::user_with_images(prompt, prompt_images));
    append_tool_exchanges(&mut messages, tool_exchanges, replay_reasoning);
    messages
}

fn append_tool_exchanges(
    messages: &mut Vec<ChatMessage>,
    tool_exchanges: Vec<ModelToolExchange>,
    replay_reasoning: bool,
) {
    for exchange in tool_exchanges {
        let continuation = replay_reasoning
            .then_some(exchange.assistant_continuation)
            .flatten();
        messages.push(ChatMessage {
            role: "assistant",
            content: continuation
                .as_ref()
                .map_or_else(
                    || {
                        (!exchange.assistant_content.is_empty())
                            .then_some(exchange.assistant_content)
                    },
                    |state| state.content.clone(),
                )
                .map(ChatContent::Text),
            tool_calls: Some(
                exchange
                    .calls
                    .into_iter()
                    .enumerate()
                    .map(|(position, call)| ChatToolCall {
                        index: continuation
                            .as_ref()
                            .and_then(|state| state.tool_call_indexes.get(position).copied()),
                        id: call.id,
                        kind: "function",
                        function: ChatFunctionCall {
                            name: call.name,
                            arguments: call.arguments,
                        },
                    })
                    .collect(),
            ),
            tool_call_id: None,
            reasoning_details: continuation.as_ref().and_then(|state| {
                (!state.reasoning_details.is_empty()).then(|| state.reasoning_details.clone())
            }),
            reasoning_content: continuation
                .as_ref()
                .and_then(|state| state.reasoning_content.clone()),
            name: continuation.as_ref().and_then(|state| state.name.clone()),
        });
        messages.extend(exchange.results.into_iter().map(|result| ChatMessage {
            role: "tool",
            content: Some(ChatContent::Text(result.content)),
            tool_calls: None,
            tool_call_id: Some(result.call_id),
            reasoning_details: None,
            reasoning_content: None,
            name: None,
        }));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaggedReasoningState {
    Visible,
    Hidden,
}

#[derive(Debug)]
struct TaggedReasoningFilter {
    state: TaggedReasoningState,
    pending: String,
    visible_bytes: usize,
    reasoning_bytes: usize,
}

impl TaggedReasoningFilter {
    const OPEN: &'static str = "<think>";
    const CLOSE: &'static str = "</think>";

    fn new(_enabled: bool) -> Self {
        Self {
            state: TaggedReasoningState::Visible,
            pending: String::new(),
            visible_bytes: 0,
            reasoning_bytes: 0,
        }
    }

    fn push(&mut self, text: &str) -> Result<ReasoningSplit, ProviderError> {
        self.pending.push_str(text);
        let mut split = ReasoningSplit::default();
        loop {
            let marker = match self.state {
                TaggedReasoningState::Visible => Self::OPEN,
                TaggedReasoningState::Hidden => Self::CLOSE,
            };
            if let Some(index) = self.pending.find(marker) {
                let segment = self.pending[..index].to_owned();
                self.append_segment(&mut split, &segment)?;
                self.pending.drain(..index + marker.len());
                self.state = match self.state {
                    TaggedReasoningState::Visible => TaggedReasoningState::Hidden,
                    TaggedReasoningState::Hidden => TaggedReasoningState::Visible,
                };
                continue;
            }

            let retained = partial_marker_suffix_len(&self.pending, marker);
            let consumed = self.pending.len().saturating_sub(retained);
            let segment = self.pending[..consumed].to_owned();
            self.append_segment(&mut split, &segment)?;
            self.pending.drain(..consumed);
            break;
        }
        Ok(split)
    }

    fn finish(mut self) -> Result<ReasoningSplit, ProviderError> {
        if self.state == TaggedReasoningState::Hidden {
            return Err(ProviderError::InvalidResponse(
                "provider reasoning block was not closed".into(),
            ));
        }
        let trailing = std::mem::take(&mut self.pending);
        let mut split = ReasoningSplit::default();
        self.append_segment(&mut split, &trailing)?;
        Ok(split)
    }

    fn append_segment(
        &mut self,
        split: &mut ReasoningSplit,
        segment: &str,
    ) -> Result<(), ProviderError> {
        let (target, total, limit, reason) = match self.state {
            TaggedReasoningState::Visible => (
                &mut split.visible,
                &mut self.visible_bytes,
                MAX_VISIBLE_RESPONSE_BYTES,
                "provider visible response exceeded the safety limit",
            ),
            TaggedReasoningState::Hidden => (
                &mut split.reasoning,
                &mut self.reasoning_bytes,
                MAX_REASONING_RESPONSE_BYTES,
                "provider reasoning response exceeded the safety limit",
            ),
        };
        if total.saturating_add(segment.len()) > limit {
            return Err(ProviderError::InvalidResponse(reason.into()));
        }
        *total += segment.len();
        target.push_str(segment);
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct ReasoningSplit {
    visible: String,
    reasoning: String,
}

#[derive(Debug, Default)]
struct ExplicitReasoningAccumulator {
    total_bytes: usize,
    details_value: String,
    details_mode: ReasoningDetailsMode,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum ReasoningDetailsMode {
    #[default]
    Unknown,
    Cumulative,
    Incremental,
}

#[derive(Debug, Default)]
struct ReasoningTagFilter {
    pending: String,
}

impl ReasoningTagFilter {
    fn push(&mut self, text: &str) -> String {
        self.pending.push_str(text);
        let mut output = String::new();
        loop {
            let next_marker = [TaggedReasoningFilter::OPEN, TaggedReasoningFilter::CLOSE]
                .into_iter()
                .filter_map(|marker| self.pending.find(marker).map(|index| (index, marker)))
                .min_by_key(|(index, _)| *index);
            if let Some((index, marker)) = next_marker {
                output.push_str(&self.pending[..index]);
                self.pending.drain(..index + marker.len());
                continue;
            }
            let retained = [TaggedReasoningFilter::OPEN, TaggedReasoningFilter::CLOSE]
                .into_iter()
                .map(|marker| partial_marker_suffix_len(&self.pending, marker))
                .max()
                .unwrap_or(0);
            let consumed = self.pending.len().saturating_sub(retained);
            output.push_str(&self.pending[..consumed]);
            self.pending.drain(..consumed);
            break;
        }
        output
    }

    fn finish(self) -> Result<String, ProviderError> {
        if self.pending.is_empty() {
            Ok(String::new())
        } else {
            Err(ProviderError::InvalidResponse(
                "provider reasoning field ended with a fragmented raw tag".into(),
            ))
        }
    }
}

impl ExplicitReasoningAccumulator {
    fn new(details_mode: ReasoningDetailsMode) -> Self {
        Self {
            details_mode,
            ..Self::default()
        }
    }

    fn push_delta(&mut self, delta: &str) -> Result<String, ProviderError> {
        if self.total_bytes.saturating_add(delta.len()) > MAX_REASONING_RESPONSE_BYTES {
            return Err(ProviderError::InvalidResponse(
                "provider reasoning response exceeded the safety limit".into(),
            ));
        }
        self.total_bytes += delta.len();
        Ok(delta.to_owned())
    }

    fn push_details(&mut self, value: &str) -> Result<String, ProviderError> {
        match self.details_mode {
            ReasoningDetailsMode::Unknown if self.details_value.is_empty() => {
                self.details_value = value.to_owned();
                self.push_delta(value)
            }
            ReasoningDetailsMode::Unknown => {
                let delta = if value.starts_with(&self.details_value) {
                    self.details_mode = ReasoningDetailsMode::Cumulative;
                    value[self.details_value.len()..].to_owned()
                } else {
                    self.details_mode = ReasoningDetailsMode::Incremental;
                    value.to_owned()
                };
                self.details_value = value.to_owned();
                self.push_delta(&delta)
            }
            ReasoningDetailsMode::Cumulative if value.starts_with(&self.details_value) => {
                let delta = value[self.details_value.len()..].to_owned();
                self.details_value = value.to_owned();
                self.push_delta(&delta)
            }
            ReasoningDetailsMode::Cumulative => {
                self.details_mode = ReasoningDetailsMode::Incremental;
                self.details_value = value.to_owned();
                self.push_delta(value)
            }
            ReasoningDetailsMode::Incremental => {
                self.details_value = value.to_owned();
                self.push_delta(value)
            }
        }
    }
}

fn merge_explicit_reasoning(
    reasoning: Option<String>,
    details: Vec<ChatReasoningDetail>,
) -> Result<Option<ReasoningFragment>, ProviderError> {
    let detail_text = details
        .into_iter()
        .filter_map(|detail| detail.text)
        .collect::<String>();
    let selected = match (reasoning, detail_text.is_empty()) {
        (Some(reasoning), _) if !reasoning.is_empty() => Some(ReasoningFragment::Delta(reasoning)),
        (_, false) => Some(ReasoningFragment::Details(detail_text)),
        _ => None,
    };
    Ok(selected)
}

enum ReasoningFragment {
    Delta(String),
    Details(String),
}

fn partial_marker_suffix_len(text: &str, marker: &str) -> usize {
    (1..marker.len())
        .rev()
        .find(|length| text.ends_with(&marker[..*length]))
        .unwrap_or(0)
}

/// Some OpenAI-compatible servers send `null` for a list with nothing in it.
fn null_as_empty<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Ok(Option::<Vec<T>>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Debug, Deserialize)]
struct ChatCompletionChunk {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    choices: Vec<ChatStreamChoice>,
    #[serde(default)]
    usage: Option<serde_json::Value>,
    /// llama.cpp adds its per-response timing here. Other servers omit it.
    #[serde(default)]
    timings: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct ChatStreamChoice {
    delta: ChatDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatDelta {
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    name: Option<String>,
    content: Option<String>,
    #[serde(default)]
    reasoning: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    reasoning_details: Vec<ChatReasoningDetail>,
    #[serde(default, deserialize_with = "null_as_empty")]
    tool_calls: Vec<ChatToolCallDelta>,
}

type ChatReasoningDetail = minimax_continuation::ReasoningDetail;

#[derive(Debug, Deserialize)]
struct ChatUsage {
    prompt_tokens: u64,
    completion_tokens: u64,
    total_tokens: u64,
    #[serde(default)]
    prompt_tokens_details: Option<PromptTokenDetails>,
    #[serde(default)]
    completion_tokens_details: Option<CompletionTokenDetails>,
    /// DeepSeek reports cache hits here instead of in the details object.
    #[serde(default)]
    prompt_cache_hit_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct PromptTokenDetails {
    #[serde(default)]
    cached_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct CompletionTokenDetails {
    #[serde(default)]
    reasoning_tokens: Option<u64>,
}

impl TryFrom<ChatUsage> for ModelUsage {
    type Error = ProviderError;

    fn try_from(usage: ChatUsage) -> Result<Self, Self::Error> {
        if usage.prompt_tokens.saturating_add(usage.completion_tokens) != usage.total_tokens {
            return Err(ProviderError::InvalidResponse(
                "provider usage totals were inconsistent".into(),
            ));
        }
        let cached_input_tokens = usage
            .prompt_tokens_details
            .and_then(|details| details.cached_tokens)
            .or(usage.prompt_cache_hit_tokens);
        let reasoning_tokens = usage
            .completion_tokens_details
            .and_then(|details| details.reasoning_tokens);
        if cached_input_tokens.is_some_and(|tokens| tokens > usage.prompt_tokens)
            || reasoning_tokens.is_some_and(|tokens| tokens > usage.completion_tokens)
        {
            return Err(ProviderError::InvalidResponse(
                "provider usage details were inconsistent".into(),
            ));
        }
        Ok(Self {
            input_tokens: usage.prompt_tokens,
            output_tokens: usage.completion_tokens,
            total_tokens: usage.total_tokens,
            cached_input_tokens,
            reasoning_tokens,
            context_window_tokens: None,
        })
    }
}

#[derive(Debug, Deserialize)]
struct ChatToolCallDelta {
    #[serde(default)]
    index: usize,
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    function: Option<ChatFunctionCallDelta>,
}

#[derive(Debug, Deserialize)]
struct ChatFunctionCallDelta {
    name: Option<String>,
    arguments: Option<String>,
}

#[derive(Debug, Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Debug, Default)]
struct ToolCallAccumulator {
    calls: BTreeMap<usize, PartialToolCall>,
}

impl ToolCallAccumulator {
    fn push(&mut self, fragments: Vec<ChatToolCallDelta>) -> Result<(), ProviderError> {
        for fragment in fragments {
            if fragment.index >= MAX_TOOL_CALLS_PER_RESPONSE {
                return Err(invalid_tool_response("too many tool calls"));
            }
            if fragment
                .kind
                .as_deref()
                .is_some_and(|kind| kind != "function")
            {
                return Err(invalid_tool_response("unsupported tool-call type"));
            }
            let is_new = !self.calls.contains_key(&fragment.index);
            if is_new && self.calls.len() >= MAX_TOOL_CALLS_PER_RESPONSE {
                return Err(invalid_tool_response("too many tool calls"));
            }
            let call = self.calls.entry(fragment.index).or_default();
            if let Some(id) = fragment.id {
                append_bounded(
                    &mut call.id,
                    &id,
                    MAX_TOOL_CALL_ID_BYTES,
                    "tool-call identifier exceeded the safety limit",
                )?;
            }
            if let Some(function) = fragment.function {
                if let Some(name) = function.name {
                    append_bounded(
                        &mut call.name,
                        &name,
                        MAX_TOOL_NAME_BYTES,
                        "tool name exceeded the safety limit",
                    )?;
                }
                if let Some(arguments) = function.arguments {
                    append_bounded(
                        &mut call.arguments,
                        &arguments,
                        MAX_TOOL_ARGUMENT_BYTES,
                        "tool-call arguments exceeded the safety limit",
                    )?;
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<ModelToolCall>, ProviderError> {
        let mut seen_ids = std::collections::BTreeSet::new();
        self.calls
            .into_values()
            .map(|call| {
                if !valid_tool_call_id(&call.id)
                    || !valid_tool_name(&call.name)
                    || !seen_ids.insert(call.id.clone())
                {
                    return Err(invalid_tool_response("invalid tool-call identity"));
                }
                let arguments: serde_json::Value =
                    serde_json::from_str(&call.arguments).map_err(|_| {
                        invalid_tool_response("tool-call arguments were not valid JSON")
                    })?;
                if !arguments.is_object() {
                    return Err(invalid_tool_response(
                        "tool-call arguments must be a JSON object",
                    ));
                }
                Ok(ModelToolCall {
                    id: call.id,
                    name: call.name,
                    arguments: call.arguments,
                })
            })
            .collect()
    }
}

fn append_bounded(
    target: &mut String,
    fragment: &str,
    limit: usize,
    reason: &'static str,
) -> Result<(), ProviderError> {
    if target.len().saturating_add(fragment.len()) > limit {
        return Err(invalid_tool_response(reason));
    }
    target.push_str(fragment);
    Ok(())
}

fn invalid_tool_response(reason: &'static str) -> ProviderError {
    ProviderError::InvalidResponse(reason.into())
}

fn invalid_tool_request(reason: &'static str) -> ProviderError {
    ProviderError::InvalidRequest(reason)
}

fn valid_tool_call_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_TOOL_CALL_ID_BYTES && !id.chars().any(char::is_control)
}

fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_TOOL_NAME_BYTES
        && name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

fn validate_model_tool_payload(request: &ModelRequest) -> Result<(), ProviderError> {
    ModelToolContract::validate_catalog(&request.tools)?;
    if request.tool_exchanges.len() > MAX_TOOL_EXCHANGES {
        return Err(invalid_tool_request("too many tool exchanges"));
    }
    if request.history.len() > MAX_HISTORY_MESSAGES {
        return Err(invalid_tool_request("too many historical messages"));
    }
    for message in &request.history {
        if message.tool_exchange.is_some()
            && (message.role != ModelMessageRole::Assistant || !message.content.is_empty())
        {
            return Err(invalid_tool_request("invalid historical exchange envelope"));
        }
    }
    for exchange in request
        .history
        .iter()
        .filter_map(|message| message.tool_exchange.as_ref())
        .chain(request.tool_exchanges.iter())
    {
        if exchange.calls.is_empty()
            || exchange.calls.len() > MAX_TOOL_CALLS_PER_RESPONSE
            || exchange.results.len() != exchange.calls.len()
            || exchange.assistant_reasoning.len() > MAX_REASONING_RESPONSE_BYTES
        {
            return Err(invalid_tool_request("invalid tool exchange shape"));
        }
        let call_ids = exchange
            .calls
            .iter()
            .map(|call| {
                if !valid_tool_call_id(&call.id)
                    || !valid_tool_name(&call.name)
                    || call.arguments.len() > MAX_TOOL_ARGUMENT_BYTES
                    || !serde_json::from_str::<serde_json::Value>(&call.arguments)
                        .is_ok_and(|arguments| arguments.is_object())
                {
                    return Err(invalid_tool_request("invalid tool call"));
                }
                Ok(call.id.as_str())
            })
            .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
        if call_ids.len() != exchange.calls.len()
            || exchange
                .results
                .iter()
                .zip(&exchange.calls)
                .any(|(result, call)| {
                    result.call_id != call.id || result.content.len() > MAX_TOOL_RESULT_BYTES
                })
        {
            return Err(invalid_tool_request("invalid tool result"));
        }
    }
    Ok(())
}

fn parse_chat_completion_chunk(data: &str) -> Result<ChatCompletionChunk, ProviderError> {
    serde_json::from_str(data).map_err(|error| ProviderError::InvalidResponse(error.to_string()))
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    data: Vec<ModelDescriptor>,
}

#[derive(Debug, Deserialize)]
struct ModelDescriptor {
    id: String,
    // Optional names some servers add to the OpenAI list format.
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    name: Option<String>,
    // DeepSeek adds `effort.supported_levels` to each model
    // (https://api-docs.deepseek.com/api/list-models). Kept loose so a malformed
    // field cannot lose the catalog.
    #[serde(default)]
    effort: Option<serde_json::Value>,
    // Context sizes, read from the field names each provider reports. Each is
    // loose (`Value`), so a malformed one is ignored and the catalog is kept.
    // See `listed_context_window` for the order and the sources.
    #[serde(default)]
    limit: Option<serde_json::Value>,
    #[serde(default)]
    top_provider: Option<serde_json::Value>,
    #[serde(default)]
    context_length: Option<serde_json::Value>,
    #[serde(default)]
    max_model_len: Option<serde_json::Value>,
    #[serde(default)]
    context_window: Option<serde_json::Value>,
    #[serde(default)]
    context_size: Option<serde_json::Value>,
    #[serde(default)]
    providers: Option<serde_json::Value>,
    // OpenCode publishes the build behind an id in `release_date` and
    // `canonical_id`. Loose, so a malformed value cannot lose the catalog.
    #[serde(default)]
    release_date: Option<serde_json::Value>,
    #[serde(default)]
    canonical_id: Option<serde_json::Value>,
    // OpenRouter: `pricing` holds decimal strings in USD per token and
    // `supported_parameters` names what the model accepts, such as `tools` and
    // `reasoning`. Loose, so a malformed field cannot lose the catalog.
    #[serde(default)]
    pricing: Option<serde_json::Value>,
    #[serde(default)]
    supported_parameters: Option<serde_json::Value>,
    #[serde(default)]
    supported_efforts: Option<serde_json::Value>,
    // Anthropic: the context window, the largest output, and what the model can do.
    #[serde(default)]
    max_input_tokens: Option<serde_json::Value>,
    #[serde(default)]
    max_tokens: Option<serde_json::Value>,
    // Everything else, among it what the model takes in and what it answers with. See
    // `listed_inputs` for the fields of each provider.
    #[serde(flatten)]
    rest: listed_inputs::Entry,
}

impl ModelDescriptor {
    fn release_date(&self) -> Option<String> {
        build_identity_text(self.release_date.as_ref())
    }

    fn canonical_id(&self) -> Option<String> {
        build_identity_text(self.canonical_id.as_ref())
    }
}

/// Longest build identity text kept from a list. Longer or unusual text is dropped.
const MAX_BUILD_IDENTITY_BYTES: usize = 128;

/// A short text field the provider publishes about a model build. Only plain,
/// non-empty strings are kept.
fn build_identity_text(value: Option<&serde_json::Value>) -> Option<String> {
    value?
        .as_str()
        .map(str::trim)
        .filter(|text| {
            !text.is_empty()
                && text.len() <= MAX_BUILD_IDENTITY_BYTES
                && !text.chars().any(char::is_control)
        })
        .map(str::to_owned)
}

/// The effort levels offered for an OpenRouter model that lists `reasoning`
/// but names no levels of its own.
const OPENROUTER_REASONING_LEVELS: [argentum_domain::ThinkingMode; 3] = [
    argentum_domain::ThinkingMode::Low,
    argentum_domain::ThinkingMode::Medium,
    argentum_domain::ThinkingMode::High,
];

/// A price in USD per token from a decimal string (or a number). Only finite
/// values of zero or more are prices; `-1` marks a router and is not one.
fn price_per_token(value: &serde_json::Value) -> Option<f64> {
    let price = match value {
        serde_json::Value::String(text) => text.trim().parse::<f64>().ok()?,
        serde_json::Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    (price.is_finite() && price >= 0.0).then_some(price)
}

/// The smallest and largest context size taken from a provider's list. Values
/// outside this range are dropped as untrusted metadata.
pub const MIN_LISTED_CONTEXT_TOKENS: u64 = 1_024;
pub const MAX_LISTED_CONTEXT_TOKENS: u64 = 16_777_216;

/// A context size in tokens, if the value is an integer inside the accepted
/// range. Strings, floats, negatives and null are all dropped.
fn plausible_context_tokens(value: &serde_json::Value) -> Option<u64> {
    value
        .as_u64()
        .filter(|tokens| (MIN_LISTED_CONTEXT_TOKENS..=MAX_LISTED_CONTEXT_TOKENS).contains(tokens))
}

/// The value at `path` inside an optional JSON object.
fn nested_value<'a>(
    root: &'a Option<serde_json::Value>,
    path: &[&str],
) -> Option<&'a serde_json::Value> {
    let mut value = root.as_ref()?;
    for key in path {
        value = value.get(key)?;
    }
    Some(value)
}

impl ModelDescriptor {
    /// The context size the list reports for this model, in tokens.
    ///
    /// The first valid field wins, in this order. Each source is named by the
    /// provider in its own model list, as measured on 2026-12-06:
    /// 1. `limit.context`: OpenCode Go and OpenCode Zen.
    /// 2. `model_spec.availableContextTokens`: Venice.
    /// 3. `top_provider.context_length`: OpenRouter.
    /// 4. `max_model_len`: Chutes, the served limit.
    /// 5. `context_length`: OpenRouter, SambaNova, Featherless, Venice, Chutes, Avian.
    /// 6. `context_window`: Requesty.
    /// 7. `context_size`: Novita.
    /// 8. `metadata.context_length`: DeepInfra (often null).
    /// 9. The smallest `providers[].context_length`: Hugging Face router.
    ///
    /// Maximum output fields (`max_output`, `max_completion_tokens`, and
    /// similar) are not read: the runtime has no per-model output limit to set.
    fn listed_context_window(&self) -> Option<u64> {
        [
            nested_value(&self.limit, &["context"]),
            self.rest
                .get("model_spec")
                .and_then(|spec| spec.get("availableContextTokens")),
            nested_value(&self.top_provider, &["context_length"]),
            self.max_model_len.as_ref(),
            self.context_length.as_ref(),
            self.context_window.as_ref(),
            self.context_size.as_ref(),
            self.rest
                .get("metadata")
                .and_then(|metadata| metadata.get("context_length")),
            self.max_input_tokens.as_ref(),
        ]
        .into_iter()
        .flatten()
        .find_map(plausible_context_tokens)
        .or_else(|| {
            self.providers
                .as_ref()?
                .as_array()?
                .iter()
                .filter_map(|provider| {
                    provider
                        .get("context_length")
                        .and_then(plausible_context_tokens)
                })
                .min()
        })
    }

    /// The largest output the list allows, in tokens. Only `limit.output`
    /// (OpenCode Go and OpenCode Zen) is read, and only when it is a plausible
    /// integer. Other providers' output fields are not read.
    fn listed_output_limit(&self) -> Option<u64> {
        // `max_tokens` alone can mean the whole window. Beside `max_input_tokens` it is
        // the output.
        nested_value(&self.limit, &["output"])
            .or_else(|| self.max_input_tokens.as_ref().and(self.max_tokens.as_ref()))
            .and_then(serde_json::Value::as_u64)
            .filter(|tokens| (1..=MAX_LISTED_CONTEXT_TOKENS).contains(tokens))
    }

    /// Whether the list prices input and output at zero. A price that is
    /// missing, malformed, negative (OpenRouter uses `-1` for routers) or
    /// non-zero is not free. A missing price is unknown, not free.
    fn listed_free(&self) -> Option<bool> {
        let pricing = self.pricing.as_ref()?.as_object()?;
        let prompt = price_per_token(pricing.get("prompt")?)?;
        let completion = price_per_token(pricing.get("completion")?)?;
        Some(prompt == 0.0 && completion == 0.0)
    }

    /// The names in `supported_parameters`, or `None` if the list has none.
    fn supported_parameter_names(&self) -> Option<Vec<&str>> {
        let list = self.supported_parameters.as_ref()?.as_array()?;
        Some(
            list.iter()
                .take(128)
                .filter_map(serde_json::Value::as_str)
                .collect(),
        )
    }

    /// Whether the list says the model accepts tool calls. Only a list that
    /// reports `supported_parameters` can say so.
    fn listed_tool_support(&self) -> Option<bool> {
        let names = self.supported_parameter_names()?;
        Some(names.contains(&"tools"))
    }

    /// The effort levels the server reports, lowest first. Unknown values are dropped.
    fn thinking_levels(&self) -> Vec<argentum_domain::ThinkingMode> {
        let mut levels = self
            .effort
            .as_ref()
            .and_then(|effort| effort.get("supported_levels"))
            .or(self.supported_efforts.as_ref())
            .and_then(serde_json::Value::as_array)
            .map(|levels| {
                levels
                    .iter()
                    .take(16)
                    .filter_map(serde_json::Value::as_str)
                    .filter_map(argentum_domain::ThinkingMode::from_effort_level)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        // OpenRouter lists `reasoning` among the supported parameters. Its
        // effort words are low, medium and high.
        if levels.is_empty()
            && self
                .supported_parameter_names()
                .is_some_and(|names| names.contains(&"reasoning"))
        {
            levels = OPENROUTER_REASONING_LEVELS.to_vec();
        }
        levels.sort();
        levels.dedup();
        levels
    }

    /// A name the server offers, or the ID. A malformed name must not lose the catalog.
    fn label(&self) -> String {
        [self.display_name.as_deref(), self.name.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .find(|name| {
                !name.is_empty()
                    && name.len() <= MAX_PROBE_MODEL_ID_BYTES
                    && !name.chars().any(char::is_control)
            })
            .unwrap_or(&self.id)
            .to_owned()
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LmStudioModelsResponse {
    Envelope { models: Vec<LmStudioModel> },
    Direct(Vec<LmStudioModel>),
}

#[derive(Debug, Deserialize)]
struct LmStudioModel {
    #[serde(rename = "type")]
    kind: String,
    key: String,
    display_name: String,
    #[serde(default)]
    loaded_instances: Vec<LmStudioLoadedInstance>,
    #[serde(default)]
    max_context_length: Option<u64>,
    #[serde(flatten)]
    rest: listed_inputs::Entry,
}

#[derive(Debug, Deserialize)]
struct LmStudioLoadedInstance {
    id: String,
    #[serde(default)]
    config: Option<LmStudioInstanceConfig>,
}

#[derive(Debug, Deserialize)]
struct LmStudioInstanceConfig {
    #[serde(default)]
    context_length: Option<u64>,
}

fn parse_lm_studio_models_response(body: &[u8]) -> Result<Vec<ProviderModel>, ProviderError> {
    let response: LmStudioModelsResponse = serde_json::from_slice(body)
        .map_err(|error| ProviderError::InvalidResponse(error.to_string()))?;
    let models = match response {
        LmStudioModelsResponse::Envelope { models } | LmStudioModelsResponse::Direct(models) => {
            models
        }
    };
    if models.len() > MAX_PROBE_MODELS {
        return Err(ProviderError::InvalidResponse(format!(
            "models response exceeded {MAX_PROBE_MODELS} entries"
        )));
    }
    let mut result = Vec::new();
    for model in models.into_iter().filter(|model| model.kind == "llm") {
        if result
            .len()
            .saturating_add(model.loaded_instances.len())
            .saturating_add(1)
            > MAX_PROBE_MODELS
        {
            return Err(ProviderError::InvalidResponse(format!(
                "models response exceeded {MAX_PROBE_MODELS} entries"
            )));
        }
        let inputs = listed_inputs::inputs(&model.rest);
        for instance in model.loaded_instances {
            result.push(ProviderModel {
                inputs: inputs.clone(),
                release_date: None,
                canonical_id: None,
                id: instance.id,
                label: model.display_name.clone(),
                context_window_tokens: instance
                    .config
                    .and_then(|config| config.context_length)
                    .filter(|tokens| *tokens > 0),
                thinking_levels: Vec::new(),
                maximum_output_tokens: None,
                free: None,
                supports_tools: None,
            });
        }
        result.push(ProviderModel {
            inputs,
            release_date: None,
            canonical_id: None,
            id: model.key,
            label: model.display_name,
            context_window_tokens: model.max_context_length.filter(|tokens| *tokens > 0),
            thinking_levels: Vec::new(),
            maximum_output_tokens: None,
            free: None,
            supports_tools: None,
        });
    }
    sanitize_provider_models(result)
}

fn parse_models_response(body: &[u8]) -> Result<Vec<ProviderModel>, ProviderError> {
    let mut response: ModelsResponse = serde_json::from_slice(body)
        .map_err(|error| ProviderError::InvalidResponse(error.to_string()))?;
    // A list of other models only is shown as it is, so nothing looks lost.
    if response
        .data
        .iter()
        .any(|model| listed_inputs::writes_text(&model.rest))
    {
        response
            .data
            .retain(|model| listed_inputs::writes_text(&model.rest));
    }
    if response.data.len() > MAX_PROBE_MODELS {
        return Err(ProviderError::InvalidResponse(format!(
            "models response exceeded {MAX_PROBE_MODELS} entries"
        )));
    }
    if response
        .data
        .iter()
        .any(|model| model.id.trim().is_empty() || model.id.len() > MAX_PROBE_MODEL_ID_BYTES)
    {
        return Err(ProviderError::InvalidResponse(
            "models response contained an invalid model identifier".into(),
        ));
    }
    sanitize_provider_models(
        response
            .data
            .into_iter()
            .map(|model| ProviderModel {
                label: model.label(),
                thinking_levels: model.thinking_levels(),
                inputs: listed_inputs::inputs(&model.rest),
                context_window_tokens: model.listed_context_window(),
                release_date: model.release_date(),
                canonical_id: model.canonical_id(),
                maximum_output_tokens: model.listed_output_limit(),
                free: model.listed_free(),
                supports_tools: model.listed_tool_support(),
                id: model.id,
            })
            .collect(),
    )
}

fn sanitize_provider_models(
    models: Vec<ProviderModel>,
) -> Result<Vec<ProviderModel>, ProviderError> {
    if models.len() > MAX_PROBE_MODELS {
        return Err(ProviderError::InvalidResponse(format!(
            "models response exceeded {MAX_PROBE_MODELS} entries"
        )));
    }
    let mut normalized = BTreeMap::new();
    for model in models {
        let id = model.id.trim();
        if id.is_empty() || id.len() > MAX_PROBE_MODEL_ID_BYTES || id.chars().any(char::is_control)
        {
            return Err(ProviderError::InvalidResponse(
                "models response contained an invalid model identifier".into(),
            ));
        }
        let label = model.label.trim();
        let label = if label.is_empty() { id } else { label };
        if label.len() > MAX_PROBE_MODEL_ID_BYTES || label.chars().any(char::is_control) {
            return Err(ProviderError::InvalidResponse(
                "models response contained an invalid model label".into(),
            ));
        }
        normalized.entry(id.to_owned()).or_insert(ProviderModel {
            id: id.to_owned(),
            label: label.to_owned(),
            context_window_tokens: model.context_window_tokens,
            thinking_levels: model.thinking_levels,
            inputs: model.inputs,
            release_date: model.release_date,
            canonical_id: model.canonical_id,
            maximum_output_tokens: model.maximum_output_tokens,
            free: model.free,
            supports_tools: model.supports_tools,
        });
    }
    Ok(normalized.into_values().collect())
}

/// The levels Argentum can send for a model, lowest first. Empty means the
/// composer offers no thinking control for it.
///
/// OpenRouter offers what its list reports. MiniMax has its own protocol and
/// offers none. On DeepSeek and OpenAI, a reported list wins, then the known
/// table. On any other OpenAI-compatible route, a reported list wins; a model
/// that its list or a refusal says does not reason offers none; any other model
/// has unknown support, so it offers the generic levels and is sent the field.
fn sendable_thinking_levels(
    endpoint: Option<&Url>,
    endpoint_text: &str,
    model: &ProviderModel,
) -> Vec<argentum_domain::ThinkingMode> {
    use argentum_domain::ThinkingMode::{High, Low, Medium};
    let Some(endpoint) = endpoint else {
        return Vec::new();
    };
    if is_openrouter_route(endpoint) {
        // OpenRouter takes `reasoning.effort`. Only what its list reports for the
        // model is offered; nothing is guessed from the model ID.
        return model.thinking_levels.clone();
    }
    if is_minimax_continuation_origin(endpoint) {
        return Vec::new();
    }
    if !model.thinking_levels.is_empty() {
        return model.thinking_levels.clone();
    }
    let known = argentum_domain::known_thinking_levels(endpoint_text, &model.id);
    if !known.is_empty() {
        return known.to_vec();
    }
    // DeepSeek's own builder sends its effort for every model on its host, and
    // the table above is the only place its levels are named.
    if is_deepseek_route(endpoint, &model.id) || reasoning_is_refused(endpoint, &model.id) {
        return Vec::new();
    }
    vec![Low, Medium, High]
}

/// Argentum's own model list for a preset, used only when the provider's list
/// cannot be fetched and nothing is cached. DeepSeek's IDs are the two its API
/// reference accepts (<https://api-docs.deepseek.com/api/create-chat-completion>).
/// The profile's configured model is always included, so it stays selectable.
#[must_use]
pub fn known_provider_models(profile: &ProviderProfile) -> Vec<ProviderModel> {
    let ids: &[&str] = match profile.id.as_str() {
        "deepseek" => &["deepseek-flash", "deepseek-v4-pro"],
        "openai" => &["gpt-5.6", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"],
        "minimax" => &[
            "MiniMax-M3",
            "MiniMax-M2.7",
            "MiniMax-M2.7-highspeed",
            "MiniMax-M2.5",
            "MiniMax-M2.5-highspeed",
            "MiniMax-M2.1",
            "MiniMax-M2.1-highspeed",
            "MiniMax-M2",
        ],
        "opencode-go" => &["deepseek-v4.1-flash", "deepseek-v4-pro"],
        _ => &[],
    };
    let configured = profile.model.trim();
    let endpoint = Url::parse(&profile.endpoint).ok();
    ids.iter()
        .copied()
        .chain((!configured.is_empty() && !ids.contains(&configured)).then_some(configured))
        .map(|id| {
            let mut model = ProviderModel {
                inputs: documented_inputs(&profile.endpoint, id),
                release_date: None,
                canonical_id: None,
                id: id.to_owned(),
                label: id.to_owned(),
                context_window_tokens: canonical_context_window(&profile.id, id),
                thinking_levels: Vec::new(),
                maximum_output_tokens: None,
                free: None,
                supports_tools: None,
            };
            model.thinking_levels =
                sendable_thinking_levels(endpoint.as_ref(), &profile.endpoint, &model);
            model
        })
        .collect()
}

fn documented_inputs(
    endpoint: &str,
    model: &str,
) -> Option<Vec<argentum_domain::model_inputs::ModelInput>> {
    argentum_domain::model_inputs::documented_inputs(endpoint, model).map(<[_]>::to_vec)
}

fn canonical_context_window(profile_id: &str, model_id: &str) -> Option<u64> {
    match (profile_id, model_id) {
        (
            "minimax",
            "MiniMax-M2.7"
            | "MiniMax-M2.7-highspeed"
            | "MiniMax-M2.5"
            | "MiniMax-M2.5-highspeed"
            | "MiniMax-M2.1"
            | "MiniMax-M2.1-highspeed"
            | "MiniMax-M2",
        ) => Some(204_800),
        ("minimax", "MiniMax-M3") => Some(1_000_000),
        (
            "deepseek",
            "deepseek-flash"
            | "deepseek-v4-pro"
            | "deepseek-v4-flash"
            | "deepseek-v4-flash-vision-exp",
        ) => Some(1_000_000),
        ("openai", "gpt-5.6" | "gpt-5.6-sol" | "gpt-5.6-terra" | "gpt-5.6-luna") => Some(1_050_000),
        ("opencode-go", "deepseek-v4.1-flash" | "deepseek-v4-pro") => Some(1_000_000),
        _ => None,
    }
}

fn is_supported_openai_chat_model(model_id: &str) -> bool {
    matches!(
        model_id,
        "gpt-5.6" | "gpt-5.6-sol" | "gpt-5.6-terra" | "gpt-5.6-luna"
    )
}

fn profile_id_for_endpoint(endpoint: &Url) -> Option<&'static str> {
    if is_opencode_go_route(endpoint) {
        return Some("opencode-go");
    }
    match endpoint.host_str()? {
        "api.openai.com" => Some("openai"),
        "api.minimax.io" => Some("minimax"),
        "api.deepseek.com" => Some("deepseek"),
        _ => None,
    }
}

fn duration_millis(duration: Duration) -> u64 {
    duration.as_millis().min(u64::MAX as u128) as u64
}

fn public_endpoint(endpoint: &Url) -> String {
    let mut endpoint = endpoint.clone();
    let _ = endpoint.set_username("");
    let _ = endpoint.set_password(None);
    endpoint.set_query(None);
    endpoint.set_fragment(None);
    endpoint.to_string()
}

fn sanitize_provider_status(mut status: ProviderStatus) -> ProviderStatus {
    status.endpoint = match Url::parse(&status.endpoint) {
        Ok(endpoint) => public_endpoint(&endpoint),
        Err(_) => status
            .endpoint
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .chars()
            .filter(|character| !character.is_control())
            .take(2_048)
            .collect(),
    };
    status
}

fn display_model(model: &str) -> Option<String> {
    let model = model
        .trim()
        .chars()
        .filter(|character| !character.is_control())
        .take(128)
        .collect::<String>();
    (!model.is_empty()).then_some(model)
}

fn display_provider_id(provider_id: &str) -> String {
    let provider_id = provider_id
        .trim()
        .chars()
        .filter(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
        .take(64)
        .collect::<String>();
    if provider_id.is_empty() {
        "requested-provider".into()
    } else {
        provider_id
    }
}

fn configured_model_detail(model: &str) -> String {
    display_model(model)
        .map(|model| format!("Model: {model}"))
        .unwrap_or_else(|| "No model configured".into())
}

fn reachable_detail(model: &str) -> String {
    display_model(model)
        .map(|model| format!("Reachable; configured model: {model}"))
        .unwrap_or_else(|| "Reachable; no model configured".into())
}

#[cfg(test)]
mod continuation_contract_tests;

#[cfg(test)]
mod truncation_tests;

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::process::{Command, Stdio};
    use std::sync::mpsc as std_mpsc;
    use std::thread;
    use std::time::Instant;

    use super::*;
    use argentum_domain::usage_refresh::UsageSource;

    struct MockServer {
        endpoint: String,
        request: std_mpsc::Receiver<String>,
        handle: thread::JoinHandle<()>,
    }

    #[test]
    fn a_local_model_gets_the_tool_fields_without_rules_between_them() {
        // With the rules, llama.cpp dropped the fields, and every local model
        // called read_text without a path.
        let mut schema = serde_json::json!({
            "type": "object",
            "properties": {"path": {"oneOf": [{"type": "string"}]}, "line": {"type": "integer"}},
            "required": ["path"],
            "oneOf": [{"required": ["line"]}, {"not": {"required": ["line"]}}],
            "additionalProperties": false
        });
        let mut expected = schema.clone();
        expected.as_object_mut().unwrap().remove("oneOf");
        plain_object_schema(&mut schema);
        assert_eq!(schema, expected);
    }

    #[tokio::test]
    async fn a_local_model_gets_a_picture_only_with_the_file_that_reads_it() {
        let props = |vision: bool| {
            serde_json::json!({"default_generation_settings":{"n_ctx":8192},
                "chat_template":"text only","modalities":{"vision":vision,"audio":false}})
            .to_string()
        };
        let reply = |body: String| {
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
        };
        let picture = large_picture();
        let mut request = tool_catalog_request(0);
        request.model = "fixture.gguf".into();
        request.output_limit = 0;
        request.prompt_images = vec![picture.clone()];
        for (answers, reads) in [
            (vec![props(false)], false),
            (
                vec![props(true), r#"{"input_tokens":1900}"#.to_owned()],
                true,
            ),
        ] {
            let asked = answers.len();
            let answers = answers.into_iter().map(reply).collect();
            let (endpoint, requests, worker) = spawn_mock_server_sequence(answers);
            let provider = OpenAiCompatibleProvider::new_local_sidecar(
                &endpoint,
                "fixture.gguf",
                SecretValue::new("synthetic-auth"),
            )
            .unwrap();
            let checked = provider.validate_request(&request).await;
            let requests = requests.recv_timeout(Duration::from_secs(2)).unwrap();
            worker.join().unwrap();
            assert_eq!(requests.len(), asked);
            if reads {
                assert_eq!(checked.unwrap().exact_input_tokens, Some(1900));
                assert!(requests[1].contains(picture.data_url()));
            } else {
                assert!(matches!(
                    checked,
                    Err(ProviderError::LocalCapabilityUnsupported { capability })
                        if capability.starts_with("pictures")
                ));
            }
        }
    }

    #[tokio::test]
    async fn sidecar_tools_and_uncapped_output_use_identical_count_and_generation_bodies() {
        let reply = |body: serde_json::Value| {
            let body = body.to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
        };
        let props = serde_json::json!({"default_generation_settings":{"n_ctx":8192},"chat_template":"synthetic tool template","chat_template_caps":{"supports_tools":true,"supports_tool_calls":true}});
        let answer = serde_json::to_string(&vec!["long-json-value"; 2500]).unwrap();
        let frame =
            serde_json::json!({"choices":[{"delta":{"content":answer},"finish_reason":"stop"}]});
        let stream=format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {frame}\n\ndata: [DONE]\n\n");
        let (endpoint, requests, worker) = spawn_mock_server_sequence(vec![
            reply(props),
            reply(serde_json::json!({"input_tokens":64})),
            stream,
        ]);
        let provider = OpenAiCompatibleProvider::new_local_sidecar(
            &endpoint,
            "fixture.gguf",
            SecretValue::new("synthetic-auth"),
        )
        .unwrap();
        let mut request = tool_catalog_request(1);
        request.model = "fixture.gguf".into();
        request.output_limit = 0;
        let validation = provider.validate_request(&request).await.unwrap();
        assert_eq!(validation.exact_input_tokens, Some(64));
        assert_eq!(validation.context_tokens, Some(8192));
        assert_eq!(validation.output_limit, 0);
        let (tx, mut rx) = mpsc::channel(8);
        provider.stream(request, tx).await.unwrap();
        let mut output = String::new();
        while let Some(event) = rx.recv().await {
            if let ProviderEvent::Delta(s) = event {
                output.push_str(&s);
            }
        }
        assert_eq!(output, answer);
        let requests = requests.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        assert!(requests[0].starts_with("GET /props "));
        assert!(requests[1].starts_with("POST /v1/chat/completions/input_tokens "));
        let body = |request: &str| {
            serde_json::from_str::<serde_json::Value>(request.split_once("\r\n\r\n").unwrap().1)
                .unwrap()
        };
        assert_eq!(body(&requests[1]), body(&requests[2]));
        assert_eq!(body(&requests[2])["max_tokens"], -1);
        assert_eq!(body(&requests[2])["tools"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn context_variants_validate_exact_loaded_size_and_reject_mismatch() {
        let reply = |body: serde_json::Value| {
            let body = body.to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len())
        };
        for size in SIDECAR_CONTEXT_VARIANTS {
            for matches in [true, false] {
                let actual = if matches { size } else { size / 2 };
                let mut replies = vec![reply(
                    serde_json::json!({"default_generation_settings":{"n_ctx":actual},"chat_template":"fixture tool template","chat_template_caps":{"supports_tools":true,"supports_tool_calls":true}}),
                )];
                if matches {
                    replies.push(reply(serde_json::json!({"input_tokens":size-100})));
                }
                let (endpoint, requests, worker) = spawn_mock_server_sequence(replies);
                let provider = OpenAiCompatibleProvider::new_local_sidecar_with_context(
                    endpoint,
                    "fixture.gguf",
                    SecretValue::new("synthetic-auth"),
                    size,
                )
                .unwrap();
                let mut request = tool_catalog_request(1);
                request.model = "fixture.gguf".into();
                request.output_limit = 0;
                let result = provider.validate_request(&request).await;
                if matches {
                    let v = result.unwrap();
                    assert_eq!(v.context_tokens, Some(u64::from(size)));
                    assert_eq!(v.exact_input_tokens, Some(u64::from(size - 100)));
                } else {
                    assert!(matches!(
                        result,
                        Err(ProviderError::LocalRuntimeUnavailable { .. })
                    ));
                }
                let observed = requests.recv_timeout(Duration::from_secs(2)).unwrap();
                assert_eq!(observed.len(), if matches { 2 } else { 1 });
                worker.join().unwrap();
            }
        }
    }

    #[tokio::test]
    async fn sidecar_rejects_a_loaded_template_that_drops_tools() {
        let body=serde_json::json!({"default_generation_settings":{"n_ctx":8192},"chat_template":"text only","chat_template_caps":{"supports_tools":false,"supports_tool_calls":false}}).to_string();
        let server = spawn_mock_server(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            ),
            Duration::ZERO,
        );
        let provider = OpenAiCompatibleProvider::new_local_sidecar(
            &server.endpoint,
            "fixture.gguf",
            SecretValue::new("synthetic-auth"),
        )
        .unwrap();
        let mut request = tool_catalog_request(1);
        request.model = "fixture.gguf".into();
        assert!(matches!(
            provider.validate_request(&request).await,
            Err(ProviderError::LocalCapabilityUnsupported { .. })
        ));
        assert!(server.finish().starts_with("GET /props "));
    }

    #[tokio::test]
    async fn sidecar_truncated_tools_are_not_emitted_as_executable_calls() {
        let frame = serde_json::json!({"choices":[{"delta":{"content":"partial visible answer","tool_calls":[{"index":0,"id":"partial","type":"function","function":{"name":"read_text","arguments":"{\"path\":"}}]},"finish_reason":"length"}]});
        let server=spawn_mock_server(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {frame}\n\ndata: [DONE]\n\n"),Duration::ZERO);
        let provider = OpenAiCompatibleProvider::new_local_sidecar(
            &server.endpoint,
            "fixture.gguf",
            SecretValue::new("synthetic-auth"),
        )
        .unwrap();
        let mut request = tool_catalog_request(1);
        request.model = "fixture.gguf".into();
        request.output_limit = 0;
        let (tx, mut rx) = mpsc::channel(8);
        assert!(matches!(
            provider.stream(request, tx).await,
            Err(ProviderError::ResponseTruncated(_))
        ));
        let mut visible = false;
        while let Some(event) = rx.recv().await {
            assert!(!matches!(
                event,
                ProviderEvent::ToolCall(_) | ProviderEvent::Completed
            ));
            visible |= matches!(event, ProviderEvent::Delta(_));
        }
        assert!(visible);
        server.finish();
    }

    const PROXY_ENVIRONMENT_NAMES: [&str; 6] = [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ];
    const PROXY_CHILD_CASE: &str = "ARGENTUM_PROVIDER_PROXY_CHILD_CASE";
    const PROXY_CHILD_DIRECT_ENDPOINT: &str = "ARGENTUM_PROVIDER_PROXY_CHILD_DIRECT_ENDPOINT";
    const PROXY_CHILD_PROXY_ENDPOINT: &str = "ARGENTUM_PROVIDER_PROXY_CHILD_PROXY_ENDPOINT";

    struct ObservedServer {
        endpoint: String,
        stop: std_mpsc::Sender<()>,
        handle: thread::JoinHandle<Option<String>>,
    }

    impl ObservedServer {
        fn finish(self) -> Option<String> {
            let _ = self.stop.send(());
            // Wait for the worker itself, not a second, competing timeout.
            self.handle.join().expect("observed server")
        }
    }

    fn spawn_observed_server(response: String) -> ObservedServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind observed server");
        listener
            .set_nonblocking(true)
            .expect("set observed server nonblocking");
        let address = listener.local_addr().expect("observed address");
        let (stop, stop_receiver) = std_mpsc::channel();
        let handle = thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .set_nonblocking(false)
                            .expect("set observed stream blocking");
                        let request =
                            String::from_utf8_lossy(&read_mock_request(&mut stream)).into_owned();
                        // Oversized-response tests deliberately stop reading early.
                        stream
                            .set_write_timeout(Some(Duration::from_secs(1)))
                            .expect("set observed write timeout");
                        let _ = stream.write_all(response.as_bytes());
                        break Some(request);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if stop_receiver.try_recv().is_ok() || Instant::now() >= deadline {
                            break None;
                        }
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("accept observed request: {error}"),
                }
            }
        });

        ObservedServer {
            endpoint: format!("http://{address}/v1"),
            stop,
            handle,
        }
    }

    #[test]
    fn finishing_an_observer_does_not_discard_a_queued_request() {
        let server = spawn_observed_server(String::new());
        let addr = server
            .endpoint
            .trim_start_matches("http://")
            .trim_end_matches("/v1");
        let mut client = TcpStream::connect(addr).expect("connect to observer");
        client
            .write_all(b"GET /queued HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        assert!(server.finish().unwrap().starts_with("GET /queued "));
    }

    #[tokio::test]
    async fn a_balance_is_read_with_the_saved_key_from_a_local_fake_server() {
        let body =
            r#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"42.50"}]}"#;
        let server = spawn_observed_server(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        let provider = OpenAiCompatibleProvider::new(
            &server.endpoint,
            "deepseek-chat",
            Some(SecretValue::new("fixture-balance-key")),
            ProviderKind::OpenAiCompatible,
            "DeepSeek",
        )
        .unwrap();
        // The fake server is not DeepSeek's host, so no balance is offered.
        assert_eq!(provider.usage_report().await.unwrap(), None);
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/user/balance")
            .unwrap();
        let balance = provider
            .fetch_usage(UsageSource::DeepSeek, url, false)
            .await
            .unwrap()
            .unwrap()
            .balance
            .unwrap();
        assert_eq!(balance.remaining, "42.50 USD");
        assert_eq!(balance.short, "$42.50");
        let request = server.finish().expect("balance request");
        assert!(request.starts_with("GET /user/balance "), "{request}");
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-balance-key"));

        let keyless = OpenAiCompatibleProvider::new(
            "http://127.0.0.1:9/v1",
            "deepseek-chat",
            None,
            ProviderKind::OpenAiCompatible,
            "DeepSeek",
        )
        .unwrap();
        assert!(keyless
            .fetch_usage(
                UsageSource::DeepSeek,
                Url::parse("http://127.0.0.1:9/user/balance").unwrap(),
                false
            )
            .await
            .is_err());
    }

    #[tokio::test]
    async fn an_openrouter_key_that_cannot_read_credits_reads_its_own_limit() {
        let body = r#"{"data":{"label":"k","limit":20,"limit_remaining":12.4,"usage":7.6,"is_free_tier":false}}"#;
        let server = spawn_observed_server(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ));
        let provider = OpenAiCompatibleProvider::new(
            &server.endpoint,
            "deepseek/deepseek-v4-pro",
            Some(SecretValue::new("fixture-router-key")),
            ProviderKind::OpenAiCompatible,
            "OpenRouter",
        )
        .unwrap();
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/api/v1/key")
            .unwrap();
        let balance = provider
            .fetch_usage(UsageSource::OpenRouter, url, true)
            .await
            .unwrap()
            .unwrap()
            .balance
            .unwrap();
        assert_eq!(balance.short, "$12.40");
        let request = server.finish().expect("key request");
        assert!(request.starts_with("GET /api/v1/key "), "{request}");
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-router-key"));
        // A refused or failing read is an error, so callers keep the last value.
        let refused = spawn_observed_server(json_reply("401 Unauthorized", "{}"));
        let provider = OpenAiCompatibleProvider::new(
            &refused.endpoint,
            "m",
            Some(SecretValue::new("fixture-router-key")),
            ProviderKind::OpenAiCompatible,
            "OpenRouter",
        )
        .unwrap();
        let url = Url::parse(&refused.endpoint)
            .unwrap()
            .join("/api/v1/credits")
            .unwrap();
        assert!(matches!(
            provider
                .fetch_usage(UsageSource::OpenRouter, url, false)
                .await,
            Err(ProviderError::ProbeHttpStatus { status: 401 })
        ));
    }

    fn go_provider(endpoint: &str, key: Option<&str>) -> OpenAiCompatibleProvider {
        OpenAiCompatibleProvider::new(
            endpoint,
            "deepseek-v4.1-flash",
            key.map(SecretValue::new),
            ProviderKind::OpenAiCompatible,
            "OpenCode Go",
        )
        .unwrap()
    }

    fn json_reply(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}
Content-Type: application/json
Content-Length: {}
Connection: close

{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn go_usage_is_fetched_with_the_key_in_the_header_only() {
        let body = r#"{"usage":{"rolling":{"status":"ok","percent":10,"resetsAt":"2026-12-16T15:00:00Z"},"weekly":{"status":"rate-limited","percent":100,"resetsAt":"2026-12-20T00:00:00Z"}}}"#;
        let server = spawn_observed_server(json_reply("200 OK", body));
        let provider = go_provider(&server.endpoint, Some("fixture-go-key"));
        // The fake server is not OpenCode's host, so the public call offers nothing.
        assert_eq!(provider.usage_report().await.unwrap(), None);
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/zen/go/v1/usage")
            .unwrap();
        let usage = provider
            .fetch_usage(UsageSource::OpenCodeGo, url, false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(usage.windows.len(), 2);
        assert!(usage.windows[1].limited);
        let request = server.finish().expect("usage request");
        assert!(request.starts_with("GET /zen/go/v1/usage "), "{request}");
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer fixture-go-key"));
        assert!(!lower.contains("x-opencode-org-id"));
    }

    #[tokio::test]
    async fn go_usage_403_is_no_allowance_and_other_failures_are_errors() {
        let server = spawn_observed_server(json_reply("403 Forbidden", "{}"));
        let provider = go_provider(&server.endpoint, Some("fixture-go-key"));
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/zen/go/v1/usage")
            .unwrap();
        assert_eq!(
            provider
                .fetch_usage(UsageSource::OpenCodeGo, url.clone(), false)
                .await
                .unwrap(),
            None
        );
        drop(server.finish());

        let server = spawn_observed_server(json_reply("401 Unauthorized", "{}"));
        let provider = go_provider(&server.endpoint, Some("fixture-go-key"));
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/zen/go/v1/usage")
            .unwrap();
        assert!(provider
            .fetch_usage(UsageSource::OpenCodeGo, url, false)
            .await
            .is_err());
        drop(server.finish());

        let server = spawn_observed_server(json_reply("200 OK", "{\"usage\":5}"));
        let provider = go_provider(&server.endpoint, Some("fixture-go-key"));
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/zen/go/v1/usage")
            .unwrap();
        assert!(provider
            .fetch_usage(UsageSource::OpenCodeGo, url, false)
            .await
            .is_err());
        drop(server.finish());

        let big = format!("{{\"pad\":\"{}\"}}", "x".repeat(MAX_PROBE_BODY_BYTES + 10));
        let server = spawn_observed_server(json_reply("200 OK", &big));
        let provider = go_provider(&server.endpoint, Some("fixture-go-key"));
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/zen/go/v1/usage")
            .unwrap();
        assert!(matches!(
            provider
                .fetch_usage(UsageSource::OpenCodeGo, url, false)
                .await,
            Err(ProviderError::ProbeResponseTooLarge { .. })
        ));
        drop(server.finish());

        let keyless = go_provider("http://127.0.0.1:9/v1", None);
        assert!(keyless
            .fetch_usage(
                UsageSource::OpenCodeGo,
                Url::parse("http://127.0.0.1:9/zen/go/v1/usage").unwrap(),
                false,
            )
            .await
            .is_err());
    }

    #[tokio::test]
    async fn a_minimax_key_that_is_not_a_coding_plan_key_shows_nothing() {
        for status in ["401 Unauthorized", "403 Forbidden"] {
            let server = spawn_observed_server(json_reply(status, "{}"));
            let provider = OpenAiCompatibleProvider::new(
                &server.endpoint,
                "MiniMax-M2.7",
                Some(SecretValue::new("fixture-minimax-key")),
                ProviderKind::OpenAiCompatible,
                "MiniMax",
            )
            .unwrap();
            let url = Url::parse(&server.endpoint)
                .unwrap()
                .join("/backend/account/token_plan/remains_percent")
                .unwrap();
            assert_eq!(
                provider
                    .fetch_usage(UsageSource::MiniMax, url, false)
                    .await
                    .unwrap(),
                None
            );
            let request = server.finish().expect("usage request");
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-minimax-key"));
        }
        // Any other failure is an error, so the last reading stays.
        let server = spawn_observed_server(json_reply("500 Internal Server Error", "{}"));
        let provider = OpenAiCompatibleProvider::new(
            &server.endpoint,
            "MiniMax-M2.7",
            Some(SecretValue::new("fixture-minimax-key")),
            ProviderKind::OpenAiCompatible,
            "MiniMax",
        )
        .unwrap();
        let url = Url::parse(&server.endpoint).unwrap().join("/x").unwrap();
        assert!(provider
            .fetch_usage(UsageSource::MiniMax, url, false)
            .await
            .is_err());
        drop(server.finish());
    }

    #[tokio::test]
    async fn a_new_provider_balance_is_read_from_a_local_fake_server() {
        let body = r#"{"code":0,"data":{"available_balance":49.58894,"voucher_balance":46.58893,"cash_balance":3.00001},"scode":"0x0","status":true}"#;
        let server = spawn_observed_server(json_reply("200 OK", body));
        let provider = OpenAiCompatibleProvider::new(
            &server.endpoint,
            "kimi-k3",
            Some(SecretValue::new("fixture-moonshot-key")),
            ProviderKind::OpenAiCompatible,
            "Moonshot",
        )
        .unwrap();
        // The fake server is not Moonshot's host, so the public call offers nothing.
        assert_eq!(provider.usage_report().await.unwrap(), None);
        let url = Url::parse(&server.endpoint)
            .unwrap()
            .join("/v1/users/me/balance")
            .unwrap();
        let report = provider
            .fetch_usage(UsageSource::Moonshot, url, false)
            .await
            .unwrap()
            .unwrap();
        assert!(report.windows.is_empty());
        assert_eq!(report.balance.unwrap().short, "$49.59");
        let request = server.finish().expect("balance request");
        assert!(
            request.starts_with("GET /v1/users/me/balance "),
            "{request}"
        );
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-moonshot-key"));
    }

    fn source_config(url: &str) -> argentum_domain::usage_settings::UsageSourceConfig {
        argentum_domain::usage_settings::UsageSourceConfig {
            id: "usage-2".into(),
            label: "Team".into(),
            url: url.into(),
        }
    }

    #[tokio::test]
    async fn a_custom_source_is_read_with_its_own_key_only() {
        let body = r#"{"windows":[{"kind":"weekly","label":"Seats","used_percent":30}],"balance":{"amount":"4.5","currency":"USD"}}"#;
        let server = spawn_observed_server(json_reply("200 OK", body));
        let registry = ProviderRegistry::with_credentials(ProviderCredentials::default());
        registry
            .set_credential("usage-2", SecretValue::new("fixture-source-key"))
            .unwrap();
        // A provider key for another profile is never sent to a source.
        registry
            .set_credential("deepseek", SecretValue::new("fixture-chat-key"))
            .unwrap();
        let source = source_config(&format!("{}/usage", server.endpoint));
        let report = registry.read_usage_source(&source).await.unwrap();
        assert_eq!(report.windows[0].name(), "Seats");
        assert_eq!(report.balance.unwrap().short, "$4.5");
        let request = server.finish().expect("source request");
        assert!(request.starts_with("GET /v1/usage "), "{request}");
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("authorization: bearer fixture-source-key"));
        assert!(!lower.contains("fixture-chat-key"));
    }

    #[tokio::test]
    async fn a_custom_source_without_a_key_sends_no_authorization() {
        let server =
            spawn_observed_server(json_reply("200 OK", r#"{"windows":[{"used_percent":1}]}"#));
        let registry = ProviderRegistry::with_credentials(ProviderCredentials::default());
        let source = source_config(&format!("{}/usage", server.endpoint));
        assert!(registry.read_usage_source(&source).await.is_ok());
        let request = server.finish().expect("source request");
        assert!(!request.to_ascii_lowercase().contains("authorization"));
    }

    #[tokio::test]
    async fn a_custom_source_does_not_follow_a_redirect_and_refuses_bad_replies() {
        let target =
            spawn_observed_server(json_reply("200 OK", r#"{"windows":[{"used_percent":1}]}"#));
        let redirect = format!(
            "HTTP/1.1 302 Found\r\nLocation: {}/other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            target.endpoint
        );
        let source_server = spawn_observed_server(redirect);
        let registry = ProviderRegistry::with_credentials(ProviderCredentials::default());
        registry
            .set_credential("usage-2", SecretValue::new("fixture-source-key"))
            .unwrap();
        let source = source_config(&format!("{}/usage", source_server.endpoint));
        assert!(matches!(
            registry.read_usage_source(&source).await,
            Err(ProviderError::ProbeHttpStatus { status: 302 })
        ));
        drop(source_server.finish());
        assert!(target.finish().is_none(), "the redirect target was asked");

        let big = format!(
            "{{\"pad\":\"{}\"}}",
            "x".repeat(custom_usage::MAX_SOURCE_BODY_BYTES + 10)
        );
        let server = spawn_observed_server(json_reply("200 OK", &big));
        let source = source_config(&format!("{}/usage", server.endpoint));
        assert!(matches!(
            registry.read_usage_source(&source).await,
            Err(ProviderError::ProbeResponseTooLarge { .. })
        ));
        drop(server.finish());

        for (status, body) in [
            ("500 Internal Server Error", "{}"),
            ("200 OK", "{\"windows\":[{\"used_percent\":\"5\"}]}"),
            ("200 OK", "not json"),
        ] {
            let server = spawn_observed_server(json_reply(status, body));
            let source = source_config(&format!("{}/usage", server.endpoint));
            assert!(registry.read_usage_source(&source).await.is_err());
            drop(server.finish());
        }

        // Plain HTTP to another computer and an address with credentials are
        // refused before anything is sent.
        for refused in [
            "http://usage.example.com/me",
            "https://user:secret@usage.example.com/me",
        ] {
            assert!(registry
                .read_usage_source(&source_config(refused))
                .await
                .is_err());
        }
    }

    impl MockServer {
        fn finish(self) -> String {
            let request = self
                .request
                .recv_timeout(Duration::from_secs(1))
                .expect("mock request");
            self.handle.join().expect("mock server");
            request
        }
    }

    fn spawn_mock_server(response: String, delay: Duration) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().expect("mock address");
        let (request_sender, request) = std_mpsc::channel();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept mock request");
            let request_bytes = read_mock_request(&mut stream);
            request_sender
                .send(String::from_utf8_lossy(&request_bytes).into_owned())
                .expect("record mock request");
            thread::sleep(delay);
            let _ = stream.write_all(response.as_bytes());
        });

        MockServer {
            endpoint: format!("http://{address}/v1"),
            request,
            handle,
        }
    }

    fn read_mock_request(stream: &mut TcpStream) -> Vec<u8> {
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .expect("set mock read timeout");
        let mut request_bytes = Vec::new();
        let mut buffer = [0_u8; 2_048];
        loop {
            let count = stream.read(&mut buffer).expect("read mock request");
            if count == 0 {
                break;
            }
            request_bytes.extend_from_slice(&buffer[..count]);
            if let Some(header_end) = request_bytes
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .map(|index| index + 4)
            {
                let headers = String::from_utf8_lossy(&request_bytes[..header_end]);
                let content_length = headers.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                });
                let request_complete = match content_length {
                    Some(length) => request_bytes.len() >= header_end + length,
                    None => true,
                };
                if request_complete {
                    break;
                }
            }
        }
        request_bytes
    }

    pub(super) fn spawn_mock_server_sequence(
        responses: Vec<String>,
    ) -> (
        String,
        std_mpsc::Receiver<Vec<String>>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        let address = listener.local_addr().expect("mock address");
        let (sender, receiver) = std_mpsc::channel();
        let handle = thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let (mut stream, _) = listener.accept().expect("accept mock request");
                requests
                    .push(String::from_utf8_lossy(&read_mock_request(&mut stream)).into_owned());
                stream
                    .write_all(response.as_bytes())
                    .expect("write mock response");
            }
            sender.send(requests).expect("record mock requests");
        });
        (format!("http://{address}/v1"), receiver, handle)
    }

    fn json_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    pub(super) fn event_stream_response(body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    pub(super) fn test_provider(
        endpoint: &str,
        api_key: Option<SecretValue>,
    ) -> OpenAiCompatibleProvider {
        OpenAiCompatibleProvider::new(
            endpoint,
            "local/model",
            api_key,
            ProviderKind::OpenAiCompatible,
            "Test provider",
        )
        .expect("provider")
    }

    pub(super) fn empty_model_request() -> ModelRequest {
        ModelRequest {
            prompt_images: Vec::new(),
            disable_thinking: false,
            require_tool_call: false,
            continuation_scope: None,
            output_limit: 4096,
            model: "local/model".into(),
            system: None,
            history: Vec::new(),
            prompt: "test".into(),
            tools: Vec::new(),
            tool_exchanges: Vec::new(),
        }
    }

    pub(super) fn prepared_fixture(
        endpoint: &str,
    ) -> (
        ProviderProfile,
        argentum_domain::context_budget::ModelBudget,
        ModelRequest,
    ) {
        let profile = ProviderProfile {
            id: "perf04-compatible".into(),
            label: "PERF04 compatible".into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: "local/model".into(),
            selected: true,
        };
        let budget = argentum_domain::context_budget::ModelBudget {
            revision: uuid::Uuid::new_v4(),
            profile_id: profile.id.clone(),
            provider_kind: profile.kind,
            endpoint: profile.endpoint.clone(),
            model: profile.model.clone(),
            usable_context_tokens: 204_800,
            input_limit_tokens: Some(196_608),
            maximum_output_tokens: 2_048,
            requested_output_tokens: 1_024,
            uncertainty_tokens: 1_024,
        };
        let mut request = empty_model_request();
        request.output_limit = budget.requested_output_tokens;
        request.system = Some("synthetic CRLF\r\nUnicode: Tere maailm".into());
        request.history.push(ModelMessage {
            role: ModelMessageRole::User,
            content: "quoted \"history\"".into(),
            tool_exchange: None,
        });
        request.tools.push(ModelToolDefinition {
            name: "read_text".into(),
            description: "Read one synthetic path".into(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"],
                "additionalProperties": false
            }),
        });
        (profile, budget, request)
    }

    fn compression_sse_done() -> &'static str {
        concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        )
    }

    fn large_compression_request() -> ModelRequest {
        // Well above the compression threshold once encoded as JSON.
        ModelRequest {
            prompt: "fallback prompt ".repeat(4_000),
            ..empty_model_request()
        }
    }

    /// A provider whose endpoint is allowlisted and whose traffic goes to a
    /// local mock. `path` gives each test its own refusal memory.
    fn allowlisted_test_provider(completion: &str, path: &str) -> OpenAiCompatibleProvider {
        let mut provider = test_provider(completion, None);
        provider.endpoint = Url::parse(&format!("https://api.cerebras.ai/{path}")).unwrap();
        provider.test_completion_endpoint = Some(Url::parse(completion).unwrap());
        provider
    }

    #[tokio::test]
    async fn large_allowlisted_request_is_sent_gzipped_once() {
        let (endpoint, requests, worker) =
            spawn_mock_server_sequence(vec![event_stream_response(compression_sse_done())]);
        let provider = allowlisted_test_provider(&endpoint, "v1/gzip-test/");
        let (sender, _receiver) = mpsc::channel(8);
        provider
            .stream(large_compression_request(), sender)
            .await
            .expect("gzipped stream succeeds");
        worker.join().expect("mock server");
        let requests = requests
            .recv_timeout(Duration::from_secs(5))
            .expect("recorded requests");
        assert_eq!(requests.len(), 1);
        assert!(requests[0]
            .to_ascii_lowercase()
            .contains("content-encoding: gzip"));
    }

    #[tokio::test]
    async fn small_and_unlisted_requests_are_sent_plain() {
        let (endpoint, requests, worker) = spawn_mock_server_sequence(vec![
            event_stream_response(compression_sse_done()),
            event_stream_response(compression_sse_done()),
        ]);
        let small = allowlisted_test_provider(&endpoint, "v1/small-test/");
        let (sender, _receiver) = mpsc::channel(8);
        small
            .stream(empty_model_request(), sender)
            .await
            .expect("small stream succeeds");

        let mut unlisted = test_provider(&endpoint, None);
        unlisted.endpoint = Url::parse("https://api.openai.com/v1/").unwrap();
        unlisted.test_completion_endpoint = Some(Url::parse(&endpoint).unwrap());
        let (sender, _receiver) = mpsc::channel(8);
        unlisted
            .stream(large_compression_request(), sender)
            .await
            .expect("unlisted stream succeeds");

        worker.join().expect("mock server");
        let requests = requests
            .recv_timeout(Duration::from_secs(5))
            .expect("recorded requests");
        assert_eq!(requests.len(), 2);
        for request in &requests {
            assert!(!request.to_ascii_lowercase().contains("content-encoding"));
        }
    }

    #[tokio::test]
    async fn gzip_400_refusal_is_resent_plain_once_then_the_endpoint_stays_plain() {
        let refused = "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned();
        let (endpoint, requests, worker) = spawn_mock_server_sequence(vec![
            refused,
            event_stream_response(compression_sse_done()),
            event_stream_response(compression_sse_done()),
        ]);
        let provider = allowlisted_test_provider(&endpoint, "v1/bad-request-test/");
        for _ in 0..2 {
            let (sender, _receiver) = mpsc::channel(8);
            provider
                .stream(large_compression_request(), sender)
                .await
                .expect("stream succeeds after a 400 refusal");
        }
        worker.join().expect("mock server");
        let requests = requests
            .recv_timeout(Duration::from_secs(5))
            .expect("recorded requests");
        assert_eq!(
            requests.len(),
            3,
            "one gzip attempt, one plain resend, one plain call"
        );
        assert!(requests[0]
            .to_ascii_lowercase()
            .contains("content-encoding: gzip"));
        assert!(!requests[1]
            .to_ascii_lowercase()
            .contains("content-encoding"));
        assert!(requests[1].contains("fallback prompt"));
        assert!(!requests[2]
            .to_ascii_lowercase()
            .contains("content-encoding"));
    }

    #[tokio::test]
    async fn gzip_refusal_is_resent_plain_once_then_the_endpoint_stays_plain() {
        let refused = "HTTP/1.1 415 Unsupported Media Type\r\nContent-Type: text/plain\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned();
        let (endpoint, requests, worker) = spawn_mock_server_sequence(vec![
            refused,
            event_stream_response(compression_sse_done()),
            event_stream_response(compression_sse_done()),
        ]);
        let provider = allowlisted_test_provider(&endpoint, "v1/refusal-test/");
        for _ in 0..2 {
            let (sender, _receiver) = mpsc::channel(8);
            provider
                .stream(large_compression_request(), sender)
                .await
                .expect("stream succeeds after refusal");
        }
        worker.join().expect("mock server");
        let requests = requests
            .recv_timeout(Duration::from_secs(5))
            .expect("recorded requests");
        assert_eq!(
            requests.len(),
            3,
            "one gzip attempt, one plain resend, one plain call"
        );
        assert!(requests[0]
            .to_ascii_lowercase()
            .contains("content-encoding: gzip"));
        assert!(!requests[1]
            .to_ascii_lowercase()
            .contains("content-encoding"));
        assert!(requests[1].contains("fallback prompt"));
        assert!(!requests[2]
            .to_ascii_lowercase()
            .contains("content-encoding"));
    }

    #[tokio::test]
    async fn prepared_compatible_request_reuses_the_exact_admitted_body() {
        let _lock = THINKING_MODE_TEST_LOCK.lock().await;
        let response = event_stream_response(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        ));
        let (endpoint, requests, worker) =
            spawn_mock_server_sequence(vec![response.clone(), response]);
        let provider = test_provider(&endpoint, None);
        let (profile, budget, request) = prepared_fixture(&endpoint);
        let mut legacy = build_chat_request_inner(request.clone(), false, false, false)
            .expect("legacy adapter body");
        apply_chat_reasoning(
            &mut legacy,
            &Url::parse(&endpoint).expect("mock endpoint"),
            &request.model,
            request.disable_thinking,
            true,
        );
        let expected = serde_json::to_vec(&legacy).expect("legacy wire encoding");
        let prepared = provider
            .prepare_request(&profile, &budget, request)
            .expect("prepared request");
        let PreparedTransport::Compatible(compatible) = &prepared.transport else {
            panic!("compatible body was not retained");
        };
        assert_eq!(compatible.body.as_ref(), expected);
        assert_eq!(
            prepared.accounting().wire_bytes(),
            Some(compatible.body.len() as u64)
        );
        assert!(!format!("{prepared:?}").contains("Tere maailm"));
        let validation = provider
            .validate_prepared_request(&prepared)
            .await
            .expect("prepared validation");
        for _ in 0..2 {
            let (sender, mut receiver) = mpsc::channel(4);
            provider
                .stream_prepared_validated_with_cancellation(
                    &prepared,
                    &validation,
                    sender,
                    CancellationToken::new(),
                )
                .await
                .expect("prepared dispatch");
            assert!(matches!(
                receiver.recv().await,
                Some(ProviderEvent::Delta(_))
            ));
            assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        }
        let observed = requests
            .recv_timeout(Duration::from_secs(1))
            .expect("two observed requests");
        worker.join().expect("server worker");
        assert_eq!(observed.len(), 2);
        for wire in observed {
            let (headers, body) = wire.split_once("\r\n\r\n").expect("HTTP request");
            assert!(headers
                .to_ascii_lowercase()
                .contains("content-type: application/json"));
            assert_eq!(body.as_bytes(), expected);
        }

        let other = test_provider("http://127.0.0.1:1/v1/", None);
        assert!(matches!(
            other.prepared_compatible_body(&prepared),
            Err(ProviderError::PreparedRequestBindingMismatch)
        ));
    }

    fn tool_catalog_request(count: usize) -> ModelRequest {
        let mut request = empty_model_request();
        request.tools = (0..count)
            .map(|index| ModelToolDefinition {
                name: format!("tool_{index}"),
                description: "Bounded test tool".into(),
                parameters: serde_json::json!({"type":"object","properties":{}}),
            })
            .collect();
        request
    }

    #[tokio::test]
    async fn tool_contract_boundary_reaches_production_http_adapter() {
        let request = tool_catalog_request(ModelToolContract::MAX_DEFINITIONS);
        ModelToolContract::validate_catalog(&request.tools).unwrap();
        let server = spawn_observed_server(event_stream_response(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"ok\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        )));
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(4);
        provider.stream(request, sender).await.unwrap();
        assert!(matches!(
            receiver.recv().await,
            Some(ProviderEvent::Delta(_))
        ));
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let wire = server.finish().expect("boundary request reached HTTP");
        let (_, body) = wire.split_once("\r\n\r\n").unwrap();
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(
            body["tools"].as_array().unwrap().len(),
            ModelToolContract::MAX_DEFINITIONS
        );
    }

    #[tokio::test]
    async fn tool_contract_rejects_invalid_local_requests_before_http() {
        let mut malformed = tool_catalog_request(1);
        malformed.tools[0].parameters = serde_json::json!(["not-a-schema-canary"]);
        let mut oversized = tool_catalog_request(1);
        oversized.tools[0].parameters =
            serde_json::json!({"description":"x".repeat(ModelToolContract::MAX_SCHEMA_BYTES)});
        let mut duplicate = tool_catalog_request(2);
        duplicate.tools[1].name = duplicate.tools[0].name.clone();
        let mut invalid_exchange = tool_catalog_request(1);
        invalid_exchange.tool_exchanges.push(ModelToolExchange {
            chatgpt_continuation: None,
            claude_continuation: None,
            assistant_continuation: None,
            assistant_content: String::new(),
            assistant_reasoning: String::new(),
            calls: Vec::new(),
            results: Vec::new(),
        });
        for request in [
            tool_catalog_request(ModelToolContract::MAX_DEFINITIONS + 1),
            malformed,
            oversized,
            duplicate,
            invalid_exchange,
        ] {
            let server = spawn_observed_server(event_stream_response("data: [DONE]\n\n"));
            let provider = test_provider(&server.endpoint, None);
            let (sender, _receiver) = mpsc::channel(4);
            let error = provider.stream(request, sender).await.unwrap_err();
            assert!(matches!(error, ProviderError::InvalidRequest(_)), "{error}");
            assert!(error
                .to_string()
                .starts_with("local model request is invalid:"));
            assert!(!error.to_string().contains("canary"));
            assert!(server.finish().is_none(), "invalid request reached HTTP");
        }
    }

    #[test]
    fn tool_contract_preserves_the_exact_schema_byte_boundary() {
        let mut request = tool_catalog_request(1);
        let base = serde_json::json!({"description":""});
        let overhead = serde_json::to_vec(&base).unwrap().len();
        request.tools[0].parameters = serde_json::json!({"description":"x".repeat(ModelToolContract::MAX_SCHEMA_BYTES - overhead)});
        assert_eq!(
            serde_json::to_vec(&request.tools[0].parameters)
                .unwrap()
                .len(),
            ModelToolContract::MAX_SCHEMA_BYTES
        );
        ModelToolContract::validate_catalog(&request.tools).unwrap();
        request.tools[0].parameters = serde_json::json!({"description":"x".repeat(ModelToolContract::MAX_SCHEMA_BYTES - overhead + 1)});
        assert!(matches!(
            ModelToolContract::validate_catalog(&request.tools),
            Err(ProviderError::InvalidRequest(_))
        ));
    }

    #[tokio::test]
    async fn tool_contract_pre_cancelled_boundary_request_makes_no_http_call() {
        let server = spawn_observed_server(event_stream_response("data: [DONE]\n\n"));
        let provider = test_provider(&server.endpoint, None);
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let (sender, _receiver) = mpsc::channel(4);
        let result = provider
            .stream_with_cancellation(
                tool_catalog_request(ModelToolContract::MAX_DEFINITIONS),
                sender,
                cancellation,
            )
            .await;
        assert!(matches!(result, Err(ProviderError::RequestCancelled)));
        assert!(server.finish().is_none());
    }

    #[test]
    fn local_sidecar_client_ignores_process_proxy_for_models() {
        if let Ok(proxy_spelling) = std::env::var(PROXY_CHILD_CASE) {
            run_proxy_child(&proxy_spelling);
            return;
        }

        let body = r#"{"data":[{"id":"local/model"}]}"#;
        for proxy_spelling in PROXY_ENVIRONMENT_NAMES {
            let direct = spawn_observed_server(json_response("200 OK", body));
            let proxy = spawn_observed_server(json_response("200 OK", body));

            run_proxy_child_process(proxy_spelling, &direct.endpoint, &proxy.endpoint);

            assert!(
                direct.finish().is_some(),
                "direct listener received no request for {proxy_spelling}"
            );
            assert!(
                proxy.finish().is_none(),
                "proxy listener received a request for {proxy_spelling}"
            );
        }
    }

    fn run_proxy_child(proxy_spelling: &str) {
        assert!(
            PROXY_ENVIRONMENT_NAMES.contains(&proxy_spelling),
            "unexpected child proxy spelling"
        );
        assert_eq!(
            std::env::var_os("NO_PROXY").as_deref(),
            Some(std::ffi::OsStr::new("")),
            "child did not explicitly clear NO_PROXY"
        );
        assert_eq!(
            std::env::var_os("no_proxy").as_deref(),
            Some(std::ffi::OsStr::new("")),
            "child did not explicitly clear no_proxy"
        );
        let direct_endpoint =
            std::env::var(PROXY_CHILD_DIRECT_ENDPOINT).expect("child direct endpoint");
        let provider = OpenAiCompatibleProvider::new_local_sidecar(
            &direct_endpoint,
            "local/model",
            SecretValue::new("proxy-test-secret"),
        )
        .expect("local sidecar provider");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("child runtime");
        let models = runtime
            .block_on(provider.list_models())
            .expect("sidecar models");

        assert_eq!(models.len(), 1);
    }

    fn run_proxy_child_process(proxy_spelling: &str, direct_endpoint: &str, proxy_endpoint: &str) {
        let executable = std::env::current_exe().expect("test executable");
        let path = std::env::var_os("PATH").expect("PATH");
        let mut command = Command::new(executable);
        command
            .arg("--exact")
            .arg("tests::local_sidecar_client_ignores_process_proxy_for_models")
            .arg("--nocapture")
            .env_clear()
            .env("PATH", path);
        // Windows needs SystemRoot to start a process at all.
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", system_root);
        }
        let mut child = command
            .env(PROXY_CHILD_CASE, proxy_spelling)
            .env(PROXY_CHILD_DIRECT_ENDPOINT, direct_endpoint)
            .env(PROXY_CHILD_PROXY_ENDPOINT, proxy_endpoint)
            .env(proxy_spelling, proxy_endpoint)
            .env("NO_PROXY", "")
            .env("no_proxy", "")
            .stdin(Stdio::null())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn proxy child");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = child.try_wait().expect("poll proxy child") {
                assert!(status.success(), "proxy child failed for {proxy_spelling}");
                return;
            }
            if Instant::now() >= deadline {
                child.kill().expect("stop timed-out proxy child");
                let _ = child.wait();
                panic!("proxy child timed out for {proxy_spelling}");
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[tokio::test]
    async fn local_sidecar_client_refuses_generation_redirect_without_forwarding_key() {
        let redirected = spawn_observed_server(event_stream_response(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"redirected\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        )));
        let redirect_response = format!(
            "HTTP/1.1 302 Found\r\nLocation: {}/redirected\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            redirected.endpoint
        );
        let source = spawn_observed_server(redirect_response);
        let provider = OpenAiCompatibleProvider::new_local_sidecar(
            &source.endpoint,
            "local/model",
            SecretValue::new("redirect-test-secret"),
        )
        .expect("local sidecar provider");
        let (sender, _receiver) = mpsc::channel(4);

        let result = provider.stream(empty_model_request(), sender).await;

        assert!(result.is_err(), "sidecar generation followed a redirect");
        assert!(
            source.finish().is_some(),
            "source listener received no request"
        );
        assert!(
            redirected.finish().is_none(),
            "redirect target received a request"
        );
    }

    #[test]
    fn rejects_malformed_stream_chunks() {
        assert!(matches!(
            parse_chat_completion_chunk("not-json"),
            Err(ProviderError::InvalidResponse(_))
        ));
    }

    #[test]
    fn parses_stream_delta_content() {
        let chunk = parse_chat_completion_chunk(r#"{"choices":[{"delta":{"content":"hello"}}]}"#)
            .expect("stream chunk");
        assert_eq!(chunk.choices[0].delta.content.as_deref(), Some("hello"));
    }

    #[test]
    fn tagged_reasoning_filter_handles_split_markers_without_leaking_reasoning() {
        let mut filter = TaggedReasoningFilter::new(true);
        let chunks = ["Before <thi", "nk>private reasoning", "</thi", "nk>After"];
        let mut split = ReasoningSplit::default();
        for chunk in chunks {
            let next = filter.push(chunk).expect("reasoning chunk");
            split.visible.push_str(&next.visible);
            split.reasoning.push_str(&next.reasoning);
        }
        let trailing = filter.finish().expect("closed reasoning");
        split.visible.push_str(&trailing.visible);
        split.reasoning.push_str(&trailing.reasoning);

        assert_eq!(split.visible, "Before After");
        assert_eq!(split.reasoning, "private reasoning");
        assert!(!split.visible.contains("private"));
    }

    #[test]
    fn disabled_tagged_reasoning_filter_preserves_content_exactly() {
        let mut filter = TaggedReasoningFilter::new(false);
        let content = "<think>shown by provider policy</think>answer";
        let split = filter.push(content).expect("split tagged content");
        let trailing = filter.finish().expect("closed filter");
        assert_eq!(split.visible + &trailing.visible, "answer");
        assert_eq!(
            split.reasoning + &trailing.reasoning,
            "shown by provider policy"
        );
    }

    #[test]
    fn tagged_reasoning_filter_fails_closed_on_unclosed_hidden_content() {
        let mut filter = TaggedReasoningFilter::new(true);
        assert_eq!(
            filter
                .push("answer<think>sensitive reasoning")
                .expect("split"),
            ReasoningSplit {
                visible: "answer".into(),
                reasoning: "sensitive reasoning".into(),
            }
        );
        let error = filter.finish().expect_err("unclosed reasoning");
        assert!(!error.to_string().contains("sensitive"));
    }

    #[tokio::test]
    async fn accepts_terminal_finish_reason_when_stream_closes_without_done_marker() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hello\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":null},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(4);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("terminal stream");

        assert!(
            matches!(receiver.recv().await, Some(ProviderEvent::Delta(text)) if text == "hello")
        );
        assert!(matches!(
            receiver.recv().await,
            Some(ProviderEvent::Completed)
        ));
        let request = server.finish();
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1\r\n"));
    }

    #[tokio::test]
    async fn separates_streamed_reasoning_visible_text_and_usage() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"step \"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"one\",\"content\":\"answer\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":4,\"completion_tokens\":3,\"total_tokens\":7,\"prompt_tokens_details\":{\"cached_tokens\":2},\"completion_tokens_details\":{\"reasoning_tokens\":2}}}\n\n",
            "data: [DONE]\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("reasoning stream");

        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("step ".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("one".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("answer".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::UsageObservation(
                argentum_domain::goal_accounting::ObservedUsage {
                    input_tokens: Some(4),
                    output_tokens: Some(3),
                    total_tokens: 7,
                    cached_input_tokens: Some(2),
                    reasoning_tokens: Some(2),
                }
            ))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Usage(ModelUsage {
                input_tokens: 4,
                output_tokens: 3,
                total_tokens: 7,
                cached_input_tokens: Some(2),
                reasoning_tokens: Some(2),
                context_window_tokens: None,
            }))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let request = server.finish();
        assert!(request.contains(r#""stream_options":{"include_usage":true}"#));
        assert!(!request.contains("reasoning_split"));
    }

    /// Tests that set the process-wide thinking mode take this lock, and put it
    /// back to Off before they finish.
    static THINKING_MODE_TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    fn reasoning_stream_body() -> &'static str {
        concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"weighing it\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"answer\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        )
    }

    #[tokio::test]
    async fn generic_route_sends_the_thinking_level_and_streams_its_thinking() {
        let _lock = THINKING_MODE_TEST_LOCK.lock().await;
        set_thinking_mode(argentum_domain::ThinkingMode::Medium);
        let server = spawn_mock_server(
            event_stream_response(reasoning_stream_body()),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);
        let result = provider.stream(empty_model_request(), sender).await;
        set_thinking_mode(argentum_domain::ThinkingMode::Off);
        result.expect("reasoning stream");

        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("weighing it".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("answer".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let request = server.finish();
        assert!(
            request.contains(r#""reasoning_effort":"medium""#),
            "{request}"
        );
        assert!(!request.contains("\"reasoning\":"), "{request}");
        assert!(!request.contains("reasoning_split"), "{request}");
    }

    #[tokio::test]
    async fn off_and_disabled_thinking_send_no_effort_on_a_generic_route() {
        let _lock = THINKING_MODE_TEST_LOCK.lock().await;
        set_thinking_mode(argentum_domain::ThinkingMode::Off);
        let server = spawn_mock_server(
            event_stream_response(reasoning_stream_body()),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);
        let (sender, _receiver) = mpsc::channel(8);
        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("off stream");
        let request = server.finish();
        assert!(!request.contains("reasoning_effort"), "{request}");

        // A request that asks for no thinking sends nothing, whatever the mode.
        set_thinking_mode(argentum_domain::ThinkingMode::High);
        let server = spawn_mock_server(
            event_stream_response(reasoning_stream_body()),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);
        let mut request_without_thinking = empty_model_request();
        request_without_thinking.disable_thinking = true;
        let (sender, _receiver) = mpsc::channel(8);
        let result = provider.stream(request_without_thinking, sender).await;
        set_thinking_mode(argentum_domain::ThinkingMode::Off);
        result.expect("disabled stream");
        let request = server.finish();
        assert!(!request.contains("reasoning_effort"), "{request}");
    }

    #[tokio::test]
    async fn refused_reasoning_effort_is_retried_once_and_not_sent_again() {
        let _lock = THINKING_MODE_TEST_LOCK.lock().await;
        set_thinking_mode(argentum_domain::ThinkingMode::High);
        let refusal = json_response(
            "400 Bad Request",
            r#"{"error":{"message":"Unknown parameter: 'reasoning_effort'.","type":"invalid_request_error"}}"#,
        );
        let (endpoint, requests, handle) = spawn_mock_server_sequence(vec![
            refusal,
            event_stream_response(reasoning_stream_body()),
            event_stream_response(reasoning_stream_body()),
        ]);
        let provider = test_provider(&endpoint, None);
        let mut results = Vec::new();
        for _ in 0..2 {
            let (sender, _receiver) = mpsc::channel(8);
            results.push(provider.stream(empty_model_request(), sender).await);
        }
        set_thinking_mode(argentum_domain::ThinkingMode::Off);
        for result in results {
            result.expect("stream after the refusal");
        }
        handle.join().expect("mock server");
        let requests = requests
            .recv_timeout(Duration::from_secs(5))
            .expect("recorded requests");
        // First send with the field, one retry without it, then the model stays
        // without the field for the rest of the process.
        assert_eq!(requests.len(), 3, "{requests:?}");
        assert!(requests[0].contains(r#""reasoning_effort":"high""#));
        assert!(requests[1].contains(r#""model":"local/model""#));
        assert!(!requests[1].contains("reasoning_effort"), "{}", requests[1]);
        assert!(!requests[2].contains("reasoning_effort"), "{}", requests[2]);
    }

    #[tokio::test]
    async fn other_refusals_are_not_retried() {
        let _lock = THINKING_MODE_TEST_LOCK.lock().await;
        set_thinking_mode(argentum_domain::ThinkingMode::High);
        // A 400 that does not name the field, and a 500 that does: neither retries.
        for response in [
            json_response(
                "400 Bad Request",
                r#"{"error":{"message":"model not found"}}"#,
            ),
            json_response(
                "500 Internal Server Error",
                r#"{"error":{"message":"reasoning_effort broke"}}"#,
            ),
        ] {
            let (endpoint, requests, handle) = spawn_mock_server_sequence(vec![response]);
            let provider = test_provider(&endpoint, None);
            let (sender, _receiver) = mpsc::channel(8);
            let result = provider.stream(empty_model_request(), sender).await;
            handle.join().expect("mock server");
            let requests = requests
                .recv_timeout(Duration::from_secs(5))
                .expect("recorded requests");
            assert_eq!(requests.len(), 1, "{requests:?}");
            assert!(result.is_err());
        }
        set_thinking_mode(argentum_domain::ThinkingMode::Off);
    }

    #[tokio::test]
    async fn strips_fragmented_tags_from_explicit_reasoning_fields() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"<thi\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"nk>private</thi\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"nk>\",\"content\":\"answer\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("tagged explicit reasoning stream");

        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("private".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("answer".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn converts_cumulative_reasoning_details_to_deltas() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"first\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"first second\"}],\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("cumulative reasoning stream");

        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("first".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta(" second".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("done".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn accepts_incremental_reasoning_details_without_truncation() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\"The user\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\" is asking\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"type\":\"reasoning.text\",\"text\":\" a question\"}],\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("incremental reasoning stream");

        for expected in ["The user", " is asking", " a question"] {
            assert_eq!(
                receiver.recv().await,
                Some(ProviderEvent::ReasoningDelta(expected.into()))
            );
        }
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("done".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn reasoning_details_can_switch_from_cumulative_to_incremental() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"text\":\"first\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"text\":\"first second\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"text\":\" third\"}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"reasoning_details\":[{\"text\":\"first\"}],\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("mixed reasoning stream");

        for expected in ["first", " second", " third", "first"] {
            assert_eq!(
                receiver.recv().await,
                Some(ProviderEvent::ReasoningDelta(expected.into()))
            );
        }
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("done".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[test]
    fn canonical_minimax_reasoning_details_preserve_incremental_prefix_collisions() {
        let provider = test_provider("https://api.minimax.io/v1/", None);
        let mut reasoning =
            ExplicitReasoningAccumulator::new(provider.initial_reasoning_details_mode());

        assert_eq!(reasoning.push_details(" ").expect("first detail"), " ");
        assert_eq!(
            reasoning.push_details(" step").expect("second detail"),
            " step"
        );
        assert_eq!(reasoning.details_mode, ReasoningDetailsMode::Incremental);
    }

    #[test]
    fn generic_reasoning_details_retain_cumulative_snapshot_support() {
        let provider = test_provider("https://compatible.example.test/v1/", None);
        let mut reasoning =
            ExplicitReasoningAccumulator::new(provider.initial_reasoning_details_mode());

        assert_eq!(
            reasoning.push_details("first").expect("first snapshot"),
            "first"
        );
        assert_eq!(
            reasoning
                .push_details("first second")
                .expect("second snapshot"),
            " second"
        );
        assert_eq!(reasoning.details_mode, ReasoningDetailsMode::Cumulative);
    }

    #[tokio::test]
    async fn reasoning_content_takes_precedence_over_duplicate_details() {
        let body = "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"direct\",\"reasoning_details\":[{\"text\":\"duplicate\"}],\"content\":\"done\"},\"finish_reason\":\"stop\"}]}\n\n";
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("explicit reasoning stream");

        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ReasoningDelta("direct".into()))
        );
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::Delta("done".into()))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn tagged_reasoning_fallback_never_leaks_tags_into_visible_text() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"before <thi\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"nk>reason</thi\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"nk> after\"},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("tagged reasoning stream");

        let mut visible = String::new();
        let mut reasoning = String::new();
        while let Some(event) = receiver.recv().await {
            match event {
                ProviderEvent::ServedModel(_) | ProviderEvent::LocalTiming(_) => {}
                ProviderEvent::Delta(delta) => visible.push_str(&delta),
                ProviderEvent::ReasoningDelta(delta) => reasoning.push_str(&delta),
                ProviderEvent::ImageInputAccepted { .. } => {
                    panic!("text-only local adapter cannot accept image input")
                }
                ProviderEvent::Completed => break,
                ProviderEvent::ToolCall(_)
                | ProviderEvent::AssistantContinuation(_)
                | ProviderEvent::ClaudeContinuation(_)
                | ProviderEvent::ChatGptContinuation(_)
                | ProviderEvent::Usage(_)
                | ProviderEvent::UsageObservation(_)
                | ProviderEvent::UsageUncertain => {}
            }
        }
        assert_eq!(visible, "before  after");
        assert_eq!(reasoning, "reason");
        assert!(!visible.contains("think"));
        let _ = server.finish();
    }

    #[test]
    fn minimax_request_options_and_reasoning_replay_are_provider_specific() {
        let _lock = THINKING_MODE_TEST_LOCK.blocking_lock();
        let minimax = test_provider("https://api.minimax.io/v1/", None);
        let deepseek = test_provider("https://api.deepseek.com/", None);
        assert!(minimax.supports_minimax_reasoning_protocol());
        assert!(!deepseek.supports_minimax_reasoning_protocol());
        assert!(!minimax.supports_deepseek_protocol());
        assert!(deepseek.supports_deepseek_protocol());

        let exchange = ModelToolExchange {
            chatgpt_continuation: None,
            claude_continuation: None,
            assistant_continuation: None,
            assistant_content: String::new(),
            assistant_reasoning: "complete reasoning".into(),
            calls: vec![ModelToolCall {
                id: "call_1".into(),
                name: "read_text".into(),
                arguments: r#"{"path":"notes.txt"}"#.into(),
            }],
            results: vec![ModelToolResult {
                images: Default::default(),
                call_id: "call_1".into(),
                content: "result".into(),
            }],
        };
        let minimax_messages = build_messages(
            None,
            Vec::new(),
            "prompt".into(),
            &[],
            vec![exchange.clone()],
            true,
        );
        let deepseek_messages = build_messages(
            None,
            Vec::new(),
            "prompt".into(),
            &[],
            vec![exchange],
            false,
        );
        // Display text cannot manufacture a provider continuation object.
        assert!(minimax_messages[1].reasoning_details.is_none());
        assert!(deepseek_messages[1].reasoning_details.is_none());

        let body = serde_json::to_value(
            build_chat_request_inner(tool_catalog_request(1), false, true, false)
                .expect("DeepSeek request"),
        )
        .expect("request JSON");
        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body.get("reasoning_split").is_none());
        assert!(body["tools"].is_array());

        let body = serde_json::to_value(
            build_chat_request_with_effort(
                tool_catalog_request(1),
                false,
                true,
                false,
                Some("max"),
            )
            .expect("DeepSeek thinking request"),
        )
        .expect("request JSON");
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["reasoning_effort"], "max");
        assert!(body.get("reasoning_split").is_none());
    }

    #[test]
    fn required_tool_choice_is_explicit_catalog_bound_and_non_thinking_deepseek() {
        let _lock = THINKING_MODE_TEST_LOCK.blocking_lock();
        let ordinary = serde_json::to_value(
            build_chat_request_inner(tool_catalog_request(1), false, true, false).unwrap(),
        )
        .unwrap();
        assert!(ordinary.get("tool_choice").is_none());
        let mut request = tool_catalog_request(1);
        request.require_tool_call = true;
        let required = serde_json::to_value(
            build_chat_request_inner(request.clone(), false, true, false).unwrap(),
        )
        .unwrap();
        assert_eq!(required["tool_choice"], "required");
        assert_eq!(required["thinking"]["type"], "disabled");
        assert_eq!(required["tools"], ordinary["tools"]);
        assert_eq!(required["max_tokens"], ordinary["max_tokens"]);
        assert!(
            serde_json::to_vec(&required).unwrap().len()
                > serde_json::to_vec(&ordinary).unwrap().len()
        );
        request.tools.clear();
        assert!(matches!(
            build_chat_request_inner(request, false, true, false),
            Err(ProviderError::InvalidRequest(_))
        ));
        let mut sidecar = tool_catalog_request(1);
        sidecar.require_tool_call = true;
        assert!(matches!(
            build_chat_request_inner(sidecar, false, false, true),
            Err(ProviderError::InvalidRequest(_))
        ));
    }

    #[test]
    fn reasoning_and_usage_fail_closed_when_inconsistent_or_oversized() {
        let mut reasoning = ExplicitReasoningAccumulator::default();
        assert!(reasoning
            .push_delta(&"r".repeat(MAX_REASONING_RESPONSE_BYTES + 1))
            .is_err());
        let mut details = ExplicitReasoningAccumulator::default();
        details
            .push_details(&"r".repeat(MAX_REASONING_RESPONSE_BYTES))
            .expect("reasoning at the limit");
        assert!(details.push_details("overflow").is_err());
        let usage = ChatUsage {
            prompt_tokens: 3,
            completion_tokens: 4,
            total_tokens: 8,
            prompt_tokens_details: None,
            completion_tokens_details: None,
            prompt_cache_hit_tokens: None,
        };
        assert!(ModelUsage::try_from(usage).is_err());

        // DeepSeek-style cache hits are read from the top-level field.
        let deepseek = ChatUsage {
            prompt_tokens: 10,
            completion_tokens: 2,
            total_tokens: 12,
            prompt_tokens_details: None,
            completion_tokens_details: None,
            prompt_cache_hit_tokens: Some(6),
        };
        let usage = ModelUsage::try_from(deepseek).expect("deepseek usage");
        assert_eq!(usage.cached_input_tokens, Some(6));
        // A hit count larger than the prompt is inconsistent and fails closed.
        let inconsistent = ChatUsage {
            prompt_tokens: 3,
            completion_tokens: 1,
            total_tokens: 4,
            prompt_tokens_details: None,
            completion_tokens_details: None,
            prompt_cache_hit_tokens: Some(9),
        };
        assert!(ModelUsage::try_from(inconsistent).is_err());

        let mut tags = ReasoningTagFilter::default();
        assert_eq!(tags.push("<thi"), "");
        assert_eq!(tags.push("nk>reason</thi"), "reason");
        assert_eq!(tags.push("nk>"), "");
        assert_eq!(tags.finish().expect("complete tags"), "");
    }

    #[tokio::test]
    async fn rejects_truncated_and_filtered_finish_reasons() {
        for (finish_reason, expected) in [("length", "truncated"), ("content_filter", "filtered")] {
            let body = format!(
                "data: {{\"choices\":[{{\"delta\":{{\"content\":\"partial\"}},\"finish_reason\":\"{finish_reason}\"}}]}}\n\n"
            );
            let server = spawn_mock_server(event_stream_response(&body), Duration::ZERO);
            let provider = test_provider(&server.endpoint, None);
            let (sender, _receiver) = mpsc::channel(4);

            let error = provider
                .stream(empty_model_request(), sender)
                .await
                .expect_err("unsafe finish reason");
            assert!(error.to_string().contains(expected));
            let _ = server.finish();
        }
    }

    #[tokio::test]
    async fn hidden_reasoning_must_close_before_stream_completion() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"<think>private\"},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":null},\"finish_reason\":\"stop\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None).with_hidden_tagged_reasoning(true);
        let (sender, mut receiver) = mpsc::channel(4);

        let error = provider
            .stream(empty_model_request(), sender)
            .await
            .expect_err("unclosed reasoning");
        assert!(error.to_string().contains("was not closed"));
        assert!(!error.to_string().contains("private"));
        assert!(matches!(
            receiver.try_recv(),
            Ok(ProviderEvent::ReasoningDelta(reasoning)) if reasoning == "private"
        ));
        assert!(receiver.try_recv().is_err());
        let _ = server.finish();
    }

    #[tokio::test]
    async fn streams_a_fragmented_openai_tool_call_before_completion() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_\",\"type\":\"function\",\"function\":{\"name\":\"read_\",\"arguments\":\"{\\\"pa\"}}]},\"finish_reason\":null}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"1\",\"function\":{\"name\":\"text\",\"arguments\":\"th\\\":\\\"notes.txt\\\"}\"}}]},\"finish_reason\":\"tool_calls\"}]}\n\n"
        );
        let server = spawn_mock_server(event_stream_response(body), Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(4);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("tool-call stream");
        assert_eq!(
            receiver.recv().await,
            Some(ProviderEvent::ToolCall(ModelToolCall {
                id: "call_1".into(),
                name: "read_text".into(),
                arguments: r#"{"path":"notes.txt"}"#.into(),
            }))
        );
        assert_eq!(receiver.recv().await, Some(ProviderEvent::Completed));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn a_streamed_reply_records_the_rate_limits_in_its_headers() {
        let body = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"hi\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nx-ratelimit-limit-requests: 500\r\nx-ratelimit-remaining-requests: 499\r\nx-ratelimit-reset-requests: 2s\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let server = spawn_mock_server(response, Duration::ZERO);
        let provider = test_provider(&server.endpoint, None);
        let (sender, mut receiver) = mpsc::channel(8);

        provider
            .stream(empty_model_request(), sender)
            .await
            .expect("text stream");
        while receiver.recv().await.is_some() {}
        let endpoint = server.endpoint.clone();
        let _ = server.finish();

        let seen = crate::rate_limits::latest_rate_limits(&endpoint)
            .expect("the reply's limits are recorded for its endpoint");
        let requests = seen.requests.expect("request window");
        assert_eq!(requests.limit, Some(500));
        assert_eq!(requests.remaining, Some(499));
        assert_eq!(seen.tokens, None);
    }

    #[test]
    fn historical_exchanges_preserve_pairing_without_replaying_reasoning() {
        let mut request = empty_model_request();
        request.history = vec![
            ModelMessage {
                role: ModelMessageRole::User,
                content: "old task".into(),
                tool_exchange: None,
            },
            ModelMessage {
                role: ModelMessageRole::Assistant,
                content: String::new(),
                tool_exchange: Some(ModelToolExchange {
                    chatgpt_continuation: None,
                    claude_continuation: None,
                    assistant_continuation: None,
                    assistant_content: "historical observation".into(),
                    assistant_reasoning: "PRIVATE_OLD_REASONING".into(),
                    calls: vec![ModelToolCall {
                        id: "old-call".into(),
                        name: "read_text".into(),
                        arguments: "{\"path\":\"fixture.txt\"}".into(),
                    }],
                    results: vec![ModelToolResult {
                        images: Default::default(),
                        call_id: "old-call".into(),
                        content: "original result".into(),
                    }],
                }),
            },
            ModelMessage {
                role: ModelMessageRole::Assistant,
                content: "old final".into(),
                tool_exchange: None,
            },
        ];
        validate_model_tool_payload(&request).unwrap();
        let messages = serde_json::to_value(build_messages(
            Some("fresh system".into()),
            request.history.clone(),
            "current task".into(),
            &[],
            Vec::new(),
            false,
        ))
        .unwrap();
        assert_eq!(
            messages
                .as_array()
                .unwrap()
                .iter()
                .map(|message| message["role"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["system", "user", "assistant", "tool", "assistant", "user"]
        );
        assert_eq!(messages[2]["tool_calls"][0]["id"], "old-call");
        assert_eq!(messages[3]["tool_call_id"], "old-call");
        assert_eq!(messages[3]["content"], "original result");
        assert!(!messages.to_string().contains("PRIVATE_OLD_REASONING"));
        let minimax = serde_json::to_value(build_messages(
            Some("fresh system".into()),
            request.history.clone(),
            "current task".into(),
            &[],
            Vec::new(),
            true,
        ))
        .unwrap();
        assert_eq!(
            minimax
                .as_array()
                .unwrap()
                .iter()
                .map(|message| message["role"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["system", "user", "assistant", "assistant", "user"]
        );
        let observation: serde_json::Value =
            serde_json::from_str(minimax[2]["content"].as_str().unwrap()).unwrap();
        assert_eq!(observation["historical_observation"], true);
        assert_eq!(observation["original_private_continuation"], "unavailable");
        assert_eq!(observation["observed_calls"][0]["id"], "old-call");
        assert_eq!(observation["observed_results"][0]["call_id"], "old-call");
        assert_eq!(
            observation["observed_results"][0]["content"],
            "original result"
        );
        assert!(minimax
            .as_array()
            .unwrap()
            .iter()
            .all(|message| message.get("tool_calls").is_none()
                && message.get("tool_call_id").is_none()));
        assert!(!minimax.to_string().contains("PRIVATE_OLD_REASONING"));
        request.history[1].tool_exchange.as_mut().unwrap().results[0].call_id = "orphan".into();
        assert!(validate_model_tool_payload(&request).is_err());
    }

    #[test]
    fn openai_messages_preserve_system_history_and_current_prompt_order() {
        let messages = build_messages(
            Some("system".into()),
            vec![
                ModelMessage {
                    role: ModelMessageRole::User,
                    content: "earlier user".into(),
                    tool_exchange: None,
                },
                ModelMessage {
                    role: ModelMessageRole::Assistant,
                    content: "earlier assistant".into(),
                    tool_exchange: None,
                },
            ],
            "current user".into(),
            &[],
            Vec::new(),
            false,
        );

        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0].role, "system");
        assert_eq!(
            messages[0].content.as_ref().and_then(ChatContent::as_text),
            Some("system")
        );
        assert_eq!(messages[1].role, "user");
        assert_eq!(
            messages[1].content.as_ref().and_then(ChatContent::as_text),
            Some("earlier user")
        );
        assert_eq!(messages[2].role, "assistant");
        assert_eq!(
            messages[2].content.as_ref().and_then(ChatContent::as_text),
            Some("earlier assistant")
        );
        assert_eq!(messages[3].role, "user");
        assert_eq!(
            messages[3].content.as_ref().and_then(ChatContent::as_text),
            Some("current user")
        );
    }

    #[test]
    fn accumulates_fragmented_openai_tool_calls_without_exposing_arguments_in_errors() {
        let chunks = [
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_","type":"function","function":{"name":"read_","arguments":"{\"pa"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"1","function":{"name":"text","arguments":"th\":\"notes.txt\"}"}}]}}]}"#,
        ];
        let mut calls = ToolCallAccumulator::default();
        for chunk in chunks {
            let chunk = parse_chat_completion_chunk(chunk).expect("tool chunk");
            for choice in chunk.choices {
                calls.push(choice.delta.tool_calls).expect("tool fragment");
            }
        }

        assert_eq!(
            calls.finish().expect("completed tool call"),
            vec![ModelToolCall {
                id: "call_1".into(),
                name: "read_text".into(),
                arguments: r#"{"path":"notes.txt"}"#.into(),
            }]
        );

        let mut oversized = ToolCallAccumulator::default();
        let error = oversized
            .push(vec![ChatToolCallDelta {
                index: 0,
                id: Some("call_2".into()),
                kind: Some("function".into()),
                function: Some(ChatFunctionCallDelta {
                    name: Some("write_text".into()),
                    arguments: Some(
                        "sensitive".repeat(MAX_TOOL_ARGUMENT_BYTES / "sensitive".len() + 1),
                    ),
                }),
            }])
            .expect_err("oversized arguments");
        assert!(!error.to_string().contains("sensitive"));
    }

    #[test]
    fn streamed_tool_arguments_above_the_old_cap_accumulate_in_pieces() {
        // 200 KiB of arguments, sent as 50 KiB fragments: above the 128 KiB
        // cap that used to apply, and within the provider's hard bound.
        let piece = "x".repeat(50 * 1024);
        let mut calls = ToolCallAccumulator::default();
        calls
            .push(vec![ChatToolCallDelta {
                index: 0,
                id: Some("call_big".into()),
                kind: Some("function".into()),
                function: Some(ChatFunctionCallDelta {
                    name: Some("write_text".into()),
                    arguments: Some(r#"{"path":"big.txt","content":""#.into()),
                }),
            }])
            .expect("first fragment");
        for _ in 0..4 {
            calls
                .push(vec![ChatToolCallDelta {
                    index: 0,
                    id: None,
                    kind: None,
                    function: Some(ChatFunctionCallDelta {
                        name: None,
                        arguments: Some(piece.clone()),
                    }),
                }])
                .expect("content fragment above the old cap");
        }
        calls
            .push(vec![ChatToolCallDelta {
                index: 0,
                id: None,
                kind: None,
                function: Some(ChatFunctionCallDelta {
                    name: None,
                    arguments: Some(r#""}"#.into()),
                }),
            }])
            .expect("closing fragment");

        let finished = calls.finish().expect("completed tool call");
        assert_eq!(finished.len(), 1);
        assert!(finished[0].arguments.len() > 128 * 1024);
        assert!(finished[0].arguments.starts_with(r#"{"path":"big.txt""#));
    }

    #[test]
    fn fragmented_openai_edit_arguments_decode_json_once_and_preserve_source_escapes() {
        let arguments = serde_json::json!({
            "path": "source.rs",
            "expected_sha256": "a".repeat(64),
            "old_text": "let literal = \\\"\\\\n\\\";\nprintln!(\\\"näide 中\\\");",
            "new_text": "let literal = \\\"\\\\r\\\\n\\\";\nprintln!(\\\"changed 中\\\");",
            "newline_mode": "preserve",
        })
        .to_string();
        assert!(arguments.contains("\\\\n"));
        assert!(arguments.contains("\\nprintln"));

        let mut fragments = Vec::new();
        let mut start = 0;
        for (index, _) in arguments.char_indices().skip(1) {
            if index - start >= 3 {
                fragments.push(arguments[start..index].to_owned());
                start = index;
            }
        }
        fragments.push(arguments[start..].to_owned());

        let mut calls = ToolCallAccumulator::default();
        for (index, fragment) in fragments.into_iter().enumerate() {
            let chunk = serde_json::json!({
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "id": (index == 0).then_some("call-preserve"),
                            "type": (index == 0).then_some("function"),
                            "function": {
                                "name": (index == 0).then_some("edit_text"),
                                "arguments": fragment,
                            }
                        }]
                    }
                }]
            });
            let chunk = parse_chat_completion_chunk(&chunk.to_string()).expect("tool chunk");
            for choice in chunk.choices {
                calls.push(choice.delta.tool_calls).expect("tool fragment");
            }
        }
        let call = calls.finish().expect("completed call").remove(0);
        assert_eq!(call.arguments, arguments);
        let decoded: serde_json::Value = serde_json::from_str(&call.arguments).unwrap();
        assert_eq!(
            decoded["old_text"],
            "let literal = \\\"\\\\n\\\";\nprintln!(\\\"näide 中\\\");"
        );
        assert_eq!(
            decoded["new_text"],
            "let literal = \\\"\\\\r\\\\n\\\";\nprintln!(\\\"changed 中\\\");"
        );
        assert_eq!(decoded["newline_mode"], "preserve");
    }

    #[test]
    fn serializes_tool_exchanges_in_openai_message_order() {
        let messages = build_messages(
            Some("system".into()),
            Vec::new(),
            "inspect".into(),
            &[],
            vec![ModelToolExchange {
                chatgpt_continuation: None,
                claude_continuation: None,
                assistant_continuation: None,
                assistant_content: String::new(),
                assistant_reasoning: "same-round reasoning".into(),
                calls: vec![ModelToolCall {
                    id: "call_1".into(),
                    name: "read_text".into(),
                    arguments: r#"{"path":"notes.txt"}"#.into(),
                }],
                results: vec![ModelToolResult {
                    images: Default::default(),
                    call_id: "call_1".into(),
                    content: "bounded result".into(),
                }],
            }],
            true,
        );

        assert_eq!(messages.len(), 4);
        assert_eq!(messages[2].role, "assistant");
        assert!(messages[2].content.is_none());
        assert!(messages[2].reasoning_details.is_none());
        assert_eq!(
            messages[2].tool_calls.as_ref().expect("tool calls")[0]
                .function
                .name,
            "read_text"
        );
        assert_eq!(messages[3].role, "tool");
        assert_eq!(messages[3].tool_call_id.as_deref(), Some("call_1"));
        assert_eq!(
            messages[3].content.as_ref().and_then(ChatContent::as_text),
            Some("bounded result")
        );
    }

    #[test]
    fn joins_models_url_from_normalized_base_path() {
        let provider = test_provider("http://127.0.0.1:1234/v1?ignored=value#fragment", None);

        assert_eq!(
            provider.models_url().expect("models URL").as_str(),
            "http://127.0.0.1:1234/v1/models"
        );
    }

    #[test]
    fn public_status_redacts_url_credentials_and_query() {
        let provider = test_provider(
            "https://user:password@example.test/v1?api_key=sensitive#fragment",
            None,
        );

        let status = provider.status();
        assert_eq!(status.endpoint, "https://example.test/v1/");
        assert!(!status.endpoint.contains("password"));
        assert!(!status.endpoint.contains("sensitive"));
        assert!(matches!(
            provider.models_url(),
            Err(ProviderError::UnsafeProbeEndpoint { .. })
        ));
    }

    #[tokio::test]
    async fn probe_accepts_successful_bounded_models_response() {
        let server = spawn_mock_server(
            json_response(
                "200 OK",
                r#"{"object":"list","data":[{"id":"local/model"}]}"#,
            ),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);

        let status = provider.probe().await.expect("successful probe");
        assert!(status.connected);
        assert_eq!(status.detail, "Reachable; configured model: local/model");
        let request = server.finish();
        assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
    }

    #[tokio::test]
    async fn model_catalog_is_bounded_sorted_and_deduplicated() {
        let server = spawn_mock_server(
            json_response(
                "200 OK",
                r#"{"data":[{"id":"model-z"},{"id":" model-a "},{"id":"model-z"}]}"#,
            ),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);

        let models = provider.list_models().await.expect("model catalog");

        assert_eq!(
            models,
            vec![
                ProviderModel {
                    inputs: None,
                    release_date: None,
                    canonical_id: None,
                    id: "model-a".into(),
                    label: "model-a".into(),
                    context_window_tokens: None,
                    thinking_levels: Vec::new(),
                    maximum_output_tokens: None,
                    free: None,
                    supports_tools: None,
                },
                ProviderModel {
                    inputs: None,
                    release_date: None,
                    canonical_id: None,
                    id: "model-z".into(),
                    label: "model-z".into(),
                    context_window_tokens: None,
                    thinking_levels: Vec::new(),
                    maximum_output_tokens: None,
                    free: None,
                    supports_tools: None,
                },
            ]
        );
        let request = server.finish();
        assert!(request.starts_with("GET /v1/models HTTP/1.1\r\n"));
    }

    #[test]
    fn lm_studio_native_catalog_filters_llms_and_preserves_exact_context() {
        let body = br#"{
            "models": [
                {
                    "type": "llm",
                    "key": "publisher/model",
                    "display_name": "Model",
                    "max_context_length": 131072,
                    "loaded_instances": [
                        {"id":"publisher/model:loaded","config":{"context_length":32768}},
                        {"id":"publisher/model","config":{"context_length":65536}}
                    ]
                },
                {
                    "type": "embedding",
                    "key": "publisher/embed",
                    "display_name": "Embed",
                    "max_context_length": 4096,
                    "loaded_instances": []
                }
            ]
        }"#;

        let models = parse_lm_studio_models_response(body).expect("native catalog");

        assert_eq!(
            models,
            vec![
                ProviderModel {
                    inputs: None,
                    release_date: None,
                    canonical_id: None,
                    id: "publisher/model".into(),
                    label: "Model".into(),
                    context_window_tokens: Some(65_536),
                    thinking_levels: Vec::new(),
                    maximum_output_tokens: None,
                    free: None,
                    supports_tools: None,
                },
                ProviderModel {
                    inputs: None,
                    release_date: None,
                    canonical_id: None,
                    id: "publisher/model:loaded".into(),
                    label: "Model".into(),
                    context_window_tokens: Some(32_768),
                    thinking_levels: Vec::new(),
                    maximum_output_tokens: None,
                    free: None,
                    supports_tools: None,
                },
            ]
        );
    }

    #[test]
    fn lm_studio_native_models_url_uses_the_same_origin() {
        let provider =
            LocalLmStudioProvider::new("http://127.0.0.1:1234/custom/v1/", "local-model")
                .expect("LM Studio provider");
        assert_eq!(
            provider.native_models_url().expect("native URL").as_str(),
            "http://127.0.0.1:1234/api/v1/models"
        );
    }

    #[tokio::test]
    async fn lm_studio_lists_models_from_the_native_endpoint() {
        let server = spawn_mock_server(
            json_response(
                "200 OK",
                r#"{"models":[{"type":"llm","key":"local/model","display_name":"Local model","max_context_length":131072,"loaded_instances":[{"id":"local/model:loaded","config":{"context_length":32768}}]}]}"#,
            ),
            Duration::ZERO,
        );
        let provider = LocalLmStudioProvider::new(&server.endpoint, "local/model")
            .expect("LM Studio provider");

        let models = provider.list_models().await.expect("native models");

        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "local/model");
        assert_eq!(models[0].context_window_tokens, Some(131_072));
        assert_eq!(models[1].id, "local/model:loaded");
        assert_eq!(models[1].context_window_tokens, Some(32_768));
        let request = server.finish();
        assert!(request.starts_with("GET /api/v1/models HTTP/1.1\r\n"));
    }

    #[tokio::test]
    async fn lm_studio_falls_back_to_openai_catalog_when_native_is_unavailable() {
        let (endpoint, requests, handle) = spawn_mock_server_sequence(vec![
            json_response("404 Not Found", r#"{"error":"unsupported"}"#),
            json_response("200 OK", r#"{"data":[{"id":"fallback-model"}]}"#),
        ]);
        let provider =
            LocalLmStudioProvider::new(&endpoint, "fallback-model").expect("LM Studio provider");

        let models = provider.list_models().await.expect("fallback models");

        assert_eq!(models[0].id, "fallback-model");
        let requests = requests
            .recv_timeout(Duration::from_secs(1))
            .expect("requests");
        handle.join().expect("server");
        assert!(requests[0].starts_with("GET /api/v1/models HTTP/1.1\r\n"));
        assert!(requests[1].starts_with("GET /v1/models HTTP/1.1\r\n"));
    }

    #[test]
    fn every_new_provider_needs_its_own_key_and_address() {
        for id in [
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
        ] {
            let preset = provider_preset(id).unwrap_or_else(|| panic!("missing {id}"));
            assert!(preset.supported && !provider_tested(id), "{id}");
            let endpoint = Url::parse(preset.default_endpoint.expect("endpoint")).expect(id);
            assert_eq!(endpoint.scheme(), "https", "{id}");
            assert_eq!(preset.credential_profile_id, Some(id), "{id}");
            assert!(
                argentum_domain::is_supported_hosted_credential_provider_id(id),
                "{id}"
            );
            let profile = provider_profile_from_preset(id, None, None).expect(id);
            let error = ProviderPreset::parse(id)
                .expect(id)
                .build_provider(&profile, None)
                .err()
                .unwrap_or_else(|| panic!("{id} needs a key"));
            assert!(
                matches!(error, ProviderError::CredentialsRequired { .. }),
                "{id}"
            );
        }
        assert!(
            provider_tested("deepseek")
                && provider_tested("opencode-go")
                && provider_tested("openrouter")
        );
    }

    #[test]
    fn opencode_go_routes_only_its_own_path_and_deepseek_models() {
        let go = Url::parse("https://opencode.ai/inference/go/openai/v1/").unwrap();
        assert!(is_opencode_go_route(&go));
        assert!(is_deepseek_route(&go, "deepseek-v4.1-flash"));
        assert!(!is_deepseek_route(&go, "glm-5.3"));
        assert_eq!(
            canonical_context_window("opencode-go", "deepseek-v4.1-flash"),
            Some(1_000_000)
        );
        for other in [
            "https://opencode.ai/inference/openai/v1/",
            "http://opencode.ai/inference/go/openai/v1/",
            "https://opencode.ai.example/inference/go/openai/v1/",
        ] {
            let other = Url::parse(other).unwrap();
            assert!(!is_opencode_go_route(&other), "{other}");
            assert!(!is_deepseek_route(&other, "deepseek-v4.1-flash"), "{other}");
        }

        let profile =
            provider_profile_from_preset("opencode-go", None, None).expect("OpenCode Go profile");
        let error = ProviderPreset::parse("opencode-go")
            .expect("OpenCode Go preset")
            .build_provider(&profile, None)
            .err()
            .expect("Go needs a key");
        assert!(matches!(error, ProviderError::CredentialsRequired { .. }));
        assert!(provider_credential_environment().contains(&("opencode-go", "OPENCODE_API_KEY")));
    }

    #[test]
    fn stream_chunks_accept_null_for_an_empty_list() {
        let chunk: ChatCompletionChunk = serde_json::from_str(
            r#"{"id":"a","choices":[{"index":0,"finish_reason":null,"delta":{"role":"assistant","content":"hi","reasoning_details":null,"tool_calls":null}}]}"#,
        )
        .expect("null lists in a delta");
        assert_eq!(chunk.choices.len(), 1);
        assert!(chunk.choices[0].delta.tool_calls.is_empty());
        assert!(chunk.choices[0].delta.reasoning_details.is_empty());

        let usage: ChatCompletionChunk =
            serde_json::from_str(r#"{"id":"a","choices":null,"usage":{"total_tokens":1}}"#)
                .expect("null choices");
        assert!(usage.choices.is_empty());
    }

    #[test]
    fn model_lists_keep_a_name_the_server_offers() {
        let models = parse_models_response(
            br#"{"data":[
                {"id":"plain"},
                {"id":"vendor/a","name":"Vendor A"},
                {"id":"vendor/b","display_name":"Vendor B","name":"ignored"},
                {"id":"vendor/c","name":"bad\u0007name"},
                {"id":"vendor/d","name":"  "}
            ]}"#,
        )
        .expect("catalog");
        let labels = models
            .iter()
            .map(|model| (model.id.as_str(), model.label.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                ("plain", "plain"),
                ("vendor/a", "Vendor A"),
                ("vendor/b", "Vendor B"),
                ("vendor/c", "vendor/c"),
                ("vendor/d", "vendor/d"),
            ]
        );
    }

    // The example body from https://api-docs.deepseek.com/api/list-models, unchanged
    // apart from whitespace. No live request was made.
    const DEEPSEEK_MODELS_BODY: &str = r#"{"object":"list","data":[
        {"id":"deepseek-flash","object":"model","owned_by":"deepseek","name":"DeepSeek-V4.1-Flash",
         "context_window":1048576,"max_output_tokens":393216,"input_modalities":["text","image"],
         "output_modalities":["text"],"effort":{"supported_levels":["low","high","max"],"default_level":"high"},
         "api_capabilities":{"anthropic_messages":{"system_prompt_update":"in-history"}}},
        {"id":"deepseek-v4-pro","object":"model","owned_by":"deepseek","name":"DeepSeek-V4-Pro",
         "context_window":1048576,"max_output_tokens":393216,"input_modalities":["text"],
         "output_modalities":["text"],"effort":{"supported_levels":["low","high","max"],"default_level":"high"},
         "api_capabilities":{"anthropic_messages":{"system_prompt_update":"leading-only"}}}]}"#;

    #[tokio::test]
    async fn deepseek_models_list_reports_every_model_and_its_effort_levels() {
        use argentum_domain::ThinkingMode::{High, Low, Max};
        let server = spawn_mock_server(
            json_response("200 OK", DEEPSEEK_MODELS_BODY),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);
        let models = provider.list_models().await.expect("DeepSeek catalog");
        assert!(server.finish().starts_with("GET /v1/models HTTP/1.1\r\n"));
        assert_eq!(
            models
                .iter()
                .map(|model| (model.id.as_str(), model.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("deepseek-flash", "DeepSeek-V4.1-Flash"),
                ("deepseek-v4-pro", "DeepSeek-V4-Pro"),
            ]
        );
        for model in &models {
            assert_eq!(model.thinking_levels, [Low, High, Max], "{}", model.id);
        }
    }

    pub(super) fn tiny_png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![
            0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d,
        ];
        bytes.extend(b"IHDR");
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        bytes
    }

    fn tiny_jpeg(width: u16, height: u16) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x00, 0x00];
        bytes.extend([0xff, 0xc0, 0x00, 0x0b, 0x08]);
        bytes.extend(height.to_be_bytes());
        bytes.extend(width.to_be_bytes());
        bytes.extend([0x01, 0x01, 0x11, 0x00, 0xff, 0xd9]);
        bytes
    }

    #[test]
    fn attached_images_are_checked_before_they_are_sent() {
        let png = ModelImage::from_attachment(&tiny_png(640, 480)).expect("png");
        assert_eq!(png.media_type(), "image/png");
        assert!(png.data_url().starts_with("data:image/png;base64,"));
        assert!(!png.base64_data().contains(','));
        let jpeg = ModelImage::from_attachment(&tiny_jpeg(1920, 1080)).expect("jpeg");
        assert_eq!(jpeg.media_type(), "image/jpeg");
        assert_eq!(jpeg.origin, "owner-attachment");
        for refused in [
            b"GIF89a....".to_vec(),
            tiny_png(9000, 10),
            tiny_jpeg(0, 10),
            vec![0xff, 0xd8, 0xff, 0xd9],
            vec![0_u8; MAX_ATTACHED_IMAGE_BYTES + 1],
        ] {
            assert!(ModelImage::from_attachment(&refused).is_err());
        }
        assert!(!format!("{png:?}").contains(png.base64_data()));
    }

    /// A picture of a phone's screen in a file of 400 KB.
    pub(super) fn large_picture() -> ModelImage {
        let mut bytes = tiny_png(1220, 2712);
        bytes.extend((0..400_000_u32).map(|at| (at.wrapping_mul(2_654_435_761) >> 24) as u8));
        ModelImage::from_attachment(&bytes).expect("a large picture")
    }

    #[test]
    fn a_picture_fits_every_route_by_its_size_in_pixels() {
        let mut routes = Vec::new();
        for (id, kind, endpoint, model) in [
            (
                "own",
                ProviderKind::OpenAiCompatible,
                "http://127.0.0.1:18080/v1/",
                "stand-in",
            ),
            (
                "openai",
                ProviderKind::OpenAiCompatible,
                "https://api.openai.com/v1/",
                "gpt-4o",
            ),
            (
                "claude",
                ProviderKind::Anthropic,
                "https://api.anthropic.com/v1/",
                "claude-test",
            ),
            (
                "chatgpt",
                ProviderKind::OpenAiCompatible,
                "https://api.openai.com/v1/",
                "gpt-5",
            ),
        ] {
            let profile = ProviderProfile {
                id: id.into(),
                label: id.into(),
                kind,
                endpoint: endpoint.into(),
                model: model.into(),
                selected: true,
            };
            let budget = argentum_domain::context_budget::ModelBudget {
                revision: uuid::Uuid::new_v4(),
                profile_id: id.into(),
                provider_kind: kind,
                endpoint: endpoint.into(),
                model: model.into(),
                usable_context_tokens: 32_000,
                input_limit_tokens: None,
                maximum_output_tokens: 4_000,
                // The plan route takes no output limit.
                requested_output_tokens: if id == "chatgpt" { 0 } else { 2_000 },
                uncertainty_tokens: 1_000,
            };
            let mut request = empty_model_request();
            request.model = model.into();
            request.output_limit = budget.requested_output_tokens;
            request.prompt = "what is in this picture?".into();
            let account = |request: &ModelRequest| {
                if id == "chatgpt" {
                    chatgpt::ChatGptProvider::account_request(&profile, &budget, request)
                } else if kind == ProviderKind::Anthropic {
                    anthropic::prepare_messages_wire(&profile, &budget, request, None)
                        .map(|(_, accounting)| accounting)
                } else {
                    prepare_compatible_wire(&profile, &budget, request)
                        .map(|(_, accounting)| accounting)
                }
                .unwrap_or_else(|error| panic!("{id}: {error}"))
            };
            let plain = account(&request);
            request.prompt_images = vec![large_picture(), large_picture()];
            let with = account(&request);
            assert!(with.fits, "{id}: {}", with.accounted_input);
            let more = with.accounted_input - plain.accounted_input;
            assert!((8_536..8_800).contains(&more), "{id}: {more}");
            // The whole body is still accounted for, byte by byte.
            assert!(with.wire_bytes() > Some(1_000_000), "{id}");
            assert_eq!(with.pictures().tokens, 8_536, "{id}");
            routes.push(with.method);
        }
        assert!(routes[1].contains("estimated_pictures"), "{routes:?}");
    }

    #[test]
    fn compatible_route_sends_prompt_images_as_content_parts() {
        let mut request = empty_model_request();
        request.prompt = "what is in this picture?".into();
        let image = ModelImage::from_attachment(&tiny_png(2, 2)).expect("png");
        request.prompt_images = vec![image.clone()];
        let body = serde_json::to_value(
            build_chat_request_inner(request.clone(), false, false, false).expect("request"),
        )
        .expect("json");
        let user = body["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .rev()
            .find(|message| message["role"] == "user")
            .expect("user message");
        assert_eq!(user["content"][0]["type"], "text");
        assert_eq!(user["content"][0]["text"], "what is in this picture?");
        assert_eq!(user["content"][1]["type"], "image_url");
        assert_eq!(user["content"][1]["image_url"]["url"], image.data_url());
        // Without images the prompt stays a plain string.
        request.prompt_images.clear();
        let body = serde_json::to_value(
            build_chat_request_inner(request.clone(), false, false, false).expect("request"),
        )
        .expect("json");
        assert!(body["messages"]
            .as_array()
            .expect("messages")
            .iter()
            .any(|message| message["content"] == "what is in this picture?"));
        // A local model gets them the same way.
        request.prompt_images = vec![image.clone()];
        let body = build_chat_request_inner(request, false, false, true).expect("request");
        let body = serde_json::to_string(&body).expect("json");
        assert!(body.contains(image.data_url()));
    }

    /// A server that gives each path its own answer, for as many requests as come.
    async fn many_answers(answer: fn(&str, &str) -> Option<String>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut asked = Vec::new();
                    let mut part = [0_u8; 4096];
                    while let Ok(read @ 1..) = stream.read(&mut part).await {
                        asked.extend_from_slice(&part[..read]);
                        let text = String::from_utf8_lossy(&asked);
                        let Some((head, body)) = text.split_once("\r\n\r\n") else {
                            continue;
                        };
                        let length = head.lines().find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            let named = name.eq_ignore_ascii_case("content-length");
                            named.then(|| value.trim().parse().ok())?
                        });
                        if body.len() < length.unwrap_or(0_usize) {
                            continue;
                        }
                        let path = head.split(' ').nth(1).unwrap_or_default();
                        let reply = answer(path, body).map_or_else(
                            || json_response("404 Not Found", "{}"),
                            |body| json_response("200 OK", &body),
                        );
                        let _ = stream.write_all(reply.as_bytes()).await;
                        let _ = stream.shutdown().await;
                        return;
                    }
                });
            }
        });
        format!("http://{address}/v1/")
    }

    #[tokio::test]
    async fn ollama_is_asked_about_each_model() {
        use argentum_domain::model_inputs::ModelInput::{Image, Text};
        let endpoint = many_answers(|path, body| {
            (path == "/api/show").then_some(())?;
            Some(match body {
                body if body.contains("sees") => {
                    r#"{"capabilities":["completion","vision","tools"]}"#.into()
                }
                body if body.contains("reads") => r#"{"capabilities":["completion"]}"#.into(),
                body if body.contains("measures") => r#"{"capabilities":["embedding"]}"#.into(),
                body if body.contains("old") => r#"{"details":{}}"#.into(),
                _ => return None,
            })
        })
        .await;
        let provider = test_provider(&endpoint, None);
        let named = |id: &str| ProviderModel {
            id: id.into(),
            ..ProviderModel::default()
        };
        let mut found = Vec::new();
        for id in ["sees", "reads", "measures", "old", "gone"] {
            found.push((id, provider.ollama_model(id).await));
        }
        let takes = |at: usize| found[at].1.as_ref().and_then(listed_inputs::ollama_inputs);
        assert_eq!(takes(0), Some(vec![Text, Image]));
        assert_eq!(takes(1), Some(vec![Text]));
        assert_eq!(takes(3), None);
        assert!(found[4].1.is_none());
        let writes = |at: usize| {
            found[at]
                .1
                .as_ref()
                .is_none_or(listed_inputs::ollama_writes_text)
        };
        assert_eq!([0, 1, 2, 3, 4].map(writes), [true, true, false, true, true]);

        // The port says whose server it is; any other one is not asked.
        let own = |text: &str| is_ollama_server(&Url::parse(text).unwrap());
        assert!(own("http://127.0.0.1:11434/v1/"));
        assert!(own("http://192.168.1.20:11434/v1"));
        assert!(own("https://ollama.com/v1/"));
        assert!(!own("http://127.0.0.1:8080/v1/"));
        assert!(!own("https://ollama.com.example.com/v1/"));
        let mut models = vec![named("sees")];
        provider.ask_about_inputs(&mut models).await;
        assert_eq!(models[0].inputs, None);
    }

    #[tokio::test]
    async fn xai_says_it_in_its_second_list() {
        use argentum_domain::model_inputs::ModelInput::{Image, Text};
        let endpoint = many_answers(|path, _| {
            (path == "/v1/language-models").then(|| {
                r#"{"models":[{"id":"grok-5-0101","aliases":["grok-5"],"input_modalities":["text","image"]},
                {"id":"grok-code","aliases":[],"input_modalities":["text"]}]}"#
                    .into()
            })
        })
        .await;
        let provider = test_provider(&endpoint, None);
        let entries = provider.xai_language_models().await.expect("the list");
        let takes = |id: &str| {
            let entry = entries
                .iter()
                .find(|entry| listed_inputs::is_named(entry, id));
            entry.and_then(listed_inputs::inputs)
        };
        assert_eq!(takes("grok-5"), Some(vec![Text, Image]));
        assert_eq!(takes("grok-5-0101"), Some(vec![Text, Image]));
        assert_eq!(takes("grok-code"), Some(vec![Text]));
        assert_eq!(takes("grok-2"), None);
        assert!(is_xai_route(&Url::parse("https://api.x.ai/v1/").unwrap()));
        assert!(!is_xai_route(
            &Url::parse("https://api.x.ai.example.com/v1/").unwrap()
        ));
    }

    #[tokio::test]
    async fn a_long_list_of_a_router_is_read_whole() {
        let endpoint = many_answers(|path, _| {
            let words = "a model for long texts ".repeat(120);
            let models: Vec<_> = (0..500)
                .map(|at| {
                    serde_json::json!({
                        "id": format!("maker/model-{at}"), "description": words,
                        "architecture": { "input_modalities": ["text", "image"] },
                    })
                })
                .collect();
            (path == "/v1/models").then(|| serde_json::json!({ "data": models }).to_string())
        })
        .await;
        let mut provider = test_provider(&endpoint, None);
        provider.probe_timeout = Duration::from_secs(10);
        let models = provider.list_openai_models().await.expect("the list");
        assert_eq!(models.len(), 500);
        assert!(models.iter().all(|model| model.inputs.is_some()));
    }

    #[test]
    fn documentation_fills_what_a_list_leaves_out() {
        use argentum_domain::model_inputs::ModelInput::{Image, Text};
        let profile = |id: &str, endpoint: &str| ProviderProfile {
            id: id.into(),
            label: id.into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: String::new(),
            selected: true,
        };
        let known = known_provider_models(&profile("openai", "https://api.openai.com/v1/"));
        assert!(known
            .iter()
            .all(|model| model.inputs == Some(vec![Text, Image])));
        let known = known_provider_models(&profile("minimax", "https://api.minimax.io/v1/"));
        let takes = |id: &str| {
            let model = known.iter().find(|model| model.id == id);
            model.and_then(|model| model.inputs.clone())
        };
        assert_eq!(takes("MiniMax-M2.7"), Some(vec![Text]));
        assert!(takes("MiniMax-M3").is_some_and(|inputs| inputs.contains(&Image)));
    }

    #[test]
    fn model_lists_say_whether_a_model_reads_images() {
        let models = parse_models_response(
            br#"{"data":[
                {"id":"vision","input_modalities":["text","image"]},
                {"id":"text","input_modalities":["text"]},
                {"id":"router","architecture":{"input_modalities":["image","text"]}},
                {"id":"silent"},
                {"id":"odd","input_modalities":"image"}]}"#,
        )
        .expect("catalog");
        let accepts = |id: &str| {
            models
                .iter()
                .find(|model| model.id == id)
                .expect("model")
                .inputs
                .as_ref()
                .map(|inputs| inputs.contains(&argentum_domain::model_inputs::ModelInput::Image))
        };
        assert_eq!(accepts("vision"), Some(true));
        assert_eq!(accepts("text"), Some(false));
        assert_eq!(accepts("router"), Some(true));
        assert_eq!(accepts("silent"), None);
        assert_eq!(accepts("odd"), None);
    }

    /// The context size a one-model list reports, or `None`.
    fn listed_window(model_json: &str) -> Option<u64> {
        let body = format!(r#"{{"data":[{model_json}]}}"#);
        parse_models_response(body.as_bytes())
            .expect("catalog survives")
            .first()
            .expect("model")
            .context_window_tokens
    }

    /// The largest output the list gives for a one-model list, or `None`.
    fn listed_output(model_json: &str) -> Option<u64> {
        let body = format!(r#"{{"data":[{model_json}]}}"#);
        parse_models_response(body.as_bytes())
            .expect("catalog survives")
            .first()
            .expect("model")
            .maximum_output_tokens
    }

    #[test]
    fn model_lists_report_the_output_limit_only_from_limit_output() {
        // OpenCode Go and Zen: `limit.output`, the same object as `limit.context`.
        assert_eq!(
            listed_output(r#"{"id":"glm-5.4","limit":{"context":1000000,"output":131072}}"#),
            Some(131_072)
        );
        // Other output fields are not read, so they cannot refuse a maximum.
        assert_eq!(
            listed_output(r#"{"id":"sn","context_length":131072,"max_completion_tokens":4096}"#),
            None
        );
        // A value outside the accepted range is dropped.
        assert_eq!(
            listed_output(r#"{"id":"odd","limit":{"context":1000000,"output":0}}"#),
            None
        );
    }

    #[test]
    fn model_lists_report_context_sizes_in_each_providers_field_names() {
        // OpenCode Go and Zen: `limit`, as measured 2026-12-06.
        assert_eq!(
            listed_window(r#"{"id":"glm-5.4","limit":{"context":1000000,"output":131072}}"#),
            Some(1_000_000)
        );
        // OpenRouter: the provider's own `top_provider` figure is read before the
        // model-level `context_length`.
        assert_eq!(
            listed_window(
                r#"{"id":"openai/x","context_length":128000,
                    "top_provider":{"context_length":120000,"max_completion_tokens":16384}}"#
            ),
            Some(120_000)
        );
        // SambaNova and Featherless: `context_length` next to `max_completion_tokens`.
        assert_eq!(
            listed_window(r#"{"id":"sn","context_length":131072,"max_completion_tokens":4096}"#),
            Some(131_072)
        );
        // Venice: the usable size in `model_spec` is read before `context_length`.
        assert_eq!(
            listed_window(
                r#"{"id":"venice","context_length":200000,
                    "model_spec":{"availableContextTokens":150000,"maxCompletionTokens":8192}}"#
            ),
            Some(150_000)
        );
        assert_eq!(
            listed_window(
                r#"{"id":"venice-plain","model_spec":{"availableContextTokens":null},"context_length":64000}"#
            ),
            Some(64_000)
        );
        // Chutes: `max_model_len` is read before `context_length`.
        assert_eq!(
            listed_window(
                r#"{"id":"chutes","max_model_len":262144,"context_length":131072,"max_output_length":8192}"#
            ),
            Some(262_144)
        );
        // Avian: `context_length`, with `max_output` as the output figure.
        assert_eq!(
            listed_window(r#"{"id":"avian","context_length":128000,"max_output":8192}"#),
            Some(128_000)
        );
        // Requesty and Vercel AI Gateway: `context_window`.
        assert_eq!(
            listed_window(r#"{"id":"requesty","context_window":200000,"max_output_tokens":8000}"#),
            Some(200_000)
        );
        assert_eq!(
            listed_window(r#"{"id":"vercel","context_window":128000,"max_tokens":8192}"#),
            Some(128_000)
        );
        // Novita: `context_size`.
        assert_eq!(
            listed_window(r#"{"id":"novita","context_size":65536,"max_output_tokens":8192}"#),
            Some(65_536)
        );
        // DeepInfra: `metadata.context_length`, often null.
        assert_eq!(
            listed_window(
                r#"{"id":"deepinfra","metadata":{"context_length":32768,"max_tokens":null}}"#
            ),
            Some(32_768)
        );
        assert_eq!(
            listed_window(r#"{"id":"deepinfra-null","metadata":{"context_length":null}}"#),
            None
        );
        // Hugging Face router: the smallest provider's `context_length`.
        assert_eq!(
            listed_window(
                r#"{"id":"hf","providers":[
                    {"provider":"a","context_length":131072,"max_completion_tokens":8192},
                    {"provider":"b","context_length":32768,"max_completion_tokens":null}]}"#
            ),
            Some(32_768)
        );
        // GitHub Models and NVIDIA report no size: the built-in table is used.
        assert_eq!(listed_window(r#"{"id":"gh","publisher":"openai"}"#), None);
        assert_eq!(listed_window(r#"{"id":"nim","object":"model"}"#), None);
    }

    #[test]
    fn listed_context_sizes_are_clamped_and_malformed_ones_are_dropped() {
        assert_eq!(listed_window(r#"{"id":"low","context_length":1023}"#), None);
        assert_eq!(
            listed_window(r#"{"id":"floor","context_length":1024}"#),
            Some(1_024)
        );
        assert_eq!(
            listed_window(r#"{"id":"ceiling","context_length":16777216}"#),
            Some(16_777_216)
        );
        assert_eq!(
            listed_window(r#"{"id":"high","context_length":16777217}"#),
            None
        );
        assert_eq!(
            listed_window(r#"{"id":"huge","context_length":99999999999999999999}"#),
            None
        );
        assert_eq!(
            listed_window(r#"{"id":"negative","context_length":-1}"#),
            None
        );
        assert_eq!(
            listed_window(r#"{"id":"text","context_length":"128000"}"#),
            None
        );
        assert_eq!(
            listed_window(r#"{"id":"float","context_length":128000.5}"#),
            None
        );
        assert_eq!(
            listed_window(r#"{"id":"null","context_length":null}"#),
            None
        );
        // A malformed field does not lose the model, and a valid field later in
        // the order still counts.
        assert_eq!(
            listed_window(r#"{"id":"odd","limit":"oops","context_length":64000}"#),
            Some(64_000)
        );
        assert_eq!(
            listed_window(r#"{"id":"odd-providers","providers":"none","context_size":8192}"#),
            Some(8_192)
        );
        // An out-of-range value in a higher-preference field falls through to the next.
        assert_eq!(
            listed_window(r#"{"id":"fall","limit":{"context":5},"context_length":40000}"#),
            Some(40_000)
        );
        let body = br#"{"data":[{"id":"kept","context_length":"nope"}]}"#;
        let models = parse_models_response(body).expect("catalog kept");
        assert_eq!(models[0].id, "kept");
        assert_eq!(models[0].context_window_tokens, None);
    }

    #[test]
    fn malformed_or_unknown_effort_levels_keep_the_model() {
        use argentum_domain::ThinkingMode::{High, Max};
        let models = parse_models_response(
            br#"{"data":[
                {"id":"a","effort":"high"},
                {"id":"b","effort":{"supported_levels":[1,"none","ultra"]}},
                {"id":"c","effort":{"supported_levels":["max","high","max"]}},
                {"id":"d"}]}"#,
        )
        .expect("catalog survives bad effort metadata");
        let levels = models
            .iter()
            .map(|model| (model.id.as_str(), model.thinking_levels.clone()))
            .collect::<Vec<_>>();
        assert_eq!(
            levels,
            [
                ("a", vec![]),
                ("b", vec![]),
                ("c", vec![High, Max]),
                ("d", vec![]),
            ]
        );
    }

    #[test]
    fn effort_levels_are_offered_only_where_argentum_sends_them() {
        use argentum_domain::ThinkingMode::{High, Low, Max, Medium};
        let deepseek = Url::parse("https://api.deepseek.com/").unwrap();
        let go = Url::parse("https://opencode.ai/inference/go/openai/v1/").unwrap();
        let other = Url::parse("https://api.example.com/v1/").unwrap();
        let reported = |id: &str, levels: Vec<argentum_domain::ThinkingMode>| ProviderModel {
            inputs: None,
            release_date: None,
            canonical_id: None,
            id: id.into(),
            label: id.into(),
            context_window_tokens: None,
            thinking_levels: levels,
            maximum_output_tokens: None,
            free: None,
            supports_tools: None,
        };
        // A reported list wins, even when it narrows the known one.
        assert_eq!(
            sendable_thinking_levels(
                Some(&deepseek),
                deepseek.as_str(),
                &reported("deepseek-flash", vec![High])
            ),
            [High]
        );
        // Nothing reported: the documented levels.
        assert_eq!(
            sendable_thinking_levels(
                Some(&deepseek),
                deepseek.as_str(),
                &reported("deepseek-v4-pro", vec![])
            ),
            [Low, High, Max]
        );
        assert_eq!(
            sendable_thinking_levels(Some(&go), go.as_str(), &reported("deepseek-v4-pro", vec![])),
            [High, Max]
        );
        // Another OpenAI-compatible server gets the generic field, so a levels
        // list it reports is offered, and a model with no list has unknown
        // support: the generic levels are offered and the field is sent.
        assert_eq!(
            sendable_thinking_levels(
                Some(&other),
                other.as_str(),
                &reported("deepseek-flash", vec![Low, High])
            ),
            [Low, High]
        );
        assert_eq!(
            sendable_thinking_levels(
                Some(&other),
                other.as_str(),
                &reported("some-model", vec![])
            ),
            [Low, Medium, High]
        );
        assert_eq!(
            sendable_thinking_levels(Some(&go), go.as_str(), &reported("glm-5.3", vec![High])),
            [High]
        );
        assert_eq!(
            sendable_thinking_levels(
                Some(&go),
                go.as_str(),
                &reported("subq-savant-1.4-free", vec![])
            ),
            [Low, Medium, High]
        );
        // MiniMax has its own protocol and no effort control.
        let minimax = Url::parse("https://api.minimax.io/v1/").unwrap();
        assert!(sendable_thinking_levels(
            Some(&minimax),
            minimax.as_str(),
            &reported("MiniMax-M2", vec![])
        )
        .is_empty());
        // A DeepSeek host model outside the table is sent nothing, as before.
        assert!(sendable_thinking_levels(
            Some(&deepseek),
            deepseek.as_str(),
            &reported("deepseek-chat", vec![])
        )
        .is_empty());
        assert!(sendable_thinking_levels(None, "", &reported("deepseek-flash", vec![])).is_empty());
    }

    #[test]
    fn known_models_cover_the_preset_and_keep_the_configured_model() {
        use argentum_domain::ThinkingMode::{High, Low, Max};
        let profile = |id: &str, endpoint: &str, model: &str| ProviderProfile {
            id: id.into(),
            label: id.into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: model.into(),
            selected: true,
        };
        let deepseek = known_provider_models(&profile(
            "deepseek",
            "https://api.deepseek.com/",
            "deepseek-flash",
        ));
        assert_eq!(
            deepseek
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            ["deepseek-flash", "deepseek-v4-pro"]
        );
        for model in &deepseek {
            assert_eq!(model.thinking_levels, [Low, High, Max]);
            assert_eq!(model.context_window_tokens, Some(1_000_000));
        }
        let custom = known_provider_models(&profile(
            "openai",
            "https://api.openai.com/v1/",
            "my-fine-tune",
        ));
        assert_eq!(custom.len(), 5);
        assert_eq!(custom.last().unwrap().id, "my-fine-tune");
        for model in &custom[..4] {
            assert_eq!(
                model.thinking_levels,
                [Low, argentum_domain::ThinkingMode::Medium, High, Max],
                "{}",
                model.id
            );
        }
        // A configured model with no documented levels on OpenAI's API has unknown
        // support, so it offers the generic levels and is sent the field.
        assert_eq!(
            custom.last().unwrap().thinking_levels,
            [Low, argentum_domain::ThinkingMode::Medium, High]
        );
        let unknown = known_provider_models(&profile(
            "openai-compatible",
            "http://127.0.0.1:8080/v1/",
            "local",
        ));
        assert_eq!(
            unknown
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            ["local"]
        );
    }

    #[test]
    fn openai_reasoning_effort_reaches_the_chat_request_body() {
        use argentum_domain::ThinkingMode::{High, Low, Max, Medium, Off};
        let openai = Url::parse("https://api.openai.com/v1/").unwrap();
        for (mode, effort) in [
            (Off, "none"),
            (Low, "low"),
            (Medium, "medium"),
            (High, "high"),
            (Max, "max"),
        ] {
            for model in ["gpt-5.6", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"] {
                assert_eq!(
                    chat_reasoning_effort_for(&openai, model, mode, true),
                    Some(effort)
                );
            }
            // The same composition the request builders use.
            let mut body =
                build_chat_request_inner(tool_catalog_request(1), false, false, false).unwrap();
            body.reasoning_effort = body
                .reasoning_effort
                .or(chat_reasoning_effort_for(&openai, "gpt-5.6", mode, true));
            let body = serde_json::to_value(body).unwrap();
            assert_eq!(body["reasoning_effort"], effort);
            assert!(body.get("thinking").is_none());
        }
        // A request that asks for no thinking sends `none` on the documented models.
        assert_eq!(
            chat_reasoning_effort(&openai, "gpt-5.6", true, true),
            Some("none")
        );
        // A model without documented levels on OpenAI's API is unknown, so it is
        // sent the generic field. Other routes never take the OpenAI table.
        assert_eq!(
            chat_reasoning_effort_for(&openai, "my-fine-tune", High, true),
            Some("high")
        );
        for (endpoint, model) in [
            ("https://api.openai.com/v2/", "gpt-5.6"),
            ("http://api.openai.com/v1/", "gpt-5.6"),
            ("https://api.openai.com:8443/v1/", "gpt-5.6"),
            ("https://openrouter.ai/api/v1/", "gpt-5.6"),
        ] {
            let endpoint = Url::parse(endpoint).unwrap();
            assert_eq!(
                chat_reasoning_effort_for(&endpoint, model, High, false),
                None
            );
            assert_eq!(chat_reasoning_effort(&endpoint, model, true, false), None);
        }
        let plain = serde_json::to_value(
            build_chat_request_inner(tool_catalog_request(1), false, false, false).unwrap(),
        )
        .unwrap();
        assert!(plain.get("reasoning_effort").is_none());
    }

    #[test]
    fn deepseek_effort_levels_use_the_documented_parameters() {
        for (effort, kind) in [
            (Some("low"), "enabled"),
            (Some("high"), "enabled"),
            (Some("max"), "enabled"),
            (None, "disabled"),
        ] {
            let body = serde_json::to_value(
                build_chat_request_with_effort(tool_catalog_request(1), false, true, false, effort)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(body["thinking"]["type"], kind);
            match effort {
                Some(effort) => assert_eq!(body["reasoning_effort"], effort),
                None => assert!(body.get("reasoning_effort").is_none()),
            }
        }
        let other = serde_json::to_value(
            build_chat_request_with_effort(tool_catalog_request(1), false, false, false, None)
                .unwrap(),
        )
        .unwrap();
        assert!(other.get("thinking").is_none() && other.get("reasoning_effort").is_none());
    }

    #[test]
    fn a_request_without_thinking_overrides_the_owner_thinking_mode() {
        let mut request = tool_catalog_request(1);
        request.disable_thinking = true;
        let body = serde_json::to_value(
            build_chat_request_with_effort(request, false, true, false, Some("high")).unwrap(),
        )
        .unwrap();
        assert_eq!(body["thinking"]["type"], "disabled");
        assert!(body.get("reasoning_effort").is_none());
        let mut plain = empty_model_request();
        plain.disable_thinking = true;
        assert!(serde_json::to_value(&plain).unwrap()["disable_thinking"] == true);
        assert!(serde_json::to_value(empty_model_request())
            .unwrap()
            .get("disable_thinking")
            .is_none());
    }

    #[test]
    fn canonical_context_windows_are_exact_and_unknown_models_remain_unknown() {
        for model in [
            "MiniMax-M2.7",
            "MiniMax-M2.7-highspeed",
            "MiniMax-M2.5",
            "MiniMax-M2.5-highspeed",
            "MiniMax-M2.1",
            "MiniMax-M2.1-highspeed",
            "MiniMax-M2",
        ] {
            assert_eq!(canonical_context_window("minimax", model), Some(204_800));
        }
        assert_eq!(
            canonical_context_window("minimax", "MiniMax-M3"),
            Some(1_000_000)
        );
        for model in [
            "deepseek-flash",
            "deepseek-v4-pro",
            "deepseek-v4-flash",
            "deepseek-v4-flash-vision-exp",
        ] {
            assert_eq!(canonical_context_window("deepseek", model), Some(1_000_000));
        }
        for model in ["gpt-5.6", "gpt-5.6-sol", "gpt-5.6-terra", "gpt-5.6-luna"] {
            assert_eq!(canonical_context_window("openai", model), Some(1_050_000));
        }
        assert_eq!(canonical_context_window("minimax", "future-model"), None);
        assert_eq!(canonical_context_window("custom", "MiniMax-M3"), None);
        assert!(is_supported_openai_chat_model("gpt-5.6-sol"));
        for unsupported in [
            "text-embedding-3-large",
            "omni-moderation-latest",
            "gpt-image-1",
            "whisper-1",
        ] {
            assert!(!is_supported_openai_chat_model(unsupported));
        }
    }

    #[tokio::test]
    async fn probe_rejects_non_success_without_exposing_secret() {
        let secret = "sk-test-sensitive-value";
        let server = spawn_mock_server(
            json_response(
                "401 Unauthorized",
                &format!(r#"{{"error":"reflected {secret}"}}"#),
            ),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, Some(SecretValue::new(secret)));

        let error = provider.probe().await.expect_err("failed probe");
        assert!(matches!(
            &error,
            ProviderError::ProbeHttpStatus { status: 401 }
        ));
        assert!(!error.to_string().contains(secret));
        assert!(!format!("{error:?}").contains(secret));
        assert!(!format!("{provider:?}").contains(secret));

        let request = server.finish().to_ascii_lowercase();
        assert!(request.contains(&format!("authorization: bearer {secret}")));
    }

    #[tokio::test]
    async fn probe_rejects_invalid_models_shape() {
        let server = spawn_mock_server(
            json_response("200 OK", r#"{"object":"list","data":[{"id":42}]}"#),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);

        assert!(matches!(
            provider.probe().await,
            Err(ProviderError::InvalidResponse(_))
        ));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn a_429_that_reports_a_spend_or_plan_limit_is_never_retried() {
        let cases = [
            (
                r#"{"error":{"code":"insufficient_quota","message":"You exceeded your current quota"}}"#,
                false,
            ),
            (
                r#"{"error":{"code":"rate_limit_exceeded","message":"Too many requests per minute"}}"#,
                true,
            ),
        ];
        for (body, retryable) in cases {
            let server = spawn_observed_server(format!(
                "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nRetry-After: 2\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            ));
            let provider = test_provider(&server.endpoint, None);
            let (sender, _receiver) = mpsc::channel(2);
            let error = provider
                .stream(empty_model_request(), sender)
                .await
                .expect_err("rate or quota rejection");
            let request = server.finish().expect("one physical request");
            assert!(request.starts_with("POST "));
            assert_eq!(error.retry_class().is_some(), retryable, "{body}");
            if retryable {
                assert_eq!(
                    error.retry_class(),
                    Some(ProviderRetryClass::TransientHttpStatus {
                        status: 429,
                        retry_after_ms: Some(2_000),
                    })
                );
            } else {
                assert!(matches!(
                    error,
                    ProviderError::ApiHttpStatus { status: 429, .. }
                ));
            }
        }
    }

    #[tokio::test]
    async fn compatible_http_503_is_classified_without_body_exposure_or_hidden_retry() {
        let server = spawn_observed_server(
            "HTTP/1.1 503 Service Unavailable\r\nContent-Type: text/event-stream\r\nRetry-After: 2\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into(),
        );
        let provider = test_provider(&server.endpoint, None);
        let (sender, _receiver) = mpsc::channel(2);

        let error = provider
            .stream(empty_model_request(), sender)
            .await
            .expect_err("transient HTTP rejection");
        assert_eq!(
            error.retry_class(),
            Some(ProviderRetryClass::TransientHttpStatus {
                status: 503,
                retry_after_ms: Some(2_000),
            })
        );
        assert!(!error.to_string().contains("Service Unavailable"));
        let request = server.finish().expect("one physical request");
        assert!(request.starts_with("POST "));
    }

    #[tokio::test]
    async fn compatible_minimax_http_529_has_bounded_retry_class_without_hidden_retry() {
        for minimax in [true, false] {
            let response_body = serde_json::json!({
                "error": {
                    "type": "overloaded_error",
                    "message": "The server cluster is currently under high load. (2064)",
                    "request_id": "synthetic-overload-529",
                    "private_context": "must not be exposed"
                }
            })
            .to_string();
            let server = spawn_observed_server(format!(
                "HTTP/1.1 529 Overloaded\r\nContent-Type: application/json\r\nRetry-After: 2\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(), response_body
            ));
            let mut provider = test_provider(&server.endpoint, None);
            if minimax {
                provider.endpoint = Url::parse("https://api.minimax.io/v1/").unwrap();
                provider.test_completion_endpoint = Some(Url::parse(&server.endpoint).unwrap());
            }
            let (sender, mut receiver) = mpsc::channel(2);
            let error = provider
                .stream(empty_model_request(), sender)
                .await
                .expect_err("synthetic overload");
            let request = server.finish().expect("one observable physical request");
            assert!(request.starts_with("POST "));
            assert!(
                receiver.try_recv().is_err(),
                "no response or usage invented"
            );
            assert!(!error.to_string().contains("private_context"));
            assert!(!format!("{error:?}").contains("must not be exposed"));
            if minimax {
                assert_eq!(
                    error.retry_class(),
                    Some(ProviderRetryClass::TransientHttpStatus {
                        status: 529,
                        retry_after_ms: Some(2_000),
                    })
                );
            } else {
                assert!(matches!(
                    error,
                    ProviderError::ApiHttpStatus { status: 529, .. }
                ));
                assert!(error.retry_class().is_none());
            }
        }
    }

    #[tokio::test]
    async fn compatible_http_429_retains_only_bounded_sanitized_structured_detail() {
        let secret = "sk-test-sensitive-provider-key";
        let response_body = serde_json::json!({
            "error": {
                "code": 2062,
                "message": format!("Weekly quota exhausted for {secret}\nretry after reset"),
                "request_id": "req-safe-42",
                "private_context": "must not be retained"
            },
            "untrusted_extra": "must not be retained"
        })
        .to_string();
        let server = spawn_observed_server(format!(
            "HTTP/1.1 429 Too Many Requests\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        ));
        let provider = test_provider(&server.endpoint, Some(SecretValue::new(secret)));
        let (sender, _receiver) = mpsc::channel(2);

        let error = provider
            .stream(empty_model_request(), sender)
            .await
            .expect_err("rate-limited request");
        // A weekly quota is a plan limit, so the 429 is not retried.
        let ProviderError::ApiHttpStatus {
            status,
            safe_detail,
        } = &error
        else {
            panic!("unexpected error: {error}");
        };
        assert_eq!(*status, 429);
        assert!(error.retry_class().is_none());
        assert_eq!(
            safe_detail,
            "; provider detail: code=2062, message=Weekly quota exhausted for [REDACTED] retry after reset, request_id=req-safe-42"
        );
        assert!(!error.to_string().contains(secret));
        assert!(!format!("{error:?}").contains(secret));
        assert!(!error.to_string().contains("private_context"));
        assert!(!error.to_string().contains("untrusted_extra"));
        assert_eq!(error.retry_class(), None);
        assert!(server
            .finish()
            .expect("one physical request")
            .starts_with("POST "));
    }

    #[tokio::test]
    async fn compatible_http_error_omits_oversized_or_unstructured_body() {
        for body in [
            "x".repeat(MAX_PROVIDER_ERROR_BODY_BYTES + 1),
            "plain provider failure".into(),
        ] {
            let server = spawn_observed_server(format!(
                "HTTP/1.1 429 Too Many Requests\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            ));
            let provider = test_provider(&server.endpoint, None);
            let (sender, _receiver) = mpsc::channel(2);
            let error = provider
                .stream(empty_model_request(), sender)
                .await
                .expect_err("rejected request");
            let ProviderError::TransientHttpStatus { safe_detail, .. } = &error else {
                panic!("unexpected error: {error}");
            };
            assert!(safe_detail.is_empty());
            assert_eq!(error.to_string(), "provider returned retryable HTTP 429");
            let _ = server.finish();
        }
    }

    #[test]
    fn the_system_message_is_split_into_guidance_instructions_and_skill() {
        assert!(system_parts(None).is_empty());
        let plain = system_parts(Some("You are Argentum."));
        assert_eq!(
            plain,
            [
                ("within_system:project_instructions", 0),
                ("within_system:skill", 0)
            ]
        );
        let system = "Guidance.\nRepository instruction documents (JSON):\n[1,2]\n\nRepository-authored procedural context follows. Skill body";
        let parts = system_parts(Some(system));
        assert_eq!(
            parts[0],
            ("within_system:project_instructions", "[1,2]".len() as u64)
        );
        assert_eq!(
            parts[1].1,
            "\n\nRepository-authored procedural context follows. Skill body".len() as u64
        );
        assert!(parts
            .iter()
            .all(|(name, _)| name.starts_with(WITHIN_SYSTEM_PREFIX)));
    }

    #[test]
    fn retry_after_parser_is_bounded_and_numeric_only() {
        assert_eq!(
            parse_retry_after(Some(&HeaderValue::from_static("15"))),
            Some(15_000)
        );
        assert_eq!(
            parse_retry_after(Some(&HeaderValue::from_static("9999999999"))),
            Some(9_999_999_999_000)
        );
        assert_eq!(
            parse_retry_after(Some(&HeaderValue::from_static(
                "Wed, 21 Oct 2015 07:28:00 GMT",
            ))),
            None
        );
        assert_eq!(parse_retry_after(None), None);
    }

    #[tokio::test]
    async fn probe_times_out_with_typed_error() {
        let server = spawn_mock_server(
            json_response("200 OK", r#"{"data":[]}"#),
            Duration::from_millis(150),
        );
        let mut provider = test_provider(&server.endpoint, None);
        provider.probe_timeout = Duration::from_millis(30);

        assert!(matches!(
            provider.probe().await,
            Err(ProviderError::ProbeTimeout { timeout_ms: 30 })
        ));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn probe_rejects_declared_oversized_body_before_reading_it() {
        let server = spawn_mock_server(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_MODEL_LIST_BYTES + 1
            ),
            Duration::ZERO,
        );
        let provider = test_provider(&server.endpoint, None);

        assert!(matches!(
            provider.probe().await,
            Err(ProviderError::ProbeResponseTooLarge {
                limit_bytes: MAX_MODEL_LIST_BYTES
            })
        ));
        let _ = server.finish();
    }

    #[tokio::test]
    async fn anthropic_http_errors_do_not_expose_response_bodies() {
        let secret = "response-secret-that-must-not-render";
        let server = spawn_mock_server(
            json_response("401 Unauthorized", &format!(r#"{{"error":"{secret}"}}"#)),
            Duration::ZERO,
        );
        let provider = AnthropicProvider::new(
            &server.endpoint,
            "claude-test",
            SecretValue::new("request-secret"),
        )
        .expect("anthropic provider");
        let (sender, _receiver) = mpsc::channel(2);

        let error = provider
            .stream(empty_model_request(), sender)
            .await
            .expect_err("HTTP failure");
        let rendered = error.to_string();
        assert!(matches!(
            error,
            ProviderError::ApiHttpStatus { status: 401, .. }
        ));
        assert!(!rendered.contains(secret));
        assert!(!rendered.contains("request-secret"));
        let _ = server.finish();
    }

    #[test]
    fn profile_validation_rejects_secret_endpoint_parts() {
        for endpoint in [
            "https://user:password@example.test/v1",
            "https://example.test/v1?api_key=secret",
            "https://example.test/v1#secret",
        ] {
            let profile = ProviderProfile {
                id: "safe-id".into(),
                label: "Safe label".into(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: endpoint.into(),
                model: "test-model".into(),
                selected: false,
            };
            let error = normalize_provider_profile(profile).expect_err("unsafe endpoint");
            let rendered = error.to_string();
            assert!(matches!(
                error,
                ProviderError::InvalidProfile {
                    field: "endpoint",
                    ..
                }
            ));
            assert!(!rendered.contains("password"));
            assert!(!rendered.contains("secret"));
        }
    }

    #[test]
    fn profile_validation_normalizes_a_safe_endpoint() {
        let profile = normalize_provider_profile(ProviderProfile {
            id: " local-secondary ".into(),
            label: " Secondary local ".into(),
            kind: ProviderKind::LocalLmStudio,
            endpoint: "http://127.0.0.1:5678/v1".into(),
            model: " secondary-model ".into(),
            selected: true,
        })
        .expect("valid profile");

        assert_eq!(profile.id, "local-secondary");
        assert_eq!(profile.label, "Secondary local");
        assert_eq!(profile.endpoint, "http://127.0.0.1:5678/v1/");
        assert_eq!(profile.model, "secondary-model");
        assert!(profile.selected);
    }

    #[test]
    fn anthropic_profile_status_does_not_claim_usability_without_credentials() {
        let profile = ProviderProfile {
            id: "anthropic-work".into(),
            label: "Anthropic work".into(),
            kind: ProviderKind::Anthropic,
            endpoint: "https://api.anthropic.com/v1/messages".into(),
            model: "claude-test".into(),
            selected: false,
        };
        let registry = ProviderRegistry::default();

        let status = registry
            .status_for_profile(&profile)
            .expect("profile status");
        assert!(!status.connected);
        assert!(status.detail.contains("Credentials required"));
        assert!(matches!(
            registry.provider_for_profile(&profile),
            Err(ProviderError::CredentialsRequired { .. })
        ));
    }

    fn openai_compatible_profile(id: &str, endpoint: &str) -> ProviderProfile {
        ProviderProfile {
            id: id.into(),
            label: format!("{id} profile"),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: "test-model".into(),
            selected: false,
        }
    }

    #[test]
    fn profile_credentials_route_only_to_exact_ids_and_approved_origins() {
        let openai_secret = "openai-test-credential";
        let deepseek_secret = "deepseek-test-credential";
        let credentials = ProviderCredentials::from_profile_api_keys([
            ("openai".into(), SecretValue::new(openai_secret)),
            ("deepseek".into(), SecretValue::new(deepseek_secret)),
        ])
        .expect("credentials");
        assert_eq!(
            credentials
                .for_profile("openai")
                .expect("OpenAI credential")
                .expose(),
            openai_secret
        );
        assert_eq!(
            credentials
                .for_profile("deepseek")
                .expect("DeepSeek credential")
                .expose(),
            deepseek_secret
        );
        assert!(credentials.for_profile("custom").is_none());

        let registry = ProviderRegistry::with_credentials(credentials);
        for (id, endpoint) in [
            ("openai", "https://api.openai.com/v1/"),
            ("deepseek", "https://api.deepseek.com/v1/"),
        ] {
            registry
                .provider_for_profile(&openai_compatible_profile(id, endpoint))
                .expect("approved hosted origin");
        }
    }

    #[test]
    fn registry_routes_canonical_profiles_through_their_preset_factory() {
        let credentials = ProviderCredentials::from_profile_api_keys([
            ("openai".into(), SecretValue::new("openai-secret")),
            ("minimax".into(), SecretValue::new("minimax-secret")),
            ("deepseek".into(), SecretValue::new("deepseek-secret")),
        ])
        .expect("credentials");
        let registry = ProviderRegistry::with_credentials(credentials);

        for (preset, endpoint, expected_label) in [
            (
                ProviderPreset::OpenAi,
                "https://api.openai.com/v1/",
                "OpenAI API",
            ),
            (
                ProviderPreset::MiniMax,
                "https://api.minimax.io/v1/",
                "MiniMax",
            ),
            (
                ProviderPreset::DeepSeek,
                "https://api.deepseek.com/v1/",
                "DeepSeek",
            ),
        ] {
            let profile = preset
                .profile(Some(endpoint), None)
                .expect("preset profile");
            let provider = registry
                .provider_for_profile(&profile)
                .expect("preset provider");
            assert_eq!(provider.status().label, expected_label);
        }
    }

    #[test]
    fn hosted_credentials_reject_http_and_unapproved_origins_before_network_use() {
        let credentials = ProviderCredentials::from_profile_api_keys([(
            "openai".into(),
            SecretValue::new("credential-must-not-leave-approved-origin"),
        )])
        .expect("credentials");
        let registry = ProviderRegistry::with_credentials(credentials);

        for endpoint in [
            "http://api.openai.com/v1/",
            "https://api.openai.com.evil.example/v1/",
            "https://example.test/v1/",
            "https://api.openai.com:8443/v1/",
        ] {
            assert!(matches!(
                registry.provider_for_profile(&openai_compatible_profile("openai", endpoint)),
                Err(ProviderError::UnsafeHostedEndpoint { provider_id })
                    if provider_id == "openai"
            ));
        }
    }

    #[tokio::test]
    async fn hosted_label_and_endpoint_do_not_receive_another_profiles_credential() {
        let secret = "openai-isolated-credential";
        let server = spawn_mock_server(json_response("200 OK", r#"{"data":[]}"#), Duration::ZERO);
        let credentials = ProviderCredentials::from_profile_api_keys([(
            "openai".into(),
            SecretValue::new(secret),
        )])
        .expect("credentials");
        let registry = ProviderRegistry::with_credentials(credentials);
        let mut profile = openai_compatible_profile("custom", &server.endpoint);
        profile.label = "OpenAI".into();

        registry
            .probe_profile(&profile)
            .await
            .expect("generic compatible probe");

        let request = server.finish().to_ascii_lowercase();
        assert!(!request.contains("authorization:"));
        assert!(!request.contains(secret));
    }

    #[test]
    fn canonical_hosted_profiles_require_their_own_credential_before_network_use() {
        let credentials = ProviderCredentials::from_profile_api_keys([(
            "openai".into(),
            SecretValue::new("openai-only-credential"),
        )])
        .expect("credentials");
        let registry = ProviderRegistry::with_credentials(credentials);

        for profile_id in ["minimax", "deepseek"] {
            let profile = openai_compatible_profile(profile_id, "https://example.test/v1/");
            assert!(matches!(
                registry.provider_for_profile(&profile),
                Err(ProviderError::CredentialsRequired { provider_id })
                    if provider_id == profile_id
            ));
            let status = registry.status_for_profile(&profile).expect("status");
            assert!(!status.connected);
            assert!(status
                .detail
                .starts_with("Credentials required; profile saved"));
            assert!(status.detail.contains("Coding workflow: supported"));
        }
    }

    #[test]
    fn credential_debug_and_status_output_never_include_values() {
        let secret = "credential-that-must-not-render";
        let credentials = ProviderCredentials::from_profile_api_keys([(
            "minimax".into(),
            SecretValue::new(secret),
        )])
        .expect("credentials");
        let registry = ProviderRegistry::with_credentials(credentials.clone());
        let profile = openai_compatible_profile("minimax", "https://example.test/v1/");
        let status = registry.status_for_profile(&profile).expect("status");
        let rendered = format!(
            "{:?}\n{:?}\n{}",
            credentials,
            registry,
            serde_json::to_string(&status).expect("status JSON")
        );

        assert!(rendered.contains("minimax"));
        assert!(!rendered.contains(secret));
    }

    #[test]
    fn provider_presets_expose_a_broad_unique_catalog() {
        let presets = provider_presets();
        assert!(
            presets.len() >= 20,
            "catalog must cover at least 20 providers"
        );
        let mut ids = presets.iter().map(|preset| preset.id).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), presets.len(), "catalog ids must be unique");
        for required in [
            "openai-compatible",
            "minimax",
            "openai",
            "deepseek",
            "llama-cpp",
            "lm-studio",
            "chatgpt",
            "anthropic",
            "google-gemini",
            "openrouter",
            "groq",
            "ollama",
        ] {
            assert!(provider_preset(required).is_some(), "missing {required}");
        }

        let minimax = provider_preset("minimax").expect("MiniMax preset");
        assert_eq!(minimax.label, "MiniMax");
        assert_eq!(minimax.default_endpoint, Some("https://api.minimax.io/v1/"));
        assert_eq!(minimax.credential_profile_id, Some("minimax"));
        assert_eq!(minimax.api_key_env, Some("MINIMAX_API_KEY"));
        assert_eq!(minimax.kind, ProviderKind::OpenAiCompatible);

        let openai = provider_preset("openai").expect("OpenAI preset");
        assert_eq!(openai.default_endpoint, Some("https://api.openai.com/v1/"));

        let deepseek = provider_preset("deepseek").expect("DeepSeek preset");
        assert_eq!(deepseek.default_model, "deepseek-flash");

        let lm_studio = provider_preset("lm-studio").expect("LM Studio preset");
        assert!(lm_studio.local);
        assert_eq!(
            lm_studio.default_endpoint,
            Some("http://127.0.0.1:1234/v1/")
        );

        let anthropic = provider_preset("anthropic").expect("Anthropic preset");
        assert_eq!(anthropic.kind, ProviderKind::Anthropic);
        assert_eq!(
            anthropic.default_endpoint,
            Some("https://api.anthropic.com/v1/")
        );
    }

    #[test]
    fn catalog_hosted_credentials_match_the_domain_list() {
        let mut hosted = provider_presets()
            .iter()
            .filter(|preset| preset.supported && preset.credential_profile_id.is_some())
            .map(|preset| preset.id)
            .collect::<Vec<_>>();
        hosted.sort_unstable();
        let mut domain = argentum_domain::HOSTED_CREDENTIAL_PROVIDER_IDS.to_vec();
        domain.sort_unstable();
        assert_eq!(hosted, domain);
        for preset in provider_presets()
            .iter()
            .filter(|preset| preset.credential_profile_id.is_some())
        {
            assert!(
                preset.api_key_env.is_some(),
                "{} needs an environment variable",
                preset.id
            );
            assert!(
                !preset.docs_url.is_empty(),
                "{} needs a docs URL",
                preset.id
            );
        }
    }

    #[test]
    fn catalog_presets_build_profiles_and_reject_unsupported_routes() {
        let groq = provider_profile_from_preset("groq", None, None).expect("Groq profile");
        assert_eq!(groq.id, "groq");
        assert_eq!(groq.kind, ProviderKind::OpenAiCompatible);
        assert_eq!(groq.endpoint, "https://api.groq.com/openai/v1/");
        assert_eq!(groq.model, "openai/gpt-oss-120b");

        let ollama = provider_profile_from_preset("ollama", None, None).expect("Ollama profile");
        assert_eq!(ollama.kind, ProviderKind::OpenAiCompatible);
        assert_eq!(ollama.endpoint, "http://127.0.0.1:11434/v1/");

        let error = provider_profile_from_preset("amazon-bedrock", None, None)
            .expect_err("Bedrock is unsupported");
        assert!(matches!(
            error,
            ProviderError::UnsupportedProviderKind { .. }
        ));

        assert!(provider_profile_from_preset("openai-compatible", None, None).is_err());
        assert!(provider_profile_from_preset("synthetic", None, None).is_err());
    }

    #[test]
    fn catalog_hosted_presets_require_credentials_and_exact_origins() {
        let profile = provider_profile_from_preset("groq", None, None).expect("Groq profile");
        let error = ProviderPreset::parse("groq")
            .expect("Groq preset")
            .build_provider(&profile, None)
            .err()
            .expect("Groq needs a key");
        assert!(matches!(error, ProviderError::CredentialsRequired { .. }));

        let mut unsafe_profile = profile.clone();
        unsafe_profile.endpoint = "https://example.test/v1/".into();
        let error = ProviderPreset::parse("groq")
            .expect("Groq preset")
            .build_provider(&unsafe_profile, Some(SecretValue::new("test-secret")))
            .err()
            .expect("Groq must reject a different host");
        assert!(matches!(error, ProviderError::UnsafeHostedEndpoint { .. }));

        let local = provider_profile_from_preset("ollama", None, None).expect("Ollama profile");
        assert!(ProviderPreset::parse("ollama")
            .expect("Ollama preset")
            .build_provider(&local, None)
            .is_ok());
    }

    #[test]
    fn anthropic_preset_builds_the_native_adapter_only_with_a_key_and_its_origin() {
        let profile =
            provider_profile_from_preset("anthropic", None, None).expect("Anthropic profile");
        assert_eq!(profile.kind, ProviderKind::Anthropic);
        assert_eq!(profile.endpoint, "https://api.anthropic.com/v1/");
        let preset = ProviderPreset::parse("anthropic").expect("Anthropic preset");
        assert!(matches!(
            preset.build_provider(&profile, None).err(),
            Some(ProviderError::CredentialsRequired { .. })
        ));
        let provider = preset
            .build_provider(&profile, Some(SecretValue::new("test-secret")))
            .expect("Anthropic provider");
        assert_eq!(provider.id(), "anthropic");

        let mut elsewhere = profile.clone();
        elsewhere.endpoint = "https://example.test/v1/".into();
        assert!(matches!(
            preset
                .build_provider(&elsewhere, Some(SecretValue::new("test-secret")))
                .err(),
            Some(ProviderError::UnsafeHostedEndpoint { .. })
        ));

        let registry = ProviderRegistry::default();
        assert!(matches!(
            registry.provider_for_profile(&profile).err(),
            Some(ProviderError::CredentialsRequired { .. })
        ));
        registry
            .set_credential("anthropic", SecretValue::new("test-secret"))
            .expect("credential");
        assert!(registry.provider_for_profile(&profile).is_ok());
        let resolution = registry
            .resolve_capabilities(&profile)
            .expect("capabilities");
        assert!(resolution.supports_coding());
        assert_eq!(
            resolution.identity.adapter_representation,
            "anthropic.messages.tools.v1"
        );
    }

    #[test]
    fn azure_openai_sends_its_key_only_to_azure_resource_endpoints() {
        assert!(provider_profile_from_preset("azure-openai", None, None).is_err());
        let preset = ProviderPreset::parse("azure-openai").expect("Azure preset");
        let key = || Some(SecretValue::new("test-secret"));
        for endpoint in [
            "https://contoso.openai.azure.com/openai/v1/",
            "https://contoso-east.services.ai.azure.com/openai/v1/",
            "https://contoso.cognitiveservices.azure.com/openai/v1",
        ] {
            let profile = provider_profile_from_preset("azure-openai", Some(endpoint), None)
                .expect("Azure profile");
            assert!(preset.build_provider(&profile, key()).is_ok(), "{endpoint}");
            assert!(matches!(
                preset.build_provider(&profile, None).err(),
                Some(ProviderError::CredentialsRequired { .. })
            ));
        }
        for endpoint in [
            "http://contoso.openai.azure.com/openai/v1/",
            "https://contoso.openai.azure.com:8443/openai/v1/",
            "https://openai.azure.com/openai/v1/",
            "https://contoso.openai.azure.com.example.test/openai/v1/",
            "https://evil.test/openai/v1/",
            "https://contoso.openai.azure.com/openai/deployments/gpt/",
        ] {
            let profile = provider_profile_from_preset("azure-openai", Some(endpoint), None)
                .expect("Azure profile");
            assert!(
                matches!(
                    preset.build_provider(&profile, key()).err(),
                    Some(ProviderError::UnsafeHostedEndpoint { .. })
                ),
                "{endpoint}"
            );
        }
    }

    #[test]
    fn new_presets_are_supported_but_stay_untested() {
        assert_eq!(
            TESTED_PROVIDER_IDS,
            ["deepseek", "opencode-go", "openrouter"]
        );
        for (id, endpoint, variable) in [
            (
                "anthropic",
                Some("https://api.anthropic.com/v1/"),
                Some("ANTHROPIC_API_KEY"),
            ),
            ("azure-openai", None, Some("AZURE_OPENAI_API_KEY")),
            (
                "google-gemini",
                Some("https://generativelanguage.googleapis.com/v1beta/openai/"),
                Some("GEMINI_API_KEY"),
            ),
            ("ollama", Some("http://127.0.0.1:11434/v1/"), None),
            ("lm-studio", Some("http://127.0.0.1:1234/v1/"), None),
            (
                "nebius",
                Some("https://api.tokenfactory.nebius.com/v1/"),
                Some("NEBIUS_API_KEY"),
            ),
            (
                "hyperbolic",
                Some("https://api.hyperbolic.xyz/v1/"),
                Some("HYPERBOLIC_API_KEY"),
            ),
            (
                "siliconflow",
                Some("https://api.siliconflow.com/v1/"),
                Some("SILICONFLOW_API_KEY"),
            ),
            (
                "featherless",
                Some("https://api.featherless.ai/v1/"),
                Some("FEATHERLESS_API_KEY"),
            ),
        ] {
            let preset = provider_preset(id).expect(id);
            assert!(preset.supported, "{id}");
            assert!(!provider_tested(id), "{id}");
            assert_eq!(preset.default_endpoint, endpoint, "{id}");
            assert_eq!(preset.api_key_env, variable, "{id}");
            assert_eq!(
                preset.credential_profile_id.is_some(),
                variable.is_some(),
                "{id}"
            );
            if let Some(variable) = variable {
                assert!(provider_credential_environment().contains(&(id, variable)));
            }
        }
    }

    #[test]
    fn llama_cpp_profile_is_local_and_does_not_create_an_http_provider() {
        let profile = ProviderPreset::LlamaCpp
            .profile(None, None)
            .expect("llama.cpp profile");
        assert_eq!(profile.id, "llama-cpp");
        assert_eq!(profile.kind, ProviderKind::LocalLlamaCpp);
        assert_eq!(profile.endpoint, "local://llama-cpp/");

        let provider = LocalLlamaCppProvider::unconfigured(&profile.model);
        let status = provider.status();
        assert_eq!(status.profile_id, "llama-cpp");
        assert_eq!(status.kind, ProviderKind::LocalLlamaCpp);
        assert_eq!(status.endpoint, "local://llama-cpp/");
        assert!(!status.connected);
        assert!(!format!("{:?}", provider).contains("127.0.0.1"));
    }

    #[tokio::test]
    async fn unconfigured_llama_cpp_catalog_is_explicitly_unavailable() {
        let provider = LocalLlamaCppProvider::unconfigured("Qwen3.5-0.8B-Q8_0.gguf");
        assert!(matches!(
            provider.list_models().await,
            Err(ProviderError::ProviderNotConfigured { provider_id })
                if provider_id == "llama-cpp"
        ));
    }

    #[cfg(test)]
    mod openrouter_tests {
        use super::*;
        use argentum_domain::ThinkingMode::{High, Low, Medium};

        // Local fixture shaped like OpenRouter's `GET /api/v1/models`. Prices are
        // decimal strings in USD per token. No real response and no key is used.
        const LIST: &str = r#"{"data":[
            {"id":"vendor/free-model:free","name":"Vendor: Free Model (free)",
             "context_length":65536,
             "pricing":{"prompt":"0","completion":"0","request":"0","image":"0"},
             "architecture":{"input_modalities":["text"]},
             "top_provider":{"context_length":32768},
             "supported_parameters":["tools","reasoning","include_reasoning","temperature"]},
            {"id":"vendor/suffix-only:free","name":"Suffix Only",
             "pricing":{"prompt":"0.000001","completion":"0.000002"},
             "supported_parameters":["tools"]},
            {"id":"vendor/zero-no-suffix","name":"Zero Price",
             "pricing":{"prompt":"0.0","completion":"0.000"},
             "supported_parameters":["temperature","max_tokens"]},
            {"id":"vendor/no-pricing","name":"No Pricing"},
            {"id":"openrouter/auto","name":"Auto Router",
             "pricing":{"prompt":"-1","completion":"-1"}},
            {"id":"vendor/half-priced","name":"Half",
             "pricing":{"prompt":"0"}},
            {"id":"vendor/bad-price","name":"Bad",
             "pricing":{"prompt":"free","completion":"0"}},
            {"id":"vendor/efforts","name":"Efforts",
             "supported_parameters":["tools","reasoning"],
             "supported_efforts":["none","low","high"]},
            {"id":"vendor/odd-params","name":"Odd","supported_parameters":"tools"}
        ]}"#;

        fn listed() -> Vec<ProviderModel> {
            parse_models_response(LIST.as_bytes()).expect("fixture list")
        }

        fn model<'a>(models: &'a [ProviderModel], id: &str) -> &'a ProviderModel {
            models.iter().find(|model| model.id == id).expect(id)
        }

        #[test]
        fn free_is_decided_by_price_and_not_by_the_id_suffix() {
            let models = listed();
            assert_eq!(model(&models, "vendor/free-model:free").free, Some(true));
            // A `:free` id with a non-zero price is not free.
            assert_eq!(model(&models, "vendor/suffix-only:free").free, Some(false));
            // Zero prices make a model free whatever its id says.
            assert_eq!(model(&models, "vendor/zero-no-suffix").free, Some(true));
            // Missing, negative, partial or malformed prices are unknown, not free.
            for id in [
                "vendor/no-pricing",
                "openrouter/auto",
                "vendor/half-priced",
                "vendor/bad-price",
            ] {
                assert_eq!(model(&models, id).free, None, "{id}");
            }
        }

        #[test]
        fn tool_support_comes_from_supported_parameters() {
            let models = listed();
            assert_eq!(
                model(&models, "vendor/free-model:free").supports_tools,
                Some(true)
            );
            assert_eq!(
                model(&models, "vendor/zero-no-suffix").supports_tools,
                Some(false)
            );
            // No list, or a malformed one, says nothing.
            assert_eq!(model(&models, "vendor/no-pricing").supports_tools, None);
            assert_eq!(model(&models, "vendor/odd-params").supports_tools, None);
        }

        #[test]
        fn reasoning_levels_come_from_the_list_and_are_not_guessed() {
            let models = listed();
            assert_eq!(
                model(&models, "vendor/free-model:free").thinking_levels,
                [Low, Medium, High]
            );
            // Levels the model itself names win, and `none` is not a level.
            assert_eq!(
                model(&models, "vendor/efforts").thinking_levels,
                [Low, High]
            );
            for id in [
                "vendor/suffix-only:free",
                "vendor/zero-no-suffix",
                "vendor/no-pricing",
            ] {
                assert!(model(&models, id).thinking_levels.is_empty(), "{id}");
            }
        }

        #[test]
        fn the_rest_of_the_openrouter_list_is_still_read() {
            let models = listed();
            let free = model(&models, "vendor/free-model:free");
            // `top_provider.context_length` is read before `context_length`.
            assert_eq!(free.context_window_tokens, Some(32_768));
            assert_eq!(
                free.inputs.as_deref(),
                Some(&[argentum_domain::model_inputs::ModelInput::Text][..])
            );
            assert_eq!(free.label, "Vendor: Free Model (free)");
        }

        #[test]
        fn only_the_openrouter_route_offers_the_levels_its_list_reports() {
            let models = listed();
            let free = model(&models, "vendor/free-model:free");
            let route = Url::parse("https://openrouter.ai/api/v1/").unwrap();
            assert_eq!(
                sendable_thinking_levels(Some(&route), route.as_str(), free),
                [Low, Medium, High]
            );
            // A plain OpenAI-compatible route does not read OpenRouter's list, and
            // a model with no reported levels there has unknown support.
            let other = Url::parse("https://example.test/v1/").unwrap();
            assert_eq!(
                sendable_thinking_levels(Some(&other), other.as_str(), free),
                [Low, Medium, High]
            );
            assert!(sendable_thinking_levels(None, "", free).is_empty());
        }

        #[test]
        fn openrouter_routes_are_matched_exactly() {
            for good in [
                "https://openrouter.ai/api/v1/",
                "https://openrouter.ai/api/v1",
            ] {
                assert!(is_openrouter_route(&Url::parse(good).unwrap()), "{good}");
            }
            for bad in [
                "http://openrouter.ai/api/v1/",
                "https://openrouter.ai.example.test/api/v1/",
                "https://example.test/openrouter.ai/api/v1/",
                "https://openrouter.ai:8443/api/v1/",
                "https://openrouter.ai/other/v1/",
                "https://api.openai.com/v1/",
                "http://127.0.0.1:1234/v1/",
            ] {
                assert!(!is_openrouter_route(&Url::parse(bad).unwrap()), "{bad}");
            }
        }

        #[test]
        fn attribution_headers_name_the_app_and_nothing_else() {
            let headers = openrouter_attribution_headers();
            assert_eq!(headers.len(), 2);
            assert_eq!(headers["x-title"], "Argentum");
            assert_eq!(headers["http-referer"], "https://ag064.eu/argentum");
        }

        #[tokio::test]
        async fn other_hosts_never_receive_the_attribution_headers() {
            let server = spawn_mock_server(
                json_response("200 OK", r#"{"data":[{"id":"local/m"}]}"#),
                Duration::ZERO,
            );
            let provider = super::test_provider(&server.endpoint, None);
            provider.list_models().await.expect("list");
            let request = server.finish().to_ascii_lowercase();
            assert!(request.starts_with("get /v1/models"));
            assert!(!request.contains("x-title"), "{request}");
            assert!(!request.contains("http-referer"), "{request}");
        }

        #[test]
        fn reasoning_is_sent_only_on_openrouter_and_never_for_off() {
            use argentum_domain::ThinkingMode::{Max, Off};
            assert_eq!(openrouter_reasoning_for(Some(Off)), None);
            assert_eq!(openrouter_reasoning_for(Some(Low)).unwrap().effort, "low");
            assert_eq!(
                openrouter_reasoning_for(Some(Medium)).unwrap().effort,
                "medium"
            );
            assert_eq!(openrouter_reasoning_for(Some(High)).unwrap().effort, "high");
            assert_eq!(openrouter_reasoning_for(Some(Max)).unwrap().effort, "max");
            // A request that asks for no thinking says so.
            assert_eq!(openrouter_reasoning_for(None).unwrap().effort, "none");
            let other = Url::parse("https://api.openai.com/v1/").unwrap();
            assert_eq!(openrouter_reasoning(&other, "gpt-5.6", true), None);
            let route = Url::parse("https://openrouter.ai/api/v1/").unwrap();
            assert_eq!(
                openrouter_reasoning(&route, "vendor/unlisted-effort-test", true)
                    .unwrap()
                    .effort,
                "none"
            );
        }

        #[test]
        fn openrouter_list_decides_which_models_get_the_reasoning_field() {
            let _lock = super::THINKING_MODE_TEST_LOCK.blocking_lock();
            set_thinking_mode(argentum_domain::ThinkingMode::High);
            let route = Url::parse("https://openrouter.ai/api/v1/").unwrap();
            let body = br#"{"data":[
                {"id":"vendor/listed-plain-effort-test","supported_parameters":["tools","temperature"]},
                {"id":"vendor/listed-thinker-effort-test","supported_parameters":["tools","reasoning"]},
                {"id":"vendor/unlisted-effort-test"}
            ]}"#;
            let models = parse_models_response(body).unwrap();
            let level = |id: &str| {
                models
                    .iter()
                    .find(|model| model.id == id)
                    .unwrap()
                    .thinking_levels
                    .clone()
            };
            assert!(level("vendor/listed-plain-effort-test").is_empty());
            assert!(!level("vendor/listed-thinker-effort-test").is_empty());
            record_listed_reasoning(&route, body);
            // The list says a model without `reasoning` does not reason: no field.
            assert_eq!(
                openrouter_reasoning(&route, "vendor/listed-plain-effort-test", false),
                None
            );
            // A model the list reports reasoning for keeps the field, and a model
            // the list does not describe is not refused.
            assert!(
                openrouter_reasoning(&route, "vendor/listed-thinker-effort-test", false).is_some()
            );
            assert!(openrouter_reasoning(&route, "vendor/unlisted-effort-test", false).is_some());
            // Only OpenRouter's own list is read, so another route is not refused.
            let other = Url::parse("https://other.example/api/v1/").unwrap();
            assert!(!reasoning_is_refused(
                &other,
                "vendor/listed-plain-effort-test"
            ));
            set_thinking_mode(argentum_domain::ThinkingMode::Off);
        }

        #[test]
        fn openrouter_reasoning_field_has_the_documented_shape() {
            let mut body = serde_json::to_value(
                build_chat_request_inner(super::tool_catalog_request(1), false, false, false)
                    .unwrap(),
            )
            .unwrap();
            assert!(body.get("reasoning").is_none());
            body["reasoning"] = serde_json::to_value(openrouter_reasoning_for(Some(
                argentum_domain::ThinkingMode::High,
            )))
            .unwrap();
            assert_eq!(body["reasoning"], serde_json::json!({"effort":"high"}));
        }

        #[test]
        fn openrouter_is_a_tested_provider_and_others_are_not() {
            assert!(provider_tested("openrouter"));
            assert!(provider_preset("openrouter").is_some_and(|preset| preset.supported));
            assert!(!provider_tested("groq"));
            assert!(!provider_tested("opencode-zen"));
        }
    }
}
