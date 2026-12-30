// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the samples keep of the Marketplace. The items are the real list, and every
//! button takes the same way as with the runtime. Only nothing is fetched.

use std::collections::BTreeMap;

use argentum_view::{
    desk::News,
    domain::{
        RunId, Sha256Digest,
        added::{AddedFile, AddedItem, AddedKind, AddedState, AddedTool},
    },
    jobs::{
        Added, Engine, Fit, FoundModel, Job, LocalModel, ModelFacts, ModelFile, PicturePart,
        Report, Step,
    },
    market::{Entry, Fits, Item, Kind, Run, Sign, Variant, agreed_to, catalog},
};

use super::Script;

const SOME: [(&str, &str); 2] = [
    ("search", "Finds pages by their words"),
    ("read", "Reads one page"),
];

/// A file's name, its size and its checksum.
type HubFile = (&'static str, u64, &'static str);

/// What lets the second of them read pictures.
const EYES: (u64, &str) = (
    878_054_048,
    "236bb4f0500620164917f26749cd402485b7d749034ea817c6a2d65253b126b9",
);

/// Two models of Hugging Face, with files that are there.
const FOUND: [(&str, &str, &[HubFile]); 2] = [
    (
        "unsloth/gpt-oss-20b-GGUF",
        "Apache-2.0",
        &[
            (
                "Q3_K_M",
                11_506_103_488,
                "bc02b57e05cfef36b1f6f4a952666a76b26838f8cf431412cb0cd19f41cf8040",
            ),
            (
                "Q4_K_M",
                11_624_759_488,
                "c27536640e410032865dc68781d80a08b98f8db5e93575919af8ccc0568aeb4f",
            ),
            (
                "Q8_0",
                12_109_567_168,
                "bcd455d4034ec02f71a875b46cb17df44a97911d7258291973be4d21f98329f3",
            ),
        ],
    ),
    (
        "unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF",
        "Apache-2.0",
        &[
            (
                "Q3_K_M",
                11_474_619_552,
                "53466aa3e486e6f0068c2593d12aeb15fb079c1dfe443ab922c468c39761bd16",
            ),
            (
                "Q4_K_M",
                14_334_446_752,
                "d14ba9edee1bb4c4996a726deb81e49ae81800a3216f0774634238c380aee496",
            ),
        ],
    ),
];

/// What works on an item, and how it was before.
struct Before {
    job: Job,
    engine: Engine,
    items: Vec<AddedState>,
}

pub struct Shop {
    /// Whether servers and skills may work at all.
    pub open: bool,
    items: Vec<AddedState>,
    /// The search services whose key is saved.
    keys: Vec<String>,
    under_way: BTreeMap<String, Before>,
}

/// How a file of this size runs on the computer of the samples.
fn fit(bytes: u64) -> Fit {
    match bytes {
        0..7_600_000_000 => Fit::Graphics,
        7_600_000_000..42_000_000_000 => Fit::Shared,
        _ => Fit::TooLarge,
    }
}

fn tools(item: &str) -> Vec<AddedTool> {
    let tools: &[(&str, &str)] = match item {
        "server.context7" => &[
            ("resolve-library-id", "Finds a library by its name"),
            (
                "query-docs",
                "Reads the documentation of a library in the version that is used",
            ),
        ],
        "server.github" => &[
            ("get_issue", "Reads one issue"),
            (
                "list_pull_requests",
                "Lists the pull requests of a repository",
            ),
            ("create_pull_request", "Opens a pull request"),
            ("merge_pull_request", "Merges a pull request"),
        ],
        _ => &SOME,
    };
    let tools = tools.iter().map(|(name, about)| AddedTool {
        name: (*name).into(),
        description: (*about).into(),
        on: true,
    });
    tools.collect()
}

