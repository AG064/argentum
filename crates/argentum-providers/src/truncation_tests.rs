// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Synthetic terminal frames, without real providers or credentials.

use super::*;
use crate::tests::{
    empty_model_request, event_stream_response, spawn_mock_server_sequence, test_provider,
};
use serde_json::{json, Value};

async fn truncated_events(
    usage: Option<Value>,
    minimax: bool,
    done: bool,
) -> (ProviderError, Vec<ProviderEvent>) {
    let terminal = json!({"id":"synthetic-truncated", "choices":[{
        "delta":{"content":"partial answer", "tool_calls":[{
            "index":0,"id":"partial","type":"function",
            "function":{"name":"edit_text","arguments":"{\"path\":"}
        }]}, "finish_reason":"length"
    }]});
    let mut body = format!("data: {terminal}\n\n");
    if let Some(usage) = usage {
        body.push_str(&format!(
            "data: {}\n\n",
            json!({"choices":[],"usage":usage})
        ));
    }
    if done {
        body.push_str("data: [DONE]\n\n");
    }
    collect_events(body, minimax).await
}

async fn collect_events(body: String, minimax: bool) -> (ProviderError, Vec<ProviderEvent>) {
    let (endpoint, requests, worker) =
        spawn_mock_server_sequence(vec![event_stream_response(&body)]);
    let mut provider = test_provider(
        if minimax {
            "https://api.minimax.io/v1/"
        } else {
            &endpoint
        },
        None,
    );
    if minimax {
        provider.test_completion_endpoint = Some(Url::parse(&endpoint).unwrap());
    }
    let (sender, mut receiver) = mpsc::channel(16);
    let error = provider
        .stream(empty_model_request(), sender)
        .await
        .unwrap_err();
    let mut events = Vec::new();
    while let Some(event) = receiver.recv().await {
        assert!(!matches!(
            event,
            ProviderEvent::ToolCall(_)
                | ProviderEvent::Completed
                | ProviderEvent::AssistantContinuation(_)
                | ProviderEvent::ClaudeContinuation(_)
        ));
        events.push(event);
    }
    requests.recv_timeout(Duration::from_secs(2)).unwrap();
    worker.join().unwrap();
    (error, events)
}

#[test]
fn reasoning_that_uses_the_whole_output_limit_is_named_and_suggests_a_raise() {
    let whole = ResponseTruncation {
        finish_reason: Some("length".into()),
        input_tokens: Some(4_000),
        output_tokens: Some(32_768),
        reasoning_tokens: Some(32_768),
        context_limit_tokens: Some(1_000_000),
        requested_output_tokens: Some(32_768),
        maximum_output_tokens: Some(32_768),
    };
    assert_eq!(whole.cause(), TruncationCause::ReasoningOnly);
    let text = whole.to_string();
    assert!(
        text.contains("reasoning used the whole output limit"),
        "{text}"
    );
    assert!(text.contains("Raise the output limit"), "{text}");
    // Visible text was written, so the plain output-limit reason stays.
    let partly = ResponseTruncation {
        reasoning_tokens: Some(29_406),
        ..whole.clone()
    };
    assert_eq!(partly.cause(), TruncationCause::OutputLimit);
    assert!(!partly.to_string().contains("reasoning used the whole"));
}

#[tokio::test]
async fn truncation_reads_later_terminal_usage_without_emitting_partial_calls() {
    for minimax in [false, true] {
        for done in [false, true] {
            let (error, events) = truncated_events(
                Some(json!({
                    "prompt_tokens":12,"completion_tokens":4096,"total_tokens":4108
                })),
                minimax,
                done,
            )
            .await;
            assert!(matches!(error, ProviderError::ResponseTruncated(_)));
            let observed: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    ProviderEvent::UsageObservation(usage) => Some(usage),
                    _ => None,
                })
                .collect();
            assert_eq!(observed.len(), 1, "terminal usage was lost");
            assert_eq!(observed[0].total_tokens, 4108);
            let complete: Vec<_> = events
                .iter()
                .filter_map(|event| match event {
                    ProviderEvent::Usage(usage) => Some(usage),
                    _ => None,
                })
                .collect();
            assert_eq!(complete.len(), 1);
            assert_eq!(complete[0].output_tokens, 4096);
        }
    }
}

