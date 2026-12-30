// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the window asks for beside the commands of the runtime: keys, sign-in, models
//! on this computer, updates and paired devices.
//!
//! Every job starts with something the owner did in the window. No tool, no model and
//! no paired device can reach any of it.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use argentum_cli::{
    CommandHost, DEFAULT_PROVIDER_ID, InProcessClient,
    local_hub::{HUB_TOKEN_KEY, hub_token},
    local_memory::MemoryWatch,
    local_setup,
    local_use::{
        LocalModelFile, SuggestedStart, delete_model_files, local_model_files, set_projector,
        start_with,
    },
    market::{Market, fit, fits},
    pairing::{self, Attempt, PAIRING_PORT, reached_at},
    remote_server::{RemoteHost, RemoteServer},
};
use argentum_devices::{DeviceIdentity, exchange::PairingOutcome};
use argentum_platform::SecretStore;
use argentum_providers::{
    FlashAttention, KvCacheType, MemoryFacts, PROVIDER_CATALOG, PreparedLocalRuntime,
    local_runtime_offers,
};
use argentum_security::SecretValue;
use argentum_update::{Release, addon::Layout, hub::HubToken};
use argentum_view::say;
use argentum_view::{
    desk::{News, problem},
    domain::{
        AppCommand, AppEvent, ProviderKind, ProviderProfile, SessionId,
        usage_settings::MAX_SOURCE_LABEL_CHARS,
    },
    jobs::{
        Device, Devices, Engine, Job, LocalModel, Pairing, Report, Secret, SignIn, Speed,
        SpeedReport, Start, Update,
    },
};
use tokio_util::sync::CancellationToken;

use super::market::{Last, Turn};
use super::voice::{Sounds, Speech};
use super::{Desk, Opens};

/// The plan that is signed in to with the browser.
const PLAN: &str = "chatgpt";

/// What the jobs of one open project need.
pub struct Tools {
    pub(super) secrets: Arc<dyn SecretStore>,
    /// The folder with the engine, the models and downloads. Tests have none.
    pub(super) data: Option<PathBuf>,
    client: InProcessClient,
    /// Whether another version is in place and has to start next.
    updated: Arc<AtomicBool>,
    pub(super) closing: CancellationToken,
    remote: RemoteServer,
    /// Servers and skills of this project. Without a place for its data there is none.
    pub(super) market: Option<Market>,
    /// Held while something is read and told. An older state told after a newer one
    /// would stay on the screen.
    pub(super) telling: tokio::sync::Mutex<()>,
    pub(super) speech: Arc<dyn Speech>,
    pub(super) opens: Option<Opens>,
    /// There is one microphone and one voice. Who starts waits for the one before.
    pub(super) ear_free: tokio::sync::Mutex<()>,
    pub(super) mouth_free: tokio::sync::Mutex<()>,
    state: Mutex<State>,
}

#[derive(Default)]
pub(super) struct State {
    /// The start the owner was asked about.
    prepared: Option<PreparedLocalRuntime>,
    /// The provider and model that were chosen before that question.
    before: Option<(String, String)>,
    starting: Option<CancellationToken>,
    measuring: Option<CancellationToken>,
    signing: Option<CancellationToken>,
    attempt: Option<Arc<Attempt>>,
    /// The device whose number the owner compares.
    met: Option<PairingOutcome>,
    release: Option<Release>,
    update: Option<PathBuf>,
    /// The last job about each item of the Marketplace.
    pub(super) items: BTreeMap<String, Last>,
    pub(super) sounds: Sounds,
    /// The question on the side of each chat that is being answered, by its number.
    pub(super) asked: BTreeMap<SessionId, (u64, CancellationToken)>,
}

impl Tools {
    pub fn new(
        host: &CommandHost,
        secrets: Arc<dyn SecretStore>,
        data: Option<PathBuf>,
        market: Option<Market>,
        speech: Arc<dyn Speech>,
        updated: Arc<AtomicBool>,
    ) -> Self {
        Self {
            secrets,
            data,
            client: host.client(),
            updated,
            closing: CancellationToken::new(),
            remote: RemoteServer::default(),
            market,
            telling: tokio::sync::Mutex::default(),
            speech,
            opens: None,
            ear_free: tokio::sync::Mutex::default(),
            mouth_free: tokio::sync::Mutex::default(),
            state: Mutex::default(),
        }
    }

    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn layout(&self) -> Option<Layout> {
        // The engine is offered for Windows only.
        let data = self.data.as_ref().filter(|_| cfg!(windows))?;
        local_setup::layout(data)
    }

