// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The chat on screen as one long list of small parts. A part has a key that stays the
//! same, so the screen keeps its place and draws only what is new.

use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
    sync::Arc,
};

use argentum_view::{
    code::CHANGES,
    compose::{Attached, Place, about},
    desk::{Desk, quotes},
    domain::{MessageId, RunId, attachments::AttachmentKind, undo::ActionUndo},
    markdown::{Block, blocks},
    panel::{only_lines, summary_parts, summed_up},
    say,
    turn::{Act, Key, Look, Outcome, Phase, Problem, Step, Turn, With, looked_line, took},
};
use serde::Serialize;
use uuid::Uuid;

use crate::words::{Piece, code_piece};

/// How something ended that did not simply work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ending {
    word: &'static str,
    failed: bool,
}

impl Ending {
    fn of(outcome: Outcome) -> Option<Self> {
        Some(Self {
            word: outcome.word()?,
            failed: outcome == Outcome::Failed,
        })
    }
}

/// A part of what a person sent: something quoted, or their own words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Part {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub quote: bool,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct File {
    /// What its picture and its content are asked for with.
    pub id: String,
    pub name: String,
    pub about: String,
    pub picture: bool,
    /// The small picture is there.
    pub seen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Button {
    pub act: &'static str,
    pub label: String,
}

pub fn act_name(act: Act) -> &'static str {
    match act {
        Act::TryAgain => "try-again",
        Act::ChooseModel => "choose-model",
        Act::Everywhere => "everywhere",
        Act::AddProvider => "add-provider",
        Act::NewChat => "new-chat",
        Act::Usage => "usage",
        Act::Record => "record",
    }
}

pub fn act_of(name: &str) -> Option<Act> {
    let all = [
        Act::TryAgain,
        Act::ChooseModel,
        Act::Everywhere,
        Act::AddProvider,
        Act::NewChat,
        Act::Usage,
        Act::Record,
    ];
    all.into_iter().find(|act| act_name(*act) == name)
}

/// The text of a problem and the button that helps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Trouble {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button: Option<Button>,
}

impl From<&Problem> for Trouble {
    fn from(problem: &Problem) -> Self {
        Self {
            text: problem.text.clone(),
            button: problem.act.map(|act| Button {
                act: act_name(act),
                label: act.label().to_owned(),
            }),
        }
    }
}

/// Something that was read or searched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    icon: &'static str,
    what: String,
    failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Item {
    /// Earlier messages are there and come when this is reached.
    Older,
    /// Earlier messages were summed up here.
    Mark {
        id: Uuid,
        line: String,
        open: bool,
        /// The model can read the messages again.
        undoes: bool,
        parts: Vec<(&'static str, Vec<String>)>,
    },
    /// Earlier messages are being summed up.
    Sums {
        line: &'static str,
    },
    /// This message is not read by the model.
    NotRead {
        line: &'static str,
        include: bool,
    },
    /// The app asked for this, for a goal.
    Goal {
        label: &'static str,
    },
    /// What a person sent.
    Own {
        text: String,
        /// The same in parts, where some of it is quoted.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        parts: Vec<Part>,
        files: Vec<File>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
        copies: bool,
        rewrites: bool,
        /// There is more to do with it.
        more: bool,
        /// What a button says that brings back what stood here before.
        #[serde(skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// The first line of what a run did.
    Work {
        title: String,
        state: &'static str,
        open: bool,
        /// What it did can be looked at.
        folds: bool,
        added: u32,
        removed: u32,
    },
    Thought {
        title: String,
        open: bool,
        text: String,
    },
    /// A paragraph, a table or a block of code of an answer.
    Piece {
        piece: Piece,
    },
    Looked {
        icon: &'static str,
        title: String,
        open: bool,
        all: Vec<Source>,
    },
    Ran {
        command: String,
        /// The last lines while it runs, and everything once it is open.
        output: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ending: Option<Ending>,
        time: String,
        open: bool,
        /// It is open and nothing was kept of what it wrote.
        nothing: bool,
    },
    Edited {
        path: String,
        added: u32,
        removed: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        ending: Option<Ending>,
        open: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        lines: Option<Piece>,
    },
    Helped {
        title: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ending: Option<Ending>,
        time: String,
        now: String,
        open: bool,
    },
    Told {
        text: String,
    },
    Used {
        icon: &'static str,
        name: String,
        detail: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        ending: Option<Ending>,
    },
    /// The files a run changed.
    Changed {
        title: String,
        added: u32,
        removed: u32,
        files: Vec<(String, u32, u32)>,
        /// It was recorded, so it can be looked at and put back.
        known: bool,
        can: bool,
    },
    /// One action beyond files that can be taken back.
    Undo {
        call: String,
        icon: &'static str,
        what: String,
        undone: bool,
        can: bool,
    },
    Problem {
        #[serde(flatten)]
        trouble: Trouble,
    },
    /// The buttons under an answer.
    Foot {
        /// There is an answer to copy.
        copies: bool,
        reads: bool,
        reading: bool,
        again: bool,
        goes_on: bool,
        model: String,
    },
    /// The chat this one goes on from.
    From {
        line: String,
    },
}

/// A part with its place.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Line {
    key: String,
    /// The run it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<RunId>,
    /// 1 inside the work of a run, 2 inside a helper.
    #[serde(skip_serializing_if = "is_zero")]
    depth: u8,
    /// The model does not read it, or it goes when the message is sent.
    #[serde(skip_serializing_if = "is_false")]
    faded: bool,
    #[serde(flatten)]
    item: Item,
}

fn is_zero(depth: &u8) -> bool {
    *depth == 0
}

fn is_false(faded: &bool) -> bool {
    !faded
}

/// A line as it was given to the screen.
#[derive(Clone, Debug)]
struct Given {
    key: String,
    json: Arc<str>,
}

/// From `at` on, `cut` lines go and these come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// Another chat or a new screen: what was there goes, and it starts at its end.
    pub fresh: bool,
    pub at: usize,
    pub cut: usize,
    pub put: Vec<Arc<str>>,
}

