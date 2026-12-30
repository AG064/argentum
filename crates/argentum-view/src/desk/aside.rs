// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Questions on the side. The model reads the chat and answers, and the chat stays as
//! it is. Each chat has at most one such talk. It is gone when it is closed.

use std::{collections::BTreeMap, sync::Arc};

use argentum_domain::SessionId;

use super::{seconds, trouble, Desk, Order};
use crate::{
    jobs::Job,
    say,
    turn::{Act, Change, Key, Outcome, Problem, Step, Turn},
};

/// What a quoted part is asked about when nothing else is written.
pub const EXPLAIN: &str = said!("Explain this part");
/// The longest question the runtime takes, with what it quotes.
const LONGEST: usize = 16 * 1024;

/// What comes back while the model answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    Thinking,
    Text(String),
    /// The connection broke, and the answer starts again.
    Again,
    Done,
    Failed(String),
}

/// The talk beside one chat.
#[derive(Clone, Debug, Default)]
pub struct Aside {
    quote: Option<String>,
    turns: Vec<(Arc<Turn>, String)>,
    /// The number of the question that is being answered, and when it was asked.
    works: Option<(u64, i64)>,
}

impl Aside {
    /// What the next question is about.
    pub fn quote(&self) -> Option<&str> {
        self.quote.as_deref()
    }

    /// The questions with their answers, and the model that gave each.
    pub fn turns(&self) -> &[(Arc<Turn>, String)] {
        &self.turns
    }

    pub const fn works(&self) -> bool {
        self.works.is_some()
    }

    fn turn(&mut self) -> Option<&mut Turn> {
        self.turns.last_mut().map(|(turn, _)| Arc::make_mut(turn))
    }

    /// Says what went wrong in the language that is spoken now.
    pub(super) fn say_anew(&mut self) {
        for (turn, _) in &mut self.turns {
            if turn.problem.is_some() {
                let problem = &mut Arc::make_mut(turn).problem;
                problem.iter_mut().for_each(Problem::say_anew);
            }
        }
    }

    /// What was asked and answered so far, for the next question.
    fn earlier(&self) -> Vec<(String, String)> {
        let turns = self.turns.iter();
        turns
            .filter_map(|(turn, _)| Some((turn.prompt.clone(), answer(turn)?.to_owned())))
            .collect()
    }
}

/// How much of the talk has to be drawn again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Redraw {
    #[default]
    None,
    /// The last question alone.
    Last,
    All,
}

#[derive(Default)]
pub(super) struct Asides {
    pub(super) talks: BTreeMap<SessionId, Aside>,
    count: u64,
    redraw: Redraw,
}

fn answer(turn: &Turn) -> Option<&str> {
    match &turn.steps().get(turn.answer()?)?.1 {
        Step::Said { text, .. } if !text.trim().is_empty() => Some(text),
        _ => None,
    }
}

