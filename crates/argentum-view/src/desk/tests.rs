// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    questions::{AskedChoice, AskedQuestion},
    reply_steps::{step_start, thought_mark, tool_mark},
    ApprovalRequest, ApprovalScope, Capability, ChangePreview, ConversationMessage, FileChangeKind,
    SessionSummary, Sha256Digest, SteeringStatus, Task, ToolResultState, ToolTrace,
};
use time::OffsetDateTime;

use super::*;
use crate::{
    jobs::Job,
    turn::{Act, Phase, Step},
    voice::{Reading, Voice},
};
use argentum_domain::{code::CODE_TOOL, modules::VoiceChoice};

pub const NOW: i64 = 1_798_200_000_000;

pub(super) fn at(ms: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(ms / 1000).unwrap()
}

/// The runtime's side of a project with two chats.
pub(super) struct Stage {
    pub desk: Desk,
    project: Project,
    pub(super) chats: [SessionId; 2],
    pub now: i64,
}

impl Stage {
    pub fn new() -> Self {
        let project = Project {
            id: Uuid::new_v4(),
            name: "argentum".into(),
            workspace_root: "A:/work".into(),
            created_at: at(NOW),
        };
        let mut stage = Self {
            desk: Desk::default(),
            project,
            chats: [Uuid::new_v4(), Uuid::new_v4()],
            now: NOW,
        };
        stage.desk.news(News::Ready, NOW);
        stage.workspace(Some(stage.chats[0]));
        stage.talk(0, Vec::new(), Vec::new());
        stage.event(AppEvent::ProviderProfilesSnapshot {
            profiles: vec![
                profile("cloud", "big", true),
                profile("local", "small", false),
            ],
        });
        stage.desk.out.clear();
        stage.desk.take_dirty();
        stage
    }

    pub fn chat(&self) -> SessionId {
        self.chats[0]
    }

    pub fn event(&mut self, event: AppEvent) {
        self.desk.news(News::Event(Box::new(event)), self.now);
    }

    pub fn workspace(&mut self, active: Option<SessionId>) {
        let session = |id, title: &str| SessionSummary {
            id,
            title: title.into(),
            created_at: at(NOW),
            updated_at: at(NOW),
            pinned: false,
            archived: false,
            files_changed: 0,
        };
        let snapshot = WorkspaceSnapshot {
            project: self.project.clone(),
            sessions: vec![
                session(self.chats[0], "First"),
                session(self.chats[1], "New session"),
            ],
            active_session_id: active,
        };
        self.event(AppEvent::WorkspaceStateLoaded(snapshot));
    }

    pub fn talk(
        &mut self,
        chat: usize,
        messages: Vec<ConversationMessage>,
        tool_traces: Vec<ToolTrace>,
    ) {
        let snapshot = self.snapshot(chat, messages, tool_traces);
        self.event(AppEvent::ConversationSnapshotLoaded(snapshot));
    }

    pub fn snapshot(
        &self,
        chat: usize,
        messages: Vec<ConversationMessage>,
        tool_traces: Vec<ToolTrace>,
    ) -> ConversationSnapshot {
        ConversationSnapshot {
            left_out: Vec::new(),
            plan: None,
            taken_back: None,
            recap: None,
            questions: Vec::new(),
            undos: Vec::new(),
            continues: None,
            compactions: Vec::new(),
            project_id: self.project.id,
            session_id: self.chats[chat],
            messages,
            tool_traces,
            steering: Vec::new(),
            attachments: Vec::new(),
            usage_totals: Vec::new(),
            has_older: false,
        }
    }

    pub fn message(
        &self,
        chat: usize,
        run: RunId,
        role: ConversationRole,
        text: &str,
    ) -> ConversationMessage {
        ConversationMessage {
            id: Uuid::new_v4(),
            project_id: self.project.id,
            session_id: self.chats[chat],
            run_id: run,
            role,
            text: text.into(),
            reasoning: String::new(),
            usage: None,
            profile_id: "cloud".into(),
            model: "big".into(),
            status: ConversationMessageStatus::Complete,
            created_at: at(self.now),
        }
    }

    /// Sends, and gives the run that was ordered.
    pub fn send(&mut self, text: &str) -> RunId {
        assert!(self.desk.send(text, self.now));
        let Some(Order::Send { run, .. }) = self
            .desk
            .out
            .iter()
            .rev()
            .find(|order| matches!(order, Order::Send { .. }))
        else {
            panic!("nothing was sent: {:?}", self.desk.out);
        };
        *run
    }

    pub fn state(&mut self, run_id: RunId, lifecycle: TaskLifecycle) {
        self.event(AppEvent::RunStatusChanged { run_id, lifecycle });
    }

    pub fn approval(&mut self, run_id: RunId, tool: &str, target: &str, can: Capability) -> Uuid {
        let id = Uuid::new_v4();
        self.event(AppEvent::ApprovalRequested(ApprovalRequest {
            id,
            run_id,
            tool_id: tool.into(),
            action: "Execute explicit shell command".into(),
            target: target.into(),
            binding: Sha256Digest("0".into()),
            reason: "Argentum requested permission to execute explicit shell command.".into(),
            capabilities: vec![can],
            scope: ApprovalScope::Once,
            expires_at: None,
        }));
        id
    }
}

fn profile(id: &str, model: &str, selected: bool) -> ProviderProfile {
    ProviderProfile {
        id: id.into(),
        label: id.to_uppercase(),
        kind: argentum_domain::ProviderKind::OpenAiCompatible,
        endpoint: format!("https://{id}.example/v1/"),
        model: model.into(),
        selected,
    }
}

fn say(run_id: RunId, text: &str) -> AppEvent {
    AppEvent::AssistantDelta {
        run_id,
        text: text.into(),
    }
}

fn think(run_id: RunId, text: String) -> AppEvent {
    AppEvent::AssistantReasoningDelta { run_id, text }
}

#[test]
fn a_short_name_is_never_that_of_another_model() {
    let mut stage = Stage::new();
    let list = |names: &[(&str, &str)]| {
        let models = names.iter().map(|(id, label)| ProviderModel {
            id: (*id).into(),
            label: (*label).into(),
            ..ProviderModel::default()
        });
        AppEvent::ProviderModelsSnapshot {
            provider_id: "cloud".into(),
            selected_model: "big".into(),
            models: models.collect(),
            source: Default::default(),
        }
    };
    stage.event(list(&[
        ("a", "Claude Sonnet 5.6"),
        ("b-Q4_K_M.gguf", "Qwen3.5-4B-Q4_K_M"),
        ("b-Q8_0.gguf", "Qwen3.5-4B-Q8_0"),
        ("deepseek-chat", "deepseek-chat"),
    ]));
    let desk = &stage.desk;
    assert_eq!(desk.short_name("cloud", "a", true), "Sonnet 5.6");
    assert_eq!(desk.short_name("cloud", "a", false), "Claude Sonnet 5.6");
    // How it is stored is all that tells them apart.
    for (id, name) in [
        ("b-Q4_K_M.gguf", "Qwen3.5-4B-Q4_K_M"),
        ("b-Q8_0.gguf", "Qwen3.5-4B-Q8_0"),
        ("deepseek-chat", "deepseek-chat"),
        ("not-listed", "not-listed"),
    ] {
        assert_eq!(desk.short_name("cloud", id, true), name);
    }
    assert_eq!(desk.maker("cloud", "a"), Some(Maker::Claude));
    assert_eq!(desk.maker("cloud", "deepseek-chat"), Some(Maker::DeepSeek));
    assert_eq!(desk.maker("cloud", "not-listed"), None);
}

