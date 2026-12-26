// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    session_work::PutBack, AppEvent, ConversationRole, SessionForkCutoff, TaskLifecycle,
};
use uuid::Uuid;

use super::super::{
    side::tests::change,
    tests::{at, Stage},
};
use super::*;
use crate::{
    desk::{News, Returned},
    jobs::Report,
};

impl Stage {
    /// The open chat as it is stored: these runs, each with its message.
    pub fn stored(&mut self, runs: &[(RunId, &str)], with: impl FnOnce(&mut ConversationSnapshot)) {
        let mut messages = Vec::new();
        for (run, text) in runs {
            messages.push(self.message(0, *run, ConversationRole::User, text));
            messages.push(self.message(0, *run, ConversationRole::Assistant, "Done."));
        }
        let mut snapshot = self.snapshot(0, messages, Vec::new());
        with(&mut snapshot);
        self.event(AppEvent::ConversationSnapshotLoaded(snapshot));
    }

    fn texts(&self) -> Vec<String> {
        (0..self.desk.entries().len())
            .map(|ix| self.desk.turn(ix).unwrap().prompt.clone())
            .collect()
    }

    fn orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.desk.out)
    }
}

/// A chat with three messages. The second and the third changed files.
fn three() -> (Stage, [RunId; 3]) {
    let mut stage = Stage::new();
    let runs = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
    stage.stored(
        &[(runs[0], "one"), (runs[1], "two"), (runs[2], "three")],
        |_| {},
    );
    let chat = stage.chat();
    let files = vec![
        change(chat, runs[0], "a.rs", "1", "2"),
        change(chat, runs[1], "a.rs", "2", "3"),
        change(chat, runs[1], "new.rs", "", "1"),
        change(chat, runs[2], "a.rs", "3", "4"),
    ];
    stage.event(AppEvent::SessionChangesLoaded {
        session_id: chat,
        files,
        truncated: false,
    });
    stage.orders();
    (stage, runs)
}

#[test]
fn a_sent_message_comes_to_the_message_box_and_nothing_else_changes() {
    let (mut stage, runs) = three();
    stage.desk.compose.write("and then this");
    assert!(stage.desk.can_rewrite(1));
    stage.desk.rewrite(1);
    assert_eq!(stage.desk.compose.text(), "two");
    let at = stage.desk.rewriting().unwrap();
    assert_eq!((at.ix, at.later, at.with_files), (1, 1, true));
    let files: Vec<_> = at.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(files, ["a.rs", "new.rs"]);
    // Back to how it was before the second message, not before the third.
    let first = stage.desk.changed_by(runs[1])[0].first;
    assert_eq!(at.files[0].what, PutBack::Change(first));
    assert!(at.files[1].removes);
    assert!(stage.orders().is_empty());
    assert_eq!(stage.texts(), ["one", "two", "three"]);

    stage.desk.stop_rewriting();
    assert_eq!(stage.desk.compose.text(), "and then this");
    assert!(stage.desk.rewriting().is_none());
}