fn state(item: &Item, variant: &Variant, version: &str, agreed: &[Entry], on: bool) -> AddedState {
    let server = item.kind == Kind::Server;
    let files = match &variant.run {
        Run::Files { files, .. } => files.clone(),
        Run::Packed(_) => vec![("SKILL.md".into(), "0".repeat(64).into())],
        Run::Folder(_) => vec![("SKILL.md".into(), "0".repeat(64).into())],
        _ => Vec::new(),
    };
    let source = match &variant.run {
        Run::Remote(at) | Run::Program(at) | Run::Folder(at) => at.to_string(),
        _ => String::new(),
    };
    AddedState {
        item: AddedItem {
            id: item.id.to_string(),
            kind: if server {
                AddedKind::Server
            } else {
                AddedKind::Skill
            },
            name: item.name.to_string(),
            variant: variant.id.to_string(),
            version: version.to_owned(),
            source,
            key_name: variant
                .need
                .as_ref()
                .map(|need| need.name.to_string())
                .unwrap_or_default(),
            place: item.id.to_string(),
            digest: None,
            on,
            files: files
                .into_iter()
                .map(|(path, sum)| AddedFile {
                    path: path.into_owned(),
                    sha256: Sha256Digest(sum.into_owned()),
                })
                .collect(),
            tools: if server && on {
                tools(&item.id)
            } else {
                Vec::new()
            },
            agreed: if on { agreed_to(agreed) } else { Vec::new() },
        },
        on,
        problem: None,
        has_key: false,
    }
}

/// llama.cpp in the version that is offered, and how each model would run.
pub fn engine(models: Vec<LocalModel>, running: &str) -> Engine {
    let items = catalog();
    let mut version = None;
    let mut fits = BTreeMap::new();
    for variant in items.iter().flat_map(|item| &item.variants) {
        if variant.run == Run::Engine {
            version = Some(variant.version.to_string());
        }
        // The list says how each file runs on a graphics card with 8 GB, which is what
        // the computer of the samples has.
        let fit = match variant.fits {
            Some(Fits::Graphics) => Fit::Graphics,
            Some(Fits::Split) => Fit::Shared,
            _ => Fit::TooLarge,
        };
        if let Some(file) = variant.file() {
            fits.insert(file.to_owned(), fit);
        }
    }
    Engine {
        version,
        models,
        running: Some(running.to_owned()),
        fits,
    }
}

fn say(report: Report) -> (u64, News) {
    (0, News::Report(report))
}

fn done(job: &Job) -> (u64, News) {
    say(Report::Done(job.clone()))
}

/// The item a job works on for longer.
fn item_of(job: &Job) -> Option<&str> {
    match job {
        Job::GetEngine => Some(argentum_view::market::ENGINE),
        Job::PutItem { item, .. } => Some(&item.id),
        Job::GetModel { item, .. }
        | Job::LeavePictures { item, .. }
        | Job::SaveItemKey { item, .. }
        | Job::LeaveItem { item } => Some(item),
        _ => None,
    }
}

/// What a job plays as, so that it can be stopped.
pub fn run_of(job: &Job) -> Option<RunId> {
    let name = match job {
        Job::CheckModel { .. } | Job::StartModel | Job::LeaveModel | Job::StopModel => "the start",
        Job::MeasureSpeed | Job::LeaveSpeed => "the speed",
        Job::GetVoice | Job::LeaveVoice | Job::RemoveVoice => "the voice",
        Job::Dictate { .. } | Job::TalkLive { .. } | Job::StopListening => "the microphone",
        Job::ReadAloud { .. } | Job::StopReading => "the speakers",
        job => item_of(job)?,
    };
    let mut bytes = [0; 16];
    for (ix, byte) in name.bytes().enumerate() {
        bytes[ix % 16] ^= byte.rotate_left(u32::try_from(ix / 16).unwrap_or_default());
    }
    Some(RunId::from_bytes(bytes))
}

impl Shop {
    pub fn new() -> Self {
        let items = catalog();
        let item = |id: &str| items.iter().find(|item| item.id == id).expect("listed");
        let here = |id: &str, version: Option<&str>, knew: usize| {
            let item = item(id);
            let variant = item.best();
            let version = version.unwrap_or(&variant.version);
            state(item, variant, version, &variant.access[..knew], true)
        };
        Self {
            open: true,
            items: vec![
                here("server.context7", None, 3),
                // Two newer versions. The second one can do more than the one here.
                here("skill.frontend-design", Some("1f0b7a2"), 1),
                here("skill.webapp-testing", Some("1f0b7a2"), 1),
            ],
            keys: Vec::new(),
            under_way: BTreeMap::new(),
        }
    }

