// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Work the window asks for that is not one command of the runtime: keys, local
//! models, updates, voices, paired devices, and what this computer knows of itself.
//!
//! Only the owner's window can ask for any of it. No tool and no model can.

use std::{collections::BTreeMap, fmt, path::PathBuf};

use argentum_domain::{
    added::AddedState, session_work::SessionWork, summary_ask::SummaryAsk, FileChangeId, SessionId,
    SessionModelUsage,
};

use crate::{
    desk::{Earlier, Found, Heard, Returned},
    market::{Item, Sign},
    panel::Filled,
    voice::{Manner, OwnVoice, Spoken, Trouble},
};

/// Something typed that must not be shown again, not even by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    /// Only for the place that keeps it.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(tr!("Secret"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Keeps the key of a provider in the secure store of the system.
    SaveKey {
        provider: String,
        key: Secret,
    },
    RemoveKey {
        provider: String,
    },
    /// Adds a provider from the list, with its key where it needs one.
    AddProvider {
        preset: String,
        key: Option<Secret>,
    },
    /// Signs in to a plan with the browser. Nothing of it passes through the window.
    SignIn {
        provider: String,
    },
    LeaveSignIn,
    SignOut {
        provider: String,
    },
    /// Removes a provider, and its key when no other project needs it.
    RemoveProvider {
        provider: String,
    },
    AddSource {
        address: String,
        key: Option<Secret>,
    },
    RemoveSource {
        id: String,
    },
    /// The token for models on Hugging Face that ask for one.
    SaveToken {
        token: Secret,
    },
    RemoveToken,

    // Models on this computer
    LoadLocal,
    SetLocal {
        key: &'static str,
        value: String,
    },
    LoadEngine,
    /// Checks a model and the engine, and says how it would start.
    CheckModel {
        name: String,
    },
    /// Starts what was checked last. This is the owner's yes to exactly that.
    StartModel,
    /// Lets go of a check or a start.
    LeaveModel,
    StopModel,
    /// Times one fixed prompt on the model that runs.
    MeasureSpeed,
    LeaveSpeed,
    /// Deletes the file of a model.
    DeleteModel {
        name: String,
    },

    // The Marketplace
    /// Gets llama.cpp, or its newer version.
    GetEngine,
    RemoveEngine,
    /// Gets a model file from Hugging Face. `item` is what it belongs to in the list.
    GetModel {
        item: String,
        repo: String,
        file: String,
        /// The checksum the list has for it. Empty where it only comes from there.
        sha256: String,
        /// The checksum of what lets it read pictures. Nothing gets it for text only.
        pictures: Option<String>,
    },
    /// Takes away what lets a model read pictures. The model stays.
    LeavePictures {
        item: String,
        file: String,
    },
    /// Puts a server or a skill in its place. With `on` its access was read and agreed to.
    PutItem {
        item: Box<Item>,
        variant: String,
        key: Option<Secret>,
        /// The tools the agent does not see.
        left_out: Vec<String>,
        on: bool,
    },
    TurnOff {
        item: String,
    },
    RemoveItem {
        item: String,
    },
    /// Stops what is under way for an item.
    LeaveItem {
        item: String,
    },
    SaveItemKey {
        item: String,
        key: Secret,
    },
    RemoveItemKey {
        item: String,
    },
    SetTools {
        item: String,
        left_out: Vec<String>,
    },
    SaveSearchKey {
        service: String,
        key: Secret,
    },
    RemoveSearchKey {
        service: String,
    },
    /// The servers and skills that are here, and what this project shows about itself.
    LoadAdded,
    /// Looks for models on Hugging Face.
    FindModels {
        text: String,
    },
    LookAtModel {
        repo: String,
    },

    LoadFacts,

    // The panel beside a chat
    /// What the runs of a chat did, and when.
    LoadWork {
        chat: SessionId,
    },
    /// What the next request would hold.
    LoadContext {
        chat: SessionId,
    },
    /// Everything that happened to a file from its first change to its last.
    LoadChange {
        first: FileChangeId,
        last: FileChangeId,
    },
    /// Puts back exactly the files the owner said yes to.
    PutBack {
        files: Vec<Earlier>,
    },
    /// Files with these letters in their path, where the chat works.
    FindFiles {
        chat: Option<SessionId>,
        text: String,
    },
    /// Sums up messages of a chat now.
    SumUp {
        chat: SessionId,
        ask: SummaryAsk,
    },
    /// Writes a chat into a file the owner chose, without saved keys.
    Export {
        chat: SessionId,
        path: PathBuf,
    },
    /// Asks the model of a chat something that stays out of it. `earlier` are the
    /// questions and answers before this one.
    Ask {
        chat: SessionId,
        id: u64,
        earlier: Vec<(String, String)>,
        question: String,
    },
    /// Stops the answer.
    LeaveAsk {
        chat: SessionId,
    },

    // Speaking and listening. Each start has a number, and its reports carry it.
    LoadVoices,
    /// Writes down what is said until it is told to stop.
    Dictate {
        id: u64,
    },
    /// Hands over every sentence as it ends, until it is told to stop.
    TalkLive {
        id: u64,
    },
    StopListening,
    /// Live talk does not hear what is read.
    ReadAloud {
        id: u64,
        text: String,
        manner: Manner,
    },
    StopReading,
    /// Loads the voice, so that its first word comes sooner.
    PrepareVoice(Manner),
    /// Gets Argentum's own voice and uses it from then on.
    GetVoice,
    LeaveVoice,
    RemoveVoice,

    // Updates
    CheckUpdate,
    GetUpdate,
    InstallUpdate,

    // Devices
    LoadDevices,
    /// Lets paired devices control Argentum until it is turned off or closed.
    LetDevices(bool),
    WaitForDevice,
    FindDevice {
        address: String,
    },
    /// Both devices showed the same number.
    KeepDevice {
        name: String,
    },
    LeavePairing,
    ForgetDevice {
        id: String,
    },
}

