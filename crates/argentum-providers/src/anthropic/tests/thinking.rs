// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the Claude models are asked for, and which of their signed blocks go back.

use super::*;
use argentum_domain::ThinkingMode::{self, High, Low, Max, Medium, Off};

fn asked(model: &str, mode: ThinkingMode) -> serde_json::Value {
    let mut request = empty_model_request();
    request.model = model.into();
    request.output_limit = 32_768;
    body(request, Some(uuid::Uuid::nil()), mode)
}

fn body(
    request: ModelRequest,
    keeper: Option<uuid::Uuid>,
    mode: ThinkingMode,
) -> serde_json::Value {
    serde_json::to_value(build_at(request, keeper, mode).expect("request")).expect("json")
}

#[test]
fn every_model_is_asked_in_the_way_it_takes() {
    let binding = serde_json::json!({"prefix_mismatch_behavior": "drop_block"});
    for model in ["claude-opus-4-6", "claude-sonnet-5", "claude-opus-5-6"] {
        for (mode, effort) in [
            (Low, "low"),
            (Medium, "medium"),
            (High, "high"),
            (Max, "max"),
        ] {
            let body = asked(model, mode);
            assert_eq!(body["thinking"]["type"], "adaptive", "{model}");
            assert_eq!(body["thinking"]["display"], "summarized");
            assert_eq!(body["thinking"]["block_binding"], binding);
            assert!(body["thinking"].get("budget_tokens").is_none());
            assert_eq!(body["output_config"]["effort"], effort);
        }
    }
    for (mode, budget) in [(Low, 2_048), (Medium, 8_192), (High, 16_384), (Max, 16_384)] {
        let body = asked("claude-haiku-4-5", mode);
        assert_eq!(body["thinking"]["type"], "enabled");
        assert_eq!(body["thinking"]["budget_tokens"], budget);
        assert!(body["thinking"].get("block_binding").is_none());
        assert!(body.get("output_config").is_none());
    }
}

#[test]
fn off_is_said_in_the_way_each_model_takes_it() {
    for model in ["claude-haiku-4-5", "claude-opus-4-8", "another-model"] {
        let body = asked(model, Off);
        assert!(body.get("thinking").is_none(), "{model}");
        assert!(body.get("output_config").is_none(), "{model}");
    }
    let stops = asked("claude-haiku-5-5", Off);
    assert_eq!(stops["thinking"], serde_json::json!({"type": "disabled"}));
    assert!(stops.get("output_config").is_none());
    // These refuse to be turned off, so they get the least.
    for model in ["claude-opus-5-6", "claude-fable-5", "claude-sonnet-9"] {
        let body = asked(model, Off);
        assert_eq!(body["thinking"]["type"], "adaptive", "{model}");
        assert_eq!(body["output_config"]["effort"], "low", "{model}");
    }
    // Host work turns thinking off whatever the owner chose.
    let mut request = empty_model_request();
    request.model = "claude-haiku-5-5".into();
    request.disable_thinking = true;
    assert_eq!(body(request, None, Max)["thinking"]["type"], "disabled");
}

#[test]
fn a_model_that_is_not_known_gets_no_new_fields() {
    let body = asked("another-model", High);
    assert!(body.get("thinking").is_none());
    assert!(body.get("output_config").is_none());
}

#[test]
fn a_budget_leaves_room_for_the_answer() {
    let mut request = empty_model_request();
    request.model = "claude-haiku-4-5".into();
    request.output_limit = 4_096;
    let small = body(request.clone(), None, Max);
    assert_eq!(small["thinking"]["budget_tokens"], 2_048);
    request.output_limit = 2_000;
    assert!(body(request, None, Max).get("thinking").is_none());
}

#[test]
fn a_thinking_model_is_not_told_that_it_must_call_a_tool() {
    let mut request = empty_model_request();
    request.model = "claude-opus-4-8".into();
    request.tools = vec![tool("read_text")];
    request.require_tool_call = true;
    assert!(body(request.clone(), None, High)
        .get("tool_choice")
        .is_none());
    assert_eq!(body(request, None, Off)["tool_choice"]["type"], "any");
}

