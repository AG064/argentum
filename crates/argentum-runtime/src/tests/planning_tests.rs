// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A plan first, by one model, and then the work, by another one of another provider.

use super::*;
use argentum_domain::model_tiers::ChosenModel;
use argentum_domain::session_work::ChatPlan;
use serde_json::json;

/// Plays what it is given, one part for each request, and keeps the requests.
#[derive(Debug)]
struct Scripted {
    id: &'static str,
    parts: Mutex<Vec<ProviderEvent>>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

#[async_trait]
impl ModelProvider for Scripted {
    fn id(&self) -> &'static str {
        self.id
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id)
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.requests.lock().unwrap().push(request);
        let part = {
            let mut parts = self.parts.lock().unwrap();
            if parts.is_empty() {
                ProviderEvent::Delta("Done".into())
            } else {
                parts.remove(0)
            }
        };
        for event in [part, ProviderEvent::Completed] {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

fn call(name: &str, arguments: serde_json::Value) -> ProviderEvent {
    ProviderEvent::ToolCall(ModelToolCall {
        id: format!("call-{name}"),
        name: name.into(),
        arguments: arguments.to_string(),
    })
}

struct Stage {
    root: tempfile::TempDir,
    runtime: TestRuntime,
    planner: Arc<Mutex<Vec<ModelRequest>>>,
    worker: Arc<Mutex<Vec<ModelRequest>>>,
}

/// Two providers. The worker is the selected one, and everything is allowed.
async fn stage(plans: Vec<ProviderEvent>, works: Vec<ProviderEvent>) -> Stage {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "as it was\n").unwrap();
    let (planner, worker) = (Arc::default(), Arc::default());
    let mut providers = ProviderRegistry::default();
    for (id, parts, requests) in [("planner", plans, &planner), ("worker", works, &worker)] {
        providers.register(Scripted {
            id,
            parts: Mutex::new(parts),
            requests: Arc::clone(requests),
        });
    }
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
    for id in ["planner", "worker"] {
        configure_selected_provider(&runtime, id).await;
        let profile = runtime
            .store
            .selected_provider_profile(runtime.project_id)
            .unwrap()
            .unwrap();
        let models = ["test-model", "thinker"].map(|model| DomainProviderModel {
            id: model.into(),
            label: model.into(),
            context_window_tokens: Some(400_000),
            ..DomainProviderModel::default()
        });
        runtime
            .replace_profile_model_contexts(&profile, &models)
            .unwrap();
        runtime
            .declare_model_budget(id, [400_000, 390_000, 8192, 4096, 1024])
            .unwrap();
    }
    runtime
        .dispatch(AppCommand::SelectExecutionProfile {
            profile_id: "full-access".into(),
        })
        .await
        .unwrap();
    Stage {
        root,
        runtime,
        planner,
        worker,
    }
}

impl Stage {
    async fn plan_first(&self, on: bool) {
        self.runtime
            .dispatch(AppCommand::SetPlanFirst {
                session_id: self.runtime.session_id(),
                on,
            })
            .await
            .unwrap();
    }

    async fn plan_with(&self, profile: &str, model: &str) {
        self.runtime
            .dispatch(AppCommand::SetPlanModel {
                model: Some(ChosenModel {
                    profile_id: profile.into(),
                    model: model.into(),
                }),
            })
            .await
            .unwrap();
    }

    async fn say(&self, prompt: &str) {
        self.runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: prompt.into(),
            })
            .await
            .unwrap();
    }

    fn notes(&self) -> String {
        std::fs::read_to_string(self.root.path().join("notes.txt")).unwrap()
    }

    fn plan(&self) -> Option<ChatPlan> {
        let id = self.runtime.session_id();
        self.runtime.conversation_snapshot(id).unwrap().plan
    }

    fn last_run(&self) -> RunId {
        let id = self.runtime.session_id();
        let chat = self.runtime.conversation_snapshot(id).unwrap();
        chat.messages.last().unwrap().run_id
    }
}

fn tools(request: &ModelRequest) -> Vec<&str> {
    request
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect()
}

fn write() -> ProviderEvent {
    call(
        "write_text",
        json!({"path": "changed.txt", "content": "changed\n"}),
    )
}

