// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets through the whole runtime: the agent writes them with the owner's yes, and
//! what one runs or reads needs a yes of its own.

use super::*;
use argentum_domain::widgets::{
    DrawnPart, KeptWidget, Widget, WidgetAuthor, WidgetPlace, WidgetReading, WidgetSource,
    WidgetState,
};
use argentum_domain::{GrantIssuer, GrantScope, GrantSubject};
use serde_json::{json, Value};
use std::time::Duration;

const WATCHDOG: Duration = Duration::from_secs(20);

struct Script {
    tool: &'static str,
    call: Arc<Mutex<Option<Value>>>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

#[async_trait]
impl ModelProvider for Script {
    fn id(&self) -> &'static str {
        "widget-script"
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
        self.requests.lock().unwrap().push(request);
        let call = self.call.lock().unwrap().clone().filter(|_| first);
        let event = match call {
            Some(arguments) => ProviderEvent::ToolCall(ModelToolCall {
                id: format!("widgets-{}", Uuid::new_v4()),
                name: self.tool.into(),
                arguments: arguments.to_string(),
            }),
            None => ProviderEvent::Delta("done".into()),
        };
        for event in [event, ProviderEvent::Completed] {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

pub(super) struct Fixture {
    pub(super) root: tempfile::TempDir,
    pub(super) owner: TestRuntime,
    call: Arc<Mutex<Option<Value>>>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    events: Mutex<broadcast::Receiver<AppEvent>>,
}

impl Fixture {
    async fn new() -> Self {
        Self::with("widgets").await
    }

    /// The agent calls this tool.
    pub(super) async fn with(tool: &'static str) -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("tests.json"),
            r#"{"passed": 41, "failed": ["parser", "store"]}"#,
        )
        .unwrap();
        let workspace = WorkspaceManager::new(
            CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap(),
        );
        let (call, requests) = (Arc::default(), Arc::default());
        let mut providers = ProviderRegistry::default();
        providers.register(Script {
            tool,
            call: Arc::clone(&call),
            requests: Arc::clone(&requests),
        });
        let owner = test_runtime(
            Store::open_in_memory().unwrap(),
            providers,
            ToolRegistry::with_builtins(workspace.clone()),
            workspace,
        );
        configure_selected_provider(&owner, "widget-script").await;
        let events = Mutex::new(owner.subscribe());
        Self {
            root,
            owner,
            call,
            requests,
            events,
        }
    }

    /// The module is on, in a mode that asks.
    pub(super) async fn on() -> Self {
        let fixture = Self::new().await;
        fixture.switch("module.widgets").await;
        fixture.mode("guided").await;
        fixture
    }

    pub(super) async fn switch(&self, capability: &str) {
        self.does(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: capability.into(),
            enabled: true,
        })
        .await;
    }

    pub(super) async fn mode(&self, id: &str) {
        self.does(AppCommand::SelectExecutionProfile {
            profile_id: id.into(),
        })
        .await;
    }

    pub(super) async fn does(&self, command: AppCommand) {
        let said = format!("{command:?}");
        self.owner
            .dispatch(command)
            .await
            .unwrap_or_else(|error| panic!("{said}: {error}"));
    }

    pub(super) fn heard(&self) -> Vec<AppEvent> {
        drain_events(&mut self.events.lock().unwrap())
    }

    /// Lets the agent make one call, and answers when it is asked. Gives the question.
    pub(super) async fn agent(&self, call: Value, yes: bool) -> Option<ApprovalRequest> {
        *self.call.lock().unwrap() = Some(call);
        self.requests.lock().unwrap().clear();
        let mut events = self.owner.subscribe();
        let runtime = self.owner.runtime.clone();
        let mut run = tokio::spawn(async move {
            runtime
                .dispatch(AppCommand::SubmitTask {
                    prompt: "show the tests".into(),
                })
                .await
        });
        let mut asked = None;
        tokio::time::timeout(WATCHDOG, async {
            loop {
                tokio::select! {
                    done = &mut run => break done.unwrap().expect("the run ends well"),
                    event = events.recv() => {
                        let Ok(AppEvent::ApprovalRequested(approval)) = event else {
                            continue;
                        };
                        let answer = if yes {
                            AppCommand::ApproveTool {
                                approval_id: approval.id,
                                scope: ApprovalScope::Once,
                            }
                        } else {
                            AppCommand::RejectTool { approval_id: approval.id }
                        };
                        self.does(answer).await;
                        asked = Some(approval);
                    }
                }
            }
        })
        .await
        .expect("run watchdog");
        asked
    }