    /// Without the module every server is off. A skill comes back with it.
    pub fn turn(&mut self, open: bool) {
        self.open = open;
        let servers = self.items.iter_mut();
        for state in servers.filter(|state| state.item.kind == AddedKind::Server) {
            state.on &= open;
        }
    }

    fn added(&self) -> (u64, News) {
        let mut items = self.items.clone();
        items.iter_mut().for_each(|state| state.on &= self.open);
        say(Report::Added(Added {
            items,
            skills: Vec::new(),
            signs: vec![Sign::GitHub, Sign::Browser],
        }))
    }

    fn put(&mut self, state: AddedState) {
        self.items.retain(|one| one.item.id != state.item.id);
        self.items.push(state);
    }

    fn one(&mut self, id: &str) -> Option<&mut AddedState> {
        self.items.iter_mut().find(|state| state.item.id == id)
    }

    /// The reports of something that takes a while: its parts, then its end.
    fn comes(job: &Job, bytes: u64, end: Vec<(u64, News)>) -> Script {
        // What is small is here sooner, so an engine is ready before its model.
        let count = if bytes < 1 << 30 { 12 } else { 24 };
        let item = item_of(job).unwrap_or_default();
        let coming = |step, done| {
            News::Report(Report::Coming {
                item: item.to_owned(),
                step,
                done,
                total: bytes,
            })
        };
        let mut script = Script::new();
        if bytes > 0 {
            let parts =
                (1..=count).map(|part| (90, coming(Step::Downloading, bytes / count * part)));
            script.extend(parts);
            script.push((60, coming(Step::Checking, 0)));
        } else {
            script.push((0, coming(Step::Starting, 0)));
        }
        script.push((
            700,
            coming(
                if bytes > 0 {
                    Step::Checking
                } else {
                    Step::Starting
                },
                0,
            ),
        ));
        script.extend(end);
        script.push(done(job));
        script
    }