impl Patch {
    pub fn json(&self) -> String {
        let put = self.put.iter().map(AsRef::as_ref).collect::<Vec<&str>>();
        format!(
            r#"{{"fresh":{},"at":{},"cut":{},"put":[{}]}}"#,
            self.fresh,
            self.at,
            self.cut,
            put.join(",")
        )
    }
}

/// What the owner of the phone opened and closed, and what the screen has.
#[derive(Default)]
pub struct Chat {
    chat: Option<argentum_view::domain::SessionId>,
    given: Vec<Given>,
    /// The screen has nothing of it.
    lost: bool,
    /// The work of a run that was opened or closed by hand.
    folded: HashMap<RunId, bool>,
    /// Steps that are open.
    open: HashSet<String>,
    read: HashSet<Uuid>,
    /// Commands whose output was asked for.
    asked: HashSet<String>,
    texts: HashMap<String, (usize, Rc<Vec<Block>>)>,
    /// The pictures that are in the chat.
    files: Vec<Attached>,
    /// The answer that is read aloud.
    pub reading: Option<RunId>,
    pub speaks: bool,
    /// An answer does not tell how it was reached.
    pub short: bool,
}

struct Writer<'a> {
    chat: &'a mut Chat,
    run: RunId,
    faded: bool,
    out: Vec<Line>,
}

