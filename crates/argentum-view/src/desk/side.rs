// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The panel beside the chat: what it has loaded, and what is asked for when it opens.
//!
//! It asks for nothing while it is closed. While a run works, a new state is asked for
//! when the one before has come, so a busy run cannot pile up requests.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    sync::Arc,
};

use argentum_domain::{
    session_work::{CompactionMark, PutBack, SessionWork},
    summary_ask::{SummaryAsk, SummaryPart},
    AppCommand, AppEvent, ChangeRecoveryEntry, ChangeRecoveryState, ConversationSnapshot,
    FileChangeId, GitFileStatus, GitViewState, RunId, SessionId, SessionModelUsage, WorkspaceEntry,
};
use uuid::Uuid;

use super::{trouble, Desk, Order, Problem};
use crate::{
    jobs::{Job, Report},
    panel::{changed, Changed, Filled, Tab},
};

/// What a summary of these messages is called where it is asked for.
pub fn sum_title(part: SummaryPart) -> &'static str {
    match part {
        SummaryPart::Older => tr!("Summarize older messages"),
        SummaryPart::Before(_) => tr!("Summarize up to here"),
        SummaryPart::From(_) => tr!("Summarize from here on"),
    }
}

/// What it does, with the number of messages where that is known.
pub fn sum_says(count: Option<usize>) -> String {
    match count {
        None => tr!(
            "The model reads one summary in place of the older messages. The chat keeps them all."
        )
        .to_owned(),
        Some(count) => count!(
            count,
            "The model reads a summary in place of {n} message. The chat keeps it.",
            "The model reads one summary in place of {n} messages. The chat keeps them all."
        ),
    }
}

/// The entries of a folder, folders first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub entries: Vec<WorkspaceEntry>,
    /// There are more than fit here.
    pub more: bool,
}

/// A file of the project that is looked at. Without a text it is on its way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub path: String,
    pub text: Option<Result<Arc<str>, String>>,
}

/// A line of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Leaf {
    pub depth: usize,
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub open: bool,
    /// This chat or Git changed it.
    pub changed: bool,
    /// Says that a folder holds more than fits, instead of a file.
    pub more: bool,
}

/// A file that can be put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    pub path: String,
    pub what: PutBack,
    /// It was made here, so going back removes it.
    pub removes: bool,
    /// Later changes to the same file go back with it.
    pub later: bool,
}

impl From<&ChangeRecoveryEntry> for Earlier {
    fn from(one: &ChangeRecoveryEntry) -> Self {
        Self {
            path: one.relative_path.clone(),
            what: PutBack::Interrupted(one.operation_id),
            removes: one.pre_image_digest.is_none(),
            later: false,
        }
    }
}

/// What came of putting files back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Returned {
    /// What would undo it.
    pub done: Vec<Earlier>,
    /// The files that stayed as they are, and why.
    pub left: Vec<(String, String)>,
}

impl Returned {
    /// Which files stayed as they are.
    fn stayed(&self) -> Option<Problem> {
        let text = match self.left.as_slice() {
            [] => return None,
            [(path, why)] => tr!("{path}: {why}", path, why),
            more => {
                let names: Vec<_> = more.iter().map(|(path, _)| path.as_str()).collect();
                count!(
                    more.len(),
                    "{n} file stayed as it is: {names}",
                    "{n} files stayed as they are: {names}",
                    names = names.join(", ")
                )
            }
        };
        Some(Problem {
            text,
            ..Problem::default()
        })
    }
}

/// Putting files back, from the question to the end of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    Asks(Vec<Earlier>),
    Working(Vec<Earlier>),
}

/// The names of files that have some letters in them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The chat whose folder was searched.
    pub chat: Option<SessionId>,
    pub text: String,
    pub files: Vec<String>,
    pub more: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Asked {
    #[default]
    No,
    /// It is on its way.
    Yes,
    /// Something changed since it was asked for.
    Again,
}

impl Asked {
    /// Whether to ask now.
    fn want(&mut self) -> bool {
        let ask = *self == Self::No;
        *self = if ask { Self::Yes } else { Self::Again };
        ask
    }

    /// Whether to ask once more, now that the answer is here.
    fn came(&mut self) -> bool {
        std::mem::take(self) == Self::Again
    }
}

