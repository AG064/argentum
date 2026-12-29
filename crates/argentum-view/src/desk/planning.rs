// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A plan before the work: the next messages only plan, until the work is started.

use argentum_domain::{
    session_work::{ChatPlan, CARRY_OUT_PLAN},
    AppCommand, RunId, SessionId,
};

use super::{Desk, Order};
use crate::compose::Message;

#[derive(Default)]
pub(super) struct Planning {
    on: bool,
    /// The run whose reply is the plan.
    ready: Option<RunId>,
    /// What was asked for and is not confirmed. A report from before says otherwise.
    asked: Option<bool>,
    /// What the message said that makes the chat now on screen.
    sent: bool,
}

impl Desk {
    /// Whether the next message only plans.
    pub fn plans_first(&self) -> bool {
        self.planning.on
    }

    /// Turns it on or off for the open chat, or for the one the next message makes.
    pub fn plan_first(&mut self, on: bool) {
        if self.planning.on == on {
            return;
        }
        self.planning.on = on;
        self.planning.ready = None;
        self.dirty.head = true;
        if let Some(chat) = self.open {
            self.ask_to_plan(chat, on);
        }
    }

    fn ask_to_plan(&mut self, session_id: SessionId, on: bool) {
        self.planning.asked = Some(on);
        self.out
            .push(Order::App(AppCommand::SetPlanFirst { session_id, on }));
    }

    /// Whether the last reply is a plan that can be carried out.
    pub fn has_plan(&self) -> bool {
        let last = self.entries.last().map(|entry| entry.run);
        self.planning.ready.is_some()
            && self.planning.ready == last
            && !self.is_busy()
            && !self.loading
            && self.rewriting().is_none()
    }

    /// Ends the planning and has the plan carried out.
    pub fn start_work(&mut self, now: i64) {
        if !self.has_plan() {
            return;
        }
        self.plan_first(false);
        self.start(
            Message {
                text: CARRY_OUT_PLAN.to_owned(),
                ..Message::default()
            },
            now,
        );
    }

    /// A message goes out, so the plan before it is no longer the last word.
    pub(super) fn plans_anew(&mut self) -> bool {
        self.planning.ready = None;
        self.planning.sent = self.planning.on;
        self.planning.on
    }

    /// The chat of the first message is there now. The switch may have moved since.
    pub(super) fn made_with_plan(&mut self, chat: SessionId) {
        if self.planning.on != self.planning.sent {
            self.ask_to_plan(chat, self.planning.on);
        }
    }

    pub(super) fn planned(&mut self, plan: Option<&ChatPlan>) {
        let on = plan.is_some();
        if self.planning.asked.is_some_and(|asked| asked != on) {
            return;
        }
        self.planning.asked = None;
        self.planning.on = on;
        self.planning.ready = plan.and_then(|plan| plan.ready);
    }

    pub(super) fn leave_planning(&mut self) {
        self.planning = Planning::default();
    }

    pub(super) fn planning_failed(&mut self, order: &AppCommand) {
        if matches!(order, AppCommand::SetPlanFirst { session_id, .. } if self.open == Some(*session_id))
        {
            self.planning.asked = None;
            self.read_again();
        }
    }
}

#[cfg(test)]
mod tests;