impl Job {
    /// Whether it is about an item of the Marketplace, whose page says why it failed.
    pub const fn of_item(&self) -> bool {
        matches!(
            self,
            Self::GetEngine
                | Self::RemoveEngine
                | Self::GetModel { .. }
                | Self::LeavePictures { .. }
                | Self::PutItem { .. }
                | Self::TurnOff { .. }
                | Self::RemoveItem { .. }
                | Self::LeaveItem { .. }
                | Self::SaveItemKey { .. }
                | Self::RemoveItemKey { .. }
                | Self::SetTools { .. }
                | Self::SaveSearchKey { .. }
                | Self::RemoveSearchKey { .. }
                | Self::LoadAdded
                | Self::FindModels { .. }
                | Self::LookAtModel { .. }
        )
    }

    /// What the job says when it worked and there is something to say.
    pub fn done(&self) -> Option<&'static str> {
        match self {
            Self::SaveKey { .. } => Some(tr!("Key saved")),
            Self::RemoveKey { .. } => Some(tr!("Key removed")),
            Self::SignOut { .. } => Some(tr!("Signed out")),
            Self::AddProvider { .. } => Some(tr!("Provider added")),
            Self::RemoveProvider { .. } => Some(tr!("Provider removed")),
            Self::AddSource { .. } => Some(tr!("Source added")),
            Self::RemoveSource { .. } => Some(tr!("Source removed")),
            Self::SaveToken { .. } => Some(tr!("Token saved")),
            Self::RemoveToken => Some(tr!("Token removed")),
            Self::RemoveItemKey { .. } | Self::RemoveSearchKey { .. } => Some(tr!("Key removed")),
            Self::SaveSearchKey { .. } => Some(tr!("Key saved")),
            Self::KeepDevice { .. } => Some(tr!("Paired")),
            Self::ForgetDevice { .. } => Some(tr!("Forgotten")),
            _ => None,
        }
    }
}

