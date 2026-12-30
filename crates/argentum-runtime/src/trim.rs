// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The first, free step of compaction: shorten old tool output.
//!
//! When a request is close to the context window, or close to its byte or
//! message bound, the output of tool calls from earlier turns is cut to its
//! first lines before anything else happens. This needs no model call and
//! changes nothing that is stored: the full output stays in the session's
//! records, and the agent can run the tool again for its current content. The
//! newest exchanges are kept whole, and so is the short output of any
//! exchange. A request that is still too full goes to the model summary.

use argentum_domain::context_budget::RequestAccounting;
use argentum_providers::{ModelRequest, ModelToolExchange};
use serde_json::json;

/// Share of a request byte or message bound, in percent, at which old tool
/// output is shortened and compaction starts, before the bound is reached.
pub(super) const BOUND_NEAR_PERCENT: u64 = 85;
/// Earlier exchanges, newest first, whose output is kept whole.
pub(super) const KEEP_WHOLE_EXCHANGES: usize = 2;
/// Output longer than this is shortened.
pub(super) const TRIM_ABOVE_BYTES: usize = 1_024;
/// How much of a shortened output is kept, at most.
pub(super) const KEPT_HEAD_BYTES: usize = 512;

/// True when the request fills at least the percentage of the window at which
/// the owner wants sessions compacted.
pub(super) fn near_full(accounting: &RequestAccounting, percent: u8) -> bool {
    accounting.usable_context > 0 && accounting.window_percent() >= u64::from(percent)
}

/// True when the request bytes or the message count are at least
/// [`BOUND_NEAR_PERCENT`] of their bounds. Token accounting cannot see these
/// bounds, so a long tool-heavy session would otherwise hit them first.
pub(super) fn near_byte_or_message_bound(
    request_bytes: usize,
    byte_bound: usize,
    messages: usize,
    message_bound: usize,
) -> bool {
    (request_bytes as u64).saturating_mul(100)
        >= (byte_bound as u64).saturating_mul(BOUND_NEAR_PERCENT)
        || (messages as u64).saturating_mul(100)
            >= (message_bound as u64).saturating_mul(BOUND_NEAR_PERCENT)
}

/// The request with old tool output shortened, or `None` when nothing in it
/// is old and long enough to shorten. Only earlier turns are shortened here;
/// [`shorten_own_exchanges`] looks after the run in progress.
pub(super) fn trim_old_tool_output(request: &ModelRequest) -> Option<(ModelRequest, usize)> {
    let mut trimmed = request.clone();
    let exchange_positions = trimmed
        .history
        .iter()
        .enumerate()
        .filter(|(_, message)| message.tool_exchange.is_some())
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let old = exchange_positions
        .len()
        .saturating_sub(KEEP_WHOLE_EXCHANGES);
    let mut shortened = 0;
    for index in exchange_positions.into_iter().take(old) {
        let Some(exchange) = trimmed.history[index].tool_exchange.as_mut() else {
            continue;
        };
        shortened += shorten_results(exchange);
    }
    (shortened > 0).then_some((trimmed, shortened))
}

/// Keeps a long run going. When the tool calls of the run in progress take
/// more than `allowed` bytes, the oldest are shortened, and then left out, until
/// they take half of it, so this does not happen again on every request. The newest
/// `keep_whole`, which the model has not answered yet, are never touched.
pub(super) fn shorten_own_exchanges<'a>(
    exchanges: impl Iterator<Item = &'a mut ModelToolExchange>,
    keep_whole: usize,
    allowed: usize,
) -> usize {
    let mut exchanges = exchanges.collect::<Vec<_>>();
    let mut bytes = exchanges
        .iter()
        .map(|exchange| super::working_context::exchange_bytes(exchange))
        .sum::<usize>();
    if bytes <= allowed {
        return 0;
    }
    let old = exchanges
        .len()
        .saturating_sub(keep_whole.max(KEEP_WHOLE_EXCHANGES));
    let mut shortened = 0;
    for step in [shorten_results, shorten_arguments, leave_out_results] {
        for exchange in exchanges.iter_mut().take(old) {
            if bytes <= allowed / 2 {
                return shortened;
            }
            let before = super::working_context::exchange_bytes(exchange);
            shortened += step(exchange);
            bytes -= before - super::working_context::exchange_bytes(exchange).min(before);
        }
    }
    shortened
}