    fn identity(&self) -> Result<DeviceIdentity, String> {
        DeviceIdentity::load_or_create(self.secrets.as_ref()).map_err(|error| error.to_string())
    }

    /// Ends everything that waits, and closes the connections of paired devices.
    pub fn close(&self) {
        self.closing.cancel();
        self.remote.stop();
        let mut state = self.state();
        state.sounds.close();
        for waiting in [state.starting.take(), state.signing.take()] {
            waiting.inspect(CancellationToken::cancel);
        }
        if let Some(attempt) = state.attempt.take() {
            attempt.leave();
        }
    }
}

/// The same job without what must not travel any further.
fn without_secrets(job: Job) -> Job {
    let gone = || Secret::new("");
    match job {
        Job::SaveKey { provider, .. } => Job::SaveKey {
            provider,
            key: gone(),
        },
        Job::AddProvider { preset, key } => Job::AddProvider {
            preset,
            key: key.map(|_| gone()),
        },
        Job::AddSource { address, key } => Job::AddSource {
            address,
            key: key.map(|_| gone()),
        },
        Job::SaveToken { .. } => Job::SaveToken { token: gone() },
        Job::PutItem {
            item,
            variant,
            key,
            left_out,
            on,
        } => Job::PutItem {
            item,
            variant,
            key: key.map(|_| gone()),
            left_out,
            on,
        },
        Job::SaveItemKey { item, .. } => Job::SaveItemKey { item, key: gone() },
        Job::SaveSearchKey { service, .. } => Job::SaveSearchKey {
            service,
            key: gone(),
        },
        job => job,
    }
}

/// Work that waits for a disk or for the system, beside the work that must not wait.
pub(super) async fn apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err(tr!("Something went wrong.").to_owned()))
}

/// A usage source is called after the server that answers.
fn source_name(address: &str) -> String {
    let address = address.trim();
    let server = address.split_once("://").map_or(address, |(_, rest)| rest);
    let server = server.split(['/', '?', '#']).next().unwrap_or_default();
    server.chars().take(MAX_SOURCE_LABEL_CHARS).collect()
}

pub(super) fn plain(error: impl ToString) -> String {
    problem(&error.to_string()).text
}

impl Desk {
    pub(super) fn report(&self, report: Report) {
        self.say(News::Report(report));
    }

    /// Whether a provider has its key or its sign-in.
    fn has_access(&self, provider: &str, configured: bool) {
        self.say(News::Event(Box::new(AppEvent::ProviderCredentialStatus {
            provider_id: provider.to_owned(),
            configured,
        })));
    }

    /// What the runtime does not say itself at the start.
    pub(super) async fn tell_access(self: Arc<Self>) {
        let local = self.local.clone();
        let signed_in = apart(move || Ok(local.chatgpt_auth().is_ok_and(|auth| auth.configured())));
        if signed_in.await == Ok(true) {
            self.has_access(PLAN, true);
        }
    }

    /// Says which local model is in memory, and how much it takes, as long as the project
    /// is open.
    pub(super) async fn tell_memory(self: Arc<Self>) {
        let mut watch = MemoryWatch::new(self.local.clone());
        loop {
            tokio::select! {
                () = self.tools.closing.cancelled() => return,
                now = watch.next() => self.report(Report::InMemory(now)),
            }
        }
    }

    pub(super) async fn job(self: &Arc<Self>, job: Job, turn: Option<Turn>) {
        let done = without_secrets(job.clone());
        // Nothing waits for the network once the window is closed.
        let from_afar = matches!(
            job,
            Job::CheckUpdate
                | Job::GetUpdate
                | Job::SignIn { .. }
                | Job::FindModels { .. }
                | Job::LookAtModel { .. }
        );
        let worked = tokio::select! {
            worked = self.work(job, turn) => worked,
            () = self.tools.closing.cancelled(), if from_afar => return,
        };
        match worked {
            Ok(()) => self.report(Report::Done(done)),
            Err(why) => self.report(Report::Failed { job: done, why }),
        }
    }