#[tokio::test]
async fn truncation_preserves_total_only_usage_without_inventing_components() {
    let (error, events) = truncated_events(Some(json!({"total_tokens":4108})), true, true).await;
    assert!(matches!(error, ProviderError::ResponseTruncated(_)));
    let observed = events
        .iter()
        .find_map(|event| match event {
            ProviderEvent::UsageObservation(usage) => Some(usage),
            _ => None,
        })
        .expect("total-only terminal usage was lost");
    assert_eq!(observed.total_tokens, 4108);
    assert_eq!(observed.input_tokens, None);
    assert_eq!(observed.output_tokens, None);
    assert!(!events
        .iter()
        .any(|event| matches!(event, ProviderEvent::Usage(_))));
}

#[tokio::test]
async fn truncation_without_usage_remains_explicitly_unavailable() {
    let (error, events) = truncated_events(None, true, true).await;
    assert!(matches!(error, ProviderError::ResponseTruncated(_)));
    assert!(!events.iter().any(|event| matches!(
        event,
        ProviderEvent::Usage(_) | ProviderEvent::UsageObservation(_)
    )));
}

#[tokio::test]
async fn truncation_duplicate_usage_is_not_recharged_and_conflicts_are_uncertain() {
    for conflicting in [false, true] {
        let terminal = json!({"choices":[{"delta":{},"finish_reason":"length"}]});
        let first = json!({"choices":[],"usage":{"prompt_tokens":12,
            "completion_tokens":4096,"total_tokens":4108}});
        let last = if conflicting {
            json!({"choices":[],"usage":{"total_tokens":4109}})
        } else {
            first.clone()
        };
        let (error, events) = collect_events(
            format!("data: {terminal}\n\ndata: {first}\n\ndata: {last}\n\ndata: [DONE]\n\n"),
            true,
        )
        .await;
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, ProviderEvent::UsageObservation(_)))
                .count(),
            1
        );
        if conflicting {
            assert!(matches!(error, ProviderError::InvalidResponse(_)));
            assert!(events
                .iter()
                .any(|event| matches!(event, ProviderEvent::UsageUncertain)));
            assert!(!events
                .iter()
                .any(|event| matches!(event, ProviderEvent::Usage(_))));
        } else {
            assert!(matches!(error, ProviderError::ResponseTruncated(_)));
            assert_eq!(
                events
                    .iter()
                    .filter(|event| matches!(event, ProviderEvent::Usage(_)))
                    .count(),
                1
            );
        }
    }
}

#[tokio::test]
async fn truncation_rejects_post_terminal_completion_and_bounds_usage_drain() {
    let terminal = json!({"choices":[{"delta":{},"finish_reason":"length"}]});
    let resumed = json!({"choices":[{"delta":{"content":"not a new answer"},
        "finish_reason":"stop"}]});
    let (error, _) = collect_events(
        format!("data: {terminal}\n\ndata: {resumed}\n\ndata: [DONE]\n\n"),
        false,
    )
    .await;
    assert!(error
        .to_string()
        .contains("completion data after truncation"));
    let mut body = format!("data: {terminal}\n\n");
    for _ in 0..=MAX_TRUNCATED_USAGE_FRAMES {
        body.push_str("data: {\"choices\":[]}\n\n");
    }
    body.push_str("data: [DONE]\n\n");
    let (error, _) = collect_events(body, false).await;
    assert!(error.to_string().contains("terminal usage frames exceeded"));
}