#[derive(Default)]
pub struct Side {
    open: bool,
    tab: Tab,
    // Of the open chat
    work: Option<Result<SessionWork, Problem>>,
    asked_work: Asked,
    /// The run that is looked at. Nothing means the newest.
    run: Option<RunId>,
    context: Option<Result<Filled, Problem>>,
    asked_context: Asked,
    used: Vec<SessionModelUsage>,
    /// Something outside the panel shows what the chat used.
    follows: bool,
    /// Differences by the first and the last change of a file.
    lines: HashMap<(FileChangeId, FileChangeId), Result<String, String>>,
    pub(super) marks: Vec<CompactionMark>,
    /// The chats whose older messages are being summed up.
    summing: BTreeMap<SessionId, bool>,
    // Of the project
    unfolded: BTreeSet<String>,
    folders: HashMap<String, Folder>,
    file: Option<Preview>,
    sought: String,
    found: Option<Found>,
    git_lines: HashMap<String, Result<String, String>>,
    cut_off: Vec<ChangeRecoveryEntry>,
    back: Option<Back>,
    returned: Option<Returned>,
}

impl Side {
    /// What belongs to the chat goes with it.
    pub(super) fn leave_chat(&mut self) {
        self.work = None;
        self.run = None;
        self.context = None;
        self.used.clear();
        self.lines.clear();
        self.marks.clear();
        // An answer for the chat before is not one for this.
        (self.asked_work, self.asked_context) = Default::default();
        if matches!(self.back, Some(Back::Asks(_))) {
            self.back = None;
        }
    }

    pub(super) fn leave_project(&mut self) {
        *self = Self {
            open: self.open,
            tab: self.tab,
            follows: self.follows,
            ..Self::default()
        };
    }

    /// What the next request holds, as it was estimated.
    pub(super) fn context(&self) -> Option<&Result<Filled, Problem>> {
        self.context.as_ref()
    }

    /// Files go back together with the chat.
    pub(super) fn set_back(&mut self, back: Option<Back>) {
        self.back = back;
    }

    /// The tab that is open.
    pub fn tab(&self) -> Option<Tab> {
        self.open.then_some(self.tab)
    }

    /// Nothing while it is on its way.
    pub fn work(&self) -> Option<&Result<SessionWork, Problem>> {
        self.work.as_ref()
    }

    pub fn run(&self) -> Option<RunId> {
        self.run
    }

    pub fn used(&self) -> &[SessionModelUsage] {
        &self.used
    }

    /// The difference a file went through, or why there is none.
    pub fn lines(&self, file: &Changed) -> Option<&Result<String, String>> {
        self.lines.get(&(file.first, file.last))
    }

    pub fn git_lines(&self, path: &str) -> Option<&Result<String, String>> {
        self.git_lines.get(path)
    }

    pub fn folder(&self, path: &str) -> Option<&Folder> {
        self.folders.get(path)
    }

    pub fn is_unfolded(&self, path: &str) -> bool {
        self.unfolded.contains(path)
    }

    pub fn file(&self) -> Option<&Preview> {
        self.file.as_ref()
    }

    /// The answer for these letters. An older one stays until the new one comes.
    pub fn found(&self) -> Option<&Found> {
        self.found.as_ref().filter(|_| !self.sought.is_empty())
    }

    /// Writes that were cut off, and that nobody but the owner can decide about.
    pub fn cut_off(&self) -> &[ChangeRecoveryEntry] {
        &self.cut_off
    }

    pub fn back(&self) -> Option<&Back> {
        self.back.as_ref()
    }

    pub fn is_summing(&self, chat: SessionId) -> bool {
        self.summing.contains_key(&chat)
    }
}

/// A title as the name of a file.
pub(super) fn file_name(title: &str) -> String {
    let plain = title.chars().map(|letter| match letter {
        _ if letter.is_alphanumeric() => letter,
        '-' | '_' | ',' => letter,
        _ => ' ',
    });
    let plain = plain.take(60).collect::<String>();
    let words = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    // The word in front keeps names apart that Windows has other uses for.
    format!("Argentum {words}").trim_end().to_owned() + ".json"
}

impl Desk {
    pub fn side(&self) -> &Side {
        &self.side
    }

    /// Opens the panel at a tab, or closes it.
    pub fn show_side(&mut self, tab: Option<Tab>) {
        self.side.open = tab.is_some();
        if let Some(tab) = tab {
            self.side.tab = tab;
            self.want_side();
        }
        self.dirty.head = true;
    }

