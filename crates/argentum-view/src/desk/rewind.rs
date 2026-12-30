// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Going back in a chat: writing a sent message anew, returning to what stood there
//! before, keeping messages from the model, and going on in a new chat.
//!
//! Nothing is deleted by any of this. What was taken back can always return.

use std::collections::{BTreeMap, BTreeSet};

use argentum_domain::{
    session_work::{Continues, TakenBack},
    AppCommand, ConversationSnapshot, FileChangeRecord, GoalId, RunId, SessionForkSnapshot,
    SessionId,
};

use super::{problem, Back, Desk, Earlier, Order};
use crate::{
    compose::Message,
    panel::changed,
    turn::{Act, Step},
};

/// What goes before a message is sent anew.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewind {
    /// This run and all after it are taken back.
    pub run: RunId,
    /// These are put back first.
    pub files: Vec<Earlier>,
}

struct Edit {
    run: RunId,
    /// The files go back too.
    files: bool,
}

/// A message on its way that takes the place of another.
struct Sending {
    /// Its own run.
    run: RunId,
    chat: SessionId,
    edit: Edit,
    message: Message,
}

#[derive(Default)]
pub(super) struct Rewinding {
    edit: Option<Edit>,
    sending: Option<Sending>,
    left_out: BTreeSet<RunId>,
    taken_back: Option<TakenBack>,
    continues: Option<Continues>,
    /// The chat that a new one goes on from, until it is there.
    from: Option<SessionId>,
    /// What puts the files of a chat back to how they were before they went back with
    /// its messages.
    gone: BTreeMap<SessionId, Vec<Earlier>>,
    /// In these chats the next request holds something else than the last one did. That
    /// one took so many tokens, and was estimated at so many.
    unmeasured: BTreeMap<SessionId, (u64, u64)>,
    /// What the model reads was changed, so the next request is to be estimated again.
    changes: bool,
}

/// What stood in a chat before a message was sent anew, or before it was brought back.
#[derive(Clone, Debug, PartialEq)]
pub struct Before {
    /// The place of the message that was sent instead. Nothing was sent without one.
    pub ix: Option<usize>,
    pub messages: u32,
    /// These return with the messages.
    pub files: Vec<Earlier>,
}

impl Before {
    /// What a button says that returns it.
    pub fn returns(&self) -> String {
        let messages = count!(self.messages, "{n} message", "{n} messages");
        match self.files.len() {
            0 => tr!("Bring back {messages} that stood here", messages),
            files => tr!(
                "Bring back {messages} and {files} from before",
                messages,
                files = count!(files, "{n} file", "{n} files")
            ),
        }
    }
}

/// The message that is written anew now.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewriting {
    /// Its place in the chat.
    pub ix: usize,
    /// How many messages after it go.
    pub later: usize,
    /// The files that were changed since, and can go back.
    pub files: Vec<Earlier>,
    pub with_files: bool,
    /// Commands ran since. What they changed is not known, so it stays.
    pub commands: bool,
}

/// What a message takes of a request, with all that was done for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    /// Its place in the chat.
    pub ix: usize,
    pub tokens: u64,
    pub left_out: bool,
}

/// "Import speed" becomes "Import speed 2", and that "Import speed 3".
pub(super) fn next_name(name: &str) -> String {
    match name.rsplit_once(' ') {
        Some((start, number)) if number.len() < 4 => match number.parse::<u32>() {
            Ok(number) if number > 1 => return format!("{start} {}", number + 1),
            _ => {}
        },
        _ => {}
    }
    format!("{name} 2")
}

impl Desk {
    /// What the chat consists of, now that it was read again.
    pub(super) fn rewound(&mut self, snapshot: &ConversationSnapshot) {
        let left_out: BTreeSet<RunId> = snapshot.left_out.iter().copied().collect();
        let places = &mut self.rewinding;
        let moved = std::mem::take(&mut places.changes)
            || places.left_out != left_out
            || places.taken_back != snapshot.taken_back;
        places.left_out = left_out;
        places.taken_back.clone_from(&snapshot.taken_back);
        places.continues.clone_from(&snapshot.continues);
        if moved {
            // The next request holds something else.
            self.want_side();
        }
        if self.rewriting().is_none() {
            self.stop_rewriting();
        }
    }

    pub(super) fn leave_rewinding(&mut self) {
        self.stop_rewriting();
        let kept = std::mem::take(&mut self.rewinding);
        self.rewinding = Rewinding {
            sending: kept.sending,
            from: kept.from,
            gone: kept.gone,
            unmeasured: kept.unmeasured,
            ..Rewinding::default()
        };
    }

