// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Learning from corrections through the runtime, with a model that reads the CI
//! file only when its instructions say so.

use super::*;
use argentum_domain::learning::{example_cases, LearningState};
use argentum_domain::modules::LEARNING_CAPABILITY;
use argentum_providers::ProviderRequestValidation;
use serde_json::Value;

const GOOD: &str = "Read the CI configuration before you name a command.";

#[derive(Debug)]
struct Player(Arc<Mutex<Vec<ModelRequest>>>);

#[async_trait]
impl ModelProvider for Player {
    fn id(&self) -> &'static str {
        "learning-fixture"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn capability_runtime_evidence(&self) -> Result<Option<String>, ProviderError> {
        Ok(Some("fixture-loaded-runtime".into()))
    }
    async fn validate_request(
        &self,
        request: &ModelRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        Ok(ProviderRequestValidation {
            exact_input_tokens: Some(500),
            context_tokens: Some(8192),
            output_limit: request.output_limit,
            representation_fingerprint: Some("fixture-final-template".into()),
            runtime_fingerprint: Some("fixture-loaded-runtime".into()),
        })
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.0.lock().unwrap().push(request.clone());
        let system = request.system.clone().unwrap_or_default();
        let prompt = serde_json::from_str::<Value>(&request.prompt).unwrap_or_default();
        let reply = if !prompt["corrections"].is_null() {
            GOOD.to_owned()
        } else if prompt["files"].is_null() {
            "Done".to_owned()
        } else if !system.contains(GOOD) {
            "RUN make".to_owned()
        } else {
            let ci = prompt["files"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .find(|path| path.ends_with(".yml"))
                .unwrap();
            match prompt["opened"][ci].as_str() {
                None => format!("OPEN {ci}"),
                Some(text) => text
                    .lines()
                    .rfind(|line| line.contains("- "))
                    .map(|line| {
                        line.trim()
                            .trim_start_matches("- ")
                            .trim_start_matches("run: ")
                    })
                    .map(|command| format!("RUN {command}"))
                    .unwrap(),
            }
        };
        for event in [ProviderEvent::Delta(reply), ProviderEvent::Completed] {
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
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

impl Fixture {
    async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".github/workflows")).unwrap();
        std::fs::write(
            root.path().join(".github/workflows/ci.yml"),
            "jobs:\n  a:\n    steps:\n      - run: just verify\n",
        )
        .unwrap();
        std::fs::write(root.path().join("README.md"), "Run make.\n").unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut providers = ProviderRegistry::default();
        providers.register(Player(requests.clone()));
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
        configure_selected_provider(&runtime, "learning-fixture").await;
        runtime
            .declare_model_budget("learning-fixture", [8192, 8192, 2048, 512, 128])
            .unwrap();
        Self {
            root,
            runtime,
            requests,
        }
    }

    async fn turn(&self, enabled: bool) {
        self.runtime
            .dispatch(AppCommand::SetHarnessCapabilityEnabled {
                capability_id: LEARNING_CAPABILITY.into(),
                enabled,
            })
            .await
            .unwrap();
    }

    /// Sends one command and returns the last state, notice and refusal.
    async fn send(&self, command: AppCommand) -> (LearningState, String, bool) {
        let mut events = self.runtime.subscribe();
        self.runtime.dispatch(command).await.unwrap();
        drain_events(&mut events)
            .into_iter()
            .filter_map(|event| match event {
                AppEvent::LearningSnapshot {
                    state,
                    notice,
                    refused,
                    operation: None,
                    ..
                } => Some((*state, notice.unwrap_or_default(), refused)),
                _ => None,
            })
            .next_back()
            .expect("learning state")
    }

    async fn system_of_a_run(&self) -> String {
        self.requests.lock().unwrap().clear();
        self.runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: "hello".into(),
            })
            .await
            .unwrap();
        let requests = self.requests.lock().unwrap();
        requests[0].system.clone().unwrap_or_default()
    }
}

