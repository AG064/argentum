// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{undo::ActionKind, AppEvent};
use uuid::Uuid;

use super::super::tests::Stage;
use super::*;

fn action(run_id: RunId, kind: ActionKind, what: &str) -> ActionUndo {
    ActionUndo {
        call_id: Uuid::new_v4(),
        run_id,
        kind,
        what: what.into(),
        undone: false,
    }
}

impl Stage {
    fn undone(&mut self) -> Vec<ToolCallId> {
        let all = self.desk.out.drain(..).filter_map(|order| match order {
            Order::App(AppCommand::UndoAction { call_id, .. }) => Some(call_id),
            _ => None,
        });
        all.collect()
    }

    fn undo_comes(&mut self, chat: usize, undo: &ActionUndo) {
        self.event(AppEvent::ActionUndoChanged {
            session_id: self.chats[chat],
            undo: undo.clone(),
        });
    }

    fn actions(&self, row: usize) -> Vec<(String, bool)> {
        let turn = self.desk.turn(row).expect("a turn");
        let all = turn.undos.iter();
        all.map(|undo| (undo.what.clone(), undo.undone)).collect()
    }
}

#[test]
fn an_action_stands_at_the_end_of_its_run_and_is_taken_back_once() {
    let mut stage = Stage::new();
    let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
    let staged = action(first, ActionKind::Staging, "Staged a.txt");
    let mut commit = action(second, ActionKind::Commit, "Committed \"One\"");
    let kept = vec![staged.clone()];
    stage.stored(&[(first, "Stage it"), (second, "Commit it")], |chat| {
        chat.undos = kept;
    });
    assert_eq!(stage.actions(0), [("Staged a.txt".to_owned(), false)]);
    assert!(stage.actions(1).is_empty());

    stage.undo_comes(0, &commit);
    assert!(stage.actions(0).is_empty(), "it is part of the commit now");
    assert_eq!(stage.actions(1).len(), 1);

    stage.undone();
    stage.desk.undo(commit.call_id);
    stage.desk.undo(commit.call_id);
    assert_eq!(stage.undone(), [commit.call_id], "one click is enough");
    commit.undone = true;
    stage.undo_comes(0, &commit);
    assert_eq!(stage.actions(0).len(), 1);
    assert_eq!(stage.actions(1), [("Committed \"One\"".to_owned(), true)]);
    stage.desk.undo(commit.call_id);
    assert!(stage.undone().is_empty(), "it is undone");
}

#[test]
fn what_stays_as_it_is_says_why() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    let commit = action(run, ActionKind::Commit, "Committed \"One\"");
    let kept = vec![commit.clone()];
    stage.stored(&[(run, "Commit it")], |chat| chat.undos = kept);
    for (why, said) in [
        (
            "it is not the last commit any more",
            "Not undone. It is not the last commit any more.",
        ),
        (
            "Git refused: the branch is checked out",
            "Not undone. Git refused: the branch is checked out.",
        ),
    ] {
        stage.desk.undo(commit.call_id);
        let order = stage.desk.out.pop().expect("an order");
        let Order::App(order) = order else {
            panic!("a command")
        };
        assert!(stage.desk.undo_failed(&order, why));
        assert_eq!(stage.desk.notice().expect("a notice").text, said);
    }
    assert_eq!(stage.actions(0).len(), 1);
}

#[test]
fn an_action_of_another_chat_changes_nothing_here() {
    let mut stage = Stage::new();
    let run = Uuid::new_v4();
    stage.stored(&[(run, "Commit it")], |_| {});
    let commit = action(run, ActionKind::Commit, "Committed \"One\"");
    stage.undo_comes(1, &commit);
    assert!(stage.actions(0).is_empty());
    stage.undone();
    stage.desk.undo(commit.call_id);
    assert!(stage.undone().is_empty());
}
