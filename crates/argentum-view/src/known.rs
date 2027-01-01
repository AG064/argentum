// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is stored, as the runtime reports it, for the pages that show and change it.
//!
//! Pages read the values here. A change is made in the [`Book`] first, and
//! [`Known::store`] turns what differs into commands. So setting, undoing, resetting
//! and putting a theme on all take one way, and nothing is written that was not read
//! before.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use argentum_domain::{
    code::CodeServer,
    context_budget::ModelBudget,
    helpers::{SETTING_AT_ONCE, SETTING_MODEL},
    hooks::AgentHook,
    imports::{ImportItemView, ImportResultView},
    is_supported_hosted_credential_provider_id,
    learning::LearningState,
    memory::MemoryNote,
    model_inputs::ModelInput,
    model_names::{short_model_name, short_model_name_among},
    model_tiers::{ChosenModel, ModelStep, ModelTier, ModelTierSettings},
    modules::ModuleSettings,
    modules::{
        is_module_capability, SearchService, VoiceChoice, HELPERS, IMAGES, READ_ALOUD,
        SETTING_ALLOW_LOCAL_ADDRESSES, SETTING_EVERY_REPLY, SETTING_IMAGE_MODELS,
        SETTING_SEARCH_ADDRESS, SETTING_VOICE, SETTING_VOICE_PITCH, SETTING_VOICE_SPEED, WEB_FETCH,
        WEB_REQUEST, WEB_SEARCH,
    },
    recap::RecapAfter,
    run_budget::{CompactPoint, RunBudget},
    tool_limits::ToolLimitOverrides,
    usage_settings::{StatusBarItem, UsageSettings, UsageSourceReading},
    widgets::KeptWidget,
    worktrees::Worktrees,
    AppCommand, AppEvent, HarnessAvailability, HarnessCapabilityState, HarnessSnapshot,
    ProjectOverview, ProviderKind, ProviderPresetSummary, ProviderProfile, ProviderUsageRow,
    RecordLine, RunId, StandingApproval, SurfaceId, ThinkingMode, UiChangeSource, UiPatch,
    UiPreferences, UsageDayRow, UsageReport, VerificationRunnerInspection,
    VerificationRunnerReview,
};

use crate::{
    access::Mode,
    desk::{News, Order, Provider},
    jobs::{Devices, Engine, InMemory, Job, Pairing, Report, SignIn, Speed, Start, Update},
    settings::{find, look_change, Book, By, Place, Value, SETTINGS},
    takes::Takes,
    voice::OwnVoice,
};

mod allowed;
mod left;
mod server;
mod spent;

pub use allowed::Check;
pub use left::{standing, Left, Standing};
pub use server::{host, own_server, room};
pub use spent::{Account, Day, Share, Spent};

/// Stored corrections and what came of the last comparison.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Learning {
    pub state: LearningState,
    /// Model requests the next comparison can take at most.
    pub most_requests: u64,
    pub notice: Option<String>,
    pub refused: bool,
    pub operation: Option<RunId>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imports {
    pub items: Vec<ImportItemView>,
    pub problems: Vec<String>,
    pub results: Vec<ImportResultView>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limits {
    pub tools: ToolLimitOverrides,
    /// Given when Argentum was started. These win until it closes.
    pub forced: ToolLimitOverrides,
    pub run: RunBudget,
}

/// A provider's connection, as the last test found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tested {
    pub works: bool,
    pub detail: String,
}

/// How much a model on this computer may hold.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub tokens: u32,
    pub choices: Vec<u32>,
}

/// Everything is `None` or empty until the runtime said it.
#[derive(Clone, Debug, Default)]
pub struct Known {
    /// Values that went out to be stored. A report from before that must not bring an
    /// older one back.
    sent: BTreeMap<&'static str, Value>,
    /// The same for changes of the look, oldest first.
    worn: Vec<UiPatch>,
    preferences: Option<UiPreferences>,
    harness: Option<HarnessSnapshot>,
    modules: Option<ModuleSettings>,
    tiers: Option<ModelTierSettings>,
    /// The model that makes plans, once it is known.
    planner: Option<Option<ChosenModel>>,
    recap_after: Option<RecapAfter>,
    /// Which chats work in a worktree, and whether new ones do.
    pub worktrees: Option<Worktrees>,
    limits: Option<Limits>,
    /// The models whose chats are summarized at a percentage of their own.
    compact_at: Vec<CompactPoint>,
    usage: Option<UsageSettings>,
    local: Option<BTreeMap<String, String>>,
    preset: Option<Option<String>>,
    /// The preset this computer suits.
    pub suggested_preset: String,
    pub profiles: Vec<ProviderProfile>,
    /// The connected providers with their models, for choosing.
    pub providers: Vec<Provider>,
    pub presets: Vec<ProviderPresetSummary>,
    pub keys: BTreeMap<String, bool>,
    pub tested: BTreeMap<String, Tested>,
    /// The providers whose connection was tried. The others say that they are not
    /// connected only because nobody asked.
    tried: BTreeSet<String>,
    /// What a server of the owner can hold, by its profile.
    pub budgets: BTreeMap<String, ModelBudget>,
    pub rooms: BTreeMap<String, Room>,
    pub sign_in: SignIn,
    pub reports: BTreeMap<String, (Option<UsageReport>, String)>,
    reads: left::Reads,
    pub rows: Vec<ProviderUsageRow>,
    days: Vec<UsageDayRow>,
    pub projects: Vec<ProjectOverview>,
    pub readings: Vec<UsageSourceReading>,
    pub memory: Vec<MemoryNote>,
    pub widgets: Vec<KeptWidget>,
    pub hooks: Vec<AgentHook>,
    /// The language servers, and which of them are on this computer.
    pub code_servers: Vec<CodeServer>,
    pub learning: Option<Learning>,
    runners: Vec<VerificationRunnerInspection>,
    pub review: Option<VerificationRunnerReview>,
    standing: Vec<StandingApproval>,
    pub imports: Option<Imports>,
    pub instructions: Vec<RecordLine>,
    pub instructions_error: String,
    pub facts: Vec<(String, String)>,
    pub engine: Engine,
    /// Whether it was read what of the engine is here.
    pub(crate) engine_read: bool,
    /// The local model that takes memory now, whatever model a chat uses.
    pub in_memory: Option<InMemory>,
    pub start: Start,
    pub speed: Speed,
    pub token: bool,
    pub voices: Vec<String>,
    /// Argentum's own voice, where this computer can speak with it.
    pub own_voice: Option<OwnVoice>,
    pub update: Update,
    devices: Option<Devices>,
    pub pairing: Pairing,
}

/// What a report changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Took {
    /// Something a page shows.
    pub shown: bool,
    /// Values of settings, and who changed them.
    pub values: Option<By>,
}

const NOTHING: Took = Took {
    shown: false,
    values: None,
};
const SHOWN: Took = Took {
    shown: true,
    values: None,
};
const VALUES: Took = Took {
    shown: true,
    values: Some(By::Elsewhere),
};

/// The steps that can have a model of their own.
const STEPS: [(&str, ModelStep); 4] = [
    ("models.planning", ModelStep::Planning),
    ("models.editing", ModelStep::Editing),
    ("models.summaries", ModelStep::Summaries),
    ("models.titles", ModelStep::Titles),
];