    pub fn job(&mut self, job: &Job, engine: &mut Engine) -> Option<Script> {
        if let Some(id) = item_of(job).filter(|_| !matches!(job, Job::LeaveItem { .. })) {
            let before = Before {
                job: job.clone(),
                engine: engine.clone(),
                items: self.items.clone(),
            };
            self.under_way.insert(id.to_owned(), before);
        }
        let script = match job {
            Job::LoadAdded => vec![say(Report::SearchKeys(self.keys.clone())), self.added()],
            Job::GetEngine => {
                *engine = self::engine(engine.models.clone(), "");
                engine.running = None;
                let end = vec![say(Report::Engine(engine.clone()))];
                Self::comes(job, 38_939_284, end)
            }
            Job::RemoveEngine => {
                engine.version = None;
                engine.running = None;
                vec![say(Report::Engine(engine.clone())), done(job)]
            }
            Job::LeavePictures { file, .. } => {
                let models = engine.models.iter_mut();
                for model in models.filter(|model| model.name == *file) {
                    model.pictures = None;
                }
                vec![say(Report::Engine(engine.clone())), done(job)]
            }
            Job::GetModel {
                file,
                repo,
                pictures,
                ..
            } => {
                let items = catalog();
                let listed = items.iter().flat_map(|item| &item.variants);
                let mut listed = listed.filter(|one| one.file() == Some(file));
                let listed = listed.next();
                let part = listed.and_then(|one| one.pictures.as_ref());
                let part = part.map_or(EYES.0, |part| part.bytes);
                let part = pictures.as_ref().map(|_| part);
                let bytes = listed.and_then(|one| one.bytes);
                let bytes = bytes.or_else(|| {
                    let files = files(repo)?;
                    files
                        .into_iter()
                        .find(|one| one.file == *file)
                        .map(|one| one.bytes)
                });
                let bytes = bytes.unwrap_or_default();
                let fits = engine.fits.get(file).copied();
                engine.models.retain(|model| model.name != *file);
                engine.models.push(LocalModel {
                    name: file.clone(),
                    bytes,
                    pictures: part,
                    context: 32_768,
                    fit: fits.unwrap_or_else(|| fit(bytes)),
                });
                let whole = bytes + part.unwrap_or_default();
                Self::comes(job, whole, vec![say(Report::Engine(engine.clone()))])
            }
            Job::PutItem {
                item,
                variant,
                key,
                left_out,
                on,
            } => {
                let variant = item.variant(variant)?;
                let had = self.one(&item.id).is_some_and(|one| one.has_key);
                let mut state = state(item, variant, &variant.version, &variant.access, *on);
                state.has_key = had || key.is_some();
                for tool in &mut state.item.tools {
                    tool.on = !left_out.contains(&tool.name);
                }
                self.put(state);
                let bytes = variant.bytes.unwrap_or_default();
                Self::comes(job, bytes, vec![self.added()])
            }
            Job::TurnOff { item } => {
                self.one(item)?.on = false;
                vec![self.added(), done(job)]
            }
            Job::RemoveItem { item } => {
                self.items.retain(|state| state.item.id != *item);
                vec![self.added(), done(job)]
            }
            Job::LeaveItem { item } => {
                let before = self.under_way.remove(item)?;
                *engine = before.engine;
                self.items = before.items;
                vec![
                    say(Report::Engine(engine.clone())),
                    self.added(),
                    say(Report::Failed {
                        job: before.job,
                        why: "Stopped.".into(),
                    }),
                ]
            }
            Job::SaveItemKey { item, .. } => {
                self.one(item)?.has_key = true;
                Self::comes(job, 0, vec![self.added()])
            }
            Job::RemoveItemKey { item } => {
                let state = self.one(item)?;
                state.has_key = false;
                state.on = false;
                vec![self.added(), done(job)]
            }
            Job::SetTools { item, left_out } => {
                for tool in &mut self.one(item)?.item.tools {
                    tool.on = !left_out.contains(&tool.name);
                }
                vec![self.added(), done(job)]
            }
            Job::SaveSearchKey { service, .. } => {
                self.keys.push(service.clone());
                vec![say(Report::SearchKeys(self.keys.clone())), done(job)]
            }
            Job::RemoveSearchKey { service } => {
                self.keys.retain(|one| one != service);
                vec![say(Report::SearchKeys(self.keys.clone())), done(job)]
            }
            Job::FindModels { text } => {
                let wanted = text.to_lowercase();
                let models = FOUND.iter().map(|(repo, license, _)| FoundModel {
                    repo: (*repo).into(),
                    license: (*license).into(),
                    gated: false,
                    pictures: repo.contains("gpt-oss").then_some(false),
                });
                let models = models.filter(|one| one.repo.to_lowercase().contains(&wanted));
                let found = Report::Found {
                    text: text.clone(),
                    models: models.collect(),
                };
                vec![(500, News::Report(found)), done(job)]
            }
            Job::LookAtModel { repo } => {
                let license = FOUND.iter().find(|(one, ..)| one == repo)?.1;
                let facts = ModelFacts {
                    repo: repo.clone(),
                    license: license.into(),
                    files: files(repo)?,
                };
                vec![(400, News::Report(Report::Model(facts))), done(job)]
            }
            _ => return None,
        };
        Some(script)
    }
}

fn files(repo: &str) -> Option<Vec<ModelFile>> {
    let (name, _, files) = FOUND.iter().find(|(one, ..)| *one == repo)?;
    let stem = name.split('/').next_back()?.trim_end_matches("-GGUF");
    let files = files.iter().map(|(size, bytes, sum)| ModelFile {
        name: (*size).into(),
        file: format!("{stem}-{size}.gguf"),
        bytes: *bytes,
        sha256: (*sum).into(),
        fit: fit(*bytes),
        pictures: name.contains("Devstral").then(|| PicturePart {
            bytes: EYES.0,
            sha256: EYES.1.into(),
        }),
    });
    Some(files.collect())
}
