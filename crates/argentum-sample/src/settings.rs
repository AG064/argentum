// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the samples keep of the settings. The modes, tools and modules come from the
//! real registry, so a sample can do nothing the runtime would refuse.

use std::collections::BTreeMap;

use argentum_harness::{HarnessFacts, HarnessRegistry};
use argentum_providers::{LOCAL_PRESETS, PROVIDER_CATALOG, provider_tested};
use argentum_view::{
    access::Mode,
    desk::News,
    domain::{
        AccountBalance, AppCommand, AppEvent, AuditId, Capability, GrantScope, GrantSubject,
        HarnessExecutionPolicy, HarnessSnapshot, LayoutProfile, ProjectId, ProjectOverview,
        ProviderPresetSummary, ProviderProfile, ProviderStatus, ProviderUsageRow, RecordLine,
        SessionId, Sha256Digest, StandingApproval, UsageDayRow, UsageReport, UsageWindow,
        UsageWindowKind, VerificationRunnerId, VerificationRunnerInspection,
        VerificationRunnerReview,
        code::{CODE_CAPABILITY, CodeServer, LANGUAGES},
        goal_supervision::VerificationInputScope,
        hooks::{AgentHook, HookPoint},
        imports::{ImportItemView, ImportOrigin, ImportResultView},
        learning::{LearningCase, LearningState},
        memory::{MemoryAuthor, MemoryNote},
        model_tiers::{ChosenModel, ModelTierSettings},
        modules::ModuleSettings,
        recap::RecapAfter,
        run_budget::{CompactPoint, RunBudget},
        tool_limits::ToolLimitOverrides,
        usage_settings::{ModelPrice, UsageSettings, UsageSourceConfig},
    },
    jobs::{
        Device, Devices, Engine, Fit, InMemory, Job, LocalModel, Pairing, Report, SignIn, Speed,
        SpeedReport, Start, Update,
    },
    market::EXTENSIONS,
    voice::{OwnVoice, Stage},
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use super::{
    Script, at_once,
    market::{self, Shop},
    profile,
};

/// The file of the model that runs here.
const RUNS: &str = "Qwen3-Coder-Next-UD-Q2_K_XL.gguf";
const OWN_VOICE: &str = "Warden Titan";
const VOICE_BYTES: u64 = 496_800_000;

/// Tokens in thousands, for each of thirty days.
const DAYS: [u64; 30] = [
    420, 1_310, 2_240, 1_870, 640, 0, 0, 1_120, 2_960, 3_410, 1_540, 2_080, 380, 0, 1_760, 2_630,
    1_190, 3_050, 2_410, 910, 260, 1_980, 2_720, 3_880, 1_430, 2_190, 1_060, 540, 2_350, 1_280,
];
/// Models with their part of the tokens in percent.
const SHARES: [(&str, u64); 4] = [
    ("deepseek-flash", 58),
    (RUNS, 24),
    ("deepseek-pro", 14),
    ("claude-opus-5-6", 4),
];

pub struct Kept {
    now: OffsetDateTime,
    registry: HarnessRegistry,
    layout: LayoutProfile,
    policy: HarnessExecutionPolicy,
    modules: ModuleSettings,
    tools: ToolLimitOverrides,
    run: RunBudget,
    /// Models that are summarized at a point of their own.
    compact_at: Vec<CompactPoint>,
    usage: UsageSettings,
    tiers: ModelTierSettings,
    planner: Option<ChosenModel>,
    recap_after: RecapAfter,
    preset: Option<String>,
    local: BTreeMap<String, String>,
    keys: BTreeMap<String, bool>,
    limits: BTreeMap<String, u64>,
    memory: Vec<MemoryNote>,
    learning: LearningState,
    hooks: Vec<AgentHook>,
    allowed: Vec<StandingApproval>,
    projects: Vec<(&'static str, &'static str, bool)>,
    imports: Vec<ImportItemView>,
    imported: Vec<ImportResultView>,
    engine: Engine,
    shop: Shop,
    checked: Option<String>,
    token: bool,
    devices: Devices,
    voice: Stage,
    dictates: Option<u64>,
}

fn note(id: i64, text: &str) -> MemoryNote {
    MemoryNote {
        id,
        text: text.into(),
        author: MemoryAuthor::Owner,
        created_at: 0,
        updated_at: 0,
    }
}

fn case(id: i64, correction: &str, expected: &str) -> LearningCase {
    LearningCase {
        id,
        correction: correction.into(),
        repository: "argentum".into(),
        expected: vec![expected.into()],
        files: Vec::new(),
        created_at: 0,
    }
}

fn hook(line: &str, point: HookPoint, tool: Option<&str>, seconds: u64) -> AgentHook {
    AgentHook::typed(line, point, tool, seconds * 1_000, |_| false).expect("a sample")
}

/// What the services say is left.
pub fn left(profile: &str) -> AppEvent {
    let now = u64::try_from(OffsetDateTime::now_utc().unix_timestamp()).unwrap_or_default();
    let window = |kind, label: &str, tag: &str, percent, hours: u64| {
        let mut window = UsageWindow::new(kind, percent).named(label, tag);
        window.resets_at_unix_seconds = Some(now + hours * 3_600 + 1_200);
        window
    };
    let report = match profile {
        "deepseek" => UsageReport {
            balance: Some(AccountBalance {
                remaining: "18.40 USD".into(),
                short: "$18.40".into(),
                lines: vec!["Paid in: $16.00".into(), "Granted: $2.40".into()],
                ..AccountBalance::default()
            }),
            ..UsageReport::default()
        },
        "opencode-go" => UsageReport {
            windows: vec![
                window(UsageWindowKind::Session, "5-hour", "5h", 42, 3),
                window(UsageWindowKind::Weekly, "Weekly", "wk", 18, 52),
            ],
            ..UsageReport::default()
        },
        _ => UsageReport::default(),
    };
    AppEvent::UsageLoaded {
        profile_id: profile.into(),
        report: Some(report),
        error: String::new(),
    }
}

fn price(model: &str, input: u64, cached: u64, output: u64) -> ModelPrice {
    ModelPrice {
        model: model.into(),
        input,
        cached_input: Some(cached),
        output,
    }
}

fn runner(id: &str, available: bool) -> VerificationRunnerInspection {
    VerificationRunnerInspection {
        id: format!("project:{id}"),
        origin: "project".into(),
        available,
        approval_required: true,
        reason: (!available)
            .then(|| format!("executable '{id}' is unavailable on the trusted PATH")),
        definition_sha256: Some(Sha256Digest("1".repeat(64))),
        input_scope: None,
    }
}

/// A check every Rust project has.
fn cargo(id: &str) -> VerificationRunnerInspection {
    VerificationRunnerInspection {
        id: id.into(),
        origin: "built_in".into(),
        approval_required: false,
        ..runner("", true)
    }
}

impl Kept {
    fn own_voice(&self, stage: Stage) -> (u64, News) {
        let own = OwnVoice {
            name: OWN_VOICE.into(),
            bytes: VOICE_BYTES,
            from: argentum_update::voice::SOURCE.into(),
            license: argentum_update::voice::LICENSE.into(),
            stage,
        };
        (0, News::Report(Report::OwnVoice(Some(own))))
    }

    fn voices(&self) -> (u64, News) {
        let own = (self.voice == Stage::Here).then_some(OWN_VOICE);
        let others = ["Microsoft David", "Microsoft Irina"];
        let all = own.into_iter().chain(others).map(str::to_owned);
        (0, News::Report(Report::Voices(all.collect())))
    }

    /// `chats` are the open chat and another one.
    pub fn new(now: OffsetDateTime, chats: [(SessionId, String); 2]) -> Self {
        let registry = HarnessRegistry::built_in().expect("the built-in registry is complete");
        let mut policy = registry
            .apply_execution_profile(&HarnessExecutionPolicy::default(), Mode::Guided.id())
            .expect("Guided is built in");
        for module in [
            "module.web-search",
            "module.web-fetch",
            "module.images",
            "module.voice-input",
            "module.read-aloud",
            "module.learn-corrections",
            "module.widgets",
            "module.helpers",
            CODE_CAPABILITY,
            "module.hooks",
            EXTENSIONS,
        ] {
            if let Ok(next) = registry.owner_set_capability_enabled(&policy, module, true) {
                policy = next;
            }
        }
        let modules = ModuleSettings::from([
            (
                "web-search".into(),
                BTreeMap::from([(
                    "search-address".into(),
                    "http://127.0.0.1:8888/search".into(),
                )]),
            ),
            (
                "read-aloud".into(),
                BTreeMap::from([("voice".into(), OWN_VOICE.into())]),
            ),
        ]);
        let item = |id: &str, kind: &str, name: &str, origin| ImportItemView {
            id: id.into(),
            kind: kind.into(),
            name: name.into(),
            origin,
            summary: String::new(),
            source_path: String::new(),
            destination: None,
            dropped: Vec::new(),
            conflict: None,
            importable: true,
        };
        let known = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
        };
        Self {
            now,
            registry,
            layout: LayoutProfile::default(),
            policy,
            modules,
            tools: ToolLimitOverrides::default(),
            run: RunBudget::default(),
            compact_at: Vec::new(),
            usage: UsageSettings {
                prices: vec![
                    price("deepseek-flash", 70_000, 7_000, 280_000),
                    price("deepseek-pro", 270_000, 27_000, 1_100_000),
                    price("claude-opus-5-6", 5_000_000, 500_000, 25_000_000),
                ],
                ..UsageSettings::default()
            },
            tiers: ModelTierSettings::default(),
            planner: None,
            recap_after: RecapAfter::default(),
            preset: None,
            local: BTreeMap::new(),
            keys: BTreeMap::from([("deepseek".into(), true), ("anthropic".into(), true)]),
            limits: BTreeMap::from([("deepseek".into(), 40_000_000)]),
            memory: vec![
                note(1, "Imports must stay in one transaction"),
                note(2, "Use rebase for pull requests"),
                note(3, "Tests run with cargo test, not nextest"),
                note(4, "The phone build needs NDK 29"),
            ],
            learning: LearningState {
                next_id: 3,
                cases: vec![
                    case(
                        1,
                        "Run clippy before a pull request",
                        "cargo clippy --all-targets",
                    ),
                    case(
                        2,
                        "Test the crate that changed",
                        "cargo test -p argentum-store",
                    ),
                ],
                ..LearningState::default()
            },
            hooks: vec![
                hook("git fetch origin", HookPoint::RunStart, None, 60),
                hook(
                    "node scripts/lint-staged.js",
                    HookPoint::BeforeTool,
                    Some("git_write"),
                    30,
                ),
                hook("cargo fmt", HookPoint::AfterTool, Some("edit_text"), 30),
                hook("dprint fmt", HookPoint::AfterTool, Some("write_text"), 30),
            ],
            allowed: allowed(now, chats),
            projects: vec![
                ("argentum", "A:\\projects\\argentum", true),
                ("website", "A:\\projects\\website", true),
                ("notes", "A:\\projects\\notes", true),
            ],
            imports: vec![
                item("1", "mcp_server", "context7", ImportOrigin::ClaudeCodeUser),
                item("2", "skill", "release-notes", ImportOrigin::ClaudeCodeUser),
                item("3", "command", "review", ImportOrigin::ClaudeCodeUser),
                item("4", "mcp_server", "postgres", ImportOrigin::CodexUser),
            ],
            imported: Vec::new(),
            shop: Shop::new(),
            engine: market::engine(
                vec![
                    LocalModel {
                        name: RUNS.into(),
                        bytes: 30_131_000_000,
                        pictures: None,
                        context: 65_536,
                        fit: Fit::Shared,
                    },
                    LocalModel {
                        name: "gemma-4-12b-it-Q4_K_M.gguf".into(),
                        bytes: 7_300_000_000,
                        pictures: Some(175_115_840),
                        context: 32_768,
                        fit: Fit::Graphics,
                    },
                ],
                RUNS,
            ),
            checked: None,
            token: false,
            voice: Stage::Here,
            dictates: None,
            devices: Devices {
                paired: vec![known("a1", "Pixel 9"), known("b2", "Galaxy Tab")],
                open_at: None,
            },
        }
    }

    /// The model that runs here, with most of it in the memory of the computer.
    pub fn in_memory(&self) -> Report {
        let runs = |model: &&LocalModel| Some(&model.name) == self.engine.running.as_ref();
        let model = self.engine.models.iter().find(runs);
        Report::InMemory(model.map(|model| InMemory {
            model: model.name.clone(),
            loading: false,
            bytes: Some(model.bytes / 5 * 4),
        }))
    }

    /// Nothing was added, saved or written yet.
    pub fn never_used(&mut self) {
        self.keys = BTreeMap::from([(super::HERE.into(), false)]);
        self.engine.version = None;
        self.engine.models.clear();
        self.engine.running = None;
        self.memory.clear();
        self.learning = LearningState::default();
        self.hooks.clear();
        self.allowed.clear();
        self.projects = vec![("argentum", "A:\\projects\\argentum", true)];
        self.voice = Stage::Absent;
        self.devices.paired.clear();
    }

    /// Adds a provider. It is used at once where nothing else can answer.
    fn put(&self, mut added: ProviderProfile, profiles: &mut Vec<ProviderProfile>) {
        let idle = self.engine.running.is_none();
        for one in profiles.iter_mut().filter(|one| one.selected) {
            if one.id == super::HERE && idle {
                one.selected = false;
                added.selected = true;
            }
        }
        profiles.push(added);
    }

    /// The model files of this computer and their names. A phone runs no models itself.
    pub fn here(&self) -> Vec<(String, String)> {
        let models = self.engine.models.iter();
        models
            .filter(|_| self.engine.version.is_some() && !cfg!(target_os = "android"))
            .map(|model| {
                let name = model.name.trim_end_matches(".gguf").to_owned();
                (model.name.clone(), name)
            })
            .collect()
    }

    pub fn is_on(&self, capability: &str) -> bool {
        self.registry
            .capability_is_enabled(&self.policy, capability)
    }

    pub fn harness(&self) -> HarnessSnapshot {
        self.registry
            .snapshot(&self.layout, &self.policy, &HarnessFacts::default())
    }

    fn harness_event(&self) -> AppEvent {
        AppEvent::HarnessSnapshotLoaded(self.harness())
    }

    fn hooks_event(&self) -> AppEvent {
        AppEvent::AgentHooksSnapshot {
            hooks: self.hooks.clone(),
        }
    }

    pub fn start(&self) -> Vec<AppEvent> {
        self.keys
            .iter()
            .map(
                |(provider_id, configured)| AppEvent::ProviderCredentialStatus {
                    provider_id: provider_id.clone(),
                    configured: *configured,
                },
            )
            .collect()
    }

    /// Answers a command about the settings. `None` when it is about something else.
    pub fn command(
        &mut self,
        command: &AppCommand,
        profiles: &mut Vec<ProviderProfile>,
    ) -> Option<Vec<AppEvent>> {
        let one = |event| Some(vec![event]);
        match command {
            AppCommand::SelectExecutionProfile { profile_id } => {
                let next = self
                    .registry
                    .apply_execution_profile(&self.policy, profile_id);
                self.policy = next.unwrap_or_else(|_| self.policy.clone());
                one(self.harness_event())
            }
            AppCommand::SetHarnessCapabilityEnabled {
                capability_id,
                enabled,
            } => {
                let next = self.registry.owner_set_capability_enabled(
                    &self.policy,
                    capability_id,
                    *enabled,
                );
                self.policy = next.unwrap_or_else(|_| self.policy.clone());
                if capability_id == EXTENSIONS {
                    self.shop.turn(*enabled);
                }
                one(self.harness_event())
            }
            AppCommand::SetSurfaceVisibility { surface, visible } => {
                let next = self
                    .registry
                    .set_surface_visibility(&self.layout, *surface, *visible);
                self.layout = next.unwrap_or_else(|_| self.layout.clone());
                one(self.harness_event())
            }
            AppCommand::LoadModuleSettings => one(self.modules_event()),
            AppCommand::SetModuleSetting {
                module_id,
                key,
                value,
            } => {
                let values = self.modules.entry(module_id.clone()).or_default();
                if value.is_empty() {
                    values.remove(key);
                } else {
                    values.insert(key.clone(), value.clone());
                }
                one(self.modules_event())
            }
            AppCommand::LoadLimits => one(self.limits_event()),
            AppCommand::SaveLimits {
                tool_limits,
                run_budget,
            } => {
                self.tools = *tool_limits;
                self.run = *run_budget;
                one(self.limits_event())
            }
            AppCommand::SetCompactAt {
                profile_id,
                model,
                percent,
            } => {
                let own =
                    |point: &CompactPoint| point.profile_id == *profile_id && point.model == *model;
                self.compact_at.retain(|point| !own(point));
                self.compact_at.extend(percent.map(|percent| CompactPoint {
                    profile_id: profile_id.clone(),
                    model: model.clone(),
                    percent,
                }));
                one(self.limits_event())
            }
            AppCommand::LoadUsageSettings => one(self.usage_event()),
            AppCommand::SaveUsageSettings { settings } => {
                self.usage = settings.clone();
                one(self.usage_event())
            }
            AppCommand::LoadModelTiers => one(self.tiers_event(profiles)),
            AppCommand::SaveModelTiers { settings } => {
                self.tiers = settings.clone();
                one(self.tiers_event(profiles))
            }
            AppCommand::SetRecapAfter { after } => {
                self.recap_after = *after;
                one(self.tiers_event(profiles))
            }
            AppCommand::SetPlanModel { model } => {
                self.planner.clone_from(model);
                one(self.tiers_event(profiles))
            }
            AppCommand::LoadLocalPresets => one(self.presets_event()),
            AppCommand::SetLocalPreset { preset } => {
                self.preset.clone_from(preset);
                one(self.presets_event())
            }
            AppCommand::ListProviderPresets => one(presets()),
            AppCommand::ProbeProvider { provider_id } => {
                let profile = profiles.iter().find(|one| one.id == *provider_id)?;
                one(AppEvent::ProviderStatus(ProviderStatus {
                    profile_id: profile.id.clone(),
                    kind: profile.kind,
                    label: profile.label.clone(),
                    endpoint: profile.endpoint.clone(),
                    connected: true,
                    detail: String::new(),
                }))
            }
            AppCommand::SaveProviderProfile { profile } => {
                profiles.retain(|one| one.id != profile.id);
                profiles.push(profile.clone());
                one(listed(profiles))
            }
            AppCommand::SetProviderSpendLimit {
                profile_id,
                monthly_tokens,
            } => {
                match monthly_tokens {
                    Some(limit) => self.limits.insert(profile_id.clone(), *limit),
                    None => self.limits.remove(profile_id),
                };
                one(self.used())
            }
            AppCommand::LoadProviderUsage => one(self.used()),
            AppCommand::LoadUsage { profile_id } => one(left(profile_id)),
            AppCommand::SetProjectListed {
                workspace_root,
                listed,
            } => {
                for project in &mut self.projects {
                    if project.1 == workspace_root {
                        project.2 = *listed;
                    }
                }
                one(self.used())
            }
            AppCommand::LoadUsageSources => one(AppEvent::UsageSourcesLoaded {
                readings: Vec::new(),
            }),
            AppCommand::ListMemory => one(self.memory_event()),
            AppCommand::AddMemoryNote { text } => {
                let id = self.memory.iter().map(|note| note.id).max().unwrap_or(0) + 1;
                self.memory.insert(0, note(id, text));
                one(self.memory_event())
            }
            AppCommand::UpdateMemoryNote { id, text } => {
                for note in self.memory.iter_mut().filter(|note| note.id == *id) {
                    note.text.clone_from(text);
                }
                one(self.memory_event())
            }
            AppCommand::DeleteMemoryNote { id } => {
                self.memory.retain(|note| note.id != *id);
                one(self.memory_event())
            }
            AppCommand::ListAgentHooks => one(self.hooks_event()),
            AppCommand::ListCodeServers => {
                let servers = LANGUAGES.iter().map(|language| CodeServer {
                    language: language.label.into(),
                    server: language.server.into(),
                    home: language.home.into(),
                    found: !["python", "go"].contains(&language.id),
                    running: false,
                });
                one(AppEvent::CodeServersLoaded {
                    servers: servers.collect(),
                })
            }
            AppCommand::AddAgentHook { hook } => {
                self.hooks.push(hook.clone());
                one(self.hooks_event())
            }
            AppCommand::RemoveAgentHook { hook_id } => {
                self.hooks.retain(|hook| hook.id != *hook_id);
                one(self.hooks_event())
            }
            AppCommand::LoadLearning => one(self.learning_event()),
            AppCommand::AddCorrection {
                correction,
                expected,
            } => {
                let id = self.learning.next_id;
                self.learning.next_id += 1;
                let mut added = case(id, correction, "");
                added.expected.clone_from(expected);
                self.learning.cases.insert(0, added);
                one(self.learning_event())
            }
            AppCommand::RemoveCorrection { case_id } => {
                self.learning.cases.retain(|case| case.id != *case_id);
                one(self.learning_event())
            }
            AppCommand::InspectVerificationRunners => {
                one(AppEvent::VerificationRunnerInspectionSnapshot {
                    runners: vec![
                        runner("workspace-tests", true),
                        runner("clippy", true),
                        runner("phone-build", false),
                        cargo("cargo-test-locked"),
                        cargo("cargo-clippy-strict"),
                    ],
                })
            }
            AppCommand::ReviewProjectVerification { runner } => {
                one(AppEvent::VerificationRunnerReviewSnapshot {
                    review: review(runner.clone()),
                })
            }
            AppCommand::ApproveProjectVerification { runner, .. } => {
                let target = format!("fixed runners: {}", runner.id());
                self.allowed.push(approval(
                    self.now,
                    action("verify", &target),
                    None,
                    Capability::Verify,
                    (0, 0),
                ));
                one(self.allowed_event())
            }
            AppCommand::ListStandingApprovals => one(self.allowed_event()),
            AppCommand::RevokeStandingApproval { audit_id } => {
                self.allowed.retain(|one| one.audit_id != *audit_id);
                one(self.allowed_event())
            }
            AppCommand::ScanImports => one(self.imports_event()),
            AppCommand::ImportItems { ids } => {
                let done = ids.iter().map(|id| ImportResultView {
                    id: id.clone(),
                    imported: true,
                    detail: String::new(),
                });
                self.imported.extend(done);
                one(self.imports_event())
            }
            AppCommand::LoadInstructions { .. } => {
                let line = |label: &str| RecordLine {
                    label: label.into(),
                    detail: String::new(),
                };
                one(AppEvent::InstructionsSnapshot {
                    summary: String::new(),
                    documents: vec![
                        line("#1 AGENTS.md"),
                        line("#2 crates/argentum-store/AGENTS.md"),
                    ],
                    selections: Vec::new(),
                    error: String::new(),
                })
            }
            _ => None,
        }
    }

    pub fn job(&mut self, job: Job, profiles: &mut Vec<ProviderProfile>) -> Script {
        // The first server or skill turns their module on.
        let opens = matches!(job, Job::PutItem { on: true, .. }) && !self.shop.open;
        if opens {
            let next = self
                .registry
                .owner_set_capability_enabled(&self.policy, EXTENSIONS, true);
            self.policy = next.unwrap_or_else(|_| self.policy.clone());
            self.shop.turn(true);
        }
        if let Some(mut script) = self.shop.job(&job, &mut self.engine) {
            if opens {
                script.insert(0, at_once(self.harness_event()));
            }
            return script;
        }
        let say = |report| (0, News::Report(report));
        let done = |job: &Job| say(Report::Done(job.clone()));
        let key = |provider: &str, configured| {
            at_once(AppEvent::ProviderCredentialStatus {
                provider_id: provider.to_owned(),
                configured,
            })
        };
        match &job {
            Job::SaveKey { provider, .. } => {
                self.keys.insert(provider.clone(), true);
                vec![key(provider, true), done(&job)]
            }
            Job::RemoveKey { provider } | Job::SignOut { provider } => {
                self.keys.insert(provider.clone(), false);
                vec![key(provider, false), done(&job)]
            }
            Job::AddProvider { preset, .. } => {
                let Some(info) = PROVIDER_CATALOG.iter().find(|one| one.id == preset) else {
                    return Script::new();
                };
                let mut added = profile(info.id, info.label, info.default_model, false);
                added.endpoint = info.default_endpoint.unwrap_or_default().into();
                self.put(added, profiles);
                self.keys.insert(preset.clone(), true);
                vec![at_once(listed(profiles)), key(preset, true), done(&job)]
            }
            Job::SignIn { provider } => {
                self.keys.insert(provider.clone(), true);
                self.put(
                    profile("chatgpt", "ChatGPT plan", "gpt-5.6", false),
                    profiles,
                );
                vec![
                    say(Report::SignIn(SignIn::Waiting)),
                    (1_600, News::Report(Report::SignIn(SignIn::Idle))),
                    at_once(listed(profiles)),
                    key(provider, true),
                    done(&job),
                ]
            }
            Job::RemoveProvider { provider } => {
                profiles.retain(|one| one.id != *provider);
                if !profiles.iter().any(|one| one.selected)
                    && let Some(first) = profiles.first_mut()
                {
                    first.selected = true;
                }
                self.keys.remove(provider);
                vec![at_once(listed(profiles)), done(&job)]
            }
            Job::AddSource { address, .. } => {
                let id = self.usage.free_source_id().unwrap_or_default();
                self.usage.sources.push(UsageSourceConfig {
                    id,
                    label: String::new(),
                    url: address.clone(),
                });
                vec![at_once(self.usage_event()), done(&job)]
            }
            Job::RemoveSource { id } => {
                self.usage.sources.retain(|source| source.id != *id);
                vec![at_once(self.usage_event()), done(&job)]
            }
            Job::SaveToken { .. } | Job::RemoveToken => {
                self.token = matches!(job, Job::SaveToken { .. });
                vec![say(Report::Token(self.token)), done(&job)]
            }
            Job::LoadLocal => vec![say(Report::Local(self.local.clone()))],
            Job::SetLocal { key, value } => {
                if value.is_empty() {
                    self.local.remove(*key);
                } else {
                    self.local.insert((*key).to_owned(), value.clone());
                }
                vec![say(Report::Local(self.local.clone()))]
            }
            Job::LoadEngine => vec![
                say(Report::Engine(self.engine.clone())),
                say(Report::Token(self.token)),
            ],
            Job::CheckModel { name } => {
                self.checked = Some(name.clone());
                let model = self.engine.models.iter().find(|one| one.name == *name);
                let context = model.map_or(8_192, |model| model.context);
                let facts = vec![
                    ("Memory", "7.1 GB".to_owned()),
                    ("Context size", format!("{context} tokens")),
                    ("Address", "127.0.0.1, only this computer".to_owned()),
                ];
                let asks = Start::Asks {
                    name: name.clone(),
                    facts,
                };
                vec![
                    say(Report::Start(Start::Checking(name.clone()))),
                    (900, News::Report(Report::Start(asks))),
                ]
            }
            Job::StartModel => {
                let Some(name) = self.checked.take() else {
                    return Script::new();
                };
                self.engine.running = Some(name.clone());
                vec![
                    say(Report::Start(Start::Starting(name.clone()))),
                    say(Report::InMemory(Some(InMemory {
                        model: name,
                        loading: true,
                        bytes: None,
                    }))),
                    (1_800, News::Report(Report::Start(Start::Idle))),
                    say(self.in_memory()),
                    say(Report::Engine(self.engine.clone())),
                ]
            }
            Job::MeasureSpeed => {
                let facts = vec![
                    ("Model", "unsloth/Qwen3-Coder-Next-GGUF".to_owned()),
                    ("Size", "UD-Q2_K_XL".to_owned()),
                    ("Graphics card", "NVIDIA GeForce RTX 2070".to_owned()),
                    ("Memory", "48 GB".to_owned()),
                    ("Speed", "11.4 tokens/s".to_owned()),
                ];
                let report = SpeedReport {
                    facts,
                    address: "https://github.com/AG064/argentum/issues/new".into(),
                };
                let speed = Speed::Is {
                    tenths: 114,
                    report: Some(report),
                };
                vec![
                    say(Report::Speed(Speed::Measuring)),
                    (2_400, News::Report(Report::Speed(speed))),
                ]
            }
            Job::LeaveSpeed => vec![say(Report::Speed(Speed::Unknown))],
            Job::StopModel => {
                self.engine.running = None;
                vec![
                    say(self.in_memory()),
                    say(Report::Start(Start::Idle)),
                    say(Report::Engine(self.engine.clone())),
                ]
            }
            Job::DeleteModel { name } => {
                self.engine.models.retain(|model| model.name != *name);
                vec![say(Report::Engine(self.engine.clone())), done(&job)]
            }
            Job::LoadFacts => vec![say(Report::Facts(vec![
                (tr!("System").into(), "Windows 11".into()),
                (tr!("Memory").into(), "32 GB".into()),
                (tr!("Graphics").into(), "GeForce RTX 2070, 8 GB".into()),
            ]))],
            Job::LoadVoices => vec![self.own_voice(self.voice), self.voices()],
            Job::GetVoice => {
                const PARTS: u64 = 40;
                let parts = (1..=PARTS).map(|part| {
                    (
                        90,
                        self.own_voice(Stage::Coming(VOICE_BYTES / PARTS * part)).1,
                    )
                });
                let mut script = vec![self.own_voice(Stage::Coming(0))];
                script.extend(parts);
                self.voice = Stage::Here;
                script.extend([self.own_voice(self.voice), self.voices(), done(&job)]);
                script
            }
            Job::LeaveVoice | Job::RemoveVoice => {
                self.voice = Stage::Absent;
                vec![self.own_voice(self.voice), self.voices()]
            }
            // Nothing is heard and nothing sounds. A sentence is made up.
            Job::Dictate { id } => {
                self.dictates = Some(*id);
                Script::new()
            }
            Job::StopListening => match self.dictates.take() {
                Some(id) => vec![(
                    500,
                    News::Report(Report::Dictated {
                        id,
                        words: Ok("Add a test for an empty file.".into()),
                    }),
                )],
                None => Script::new(),
            },
            Job::ReadAloud { id, .. } => vec![(
                4000,
                News::Report(Report::ReadOut {
                    id: *id,
                    trouble: None,
                }),
            )],
            Job::TalkLive { .. } | Job::StopReading | Job::PrepareVoice(_) => Script::new(),
            Job::CheckUpdate => vec![
                say(Report::Update(Update::Checking)),
                (700, News::Report(Report::Update(Update::Current))),
            ],
            Job::LoadDevices => vec![say(Report::Devices(self.devices.clone()))],
            Job::LetDevices(on) => {
                self.devices.open_at = on.then(|| "192.168.1.20:47911".into());
                vec![say(Report::Devices(self.devices.clone()))]
            }
            Job::WaitForDevice => vec![say(Report::Pairing(Pairing::Waiting(
                "192.168.1.20:47910".into(),
            )))],
            Job::FindDevice { .. } => vec![
                say(Report::Pairing(Pairing::Connecting)),
                (
                    900,
                    News::Report(Report::Pairing(Pairing::Compare {
                        number: "482913".into(),
                        other: "Work laptop".into(),
                    })),
                ),
            ],
            Job::KeepDevice { name } => {
                self.devices.paired.push(Device {
                    id: Uuid::new_v4().to_string(),
                    name: name.clone(),
                });
                vec![
                    say(Report::Pairing(Pairing::Idle)),
                    say(Report::Devices(self.devices.clone())),
                    done(&job),
                ]
            }
            Job::ForgetDevice { id } => {
                self.devices.paired.retain(|device| device.id != *id);
                vec![say(Report::Devices(self.devices.clone())), done(&job)]
            }
            _ => Script::new(),
        }
    }

    fn modules_event(&self) -> AppEvent {
        AppEvent::ModuleSettingsSnapshot {
            settings: self.modules.clone(),
        }
    }

    fn limits_event(&self) -> AppEvent {
        AppEvent::LimitsLoaded {
            tool_limits: self.tools,
            command_line: ToolLimitOverrides::default(),
            run_budget: self.run,
            compact_at: self.compact_at.clone(),
            can_save_tool_limits: true,
        }
    }

    fn usage_event(&self) -> AppEvent {
        AppEvent::UsageSettingsLoaded {
            settings: self.usage.clone(),
        }
    }

    fn tiers_event(&self, profiles: &[ProviderProfile]) -> AppEvent {
        AppEvent::ModelTiersLoaded {
            settings: self.tiers.clone(),
            profiles: profiles
                .iter()
                .map(|profile| (profile.id.clone(), profile.label.clone()))
                .collect(),
            selected_profile_id: profiles
                .iter()
                .find(|profile| profile.selected)
                .map(|profile| profile.id.clone()),
            plan_model: self.planner.clone(),
            recap_after: self.recap_after,
            notice: None,
            refused: false,
        }
    }

    fn presets_event(&self) -> AppEvent {
        AppEvent::LocalPresetsLoaded {
            presets: LOCAL_PRESETS
                .iter()
                .map(|preset| (preset.id.to_owned(), preset.label.to_owned()))
                .collect(),
            chosen: self.preset.clone(),
            suggested: "gpu-8gb".into(),
        }
    }

    fn memory_event(&self) -> AppEvent {
        AppEvent::MemorySnapshot {
            notes: self.memory.clone(),
            notice: None,
            refused: false,
        }
    }

    fn learning_event(&self) -> AppEvent {
        AppEvent::LearningSnapshot {
            state: Box::new(self.learning.clone()),
            most_requests: 24,
            notice: None,
            refused: false,
            operation: None,
        }
    }

    fn allowed_event(&self) -> AppEvent {
        AppEvent::StandingApprovalsLoaded {
            approvals: self.allowed.clone(),
        }
    }

    fn imports_event(&self) -> AppEvent {
        AppEvent::ImportScanSnapshot {
            items: self.imports.clone(),
            problems: Vec::new(),
            results: self.imported.clone(),
        }
    }

    /// This month, the last thirty days, and the projects.
    fn used(&self) -> AppEvent {
        let row = |profile_id: &str, tokens| ProviderUsageRow {
            profile_id: profile_id.into(),
            turns: 212,
            input_tokens: tokens,
            output_tokens: 0,
            total_tokens: tokens,
            compaction_tokens: 0,
            month_tokens: tokens,
            monthly_limit: self.limits.get(profile_id).copied(),
            rate_limits: None,
        };
        let today = self.now.date();
        let daily = DAYS.iter().enumerate().flat_map(|(ix, thousands)| {
            let back = i64::try_from(DAYS.len() - 1 - ix).unwrap_or_default();
            let day = (today - Duration::days(back)).to_string();
            SHARES
                .iter()
                .filter(|_| *thousands > 0)
                .map(move |(model, part)| {
                    let input = thousands * 10 * part;
                    UsageDayRow {
                        day: day.clone(),
                        model: (*model).into(),
                        turns: 4,
                        input_tokens: input * 9 / 10,
                        cached_input_tokens: input * 6 / 10,
                        output_tokens: input / 10,
                    }
                })
        });
        let listed = self.projects.iter().filter(|(_, _, listed)| *listed);
        let projects = listed.map(|(name, folder, _)| {
            let current = *name == "argentum";
            ProjectOverview {
                name: (*name).into(),
                workspace_root: (*folder).into(),
                sessions: 7,
                last_activity: None,
                input_tokens: match *name {
                    "argentum" => 49_700_000,
                    "website" => 8_100_000,
                    _ => 0,
                },
                output_tokens: 0,
                current,
            }
        });
        AppEvent::ProviderUsageLoaded {
            rows: vec![row("deepseek", 12_400_000), row("anthropic", 1_200_000)],
            daily: daily.collect(),
            projects: projects.collect(),
        }
    }
}

