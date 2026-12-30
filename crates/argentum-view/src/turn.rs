// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One run as an ordered list of steps.
//!
//! [`Turn::apply`] is a pure function of the events. A step is found by its key and
//! changed where it stands. New steps go to the end and nothing ever moves, so a
//! step cannot show twice or jump when the next model request starts.

use argentum_domain::undo::ActionUndo;

use crate::{
    compose::Attached,
    goal::{self, Own},
    panel::Changed,
};

/// Identifies a step for the whole run: the model request and the place in it, or
/// the tool call.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key(pub String);

impl Key {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    Running,
    Done,
    Failed,
    Stopped,
    /// It was refused or left out, so nothing happened.
    Skipped,
}

impl Outcome {
    /// How something ended, when it did not simply work.
    pub fn word(self) -> Option<&'static str> {
        match self {
            Self::Failed => Some(tr!("Failed")),
            Self::Stopped => Some(tr!("Stopped")),
            Self::Skipped => Some(tr!("Not run")),
            Self::Running | Self::Done => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Look {
    Read,
    List,
    Search,
    /// One page or address.
    Web,
    WebSearch,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Looked {
    pub key: Key,
    pub look: Look,
    pub what: String,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// The model's visible reasoning.
    Thought { text: String, seconds: Option<u32> },
    /// Text written between tool calls, or the answer.
    Said { text: String, finished: bool },
    /// Reads and searches next to each other share one line.
    Looked(Vec<Looked>),
    Ran {
        command: String,
        output: String,
        outcome: Outcome,
        seconds: Option<u32>,
    },
    Edited {
        path: String,
        added: u32,
        removed: u32,
        diff: String,
        /// Where the runtime keeps this change, to ask for its lines.
        record: String,
        outcome: Outcome,
    },
    /// What the person added while the run worked.
    Told(String),
    /// A helper of the agent. Its prompt is what it does, in a few words, and its last
    /// text is what it answered.
    Helped(Box<Turn>),
    /// Any other tool.
    Used {
        with: With,
        name: String,
        detail: String,
        outcome: Outcome,
    },
}

/// What a tool without a step of its own kind worked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum With {
    /// A language server. Its words come from the core.
    Code,
    /// The other apps of this computer or phone.
    Apps,
    Other,
}

impl Step {
    /// What a step that goes on is about, in a few words.
    pub fn at_work(&self) -> String {
        match self {
            Self::Thought { .. } => tr!(in "now", "Thinking").to_owned(),
            Self::Said { .. } => tr!("Writing").to_owned(),
            Self::Looked(all) => looked_line(all),
            Self::Ran { command, .. } => command.lines().next().unwrap_or_default().to_owned(),
            Self::Edited { path, .. } => path.clone(),
            Self::Used {
                with: With::Code,
                name,
                ..
            } => crate::say::of_step(name),
            Self::Used { name, .. } => name.clone(),
            Self::Told(_) | Self::Helped(_) => String::new(),
        }
    }

    pub fn has_failed(&self) -> bool {
        match self {
            Self::Helped(helper) => helper.phase == Phase::Ended(Outcome::Failed),
            Self::Ran { outcome, .. }
            | Self::Edited { outcome, .. }
            | Self::Used { outcome, .. } => *outcome == Outcome::Failed,
            Self::Thought { .. } | Self::Said { .. } | Self::Looked(_) | Self::Told(_) => false,
        }
    }

    /// The first line of a thought.
    pub fn thought_line(seconds: Option<u32>) -> String {
        match seconds {
            Some(0) => tr!("Thought").to_owned(),
            Some(seconds) => tr!("Thought for {took}", took = took(seconds)),
            None => tr!(in "now", "Thinking").to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Look(Look, String),
    Run(String),
    Edit(String),
    Help(String),
    /// What a language server was asked.
    Check(String),
    /// What was done in another app, and in which.
    App(String, String),
    Other(String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// More reasoning for this step.
    Think(Key, String),
    ThinkEnded(Key, u32),
    /// More text for this step.
    Say(Key, String),
    SayEnded(Key),
    CallStarted(Key, Call),
    CallOutput(Key, String),
    /// All that a command wrote, when it was asked for.
    Output(Key, String),
    /// Why a call failed, in place of what is not there.
    CallNote(Key, String),
    Told(Key, String),
    CallEnded {
        key: Key,
        outcome: Outcome,
        seconds: Option<u32>,
    },
    /// What an edit changed. A call that edits several files sends one for each.
    Edited {
        key: Key,
        path: String,
        added: u32,
        removed: u32,
        diff: String,
    },
    /// What a helper answered, or why it could not.
    Answered(Key, String),
    Waiting(bool),
    /// The run ends with a question to the person.
    Asks(String),
    /// They answered it.
    Heard,
    Ended(Outcome, u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Working,
    /// A question or an approval is open.
    Waiting,
    Ended(Outcome),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub prompt: String,
    /// The app asked for it, for a goal. Then there is no prompt.
    pub own: Option<Own>,
    pub files: Vec<Attached>,
    pub skill: Option<String>,
    pub phase: Phase,
    pub seconds: u32,
    /// Why the run ended without an answer.
    pub problem: Option<Problem>,
    /// The files as the run left them, once that was recorded. A file that was put back
    /// is not among them.
    pub left: Option<Vec<Changed>>,
    /// What the run did beyond files, where that can be taken back.
    pub undos: Vec<ActionUndo>,
    /// The question that stands above the message box. It becomes the answer of the run
    /// once somebody replied.
    asks: Option<String>,
    steps: Vec<(Key, Step)>,
}

/// What went wrong, and what a button can do about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    pub text: String,
    pub act: Option<Act>,
    /// What the core said, to put it into words again in another language. Empty for a
    /// text that is not made from it.
    pub(crate) from: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    TryAgain,
    ChooseModel,
    /// Takes the model for every chat.
    Everywhere,
    AddProvider,
    NewChat,
    Usage,
    /// Keeps a record of what the runs of a chat do.
    Record,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Self::TryAgain => tr!("Try again"),
            Self::ChooseModel => tr!("Choose a model"),
            Self::Everywhere => tr!("Use in every chat"),
            Self::AddProvider => tr!("Add a provider"),
            Self::NewChat => tr!("New chat"),
            Self::Usage => tr!("Open usage"),
            Self::Record => tr!("Turn on"),
        }
    }
}

/// Command output kept for the window. The end is what matters.
const MAX_OUTPUT: usize = 64 * 1024;

impl Turn {
    pub fn new(prompt: impl Into<String>) -> Self {
        let prompt = prompt.into();
        let own = goal::own(&prompt);
        Self {
            prompt: if own.is_some() { String::new() } else { prompt },
            own,
            ..Self::default()
        }
    }

    /// Whether a text is a report for the app that is still being written.
    pub fn is_report(&self, text: &str) -> bool {
        self.own.is_some() && text.trim_start().starts_with(['{', '`'])
    }

    /// What there is to read of a text of this run.
    pub fn read<'a>(&self, text: &'a str) -> &'a str {
        if self.is_report(text) {
            ""
        } else {
            text
        }
    }

    /// Whether a person wrote something that is shown as a message.
    pub fn is_asked(&self) -> bool {
        self.own.is_none() && !self.is_only_files()
    }

    /// Whether somebody sent files and wrote nothing.
    pub fn is_only_files(&self) -> bool {
        !self.files.is_empty() && crate::compose::stands_for_files(&self.prompt)
    }

    pub fn with(mut self, files: Vec<Attached>, skill: Option<String>) -> Self {
        self.files = files;
        self.skill = skill;
        self
    }

    pub fn steps(&self) -> &[(Key, Step)] {
        &self.steps
    }

    pub fn is_live(&self) -> bool {
        !matches!(self.phase, Phase::Ended(_))
    }

    /// Whether the run asked something and waits for the reply. There is nothing to do with
    /// its answer yet.
    pub const fn is_asking(&self) -> bool {
        self.asks.is_some()
    }

    /// Takes a question out of the chat again, because it stands above the message box.
    pub fn hold_question(&mut self, question: String) {
        let at = self.answer().filter(|at| {
            matches!(&self.steps[*at].1, Step::Said { text, .. } if text.trim() == question.trim())
        });
        if let Some(at) = at {
            self.steps.remove(at);
            self.asks = Some(question);
        }
    }

    /// The place of the answer. While the run works nobody knows which text is the
    /// last, so there is none until it ends.
    pub fn answer(&self) -> Option<usize> {
        if self.is_live() {
            return None;
        }
        self.steps.iter().rposition(
            |(_, step)| matches!(step, Step::Said { text, .. } if !text.trim().is_empty()),
        )
    }

    /// What stands under an answer: who gave it, how long it took, and whether somebody
    /// stopped it before its end.
    pub fn foot(&self, model: &str) -> String {
        let stopped = self.phase == Phase::Ended(Outcome::Stopped);
        if self.answer().is_none() {
            // The line above the steps says it where there are steps.
            return if stopped && self.steps.is_empty() {
                self.title()
            } else {
                String::new()
            };
        }
        match (model, stopped, self.seconds) {
            ("", true, _) => self.title(),
            ("", ..) | (_, false, 0) => model.to_owned(),
            (_, true, 0) => tr!("{model}, stopped", model),
            (_, true, some) => tr!("{model}, stopped after {time}", model, time = took(some)),
            (_, false, some) => format!("{model}, {}", took(some)),
        }
    }

    /// What the run does now, or how it went.
    pub fn title(&self) -> String {
        match self.phase {
            Phase::Working => tr!("Working").to_owned(),
            Phase::Waiting => tr!("Waiting for you").to_owned(),
            // Nobody asks how much less than a second it was.
            Phase::Ended(outcome) => match (outcome, self.seconds) {
                (Outcome::Stopped, 0) => tr!("Stopped").to_owned(),
                (Outcome::Failed, 0) => tr!("Failed").to_owned(),
                (_, 0) => tr!("Done").to_owned(),
                (Outcome::Stopped, some) => tr!("Stopped after {time}", time = took(some)),
                (Outcome::Failed, some) => tr!("Failed after {time}", time = took(some)),
                (_, some) => tr!("Worked for {time}", time = took(some)),
            },
        }
    }

    /// The files a run changed, with the lines added and removed. What was recorded counts
    /// each file once, and leaves out what was put back.
    pub fn files_changed(&self) -> Vec<(&str, u32, u32)> {
        match &self.left {
            Some(left) => left
                .iter()
                .map(|file| (file.path.as_str(), file.added, file.removed))
                .collect(),
            None => self.edits(),
        }
    }

    /// Lines added and removed in all files.
    pub fn changed(&self) -> (u32, u32) {
        self.steps.iter().fold((0, 0), |sum, (_, step)| match step {
            Step::Edited { added, removed, .. } => (sum.0 + added, sum.1 + removed),
            Step::Helped(turn) => {
                let (added, removed) = turn.changed();
                (sum.0 + added, sum.1 + removed)
            }
            _ => sum,
        })
    }

    /// Every edit that was made, those of helpers too: the file, and its lines added and
    /// removed.
    pub fn edits(&self) -> Vec<(&str, u32, u32)> {
        let mut all = Vec::new();
        for (_, step) in &self.steps {
            match step {
                Step::Edited {
                    path,
                    added,
                    removed,
                    outcome: Outcome::Done,
                    ..
                } => all.push((path.as_str(), *added, *removed)),
                Step::Helped(turn) => all.extend(turn.edits()),
                _ => {}
            }
        }
        all
    }

    /// Whether this call is a step here or in a helper.
    pub fn has(&self, key: &Key) -> bool {
        self.steps.iter().any(|(found, step)| {
            found == key || matches!(step, Step::Helped(turn) if turn.has(key))
        })
    }

    /// Whether this recorded change belongs to an edit here or in a helper.
    pub fn has_record(&self, id: &str) -> bool {
        self.steps.iter().any(|(_, step)| match step {
            Step::Edited { record, .. } => record == id,
            Step::Helped(turn) => turn.has_record(id),
            _ => false,
        })
    }

    /// What a helper does, to add its steps to it.
    pub fn helper(&mut self, key: &Key) -> Option<&mut Self> {
        match self.find(key) {
            Some(Step::Helped(turn)) => Some(turn),
            _ => None,
        }
    }

    fn find(&mut self, key: &Key) -> Option<&mut Step> {
        self.steps.iter_mut().rev().find_map(|(found, step)| {
            if found == key {
                return Some(step);
            }
            match step {
                Step::Helped(turn) => turn.find(key),
                _ => None,
            }
        })
    }

    fn step(&mut self, key: &Key, new: impl FnOnce() -> Step) -> &mut Step {
        let at = match self.steps.iter().rposition(|(found, _)| found == key) {
            Some(at) => at,
            None => {
                self.steps.push((key.clone(), new()));
                self.steps.len() - 1
            }
        };
        &mut self.steps[at].1
    }

    /// Applies one event. An event that repeats or comes for an unknown step never
    /// makes a second copy.
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Think(key, more) => {
                if let Step::Thought { text, .. } = self.step(&key, || Step::Thought {
                    text: String::new(),
                    seconds: None,
                }) {
                    text.push_str(&more);
                }
            }
            Change::ThinkEnded(key, took) => {
                if let Some(Step::Thought { seconds, .. }) = self.find(&key) {
                    *seconds = Some(took);
                }
            }
            Change::Say(key, more) => {
                if let Step::Said { text, .. } = self.step(&key, || Step::Said {
                    text: String::new(),
                    finished: false,
                }) {
                    text.push_str(&more);
                }
            }
            Change::SayEnded(key) => {
                let own = self.own.is_some();
                if let Some(Step::Said { finished, text }) = self.find(&key) {
                    *finished = true;
                    if own {
                        put_in_words(text);
                    }
                }
            }
            Change::CallStarted(key, call) => self.start(key, call),
            Change::CallOutput(key, more) => {
                if let Some(Step::Ran { output, .. }) = self.find(&key) {
                    output.push_str(&more);
                    if output.len() > MAX_OUTPUT {
                        let mut cut = output.len() - MAX_OUTPUT;
                        while !output.is_char_boundary(cut) {
                            cut += 1;
                        }
                        output.drain(..cut);
                    }
                }
            }
            Change::Output(key, all) => {
                if let Some(Step::Ran { output, .. }) = self.find(&key) {
                    *output = all;
                }
            }
            Change::CallNote(key, note) => self.note(&key, note),
            Change::Told(key, text) => {
                self.step(&key, || Step::Told(text));
            }
            Change::CallEnded {
                key,
                outcome: result,
                seconds: took,
            } => self.end(&key, result, took),
            Change::Edited {
                key,
                path,
                added,
                removed,
                diff,
            } => self.edited(key, path, added, removed, diff),
            Change::Answered(key, answer) => {
                // It answers once, however often that is reported.
                if let Some(turn) = self.helper(&key).filter(|turn| turn.is_live()) {
                    let says = Key::new("answer");
                    turn.apply(Change::Say(says.clone(), answer));
                    turn.apply(Change::SayEnded(says));
                }
            }
            Change::Waiting(waiting) if self.is_live() => {
                self.phase = if waiting {
                    Phase::Waiting
                } else {
                    Phase::Working
                };
            }
            Change::Waiting(_) => {}
            Change::Asks(question) => self.asks = Some(question),
            Change::Heard => {
                if let Some(question) = self.asks.take() {
                    let key = Key::new("question");
                    self.apply(Change::Say(key.clone(), question));
                    self.apply(Change::SayEnded(key));
                }
            }
            Change::Ended(result, seconds) => {
                self.phase = Phase::Ended(result);
                self.seconds = seconds;
                for (_, step) in &mut self.steps {
                    settle(step, Outcome::Stopped);
                    // The last text of a run ends with it.
                    if let (Step::Said { text, .. }, true) = (step, self.own.is_some()) {
                        put_in_words(text);
                    }
                }
            }
        }
    }

    fn start(&mut self, key: Key, call: Call) {
        let known = self.steps.iter().any(|(found, step)| {
            *found == key
                || matches!(step, Step::Looked(all) if all.iter().any(|one| one.key == key))
        });
        if known {
            return;
        }
        let step = match call {
            Call::Look(look, what) => {
                let one = Looked {
                    key: key.clone(),
                    look,
                    what,
                    outcome: Outcome::Running,
                };
                if let Some((_, Step::Looked(all))) = self.steps.last_mut() {
                    all.push(one);
                    return;
                }
                Step::Looked(vec![one])
            }
            Call::Run(command) => Step::Ran {
                command,
                output: String::new(),
                outcome: Outcome::Running,
                seconds: None,
            },
            Call::Edit(path) => Step::Edited {
                path,
                added: 0,
                removed: 0,
                diff: String::new(),
                record: String::new(),
                outcome: Outcome::Running,
            },
            Call::Help(title) => Step::Helped(Box::new(Self {
                prompt: title,
                ..Self::default()
            })),
            Call::Check(name) => Step::Used {
                with: With::Code,
                name,
                detail: String::new(),
                outcome: Outcome::Running,
            },
            Call::App(name, detail) => Step::Used {
                with: With::Apps,
                name,
                detail,
                outcome: Outcome::Running,
            },
            Call::Other(name, detail) => Step::Used {
                with: With::Other,
                name,
                detail,
                outcome: Outcome::Running,
            },
        };
        self.steps.push((key, step));
    }

    fn note(&mut self, key: &Key, note: String) {
        for (found, step) in &mut self.steps {
            match step {
                Step::Looked(all) => {
                    for one in all.iter_mut().filter(|one| one.key == *key) {
                        one.what.clone_from(&note);
                    }
                }
                Step::Ran { output: text, .. }
                | Step::Edited { diff: text, .. }
                | Step::Used { detail: text, .. }
                    if found == key && text.is_empty() =>
                {
                    text.clone_from(&note);
                }
                _ => {}
            }
        }
    }

    /// Ties a recorded change to the first edit of that file that has none yet.
    /// Returns whether there was one.
    pub fn record(&mut self, id: &str, name: &str, plus: u32, minus: u32) -> bool {
        for (_, step) in &mut self.steps {
            if let Step::Edited {
                path,
                added,
                removed,
                record,
                ..
            } = step
            {
                if record == id {
                    return true;
                }
                if record.is_empty() && path == name {
                    (*added, *removed) = (plus, minus);
                    id.clone_into(record);
                    return true;
                }
            }
            if let Step::Helped(turn) = step {
                if turn.record(id, name, plus, minus) {
                    return true;
                }
            }
        }
        false
    }

    /// The lines of a recorded change, when they were asked for.
    pub fn lines(&mut self, id: &str, text: &str) -> bool {
        self.steps.iter_mut().any(|(_, step)| match step {
            Step::Edited { diff, record, .. } if record == id => {
                text.clone_into(diff);
                true
            }
            Step::Helped(turn) => turn.lines(id, text),
            _ => false,
        })
    }

    fn end(&mut self, key: &Key, result: Outcome, took: Option<u32>) {
        for (found, step) in &mut self.steps {
            match step {
                Step::Looked(all) => {
                    for one in all.iter_mut().filter(|one| one.key == *key) {
                        one.outcome = result;
                    }
                }
                Step::Helped(turn) if found == key => {
                    turn.apply(Change::Ended(result, took.unwrap_or(0)));
                }
                Step::Helped(turn) => turn.end(key, result, took),
                Step::Ran { seconds, .. } if found == key => {
                    *seconds = took;
                    settle(step, result);
                }
                // The files of one call share its key as a prefix.
                _ if found == key || found.0.starts_with(&format!("{}\n", key.0)) => {
                    settle(step, result);
                }
                _ => {}
            }
        }
    }

    fn edited(&mut self, key: Key, name: String, plus: u32, minus: u32, text: String) {
        let fresh = Step::Edited {
            path: name.clone(),
            added: plus,
            removed: minus,
            diff: text,
            record: String::new(),
            outcome: Outcome::Running,
        };
        // The first file takes the place the call already has.
        if let Some(step @ Step::Edited { .. }) = self.find(&key) {
            if matches!(step, Step::Edited { path, .. } if path.is_empty() || *path == name) {
                *step = fresh;
                return;
            }
        }
        let own = Key(format!("{}\n{name}", key.0));
        if let Some(step) = self.find(&own) {
            *step = fresh;
            return;
        }
        let after = self
            .steps
            .iter()
            .rposition(|(found, _)| *found == key || found.0.starts_with(&format!("{}\n", key.0)));
        match after {
            // More files of the same call stand together. The run still works on this
            // call, so nothing after it moves.
            Some(at) if at + 1 == self.steps.len() => self.steps.push((own, fresh)),
            Some(at) => self.steps.insert(at + 1, (own, fresh)),
            None => self.steps.push((key, fresh)),
        }
    }
}

