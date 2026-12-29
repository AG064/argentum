// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the chat stands, in a few sentences, until the next message.

use std::collections::BTreeSet;

use argentum_domain::{recap::Recap, AppCommand, SessionId};

use super::{problem, Desk, Order};
use crate::turn::Act;

/// Nothing shorter can be chosen for a recap that comes by itself, in milliseconds.
const AWAY: i64 = 60 * 60 * 1000;

#[derive(Default)]
pub(super) struct Recaps {
    /// The one of the open chat.
    shown: Option<Recap>,
    /// The chats that one was asked for.
    working: BTreeSet<SessionId>,
}

impl Desk {
    /// The recap of the open chat, while nothing was said after it.
    pub fn recap(&self) -> Option<&str> {
        let recap = self.recaps.shown.as_ref()?;
        let last = self.entries.last()?.run;
        let stands =
            recap.after == last && !self.is_busy() && !self.loading && self.rewriting().is_none();
        stands.then_some(recap.text.as_str())
    }

    /// Whether the open chat gets the recap that was asked for.
    pub fn writes_recap(&self) -> bool {
        self.open
            .is_some_and(|chat| self.recaps.working.contains(&chat))
    }

    pub fn can_recap(&self) -> bool {
        self.open.is_some()
            && !self.entries.is_empty()
            && !self.is_busy()
            && !self.loading
            && !self.writes_recap()
    }

    pub fn ask_recap(&mut self) {
        let Some(session_id) = self.open.filter(|_| self.can_recap()) else {
            return;
        };
        self.recaps.working.insert(session_id);
        self.recaps.shown = None;
        self.dirty.head = true;
        self.notice = None;
        self.out.push(Order::App(AppCommand::MakeRecap {
            session_id,
            asked: true,
        }));
    }

    pub fn close_recap(&mut self) {
        if self.recaps.shown.take().is_none() {
            return;
        }
        self.dirty.head = true;
        if let Some(session_id) = self.open {
            self.out
                .push(Order::App(AppCommand::CloseRecap { session_id }));
        }
    }

    /// The owner looks at the chat again. Whether that was long enough is for the
    /// runtime to say, which knows the setting.
    pub fn came_back(&mut self, now: i64) {
        let Some(last) = self.entries.last() else {
            return;
        };
        if now - last.asked < AWAY || !self.can_recap() || self.recaps.shown.is_some() {
            return;
        }
        if let Some(session_id) = self.open {
            self.out.push(Order::App(AppCommand::MakeRecap {
                session_id,
                asked: false,
            }));
        }
    }

    /// What is stored about the open chat.
    pub(super) fn recapped(&mut self, recap: Option<&Recap>) {
        self.recaps.shown = recap.cloned();
    }

    pub(super) fn recap_changed(
        &mut self,
        chat: SessionId,
        recap: Option<&Recap>,
        why: Option<&str>,
    ) {
        self.recaps.working.remove(&chat);
        if self.open != Some(chat) {
            // It is there when the chat is opened.
            return;
        }
        self.recaps.shown = recap.cloned();
        if let Some(why) = why {
            let mut notice = problem(why);
            // That button sends the last message again.
            notice.act = notice.act.filter(|act| *act != Act::TryAgain);
            self.notice = Some(notice);
        }
        self.dirty.head = true;
    }

    pub(super) fn leave_recap(&mut self) {
        self.recaps.shown = None;
    }

    /// The command itself was refused, so nothing more comes.
    pub(super) fn recap_failed(&mut self, order: &AppCommand) {
        if let AppCommand::MakeRecap { session_id, .. } = order {
            self.recaps.working.remove(session_id);
            self.dirty.head = true;
        }
    }
}

#[cfg(test)]
mod tests;