    /// The tab that was open last.
    pub fn last_tab(&self) -> Tab {
        self.side.tab
    }

    /// Keeps what the chat used at hand, for places outside the panel.
    pub fn follow_use(&mut self, on: bool) {
        if std::mem::replace(&mut self.side.follows, on) != on && on {
            self.want_context();
        }
    }

    fn shows_context(&self) -> bool {
        self.side.follows || (self.side.open && self.side.tab == Tab::Context)
    }

    fn want_context(&mut self) {
        let Some(chat) = self.open.filter(|_| self.ready) else {
            return;
        };
        if self.side.asked_context.want() {
            self.out.push(Order::Job(Job::LoadContext { chat }));
        }
    }

    /// Asks for what the open tab shows.
    pub(super) fn want_side(&mut self) {
        if self.shows_context() {
            self.want_context();
        }
        if !self.side.open || !self.ready {
            return;
        }
        match self.side.tab {
            Tab::Work | Tab::Context => self.want_work(),
            Tab::Changes => {
                self.look(AppCommand::RefreshGitStatus);
                self.out.push(Order::App(AppCommand::LoadChangeRecovery));
            }
            Tab::Files => {
                let mut folders: Vec<_> = self.side.unfolded.iter().cloned().collect();
                folders.insert(0, String::new());
                for path in folders {
                    self.want_folder(path);
                }
            }
            Tab::Reader | Tab::Widgets => {}
        }
    }

    fn want_work(&mut self) {
        if let Some(chat) = self.open {
            if self.side.asked_work.want() {
                self.out.push(Order::Job(Job::LoadWork { chat }));
            }
        }
    }

    fn want_folder(&mut self, path: String) {
        self.look(AppCommand::ListWorkspaceDirectory { path });
    }

    /// Something happened in this chat that the panel may show.
    pub(super) fn moved(&mut self, chat: Option<SessionId>) {
        if chat.is_none() || chat != self.open {
            return;
        }
        if self.shows_context() {
            self.want_context();
        }
        // Changes arrive on their own.
        if self.side.open && matches!(self.side.tab, Tab::Work | Tab::Context) {
            self.want_work();
        }
    }

    /// Another run of the chat.
    pub fn look_at_run(&mut self, run: Option<RunId>) {
        self.side.run = run;
        self.dirty.head = true;
    }

    // Changes

    /// The files this chat changed, as they stand against what they were.
    pub fn changed_files(&self) -> Vec<Changed> {
        changed(&self.changes)
    }

    /// The files one run changed.
    pub fn changed_by(&self, run: RunId) -> Vec<Changed> {
        changed(self.changes.iter().filter(|change| change.run_id == run))
    }

    /// Files that are changed against the last commit, or why that is not known.
    pub fn git_files(&self) -> Result<&[GitFileStatus], Option<String>> {
        match &self.git {
            Some(git) if git.state == GitViewState::Ready => Ok(&git.files),
            Some(git) if git.state == GitViewState::NotRepository => Err(None),
            Some(git) => Err(Some(trouble::plain(&git.message))),
            None => Err(None),
        }
    }

    pub fn want_changed(&mut self, file: &Changed) {
        let key = (file.first, file.last);
        if !self.side.lines.contains_key(&key) {
            self.out.push(Order::Job(Job::LoadChange {
                first: file.first,
                last: file.last,
            }));
        }
    }

    pub fn want_git(&mut self, path: &str) {
        let path = path.to_owned();
        self.look(AppCommand::LoadGitFileDiff { path });
    }

    /// Whether files can be put back now. The runtime takes nothing back under a run.
    pub fn can_put_back(&self) -> bool {
        !self.is_working() && self.asks.is_empty() && self.side.back.is_none()
    }

    /// What puts a changed file back to how it was before these changes.
    pub fn earlier(&self, file: &Changed) -> Earlier {
        let last = self
            .changes
            .iter()
            .rfind(|change| change.relative_path == file.path);
        Earlier {
            path: file.path.clone(),
            what: PutBack::Change(file.first),
            removes: file.kind == argentum_domain::FileChangeKind::Added,
            later: last.is_some_and(|last| last.id != file.last),
        }
    }