fn thought(signature: &str) -> KeptBlock {
    KeptBlock::Thinking {
        thinking: "Look first.".into(),
        signature: signature.into(),
    }
}

/// An exchange as `provider` got it: thinking, a sentence, hidden thinking, the call.
fn kept_exchange(provider: uuid::Uuid, model: &str, id: &str) -> ModelToolExchange {
    let mut exchange = exchange(id, "README.md", "text");
    exchange.assistant_content = "Reading it.".into();
    let blocks = vec![
        thought("sig-1"),
        KeptBlock::Text("Reading it.".into()),
        KeptBlock::Redacted {
            data: "hidden".into(),
        },
        KeptBlock::Call(id.into()),
    ];
    exchange.claude_continuation =
        ClaudeAssistantState::new(provider, model, blocks, &exchange.calls).map(Box::new);
    assert!(exchange.claude_continuation.is_some());
    exchange
}

fn kinds(message: &serde_json::Value) -> Vec<&str> {
    message["content"]
        .as_array()
        .expect("blocks")
        .iter()
        .map(|block| block["type"].as_str().expect("type"))
        .collect()
}

#[test]
fn signed_blocks_go_back_unchanged_and_in_their_order() {
    let provider = uuid::Uuid::new_v4();
    let model = "claude-opus-5-6";
    let mut request = empty_model_request();
    request.model = model.into();
    request.tool_exchanges = vec![kept_exchange(provider, model, "toolu_a")];
    let body = body(request, Some(provider), High);
    let assistant = &body["messages"][1];
    assert_eq!(
        kinds(assistant),
        ["thinking", "text", "redacted_thinking", "tool_use"]
    );
    assert_eq!(
        assistant["content"][0],
        serde_json::json!({"type": "thinking", "thinking": "Look first.", "signature": "sig-1"})
    );
    assert_eq!(
        assistant["content"][2],
        serde_json::json!({"type": "redacted_thinking", "data": "hidden"})
    );
    // The API refuses a cache mark on a thinking block.
    assert!(assistant["content"][3].get("cache_control").is_some());
}

#[test]
fn blocks_stay_behind_when_they_do_not_belong() {
    let provider = uuid::Uuid::new_v4();
    let model = "claude-opus-5-6";
    let request = |exchange: ModelToolExchange| {
        let mut request = empty_model_request();
        request.model = model.into();
        request.tool_exchanges = vec![exchange];
        request
    };
    let own = || kept_exchange(provider, model, "toolu_a");
    let plain = ["text", "tool_use"];
    let sent = |request, keeper, mode| {
        let body = body(request, keeper, mode);
        kinds(&body["messages"][1]).join(" ")
    };
    // Another account, another model, and an endpoint that does not take blocks.
    let other = Some(uuid::Uuid::new_v4());
    assert_eq!(sent(request(own()), other, High), plain.join(" "));
    let before = kept_exchange(provider, "claude-opus-5-5", "toolu_a");
    assert_eq!(sent(request(before), Some(provider), High), plain.join(" "));
    assert_eq!(sent(request(own()), None, High), plain.join(" "));
    // The call or the text is no longer what the model wrote.
    let mut shorter = own();
    shorter.calls[0].arguments = "{}".into();
    assert_eq!(
        sent(request(shorter), Some(provider), High),
        plain.join(" ")
    );
    let mut reworded = own();
    reworded.assistant_content = "Read.".into();
    assert_eq!(
        sent(request(reworded), Some(provider), High),
        plain.join(" ")
    );
}