#[tokio::test]
async fn one_model_plans_and_changes_nothing_and_another_one_works() {
    let stage = stage(
        vec![
            call("read_text", json!({"path": "notes.txt"})),
            write(),
            call(
                "execute_shell",
                json!({"command": "echo no > changed.txt", "timeout_ms": 5000}),
            ),
            call(
                "update_plan",
                json!({"steps": [{"title": "a", "status": "pending"}]}),
            ),
            call("remember", json!({"note": "no"})),
            ProviderEvent::Delta("1. Change the notes".into()),
        ],
        vec![write(), ProviderEvent::Delta("Changed".into())],
    )
    .await;
    let changed = stage.root.path().join("changed.txt");
    stage.plan_with("planner", "thinker").await;
    stage.plan_first(true).await;
    assert_eq!(stage.plan(), Some(ChatPlan::default()));
    stage.say("Change the notes").await;

    assert!(!changed.exists());
    assert_eq!(stage.notes(), "as it was\n");
    assert!(stage.worker.lock().unwrap().is_empty());
    let ready = stage.last_run();
    assert_eq!(stage.plan(), Some(ChatPlan { ready: Some(ready) }));
    {
        let asked = stage.planner.lock().unwrap();
        assert_eq!(asked.len(), 6);
        for request in asked.iter() {
            assert_eq!(request.model, "thinker");
            assert!(request.system.as_deref().unwrap().contains("only plans"));
            let offered = tools(request);
            assert!(offered.contains(&"read_text") && offered.contains(&"ask_user"));
            for other in ["write_text", "execute_shell", "update_plan", "remember"] {
                assert!(!offered.contains(&other), "{other}");
            }
        }
        let answers = &asked[5].tool_exchanges;
        assert!(answers[0].results[0].content.contains("as it was"));
        for refused in &answers[1..5] {
            assert!(refused.results[0].content.contains("only_planning"));
        }
    }
    // The limits of the provider's own default model are what they were.
    let planner = stage
        .runtime
        .store
        .provider_profiles(stage.runtime.project_id)
        .unwrap()
        .into_iter()
        .find(|profile| profile.id == "planner")
        .unwrap();
    assert!(stage
        .runtime
        .store
        .model_budget(stage.runtime.project_id, &planner)
        .unwrap()
        .is_some_and(|budget| budget.model == "test-model"));

    stage.plan_first(false).await;
    assert_eq!(stage.plan(), None);
    stage.say("Carry out the plan").await;
    assert!(changed.exists());
    assert_eq!(stage.planner.lock().unwrap().len(), 6);
    let asked = stage.worker.lock().unwrap();
    assert_eq!(asked[0].model, "test-model");
    assert!(tools(&asked[0]).contains(&"write_text"));
    assert!(!asked[0].system.as_deref().unwrap().contains("only plans"));
    let history = serde_json::to_string(&asked[0].history).unwrap();
    assert!(history.contains("1. Change the notes"));
}

#[tokio::test]
async fn the_chats_own_model_plans_unless_another_is_chosen() {
    let stage = stage(
        Vec::new(),
        vec![
            call(
                "ask_user",
                json!({"question": "Which notes?", "choices": ["All", "New"]}),
            ),
            write(),
            ProviderEvent::Delta("1. Change the new notes".into()),
        ],
    )
    .await;
    stage.plan_first(true).await;
    stage.say("Change the notes").await;
    // A question is not a plan yet.
    assert_eq!(stage.plan(), Some(ChatPlan::default()));
    stage.say("New").await;
    assert!(!stage.root.path().join("changed.txt").exists());
    let ready = stage.last_run();
    assert_eq!(stage.plan(), Some(ChatPlan { ready: Some(ready) }));
    // Another message asks for another plan, and the one before it is gone meanwhile.
    stage.say("Shorter").await;
    assert_ne!(stage.last_run(), ready);
    assert_eq!(
        stage.plan(),
        Some(ChatPlan {
            ready: Some(stage.last_run())
        })
    );
    assert!(stage.planner.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_model_for_plans_needs_a_provider_that_is_set_up() {
    let stage = stage(Vec::new(), Vec::new()).await;
    let kept = || {
        let project = stage.runtime.project_id;
        stage.runtime.store.plan_model(project).unwrap()
    };
    stage.plan_with("nobody", "thinker").await;
    assert_eq!(kept(), None);
    stage.plan_with("planner", "thinker").await;
    assert!(kept().is_some());
    // The provider is taken away later. Nothing is sent to another one instead.
    stage
        .runtime
        .dispatch(AppCommand::RemoveProviderProfile {
            provider_id: "planner".into(),
        })
        .await
        .unwrap();
    stage.plan_first(true).await;
    let refused = stage
        .runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "Change the notes".into(),
        })
        .await;
    assert!(
        matches!(refused, Err(RuntimeError::PlanModelMissing)),
        "{refused:?}"
    );
    assert!(stage.worker.lock().unwrap().is_empty());
    assert_eq!(stage.plan(), Some(ChatPlan::default()));
}