    /// Puts files back. One file that only gets its old text back needs no question,
    /// because the click named it. For anything more the owner sees the list first.
    pub fn put_back(&mut self, files: Vec<Earlier>) {
        if files.is_empty() || !self.can_put_back() {
            return;
        }
        let plain = |file: &Earlier| {
            !file.removes && !file.later && matches!(file.what, PutBack::Change(_))
        };
        self.side.back = Some(Back::Asks(files.clone()));
        if files.len() == 1 && plain(&files[0]) {
            self.answer_back(true);
        }
        self.dirty.head = true;
    }

    /// The owner's answer about exactly the files that were shown.
    pub fn answer_back(&mut self, yes: bool) {
        let Some(Back::Asks(files)) = &self.side.back else {
            return;
        };
        let files = files.clone();
        self.side.back = yes.then(|| Back::Working(files.clone()));
        if yes {
            self.out.push(Order::Job(Job::PutBack { files }));
        }
        self.dirty.head = true;
    }

    /// Undoes what [`Returned`] says was put back.
    pub fn undo_back(&mut self, files: Vec<Earlier>) {
        if !files.is_empty() && self.can_put_back() {
            self.side.back = Some(Back::Asks(files));
            self.answer_back(true);
        }
    }

    /// What came of it, once.
    pub fn take_returned(&mut self) -> Option<Returned> {
        self.side.returned.take()
    }

    /// Whether a request for permission is only the runtime's record of what the owner
    /// confirmed here a moment ago.
    pub(super) fn is_own_restore(&self, tool: &str, path: &str) -> bool {
        matches!(tool, "restore_file" | "recovery_restore")
            && matches!(&self.side.back, Some(Back::Working(files))
                if files.iter().any(|file| file.path == path))
    }

    /// Looks again at a write that was cut off.
    pub fn check_cut_off(&mut self, operation_id: argentum_domain::ChangeOperationId) {
        self.out
            .push(Order::App(AppCommand::RetryChangeRecovery { operation_id }));
    }

    // Files

    pub fn unfold(&mut self, path: &str, open: bool) {
        if open {
            self.side.unfolded.insert(path.to_owned());
            self.want_folder(path.to_owned());
        } else {
            self.side.unfolded.remove(path);
        }
        self.dirty.head = true;
    }

    /// Looks into a file of the project, or stops looking.
    pub fn look_into(&mut self, path: Option<&str>) {
        self.side.file = path.map(|path| Preview {
            path: path.to_owned(),
            text: None,
        });
        if let Some(path) = path {
            let path = path.to_owned();
            self.look(AppCommand::PreviewWorkspaceFile { path });
        }
        self.dirty.head = true;
    }

    /// The folders that are open, with what is in them.
    pub fn leaves(&self) -> Vec<Leaf> {
        let mut changed: HashSet<String> = self
            .changed_files()
            .into_iter()
            .map(|file| file.path)
            .collect();
        if let Ok(files) = self.git_files() {
            changed.extend(files.iter().map(|file| file.path.clone()));
        }
        let mut leaves = Vec::new();
        self.grow("", 0, &changed, &mut leaves);
        leaves
    }

    fn grow(&self, folder: &str, depth: usize, changed: &HashSet<String>, out: &mut Vec<Leaf>) {
        let side = self.side();
        let Some(here) = side.folder(folder) else {
            return;
        };
        for entry in &here.entries {
            let WorkspaceEntry {
                path,
                name,
                directory,
                ..
            } = entry;
            let open = *directory && side.is_unfolded(path);

            out.push(Leaf {
                depth,
                path: path.clone(),
                name: name.clone(),
                folder: *directory,
                open,
                changed: changed.contains(path),
                more: false,
            });
            if open {
                self.grow(path, depth + 1, changed, out);
            }
        }
        if here.more {
            out.push(Leaf {
                depth,
                path: folder.to_owned(),
                name: tr!("More files are not shown").to_owned(),
                folder: false,
                open: false,
                changed: false,
                more: true,
            });
        }
    }

    pub fn find_files(&mut self, text: &str) {
        let text = text.trim();
        if text == self.side.sought {
            return;
        }
        text.clone_into(&mut self.side.sought);
        if text.is_empty() {
            self.side.found = None;
        } else {
            let (chat, text) = (self.open, text.to_owned());
            self.out.push(Order::Job(Job::FindFiles { chat, text }));
        }
        self.dirty.head = true;
    }

    // Context