/// How well a model fits in the memory of this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    Graphics,
    Shared,
    Processor,
    TooLarge,
}

impl Fit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Graphics => tr!("Fits the graphics memory"),
            Self::Shared => tr!("Partly on the processor"),
            Self::Processor => tr!("On the processor"),
            Self::TooLarge => tr!("Too large for this computer"),
        }
    }
}

/// A model file that can be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalModel {
    /// The name of its file.
    pub name: String,
    pub bytes: u64,
    /// The size of what lets it read pictures. Nothing when it reads text only.
    pub pictures: Option<u64>,
    /// The context it starts with, in tokens.
    pub context: u32,
    pub fit: Fit,
}

impl LocalModel {
    /// What it takes on the disk with all that belongs to it.
    pub fn size(&self) -> u64 {
        self.bytes + self.pictures.unwrap_or_default()
    }
}

/// llama.cpp and the models beside it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    /// Empty when it is not installed.
    pub version: Option<String>,
    pub models: Vec<LocalModel>,
    pub running: Option<String>,
    /// How the files of the Marketplace would run here, by the name of the file.
    pub fits: BTreeMap<String, Fit>,
}

/// How fast the model that runs answers on this computer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    #[default]
    Unknown,
    Measuring,
    Is {
        /// Tokens in ten seconds.
        tenths: u64,
        /// None where it is not known where the file came from.
        report: Option<SpeedReport>,
    },
}

/// A speed for the list of the project. The owner sends it from their browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeedReport {
    /// Everything it says.
    pub facts: Vec<(&'static str, String)>,
    /// The form with those facts filled in.
    pub address: String,
}

/// What is being done with an item of the Marketplace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Adding,
    Downloading,
    /// Compares a download with its checksum.
    Checking,
    /// Connects to a server and asks for its tools.
    Starting,
    Removing,
}

impl Step {
    pub fn label(self) -> &'static str {
        match self {
            Self::Adding => tr!("Adding"),
            Self::Downloading => tr!("Downloading"),
            Self::Checking => tr!("Checking"),
            Self::Starting => tr!("Starting"),
            Self::Removing => tr!("Removing"),
        }
    }
}

/// A skill that was in the project before anybody added it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSkill {
    /// The name of its folder.
    pub name: String,
    pub about: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub items: Vec<AddedState>,
    pub skills: Vec<ProjectSkill>,
    pub signs: Vec<Sign>,
}

/// A model as a search on Hugging Face lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundModel {
    /// Owner and name.
    pub repo: String,
    pub license: String,
    /// Whether it asks for a token first.
    pub gated: bool,
    /// Whether it reads pictures. Nothing where its page does not say.
    pub pictures: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFile {
    /// Its size as people call it, such as Q4_K_M.
    pub name: String,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub fit: Fit,
    /// What it needs besides, to read pictures.
    pub pictures: Option<PicturePart>,
}

/// The file beside a model that lets it read pictures.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PicturePart {
    pub bytes: u64,
    pub sha256: String,
}

/// The files of a model on Hugging Face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFacts {
    pub repo: String,
    pub license: String,
    pub files: Vec<ModelFile>,
}

/// The local model that is in the memory of this computer, or on its way there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InMemory {
    pub model: String,
    pub loading: bool,
    /// How much memory it takes, where that is known.
    pub bytes: Option<u64>,
}

/// Where the start of a local model stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Idle,
    Checking(String),
    /// Waits for the owner. The facts say exactly what would run.
    Asks {
        name: String,
        facts: Vec<(&'static str, String)>,
    },
    Starting(String),
    Stopping,
    Failed(String),
}