#[test]
fn a_message_sent_anew_takes_the_place_of_all_after_it() {
    let (mut stage, runs) = three();
    stage.desk.compose.write("and then this");
    stage.desk.rewrite(1);
    stage.desk.compose.write("two, but better");
    let message = stage.desk.compose.take().unwrap();
    assert!(stage.desk.send(message, stage.now));
    assert_eq!(stage.texts(), ["one", "two, but better"]);
    assert_eq!(stage.desk.compose.text(), "and then this");
    let orders = stage.orders();
    let [Order::Send {
        run,
        prompt,
        back: Some(back),
        ..
    }] = orders.as_slice()
    else {
        panic!("{orders:?}");
    };
    assert_eq!((prompt.as_str(), back.run), ("two, but better", runs[1]));
    assert_eq!(back.files.len(), 2);
    assert!(stage.desk.rewriting().is_none());

    // The chat is read again before the run is over.
    let new = *run;
    stage.stored(&[(runs[0], "one")], |chat| {
        chat.taken_back = Some(TakenBack {
            messages: 2,
            at: None,
        });
    });
    assert_eq!(stage.texts(), ["one", "two, but better"]);
    stage.stored(&[(runs[0], "one"), (new, "two, but better")], |chat| {
        chat.taken_back = Some(TakenBack {
            messages: 2,
            at: Some(new),
        });
    });
    let place = |stage: &Stage| stage.desk.before().map(|it| (it.ix, it.messages));
    assert_eq!(place(&stage), Some((Some(1), 2)));
    assert!(!stage.desk.can_bring_back(), "the run works");
    stage.state(new, TaskLifecycle::Complete);
    stage.desk.news(
        News::Sent {
            run: new,
            taken: true,
            error: None,
        },
        stage.now,
    );
    // Another file was made since, so it goes when the old messages return.
    let chat = stage.chat();
    let undo = Earlier {
        path: "a.rs".into(),
        what: PutBack::Change(Uuid::new_v4()),
        removes: false,
        later: false,
    };
    let went = |done: Vec<Earlier>| {
        let files = Returned {
            done,
            left: Vec::new(),
        };
        News::Report(Report::WentBack { chat, files })
    };
    stage.desk.news(went(vec![undo.clone()]), stage.now);
    let made = change(chat, new, "other.rs", "", "1");
    stage.event(AppEvent::FileChangeRecorded(made));
    stage.orders();
    stage.desk.bring_back();
    let orders = stage.orders();
    let [Order::BringBack { files, .. }] = orders.as_slice() else {
        panic!("{orders:?}");
    };
    assert_eq!(files[0], undo);
    assert_eq!(
        (files[1].path.as_str(), files[1].removes),
        ("other.rs", true)
    );
    assert!(!stage.desk.can_bring_back(), "it is being done");
    stage.desk.news(went(Vec::new()), stage.now);
    assert!(stage.desk.can_bring_back());
    assert!(stage.desk.before().unwrap().files.is_empty());
}

#[test]
fn files_stay_when_the_person_says_so() {
    let (mut stage, _) = three();
    stage.desk.rewrite(2);
    assert_eq!(stage.desk.rewriting().unwrap().files.len(), 1);
    stage.desk.rewrite_files(false);
    assert!(stage.desk.send("three again", stage.now));
    let orders = stage.orders();
    assert!(matches!(
        orders.as_slice(),
        [Order::Send { back: Some(back), .. }] if back.files.is_empty()
    ));
}

#[test]
fn a_message_that_was_refused_is_in_the_message_box_again() {
    let (mut stage, runs) = three();
    stage.desk.rewrite(1);
    let run = {
        assert!(stage.desk.send("two, but better", stage.now));
        stage.desk.entries()[1].run
    };
    stage.orders();
    stage.desk.news(
        News::Sent {
            run,
            taken: false,
            error: Some("no provider is configured".into()),
        },
        stage.now,
    );
    assert_eq!(stage.desk.compose.text(), "two, but better");
    assert_eq!(
        stage.desk.notice().unwrap().text,
        "No model is connected yet."
    );
    let session_id = stage.chat();
    assert_eq!(
        stage.orders(),
        [Order::App(AppCommand::SelectSession { session_id })]
    );
    assert!(!stage.desk.is_working());
    stage.stored(
        &[(runs[0], "one"), (runs[1], "two"), (runs[2], "three")],
        |_| {},
    );
    assert_eq!(stage.texts(), ["one", "two", "three"]);
    assert_eq!(stage.desk.rewriting().unwrap().ix, 1);
    // Another chat keeps its own text, and this one gets back what was there.
    stage.desk.go_home();
    assert_eq!(stage.desk.compose.text(), "");
    assert_eq!(stage.desk.compose.earlier(), ["two, but better"]);
}

#[test]
fn a_message_that_never_arrived_can_be_changed_too() {
    let (mut stage, _) = three();
    let run = stage.send("four");
    stage.orders();
    stage.desk.news(
        News::Sent {
            run,
            taken: false,
            error: Some("HTTP 401".into()),
        },
        stage.now,
    );
    stage.orders();
    stage.desk.rewrite(3);
    let at = stage.desk.rewriting().unwrap();
    assert_eq!((at.later, at.files.len()), (0, 0));
    assert!(stage.desk.send("four, again", stage.now));
    assert_eq!(stage.texts(), ["one", "two", "three", "four, again"]);
    assert!(matches!(
        stage.orders().as_slice(),
        [Order::Send { back: None, .. }]
    ));
}