/// Settings of modules: the setting, and where it is kept.
const MODULES: [(&str, &str, &str); 8] = [
    ("models.helpers", HELPERS.id, SETTING_MODEL),
    ("models.helpers-at-once", HELPERS.id, SETTING_AT_ONCE),
    ("models.images", IMAGES.id, SETTING_IMAGE_MODELS),
    ("web.search-address", WEB_SEARCH.id, SETTING_SEARCH_ADDRESS),
    ("voice.name", READ_ALOUD.id, SETTING_VOICE),
    ("voice.speed", READ_ALOUD.id, SETTING_VOICE_SPEED),
    ("voice.pitch", READ_ALOUD.id, SETTING_VOICE_PITCH),
    ("voice.every-reply", READ_ALOUD.id, SETTING_EVERY_REPLY),
];

/// What a setting of a module is while nothing was chosen.
fn usual(key: &str) -> &'static str {
    match key {
        SETTING_AT_ONCE => "3",
        _ => "",
    }
}

const REMOTE: &str = "devices.remote";
const LOCAL_ADDRESSES: &str = "web.local-addresses";
/// One switch for all that open web addresses.
const REACHES: [&str; 3] = [WEB_FETCH.id, WEB_SEARCH.id, WEB_REQUEST.id];

/// The fine tuning of local models.
const LOCAL: [(&str, &str); 6] = [
    ("local.kv-cache", "kv-cache"),
    ("local.flash-attention", "flash-attention"),
    ("local.temperature", "temperature"),
    ("local.top-p", "top-p"),
    ("local.top-k", "top-k"),
    ("local.repeat-penalty", "repeat-penalty"),
];

/// A model is chosen together with its provider. The ID of a provider has no slash.
pub fn choice(provider: &str, model: &str) -> String {
    format!("{provider}/{model}")
}

fn chosen(value: &str) -> Option<(&str, &str)> {
    value
        .split_once('/')
        .filter(|(provider, model)| !provider.is_empty() && !model.is_empty())
}

fn surface(id: &str) -> Option<SurfaceId> {
    id.strip_prefix("shown.").and_then(SurfaceId::from_id)
}

fn bar(id: &str) -> Option<StatusBarItem> {
    id.strip_prefix("bar.").and_then(StatusBarItem::from_id)
}

/// Puts a value in its place and says whether it was another one.
fn put<T: PartialEq>(place: &mut T, value: T) -> bool {
    let other = *place != value;
    *place = value;
    other
}

/// Whether a report can hold values of settings.
fn holds_values(news: &News) -> bool {
    match news {
        News::Event(event) => matches!(
            **event,
            AppEvent::UiPreferencesLoaded { .. }
                | AppEvent::HarnessSnapshotLoaded(_)
                | AppEvent::ModuleSettingsSnapshot { .. }
                | AppEvent::ModelTiersLoaded { .. }
                | AppEvent::WorktreesChanged(_)
                | AppEvent::LimitsLoaded { .. }
                | AppEvent::UsageSettingsLoaded { .. }
                | AppEvent::LocalPresetsLoaded { .. }
                | AppEvent::ProviderProfilesSnapshot { .. }
        ),
        News::Report(report) => matches!(report, Report::Local(_) | Report::Devices(_)),
        _ => false,
    }
}

impl Known {
    /// Whether a report brings a provider that someone added. Asked before it is taken.
    pub fn gains_provider(&self, news: &News) -> bool {
        let News::Event(event) = news else {
            return false;
        };
        let AppEvent::ProviderProfilesSnapshot { profiles } = &**event else {
            return false;
        };
        // The first list says what is there, not what came.
        !self.profiles.is_empty()
            && profiles.iter().any(|one| {
                // A model of this computer comes by itself when it has started.
                one.kind != ProviderKind::LocalLlamaCpp && self.profile(&one.id).is_none()
            })
    }

    /// Takes a report, and hands what it changed of the settings to the book. A change
    /// made here that is not stored yet stays.
    pub fn hear(&mut self, news: &News, book: &mut Book) -> Took {
        if !holds_values(news) {
            if matches!(news, News::Report(Report::Failed { .. })) {
                self.sent.clear();
            }
            return self.take_news(news);
        }
        let look = self.preferences.clone();
        let before = self.read();
        let took = self.take_news(news);
        // What this report says by itself.
        let mut said = Self::default();
        said.take_news(news);
        let mut values = said.read();
        values.retain(|(id, value)| match self.sent.get(id) {
            Some(sent) if sent != value => false,
            Some(_) => {
                self.sent.remove(id);
                true
            }
            None => !before.contains(&(*id, value.clone())),
        });
        let Some(by) = took.values else {
            return took;
        };
        let new_look = match (&look, &self.preferences) {
            (None, Some(now)) => Some(now.clone()),
            (Some(before), Some(now)) => look_change(before, now).map(|patch| {
                let both = book.look().with_patch(&patch);
                both.unwrap_or_else(|_| now.clone())
            }),
            _ => None,
        };
        book.adopt(new_look.as_ref(), values, by);
        took
    }

    fn take_news(&mut self, news: &News) -> Took {
        match news {
            News::Event(event) => self.take(event),
            News::Report(report) => self.report(report),
            _ => NOTHING,
        }
    }

    /// The look that was reported, with the changes that are still on their way there.
    fn still_worn(&mut self, reported: &UiPreferences) -> UiPreferences {
        let has = |patch: &UiPatch| reported.with_patch(patch).is_ok_and(|it| it == *reported);
        while self.worn.first().is_some_and(has) {
            self.worn.remove(0);
        }
        let patches = self.worn.iter();
        patches.fold(reported.clone(), |look, patch| {
            look.with_patch(patch).unwrap_or(look)
        })
    }

    /// Tries the connection of a provider.
    pub fn try_out(&mut self, provider: &str) -> Order {
        self.tried.insert(provider.to_owned());
        Order::App(AppCommand::ProbeProvider {
            provider_id: provider.to_owned(),
        })
    }

    /// Counts a change of the look as made. Says no where nothing would change.
    pub(crate) fn wear(&mut self, patch: &UiPatch) -> bool {
        let Some(stored) = &mut self.preferences else {
            return false;
        };
        let changed = stored.with_patch(patch).ok();
        let Some(changed) = changed.filter(|changed| changed != stored) else {
            return false;
        };
        *stored = changed;
        self.worn.push(patch.clone());
        true
    }