/// Long text the model sent in old calls, such as whole files it wrote. The
/// arguments stay one valid object with the same fields. A provider that signs
/// its calls gets them back unchanged.
fn shorten_arguments(exchange: &mut ModelToolExchange) -> usize {
    if exchange.assistant_continuation.is_some()
        || exchange.chatgpt_continuation.is_some()
        || exchange.claude_continuation.is_some()
    {
        return 0;
    }
    let mut shortened = 0;
    for call in &mut exchange.calls {
        if call.arguments.len() <= TRIM_ABOVE_BYTES {
            continue;
        }
        let Ok(mut arguments) = serde_json::from_str::<serde_json::Value>(&call.arguments) else {
            continue;
        };
        if shorten_strings(&mut arguments) {
            call.arguments = arguments.to_string();
            shortened += 1;
        }
    }
    shortened
}

fn shorten_strings(value: &mut serde_json::Value) -> bool {
    match value {
        serde_json::Value::String(text) if text.len() > TRIM_ABOVE_BYTES => {
            let mut end = KEPT_HEAD_BYTES;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            *text = format!(
                "{}\n[{} more bytes, sent in this earlier call and left out here]",
                &text[..end],
                text.len() - end
            );
            true
        }
        serde_json::Value::Array(items) => items
            .iter_mut()
            .fold(false, |any, item| shorten_strings(item) | any),
        serde_json::Value::Object(fields) => fields
            .values_mut()
            .fold(false, |any, item| shorten_strings(item) | any),
        _ => false,
    }
}

fn shorten_results(exchange: &mut ModelToolExchange) -> usize {
    let mut shortened = 0;
    for result in &mut exchange.results {
        if result.content.len() > TRIM_ABOVE_BYTES {
            result.content = shortened_output(&result.content);
            shortened += 1;
        }
    }
    shortened
}

/// The last step for a very long run: only the call itself stays.
fn leave_out_results(exchange: &mut ModelToolExchange) -> usize {
    const STUB: &str = r#"{"historical_placeholder":true,"notice":"Old tool output, left out. Run the tool again if you need it."}"#;
    let mut left_out = 0;
    for result in &mut exchange.results {
        if result.content.len() > STUB.len() {
            result.content = STUB.into();
            left_out += 1;
        }
    }
    left_out
}

