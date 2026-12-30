// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A whole conversation with a Claude model: what it thought goes back with the results of
//! its tools, and nothing before it changes. The API checks both.

use super::minimax_continuation_tests::read_request;
use super::*;
use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpListener;
use std::time::{Duration, Instant};

const MODEL: &str = "claude-opus-5-6";

/// A reply that thinks, says a sentence, and then calls `tool` or ends.
fn reply(round: usize, tool: Option<(&str, Value)>) -> String {
    let start = |index: usize, block: Value| json!({"type": "content_block_start", "index": index, "content_block": block});
    let delta = |index: usize, delta: Value| json!({"type": "content_block_delta", "index": index, "delta": delta});
    let stop = |index: usize| json!({"type": "content_block_stop", "index": index});
    let mut events = vec![
        json!({"type": "message_start", "message": {
            "id": format!("msg_{round}"), "type": "message", "role": "assistant",
            "model": MODEL, "content": [], "stop_reason": null,
            "usage": {"input_tokens": 100, "output_tokens": 1}}}),
        start(
            0,
            json!({"type": "thinking", "thinking": "", "signature": ""}),
        ),
        delta(
            0,
            json!({"type": "thinking_delta", "thinking": format!("SUMMARY_{round}")}),
        ),
        delta(
            0,
            json!({"type": "signature_delta", "signature": format!("SIGNATURE_{round}")}),
        ),
        stop(0),
        start(1, json!({"type": "text", "text": ""})),
        delta(
            1,
            json!({"type": "text_delta", "text": format!("Step {round}.")}),
        ),
        stop(1),
    ];
    let ends = if let Some((name, input)) = tool {
        events.push(start(
            2,
            json!({"type": "tool_use", "id": format!("toolu_{round}"), "name": name, "input": {}}),
        ));
        events.push(delta(
            2,
            json!({"type": "input_json_delta", "partial_json": input.to_string()}),
        ));
        events.push(stop(2));
        "tool_use"
    } else {
        "end_turn"
    };
    events.push(
        json!({"type": "message_delta", "delta": {"stop_reason": ends, "stop_sequence": null},
        "usage": {"output_tokens": 50, "output_tokens_details": {"thinking_tokens": 30}}}),
    );
    events.push(json!({"type": "message_stop"}));
    let body: String = events
        .iter()
        .map(|event| {
            format!(
                "event: {}\ndata: {event}\n\n",
                event["type"].as_str().unwrap()
            )
        })
        .collect();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// The marks for the cache move from request to request, and do not count.
fn without_marks(value: &Value) -> Value {
    match value {
        Value::Object(fields) => fields
            .iter()
            .filter(|(name, _)| *name != "cache_control")
            .map(|(name, value)| (name.clone(), without_marks(value)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(items) => items.iter().map(without_marks).collect::<Vec<_>>().into(),
        other => other.clone(),
    }
}

#[tokio::test]
async fn a_claude_model_gets_its_thoughts_back_and_an_unchanged_beginning() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut requests = Vec::new();
        for round in 0..4 {
            let (mut stream, _) = loop {
                match listener.accept() {
                    Ok(connection) => break connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "no request {round}");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("synthetic accept failed: {error}"),
                }
            };
            requests.push(read_request(&mut stream));
            let tool = match round {
                0 => Some(("read_text", json!({"path": "notes.txt"}))),
                1 => Some(("list_directory", json!({"path": "."}))),
                _ => None,
            };
            stream.write_all(reply(round, tool).as_bytes()).unwrap();
        }
        requests
    });
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "a note\n").unwrap();
    let mut providers = ProviderRegistry::default();
    providers.register(
        argentum_providers::AnthropicProvider::loopback_for_test(&endpoint, MODEL).unwrap(),
    );
    let broker = CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap();
    let workspace = WorkspaceManager::new(broker);
    let tools = ToolRegistry::with_builtins(workspace.clone());
    let runtime = test_runtime(
        Store::open_in_memory().unwrap(),
        providers,
        tools,
        workspace,
    );
    let profile = ProviderProfile {
        id: "anthropic".into(),
        label: "Synthetic Anthropic".into(),
        kind: ProviderKind::Anthropic,
        endpoint: "https://api.anthropic.com/v1/".into(),
        model: MODEL.into(),
        selected: true,
    };
    runtime
        .dispatch(AppCommand::SaveProviderProfile {
            profile: profile.clone(),
        })
        .await
        .unwrap();
    // The limits come from the provider's own list. Nobody types them.
    let listed = DomainProviderModel {
        inputs: Some(vec![
            argentum_domain::model_inputs::ModelInput::Text,
            argentum_domain::model_inputs::ModelInput::Image,
        ]),
        release_date: None,
        canonical_id: None,
        id: MODEL.into(),
        label: "Claude Opus 5.6".into(),
        context_window_tokens: Some(1_000_000),
        thinking_levels: Vec::new(),
        maximum_output_tokens: Some(128_000),
        free: None,
        supports_tools: None,
    };
    runtime
        .replace_profile_model_contexts(&profile, &[listed])
        .unwrap();
    for prompt in ["Read the note and look around", "And now something else"] {
        runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: prompt.into(),
            })
            .await
            .unwrap();
    }
    let requests = worker.join().unwrap();

    assert_eq!(requests[0]["max_tokens"], 65_536);
    assert_eq!(requests[0]["thinking"]["type"], "adaptive");
    let requests: Vec<_> = requests.iter().map(without_marks).collect();
    for (before, after) in [(0, 1), (1, 2)] {
        let (before, after) = (&requests[before], &requests[after]);
        assert_eq!(before["system"], after["system"]);
        assert_eq!(before["tools"], after["tools"]);
        let sent = before["messages"].as_array().unwrap();
        assert_eq!(&after["messages"].as_array().unwrap()[..sent.len()], sent);
    }
    let thoughts = |request: &Value| -> Vec<Value> {
        let messages = request["messages"].as_array().unwrap();
        let blocks = messages
            .iter()
            .filter(|message| message["role"] == "assistant")
            .filter_map(|message| message["content"].as_array())
            .flatten();
        blocks
            .filter(|block| block["type"] == "thinking")
            .cloned()
            .collect()
    };
    let thought = |round: usize| {
        json!({"type": "thinking", "thinking": format!("SUMMARY_{round}"),
            "signature": format!("SIGNATURE_{round}")})
    };
    assert_eq!(thoughts(&requests[1]), [thought(0)]);
    assert_eq!(thoughts(&requests[2]), [thought(0), thought(1)]);
    // The next message begins without them: they were for the steps of this one.
    let next = requests[3].to_string();
    assert!(!next.contains("SIGNATURE_"));
}