#[test]
fn a_message_shows_at_once_and_the_stored_chat_moves_nothing() {
    let mut stage = Stage::new();
    let run = stage.send("  Fix the import  ");
    assert_eq!(stage.desk.turn(0).unwrap().prompt, "Fix the import");
    assert_eq!(stage.desk.state(stage.chats[0]), State::Live);
    stage.state(run, TaskLifecycle::Planning);
    let call = Uuid::new_v4();
    let trace = |result| ToolTrace {
        id: call,
        run_id: run,
        tool_id: "read_text".into(),
        summary: "src/import.rs".into(),
        result,
        duration_ms: Some(3),
        within: None,
    };
    let mark = format!("{}{}", thought_mark(1200), tool_mark(0, &call.to_string()));
    stage.event(think(run, "Read it".into()));
    stage.event(think(run, mark.clone()));
    stage.event(AppEvent::ToolStarted(trace(ToolResultState::Running)));
    stage.event(AppEvent::ToolFinished(trace(ToolResultState::Succeeded)));
    stage.event(think(run, step_start(0)));
    stage.event(say(run, "Done."));
    let before = stage.desk.turn(0).unwrap();
    stage.desk.take_dirty();
    stage.now += 4_000;

    let mut reply = stage.message(0, run, ConversationRole::Assistant, "Done.");
    reply.reasoning = format!("Read it{mark}{}", step_start(0));
    let messages = vec![
        stage.message(0, run, ConversationRole::User, "Fix the import"),
        reply,
    ];
    let traces = vec![trace(ToolResultState::Succeeded)];
    stage.state(run, TaskLifecycle::Complete);
    stage.talk(0, messages.clone(), traces.clone());
    let dirty = stage.desk.take_dirty();
    assert!(!dirty.all, "the whole chat was drawn again");
    let watched = stage.desk.turn(0).unwrap();
    assert_eq!(watched.steps().len(), before.steps().len());
    assert_eq!(watched.phase, Phase::Ended(Outcome::Done));
    assert_eq!(watched.seconds, 4);
    assert_eq!(stage.desk.state(stage.chats[0]), State::Quiet);

    // Opened again it has the same steps, now from what was stored.
    stage.desk.open_chat(stage.chats[1]);
    stage.talk(1, Vec::new(), Vec::new());
    assert!(stage.desk.is_home());
    stage.desk.open_chat(stage.chats[0]);
    stage.talk(0, messages, traces);
    let stored = stage.desk.turn(0).unwrap();
    let steps =
        |turn: &Turn| -> Vec<Step> { turn.steps().iter().map(|(_, step)| step.clone()).collect() };
    assert_eq!(steps(&watched), steps(&stored));
    assert_eq!(stage.desk.entries()[0].model, "big");
}

#[test]
fn the_first_message_makes_a_chat() {
    let mut stage = Stage::new();
    stage.desk.go_home();
    assert_eq!((stage.desk.open(), stage.desk.title()), (None, "New chat"));
    let run = stage.send("Hello");
    assert!(matches!(
        stage.desk.out.last(),
        Some(Order::Send { chat: None, .. })
    ));
    // The runtime reports its own choice of chat in between. That moves nothing.
    stage.workspace(Some(stage.chats[0]));
    assert_eq!(stage.desk.open(), None);
    let chat = stage.chats[1];
    stage.desk.news(News::Sending { run, chat }, NOW);
    assert_eq!(stage.desk.open(), Some(chat));
    assert_eq!(stage.desk.entries().len(), 1);
    // A phone that opens another chat does not take this one away.
    stage.workspace(Some(stage.chats[0]));
    assert_eq!(stage.desk.open(), Some(chat));
}

#[test]
fn a_run_goes_on_while_another_chat_is_open() {
    let mut stage = Stage::new();
    let run = stage.send("Long work");
    stage.state(run, TaskLifecycle::Running);
    stage.event(say(run, "First part."));
    stage.desk.open_chat(stage.chats[1]);
    stage.talk(1, Vec::new(), Vec::new());
    assert!(stage.desk.is_home() && stage.desk.working().is_none());
    stage.event(say(run, " Second part."));
    stage.approval(run, "execute_shell", "ls", Capability::ExecuteShell);
    assert_eq!(stage.desk.state(stage.chats[0]), State::NeedsYou);
    assert_eq!(stage.desk.ask(), None, "a question from another chat");
    assert_eq!(stage.desk.elsewhere().unwrap().id, stage.chats[0]);

    stage.desk.open_chat(stage.chats[0]);
    assert_eq!(
        stage.desk.working(),
        Some(run),
        "the run shows before the chat is read"
    );
    let stored = vec![stage.message(0, run, ConversationRole::User, "Long work")];
    stage.talk(0, stored, Vec::new());
    assert!(stage.desk.ask().is_some());
    let turn = stage.desk.turn(0).unwrap();
    assert!(turn.is_live());
    assert!(
        matches!(&turn.steps()[0].1, Step::Said { text, .. } if text == "First part. Second part.")
    );
}

#[test]
fn every_reply_is_read_when_it_is_whole_and_wanted() {
    let mut stage = Stage::new();
    let mut voice = Voice::default();
    voice.allow(true, true);
    let read = |voice: &mut Voice| {
        let orders = std::mem::take(&mut voice.out).into_iter();
        let texts = orders.filter_map(|order| match order {
            Order::Job(Job::ReadAloud { text, .. }) => Some(text),
            _ => None,
        });
        texts.collect::<Vec<_>>()
    };
    let run = |stage: &mut Stage, voice: &mut Voice, end| {
        let run = stage.send("Work");
        voice.watch(&stage.desk);
        stage.event(say(run, "All tests pass."));
        voice.watch(&stage.desk);
        assert_eq!(voice.reading(), None, "it is not whole yet");
        stage.state(run, end);
        voice.watch(&stage.desk);
        voice.watch(&stage.desk);
        run
    };
    run(&mut stage, &mut voice, TaskLifecycle::Complete);
    assert!(read(&mut voice).is_empty(), "nobody asked for that");

    voice.choose(VoiceChoice {
        every_reply: true,
        ..VoiceChoice::default()
    });
    let done = run(&mut stage, &mut voice, TaskLifecycle::Complete);
    assert_eq!(voice.reading(), Some(Reading::Reply(done)));
    assert_eq!(read(&mut voice), ["All tests pass."]);
    voice.stop_reading();
    run(&mut stage, &mut voice, TaskLifecycle::Cancelled);
    assert!(read(&mut voice).is_empty(), "a stopped run has no reply");

    // Another chat is open when it ends.
    let run = stage.send("Work");
    voice.watch(&stage.desk);
    stage.event(say(run, "Done."));
    stage.desk.open_chat(stage.chats[1]);
    stage.talk(1, Vec::new(), Vec::new());
    voice.watch(&stage.desk);
    stage.state(run, TaskLifecycle::Complete);
    voice.watch(&stage.desk);
    assert!(read(&mut voice).is_empty());
}

#[test]
fn text_for_a_run_goes_in_or_waits_for_its_end() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    stage.state(run, TaskLifecycle::Running);
    assert!(stage.desk.send("Also the docs", NOW));
    let Some(Order::Steer { id, .. }) = stage.desk.out.last().cloned() else {
        panic!()
    };
    let status = |entry_id, lifecycle| {
        AppEvent::SteeringChanged(SteeringStatus {
            version: 1,
            entry_id,
            project_id: stage.project.id,
            session_id: stage.chats[0],
            run_id: run,
            position: 1,
            text_bytes: 1,
            lifecycle,
            reason: None,
        })
    };
    let included = status(id, SteeringLifecycle::Included);
    stage.event(included.clone());
    stage.event(included);
    assert!(stage.desk.notes().is_empty());
    let told = stage.desk.turn(0).unwrap();
    assert_eq!(told.steps().len(), 1);
    assert!(matches!(&told.steps()[0].1, Step::Told(text) if text == "Also the docs"));

    // The run is too busy for this one, and this one is meant for later.
    assert!(stage.desk.send("Too late", NOW));
    let id = stage.desk.notes()[0].id;
    stage.desk.news(
        News::NotSteered {
            id,
            why: String::new(),
        },
        NOW,
    );
    assert!(stage.desk.send_after("And then this", NOW));
    assert!(stage.desk.notes().iter().all(|note| note.into.is_none()));
    let second = stage.desk.notes()[1].id;
    assert_eq!(
        stage
            .desk
            .take_note(second)
            .map(|note| note.text)
            .as_deref(),
        Some("And then this")
    );

    stage.state(run, TaskLifecycle::Complete);
    assert!(stage.desk.notes().is_empty());
    assert_eq!(stage.desk.turn(1).unwrap().prompt, "Too late");
}

#[test]
fn a_stopped_run_leaves_the_next_message_to_the_person() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    stage.desk.send_after("Next", NOW);
    stage.desk.stop();
    assert!(matches!(
        stage.desk.out.last(),
        Some(Order::App(AppCommand::CancelRun { run_id })) if *run_id == run
    ));
    stage.state(run, TaskLifecycle::Cancelled);
    assert_eq!(stage.desk.notes().len(), 1);
    assert_eq!(stage.desk.entries().len(), 1);
    stage.desk.send_waiting(NOW);
    assert_eq!(stage.desk.turn(1).unwrap().prompt, "Next");
}

#[test]
fn a_message_the_runtime_refuses_is_not_lost() {
    let mut stage = Stage::new();
    let run = stage.send("Hello");
    let error = Some("no provider is configured".into());
    stage.desk.news(
        News::Sent {
            run,
            taken: false,
            error,
        },
        NOW,
    );
    let turn = stage.desk.turn(0).unwrap();
    assert_eq!(turn.phase, Phase::Ended(Outcome::Failed));
    assert_eq!(turn.problem.as_ref().unwrap().act, Some(Act::AddProvider));
    // Reading the chat again keeps it, because only this window has it.
    stage.talk(0, Vec::new(), Vec::new());
    assert_eq!(stage.desk.turn(0).unwrap().prompt, "Hello");
    stage.desk.again(0, NOW);
    assert_eq!(stage.desk.entries().len(), 1);
    assert_ne!(stage.desk.entries()[0].run, run);
}