    async fn work(self: &Arc<Self>, job: Job, turn: Option<Turn>) -> Result<(), String> {
        match job {
            Job::SaveKey { provider, key } => {
                let local = self.local.clone();
                apart(move || {
                    local
                        .set_provider_credential(&provider, SecretValue::new(key.reveal()))
                        .map_err(plain)
                })
                .await
            }
            Job::RemoveKey { provider } => {
                let local = self.local.clone();
                apart(move || {
                    let removed = local.remove_provider_credential(&provider);
                    removed.map(drop).map_err(plain)
                })
                .await
            }
            Job::AddProvider { preset, key } => self.add_provider(preset, key).await,
            Job::SignIn { provider } => self.sign_in(&provider).await,
            Job::LeaveSignIn => {
                self.tools.state().signing.take().inspect(|on| on.cancel());
                self.report(Report::SignIn(SignIn::Idle));
                Ok(())
            }
            Job::SignOut { provider } => {
                let auth = self.local.chatgpt_auth().map_err(plain)?;
                auth.sign_out().await.map_err(plain)?;
                self.has_access(&provider, auth.configured());
                Ok(())
            }
            Job::RemoveProvider { provider } => {
                self.local.remove_provider(&provider).await.map_err(plain)
            }
            Job::AddSource { address, key } => {
                let local = self.local.clone();
                apart(move || {
                    let key = key.map(|key| SecretValue::new(key.reveal()));
                    let added = local.add_usage_source(&source_name(&address), &address, key);
                    added.map(drop).map_err(plain)
                })
                .await
            }
            Job::RemoveSource { id } => {
                let local = self.local.clone();
                apart(move || local.remove_usage_source(&id).map(drop).map_err(plain)).await
            }
            Job::SaveToken { token } => {
                if HubToken::new(token.reveal()).is_none() {
                    return Err(tr!("That does not look like a token.").to_owned());
                }
                let secrets = self.tools.secrets.clone();
                apart(move || {
                    let token = SecretValue::new(token.reveal().trim());
                    secrets.set(HUB_TOKEN_KEY, token).map_err(plain)
                })
                .await?;
                self.report(Report::Token(true));
                Ok(())
            }
            Job::RemoveToken => {
                let secrets = self.tools.secrets.clone();
                apart(move || secrets.delete(HUB_TOKEN_KEY).map_err(plain)).await?;
                self.report(Report::Token(false));
                Ok(())
            }

            Job::LoadLocal => self.tell_local(),
            Job::SetLocal { key, value } => {
                let changed = self.local.set_local_model_setting(key, &value);
                changed.map(drop).map_err(plain)
            }
            Job::LoadEngine => {
                self.tell_engine().await;
                Ok(())
            }
            Job::CheckModel { name } => {
                self.check_model(name).await;
                Ok(())
            }
            Job::StartModel => {
                self.start_model().await;
                Ok(())
            }
            Job::LeaveModel => {
                self.leave_model().await;
                Ok(())
            }
            Job::MeasureSpeed => self.measure_speed().await,
            Job::LeaveSpeed => {
                self.leave_speed();
                Ok(())
            }
            Job::StopModel => {
                self.leave_speed();
                self.report(Report::Start(Start::Stopping));
                let stopped = self.local.unload_local_model().await;
                self.report(Report::Start(match stopped {
                    Ok(()) => Start::Idle,
                    Err(error) => Start::Failed(plain(error)),
                }));
                Ok(())
            }
            Job::DeleteModel { name } => self.delete_model(name).await,

            Job::LoadFacts => {
                let facts = apart({
                    let data = self.tools.data.clone();
                    move || Ok(facts(data))
                });
                self.report(Report::Facts(facts.await?));
                Ok(())
            }
            job @ (Job::LoadWork { .. }
            | Job::LoadContext { .. }
            | Job::LoadChange { .. }
            | Job::PutBack { .. }
            | Job::Export { .. }
            | Job::FindFiles { .. }
            | Job::SumUp { .. }
            | Job::Ask { .. }
            | Job::LeaveAsk { .. }) => self.beside_chat(job).await,
            Job::LoadVoices
            | Job::Dictate { .. }
            | Job::TalkLive { .. }
            | Job::StopListening
            | Job::ReadAloud { .. }
            | Job::StopReading
            | Job::PrepareVoice(_)
            | Job::GetVoice
            | Job::LeaveVoice
            | Job::RemoveVoice => self.voice_job(job).await,

            Job::CheckUpdate => {
                self.report(Report::Update(Update::Checking));
                let update = self.check_update().await;
                self.report(Report::Update(update.unwrap_or_else(Update::Failed)));
                Ok(())
            }
            Job::GetUpdate => {
                let update = self.get_update().await;
                self.report(Report::Update(update.unwrap_or_else(Update::Failed)));
                Ok(())
            }
            Job::InstallUpdate => {
                let update = self.tools.state().update.clone();
                let installed = apart(move || install(update.ok_or(tr!("Download it first."))?));
                match installed.await {
                    Ok(()) => {
                        self.tools.updated.store(true, Ordering::SeqCst);
                        self.report(Report::Update(Update::Installed));
                    }
                    Err(why) => self.report(Report::Update(Update::Failed(why))),
                }
                Ok(())
            }

            Job::LoadDevices => {
                let _telling = self.tools.telling.lock().await;
                let devices = apart({
                    let desk = self.clone();
                    move || Ok(desk.devices())
                });
                self.report(Report::Devices(devices.await?));
                Ok(())
            }
            Job::LetDevices(on) => {
                let desk = self.clone();
                let runtime = tokio::runtime::Handle::current();
                apart(move || desk.let_devices(on, runtime)).await
            }
            Job::WaitForDevice => {
                self.report(Report::Pairing(Pairing::Waiting(reached_at(PAIRING_PORT))));
                self.pair(|attempt, identity| attempt.wait(PAIRING_PORT, identity))
                    .await;
                Ok(())
            }
            Job::FindDevice { address } => {
                self.report(Report::Pairing(Pairing::Connecting));
                self.pair(move |attempt, identity| attempt.find(&address, identity))
                    .await;
                Ok(())
            }
            Job::KeepDevice { name } => {
                let met = self.tools.state().met.take();
                let met = met.ok_or(tr!("The device is gone. Pair again."))?;
                let desk = self.clone();
                apart(move || {
                    let device = pairing::record(&met, &name);
                    desk.local.save_paired_device(&device).map_err(plain)?;
                    desk.renew_paired()
                })
                .await?;
                self.report(Report::Pairing(Pairing::Idle));
                Ok(())
            }
            Job::LeavePairing => {
                let left = {
                    let mut state = self.tools.state();
                    state.met = None;
                    state.attempt.take()
                };
                left.inspect(|attempt| attempt.leave());
                self.report(Report::Pairing(Pairing::Idle));
                Ok(())
            }
            Job::ForgetDevice { id } => {
                let desk = self.clone();
                apart(move || {
                    desk.local.forget_paired_device(&id).map_err(plain)?;
                    desk.renew_paired()
                })
                .await
            }
            job => self.market_job(job, turn).await,
        }
    }