    /// Takes a report. Says what of it is new.
    pub fn take(&mut self, event: &AppEvent) -> Took {
        match event {
            AppEvent::UiPreferencesLoaded {
                preferences,
                source,
                ..
            } => {
                let first = self.preferences.is_none();
                let now = self.still_worn(preferences);
                if !put(&mut self.preferences, Some(now)) {
                    return NOTHING;
                }
                let by = match source {
                    UiChangeSource::Agent => By::Agent,
                    UiChangeSource::User => By::Elsewhere,
                };
                Took {
                    shown: true,
                    values: Some(if first { By::Elsewhere } else { by }),
                }
            }
            AppEvent::HarnessSnapshotLoaded(snapshot) => {
                if put(&mut self.harness, Some(snapshot.clone())) {
                    VALUES
                } else {
                    NOTHING
                }
            }
            AppEvent::ModuleSettingsSnapshot { settings } => {
                self.values(|known| put(&mut known.modules, Some(settings.clone())))
            }
            AppEvent::ModelTiersLoaded {
                settings,
                plan_model,
                recap_after,
                ..
            } => self.values(|known| {
                put(&mut known.tiers, Some(settings.clone()))
                    | put(&mut known.planner, Some(plan_model.clone()))
                    | put(&mut known.recap_after, Some(*recap_after))
            }),
            AppEvent::WorktreesChanged(worktrees) => {
                self.values(|known| put(&mut known.worktrees, Some(worktrees.clone())))
            }
            AppEvent::LimitsLoaded {
                tool_limits,
                command_line,
                run_budget,
                compact_at,
                ..
            } => self.values(|known| {
                let limits = Limits {
                    tools: *tool_limits,
                    forced: *command_line,
                    run: *run_budget,
                };
                let points = put(&mut known.compact_at, compact_at.clone());
                put(&mut known.limits, Some(limits)) | points
            }),
            AppEvent::UsageSettingsLoaded { settings } => {
                self.values(|known| put(&mut known.usage, Some(settings.clone())))
            }
            AppEvent::LocalPresetsLoaded {
                chosen, suggested, ..
            } => self.values(|known| {
                known.suggested_preset.clone_from(suggested);
                put(&mut known.preset, Some(chosen.clone()))
            }),
            AppEvent::ProviderProfilesSnapshot { profiles } => {
                self.values(|known| put(&mut known.profiles, profiles.clone()))
            }
            AppEvent::ProviderPresetsSnapshot { presets } => {
                self.shown(|known| put(&mut known.presets, presets.clone()))
            }
            AppEvent::ProviderCredentialStatus {
                provider_id,
                configured,
            } => self.shown(|known| {
                known.keys.insert(provider_id.clone(), *configured) != Some(*configured)
            }),
            AppEvent::ProviderStatus(status) => {
                if !status.connected && !self.tried.contains(&status.profile_id) {
                    return NOTHING;
                }
                let tested = Tested {
                    works: status.connected,
                    detail: status.detail.clone(),
                };
                self.tested.insert(status.profile_id.clone(), tested);
                SHOWN
            }
            AppEvent::ProviderBudgetSnapshot {
                profile_id, budget, ..
            } => self.shown(|known| {
                let before = match budget {
                    Some(budget) => known.budgets.insert(profile_id.clone(), budget.clone()),
                    None => known.budgets.remove(profile_id),
                };
                before != *budget
            }),
            AppEvent::ProviderContextSnapshot {
                profile_id,
                available,
                context_tokens,
                choices,
                ..
            } => self.shown(|known| {
                let room = available.then(|| Room {
                    tokens: *context_tokens,
                    choices: choices.clone(),
                });
                let before = match &room {
                    Some(room) => known.rooms.insert(profile_id.clone(), room.clone()),
                    None => known.rooms.remove(profile_id),
                };
                before != room
            }),
            AppEvent::UsageLoaded {
                profile_id,
                report,
                error,
            } => {
                self.reads.came(profile_id, error.is_empty());
                let last = self.reports.remove(profile_id);
                // What was read before stays when a reading fails.
                let kept = last.and_then(|(report, _)| report);
                let report = match error.is_empty() {
                    true => report.clone(),
                    false => report.clone().or(kept),
                };
                self.reports
                    .insert(profile_id.clone(), (report, error.clone()));
                SHOWN
            }
            AppEvent::ProviderUsageLoaded {
                rows,
                daily,
                projects,
            } => self.shown(|known| {
                put(&mut known.rows, rows.clone())
                    | put(&mut known.days, daily.clone())
                    | put(&mut known.projects, projects.clone())
            }),
            AppEvent::UsageSourcesLoaded { readings } => {
                self.reads.sources_came();
                self.shown(|known| put(&mut known.readings, readings.clone()))
            }
            AppEvent::MemorySnapshot { notes, .. } => {
                self.shown(|known| put(&mut known.memory, notes.clone()))
            }
            AppEvent::AgentHooksSnapshot { hooks } => {
                self.shown(|known| put(&mut known.hooks, hooks.clone()))
            }
            AppEvent::WidgetsLoaded { widgets, .. } => {
                self.shown(|known| put(&mut known.widgets, widgets.clone()))
            }
            AppEvent::LearningSnapshot {
                state,
                most_requests,
                notice,
                refused,
                operation,
            } => self.shown(|known| {
                let learning = Learning {
                    state: (**state).clone(),
                    most_requests: *most_requests,
                    notice: notice.clone(),
                    refused: *refused,
                    operation: *operation,
                };
                put(&mut known.learning, Some(learning))
            }),
            AppEvent::VerificationRunnerInspectionSnapshot { runners } => {
                self.shown(|known| put(&mut known.runners, runners.clone()))
            }
            AppEvent::VerificationRunnerReviewSnapshot { review } => {
                self.shown(|known| put(&mut known.review, Some(review.clone())))
            }
            AppEvent::CodeServersLoaded { servers } => {
                self.shown(|known| put(&mut known.code_servers, servers.clone()))
            }
            AppEvent::StandingApprovalsLoaded { approvals } => {
                self.shown(|known| put(&mut known.standing, approvals.clone()))
            }
            AppEvent::ImportScanSnapshot {
                items,
                problems,
                results,
            } => self.shown(|known| {
                let imports = Imports {
                    items: items.clone(),
                    problems: problems.clone(),
                    results: results.clone(),
                };
                put(&mut known.imports, Some(imports))
            }),
            AppEvent::InstructionsSnapshot {
                documents, error, ..
            } => self.shown(|known| {
                put(&mut known.instructions, documents.clone())
                    | put(&mut known.instructions_error, error.clone())
            }),
            _ => NOTHING,
        }
    }

    pub fn report(&mut self, report: &Report) -> Took {
        match report {
            Report::Local(values) => {
                self.values(|known| put(&mut known.local, Some(values.clone())))
            }
            Report::Devices(devices) => {
                self.values(|known| put(&mut known.devices, Some(devices.clone())))
            }
            Report::Facts(facts) => self.shown(|known| put(&mut known.facts, facts.clone())),
            Report::Engine(engine) => self.shown(|known| {
                let first = put(&mut known.engine_read, true);
                if known.engine.running != engine.running {
                    // What was found out about the last model says nothing about this one.
                    known.tested.remove(argentum_domain::DEFAULT_PROVIDER_ID);
                    known.speed = Speed::Unknown;
                }
                put(&mut known.engine, engine.clone()) || first
            }),
            Report::InMemory(now) => self.shown(|known| {
                if now.is_none() {
                    known.engine.running = None;
                }
                put(&mut known.in_memory, now.clone())
            }),
            Report::Start(start) => self.shown(|known| put(&mut known.start, start.clone())),
            Report::Speed(speed) => self.shown(|known| put(&mut known.speed, speed.clone())),
            Report::SignIn(now) => self.shown(|known| put(&mut known.sign_in, now.clone())),
            Report::Token(there) => self.shown(|known| put(&mut known.token, *there)),
            Report::Voices(voices) => self.shown(|known| put(&mut known.voices, voices.clone())),
            Report::OwnVoice(own) => self.shown(|known| put(&mut known.own_voice, own.clone())),
            Report::Update(update) => self.shown(|known| put(&mut known.update, update.clone())),
            Report::Pairing(now) => self.shown(|known| put(&mut known.pairing, now.clone())),
            // The shelf of the Marketplace and the voice take these.
            Report::Added(_)
            | Report::SearchKeys(_)
            | Report::Coming { .. }
            | Report::Found { .. }
            | Report::Model(_)
            | Report::Dictated { .. }
            | Report::Phrase { .. }
            | Report::TalkEnded { .. }
            | Report::ReadOut { .. }
            | Report::Work { .. }
            | Report::Context { .. }
            | Report::Change { .. }
            | Report::Returned(_)
            | Report::WentBack { .. }
            | Report::FoundFiles(_)
            | Report::SummedUp { .. }
            | Report::Exported { .. }
            | Report::Aside { .. }
            | Report::Note(_)
            | Report::Done(_)
            | Report::Failed { .. } => NOTHING,
        }
    }