#[test]
fn a_model_with_a_budget_does_not_start_to_think_in_the_middle() {
    let provider = uuid::Uuid::new_v4();
    let model = "claude-haiku-4-5";
    let mut request = empty_model_request();
    request.model = model.into();
    request.output_limit = 32_768;
    request.tool_exchanges = vec![exchange("toolu_a", "a", "b")];
    let without = body(request.clone(), Some(provider), High);
    assert!(without.get("thinking").is_none());
    request.tool_exchanges = vec![
        kept_exchange(provider, model, "toolu_a"),
        exchange("toolu_b", "a", "b"),
    ];
    let goes_on = body(request.clone(), Some(provider), High);
    assert_eq!(goes_on["thinking"]["type"], "enabled");
    assert_eq!(kinds(&goes_on["messages"][1])[0], "thinking");
    // Once the owner turns thinking off, its blocks stay out too.
    let off = body(request, Some(provider), Off);
    assert_eq!(kinds(&off["messages"][1]), ["text", "tool_use"]);
}

#[test]
fn only_a_reply_with_signed_thinking_and_calls_is_kept() {
    let provider = uuid::Uuid::new_v4();
    let calls = exchange("toolu_a", "a", "b").calls;
    let call = || KeptBlock::Call("toolu_a".into());
    let new = |blocks, calls: &[ModelToolCall]| {
        ClaudeAssistantState::new(provider, "claude-opus-5-6", blocks, calls)
    };
    assert!(new(vec![thought("sig"), call()], &calls).is_some());
    assert!(new(vec![call()], &calls).is_none());
    assert!(new(vec![thought("sig")], &[]).is_none());
    assert!(new(vec![thought(""), call()], &calls).is_none());
    let huge = "s".repeat(2 * 1024 * 1024);
    assert!(new(vec![thought(&huge), call()], &calls).is_none());
    // An empty summary with a signature is a whole block.
    let quiet = KeptBlock::Thinking {
        thinking: String::new(),
        signature: "sig".into(),
    };
    let state = new(vec![quiet, call()], &calls).expect("kept");
    assert_eq!(state.retained_bytes(), 3);
    let shown = format!("{:?}", new(vec![thought("secret-sig"), call()], &calls));
    assert!(!shown.contains("secret-sig") && !shown.contains("Look first"));
}

fn thinking_reply() -> Vec<serde_json::Value> {
    let delta = |delta: serde_json::Value| serde_json::json!({"type": "content_block_delta", "index": 0, "delta": delta});
    vec![
        message_start(),
        serde_json::json!({"type": "content_block_start", "index": 0,
            "content_block": {"type": "thinking", "thinking": "", "signature": ""}}),
        // The newest models keep the connection open like this while they think.
        delta(serde_json::json!({"type": "thinking_delta", "thinking": ""})),
        delta(serde_json::json!({"type": "thinking_delta", "thinking": "Look first."})),
        delta(serde_json::json!({"type": "signature_delta", "signature": "sig-1"})),
        block_stop(0),
        serde_json::json!({"type": "content_block_start", "index": 1,
            "content_block": {"type": "redacted_thinking", "data": "hidden"}}),
        block_stop(1),
        text_start(2),
        text_delta(2, "Reading "),
        text_delta(2, "it."),
        block_stop(2),
        tool_start(3, "toolu_a", "read_text"),
        tool_delta(3, "{\"path\": \"README.md\"}"),
        block_stop(3),
        serde_json::json!({"type": "message_delta",
            "delta": {"stop_reason": "tool_use", "stop_sequence": null},
            "usage": {"output_tokens": 90,
                      "output_tokens_details": {"thinking_tokens": 60}}}),
        message_stop(),
    ]
}