    /// Whether the chat can change now, and not only grow.
    pub(super) fn is_still(&self) -> bool {
        let settles = |entry: &super::Entry| self.unsettled.contains(&entry.run);
        self.ready
            && !self.loading
            && !self.is_busy()
            && self.can_put_back()
            && !self.entries.iter().any(settles)
    }

    /// Whether this message was written in this chat, and not in the one it goes on from.
    pub(super) fn is_own(&self, ix: usize) -> bool {
        self.entries
            .get(ix)
            .is_some_and(|entry| entry.message.is_some() && !entry.lost && !entry.inherited)
    }

    /// Whether the runtime never took this message.
    fn is_lost(&self, ix: usize) -> bool {
        self.entries.get(ix).is_some_and(|entry| entry.lost)
    }

    // Writing a message anew

    pub fn can_rewrite(&self, ix: usize) -> bool {
        self.is_still()
            && (self.is_own(ix) || self.is_lost(ix))
            && self.turn(ix).is_some_and(|turn| turn.own.is_none())
    }

    /// Puts a sent message in the message box. Nothing in the chat changes until it is
    /// sent.
    pub fn rewrite(&mut self, ix: usize) {
        if !self.can_rewrite(ix) {
            return;
        }
        self.stop_rewriting();
        let (Some(turn), run) = (self.turn(ix), self.entries[ix].run) else {
            return;
        };
        let message = Message {
            text: if turn.is_only_files() {
                String::new()
            } else {
                turn.prompt.clone()
            },
            files: turn.files.clone(),
            skill: turn.skill.clone(),
        };
        self.compose.set_aside(message, true);
        self.rewinding.edit = Some(Edit { run, files: true });
        self.dirty.head = true;
    }

    pub fn rewriting(&self) -> Option<Rewriting> {
        let edit = self.rewinding.edit.as_ref()?;
        let ix = self
            .entries
            .iter()
            .position(|entry| entry.run == edit.run)?;
        let (later, files) = if self.is_lost(ix) {
            (0, Vec::new())
        } else {
            (self.entries.len() - ix - 1, self.changed_since(ix))
        };
        Some(Rewriting {
            ix,
            later,
            files,
            with_files: edit.files,
            commands: !self.is_lost(ix) && self.ran_commands(ix),
        })
    }

    fn ran_commands(&self, ix: usize) -> bool {
        (ix..self.entries.len())
            .filter_map(|ix| self.turn(ix))
            .any(|turn| {
                let mut steps = turn.steps().iter();
                steps.any(|(_, step)| matches!(step, Step::Ran { .. }))
            })
    }

    /// What puts the files back to how they were before this message.
    fn changed_since(&self, ix: usize) -> Vec<Earlier> {
        let runs: BTreeSet<RunId> = self.entries[ix..].iter().map(|entry| entry.run).collect();
        let since = |change: &&FileChangeRecord| runs.contains(&change.run_id);
        let files = changed(self.changes.iter().filter(since));
        files.iter().map(|file| self.earlier(file)).collect()
    }

    pub fn rewrite_files(&mut self, on: bool) {
        if let Some(edit) = &mut self.rewinding.edit {
            edit.files = on;
            self.dirty.head = true;
        }
    }

    /// Leaves the message as it was sent.
    pub fn stop_rewriting(&mut self) {
        if self.rewinding.edit.take().is_some() {
            self.compose.take_up();
            self.dirty.head = true;
        }
    }

    /// Sends the message that was written anew. Whether it is one.
    pub(super) fn send_anew(&mut self, message: Message, goal: Option<GoalId>, now: i64) -> bool {
        let (Some(at), Some(chat)) = (self.rewriting(), self.open) else {
            return false;
        };
        let Some(edit) = self.rewinding.edit.take() else {
            return false;
        };
        self.compose.take_up();
        if self.is_lost(at.ix) {
            self.entries.remove(at.ix);
            self.turns.remove(&edit.run);
            self.dirty.all = true;
            self.start_after(message, goal, None, now);
            return true;
        }
        let files = if edit.files { at.files } else { Vec::new() };
        self.entries.truncate(at.ix);
        self.dirty.all = true;
        if !files.is_empty() {
            self.side.set_back(Some(Back::Working(files.clone())));
        }
        let first = Rewind {
            run: edit.run,
            files,
        };
        let run = self.start_after(message.clone(), goal, Some(first), now);
        self.rewinding.sending = Some(Sending {
            run,
            chat,
            edit,
            message,
        });
        true
    }

