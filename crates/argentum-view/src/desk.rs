// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The state behind the window: projects, chats, runs, questions and models.
//!
//! It takes what the runtime reports and gives what a surface shows. What a person
//! does becomes an [`Order`], which the surface hands to the runtime. Nothing here
//! talks to the runtime, so tests can play both sides.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
};

use argentum_domain::{
    attachments::AttachmentKind,
    claude::claude_always_thinks,
    context_budget::ModelBudget,
    known_thinking_levels, model_display_name,
    model_inputs::ModelInput,
    model_names::{model_maker, provider_mark, short_model_name_among, Maker},
    questions, AppCommand, AppEvent, ConversationMessageStatus, ConversationRole,
    ConversationSnapshot, FileChangeOrigin, FileChangeRecord, GitStatusSnapshot, GitViewState,
    GoalId, MessageId, ModelUsage, PlanStep, Project, ProjectOverview, ProviderCatalogSource,
    ProviderKind, ProviderModel, ProviderProfile, RunId, SessionArchiveFilter, SessionId,
    SteeringLifecycle, TaskId, TaskLifecycle, ThinkingMode, ToolCallId, UiPreferences,
    WorkspaceSnapshot,
};
use uuid::Uuid;

use crate::{
    access::Mode,
    compose::{self, with_skill, Attached, Compose, Loaded, Message, Place, Raw, Seen},
    follow::{record, Follow, Stored},
    goal::Own,
    jobs::{Job, Report},
    panel::changed,
    question::Question,
    say,
    settings::Book,
    turn::{Act, Change, Outcome, Phase, Problem, Turn},
};

mod aside;
mod ask;
mod changing;
mod doing;
mod goal;
pub mod list;
mod planning;
mod question;
mod reader;
mod recap;
mod rewind;
mod side;
mod trees;
mod trouble;
mod undo;
pub mod widgets;

pub use aside::{quoted, quotes, Aside, Heard, Redraw, EXPLAIN};
pub use ask::{Ask, Kind, Offer};
pub use changing::{Changing, Sign};
pub use goal::{ToGoal, Told};
pub use reader::{Reader, Sheet, READER};
pub use rewind::{Before, Rewind, Rewriting, Taken};
pub use side::{sum_says, sum_title, Back, Earlier, Folder, Found, Leaf, Preview, Returned, Side};
pub use trees::WorksIn;
pub use trouble::problem;
pub use widgets::{in_short, in_short_named, WIDGETS};

/// What the surface asks the runtime to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    App(AppCommand),
    /// Reads files or the state of Git, where this chat works or in the project.
    Look {
        chat: Option<SessionId>,
        what: AppCommand,
    },
    /// Starts a run. Without a chat a new one is made for it.
    Send {
        run: RunId,
        task: TaskId,
        chat: Option<SessionId>,
        prompt: String,
        files: Vec<Attached>,
        skill: Option<String>,
        /// The goal it counts towards.
        goal: Option<GoalId>,
        /// It asks for a plan only. Without one that is sure, it is not sent.
        plan: bool,
        /// Whether the new chat gets a worktree of its own. Without an answer it stays as
        /// it is.
        worktree: Option<bool>,
        /// It takes the place of an earlier message.
        back: Option<Rewind>,
    },
    /// Returns the messages that were taken back last, and these files.
    BringBack {
        chat: SessionId,
        files: Vec<Earlier>,
    },
    Goal(ToGoal),
    /// Adds to a run that works.
    Steer {
        id: Uuid,
        run: RunId,
        chat: SessionId,
        text: String,
    },
    /// The messages before this one.
    Older {
        chat: SessionId,
        before: MessageId,
    },
    /// What a command wrote.
    Output {
        chat: SessionId,
        call: ToolCallId,
    },
    /// Reads a file for the message box, under its number there.
    Read {
        id: u64,
        raw: Raw,
    },
    /// What a file of a message looks like.
    File {
        chat: SessionId,
        message: MessageId,
        ordinal: u32,
    },
    /// Works in another folder.
    Project(PathBuf),
    Job(Job),
    /// Tries once more to open what could not be opened.
    Again,
}

/// What comes back.
#[derive(Clone, Debug)]
pub enum News {
    /// The runtime works in a project.
    Ready,
    /// No project was chosen yet.
    NoProject,
    /// The runtime could not start.
    NotStarted(String),
    Event(Box<AppEvent>),
    /// What was looked at, or what could not be and why.
    Seen {
        chat: Option<SessionId>,
        seen: Result<Box<AppEvent>, (Box<AppCommand>, String)>,
    },
    /// The projects of the owner's list with their newest chats.
    Folders(Vec<argentum_domain::ProjectChats>),
    /// What a provider called its models when it was asked last.
    Names {
        provider: String,
        names: BTreeMap<String, String>,
    },
    /// Reports were lost. What is watched has to be read again.
    Gap,
    /// The chat a run belongs to.
    Sending {
        run: RunId,
        chat: SessionId,
    },
    /// A run is over, or was never taken.
    Sent {
        run: RunId,
        taken: bool,
        error: Option<String>,
    },
    /// A goal was written down, or why not. The chat is there as soon as one was made.
    GoalSet {
        by: RunId,
        chat: Option<SessionId>,
        error: Option<String>,
    },
    /// The work on a goal did not begin.
    GoalRefused {
        chat: SessionId,
        error: String,
    },
    /// The run took no more text.
    NotSteered {
        id: Uuid,
        why: String,
    },
    Older(Box<ConversationSnapshot>),
    Output {
        call: ToolCallId,
        text: String,
    },
    Read {
        id: u64,
        read: Result<Arc<Loaded>, String>,
    },
    /// Nothing where the file is gone.
    File {
        message: MessageId,
        ordinal: u32,
        seen: Option<Seen>,
    },
    /// What came of a job.
    Report(Report),
    /// Another project could not be opened, so the one before it is open again.
    NotOpened(String),
    /// An order failed.
    Failed {
        order: Box<AppCommand>,
        error: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Quiet,
    Live,
    /// The run waits for an answer.
    NeedsYou,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: SessionId,
    pub title: String,
    /// Milliseconds since 1970.
    pub updated: i64,
    pub pinned: bool,
    pub archived: bool,
}

/// One run in the open chat.
#[derive(Clone, Debug)]
pub struct Entry {
    pub run: RunId,
    /// The message that asked for it.
    message: Option<MessageId>,
    /// When it was asked for, in milliseconds since 1970.
    asked: i64,
    pub profile: String,
    pub model: String,
    /// The runtime did not take it, so only this window knows it.
    lost: bool,
    /// It was written in the chat that this one goes on from.
    inherited: bool,
}

struct Live {
    task: Option<TaskId>,
    chat: Option<SessionId>,
    began: i64,
    follow: Follow,
}

/// A message that waits above the message box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: Uuid,
    pub text: String,
    pub files: Vec<Attached>,
    pub skill: Option<String>,
    /// The run reads it at its next step. Otherwise it is sent when the run ends.
    pub into: Option<RunId>,
    /// The run has it. Until then it can be changed and taken back.
    pub given: bool,
}

/// A skill that can be chosen for a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub about: String,
}

/// What fits the word that is written after a slash.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Slashed {
    /// A goal can be set. It comes first.
    pub goal: bool,
    pub skills: Vec<Skill>,
}

impl Slashed {
    pub fn len(&self) -> usize {
        usize::from(self.goal) + self.skills.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The skill at this place of the list, or nothing for the goal.
    pub fn skill(&self, at: usize) -> Option<&Skill> {
        self.skills.get(at.checked_sub(usize::from(self.goal))?)
    }
}

/// What stands between the pictures of a message and the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blind {
    /// Pictures in messages are turned off.
    Off,
    /// The model does not read them.
    No,
    /// Its provider does not say. The message can be sent.
    Unsure,
}

impl Blind {
    pub const fn stops(self) -> bool {
        !matches!(self, Self::Unsure)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub picked: bool,
    pub free: bool,
    /// What it takes in. Nothing where its provider does not say.
    pub inputs: Option<Vec<ModelInput>>,
    pub window: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    /// The name of its mark, if it is a known one.
    pub mark: Option<&'static str>,
    pub selected: bool,
    /// Its models run on this computer.
    pub local: bool,
    /// Its list could not be read, so only the model that was set is here.
    pub trouble: Option<String>,
    pub models: Vec<Choice>,
}

/// What a surface has to draw again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dirty {
    /// The chats of the project.
    pub list: bool,
    /// Everything around the conversation.
    pub head: bool,
    /// All runs of the chat were replaced.
    pub all: bool,
    /// This many older runs came in front.
    pub older: usize,
    /// These changed in place, or are new at the end.
    pub changed: BTreeSet<usize>,
    /// The chat works in another folder, so its files and their lines are others.
    pub folder: bool,
}

/// How many messages can wait behind a run.
pub const MAX_WAITING: usize = 16;