    fn values(&mut self, act: impl FnOnce(&mut Self) -> bool) -> Took {
        if act(self) {
            VALUES
        } else {
            NOTHING
        }
    }

    fn shown(&mut self, act: impl FnOnce(&mut Self) -> bool) -> Took {
        if act(self) {
            SHOWN
        } else {
            NOTHING
        }
    }

    // What to ask for

    /// What the settings need from the start.
    pub fn first() -> Vec<Order> {
        [
            AppCommand::LoadModuleSettings,
            AppCommand::LoadModelTiers,
            AppCommand::LoadLimits,
            AppCommand::LoadUsageSettings,
            AppCommand::LoadLocalPresets,
        ]
        .into_iter()
        .map(Order::App)
        .chain(
            [
                Job::LoadLocal,
                Job::LoadEngine,
                Job::LoadDevices,
                Job::LoadAdded,
            ]
            .map(Order::Job),
        )
        .collect()
    }

    /// What was asked for at the start and never came.
    pub fn missing(&self) -> Vec<Order> {
        let there = |order: &Order| match order {
            Order::App(AppCommand::LoadModuleSettings) => self.modules.is_some(),
            Order::App(AppCommand::LoadModelTiers) => self.tiers.is_some(),
            Order::App(AppCommand::LoadLimits) => self.limits.is_some(),
            Order::App(AppCommand::LoadUsageSettings) => self.usage.is_some(),
            Order::App(AppCommand::LoadLocalPresets) => self.preset.is_some(),
            Order::Job(Job::LoadLocal) => self.local.is_some(),
            Order::Job(Job::LoadDevices) => self.devices.is_some(),
            _ => true,
        };
        let mut missing = Self::first();
        missing.retain(|order| !there(order));
        missing
    }

    /// What a page shows that is not kept up to date by itself.
    pub fn wanted(place: Place) -> Vec<Order> {
        let commands = match place {
            Place::Agent => vec![
                AppCommand::ListMemory,
                AppCommand::LoadLearning,
                AppCommand::ListAgentHooks,
                AppCommand::InspectVerificationRunners,
                AppCommand::LoadInstructions {
                    directory: String::new(),
                },
            ],
            Place::Instructions => vec![AppCommand::LoadInstructions {
                directory: String::new(),
            }],
            Place::Memory => vec![AppCommand::ListMemory],
            Place::Appearance | Place::Widgets => vec![AppCommand::ListWidgets],
            Place::Corrections => vec![AppCommand::LoadLearning],
            Place::Hooks => vec![AppCommand::ListAgentHooks],
            Place::Checks => vec![
                AppCommand::InspectVerificationRunners,
                AppCommand::ListStandingApprovals,
            ],
            Place::Permissions | Place::Approvals => vec![AppCommand::ListStandingApprovals],
            Place::Usage => vec![AppCommand::LoadProviderUsage],
            Place::Projects => vec![AppCommand::LoadProviderUsage, AppCommand::ListWorktrees],
            Place::AddProvider => vec![AppCommand::ListProviderPresets],
            Place::BringIn => vec![AppCommand::ScanImports],
            Place::Diagnostics => return vec![Order::Job(Job::LoadFacts)],
            Place::Voice => return vec![Order::Job(Job::LoadVoices)],
            Place::Models | Place::LocalModels => return vec![Order::Job(Job::LoadEngine)],
            Place::Devices => return vec![Order::Job(Job::LoadDevices)],
            _ => Vec::new(),
        };
        commands.into_iter().map(Order::App).collect()
    }

    /// What to read again when a change was refused, so that the page shows what is
    /// stored. Nothing for a command that is not about a setting.
    pub fn read_again(command: &AppCommand) -> Option<Order> {
        Some(Order::App(match command {
            AppCommand::UpdateUiPreferences { .. } | AppCommand::SetThinkingMode { .. } => {
                AppCommand::LoadUiPreferences
            }
            AppCommand::SetSurfaceVisibility { .. }
            | AppCommand::SelectExecutionProfile { .. }
            | AppCommand::SetHarnessCapabilityEnabled { .. } => AppCommand::ListHarnessState,
            AppCommand::SetModuleSetting { .. } => AppCommand::LoadModuleSettings,
            AppCommand::SaveModelTiers { .. }
            | AppCommand::SetPlanModel { .. }
            | AppCommand::SetRecapAfter { .. } => AppCommand::LoadModelTiers,
            AppCommand::SaveLimits { .. } | AppCommand::SetCompactAt { .. } => {
                AppCommand::LoadLimits
            }
            AppCommand::SetWorktreesAlways { .. } | AppCommand::RemoveWorktree { .. } => {
                AppCommand::ListWorktrees
            }
            AppCommand::SaveUsageSettings { .. } => AppCommand::LoadUsageSettings,
            AppCommand::SetLocalPreset { .. } => AppCommand::LoadLocalPresets,
            AppCommand::SelectProviderModel { .. }
            | AppCommand::ActivateProviderModel { .. }
            | AppCommand::SaveProviderProfile { .. }
            | AppCommand::RemoveProviderProfile { .. }
            | AppCommand::AddProviderPreset { .. } => AppCommand::ListProviderProfiles,
            AppCommand::SetProviderSpendLimit { .. } | AppCommand::SetProjectListed { .. } => {
                AppCommand::LoadProviderUsage
            }
            AppCommand::RevokeStandingApproval { .. } => AppCommand::ListStandingApprovals,
            AppCommand::ApproveProjectVerification { .. } => AppCommand::InspectVerificationRunners,
            AppCommand::AddMemoryNote { .. }
            | AppCommand::UpdateMemoryNote { .. }
            | AppCommand::DeleteMemoryNote { .. } => AppCommand::ListMemory,
            AppCommand::SaveWidget { .. }
            | AppCommand::MoveWidget { .. }
            | AppCommand::ShowWidgetEverywhere { .. }
            | AppCommand::RemoveWidget { .. } => AppCommand::ListWidgets,
            AppCommand::AddAgentHook { .. } | AppCommand::RemoveAgentHook { .. } => {
                AppCommand::ListAgentHooks
            }
            AppCommand::AddCorrection { .. }
            | AppCommand::RemoveCorrection { .. }
            | AppCommand::DraftWorkflow { .. }
            | AppCommand::CompareWorkflow { .. }
            | AppCommand::ApproveWorkflow { .. }
            | AppCommand::RollBackWorkflow => AppCommand::LoadLearning,
            AppCommand::ImportItems { .. } => AppCommand::ScanImports,
            AppCommand::SaveProviderBudget { .. } | AppCommand::SaveProviderContext { .. } => {
                AppCommand::ListProviderProfiles
            }
            _ => return None,
        }))
    }

