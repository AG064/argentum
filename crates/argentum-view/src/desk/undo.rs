// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent did beyond files, and takes back when the owner asks.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use argentum_domain::{
    undo::{shown_actions, ActionUndo},
    AppCommand, RunId, SessionId, ToolCallId,
};

use super::{trouble::plain, Desk, Order};
use crate::{say::of_core, turn::Problem};

#[derive(Default)]
pub(super) struct Undos {
    /// All of the open chat, oldest first.
    kept: Vec<ActionUndo>,
    /// The ones that are being taken back.
    asked: BTreeSet<ToolCallId>,
}

impl Undos {
    /// What stands at the end of each run.
    fn by_run(&self) -> BTreeMap<RunId, Vec<ActionUndo>> {
        let mut runs: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for action in shown_actions(&self.kept) {
            runs.entry(action.run_id).or_default().push(action.clone());
        }
        runs
    }
}

impl Desk {
    /// Takes back one action of the open chat.
    pub fn undo(&mut self, call_id: ToolCallId) {
        let known = |one: &ActionUndo| one.call_id == call_id && !one.undone;
        let Some(session_id) = self.open else {
            return;
        };
        if !self.can_put_back()
            || !self.undos.kept.iter().any(known)
            || !self.undos.asked.insert(call_id)
        {
            return;
        }
        self.notice = None;
        self.dirty.head = true;
        self.out.push(Order::App(AppCommand::UndoAction {
            session_id,
            call_id,
        }));
    }

    pub(super) fn undos_stored(&mut self, undos: &[ActionUndo]) {
        self.undos.kept = undos.to_vec();
    }

    pub(super) fn undo_changed(&mut self, chat: SessionId, undo: &ActionUndo) {
        self.undos.asked.remove(&undo.call_id);
        if self.open != Some(chat) {
            // It is there when the chat is opened.
            return;
        }
        let kept = &mut self.undos.kept;
        match kept.iter_mut().find(|one| one.call_id == undo.call_id) {
            Some(one) => one.clone_from(undo),
            None => kept.push(undo.clone()),
        }
        self.show_undos();
    }

    /// Puts the actions on the runs that made them.
    pub(super) fn show_undos(&mut self) {
        let mut runs = self.undos.by_run();
        for (ix, entry) in self.entries.iter().enumerate() {
            let undos = runs.remove(&entry.run).unwrap_or_default();
            let turn = self.turns.get_mut(&entry.run);
            if let Some(turn) = turn.filter(|turn| turn.undos != undos) {
                Arc::make_mut(turn).undos = undos;
                self.dirty.changed.insert(ix);
            }
        }
        self.dirty.head = true;
    }

    /// Says why something stays as it is.
    pub(super) fn undo_failed(&mut self, order: &AppCommand, why: &str) -> bool {
        let AppCommand::UndoAction { call_id, .. } = order else {
            return false;
        };
        self.undos.asked.remove(call_id);
        self.notice = Some(Problem {
            text: tr!("Not undone. {why}", why = of_core(&plain(why))),
            ..Problem::default()
        });
        self.dirty.head = true;
        true
    }
}

#[cfg(test)]
mod tests;