#[derive(Default)]
pub struct Desk {
    ready: bool,
    no_project: bool,
    not_started: Option<String>,
    project: Option<Project>,
    rows: Vec<Row>,
    open: Option<SessionId>,
    /// The first report of the project says which chat to open.
    opened: bool,
    /// The messages of the open chat are on their way.
    loading: bool,
    /// The run that makes the chat now on screen.
    making: Option<RunId>,
    entries: Vec<Entry>,
    turns: HashMap<RunId, Arc<Turn>>,
    has_older: bool,
    asked_older: bool,
    live: HashMap<RunId, Live>,
    /// A run came to its end, and nobody asked yet.
    ended: bool,
    /// How the last run ended that belongs to a chat.
    last_end: Option<(SessionId, Outcome)>,
    /// Runs with a hole in what was seen of them.
    holes: HashSet<RunId>,
    /// Runs other surfaces started, before their number is known.
    strangers: VecDeque<(SessionId, String, i64)>,
    asks: Vec<Ask>,
    answered: HashSet<Uuid>,
    questions: HashMap<SessionId, Question>,
    /// Runs whose question was closed.
    closed: HashSet<RunId>,
    plans: HashMap<SessionId, Vec<PlanStep>>,
    notes: HashMap<SessionId, Vec<Note>>,
    /// Every change of the open chat, oldest first.
    changes: Vec<FileChangeRecord>,
    side: Side,
    reader: Reader,
    widgets: widgets::Widgets,
    asides: aside::Asides,
    /// Runs of this window that the runtime still puts away. They may look done already.
    unsettled: HashSet<RunId>,
    rewinding: rewind::Rewinding,
    planning: planning::Planning,
    trees: trees::Trees,
    recaps: recap::Recaps,
    undos: undo::Undos,
    goals: goal::Goals,
    profiles: Vec<ProviderProfile>,
    lists: HashMap<String, Vec<ProviderModel>>,
    /// The models of this computer, and whether they read pictures.
    here: HashMap<String, bool>,
    /// Why a provider did not say which models it has.
    unlisted: HashMap<String, String>,
    /// The provider whose old list was kept. The runtime says why right after.
    kept_list: Option<String>,
    /// The names kept from the last time a provider was asked, by model.
    names: HashMap<String, BTreeMap<String, String>>,
    /// Providers that were asked for them.
    asked_names: BTreeSet<String>,
    /// Models chosen for one chat, with their provider.
    own_models: HashMap<SessionId, (String, String)>,
    preferences: UiPreferences,
    mode: Option<Mode>,
    meters: HashMap<SessionId, ModelUsage>,
    month: HashMap<String, (u64, Option<u64>)>,
    projects: Vec<ProjectOverview>,
    folders: list::Folders,
    git: Option<GitStatusSnapshot>,
    notice: Option<Problem>,
    /// What the notice is about, to try it again.
    failed: Option<AppCommand>,
    /// The limits a request keeps to, by provider.
    limits: HashMap<String, ModelBudget>,
    skills: Vec<Skill>,
    /// What is looked for in old messages, and the chats it was found in.
    sought: String,
    messages: Vec<(SessionId, String)>,
    /// What the files of the open chat look like, as far as it was asked for.
    seen: HashMap<(MessageId, u32), Option<Seen>>,
    /// What is written in the message box.
    pub compose: Compose,
    dirty: Dirty,
    /// What the runtime has to do now, in this order.
    pub out: Vec<Order>,
}

fn ms(at: time::OffsetDateTime) -> i64 {
    i64::try_from(at.unix_timestamp_nanos() / 1_000_000).unwrap_or(i64::MAX)
}

fn seconds(from: i64, to: i64) -> u32 {
    u32::try_from((to - from).max(0) / 1000).unwrap_or(u32::MAX)
}

impl Desk {
    /// The window speaks another language, so everything it holds in words is said anew.
    pub fn say_anew(&mut self) {
        for ask in &mut self.asks {
            *ask = ask.anew();
        }
        for turn in self.turns.values_mut() {
            if turn.problem.is_some() {
                let problem = &mut Arc::make_mut(turn).problem;
                problem.iter_mut().for_each(Problem::say_anew);
            }
        }
        self.asides.talks.values_mut().for_each(Aside::say_anew);
        self.notice.iter_mut().for_each(Problem::say_anew);
        self.dirty.all = true;
        self.dirty.head = true;
        self.dirty.list = true;
    }

    pub fn take_dirty(&mut self) -> Dirty {
        std::mem::take(&mut self.dirty)
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    /// The first thing to do is to choose a folder.
    pub fn needs_project(&self) -> bool {
        self.no_project
    }

    pub fn not_started(&self) -> Option<&str> {
        self.not_started.as_deref()
    }

    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    pub fn open(&self) -> Option<SessionId> {
        self.open
    }

    pub fn loading(&self) -> bool {
        self.loading
    }

    /// Whether the open chat has nothing in it yet.
    pub fn is_home(&self) -> bool {
        self.entries.is_empty() && !self.loading
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn turn(&self, ix: usize) -> Option<Arc<Turn>> {
        self.turns.get(&self.entries.get(ix)?.run).cloned()
    }

    pub fn has_older(&self) -> bool {
        self.has_older
    }

    pub fn notice(&self) -> Option<&Problem> {
        self.notice.as_ref()
    }

    pub fn close_notice(&mut self) {
        self.dirty.head |= self.notice.take().is_some();
        self.failed = None;
    }

    /// Tries again what the notice is about.
    pub fn retry(&mut self) {
        if let Some(command) = self.failed.take() {
            self.out.push(Order::App(command));
        }
        self.close_notice();
    }

    /// Takes the model that was refused for one chat for all of them.
    pub fn use_everywhere(&mut self) {
        if let (
            Some(AppCommand::SetSessionModel {
                model: Some(model), ..
            }),
            Some(profile),
        ) = (self.failed.take(), self.profile())
        {
            let provider_id = profile.id.clone();
            self.out.push(Order::App(AppCommand::SelectProviderModel {
                provider_id,
                model,
            }));
        }
        self.close_notice();
    }

    pub fn preferences(&self) -> &UiPreferences {
        &self.preferences
    }

    /// The chats, pinned ones first, then the newest. Archived ones are left out, and
    /// so are those that nothing was written to.
    pub fn rows(&self) -> Vec<&Row> {
        let works = |row: &Row| self.live.values().any(|live| live.chat == Some(row.id));
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .filter(|row| !row.archived && (!row.is_unused() || works(row)))
            .collect();
        rows.sort_by_key(|row| (!row.pinned, std::cmp::Reverse(row.updated)));
        rows
    }

    /// The chats that were put away, newest first.
    pub fn archived(&self) -> Vec<&Row> {
        let mut rows: Vec<_> = self.rows.iter().filter(|row| row.archived).collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.updated));
        rows
    }

    /// The projects that were opened before, the open one among them.
    pub fn projects(&self) -> &[ProjectOverview] {
        &self.projects
    }

    /// Whether a run works anywhere in this project.
    pub fn is_working(&self) -> bool {
        !self.live.is_empty()
    }

    /// How many chats work, and one of them: the one that waits for an answer first, then
    /// the open one.
    pub fn busy(&self) -> Option<(usize, Option<&Row>, State)> {
        let mut chats: Vec<_> = self.live.values().map(|live| live.chat).collect();
        chats.sort_unstable();
        chats.dedup();
        let first = |chat: &&Option<SessionId>| {
            let state = chat.map_or(State::Live, |chat| self.state(chat));
            (state != State::NeedsYou, **chat != self.open)
        };
        let chat = *chats.iter().min_by_key(first)?;
        let state = chat.map_or(State::Live, |chat| self.state(chat));
        Some((chats.len(), chat.and_then(|chat| self.row(chat)), state))
    }

    /// The chat whose run ended last, how it did, and whether the agent asks something now.
    pub fn last_end(&self) -> Option<(&Row, Outcome, bool)> {
        let (chat, outcome) = self.last_end?;
        Some((self.row(chat)?, outcome, self.questions.contains_key(&chat)))
    }

    pub fn row(&self, chat: SessionId) -> Option<&Row> {
        self.rows.iter().find(|row| row.id == chat)
    }

    pub fn title(&self) -> &str {
        self.open
            .and_then(|chat| self.row(chat))
            .map_or(tr!("New chat"), Row::name)
    }

    pub fn state(&self, chat: SessionId) -> State {
        if self.asks.iter().any(|ask| ask.chat == Some(chat))
            || (self.questions.contains_key(&chat) && self.open != Some(chat))
            || self.goal_needs_you(chat)
        {
            State::NeedsYou
        } else if self.live.values().any(|live| live.chat == Some(chat)) || self.is_held(chat) {
            State::Live
        } else {
            State::Quiet
        }
    }

    /// The run that works in the open chat.
    pub fn working(&self) -> Option<RunId> {
        self.entries
            .iter()
            .rev()
            .map(|entry| entry.run)
            .find(|run| self.live.contains_key(run))
    }

    /// What the open chat asks first.
    pub fn ask(&self) -> Option<&Ask> {
        self.asks
            .iter()
            .find(|ask| ask.chat.is_none() || ask.chat == self.open)
    }

    /// Whether an answer was sent and the runtime has not taken it yet.
    pub fn answering(&self, ask: &Ask) -> bool {
        self.answered.contains(&ask.id)
    }

    /// The first chat, other than the open one, that waits for an answer.
    pub fn elsewhere(&self) -> Option<&Row> {
        self.asks
            .iter()
            .filter_map(|ask| ask.chat)
            .find(|chat| Some(*chat) != self.open)
            .and_then(|chat| self.row(chat))
    }

    /// The stages the agent wrote down for this chat, while there is something left.
    pub fn plan(&self) -> &[PlanStep] {
        self.open
            .and_then(|chat| self.plans.get(&chat))
            .map_or(&[], Vec::as_slice)
    }

    pub fn notes(&self) -> &[Note] {
        self.open
            .and_then(|chat| self.notes.get(&chat))
            .map_or(&[], Vec::as_slice)
    }

    /// A name for the file of a chat.
    pub fn file_name(&self, chat: SessionId) -> String {
        side::file_name(self.row(chat).map_or("", |row| row.name()))
    }

    /// Whether a run came to its end since this was asked last.
    pub fn take_ended(&mut self) -> bool {
        std::mem::take(&mut self.ended)
    }