/// Where a sign-in with the browser stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SignIn {
    #[default]
    Idle,
    /// The browser is open.
    Waiting,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Update {
    #[default]
    Unknown,
    Checking,
    Current,
    Found {
        version: String,
        page: String,
        /// Why it has to be installed by hand, if it does.
        by_hand: Option<String>,
    },
    /// In percent.
    Loading(u8),
    /// Downloaded and checked.
    Ready(String),
    /// In its place. It starts when this window is closed.
    Installed,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub paired: Vec<Device>,
    /// Where paired devices reach this one, while they may.
    pub open_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pairing {
    #[default]
    Idle,
    /// The other device has to connect to this address.
    Waiting(String),
    Connecting,
    /// Both devices show this number, and the owner compares them.
    Compare {
        number: String,
        other: String,
    },
    Failed(String),
}

/// What came of a job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// The fine tuning of local models, as it is stored.
    Local(BTreeMap<String, String>),
    Engine(Engine),
    InMemory(Option<InMemory>),
    Start(Start),
    Speed(Speed),
    SignIn(SignIn),
    /// Whether a token for Hugging Face is kept.
    Token(bool),
    /// Name and value of what is known about this computer and this program.
    Facts(Vec<(String, String)>),
    Work {
        chat: SessionId,
        work: Result<Box<SessionWork>, String>,
    },
    Context {
        chat: SessionId,
        filled: Result<Filled, String>,
        used: Vec<SessionModelUsage>,
    },
    Change {
        first: FileChangeId,
        last: FileChangeId,
        lines: Result<String, String>,
    },
    Returned(Returned),
    /// The files of a chat went back with its messages, or returned with them.
    WentBack {
        chat: SessionId,
        files: Returned,
    },
    FoundFiles(Found),
    /// Older messages were summed up, or why not.
    SummedUp {
        chat: SessionId,
        why: Option<String>,
    },
    /// What the model says to a question on the side.
    Aside {
        chat: SessionId,
        id: u64,
        heard: Heard,
    },
    Voices(Vec<String>),
    /// Nothing where this computer cannot speak with it.
    OwnVoice(Option<OwnVoice>),
    /// What was dictated.
    Dictated {
        id: u64,
        words: Result<String, Trouble>,
    },
    /// A sentence of live talk.
    Phrase {
        id: u64,
        said: Spoken,
    },
    TalkEnded {
        id: u64,
        trouble: Option<Trouble>,
    },
    ReadOut {
        id: u64,
        trouble: Option<Trouble>,
    },
    Update(Update),
    Devices(Devices),
    Pairing(Pairing),
    Added(Added),
    /// The search services whose key is saved.
    SearchKeys(Vec<String>),
    /// How far an item of the Marketplace is.
    Coming {
        item: String,
        step: Step,
        done: u64,
        /// Nothing where it is not known.
        total: u64,
    },
    Found {
        text: String,
        models: Vec<FoundModel>,
    },
    Model(ModelFacts),
    /// A chat is in the file, or why it is not.
    Exported {
        path: PathBuf,
        trouble: Option<String>,
    },
    /// Something the owner should know beside that a job is done.
    Note(String),
    Done(Job),
    Failed {
        job: Job,
        why: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_never_written_out() {
        let secret = || Secret::new("sk-very-secret");
        for job in [
            Job::SaveKey {
                provider: "deepseek".into(),
                key: secret(),
            },
            Job::AddProvider {
                preset: "deepseek".into(),
                key: Some(secret()),
            },
            Job::AddSource {
                address: "https://limits.example.com".into(),
                key: Some(secret()),
            },
            Job::SaveToken { token: secret() },
            Job::SaveSearchKey {
                service: "tavily".into(),
                key: secret(),
            },
            Job::SaveItemKey {
                item: "server.github".into(),
                key: secret(),
            },
            Job::PutItem {
                item: Box::new(crate::market::catalog().remove(0)),
                variant: "remote".into(),
                key: Some(secret()),
                left_out: Vec::new(),
                on: true,
            },
        ] {
            let failed = Report::Failed {
                job: job.clone(),
                why: "The store is locked".into(),
            };
            for shown in [format!("{job:?}"), format!("{failed:#?}")] {
                assert!(!shown.contains("very"), "{shown}");
            }
        }
    }
}