impl Writer<'_> {
    fn put(&mut self, key: String, depth: u8, item: Item) {
        self.out.push(Line {
            key,
            run: Some(self.run),
            depth,
            faded: self.faded,
            item,
        });
    }

    fn prose(&mut self, key: &str, depth: u8, text: &str) {
        let known = self
            .chat
            .texts
            .get(key)
            .filter(|(len, _)| *len == text.len())
            .map(|(_, blocks)| blocks.clone());
        let blocks = known.unwrap_or_else(|| {
            let read = Rc::new(blocks(text));
            self.chat
                .texts
                .insert(key.to_owned(), (text.len(), read.clone()));
            read
        });
        for (ix, block) in blocks.iter().enumerate() {
            let piece = Piece::from(block);
            self.put(format!("{key}/{ix}"), depth, Item::Piece { piece });
        }
    }

    fn step(&mut self, turn: &Turn, key: &str, step: &Step, depth: u8) {
        let open = self.chat.open.contains(key);
        match step {
            Step::Thought { text, seconds } => {
                // While it thinks, the thought itself shows. Then it folds into one line.
                let open = open || seconds.is_none();
                self.put(
                    key.to_owned(),
                    depth,
                    Item::Thought {
                        title: Step::thought_line(*seconds),
                        open,
                        text: if open { text.clone() } else { String::new() },
                    },
                );
            }
            Step::Said { text, .. } => {
                if !turn.is_report(text) {
                    self.prose(key, depth, turn.read(text));
                }
            }
            Step::Looked(all) => {
                let is_web = |look| matches!(look, Look::Web | Look::WebSearch);
                let icon = if all.iter().any(|one| is_web(one.look)) {
                    "globe"
                } else if all.iter().any(|one| one.look != Look::Search) {
                    "file"
                } else {
                    "search"
                };
                let sources = all.iter().filter(|_| open).map(|one| Source {
                    icon: match one.look {
                        Look::Read => "file",
                        Look::List => "folder",
                        Look::Search => "search",
                        Look::Web | Look::WebSearch => "globe",
                    },
                    what: one.what.clone(),
                    failed: one.outcome == Outcome::Failed,
                });
                let item = Item::Looked {
                    icon,
                    title: looked_line(all),
                    open,
                    all: sources.collect(),
                };
                self.put(key.to_owned(), depth, item);
            }
            Step::Ran {
                command,
                output,
                outcome,
                seconds,
            } => {
                let output = output.trim_end();
                let shown = if open {
                    output.to_owned()
                } else if *outcome == Outcome::Running {
                    // A command that works shows its last lines, so it is clear what it does.
                    let skip = output.lines().count().saturating_sub(3);
                    output.lines().skip(skip).collect::<Vec<_>>().join("\n")
                } else {
                    String::new()
                };
                let time = seconds.filter(|some| *some > 0 && *outcome == Outcome::Done);
                let item = Item::Ran {
                    command: command.clone(),
                    output: shown,
                    ending: Ending::of(*outcome),
                    time: time.map(took).unwrap_or_default(),
                    open,
                    nothing: open && output.is_empty() && self.chat.asked.contains(key),
                };
                self.put(key.to_owned(), depth, item);
            }
            Step::Edited {
                path,
                added,
                removed,
                diff,
                outcome,
                ..
            } => {
                let item = Item::Edited {
                    path: path.clone(),
                    added: *added,
                    removed: *removed,
                    ending: Ending::of(*outcome),
                    open,
                    lines: (open && !diff.is_empty())
                        .then(|| code_piece(CHANGES, &only_lines(diff))),
                };
                self.put(key.to_owned(), depth, item);
            }
            Step::Helped(helper) => self.helped(key, helper, open, depth),
            Step::Told(text) => {
                self.put(key.to_owned(), depth, Item::Told { text: text.clone() });
            }
            Step::Used {
                with,
                name,
                detail,
                outcome,
            } => {
                let words = |text: &String| {
                    if *with == With::Code {
                        say::of_step(text)
                    } else {
                        text.clone()
                    }
                };
                let item = Item::Used {
                    icon: match with {
                        With::Code => "code",
                        With::Apps => "pointer",
                        With::Other => "boxes",
                    },
                    name: words(name),
                    detail: words(detail),
                    ending: Ending::of(*outcome),
                };
                self.put(key.to_owned(), depth, item);
            }
        }
    }

    fn helped(&mut self, key: &str, helper: &Turn, open: bool, depth: u8) {
        let (outcome, seconds) = match helper.phase {
            Phase::Ended(outcome) => (outcome, helper.seconds),
            _ => (Outcome::Running, 0),
        };
        let steps = helper.steps();
        let now = steps
            .last()
            .filter(|_| outcome == Outcome::Running && !open)
            .map(|(_, step)| step.at_work());
        let time = Some(seconds).filter(|some| *some > 0 && outcome == Outcome::Done);
        let item = Item::Helped {
            title: helper.prompt.clone(),
            ending: Ending::of(outcome),
            time: time.map(took).unwrap_or_default(),
            now: now.unwrap_or_default(),
            open,
        };
        self.put(key.to_owned(), depth, item);
        if open {
            for (inner, step) in steps {
                self.step(helper, &format!("{key}.{}", inner.0), step, depth + 1);
            }
        }
    }

    fn turn(&mut self, desk: &Desk, ix: usize, turn: &Turn, more: (bool, bool)) {
        let run = self.run;
        let answer = turn.answer();
        if let Some(own) = turn.own {
            let label = own.label();
            self.put(format!("{run}:own"), 0, Item::Goal { label });
        } else {
            let before = desk
                .before()
                .filter(|before| before.ix == Some(ix) && desk.can_bring_back());
            let text = if turn.is_asked() {
                turn.prompt.clone()
            } else {
                String::new()
            };
            let parts = quotes(&text).into_iter();
            let parts: Vec<_> = parts.map(|(quote, text)| Part { quote, text }).collect();
            let item = Item::Own {
                text,
                parts: if parts.iter().any(|part| part.quote) {
                    parts
                } else {
                    Vec::new()
                },
                files: turn.files.iter().map(|one| file(desk, one)).collect(),
                skill: turn.skill.clone(),
                copies: turn.is_asked(),
                rewrites: desk.can_rewrite(ix),
                more: more.0 || more.1 || (desk.can_leave_out(ix) && !desk.is_left_out(ix)),
                before: before.map(|before| before.returns()),
            };
            self.put(format!("{run}:own"), 0, item);
        }
        let has_work = (0..turn.steps().len()).any(|number| Some(number) != answer);
        let smooth = turn.phase == Phase::Ended(Outcome::Done);
        let short = self.chat.short;
        if (has_work && !(short && smooth)) || turn.is_live() {
            let open = !short && self.chat.is_work_open(run, turn);
            let (added, removed) = turn.changed();
            let state = match turn.phase {
                Phase::Working => "works",
                Phase::Waiting => "waits",
                Phase::Ended(Outcome::Failed) => "failed",
                Phase::Ended(_) => "done",
            };
            let item = Item::Work {
                title: turn.title(),
                state,
                open,
                folds: !short,
                added,
                removed,
            };
            self.put(format!("{run}:work"), 0, item);
            if open {
                for (number, (key, step)) in turn.steps().iter().enumerate() {
                    if Some(number) != answer {
                        self.step(turn, &step_key(run, key), step, 1);
                    }
                }
            }
        }
        let text = answer.and_then(|number| match &turn.steps()[number] {
            (key, Step::Said { text, .. }) => Some((key, turn.read(text))),
            _ => None,
        });
        let text = text.filter(|(_, text)| !text.is_empty());
        if let Some((key, text)) = text {
            self.prose(&step_key(run, key), 0, text);
        }
        if !turn.is_live() {
            self.end(desk, ix, turn, text.map(|(_, text)| text));
        }
    }

    /// What stands under an answer.
    fn end(&mut self, desk: &Desk, ix: usize, turn: &Turn, text: Option<&str>) {
        let run = self.run;
        let files = turn.files_changed();
        let can = desk.can_put_back();
        if !files.is_empty() {
            let sum = |part: fn(&(&str, u32, u32)) -> u32| {
                files.iter().map(part).fold(0, u32::saturating_add)
            };
            let item = Item::Changed {
                title: count!(files.len(), "{n} file changed", "{n} files changed"),
                added: sum(|file| file.1),
                removed: sum(|file| file.2),
                known: turn.left.is_some(),
                can,
                files: files
                    .iter()
                    .map(|(path, added, removed)| ((*path).to_owned(), *added, *removed))
                    .collect(),
            };
            self.put(format!("{run}:changed"), 0, item);
        }
        for undo in &turn.undos {
            self.put(format!("{run}:undo:{}", undo.call_id), 0, undone(undo, can));
        }
        if let Some(problem) = &turn.problem {
            let trouble = Trouble::from(problem);
            self.put(format!("{run}:problem"), 0, Item::Problem { trouble });
        }
        let Some(entry) = desk.entries().get(ix) else {
            return;
        };
        if turn.is_asking() {
            return;
        }
        let last = ix + 1 == desk.entries().len();
        // The button beside the problem already does it.
        let helps = turn.problem.as_ref().and_then(|problem| problem.act) == Some(Act::TryAgain);
        let model = desk.short_name(&entry.profile, &entry.model, false);
        let item = Item::Foot {
            copies: text.is_some(),
            reads: self.chat.speaks && text.is_some(),
            reading: self.chat.reading == Some(run),
            again: last && !helps,
            goes_on: desk.can_continue(ix),
            model: turn.foot(&model),
        };
        self.put(format!("{run}:foot"), 0, item);
    }
}

