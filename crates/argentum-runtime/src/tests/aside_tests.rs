// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::*;
use argentum_domain::{goal_accounting::ObservedUsage, session_work::SideWork};
use argentum_providers::{ModelMessageRole, ModelToolCall};
use tokio::sync::Notify;

const QUESTION: &str = "Which file did you read?";

/// Answers the chat after one tool call, and waits before the answer when it is told to.
#[derive(Default)]
struct Provider {
    requests: Mutex<Vec<ModelRequest>>,
    holds: std::sync::atomic::AtomicBool,
    held: Notify,
    go_on: Notify,
    /// What a question on the side gets.
    aside: Mutex<Vec<ProviderEvent>>,
    /// How many times it breaks off first.
    breaks: std::sync::atomic::AtomicUsize,
}

fn is_aside(request: &ModelRequest) -> bool {
    request.prompt.contains("question on the side")
}

fn usage(total: u64) -> ProviderEvent {
    ProviderEvent::UsageObservation(ObservedUsage {
        input_tokens: Some(total - 7),
        output_tokens: Some(7),
        total_tokens: total,
        cached_input_tokens: None,
        reasoning_tokens: None,
    })
}

struct Shared(Arc<Provider>);

#[async_trait]
impl ModelProvider for Shared {
    fn id(&self) -> &'static str {
        "aside-fixture"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let state = &self.0;
        state.requests.lock().unwrap().push(request.clone());
        let mut events = Vec::new();
        if is_aside(&request) {
            let broke = state
                .breaks
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                    left.checked_sub(1)
                })
                .is_ok();
            if broke {
                return Err(ProviderError::PreDispatchConnection);
            }
            events.extend(state.aside.lock().unwrap().drain(..));
        } else if request.tool_exchanges.is_empty() {
            events.push(ProviderEvent::ToolCall(ModelToolCall {
                id: "read-one".into(),
                name: "read_text".into(),
                arguments: r#"{"path":"note.txt"}"#.into(),
            }));
        } else {
            if state.holds.load(Ordering::SeqCst) {
                state.held.notify_one();
                state.go_on.notified().await;
            }
            events.push(ProviderEvent::Delta("The note says hello.".into()));
        }
        events.push(ProviderEvent::Completed);
        for event in events {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

struct Fixture {
    root: tempfile::TempDir,
    runtime: TestRuntime,
    provider: Arc<Provider>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("note.txt"), "hello").unwrap();
        let provider = Arc::new(Provider::default());
        let mut providers = ProviderRegistry::default();
        providers.register(Shared(provider.clone()));
        let workspace = WorkspaceManager::new(
            CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap(),
        );
        let runtime = test_runtime(
            Store::open_in_memory().unwrap(),
            providers,
            ToolRegistry::with_builtins(workspace.clone()),
            workspace,
        );
        configure_selected_provider(&runtime, "aside-fixture").await;
        Self {
            root,
            runtime,
            provider,
        }
    }

    async fn say(&self, prompt: &str) {
        self.runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: prompt.into(),
            })
            .await
            .expect("the run completes");
    }

    fn answers(&self, events: Vec<ProviderEvent>) {
        *self.provider.aside.lock().unwrap() = events;
    }

    async fn ask(
        &self,
        earlier: &[AsideTurn],
        question: &str,
    ) -> (Vec<String>, Result<AsideAnswer, RuntimeError>) {
        let mut heard = Vec::new();
        let answer = self
            .runtime
            .ask_aside(
                self.runtime.session_id(),
                earlier,
                question,
                &CancellationToken::new(),
                |news| {
                    heard.push(match news {
                        AsideNews::Thinking => "(thinks)".to_owned(),
                        AsideNews::Text(text) => text.to_owned(),
                        AsideNews::Again => "(again)".to_owned(),
                    });
                },
            )
            .await;
        (heard, answer)
    }

    fn asked(&self) -> Vec<ModelRequest> {
        let requests = self.provider.requests.lock().unwrap();
        requests
            .iter()
            .filter(|one| is_aside(one))
            .cloned()
            .collect()
    }

    fn stored(&self) -> String {
        let store = &self.runtime.store;
        serde_json::to_string(&store.export_session(self.runtime.session_id()).unwrap()).unwrap()
    }
}

fn text_of(request: &ModelRequest) -> String {
    serde_json::to_string(&request.history).unwrap()
}

#[tokio::test]
async fn an_answer_comes_in_parts_and_stays_out_of_the_chat() {
    let fixture = Fixture::new().await;
    fixture.say("Read note.txt.").await;
    let before = fixture.stored();
    let mut events = fixture.runtime.subscribe();
    fixture.answers(vec![
        ProviderEvent::ReasoningDelta("hm".into()),
        ProviderEvent::Delta("I read ".into()),
        ProviderEvent::Delta("note.txt.".into()),
        usage(1_007),
    ]);
    let (heard, answer) = fixture.ask(&[], QUESTION).await;
    let answer = answer.unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(heard, ["(thinks)", "I read ", "note.txt."]);
    assert_eq!(answer.text, "I read note.txt.");
    assert_eq!(answer.tokens, Some(1_007));

    // It starts like the chat's own request, so a cache has most of it.
    let requests = fixture.provider.requests.lock().unwrap().clone();
    let (chat, aside) = (&requests[0], &fixture.asked()[0]);
    assert_eq!(aside.tools, chat.tools);
    assert!(!aside.tools.is_empty());
    assert_eq!(aside.model, chat.model);
    assert!(aside.prompt.ends_with(QUESTION));
    assert!(text_of(aside).contains("Read note.txt."));
    assert!(text_of(aside).contains("The note says hello."));

    // Only what it used is on record.
    let counted = drain_events(&mut events).into_iter().any(|event| {
        matches!(event, AppEvent::CompactionUsageRecorded { purpose: SideWork::Aside, usage, .. }
                if usage.total_tokens == 1_007)
    });
    assert!(counted);
    let after = fixture.stored();
    assert_ne!(before, after);
    assert!(!after.contains(QUESTION) && !after.contains("I read note.txt"));
    let work = fixture
        .runtime
        .session_work(fixture.runtime.session_id())
        .unwrap();
    assert_eq!(work.runs.len(), 1);
    assert_eq!(work.requests.last().unwrap().side, Some(SideWork::Aside));

    fixture.say("Thanks.").await;
    let requests = fixture.provider.requests.lock().unwrap().clone();
    assert!(!text_of(requests.last().unwrap()).contains(QUESTION));
}

