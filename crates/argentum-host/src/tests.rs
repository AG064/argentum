// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The real runtime with a stand-in model on this computer. The project and its data
//! are in a temporary folder.

mod export;
mod market;
mod rewind;
mod settings;
mod trees;
mod voice;

use std::{
    io::Write,
    net::{TcpListener, TcpStream},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use argentum_view::{
    desk::{Desk, State},
    domain::{ApprovalScope, SteeringLifecycle, UiPatch},
    jobs::Report,
    known::Known,
    settings::Book,
    turn::{Act, Outcome, Phase, Step, Turn},
};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{stand_in::*, *};

/// The runtime and what a window knows of it.
struct Room {
    host: Option<Host>,
    news: UnboundedReceiver<News>,
    desk: Desk,
    known: Known,
    book: Book,
    /// What came of the jobs.
    reports: Vec<Report>,
    /// The commands that were refused, and why.
    refused: Vec<String>,
    /// How many messages a run took while it worked.
    taken_in: usize,
    secrets: Arc<Secrets>,
    silent: Arc<Silent>,
    root: TempDir,
}

impl Room {
    fn empty() -> Self {
        Self::open(tempfile::tempdir().expect("a folder"), Arc::default())
    }

    fn with(model: &Model) -> Self {
        let mut room = Self::empty();
        connect(&room.host.as_ref().expect("open").orders(), model);
        room.until("the model", |desk| {
            desk.profile()
                .is_some_and(|profile| profile.id == "stand-in")
        });
        room
    }

    fn open(root: TempDir, secrets: Arc<Secrets>) -> Self {
        let silent = Arc::default();
        let (host, news) = Host::start(source_with(&root, secrets.clone(), Arc::clone(&silent)));
        let mut room = Self {
            host: Some(host),
            news,
            desk: Desk::default(),
            known: Known::default(),
            book: Book::default(),
            reports: Vec::new(),
            refused: Vec::new(),
            taken_in: 0,
            secrets,
            silent,
            root,
        };
        room.until("the start", |desk| desk.ready() && desk.project().is_some());
        room
    }

    fn again(mut self) -> Self {
        self.host.take().expect("open").close();
        Self::open(self.root, self.secrets)
    }

    fn pump(&mut self) {
        while let Ok(news) = self.news.try_recv() {
            self.known.hear(&news, &mut self.book);
            match &news {
                News::Ready => self.desk.out.extend(Known::first()),
                News::Report(report) => self.reports.push(report.clone()),
                News::Failed { order, error } => self.refused.push(format!("{order:?}: {error}")),
                News::Event(event) => {
                    self.taken_in += usize::from(matches!(
                        event.as_ref(),
                        AppEvent::SteeringChanged(status)
                            if status.lifecycle == SteeringLifecycle::Pending
                    ));
                }
                _ => {}
            }
            self.desk.news(news, 0);
        }
        self.desk.take_dirty();
        let host = self.host.as_ref().expect("open").orders();
        for order in std::mem::take(&mut self.desk.out) {
            host.send(order).expect("the host is open");
        }
    }

    #[track_caller]
    fn until(&mut self, what: &str, is: impl Fn(&Desk) -> bool) {
        let began = Instant::now();
        loop {
            self.pump();
            if is(&self.desk) {
                return;
            }
            assert!(
                began.elapsed() < TIME,
                "waited for {what}: {:?} {:?}",
                self.desk.notice(),
                self.last()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn order(&mut self, order: Order) {
        self.desk.out.push(order);
        self.pump();
    }

    #[track_caller]
    fn say(&mut self, text: &str) {
        assert!(self.desk.send(text, 0), "{:?}", self.desk.notice());
        self.pump();
    }

    fn last(&self) -> Option<Arc<Turn>> {
        self.desk.turn(self.desk.entries().len().checked_sub(1)?)
    }

    #[track_caller]
    fn ended(&mut self) -> Arc<Turn> {
        self.until("the end of the run", |desk| {
            desk.open().is_some()
                && desk
                    .entries()
                    .len()
                    .checked_sub(1)
                    .and_then(|ix| desk.turn(ix))
                    .is_some_and(|turn| match turn.phase {
                        Phase::Ended(Outcome::Failed) => turn.problem.is_some(),
                        phase => matches!(phase, Phase::Ended(_)),
                    })
        });
        self.last().expect("a run")
    }
}

/// Everything the model wrote in a run.
fn text(turn: &Turn) -> String {
    turn.steps()
        .iter()
        .filter_map(|(_, step)| match step {
            Step::Said { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn a_message_is_answered_and_stays() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("Hello");
    let turn = room.ended();
    assert_eq!(
        (turn.prompt.as_str(), text(&turn).as_str()),
        ("Hello", "All good.")
    );
    assert_eq!(turn.phase, Phase::Ended(Outcome::Done));
    room.until("the tokens", |desk| desk.meter().is_some());
    assert_eq!(room.desk.meter(), Some((1234, Some(204_800))));

    // The next one knows the first, and the run started right after a chat was opened
    // belongs to it.
    room.say("And now?");
    let turn = room.ended();
    assert_eq!(turn.prompt, "And now?");
    assert_eq!(room.desk.entries().len(), 2);
    let request = model.asked().pop().expect("a request").to_string();
    assert!(request.contains("Hello") && request.contains("All good."));

    let chat = room.desk.open().expect("a chat");
    let mut room = room.again();
    if room.desk.open() != Some(chat) {
        room.desk.open_chat(chat);
    }
    room.until("the chat", |desk| desk.entries().len() == 2);
    let turn = room.desk.turn(0).expect("a run");
    assert_eq!(
        (turn.prompt.as_str(), text(&turn).as_str()),
        ("Hello", "All good.")
    );
    assert_eq!(room.desk.turn(1).expect("a run").prompt, "And now?");
}

#[test]
fn a_command_runs_after_a_yes_and_only_then() {
    let model = Model::start();
    let mut room = Room::with(&model);
    let proof = room.root.path().join("project").join("proof.txt");

    room.say("Please run it");
    room.until("the question", |desk| desk.ask().is_some());
    let ask = room.desk.ask().expect("a question").clone();
    assert!(ask.what.contains(PROVES), "{ask:?}");
    assert!(!proof.exists());
    room.desk.answer(ask.id, None);
    let turn = room.ended();
    assert!(!proof.exists(), "it was refused");
    assert_eq!(text(&turn), "All good.");

    room.say("Please run it, slow");
    room.until("the question", |desk| desk.ask().is_some());
    let ask = room.desk.ask().expect("a question").id;
    // The run takes what is added meanwhile after the command, and the model works long
    // enough for that.
    assert!(room.desk.send("Keep it short", 0));
    room.pump();
    room.desk.answer(ask, Some(ApprovalScope::Action));
    let began = Instant::now();
    while room.taken_in == 0 {
        assert!(began.elapsed() < TIME, "the run took no message");
        room.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    model.go.store(true, Ordering::SeqCst);
    room.ended();
    assert!(proof.exists());
    // Where the window fell behind, the steps are read again after the end.
    let ran = |turn: &Turn| {
        let mut steps = turn.steps().iter();
        steps.any(|(_, step)| matches!(step, Step::Ran { .. }))
    };
    let ix = room.desk.entries().len() - 1;
    room.until("the command", |desk| {
        desk.turn(ix).is_some_and(|turn| ran(&turn))
    });
    let turn = room.last().expect("a run");
    let request = model.asked().pop().expect("a request").to_string();
    assert!(request.contains("Keep it short"), "{request}");

    // What it wrote is read by the name of its step.
    let call = turn
        .steps()
        .iter()
        .find_map(|(key, step)| matches!(step, Step::Ran { .. }).then(|| key.0.clone()))
        .expect("the command");
    room.desk.want_output(&call);
    room.until("the output", |desk| {
        desk.turn(ix).is_some_and(|turn| {
            turn.steps().iter().any(
                |(_, step)| matches!(step, Step::Ran { output, .. } if output.contains("it ran")),
            )
        })
    });

    // Always is for exactly this command, and it is kept.
    std::fs::remove_file(&proof).expect("the file");
    room.say("Please run it");
    room.ended();
    assert!(proof.exists());
}

#[test]
fn two_chats_work_side_by_side() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("A slow one");
    room.until("the first words", |desk| {
        desk.turn(0)
            .is_some_and(|turn| text(&turn).trim() == "One.")
    });
    let slow = room.desk.open().expect("a chat");

    room.desk.go_home();
    room.say("A quick one");
    let turn = room.ended();
    assert_eq!(
        (turn.prompt.as_str(), text(&turn).as_str()),
        ("A quick one", "All good.")
    );
    let quick = room.desk.open().expect("a chat");
    assert_ne!(slow, quick);
    assert_eq!(room.desk.state(slow), State::Live);

    model.go.store(true, Ordering::SeqCst);
    room.until("the slow one", |desk| desk.state(slow) != State::Live);
    assert_eq!(room.desk.entries().len(), 1, "it stays out of this chat");
    room.desk.open_chat(slow);
    room.until("the slow chat", |desk| {
        desk.entries().len() == 1 && !desk.loading()
    });
    let turn = room.ended();
    assert_eq!(
        (turn.prompt.as_str(), text(&turn).as_str()),
        ("A slow one", "One. Two.")
    );

    // A message right after the chat was opened goes to the right one.
    room.desk.open_chat(quick);
    room.say("Hello again");
    room.ended();
    assert_eq!(room.desk.open(), Some(quick));
    assert_eq!(room.desk.entries().len(), 2);
}

#[test]
fn a_run_can_be_stopped() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("A slow one");
    room.until("the first words", |desk| {
        desk.turn(0)
            .is_some_and(|turn| text(&turn).trim() == "One.")
    });
    room.desk.stop();
    let turn = room.ended();
    assert_eq!(turn.phase, Phase::Ended(Outcome::Stopped));
    room.say("Hello");
    assert_eq!(text(&room.ended()), "All good.");
}

#[test]
fn closing_ends_a_run_and_keeps_what_it_did() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("A slow one");
    room.until("the first words", |desk| {
        desk.turn(0)
            .is_some_and(|turn| text(&turn).trim() == "One.")
    });
    let chat = room.desk.open().expect("a chat");
    let began = Instant::now();
    let mut room = room.again();
    assert!(
        began.elapsed() < Duration::from_secs(15),
        "{:?}",
        began.elapsed()
    );
    if room.desk.open() != Some(chat) {
        room.desk.open_chat(chat);
    }
    room.until("the chat", |desk| desk.entries().len() == 1);
    let turn = room.last().expect("a run");
    assert_eq!(turn.prompt, "A slow one");
    assert!(!turn.is_live());
}

#[test]
fn a_new_computer_says_what_is_missing() {
    // Nothing is connected yet, and the model that is named is not here.
    let mut room = Room::empty();
    room.say("Hello");
    let turn = room.ended();
    assert_eq!(turn.prompt, "Hello");
    let problem = turn.problem.clone().expect("a reason");
    assert_eq!(
        problem.text,
        "The engine for local models is not installed."
    );
    assert_eq!(problem.act, Some(Act::ChooseModel));
}

#[test]
fn two_windows_do_not_share_the_data() {
    let mut room = Room::empty();
    let (second, mut news) = Host::start(source(&room.root));
    let mut desk = Desk::default();
    let began = Instant::now();
    while desk.not_started().is_none() {
        assert!(began.elapsed() < TIME, "it says why");
        while let Ok(one) = news.try_recv() {
            desk.news(one, 0);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let why = desk.not_started().unwrap();
    assert_eq!(why, "Argentum is already open. Close it and try again.");
    second.close();
    room.pump();
    assert!(room.desk.ready());
}

#[test]
fn another_folder_is_another_project() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("Hello");
    room.ended();
    let chat = room.desk.open().expect("a chat");
    let first = room.desk.project().expect("a project").id;

    let other = room.root.path().join("other");
    std::fs::create_dir(&other).expect("a folder");
    room.order(Order::Project(other));
    room.until("the other project", |desk| {
        desk.project().is_some_and(|project| project.id != first)
    });
    assert_eq!(room.desk.project().expect("a project").name, "other");
    assert!(room.desk.row(chat).is_none());
    // The providers came along, so work can begin.
    room.until("the model", |desk| {
        desk.profile()
            .is_some_and(|profile| profile.id == "stand-in")
    });

    // A folder that is not there changes nothing.
    let gone = room.root.path().join("gone");
    room.order(Order::Project(gone));
    room.until("the reason", |desk| desk.notice().is_some() && desk.ready());
    assert_eq!(room.desk.project().expect("a project").name, "other");

    let project = room.root.path().join("project");
    room.order(Order::Project(project));
    room.until("the first project", |desk| {
        desk.project().is_some_and(|project| project.id == first)
    });
    room.until("its chat", |desk| desk.row(chat).is_some());
}

#[test]
fn what_is_changed_is_there_after_a_restart() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.say("Hello");
    room.ended();
    let chat = room.desk.open().expect("a chat");
    room.desk.rename(chat, "A better name");
    room.desk.pin(chat, true);
    room.order(Order::App(AppCommand::UpdateUiPreferences {
        patch: Box::new(UiPatch {
            font_percent: Some(115),
            ..UiPatch::default()
        }),
    }));
    room.until("the changes", |desk| {
        desk.row(chat)
            .is_some_and(|row| row.pinned && row.title == "A better name")
            && desk.preferences().font_percent == 115
    });
    let mut room = room.again();
    room.until("the changes", |desk| {
        desk.row(chat)
            .is_some_and(|row| row.pinned && row.title == "A better name")
            && desk.preferences().font_percent == 115
    });
    room.desk.archive(chat, true);
    room.until("the archive", |desk| desk.archived().len() == 1);
    let mut room = room.again();
    room.until("the archive", |desk| desk.archived().len() == 1);
    assert!(room.desk.rows().is_empty());
}

#[test]
fn a_model_is_chosen_for_one_chat_or_for_all() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.desk.want_models();
    room.until("the models", |desk| {
        desk.providers()
            .iter()
            .any(|provider| provider.id == "stand-in" && provider.models.len() == 3)
    });
    room.say("Hello");
    room.ended();
    room.desk.choose_model("stand-in", "stand-in-2");
    room.say("And you?");
    room.ended();
    let request = model.asked().pop().expect("a request");
    assert_eq!(request["model"], "stand-in-2", "{:?}", room.last());
    room.desk.go_home();
    room.say("A new one");
    room.ended();
    let request = model.asked().pop().expect("a request");
    assert_eq!(request["model"], "stand-in", "the choice was for one chat");

    // One the runtime takes for all chats only.
    room.desk.choose_model("stand-in", "unknown");
    room.until("the reason", |desk| desk.notice().is_some());
    let notice = room.desk.notice().cloned().expect("a reason");
    assert_eq!(notice.act, Some(Act::Everywhere), "{notice:?}");
    room.desk.use_everywhere();
    room.until("the choice", |desk| desk.model() == Some("unknown"));
}