    /// The tools that the model was offered last.
    pub(super) fn offered(&self) -> Vec<String> {
        let requests = self.requests.lock().unwrap();
        let last = requests.last().expect("a request");
        last.tools.iter().map(|tool| tool.name.clone()).collect()
    }

    /// What the model got back for its call.
    pub(super) fn answer(&self) -> String {
        let requests = self.requests.lock().unwrap();
        let last = requests.last().expect("a request");
        let results = last.tool_exchanges.iter().flat_map(|one| &one.results);
        results
            .map(|result| result.content.clone())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn list(&self) -> Vec<KeptWidget> {
        self.owner.store.widgets().unwrap()
    }

    async fn keep(&self, widget: Value) {
        self.does(AppCommand::SaveWidget {
            kept: Box::new(self.kept(widget)),
        })
        .await;
    }

    fn kept(&self, widget: Value) -> KeptWidget {
        KeptWidget {
            widget: serde_json::from_value::<Widget>(widget).expect("a widget"),
            by: WidgetAuthor::Owner,
            chat: None,
            project: Some(self.owner.project_id),
            at: None,
        }
    }

    async fn reads(&self, id: &str) -> WidgetReading {
        self.heard();
        self.does(AppCommand::RefreshWidget { id: id.into() }).await;
        self.last_reading()
    }

    fn last_reading(&self) -> WidgetReading {
        let events = self.heard();
        let read = events.into_iter().rev().find_map(|event| match event {
            AppEvent::WidgetRead(reading) => Some(*reading),
            _ => None,
        });
        read.expect("a reading")
    }
}

fn tests_widget() -> Value {
    json!({
        "id": "tests", "title": "Tests", "source": {"file": "tests.json"},
        "parts": [
            {"kind": "value", "label": "Passed", "value": "{{passed}}"},
            {"kind": "list", "each": "failed", "items": ["{{.}}"]},
        ],
    })
}

/// A command that prints its words on every system.
fn prints(words: &str) -> Value {
    let argv = if cfg!(windows) {
        json!(["cmd", "/C", format!("echo {words}")])
    } else {
        json!(["sh", "-c", format!("echo {words}")])
    };
    json!({"id": "says", "title": "Says", "source": {"command": argv}, "every": 30})
}

fn source_of(widget: &Value) -> WidgetSource {
    serde_json::from_value(widget["source"].clone()).unwrap()
}

fn text_of(reading: &WidgetReading) -> &str {
    match reading.parts.as_slice() {
        [DrawnPart::Text { text, .. }] => text,
        parts => panic!("{parts:?}"),
    }
}

#[tokio::test]
async fn the_agent_shows_a_widget_only_with_the_module_on_and_a_yes() {
    let fixture = Fixture::new().await;
    let write = json!({"action": "write", "widget": tests_widget()});
    assert!(fixture.agent(write.clone(), true).await.is_none());
    let offered = |fixture: &Fixture| {
        let requests = fixture.requests.lock().unwrap();
        requests[0].tools.iter().any(|tool| tool.name == "widgets")
    };
    assert!(!offered(&fixture), "a module that is off offers no tool");
    assert!(fixture.list().is_empty());

    fixture.switch("module.widgets").await;
    fixture.mode("guided").await;
    let asked = fixture
        .agent(write.clone(), false)
        .await
        .expect("a question");
    assert!(offered(&fixture));
    assert_eq!(asked.target, "Tests");
    assert!(
        asked
            .reason
            .ends_with("Show the widget Tests in the sidebar. It reads tests.json."),
        "{}",
        asked.reason
    );
    assert!(fixture.list().is_empty(), "no yes, no widget");

    fixture.heard();
    fixture
        .agent(write.clone(), true)
        .await
        .expect("a question");
    let kept = fixture.list();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].by, WidgetAuthor::Agent);
    assert_eq!(kept[0].chat, Some(fixture.owner.session_id()));
    let change = fixture.heard().into_iter().find_map(|event| match event {
        AppEvent::WidgetsLoaded { widgets, change } if !widgets.is_empty() => change,
        _ => None,
    });
    let change = change.expect("the window is told");
    assert_eq!((change.by, change.gone), (WidgetAuthor::Agent, false));
    assert_eq!(change.before, None);
    // The agent sees what the person sees.
    let answer = fixture.answer();
    assert!(answer.contains("Passed: 41"), "{answer}");
    assert!(answer.contains("- parser"), "{answer}");