    // Providers

    /// Adds a provider from the list. The first one that can answer is also chosen.
    async fn add_provider(
        self: &Arc<Self>,
        preset: String,
        key: Option<Secret>,
    ) -> Result<(), String> {
        let known = self.local.provider_credential_configured(&preset);
        if let Some(key) = key {
            let (local, preset) = (self.local.clone(), preset.clone());
            apart(move || {
                local
                    .set_provider_credential(&preset, SecretValue::new(key.reveal()))
                    .map_err(plain)
            })
            .await?;
        }
        let added = self.add_preset(&preset).await;
        if added.is_err() && !known {
            // A key that belongs to nothing is not kept.
            let _ = self.local.remove_provider_credential(&preset);
        }
        added
    }

    async fn add_preset(self: &Arc<Self>, preset: &str) -> Result<(), String> {
        let info = PROVIDER_CATALOG.iter().find(|info| info.id == preset);
        let info = info.ok_or(tr!("That provider is not known."))?;
        let profiles = self.local.provider_profiles().map_err(plain)?;
        let command = if self.has_answering(profiles).await {
            // The chat stays with its model.
            AppCommand::SaveProviderProfile {
                profile: ProviderProfile {
                    id: info.id.to_owned(),
                    label: info.label.to_owned(),
                    kind: info.kind,
                    endpoint: info.default_endpoint.unwrap_or_default().to_owned(),
                    model: info.default_model.to_owned(),
                    selected: false,
                },
            }
        } else {
            AppCommand::AddProviderPreset {
                preset_id: preset.to_owned(),
            }
        };
        self.local.dispatch(command).await.map_err(plain)
    }

    /// Whether the provider that is chosen can answer.
    async fn has_answering(&self, profiles: Vec<ProviderProfile>) -> bool {
        let Some(chosen) = profiles.into_iter().find(|profile| profile.selected) else {
            return false;
        };
        if chosen.kind == ProviderKind::LocalLlamaCpp {
            return self.local.local_model_ready(&chosen.model).await;
        }
        let needs_key = PROVIDER_CATALOG
            .iter()
            .any(|info| info.id == chosen.id && info.credential_profile_id.is_some());
        !needs_key || self.local.provider_credential_configured(&chosen.id)
    }