fn listed(profiles: &[ProviderProfile]) -> AppEvent {
    AppEvent::ProviderProfilesSnapshot {
        profiles: profiles.to_vec(),
    }
}

fn presets() -> AppEvent {
    let presets = PROVIDER_CATALOG.iter().map(|preset| ProviderPresetSummary {
        id: preset.id.to_owned(),
        label: preset.label.to_owned(),
        kind: preset.kind,
        endpoint: preset.default_endpoint.map(str::to_owned),
        default_model: preset.default_model.to_owned(),
        credential_profile_id: preset.credential_profile_id.map(str::to_owned),
        api_key_env: preset.api_key_env.map(str::to_owned),
        docs_url: preset.docs_url.to_owned(),
        local: preset.local,
        supported: preset.supported,
        group: preset.group.as_str().to_owned(),
        notes: preset.notes.to_owned(),
        tested: provider_tested(preset.id),
    });
    AppEvent::ProviderPresetsSnapshot {
        presets: presets.collect(),
    }
}

fn action(tool: &str, target: &str) -> GrantSubject {
    GrantSubject::Action {
        tool_id: tool.into(),
        target: target.into(),
        binding: Sha256Digest(String::new()),
    }
}

fn approval(
    now: OffsetDateTime,
    subject: GrantSubject,
    title: Option<String>,
    capability: Capability,
    (days, uses): (i64, u64),
) -> StandingApproval {
    StandingApproval {
        audit_id: AuditId::new_v4(),
        grant_ids: Vec::new(),
        capabilities: vec![capability],
        scope: subject.scope(),
        subject,
        session_title: title,
        created_at: now - Duration::days(days + 3),
        uses,
        last_used_at: (uses > 0).then(|| now - Duration::days(days)),
    }
}