    // Looking asks nothing, and neither does a mode that never asks.
    assert!(fixture
        .agent(json!({"action": "list"}), true)
        .await
        .is_none());
    fixture.mode("full-access").await;
    let gone = json!({"action": "remove", "id": "tests"});
    assert!(fixture.agent(gone.clone(), true).await.is_none());
    assert!(fixture.list().is_empty());
    assert!(fixture.agent(gone, true).await.is_none());
    let answer = fixture.answer();
    assert!(
        answer.contains("There is no widget named tests"),
        "{answer}"
    );
}

#[tokio::test]
async fn a_wrong_path_and_a_wrong_widget_are_told_to_the_agent() {
    let fixture = Fixture::on().await;
    let mut widget = tests_widget();
    widget["parts"][0]["value"] = json!("{{count}}");
    let write = json!({"action": "write", "widget": widget});
    fixture.agent(write, true).await.expect("a question");
    let answer = fixture.answer();
    assert!(answer.contains("does not have: count"), "{answer}");
    let wrong = json!({"action": "write", "widget": {"id": "Tests!", "title": "Tests"}});
    assert!(fixture.agent(wrong, true).await.is_none(), "nothing to ask");
    let answer = fixture.answer();
    assert!(answer.contains("a-z, digits and dashes"), "{answer}");
}