#[test]
fn an_answer_is_sent_once() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    let target = "cargo test\ncwd app; timeout 120000 ms; keeps running in the background past the timeout, up to 30 minutes; environment RUST_LOG";
    let id = stage.approval(run, "execute_shell", target, Capability::ExecuteShell);
    let ask = stage.desk.ask().unwrap().clone();
    assert_eq!(
        (ask.title.as_str(), ask.what.as_str()),
        ("Run this command?", "cargo test")
    );
    assert_eq!(
        ask.notes,
        [
            "In app",
            "Keeps running in the background, up to 30 minutes",
            "Sets RUST_LOG"
        ]
    );
    assert_eq!(ask.always.as_ref().unwrap().scope, ApprovalScope::Action);
    stage.desk.out.clear();
    stage.desk.answer(id, Some(ApprovalScope::Action));
    stage.desk.answer(id, None);
    assert_eq!(
        stage.desk.out,
        [Order::App(AppCommand::ApproveTool {
            approval_id: id,
            scope: ApprovalScope::Action,
        })]
    );
    assert!(stage.desk.answering(&ask));
    stage.event(AppEvent::ApprovalResolved {
        approval_id: id,
        approved: true,
    });
    assert_eq!(stage.desk.ask(), None);
}

#[test]
fn a_question_about_files_shows_what_would_change() {
    let mut stage = Stage::new();
    let run_id = stage.send("Work");
    let id = stage.approval(run_id, "edit_text", "src/a.rs", Capability::WriteFiles);
    assert_eq!(stage.desk.ask().unwrap().title, "Change these files?");
    let preview = |kind| ChangePreview {
        relative_path: "src/a.rs".into(),
        kind,
        additions: 1,
        removals: 1,
        diff: Some("--- src/a.rs\n+++ src/a.rs\n@@ -7 +7 @@\n-old\n+new\n".into()),
        truncated: false,
    };
    let shows = |stage: &mut Stage, approval_id, changes| {
        stage.event(AppEvent::ApprovalPreview {
            approval_id,
            run_id,
            changes,
        });
    };
    // One that belongs to another question changes nothing here.
    let one = vec![preview(FileChangeKind::Modified)];
    shows(&mut stage, Uuid::new_v4(), one.clone());
    assert!(stage.desk.ask().unwrap().changes.is_empty());
    shows(&mut stage, id, one);
    let ask = stage.desk.ask().unwrap();
    assert_eq!(ask.title, "Change this file?");
    let lines: Vec<&str> = ask.changes[0].lines.iter().map(|line| &*line.1).collect();
    assert_eq!(lines, ["Line 7", "old", "new"]);
    // It is still there when everything is said anew.
    stage.desk.say_anew();
    assert_eq!(stage.desk.ask().unwrap().changes.len(), 1);
}

#[test]
fn what_went_wrong_is_said_in_the_language_that_is_spoken_now() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    let error = Some("provider returned retryable HTTP 429".to_owned());
    let taken = true;
    stage.desk.news(News::Sent { run, taken, error }, stage.now);
    let said = |stage: &Stage| {
        let turn = stage.desk.turn(0).unwrap();
        turn.problem.as_ref().unwrap().text.clone()
    };
    let english = said(&stage);
    say::speak_here(Some(say::Language::German));
    stage.desk.say_anew();
    assert_eq!(
        said(&stage),
        "Das Limit des Anbieters ist vorerst aufgebraucht."
    );
    say::speak_here(None);
    stage.desk.say_anew();
    assert_eq!(said(&stage), english);
}

#[test]
fn a_question_about_a_server_shows_what_the_tool_gets() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    let mut ask = |input: &str| {
        let id = Uuid::new_v4();
        let said = "Argentum requested permission to use a connected server.";
        stage.event(AppEvent::ApprovalRequested(ApprovalRequest {
            id,
            run_id: run,
            tool_id: "extension".into(),
            action: "Use a connected server".into(),
            target: "Tickets: close".into(),
            binding: Sha256Digest("0".into()),
            reason: format!(
                "{said}\nInput: {input}\nA longer approval allows Tickets: close only, with any input."
            ),
            capabilities: vec![Capability::UseExtensions],
            scope: ApprovalScope::Once,
            expires_at: None,
        }));
        let ask = stage.desk.ask().unwrap().clone();
        stage.event(AppEvent::ApprovalResolved {
            approval_id: id,
            approved: false,
        });
        ask
    };
    let one = ask(r#"{"number":7,"why":"Done, see: a.rs"}"#);
    assert_eq!(one.title, "Use Tickets?");
    assert_eq!(one.what, "close\nnumber: 7\nwhy: Done, see: a.rs");
    assert!(one.notes.is_empty(), "{:?}", one.notes);
    let always = one.always.unwrap();
    assert_eq!(always.covers, "close in this project, with any input");
    // A line break inside of a value cannot look like another value.
    let two = ask(r#"{"why":"a\nnumber: 9"}"#);
    assert_eq!(two.what, "close\nwhy: \"a\\nnumber: 9\"");
    assert_eq!(ask("{}").what, "close");
    // One that is cut is shown as it is.
    let cut = ask(r#"{"why":"aaa [12 more bytes not shown]"#);
    assert!(cut.what.ends_with("[12 more bytes not shown]"));
}

/// The question names what is read: every app, one app, every window or one window.
#[test]
fn a_look_says_what_is_looked_at() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    for (target, title, what) in [
        ("apps on this phone", "See which apps you have?", ""),
        ("app \"Clock\"", "Read this app?", "App \"Clock\""),
        ("open windows", "Look at your open windows?", ""),
        ("window \"Clock\"", "Read this window?", "Window \"Clock\""),
    ] {
        let id = stage.approval(run, "desktop_look", target, Capability::ControlDesktop);
        let ask = stage.desk.ask().unwrap();
        assert_eq!((ask.title.as_str(), ask.what.as_str()), (title, what));
        stage.event(AppEvent::ApprovalResolved {
            approval_id: id,
            approved: false,
        });
    }
}

/// A longer answer must say everything it lets happen.
#[test]
fn wide_answers_are_labeled_as_wide() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    for (tool, can, always, wider) in [
        ("execute_shell", Capability::ExecuteShell, true, 2),
        ("edit_text", Capability::WriteFiles, false, 2),
        ("web_fetch", Capability::Network, true, 0),
        ("argentum_update", Capability::WriteFiles, false, 0),
        ("desktop_run", Capability::ControlDesktop, false, 2),
        ("extension", Capability::UseExtensions, true, 2),
        (CODE_TOOL, Capability::ExternalProcess, true, 0),
    ] {
        let id = stage.approval(run, tool, "example.com: read", can);
        let ask = stage.desk.ask().unwrap().clone();
        assert_eq!(
            (ask.always.is_some(), ask.wider.len()),
            (always, wider),
            "{tool}"
        );
        for offer in &ask.wider {
            assert!(offer.covers.starts_with("Every "), "{}", offer.covers);
            assert!(matches!(
                offer.scope,
                ApprovalScope::Run | ApprovalScope::Session
            ));
        }
        if let Some(offer) = &ask.always {
            assert_eq!(offer.scope, ApprovalScope::Action);
        }
        stage.event(AppEvent::ApprovalResolved {
            approval_id: id,
            approved: false,
        });
    }
    // A tool without a permission is asked for each time: a longer answer keeps nothing.
    let mut request = ApprovalRequest {
        id: Uuid::new_v4(),
        run_id: run,
        tool_id: "widgets".into(),
        action: "Change the widgets".into(),
        target: "Tests".into(),
        binding: Sha256Digest("0".into()),
        reason: String::new(),
        capabilities: Vec::new(),
        scope: ApprovalScope::Once,
        expires_at: None,
    };
    let ask = Ask::new(&request, None);
    assert!(ask.always.is_none() && ask.wider.is_empty(), "{ask:?}");
    request.capabilities = vec![Capability::ReadFiles];
    assert_eq!(Ask::new(&request, None).wider.len(), 2);
}

#[test]
fn a_model_of_the_same_provider_is_for_this_chat() {
    let mut stage = Stage::new();
    stage.desk.choose_model("cloud", "other");
    stage.desk.choose_model("local", "small");
    let chat = stage.chats[0];
    assert_eq!(
        stage.desk.out,
        [
            Order::App(AppCommand::SetSessionModel {
                session_id: chat,
                model: Some("other".into()),
            }),
            Order::App(AppCommand::ActivateProviderModel {
                provider_id: "local".into(),
                model: "small".into(),
            }),
        ]
    );
    stage.event(AppEvent::SessionModelChanged {
        session_id: chat,
        profile_id: "cloud".into(),
        model: Some("other".into()),
    });
    assert_eq!(stage.desk.model(), Some("other"));
    stage.desk.go_home();
    assert_eq!(stage.desk.model(), Some("big"));
    let providers = stage.desk.providers();
    assert_eq!(providers[0].id, "cloud");
    assert!(providers[0].models[0].picked && !providers[1].models[0].picked);
}

