// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One session, used again and again: it is summarized as it fills, keeps what
//! mattered from its first turn, and the chat still shows every message.

use super::*;
use serde_json::{json, Value};

/// Counts four bytes per token, reports it as usage and refuses a request that
/// does not fit, as a real provider does.
#[derive(Debug)]
struct WindowProvider {
    window: Arc<AtomicUsize>,
    summaries: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    /// Tool rounds each prompt starts.
    rounds: usize,
}

fn request_tokens(request: &ModelRequest) -> u64 {
    let history = serde_json::to_string(&request.history).unwrap();
    let exchanges = serde_json::to_string(&request.tool_exchanges).unwrap();
    let system = request.system.as_deref().unwrap_or("");
    ((history.len() + exchanges.len() + system.len() + request.prompt.len()) / 4) as u64
}

fn is_summary(request: &ModelRequest) -> bool {
    request.prompt.contains("bounded_context_compaction")
}

#[async_trait]
impl ModelProvider for WindowProvider {
    fn id(&self) -> &'static str {
        "window"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let tokens = request_tokens(&request);
        let window = self.window.load(Ordering::SeqCst) as u64;
        assert!(tokens < window, "{tokens} tokens do not fit in {window}");
        let send = |event| async {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)
        };
        if is_summary(&request) {
            self.summaries.fetch_add(1, Ordering::SeqCst);
            let input: Value = serde_json::from_str(&request.prompt).unwrap();
            // Carries the owner's facts forward, as a model is asked to.
            let first = request.prompt.contains("FACT-0 ");
            let summary = json!({
                "objective": "Keep going.",
                "decisions_constraints": if first { vec!["FACT-0 is the first decision"] } else { vec![] },
                "observed_changes_verification": [],
                "unresolved_work": [],
                "source_references": input["source_references"],
            });
            send(ProviderEvent::Delta(summary.to_string())).await?;
        } else if request.tool_exchanges.len() < self.rounds {
            send(ProviderEvent::ToolCall(ModelToolCall {
                id: format!("call-{}", request.tool_exchanges.len()),
                name: "read_text".into(),
                arguments: json!({"path": format!("notes-{}.txt", request.tool_exchanges.len())})
                    .to_string(),
            }))
            .await?;
        } else {
            send(ProviderEvent::Delta("A useful answer. ".repeat(60))).await?;
        }
        send(ProviderEvent::Usage(argentum_providers::ModelUsage {
            input_tokens: tokens,
            output_tokens: 10,
            total_tokens: tokens + 10,
            reasoning_tokens: None,
            cached_input_tokens: None,
            context_window_tokens: None,
        }))
        .await?;
        self.requests.lock().unwrap().push(request);
        send(ProviderEvent::Completed).await
    }
}

struct Session {
    _root: tempfile::TempDir,
    runtime: TestRuntime,
    window: Arc<AtomicUsize>,
    summaries: Arc<AtomicUsize>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

async fn session(window: u64, rounds: usize) -> Session {
    let root = tempfile::tempdir().unwrap();
    for file in 0..rounds {
        std::fs::write(
            root.path().join(format!("notes-{file}.txt")),
            "a line of notes\n".repeat(400),
        )
        .unwrap();
    }
    let requests = Arc::new(Mutex::new(Vec::new()));
    let summaries = Arc::new(AtomicUsize::new(0));
    let shared_window = Arc::new(AtomicUsize::new(window as usize));
    let mut providers = ProviderRegistry::default();
    providers.register(WindowProvider {
        window: shared_window.clone(),
        summaries: summaries.clone(),
        requests: requests.clone(),
        rounds,
    });
    let workspace = WorkspaceManager::new(
        CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap(),
    );
    let tools = ToolRegistry::with_builtins(workspace.clone());
    let runtime = test_runtime(
        Store::open_in_memory().unwrap(),
        providers,
        tools,
        workspace,
    );
    configure_selected_provider(&runtime, "window").await;
    declare(&runtime, window);
    Session {
        _root: root,
        runtime,
        window: shared_window,
        summaries,
        requests,
    }
}

fn declare(runtime: &TestRuntime, window: u64) {
    runtime
        .declare_model_budget("window", [window, window, 2048, 1024, 128])
        .unwrap();
}

async fn say(session: &Session, prompt: String) {
    let mut events = session.runtime.subscribe();
    let result = session
        .runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: prompt.clone(),
        })
        .await;
    if let Err(error) = result {
        for event in drain_events(&mut events) {
            match event {
                AppEvent::ContextRequestAccounted {
                    purpose,
                    accounting,
                    ..
                } => println!(
                    "{purpose}: {} of {}, {}",
                    accounting.accounted_input, accounting.usable_context, accounting.method
                ),
                AppEvent::ContextCompactionProgress { phase, .. } => println!("{phase}"),
                AppEvent::ToolFinished(call) => println!("tool {:?}", call.result),
                _ => {}
            }
        }
        panic!("{prompt}: {error}");
    }
}