#[test]
fn nothing_goes_back_under_a_run() {
    let (mut stage, _) = three();
    stage.desk.rewrite(1);
    // A phone sends something to the same chat.
    let session_id = stage.chat();
    let run_id = Uuid::new_v4();
    stage.event(AppEvent::TaskAccepted(argentum_domain::Task {
        id: Uuid::new_v4(),
        session_id,
        prompt: "From the phone".into(),
        lifecycle: TaskLifecycle::Queued,
        created_at: at(stage.now),
    }));
    stage.state(run_id, TaskLifecycle::Planning);
    let message = stage.desk.compose.take().unwrap();
    assert!(!stage.desk.send(message, stage.now));
    assert_eq!(stage.desk.compose.text(), "two");
    assert!(stage.desk.notice().unwrap().text.contains("A run works"));
    for ix in 0..3 {
        assert!(!stage.desk.can_rewrite(ix));
        assert!(!stage.desk.can_leave_out(ix));
        assert!(!stage.desk.can_continue(ix));
    }
}

#[test]
fn a_message_can_be_kept_from_the_model() {
    let (mut stage, runs) = three();
    stage.desk.leave_out(0, true);
    assert!(stage.desk.is_left_out(0) && !stage.desk.is_left_out(1));
    let order = AppCommand::KeepFromModel {
        session_id: stage.chat(),
        run_id: runs[0],
        left_out: true,
    };
    assert_eq!(stage.orders(), [Order::App(order.clone())]);
    // It did not work, so the chat is read again.
    stage.desk.news(
        News::Failed {
            order: Box::new(order),
            error: "the session still works; stop it or wait for it first".into(),
        },
        stage.now,
    );
    stage.stored(&[(runs[0], "one")], |_| {});
    assert!(!stage.desk.is_left_out(0));
    stage.stored(&[(runs[0], "one")], |chat| chat.left_out = vec![runs[0]]);
    assert!(stage.desk.is_left_out(0));
}

#[test]
fn a_chat_goes_on_in_a_new_one() {
    let (mut stage, runs) = three();
    let chat = stage.chat();
    stage.desk.continue_from(0);
    let fork = |title: &str, through_run_id| {
        Order::App(AppCommand::ForkSession {
            source_session_id: chat,
            title: title.into(),
            expected_last_message_id: None,
            through_run_id,
        })
    };
    assert_eq!(stage.orders(), [fork("First 2", Some(runs[0]))]);
    assert!(!stage.desk.can_continue(1), "one after the other");
    let child = Uuid::new_v4();
    let made = SessionForkSnapshot {
        version: 1,
        project_id: Uuid::nil(),
        child_session_id: child,
        source_session_id: chat,
        source_title_at_fork: "First".into(),
        destination_title: "First 2".into(),
        cutoff: SessionForkCutoff {
            last_message_id: Uuid::nil(),
            last_source: argentum_domain::SessionForkSource::LegacyMessage {
                message_id: Uuid::nil(),
                session_id: None,
            },
            source_count: 2,
            message_count: 2,
        },
        sources: Vec::new(),
        source_message_ids: Vec::new(),
        omitted_older_sources: 0,
        created_at: at(0),
    };
    stage.event(AppEvent::SessionForked(made.clone()));
    assert_eq!(stage.desk.open(), Some(child));

    // Its first messages were written in the other chat, so they stay as they are.
    stage.desk.open_chat(chat);
    let own = Uuid::new_v4();
    stage.stored(&[(runs[0], "one"), (own, "other")], |snapshot| {
        for message in &mut snapshot.messages[..2] {
            message.session_id = child;
        }
        snapshot.continues = Some(Continues {
            session_id: child,
            title: "Earlier".into(),
        });
    });
    let (from, ix) = stage.desk.continues().unwrap();
    assert_eq!((from.title.as_str(), ix), ("Earlier", 0));
    assert!(!stage.desk.can_rewrite(0) && !stage.desk.can_leave_out(0));
    assert!(stage.desk.can_rewrite(1) && stage.desk.can_continue(0));

    // The newest message needs no end. One made by another window does not open.
    stage.orders();
    stage.desk.continue_from(1);
    assert_eq!(stage.orders(), [fork("First 2", None)]);
    stage.desk.go_home();
    let elsewhere = SessionForkSnapshot {
        source_session_id: child,
        ..made
    };
    stage.event(AppEvent::SessionForked(elsewhere));
    assert_eq!(stage.desk.open(), None);
}

#[test]
fn the_names_of_chats_that_go_on_are_counted() {
    for (name, next) in [
        ("Import speed", "Import speed 2"),
        ("Import speed 2", "Import speed 3"),
        ("Chapter 1", "Chapter 1 2"),
        ("Plan for 2026", "Plan for 2026 2"),
        ("Import", "Import 2"),
    ] {
        assert_eq!(next_name(name), next);
    }
}