    /// Whether messages of the open chat can be summed up now.
    pub fn can_sum_up(&self) -> bool {
        self.ready && !self.is_home() && !self.is_busy() && !self.is_summing()
    }

    /// Which messages the model reads word for word, and not through a summary.
    fn read_themselves(&self) -> Vec<bool> {
        let at = |run| self.entries.iter().position(|entry| entry.run == run);
        let taken: Vec<_> = self
            .side
            .marks
            .iter()
            .filter_map(|mark| {
                let last = at(mark.until?)?;
                let first = mark.part.and_then(|part| at(part.first)).unwrap_or(0);
                Some(first..=last)
            })
            .collect();
        let entries = self.entries.iter().enumerate();
        entries
            .map(|(ix, entry)| {
                entry.message.is_some()
                    && !entry.lost
                    && !self.is_left_out(ix)
                    && !taken.iter().any(|part| part.contains(&ix))
            })
            .collect()
    }

    /// For each message whether all before it can become one summary, and whether it can
    /// with all after it.
    pub fn sums_at(&self) -> Vec<(bool, bool)> {
        let can = self.can_sum_up() && self.is_still();
        let mut before = false;
        let read = self.read_themselves().into_iter().enumerate();
        read.map(|(ix, read)| {
            let here = can && read && self.is_own(ix);
            let both = (here && before, here);
            before |= read;
            both
        })
        .collect()
    }

    /// Whether these messages can become one summary now.
    pub fn can_sum(&self, part: SummaryPart) -> bool {
        let at = |run| {
            let ix = self.entries.iter().position(|entry| entry.run == run)?;
            self.sums_at().get(ix).copied()
        };
        match part {
            SummaryPart::Older => self.can_sum_up(),
            SummaryPart::Before(run) => at(run).is_some_and(|(before, _)| before),
            SummaryPart::From(run) => at(run).is_some_and(|(_, from)| from),
        }
    }

    /// How many messages one summary would stand for. The usual one leaves it to the core.
    pub fn sums(&self, asked: SummaryPart) -> Option<usize> {
        let (SummaryPart::Before(run) | SummaryPart::From(run)) = asked else {
            return None;
        };
        let ix = self.entries.iter().position(|entry| entry.run == run)?;
        let read = self.read_themselves();
        let part = match asked {
            SummaryPart::Before(_) => &read[..ix],
            _ => &read[ix..],
        };
        let more = self.has_older && matches!(asked, SummaryPart::Before(_));
        // Some of them may stand before the ones that are loaded.
        (!more).then(|| part.iter().filter(|read| **read).count())
    }

    /// Sums up messages of the open chat now. The note says what to keep in more detail.
    pub fn sum_up(&mut self, part: SummaryPart, note: &str) {
        let Some(chat) = self.open.filter(|_| self.can_sum(part)) else {
            return;
        };
        let ask = SummaryAsk::new(note, part);
        self.side.summing.insert(chat, true);
        self.out.push(Order::Job(Job::SumUp { chat, ask }));
        self.dirty.head = true;
    }

    /// Whether the model can read the messages of this summary again.
    pub fn can_take_back(&self, mark: Uuid) -> bool {
        let mut marks = self.side.marks.iter();
        self.is_still() && marks.any(|known| known.id == mark && known.in_use)
    }

    /// Lets the model read the messages of a summary again.
    pub fn take_back(&mut self, mark: Uuid) {
        let Some(session_id) = self.open.filter(|_| self.can_take_back(mark)) else {
            return;
        };
        self.side.marks.retain(|known| known.id != mark);
        self.dirty.all = true;
        self.holds_other(session_id);
        self.out.push(Order::App(AppCommand::TakeBackSummary {
            session_id,
            summary_id: mark,
        }));
    }

    pub fn is_summing(&self) -> bool {
        self.open.is_some_and(|chat| self.side.is_summing(chat))
    }

    /// The marks with the runs they stand before. The number of runs means after the
    /// last one.
    pub fn marks(&self) -> Vec<(usize, &CompactionMark)> {
        let marks = self.side.marks.iter();
        marks
            .filter_map(|mark| Some((self.place_of(mark)?, mark)))
            .collect()
    }

    fn place_of(&self, mark: &CompactionMark) -> Option<usize> {
        match mark.run_id.or(mark.before) {
            Some(run) => self.entries.iter().position(|entry| entry.run == run),
            None => {
                let made = super::ms(mark.created_at);
                let next = self.entries.iter().position(|entry| entry.asked > made);
                Some(next.unwrap_or(self.entries.len()))
            }
        }
    }

