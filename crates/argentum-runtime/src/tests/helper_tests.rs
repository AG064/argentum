// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Helpers read beside each other, work one after another, and never do more than
//! the run that started them.

use super::*;
use argentum_domain::helpers::{
    HELPERS_CAPABILITY, HELPER_TOOL, MAX_HELPERS_IN_RUN, SETTING_AT_ONCE, SETTING_MODEL,
};
use argentum_domain::modules::HELPERS;
use argentum_domain::session_work::SideWork;
use argentum_providers::ModelUsage;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::Notify;

type Answers = dyn Fn(&ModelRequest) -> Vec<ProviderEvent> + Send + Sync;

/// Answers each request with what a test says, and knows how many it answers at once.
struct Model {
    id: &'static str,
    answers: Arc<Answers>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    now: AtomicUsize,
    most: Arc<AtomicUsize>,
    /// Requests of helpers wait until this many are here.
    together: usize,
    all_here: Notify,
    /// Tells that a helper began, and holds it.
    held: Option<(Arc<Notify>, Arc<Notify>)>,
}

impl std::fmt::Debug for Model {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.id)
    }
}

fn of_helper(request: &ModelRequest) -> bool {
    request
        .system
        .as_deref()
        .is_some_and(|system| system.contains("You are a helper:"))
}

#[async_trait]
impl ModelProvider for Model {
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
        self.requests.lock().unwrap().push(request.clone());
        if of_helper(&request) {
            let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
            self.most.fetch_max(now, Ordering::SeqCst);
            if let Some((began, go)) = &self.held {
                began.notify_one();
                go.notified().await;
            }
            let first = request.tool_exchanges.is_empty();
            if first && self.together > 1 {
                if now >= self.together {
                    self.all_here.notify_waiters();
                } else {
                    let here = self.all_here.notified();
                    tokio::time::timeout(std::time::Duration::from_secs(10), here)
                        .await
                        .map_err(|_| ProviderError::InvalidResponse("alone".into()))?;
                }
            } else {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            self.now.fetch_sub(1, Ordering::SeqCst);
        }
        let mut events = (self.answers)(&request);
        if events.is_empty() {
            return Err(ProviderError::InvalidResponse("the provider broke".into()));
        }
        events.insert(
            0,
            ProviderEvent::Usage(ModelUsage {
                input_tokens: 100,
                output_tokens: 20,
                total_tokens: 120,
                cached_input_tokens: None,
                reasoning_tokens: None,
                context_window_tokens: Some(400_000),
            }),
        );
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

fn say(text: &str) -> Vec<ProviderEvent> {
    vec![ProviderEvent::Delta(text.into())]
}

fn call(id: &str, name: &str, arguments: Value) -> ProviderEvent {
    ProviderEvent::ToolCall(ModelToolCall {
        id: id.into(),
        name: name.into(),
        arguments: arguments.to_string(),
    })
}

fn helper(id: &str, brief: &str, work: bool) -> ProviderEvent {
    let title = format!("Title {id}");
    call(
        id,
        HELPER_TOOL,
        json!({"title": title, "brief": brief, "work": work}),
    )
}

struct Stage {
    root: tempfile::TempDir,
    runtime: TestRuntime,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    other: Arc<Mutex<Vec<ModelRequest>>>,
    most: Arc<AtomicUsize>,
}

struct Plan {
    together: usize,
    held: Option<(Arc<Notify>, Arc<Notify>)>,
    profile: &'static str,
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            together: 0,
            held: None,
            profile: "full-access",
        }
    }
}