    /// Tokens in the last request, and how many the model can hold.
    pub fn meter(&self) -> Option<(u64, Option<u64>)> {
        let chat = self.open?;
        let usage = self.meters.get(&chat)?;
        let window = usage
            .context_window_tokens
            .filter(|window| *window > 0)
            .or_else(|| self.listed()?.context_window_tokens)
            .or_else(|| {
                let limits = self.limits.get(&self.profile()?.id)?;
                (Some(limits.model.as_str()) == self.model())
                    .then_some(limits.usable_context_tokens)
            });
        Some((self.expected(chat).unwrap_or(usage.total_tokens), window))
    }

    /// Tokens this month with the provider in use, and the limit set for it.
    pub fn month(&self) -> Option<(u64, Option<u64>)> {
        self.month.get(&self.profile()?.id).copied()
    }

    /// The branch and how many files are changed.
    pub fn git(&self) -> Option<(&str, usize)> {
        let git = self.git.as_ref()?;
        (git.state == GitViewState::Ready && !git.branch.is_empty())
            .then_some((git.branch.as_str(), git.files.len()))
    }

    pub fn mode(&self) -> Option<Mode> {
        self.mode
    }

    pub fn profile(&self) -> Option<&ProviderProfile> {
        self.profiles.iter().find(|profile| profile.selected)
    }

    /// The model the next message goes to.
    pub fn model(&self) -> Option<&str> {
        let profile = self.profile()?;
        let own = self
            .open
            .and_then(|chat| self.own_models.get(&chat))
            .filter(|(provider, _)| *provider == profile.id)
            .map(|(_, model)| model.as_str());
        own.or(Some(profile.model.as_str()))
            .filter(|model| !model.is_empty())
    }

    pub fn model_name(&self) -> Option<String> {
        Some(self.name(&self.profile()?.id, self.model()?))
    }

    /// What a model takes in: what its provider says, or how it was put on this computer.
    pub fn inputs(&self, profile: &str, model: &str) -> Option<Vec<ModelInput>> {
        let listed = self.listed_as(profile, model);
        if let Some(inputs) = listed.and_then(|model| model.inputs.clone()) {
            return Some(inputs);
        }
        let known = self.profiles.iter().find(|known| known.id == profile);
        let here = known.is_some_and(|known| known.kind == ProviderKind::LocalLlamaCpp);
        let reads = self.here.get(model).copied().filter(|_| here);
        crate::takes::with_pictures(reads)
    }

    /// Whether the model in use reads pictures. Nothing where that is not known.
    pub fn reads_pictures(&self) -> Option<bool> {
        let inputs = self.inputs(&self.profile()?.id, self.model()?)?;
        Some(inputs.contains(&ModelInput::Image))
    }

    /// Why the pictures of the message cannot be sent, or that it is not known whether the
    /// model reads them.
    pub fn blind(&self, book: &Book) -> Option<(Blind, String)> {
        if !self.compose.has_pictures() {
            return None;
        }
        if !book.has_module("module.images") {
            return Some((Blind::Off, tr!("Pictures in messages are off").to_owned()));
        }
        let model = self.model()?;
        if book.is_said_to_see(model) {
            return None;
        }
        let name = self.model_name().unwrap_or_default();
        match self.reads_pictures() {
            Some(true) => None,
            Some(false) => Some((Blind::No, tr!("{name} does not read pictures", name))),
            None => Some((
                Blind::Unsure,
                tr!("It is not known whether {name} reads pictures", name),
            )),
        }
    }

    /// The name people know a model by.
    pub fn name(&self, profile: &str, model: &str) -> String {
        let endpoint = self
            .profiles
            .iter()
            .find(|known| known.id == profile)
            .map_or("", |known| known.endpoint.as_str());
        let name = model_display_name(endpoint, model);
        if name != model {
            return name;
        }
        self.lists
            .get(profile)
            .and_then(|list| list.iter().find(|known| known.id == model))
            .map(|known| known.label.as_str())
            .or_else(|| Some(self.names.get(profile)?.get(model)?.as_str()))
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .unwrap_or(model)
            .trim_end_matches(".gguf")
            .to_owned()
    }

    /// The name where there is little room. Two models of a provider never share one.
    /// Without the maker's mark beside it, the maker is part of the name.
    pub fn short_name(&self, profile: &str, model: &str, marked: bool) -> String {
        let others = self.lists.get(profile).into_iter().flatten();
        let others =
            others
                .filter(|known| known.id != model)
                .map(|known| match known.label.trim() {
                    "" => known.id.as_str(),
                    label => label,
                });
        short_model_name_among(&self.name(profile, model), marked, others)
    }

    /// Who made a model, if its ID or its name says so.
    pub fn maker(&self, profile: &str, model: &str) -> Option<Maker> {
        model_maker(model).or_else(|| model_maker(&self.name(profile, model)))
    }

    fn listed(&self) -> Option<&ProviderModel> {
        self.listed_as(&self.profile()?.id, self.model()?)
    }

    fn listed_as(&self, profile: &str, model: &str) -> Option<&ProviderModel> {
        let list = self.lists.get(profile)?;
        list.iter().find(|known| known.id == model)
    }

    pub fn thinking(&self) -> ThinkingMode {
        self.preferences.thinking
    }

    /// The level this model gets. One that cannot stop thinking gets the lowest for Off.
    pub fn thinking_of(&self, profile: &str, model: &str) -> ThinkingMode {
        match self.preferences.thinking {
            ThinkingMode::Off if self.always_thinks(profile, model) => ThinkingMode::Low,
            level => level,
        }
    }

    fn always_thinks(&self, profile: &str, model: &str) -> bool {
        self.profiles
            .iter()
            .any(|known| known.id == profile && known.kind == ProviderKind::Anthropic)
            && claude_always_thinks(model)
    }

    /// What can be chosen for the model in use. Empty when it has no such control.
    pub fn levels(&self) -> Vec<ThinkingMode> {
        self.profile()
            .zip(self.model())
            .map_or_else(Vec::new, |(profile, model)| {
                self.levels_of(&profile.id, model)
            })
    }

    /// What can be chosen for this model.
    pub fn levels_of(&self, profile: &str, model: &str) -> Vec<ThinkingMode> {
        let Some(profile) = self.profiles.iter().find(|known| known.id == profile) else {
            return Vec::new();
        };
        let levels = match self.listed_as(&profile.id, model) {
            Some(listed) => listed.thinking_levels.clone(),
            None => known_thinking_levels(&profile.endpoint, model).to_vec(),
        };
        if levels.is_empty() {
            return levels;
        }
        let mut all = Vec::new();
        if !self.always_thinks(&profile.id, model) {
            all.push(ThinkingMode::Off);
        }
        all.extend(
            levels
                .into_iter()
                .filter(|level| *level != ThinkingMode::Off),
        );
        all
    }

    /// The connected providers with their models, the one in use first.
    pub fn providers(&self) -> Vec<Provider> {
        let mut all: Vec<_> = self
            .profiles
            .iter()
            // One that was never set up has nothing to choose.
            .filter(|profile| {
                let why = self.unlisted.get(&profile.id);
                profile.selected || !why.is_some_and(|why| why.contains("is not configured"))
            })
            .map(|profile| {
                let current = if profile.selected {
                    self.model().unwrap_or_default()
                } else {
                    profile.model.as_str()
                };
                let mut models: Vec<Choice> = self
                    .lists
                    .get(&profile.id)
                    .into_iter()
                    .flatten()
                    // Without tools a model cannot do the work.
                    .filter(|model| model.supports_tools != Some(false))
                    .map(|model| Choice {
                        id: model.id.clone(),
                        name: self.name(&profile.id, &model.id),
                        picked: profile.selected && model.id == current,
                        free: model.free == Some(true),
                        inputs: self.inputs(&profile.id, &model.id),
                        window: model.context_window_tokens,
                    })
                    .collect();
                if !current.is_empty() && models.iter().all(|model| model.id != current) {
                    models.insert(
                        0,
                        Choice {
                            id: current.to_owned(),
                            name: self.name(&profile.id, current),
                            picked: profile.selected,
                            free: false,
                            inputs: self.inputs(&profile.id, current),
                            window: None,
                        },
                    );
                }
                Provider {
                    id: profile.id.clone(),
                    name: say::provider(profile),
                    mark: provider_mark(&profile.endpoint, profile.kind),
                    selected: profile.selected,
                    local: profile.kind == ProviderKind::LocalLlamaCpp,
                    trouble: self.unlisted.get(&profile.id).map(|why| problem(why).text),
                    models,
                }
            })
            .collect();
        all.sort_by_key(|provider| !provider.selected);
        all
    }

    // What the person does.

    /// Shows an empty chat. It is made with the first message.
    pub fn go_home(&mut self) {
        self.leave();
        self.open = None;
        self.compose.go(None);
        self.loading = false;
        self.dirty.head = true;
        self.dirty.list = true;
        if self.follow_folder() {
            self.want_side();
        }
    }

    fn leave(&mut self) {
        self.leave_rewinding();
        self.leave_planning();
        self.leave_trees();
        self.leave_recap();
        self.making = None;
        self.entries.clear();
        self.has_older = false;
        self.asked_older = false;
        self.changes.clear();
        self.side.leave_chat();
        self.redraw_aside(Redraw::All);
        self.seen.clear();
        let live = &self.live;
        self.turns.retain(|run, _| live.contains_key(run));
        self.dirty.all = true;
    }

    pub fn open_chat(&mut self, chat: SessionId) {
        if self.open == Some(chat) {
            return;
        }
        self.leave();
        self.open = Some(chat);
        self.compose.go(Some(chat));
        self.loading = true;
        // The runtime sends the stored messages. A run that works shows at once.
        self.show_live(chat);
        self.dirty.head = true;
        self.dirty.list = true;
        self.out
            .push(Order::App(AppCommand::SelectSession { session_id: chat }));
        self.follow_folder();
        self.want_side();
    }

