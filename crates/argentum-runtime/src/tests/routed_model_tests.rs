// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A run can use another model than the selected one: a chat's own, or a tier's. The
//! real provider takes only requests for the model it was made for, so these runs go
//! through HTTP.

use super::*;
use argentum_domain::model_tiers::{ModelStep, ModelTier, ModelTierSettings};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn read_request(stream: &mut TcpStream) -> Option<serde_json::Value> {
    let mut bytes = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        let count = stream.read(&mut buffer).ok()?;
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("content-length:"))?
                .trim()
                .parse()
                .ok()?;
            if bytes.len() >= end + 4 + length {
                return serde_json::from_slice(&bytes[end + 4..end + 4 + length]).ok();
            }
        }
        if count == 0 {
            return None;
        }
    }
}

type Asked = Arc<Mutex<Vec<String>>>;

/// Answers the first requests with these replies and any other one with a word. The
/// models that were asked for are kept.
fn server(replies: Vec<serde_json::Value>) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());
    let asked = Asked::default();
    let seen = asked.clone();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for mut stream in listener.incoming().flatten() {
            let Some(request) = read_request(&mut stream) else {
                continue;
            };
            let model = request["model"].as_str().unwrap_or_default().to_owned();
            seen.lock().unwrap().push(model);
            let reply = replies
                .next()
                .unwrap_or_else(|| serde_json::json!({"content": "Done"}));
            let end = if reply.get("tool_calls").is_some() {
                "tool_calls"
            } else {
                "stop"
            };
            let part = serde_json::json!({"choices": [{"delta": reply, "finish_reason": end}]});
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {part}\n\ndata: [DONE]\n\n"
            );
        }
    });
    (endpoint, asked)
}

async fn runtime_at(endpoint: &str) -> TestRuntime {
    let (runtime, _) = runtime_with_providers(ProviderRegistry::default());
    runtime
        .dispatch(AppCommand::SaveProviderProfile {
            profile: ProviderProfile {
                id: "stand-in".into(),
                label: "Stand-in".into(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: endpoint.into(),
                model: "selected".into(),
                selected: true,
            },
        })
        .await
        .unwrap();
    runtime
        .declare_model_budget("stand-in", [204_800, 196_608, 4096, 4096, 1024])
        .unwrap();
    let model = |id: &str| DomainProviderModel {
        id: id.into(),
        label: id.into(),
        context_window_tokens: Some(204_800),
        ..DomainProviderModel::default()
    };
    let models = [model("selected"), model("other")];
    let profile = runtime
        .store
        .selected_provider_profile(runtime.project_id)
        .unwrap()
        .unwrap();
    runtime
        .replace_profile_model_catalog("stand-in", &models, ProviderCatalogSource::Live)
        .unwrap();
    runtime
        .replace_profile_model_contexts(&profile, &models)
        .unwrap();
    runtime
}

#[tokio::test]
async fn a_chat_uses_the_model_that_was_chosen_for_it() {
    let (endpoint, asked) = server(Vec::new());
    let runtime = runtime_at(&endpoint).await;
    let session_id = runtime.session_id();
    for model in [Some("other".to_owned()), None] {
        runtime
            .dispatch(AppCommand::SetSessionModel { session_id, model })
            .await
            .unwrap();
        runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: "Say one word".into(),
            })
            .await
            .expect("the run ends");
    }
    assert_eq!(*asked.lock().unwrap(), ["other", "selected"]);
}

#[tokio::test]
async fn the_steps_of_one_run_can_use_two_models() {
    let call = serde_json::json!({"tool_calls": [{"index": 0, "id": "call-1", "type": "function",
        "function": {"name": "list_directory", "arguments": "{\"path\":\".\"}"}}]});
    let (endpoint, asked) = server(vec![call]);
    let runtime = runtime_at(&endpoint).await;
    runtime
        .save_model_tiers(ModelTierSettings {
            tiers: vec![ModelTier {
                name: "plan".into(),
                profile_id: "stand-in".into(),
                model: "other".into(),
            }],
            steps: [ModelStep::Planning, ModelStep::Titles, ModelStep::Summaries]
                .map(|step| (step, "plan".to_owned()))
                .into(),
            session_titles: true,
        })
        .unwrap();
    runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "Look at the folder".into(),
        })
        .await
        .expect("the run ends");
    // It plans with one, goes on with the selected one, and is named by the first.
    assert_eq!(*asked.lock().unwrap(), ["other", "selected", "other"]);

    for _ in 0..4 {
        runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: "Say one word".into(),
            })
            .await
            .expect("the run ends");
    }
    asked.lock().unwrap().clear();
    // Whether the summary is a good one is not the question here.
    let _ = runtime
        .dispatch(AppCommand::CompactContext {
            deactivate: false,
            ask: Default::default(),
        })
        .await;
    assert_eq!(
        asked.lock().unwrap().first().map(String::as_str),
        Some("other")
    );
}