fn last_request(session: &Session) -> ModelRequest {
    session
        .requests
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|request| !is_summary(request))
        .cloned()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_session_goes_on_through_many_summaries_and_shows_every_message() {
    const TURNS: usize = 110;
    let session = session(32_000, 1).await;
    for turn in 0..TURNS {
        say(&session, format!("FACT-{turn} is what I decided. Go on.")).await;
        session.requests.lock().unwrap().clear();
        if turn + 2 == TURNS {
            // Enough was summarized that names were rolled up more than once.
            let checkpoint = session
                .runtime
                .store
                .summary_snapshot(session.runtime.project_id, session.runtime.session_id())
                .unwrap()
                .checkpoint
                .expect("summary");
            assert!(checkpoint.carried.expect("carried").count > 100);
        }
    }
    let summaries = session.summaries.load(Ordering::SeqCst);
    assert!((3..40).contains(&summaries), "{summaries} summaries");

    say(&session, "What did I decide first?".into()).await;
    let history = serde_json::to_string(&last_request(&session).history).unwrap();
    assert!(history.contains("FACT-0 is the first decision"));
    let newest = format!("FACT-{} is", TURNS - 1);
    assert!(history.contains(&newest));
    let preview = session
        .runtime
        .context_preview(session.runtime.session_id())
        .unwrap();
    assert_eq!(preview.compaction, "committed_lossy_summary_reused");
    assert_eq!(preview.omitted_older_sources, 0, "nothing is left out");
    assert_eq!(
        preview.total_sources as usize,
        preview.summary_source_count + preview.selected_groups - 1
    );

    // The chat pages back to the first message, tool calls included.
    let id = session.runtime.session_id();
    let mut page = session.runtime.conversation_snapshot(id).unwrap();
    let mut messages = page.messages.clone();
    let mut calls = page.tool_traces.len();
    while page.has_older {
        page = session
            .runtime
            .conversation_page_before(id, messages[0].id)
            .unwrap();
        messages.splice(0..0, page.messages.iter().cloned());
        calls += page.tool_traces.len();
    }
    assert_eq!(messages.len(), (TURNS + 1) * 2);
    assert!(messages[0].text.starts_with("FACT-0 "));
    assert_eq!(calls, TURNS + 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_is_compacted_at_the_owners_percentage_of_the_window() {
    let session = session(64_000, 1).await;
    session.runtime.set_compact_percent(50).unwrap();
    let mut fullest = 0;
    let mut turn = 0;
    while session.summaries.load(Ordering::SeqCst) == 0 {
        say(&session, format!("turn {turn} {}", "context ".repeat(400))).await;
        let used = request_tokens(&last_request(&session));
        if session.summaries.load(Ordering::SeqCst) == 0 {
            fullest = used * 100 / 64_000;
        }
        turn += 1;
        assert!(turn < 100, "never compacted");
    }
    assert!(
        (44..=50).contains(&fullest),
        "last request before it filled {fullest}%"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_smaller_model_can_take_over_a_long_session() {
    let session = session(300_000, 1).await;
    for turn in 0..60 {
        say(
            &session,
            format!("FACT-{turn} is what I decided. {}", "detail ".repeat(700)),
        )
        .await;
    }
    assert_eq!(session.summaries.load(Ordering::SeqCst), 0);
    session.window.store(24_000, Ordering::SeqCst);
    declare(&session.runtime, 24_000);
    say(&session, "Go on with the small model.".into()).await;
    let summaries = session.summaries.load(Ordering::SeqCst);
    assert!(summaries <= 8, "{summaries} summaries");
    let request = last_request(&session);
    let history = serde_json::to_string(&request.history).unwrap();
    assert!(history.contains("FACT-0 is the first decision"));
    assert!(history.contains("FACT-59 is"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_long_run_shortens_its_own_old_output_and_finishes() {
    // Sixty reads of 6 KB are four times the window.
    let session = session(24_000, 60).await;
    say(&session, "Read the notes again and again.".into()).await;
    let request = last_request(&session);
    assert_eq!(request.tool_exchanges.len(), 60);
    assert!(request.tool_exchanges[0].results[0]
        .content
        .contains("left out"));
    assert!(!request.tool_exchanges[59].results[0]
        .content
        .contains("historical_placeholder"));
    say(&session, "And once more.".into()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_was_taken_back_or_left_out_reaches_no_request_and_no_summary() {
    let session = session(32_000, 1).await;
    let id = session.runtime.session_id();
    for turn in 0..3 {
        say(&session, format!("FACT-{turn} is what I decided. Go on.")).await;
    }
    let runs = || -> Vec<RunId> {
        let page = session.runtime.conversation_snapshot(id).unwrap();
        let sent = page.messages.iter();
        sent.filter(|message| message.role == ConversationRole::User)
            .map(|message| message.run_id)
            .collect()
    };
    let read = || serde_json::to_string(&last_request(&session).history).unwrap();
    let [first, second, _] = runs()[..] else {
        panic!("three messages");
    };
    // The newest message is there again, the one before it is not read.
    session.runtime.keep_from_model(id, second, true).unwrap();
    let preview = session.runtime.context_preview(id).unwrap();
    assert_eq!(preview.runs.len(), 2);
    assert!(preview
        .runs
        .iter()
        .all(|share| share.run_id != second && share.bytes > 100));
    say(&session, "And now?".into()).await;
    assert!(read().contains("FACT-0 is") && read().contains("FACT-2 is"));
    assert!(!read().contains("FACT-1 is"));

    // Enough is said that a summary stands for the first message.
    let mut turn = 3;
    while session.summaries.load(Ordering::SeqCst) == 0 {
        say(&session, format!("FACT-{turn} is what I decided. Go on.")).await;
        turn += 1;
    }
    say(&session, "What did I decide first?".into()).await;
    assert!(read().contains("FACT-0 is the first decision"));
    let mut events = session.runtime.subscribe();
    let count = session.runtime.go_back(id, first).unwrap();
    assert!(count as usize > turn);
    assert!(drain_events(&mut events).iter().any(|event| matches!(
        event,
        AppEvent::ConversationSnapshotLoaded(snapshot)
            if snapshot.messages.is_empty() && snapshot.taken_back.is_some()
    )));
    say(&session, "Something else".into()).await;
    assert!(!read().contains("FACT-"), "{}", read());

    // It comes back as it was, and what was said instead goes.
    session.runtime.bring_back(id).unwrap();
    assert_eq!(runs()[0], first);
    say(&session, "And what was it?".into()).await;
    assert!(read().contains("FACT-"));
    assert!(!read().contains("Something else"));

    // Nothing changes under a run that waits to go on.
    session.runtime.set_retained_session_work(id, 1).unwrap();
    for refused in [
        session.runtime.go_back(id, first).unwrap_err(),
        session.runtime.bring_back(id).unwrap_err(),
        session
            .runtime
            .keep_from_model(id, first, true)
            .unwrap_err(),
    ] {
        assert!(refused.to_string().contains("wait for it first"));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_chat_with_its_own_model_is_summarized_too() {
    let session = session(64_000, 1).await;
    let runtime = &session.runtime;
    let profile = runtime
        .store
        .selected_provider_profile(runtime.project_id)
        .unwrap()
        .unwrap();
    let models = [profile.model.as_str(), "other"].map(|id| DomainProviderModel {
        id: id.into(),
        label: id.into(),
        context_window_tokens: Some(64_000),
        ..DomainProviderModel::default()
    });
    runtime
        .replace_profile_model_contexts(&profile, &models)
        .unwrap();
    runtime.set_compact_percent(50).unwrap();
    runtime
        .dispatch(AppCommand::SetSessionModel {
            session_id: runtime.session_id(),
            model: Some("other".into()),
        })
        .await
        .unwrap();
    for turn in 0..60 {
        say(&session, format!("turn {turn} {}", "context ".repeat(400))).await;
        assert_eq!(last_request(&session).model, "other");
        if session.summaries.load(Ordering::SeqCst) > 0 {
            return;
        }
    }
    panic!("never summarized");
}
