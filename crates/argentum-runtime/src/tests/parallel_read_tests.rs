// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::tool_feedback_tests::call;
use super::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Sends every call of a round in one model turn, then a plain answer.
struct RoundsProvider {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    rounds: Vec<Vec<ModelToolCall>>,
}

#[async_trait]
impl ModelProvider for RoundsProvider {
    fn id(&self) -> &'static str {
        "parallel-read-fixture"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let round = request.tool_exchanges.len();
        self.requests.lock().unwrap().push(request);
        match self.rounds.get(round) {
            Some(calls) => {
                for call in calls {
                    sender
                        .send(ProviderEvent::ToolCall(call.clone()))
                        .await
                        .map_err(|_| ProviderError::ConsumerClosed)?;
                }
            }
            None => sender
                .send(ProviderEvent::Delta("Continued after tool feedback".into()))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?,
        }
        sender
            .send(ProviderEvent::Completed)
            .await
            .map_err(|_| ProviderError::ConsumerClosed)
    }
}

async fn round_fixture(
    root: &std::path::Path,
    calls: Vec<ModelToolCall>,
) -> (TestRuntime, Arc<Mutex<Vec<ModelRequest>>>) {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut providers = ProviderRegistry::default();
    providers.register(RoundsProvider {
        requests: requests.clone(),
        rounds: vec![calls],
    });
    let broker = CapabilityBroker::new(root, ApprovalPolicy::default()).unwrap();
    let workspace = WorkspaceManager::new(broker);
    let tools = ToolRegistry::with_builtins(workspace.clone());
    let runtime = test_runtime(
        Store::open_in_memory().unwrap(),
        providers,
        tools,
        workspace,
    );
    configure_selected_provider(&runtime, "parallel-read-fixture").await;
    (runtime, requests)
}

#[tokio::test]
async fn parallel_reads_return_their_results_in_call_order() {
    let root = tempfile::tempdir().unwrap();
    for i in 0..5 {
        std::fs::write(
            root.path().join(format!("part-{i}.txt")),
            format!("content of part {i}"),
        )
        .unwrap();
    }
    let calls = (0..5)
        .map(|i| {
            call(
                &format!("read-{i}"),
                "read_text",
                json!({"path": format!("part-{i}.txt")}),
            )
        })
        .collect();
    let (runtime, requests) = round_fixture(root.path(), calls).await;
    runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "Read the five parts".into(),
        })
        .await
        .unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let results = &requests[1].tool_exchanges[0].results;
    assert_eq!(results.len(), 5);
    for (i, result) in results.iter().enumerate() {
        assert_eq!(result.call_id, format!("read-{i}"));
        assert!(result.content.contains(&format!("content of part {i}")));
    }
}

#[tokio::test]
async fn one_failing_read_among_parallel_reads_does_not_stop_the_others() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("first.txt"), "first data").unwrap();
    std::fs::write(root.path().join("third.txt"), "third data").unwrap();
    let (runtime, requests) = round_fixture(
        root.path(),
        vec![
            call("first", "read_text", json!({"path":"first.txt"})),
            call("missing", "read_text", json!({"path":"missing.txt"})),
            call("third", "read_text", json!({"path":"third.txt"})),
        ],
    )
    .await;
    runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "Read three files, one missing".into(),
        })
        .await
        .unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let results = &requests[1].tool_exchanges[0].results;
    assert_eq!(results.len(), 3);
    assert_eq!(results[0].call_id, "first");
    assert!(results[0].content.contains("first data"));
    assert_eq!(results[1].call_id, "missing");
    let feedback: Value = serde_json::from_str(&results[1].content).unwrap();
    assert_eq!(feedback["success"], false);
    assert_eq!(feedback["code"], "not_found");
    assert_eq!(feedback["executed"], true);
    assert_eq!(results[2].call_id, "third");
    assert!(results[2].content.contains("third data"));
}

#[tokio::test]
async fn a_cancelled_planned_read_settles_without_running() {
    let (_workspace, runtime) = composed_runtime().await;
    let policy = runtime.load_execution_policy().expect("accepted policy");
    let input = parse_model_tool_input(&call("plan", "read_text", json!({"path":"note.txt"})))
        .expect("read input");
    let plan = PlannedRead {
        request: ToolRequest {
            call_id: Uuid::new_v4(),
            run_id: RunId::new_v4(),
            input,
        },
        provider_call_id: "plan".into(),
        prepared_patch: None,
        instruction_check: instructions::InstructionRun::new(Path::new(""))
            .expect("instruction run")
            .check(),
        policy,
        enforce_execution_snapshot: false,
    };
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let step = runtime
        .run_planned_read(plan, &cancellation)
        .await
        .expect("cancelled read settles");
    assert!(matches!(step, ModelToolStep::Cancelled));
}

#[tokio::test]
async fn parallel_queue_runs_at_most_the_cap_and_returns_outputs_in_order() {
    let in_flight = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let futures = (0..10_usize)
        .map(|index| {
            let in_flight = in_flight.clone();
            let peak = peak.clone();
            async move {
                let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                // Earlier calls finish last, so only the order keeps them in place.
                tokio::time::sleep(Duration::from_millis(((10 - index) * 5) as u64)).await;
                in_flight.fetch_sub(1, Ordering::SeqCst);
                index
            }
        })
        .collect::<Vec<_>>();
    let outputs = run_in_order(futures).await;
    assert_eq!(outputs, (0..10).collect::<Vec<_>>());
    assert_eq!(peak.load(Ordering::SeqCst), MAX_PARALLEL_READS);
}

#[test]
fn only_read_only_inputs_join_a_parallel_round() {
    let reads = [
        ("read_text", json!({"path":"a.txt"})),
        ("file_metadata", json!({"path":"a.txt"})),
        ("read_output", json!({"handle":"h","offset":0,"length":10})),
        ("web_fetch", json!({"url":"https://docs.example.com/"})),
        ("web_search", json!({"query":"argentum"})),
    ];
    for (name, arguments) in reads {
        let input = parse_model_tool_input(&call("read", name, arguments))
            .unwrap_or_else(|_| panic!("{name} parses"));
        assert!(parallel_read_tool_name(name), "{name} is a read");
        assert!(parallel_read_input(&input), "{name} joins the round");
    }
    let writes = [
        ("write_text", json!({"path":"a.txt","content":"x"})),
        ("delete_file", json!({"path":"a.txt"})),
        ("web_request", json!({"url":"https://docs.example.com/"})),
    ];
    for (name, arguments) in writes {
        let input = parse_model_tool_input(&call("write", name, arguments))
            .unwrap_or_else(|_| panic!("{name} parses"));
        assert!(!parallel_read_tool_name(name), "{name} is not a read");
        assert!(
            !parallel_read_input(&input),
            "{name} never runs in parallel"
        );
    }
}