    /// The same for a job.
    pub fn look_again(job: &Job) -> Option<Order> {
        Some(Order::Job(match job {
            Job::SetLocal { .. } => Job::LoadLocal,
            Job::LetDevices(_) | Job::ForgetDevice { .. } | Job::KeepDevice { .. } => {
                Job::LoadDevices
            }
            Job::StartModel
            | Job::StopModel
            | Job::DeleteModel { .. }
            | Job::LeavePictures { .. } => Job::LoadEngine,
            _ => return None,
        }))
    }

    /// Lets go of what is stored under a command, so that reading it again counts as
    /// new also when it is what was there before.
    pub fn forget(&mut self, order: &Order) {
        self.sent.clear();
        match order {
            Order::App(AppCommand::LoadUiPreferences) => {
                self.worn.clear();
                self.preferences = None;
            }
            Order::App(AppCommand::ListHarnessState) => self.harness = None,
            Order::App(AppCommand::LoadModuleSettings) => self.modules = None,
            Order::App(AppCommand::LoadModelTiers) => {
                self.tiers = None;
                self.planner = None;
                self.recap_after = None;
            }
            Order::App(AppCommand::LoadLimits) => self.limits = None,
            Order::App(AppCommand::ListWorktrees) => self.worktrees = None,
            Order::App(AppCommand::LoadUsageSettings) => self.usage = None,
            Order::App(AppCommand::LoadLocalPresets) => self.preset = None,
            Order::App(AppCommand::ListProviderProfiles) => self.profiles.clear(),
            Order::Job(Job::LoadLocal) => self.local = None,
            Order::Job(Job::LoadDevices) => self.devices = None,
            _ => {}
        }
    }

    // Values

    /// The value of every setting that was read so far.
    pub fn read(&self) -> Vec<(&'static str, Value)> {
        SETTINGS
            .iter()
            .filter_map(|setting| Some((setting.id, self.value(setting.id)?)))
            .collect()
    }

    fn value(&self, id: &str) -> Option<Value> {
        let amount = |value: Option<i64>| Some(Value::Amount(value));
        let number = |value: u64| i64::try_from(value).ok();
        if let Some(surface) = surface(id) {
            let state = self.harness.as_ref()?.surfaces.iter();
            let state = state.into_iter().find(|state| state.id == surface)?;
            return Some(Value::On(state.visible));
        }
        if let Some(item) = bar(id) {
            return Some(Value::On(self.usage.as_ref()?.status_bar.contains(&item)));
        }
        if let Some((_, step)) = STEPS.iter().find(|(known, _)| *known == id) {
            let tier = self.tiers.as_ref()?.tier_for(*step);
            let tier = tier.map(|tier| choice(&tier.profile_id, &tier.model));
            return Some(Value::Is(tier.unwrap_or_default()));
        }
        if let Some((_, module, key)) = MODULES.iter().find(|(known, ..)| *known == id) {
            let stored = self.module_setting(module, key)?;
            return Some(match *key {
                SETTING_EVERY_REPLY => Value::On(stored == "true"),
                SETTING_VOICE_SPEED | SETTING_VOICE_PITCH => {
                    Value::Amount(Some(stored.parse().unwrap_or(0)))
                }
                _ if stored.is_empty() => Value::is(usual(key)),
                _ => Value::is(stored),
            });
        }
        if let Some((_, key)) = LOCAL.iter().find(|(known, _)| *known == id) {
            let stored = self.local.as_ref()?.get(*key);
            return Some(Value::is(stored.map_or("", String::as_str)));
        }
        let limits = || self.limits.as_ref();
        match id {
            "models.thinking" => Some(Value::is(self.preferences.as_ref()?.thinking.id())),
            "models.chat" => {
                let profile = self.selected()?;
                Some(Value::Is(if profile.model.is_empty() {
                    String::new()
                } else {
                    choice(&profile.id, &profile.model)
                }))
            }
            "models.plans" => {
                let planner = self.planner.as_ref()?.as_ref();
                let model = planner.map(|one| choice(&one.profile_id, &one.model));
                Some(Value::Is(model.unwrap_or_default()))
            }
            "models.recaps" => Some(Value::Is(self.recap_after?.get().to_string())),
            "projects.new-chats" => Some(Value::is(match self.worktrees.as_ref()?.always {
                true => "worktree",
                false => "project",
            })),
            "models.name-chats" => Some(Value::On(self.tiers.as_ref()?.session_titles)),
            "models.compact" => amount(Some(i64::from(limits()?.run.compact_percent))),
            "usage.run-tokens" => amount(number(limits()?.run.max_tokens)),
            "usage.run-minutes" => amount(number(limits()?.run.max_seconds / 60)),
            "tools.read-lines" => amount(limits()?.tools.read_lines.map(i64::from)),
            "tools.search-files" => amount(limits()?.tools.search_files.and_then(number)),
            "tools.write-kilobytes" => {
                let bytes = limits()?.tools.write_bytes;
                amount(bytes.and_then(|bytes| i64::try_from(bytes / 1024).ok()))
            }
            "usage.currency" => Some(Value::is(&self.usage.as_ref()?.currency)),
            "usage.refresh" => Some(Value::Is(self.usage.as_ref()?.refresh_minutes.to_string())),
            "local.preset" => Some(Value::Is(self.preset.clone()?.unwrap_or_default())),
            REMOTE => Some(Value::On(self.devices.as_ref()?.open_at.is_some())),
            LOCAL_ADDRESSES => {
                let on = |module: &&str| {
                    self.module_setting(module, SETTING_ALLOW_LOCAL_ADDRESSES) == Some("true")
                };
                self.modules.as_ref()?;
                Some(Value::On(REACHES.iter().any(on)))
            }
            _ => None,
        }
    }

    /// `None` until the settings were read, and empty where nothing is set.
    fn module_setting(&self, module: &str, key: &str) -> Option<&str> {
        let values = self.modules.as_ref()?.get(module);
        Some(
            values
                .and_then(|values| values.get(key))
                .map_or("", String::as_str),
        )
    }

    /// The commands that make what is stored the same as the book. What was not read
    /// yet stays as it is.
    ///
    /// The change counts as stored from here on. If the runtime refuses it, the page
    /// reads it again.
    pub fn store(&mut self, book: &Book) -> Vec<Order> {
        let before = self.read();
        let mut out = Vec::new();
        self.store_look(book, &mut out);
        self.store_shown(book, &mut out);
        self.store_usage(book, &mut out);
        self.store_models(book, &mut out);
        self.store_limits(book, &mut out);
        self.store_modules(book, &mut out);
        self.store_local(book, &mut out);
        if let Some(devices) = &mut self.devices {
            let on = book.get(REMOTE).on();
            if on != devices.open_at.is_some() {
                devices.open_at = on.then(String::new);
                out.push(Order::Job(Job::LetDevices(on)));
            }
        }
        if !out.is_empty() {
            let mut now = self.read();
            now.retain(|value| !before.contains(value));
            self.sent.extend(now);
        }
        out
    }

