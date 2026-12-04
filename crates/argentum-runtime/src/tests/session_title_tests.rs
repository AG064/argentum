// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use super::*;
use argentum_domain::model_tiers::{ModelStep, ModelTier, ModelTierSettings};
use argentum_providers::ProviderRequestValidation;
use serde_json::Value;
use std::collections::BTreeMap;

const FIRST_REPLY: &str = "Here is the first answer.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TitleMode {
    /// The title model names the session.
    Titled,
    /// The title model's request fails without a retry.
    Fails,
    /// The title model answers with nothing usable.
    Unusable,
}

#[derive(Debug)]
struct TitleProvider {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    mode: TitleMode,
}

fn titling(request: &ModelRequest) -> bool {
    serde_json::from_str::<Value>(&request.prompt)
        .is_ok_and(|value| value["purpose"] == "session_title")
}

#[async_trait]
impl ModelProvider for TitleProvider {
    fn id(&self) -> &'static str {
        "title-fixture"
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
            exact_input_tokens: Some(if titling(request) { 300 } else { 1800 }),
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
        self.requests.lock().unwrap().push(request.clone());
        if !titling(&request) {
            sender
                .send(ProviderEvent::Delta(FIRST_REPLY.into()))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
            return sender
                .send(ProviderEvent::Completed)
                .await
                .map_err(|_| ProviderError::ConsumerClosed);
        }
        if self.mode == TitleMode::Fails {
            return Err(ProviderError::Api("fixture refused the title".into()));
        }
        sender
            .send(ProviderEvent::UsageObservation(
                argentum_domain::goal_accounting::ObservedUsage {
                    input_tokens: Some(300),
                    output_tokens: Some(6),
                    total_tokens: 306,
                    cached_input_tokens: None,
                    reasoning_tokens: None,
                },
            ))
            .await
            .map_err(|_| ProviderError::ConsumerClosed)?;
        let text = if self.mode == TitleMode::Unusable {
            "   \n  ".to_owned()
        } else {
            "**Fixed parser crash.**".to_owned()
        };
        sender
            .send(ProviderEvent::Delta(text))
            .await
            .map_err(|_| ProviderError::ConsumerClosed)?;
        sender
            .send(ProviderEvent::Completed)
            .await
            .map_err(|_| ProviderError::ConsumerClosed)
    }
}

struct Fixture {
    _root: tempfile::TempDir,
    runtime: TestRuntime,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

impl Fixture {
    async fn new(mode: TitleMode) -> Self {
        let root = tempfile::tempdir().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut providers = ProviderRegistry::default();
        providers.register(TitleProvider {
            requests: requests.clone(),
            mode,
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
        configure_selected_provider(&runtime, "title-fixture").await;
        runtime
            .declare_model_budget("title-fixture", [8192, 8192, 2048, 512, 128])
            .unwrap();
        Self {
            _root: root,
            runtime,
            requests,
        }
    }

    /// Turns titles on, with or without a Titles tier on `model`.
    async fn titles(&self, tier_model: Option<&str>) {
        let profile = self
            .runtime
            .store
            .provider_profiles(self.runtime.project_id)
            .unwrap()
            .into_iter()
            .find(|profile| profile.id == "title-fixture")
            .unwrap();
        let mut tiers = Vec::new();
        let mut steps = BTreeMap::new();
        if let Some(model) = tier_model {
            self.runtime.model_context_windows.lock().unwrap().insert(
                (
                    profile.id.clone(),
                    profile_context_binding(&profile),
                    model.into(),
                ),
                2_000_000,
            );
            tiers.push(ModelTier {
                name: "cheap".into(),
                profile_id: "title-fixture".into(),
                model: model.into(),
            });
            steps.insert(ModelStep::Titles, "cheap".into());
        }
        self.runtime
            .dispatch(AppCommand::SaveModelTiers {
                settings: ModelTierSettings {
                    tiers,
                    steps,
                    session_titles: true,
                },
            })
            .await
            .expect("saved titles setting");
    }

    async fn run_first_prompt(&self) {
        self.runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: "Why does the parser crash on empty input?".into(),
            })
            .await
            .expect("the first run completes");
    }

