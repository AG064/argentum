// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Summaries the owner asks for: with a note, up to a message, from a message on, and
//! taken back again.

use super::*;
use argentum_domain::context_summary::{CompactionResult, CompactionStatus};
use argentum_domain::session_work::CompactionMark;
use argentum_domain::summary_ask::{SummaryAsk, SummaryPart};
use argentum_domain::ConversationSnapshot;
use argentum_providers::ProviderRequestValidation;
use serde_json::{json, Value};

/// Answers every message with words of its own, and sums up what it is asked to.
#[derive(Debug)]
struct Teller {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    /// How long a summary is made. A long one is no use.
    summary_bytes: usize,
}

fn summary_request(request: &ModelRequest) -> Option<Value> {
    let prompt: Value = serde_json::from_str(&request.prompt).ok()?;
    (prompt["purpose"] == "bounded_context_compaction").then_some(prompt)
}

fn written(request: &ModelRequest) -> usize {
    let history: usize = request.history.iter().map(|one| one.content.len()).sum();
    history + request.prompt.len() + request.system.as_ref().map_or(0, String::len)
}

#[async_trait]
impl ModelProvider for Teller {
    fn id(&self) -> &'static str {
        "teller"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status(self.id())
    }
    async fn validate_request(
        &self,
        request: &ModelRequest,
    ) -> Result<ProviderRequestValidation, ProviderError> {
        Ok(ProviderRequestValidation {
            exact_input_tokens: Some(written(request) as u64 / 4),
            context_tokens: Some(200_000),
            output_limit: request.output_limit,
            representation_fingerprint: Some("teller".into()),
            runtime_fingerprint: None,
        })
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        self.requests.lock().unwrap().push(request.clone());
        let text = match summary_request(&request) {
            Some(_) if request.model == "side-model" => "no summary at all".into(),
            Some(prompt) => json!({
                "objective": "Sum up the seeds",
                "decisions_constraints": ["d".repeat(self.summary_bytes)],
                "observed_changes_verification": [],
                "unresolved_work": [],
                "source_references": prompt["source_references"],
            })
            .to_string(),
            None => format!("answer to {}. {}", request.prompt, "Words. ".repeat(90)),
        };
        for event in [ProviderEvent::Delta(text), ProviderEvent::Completed] {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

struct Session {
    _root: tempfile::TempDir,
    runtime: TestRuntime,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

impl Session {
    async fn with(seeds: usize, summary_bytes: usize) -> Self {
        let root = tempfile::tempdir().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut providers = ProviderRegistry::default();
        providers.register(Teller {
            requests: requests.clone(),
            summary_bytes,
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
        configure_selected_provider(&runtime, "teller").await;
        runtime
            .declare_model_budget("teller", [200_000, 200_000, 2048, 512, 128])
            .unwrap();
        let session = Self {
            _root: root,
            runtime,
            requests,
        };
        for seed in 0..seeds {
            session.say(&format!("seed {seed}")).await;
        }
        session
    }

    async fn say(&self, prompt: &str) {
        self.runtime
            .dispatch(AppCommand::SubmitTask {
                prompt: prompt.into(),
            })
            .await
            .expect("the run ends");
    }

    fn chat(&self) -> ConversationSnapshot {
        self.runtime
            .conversation_snapshot(self.runtime.session_id())
            .unwrap()
    }

    /// The runs of the messages in their order.
    fn runs(&self) -> Vec<RunId> {
        let mut runs = Vec::new();
        for message in self.chat().messages {
            if !runs.contains(&message.run_id) {
                runs.push(message.run_id);
            }
        }
        runs
    }

    fn run(&self, seed: usize) -> RunId {
        self.runs()[seed]
    }

    async fn summarize(&self, note: &str, part: SummaryPart) -> CompactionResult {
        self.runtime
            .summarize(
                self.runtime.session_id(),
                RunId::new_v4(),
                &SummaryAsk::new(note, part),
                CancellationToken::new(),
            )
            .await
            .expect("the summary is tried")
    }

    /// What was sent for summaries.
    fn asked(&self) -> Vec<(ModelRequest, Value)> {
        let requests = self.requests.lock().unwrap();
        let asked = requests.iter().filter_map(|request| {
            let prompt = summary_request(request)?;
            Some((request.clone(), prompt))
        });
        asked.collect()
    }

    /// Which answers the model reads word for word with the next message, and how many
    /// summaries.
    async fn read(&self) -> (Vec<usize>, usize) {
        self.say("what now?").await;
        let requests = self.requests.lock().unwrap();
        let history = &requests.last().unwrap().history;
        let seeds = (0..self.runs().len()).filter(|seed| {
            let words = format!("answer to seed {seed}. ");
            history.iter().any(|one| one.content.contains(&words))
        });
        let summaries = history
            .iter()
            .filter(|one| one.content.contains("historical_lossy_summary"));
        (seeds.collect(), summaries.count())
    }

    fn marks(&self) -> Vec<CompactionMark> {
        self.chat().compactions
    }
}

#[tokio::test]
async fn a_note_goes_to_the_model_that_summarizes_and_only_then() {
    let session = Session::with(16, 40).await;
    let done = session
        .summarize("the names of the seeds", SummaryPart::Older)
        .await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let (request, prompt) = session.asked().remove(0);
    assert_eq!(prompt["owner_note"], "the names of the seeds");
    let system = request.system.unwrap();
    assert!(system.contains("owner_note"), "{system}");

    let plain = Session::with(16, 40).await;
    let done = plain.summarize("  ", SummaryPart::Older).await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let (request, prompt) = plain.asked().remove(0);
    assert_eq!(prompt.get("owner_note"), None);
    assert!(!request.system.unwrap().contains("owner_note"));
}

#[tokio::test]
async fn a_note_that_is_too_long_asks_no_model() {
    let session = Session::with(2, 40).await;
    let ask = SummaryAsk::new(&"n".repeat(2_001), SummaryPart::Older);
    let refused = session.runtime.summarize(
        session.runtime.session_id(),
        RunId::new_v4(),
        &ask,
        CancellationToken::new(),
    );
    assert!(refused.await.is_err());
    assert!(session.asked().is_empty());
}

#[tokio::test]
async fn all_before_a_message_is_summarized_and_the_message_is_not() {
    let session = Session::with(6, 40).await;
    let before = SummaryPart::Before(session.run(4));
    let done = session.summarize("", before).await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    assert_eq!(session.read().await, (vec![4, 5], 1));
    // The chat itself keeps everything.
    assert_eq!(session.runs().len(), 7);
    let marks = session.marks();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].part, None);
    assert!(marks[0].in_use);
    assert_eq!(marks[0].until, Some(session.run(3)));
    assert_eq!(marks[0].before, Some(session.run(4)));

    // Nothing stands before the first message.
    let session = Session::with(2, 40).await;
    let before = SummaryPart::Before(session.run(0));
    let done = session.summarize("", before).await;
    assert_eq!(done.status, CompactionStatus::NoOp, "{}", done.reason);
    assert!(session.asked().is_empty());
}

#[tokio::test]
async fn all_from_a_message_on_is_summarized_and_taken_back() {
    let session = Session::with(5, 40).await;
    let first = session.run(2);
    let last = session.run(4);
    let done = session
        .summarize("the seeds", SummaryPart::From(first))
        .await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    assert!(done.after.unwrap().accounted_input < done.before.unwrap().accounted_input);
    let (_, prompt) = session.asked().remove(0);
    assert_eq!(prompt["owner_note"], "the seeds");
    let told = prompt["sources"].to_string();
    assert!(!told.contains("answer to seed 1. ") && told.contains("answer to seed 2. "));

    let marks = session.marks();
    assert_eq!(marks.len(), 1);
    let part = marks[0].part.expect("the mark names the part");
    assert_eq!((part.first, part.last, part.messages), (first, last, 3));
    assert!(marks[0].in_use);
    assert_eq!(marks[0].until, Some(last));
    assert_eq!(marks[0].summary.objective, "Sum up the seeds");

    // The start stays word for word, and what comes later is read as usual.
    assert_eq!(session.read().await, (vec![0, 1], 1));
    let requests = session.requests.lock().unwrap().clone();
    let history = &requests.last().unwrap().history;
    let summary = history
        .iter()
        .position(|one| one.content.contains("summarized_messages"));
    assert_eq!(summary, Some(4), "it stands where the messages were");

    // The same messages cannot be summarized a second time.
    let again = session.summarize("", SummaryPart::From(first)).await;
    assert_eq!(again.status, CompactionStatus::NoOp, "{}", again.reason);

    session
        .runtime
        .dispatch(AppCommand::TakeBackSummary {
            session_id: session.runtime.session_id(),
            summary_id: marks[0].id,
        })
        .await
        .expect("it is taken back");
    assert!(session.marks().is_empty());
    assert_eq!(session.read().await, (vec![0, 1, 2, 3, 4], 0));
}

#[tokio::test]
async fn a_newer_summary_takes_the_place_of_an_older_part() {
    let session = Session::with(6, 40).await;
    let part = SummaryPart::From(session.run(4));
    let done = session.summarize("", part).await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let part = SummaryPart::From(session.run(1));
    let done = session.summarize("", part).await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    assert_eq!(session.read().await, (vec![0], 1));
    let marks = session.marks();
    assert_eq!(marks.len(), 1, "{marks:?}");
    assert_eq!(marks[0].part.unwrap().messages, 5);
}

#[tokio::test]
async fn a_long_part_takes_several_requests() {
    // With this window one request names 16 messages.
    let session = Session::with(22, 40).await;
    session
        .runtime
        .declare_model_budget("teller", [8_192, 8_192, 2_048, 512, 128])
        .unwrap();
    let done = session
        .summarize("the seeds", SummaryPart::From(session.run(1)))
        .await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let asked = session.asked();
    assert!(asked.len() > 1, "{}", asked.len());
    for (_, prompt) in &asked {
        assert_eq!(prompt["owner_note"], "the seeds");
    }
    // Each one after the first goes on from the summary so far.
    let next = asked[1].1["sources"].to_string();
    assert!(next.contains("Sum up the seeds"), "{next}");
    assert_eq!(session.marks()[0].part.unwrap().messages, 21);
}

#[tokio::test]
async fn a_summary_that_is_no_shorter_changes_nothing() {
    let session = Session::with(3, 1_500).await;
    let done = session
        .summarize("", SummaryPart::From(session.run(2)))
        .await;
    assert_eq!(done.status, CompactionStatus::Failed);
    assert!(session.marks().is_empty());
    assert_eq!(session.read().await, (vec![0, 1, 2], 0));
}

#[tokio::test]
async fn a_side_model_that_fails_hands_the_part_to_the_selected_one() {
    let session = Session::with(4, 40).await;
    let runtime = &session.runtime;
    let profiles = runtime.store.provider_profiles(runtime.project_id).unwrap();
    let profile = &profiles[0];
    runtime.model_context_windows.lock().unwrap().insert(
        (
            profile.id.clone(),
            profile_context_binding(profile),
            "side-model".into(),
        ),
        200_000,
    );
    runtime
        .dispatch(AppCommand::SaveModelTiers {
            settings: argentum_domain::model_tiers::ModelTierSettings {
                tiers: vec![argentum_domain::model_tiers::ModelTier {
                    name: "cheap".into(),
                    profile_id: "teller".into(),
                    model: "side-model".into(),
                }],
                steps: std::collections::BTreeMap::from([(
                    argentum_domain::model_tiers::ModelStep::Summaries,
                    "cheap".into(),
                )]),
                session_titles: false,
            },
        })
        .await
        .expect("saved side tier");
    let mut events = runtime.subscribe();
    let done = session
        .summarize("", SummaryPart::From(session.run(1)))
        .await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let models: Vec<_> = session
        .asked()
        .into_iter()
        .map(|(request, _)| request.model)
        .collect();
    assert_eq!(models, ["side-model", "test-model"]);
    assert!(drain_events(&mut events).iter().any(|event| matches!(
        event,
        AppEvent::ModelFallback { from_model, to_model, .. }
            if from_model == "side-model" && to_model == "test-model"
    )));
}

#[tokio::test]
async fn a_part_is_not_read_under_other_access_rules() {
    let session = Session::with(4, 40).await;
    let done = session
        .summarize("", SummaryPart::From(session.run(1)))
        .await;
    assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    let runtime = &session.runtime;
    runtime
        .dispatch(AppCommand::SelectExecutionProfile {
            profile_id: "observe".into(),
        })
        .await
        .expect("the rules change");
    // What it was made from is read by itself, each part of it under the rules of now.
    assert_eq!(session.read().await, (vec![0, 1, 2, 3], 0));
    assert!(session.marks().is_empty());
}

#[tokio::test]
async fn a_model_can_have_a_point_of_its_own() {
    let session = Session::with(3, 40).await;
    let runtime = &session.runtime;
    let set = |percent| AppCommand::SetCompactAt {
        profile_id: "teller".into(),
        model: "test-model".into(),
        percent,
    };
    let mut events = runtime.subscribe();
    runtime.dispatch(set(Some(35))).await.expect("saved");
    let points = drain_events(&mut events)
        .into_iter()
        .find_map(|event| match event {
            AppEvent::LimitsLoaded { compact_at, .. } => Some(compact_at),
            _ => None,
        });
    let points = points.expect("the limits are shown again");
    assert_eq!((points.len(), points[0].percent), (1, 35));

    let profiles = runtime.store.provider_profiles(runtime.project_id).unwrap();
    let mut profile = profiles[0].clone();
    assert_eq!(runtime.compact_percent(&profile).unwrap(), 35);
    profile.model = "another-model".into();
    let usual = runtime.run_budget_for_project().unwrap().compact_percent;
    assert_eq!(runtime.compact_percent(&profile).unwrap(), usual);

    runtime.dispatch(set(None)).await.expect("removed");
    profile.model = "test-model".into();
    assert_eq!(runtime.compact_percent(&profile).unwrap(), usual);
    assert!(runtime.dispatch(set(Some(0))).await.is_err());
}

#[tokio::test]
async fn the_newest_summary_is_taken_back_first() {
    let session = Session::with(8, 40).await;
    let runtime = &session.runtime;
    let id = runtime.session_id();
    for part in [
        SummaryPart::Before(session.run(5)),
        SummaryPart::From(session.run(6)),
    ] {
        let done = session.summarize("", part).await;
        assert_eq!(done.status, CompactionStatus::Success, "{}", done.reason);
    }
    assert_eq!(session.marks().len(), 2);
    let last = runtime.take_back_last_summary(id).expect("the part");
    assert!(last.part.is_some());
    let left = session.marks();
    assert_eq!((left.len(), left[0].part), (1, None));
    let first = runtime.take_back_last_summary(id).expect("the start");
    assert_eq!(first.id, left[0].id);
    assert!(session.marks().is_empty());
    let none = runtime.take_back_last_summary(id).unwrap_err().to_string();
    assert!(none.contains("no summary"), "{none}");
    assert_eq!(session.read().await, ((0..8).collect(), 0));
}

#[tokio::test]
async fn a_point_is_set_for_the_model_in_use() {
    let session = Session::with(1, 40).await;
    let runtime = &session.runtime;
    let set = |percent| runtime.set_compact_at_here(runtime.session_id(), percent);
    assert_eq!(set(Some(50)).unwrap(), "test-model");
    let profile = &runtime.store.provider_profiles(runtime.project_id).unwrap()[0];
    assert_eq!(runtime.compact_percent(profile).unwrap(), 50);
    set(None).unwrap();
    assert_ne!(runtime.compact_percent(profile).unwrap(), 50);
    assert!(set(Some(120)).is_err());
}
