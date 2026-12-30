// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The questions of the agent in a chat, and what is done with their answers.

use std::sync::Arc;

use argentum_domain::{
    questions::{in_chat, AskedQuestion},
    SessionId,
};

use super::{Desk, Message};
use crate::{
    question::{left_out, Next, Question},
    turn::Change,
};

impl Desk {
    /// What the agent asks in the open chat, while nothing works there.
    pub fn question(&self) -> Option<&Question> {
        self.questions.get(&self.open?)
    }

    fn question_mut(&mut self) -> Option<&mut Question> {
        self.dirty.head = true;
        self.questions.get_mut(&self.open?)
    }

    pub fn choose_answer(&mut self, ix: usize) {
        if let Some(question) = self.question_mut() {
            question.choose(ix);
        }
    }

    pub fn write_answer(&mut self, text: &str) {
        if let Some(question) = self.question_mut() {
            question.write(text);
        }
    }

    pub fn turn_question(&mut self, by: isize) {
        if let Some(question) = self.question_mut() {
            question.turn(by);
        }
    }

    pub fn fold_question(&mut self) {
        if let Some(question) = self.question_mut() {
            question.folded = !question.folded;
        }
    }

    /// Takes the card away. The question stays in the chat, and any message answers it.
    pub fn close_question(&mut self) {
        if let Some(chat) = self.open {
            let run = self.questions.get(&chat).map(|question| question.run);
            self.closed.extend(run);
            self.question_over(chat);
        }
    }

    /// Shows a question again that was asked before the app was started.
    pub(super) fn asked_stored(&mut self, chat: SessionId, asked: &[AskedQuestion]) {
        let last = self.entries.last().map(|entry| entry.run);
        let Some(run) = last.filter(|run| !self.closed.contains(run)) else {
            return;
        };
        if self.questions.contains_key(&chat) || self.live.contains_key(&run) {
            return;
        }
        if let Some(question) = Question::new(run, asked.to_vec()) {
            if let Some(turn) = self.turns.get_mut(&run) {
                Arc::make_mut(turn).hold_question(in_chat(asked));
            }
            self.questions.insert(chat, question);
        }
    }

    pub(super) fn question_over(&mut self, chat: SessionId) {
        if let Some(question) = self.questions.remove(&chat) {
            self.change(question.run, Change::Heard);
            self.dirty.head = true;
            self.dirty.list = true;
        }
    }

    /// Goes on to the next question. After the last one the answers are sent. Says whether
    /// they were.
    pub fn answer_question(&mut self, now: i64) -> bool {
        let next = self
            .question_mut()
            .map(|question| question.go_on(left_out()));
        self.after_question(next, now)
    }

    /// Leaves the question that is shown to the agent.
    pub fn skip_question(&mut self, now: i64) -> bool {
        let next = self
            .question_mut()
            .map(|question| question.skip(left_out()));
        self.after_question(next, now)
    }

    fn after_question(&mut self, next: Option<Next>, now: i64) -> bool {
        match next {
            Some(Next::Done(text)) => self.send(text.as_str(), now),
            _ => false,
        }
    }

    /// A number in the message box is an answer. Everything else is sent, after the
    /// answers that were given already. Nothing is left where a question took it.
    pub(super) fn heed_question(&mut self, mut message: Message, now: i64) -> Option<Message> {
        if self.is_busy() || self.rewriting().is_some() {
            return Some(message);
        }
        let Some(question) = self.question_mut() else {
            return Some(message);
        };
        if !message.is_rich() {
            if let Some(all) = question.numbered(&message.text) {
                question.take(&all);
                question.folded = false;
                self.answer_question(now);
                return None;
            }
        }
        message.text = question.before(&message.text);
        Some(message)
    }

    /// The answers whose numbers stand in the message box.
    pub fn numbered_answers(&self) -> Vec<usize> {
        let named = self
            .question()
            .and_then(|question| question.numbered(self.compose.text()));
        named.unwrap_or_default()
    }
}