/// Two providers that answer the same. "main" is the selected one.
async fn stage(
    plan: Plan,
    answers: impl Fn(&ModelRequest) -> Vec<ProviderEvent> + Send + Sync + 'static,
) -> Stage {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("notes.txt"), "the secret word is heron\n").unwrap();
    std::fs::write(root.path().join(".env"), "KEY=1\n").unwrap();
    let answers: Arc<Answers> = Arc::new(answers);
    let (requests, other) = (Arc::default(), Arc::default());
    let most = Arc::new(AtomicUsize::new(0));
    let mut providers = ProviderRegistry::default();
    for (id, kept) in [("other", &other), ("main", &requests)] {
        providers.register(Model {
            id,
            answers: Arc::clone(&answers),
            requests: Arc::clone(kept),
            now: AtomicUsize::new(0),
            most: Arc::clone(&most),
            together: plan.together,
            all_here: Notify::new(),
            held: plan.held.clone(),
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
    for id in ["other", "main"] {
        configure_selected_provider(&runtime, id).await;
        let profile = runtime
            .store
            .selected_provider_profile(runtime.project_id)
            .unwrap()
            .unwrap();
        let models = ["test-model", "small"].map(|model| DomainProviderModel {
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
            profile_id: plan.profile.into(),
        })
        .await
        .unwrap();
    let stage = Stage {
        root,
        runtime,
        requests,
        other,
        most,
    };
    stage.helpers(true).await;
    stage
}

impl Stage {
    async fn helpers(&self, enabled: bool) {
        self.runtime
            .dispatch(AppCommand::SetHarnessCapabilityEnabled {
                capability_id: HELPERS_CAPABILITY.into(),
                enabled,
            })
            .await
            .unwrap();
    }

    async fn settle(&self, key: &str, value: &str) {
        self.runtime
            .dispatch(AppCommand::SetModuleSetting {
                module_id: HELPERS.id.into(),
                key: key.into(),
                value: value.into(),
            })
            .await
            .unwrap();
    }

    fn task(&self) -> TaskSubmission {
        TaskSubmission {
            id: argentum_domain::TaskId::new_v4(),
            run_id: RunId::new_v4(),
            target: self.target(),
            prompt: "Do the task. ONLY_THE_CHAT_KNOWS".into(),
            skill: None,
            answer_contract: None,
        }
    }

    fn target(&self) -> SubmissionTarget {
        SubmissionTarget {
            project_id: self.runtime.project_id,
            session_id: self.runtime.session_id(),
            workspace: self.runtime.workspace.root().to_path_buf(),
        }
    }

    async fn run(&self) -> Vec<AppEvent> {
        let mut events = self.runtime.subscribe();
        self.runtime
            .submit_bound_task(self.task())
            .await
            .result
            .unwrap();
        drain_events(&mut events)
    }

    /// The requests of helpers, and those of the chat itself.
    fn asked(&self) -> (Vec<ModelRequest>, Vec<ModelRequest>) {
        let all = self.requests.lock().unwrap().clone();
        all.into_iter().partition(of_helper)
    }

    /// What the chat's last request says the calls before it gave back.
    fn results(&self) -> Vec<Value> {
        let (_, own) = self.asked();
        let last = own.last().unwrap();
        last.tool_exchanges
            .iter()
            .flat_map(|exchange| &exchange.results)
            .map(|result| serde_json::from_str(&result.content).unwrap())
            .collect()
    }

    fn history(&self) -> String {
        let session = self.runtime.session_id();
        let kept = self
            .runtime
            .project_working_context(session, None, 512 * 1024, true, Default::default())
            .unwrap();
        serde_json::to_string(&kept.messages).unwrap()
    }
}

fn traces(events: &[AppEvent], tool: &str) -> Vec<argentum_domain::ToolTrace> {
    events
        .iter()
        .filter_map(|event| match event {
            AppEvent::ToolFinished(trace) if trace.tool_id == tool => Some(trace.clone()),
            _ => None,
        })
        .collect()
}

/// The chat starts one helper that reads the notes and answers.
fn one_reader(request: &ModelRequest) -> Vec<ProviderEvent> {
    match (of_helper(request), request.tool_exchanges.len()) {
        (false, 0) => vec![helper("h", "Find the word in notes.txt", false)],
        (true, 0) => vec![call("r", "read_text", json!({"path": "notes.txt"}))],
        (true, _) => say("The word is heron, says notes.txt."),
        (false, _) => say("It is heron."),
    }
}

#[tokio::test]
async fn helpers_are_there_only_when_the_owner_turns_them_on() {
    let stage = stage(Plan::default(), one_reader).await;
    let offered = |stage: &Stage| {
        let tools = stage.runtime.model_tool_definitions().unwrap();
        tools.iter().any(|tool| tool.name == HELPER_TOOL)
    };
    assert!(offered(&stage));
    stage.helpers(false).await;
    assert!(!offered(&stage));
    // A model that calls it anyway gets a plain answer, and nothing is sent.
    stage.run().await;
    assert!(stage.asked().0.is_empty());
    assert_eq!(stage.results()[0]["state"], "not_started");
}

#[tokio::test]
async fn a_helper_knows_only_its_brief_and_gives_back_its_answer() {
    let stage = stage(Plan::default(), one_reader).await;
    let events = stage.run().await;
    let (helpers, own) = stage.asked();
    assert_eq!((helpers.len(), own.len()), (2, 2));
    for request in &helpers {
        assert_eq!(request.prompt, "Find the word in notes.txt");
        assert!(request.history.is_empty());
        let all = serde_json::to_string(&request.tool_exchanges.len()).unwrap();
        let system = request.system.clone().unwrap();
        assert!(!system.contains("ONLY_THE_CHAT_KNOWS") && all.len() < 3);
        let tools: Vec<_> = request
            .tools
            .iter()
            .map(|tool| tool.name.as_str())
            .collect();
        assert!(tools.contains(&"read_text") && tools.contains(&"list_directory"));
        for refused in [
            HELPER_TOOL,
            "write_text",
            "execute_shell",
            "remember",
            "ask_user",
        ] {
            assert!(!tools.contains(&refused), "{refused} in {tools:?}");
        }
    }
    let result = &stage.results()[0];
    assert_eq!(result["state"], "done");
    assert_eq!(result["answer"], "The word is heron, says notes.txt.");
    assert_eq!(
        result["sources"],
        json!([{"tool": "read_text", "path": "notes.txt"}])
    );
    assert_eq!(
        (&result["requests"], &result["tool_calls"]),
        (&json!(2), &json!(1))
    );

    // The records say which helper read the file, and the chat's meter stays its own.
    let [mine] = &traces(&events, HELPER_TOOL)[..] else {
        panic!("one helper")
    };
    assert_eq!(mine.within, None);
    assert!(mine.summary.starts_with("Title h\n\nThe word is heron"));
    let [read] = &traces(&events, "read_text")[..] else {
        panic!("one read")
    };
    assert_eq!(read.within, Some(mine.id));
    let count = |wanted: fn(&AppEvent) -> bool| events.iter().filter(|event| wanted(event)).count();
    assert_eq!(
        count(|event| matches!(event, AppEvent::ModelUsageUpdated { .. })),
        2
    );
    assert_eq!(
        count(|event| matches!(
            event,
            AppEvent::CompactionUsageRecorded {
                purpose: SideWork::Helper,
                ..
            }
        )),
        2
    );
    assert_eq!(
        count(
            |event| matches!(event, AppEvent::AssistantDelta { text, .. } if text.contains("says"))
        ),
        0
    );

    // Later turns keep the answer as long as what it is made of may be read.
    assert!(stage.history().contains("The word is heron"));
    stage.helpers(false).await;
    assert!(!stage.history().contains("The word is heron"));
}

#[tokio::test]
async fn what_may_not_be_kept_is_not_kept_in_an_answer_either() {
    let stage = stage(Plan::default(), |request| {
        match (of_helper(request), request.tool_exchanges.len()) {
            (false, 0) => vec![helper("h", "Read .env", false)],
            (true, 0) => vec![call("r", "read_text", json!({"path": ".env"}))],
            (true, _) => say("KEY is 1, says the file."),
            (false, _) => say("Done."),
        }
    })
    .await;
    stage.run().await;
    let result = &stage.results()[0];
    assert!(
        result["kept"] == false || result["sources"] == json!([]),
        "{result}"
    );
    if result["kept"] == false {
        assert!(!stage.history().contains("KEY is 1"));
    }
}

fn three(request: &ModelRequest) -> Vec<ProviderEvent> {
    match (of_helper(request), request.tool_exchanges.len()) {
        (false, 0) => ["a", "b", "c"]
            .map(|id| helper(id, &format!("Part {id}"), false))
            .into(),
        (true, 0) => vec![call("r", "read_text", json!({"path": "notes.txt"}))],
        (true, _) => say(&format!("{} is done", request.prompt)),
        (false, _) => say("All done."),
    }
}

#[tokio::test]
async fn helpers_that_read_work_side_by_side_and_answer_in_order() {
    let plan = Plan {
        together: 3,
        ..Plan::default()
    };
    let stage = stage(plan, three).await;
    let events = stage.run().await;
    let results = stage.results();
    let answers: Vec<_> = results.iter().map(|result| &result["answer"]).collect();
    assert_eq!(
        answers,
        ["Part a is done", "Part b is done", "Part c is done"]
    );
    assert_eq!(stage.most.load(Ordering::SeqCst), 3);
    let helpers = traces(&events, HELPER_TOOL);
    for helper in &helpers {
        let within = |trace: &&argentum_domain::ToolTrace| trace.within == Some(helper.id);
        assert_eq!(
            traces(&events, "read_text").iter().filter(within).count(),
            1
        );
    }
}

#[tokio::test]
async fn the_owner_says_how_many_work_at_once() {
    let stage = stage(Plan::default(), three).await;
    stage.settle(SETTING_AT_ONCE, "1").await;
    stage.run().await;
    assert_eq!(stage.results().len(), 3);
    assert_eq!(stage.most.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_helper_that_only_reads_changes_nothing_whatever_it_calls() {
    let stage = stage(Plan::default(), |request| {
        match (of_helper(request), request.tool_exchanges.len()) {
            (false, 0) => vec![helper("h", "Write a file", false)],
            (true, 0) => vec![
                call(
                    "w",
                    "write_text",
                    json!({"path": "new.txt", "content": "x"}),
                ),
                call("s", "execute_shell", json!({"command": "echo x > new.txt"})),
                call("h", HELPER_TOOL, json!({"title": "t", "brief": "b"})),
                call("m", "remember", json!({"text": "x"})),
            ],
            (true, _) => say("I could not write it."),
            (false, _) => say("Done."),
        }
    })
    .await;
    let events = stage.run().await;
    assert!(!stage.root.path().join("new.txt").exists());
    let (helpers, _) = stage.asked();
    for result in &helpers.last().unwrap().tool_exchanges[0].results {
        assert!(
            result.content.contains("helper_only_reads"),
            "{}",
            result.content
        );
    }
    assert_eq!(traces(&events, HELPER_TOOL).len(), 1);
    assert!(traces(&events, "write_text").is_empty());
}

#[tokio::test]
async fn the_gate_refuses_a_change_even_if_a_reader_was_offered_the_tool() {
    let stage = stage(Plan::default(), one_reader).await;
    let descriptors = stage.runtime.tools.descriptors();
    let of = |id: &str| descriptors.iter().find(|one| one.id == id).unwrap();
    let (reader, worker, own) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    stage.runtime.note_helper_call(reader, true);
    stage.runtime.note_helper_call(worker, false);
    let waits = |call, id| stage.runtime.helper_waits(call, of(id)).unwrap();
    assert!(waits(reader, "write_text") && waits(reader, "execute_shell"));
    assert!(!waits(reader, "read_text"));
    assert!(!waits(worker, "write_text") && !waits(own, "write_text"));
}

fn one_worker(request: &ModelRequest) -> Vec<ProviderEvent> {
    match (of_helper(request), request.tool_exchanges.len()) {
        (false, 0) => vec![helper("h", "Write new.txt", true)],
        (true, 0) => vec![call(
            "w",
            "write_text",
            json!({"path": "new.txt", "content": "made by a helper\n"}),
        )],
        (true, _) => say("I wrote new.txt."),
        (false, _) => say("Done."),
    }
}

#[tokio::test]
async fn a_helper_that_works_changes_files_and_names_them() {
    let stage = stage(Plan::default(), one_worker).await;
    let events = stage.run().await;
    let written = std::fs::read_to_string(stage.root.path().join("new.txt")).unwrap();
    assert_eq!(written, "made by a helper\n");
    let result = &stage.results()[0];
    assert_eq!(result["state"], "done");
    assert_eq!(result["changed_files"], json!(["new.txt"]));
    // The change belongs to the run, so it can be taken back like any other.
    assert!(events
        .iter()
        .any(|event| matches!(event, AppEvent::FileChangeRecorded(change) if change.relative_path == "new.txt")));
    assert!(traces(&events, "write_text")[0].within.is_some());
}

#[tokio::test]
async fn a_run_that_plans_starts_only_helpers_that_read() {
    let stage = stage(Plan::default(), one_worker).await;
    stage
        .runtime
        .dispatch(AppCommand::SetPlanFirst {
            session_id: stage.runtime.session_id(),
            on: true,
        })
        .await
        .unwrap();
    stage.run().await;
    assert!(!stage.root.path().join("new.txt").exists());
    assert_eq!(stage.results()[0]["state"], "not_started");
    assert!(stage.asked().0.is_empty());
}

#[tokio::test]
async fn a_helper_asks_the_owner_like_its_run_does() {
    for allow in [false, true] {
        let plan = Plan {
            profile: "confirm-before-changes",
            ..Plan::default()
        };
        let stage = stage(plan, one_worker).await;
        let mut events = stage.runtime.subscribe();
        let (service, task) = (stage.runtime.runtime.clone(), stage.task());
        let running = tokio::spawn(async move { service.submit_bound_task(task).await });
        let request = loop {
            let next = tokio::time::timeout(std::time::Duration::from_secs(10), events.recv());
            if let AppEvent::ApprovalRequested(request) = next.await.unwrap().unwrap() {
                break request;
            }
        };
        assert_eq!(request.tool_id, "write_text");
        assert!(!stage.root.path().join("new.txt").exists());
        let approval_id = request.id;
        let answer = if allow {
            AppCommand::ApproveTool {
                approval_id,
                scope: ApprovalScope::Once,
            }
        } else {
            AppCommand::RejectTool { approval_id }
        };
        stage.runtime.dispatch(answer).await.unwrap();
        running.await.unwrap().result.unwrap();
        assert_eq!(stage.root.path().join("new.txt").exists(), allow);
        assert_eq!(stage.results()[0]["state"], "done");
    }
}

/// After a helper was allowed to do something, the owner can write again.
#[tokio::test]
async fn a_message_comes_in_after_a_helper_has_asked() {
    let held = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let plan = Plan {
        held: Some(held.clone()),
        profile: "confirm-before-changes",
        ..Plan::default()
    };
    let stage = stage(plan, |request| {
        match (of_helper(request), request.tool_exchanges.len()) {
            (false, 0) if !request.prompt.contains("something else") => {
                vec![helper("h", "Write the file", true)]
            }
            (true, 0) => vec![call(
                "w",
                "write_text",
                json!({"path": "new.txt", "content": "new"}),
            )],
            _ => say("Done."),
        }
    })
    .await;
    let mut events = stage.runtime.subscribe();
    let (service, task) = (stage.runtime.runtime.clone(), stage.task());
    let message = SteeringSubmission {
        id: argentum_domain::SteeringEntryId::new_v4(),
        run_id: task.run_id,
        target: stage.target(),
        text: "Look at something else".into(),
    };
    let running = tokio::spawn(async move { service.submit_bound_task(task).await });
    held.0.notified().await;
    held.1.notify_one();
    let approval_id = loop {
        let next = tokio::time::timeout(std::time::Duration::from_secs(10), events.recv());
        if let AppEvent::ApprovalRequested(request) = next.await.unwrap().unwrap() {
            break request.id;
        }
    };
    let early = stage.runtime.steer_active_run(message.clone());
    assert!(matches!(early, Err(RuntimeError::SteeringBusy(_))));
    let approve = AppCommand::ApproveTool {
        approval_id,
        scope: ApprovalScope::Once,
    };
    stage.runtime.dispatch(approve).await.unwrap();
    held.0.notified().await;
    stage.runtime.steer_active_run(message).unwrap();
    held.1.notify_one();
    running.await.unwrap().result.unwrap();
    assert!(stage.root.path().join("new.txt").exists());
    let (_, own) = stage.asked();
    assert!(own.last().unwrap().prompt.contains("something else"));
}

#[tokio::test]
async fn a_message_of_the_owner_makes_helpers_finish_and_stop_ends_them() {
    for stops in [false, true] {
        let held = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let plan = Plan {
            held: Some(held.clone()),
            ..Plan::default()
        };
        let stage = stage(plan, |request| {
            match (of_helper(request), request.tool_exchanges.len()) {
                // The message starts a new round, and what was done before is history.
                (false, 0) if !request.prompt.contains("something else") => {
                    vec![helper("h", "Read for long", false)]
                }
                (true, _) if request.tools.is_empty() => say("So far I found nothing."),
                (true, _) => vec![call("r", "read_text", json!({"path": "notes.txt"}))],
                (false, _) => say("Done."),
            }
        })
        .await;
        let (service, task) = (stage.runtime.runtime.clone(), stage.task());
        let run_id = task.run_id;
        let running = tokio::spawn(async move { service.submit_bound_task(task).await });
        held.0.notified().await;
        if stops {
            stage
                .runtime
                .dispatch(AppCommand::CancelRun { run_id })
                .await
                .unwrap();
            held.1.notify_one();
            let ended = running.await.unwrap();
            assert_eq!(ended.terminal_lifecycle, Some(TaskLifecycle::Cancelled));
            continue;
        }
        stage
            .runtime
            .steer_active_run(SteeringSubmission {
                id: argentum_domain::SteeringEntryId::new_v4(),
                run_id,
                target: stage.target(),
                text: "Look at something else".into(),
            })
            .unwrap();
        held.1.notify_one();
        held.0.notified().await;
        held.1.notify_one();
        running.await.unwrap().result.unwrap();
        let (helpers, own) = stage.asked();
        assert_eq!(helpers.len(), 2);
        assert!(own
            .last()
            .unwrap()
            .prompt
            .contains("Look at something else"));
        let all = format!("{:?}", own.last().unwrap().history);
        assert!(all.contains("cut_short") && all.contains("So far I found nothing"));
    }
}

#[tokio::test]
async fn a_helper_that_never_ends_answers_at_its_limit() {
    let stage = stage(Plan::default(), |request| {
        let round = request.tool_exchanges.len();
        match (of_helper(request), round) {
            (false, 0) => vec![helper("h", "Read everything", false)],
            (true, _) if request.tools.is_empty() => say(&"found ".repeat(5_000)),
            (true, _) => vec![call(
                &format!("r{round}"),
                "search_text",
                json!({"path": ".", "query": format!("word {round}"), "max_results": 5}),
            )],
            (false, _) => say("Done."),
        }
    })
    .await;
    stage.run().await;
    let result = &stage.results()[0];
    assert_eq!(result["state"], "cut_short", "{result}");
    assert_eq!(result["requests"], 16);
    assert_eq!(result["answer_cut"], true);
    assert!(result.to_string().len() <= 16 * 1024);
    assert!(result["answer"]
        .as_str()
        .unwrap()
        .starts_with("found found"));
}

#[tokio::test]
async fn a_run_starts_a_limited_number_of_helpers() {
    let stage = stage(Plan::default(), |request| {
        match (of_helper(request), request.tool_exchanges.len()) {
            (false, round @ (0 | 1)) => (0..MAX_HELPERS_IN_RUN / 2 + 1)
                .map(|number| helper(&format!("h{round}-{number}"), "Say hello", false))
                .collect(),
            (true, _) => say("Hello."),
            (false, _) => say("Done."),
        }
    })
    .await;
    stage.run().await;
    let state = |wanted: &str| {
        let results = stage.results();
        results.iter().filter(|one| one["state"] == wanted).count()
    };
    assert_eq!(
        (state("done"), state("not_started")),
        (MAX_HELPERS_IN_RUN, 2)
    );
    assert!(stage.most.load(Ordering::SeqCst) <= 3);
}

#[tokio::test]
async fn a_helper_that_fails_does_not_end_the_run() {
    let stage = stage(Plan::default(), |request| {
        match (of_helper(request), request.tool_exchanges.len()) {
            (false, 0) => vec![helper("h", "Fail", false), helper("i", "Go", false)],
            (true, _) if request.prompt == "Fail" => Vec::new(),
            (true, _) => say("Went."),
            (false, _) => say("Done."),
        }
    })
    .await;
    stage.run().await;
    let results = stage.results();
    assert_eq!(
        (&results[0]["state"], &results[1]["state"]),
        (&json!("failed"), &json!("done"))
    );
    assert!(results[0]["why"].as_str().unwrap().contains("broke"));
}

#[tokio::test]
async fn helpers_can_have_a_model_of_their_own() {
    let stage = stage(Plan::default(), one_reader).await;
    stage.settle(SETTING_MODEL, "other/small").await;
    stage.run().await;
    assert!(stage.asked().0.is_empty());
    let there = stage.other.lock().unwrap().clone();
    assert_eq!(there.len(), 2);
    assert!(there
        .iter()
        .all(|request| of_helper(request) && request.model == "small"));
    assert_eq!(
        stage.results()[0]["answer"],
        "The word is heron, says notes.txt."
    );
}

#[tokio::test]
async fn without_the_chosen_provider_helpers_use_the_model_of_the_chat() {
    let stage = stage(Plan::default(), one_reader).await;
    stage.settle(SETTING_MODEL, "nowhere/small").await;
    stage.run().await;
    let (helpers, _) = stage.asked();
    assert!(helpers.len() == 2 && helpers.iter().all(|request| request.model == "test-model"));
}
