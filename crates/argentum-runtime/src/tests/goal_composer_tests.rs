// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The desktop composer path for goals: set a goal, run tasks toward it, and
//! pause, resume and clear it, through `AppCommand` only.

use super::*;

const OBJECTIVE: &str = "Keep the changelog current";

/// How the provider answers the next requests.
#[derive(Clone, Copy, Default, PartialEq)]
enum Answers {
    #[default]
    WithUsage,
    WithoutUsage,
    /// It begins and never ends.
    Never,
}

struct UsageProvider {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    answers: Arc<Mutex<Answers>>,
    /// Arguments for a report_goal_status call on a run's first request.
    report: Arc<Mutex<Option<String>>>,
}

#[async_trait]
impl ModelProvider for UsageProvider {
    fn id(&self) -> &'static str {
        "goal-composer"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let first = request.tool_exchanges.is_empty();
        let offered = request
            .tools
            .iter()
            .any(|tool| tool.name == "report_goal_status");
        self.requests.lock().unwrap().push(request);
        let report = self.report.lock().unwrap().clone();
        if let Some(arguments) = report.filter(|_| first && offered) {
            sender
                .send(ProviderEvent::ToolCall(ModelToolCall {
                    id: "report-1".into(),
                    name: "report_goal_status".into(),
                    arguments,
                }))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        let answers = *self.answers.lock().unwrap();
        if answers == Answers::Never {
            sender
                .send(ProviderEvent::Delta("I begin.".into()))
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
            return std::future::pending().await;
        }
        let usage =
            ProviderEvent::UsageObservation(argentum_domain::goal_accounting::ObservedUsage {
                input_tokens: None,
                output_tokens: None,
                total_tokens: 40,
                cached_input_tokens: None,
                reasoning_tokens: None,
            });
        for event in (answers == Answers::WithUsage)
            .then_some(usage)
            .into_iter()
            .chain([
                ProviderEvent::Delta("Done.".into()),
                ProviderEvent::Completed,
            ])
        {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

struct Fixture {
    _directory: tempfile::TempDir,
    runtime: TestRuntime,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    report: Arc<Mutex<Option<String>>>,
    answers: Arc<Mutex<Answers>>,
}

impl Fixture {
    async fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let workspace = WorkspaceManager::new(
            CapabilityBroker::new(directory.path(), ApprovalPolicy::default()).unwrap(),
        );
        let requests = Arc::new(Mutex::new(Vec::new()));
        let report = Arc::new(Mutex::new(None));
        let answers = Arc::new(Mutex::new(Answers::default()));
        let mut providers = ProviderRegistry::default();
        providers.register(UsageProvider {
            requests: requests.clone(),
            report: report.clone(),
            answers: answers.clone(),
        });
        let runtime = test_runtime(
            Store::open_in_memory().unwrap(),
            providers,
            ToolRegistry::with_builtins(workspace.clone()),
            workspace,
        );
        configure_selected_provider(&runtime, "goal-composer").await;
        Self {
            _directory: directory,
            runtime,
            requests,
            report,
            answers,
        }
    }

    fn answer(&self, answers: Answers) {
        *self.answers.lock().unwrap() = answers;
    }

    /// Starts something and waits until the model has begun to answer it.
    async fn begin(
        &self,
        command: AppCommand,
    ) -> tokio::task::JoinHandle<Result<(), RuntimeError>> {
        let before = self.request_count();
        let mut events = self.runtime.subscribe();
        let runtime = self.runtime.runtime.clone();
        let running = tokio::spawn(async move { runtime.dispatch(command).await });
        let begun =
            async { while !matches!(events.recv().await, Ok(AppEvent::AssistantDelta { .. })) {} };
        tokio::time::timeout(std::time::Duration::from_secs(10), begun)
            .await
            .expect("the model begins");
        assert_eq!(self.request_count(), before + 1);
        running
    }

    fn script_report(&self, arguments: &str) {
        *self.report.lock().unwrap() = Some(arguments.into());
    }

    fn last_request(&self) -> ModelRequest {
        self.requests
            .lock()
            .unwrap()
            .last()
            .cloned()
            .expect("a request")
    }

    async fn ordinary(&self) {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.runtime.dispatch(AppCommand::SubmitTask {
                prompt: "An unrelated question".into(),
            }),
        )
        .await
        .expect("watchdog")
        .expect("ordinary task");
    }

    async fn set_goal(&self) -> Goal {
        self.runtime
            .dispatch(AppCommand::SetGoal {
                objective: OBJECTIVE.into(),
                token_budget: None,
                tool_budget: None,
                time_budget_seconds: None,
            })
            .await
            .expect("a goal without limits is accepted");
        self.runtime.goal().unwrap().expect("goal")
    }

    async fn run(&self, goal_id: argentum_domain::GoalId) -> Result<(), RuntimeError> {
        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            self.runtime.dispatch(AppCommand::SubmitGoalTask {
                goal_id,
                prompt: "Add the latest entry".into(),
            }),
        )
        .await
        .expect("goal task watchdog")
    }

    fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }

    fn goal(&self) -> Option<Goal> {
        self.runtime.goal().unwrap()
    }
}

#[tokio::test]
async fn composer_goal_lifecycle_runs_tasks_toward_the_goal() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    assert_eq!(goal.lifecycle, GoalLifecycle::Active);
    assert_eq!(goal.iteration, 0);

    fixture.run(goal.id).await.expect("first goal task");
    let after_first = fixture.goal().expect("goal after the first task");
    assert_eq!(
        after_first.iteration, 1,
        "the run counts as a goal iteration"
    );
    assert_eq!(after_first.tokens_used, 40, "observed usage is charged");
    assert_eq!(fixture.request_count(), 1);
    let request = format!("{:?}", fixture.requests.lock().unwrap()[0]);
    assert!(
        request.contains(OBJECTIVE),
        "the model request carries the goal objective"
    );

    fixture
        .runtime
        .dispatch(AppCommand::PauseGoal)
        .await
        .expect("pause");
    assert_eq!(fixture.goal().unwrap().lifecycle, GoalLifecycle::Paused);
    assert!(matches!(
        fixture.run(goal.id).await,
        Err(RuntimeError::GoalNotActive)
    ));
    assert_eq!(fixture.request_count(), 1, "a paused goal sends nothing");
    assert!(matches!(
        fixture.runtime.dispatch(AppCommand::PauseGoal).await,
        Err(RuntimeError::GoalNotResumable)
    ));

    fixture
        .runtime
        .dispatch(AppCommand::ResumeGoal)
        .await
        .expect("resume");
    assert_eq!(fixture.goal().unwrap().lifecycle, GoalLifecycle::Active);
    fixture.run(goal.id).await.expect("second goal task");
    let after_second = fixture.goal().unwrap();
    assert_eq!(after_second.iteration, 2);
    assert_eq!(after_second.tokens_used, 80);
    assert_eq!(after_second.id, goal.id, "the goal identity is kept");

    fixture
        .runtime
        .dispatch(AppCommand::ClearGoal)
        .await
        .expect("clear");
    assert_eq!(fixture.goal(), None);
    assert!(matches!(
        fixture.run(goal.id).await,
        Err(RuntimeError::GoalMissing)
    ));
    assert_eq!(fixture.request_count(), 2);
}

async fn ends(running: tokio::task::JoinHandle<Result<(), RuntimeError>>) {
    tokio::time::timeout(std::time::Duration::from_secs(10), running)
        .await
        .expect("the run ends")
        .unwrap()
        .expect("a stopped run is no failure");
}

fn counters(goal: &Goal) -> argentum_domain::goal_accounting::Counters {
    goal.accounting.clone().unwrap().counters
}

#[tokio::test]
async fn pausing_stops_the_run_of_a_goal_and_it_can_go_on() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    fixture.answer(Answers::Never);
    let task = |prompt: &str| AppCommand::SubmitGoalTask {
        goal_id: goal.id,
        prompt: prompt.into(),
    };
    let running = fixture.begin(task("Add the latest entry")).await;
    fixture
        .runtime
        .dispatch(AppCommand::PauseGoal)
        .await
        .expect("a goal is paused while it is worked on");
    ends(running).await;
    let paused = fixture.goal().unwrap();
    assert_eq!(paused.lifecycle, GoalLifecycle::Paused);
    let used = counters(&paused);
    assert_eq!((used.unresolved_tokens, used.outstanding_tokens), (0, 0));
    assert!(
        used.owner_accepted_tokens > 0,
        "what was cut off counts in full"
    );
    assert_eq!(used.observed_tokens, 0, "nothing was reported");
    assert_eq!(paused.accounting.unwrap().stop_reason.unwrap(), "cancelled");

    fixture.answer(Answers::WithUsage);
    fixture
        .runtime
        .dispatch(AppCommand::ResumeGoal)
        .await
        .expect("resume");
    fixture.run(goal.id).await.expect("the goal goes on");
    assert_eq!(counters(&fixture.goal().unwrap()).observed_tokens, 40);

    // Stopping only the run leaves the goal as it is.
    fixture.answer(Answers::Never);
    let running = fixture.begin(task("And the next one")).await;
    let run_id = *fixture
        .runtime
        .active_session_runs
        .lock()
        .unwrap()
        .get(&goal.session_id)
        .unwrap();
    fixture
        .runtime
        .dispatch(AppCommand::CancelRun { run_id })
        .await
        .expect("stop");
    ends(running).await;
    fixture.answer(Answers::WithUsage);
    fixture.run(goal.id).await.expect("and it still goes on");
}