    async fn sign_in(self: &Arc<Self>, provider: &str) -> Result<(), String> {
        if provider != PLAN {
            return Err(tr!("That provider has no sign-in.").to_owned());
        }
        let auth = self.local.chatgpt_auth().map_err(plain)?;
        let cancel = CancellationToken::new();
        if let Some(earlier) = self.tools.state().signing.replace(cancel.clone()) {
            earlier.cancel();
        }
        self.report(Report::SignIn(SignIn::Waiting));
        let signed_in = match self.tools.opens.clone() {
            Some(opens) => {
                auth.sign_in_through(false, cancel.clone(), move |page| opens(page))
                    .await
            }
            None => auth.sign_in_with_cancellation(false, cancel.clone()).await,
        };
        if cancel.is_cancelled() {
            // It was left, and the window says so already.
            return Ok(());
        }
        self.tools.state().signing = None;
        if let Err(error) = signed_in {
            self.report(Report::SignIn(SignIn::Failed(plain(error))));
            return Ok(());
        }
        self.has_access(PLAN, true);
        let profiles = self.local.provider_profiles().map_err(plain)?;
        if !profiles.iter().any(|profile| profile.id == PLAN) {
            self.add_preset(PLAN).await?;
        }
        self.report(Report::SignIn(SignIn::Idle));
        Ok(())
    }

    // Models on this computer

