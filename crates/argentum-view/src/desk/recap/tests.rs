// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{AppEvent, RunId};
use uuid::Uuid;

use super::super::tests::{at, Stage, NOW};
use super::*;

const HOUR: i64 = 60 * 60 * 1000;

fn recap(after: RunId) -> Recap {
    Recap {
        after,
        text: "The notes are done.".into(),
        model: "small".into(),
        made_at: at(NOW),
    }
}

impl Stage {
    /// What was asked for, and whether the owner did.
    fn recaps(&mut self) -> Vec<bool> {
        let all = self.desk.out.drain(..).filter_map(|order| match order {
            Order::App(AppCommand::MakeRecap { asked, .. }) => Some(asked),
            _ => None,
        });
        all.collect()
    }

    fn recap_comes(&mut self, chat: usize, recap: Option<Recap>, problem: Option<&str>) {
        self.event(AppEvent::RecapChanged {
            session_id: self.chats[chat],
            recap,
            problem: problem.map(str::to_owned),
        });
    }
}

#[test]
fn a_recap_stands_until_the_next_message() {
    let mut stage = Stage::new();
    assert!(!stage.desk.can_recap(), "nothing was said");
    let run = Uuid::new_v4();
    stage.stored(&[(run, "Write the notes")], |_| {});
    stage.desk.ask_recap();
    assert_eq!(stage.recaps(), [true]);
    assert!(stage.desk.writes_recap());
    stage.desk.ask_recap();
    assert!(stage.recaps().is_empty(), "one is enough");
    stage.recap_comes(0, Some(recap(run)), None);
    assert!(!stage.desk.writes_recap());
    assert_eq!(stage.desk.recap(), Some("The notes are done."));

    stage.send("Shorter");
    assert_eq!(stage.desk.recap(), None);
}

#[test]
fn a_closed_recap_stays_closed() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    stage.stored(&[(run, "Write the notes")], |chat| {
        chat.recap = Some(recap(run));
    });
    assert!(stage.desk.recap().is_some());
    stage.desk.out.clear();
    stage.desk.close_recap();
    assert_eq!(stage.desk.recap(), None);
    let closed = |order: &Order| matches!(order, Order::App(AppCommand::CloseRecap { .. }));
    assert!(stage.desk.out.iter().any(closed));
}

#[test]
fn coming_back_after_hours_asks_for_one() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    stage.stored(&[(run, "Write the notes")], |_| {});
    stage.recaps();
    stage.desk.came_back(NOW + HOUR / 2);
    assert!(stage.recaps().is_empty(), "that was no time away");
    stage.desk.came_back(NOW + 5 * HOUR);
    assert_eq!(stage.recaps(), [false]);
    assert!(!stage.desk.writes_recap(), "nobody waits for it");
    stage.recap_comes(0, Some(recap(run)), None);
    stage.desk.came_back(NOW + 6 * HOUR);
    assert!(stage.recaps().is_empty(), "it is there");
}

#[test]
fn a_recap_of_another_chat_changes_nothing_here() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    stage.stored(&[(run, "Write the notes")], |_| {});
    stage.recap_comes(1, Some(recap(run)), None);
    assert_eq!(stage.desk.recap(), None);
    stage.recap_comes(1, None, Some("the model wrote no recap"));
    assert!(stage.desk.notice().is_none());

    stage.desk.ask_recap();
    stage.recap_comes(0, None, Some("the model wrote no recap"));
    assert!(!stage.desk.writes_recap());
    let notice = stage.desk.notice().expect("a notice");
    assert_eq!(notice.text, "The model wrote no recap.");
}