#[tokio::test]
async fn pausing_leaves_a_run_alone_that_does_not_count() {
    let fixture = Fixture::new().await;
    fixture.set_goal().await;
    fixture.answer(Answers::Never);
    let prompt = "An unrelated question".into();
    let running = fixture.begin(AppCommand::SubmitTask { prompt }).await;
    fixture
        .runtime
        .dispatch(AppCommand::PauseGoal)
        .await
        .expect("pause");
    assert_eq!(fixture.goal().unwrap().lifecycle, GoalLifecycle::Paused);
    assert!(!running.is_finished());
    assert_eq!(fixture.runtime.active_session_runs.lock().unwrap().len(), 1);
    running.abort();
}

#[tokio::test]
async fn going_on_counts_what_no_provider_reported_in_full() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    fixture.answer(Answers::WithoutUsage);
    assert!(matches!(
        fixture.run(goal.id).await,
        Err(RuntimeError::GoalUsageUnresolved)
    ));
    fixture.answer(Answers::WithUsage);
    assert!(
        fixture.run(goal.id).await.is_err(),
        "it waits for the owner"
    );
    let unknown = counters(&fixture.goal().unwrap()).unresolved_tokens;
    assert!(unknown > 0);

    fixture
        .runtime
        .dispatch(AppCommand::ResumeGoal)
        .await
        .expect("the owner goes on");
    let used = counters(&fixture.goal().unwrap());
    assert_eq!(used.unresolved_tokens, 0);
    assert_eq!(used.owner_accepted_tokens, unknown);
    fixture.run(goal.id).await.expect("the goal goes on");
    // Nothing is left to count, and the goal was never paused.
    assert!(matches!(
        fixture.runtime.dispatch(AppCommand::ResumeGoal).await,
        Err(RuntimeError::GoalNotResumable)
    ));
}

#[tokio::test]
async fn composer_goal_task_never_substitutes_a_replaced_goal() {
    let fixture = Fixture::new().await;
    let first = fixture.set_goal().await;
    fixture
        .runtime
        .dispatch(AppCommand::ClearGoal)
        .await
        .expect("clear");
    let second = fixture.set_goal().await;
    assert_ne!(first.id, second.id);

    assert!(matches!(
        fixture.run(first.id).await,
        Err(RuntimeError::SubmissionTargetChanged)
    ));
    assert_eq!(fixture.request_count(), 0);
    assert_eq!(fixture.goal().unwrap().iteration, 0);
}

#[tokio::test]
async fn composer_goal_task_respects_the_goal_token_limit() {
    let fixture = Fixture::new().await;
    fixture
        .runtime
        .dispatch(AppCommand::SetGoal {
            objective: OBJECTIVE.into(),
            token_budget: Some(1),
            tool_budget: None,
            time_budget_seconds: None,
        })
        .await
        .expect("goal with a token limit");
    let goal = fixture.goal().unwrap();

    assert!(fixture.run(goal.id).await.is_err());
    assert_eq!(
        fixture.request_count(),
        0,
        "an exhausted allowance stops the run before any model request"
    );
}

#[tokio::test]
async fn ordinary_submissions_stay_outside_the_goal() {
    let fixture = Fixture::new().await;
    fixture.set_goal().await;
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        fixture.runtime.dispatch(AppCommand::SubmitTask {
            prompt: "An unrelated question".into(),
        }),
    )
    .await
    .expect("watchdog")
    .expect("ordinary task");
    let goal = fixture.goal().unwrap();
    assert_eq!(goal.iteration, 0);
    assert_eq!(goal.tokens_used, 0);
}

fn offers_report_tool(request: &ModelRequest) -> bool {
    request
        .tools
        .iter()
        .any(|tool| tool.name == "report_goal_status")
}

fn goal_context(request: &ModelRequest) -> Option<serde_json::Value> {
    request.history.iter().find_map(|message| {
        let value: serde_json::Value = serde_json::from_str(&message.content).ok()?;
        matches!(
            value["kind"].as_str(),
            Some("session_goal_context" | "explicit_goal_task_guidance")
        )
        .then_some(value)
    })
}