    fn tell_local(&self) -> Result<(), String> {
        let settings = self
            .local
            .configured_local_model_settings()
            .map_err(plain)?;
        let values = [
            ("kv-cache", {
                settings.kv_cache.map(|kind| match kind {
                    KvCacheType::F16 => "f16".to_owned(),
                    KvCacheType::Q8 => "q8_0".to_owned(),
                })
            }),
            ("flash-attention", {
                settings.flash_attention.map(|mode| match mode {
                    FlashAttention::On => "on".to_owned(),
                    FlashAttention::Auto => String::new(),
                    FlashAttention::Off => "off".to_owned(),
                })
            }),
            ("temperature", settings.temperature.map(|at| at.to_string())),
            ("top-p", settings.top_p.map(|at| at.to_string())),
            ("top-k", settings.top_k.map(|at| at.to_string())),
            (
                "repeat-penalty",
                settings.repeat_penalty.map(|at| at.to_string()),
            ),
        ];
        let set = values
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?)));
        self.report(Report::Local(set.collect::<BTreeMap<_, _>>()));
        Ok(())
    }

    fn start_of(&self, model: &LocalModelFile, memory: &MemoryFacts) -> SuggestedStart {
        start_with(model, memory, self.local.chosen_local_context(&model.name))
    }

    pub(super) async fn tell_engine(self: &Arc<Self>) {
        let _telling = self.tools.telling.lock().await;
        let secrets = self.tools.secrets.clone();
        let token = apart(move || Ok(hub_token(secrets.as_ref()).is_some())).await;
        self.report(Report::Token(token == Ok(true)));
        let Some(layout) = self.tools.layout() else {
            return self.report(Report::Engine(Engine::default()));
        };
        let desk = self.clone();
        let found = apart(move || {
            let memory = local_setup::memory_facts(&argentum_platform::detect_hardware());
            let models = local_model_files(&layout.models_dir).into_iter();
            let models = models.map(|model| {
                let start = desk.start_of(&model, &memory);
                LocalModel {
                    name: model.name,
                    bytes: model.size_bytes,
                    pictures: model.projector_bytes,
                    context: start.context_tokens,
                    fit: fit(start.fit),
                }
            });
            let offer = local_runtime_offers().first();
            let version = offer
                .filter(|_| local_setup::runtime_installed(&layout))
                .map(|offer| offer.version.to_owned());
            Ok((version, models.collect::<Vec<_>>(), fits(&memory)))
        });
        let (version, models, fits) = found.await.unwrap_or_default();
        self.report(Report::Engine(Engine {
            version,
            models,
            running: self.running().await,
            fits,
        }));
    }

    /// The local model that answers now.
    async fn running(&self) -> Option<String> {
        let profiles = self.local.provider_profiles().ok()?;
        let local = profiles
            .into_iter()
            .find(|profile| profile.kind == ProviderKind::LocalLlamaCpp)?;
        let ready = self.local.local_model_ready(&local.model).await;
        ready.then_some(local.model)
    }

    /// Goes back to what was chosen before a start that did not happen.
    async fn choose_earlier(&self) {
        let Some((provider_id, model)) = self.tools.state().before.take() else {
            return;
        };
        let local = provider_id == DEFAULT_PROVIDER_ID;
        let select = AppCommand::SelectProviderProfile {
            provider_id: provider_id.clone(),
        };
        let _ = self.local.dispatch(select).await;
        if local && !model.is_empty() {
            let select = AppCommand::SelectProviderModel { provider_id, model };
            let _ = self.local.dispatch(select).await;
        }
    }

    async fn check_model(self: &Arc<Self>, name: String) {
        let cancel = CancellationToken::new();
        {
            let mut state = self.tools.state();
            if state.starting.is_some() {
                return;
            }
            state.prepared = None;
            state.starting = Some(cancel.clone());
            if state.before.is_none() {
                let profiles = self.local.provider_profiles().unwrap_or_default();
                let chosen = profiles.into_iter().find(|profile| profile.selected);
                state.before = chosen.map(|profile| (profile.id, profile.model));
            }
        }
        self.report(Report::Start(Start::Checking(name.clone())));
        let checked = tokio::select! {
            checked = self.how_it_starts(&name) => Some(checked),
            () = cancel.cancelled() => None,
        };
        self.tools.state().starting = None;
        let start = match checked {
            Some(Ok((prepared, facts))) => {
                self.tools.state().prepared = Some(prepared);
                Start::Asks { name, facts }
            }
            Some(Err(why)) => {
                self.choose_earlier().await;
                Start::Failed(why)
            }
            None => {
                self.choose_earlier().await;
                Start::Idle
            }
        };
        self.report(Report::Start(start));
    }

    /// Checks the engine and the file, and says exactly what would run.
    async fn how_it_starts(
        self: &Arc<Self>,
        name: &str,
    ) -> Result<(PreparedLocalRuntime, Vec<(&'static str, String)>), String> {
        let layout = self.tools.layout().ok_or(tr!("There is no engine here."))?;
        let (desk, wanted) = (self.clone(), name.to_owned());
        let (model, start) = apart(move || {
            let memory = local_setup::memory_facts(&argentum_platform::detect_hardware());
            let mut models = local_model_files(&layout.models_dir).into_iter();
            let model = models.find(|model| model.name == wanted);
            let model = model.ok_or(tr!("The file of the model is gone."))?;
            let start = desk.start_of(&model, &memory);
            Ok((model, start))
        })
        .await?;
        let context = start.context_tokens;
        let selected = self.local.select_local_model(name, context).await;
        selected.map_err(plain)?;
        let prepared = self.local.prepare_local_model(name.to_owned()).await;
        let prepared = prepared.map_err(plain)?;
        let plan = prepared.plan();
        let size = |bytes| say::own_point(local_setup::size_text(bytes));
        let facts = vec![
            (tr!("Model"), size(model.size_bytes)),
            (
                tr!("Pictures"),
                match model.projector_bytes {
                    Some(bytes) => tr!("Reads them, {size}", size = size(bytes)),
                    None => tr!("Does not read them").to_owned(),
                },
            ),
            (
                tr!("Memory"),
                tr!("Up to {size}", size = size(plan.managed_job_memory_bytes)),
            ),
            (tr!(in "a model", "Runs"), fit(start.fit).label().to_owned()),
            (
                tr!("Context size"),
                tr!("{number}K tokens", number = plan.context_tokens / 1_024),
            ),
            (tr!("Engine"), format!("llama.cpp {}", plan.runtime_version)),
            (tr!("Program"), plan.program.display().to_string()),
            (
                tr!("Address"),
                tr!(
                    "{address}, only this computer",
                    address = format!("{}:{}", plan.host, plan.port)
                ),
            ),
            (tr!("SHA-256 of the model"), plan.model_sha256.clone()),
        ];
        Ok((prepared, facts))
    }

    async fn start_model(self: &Arc<Self>) {
        let cancel = CancellationToken::new();
        let prepared = {
            let mut state = self.tools.state();
            let Some(prepared) = state.prepared.take() else {
                return;
            };
            state.starting = Some(cancel.clone());
            prepared
        };
        let name = prepared.plan().model.clone();
        self.report(Report::Start(Start::Starting(name)));
        let started = self.local.activate_local_model(prepared, cancel.clone());
        let started = started.await;
        self.tools.state().starting = None;
        let start = match started {
            Ok(()) => {
                self.tools.state().before = None;
                Start::Idle
            }
            Err(error) => {
                self.choose_earlier().await;
                if cancel.is_cancelled() {
                    Start::Idle
                } else {
                    Start::Failed(plain(error))
                }
            }
        };
        self.report(Report::Start(start));
    }

    async fn leave_model(&self) {
        {
            let mut state = self.tools.state();
            state.prepared = None;
            if let Some(cancel) = &state.starting {
                // What works now ends, and says so itself.
                return cancel.cancel();
            }
        }
        self.choose_earlier().await;
        self.report(Report::Start(Start::Idle));
    }

    /// Times the model that runs. Nothing of it leaves this computer.
    async fn measure_speed(self: &Arc<Self>) -> Result<(), String> {
        let cancel = CancellationToken::new();
        {
            let mut state = self.tools.state();
            if state.measuring.is_some() {
                return Ok(());
            }
            state.measuring = Some(cancel.clone());
        }
        self.report(Report::Speed(Speed::Measuring));
        let measured = self.local.measure_local_speed(cancel.clone()).await;
        self.tools.state().measuring = None;
        if cancel.is_cancelled() {
            self.report(Report::Speed(Speed::Unknown));
            return Ok(());
        }
        let measured = match measured {
            Ok(measured) => measured,
            Err(error) => {
                self.report(Report::Speed(Speed::Unknown));
                return Err(plain(error));
            }
        };
        let tenths = (measured.tokens_per_second * 10.).round() as u64;
        let layout = self.tools.layout();
        let report = apart(move || {
            let hardware = argentum_platform::detect_hardware();
            let report = layout.and_then(|layout| {
                argentum_cli::speed::report_for(&measured, &layout.models_dir, &hardware).ok()
            });
            Ok(report)
        });
        let report = report.await?.map(|report| SpeedReport {
            facts: vec![
                (tr!("Model"), report.repo.clone()),
                (tr!("Size"), report.quant.clone()),
                (tr!("Graphics card"), report.gpu.clone()),
                (tr!("Memory"), tr!("{amount} GB", amount = report.ram_gb)),
                (
                    tr!("Speed"),
                    tr!(
                        "{speed} tokens/s",
                        speed = say::decimal(report.tokens_per_second, 1)
                    ),
                ),
            ],
            address: report.issue_url(),
        });
        self.report(Report::Speed(Speed::Is { tenths, report }));
        Ok(())
    }

    fn leave_speed(&self) {
        if let Some(cancel) = &self.tools.state().measuring {
            cancel.cancel();
        }
    }

    /// Stops a model whose files are about to change.
    async fn let_go_of(self: &Arc<Self>, name: &str) -> Result<(), String> {
        if self.running().await.as_deref() == Some(name) {
            self.leave_speed();
            self.local.unload_local_model().await.map_err(plain)?;
        }
        Ok(())
    }

    /// Takes away what lets a model read pictures.
    pub(super) async fn leave_pictures(
        self: &Arc<Self>,
        layout: Layout,
        file: String,
    ) -> Result<(), String> {
        self.let_go_of(&file).await?;
        apart(move || set_projector(&layout.models_dir, &file, None).map_err(plain)).await
    }

    async fn delete_model(self: &Arc<Self>, name: String) -> Result<(), String> {
        let layout = self.tools.layout().ok_or(tr!("There is no engine here."))?;
        self.let_go_of(&name).await?;
        apart(move || delete_model_files(&layout.models_dir, &name).map_err(plain)).await
    }

    // Updates

    async fn check_update(&self) -> Result<Update, String> {
        let release = argentum_update::check_latest().await.map_err(plain)?;
        if !argentum_update::is_newer(&release.version, argentum_update::CURRENT_VERSION) {
            return Ok(Update::Current);
        }
        let running = std::env::current_exe().ok();
        let blocked = running
            .as_deref()
            .and_then(argentum_update::install_blocker);
        let has_file = release.checksum_url.is_some()
            && running.is_some_and(|running| release.executable_for(&running).is_some());
        let by_hand = match blocked {
            Some(why) => Some(why.to_owned()),
            None => (!has_file).then(|| tr!("It has no file for this computer").to_owned()),
        };
        let found = Update::Found {
            version: release.version.clone(),
            page: release.page.clone(),
            by_hand,
        };
        self.tools.state().release = Some(release);
        Ok(found)
    }

    async fn get_update(&self) -> Result<Update, String> {
        let release = self.tools.state().release.clone();
        let release = release.ok_or(tr!("Look for updates first."))?;
        let running = std::env::current_exe().map_err(plain)?;
        let data = self.tools.data.as_ref();
        let folder = data
            .ok_or(tr!("There is no place for it."))?
            .join("updates");
        self.report(Report::Update(Update::Loading(0)));
        let mut last = 0;
        let loaded =
            argentum_update::download_verified(&release, &running, &folder, |received, total| {
                let whole = total.unwrap_or_default().max(1);
                let percent = received.saturating_mul(100) / whole;
                let percent = u8::try_from(percent.min(100)).unwrap_or(100);
                if total.is_some() && percent != last {
                    last = percent;
                    self.report(Report::Update(Update::Loading(percent)));
                }
            });
        let file = loaded.await.map_err(plain)?;
        self.tools.state().update = Some(file);
        Ok(Update::Ready(release.version))
    }

    // Devices

    fn devices(&self) -> Devices {
        Devices {
            paired: self
                .local
                .paired_devices()
                .unwrap_or_default()
                .into_iter()
                .map(|device| Device {
                    id: device.fingerprint,
                    name: device.name,
                })
                .collect(),
            open_at: self.tools.remote.port().map(reached_at),
        }
    }

    fn let_devices(&self, on: bool, runtime: tokio::runtime::Handle) -> Result<(), String> {
        if !on {
            self.tools.remote.stop();
            return Ok(());
        }
        let paired = self.paired_keys()?;
        if paired.is_empty() {
            return Err(tr!("Pair a device first.").to_owned());
        }
        let host = RemoteHost {
            client: self.tools.client.clone(),
            workspace: self.folder.clone(),
            runtime,
        };
        let identity = self.tools.identity()?;
        self.tools.remote.start(host, identity, paired).map(drop)
    }

    fn paired_keys(&self) -> Result<Vec<[u8; 32]>, String> {
        let paired = self.local.paired_devices().map_err(plain)?;
        Ok(pairing::keys(&paired))
    }

    /// Only devices that are paired now stay connected.
    fn renew_paired(&self) -> Result<(), String> {
        let paired = self.paired_keys()?;
        if paired.is_empty() {
            self.tools.remote.stop();
        } else {
            self.tools.remote.set_paired(paired);
        }
        Ok(())
    }

    async fn pair(
        self: &Arc<Self>,
        meet: impl FnOnce(&Attempt, &DeviceIdentity) -> Result<PairingOutcome, String> + Send + 'static,
    ) {
        let attempt = Arc::new(Attempt::default());
        let earlier = {
            let mut state = self.tools.state();
            state.met = None;
            state.attempt.replace(attempt.clone())
        };
        earlier.inspect(|attempt| attempt.leave());
        let met = apart({
            let (desk, attempt) = (self.clone(), attempt.clone());
            move || meet(&attempt, &desk.tools.identity()?)
        })
        .await;
        let report = {
            let mut state = self.tools.state();
            let current = state
                .attempt
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, &attempt));
            if !current {
                // It was left. Whatever came of it does not count.
                return;
            }
            state.attempt = None;
            match met {
                Ok(met) => {
                    let shown = Pairing::Compare {
                        number: met.comparison_code.clone(),
                        other: met.peer.fingerprint.clone(),
                    };
                    state.met = Some(met);
                    shown
                }
                Err(why) => Pairing::Failed(why),
            }
        };
        self.report(Report::Pairing(report));
    }
}