    fn show_live(&mut self, chat: SessionId) {
        let mut runs: Vec<_> = self
            .live
            .iter()
            .filter(|(run, live)| {
                live.chat == Some(chat) && self.entries.iter().all(|entry| entry.run != **run)
            })
            .map(|(run, live)| (live.began, *run))
            .collect();
        runs.sort_unstable();
        for (began, run) in runs {
            self.entries.push(self.fresh(run, began));
        }
    }

    fn fresh(&self, run: RunId, asked: i64) -> Entry {
        Entry {
            run,
            message: None,
            asked,
            profile: self
                .profile()
                .map(|profile| profile.id.clone())
                .unwrap_or_default(),
            model: self.model().unwrap_or_default().to_owned(),
            lost: false,
            inherited: false,
        }
    }

    /// Sends a message. While a run works the text goes into that run, and what the
    /// run cannot take waits for its end.
    pub fn send(&mut self, message: impl Into<Message>, now: i64) -> bool {
        let message = message.into();
        if message.is_empty() || !self.ready {
            return false;
        }
        if self.rewriting().is_some() {
            if self.is_still() {
                return self.send_anew(message, self.counts(), now);
            }
            // A run began somewhere else. The text stays in the message box.
            self.compose.give_back(message);
            self.notice = Some(problem("wait for it first"));
            self.dirty.head = true;
            return false;
        }
        match self.working() {
            Some(run) => {
                let into = (!message.is_rich()).then_some(run);
                self.add(message, into)
            }
            // Between two runs on a goal.
            None if self.is_busy() => self.add(message, None),
            None => {
                self.start(message, now);
                true
            }
        }
    }

    /// Keeps a message until the run ends.
    pub fn send_after(&mut self, message: impl Into<Message>, now: i64) -> bool {
        let message = message.into();
        if !self.is_busy() {
            return self.send(message, now);
        }
        !message.is_empty() && self.add(message, None)
    }

    /// Whether one more message can wait behind the run.
    pub fn has_room(&self) -> bool {
        !self.is_busy() || (self.open.is_some() && self.notes().len() < MAX_WAITING)
    }

    fn add(&mut self, message: Message, into: Option<RunId>) -> bool {
        // A chat that is being made has no place for notes yet.
        let Some(chat) = self.open else {
            return false;
        };
        let notes = self.notes.entry(chat).or_default();
        if notes.len() >= MAX_WAITING {
            return false;
        }
        let id = Uuid::new_v4();
        notes.push(Note {
            id,
            text: message.text,
            files: message.files,
            skill: message.skill,
            into,
            given: false,
        });
        if let Some(run) = into {
            self.give_notes(run);
        }
        self.dirty.head = true;
        true
    }

    /// Hands a run what was added to it. It takes nothing while it waits for an answer.
    fn give_notes(&mut self, run: RunId) {
        if self.asks.iter().any(|ask| ask.run == run) {
            return;
        }
        for (&chat, notes) in &mut self.notes {
            for note in notes {
                if note.into == Some(run) && !std::mem::replace(&mut note.given, true) {
                    self.out.push(Order::Steer {
                        id: note.id,
                        run,
                        chat,
                        text: note.text.clone(),
                    });
                }
            }
        }
    }

    fn start(&mut self, message: Message, now: i64) {
        self.start_after(message, self.counts(), None, now);
    }

    /// Starts a run in a chat that may not be the open one. Opening it shows the run.
    fn start_in(&mut self, chat: SessionId, message: Message, goal: Option<GoalId>, now: i64) {
        if self.open == Some(chat) {
            self.start_after(message, goal, None, now);
            return;
        }
        let (run, task) = (Uuid::new_v4(), Uuid::new_v4());
        self.begins(run, task, Some(chat), &message, now);
        let own = crate::goal::own(&message.text).is_some();
        self.goal_runs(run, goal, false, own);
        self.out.push(Order::Send {
            run,
            task,
            chat: Some(chat),
            prompt: with_skill(&message.text, message.skill.as_deref()),
            files: message.files,
            skill: message.skill,
            goal,
            plan: false,
            worktree: None,
            back: None,
        });
    }

    /// Keeps what is known of a run that is on its way.
    fn begins(
        &mut self,
        run: RunId,
        task: TaskId,
        chat: Option<SessionId>,
        message: &Message,
        now: i64,
    ) {
        if let Some(row) = self.rows.iter_mut().find(|row| Some(row.id) == chat) {
            row.updated = now;
        }
        self.unsettled.insert(run);
        let turn = Turn::new(&message.text).with(message.files.clone(), message.skill.clone());
        self.turns.insert(run, Arc::new(turn));
        self.live.insert(
            run,
            Live {
                task: Some(task),
                chat,
                began: now,
                follow: Follow::default(),
            },
        );
        self.dirty.list = true;
    }

    fn start_after(
        &mut self,
        message: Message,
        goal: Option<GoalId>,
        back: Option<Rewind>,
        now: i64,
    ) -> RunId {
        let (run, task) = (Uuid::new_v4(), Uuid::new_v4());
        if let Some(chat) = self.open {
            self.question_over(chat);
            self.plans.remove(&chat);
        } else {
            self.making = Some(run);
        }
        self.notice = None;
        self.begins(run, task, self.open, &message, now);
        let entry = self.fresh(run, now);
        self.entries.push(entry);
        self.dirty.changed.insert(self.entries.len() - 1);
        self.dirty.head = true;
        let (plan, worktree) = (self.plans_anew(), self.gets_worktree());
        let own = crate::goal::own(&message.text).is_some();
        self.goal_runs(run, goal, plan, own);
        self.out.push(Order::Send {
            run,
            task,
            chat: self.open,
            prompt: with_skill(&message.text, message.skill.as_deref()),
            files: message.files,
            skill: message.skill,
            goal,
            plan,
            worktree,
            back,
        });
        run
    }

    /// Takes a waiting message back, to edit it.
    pub fn take_note(&mut self, id: Uuid) -> Option<Message> {
        let notes = self.notes.get_mut(&self.open?)?;
        let at = notes.iter().position(|note| note.id == id && !note.given)?;
        self.dirty.head = true;
        Some(notes.remove(at).message())
    }

    /// Sends the first waiting message when nothing works.
    pub fn send_waiting(&mut self, now: i64) {
        if self.is_busy() || self.loading {
            return;
        }
        let Some(notes) = self.open.and_then(|chat| self.notes.get_mut(&chat)) else {
            return;
        };
        if let Some(at) = notes.iter().position(|note| note.into.is_none()) {
            let message = notes.remove(at).message();
            self.start_waiting(message, now);
        }
    }

    /// Stops the run that works. A goal it works for is paused with it.
    pub fn stop(&mut self) {
        if let Some(run_id) = self.working() {
            self.out.push(Order::App(AppCommand::CancelRun { run_id }));
            self.stopped_for_goal(run_id);
        }
    }

    /// Sends the same message again.
    pub fn again(&mut self, ix: usize, now: i64) {
        if self.is_busy() {
            return;
        }
        let Some(turn) = self.turn(ix) else { return };
        let message = Message {
            text: turn.prompt.clone(),
            files: turn.files.clone(),
            skill: turn.skill.clone(),
        };
        // A message the runtime never took leaves its place to the new one.
        if self.entries[ix].lost {
            let entry = self.entries.remove(ix);
            self.turns.remove(&entry.run);
            self.dirty.all = true;
        }
        self.start(message, now);
    }

    /// The skills that can be chosen, by name.
    pub fn skills(&self) -> &[Skill] {
        &self.skills
    }

    /// What fits the word that is written after a slash. Nothing where nothing is asked
    /// for: "/usr/bin" is a path, and "/" alone always says what it is for.
    pub fn slashed(&self) -> Option<Slashed> {
        let text = self.compose.text().strip_prefix('/')?;
        if text.contains(char::is_whitespace) {
            return None;
        }
        let text = text.to_lowercase();
        let fits = |skill: &&Skill| skill.name.to_lowercase().contains(&text);
        let mut fits: Vec<_> = self.skills().iter().filter(fits).cloned().collect();
        fits.sort_by_key(|skill| !skill.name.to_lowercase().starts_with(&text));
        let fits = Slashed {
            goal: self.takes_goals() && crate::goal::WORD[1..].starts_with(&text),
            skills: fits,
        };
        (text.is_empty() || !fits.is_empty()).then_some(fits)
    }

    pub fn want_skills(&mut self) {
        self.out.push(Order::App(AppCommand::ListSkillCatalog));
    }

    /// Looks for words in the messages of every chat.
    pub fn look_for(&mut self, text: &str) {
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text == self.sought {
            return;
        }
        // What is shown for one word more stays until the new answer comes.
        self.sought.clone_from(&text);
        // The runtime takes no longer text than this.
        if text.chars().count() < 2 || text.len() > 256 {
            self.messages.clear();
            return;
        }
        self.out.push(Order::App(AppCommand::ListSessions {
            query: text,
            filter: SessionArchiveFilter::All,
            limit: 20,
            cursor: None,
        }));
    }

    /// The chats these words were found in, and what stands around them there.
    pub fn messages(&self, text: &str) -> &[(SessionId, String)] {
        if text.trim().is_empty() {
            &[]
        } else {
            &self.messages
        }
    }

    /// Takes files for the message that is written.
    pub fn attach(&mut self, files: Vec<Raw>) {
        let ids = self
            .compose
            .add_files(files.iter().map(Raw::name).collect());
        let orders = ids
            .into_iter()
            .zip(files)
            .map(|(id, raw)| Order::Read { id, raw });
        self.out.extend(orders);
        self.dirty.head = true;
    }

    /// What a file looks like. Nothing while that is not known, and nothing in it where
    /// the file is gone.
    pub fn seen<'a>(&'a self, file: &'a Attached) -> Option<Option<&'a Seen>> {
        match &file.place {
            Place::Here(loaded) => Some(Some(&loaded.seen)),
            Place::Stored(message, ordinal) => {
                self.seen.get(&(*message, *ordinal)).map(Option::as_ref)
            }
        }
    }