/// Some Claude models cannot stop thinking, so Off is not offered for them. Whoever has it
/// off gets the lowest level there and keeps Off everywhere else.
#[test]
fn off_is_offered_only_where_thinking_can_stop() {
    let mut stage = Stage::new();
    let mut claude = profile("anthropic", "claude-opus-5-6", true);
    claude.kind = argentum_domain::ProviderKind::Anthropic;
    claude.endpoint = "https://api.anthropic.com/v1/".into();
    stage.event(AppEvent::ProviderProfilesSnapshot {
        profiles: vec![claude],
    });
    let mut desk = stage.desk;
    desk.preferences.thinking = ThinkingMode::Off;
    let levels = |model| desk.levels_of("anthropic", model);
    assert!(!levels("claude-opus-5-6").contains(&ThinkingMode::Off));
    assert_eq!(levels("claude-opus-5-6").len(), 4);
    assert!(levels("claude-opus-4-8").contains(&ThinkingMode::Off));
    assert!(levels("claude-haiku-4-5").contains(&ThinkingMode::Off));
    let now = |model| desk.thinking_of("anthropic", model);
    assert_eq!(now("claude-opus-5-6"), ThinkingMode::Low);
    assert_eq!(now("claude-opus-4-8"), ThinkingMode::Off);
}

#[test]
fn a_question_waits_for_the_next_message() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    stage.desk.send_after("Unrelated", NOW);
    stage.event(AppEvent::QuestionAsked {
        run_id: run,
        question: "Which one?".into(),
        choices: vec!["A".into(), "B".into()],
        questions: Vec::new(),
    });
    stage.state(run, TaskLifecycle::Complete);
    assert_eq!(stage.desk.question().unwrap().shown().choices.len(), 2);
    assert_eq!(
        stage.desk.notes().len(),
        1,
        "a waiting message is not the answer"
    );
    let asked = stage.desk.turn(0).unwrap();
    assert!(asked.is_asking() && asked.answer().is_none());
    stage.send("A");
    assert_eq!(stage.desk.question(), None);
    // What was asked stays in the chat, above what was replied.
    let asked = stage.desk.turn(0).unwrap();
    let (_, step) = &asked.steps()[asked.answer().unwrap()];
    assert!(!asked.is_asking());
    assert!(matches!(step, Step::Said { text, .. } if text == "Which one?\n\n- A\n- B"));
}

#[test]
fn questions_are_answered_one_after_the_other() {
    let choice = |text: &str| AskedChoice {
        text: text.into(),
        recommended: false,
    };
    let ask = |stage: &mut Stage| {
        let run_id = stage.send("Work");
        stage.event(AppEvent::QuestionAsked {
            run_id,
            question: "Which one?".into(),
            choices: vec!["A".into(), "B".into()],
            questions: vec![
                AskedQuestion {
                    text: "Which one?".into(),
                    choices: vec![choice("A"), choice("B")],
                    several: false,
                },
                AskedQuestion {
                    text: "What is it called?".into(),
                    choices: Vec::new(),
                    several: false,
                },
            ],
        });
        stage.state(run_id, TaskLifecycle::Complete);
        stage.desk.out.clear();
    };
    let sent = |stage: &mut Stage| {
        let out = std::mem::take(&mut stage.desk.out);
        out.into_iter().find_map(|order| match order {
            Order::Send { prompt, .. } => Some(prompt),
            _ => None,
        })
    };

    // By its number in the message box, then in words of one's own.
    let mut stage = Stage::new();
    ask(&mut stage);
    stage.desk.compose.write("2");
    assert_eq!(stage.desk.numbered_answers(), [1]);
    let told = stage.desk.heed("2".into(), NOW);
    assert_eq!((told, sent(&mut stage)), (Told::Done, None));
    let question = stage.desk.question().unwrap();
    assert_eq!((question.at(), question.count()), (1, 2));
    assert!(!stage.desk.answer_question(NOW), "nothing is answered yet");
    stage.desk.write_answer("Import");
    assert!(stage.desk.answer_question(NOW));
    let text = "> Which one?\nB\n\n> What is it called?\nImport";
    assert_eq!(sent(&mut stage).as_deref(), Some(text));
    assert_eq!(stage.desk.question(), None);

    // A message instead of the rest takes along what was answered.
    let mut stage = Stage::new();
    ask(&mut stage);
    stage.desk.choose_answer(0);
    assert!(!stage.desk.answer_question(NOW));
    let told = stage.desk.heed("Call it as you like".into(), NOW);
    let text = "> Which one?\nA\n\nCall it as you like";
    assert_eq!(told, Told::Message(text.into()));

    // Closed, it is only text in the chat.
    let mut stage = Stage::new();
    ask(&mut stage);
    stage.desk.fold_question();
    assert!(stage.desk.question().unwrap().folded);
    stage.desk.close_question();
    assert_eq!(stage.desk.question(), None);
    let asked = stage.desk.turn(0).unwrap();
    let (_, step) = &asked.steps()[asked.answer().unwrap()];
    let list = "1. Which one?\n   - A\n   - B\n2. What is it called?";
    assert!(matches!(step, Step::Said { text, .. } if text == list));
    let told = stage.desk.heed("2".into(), NOW);
    assert_eq!(told, Told::Message("2".into()));
}

#[test]
fn a_question_is_there_again_after_a_restart() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    stage.event(AppEvent::QuestionAsked {
        run_id: run,
        question: "Which one?".into(),
        choices: vec!["A".into(), "B".into()],
        questions: Vec::new(),
    });
    stage.state(run, TaskLifecycle::Complete);
    let asked = stage.desk.question().unwrap().all().to_vec();

    let mut again = Stage::new();
    let stored = |stage: &mut Stage| {
        let said = vec![
            stage.message(0, run, ConversationRole::User, "Work"),
            stage.message(
                0,
                run,
                ConversationRole::Assistant,
                "Which one?\n\n- A\n- B",
            ),
        ];
        let snapshot = ConversationSnapshot {
            questions: asked.clone(),
            ..stage.snapshot(0, said, Vec::new())
        };
        stage.event(AppEvent::ConversationSnapshotLoaded(snapshot));
    };
    stored(&mut again);
    let question = again.desk.question().expect("the question");
    assert_eq!(question.shown().choices.len(), 2);
    // It stands above the message box, so the chat does not say it too.
    assert!(again.desk.turn(0).unwrap().is_asking());
    again.desk.close_question();
    assert!(!again.desk.turn(0).unwrap().is_asking());
    stored(&mut again);
    assert_eq!(again.desk.question(), None, "closed stays closed");
}

#[test]
fn only_the_plan_of_the_agent_shows() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    let step = |id: &str| PlanStep {
        id: id.into(),
        title: "x".into(),
        detail: String::new(),
        complete: false,
        blocked: false,
    };
    stage.event(AppEvent::PlanUpdated {
        run_id: run,
        steps: vec![step("verify")],
    });
    assert!(stage.desk.plan().is_empty());
    stage.event(AppEvent::PlanUpdated {
        run_id: run,
        steps: vec![step("stage-1")],
    });
    assert_eq!(stage.desk.plan().len(), 1);
}

#[test]
fn a_run_from_a_phone_shows_here() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    stage.event(AppEvent::TaskAccepted(Task {
        id: Uuid::new_v4(),
        session_id: stage.chats[0],
        prompt: "From the phone".into(),
        lifecycle: TaskLifecycle::Queued,
        created_at: at(NOW),
    }));
    stage.state(run, TaskLifecycle::Planning);
    stage.event(say(run, "Hello"));
    let turn = stage.desk.turn(0).unwrap();
    assert_eq!(
        (turn.prompt.as_str(), turn.steps().len()),
        ("From the phone", 1)
    );
    assert_eq!(stage.desk.working(), Some(run));
}

#[test]
fn a_gap_in_the_reports_is_filled_from_what_was_stored() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    stage.event(say(run, "Hel"));
    stage.desk.news(News::Gap, NOW);
    stage.event(say(run, "!"));
    stage.state(run, TaskLifecycle::Complete);
    let stored = vec![
        stage.message(0, run, ConversationRole::User, "Work"),
        stage.message(0, run, ConversationRole::Assistant, "Hello!"),
    ];
    stage.talk(0, stored, Vec::new());
    let turn = stage.desk.turn(0).unwrap();
    assert!(matches!(&turn.steps()[0].1, Step::Said { text, .. } if text == "Hello!"));
}