fn step_key(run: RunId, key: &Key) -> String {
    format!("{run}:{}", key.0)
}

fn undone(undo: &ActionUndo, can: bool) -> Item {
    use argentum_view::domain::undo::ActionKind;
    Item::Undo {
        call: undo.call_id.to_string(),
        icon: match undo.kind {
            ActionKind::Staging
            | ActionKind::Commit
            | ActionKind::Branch
            | ActionKind::Worktree => "git-branch",
            ActionKind::Interface => "palette",
            ActionKind::Argentum => "settings",
        },
        what: say::of_step(&undo.what),
        undone: undo.undone,
        can,
    }
}

fn stored(message: MessageId, ordinal: u32) -> String {
    format!("stored:{message}:{ordinal}")
}

fn file(desk: &Desk, file: &Attached) -> File {
    let seen = desk.seen(file).flatten();
    File {
        id: Chat::file_id(file),
        name: file.meta.name.clone(),
        about: about(&file.meta),
        picture: file.meta.kind == AttachmentKind::Image,
        seen: seen.is_some_and(|seen| seen.small.is_some()),
    }
}

impl Chat {
    fn is_work_open(&self, run: RunId, turn: &Turn) -> bool {
        let by_hand = self.folded.get(&run).copied();
        by_hand.unwrap_or_else(|| turn.is_live())
    }

