// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent asks, one question after the other, and what is answered so far.

use argentum_domain::{questions::AskedQuestion, RunId};

use crate::desk::quoted;

/// What is answered to one question.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Picked {
    /// The places of the answers that were chosen.
    chosen: Vec<usize>,
    /// The answer somebody wrote. It stays written while another one is chosen.
    own: String,
    takes_own: bool,
}

/// Where a question leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// There is no answer yet.
    Stays,
    /// To the next question.
    Goes,
    /// Everything is answered. This is the message.
    Done(String),
}

/// What stands for an answer that was left out.
pub fn left_out() -> &'static str {
    tr!("You decide.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    all: Vec<AskedQuestion>,
    picked: Vec<Picked>,
    at: usize,
    /// Only its first line shows.
    pub folded: bool,
    pub run: RunId,
}

impl Question {
    /// Nothing without a question.
    pub fn new(run: RunId, all: Vec<AskedQuestion>) -> Option<Self> {
        (!all.is_empty()).then(|| Self {
            picked: vec![Picked::default(); all.len()],
            all,
            at: 0,
            folded: false,
            run,
        })
    }

    /// The question that is shown.
    pub fn shown(&self) -> &AskedQuestion {
        &self.all[self.at]
    }

    pub fn all(&self) -> &[AskedQuestion] {
        &self.all
    }

    /// The place of the question that is shown, counted from nothing.
    pub fn at(&self) -> usize {
        self.at
    }

    pub fn count(&self) -> usize {
        self.all.len()
    }

    pub fn is_last(&self) -> bool {
        self.at + 1 == self.all.len()
    }

    pub fn is_chosen(&self, ix: usize) -> bool {
        self.picked[self.at].chosen.contains(&ix)
    }

    /// The answer that was written, also while it does not count.
    pub fn own(&self) -> &str {
        &self.picked[self.at].own
    }

    pub fn takes_own(&self) -> bool {
        self.picked[self.at].takes_own
    }

    /// Whether the question that is shown has an answer.
    pub fn is_answered(&self) -> bool {
        self.answers(self.at).next().is_some()
    }

    fn answers(&self, at: usize) -> impl Iterator<Item = &str> {
        let picked = &self.picked[at];
        let choices = &self.all[at].choices;
        let chosen = picked.chosen.iter().filter_map(|ix| choices.get(*ix));
        let own = picked.takes_own.then_some(picked.own.trim());
        chosen.map(|choice| choice.text.as_str()).chain(own)
    }

    /// Takes an answer. Where more than one can be right, a second time takes it back.
    pub fn choose(&mut self, ix: usize) {
        if ix >= self.shown().choices.len() {
            return;
        }
        let several = self.shown().several;
        let picked = &mut self.picked[self.at];
        if !several {
            picked.chosen = vec![ix];
            picked.takes_own = false;
        } else if let Some(at) = picked.chosen.iter().position(|known| *known == ix) {
            picked.chosen.remove(at);
        } else {
            picked.chosen.push(ix);
            picked.chosen.sort_unstable();
        }
    }

    /// Writes an answer that is not among the others.
    pub fn write(&mut self, text: &str) {
        let several = self.shown().several;
        let picked = &mut self.picked[self.at];
        text.clone_into(&mut picked.own);
        picked.takes_own = !text.trim().is_empty();
        if picked.takes_own && !several {
            picked.chosen.clear();
        }
    }

    /// Shows the question before or after this one.
    pub fn turn(&mut self, by: isize) {
        let last = self.all.len() - 1;
        self.at = self.at.saturating_add_signed(by).min(last);
    }

    /// Goes on with what is answered. `left_out` stands for an answer that was left out.
    pub fn go_on(&mut self, left_out: &str) -> Next {
        if self.is_answered() {
            self.next(left_out)
        } else {
            Next::Stays
        }
    }

    /// Leaves this question to the agent.
    pub fn skip(&mut self, left_out: &str) -> Next {
        let picked = &mut self.picked[self.at];
        picked.chosen.clear();
        picked.takes_own = false;
        self.next(left_out)
    }

    fn next(&mut self, left_out: &str) -> Next {
        if self.is_last() {
            return Next::Done(self.message(left_out));
        }
        self.at += 1;
        Next::Goes
    }

    /// The answers as a message. More than one question is said with each of them.
    fn message(&self, left_out: &str) -> String {
        let one = self.all.len() == 1;
        let all = (0..self.all.len()).map(|at| {
            let mut answers: Vec<&str> = self.answers(at).collect();
            if answers.is_empty() {
                answers.push(left_out);
            }
            let asked = if one {
                String::new()
            } else {
                quoted(&self.all[at].text)
            };
            asked + &answers.join("\n")
        });
        all.collect::<Vec<_>>().join("\n\n")
    }