#[test]
fn older_messages_come_in_front() {
    let mut stage = Stage::new();
    let (old, new) = (Uuid::new_v4(), Uuid::new_v4());
    let page = |stage: &Stage, run, has_older| ConversationSnapshot {
        left_out: Vec::new(),
        plan: None,
        taken_back: None,
        recap: None,
        questions: Vec::new(),
        undos: Vec::new(),
        continues: None,
        compactions: Vec::new(),
        project_id: stage.project.id,
        session_id: stage.chats[0],
        messages: vec![stage.message(0, run, ConversationRole::User, "Text")],
        tool_traces: Vec::new(),
        steering: Vec::new(),
        attachments: Vec::new(),
        usage_totals: Vec::new(),
        has_older,
    };
    let last = page(&stage, new, true);
    stage.event(AppEvent::ConversationSnapshotLoaded(last.clone()));
    stage.desk.out.clear();
    stage.desk.want_older();
    stage.desk.want_older();
    assert_eq!(stage.desk.out.len(), 1, "one page at a time");
    stage.desk.take_dirty();
    let first = page(&stage, old, false);
    stage.desk.news(News::Older(Box::new(first)), NOW);
    let dirty = stage.desk.take_dirty();
    assert_eq!((dirty.older, dirty.all), (1, false));
    let runs =
        |desk: &Desk| -> Vec<RunId> { desk.entries().iter().map(|entry| entry.run).collect() };
    assert_eq!(runs(&stage.desk), [old, new]);
    assert!(!stage.desk.has_older());
    // The next report of the last page keeps what was read before it.
    stage.event(AppEvent::ConversationSnapshotLoaded(last));
    assert_eq!(runs(&stage.desk), [old, new]);
    assert!(!stage.desk.has_older());
}

#[test]
fn trouble_is_said_in_plain_words() {
    for (message, act) in [
        (
            "provider returned HTTP 401: bad key",
            Some(Act::AddProvider),
        ),
        (
            "spend_limit_reached: this provider reported 1 tokens",
            Some(Act::Usage),
        ),
        ("provider returned retryable HTTP 503", Some(Act::TryAgain)),
        ("context_token_capacity_exceeded: x", Some(Act::NewChat)),
    ] {
        let problem = problem(message);
        assert_eq!(problem.act, act, "{message}");
        assert!(
            !problem.text.contains('_') && !problem.text.contains("HTTP"),
            "{}",
            problem.text
        );
    }
    assert_eq!(
        problem("context_busy: it works already").text,
        "It works already."
    );
    assert_eq!(problem("").text, "Something went wrong.");
}

#[test]
fn time_is_short() {
    let hour = 3_600_000;
    assert_eq!(ago(NOW - 20_000, NOW, 0), "now");
    assert_eq!(ago(NOW - 5 * 60_000, NOW, 0), "5m");
    let noon = NOW - NOW.rem_euclid(24 * hour) + 12 * hour;
    assert_eq!(ago(noon - 3 * hour, noon, 0), "3h");
    assert_eq!(ago(noon - 26 * hour, noon, 0).len(), 3);
    let row = |days: i64, pinned| Row {
        id: Uuid::nil(),
        title: String::new(),
        updated: noon - days * 24 * hour,
        pinned,
        archived: false,
    };
    let names: Vec<_> = [0, 1, 4, 30]
        .map(|days| group(&row(days, false), noon, 0))
        .to_vec();
    assert_eq!(names, ["Today", "Yesterday", "This week", "Earlier"]);
    assert_eq!(group(&row(30, true), noon, 0), "Pinned");
}

#[test]
fn a_command_that_is_cut_says_so_in_plain_sight() {
    let mut stage = Stage::new();
    let run = stage.send("Work");
    let start = "echo 1\n".repeat(280);
    let target =
        format!("{start}echo\n[512 more bytes not shown]\ncwd workspace root; timeout 1 ms");
    stage.approval(run, "execute_shell", &target, Capability::ExecuteShell);
    let ask = stage.desk.ask().expect("a question");
    assert_eq!(ask.what, format!("{start}echo"));
    assert_eq!(ask.notes, ["Only the start of this command is shown"]);
    assert_eq!(ask.always, None);
}

fn loaded(name: &str, bytes: &[u8]) -> Arc<Loaded> {
    let meta = argentum_domain::attachments::describe(name, bytes, None, None);
    Arc::new(Loaded {
        file: argentum_domain::attachments::FileAttachment {
            name: meta.name.clone(),
            data_base64: String::new(),
            pdf_text: None,
            pdf_pages: None,
        },
        seen: Seen {
            text: Some(String::from_utf8_lossy(bytes).into()),
            ..Seen::default()
        },
        meta,
    })
}

#[test]
fn files_and_a_skill_go_with_a_message_and_wait_for_a_run() {
    let mut stage = Stage::new();
    let path = PathBuf::from("A:/work/notes.md");
    stage.desk.attach(vec![Raw::File(path.clone())]);
    let Some(Order::Read { id, raw }) = stage.desk.out.pop() else {
        panic!("nothing is read");
    };
    assert_eq!(raw, Raw::File(path));
    assert!(stage.desk.compose.take().is_none(), "it is read first");
    let read = Ok(loaded("notes.md", b"# Notes"));
    stage.desk.news(News::Read { id, read }, NOW);
    stage.desk.compose.write("Use these");
    stage
        .desk
        .compose
        .choose_skill(Some("release-notes".into()));
    let message = stage.desk.compose.take().expect("a message");
    assert!(stage.desk.send(message.clone(), NOW));
    let Some(Order::Send {
        run,
        prompt,
        files,
        skill,
        ..
    }) = stage.desk.out.pop()
    else {
        panic!("nothing was sent");
    };
    assert_eq!(prompt, "Use these\n\n[skill: release-notes]");
    assert_eq!(files.len(), 1);
    assert_eq!(skill.as_deref(), Some("release-notes"));
    let turn = stage.desk.turn(0).unwrap();
    assert_eq!(turn.prompt, "Use these");
    assert_eq!(turn.files[0].meta.name, "notes.md");
    assert_eq!(turn.skill.as_deref(), Some("release-notes"));

    // A run that works takes only text, so this waits for its end.
    stage.state(run, TaskLifecycle::Planning);
    stage.desk.out.clear();
    assert!(stage.desk.send(message, NOW));
    assert!(stage.desk.out.is_empty());
    assert_eq!(stage.desk.notes()[0].files.len(), 1);
    assert_eq!(stage.desk.notes()[0].into, None);
    let id = stage.desk.notes()[0].id;
    let back = stage.desk.take_note(id).expect("it was not given yet");
    assert_eq!((back.files.len(), back.skill.is_some()), (1, true));
}

/// A model in use of which this is known, and a message with a picture for it.
fn with_picture(inputs: Option<&[ModelInput]>) -> Stage {
    let mut stage = Stage::new();
    stage.event(AppEvent::ProviderModelsSnapshot {
        provider_id: "cloud".into(),
        selected_model: "big".into(),
        models: vec![ProviderModel {
            id: "big".into(),
            inputs: inputs.map(<[ModelInput]>::to_vec),
            ..ProviderModel::default()
        }],
        source: Default::default(),
    });
    stage.desk.out.clear();
    stage
        .desk
        .attach(vec![Raw::File("A:/work/screen.png".into())]);
    let Some(Order::Read { id, .. }) = stage.desk.out.pop() else {
        panic!("nothing is read");
    };
    let read = Ok(loaded("screen.png", b"\x89PNG\r\n\x1a\n"));
    stage.desk.news(News::Read { id, read }, NOW);
    stage.desk.compose.write("What is wrong here?");
    stage
}

#[test]
fn a_picture_goes_to_a_model_nobody_knows_about_but_not_to_one_that_reads_none() {
    use ModelInput::{Image, Text};
    let mut book = Book::default();
    let why = |inputs: Option<&[ModelInput]>, book: &Book| {
        let blind = with_picture(inputs).desk.blind(book);
        blind.map(|(blind, _)| (blind, blind.stops()))
    };
    assert_eq!(why(Some(&[Text, Image]), &book), Some((Blind::Off, true)));
    book.set_modules(vec!["module.images".into()]);
    assert_eq!(why(Some(&[Text, Image]), &book), None);
    assert_eq!(why(Some(&[Text]), &book), Some((Blind::No, true)));
    assert_eq!(why(None, &book), Some((Blind::Unsure, false)));
    // The owner knows better.
    let own = crate::settings::Value::is("small, big");
    book.load("models.images", own).expect("a list");
    assert_eq!(why(Some(&[Text]), &book), None);
    assert_eq!(why(None, &book), None);
}

#[test]
fn a_refused_picture_is_said_where_nobody_knew() {
    use ModelInput::{Image, Text};
    let said = |inputs: Option<&[ModelInput]>, error: &str| {
        let mut stage = with_picture(inputs);
        let message = stage.desk.compose.take().expect("a message");
        assert!(stage.desk.send(message, NOW));
        let Some(Order::Send { run, .. }) = stage.desk.out.pop() else {
            panic!("nothing was sent");
        };
        stage.state(run, TaskLifecycle::Planning);
        let error = Some(error.to_owned());
        let sent = News::Sent {
            run,
            taken: true,
            error,
        };
        stage.desk.news(sent, NOW);
        let problem = stage.desk.turn(0).unwrap().problem.clone();
        problem.expect("a problem")
    };
    let refused = "provider returned HTTP 400: unknown variant image_url";
    let problem = said(None, refused);
    assert!(problem.text.contains("refused the picture"), "{problem:?}");
    assert_eq!(problem.act, Some(Act::ChooseModel));
    // It has another reason with a model that reads pictures, or with another answer.
    let sure = said(Some(&[Text, Image]), refused);
    let busy = said(None, "provider returned retryable HTTP 503");
    for other in [sure, busy] {
        assert!(!other.text.contains("picture"), "{other:?}");
    }
}

