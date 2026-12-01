// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Measure how fast the running local model generates, on this computer.
//!
//! The owner starts a measurement with a button. It sends one fixed prompt to
//! the local model that is already running and approved, on 127.0.0.1, and
//! times the answer. Nothing leaves the machine. The result is only shown, and
//! the owner decides whether to share it (see the marketplace's speed report).

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use argentum_domain::LocalResponseTiming;

use crate::{ModelProvider, ModelRequest, ProviderError, ProviderEvent};

/// The fixed prompt, the same for every measurement so results compare.
pub const SPEED_PROMPT: &str =
    "Write a short paragraph about the history of the printing press. Use plain sentences.";
/// Output tokens asked for.
pub const SPEED_OUTPUT_TOKENS: u32 = 128;
const SPEED_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// One measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalSpeedMeasurement {
    pub model: String,
    pub context_tokens: u32,
    pub prompt_tokens: u64,
    pub output_tokens: u64,
    /// From the first generated text to the end of the answer.
    pub generation_seconds: f64,
    /// Output tokens per second of generation.
    pub tokens_per_second: f64,
}

/// Send the fixed prompt through `provider` and time the answer.
pub async fn measure_speed(
    provider: Arc<dyn ModelProvider>,
    model: &str,
    context_tokens: u32,
    cancellation: CancellationToken,
) -> Result<LocalSpeedMeasurement, ProviderError> {
    let request = ModelRequest {
        disable_thinking: true,
        require_tool_call: false,
        continuation_scope: None,
        output_limit: SPEED_OUTPUT_TOKENS,
        model: model.to_owned(),
        system: None,
        history: Vec::new(),
        prompt: SPEED_PROMPT.into(),
        prompt_images: Vec::new(),
        tools: Vec::new(),
        tool_exchanges: Vec::new(),
    };
    let (sender, mut receiver) = mpsc::channel(64);
    let stream = tokio::spawn({
        let cancellation = cancellation.clone();
        async move {
            provider
                .stream_with_cancellation(request, sender, cancellation)
                .await
        }
    });
    let started = Instant::now();
    let mut first_output = None;
    let mut finished = None;
    let mut usage = None;
    let collect = async {
        while let Some(event) = receiver.recv().await {
            match event {
                ProviderEvent::Delta(_) | ProviderEvent::ReasoningDelta(_) => {
                    first_output.get_or_insert_with(Instant::now);
                }
                ProviderEvent::Usage(reported) => usage = Some(reported),
                ProviderEvent::Completed => finished = Some(Instant::now()),
                _ => {}
            }
        }
    };
    if tokio::time::timeout(SPEED_TIMEOUT, collect).await.is_err() {
        cancellation.cancel();
        return Err(ProviderError::InvalidResponse(
            "the speed measurement took longer than ten minutes".into(),
        ));
    }
    stream
        .await
        .map_err(|_| ProviderError::InvalidResponse("the speed measurement stopped".into()))??;
    let usage = usage
        .filter(|usage| usage.output_tokens > 0)
        .ok_or_else(|| {
            ProviderError::InvalidResponse("the local model did not report its token counts".into())
        })?;
    let end = finished.unwrap_or_else(Instant::now);
    let begin = first_output.filter(|first| *first < end).unwrap_or(started);
    let seconds = end.duration_since(begin).as_secs_f64().max(0.001);
    Ok(LocalSpeedMeasurement {
        model: model.to_owned(),
        context_tokens,
        prompt_tokens: usage.input_tokens,
        output_tokens: usage.output_tokens,
        generation_seconds: seconds,
        tokens_per_second: usage.output_tokens as f64 / seconds,
    })
}