    /// The answers that were given so far, in front of a message that somebody writes
    /// instead of the rest.
    pub fn before(&self, text: &str) -> String {
        let given = (0..self.all.len()).filter_map(|at| {
            let answers: Vec<&str> = self.answers(at).collect();
            (!answers.is_empty()).then(|| quoted(&self.all[at].text) + &answers.join("\n"))
        });
        let mut parts: Vec<String> = given.collect();
        parts.push(text.to_owned());
        parts.join("\n\n")
    }

    /// The answers that are meant by their numbers, as in "2" or "1, 3".
    pub fn numbered(&self, text: &str) -> Option<Vec<usize>> {
        let count = self.shown().choices.len();
        let mut all = Vec::new();
        for word in text.split([' ', ',']).filter(|word| !word.is_empty()) {
            let number: usize = word.parse().ok()?;
            if number == 0 || number > count || word.starts_with(['0', '+']) {
                return None;
            }
            if !all.contains(&(number - 1)) {
                all.push(number - 1);
            }
        }
        (all.len() == 1 || (all.len() > 1 && self.shown().several)).then_some(all)
    }

    /// Takes these answers and no others.
    pub fn take(&mut self, all: &[usize]) {
        let picked = &mut self.picked[self.at];
        picked.chosen.clear();
        picked.takes_own = false;
        for ix in all {
            self.choose(*ix);
        }
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::questions::AskedChoice;
    use uuid::Uuid;

    use super::*;

    fn asked(text: &str, choices: &[&str], several: bool) -> AskedQuestion {
        AskedQuestion {
            text: text.into(),
            choices: choices
                .iter()
                .map(|choice| AskedChoice::read(choice))
                .collect(),
            several,
        }
    }

    fn question(all: Vec<AskedQuestion>) -> Question {
        Question::new(Uuid::new_v4(), all).expect("a question")
    }

    #[test]
    fn one_question_is_answered_with_the_answer_alone() {
        assert_eq!(Question::new(Uuid::new_v4(), Vec::new()), None);
        let mut one = question(vec![asked("Which?", &["(Recommended) A", "B"], false)]);
        assert_eq!(one.go_on("-"), Next::Stays);
        one.choose(1);
        one.choose(0);
        assert!(one.is_chosen(0) && !one.is_chosen(1) && one.is_last());
        assert_eq!(one.clone().go_on("-"), Next::Done("A".into()));

        // What is written counts instead, and stays written when it does not.
        one.write(" Neither \n");
        assert!(one.takes_own() && !one.is_chosen(0));
        assert_eq!(one.clone().go_on("-"), Next::Done("Neither".into()));
        one.choose(1);
        assert_eq!((one.own(), one.takes_own()), (" Neither \n", false));
        one.write("  ");
        assert!(!one.takes_own() && one.is_chosen(1));
        assert_eq!(one.skip("You decide."), Next::Done("You decide.".into()));
    }

    #[test]
    fn more_questions_come_one_after_the_other() {
        let mut all = question(vec![
            asked("Which one?", &["A", "B"], false),
            asked("Which\ndays?", &["Monday", "Friday"], true),
            asked("What is it called?", &[], false),
        ]);
        all.choose(0);
        assert_eq!(all.go_on("-"), Next::Goes);
        assert_eq!((all.at(), all.count(), all.is_answered()), (1, 3, false));
        all.choose(1);
        all.choose(0);
        all.choose(7);
        all.write("Every second Sunday");
        assert!(all.is_chosen(0) && all.is_chosen(1) && all.takes_own());
        // Going back changes nothing, and there is nothing before the first.
        all.turn(-5);
        assert!(all.at() == 0 && all.is_chosen(0));
        all.turn(1);
        assert_eq!(all.go_on("-"), Next::Goes);
        assert_eq!(
            all.skip("You decide."),
            Next::Done(
                "> Which one?\nA\n\n> Which\n> days?\nMonday\nFriday\nEvery second Sunday\n\n> \
                 What is it called?\nYou decide."
                    .into()
            )
        );
        // Taken back, it is no answer any more.
        all.turn(-1);
        all.choose(0);
        all.choose(1);
        all.write("");
        assert!(!all.is_answered());
        assert_eq!(all.before("Do A."), "> Which one?\nA\n\nDo A.");
    }

    #[test]
    fn a_number_means_an_answer() {
        let mut all = question(vec![
            asked("Which one?", &["A", "B"], false),
            asked("Which days?", &["Monday", "Tuesday", "Friday"], true),
        ]);
        assert_eq!(all.numbered(" 2 "), Some(vec![1]));
        for text in ["", "0", "3", "02", "+1", "1 2", "2 files", "1.", "-1"] {
            assert_eq!(all.numbered(text), None, "{text}");
        }
        all.turn(1);
        assert_eq!(all.numbered("1, 3,1"), Some(vec![0, 2]));
        all.choose(1);
        all.take(&[2, 0]);
        assert!(all.is_chosen(0) && !all.is_chosen(1) && all.is_chosen(2));
    }
}