    fn store_look(&mut self, book: &Book, out: &mut Vec<Order>) {
        let Some(stored) = &mut self.preferences else {
            return;
        };
        if let Some(patch) = look_change(stored, book.look()) {
            if let Ok(changed) = stored.with_patch(&patch) {
                *stored = changed;
            }
            self.worn.push(patch.clone());
            out.push(Order::App(AppCommand::UpdateUiPreferences {
                patch: Box::new(patch),
            }));
        }
        let thinking = ThinkingMode::from_id(book.get("models.thinking").word());
        if let Some(mode) = thinking.filter(|mode| *mode != stored.thinking) {
            stored.thinking = mode;
            out.push(Order::App(AppCommand::SetThinkingMode { mode }));
        }
    }

    fn store_shown(&mut self, book: &Book, out: &mut Vec<Order>) {
        let Some(harness) = &mut self.harness else {
            return;
        };
        for setting in SETTINGS {
            let Some(id) = surface(setting.id) else {
                continue;
            };
            let on = book.get(setting.id).on();
            let state = harness.surfaces.iter_mut().find(|state| state.id == id);
            if let Some(state) = state.filter(|state| state.visible != on) {
                state.visible = on;
                out.push(Order::App(AppCommand::SetSurfaceVisibility {
                    surface: id,
                    visible: on,
                }));
            }
        }
    }

    fn store_usage(&mut self, book: &Book, out: &mut Vec<Order>) {
        let Some(stored) = &mut self.usage else {
            return;
        };
        let mut next = stored.clone();
        let currency = book.get("usage.currency");
        if !currency.word().is_empty() {
            currency.word().clone_into(&mut next.currency);
        }
        if let Ok(minutes) = book.get("usage.refresh").word().parse() {
            next.refresh_minutes = minutes;
        }
        for item in StatusBarItem::ALL {
            let id = format!("bar.{}", item.id());
            // What has no setting here stays as it is stored.
            if crate::settings::find(&id).is_none() {
                continue;
            }
            let on = book.get(&id).on();
            let is = next.status_bar.contains(&item);
            if on && !is {
                next.status_bar.push(item);
            } else if !on && is {
                next.status_bar.retain(|other| *other != item);
            }
        }
        if next != *stored {
            stored.clone_from(&next);
            out.push(Order::App(AppCommand::SaveUsageSettings { settings: next }));
        }
    }

    fn store_models(&mut self, book: &Book, out: &mut Vec<Order>) {
        let chat = book.get("models.chat");
        if let (Some(Value::Is(stored)), Some((provider, model))) =
            (self.value("models.chat"), chosen(chat.word()))
        {
            if stored != chat.word() {
                for profile in &mut self.profiles {
                    profile.selected = profile.id == provider;
                    if profile.selected {
                        model.clone_into(&mut profile.model);
                    }
                }
                out.push(Order::App(AppCommand::ActivateProviderModel {
                    provider_id: provider.to_owned(),
                    model: model.to_owned(),
                }));
            }
        }
        if let Some(stored) = &mut self.planner {
            let wanted = book.get("models.plans");
            let wanted = chosen(wanted.word()).map(|(provider, model)| ChosenModel {
                profile_id: provider.to_owned(),
                model: model.to_owned(),
            });
            if wanted != *stored {
                stored.clone_from(&wanted);
                out.push(Order::App(AppCommand::SetPlanModel { model: wanted }));
            }
        }
        if let Some(stored) = &mut self.recap_after {
            let hours = book.get("models.recaps").word().parse().ok();
            let wanted = hours.and_then(RecapAfter::hours);
            if let Some(after) = wanted.filter(|after| after != stored) {
                *stored = after;
                out.push(Order::App(AppCommand::SetRecapAfter { after }));
            }
        }
        if let Some(stored) = &mut self.worktrees {
            let on = book.get("projects.new-chats").word() == "worktree";
            if on != stored.always {
                stored.always = on;
                out.push(Order::App(AppCommand::SetWorktreesAlways { on }));
            }
        }
        let Some(stored) = &mut self.tiers else {
            return;
        };
        let mut next = stored.clone();
        next.session_titles = book.get("models.name-chats").on();
        for (id, step) in STEPS {
            let wanted = book.get(id);
            let wanted = chosen(wanted.word());
            let is = next.tier_for(step);
            if is.map(|tier| (tier.profile_id.as_str(), tier.model.as_str())) != wanted {
                give_model(&mut next, step, wanted);
            }
        }
        if next != *stored {
            stored.clone_from(&next);
            out.push(Order::App(AppCommand::SaveModelTiers { settings: next }));
        }
    }

    fn store_limits(&mut self, book: &Book, out: &mut Vec<Order>) {
        let Some(stored) = &mut self.limits else {
            return;
        };
        let mut next = stored.clone();
        let read = |id: &str| book.get(id).amount();
        let run = &mut next.run;
        if let Some(percent) = read("models.compact").and_then(|value| u8::try_from(value).ok()) {
            run.compact_percent = percent;
        }
        if let Some(tokens) = read("usage.run-tokens").and_then(|value| u64::try_from(value).ok()) {
            run.max_tokens = tokens;
        }
        // The runtime counts seconds. Those that make no whole minute stay as they are
        // until the minutes change.
        let minutes = read("usage.run-minutes").and_then(|value| u64::try_from(value).ok());
        if let Some(minutes) = minutes.filter(|minutes| *minutes != run.max_seconds / 60) {
            run.max_seconds = minutes * 60;
        }
        let tools = &mut next.tools;
        tools.read_lines = read("tools.read-lines").and_then(|value| u16::try_from(value).ok());
        tools.search_files = read("tools.search-files").and_then(|value| u64::try_from(value).ok());
        let kilobytes = read("tools.write-kilobytes").and_then(|value| usize::try_from(value).ok());
        if kilobytes != tools.write_bytes.map(|bytes| bytes / 1024) {
            tools.write_bytes = kilobytes.map(|kilobytes| kilobytes * 1024);
        }
        if next != *stored {
            stored.clone_from(&next);
            out.push(Order::App(AppCommand::SaveLimits {
                tool_limits: next.tools,
                run_budget: next.run,
            }));
        }
    }