    /// A message that should have taken the place of another was sent, or was refused.
    /// Then the chat is as it was, and the message is in the message box again.
    pub(super) fn sent_anew(&mut self, run: RunId, taken: bool, error: Option<&str>) -> bool {
        let is_it = |sending: &mut Sending| sending.run == run;
        let Some(sending) = self.rewinding.sending.take_if(is_it) else {
            return false;
        };
        if taken {
            return false;
        }
        self.live.remove(&run);
        self.turns.remove(&run);
        self.side.set_back(None);
        self.dirty.head = true;
        self.dirty.list = true;
        if self.open != Some(sending.chat) {
            self.compose.keep(&sending.message.text);
            return true;
        }
        self.entries.retain(|entry| entry.run != run);
        self.dirty.all = true;
        self.read_again();
        self.compose.set_aside(sending.message, false);
        self.rewinding.edit = Some(sending.edit);
        let mut why = problem(error.unwrap_or_default());
        // The button that sends is right there.
        why.act = why.act.filter(|act| *act != Act::TryAgain);
        self.notice = Some(why);
        true
    }

    /// The files of a chat went back with its messages. `files` would undo that.
    pub(super) fn files_went(&mut self, chat: SessionId, files: &[Earlier]) {
        self.side.set_back(None);
        if files.is_empty() {
            self.rewinding.gone.remove(&chat);
        } else {
            self.rewinding.gone.insert(chat, files.to_vec());
            self.look(AppCommand::RefreshGitStatus);
        }
        self.dirty.head = true;
    }

    // Returning to what was there

    /// What was taken back last in this chat.
    pub fn before(&self) -> Option<Before> {
        let taken = self.rewinding.taken_back.as_ref()?;
        let ix = match taken.at {
            None => None,
            // It may be among the older messages, which are not read yet.
            Some(run) => Some(self.entries.iter().position(|entry| entry.run == run)?),
        };
        let gone = self.open.and_then(|chat| self.rewinding.gone.get(&chat));
        let mut files = gone.cloned().unwrap_or_default();
        if !files.is_empty() {
            // What was made since goes too, so that the files fit the messages.
            let since = ix.map(|ix| self.changed_since(ix)).unwrap_or_default();
            let known: BTreeSet<_> = files.iter().map(|file| file.path.clone()).collect();
            files.extend(since.into_iter().filter(|file| !known.contains(&file.path)));
        }
        Some(Before {
            ix,
            messages: taken.messages,
            files,
        })
    }

    pub fn can_bring_back(&self) -> bool {
        self.is_still() && self.rewinding.edit.is_none()
    }

    /// Returns what was taken back last, in place of what was said since.
    pub fn bring_back(&mut self) {
        let Some(chat) = self.open.filter(|_| self.can_bring_back()) else {
            return;
        };
        if let Some(Before { files, .. }) = self.before() {
            if !files.is_empty() {
                self.side.set_back(Some(Back::Working(files.clone())));
            }
            self.out.push(Order::BringBack { chat, files });
        }
    }

    // What the model reads

    pub fn is_left_out(&self, ix: usize) -> bool {
        self.entries
            .get(ix)
            .is_some_and(|entry| self.rewinding.left_out.contains(&entry.run))
    }

    pub fn can_leave_out(&self, ix: usize) -> bool {
        self.is_still() && self.is_own(ix)
    }

    /// Keeps a message and all that was done for it from the model, or no longer.
    pub fn leave_out(&mut self, ix: usize, left_out: bool) {
        let Some(session_id) = self.open.filter(|_| self.can_leave_out(ix)) else {
            return;
        };
        let run_id = self.entries[ix].run;
        let changed = if left_out {
            self.rewinding.left_out.insert(run_id)
        } else {
            self.rewinding.left_out.remove(&run_id)
        };
        if changed {
            self.dirty.head = true;
            self.holds_other(session_id);
            self.out.push(Order::App(AppCommand::KeepFromModel {
                session_id,
                run_id,
                left_out,
            }));
        }
    }

    /// The next request of the chat holds something else than the last one did.
    pub(super) fn holds_other(&mut self, session_id: SessionId) {
        self.rewinding.changes = true;
        if self.is_measured(session_id) {
            let took = self.meter().map(|(used, _)| used);
            let next = self.side.context().and_then(|next| next.as_ref().ok());
            if let (Some(took), Some(next)) = (took, next) {
                let known = (took, next.used.max(1));
                self.rewinding.unmeasured.insert(session_id, known);
            }
        }
    }