    pub fn want_file(&mut self, file: &Attached) {
        if let (Place::Stored(message, ordinal), Some(chat)) = (&file.place, self.open) {
            let order = Order::File {
                chat,
                message: *message,
                ordinal: *ordinal,
            };
            if !self.seen.contains_key(&(*message, *ordinal)) && !self.out.contains(&order) {
                self.out.push(order);
            }
        }
    }

    pub fn answer(&mut self, ask: Uuid, answer: Option<argentum_domain::ApprovalScope>) {
        if !self.asks.iter().any(|known| known.id == ask) || !self.answered.insert(ask) {
            return;
        }
        self.dirty.head = true;
        self.out.push(Order::App(match answer {
            Some(scope) => AppCommand::ApproveTool {
                approval_id: ask,
                scope,
            },
            None => AppCommand::RejectTool { approval_id: ask },
        }));
    }

    /// A model of the provider in use changes this chat. Any other choice is for every
    /// chat, because the provider is.
    pub fn choose_model(&mut self, provider: &str, model: &str) {
        let same = self.profile().is_some_and(|profile| profile.id == provider);
        self.out.push(Order::App(match self.open {
            Some(session_id) if same => AppCommand::SetSessionModel {
                session_id,
                model: Some(model.to_owned()),
            },
            _ => AppCommand::ActivateProviderModel {
                provider_id: provider.to_owned(),
                model: model.to_owned(),
            },
        }));
    }

    /// Asks a provider for its models if their names are not known, once.
    pub fn want_names(&mut self, provider: &str) {
        let known = self.lists.contains_key(provider) || self.names.contains_key(provider);
        if !known && self.asked_names.insert(provider.to_owned()) {
            self.out.push(Order::App(AppCommand::ListProviderModels {
                provider_id: provider.to_owned(),
            }));
        }
    }

    /// Asks each provider for its models, once.
    pub fn want_models(&mut self) {
        for profile in &self.profiles {
            if !self.lists.contains_key(&profile.id) {
                self.out.push(Order::App(AppCommand::ListProviderModels {
                    provider_id: profile.id.clone(),
                }));
            }
        }
    }

    pub fn choose_thinking(&mut self, mode: ThinkingMode) {
        self.out
            .push(Order::App(AppCommand::SetThinkingMode { mode }));
    }

    pub fn choose_mode(&mut self, mode: Mode) {
        self.out
            .push(Order::App(AppCommand::SelectExecutionProfile {
                profile_id: mode.id().to_owned(),
            }));
    }

    pub fn rename(&mut self, session_id: SessionId, title: &str) {
        let title = title.trim();
        if !is_unused(title) {
            self.out.push(Order::App(AppCommand::SetSessionTitle {
                session_id,
                title: title.to_owned(),
            }));
        }
    }

    pub fn pin(&mut self, session_id: SessionId, pinned: bool) {
        self.out.push(Order::App(AppCommand::SetSessionPinned {
            session_id,
            pinned,
        }));
    }

    pub fn archive(&mut self, session_id: SessionId, archived: bool) {
        self.out.push(Order::App(AppCommand::SetSessionArchived {
            session_id,
            archived,
        }));
        if archived && self.open == Some(session_id) {
            self.go_home();
        }
    }

    pub fn want_older(&mut self) {
        let first = self.entries.iter().find_map(|entry| entry.message);
        if let (true, false, Some(chat), Some(before)) =
            (self.has_older, self.asked_older, self.open, first)
        {
            self.asked_older = true;
            self.out.push(Order::Older { chat, before });
        }
    }

    pub fn want_lines(&mut self, change: &str) {
        if let Ok(file_change_id) = change.parse() {
            self.out
                .push(Order::App(AppCommand::LoadUnifiedDiff { file_change_id }));
        }
    }

    pub fn want_output(&mut self, call: &str) {
        if let (Some(chat), Ok(call)) = (self.open, call.parse()) {
            self.out.push(Order::Output { chat, call });
        }
    }

    // What the runtime reports.

    pub fn news(&mut self, news: News, now: i64) {
        match news {
            News::Names { provider, names } => {
                self.names.insert(provider, names);
                self.dirty.head = true;
            }
            News::Ready => {
                self.ready = true;
                self.no_project = false;
                self.not_started = None;
                self.dirty.head = true;
                for command in [
                    AppCommand::LoadUiPreferences,
                    AppCommand::LoadDrafts,
                    AppCommand::LoadProviderUsage,
                    AppCommand::ListWorktrees,
                    AppCommand::ListWidgets,
                ] {
                    self.out.push(Order::App(command));
                }
                self.look(AppCommand::RefreshGitStatus);
                self.want_side();
            }
            News::Folders(projects) => {
                let open = self
                    .project
                    .as_ref()
                    .map(|project| project.workspace_root.display().to_string());
                self.folders.heard(projects, open.as_deref());
                self.dirty.list = true;
            }
            News::NoProject => {
                self.no_project = true;
                self.dirty.head = true;
            }
            News::NotStarted(why) => {
                self.ready = false;
                self.not_started = Some(why);
                self.dirty.head = true;
            }
            News::Event(event) => {
                self.event(&event, now);
                if self.follow_folder() {
                    self.want_side();
                }
            }
            News::Seen { chat, seen } => self.seen_there(chat, seen),
            News::Gap => {
                self.holes.extend(self.live.keys().copied());
                self.read_again();
            }
            News::Sending { run, chat } => self.made(run, chat),
            News::Sent { run, taken, error } => {
                self.sent(run, taken, error, now);
                self.goal_after(run, now);
            }
            News::GoalSet { by, chat, error } => self.goal_set(by, chat, error, now),
            News::GoalRefused { chat, error } => self.goal_refused(chat, &error),
            News::NotSteered { id, .. } => self.not_given(id),
            News::Older(page) => self.older(*page),
            News::Output { call, text } => {
                let key = crate::turn::Key(call.to_string());
                for ix in 0..self.entries.len() {
                    let run = self.entries[ix].run;
                    let has = self.turns.get(&run).is_some_and(|turn| turn.has(&key));
                    if has {
                        self.change(run, Change::Output(key, text));
                        break;
                    }
                }
            }
            News::Read { id, read } => {
                self.compose.read(id, read);
                self.dirty.head = true;
            }
            News::File {
                message,
                ordinal,
                seen,
            } => {
                self.seen.insert((message, ordinal), seen);
                for ix in 0..self.entries.len() {
                    let turn = self.turns.get(&self.entries[ix].run);
                    let place = Place::Stored(message, ordinal);
                    if turn.is_some_and(|turn| turn.files.iter().any(|file| file.place == place)) {
                        self.dirty.changed.insert(ix);
                    }
                }
                self.dirty.head = true;
            }
            News::Failed { order, error } => {
                if self.side_failed(&order, &error)
                    || self.widget_failed(&order, &error)
                    || self.undo_failed(&order, &error)
                    || self.trees_failed(&order, &error)
                {
                    return;
                }
                self.rewinding_failed(&order);
                self.planning_failed(&order);
                self.recap_failed(&order);
                self.goal_failed(&order);
                if matches!(
                    *order,
                    AppCommand::ListSkillCatalog
                        | AppCommand::ListSessions { .. }
                        | AppCommand::LoadDrafts
                        | AppCommand::SaveDrafts { .. }
                ) {
                    return;
                }
                if let AppCommand::ApproveTool { approval_id, .. }
                | AppCommand::RejectTool { approval_id } = *order
                {
                    self.answered.remove(&approval_id);
                }
                self.dirty.head = true;
                if let AppCommand::ListProviderModels { provider_id } = *order {
                    // The menu says it beside the provider.
                    self.unlisted.insert(provider_id, error);
                    return;
                }
                self.notice = Some(problem(&error));
                self.failed = Some(*order);
            }
            // The pages that asked for anything else say so themselves.
            News::Report(report) => match &report {
                Report::Aside { chat, id, heard } => self.aside_heard(*chat, *id, heard, now),
                Report::Engine(engine) => {
                    let models = engine.models.iter();
                    let models = models.map(|one| (one.name.clone(), one.pictures.is_some()));
                    self.here = models.collect();
                    self.dirty.head = true;
                }
                report => self.side_report(report),
            },
            News::NotOpened(why) => {
                if self.folders.wanted.take().is_some() {
                    self.loading = false;
                    self.dirty.list = true;
                }
                self.notice = Some(Problem {
                    text: why,
                    ..Problem::default()
                });
                self.dirty.head = true;
            }
        }
    }

    fn made(&mut self, run: RunId, chat: SessionId) {
        if let Some(live) = self.live.get_mut(&run) {
            live.chat = Some(chat);
        }
        if self.making == Some(run) {
            self.making = None;
            self.open = Some(chat);
            self.compose.made(chat);
            self.made_with_plan(chat);
            self.opened = true;
            self.dirty.head = true;
            self.want_side();
        }
        self.dirty.list = true;
    }

    fn sent(&mut self, run: RunId, taken: bool, error: Option<String>, now: i64) {
        self.unsettled.remove(&run);
        if self.sent_anew(run, taken, error.as_deref()) {
            return;
        }
        let Some(live) = self.live.get(&run) else {
            // The runtime says that a run failed before it says why.
            let failed = self.turns.get(&run).is_some_and(|turn| {
                turn.phase == Phase::Ended(Outcome::Failed) && turn.problem.is_none()
            });
            if let Some(error) = error.filter(|_| failed) {
                self.set_problem(run, problem(&error));
            }
            return;
        };
        let (chat, began) = (live.chat, live.began);
        if let Some(error) = &error {
            self.set_problem(run, problem(error));
        }
        // The runtime reports the end itself. This is for a run it never took, or whose
        // last report was lost.
        let outcome = if error.is_some() || !taken {
            Outcome::Failed
        } else {
            Outcome::Done
        };
        self.change(run, Change::Ended(outcome, seconds(began, now)));
        if !taken {
            if let Some(entry) = self.entries.iter_mut().find(|entry| entry.run == run) {
                entry.lost = true;
            }
        }
        self.over(run, chat, outcome, now);
    }