/// A placeholder that keeps the start of the output and says what happened.
fn shortened_output(content: &str) -> String {
    let mut end = KEPT_HEAD_BYTES.min(content.len());
    while !content.is_char_boundary(end) {
        end -= 1;
    }
    json!({
        "historical_placeholder": true,
        "shortened": true,
        "original_bytes": content.len(),
        "head": &content[..end],
        "notice": "Earlier tool output, shortened to keep the context small. It is not new output, and nothing ran again. Run the tool again if you need its current content."
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_providers::{
        ModelMessage, ModelMessageRole, ModelToolCall, ModelToolExchange, ModelToolResult,
    };

    fn exchange(output: &str) -> ModelMessage {
        ModelMessage {
            role: ModelMessageRole::Assistant,
            content: String::new(),
            tool_exchange: Some(ModelToolExchange {
                chatgpt_continuation: None,
                claude_continuation: None,
                assistant_continuation: None,
                assistant_content: String::new(),
                assistant_reasoning: String::new(),
                calls: vec![ModelToolCall {
                    id: "call".into(),
                    name: "read_text".into(),
                    arguments: "{}".into(),
                }],
                results: vec![ModelToolResult {
                    images: Default::default(),
                    call_id: "call".into(),
                    content: output.into(),
                }],
            }),
        }
    }

    fn request(history: Vec<ModelMessage>) -> ModelRequest {
        ModelRequest {
            prompt_images: Vec::new(),
            disable_thinking: false,
            require_tool_call: false,
            continuation_scope: None,
            output_limit: 1_000,
            model: "model".into(),
            system: None,
            history,
            prompt: "now".into(),
            tools: Vec::new(),
            tool_exchanges: Vec::new(),
        }
    }

    #[test]
    fn only_old_long_output_is_shortened() {
        let long = "é".repeat(2_000);
        let original = request(vec![
            exchange(&long),
            exchange("short"),
            exchange(&long),
            exchange(&long),
        ]);
        let (trimmed, count) = trim_old_tool_output(&original).expect("something to trim");
        assert_eq!(
            count, 1,
            "the two newest exchanges stay whole, short output too"
        );
        let output = |index: usize| {
            trimmed.history[index]
                .tool_exchange
                .as_ref()
                .unwrap()
                .results[0]
                .content
                .clone()
        };
        let first: serde_json::Value = serde_json::from_str(&output(0)).unwrap();
        assert_eq!(first["shortened"], true);
        assert_eq!(first["original_bytes"], long.len());
        assert!(first["head"].as_str().unwrap().len() <= KEPT_HEAD_BYTES);
        assert_eq!(output(1), "short");
        assert_eq!(output(2), long);
        assert_eq!(output(3), long);
        assert_eq!(trimmed.prompt, original.prompt);
        assert!(trim_old_tool_output(&request(vec![exchange(&long)])).is_none());
    }

    #[test]
    fn trimming_starts_before_the_window_is_full() {
        let mut accounting = RequestAccounting {
            method: "estimated".into(),
            capacity_source: "owner".into(),
            budget_revision: uuid::Uuid::nil(),
            profile_id: "p".into(),
            model: "m".into(),
            provider_endpoint: "https://example.test/".into(),
            provider_kind: argentum_domain::ProviderKind::OpenAiCompatible,
            accounted_input: 0,
            serialized_message_bytes: 0,
            message_components: Default::default(),
            serialized_catalog_bytes: 0,
            serialized_envelope_bytes: 0,
            output_reserve: 0,
            uncertainty_allowance: 0,
            usable_context: 1_000,
            separate_input_limit: None,
            maximum_output: 0,
            bundled_model_context_limit: None,
            profile_catalog_context_limit: None,
            profile_catalog_source: None,
            fits: true,
        };
        accounting.accounted_input = 799;
        assert!(!near_full(&accounting, 80));
        accounting.accounted_input = 800;
        assert!(near_full(&accounting, 80));
        assert!(!near_full(&accounting, 81));
        // A count from bytes alone is known to be too high.
        accounting.method = "estimated_utf8_wire_content_v3".into();
        assert!(!near_full(&accounting, 57));
        assert!(near_full(&accounting, 56));
        accounting.usable_context = 0;
        assert!(!near_full(&accounting, 80));
    }

    #[test]
    fn a_long_run_shortens_its_oldest_calls_and_keeps_unseen_ones() {
        let long = "x".repeat(20_000);
        let mut run = (0..10)
            .map(|_| exchange(&long).tool_exchange.expect("exchange"))
            .collect::<Vec<_>>();
        assert_eq!(shorten_own_exchanges(run.iter_mut(), 3, 1_000_000), 0);
        let count = shorten_own_exchanges(run.iter_mut(), 3, 150_000);
        assert!((5..=7).contains(&count), "{count}");
        assert!(run[0].results[0].content.contains("shortened"));
        assert!(run[7..].iter().all(|call| call.results[0].content == long));
        // The next request is under the limit, so nothing changes again.
        assert_eq!(shorten_own_exchanges(run.iter_mut(), 3, 150_000), 0);

        let mut writes = (0..4)
            .map(|_| {
                let mut call = exchange("ok").tool_exchange.expect("exchange");
                call.calls[0].arguments = json!({"path": "a.txt", "content": long}).to_string();
                call
            })
            .collect::<Vec<_>>();
        assert!(shorten_own_exchanges(writes.iter_mut(), 1, 50_000) >= 2);
        let first: serde_json::Value =
            serde_json::from_str(&writes[0].calls[0].arguments).expect("still an object");
        assert_eq!(first["path"], "a.txt");
        assert!(first["content"].as_str().unwrap().len() < 1_024);
        assert!(writes[3].calls[0].arguments.contains(&long));
    }

    #[test]
    fn byte_and_message_bounds_start_compaction_at_eighty_five_percent() {
        // 85 percent of 524,288 bytes is 445,644.8 bytes.
        assert!(!near_byte_or_message_bound(445_644, 524_288, 0, 128));
        assert!(near_byte_or_message_bound(445_645, 524_288, 0, 128));
        assert!(!near_byte_or_message_bound(0, 524_288, 108, 128));
        assert!(near_byte_or_message_bound(0, 524_288, 109, 128));
    }
}