#[test]
fn stored_files_come_with_their_message_and_are_read_once() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    let text = "Use these\n\n[skill: release-notes]\n\n[attached files: notes.md]";
    let asked = stage.message(0, run, ConversationRole::User, text);
    let reply = stage.message(0, run, ConversationRole::Assistant, "Done.");
    let file = argentum_domain::attachments::MessageAttachment {
        message_id: asked.id,
        ordinal: 0,
        meta: loaded("notes.md", b"# Notes").meta.clone(),
    };
    let message = asked.id;
    let snapshot = ConversationSnapshot {
        left_out: Vec::new(),
        plan: None,
        taken_back: None,
        recap: None,
        questions: Vec::new(),
        undos: Vec::new(),
        continues: None,
        compactions: Vec::new(),
        project_id: stage.project.id,
        session_id: stage.chats[0],
        messages: vec![asked, reply],
        tool_traces: Vec::new(),
        steering: Vec::new(),
        attachments: vec![file],
        usage_totals: Vec::new(),
        has_older: false,
    };
    stage.event(AppEvent::ConversationSnapshotLoaded(snapshot));
    let turn = stage.desk.turn(0).unwrap();
    assert_eq!(turn.prompt, "Use these");
    assert_eq!(turn.skill.as_deref(), Some("release-notes"));
    let file = turn.files[0].clone();
    assert_eq!(file.place, Place::Stored(message, 0));

    stage.desk.out.clear();
    assert!(stage.desk.seen(&file).is_none());
    stage.desk.want_file(&file);
    stage.desk.want_file(&file);
    let wanted = Order::File {
        chat: stage.chats[0],
        message,
        ordinal: 0,
    };
    assert_eq!(std::mem::take(&mut stage.desk.out), [wanted]);
    let seen = News::File {
        message,
        ordinal: 0,
        seen: None,
    };
    stage.desk.news(seen, NOW);
    assert_eq!(stage.desk.seen(&file), Some(None), "it is gone");
    stage.desk.want_file(&file);
    assert!(stage.desk.out.is_empty());

    // The same again takes the files and the skill along.
    stage.desk.again(0, NOW);
    let Some(Order::Send { files, skill, .. }) = stage.desk.out.last() else {
        panic!("nothing was sent");
    };
    assert_eq!(files, &[file]);
    assert_eq!(skill.as_deref(), Some("release-notes"));
}

mod goals {
    use argentum_domain::{
        goal_supervision::{GoalInvocationState, GoalInvocationStatus},
        Goal, GoalCompletionReport, GoalLifecycle, GoalReportStatus, VerificationRunnerId,
    };

    use super::*;
    use crate::{
        desk::{ToGoal, Told},
        goal::{Aim, Own, Stand, Whole, Word, GO_ON},
    };

    impl Stage {
        fn aims(&mut self, aim: Aim) -> RunId {
            assert!(self.desk.set_goal(aim));
            let Some(Order::Goal(ToGoal::Set { by, .. })) = self.desk.out.pop() else {
                panic!("nothing set the goal");
            };
            by
        }

        fn has_goal(&mut self, goal: Option<&Goal>) {
            self.event(AppEvent::GoalSnapshotLoaded {
                session_id: self.chats[0],
                goal: goal.cloned().map(Box::new),
            });
        }

        /// A run ends, and everything about it arrived.
        fn ends(&mut self, run: RunId, lifecycle: TaskLifecycle) {
            self.state(run, lifecycle);
            let sent = News::Sent {
                run,
                taken: true,
                error: None,
            };
            self.desk.news(sent, NOW);
        }

        /// What was ordered since this was asked last.
        fn starts(&mut self) -> Vec<(RunId, Option<SessionId>, String, Option<GoalId>)> {
            let orders = std::mem::take(&mut self.desk.out).into_iter();
            let sent = orders.filter_map(|order| match order {
                Order::Send {
                    run,
                    chat,
                    prompt,
                    goal,
                    ..
                } => Some((run, chat, prompt, goal)),
                _ => None,
            });
            sent.collect()
        }

        fn told(&mut self) -> Vec<AppCommand> {
            let orders = std::mem::take(&mut self.desk.out).into_iter();
            let told = orders.filter_map(|order| match order {
                Order::Goal(ToGoal::Tell { what, .. }) => Some(what),
                _ => None,
            });
            told.collect()
        }

        fn writes(&mut self, text: &str) -> Told {
            self.desk.heed(Message::from(text), NOW)
        }

        fn is_set(&mut self) {
            let set = self.desk.out.iter().rev().find_map(|order| match order {
                Order::Goal(ToGoal::Set { by, .. }) => Some(*by),
                _ => None,
            });
            let set = News::GoalSet {
                by: set.expect("a goal on its way"),
                chat: Some(self.chats[0]),
                error: None,
            };
            self.desk.news(set, NOW);
        }

        fn works(&mut self, goal: &Goal, state: GoalInvocationState, why: Option<&str>) {
            self.event(AppEvent::GoalInvocationSnapshot {
                session_id: self.chats[0],
                invocation: Some(GoalInvocationStatus {
                    version: 1,
                    id: Uuid::new_v4(),
                    goal_id: goal.id,
                    project_id: self.project.id,
                    session_id: self.chats[0],
                    workspace_key: "work".into(),
                    owner_generation: None,
                    owner_claim_retired: false,
                    definition_revision: goal.definition_revision,
                    criteria_version: 1,
                    accounting_revision: Uuid::new_v4(),
                    iteration_limit: 16,
                    elapsed_seconds: 60,
                    started_at: at(NOW),
                    deadline_at: at(NOW + 60_000),
                    state,
                    attempts: Vec::new(),
                    evaluated_criteria: Vec::new(),
                    progress: Vec::new(),
                    delivery: None,
                    stop_reason: why.map(str::to_owned),
                    finished_at: None,
                }),
            });
        }
    }

    fn aim(text: &str) -> Aim {
        Aim {
            text: text.into(),
            ..Aim::default()
        }
    }