    fn store_modules(&mut self, book: &Book, out: &mut Vec<Order>) {
        let Some(stored) = &mut self.modules else {
            return;
        };
        let mut set = |module: &str, key: &str, value: String| {
            let values = stored.entry(module.to_owned()).or_default();
            let is = values.get(key).filter(|value| !value.is_empty());
            let is = is.map_or(usual(key), String::as_str);
            // What is not set counts as off and as normal.
            let same = |one: &str| matches!(one, "" | "false" | "0");
            if is == value || (same(is) && same(&value)) {
                return;
            }
            values.insert(key.to_owned(), value.clone());
            out.push(Order::App(AppCommand::SetModuleSetting {
                module_id: module.to_owned(),
                key: key.to_owned(),
                value,
            }));
        };
        for (id, module, key) in MODULES {
            let value = match book.get(id) {
                Value::On(on) => on.to_string(),
                Value::Amount(amount) => amount.unwrap_or(0).to_string(),
                Value::Is(text) => text,
            };
            set(module, key, value);
        }
        let reaches = book.get(LOCAL_ADDRESSES).on();
        let some = REACHES.iter().any(|module| {
            let values = self
                .modules
                .as_ref()
                .and_then(|modules| modules.get(*module));
            values
                .and_then(|values| values.get(SETTING_ALLOW_LOCAL_ADDRESSES))
                .is_some_and(|value| value == "true")
        });
        if reaches != some {
            let Some(stored) = &mut self.modules else {
                return;
            };
            for module in REACHES {
                let value = reaches.to_string();
                let values = stored.entry(module.to_owned()).or_default();
                values.insert(SETTING_ALLOW_LOCAL_ADDRESSES.to_owned(), value.clone());
                out.push(Order::App(AppCommand::SetModuleSetting {
                    module_id: module.to_owned(),
                    key: SETTING_ALLOW_LOCAL_ADDRESSES.to_owned(),
                    value,
                }));
            }
        }
    }

    fn store_local(&mut self, book: &Book, out: &mut Vec<Order>) {
        if let Some(stored) = &mut self.preset {
            let wanted = book.get("local.preset");
            let wanted = Some(wanted.word().to_owned()).filter(|word| !word.is_empty());
            if put(stored, wanted.clone()) {
                out.push(Order::App(AppCommand::SetLocalPreset { preset: wanted }));
            }
        }
        if let Some(stored) = &mut self.local {
            for (id, key) in LOCAL {
                let value = book.get(id).word().to_owned();
                if stored.get(key).map_or("", String::as_str) != value {
                    stored.insert(key.to_owned(), value.clone());
                    out.push(Order::Job(Job::SetLocal { key, value }));
                }
            }
        }
    }

    pub fn paired(&self) -> &[crate::jobs::Device] {
        self.devices.as_ref().map_or(&[], |devices| &devices.paired)
    }

    /// Where paired devices reach this one, while they may.
    pub fn open_at(&self) -> Option<&str> {
        let at = self.devices.as_ref()?.open_at.as_deref()?;
        (!at.is_empty()).then_some(at)
    }

    // Tools and modules

    pub fn selected(&self) -> Option<&ProviderProfile> {
        self.profiles.iter().find(|profile| profile.selected)
    }

    pub fn profile(&self, id: &str) -> Option<&ProviderProfile> {
        self.profiles.iter().find(|profile| profile.id == id)
    }

    /// Whether a provider wants a key. Servers of the owner and plans with a sign-in
    /// have none.
    pub fn wants_key(&self, provider: &str) -> bool {
        is_supported_hosted_credential_provider_id(provider)
    }

    pub fn has_key(&self, provider: &str) -> bool {
        self.keys.get(provider) == Some(&true)
    }

    pub fn mode(&self) -> Option<Mode> {
        let id = &self.harness.as_ref()?.selected_execution_profile_id;
        let all = Mode::SCALE.into_iter().chain(Mode::MORE);
        Some(
            all.into_iter()
                .find(|mode| mode.id() == id)
                .unwrap_or(Mode::Custom),
        )
    }

    pub fn harness(&self) -> Option<&HarnessSnapshot> {
        self.harness.as_ref()
    }

    /// A tool or module of the runtime.
    pub fn capability(&self, id: &str) -> Option<&HarnessCapabilityState> {
        let all = &self.harness.as_ref()?.capabilities;
        all.iter().find(|capability| capability.id == id)
    }

    /// Whether it can be switched here.
    pub fn has_tool(&self, id: &str) -> bool {
        self.capability(id).is_some_and(|tool| {
            tool.configurable && tool.availability == HarnessAvailability::Available
        })
    }

    /// Whether this version of Argentum has it on this system.
    pub fn offers(&self, id: &str) -> bool {
        self.capability(id)
            .is_some_and(|tool| tool.availability == HarnessAvailability::Available)
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.capability(id).is_some_and(|tool| tool.enabled)
    }

    /// The modules that are on.
    pub fn modules(&self) -> BTreeSet<&str> {
        let all = self
            .harness
            .iter()
            .flat_map(|harness| &harness.capabilities);
        all.filter(|one| one.enabled && is_module_capability(&one.id))
            .map(|one| one.id.as_str())
            .collect()
    }

    /// The names of everything that brings settings of its own, as the settings ask for
    /// them.
    pub fn places_there(&self) -> Vec<String> {
        let mut names: Vec<String> = self.modules().into_iter().map(str::to_owned).collect();
        if names.iter().any(|id| id == WEB_SEARCH.id) {
            // A server of one's own has an address to set. The services have none.
            let service = self.search_service();
            names.extend(service.map(|id| format!("{}/{id}", WEB_SEARCH.id)));
        }
        if self.engine.version.is_some() {
            names.push(crate::market::ENGINE.to_owned());
        }
        if self.worktrees.as_ref().is_some_and(|all| all.available) {
            names.push(crate::settings::GIT.to_owned());
        }
        names
    }