    fn session_title(&self) -> String {
        self.runtime
            .store
            .workspace_snapshot(self.runtime.project_id)
            .unwrap()
            .sessions
            .first()
            .expect("one session")
            .title
            .clone()
    }
}

fn title_models(requests: &[ModelRequest]) -> Vec<String> {
    requests
        .iter()
        .filter(|request| titling(request))
        .map(|request| request.model.clone())
        .collect()
}

#[tokio::test]
async fn titles_stay_from_the_first_prompt_when_the_setting_is_off() {
    let fixture = Fixture::new(TitleMode::Titled).await;
    let mut events = fixture.runtime.subscribe();
    fixture.run_first_prompt().await;
    assert_eq!(
        fixture.session_title(),
        "Why does the parser crash on empty input?"
    );
    assert!(title_models(&fixture.requests.lock().unwrap()).is_empty());
    let events = drain_events(&mut events);
    assert!(!events
        .iter()
        .any(|e| matches!(e, AppEvent::SessionTitleKept { .. })));
}

#[tokio::test]
async fn a_model_writes_the_title_on_the_side_tier_and_its_usage_is_attributed_to_it() {
    let fixture = Fixture::new(TitleMode::Titled).await;
    fixture.titles(Some("side-model")).await;
    let mut events = fixture.runtime.subscribe();
    fixture.run_first_prompt().await;
    assert_eq!(fixture.session_title(), "Fixed parser crash");
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(title_models(&requests), vec!["side-model".to_owned()]);
    let title_request = requests.iter().find(|r| titling(r)).unwrap();
    assert!(title_request.tools.is_empty() && title_request.tool_exchanges.is_empty());
    assert!(title_request.prompt.contains(FIRST_REPLY));
    assert!(title_request.prompt.contains("parser crash on empty input"));
    drop(requests);
    let events = drain_events(&mut events);
    assert!(events.iter().any(|e| matches!(
        e,
        AppEvent::CompactionUsageRecorded { model, usage, .. }
            if model == "side-model" && usage.total_tokens == 306
    )));
    assert!(!events
        .iter()
        .any(|e| matches!(e, AppEvent::SessionTitleKept { .. })));
}

#[tokio::test]
async fn with_no_titles_tier_the_selected_model_writes_the_title() {
    let fixture = Fixture::new(TitleMode::Titled).await;
    fixture.titles(None).await;
    fixture.run_first_prompt().await;
    assert_eq!(fixture.session_title(), "Fixed parser crash");
    assert_eq!(
        title_models(&fixture.requests.lock().unwrap()),
        vec!["test-model".to_owned()]
    );
}

#[tokio::test]
async fn a_failed_title_request_keeps_the_prompt_title_and_logs_why() {
    let fixture = Fixture::new(TitleMode::Fails).await;
    fixture.titles(None).await;
    let mut events = fixture.runtime.subscribe();
    fixture.run_first_prompt().await;
    assert_eq!(
        fixture.session_title(),
        "Why does the parser crash on empty input?"
    );
    let events = drain_events(&mut events);
    let reason = events.iter().find_map(|e| match e {
        AppEvent::SessionTitleKept { reason, .. } => Some(reason.clone()),
        _ => None,
    });
    let reason = reason.expect("the kept title is logged");
    assert!(reason.contains("kept"));
    // The reason names no model output and no prompt text.
    assert!(!reason.contains("parser"));
    assert!(!events
        .iter()
        .any(|e| matches!(e, AppEvent::RunError { .. })));
}

#[tokio::test]
async fn an_unusable_title_reply_keeps_the_prompt_title() {
    let fixture = Fixture::new(TitleMode::Unusable).await;
    fixture.titles(None).await;
    let mut events = fixture.runtime.subscribe();
    fixture.run_first_prompt().await;
    assert_eq!(
        fixture.session_title(),
        "Why does the parser crash on empty input?"
    );
    let events = drain_events(&mut events);
    assert!(events.iter().any(|e| matches!(
        e,
        AppEvent::SessionTitleKept { reason, .. } if reason.contains("not a usable title")
    )));
}

#[tokio::test]
async fn only_the_first_reply_sends_a_title_request_when_titles_are_on() {
    let fixture = Fixture::new(TitleMode::Titled).await;
    fixture.titles(Some("side-model")).await;
    fixture.run_first_prompt().await;
    assert_eq!(
        title_models(&fixture.requests.lock().unwrap()),
        vec!["side-model".to_owned()]
    );
    let mut events = fixture.runtime.subscribe();
    fixture
        .runtime
        .dispatch(AppCommand::SubmitTask {
            prompt: "And now a follow-up question".into(),
        })
        .await
        .expect("the second run completes");
    // Still one title request in total: the second run sends none.
    assert_eq!(
        title_models(&fixture.requests.lock().unwrap()),
        vec!["side-model".to_owned()]
    );
    let events = drain_events(&mut events);
    assert!(!events
        .iter()
        .any(|e| matches!(e, AppEvent::SessionTitleKept { .. })));
    // The title written by the first run is kept.
    assert_eq!(fixture.session_title(), "Fixed parser crash");
}