#[tokio::test]
async fn truncation_report_keeps_the_finish_reason_and_provider_counts() {
    let (error, _) = truncated_events(
        Some(json!({"prompt_tokens":12,"completion_tokens":4096,"total_tokens":4108})),
        false,
        true,
    )
    .await;
    let ProviderError::ResponseTruncated(report) = error else {
        panic!("expected a truncation report, got {error}");
    };
    assert_eq!(report.finish_reason.as_deref(), Some("length"));
    assert_eq!(report.input_tokens, Some(12));
    assert_eq!(report.output_tokens, Some(4096));
    assert_eq!(report.requested_output_tokens, None);
}

fn report(
    finish: Option<&str>,
    input: Option<u64>,
    output: Option<u64>,
    context_limit: Option<u64>,
) -> ResponseTruncation {
    ResponseTruncation {
        finish_reason: finish.map(str::to_owned),
        input_tokens: input,
        output_tokens: output,
        context_limit_tokens: context_limit,
        requested_output_tokens: Some(512),
        maximum_output_tokens: Some(1_024),
        reasoning_tokens: None,
    }
}

#[test]
fn output_limit_is_named_when_generation_reached_the_requested_limit() {
    let report = report(Some("length"), Some(7_844), Some(512), Some(16_384));
    assert_eq!(report.cause(), TruncationCause::OutputLimit);
    let text = report.to_string();
    assert!(text.contains("the output limit was reached"), "{text}");
    assert!(text.contains("Output tokens 512 of requested output limit 512"));
    assert!(text.contains("maximum output limit 1024"));
    assert!(text.contains("input tokens 7844"));
    assert!(text.contains("provider finish reason length"));
    assert!(text.contains("Partial tool calls were not executed"));
    assert!(!text.contains("context window"));
    assert!(!text.contains("cause unknown"));
}

#[test]
fn context_window_is_named_when_input_and_output_fill_the_context_limit() {
    let report = report(Some("length"), Some(15_900), Some(500), Some(16_384));
    assert_eq!(report.cause(), TruncationCause::ContextWindow);
    let text = report.to_string();
    assert!(text.contains("the context window was reached"), "{text}");
    assert!(text.contains("context limit 16384"));
    assert!(text.contains("Partial tool calls were not executed"));
    assert!(!text.contains("output limit was reached"));
}

#[test]
fn cause_is_unknown_without_enough_evidence_and_missing_values_are_unavailable() {
    let report = report(Some("length"), None, Some(100), None);
    assert_eq!(report.cause(), TruncationCause::Unknown);
    let text = report.to_string();
    assert!(text.contains("cause unknown"), "{text}");
    assert!(text.contains("input tokens unavailable"));
    assert!(text.contains("context limit unavailable"));
    assert!(text.contains("Partial tool calls were not executed"));
    assert!(!text.contains("output limit was reached"));
    assert!(!text.contains("context window was reached"));
}

#[test]
fn provider_finish_reasons_name_their_limit_directly() {
    assert_eq!(
        report(Some("max_tokens"), None, None, None).cause(),
        TruncationCause::OutputLimit
    );
    assert_eq!(
        report(Some("model_context_window_exceeded"), None, None, None).cause(),
        TruncationCause::ContextWindow
    );
}

#[test]
fn budget_limits_are_added_only_to_truncation_reports() {
    let error = ProviderError::ResponseTruncated(Box::new(ResponseTruncation {
        finish_reason: Some("length".into()),
        output_tokens: Some(512),
        ..ResponseTruncation::default()
    }))
    .with_budget_limits(512, 1_024, 16_384);
    let ProviderError::ResponseTruncated(report) = error else {
        panic!("truncation variant was lost");
    };
    assert_eq!(report.requested_output_tokens, Some(512));
    assert_eq!(report.maximum_output_tokens, Some(1_024));
    assert_eq!(report.context_limit_tokens, Some(16_384));
    assert_eq!(report.cause(), TruncationCause::OutputLimit);

    let other = ProviderError::InvalidRequest("x").with_budget_limits(512, 1_024, 16_384);
    assert!(matches!(other, ProviderError::InvalidRequest("x")));
}
