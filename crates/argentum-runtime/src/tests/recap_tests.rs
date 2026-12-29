// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::*;
use argentum_domain::{
    goal_accounting::ObservedUsage,
    now,
    recap::{Recap, RecapAfter},
    session_work::SideWork,
    ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId,
};
use tokio::sync::Notify;

const RECAP: &str = "The parser is done. The tests are open.";

#[derive(Default)]
struct Provider {
    requests: Mutex<Vec<ModelRequest>>,
    says: Mutex<String>,
    holds: std::sync::atomic::AtomicBool,
    held: Notify,
    go_on: Notify,
}

struct Shared(Arc<Provider>);

#[async_trait]
impl ModelProvider for Shared {
    fn id(&self) -> &'static str {
        "recap-fixture"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.0.requests.lock().unwrap().push(request);
        if self.0.holds.load(Ordering::SeqCst) {
            self.0.held.notify_one();
            self.0.go_on.notified().await;
        }
        let says = self.0.says.lock().unwrap().clone();
        let usage = ObservedUsage {
            input_tokens: Some(500),
            output_tokens: Some(7),
            total_tokens: 507,
            cached_input_tokens: None,
            reasoning_tokens: None,
        };
        for event in [
            ProviderEvent::Delta(says),
            ProviderEvent::UsageObservation(usage),
            ProviderEvent::Completed,
        ] {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    runtime: TestRuntime,
    provider: Arc<Provider>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let provider = Arc::new(Provider::default());
        *provider.says.lock().unwrap() = RECAP.into();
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
        configure_selected_provider(&runtime, "recap-fixture").await;
        Self {
            _root: root,
            runtime,
            provider,
        }
    }

    fn selected(&self) -> String {
        let profile = self
            .runtime
            .store
            .selected_provider_profile(self.runtime.project_id);
        profile.unwrap().unwrap().id
    }

    /// A message and its answer, that long ago.
    fn said(&self, ask: &str, answer: &str, hours: i64, profile: &str) -> RunId {
        let run = RunId::new_v4();
        for (role, text) in [
            (ConversationRole::User, ask),
            (ConversationRole::Assistant, answer),
        ] {
            let theirs = role == ConversationRole::Assistant;
            self.runtime
                .store
                .append_conversation_message(&ConversationMessage {
                    id: MessageId::new_v4(),
                    project_id: self.runtime.project_id,
                    session_id: self.runtime.session_id(),
                    run_id: run,
                    role,
                    text: text.into(),
                    reasoning: String::new(),
                    usage: None,
                    profile_id: if theirs {
                        profile.into()
                    } else {
                        String::new()
                    },
                    model: if theirs && !profile.is_empty() {
                        "model".into()
                    } else {
                        String::new()
                    },
                    status: ConversationMessageStatus::Complete,
                    created_at: now() - time::Duration::hours(hours),
                })
                .unwrap();
        }
        run
    }

    async fn recap(&self, asked: bool) -> Result<Option<Recap>, RuntimeError> {
        self.runtime
            .make_recap(self.runtime.session_id(), asked, &CancellationToken::new())
            .await
    }

    fn requests(&self) -> Vec<ModelRequest> {
        self.provider.requests.lock().unwrap().clone()
    }

    fn shown(&self) -> Option<Recap> {
        let (project, session) = (self.runtime.project_id, self.runtime.session_id());
        let chat = self.runtime.store.conversation_snapshot(project, session);
        chat.unwrap().recap
    }
}

/// Enough that a recap is worth it.
fn long(word: &str) -> String {
    format!("{word} ").repeat(400)
}

#[tokio::test]
async fn a_recap_sums_up_the_chat_and_stays_out_of_it() {
    let fixture = Fixture::new().await;
    assert!(fixture.recap(true).await.is_err(), "nothing was said");
    assert!(fixture.requests().is_empty());

    let hidden = fixture.said("The secret plan", "It is kept back", 2, "");
    let session = fixture.runtime.session_id();
    fixture
        .runtime
        .keep_from_model(session, hidden, true)
        .unwrap();
    let run = fixture.said("Write the parser", "The parser works", 1, "");
    let mut events = fixture.runtime.subscribe();
    let recap = fixture.recap(true).await.unwrap().expect("a recap");
    assert_eq!((recap.text.as_str(), recap.after), (RECAP, run));
    assert_eq!(fixture.shown(), Some(recap));

    let request = fixture.requests().pop().unwrap();
    assert!(request.tools.is_empty() && request.history.is_empty());
    assert!(request.prompt.contains("Write the parser"));
    assert!(request.prompt.contains("The parser works"));
    assert!(!request.prompt.contains("secret plan") && !request.prompt.contains("kept back"));
    let counted = drain_events(&mut events).into_iter().any(|event| {
        matches!(event, AppEvent::CompactionUsageRecorded { purpose: SideWork::Recap, usage, .. }
                if usage.total_tokens == 507)
    });
    assert!(counted);

    // The model does not read it with the next message, which ends it.
    fixture
        .runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "Go on".into(),
        })
        .await
        .unwrap();
    let request = serde_json::to_string(&fixture.requests().pop().unwrap().history).unwrap();
    assert!(request.contains("The parser works") && !request.contains("tests are open"));
    assert_eq!(fixture.shown(), None);
}