/// What is worth knowing when something is reported. Nothing of it is sent anywhere.
fn facts(data: Option<PathBuf>) -> Vec<(String, String)> {
    let hardware = argentum_platform::detect_hardware();
    let system = match std::env::consts::OS {
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let size = |bytes| say::own_point(local_setup::size_text(bytes));
    let mut facts = vec![(
        tr!("System").to_owned(),
        format!("{system}, {}", std::env::consts::ARCH),
    )];
    if hardware.system_memory_bytes > 0 {
        facts.push((tr!("Memory").to_owned(), size(hardware.system_memory_bytes)));
    }
    if let Some(gpu) = hardware.main_gpu() {
        let memory = size(gpu.dedicated_memory_bytes);
        facts.push((
            tr!("Graphics").to_owned(),
            format!("{}, {memory}", gpu.name),
        ));
    }
    if let Some(data) = data {
        facts.push((tr!("Data").to_owned(), data.display().to_string()));
    }
    facts
}

/// Puts the new version in the place of this one. It starts when this one has ended.
fn install(update: PathBuf) -> Result<(), String> {
    let running = std::env::current_exe().map_err(plain)?;
    if let Some(why) = argentum_update::install_blocker(&running) {
        return Err(why.to_owned());
    }
    argentum_update::swap_executable(&running, &update).map_err(plain)
}