/// Reads the `timings` object that a llama.cpp server adds to its final
/// stream chunk. Only the server's own numbers are read, and a finite
/// non-negative number is required. A field that is absent or malformed stays
/// unavailable. Returns `None` when no known field is present.
pub(crate) fn llama_cpp_timing(timings: &serde_json::Value) -> Option<LocalResponseTiming> {
    let number = |name: &str| {
        timings
            .get(name)
            .and_then(serde_json::Value::as_f64)
            .filter(|value| value.is_finite() && *value >= 0.0)
    };
    let count = |name: &str| timings.get(name).and_then(serde_json::Value::as_u64);
    let timing = LocalResponseTiming {
        prompt_tokens: count("prompt_n"),
        prefill_ms: number("prompt_ms"),
        prefill_tokens_per_second: number("prompt_per_second"),
        // Argentum measures these two itself, when the response is complete.
        first_token_ms: None,
        output_tokens: count("predicted_n"),
        generation_ms: number("predicted_ms"),
        generation_tokens_per_second: number("predicted_per_second"),
        total_ms: None,
    };
    let reported = timing.prompt_tokens.is_some()
        || timing.prefill_ms.is_some()
        || timing.prefill_tokens_per_second.is_some()
        || timing.output_tokens.is_some()
        || timing.generation_ms.is_some()
        || timing.generation_tokens_per_second.is_some();
    reported.then_some(timing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModelUsage;
    use argentum_domain::{ProviderKind, ProviderStatus};
    use async_trait::async_trait;

    #[derive(Debug)]
    struct Timed {
        report_usage: bool,
    }

    #[async_trait]
    impl ModelProvider for Timed {
        fn id(&self) -> &'static str {
            "timed"
        }

        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                profile_id: "timed".into(),
                kind: ProviderKind::OpenAiCompatible,
                label: "timed".into(),
                endpoint: String::new(),
                connected: true,
                detail: String::new(),
            }
        }

        async fn stream(
            &self,
            request: ModelRequest,
            sender: mpsc::Sender<ProviderEvent>,
        ) -> Result<(), ProviderError> {
            assert_eq!(request.prompt, SPEED_PROMPT);
            assert_eq!(request.output_limit, SPEED_OUTPUT_TOKENS);
            assert!(request.disable_thinking && request.tools.is_empty());
            let _ = sender.send(ProviderEvent::Delta("The".into())).await;
            tokio::time::sleep(Duration::from_millis(200)).await;
            let _ = sender.send(ProviderEvent::Delta(" press".into())).await;
            if self.report_usage {
                let _ = sender
                    .send(ProviderEvent::Usage(ModelUsage {
                        input_tokens: 20,
                        output_tokens: 40,
                        total_tokens: 60,
                        cached_input_tokens: None,
                        reasoning_tokens: None,
                        context_window_tokens: None,
                    }))
                    .await;
            }
            let _ = sender.send(ProviderEvent::Completed).await;
            Ok(())
        }
    }

    #[tokio::test]
    async fn speed_is_output_tokens_over_generation_time() {
        let measured = measure_speed(
            Arc::new(Timed { report_usage: true }),
            "Tiny-Q4_K_M.gguf",
            8192,
            CancellationToken::new(),
        )
        .await
        .expect("measured");
        assert_eq!(measured.output_tokens, 40);
        assert_eq!(measured.prompt_tokens, 20);
        assert!(measured.generation_seconds >= 0.19, "{measured:?}");
        assert!(
            measured.tokens_per_second > 50.0 && measured.tokens_per_second < 210.0,
            "{measured:?}"
        );
    }

    #[tokio::test]
    async fn a_model_without_token_counts_is_not_guessed() {
        let error = measure_speed(
            Arc::new(Timed {
                report_usage: false,
            }),
            "m.gguf",
            8192,
            CancellationToken::new(),
        )
        .await
        .expect_err("no usage");
        assert!(
            error.to_string().contains("token counts")
                || matches!(error, ProviderError::InvalidResponse(_))
        );
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;
    use crate::ModelProvider;
    use serde_json::json;

    #[test]
    fn reads_every_llama_cpp_field_the_server_reports() {
        let timing = llama_cpp_timing(&json!({
            "prompt_n": 812, "prompt_ms": 1204.5, "prompt_per_second": 674.1,
            "predicted_n": 128, "predicted_ms": 3100.0, "predicted_per_second": 41.3,
            "cache_n": 40
        }))
        .expect("timing");
        assert_eq!(timing.prompt_tokens, Some(812));
        assert_eq!(timing.prefill_ms, Some(1204.5));
        assert_eq!(timing.prefill_tokens_per_second, Some(674.1));
        assert_eq!(timing.output_tokens, Some(128));
        assert_eq!(timing.generation_ms, Some(3100.0));
        assert_eq!(timing.generation_tokens_per_second, Some(41.3));
        // Argentum measures these itself, so the server report never sets them.
        assert_eq!(timing.first_token_ms, None);
        assert_eq!(timing.total_ms, None);
    }

    #[test]
    fn a_missing_field_stays_unavailable_and_is_not_estimated() {
        let timing =
            llama_cpp_timing(&json!({"predicted_n": 9, "predicted_ms": 90.0})).expect("timing");
        assert_eq!(timing.prompt_tokens, None);
        assert_eq!(timing.prefill_ms, None);
        assert_eq!(timing.prefill_tokens_per_second, None);
        assert_eq!(timing.generation_tokens_per_second, None);
        assert_eq!(timing.output_tokens, Some(9));
    }

    #[test]
    fn malformed_or_negative_values_are_not_used() {
        let timing = llama_cpp_timing(&json!({
            "prompt_ms": "fast", "predicted_per_second": -1.0, "predicted_n": 4
        }))
        .expect("timing");
        assert_eq!(timing.prefill_ms, None);
        assert_eq!(timing.generation_tokens_per_second, None);
        assert_eq!(timing.output_tokens, Some(4));
    }

    #[test]
    fn a_timings_object_without_known_fields_is_not_a_timing() {
        assert_eq!(llama_cpp_timing(&json!({"cache_n": 3})), None);
        assert_eq!(llama_cpp_timing(&json!(null)), None);
    }

    #[tokio::test]
    async fn the_final_chunk_timing_reaches_the_provider_stream() {
        let frames = format!(
            "data: {}

data: {}

data: [DONE]

",
            json!({"choices":[{"delta":{"content":"hi"},"finish_reason":null}]}),
            json!({"choices":[{"delta":{},"finish_reason":"stop"}],
                "usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7},
                "timings":{"prompt_n":5,"prompt_ms":12.5,"prompt_per_second":400.0,
                    "predicted_n":2,"predicted_ms":20.0,"predicted_per_second":100.0}}),
        );
        let (endpoint, requests, worker) =
            crate::tests::spawn_mock_server_sequence(vec![crate::tests::event_stream_response(
                &frames,
            )]);
        let provider = crate::tests::test_provider(&endpoint, None);
        let (sender, mut receiver) = mpsc::channel(16);
        provider
            .stream(crate::tests::empty_model_request(), sender)
            .await
            .expect("stream");
        let mut timings = Vec::new();
        while let Some(event) = receiver.recv().await {
            if let ProviderEvent::LocalTiming(timing) = event {
                timings.push(timing);
            }
        }
        requests.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        assert_eq!(timings.len(), 1, "one server timing per response");
        assert_eq!(timings[0].prompt_tokens, Some(5));
        assert_eq!(timings[0].prefill_tokens_per_second, Some(400.0));
        assert_eq!(timings[0].output_tokens, Some(2));
        assert_eq!(timings[0].generation_tokens_per_second, Some(100.0));
        assert_eq!(timings[0].total_ms, None, "the runtime measures the total");
    }

    #[test]
    fn the_summary_names_each_measure_and_marks_gaps() {
        let timing = LocalResponseTiming {
            prompt_tokens: Some(812),
            prefill_ms: Some(1204.5),
            prefill_tokens_per_second: Some(674.1),
            first_token_ms: Some(1300.0),
            output_tokens: Some(128),
            generation_ms: None,
            generation_tokens_per_second: None,
            total_ms: Some(4400.0),
        };
        let line = timing.summary_line();
        assert!(
            line.contains("prefill 812 tokens in 1.20 s (674.1 tokens/s)"),
            "{line}"
        );
        assert!(line.contains("first token 1.30 s"), "{line}");
        assert!(
            line.contains("output 128 tokens, generation unavailable (unavailable)"),
            "{line}"
        );
        assert!(line.contains("total 4.40 s"), "{line}");
    }
}