/// Puts a sign in front of every line, which is how a quote is written.
pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for line in text.trim_matches('\n').lines() {
        out.push('>');
        if !line.is_empty() {
            out.push(' ');
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

/// A sent message in parts: what it quotes, and what it says itself.
pub fn quotes(text: &str) -> Vec<(bool, String)> {
    let is_quote = |line: &str| line == ">" || line.starts_with("> ");
    let mut parts: Vec<(bool, String)> = Vec::new();
    if text.lines().any(is_quote) {
        for line in text.lines() {
            let quote = is_quote(line);
            let line = if quote {
                line[1..].strip_prefix(' ').unwrap_or_default()
            } else {
                line
            };
            match parts.last_mut() {
                Some((was, part)) if *was == quote => {
                    part.push('\n');
                    part.push_str(line);
                }
                _ => parts.push((quote, line.to_owned())),
            }
        }
        // Blank lines between them only set them apart.
        for (_, part) in &mut parts {
            *part = part.trim_matches('\n').to_owned();
        }
        parts.retain(|(_, part)| !part.trim().is_empty());
    }
    if parts.is_empty() {
        parts.push((false, text.to_owned()));
    }
    parts
}

impl Desk {
    /// Whether there is something to ask about, and someone to ask.
    pub fn can_ask_aside(&self) -> bool {
        self.ready && !self.is_home() && !self.entries.is_empty() && self.model().is_some()
    }

    /// The talk beside the open chat.
    pub fn aside(&self) -> Option<&Aside> {
        let chat = self.open.filter(|_| !self.is_home())?;
        self.asides.talks.get(&chat)
    }

    fn talk(&mut self) -> Option<&mut Aside> {
        let chat = self.open?;
        self.asides.talks.get_mut(&chat)
    }

    /// What of it changed since this was asked last.
    pub fn take_aside_redraw(&mut self) -> Redraw {
        std::mem::take(&mut self.asides.redraw)
    }

    pub(super) fn redraw_aside(&mut self, what: Redraw) {
        if what == Redraw::All || self.asides.redraw == Redraw::None {
            self.asides.redraw = what;
        }
        self.dirty.head = true;
    }

    /// Opens the talk beside the open chat, about a part of it or all of it.
    pub fn open_aside(&mut self, quote: Option<&str>) -> bool {
        let Some(chat) = self.open.filter(|_| self.can_ask_aside()) else {
            return false;
        };
        let talk = self.asides.talks.entry(chat).or_default();
        if let Some(quote) = quote.map(str::trim).filter(|quote| !quote.is_empty()) {
            talk.quote = Some(quote.to_owned());
        }
        self.redraw_aside(Redraw::All);
        true
    }

    /// The next question is about all of the chat again.
    pub fn drop_aside_quote(&mut self) {
        if let Some(talk) = self.talk() {
            talk.quote = None;
            self.dirty.head = true;
        }
    }

    /// Asks. Says why it cannot.
    pub fn ask_aside(&mut self, text: &str, now: i64) -> Result<(), &'static str> {
        let model = self.model_name();
        let count = self.asides.count + 1;
        let Some((chat, model)) = self.open.zip(model) else {
            return Err(tr!("No model is chosen."));
        };
        let Some(talk) = self.asides.talks.get_mut(&chat) else {
            return Err("");
        };
        if talk.works() {
            return Err(tr!("Wait for the answer, or stop it."));
        }
        let text = text.trim();
        let question = match &talk.quote {
            Some(quote) if text.is_empty() => format!("{}\n{}", quoted(quote), say::look(EXPLAIN)),
            Some(quote) => format!("{}\n{text}", quoted(quote)),
            None if text.is_empty() => return Err(""),
            None => text.to_owned(),
        };
        if question.len() > LONGEST {
            return Err(tr!("This is too long for a side question."));
        }
        talk.quote = None;
        let earlier = talk.earlier();
        talk.turns.push((Arc::new(Turn::new(&question)), model));
        talk.works = Some((count, now));
        self.asides.count = count;
        self.out.push(Order::Job(Job::Ask {
            chat,
            id: count,
            earlier,
            question,
        }));
        self.redraw_aside(Redraw::All);
        Ok(())
    }

    /// Asks the last question once more, in place of the answer it got.
    pub fn ask_aside_again(&mut self, now: i64) {
        let Some(talk) = self.talk().filter(|talk| !talk.works()) else {
            return;
        };
        let Some((turn, _)) = talk.turns.pop() else {
            return;
        };
        // The quote is a part of the question already.
        let quote = talk.quote.take();
        let asked = self.ask_aside(&turn.prompt, now);
        if let Some(talk) = self.talk() {
            talk.quote = quote;
            if asked.is_err() {
                talk.turns.push((turn, String::new()));
            }
        }
    }

    /// Stops the answer. What came of it stays.
    pub fn stop_aside(&mut self, now: i64) {
        let Some(chat) = self.open else {
            return;
        };
        let Some(talk) = self.talk() else {
            return;
        };
        let Some((_, began)) = talk.works.take() else {
            return;
        };
        if let Some(turn) = talk.turn() {
            turn.apply(Change::Ended(Outcome::Stopped, seconds(began, now)));
        }
        self.out.push(Order::Job(Job::LeaveAsk { chat }));
        self.redraw_aside(Redraw::Last);
    }

    /// Closes the talk beside the open chat. It is gone then.
    pub fn close_aside(&mut self) {
        let talk = self
            .open
            .and_then(|chat| Some((chat, self.asides.talks.remove(&chat)?)));
        if let Some((chat, talk)) = talk {
            if talk.works() {
                self.out.push(Order::Job(Job::LeaveAsk { chat }));
            }
            self.redraw_aside(Redraw::All);
        }
    }

    pub(super) fn leave_asides(&mut self) {
        let talks = std::mem::take(&mut self.asides.talks);
        let working = talks.into_iter().filter(|(_, talk)| talk.works());
        self.out
            .extend(working.map(|(chat, _)| Order::Job(Job::LeaveAsk { chat })));
        self.redraw_aside(Redraw::All);
    }

    pub(super) fn aside_heard(&mut self, chat: SessionId, id: u64, heard: &Heard, now: i64) {
        let shown = self.open == Some(chat);
        let Some(talk) = self.asides.talks.get_mut(&chat) else {
            return;
        };
        // What still comes of a question that was stopped is late.
        let Some((_, began)) = talk.works.filter(|(asked, _)| *asked == id) else {
            return;
        };
        if matches!(heard, Heard::Done | Heard::Failed(_)) {
            talk.works = None;
        }
        let Some(turn) = talk.turn() else {
            return;
        };
        let key = || Key::new("answer");
        let took = seconds(began, now);
        match heard {
            Heard::Thinking => return,
            Heard::Text(text) => turn.apply(Change::Say(key(), text.clone())),
            Heard::Again => *turn = Turn::new(&turn.prompt),
            Heard::Done => {
                turn.apply(Change::SayEnded(key()));
                turn.apply(Change::Ended(Outcome::Done, took));
            }
            Heard::Failed(why) => {
                turn.apply(Change::Ended(Outcome::Failed, took));
                turn.problem = Some(in_words(why));
            }
        }
        if matches!(heard, Heard::Done) {
            // It counts towards what the chat used.
            self.moved(Some(chat));
        }
        if shown {
            self.redraw_aside(Redraw::Last);
        }
    }
}

fn in_words(why: &str) -> Problem {
    let mut problem = trouble::problem(why);
    if problem.act.is_none() {
        problem.act = Some(Act::TryAgain);
    }
    problem
}

#[cfg(test)]
mod tests;