    #[test]
    fn a_goal_without_checks_starts_with_its_own_words() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        let by = stage.aims(aim("Import faster"));
        assert!(!stage.desk.set_goal(aim("Twice")));
        let goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        let set = News::GoalSet {
            by,
            chat: Some(chat),
            error: None,
        };
        stage.desk.news(set, NOW);
        let Some(Order::Send {
            prompt,
            goal: counts,
            ..
        }) = stage.desk.out.last()
        else {
            panic!("nothing was sent");
        };
        assert_eq!((prompt.as_str(), *counts), ("Import faster", Some(goal.id)));
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Working);
    }

    #[test]
    fn messages_count_while_the_goal_is_active_and_shown() {
        let mut stage = Stage::new();
        let mut goal = crate::goal::tests::goal("Import faster");
        let sends = |stage: &mut Stage| {
            let run = stage.send("Go on");
            stage.desk.news(
                News::Sent {
                    run,
                    taken: true,
                    error: None,
                },
                NOW,
            );
            let sent = stage.desk.out.iter().rev().find_map(|order| match order {
                Order::Send { goal, .. } => Some(*goal),
                _ => None,
            });
            sent.unwrap()
        };
        assert_eq!(sends(&mut stage), None);
        stage.has_goal(Some(&goal));
        assert_eq!(sends(&mut stage), Some(goal.id));
        stage.desk.count_goals(false);
        assert_eq!(sends(&mut stage), None);
        stage.desk.count_goals(true);
        goal.lifecycle = GoalLifecycle::Paused;
        stage.has_goal(Some(&goal));
        assert_eq!(sends(&mut stage), None);
    }

    #[test]
    fn a_goal_with_checks_works_by_itself_and_messages_wait() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        let mut goal = crate::goal::tests::goal("Import faster");
        goal.time_budget_seconds = Some(600);
        goal.accounting
            .as_mut()
            .unwrap()
            .counters
            .elapsed_milliseconds = 540_000;
        goal.acceptance = Some(
            argentum_domain::goal_supervision::GoalAcceptanceDefinition {
                version: 1,
                criteria: vec![crate::goal::tests::criterion(
                    VerificationRunnerId::CargoTestLocked,
                )],
                owner_attestation_required: true,
                configured_at: at(NOW),
            },
        );
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        assert_eq!(
            stage.desk.out.last(),
            Some(&Order::Goal(ToGoal::Work {
                chat,
                goal: goal.id,
                runs: 16,
                seconds: 60,
            }))
        );
        stage.works(&goal, GoalInvocationState::Active, None);
        assert_eq!(stage.desk.state(chat), State::Live);
        stage.desk.out.clear();
        // Between two of its runs a message has to wait, and goes out at the end.
        assert!(stage.desk.send("Mind the tests", NOW));
        assert!(stage.desk.out.is_empty());
        assert_eq!(stage.desk.notes().len(), 1);
        let stop = Some("owner_attestation_required");
        stage.works(&goal, GoalInvocationState::ReviewRequired, stop);
        assert!(stage.desk.notes().is_empty());
        assert!(matches!(stage.desk.out.last(), Some(Order::Send { .. })));
    }

    #[test]
    fn the_person_has_the_last_word() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        let mut goal = crate::goal::tests::goal("Import faster");
        goal.completion_report = Some(GoalCompletionReport {
            run_id: Uuid::new_v4(),
            status: GoalReportStatus::Complete,
            summary: "It takes 2 seconds now.".into(),
            reported_at: at(NOW),
        });
        stage.has_goal(Some(&goal));
        assert_eq!(stage.desk.state(chat), State::NeedsYou);
        let word = stage.desk.goal_shown(NOW).unwrap().word;
        assert_eq!(word, Some(Word::Reached("It takes 2 seconds now.".into())));
        stage.desk.answer_goal(true, NOW);
        let confirm = AppCommand::ConfirmGoalReport { goal_id: goal.id };
        assert_eq!(stage.told(), [confirm]);
        goal.completion_report = None;
        stage.has_goal(Some(&goal));
        stage.works(
            &goal,
            GoalInvocationState::ReviewRequired,
            Some("owner_attestation_required"),
        );
        stage.desk.answer_goal(true, NOW);
        let reached = ToGoal::Reached {
            chat,
            goal: goal.id,
        };
        assert_eq!(stage.desk.out.last(), Some(&Order::Goal(reached)));
        stage.has_goal(None);
        assert_eq!(stage.desk.goal_shown(NOW), None);
    }

    fn used_a_tool(goal: &mut Goal) {
        let account = goal.accounting.as_mut().unwrap();
        account.counters.tool_admissions += 1;
    }

    fn reports(goal: &mut Goal, run_id: RunId, status: GoalReportStatus) {
        goal.completion_report = Some(GoalCompletionReport {
            run_id,
            status,
            summary: "The import is fast.".into(),
            reported_at: at(NOW),
        });
    }

    #[test]
    fn a_goal_goes_on_run_after_run_until_the_agent_says_it_is_reached() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        let mut goal = crate::goal::tests::goal("Import faster");
        assert!(stage.desk.set_goal(aim("Import faster")));
        stage.has_goal(Some(&goal));
        stage.is_set();
        let first = stage.starts().remove(0);
        assert_eq!(
            (first.2.as_str(), first.3),
            ("Import faster", Some(goal.id))
        );

        // The step the runtime counted is known before the end of the run is.
        used_a_tool(&mut goal);
        reports(&mut goal, first.0, GoalReportStatus::Partial);
        stage.has_goal(Some(&goal));
        stage.state(first.0, TaskLifecycle::Complete);
        assert!(stage.starts().is_empty(), "its last reports may still come");
        let shown = stage.desk.goal_shown(NOW).unwrap();
        assert_eq!((shown.stand, shown.word), (Stand::Working, None));
        stage.ends(first.0, TaskLifecycle::Complete);
        let next = stage.starts().remove(0);
        assert_eq!(next.1, Some(chat));
        assert_eq!((next.2.as_str(), next.3), (GO_ON, Some(goal.id)));
        let turn = stage.desk.turn(stage.desk.entries().len() - 1).unwrap();
        assert_eq!(turn.own, Some(Own::Work));
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Working);
        assert!(stage.desk.goal_ticks());

        used_a_tool(&mut goal);
        reports(&mut goal, next.0, GoalReportStatus::Complete);
        stage.has_goal(Some(&goal));
        stage.state(next.0, TaskLifecycle::Complete);
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Waits);
        stage.ends(next.0, TaskLifecycle::Complete);
        assert!(stage.starts().is_empty(), "the person has the last word");
        assert_eq!(stage.desk.state(chat), State::NeedsYou);
        assert!(!stage.desk.goal_ticks());

        // Going on answers what was said.
        stage.desk.go_on(NOW);
        let dismiss = AppCommand::DismissGoalReport { goal_id: goal.id };
        assert!(stage.desk.goal().unwrap().completion_report.is_none());
        assert_eq!(stage.told(), [dismiss]);
    }

    #[test]
    fn a_goal_rests_when_two_runs_in_a_row_only_talk() {
        let mut stage = Stage::new();
        let goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        let first = stage.starts().remove(0).0;
        stage.ends(first, TaskLifecycle::Complete);
        let second = stage.starts().remove(0).0;
        stage.ends(second, TaskLifecycle::Complete);
        assert!(stage.starts().is_empty());
        let shown = stage.desk.goal_shown(NOW).unwrap();
        assert!(matches!(shown.word, Some(Word::Stopped(_))) && shown.goes);
        // The person wants it to go on, or writes something.
        stage.desk.go_on(NOW);
        let third = stage.starts().remove(0).0;
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().word, None);
        stage.ends(third, TaskLifecycle::Complete);
        assert_eq!(stage.starts().len(), 1);
    }

    #[test]
    fn what_does_not_end_well_leaves_the_goal_to_the_person() {
        let mut stage = Stage::new();
        let mut goal = crate::goal::tests::goal("Import faster");
        let mut ends = |stage: &mut Stage, how: TaskLifecycle, change: &dyn Fn(&mut Goal)| {
            stage.has_goal(Some(&goal));
            stage.desk.go_on(NOW);
            let run = stage.starts().remove(0).0;
            used_a_tool(&mut goal);
            let mut changed = goal.clone();
            change(&mut changed);
            stage.has_goal(Some(&changed));
            stage.ends(run, how);
            stage.starts().len()
        };
        let same = |_: &mut Goal| {};
        assert_eq!(ends(&mut stage, TaskLifecycle::Complete, &same), 1);
        let run = stage.desk.working().unwrap();
        stage.ends(run, TaskLifecycle::Failed);
        assert_eq!(ends(&mut stage, TaskLifecycle::Failed, &same), 0);
        assert_eq!(ends(&mut stage, TaskLifecycle::Cancelled, &same), 0);
        // The hour it had is over.
        let spent = |goal: &mut Goal| {
            goal.time_budget_seconds = Some(3_600);
            let account = goal.accounting.as_mut().unwrap();
            account.counters.elapsed_milliseconds = 3_600_000;
        };
        assert_eq!(ends(&mut stage, TaskLifecycle::Complete, &spent), 0);
        let shown = stage.desk.goal_shown(NOW).unwrap();
        assert_eq!(shown.line(), "The time is used up.");
        assert!(!shown.goes);
        let paused = |goal: &mut Goal| goal.lifecycle = GoalLifecycle::Paused;
        assert_eq!(ends(&mut stage, TaskLifecycle::Complete, &paused), 0);
        // Hidden goals do nothing.
        let counts = ends(&mut stage, TaskLifecycle::Complete, &same);
        assert_eq!(counts, 1);
        stage.desk.count_goals(false);
        let run = stage.desk.working().unwrap();
        used_a_tool(&mut goal);
        stage.has_goal(Some(&goal));
        stage.ends(run, TaskLifecycle::Complete);
        assert!(stage.starts().is_empty());
    }

    #[test]
    fn stopping_a_run_pauses_the_goal_it_works_for() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        let mut goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        let run = stage.starts().remove(0).0;
        stage.desk.stop();
        assert!(stage
            .desk
            .out
            .contains(&Order::App(AppCommand::CancelRun { run_id: run })));
        assert_eq!(stage.told(), [AppCommand::PauseGoal]);
        // Even when the run was just done, nothing starts anymore.
        used_a_tool(&mut goal);
        stage.has_goal(Some(&goal));
        stage.ends(run, TaskLifecycle::Complete);
        assert!(stage.starts().is_empty());
        goal.lifecycle = GoalLifecycle::Paused;
        stage.has_goal(Some(&goal));
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Paused);

        // Meanwhile a message does not count, and stopping it changes no goal.
        let other = stage.send("What time is it?");
        assert_eq!(stage.starts()[0].3, None);
        assert!(!stage.desk.goal_ticks());
        stage.desk.stop();
        assert_eq!(stage.told(), []);
        // Going on now waits for that run, however it ends.
        stage.desk.go_on(NOW);
        let resume = ToGoal::Tell {
            chat,
            what: AppCommand::ResumeGoal,
        };
        assert_eq!(stage.desk.out, [Order::Goal(resume)]);
        goal.lifecycle = GoalLifecycle::Active;
        stage.has_goal(Some(&goal));
        stage.desk.out.clear();
        stage.ends(other, TaskLifecycle::Cancelled);
        assert_eq!(stage.starts()[0].2, GO_ON);
    }

    #[test]
    fn a_request_nobody_knows_the_use_of_counts_when_the_person_goes_on() {
        let mut stage = Stage::new();
        let mut goal = crate::goal::tests::goal("Import faster");
        let account = goal.accounting.as_mut().unwrap();
        account.counters.unresolved_tokens = 900;
        account.stop_reason = Some("goal_usage_unresolved".into());
        stage.has_goal(Some(&goal));
        assert!(stage.desk.goal_shown(NOW).unwrap().goes);
        stage.desk.go_on(NOW);
        assert_eq!(
            stage.desk.out[0],
            Order::Goal(ToGoal::Tell {
                chat: stage.chats[0],
                what: AppCommand::ResumeGoal,
            })
        );
        assert_eq!(stage.starts().len(), 1);
    }

    #[test]
    fn a_message_that_waits_goes_before_the_next_run() {
        let mut stage = Stage::new();
        let mut goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        let run = stage.starts().remove(0).0;
        assert!(stage.desk.send_after("Mind the tests", NOW));
        used_a_tool(&mut goal);
        stage.has_goal(Some(&goal));
        stage.ends(run, TaskLifecycle::Complete);
        let sent = stage.starts();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].2.as_str(), sent[0].3),
            ("Mind the tests", Some(goal.id))
        );
        stage.ends(sent[0].0, TaskLifecycle::Complete);
        assert_eq!(stage.starts()[0].2, GO_ON);
    }

    #[test]
    fn a_goal_goes_on_while_another_chat_is_open() {
        let mut stage = Stage::new();
        let (chat, other) = (stage.chats[0], stage.chats[1]);
        let mut goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        let run = stage.starts().remove(0).0;
        assert!(stage.desk.send_after("Mind the tests", NOW));
        stage.desk.open_chat(other);
        used_a_tool(&mut goal);
        stage.has_goal(Some(&goal));
        stage.ends(run, TaskLifecycle::Complete);
        let sent = stage.starts().remove(0);
        assert_eq!((sent.1, sent.2.as_str()), (Some(chat), "Mind the tests"));
        used_a_tool(&mut goal);
        stage.has_goal(Some(&goal));
        stage.ends(sent.0, TaskLifecycle::Complete);
        let sent = stage.starts().remove(0);
        assert_eq!((sent.1, sent.2.as_str()), (Some(chat), GO_ON));
        // The open chat shows nothing of it, and the list says that it works.
        assert_eq!(stage.desk.open(), Some(other));
        assert!(stage.desk.entries().is_empty() && !stage.desk.is_busy());
        assert_eq!(stage.desk.state(chat), State::Live);
        stage.desk.open_chat(chat);
        assert_eq!(stage.desk.working(), Some(sent.0));
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Working);
    }

    #[test]
    fn a_message_can_set_a_goal() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        assert!(matches!(stage.writes("Say /goal"), Told::Message(_)));
        assert!(matches!(stage.writes("/goal"), Told::Goal));
        // Nothing to pause here.
        assert!(matches!(stage.writes("/goal pause"), Told::Done));
        assert_eq!(stage.desk.notice().unwrap().text, "This chat has no goal.");

        assert!(matches!(stage.writes("./goal Import faster"), Told::Done));
        let Some(Order::Goal(ToGoal::Set {
            aim,
            anew,
            chat: of,
            ..
        })) = stage.desk.out.last()
        else {
            panic!("nothing set the goal");
        };
        assert_eq!(
            (aim.text.as_str(), *anew, *of),
            ("Import faster", true, Some(chat))
        );
        assert!(aim.is_open() && !aim.is_checked());
        let goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.is_set();
        let run = stage.starts().remove(0);
        assert_eq!((run.2.as_str(), run.3), ("Import faster", Some(goal.id)));

        // Another one waits for the run, and then takes the place of this one.
        assert!(matches!(stage.writes("/goal Export faster"), Told::Done));
        assert_eq!(stage.desk.notes()[0].text, "/goal Export faster");
        stage.ends(run.0, TaskLifecycle::Complete);
        let set = stage.desk.out.iter().find_map(|order| match order {
            Order::Goal(ToGoal::Set { aim, anew, .. }) => Some((aim.text.clone(), *anew)),
            _ => None,
        });
        assert_eq!(set, Some(("Export faster".into(), true)));
        assert!(stage.starts().is_empty() && stage.desk.notes().is_empty());
    }

    #[test]
    fn a_message_that_sets_a_goal_comes_back_when_that_fails() {
        let mut stage = Stage::new();
        let chat = stage.chat();
        assert!(matches!(stage.writes("/goal Import faster"), Told::Done));
        let Some(Order::Goal(ToGoal::Set { by, .. })) = stage.desk.out.pop() else {
            panic!("nothing set the goal");
        };
        let failed = News::GoalSet {
            by,
            chat: Some(chat),
            error: Some("a goal or verified completion run is already active".into()),
        };
        stage.desk.news(failed, NOW);
        assert_eq!(stage.desk.compose.text(), "/goal Import faster");
        assert!(stage.desk.notice().is_some() && stage.starts().is_empty());
        // While goals are hidden it is a message like any other.
        stage.desk.count_goals(false);
        assert!(matches!(stage.writes("/goal Import"), Told::Message(_)));
    }

    #[test]
    fn a_goal_goes_away_with_the_run_that_works_for_it() {
        let mut stage = Stage::new();
        let mut goal = crate::goal::tests::goal("Import faster");
        stage.has_goal(Some(&goal));
        stage.desk.go_on(NOW);
        let run = stage.starts().remove(0).0;
        assert!(matches!(stage.writes("/goal clear"), Told::Done));
        assert_eq!(stage.told(), [AppCommand::PauseGoal]);
        assert_eq!(stage.desk.goal_shown(NOW), None);
        goal.lifecycle = GoalLifecycle::Paused;
        stage.has_goal(Some(&goal));
        stage.ends(run, TaskLifecycle::Cancelled);
        assert_eq!(stage.told(), [AppCommand::ClearGoal]);
        stage.has_goal(None);
        assert_eq!(stage.desk.goal(), None);

        // It can come back, and nothing starts then.
        assert!(stage.desk.return_goal(aim("Import faster")));
        stage.has_goal(Some(&crate::goal::tests::goal("Import faster")));
        stage.is_set();
        assert!(stage.starts().is_empty());
        assert_eq!(stage.desk.goal_shown(NOW).unwrap().stand, Stand::Waits);
    }

    #[test]
    fn a_goal_in_a_new_chat_opens_that_chat() {
        let mut stage = Stage::new();
        stage.desk.go_home();
        let by = stage.aims(Aim {
            whole: Whole {
                tokens: Some(1_000_000),
                ..Whole::default()
            },
            ..aim("Import faster")
        });
        assert_eq!(stage.desk.open(), None);
        let chat = stage.chats[1];
        stage.desk.news(
            News::GoalSet {
                by,
                chat: Some(chat),
                error: Some("goal accounting: goal_invocation_active".into()),
            },
            NOW,
        );
        assert_eq!(stage.desk.open(), Some(chat));
        assert!(stage.desk.notice().is_some());
        assert!(!stage.desk.is_busy());
    }
}