fn allowed(now: OffsetDateTime, chats: [(SessionId, String); 2]) -> Vec<StandingApproval> {
    let shell = |command: &str, used| {
        let target = format!("{command}\ncwd workspace root; timeout 120000 ms; environment none");
        let subject = action("execute_shell", &target);
        approval(now, subject, None, Capability::ExecuteShell, used)
    };
    let site = |host: &str, used| {
        let subject = action("web_fetch", host);
        approval(now, subject, None, Capability::Network, used)
    };
    let [(open, open_title), (other, other_title)] = chats;
    let session = |session_id, title, capability, used| {
        let subject = GrantSubject::Session { session_id };
        approval(now, subject, Some(title), capability, used)
    };
    let project_id = ProjectId::new_v4();
    let mut all = vec![
        session(open, open_title, Capability::ExecuteShell, (0, 6)),
        shell("cargo test -p argentum-store", (0, 42)),
        shell("cargo clippy --all-targets", (0, 17)),
        shell("cargo fmt --check", (1, 31)),
        shell("cargo build --release", (41, 3)),
        shell("git fetch", (0, 12)),
        shell("git log --oneline -20", (1, 55)),
        shell("gh pr view 182", (4, 9)),
        site("docs.rs", (0, 28)),
        site("crates.io", (3, 19)),
        approval(
            now,
            GrantSubject::Workspace { project_id },
            None,
            Capability::WriteFiles,
            (4, 2),
        ),
        session(other, other_title, Capability::Network, (13, 0)),
    ];
    all.push(approval(
        now,
        action("verify", "fixed runners: project:workspace-tests"),
        None,
        Capability::Verify,
        (0, 8),
    ));
    debug_assert!(all.iter().all(|one| one.scope != GrantScope::ToolCall));
    all
}

fn review(runner: VerificationRunnerId) -> VerificationRunnerReview {
    VerificationRunnerReview {
        runner,
        program: "cargo".into(),
        args: ["clippy", "--all-targets", "--", "-D", "warnings"]
            .map(str::to_owned)
            .into(),
        cwd: "A:\\projects\\argentum".into(),
        timeout_ms: 600_000,
        output_limit: 65_536,
        definition_sha256: Sha256Digest("1".repeat(64)),
        binding: Sha256Digest("2".repeat(64)),
        input_scope: VerificationInputScope {
            method: String::new(),
            excluded_components: Vec::new(),
            max_files: 4_096,
            max_total_bytes: 64 << 20,
            max_file_bytes: 4 << 20,
            project_inputs: None,
            program_path: None,
        },
    }
}