#[tokio::test]
async fn coming_back_makes_one_when_it_is_time_and_worth_it() {
    let fixture = Fixture::new().await;
    let selected = fixture.selected();
    fixture.said("Hi", "Hello", 9, &selected);
    assert_eq!(fixture.recap(false).await.unwrap(), None, "it is short");
    fixture.said("Write the parser", &long("parser"), 2, &selected);
    assert_eq!(fixture.recap(false).await.unwrap(), None, "it is recent");

    let set = |hours| {
        let after = RecapAfter::hours(hours).unwrap();
        fixture
            .runtime
            .dispatch(AppCommand::SetRecapAfter { after })
    };
    set(0).await.unwrap();
    assert_eq!(fixture.recap(false).await.unwrap(), None, "it is off");
    assert!(fixture.requests().is_empty());
    set(1).await.unwrap();
    assert!(fixture.recap(false).await.unwrap().is_some());

    // Closed, it does not come back by itself.
    let session_id = fixture.runtime.session_id();
    let close = AppCommand::CloseRecap { session_id };
    fixture.runtime.dispatch(close).await.unwrap();
    assert_eq!(fixture.shown(), None);
    assert_eq!(fixture.recap(false).await.unwrap(), None);
    assert_eq!(fixture.requests().len(), 1);
    assert!(fixture.recap(true).await.unwrap().is_some());
}

#[tokio::test]
async fn another_provider_does_not_get_the_chat_by_itself() {
    let fixture = Fixture::new().await;
    fixture.said("Write the parser", &long("parser"), 9, "somewhere-else");
    assert_eq!(fixture.recap(false).await.unwrap(), None);
    assert!(fixture.requests().is_empty());
    // The owner can ask it, as with a message.
    assert!(fixture.recap(true).await.unwrap().is_some());
}

#[tokio::test]
async fn only_a_recap_that_was_asked_for_says_why_it_failed() {
    let fixture = Fixture::new().await;
    let selected = fixture.selected();
    fixture.said("Write the parser", &long("parser"), 9, &selected);
    fixture.provider.says.lock().unwrap().clear();
    let mut events = fixture.runtime.subscribe();
    let session_id = fixture.runtime.session_id();
    let told = |events: &mut _| {
        drain_events(events)
            .into_iter()
            .find_map(|event| match event {
                AppEvent::RecapChanged { problem, .. } => Some(problem),
                _ => None,
            })
    };
    let make = |asked| AppCommand::MakeRecap { session_id, asked };
    for _ in 0..2 {
        fixture.runtime.dispatch(make(false)).await.unwrap();
        assert_eq!(told(&mut events), None);
    }
    assert_eq!(fixture.requests().len(), 1, "it is not tried again");
    fixture.runtime.dispatch(make(true)).await.unwrap();
    let why = told(&mut events).expect("an answer").expect("a reason");
    assert_eq!(why, "the model wrote no recap");
}

#[tokio::test]
async fn asking_while_one_is_made_waits_for_that_one() {
    let fixture = Fixture::new().await;
    let selected = fixture.selected();
    fixture.said("Write the parser", &long("parser"), 9, &selected);
    fixture.provider.says.lock().unwrap().clear();
    fixture.provider.holds.store(true, Ordering::SeqCst);
    let mut events = fixture.runtime.subscribe();
    let session_id = fixture.runtime.session_id();
    let make = |asked| {
        fixture
            .runtime
            .dispatch(AppCommand::MakeRecap { session_id, asked })
    };
    let (by_itself, ()) = tokio::join!(make(false), async {
        fixture.provider.held.notified().await;
        make(true).await.unwrap();
        assert_eq!(fixture.requests().len(), 1);
        fixture.provider.go_on.notify_one();
    });
    by_itself.unwrap();
    // Nobody would have heard of this failure otherwise.
    let told = drain_events(&mut events).into_iter().any(|event| {
        matches!(
            event,
            AppEvent::RecapChanged {
                problem: Some(_),
                ..
            }
        )
    });
    assert!(told);
}
