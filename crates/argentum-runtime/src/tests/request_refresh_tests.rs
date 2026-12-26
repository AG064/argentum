// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the project tells the model can change while a request is being made. The
//! request that is sent has what counts then, and the run goes on.

use super::*;

/// Changes the instructions of the project while a request is checked, before it is
/// sent.
#[derive(Debug)]
struct ChangingProvider {
    file: std::path::PathBuf,
    /// How many more times it does that.
    changes: Arc<AtomicUsize>,
    checked: Arc<AtomicUsize>,
    sent: Arc<Mutex<Vec<ModelRequest>>>,
}

#[async_trait]
impl ModelProvider for ChangingProvider {
    fn id(&self) -> &'static str {
        "changing"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn validate_prepared_request(
        &self,
        prepared: &argentum_providers::PreparedProviderRequest,
    ) -> Result<argentum_providers::ProviderRequestValidation, ProviderError> {
        let number = self.checked.fetch_add(1, Ordering::SeqCst) + 1;
        let left = |left: usize| left.checked_sub(1);
        let changes = &self.changes;
        if changes
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, left)
            .is_ok()
        {
            std::fs::write(&self.file, format!("INSTRUCTION-{number}.\n")).unwrap();
        }
        self.validate_request(prepared.request()).await
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.sent.lock().unwrap().push(request);
        for event in [
            ProviderEvent::Delta("Done.".into()),
            ProviderEvent::Completed,
        ] {
            let sent = sender.send(event).await;
            sent.map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

async fn run(changes: usize) -> (Result<(), String>, Vec<ModelRequest>) {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("AGENTS.md");
    std::fs::write(&file, "INSTRUCTION-0.\n").unwrap();
    let sent = Arc::new(Mutex::new(Vec::new()));
    let mut providers = ProviderRegistry::default();
    providers.register(ChangingProvider {
        file,
        changes: Arc::new(AtomicUsize::new(changes)),
        checked: Arc::default(),
        sent: sent.clone(),
    });
    let workspace = WorkspaceManager::new(
        CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap(),
    );
    let tools = ToolRegistry::with_builtins(workspace.clone());
    let store = Store::open_in_memory().unwrap();
    let runtime = test_runtime(store, providers, tools, workspace);
    configure_selected_provider(&runtime, "changing").await;
    let budget = [32_000, 32_000, 2048, 1024, 128];
    runtime.declare_model_budget("changing", budget).unwrap();
    let task = AppCommand::SubmitTask {
        prompt: "Hello".into(),
    };
    let ended = runtime.dispatch(task).await;
    let sent = sent.lock().unwrap().clone();
    (ended.map(drop).map_err(|error| error.to_string()), sent)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_is_made_again_when_the_instructions_changed() {
    let (ended, sent) = run(2).await;
    assert_eq!(ended, Ok(()));
    let system = sent[0].system.as_deref().unwrap();
    assert!(system.contains("INSTRUCTION-2"), "{system}");
    assert!(!system.contains("INSTRUCTION-0") && !system.contains("INSTRUCTION-1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn instructions_that_never_stand_still_end_the_run() {
    let (ended, sent) = run(1_000).await;
    assert_eq!(
        ended,
        Err("instruction_context_refresh_required".to_owned())
    );
    assert!(sent.is_empty(), "an outdated request was sent");
}