    fn set_problem(&mut self, run: RunId, mut problem: Problem) {
        let sure = self.reads_pictures() == Some(true);
        if let Some(turn) = self.turns.get_mut(&run) {
            // Nobody knew whether the model reads pictures, and the provider refused one.
            let mut files = turn.files.iter();
            if !sure
                && files.any(|file| file.meta.kind == AttachmentKind::Image)
                && trouble::is_refused(&problem.from)
            {
                problem = trouble::problem(trouble::PICTURE_REFUSED);
            }
            Arc::make_mut(turn).problem = Some(problem);
            self.touch(run);
        }
    }

    fn touch(&mut self, run: RunId) {
        if let Some(ix) = self.entries.iter().rposition(|entry| entry.run == run) {
            self.dirty.changed.insert(ix);
        }
    }

    fn change(&mut self, run: RunId, change: Change) {
        if let Some(turn) = self.turns.get_mut(&run) {
            Arc::make_mut(turn).apply(change);
            self.touch(run);
        }
    }

    /// Lets the follower of a run change its turn.
    fn follow(&mut self, run: RunId, act: impl FnOnce(&mut Follow, &mut Turn)) {
        if let (Some(live), Some(turn)) = (self.live.get_mut(&run), self.turns.get_mut(&run)) {
            act(&mut live.follow, Arc::make_mut(turn));
            self.touch(run);
        }
    }