    /// Who runs the web search. Nothing until it was read.
    pub fn search_service(&self) -> Option<&'static str> {
        let values = self.modules.as_ref()?.get(WEB_SEARCH.id);
        let service = values.map_or(SearchService::Searxng, SearchService::chosen);
        Some(service.id())
    }

    /// The owner's own search server. Empty where there is none.
    pub fn search_address(&self) -> Option<&str> {
        self.module_setting(WEB_SEARCH.id, SETTING_SEARCH_ADDRESS)
    }

    /// How Argentum sounds, as it is stored.
    pub fn voice(&self) -> VoiceChoice {
        let stored = self.modules.as_ref();
        stored.map(VoiceChoice::from_settings).unwrap_or_default()
    }

    pub fn look(&self) -> Option<&UiPreferences> {
        self.preferences.as_ref()
    }

    pub fn usage_settings(&self) -> Option<&UsageSettings> {
        self.usage.as_ref()
    }

    pub fn limits(&self) -> Option<&Limits> {
        self.limits.as_ref()
    }

    /// Changes prices or sources, which are not settings of the list.
    pub fn change_usage(&mut self, act: impl FnOnce(&mut UsageSettings)) -> Option<Order> {
        let stored = self.usage.as_mut()?;
        let mut next = stored.clone();
        act(&mut next);
        if next == *stored {
            return None;
        }
        stored.clone_from(&next);
        Some(Order::App(AppCommand::SaveUsageSettings { settings: next }))
    }

    /// The model that makes plans, if one is set for them.
    pub fn planner(&self) -> Option<&ChosenModel> {
        self.planner.as_ref()?.as_ref()
    }

    /// What a choice of a model means that its name does not say: it sends the chat to
    /// somebody else, or nobody uses it while the chat is with another provider.
    pub fn told(&self, id: &str) -> Option<String> {
        self.sends(id).or_else(|| {
            let step = STEPS.iter().find(|(step, _)| *step == id)?.1;
            let used = self.tiers.as_ref()?.tier_for(step)?;
            let chat = self.selected()?;
            (used.profile_id != chat.id).then(|| {
                let label = crate::say::provider(chat);
                tr!("Not used with {label}", label)
            })
        })
    }

    fn sends(&self, id: &str) -> Option<String> {
        let (profile, chat) = match id {
            "models.plans" => {
                let planner = self.planner.as_ref()?.as_ref()?;
                (planner.profile_id.as_str(), true)
            }
            "models.helpers" => {
                let model = self.module_setting(HELPERS.id, SETTING_MODEL)?;
                (chosen(model)?.0, false)
            }
            _ => return None,
        };
        let other = self.profiles.iter().find(|one| one.id == profile)?;
        (!other.selected).then(|| {
            let label = &other.label;
            if chat {
                tr!("Sends the chat to {label}", label)
            } else {
                tr!("Sends what helpers read to {label}", label)
            }
        })
    }

    /// The name people know a model by.
    pub fn model_name(&self, provider: &str, model: &str) -> String {
        self.providers
            .iter()
            .find(|one| one.id == provider)
            .and_then(|one| one.models.iter().find(|known| known.id == model))
            .map_or_else(
                || model.trim_end_matches(".gguf").to_owned(),
                |known| known.name.clone(),
            )
    }

    /// The name where there is little room. Two models of a provider never share one.
    pub fn short_model_name(&self, provider: &str, model: &str) -> String {
        let one = self.providers.iter().find(|one| one.id == provider);
        let others = one.into_iter().flat_map(|one| &one.models);
        let others = others.filter(|known| known.id != model);
        let others = others.map(|known| known.name.as_str());
        short_model_name_among(&self.model_name(provider, model), false, others)
    }

    /// The models whose chats are summarized at a percentage of their own: the value of
    /// each, its short name and its percentage.
    pub fn compact_points(&self) -> impl Iterator<Item = (String, String, u8)> + '_ {
        self.compact_at.iter().map(|point| {
            (
                choice(&point.profile_id, &point.model),
                self.short_model_name(&point.profile_id, &point.model),
                point.percent,
            )
        })
    }

    /// The models that can still get one, as [`Self::models`] gives them.
    pub fn without_compact_point(&self) -> impl Iterator<Item = Listed<'_>> {
        let has = |value: &str| self.compact_points().any(|(own, _, _)| own == value);
        self.models("models.compact")
            .filter(move |one| !has(&one.value))
    }

    /// Gives a model a percentage of its own. A new one starts with that of all chats.
    pub fn start_compact_point(&self, model: &str) -> Option<AppCommand> {
        let usual = self.limits.as_ref()?.run.compact_percent;
        set_compact_point(model, Some(usual))
    }

    /// Reads a typed percentage for one model.
    pub fn read_compact_point(model: &str, text: &str) -> Result<Option<AppCommand>, String> {
        let setting = find("models.compact").ok_or_else(String::new)?;
        let value = setting
            .read(text)
            .map_err(|refused| refused.why(setting.id))?;
        let percent = value.amount().and_then(|value| u8::try_from(value).ok());
        Ok(percent.and_then(|percent| set_compact_point(model, Some(percent))))
    }

    /// The models a setting can use.
    /// A step of the work stays with the provider of the chat.
    pub fn models(&self, id: &str) -> impl Iterator<Item = Listed<'_>> {
        let stays = STEPS.iter().any(|(step, _)| *step == id);
        let chat = self.selected().map(|chat| chat.id.as_str());
        let all = self.providers.iter();
        let all = all.filter(move |one| !stays || chat.is_none_or(|chat| one.id == chat));
        all.flat_map(|provider| {
            let names = provider.models.iter();
            let names = names.map(|model| short_model_name(&model.name, false));
            let names: Vec<Option<String>> = names.collect();
            let mut used: HashMap<&str, usize> = HashMap::new();
            for name in names.iter().flatten() {
                *used.entry(name.as_str()).or_default() += 1;
            }
            // Two models of a provider never share a name.
            let alone: Vec<bool> = names
                .iter()
                .map(|name| name.as_deref().is_some_and(|name| used[name] == 1))
                .collect();
            let models = provider.models.iter().zip(names).zip(alone);
            let models = models.map(|((model, short), alone)| Listed {
                value: choice(&provider.id, &model.id),
                name: short
                    .filter(|_| alone)
                    .unwrap_or_else(|| model.name.clone()),
                provider: &provider.name,
                inputs: model.inputs.as_deref(),
            });
            models.collect::<Vec<_>>()
        })
    }
}

/// A model that a setting can use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed<'a> {
    pub value: String,
    /// Its short name, or its full one where another of the provider has the same.
    pub name: String,
    /// The name of its provider.
    pub provider: &'a str,
    /// What it takes in, where that is known.
    pub inputs: Option<&'a [ModelInput]>,
}

impl Listed<'_> {
    pub fn takes(&self, book: &Book) -> Takes {
        let model = self.value.split_once('/').map_or("", |(_, model)| model);
        Takes::by(book, model, self.inputs)
    }
}

/// When chats with one model are summarized. None is as with all others.
pub fn set_compact_point(model: &str, percent: Option<u8>) -> Option<AppCommand> {
    let (profile_id, model) = model.split_once('/')?;
    Some(AppCommand::SetCompactAt {
        profile_id: profile_id.to_owned(),
        model: model.to_owned(),
        percent,
    })
}

/// Gives a step a model, or takes its own away. The choices are kept as named models,
/// and those an owner named in the CLI are left alone.
fn give_model(settings: &mut ModelTierSettings, step: ModelStep, wanted: Option<(&str, &str)>) {
    let before = settings.steps.remove(&step);
    if let Some((provider, model)) = wanted {
        let same = |tier: &&ModelTier| tier.profile_id == provider && tier.model == model;
        let name = settings
            .tiers
            .iter()
            .find(same)
            .map(|tier| tier.name.clone());
        let name = name.unwrap_or_else(|| {
            // The name this step had is free again, unless another step took it over.
            let used = |name: &str| {
                settings.steps.values().any(|other| other == name)
                    || (before.as_deref() != Some(name)
                        && settings.tiers.iter().any(|tier| tier.name == name))
            };
            let own = step.as_str();
            let name = (0..)
                .map(|ix| match ix {
                    0 => own.to_owned(),
                    ix => format!("{own}-{ix}"),
                })
                .find(|name| !used(name))
                .unwrap_or_default();
            settings.tiers.retain(|tier| tier.name != name);
            settings.tiers.push(ModelTier {
                name: name.clone(),
                profile_id: provider.to_owned(),
                model: model.to_owned(),
            });
            name
        });
        settings.steps.insert(step, name);
    }
    // One this window made and nothing uses goes with the choice.
    if let Some(before) = before {
        let made = ModelStep::ALL.iter().any(|step| {
            before
                .strip_prefix(step.as_str())
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        });
        if made && settings.steps.values().all(|name| *name != before) {
            settings.tiers.retain(|tier| tier.name != before);
        }
    }
}

#[cfg(test)]
mod tests;