    /// Opens or closes the part with this key. What is not there yet is asked for.
    pub fn fold(&mut self, desk: &mut Desk, key: &str) {
        let Some((run, step)) = key.split_once(':') else {
            if let Ok(mark) = key.parse()
                && !self.read.remove(&mark)
            {
                self.read.insert(mark);
            }
            return;
        };
        let ix = desk
            .entries()
            .iter()
            .position(|entry| entry.run.to_string() == run);
        let Some((ix, turn)) = ix.and_then(|ix| Some((ix, desk.turn(ix)?))) else {
            return;
        };
        if step == "work" {
            let run = desk.entries()[ix].run;
            let open = self.is_work_open(run, &turn);
            self.folded.insert(run, !open);
            return;
        }
        if self.open.remove(key) {
            return;
        }
        self.open.insert(key.to_owned());
        match find(&turn, step) {
            Some((_, Step::Edited { diff, record, .. }))
                if diff.is_empty() && !record.is_empty() =>
            {
                desk.want_lines(record);
            }
            Some((
                call,
                Step::Ran {
                    output, outcome, ..
                },
            )) if output.is_empty()
                && !matches!(outcome, Outcome::Running | Outcome::Skipped)
                && self.asked.insert(key.to_owned()) =>
            {
                desk.want_output(&call.0);
            }
            _ => {}
        }
    }

    /// The name under which the bytes of a file are asked for.
    pub fn file_id(file: &Attached) -> String {
        match &file.place {
            Place::Stored(message, ordinal) => stored(*message, *ordinal),
            Place::Here(_) => format!("here:{}", file.meta.name),
        }
    }

    /// The small pictures of the files in the chat that were read.
    pub fn pictures(&self, desk: &Desk) -> Vec<(String, Arc<Vec<u8>>)> {
        let small = |file: &Attached| {
            let bytes = desk.seen(file)??.small.clone()?;
            Some((Self::file_id(file), bytes))
        };
        self.files.iter().filter_map(small).collect()
    }

    /// The text of an answer, as it was written.
    pub fn answer(desk: &Desk, ix: usize) -> Option<String> {
        let turn = desk.turn(ix)?;
        match &turn.steps()[turn.answer()?].1 {
            Step::Said { text, .. } => Some(turn.read(text).to_owned()),
            _ => None,
        }
    }