fn put_in_words(text: &mut String) {
    if let Some(words) = goal::in_words(text) {
        *text = words;
    }
}

fn settle(step: &mut Step, result: Outcome) {
    let outcomes: Vec<&mut Outcome> = match step {
        Step::Ran { outcome, .. } | Step::Edited { outcome, .. } | Step::Used { outcome, .. } => {
            vec![outcome]
        }
        Step::Looked(all) => all.iter_mut().map(|one| &mut one.outcome).collect(),
        Step::Thought { seconds, .. } => {
            seconds.get_or_insert(0);
            Vec::new()
        }
        Step::Said { finished, .. } => {
            *finished = true;
            Vec::new()
        }
        Step::Helped(turn) => {
            if turn.is_live() {
                turn.apply(Change::Ended(result, turn.seconds));
            }
            Vec::new()
        }
        Step::Told(_) => Vec::new(),
    };
    for outcome in outcomes {
        if *outcome == Outcome::Running {
            *outcome = result;
        }
    }
}

/// "Read 3 files, searched once".
pub fn looked_line(all: &[Looked]) -> String {
    let mut parts = Vec::new();
    for look in [
        Look::Read,
        Look::List,
        Look::Search,
        Look::WebSearch,
        Look::Web,
    ] {
        let count = all.iter().filter(|one| one.look == look).count();
        if count == 0 {
            continue;
        }
        parts.push(match (look, count) {
            (Look::Read, 1) => tr!("read {name}", name = short(all, look)),
            (Look::Read, n) => count!(n, "read {n} file", "read {n} files"),
            (Look::List, n) => count!(n, "listed {n} folder", "listed {n} folders"),
            (Look::Search, n) => count!(n, "searched once", "searched {n} times"),
            (Look::WebSearch, 1) => tr!("searched the web").to_owned(),
            (Look::WebSearch, n) => {
                count!(n, "searched the web once", "searched the web {n} times")
            }
            (Look::Web, 1) => tr!("opened {name}", name = short(all, look)),
            (Look::Web, n) => count!(n, "opened {n} page", "opened {n} pages"),
        });
    }
    let mut line = parts.join(", ");
    let first = line.chars().next().map_or(0, char::len_utf8);
    let capital = line[..first].to_uppercase();
    line.replace_range(..first, &capital);
    line
}