    /// A run that is over: what waited for it goes on.
    fn over(&mut self, run: RunId, chat: Option<SessionId>, outcome: Outcome, now: i64) {
        self.live.remove(&run);
        self.asks.retain(|ask| ask.run != run);
        self.ended = true;
        self.dirty.head = true;
        self.dirty.list = true;
        self.look(AppCommand::RefreshGitStatus);
        self.out.push(Order::App(AppCommand::LoadProviderUsage));
        self.widgets_after_run();
        let Some(chat) = chat else { return };
        self.goal_run_over(run, chat, outcome);
        self.last_end = Some((chat, outcome));
        if self.open == Some(chat) {
            // Files, Git and what was recorded may all be other now.
            self.want_side();
        }
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == chat) {
            row.updated = now;
        }
        for note in self.notes.entry(chat).or_default() {
            if note.into == Some(run) {
                (note.into, note.given) = (None, false);
            }
        }
        // What was missed of it is stored now.
        if self.holes.contains(&run) && self.open == Some(chat) {
            self.read_again();
        }
        // A run that did not finish leaves the next message to the person.
        if outcome == Outcome::Done
            && self.open == Some(chat)
            && !self.questions.contains_key(&chat)
        {
            self.send_waiting(now);
        }
    }

    fn read_again(&mut self) {
        if let Some(session_id) = self.open {
            self.out
                .push(Order::App(AppCommand::SelectSession { session_id }));
        }
    }

    /// The run did not take it.
    fn not_given(&mut self, id: Uuid) {
        let asks = &self.asks;
        for note in self.notes.values_mut().flatten() {
            if note.id == id && asks.iter().any(|ask| Some(ask.run) == note.into) {
                // It waits for an answer, and takes the message after that.
                note.given = false;
                return;
            }
        }
        self.keep_for_later(id);
    }

    fn keep_for_later(&mut self, id: Uuid) {
        for note in self.notes.values_mut().flatten() {
            if note.id == id {
                (note.into, note.given) = (None, false);
                self.dirty.head = true;
            }
        }
    }

    fn workspace(&mut self, snapshot: &WorkspaceSnapshot) {
        let other = self
            .project
            .as_ref()
            .is_some_and(|project| project.id != snapshot.project.id);
        if other {
            self.leave();
            self.open = None;
            self.opened = false;
            self.live.clear();
            self.turns.clear();
            self.asks.clear();
            self.git = None;
            self.side.leave_project();
            self.leave_asides();
            self.goals.leave_project();
            self.skills.clear();
            self.compose = Compose::default();
            self.compose.turn();
        }
        self.project = Some(snapshot.project.clone());
        self.folders
            .opened(&snapshot.project.workspace_root.display().to_string());
        self.rows = snapshot
            .sessions
            .iter()
            .map(|session| Row {
                id: session.id,
                title: session.title.clone(),
                updated: ms(session.updated_at),
                pinned: session.pinned,
                archived: session.archived,
            })
            .collect();
        // Another window, a phone or a goal may choose a chat in the runtime. That does
        // not move this window.
        if !std::mem::replace(&mut self.opened, true) && self.making.is_none() {
            let is_there = |chat: &SessionId| {
                self.row(*chat)
                    .is_some_and(|row| !row.archived && !row.is_unused())
            };
            let active = snapshot.active_session_id;
            // The chat that was open last, unless the person came here for another.
            let wanted = match self.folders.wanted {
                None => active,
                Some(list::Wanted::Chat(chat)) => Some(chat),
                Some(list::Wanted::New) => None,
            };
            let wanted = wanted.filter(is_there);
            self.folders.wanted = None;
            self.open = wanted.filter(|chat| Some(*chat) == active);
            self.loading = self.open.is_some();
            self.compose.go(self.open);
            if let Some(chat) = wanted {
                self.open_chat(chat);
            }
        }
        self.find_unused();
        self.dirty.list = true;
        self.dirty.head = true;
    }

    /// The runtime takes the first chat nothing was written to for a new message.
    fn find_unused(&mut self) {
        let unused = |row: &&Row| !row.archived && row.is_unused();
        let unused = self.rows.iter().find(unused).map(|row| row.id);
        self.compose.set_unused(unused);
    }

    /// Builds the turns of stored messages, in order.
    fn stored(&mut self, snapshot: &ConversationSnapshot) -> Vec<Entry> {
        struct Part<'a> {
            entry: Entry,
            prompt: String,
            files: Vec<Attached>,
            skill: Option<String>,
            reply: Option<&'a argentum_domain::ConversationMessage>,
        }
        let mut parts: Vec<Part> = Vec::new();
        for message in &snapshot.messages {
            let at = match parts
                .iter()
                .rposition(|part| part.entry.run == message.run_id)
            {
                Some(at) => at,
                None => {
                    parts.push(Part {
                        entry: Entry {
                            run: message.run_id,
                            message: Some(message.id),
                            asked: ms(message.created_at),
                            profile: String::new(),
                            model: String::new(),
                            lost: false,
                            inherited: message.session_id != snapshot.session_id,
                        },
                        prompt: String::new(),
                        files: Vec::new(),
                        skill: None,
                        reply: None,
                    });
                    parts.len() - 1
                }
            };
            let part = &mut parts[at];
            match message.role {
                ConversationRole::User => {
                    if !part.prompt.is_empty() {
                        part.prompt.push_str("\n\n");
                    }
                    let (text, skill) = compose::parts(&message.text);
                    part.prompt.push_str(text);
                    part.skill = skill.map(str::to_owned).or(part.skill.take());
                    let files = snapshot
                        .attachments
                        .iter()
                        .filter(|file| file.message_id == message.id);
                    part.files.extend(files.map(|file| Attached {
                        meta: file.meta.clone(),
                        place: Place::Stored(message.id, file.ordinal),
                    }));
                }
                ConversationRole::Assistant => {
                    part.entry.profile.clone_from(&message.profile_id);
                    part.entry.model.clone_from(&message.model);
                    part.reply = Some(message);
                }
            }
        }
        for part in &parts {
            let run = part.entry.run;
            let watched = self.turns.contains_key(&run) && !self.holes.contains(&run);
            if watched || self.live.contains_key(&run) {
                continue;
            }
            self.holes.remove(&run);
            let traces: Vec<_> = snapshot
                .tool_traces
                .iter()
                .filter(|trace| trace.run_id == run)
                .collect();
            let told: Vec<_> = snapshot
                .steering
                .iter()
                .filter(|note| note.run_id == run)
                .collect();
            let mut turn = Stored {
                prompt: &part.prompt,
                reasoning: part.reply.map_or("", |reply| &reply.reasoning),
                text: part.reply.map_or("", |reply| &reply.text),
                traces: &traces,
                told: &told,
                outcome: match part.reply.map(|reply| reply.status) {
                    Some(ConversationMessageStatus::Complete) => Outcome::Done,
                    Some(ConversationMessageStatus::Failed) => Outcome::Failed,
                    Some(ConversationMessageStatus::Interrupted) | None => Outcome::Stopped,
                },
                seconds: part
                    .reply
                    .map_or(0, |reply| seconds(part.entry.asked, ms(reply.created_at))),
            }
            .turn();
            turn.files.clone_from(&part.files);
            turn.skill.clone_from(&part.skill);
            tie(&mut turn, run, &self.changes);
            self.turns.insert(run, Arc::new(turn));
        }
        parts.into_iter().map(|part| part.entry).collect()
    }

    fn conversation(&mut self, snapshot: &ConversationSnapshot) {
        let chat = snapshot.session_id;
        if self.open != Some(chat) {
            return;
        }
        let known: Vec<RunId> = self.entries.iter().map(|entry| entry.run).collect();
        let lost: Vec<_> = self
            .entries
            .iter()
            .filter(|entry| entry.lost)
            .cloned()
            .collect();
        let loaded = !std::mem::take(&mut self.loading) && !known.is_empty();
        // Checks of a goal are no messages, so they are not stored as such. The ones that
        // were watched stay after the run they came after.
        let is_check = |entry: &Entry| {
            let turn = self.turns.get(&entry.run);
            loaded && turn.is_some_and(|turn| turn.own == Some(Own::Check))
        };
        let checks: Vec<(RunId, Entry)> = self
            .entries
            .windows(2)
            .filter(|pair| is_check(&pair[1]))
            .map(|pair| (pair[0].run, pair[1].clone()))
            .collect();
        let mut entries = self.stored(snapshot);
        // Pages read before this one stay.
        let first = entries.first().map(|entry| entry.run).filter(|_| loaded);
        let at = first.and_then(|first| known.iter().position(|run| *run == first));
        self.has_older = match at {
            Some(at) if at > 0 => {
                entries.splice(0..0, self.entries.drain(..at));
                self.has_older
            }
            _ => snapshot.has_older,
        };
        for (before, check) in checks {
            let place = entries.iter().position(|entry| entry.run == before);
            if let Some(at) = place.filter(|_| entries.iter().all(|one| one.run != check.run)) {
                entries.insert(at + 1, check);
            }
        }
        self.entries = entries;
        self.undos_stored(&snapshot.undos);
        self.show_live(chat);
        for entry in lost {
            if self.entries.iter().all(|known| known.run != entry.run) {
                self.entries.push(entry);
            }
        }
        if let Some(usage) = usage(snapshot) {
            self.meters.insert(chat, usage);
        }
        self.marks_stored(snapshot);
        self.rewound(snapshot);
        self.planned(snapshot.plan.as_ref());
        self.recapped(snapshot.recap.as_ref());
        self.asked_stored(chat, &snapshot.questions);
        self.show_undos();
        // Nothing on screen moves when the last report only confirms what was seen.
        let same = loaded
            && self.entries.len() == known.len()
            && self
                .entries
                .iter()
                .zip(&known)
                .all(|(entry, run)| entry.run == *run);
        if same {
            self.dirty.changed.insert(self.entries.len() - 1);
        } else {
            self.dirty.all = true;
        }
        self.dirty.head = true;
        self.out.push(Order::App(AppCommand::LoadSessionChanges {
            session_id: chat,
        }));
    }

    fn older(&mut self, page: ConversationSnapshot) {
        self.asked_older = false;
        if self.open != Some(page.session_id) {
            return;
        }
        let mut entries = self.stored(&page);
        entries.retain(|entry| self.entries.iter().all(|known| known.run != entry.run));
        self.has_older = page.has_older && !entries.is_empty();
        self.dirty.older += entries.len();
        self.entries.splice(0..0, entries);
        self.dirty.changed = std::mem::take(&mut self.dirty.changed)
            .into_iter()
            .map(|ix| ix + self.dirty.older)
            .collect();
        self.add_marks(&page.compactions);
        self.show_undos();
    }

    /// A run another surface started shows here too.
    fn adopt(&mut self, run: RunId, now: i64) {
        if self.live.contains_key(&run) || self.turns.contains_key(&run) {
            return;
        }
        let Some((chat, prompt, began)) = self.strangers.pop_front() else {
            return;
        };
        self.live.insert(
            run,
            Live {
                task: None,
                chat: Some(chat),
                began: began.min(now),
                follow: Follow::default(),
            },
        );
        let (text, skill) = compose::parts(&prompt);
        let turn = Turn::new(text).with(Vec::new(), skill.map(str::to_owned));
        self.turns.insert(run, Arc::new(turn));
        if self.open == Some(chat) && !self.loading {
            let entry = self.fresh(run, began.min(now));
            self.entries.push(entry);
            self.dirty.changed.insert(self.entries.len() - 1);
        }
        self.dirty.list = true;
        self.dirty.head = true;
    }

    fn chat_of(&self, run: RunId) -> Option<SessionId> {
        self.live.get(&run).and_then(|live| live.chat).or_else(|| {
            self.entries
                .iter()
                .any(|entry| entry.run == run)
                .then_some(self.open)
                .flatten()
        })
    }

    fn event(&mut self, event: &AppEvent, now: i64) {
        self.side_event(event);
        self.goal_event(event, now);
        self.widget_event(event);
        match event {
            AppEvent::WorkspaceStateLoaded(snapshot) => self.workspace(snapshot),
            AppEvent::ConversationSnapshotLoaded(snapshot) => {
                let opens = self.loading && self.open == Some(snapshot.session_id);
                self.conversation(snapshot);
                if opens {
                    self.came_back(now);
                }
            }
            AppEvent::RecapChanged {
                session_id,
                recap,
                problem,
            } => self.recap_changed(*session_id, recap.as_ref(), problem.as_deref()),
            AppEvent::ActionUndoChanged { session_id, undo } => {
                self.undo_changed(*session_id, undo);
            }
            AppEvent::WorktreesChanged(worktrees) => self.trees_changed(worktrees),
            AppEvent::WorktreeBrought(brought) => self.changes_brought(brought),
            AppEvent::SessionForked(fork) => self.went_on(fork),
            AppEvent::SessionMetadataChanged {
                session_id,
                title,
                pinned,
                archived,
            } => {
                if let Some(row) = self.rows.iter_mut().find(|row| row.id == *session_id) {
                    row.title.clone_from(title);
                    (row.pinned, row.archived) = (*pinned, *archived);
                }
                self.find_unused();
                self.dirty.list = true;
                self.dirty.head = true;
            }
            AppEvent::SessionRowUpdated(row) => {
                let new = Row {
                    id: row.id,
                    title: row.title.clone(),
                    updated: ms(row.last_activity_at),
                    pinned: row.pinned,
                    archived: row.archived,
                };
                match self.rows.iter_mut().find(|known| known.id == row.id) {
                    Some(known) => *known = new,
                    None => self.rows.push(new),
                }
                self.find_unused();
                self.dirty.list = true;
                self.dirty.head = true;
            }
            AppEvent::TaskAccepted(task) => {
                let own = self.live.values().any(|live| live.task == Some(task.id));
                if !own {
                    self.strangers.push_back((
                        task.session_id,
                        task.prompt.clone(),
                        ms(task.created_at),
                    ));
                }
            }
            AppEvent::RunStatusChanged { run_id, lifecycle } => {
                self.adopt(*run_id, now);
                self.lifecycle(*run_id, *lifecycle, now);
            }
            AppEvent::RunError {
                run_id,
                message,
                code,
                ..
            } => {
                let coded = code.as_deref().map_or_else(
                    || message.clone(),
                    |code| tr!("{message} [{code}]", message, code),
                );
                let shown = match problem(&coded) {
                    known if known.text.contains('[') => problem(message),
                    known => known,
                };
                self.set_problem(*run_id, shown);
            }
            AppEvent::AssistantReasoningDelta { run_id, text } => {
                self.follow(*run_id, |follow, turn| follow.reasoning(turn, text));
            }
            AppEvent::AssistantDelta { run_id, text } => {
                self.follow(*run_id, |follow, turn| follow.text(turn, text));
            }
            AppEvent::ToolActivity {
                run_id,
                tool_call_id,
                text,
            } => {
                if let Some(live) = self.live.get_mut(run_id) {
                    live.follow.described(*tool_call_id, text);
                }
            }
            AppEvent::ToolStarted(trace) => {
                self.follow(trace.run_id, |follow, turn| follow.started(turn, trace));
            }
            AppEvent::ToolFinished(trace) => {
                self.follow(trace.run_id, |follow, turn| follow.finished(turn, trace));
                self.moved(self.chat_of(trace.run_id));
            }
            AppEvent::FileChangeRecorded(change) => {
                if self.open == Some(change.session_id)
                    && self.changes.iter().all(|known| known.id != change.id)
                {
                    self.changes.push(change.clone());
                    self.dirty.head = true;
                }
                if let Some(turn) = self.turns.get_mut(&change.run_id) {
                    tie(Arc::make_mut(turn), change.run_id, &self.changes);
                    self.touch(change.run_id);
                }
            }
            AppEvent::SessionChangesLoaded {
                session_id, files, ..
            } if self.open == Some(*session_id) => {
                self.changes.clone_from(files);
                for ix in 0..self.entries.len() {
                    let run = self.entries[ix].run;
                    let has = self.changes.iter().any(|change| change.run_id == run);
                    if let Some(turn) = self.turns.get_mut(&run).filter(|_| has) {
                        tie(Arc::make_mut(turn), run, &self.changes);
                        self.dirty.changed.insert(ix);
                    }
                }
                self.dirty.head = true;
            }
            AppEvent::UnifiedDiffLoaded(diff) => {
                let id = diff.file_change_id.to_string();
                let text = if diff.available {
                    diff.text.clone()
                } else {
                    trouble::plain(&diff.unavailable_reason)
                };
                for ix in 0..self.entries.len() {
                    if let Some(turn) = self.turns.get_mut(&self.entries[ix].run) {
                        if turn.has_record(&id) {
                            Arc::make_mut(turn).lines(&id, &text);
                            self.dirty.changed.insert(ix);
                        }
                    }
                }
            }
            AppEvent::SteeringChanged(status) => {
                let id = status.entry_id;
                match status.lifecycle {
                    SteeringLifecycle::Pending => {}
                    SteeringLifecycle::Included => {
                        let notes = self.notes.entry(status.session_id).or_default();
                        if let Some(at) = notes.iter().position(|note| note.id == id) {
                            let text = notes.remove(at).text;
                            self.follow(status.run_id, |follow, turn| {
                                follow.told(turn, &id.to_string(), &text);
                            });
                            self.dirty.head = true;
                        }
                    }
                    SteeringLifecycle::NotApplied => self.keep_for_later(id),
                }
            }
            AppEvent::ApprovalRequested(request)
                if self.is_own_restore(&request.tool_id, &request.target) => {}
            AppEvent::ApprovalRequested(request) => {
                let chat = self.chat_of(request.run_id);
                if self.asks.iter().all(|ask| ask.id != request.id) {
                    self.asks.push(Ask::new(request, chat));
                }
                self.dirty.head = true;
                self.dirty.list = true;
            }
            AppEvent::ApprovalPreview {
                approval_id,
                changes,
                ..
            } => {
                if let Some(ask) = self.asks.iter_mut().find(|ask| ask.id == *approval_id) {
                    ask.show(changes.clone());
                    self.dirty.head = true;
                }
            }
            AppEvent::ApprovalResolved { approval_id, .. } => {
                let run = self.asks.iter().find(|ask| ask.id == *approval_id);
                let run = run.map(|ask| ask.run);
                self.asks.retain(|ask| ask.id != *approval_id);
                self.answered.remove(approval_id);
                if let Some(run) = run {
                    self.give_notes(run);
                    self.moved(self.chat_of(run));
                }
                self.dirty.head = true;
                self.dirty.list = true;
            }
            AppEvent::QuestionAsked {
                run_id,
                question,
                choices,
                questions,
            } => {
                let all = questions::recorded(question, choices, questions);
                let text = questions::in_chat(&all);
                let asked = self.chat_of(*run_id).zip(Question::new(*run_id, all));
                if let Some((chat, question)) = asked {
                    self.questions.insert(chat, question);
                    self.change(*run_id, Change::Asks(text));
                    self.dirty.head = true;
                    self.dirty.list = true;
                }
            }
            // The runtime reports its own stages first. Only the agent's plan is one.
            AppEvent::PlanUpdated { run_id, steps }
                if steps.iter().all(|step| step.id.starts_with("stage-")) =>
            {
                if let Some(chat) = self.chat_of(*run_id) {
                    self.plans.insert(chat, steps.clone());
                    self.dirty.head = true;
                }
            }
            AppEvent::ModelUsageUpdated {
                session_id,
                run_id,
                profile_id,
                model,
                usage,
            } => {
                self.meters.insert(*session_id, usage.clone());
                self.was_measured(*session_id);
                if let Some(entry) = self.entries.iter_mut().find(|entry| entry.run == *run_id) {
                    entry.profile.clone_from(profile_id);
                    entry.model.clone_from(model);
                }
                self.moved(Some(*session_id));
                self.dirty.head = true;
            }
            AppEvent::ProviderProfilesSnapshot { profiles } => {
                self.profiles.clone_from(profiles);
                self.dirty.head = true;
            }
            AppEvent::ProviderModelsSnapshot {
                provider_id,
                models,
                source,
                ..
            } => {
                self.lists.insert(provider_id.clone(), models.clone());
                self.unlisted.remove(provider_id);
                self.kept_list =
                    (*source == ProviderCatalogSource::Cached).then(|| provider_id.clone());
                self.dirty.head = true;
            }
            AppEvent::SessionModelChanged {
                session_id,
                profile_id,
                model,
            } => {
                match model {
                    Some(model) => {
                        self.own_models
                            .insert(*session_id, (profile_id.clone(), model.clone()));
                    }
                    None => {
                        self.own_models.remove(session_id);
                    }
                }
                self.dirty.head = true;
            }
            AppEvent::SessionListLoaded(list) if list.query == self.sought => {
                self.messages = list
                    .rows
                    .iter()
                    .filter_map(|row| Some((row.id, row.matched_text.clone()?)))
                    .collect();
                self.dirty.head = true;
            }
            AppEvent::DraftsLoaded { drafts } => {
                self.compose.load(drafts);
                self.dirty.head = true;
            }
            AppEvent::SkillCatalogSnapshot { skills, .. } => {
                self.skills = skills
                    .iter()
                    .filter(|skill| skill.valid)
                    .map(|skill| Skill {
                        name: skill.name.clone(),
                        about: skill.description.clone(),
                    })
                    .collect();
                self.skills.sort_by(|one, other| one.name.cmp(&other.name));
                self.dirty.head = true;
            }
            AppEvent::UiPreferencesLoaded { preferences, .. } => {
                self.preferences = (**preferences).clone();
                self.dirty.head = true;
                self.dirty.list = true;
            }
            AppEvent::ProviderBudgetSnapshot {
                profile_id, budget, ..
            } => {
                match budget {
                    Some(budget) => self.limits.insert(profile_id.clone(), budget.clone()),
                    None => self.limits.remove(profile_id),
                };
                self.dirty.head = true;
            }
            AppEvent::HarnessSnapshotLoaded(snapshot) => {
                self.mode = Mode::SCALE
                    .iter()
                    .chain(&Mode::MORE)
                    .chain(&[Mode::Custom])
                    .copied()
                    .find(|mode| mode.id() == snapshot.selected_execution_profile_id);
                self.dirty.head = true;
            }
            AppEvent::ProviderUsageLoaded { rows, projects, .. } => {
                self.projects.clone_from(projects);
                self.folders.keep(projects);
                self.dirty.list = true;
                self.month = rows
                    .iter()
                    .map(|row| {
                        (
                            row.profile_id.clone(),
                            (row.month_tokens, row.monthly_limit),
                        )
                    })
                    .collect();
                self.dirty.head = true;
            }
            AppEvent::BrowserPageLoaded(page) => self.take_page(page),
            AppEvent::Error { message, .. } => {
                self.dirty.head = true;
                if let Some(provider) = self.kept_list.take() {
                    self.unlisted.insert(provider, message.clone());
                    return;
                }
                let mut notice = problem(message);
                if self.failed.is_none() {
                    // Without the order there is nothing to try again.
                    notice.act = notice.act.filter(|act| *act != Act::TryAgain);
                }
                self.notice = Some(notice);
            }
            _ => {}
        }
    }

    fn lifecycle(&mut self, run: RunId, lifecycle: TaskLifecycle, now: i64) {
        let Some(live) = self.live.get(&run) else {
            return;
        };
        let (chat, began) = (live.chat, live.began);
        let outcome = match lifecycle {
            TaskLifecycle::Complete => Outcome::Done,
            TaskLifecycle::Failed => Outcome::Failed,
            TaskLifecycle::Cancelled | TaskLifecycle::Interrupted => Outcome::Stopped,
            _ => {
                let waits = lifecycle == TaskLifecycle::WaitingForApproval;
                self.change(run, Change::Waiting(waits));
                return;
            }
        };
        self.change(run, Change::Ended(outcome, seconds(began, now)));
        self.over(run, chat, outcome, now);
    }
}