#[tokio::test]
async fn a_reply_with_thinking_comes_back_with_the_next_step() {
    let (endpoint, requests, worker) =
        spawn_mock_server_sequence(vec![event_stream_response(&sse(&thinking_reply()))]);
    let mut provider = loopback_provider(&endpoint, "synthetic-test-key");
    provider.keeps_blocks = true;
    let mut request = empty_model_request();
    request.model = "claude-sonnet-5-5".into();
    request.tools = vec![tool("read_text")];
    let (sender, receiver) = mpsc::channel(64);
    provider
        .stream(request.clone(), sender)
        .await
        .expect("stream");
    let events = collect(receiver).await;
    worker.join().expect("mock server");
    let sent = requests.recv().expect("requests").remove(0);
    assert!(sent
        .to_ascii_lowercase()
        .contains("anthropic-beta: thinking-binding-controls-2026-08-01"));

    let mut exchange = exchange("toolu_a", "README.md", "text");
    exchange.assistant_content.clear();
    exchange.calls.clear();
    let mut summary = String::new();
    for event in events {
        match event {
            ProviderEvent::Delta(text) => exchange.assistant_content.push_str(&text),
            ProviderEvent::ReasoningDelta(text) => summary.push_str(&text),
            ProviderEvent::ToolCall(call) => exchange.calls.push(call),
            ProviderEvent::ClaudeContinuation(state) => {
                assert!(exchange.claude_continuation.replace(state).is_none());
            }
            ProviderEvent::Usage(usage) => assert_eq!(usage.reasoning_tokens, Some(60)),
            _ => {}
        }
    }
    assert_eq!(summary, "Look first.");
    request.tool_exchanges = vec![exchange];
    let next = body(request, provider.keeper(), High);
    assert_eq!(
        kinds(&next["messages"][1]),
        ["thinking", "redacted_thinking", "text", "tool_use"]
    );
    assert_eq!(next["messages"][1]["content"][0]["signature"], "sig-1");
    assert_eq!(next["messages"][1]["content"][2]["text"], "Reading it.");
}

#[tokio::test]
async fn other_endpoints_get_the_level_but_no_blocks_and_no_header() {
    let (endpoint, requests, worker) =
        spawn_mock_server_sequence(vec![event_stream_response(&sse(&thinking_reply()))]);
    let provider = loopback_provider(&endpoint, "synthetic-test-key");
    assert!(!provider.keeps_blocks);
    let mut request = empty_model_request();
    request.model = "claude-sonnet-5-5".into();
    let (sender, receiver) = mpsc::channel(64);
    provider.stream(request, sender).await.expect("stream");
    let events = collect(receiver).await;
    worker.join().expect("mock server");
    assert!(!events
        .iter()
        .any(|event| matches!(event, ProviderEvent::ClaudeContinuation(_))));
    let sent = requests.recv().expect("requests").remove(0);
    assert!(!sent.to_ascii_lowercase().contains("anthropic-beta"));
    assert!(sent.contains("\"adaptive\"") && !sent.contains("block_binding"));
}

#[test]
fn only_the_official_endpoint_gets_blocks_back() {
    for (endpoint, keeps) in [
        ("https://api.anthropic.com/v1/", true),
        ("http://api.anthropic.com/v1/", false),
        ("https://api.anthropic.com:8443/v1/", false),
        ("https://api.anthropic.com.example/v1/", false),
        ("https://gateway.example/anthropic/v1/", false),
    ] {
        let provider =
            AnthropicProvider::new(endpoint, "claude-opus-5-6", SecretValue::new("test-key"))
                .expect("provider");
        assert_eq!(provider.keeps_blocks, keeps, "{endpoint}");
    }
}

#[test]
fn a_window_is_built_in_for_the_official_endpoint_only() {
    let mut profile = ProviderProfile {
        id: "anthropic".into(),
        label: "Anthropic".into(),
        kind: ProviderKind::Anthropic,
        endpoint: "https://api.anthropic.com/v1/".into(),
        model: "claude-opus-5-6".into(),
        selected: true,
    };
    assert_eq!(crate::bundled_context_window(&profile), Some(1_000_000));
    profile.endpoint = "https://gateway.example/v1/".into();
    assert_eq!(crate::bundled_context_window(&profile), None);
}

#[test]
fn a_long_signature_fits_in_one_event() {
    let mut events = thinking_reply();
    events[4]["delta"]["signature"] = "s".repeat(600 * 1024).into();
    assert!(run(&events).1.is_ok());
}