fn short(all: &[Looked], look: Look) -> &str {
    let what = all
        .iter()
        .find(|one| one.look == look)
        .map_or("", |one| one.what.as_str());
    what.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(what)
}

/// "42s", "2m 5s", "1h 3m".
pub fn took(seconds: u32) -> String {
    match seconds {
        0..=59 => tr!("{seconds}s", seconds),
        60..=3599 if seconds.is_multiple_of(60) => tr!("{minutes}m", minutes = seconds / 60),
        60..=3599 => tr!(
            "{minutes}m {seconds}s",
            minutes = seconds / 60,
            seconds = seconds % 60
        ),
        _ if seconds % 3600 < 60 => tr!("{hours}h", hours = seconds / 3600),
        _ => tr!(
            "{hours}h {minutes}m",
            hours = seconds / 3600,
            minutes = seconds % 3600 / 60
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        Key::new(name)
    }

    fn done(name: &str) -> Change {
        Change::CallEnded {
            key: key(name),
            outcome: Outcome::Done,
            seconds: Some(3),
        }
    }

    fn run() -> Vec<Change> {
        let edit = |path: &str| Change::Edited {
            key: key("c4"),
            path: path.into(),
            added: 4,
            removed: 1,
            diff: "+a".into(),
        };
        vec![
            Change::Think(key("1/think"), "Look at ".into()),
            Change::Think(key("1/think"), "the import.".into()),
            Change::ThinkEnded(key("1/think"), 4),
            Change::Say(key("1/say"), "I will read it.".into()),
            Change::SayEnded(key("1/say")),
            Change::CallStarted(key("c1"), Call::Look(Look::Read, "src/import.rs".into())),
            Change::CallStarted(key("c2"), Call::Look(Look::Search, "commit".into())),
            done("c2"),
            done("c1"),
            Change::Say(key("2/say"), "Now the ".into()),
            Change::Say(key("2/say"), "fix.".into()),
            Change::CallStarted(key("c4"), Call::Edit("src/a.rs".into())),
            edit("src/a.rs"),
            edit("src/b.rs"),
            done("c4"),
            Change::CallStarted(key("c5"), Call::Run("cargo test".into())),
            Change::CallOutput(key("c5"), "ok".into()),
            done("c5"),
            Change::Say(key("3/say"), "Done.".into()),
            Change::Ended(Outcome::Done, 71),
        ]
    }

    /// The bug this model exists for: a step must never move, repeat or vanish.
    #[test]
    fn steps_only_grow_at_the_end() {
        let mut turn = Turn::new("Fix it");
        let mut before: Vec<Key> = Vec::new();
        for change in run() {
            turn.apply(change);
            let now: Vec<Key> = turn.steps().iter().map(|(key, _)| key.clone()).collect();
            assert!(now.starts_with(&before), "{before:?} became {now:?}");
            let mut unique = now.clone();
            unique.sort_by(|a, b| a.0.cmp(&b.0));
            unique.dedup();
            assert_eq!(unique.len(), now.len(), "a step shows twice");
            before = now;
        }
        assert_eq!(before.len(), 8);
    }

    #[test]
    fn a_stopped_answer_does_not_pass_for_a_whole_one() {
        let after = |changes: Vec<Change>| {
            let mut turn = Turn::new("Fix it");
            changes.into_iter().for_each(|change| turn.apply(change));
            turn.foot("V4.1 Flash")
        };
        let says = || Change::Say(key("1/say"), "Half of".into());
        let ended = Change::Ended;
        assert_eq!(
            after(vec![says(), ended(Outcome::Done, 3)]),
            "V4.1 Flash, 3s"
        );
        assert_eq!(
            after(vec![says(), ended(Outcome::Stopped, 3)]),
            "V4.1 Flash, stopped after 3s"
        );
        assert_eq!(after(vec![ended(Outcome::Stopped, 0)]), "Stopped");
        assert_eq!(after(vec![ended(Outcome::Failed, 2)]), "");
    }

    #[test]
    fn repeated_events_change_nothing_new() {
        let mut once = Turn::new("Fix it");
        let mut twice = Turn::new("Fix it");
        for change in run() {
            once.apply(change.clone());
            twice.apply(change.clone());
            if !matches!(
                change,
                Change::Think(..) | Change::Say(..) | Change::CallOutput(..)
            ) {
                twice.apply(change);
            }
        }
        assert_eq!(once, twice);
    }

    /// What a run on a goal reports to the app is never shown as it is, however it ends.
    #[test]
    fn a_report_of_a_goal_becomes_words_when_the_run_ends() {
        let asked = r#"{"kind":"bounded_goal_continuation"}"#;
        let report = r#"{"status":"ready","remaining":[],"summary":"It is there."}"#;
        for ended in [
            Change::Ended(Outcome::Done, 3),
            Change::SayEnded(key("1/say")),
        ] {
            let mut turn = Turn::new(asked);
            turn.apply(Change::Say(key("1/say"), report.into()));
            let said = |turn: &Turn| match &turn.steps()[0].1 {
                Step::Said { text, .. } => turn.read(text).to_owned(),
                step => panic!("{step:?}"),
            };
            assert_eq!(said(&turn), "");
            turn.apply(ended);
            assert_eq!(said(&turn), "It is there.");
            assert!(!turn.is_asked());
        }
    }

    #[test]
    fn the_answer_is_known_only_at_the_end() {
        let mut turn = Turn::new("Fix it");
        let changes = run();
        let last = changes.len() - 1;
        for (ix, change) in changes.into_iter().enumerate() {
            turn.apply(change);
            assert_eq!(turn.answer().is_some(), ix == last);
        }
        assert_eq!(turn.answer(), Some(7));
        assert_eq!(turn.changed(), (8, 2));
    }

    #[test]
    fn a_stopped_run_leaves_nothing_running() {
        let mut turn = Turn::new("Fix it");
        for change in run().into_iter().take(16) {
            turn.apply(change);
        }
        turn.apply(Change::Ended(Outcome::Stopped, 9));
        for (_, step) in turn.steps() {
            match step {
                Step::Ran { outcome, .. } => assert_eq!(*outcome, Outcome::Stopped),
                Step::Edited { outcome, .. } => assert_eq!(*outcome, Outcome::Done),
                Step::Looked(all) => assert!(all.iter().all(|one| one.outcome == Outcome::Done)),
                Step::Said { finished, .. } => assert!(finished),
                _ => {}
            }
        }
    }

    #[test]
    fn lines_read_like_words() {
        let one = |look, what: &str| Looked {
            key: key(what),
            look,
            what: what.into(),
            outcome: Outcome::Done,
        };
        assert_eq!(
            looked_line(&[one(Look::Read, "src/import.rs")]),
            "Read import.rs"
        );
        assert_eq!(
            looked_line(&[
                one(Look::Read, "a"),
                one(Look::Search, "b"),
                one(Look::Read, "c")
            ]),
            "Read 2 files, searched once"
        );
        assert_eq!(
            (took(42), took(125), took(3780)),
            ("42s".into(), "2m 5s".into(), "1h 3m".into())
        );
    }

    #[test]
    fn long_output_keeps_its_end() {
        let mut turn = Turn::new("");
        turn.apply(Change::CallStarted(key("c"), Call::Run("x".into())));
        for _ in 0..40 {
            turn.apply(Change::CallOutput(key("c"), "ä".repeat(2000)));
        }
        turn.apply(Change::CallOutput(key("c"), "end".into()));
        let Step::Ran { output, .. } = &turn.steps()[0].1 else {
            panic!()
        };
        assert!(output.len() <= MAX_OUTPUT && output.ends_with("end"));
    }
}