    fn write(&mut self, desk: &mut Desk) -> Vec<Line> {
        let count = desk.entries().len();
        let edited = desk.rewriting().map(|at| at.ix);
        let marks = desk.marks();
        let marks: Vec<_> = marks
            .into_iter()
            .map(|(row, mark)| {
                let open = self.read.contains(&mark.id);
                let item = Item::Mark {
                    id: mark.id,
                    line: summed_up(mark),
                    open,
                    undoes: desk.can_take_back(mark.id),
                    parts: summary_parts(mark),
                };
                (row, mark.id.to_string(), item)
            })
            .collect();
        let from = desk.continues().map(|(from, ix)| (ix, from.title.clone()));
        let line = |key: String, item| Line {
            key,
            run: None,
            depth: 0,
            faded: false,
            item,
        };
        let mut all = Vec::new();
        if desk.has_older() {
            all.push(line("older".into(), Item::Older));
        }
        let mut pictures = Vec::new();
        let sums = desk.sums_at();
        for ix in 0..count {
            let here = marks.iter().filter(|(row, ..)| *row == ix);
            all.extend(here.map(|(_, key, item)| line(key.clone(), item.clone())));
            let Some(turn) = desk.turn(ix) else {
                continue;
            };
            pictures.extend(
                turn.files
                    .iter()
                    .filter(|file| file.meta.kind == AttachmentKind::Image)
                    .cloned(),
            );
            let run = desk.entries()[ix].run;
            let left_out = desk.is_left_out(ix);
            if left_out {
                all.push(line(
                    format!("{run}:left-out"),
                    Item::NotRead {
                        line: tr!("The model does not read this"),
                        include: desk.can_leave_out(ix),
                    },
                ));
                if let Some(last) = all.last_mut() {
                    last.run = Some(run);
                }
            }
            let mut writer = Writer {
                chat: self,
                run,
                faded: left_out || edited.is_some_and(|edited| ix > edited),
                out: Vec::new(),
            };
            let more = sums.get(ix).copied().unwrap_or_default();
            writer.turn(desk, ix, &turn, more);
            all.append(&mut writer.out);
            if let Some((_, title)) = from.as_ref().filter(|(at, _)| *at == ix) {
                let words = tr!("Continued from {name}", name = title);
                all.push(line("from".into(), Item::From { line: words }));
            }
        }
        let after = marks.iter().filter(|(row, ..)| *row >= count);
        all.extend(after.map(|(_, key, item)| line(key.clone(), item.clone())));
        if desk.is_summing() {
            let words = tr!("Summarizing earlier messages");
            all.push(line("sums".into(), Item::Sums { line: words }));
        }
        for file in &pictures {
            desk.want_file(file);
        }
        self.files = pictures;
        all
    }

    /// What the screen has to change to show the chat as it is.
    pub fn draw(&mut self, desk: &mut Desk) -> Option<Patch> {
        let another = self.chat != desk.open();
        let fresh = another || std::mem::take(&mut self.lost);
        if another {
            self.chat = desk.open();
            self.folded.clear();
            self.open.clear();
            self.read.clear();
            self.asked.clear();
            self.texts.clear();
        }
        let now: Vec<Given> = self
            .write(desk)
            .into_iter()
            .map(|line| Given {
                json: serde_json::to_string(&line).unwrap_or_default().into(),
                key: line.key,
            })
            .collect();
        let same = |(one, other): &(&Given, &Given)| one.key == other.key && one.json == other.json;
        let at = if fresh {
            0
        } else {
            self.given.iter().zip(&now).take_while(same).count()
        };
        let (old, new) = (&self.given[at..], &now[at..]);
        let tail = if fresh {
            0
        } else {
            old.iter()
                .rev()
                .zip(new.iter().rev())
                .take_while(same)
                .count()
        };
        let patch = Patch {
            fresh,
            at,
            // A screen that starts over has nothing to cut.
            cut: if fresh { 0 } else { old.len() - tail },
            put: new[..new.len() - tail]
                .iter()
                .map(|line| line.json.clone())
                .collect(),
        };
        self.given = now;
        (fresh || patch.cut > 0 || !patch.put.is_empty()).then_some(patch)
    }

    /// The screen lost what it had, so it gets everything.
    pub fn forget(&mut self) {
        self.lost = true;
    }
}

/// The step with this key, here or in a helper.
fn find<'a>(turn: &'a Turn, path: &str) -> Option<&'a (Key, Step)> {
    if let Some(found) = turn.steps().iter().find(|(key, _)| key.0 == path) {
        return Some(found);
    }
    turn.steps().iter().find_map(|(key, step)| {
        let inner = path.strip_prefix(key.0.as_str())?.strip_prefix('.')?;
        match step {
            Step::Helped(helper) => find(helper, inner),
            _ => None,
        }
    })
}