#[tokio::test]
async fn a_question_while_a_run_works_knows_what_the_run_did() {
    let fixture = Fixture::new().await;
    fixture.provider.holds.store(true, Ordering::SeqCst);
    fixture.answers(vec![ProviderEvent::Delta("Reading the note.".into())]);
    let (_, answer) = tokio::join!(fixture.say("Read note.txt."), async {
        fixture.provider.held.notified().await;
        let (_, answer) = fixture.ask(&[], "What are you doing?").await;
        fixture.provider.go_on.notify_one();
        answer
    });
    assert_eq!(
        answer.unwrap_or_else(|error| panic!("{error}")).text,
        "Reading the note."
    );
    let asked = fixture.asked();
    let history = &asked[0].history;
    assert_eq!(history[0].role, ModelMessageRole::User);
    assert_eq!(history[0].content, "Read note.txt.");
    let exchange = history[1]
        .tool_exchange
        .as_ref()
        .expect("the finished call");
    assert!(exchange.results[0].content.contains("hello"));
    // The run ended as it would have.
    assert!(fixture.stored().contains("The note says hello."));
    assert!(fixture.runtime.runs_so_far.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_tool_call_in_the_answer_is_never_run() {
    let fixture = Fixture::new().await;
    fixture.say("Read note.txt.").await;
    let call = || {
        ProviderEvent::ToolCall(ModelToolCall {
            id: "write".into(),
            name: "write_text".into(),
            arguments: r#"{"path":"made.txt","content":"x"}"#.into(),
        })
    };
    fixture.answers(vec![call()]);
    let (_, answer) = fixture.ask(&[], "Write a file.").await;
    let error = answer.err().expect("no answer").to_string();
    assert_eq!(
        error,
        "the answer needs a tool, and a question on the side has none"
    );
    // Words beside the call are an answer.
    fixture.answers(vec![ProviderEvent::Delta("I can not.".into()), call()]);
    let (_, answer) = fixture.ask(&[], "Write a file.").await;
    assert_eq!(answer.expect("an answer").text, "I can not.");
    assert!(!fixture.root.path().join("made.txt").exists());
}

#[tokio::test]
async fn a_talk_on_the_side_goes_on() {
    let fixture = Fixture::new().await;
    fixture.say("Read note.txt.").await;
    let earlier: Vec<_> = (0..12)
        .map(|n| AsideTurn {
            question: format!("question {n}"),
            answer: format!("answer {n}"),
        })
        .collect();
    fixture.answers(vec![ProviderEvent::Delta("Yes.".into())]);
    fixture.ask(&earlier, "And now?").await.1.ok().unwrap();
    let asked = fixture.asked();
    let text = text_of(&asked[0]);
    assert!(text.contains("question 11") && text.contains("answer 4"));
    assert!(!text.contains("question 3"));
    assert_eq!(asked[0].history.last().unwrap().content, "answer 11");
}

#[tokio::test]
async fn a_connection_that_breaks_is_tried_again() {
    let fixture = Fixture::new().await;
    fixture.say("Read note.txt.").await;
    fixture.provider.breaks.store(1, Ordering::SeqCst);
    fixture.answers(vec![ProviderEvent::Delta("Yes.".into())]);
    let (heard, answer) = fixture.ask(&[], QUESTION).await;
    assert_eq!(answer.ok().unwrap().text, "Yes.");
    assert_eq!(heard, ["(again)", "Yes."]);
}

#[tokio::test]
async fn it_keeps_to_the_limits() {
    let fixture = Fixture::new().await;
    fixture.say("Read note.txt.").await;
    for question in ["  ".to_owned(), "x".repeat(MAX_ASIDE_BYTES + 1)] {
        let answer = fixture.ask(&[], &question).await.1;
        assert!(matches!(answer, Err(RuntimeError::Aside(_))));
    }
    // Another project's chat, or none at all.
    let answer = fixture
        .runtime
        .ask_aside(
            SessionId::new_v4(),
            &[],
            QUESTION,
            &CancellationToken::new(),
            |_| {},
        )
        .await;
    assert!(answer.is_err());
    let stopped = CancellationToken::new();
    stopped.cancel();
    let session = fixture.runtime.session_id();
    let answer = fixture
        .runtime
        .ask_aside(session, &[], QUESTION, &stopped, |_| {})
        .await;
    assert!(matches!(
        answer,
        Err(RuntimeError::Aside("the question was taken back"))
    ));

    fixture.answers(vec![ProviderEvent::Delta("Yes.".into()), usage(5_000)]);
    fixture.ask(&[], QUESTION).await.1.ok().unwrap();
    fixture
        .runtime
        .store
        .set_provider_spend_limit(fixture.runtime.project_id, "aside-fixture", Some(4_000))
        .unwrap();
    let asked = fixture.asked().len();
    let answer = fixture.ask(&[], QUESTION).await.1;
    assert!(matches!(
        answer,
        Err(RuntimeError::SpendLimitReached { .. })
    ));
    assert_eq!(fixture.asked().len(), asked);
}