    /// What fills the context. The whole is the number that the ring beside the message
    /// box shows, so both always say the same.
    pub fn filled(&self) -> Option<Result<Filled, &Problem>> {
        let filled = self.side.context.as_ref()?.as_ref();
        Some(filled.map(|filled| match self.meter() {
            Some((used, window)) => filled.clone().measured(used, window),
            None => filled.clone(),
        }))
    }

    /// The marks of the newest messages, as they are stored now. What was taken back is
    /// not among them any more.
    pub(super) fn marks_stored(&mut self, snapshot: &ConversationSnapshot) {
        let first = snapshot.messages.first().filter(|_| snapshot.has_older);
        let known = self.side.marks.len();
        self.side.marks.retain(|mark| {
            // Those of older pages are read with them.
            let older = first.is_some_and(|first| {
                mark.created_at.unix_timestamp() < first.created_at.unix_timestamp()
            });
            older || snapshot.compactions.iter().any(|one| one.id == mark.id)
        });
        self.dirty.all |= self.side.marks.len() != known;
        self.add_marks(&snapshot.compactions);
    }

    pub(super) fn add_marks(&mut self, marks: &[CompactionMark]) {
        for mark in marks {
            let mut known = self.side.marks.iter_mut();
            if let Some(known) = known.find(|known| known.id == mark.id) {
                known.clone_from(mark);
                self.dirty.head = true;
                continue;
            }
            self.side.marks.push(mark.clone());
            if let Some(ix) = self.place_of(mark) {
                // One after the last run is drawn with it.
                let last = self.entries.len().checked_sub(1);
                self.dirty.changed.extend(last.map(|last| ix.min(last)));
            }
        }
        self.side.marks.sort_by_key(|mark| mark.created_at);
    }

    // What comes back

    pub(super) fn side_report(&mut self, report: &Report) {
        match report {
            Report::Work { chat, work } if self.open == Some(*chat) => {
                self.side.work = Some(
                    work.as_ref()
                        .map(|work| (**work).clone())
                        .map_err(|why| trouble::problem(why)),
                );
                if self.side.asked_work.came() {
                    self.want_work();
                }
            }
            Report::Context { chat, filled, used } if self.open == Some(*chat) => {
                self.side.context = Some(filled.clone().map_err(|why| trouble::problem(&why)));
                self.side.used.clone_from(used);
                self.dirty.head = true;
                if self.side.asked_context.came() && self.shows_context() {
                    self.want_context();
                }
            }
            Report::Change { first, last, lines } => {
                self.side.lines.insert((*first, *last), lines.clone());
            }
            Report::FoundFiles(found)
                if found.text == self.side.sought && self.is_same_folder(found.chat) =>
            {
                self.side.found = Some(found.clone());
            }
            Report::Returned(returned) => {
                self.side.back = None;
                self.side.returned = Some(returned.clone());
                self.notice = returned.stayed();
                self.look(AppCommand::RefreshGitStatus);
                self.out.push(Order::App(AppCommand::LoadChangeRecovery));
            }
            Report::WentBack { chat, files } => {
                self.notice = files.stayed().or(self.notice.take());
                self.files_went(*chat, &files.done);
            }
            Report::SummedUp { chat, why } => {
                self.side.summing.remove(chat);
                if let Some(why) = why {
                    self.notice = Some(Problem {
                        text: why.clone(),
                        ..Problem::default()
                    });
                }
                self.moved(Some(*chat));
            }
            _ => return,
        }
        self.dirty.head = true;
    }