/// A provider that does not say its models has its reason beside its name. Nobody asked
/// for the list by hand, so nothing else speaks of it.
#[test]
fn a_list_that_did_not_come_is_said_beside_its_provider() {
    let mut stage = Stage::new();
    let id = stage.desk.providers()[0].id.clone();
    let beside = |stage: &Stage| {
        let all = stage.desk.providers();
        let one = all.into_iter().find(|one| one.id == id);
        one.and_then(|one| one.trouble)
    };
    let order = AppCommand::ListProviderModels {
        provider_id: id.clone(),
    };
    let error = "Cloud did not return its models within 20 s.".to_owned();
    stage.desk.news(
        News::Failed {
            order: Box::new(order),
            error: error.clone(),
        },
        NOW,
    );
    assert!(beside(&stage).is_some());
    assert!(stage.desk.notice().is_none());

    // The list from before stays, and the reason still stands there only.
    let list = |source| AppEvent::ProviderModelsSnapshot {
        provider_id: id.clone(),
        selected_model: "big".into(),
        models: Vec::new(),
        source,
    };
    let failed = || AppEvent::Error {
        message: error.clone(),
        recoverable: true,
    };
    stage.event(list(ProviderCatalogSource::Live));
    assert!(beside(&stage).is_none());
    stage.event(list(ProviderCatalogSource::Cached));
    stage.event(failed());
    assert!(beside(&stage).is_some());
    assert!(stage.desk.notice().is_none());

    // Any other trouble is said where the work is.
    stage.event(failed());
    assert!(stage.desk.notice().is_some());
}
