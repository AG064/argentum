// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where a chat works: in the project's folder, or in a Git worktree of its own.

use std::path::PathBuf;

use argentum_domain::{
    worktrees::{BroughtChanges, MadeWorktree, Worktrees},
    AppCommand, SessionId,
};

use super::{trouble::plain, Desk, Order, Problem};
use crate::say::of_core;

/// Where the open chat works, where that is worth a word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorksIn {
    /// Nothing was done yet, so it can still be chosen.
    Choice {
        worktree: bool,
    },
    Making,
    Worktree(MadeWorktree),
}

#[derive(Default)]
pub(super) struct Trees {
    known: Worktrees,
    /// What was chosen, until the runtime says the same. For a chat that is not made yet
    /// this goes with its first message.
    wanted: Option<bool>,
    /// The folder that the files and the state of Git on screen are from.
    seen: Option<PathBuf>,
    /// What came into the project or went out of it, until the window said so.
    news: Option<BroughtChanges>,
}

impl Desk {
    pub fn worktrees(&self) -> &Worktrees {
        &self.trees.known
    }

    /// Nothing for a chat that works in the project, like all did before.
    pub fn works_in(&self) -> Option<WorksIn> {
        let known = &self.trees.known;
        let chat = self.open.and_then(|chat| known.of(chat));
        if let Some(chat) = chat {
            if chat.making {
                return Some(WorksIn::Making);
            }
            if let Some(made) = &chat.made {
                return Some(WorksIn::Worktree(made.clone()));
            }
        }
        let worktree = self.wants_worktree();
        // One that could not be made is no reason to begin anew.
        let open = self.is_home() || (chat.is_some() && !self.is_busy());
        if open && !self.loading {
            known.available.then_some(WorksIn::Choice { worktree })
        } else {
            (worktree && self.is_busy()).then_some(WorksIn::Making)
        }
    }

    fn wants_worktree(&self) -> bool {
        let known = &self.trees.known;
        self.trees.wanted.unwrap_or_else(|| match self.open {
            Some(chat) => known.of(chat).is_some(),
            None => known.always && known.available,
        })
    }

    /// Chooses where the open chat works, or the one that the next message makes.
    pub fn work_in(&mut self, worktree: bool) {
        if self.wants_worktree() == worktree {
            return;
        }
        self.trees.wanted = Some(worktree);
        self.dirty.head = true;
        if let Some(session_id) = self.open {
            self.out.push(Order::App(AppCommand::SetChatWorktree {
                session_id,
                on: worktree,
            }));
        }
    }

    /// What goes with the message that makes a chat.
    pub(super) fn gets_worktree(&self) -> Option<bool> {
        (self.open.is_none() && self.trees.known.available).then(|| self.wants_worktree())
    }

    pub(super) fn leave_trees(&mut self) {
        self.trees.wanted = None;
    }

    /// Writes what the open chat changed into the project's folder.
    pub fn bring_changes(&mut self) {
        self.order_there(|session_id| AppCommand::BringWorktree { session_id });
    }

    /// Takes the changes a chat brought last out of the project again.
    pub fn take_changes_back(&mut self, session_id: SessionId) {
        self.notice = None;
        let command = AppCommand::TakeBackWorktree { session_id };
        self.out.push(Order::App(command));
    }

    /// Removes the folder of the open chat. Its branch and its changes stay.
    pub fn remove_worktree(&mut self) {
        self.order_there(|session_id| AppCommand::RemoveWorktree { session_id });
    }

    fn order_there(&mut self, command: impl FnOnce(SessionId) -> AppCommand) {
        if let Some(chat) = self.open {
            self.notice = None;
            self.dirty.head = true;
            self.out.push(Order::App(command(chat)));
        }
    }

    /// Says once what came into the project or went out of it.
    pub fn take_brought(&mut self) -> Option<BroughtChanges> {
        self.trees.news.take()
    }

    // The folder

    /// The folder a chat works in. Nothing while it is not there.
    fn folder_of(&self, chat: Option<SessionId>) -> Option<PathBuf> {
        let made = chat.and_then(|chat| self.trees.known.of(chat)?.made.as_ref());
        match made {
            Some(made) => (!made.away).then(|| made.folder.clone()),
            None => Some(self.project.as_ref()?.workspace_root.clone()),
        }
    }

    /// The folder the open chat works in, or the project without one.
    pub fn folder(&self) -> Option<PathBuf> {
        self.folder_of(self.open)
    }

    pub(super) fn is_same_folder(&self, chat: Option<SessionId>) -> bool {
        self.folder_of(chat) == self.folder()
    }

    /// Whether the open chat works in another folder than what is on screen. Then all of
    /// that is gone and asked for again.
    pub(super) fn follow_folder(&mut self) -> bool {
        let now = self.folder();
        if self.trees.seen == now {
            return false;
        }
        self.trees.seen = now;
        self.leave_folder();
        true
    }

    // What the runtime reports

    pub(super) fn trees_changed(&mut self, worktrees: &Worktrees) {
        self.trees.known.clone_from(worktrees);
        if let Some(chat) = self.open {
            let is = worktrees.of(chat).is_some();
            self.trees.wanted = self.trees.wanted.filter(|wanted| *wanted != is);
        }
        self.dirty.head = true;
        self.dirty.list = true;
    }

    pub(super) fn changes_brought(&mut self, brought: &BroughtChanges) {
        self.trees.news = Some(brought.clone());
        self.look(AppCommand::RefreshGitStatus);
        self.dirty.head = true;
    }

    /// Says why something with a worktree was not done.
    pub(super) fn trees_failed(&mut self, order: &AppCommand, why: &str) -> bool {
        match order {
            AppCommand::ListWorktrees => return true,
            AppCommand::SetChatWorktree { .. } => self.trees.wanted = None,
            AppCommand::BringWorktree { .. }
            | AppCommand::TakeBackWorktree { .. }
            | AppCommand::RemoveWorktree { .. } => {}
            _ => return false,
        }
        self.notice = Some(Problem {
            text: of_core(&plain(why)),
            ..Problem::default()
        });
        self.dirty.head = true;
        true
    }
}

#[cfg(test)]
mod tests;