/// Ties what was recorded of a run to its turn: to its edits, and as the files it left.
fn tie(turn: &mut Turn, run: RunId, changes: &[FileChangeRecord]) {
    let own = || changes.iter().filter(move |change| change.run_id == run);
    let mut edits = own()
        .filter(|change| change.origin == FileChangeOrigin::ToolCall)
        .peekable();
    if edits.peek().is_some() {
        record(turn, edits);
        turn.left = Some(changed(own()));
    }
}

impl Note {
    fn message(self) -> Message {
        Message {
            text: self.text,
            files: self.files,
            skill: self.skill,
        }
    }
}

/// The runtime names a chat after its first message. Until then it has this title.
pub fn is_unused(title: &str) -> bool {
    matches!(title.trim(), "" | "New session")
}

impl Row {
    pub fn name(&self) -> &str {
        if self.is_unused() {
            tr!("New chat")
        } else {
            self.title.trim()
        }
    }

    /// Nothing was written to it yet.
    fn is_unused(&self) -> bool {
        is_unused(&self.title)
    }
}

/// The last request of a chat, for the ring.
fn usage(snapshot: &ConversationSnapshot) -> Option<ModelUsage> {
    let last = snapshot.messages.iter().rev();
    let last = last.clone().find(|message| message.usage.is_some())?;
    let mut all = snapshot
        .messages
        .iter()
        .rev()
        .filter_map(|message| message.usage.as_ref());
    // Older messages were summed up since, so the next request is smaller.
    let since = snapshot
        .compactions
        .iter()
        .rev()
        .find(|mark| mark.run_id != Some(last.run_id) && mark.created_at >= last.created_at);
    let mut last = all.next()?.clone();
    if let Some(after) = since.and_then(|mark| mark.after_tokens) {
        last.total_tokens = after;
    }
    if last.context_window_tokens.is_none() {
        last.context_window_tokens = all.find_map(|usage| usage.context_window_tokens);
    }
    Some(last)
}

/// "now", "5m", "3h", "Mon", "Dec 3": how long ago, at a glance.
pub fn ago(then: i64, now: i64, offset_seconds: i32) -> String {
    let minutes = (now - then).max(0) / 60_000;
    let day = |at: i64| (at / 1000 + i64::from(offset_seconds)).div_euclid(86_400);
    match (minutes, day(now) - day(then)) {
        (0, _) => tr!("now").to_owned(),
        (1..=59, _) => tr!("{minutes}m", minutes),
        (_, 0) => tr!("{hours}h", hours = minutes / 60),
        (_, days) => {
            let Ok(date) =
                time::OffsetDateTime::from_unix_timestamp(then / 1000 + i64::from(offset_seconds))
            else {
                return String::new();
            };
            if days < 7 {
                say::weekday(date.weekday()).to_owned()
            } else {
                tr!(
                    "{month} {day}",
                    month = say::month(date.month()),
                    day = date.day()
                )
            }
        }
    }
}

/// The heading a chat stands under.
pub fn group(row: &Row, now: i64, offset_seconds: i32) -> &'static str {
    if row.pinned {
        return tr!("Pinned");
    }
    let day = |at: i64| (at / 1000 + i64::from(offset_seconds)).div_euclid(86_400);
    match day(now) - day(row.updated) {
        ..=0 => tr!("Today"),
        1 => tr!("Yesterday"),
        2..=6 => tr!("This week"),
        _ => tr!("Earlier"),
    }
}

#[cfg(test)]
mod tests;