#[tokio::test]
async fn a_correction_becomes_a_tested_version_that_can_be_used_and_undone() {
    let fixture = Fixture::new().await;
    let add = || AppCommand::AddCorrection {
        correction: "Look at CI first".into(),
        expected: vec!["just verify".into()],
    };
    let (state, _, refused) = fixture.send(add()).await;
    assert!(refused && state.cases.is_empty(), "the module starts off");

    fixture.turn(true).await;
    let (state, _, refused) = fixture.send(add()).await;
    assert!(!refused);
    assert_eq!(state.cases[0].files.len(), 2);
    assert!(
        fixture.requests.lock().unwrap().is_empty(),
        "nothing was sent"
    );

    let (state, ..) = fixture.send(AppCommand::DraftWorkflow { text: None }).await;
    let version = state.revisions[0].id;
    assert_eq!(state.revisions[0].text, GOOD);
    assert!(state.current.is_none(), "a proposal is not in use");
    let (_, _, refused) = fixture
        .send(AppCommand::ApproveWorkflow {
            revision_id: version,
            accept_regressions: true,
        })
        .await;
    assert!(refused, "not compared yet");

    let (state, notice, refused) = fixture
        .send(AppCommand::CompareWorkflow {
            revision_id: version,
        })
        .await;
    assert!(!refused, "{notice}");
    let comparison = state.revisions[0].comparison.clone().unwrap();
    assert_eq!(comparison.results.len(), 1 + example_cases().len());
    assert_eq!(comparison.improved(), comparison.results.len(), "{notice}");
    assert_eq!(comparison.regressed(), 0);
    assert_eq!(
        comparison.results.iter().filter(|r| r.unseen).count(),
        example_cases().len(),
        "projects the proposal was not written from"
    );
    assert!(comparison.after_cost.requests > comparison.before_cost.requests);
    assert!(fixture
        .requests
        .lock()
        .unwrap()
        .iter()
        .all(|request| request.tools.is_empty()));

    assert!(!fixture.system_of_a_run().await.contains(GOOD));
    // Only the local owner can put it into use.
    let approve = AppCommand::ApproveWorkflow {
        revision_id: version,
        accept_regressions: false,
    };
    assert!(matches!(
        fixture.runtime.runtime.dispatch(approve.clone()).await,
        Err(RuntimeError::LocalAuthorityRequired)
    ));
    let (state, ..) = fixture.send(approve).await;
    assert_eq!(state.current, Some(version));
    assert!(fixture.system_of_a_run().await.contains(GOOD));

    // Off means the usual workflow, and what was learned is kept.
    fixture.turn(false).await;
    assert!(!fixture.system_of_a_run().await.contains(GOOD));
    fixture.turn(true).await;
    let (state, ..) = fixture.send(AppCommand::RollBackWorkflow).await;
    assert!(state.current.is_none());
    assert!(!fixture.system_of_a_run().await.contains(GOOD));
}

#[tokio::test]
async fn a_correction_with_a_secret_or_without_project_files_is_refused() {
    let fixture = Fixture::new().await;
    fixture.turn(true).await;
    let secret = format!("export API_KEY=sk-{}", "a1B2c3D4".repeat(5));
    let (state, _, refused) = fixture
        .send(AppCommand::AddCorrection {
            correction: "Look at CI first".into(),
            expected: vec![secret],
        })
        .await;
    assert!(refused && state.cases.is_empty());
    std::fs::remove_dir_all(fixture.root.path().join(".github")).unwrap();
    std::fs::remove_file(fixture.root.path().join("README.md")).unwrap();
    let (state, _, refused) = fixture
        .send(AppCommand::AddCorrection {
            correction: "Look at CI first".into(),
            expected: vec!["just verify".into()],
        })
        .await;
    assert!(refused && state.cases.is_empty());
}