#[tokio::test]
async fn a_command_waits_for_a_yes_of_its_own() {
    let fixture = Fixture::on().await;
    let widget = prints("hello");
    let source = source_of(&widget);
    fixture.keep(widget).await;
    assert_eq!(fixture.reads("says").await.state, WidgetState::Asks);

    // A yes for the whole chat was given to the agent, not to this.
    for capability in [Capability::ExecuteCommands, Capability::ExternalProcess] {
        let session = GrantSubject::Session {
            session_id: fixture.owner.session_id(),
        };
        let grant = ApprovalGrantRecord {
            id: Uuid::new_v4(),
            audit_id: Uuid::new_v4(),
            capability,
            scope: GrantScope::Session,
            subject: session,
            created_at: now(),
            expires_at: None,
            issuer: GrantIssuer::User,
            reason: "test".into(),
            revoked_at: None,
        };
        fixture
            .owner
            .store
            .save_approval_grant(fixture.owner.project_id, &grant)
            .unwrap();
    }
    assert_eq!(fixture.reads("says").await.state, WidgetState::Asks);

    let allow = |source: WidgetSource| AppCommand::AllowWidget {
        id: "says".into(),
        source,
    };
    // Neither a client nor a yes to something else counts.
    assert!(matches!(
        fixture.owner.runtime.dispatch(allow(source.clone())).await,
        Err(RuntimeError::LocalAuthorityRequired)
    ));
    let other = source_of(&prints("something else"));
    assert!(matches!(
        fixture.owner.dispatch(allow(other)).await,
        Err(RuntimeError::WidgetRejected(_))
    ));
    assert_eq!(fixture.reads("says").await.state, WidgetState::Asks);

    fixture.heard();
    fixture.does(allow(source)).await;
    let events = fixture.heard();
    let grants: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::ApprovalGrantIssued(grant) => Some(grant.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(grants.len(), 2);
    assert!(grants
        .iter()
        .all(|grant| grant.scope == GrantScope::Action
            && matches!(&grant.subject, GrantSubject::Action { tool_id, .. } if tool_id == "execute_argv")));
    assert_eq!(text_of(&fixture.reads("says").await), "hello");

    // The agent changes the command: the yes does not go with it.
    let write = json!({"action": "write", "widget": prints("bye")});
    fixture.agent(write, true).await.expect("a question");
    let answer = fixture.answer();
    assert!(answer.contains("waits until the user allows"), "{answer}");
    assert_eq!(fixture.reads("says").await.state, WidgetState::Asks);
    fixture.keep(prints("hello")).await;
    assert_eq!(text_of(&fixture.reads("says").await), "hello");

    // Taken back in the list of what is allowed, it stops.
    fixture
        .does(AppCommand::RevokeApprovalGrant {
            grant_id: grants[0].id,
        })
        .await;
    assert_eq!(fixture.reads("says").await.state, WidgetState::Asks);
}

#[tokio::test]
async fn a_command_that_fails_says_why() {
    let fixture = Fixture::on().await;
    fixture.mode("full-access").await;
    let mut widget = prints("hello");
    widget["source"] = json!({"command": ["argentum-has-no-such-program"]});
    fixture.keep(widget.clone()).await;
    let reading = fixture.reads("says").await;
    assert_eq!(
        reading.state,
        WidgetState::Failed("argentum-has-no-such-program was not found.".into())
    );
    widget["source"] = if cfg!(windows) {
        json!({"command": ["cmd", "/C", "exit 3"]})
    } else {
        json!({"command": ["sh", "-c", "exit 3"]})
    };
    fixture.keep(widget).await;
    assert_eq!(
        fixture.reads("says").await.state,
        WidgetState::Failed("The command failed.".into())
    );
}

#[tokio::test]
async fn a_file_is_read_under_the_rules_for_files() {
    let fixture = Fixture::on().await;
    let outside = fixture.root.path().with_extension("outside.txt");
    std::fs::write(&outside, "secret").unwrap();
    let read = |path: String| json!({"id": "file", "title": "File", "source": {"file": path}});
    let up = format!("../{}", outside.file_name().unwrap().to_string_lossy());
    for path in [up, outside.display().to_string().replace('\\', "/")] {
        fixture.keep(read(path)).await;
        let reading = fixture.reads("file").await;
        assert!(reading.parts.is_empty(), "{reading:?}");
        assert!(!matches!(reading.state, WidgetState::Ready), "{reading:?}");
    }
    std::fs::remove_file(outside).unwrap();
    fixture.keep(read("gone.txt".into())).await;
    assert_eq!(
        fixture.reads("file").await.state,
        WidgetState::Failed("gone.txt is not there.".into())
    );
    std::fs::write(fixture.root.path().join("note.txt"), "first\nsecond").unwrap();
    fixture.keep(read("note.txt".into())).await;
    assert_eq!(text_of(&fixture.reads("file").await), "first\nsecond");
}

#[tokio::test]
async fn a_page_needs_its_module_and_a_yes_for_its_host() {
    let fixture = Fixture::on().await;
    let widget = json!({
        "id": "page", "title": "Page", "source": {"page": "https://example.invalid/now"},
    });
    fixture.keep(widget.clone()).await;
    assert_eq!(
        fixture.reads("page").await.state,
        WidgetState::Off("The Web fetch module is off.".into())
    );
    fixture.switch("module.web-fetch").await;
    assert_eq!(fixture.reads("page").await.state, WidgetState::Asks);
    // Allowed, it is read, and what went wrong with the network is said.
    fixture
        .does(AppCommand::AllowWidget {
            id: "page".into(),
            source: source_of(&widget),
        })
        .await;
    let reading = fixture.last_reading();
    assert!(
        matches!(reading.state, WidgetState::Failed(_)),
        "{reading:?}"
    );
}

#[tokio::test]
async fn argentum_tells_what_it_knows_without_a_question() {
    let fixture = Fixture::on().await;
    fixture
        .keep(json!({
            "id": "here", "title": "Here", "place": "status-bar", "source": "argentum",
            "parts": [
                {"kind": "text", "text": "{{project}}"},
                {"kind": "value", "label": "Today", "value": "{{today.tokens}}"},
                {"kind": "text", "text": "{{chat.model}} {{chat.mode}}"},
            ],
        }))
        .await;
    let reading = fixture.reads("here").await;
    assert_eq!(reading.state, WidgetState::Ready);
    assert!(reading.missing.is_empty(), "{reading:?}");
    let folder = fixture.root.path().file_name().unwrap().to_string_lossy();
    assert!(
        matches!(&reading.parts[0], DrawnPart::Text { text, .. } if *text == folder),
        "{reading:?}"
    );
}

#[tokio::test]
async fn widgets_are_moved_spread_and_taken_away() {
    let fixture = Fixture::on().await;
    let named = |id: &str| json!({"id": id, "title": id, "parts": [{"kind": "text", "text": "x"}]});
    for id in ["a", "b", "c"] {
        fixture.keep(named(id)).await;
    }
    let order = |fixture: &Fixture| {
        let list = fixture.list().into_iter();
        list.map(|kept| kept.widget.id).collect::<Vec<_>>().concat()
    };
    let moves = |id: &str, place, before: Option<&str>, at| AppCommand::MoveWidget {
        id: id.into(),
        place,
        before: before.map(str::to_owned),
        at,
    };
    fixture
        .does(moves("c", WidgetPlace::Sidebar, Some("a"), None))
        .await;
    assert_eq!(order(&fixture), "cab");
    fixture
        .does(moves("c", WidgetPlace::StatusBar, None, None))
        .await;
    assert_eq!(order(&fixture), "abc");
    fixture
        .does(moves("a", WidgetPlace::Floating, None, Some((5_000, 20))))
        .await;
    let first = fixture.list().remove(0);
    assert_eq!(
        (first.widget.place, first.at),
        (WidgetPlace::Floating, Some((1_000, 20)))
    );

    let spread = |on| AppCommand::ShowWidgetEverywhere { id: "a".into(), on };
    fixture.does(spread(true)).await;
    assert_eq!(fixture.list()[0].project, None);
    fixture.does(spread(false)).await;
    assert_eq!(fixture.list()[0].project, Some(fixture.owner.project_id));

    fixture.heard();
    fixture
        .does(AppCommand::RemoveWidget { id: "b".into() })
        .await;
    let change = fixture.heard().into_iter().find_map(|event| match event {
        AppEvent::WidgetsLoaded { change, .. } => change,
        _ => None,
    });
    let change = change.expect("a change");
    assert!(change.gone);
    // It can be brought back as it was.
    fixture
        .does(AppCommand::SaveWidget {
            kept: change.before.expect("the widget before"),
        })
        .await;
    assert_eq!(order(&fixture), "acb");

    for ix in 3..24 {
        fixture.keep(named(&format!("w{ix}"))).await;
    }
    let one_more = AppCommand::SaveWidget {
        kept: Box::new(fixture.kept(named("last"))),
    };
    assert!(matches!(
        fixture.owner.dispatch(one_more).await,
        Err(RuntimeError::WidgetRejected(why)) if why.contains("24")
    ));

    // While the module is off nothing is shown, read or changed, and nothing is lost.
    fixture
        .does(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: "module.widgets".into(),
            enabled: false,
        })
        .await;
    fixture.heard();
    fixture.does(AppCommand::ListWidgets).await;
    assert!(fixture.heard().iter().any(
        |event| matches!(event, AppEvent::WidgetsLoaded { widgets, .. } if widgets.is_empty())
    ));
    assert!(matches!(
        fixture
            .owner
            .dispatch(AppCommand::RefreshWidget { id: "a".into() })
            .await,
        Err(RuntimeError::CapabilityDisabled(_))
    ));
    assert_eq!(fixture.list().len(), 24);
}