    pub(super) fn side_event(&mut self, event: &AppEvent) {
        match event {
            AppEvent::SessionCompacted(mark) => {
                let meter = self.meters.get_mut(&mark.session_id);
                if let (Some(meter), Some(after)) = (meter, mark.after_tokens) {
                    meter.total_tokens = after;
                }
                if !self
                    .side
                    .summing
                    .get(&mark.session_id)
                    .copied()
                    .unwrap_or(false)
                {
                    self.side.summing.remove(&mark.session_id);
                }
                if self.open == Some(mark.session_id) {
                    self.add_marks(std::slice::from_ref(mark));
                    self.moved(self.open);
                    // Which older ones the model still reads is known where they are stored.
                    self.read_again();
                }
            }
            AppEvent::ContextCompactionProgress {
                session_id, phase, ..
            } => {
                let own = self.side.summing.get(session_id).copied() == Some(true);
                if phase == "model_work_started_usage_may_be_consumed" {
                    self.side.summing.entry(*session_id).or_insert(false);
                } else if matches!(
                    phase.as_str(),
                    "settled" | "failed_prior_checkpoint_preserved"
                ) && !own
                {
                    self.side.summing.remove(session_id);
                }
            }
            AppEvent::ChangeRecoverySnapshotLoaded(snapshot) => {
                self.side.cut_off = snapshot
                    .operations
                    .iter()
                    .filter(|one| one.state == ChangeRecoveryState::Conflicted)
                    .cloned()
                    .collect();
            }
            _ => return,
        }
        self.dirty.head = true;
    }

    /// Asks for files or the state of Git, where the open chat works.
    pub fn look(&mut self, what: AppCommand) {
        let chat = self.open;
        self.out.push(Order::Look { chat, what });
    }

    /// What was looked at. An answer from the folder of another chat came too late.
    pub(super) fn seen_there(
        &mut self,
        chat: Option<SessionId>,
        seen: Result<Box<AppEvent>, (Box<AppCommand>, String)>,
    ) {
        if !self.is_same_folder(chat) {
            return;
        }
        match seen.map(|seen| *seen) {
            Ok(AppEvent::GitStatusLoaded(status)) => self.git = Some(status),
            Ok(AppEvent::WorkspaceDirectoryLoaded {
                path,
                entries,
                truncated,
            }) => {
                let folder = Folder {
                    entries,
                    more: truncated,
                };
                self.side.folders.insert(path, folder);
            }
            Ok(AppEvent::WorkspaceFilePreviewLoaded { path, text, reason }) => {
                let file = self.side.file.as_mut().filter(|file| file.path == path);
                if let Some(file) = file {
                    file.text = Some(match text {
                        Some(text) => Ok(text.as_str().into()),
                        None => Err(trouble::plain(&reason)),
                    });
                }
            }
            Ok(AppEvent::GitDiffLoaded(diff)) => {
                let lines = match diff.state {
                    GitViewState::Ready => Ok(diff.diff),
                    _ => Err(trouble::plain(&diff.message)),
                };
                self.side.git_lines.insert(diff.path, lines);
            }
            Ok(_) => return,
            Err((order, why)) => {
                self.side_failed(&order, &why);
            }
        }
        self.dirty.head = true;
    }

    /// The chat works in another folder now, so nothing that was read there holds.
    pub(super) fn leave_folder(&mut self) {
        self.git = None;
        self.side.folders.clear();
        self.side.git_lines.clear();
        self.side.found = None;
        self.dirty.folder = true;
        self.dirty.head = true;
        if !self.ready {
            return;
        }
        self.look(AppCommand::RefreshGitStatus);
        if !self.side.sought.is_empty() {
            let (chat, text) = (self.open, self.side.sought.clone());
            self.out.push(Order::Job(Job::FindFiles { chat, text }));
        }
        if let Some(file) = &mut self.side.file {
            file.text = None;
            let path = file.path.clone();
            self.look(AppCommand::PreviewWorkspaceFile { path });
        }
    }

    /// Whether the panel says itself why an order of it failed.
    pub(super) fn side_failed(&mut self, order: &AppCommand, error: &str) -> bool {
        match order {
            AppCommand::PreviewWorkspaceFile { path } => {
                if let Some(file) = self.side.file.as_mut().filter(|file| file.path == *path) {
                    file.text = Some(Err(trouble::problem(error).text));
                }
            }
            AppCommand::ListWorkspaceDirectory { path } => {
                // A folder that is gone has nothing in it.
                self.side.folders.remove(path);
                self.side.unfolded.remove(path);
            }
            AppCommand::LoadGitFileDiff { path } => {
                let why = trouble::problem(error).text;
                self.side.git_lines.insert(path.clone(), Err(why));
            }
            AppCommand::BrowserNavigate { url } => self.page_not_taken(url, error),
            AppCommand::LoadChangeRecovery | AppCommand::RefreshGitStatus => {}
            _ => return false,
        }
        self.dirty.head = true;
        true
    }
}

#[cfg(test)]
pub(super) mod tests;