    /// What each message takes of the next request, the largest first. Those that are
    /// left out stand at the end, and those behind a summary are not here.
    pub fn sizes(&self) -> Vec<Taken> {
        let filled = match self.filled() {
            Some(Ok(filled)) => filled.runs,
            _ => Vec::new(),
        };
        let one = |ix: usize| {
            let run = self.entries[ix].run;
            let left_out = self.is_left_out(ix);
            let tokens = filled.iter().find(|(known, _)| *known == run);
            (left_out || tokens.is_some()).then(|| Taken {
                ix,
                tokens: tokens.map_or(0, |(_, tokens)| *tokens),
                left_out,
            })
        };
        let mut all: Vec<Taken> = (0..self.entries.len()).filter_map(one).collect();
        all.sort_by_key(|one| (one.left_out, std::cmp::Reverse(one.tokens)));
        all
    }

    /// Whether the last request says how large the next one is.
    fn is_measured(&self, chat: SessionId) -> bool {
        !self.rewinding.unmeasured.contains_key(&chat)
    }

    /// What the next request takes, when it holds something else than the last one.
    pub(super) fn expected(&self, chat: SessionId) -> Option<u64> {
        let (took, estimated) = self.rewinding.unmeasured.get(&chat)?;
        let next = self.side.context()?.as_ref().ok()?;
        let used = u128::from(next.used) * u128::from(*took) / u128::from(*estimated);
        u64::try_from(used).ok()
    }

    pub(super) fn was_measured(&mut self, chat: SessionId) {
        self.rewinding.unmeasured.remove(&chat);
    }

    // Going on in a new chat

    pub fn can_continue(&self, ix: usize) -> bool {
        self.is_still()
            && self.rewinding.from.is_none()
            && self
                .entries
                .get(ix)
                .is_some_and(|entry| entry.message.is_some() && !entry.lost)
    }

    /// Opens a new chat that goes on after this message. This one stays as it is.
    pub fn continue_from(&mut self, ix: usize) {
        if let Some(chat) = self.open.filter(|_| self.can_continue(ix)) {
            let is_last = ix + 1 == self.entries.len();
            let run = self.entries[ix].run;
            self.go_on_in_new(chat, (!is_last).then_some(run));
        }
    }

    /// Whether a new chat can go on from the end of this one.
    pub fn can_continue_chat(&self, chat: SessionId) -> bool {
        let is_quiet = self.live.values().all(|live| live.chat != Some(chat));
        self.ready
            && is_quiet
            && self.rewinding.from.is_none()
            && self.row(chat).is_some_and(|row| !row.archived)
            && (self.open != Some(chat) || self.is_still() && !self.entries.is_empty())
    }

    pub fn continue_chat(&mut self, chat: SessionId) {
        if self.can_continue_chat(chat) {
            self.go_on_in_new(chat, None);
        }
    }

    fn go_on_in_new(&mut self, chat: SessionId, through_run_id: Option<RunId>) {
        let Some(row) = self.row(chat) else { return };
        let title = next_name(row.name());
        self.rewinding.from = Some(chat);
        self.dirty.head = true;
        self.out.push(Order::App(AppCommand::ForkSession {
            source_session_id: chat,
            title,
            expected_last_message_id: None,
            through_run_id,
        }));
    }

    /// The new chat is there. Another window may have made one too.
    pub(super) fn went_on(&mut self, fork: &SessionForkSnapshot) {
        let from = self.rewinding.from;
        if from.is_some() && from == Some(fork.source_session_id) {
            self.rewinding.from = None;
            self.open_chat(fork.child_session_id);
        }
    }

    /// The chat this one goes on from, and the place of the last message from there.
    pub fn continues(&self) -> Option<(&Continues, usize)> {
        let ix = self.entries.iter().rposition(|entry| entry.inherited)?;
        Some((self.rewinding.continues.as_ref()?, ix))
    }

    /// One of these orders failed.
    pub(super) fn rewinding_failed(&mut self, order: &AppCommand) {
        match order {
            AppCommand::ForkSession { .. } => self.rewinding.from = None,
            // What is on screen was only a guess.
            AppCommand::KeepFromModel { .. } | AppCommand::TakeBackSummary { .. } => {
                self.read_again();
            }
            AppCommand::BringBack { .. } => self.side.set_back(None),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