#[tokio::test]
async fn every_run_in_a_session_with_an_active_goal_receives_the_objective_as_data() {
    let fixture = Fixture::new().await;
    fixture.ordinary().await;
    assert_eq!(goal_context(&fixture.last_request()), None, "no goal yet");

    let goal = fixture.set_goal().await;
    fixture.ordinary().await;
    let ordinary = fixture.last_request();
    let context = goal_context(&ordinary).expect("ordinary run sees the goal");
    assert_eq!(context["kind"], "session_goal_context");
    assert_eq!(context["objective"], OBJECTIVE);
    assert_eq!(context["this_run_counts_toward_goal"], false);
    assert!(
        !offers_report_tool(&ordinary),
        "only a goal-bound run may report the goal complete"
    );
    assert_eq!(fixture.goal().unwrap().iteration, 0);

    fixture.run(goal.id).await.expect("goal task");
    let bound = fixture.last_request();
    let guidance = goal_context(&bound).expect("goal-bound run sees the goal");
    assert_eq!(guidance["kind"], "explicit_goal_task_guidance");
    assert_eq!(guidance["objective"], OBJECTIVE);
    assert!(offers_report_tool(&bound));

    fixture
        .runtime
        .dispatch(AppCommand::PauseGoal)
        .await
        .expect("pause");
    fixture.ordinary().await;
    assert_eq!(
        goal_context(&fixture.last_request()),
        None,
        "a paused goal is not sent"
    );
}

#[tokio::test]
async fn the_model_can_report_a_goal_done_but_only_the_owner_completes_it() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    fixture.script_report(r#"{"summary":"Added the 0.1.0 entry."}"#);
    fixture.run(goal.id).await.expect("goal task with a report");

    let reported = fixture.goal().unwrap();
    assert_eq!(
        reported.lifecycle,
        GoalLifecycle::Active,
        "a report never completes the goal by itself"
    );
    let report = reported.completion_report.clone().expect("report recorded");
    assert_eq!(report.summary, "Added the 0.1.0 entry.");
    let told = format!("{:?}", fixture.last_request().tool_exchanges);
    assert!(
        told.contains("goal_completed") && told.contains("recorded"),
        "the model is told the report was recorded and the goal is not complete"
    );

    // Dismissing keeps the goal active and drops the report.
    fixture
        .runtime
        .dispatch(AppCommand::DismissGoalReport { goal_id: goal.id })
        .await
        .expect("dismiss");
    let dismissed = fixture.goal().unwrap();
    assert_eq!(dismissed.lifecycle, GoalLifecycle::Active);
    assert_eq!(dismissed.completion_report, None);
    assert!(matches!(
        fixture
            .runtime
            .dispatch(AppCommand::ConfirmGoalReport { goal_id: goal.id })
            .await,
        Err(RuntimeError::GoalReportMissing)
    ));

    // A second report, confirmed by the owner, completes the goal.
    fixture.run(goal.id).await.expect("second goal task");
    assert!(fixture.goal().unwrap().completion_report.is_some());
    fixture
        .runtime
        .dispatch(AppCommand::ConfirmGoalReport { goal_id: goal.id })
        .await
        .expect("confirm");
    let complete = fixture.goal().unwrap();
    assert_eq!(complete.lifecycle, GoalLifecycle::Complete);
    assert!(matches!(
        fixture.run(goal.id).await,
        Err(RuntimeError::GoalNotActive)
    ));
}

#[tokio::test]
async fn a_bad_report_is_refused_to_the_model_without_failing_the_run() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    fixture.script_report(r#"{"summary":"Done.","extra":1}"#);
    fixture.run(goal.id).await.expect("the run still completes");
    let goal = fixture.goal().unwrap();
    assert_eq!(goal.completion_report, None);
    assert_eq!(goal.lifecycle, GoalLifecycle::Active);
}

#[tokio::test]
async fn owner_report_decisions_name_the_current_goal() {
    let fixture = Fixture::new().await;
    let goal = fixture.set_goal().await;
    fixture.script_report(r#"{"summary":"Done."}"#);
    fixture.run(goal.id).await.expect("goal task");
    assert!(matches!(
        fixture
            .runtime
            .dispatch(AppCommand::ConfirmGoalReport {
                goal_id: argentum_domain::GoalId::new_v4()
            })
            .await,
        Err(RuntimeError::SubmissionTargetChanged)
    ));
    assert_eq!(fixture.goal().unwrap().lifecycle, GoalLifecycle::Active);
}
