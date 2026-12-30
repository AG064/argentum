// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the buttons of the Marketplace do, for the window and for `argentum market`:
//! MCP servers, skills, models and what runs them.
//!
//! Everything here is asked for by the owner in a surface of theirs. No tool, no model
//! and no paired device can reach it. The runtime checks every change again: a server
//! needs an activation with the owner's own ticket, and a skill the text that was read.

use std::{
    collections::BTreeMap,
    future::Future,
    io,
    path::{Path, PathBuf},
    pin::Pin,
    sync::Arc,
};

use argentum_domain::{
    added::{AddedFile, AddedItem, AddedKind, AddedProblem, AddedState, AddedTool, KEPT},
    extensions::{ExtensionDefinition, ExtensionRecord, ExtensionTransport, ExtensionTrust},
    hooks::split_command,
    modules::SearchService,
    AppCommand, Sha256Digest,
};
use argentum_extensions::package;
use argentum_providers::{launcher_context_tokens, local_model_fit, LocalModelFit, MemoryFacts};
use argentum_security::SecretValue;
use argentum_update::{
    addon::{self, Layout},
    hub::{Hub, HubToken, Variant as HubVariant, VariantKind},
};
use argentum_view::{
    desk::problem,
    jobs::{Added, Fit, FoundModel, Job, ModelFacts, ModelFile, PicturePart, ProjectSkill, Step},
    market::{agreed_to, catalog, Item, Kind, Run, Sign, Variant, EXTENSIONS},
};
use argentum_workspaces::{check_skill_document, SkillFile, MAX_ADDED_SKILL_BYTES};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::{
    extension_folder::{private_directory, project_folder},
    local_setup, local_use, LocalCommandHandle,
};

pub mod commands;

const STOPPED: &str = "Stopped.";
const WRONG_KEY: &str = "The server wants a key, or did not take the one it got.";
/// A file of a skill larger than this is not one.
const MAX_FILE: usize = 1024 * 1024;

type Fetched = Pin<Box<dyn Future<Output = Result<Vec<u8>, String>> + Send>>;
/// Gets the file at an address and checks it against its SHA-256.
pub type Fetch = Arc<dyn Fn(String, String) -> Fetched + Send + Sync>;
/// Hears how far something is: the step, and bytes of a download.
pub type Tell<'a> = &'a (dyn Fn(Step, u64, u64) + Send + Sync);

/// The servers and skills of one project.
#[derive(Clone)]
pub struct Market {
    local: LocalCommandHandle,
    folder: PathBuf,
    /// Where the declarations of servers are kept, for this project alone.
    packages: PathBuf,
    fetch: Fetch,
}

/// What a yes to a server or a skill says.
pub struct Put<'a> {
    pub item: &'a Item,
    pub variant: &'a str,
    pub key: Option<SecretValue>,
    /// The tools the agent does not see.
    pub left_out: &'a [String],
    pub on: bool,
}

fn plain(error: impl ToString) -> String {
    let text = error.to_string();
    let known: &[(&[&str], &str)] = &[
        (&["http_authentication_or_scope_required"], WRONG_KEY),
        (
            &["endpoint_host_lookup_failed", "endpoint_host_has_no_public"],
            "There is no server at this address.",
        ),
        (
            &[
                "initialization_failed",
                "discovery_failed",
                "http_request_failed",
                "http_server_rejected",
                "unsupported_http_response",
            ],
            "The server did not answer as an MCP server.",
        ),
        (
            &[
                "managed_extension_process_unavailable",
                "reviewed_executable_unavailable",
            ],
            "The program could not start.",
        ),
        (
            &["HTTP_destination_review_failed", "invalid_endpoint"],
            "This address cannot be used. It has to start with https://.",
        ),
        (
            &["executable_identity_changed"],
            "The program is not the one that was agreed to.",
        ),
        (
            &["local_programs_need_windows"],
            "Programs can be MCP servers on Windows only.",
        ),
        (
            &[
                "secure_extension_key_missing",
                "secure_extension_credential_unavailable",
            ],
            "Its key is missing.",
        ),
        (
            &["secure_extension_"],
            "The key could not be kept in the secure store of the system.",
        ),
        (
            &["SandboxDenied", "read-only", "denied by the sandbox"],
            "This access mode only reads. Choose another one first.",
        ),
        (
            &[
                "while a run is active",
                "execution policy is busy",
                "ExecutionPolicyBusy",
            ],
            "Wait until the run is over.",
        ),
        (
            &["skill already exists", "already used"],
            "There is already a skill of this name in the project.",
        ),
    ];
    for (marks, words) in known {
        if marks.iter().any(|mark| text.contains(mark)) {
            return (*words).to_owned();
        }
    }
    problem(&text).text
}

/// Work that waits for a disk or for the system.
async fn apart<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|_| Err("Something went wrong.".to_owned()))
}

fn sum(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The namespace of a server. An own one never gets the place of one in the list.
fn namespace(item: &str) -> String {
    let (own, name) = match item.strip_prefix("server.") {
        Some(name) => (false, name),
        None => (true, item.strip_prefix("own.server.").unwrap_or(item)),
    };
    let mut id = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            id.push(c);
        } else if !id.is_empty() && !id.ends_with('-') {
            id.push('-');
        }
    }
    let id: String = id.trim_end_matches('-').chars().take(40).collect();
    if !own {
        return format!("{id}.{id}");
    }
    // Two names that look alike as an ID are still two servers.
    let id = format!("own-{id}-{}", &sum(item.as_bytes())[..8]);
    format!("{id}.{id}")
}

/// How a server is reached or started.
struct Way {
    declared: serde_json::Value,
    transport: ExtensionTransport,
    trust: ExtensionTrust,
}

/// Finds a program by its name, where Windows looks for it and nowhere in the project.
fn on_path(name: &str, project: &Path) -> Option<PathBuf> {
    let file = if name.contains('.') {
        name.to_owned()
    } else {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    };
    let project = project.canonicalize().ok();
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&file))
        .find(|program| {
            let real = program.canonicalize().ok().filter(|real| real.is_file());
            real.is_some_and(|real| {
                !project
                    .as_ref()
                    .is_some_and(|project| real.starts_with(project))
            })
        })
}

/// Node.js and its npx, as one program and the first of its arguments.
fn npx(project: &Path) -> Result<(PathBuf, String), String> {
    let node = on_path("node", project).ok_or("Node.js is not on this computer.")?;
    let script = node
        .parent()
        .map(|folder| folder.join("node_modules/npm/bin/npx-cli.js"))
        .filter(|script| script.is_file())
        .ok_or("npm is not there beside Node.js.")?;
    Ok((node, script.to_string_lossy().into_owned()))
}

/// The program somebody typed, with its arguments.
fn program(line: &str, project: &Path) -> Result<(PathBuf, Vec<String>), String> {
    let mut words = split_command(line);
    // A path with spaces is often typed without quotes.
    let whole: Vec<&str> = line.split(' ').collect();
    for end in (1..=whole.len()).rev() {
        let path = PathBuf::from(whole[..end].join(" "));
        if path.is_absolute() && path.is_file() {
            let rest = whole[end..].join(" ");
            return usable(path).map(|path| (path, split_command(&rest)));
        }
    }
    if words.is_empty() {
        return Err("Enter a program.".to_owned());
    }
    let name = words.remove(0);
    if name == "npx" {
        let (node, script) = npx(project)?;
        words.insert(0, script);
        return Ok((node, words));
    }
    let path = Path::new(&name);
    if path.is_absolute() {
        return Err(format!("There is no program at {name}."));
    }
    if path.components().count() != 1 {
        return Err("Enter the full path of the program.".to_owned());
    }
    let found = on_path(&name, project);
    usable(found.ok_or(format!("{name} is not on this computer."))?).map(|path| (path, words))
}

/// Windows starts these through a shell, which Argentum does not do for a server.
fn usable(path: PathBuf) -> Result<PathBuf, String> {
    let kind = path.extension().and_then(|kind| kind.to_str());
    let script = kind.is_some_and(|kind| {
        ["cmd", "bat", "ps1", "js", "py"].contains(&kind.to_ascii_lowercase().as_str())
    });
    if cfg!(windows) && script {
        return Err("Enter the program that runs this script, and the script after it.".to_owned());
    }
    Ok(path)
}

fn file_sum(path: &Path) -> Result<String, String> {
    let gone = |_| format!("{} cannot be read.", path.display());
    let mut file = std::fs::File::open(path).map_err(gone)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = io::Read::read(&mut file, &mut buffer).map_err(gone)?;
        if read == 0 {
            return Ok(hex::encode(hasher.finalize()));
        }
        hasher.update(&buffer[..read]);
    }
}

impl Way {
    fn of(variant: &Variant, project: &Path) -> Result<Self, String> {
        let key = variant.need.as_ref();
        match &variant.run {
            Run::Remote(address) => {
                // The name of this computer means one fixed address.
                let address = address.replacen("http://localhost", "http://127.0.0.1", 1);
                let here = address.starts_with("http://");
                let addresses = if here {
                    let host = address["http://".len()..].split('/').next();
                    let host = host.unwrap_or_default();
                    let port = if host.contains(':') { "" } else { ":80" };
                    vec![format!("{host}{port}")]
                } else {
                    // Its host is looked up for each connection.
                    Vec::new()
                };
                Ok(Self {
                    declared: serde_json::json!({"type": "streamable-http", "url": address}),
                    transport: ExtensionTransport::StreamableHttp {
                        endpoint: address,
                        addresses,
                        local_demo: here,
                        credential_account: key.map(|_| "default".to_owned()),
                    },
                    trust: ExtensionTrust::ReviewedRemoteService,
                })
            }
            Run::Node { package, day, args } => {
                let (node, script) = npx(project)?;
                let mut all = vec![
                    script,
                    "--yes".to_owned(),
                    // What its parts need is taken as it was on that day.
                    format!("--before={day}"),
                    package.to_string(),
                ];
                all.extend(args.iter().map(ToString::to_string));
                Self::program(
                    &node,
                    all,
                    key.map(|need| need.variable.to_string()),
                    project,
                )
            }
            Run::Program(line) => {
                let (path, args) = program(line, project)?;
                Self::program(
                    &path,
                    args,
                    key.map(|need| need.variable.to_string()),
                    project,
                )
            }
            _ => Err("This is not a server.".to_owned()),
        }
    }

    fn program(
        program: &Path,
        args: Vec<String>,
        credential_name: Option<String>,
        project: &Path,
    ) -> Result<Self, String> {
        let name = program.to_string_lossy().into_owned();
        Ok(Self {
            declared: serde_json::json!({"type": "stdio", "command": name, "args": args}),
            transport: ExtensionTransport::Stdio {
                program_sha256: Sha256Digest(file_sum(program)?),
                program: name,
                args,
                cwd: project.to_string_lossy().into_owned(),
                environment: BTreeMap::new(),
                inputs: BTreeMap::new(),
                credential_name,
            },
            trust: ExtensionTrust::ReviewedCurrentUserCode,
        })
    }
}

/// Keeps the declaration of a server as a package without code. Its checksum is part of
/// what the owner agrees to.
fn declare(way: &Way, namespace: &str, packages: &Path) -> Result<(PathBuf, String), String> {
    let failed = |error: io::Error| plain(error);
    let id = namespace.split('.').next().unwrap_or_default();
    let drafts = packages.join("drafts");
    std::fs::create_dir_all(&drafts).map_err(failed)?;
    private_directory(packages).map_err(failed)?;
    let staging = drafts.join(format!("{id}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&staging).map_err(failed)?;
    let kept = (|| {
        let write = |name: &str, bytes: Vec<u8>| std::fs::write(staging.join(name), bytes);
        let plugin = serde_json::json!({
            "$schema": package::PLUGIN_SCHEMA,
            "name": id,
            "version": "0",
            "description": "Declares one MCP server.",
            "license": "NOASSERTION",
        });
        write("plugin.json", plugin.to_string().into_bytes()).map_err(failed)?;
        write(
            "LICENSE",
            b"This package holds no code. It only declares an MCP server, which has a license of its own.\n".to_vec(),
        )
        .map_err(failed)?;
        let servers = serde_json::json!({
            "$schema": package::MCP_SCHEMA,
            "mcpServers": { id: way.declared },
        });
        write("mcp.json", servers.to_string().into_bytes()).map_err(failed)?;
        let inspected = package::inspect(&staging).map_err(plain)?;
        let installed = package::install(&staging, packages, &inspected.digest).map_err(plain)?;
        Ok((packages.join(&installed.digest), installed.digest))
    })();
    let _ = std::fs::remove_dir_all(&staging);
    kept
}

impl Market {
    /// `data` is the folder of the program, and `database` the one of this project.
    pub fn new(
        local: LocalCommandHandle,
        folder: &Path,
        data: &Path,
        database: &Path,
    ) -> Result<Self, String> {
        Ok(Self {
            local,
            folder: folder.to_path_buf(),
            packages: project_folder(data, folder, database).map_err(plain)?,
            fetch: Arc::new(|address, sha256| {
                Box::pin(async move {
                    argentum_update::fetch_checked(&address, &sha256, MAX_FILE)
                        .await
                        .map_err(|error| error.to_string())
                })
            }),
        })
    }

    /// The same with files from somewhere else.
    pub fn with_files(mut self, fetch: Fetch) -> Self {
        self.fetch = fetch;
        self
    }

    /// Everything that is here, and what the project shows about itself.
    pub fn added(&self) -> Result<Added, String> {
        let items = self.local.added().map_err(plain)?;
        let skills = self.local.skill_catalog().map_err(plain)?;
        let ours = |name: &str| {
            let mut skills = items.iter().filter(|one| one.item.kind == AddedKind::Skill);
            skills.any(|one| one.item.place == name)
        };
        let skills = skills.entries.into_iter().filter(|skill| skill.valid);
        let skills = skills
            .filter_map(|skill| {
                Some(ProjectSkill {
                    name: skill.name?,
                    about: skill
                        .description
                        .unwrap_or_default()
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" "),
                })
            })
            .filter(|skill| !ours(&skill.name));
        Ok(Added {
            skills: skills.collect(),
            signs: signs(&self.folder),
            items,
        })
    }

    /// The search services whose key is saved.
    pub fn search_keys(&self) -> Vec<String> {
        let services = SearchService::ALL.into_iter();
        services
            .filter(|service| service.host().is_some() && self.local.has_search_key(*service))
            .map(|service| service.id().to_owned())
            .collect()
    }

    fn state(&self, id: &str) -> Result<Option<AddedState>, String> {
        let all = self.local.added().map_err(plain)?;
        Ok(all.into_iter().find(|state| state.item.id == id))
    }

    fn record(&self, namespace: &str) -> Result<Option<ExtensionRecord>, String> {
        let all = self.local.extension_records().map_err(plain)?;
        Ok(all
            .into_iter()
            .find(|record| record.definition.namespace == namespace))
    }

    /// Does a job about a server, a skill or the key of a search service. Returns what
    /// the owner should know beside that it is done.
    pub async fn work(
        &self,
        job: &Job,
        tell: Tell<'_>,
        stop: &CancellationToken,
    ) -> Result<Option<String>, String> {
        let service = |id: &str| SearchService::from_id(id).ok_or("That is not known.");
        match job {
            Job::PutItem {
                item,
                variant,
                key,
                left_out,
                on,
            } => {
                let put = Put {
                    item,
                    variant,
                    key: key.as_ref().map(|key| SecretValue::new(key.reveal())),
                    left_out,
                    on: *on,
                };
                self.put(put, tell, stop).await?;
            }
            Job::TurnOff { item } => self.turn_off(item).await?,
            Job::RemoveItem { item } => return self.remove(item).await,
            Job::SaveItemKey { item, key } => {
                let key = SecretValue::new(key.reveal());
                self.save_key(item, key, stop).await?;
            }
            Job::RemoveItemKey { item } => self.remove_key(item).await?,
            Job::SetTools { item, left_out } => self.set_tools(item, left_out).await?,
            Job::SaveSearchKey { service: id, key } => {
                let (service, local) = (service(id)?, self.local.clone());
                let key = SecretValue::new(key.reveal());
                apart(move || local.set_search_key(service, key).map_err(plain)).await?;
            }
            Job::RemoveSearchKey { service: id } => {
                let (service, local) = (service(id)?, self.local.clone());
                apart(move || local.remove_search_key(service).map_err(plain)).await?;
            }
            _ => return Err("That is not known.".to_owned()),
        }
        Ok(None)
    }

    /// Puts a server or a skill in its place, and turns it on where that was agreed to.
    /// If it does not work, what was there before stays.
    pub async fn put(
        &self,
        put: Put<'_>,
        tell: Tell<'_>,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        match put.item.kind {
            Kind::Server => self.put_server(put, tell, stop).await,
            Kind::Skill => self.put_skill(put, tell, stop).await,
            _ => Err("This is not a server or a skill.".to_owned()),
        }
    }

    // Servers

    async fn put_server(
        &self,
        put: Put<'_>,
        tell: Tell<'_>,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        let variant = put
            .item
            .variant(put.variant)
            .ok_or("It is not in the list.")?;
        let before = self.state(&put.item.id)?;
        let place = before
            .as_ref()
            .map_or_else(|| namespace(&put.item.id), |state| state.item.place.clone());
        let old = self.record(&place)?;
        tell(if put.on { Step::Starting } else { Step::Adding }, 0, 0);
        // What was set up somewhere else can hold more than this form shows.
        let kept = before
            .as_ref()
            .filter(|state| state.item.variant == KEPT)
            .and(old.as_ref());
        let definition = if let Some(old) = kept {
            let mut same = old.definition.clone();
            same.allowed_tools.clear();
            apart(move || {
                if let ExtensionTransport::Stdio {
                    program,
                    program_sha256,
                    ..
                } = &mut same.transport
                {
                    *program_sha256 = Sha256Digest(file_sum(Path::new(program))?);
                }
                Ok(same)
            })
            .await?
        } else {
            let (variant, folder) = (variant.clone(), self.folder.clone());
            let (packages, place, source) = (
                self.packages.clone(),
                place.clone(),
                put.item.id.to_string(),
            );
            apart(move || {
                let way = Way::of(&variant, &folder)?;
                let (package_root, digest) = declare(&way, &place, &packages)?;
                Ok(ExtensionDefinition {
                    namespace: place,
                    package_root: package_root.to_string_lossy().into_owned(),
                    package_sha256: Sha256Digest(digest),
                    source_id: source,
                    source_revision: if variant.version.is_empty() {
                        "0".to_owned()
                    } else {
                        variant.version.to_string()
                    },
                    transport: way.transport,
                    allowed_tools: Vec::new(),
                    resource_prefixes: Vec::new(),
                    trust: way.trust,
                    image_scope: None,
                })
            })
            .await?
        };
        let agreed = AddedItem {
            id: put.item.id.to_string(),
            kind: AddedKind::Server,
            name: put.item.name.to_string(),
            variant: kept.map_or_else(|| variant.id.to_string(), |_| KEPT.to_owned()),
            version: variant.version.to_string(),
            source: match &variant.run {
                Run::Remote(at) | Run::Program(at) => at.to_string(),
                Run::Node { package, .. } => package.to_string(),
                _ => String::new(),
            },
            key_name: variant
                .need
                .as_ref()
                .map_or_else(String::new, |need| need.name.to_string()),
            place: place.clone(),
            digest: None,
            on: false,
            files: Vec::new(),
            tools: before
                .as_ref()
                .map_or_else(Vec::new, |state| state.item.tools.clone()),
            agreed: if put.on {
                agreed_to(&variant.access)
            } else {
                Vec::new()
            },
        };
        let first_key = put.key.is_some() && before.is_some_and(|state| !state.has_key);
        let worked = async {
            self.local
                .configure_extension(definition.clone())
                .await
                .map_err(plain)?;
            if let Some(old) = &old {
                self.local
                    .carry_extension_secret(&old.definition, &definition)
                    .map_err(plain)?;
            }
            if let Some(key) = put.key {
                self.local
                    .set_extension_secret(&place, key)
                    .await
                    .map_err(plain)?;
            }
            if put.on {
                self.turn_on(definition.clone(), agreed.clone(), put.left_out, stop)
                    .await
            } else {
                self.local.save_added_item(&agreed).map_err(plain)
            }
        }
        .await;
        let Err(why) = worked else {
            return Ok(());
        };
        self.go_back(&place, old, &definition).await;
        if first_key && why == WRONG_KEY {
            // It is asked for again next time.
            let _ = self.local.remove_extension_secret(&place).await;
        }
        Err(if stop.is_cancelled() {
            STOPPED.to_owned()
        } else {
            why
        })
    }

    /// Starts a server once, asks for its tools and lets the agent see those that were
    /// not left out.
    async fn turn_on(
        &self,
        mut definition: ExtensionDefinition,
        mut item: AddedItem,
        left_out: &[String],
        stop: &CancellationToken,
    ) -> Result<(), String> {
        let place = definition.namespace.clone();
        self.local.activate_extension(&place).await.map_err(plain)?;
        let offered = tokio::select! {
            offered = self.local.offered_tools(&place, stop) => offered.map_err(plain),
            () = stop.cancelled() => Err(STOPPED.to_owned()),
        }?;
        if stop.is_cancelled() {
            return Err(STOPPED.to_owned());
        }
        if offered.is_empty() {
            return Err("The server offers no tool that can be used.".to_owned());
        }
        item.tools = offered
            .into_iter()
            .map(|tool| AddedTool {
                on: !left_out.contains(&tool.name),
                name: tool.name,
                description: tool.description,
            })
            .collect();
        definition.allowed_tools = seen(&item.tools);
        self.local
            .configure_extension(definition)
            .await
            .map_err(plain)?;
        self.local.activate_extension(&place).await.map_err(plain)?;
        self.local.save_added_item(&item).map_err(plain)
    }

    /// Restores a server after a change that did not work.
    async fn go_back(
        &self,
        place: &str,
        old: Option<ExtensionRecord>,
        tried: &ExtensionDefinition,
    ) {
        let Some(old) = old else {
            // Nothing was there, so nothing stays, the key included.
            let _ = self.local.disable_extension(place, true).await;
            return;
        };
        let back = self.local.configure_extension(old.definition.clone()).await;
        let _ = self.local.carry_extension_secret(tried, &old.definition);
        if back.is_ok() && old.active {
            let _ = self.local.activate_extension(place).await;
        }
    }

    fn known(&self, id: &str) -> Result<AddedState, String> {
        self.state(id)?.ok_or("It is not here.".to_owned())
    }

    pub async fn turn_off(&self, id: &str) -> Result<(), String> {
        let state = self.known(id)?;
        match state.item.kind {
            AddedKind::Server => self
                .local
                .disable_extension(&state.item.place, false)
                .await
                .map_err(plain),
            AddedKind::Skill => self.local.set_skill_on(id, None).map(drop).map_err(plain),
        }
    }

    /// Removes a server with its key, or a skill with its files. Says what stayed.
    pub async fn remove(&self, id: &str) -> Result<Option<String>, String> {
        let state = self.known(id)?;
        let gone = self.local.remove_added_item(id).await.map_err(plain)?;
        Ok((!gone).then(|| {
            format!(
                "Files in .agents/skills/{} were changed, so they stay.",
                state.item.place
            )
        }))
    }

    /// Puts another key in the place of the one that is saved, and tries it where the
    /// server was in use.
    pub async fn save_key(
        &self,
        id: &str,
        key: SecretValue,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        let state = self.known(id)?;
        let place = &state.item.place;
        let record = self.record(place)?.ok_or("It is not here.")?;
        self.local
            .set_extension_secret(place, key)
            .await
            .map_err(plain)?;
        if !record.active {
            return Ok(());
        }
        let left_out = left_out(&state.item);
        let tried = self
            .turn_on(record.definition, state.item.clone(), &left_out, stop)
            .await;
        if tried.is_err() {
            let _ = self.local.disable_extension(place, false).await;
        }
        tried
    }

    pub async fn remove_key(&self, id: &str) -> Result<(), String> {
        let state = self.known(id)?;
        self.local
            .remove_extension_secret(&state.item.place)
            .await
            .map_err(plain)
    }

    /// Chooses which tools of a server the agent sees.
    pub async fn set_tools(&self, id: &str, left_out: &[String]) -> Result<(), String> {
        let state = self.known(id)?;
        let mut item = state.item;
        for tool in &mut item.tools {
            tool.on = !left_out.contains(&tool.name);
        }
        let record = self.record(&item.place)?.ok_or("It is not here.")?;
        let mut definition = record.definition;
        definition.allowed_tools = seen(&item.tools);
        self.local
            .configure_extension(definition)
            .await
            .map_err(plain)?;
        if record.active {
            self.local
                .activate_extension(&item.place)
                .await
                .map_err(plain)?;
        }
        self.local.save_added_item(&item).map_err(plain)
    }

    // Skills

    async fn put_skill(
        &self,
        put: Put<'_>,
        tell: Tell<'_>,
        stop: &CancellationToken,
    ) -> Result<(), String> {
        let variant = put
            .item
            .variant(put.variant)
            .ok_or("It is not in the list.")?;
        let before = self.state(&put.item.id)?;
        // Files that are gone are written again.
        let same = before.as_ref().is_some_and(|state| {
            state.problem != Some(AddedProblem::Missing)
                && (variant.version.is_empty() || state.item.version == variant.version)
        });
        if !same {
            let files = match &variant.run {
                Run::Files { base, files } => {
                    Some(self.get_files(base, files, variant, tell, stop).await?)
                }
                Run::Packed(files) => {
                    tell(Step::Adding, 0, 0);
                    let files = files.iter().map(|(path, text)| SkillFile {
                        path: path.to_string(),
                        bytes: text.as_bytes().to_vec(),
                    });
                    Some(files.collect())
                }
                Run::Folder(folder) => {
                    tell(Step::Adding, 0, 0);
                    let folder = PathBuf::from(folder.as_ref());
                    Some(apart(move || read_folder(&folder)).await?)
                }
                // It was in the project before.
                _ => None,
            };
            let local = self.local.clone();
            let item = put.item.clone();
            let variant = variant.clone();
            let before = before.clone();
            if before.is_some() {
                // Asked before anything is taken away, so that a refusal leaves all of it.
                if self.local.added_skill_changed(&item.id).map_err(plain)? {
                    return Err(
                        "Files of the old version were changed, so they stay. Move them away and try again."
                            .to_owned(),
                    );
                }
                self.local
                    .remove_added_item(&item.id)
                    .await
                    .map_err(plain)?;
            }
            apart(move || add_skill(&local, &item, &variant, files, before.as_ref())).await?;
        }
        if put.on {
            tell(Step::Starting, 0, 0);
            self.turn_skill_on(&put.item.id, variant).await?;
        }
        Ok(())
    }

    async fn turn_skill_on(&self, id: &str, variant: &Variant) -> Result<(), String> {
        let harness = self.local.harness_snapshot().map_err(plain)?;
        let mut capabilities = harness.capabilities.iter();
        if !capabilities.any(|one| one.id == EXTENSIONS && one.enabled) {
            self.local
                .dispatch(AppCommand::SetHarnessCapabilityEnabled {
                    capability_id: EXTENSIONS.to_owned(),
                    enabled: true,
                })
                .await
                .map_err(plain)?;
        }
        let mut item = self.known(id)?.item;
        let skill = self.local.inspect_skill(&item.place).map_err(plain)?;
        let digest = skill.summary.digest.map(Sha256Digest);
        let digest = digest.ok_or("Its text cannot be read.")?;
        item.agreed = agreed_to(&variant.access);
        self.local.save_added_item(&item).map_err(plain)?;
        self.local
            .set_skill_on(id, Some(&digest))
            .map(drop)
            .map_err(plain)
    }

    async fn get_files(
        &self,
        base: &str,
        files: &[(argentum_view::market::Text, argentum_view::market::Text)],
        variant: &Variant,
        tell: Tell<'_>,
        stop: &CancellationToken,
    ) -> Result<Vec<SkillFile>, String> {
        let total = variant.bytes.unwrap_or_default();
        let mut done = 0;
        let mut got = Vec::new();
        for (path, sha256) in files {
            tell(Step::Downloading, done, total);
            let file = (self.fetch)(format!("{base}{path}"), sha256.to_string());
            let bytes = tokio::select! {
                bytes = file => bytes?,
                () = stop.cancelled() => return Err(STOPPED.to_owned()),
            };
            // Whoever fetched it, only the expected file is used.
            if sum(&bytes) != sha256.as_ref() {
                return Err(
                    "The download is not the expected file, so it was discarded.".to_owned(),
                );
            }
            done += bytes.len() as u64;
            got.push(SkillFile {
                path: path.to_string(),
                bytes,
            });
        }
        tell(Step::Downloading, total, total);
        Ok(got)
    }
}

fn seen(tools: &[AddedTool]) -> Vec<String> {
    let on = tools.iter().filter(|tool| tool.on);
    on.map(|tool| tool.name.clone()).collect()
}

fn left_out(item: &AddedItem) -> Vec<String> {
    let off = item.tools.iter().filter(|tool| !tool.on);
    off.map(|tool| tool.name.clone()).collect()
}

/// Adds a skill turned off. Without files it is one the project had before.
fn add_skill(
    local: &LocalCommandHandle,
    item: &Item,
    variant: &Variant,
    files: Option<Vec<SkillFile>>,
    before: Option<&AddedState>,
) -> Result<(), String> {
    let place = match &files {
        Some(files) => {
            let text = files.iter().find(|file| file.path == "SKILL.md");
            let text = text.ok_or("There is no SKILL.md in it.")?;
            let text = std::str::from_utf8(&text.bytes);
            check_skill_document(text.map_err(|_| "Its SKILL.md is not text.")?).map_err(plain)?
        }
        None => item.name.to_string(),
    };
    let added = AddedItem {
        id: item.id.to_string(),
        kind: AddedKind::Skill,
        name: item.name.to_string(),
        variant: variant.id.to_string(),
        version: variant.version.to_string(),
        source: match &variant.run {
            Run::Folder(folder) => folder.to_string(),
            _ => item.source.clone().unwrap_or_default().into_owned(),
        },
        key_name: String::new(),
        place,
        digest: None,
        on: false,
        files: files
            .iter()
            .flatten()
            .map(|file| AddedFile {
                path: file.path.clone(),
                sha256: Sha256Digest(sum(&file.bytes)),
            })
            .collect(),
        tools: Vec::new(),
        agreed: before.map_or_else(Vec::new, |state| state.item.agreed.clone()),
    };
    match files {
        Some(files) => local.add_skill(&added, &files).map(drop).map_err(plain),
        None => local.save_added_item(&added).map_err(plain),
    }
}

/// Reads a skill from a folder of this computer. Links are not followed.
fn read_folder(folder: &Path) -> Result<Vec<SkillFile>, String> {
    let mut files = Vec::new();
    let mut size = 0;
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        let entries = std::fs::read_dir(&next).map_err(|_| "The folder cannot be read.")?;
        for entry in entries {
            let entry = entry.map_err(plain)?;
            let kind = entry.file_type().map_err(plain)?;
            let path = entry.path();
            if kind.is_dir() {
                // What git keeps is not part of the skill.
                if entry.file_name() != ".git" {
                    open.push(path);
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let bytes = entry.metadata().map_err(plain)?.len();
            size += usize::try_from(bytes).unwrap_or(usize::MAX);
            if size > MAX_ADDED_SKILL_BYTES
                || files.len() >= argentum_domain::added::MAX_ADDED_FILES
            {
                return Err("The folder is too large for a skill.".to_owned());
            }
            let inside = path.strip_prefix(folder).map_err(plain)?;
            let inside = inside
                .to_str()
                .ok_or("A file has a name that cannot be used.")?;
            files.push(SkillFile {
                path: inside.replace('\\', "/"),
                bytes: std::fs::read(&path).map_err(plain)?,
            });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    if !files.iter().any(|file| file.path == "SKILL.md") {
        return Err("There is no SKILL.md in this folder.".to_owned());
    }
    Ok(files)
}

/// What a project shows about itself in its own files. Nothing is run for it.
pub fn signs(folder: &Path) -> Vec<Sign> {
    let read = |path: &Path| {
        let small = std::fs::metadata(path).is_ok_and(|found| found.len() < 1024 * 1024);
        small.then(|| std::fs::read_to_string(path).ok()).flatten()
    };
    let mut signs = Vec::new();
    let git = folder.join(".git");
    // A worktree has a file there that names the real place.
    let git = match read(&git)
        .as_deref()
        .and_then(|text| text.strip_prefix("gitdir:"))
    {
        Some(at) => {
            let own = folder.join(at.trim());
            read(&own.join("commondir")).map_or(own.clone(), |common| own.join(common.trim()))
        }
        None => git,
    };
    if read(&git.join("config")).is_some_and(|text| text.contains("github.com")) {
        signs.push(Sign::GitHub);
    }
    let names: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .take(1_000)
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect();
    let has = |wanted: &dyn Fn(&str) -> bool| names.iter().any(|name| wanted(name));
    let package = read(&folder.join("package.json")).unwrap_or_default();
    if has(&|name| name.starts_with("playwright.config."))
        || [
            "\"playwright",
            "\"@playwright/",
            "\"cypress\"",
            "\"puppeteer\"",
        ]
        .iter()
        .any(|one| package.contains(one))
    {
        signs.push(Sign::Browser);
    }
    if has(&|name| {
        [".sln", ".slnx", ".csproj", ".fsproj", ".vbproj"]
            .iter()
            .any(|end| name.ends_with(end))
    }) {
        signs.push(Sign::Microsoft);
    }
    if has(&|name| matches!(name, "wrangler.toml" | "wrangler.json" | "wrangler.jsonc")) {
        signs.push(Sign::Cloudflare);
    }
    signs
}

// Models and what runs them

/// How a model of this size would run here.
pub fn fit(fit: LocalModelFit) -> Fit {
    match fit {
        LocalModelFit::FullGpu => Fit::Graphics,
        LocalModelFit::Offload => Fit::Shared,
        LocalModelFit::CpuOnly => Fit::Processor,
        LocalModelFit::TooLarge => Fit::TooLarge,
    }
}

/// `pictures` is the size of what lets it read them.
fn fit_of(bytes: u64, pictures: Option<u64>, memory: &MemoryFacts) -> Fit {
    let whole = bytes + pictures.unwrap_or_default();
    let context = launcher_context_tokens();
    fit(local_model_fit(whole, pictures.is_some(), context, memory).fit)
}

/// The same for every model file of the list, by its name.
pub fn fits(memory: &MemoryFacts) -> BTreeMap<String, Fit> {
    catalog()
        .iter()
        .flat_map(|item| &item.variants)
        .filter_map(|variant| {
            let file = variant.file()?.to_owned();
            let pictures = variant.pictures.as_ref().map(|part| part.bytes);
            Some((file, fit_of(variant.bytes?, pictures, memory)))
        })
        .collect()
}

/// Looks for models that llama.cpp can run. Contacts Hugging Face.
pub async fn find_models(token: Option<HubToken>, text: &str) -> Result<Vec<FoundModel>, String> {
    let hub = Hub::new(token).map_err(|error| error.to_string())?;
    let found = hub.search(text).await.map_err(|error| error.to_string())?;
    let found = found.into_iter().map(|one| FoundModel {
        repo: one.id,
        license: one.license.unwrap_or_default(),
        gated: one.gated,
        pictures: one.reads_pictures,
    });
    Ok(found.collect())
}

/// The files of one model there, with how each would run here.
pub async fn look_at_model(
    token: Option<HubToken>,
    repo: &str,
    memory: &MemoryFacts,
) -> Result<ModelFacts, String> {
    let hub = Hub::new(token).map_err(|error| error.to_string())?;
    let found = hub.repo(repo).await.map_err(|error| error.to_string())?;
    let files = found.variants.iter();
    let files = files.filter(|variant| variant.kind == VariantKind::Model);
    Ok(ModelFacts {
        repo: found.id.clone(),
        license: found.license.clone().unwrap_or_default(),
        files: files.map(|variant| described(variant, memory)).collect(),
    })
}

fn described(variant: &HubVariant, memory: &MemoryFacts) -> ModelFile {
    let bytes = variant.size_bytes();
    let pictures = variant.projector.as_ref().map(|file| PicturePart {
        bytes: file.size_bytes,
        sha256: file.sha256.clone(),
    });
    ModelFile {
        name: variant.label(),
        file: variant.model_file().to_owned(),
        bytes,
        sha256: variant
            .files
            .first()
            .map_or_else(String::new, |file| file.sha256.clone()),
        fit: fit_of(bytes, pictures.as_ref().map(|part| part.bytes), memory),
        pictures,
    }
}

/// Which file of which model and its checksum, where one is known. `pictures` is the
/// checksum of what lets it read them, or nothing for text only.
#[derive(Clone, Copy)]
pub struct Wanted<'a> {
    pub repo: &'a str,
    pub file: &'a str,
    pub sha256: &'a str,
    pub pictures: Option<&'a str>,
}

/// Gets one model file. What was downloaded before a stop is kept and goes on later.
pub async fn get_model(
    layout: &Layout,
    token: Option<HubToken>,
    Wanted {
        repo,
        file,
        sha256,
        pictures,
    }: Wanted<'_>,
    tell: Tell<'_>,
    stop: &CancellationToken,
) -> Result<(), String> {
    let hub = Hub::new(token).map_err(|error| error.to_string())?;
    let work = async {
        let found = hub.repo(repo).await.map_err(|error| error.to_string())?;
        let mut variants = found.variants.iter();
        let variant = variants.find(|variant| variant.model_file() == file);
        let mut variant = variant.ok_or("The file is no longer there.")?.clone();
        if pictures.is_none() {
            variant = variant.text_only();
        }
        // A file of the list has to be the one that was read for it.
        let first = variant.files.first().map(|file| file.sha256.as_str());
        let eyes = variant.projector.as_ref().map(|file| file.sha256.as_str());
        if (!sha256.is_empty() && first != Some(sha256)) || eyes != pictures {
            return Err(
                "The file there is not the one in the list, so nothing was downloaded.".to_owned(),
            );
        }
        let sizes: Vec<u64> = variant.downloads().map(|file| file.size_bytes).collect();
        let total: u64 = sizes.iter().sum();
        let mut last = (u64::MAX, false);
        let download = hub.download(&found, &variant, &layout.models_dir, |at| {
            let earlier: u64 = sizes.iter().take(at.file).sum();
            let done = earlier + at.received;
            // A step for every thousandth is enough for a bar.
            let step = (done.saturating_mul(1_000) / total.max(1), at.checking);
            if step != last {
                last = step;
                let doing = if at.checking {
                    Step::Checking
                } else {
                    Step::Downloading
                };
                tell(doing, done, total);
            }
        });
        download.await.map_err(|error| error.to_string())?;
        for file in &variant.files {
            crate::speed::record_source(&layout.models_dir, &file.local_name, repo);
        }
        if let Some(eyes) = &variant.projector {
            local_use::set_projector(&layout.models_dir, file, Some(&eyes.local_name))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    };
    tokio::select! {
        done = work => done,
        () = stop.cancelled() => Err(STOPPED.to_owned()),
    }
}

/// Gets llama.cpp, checks the publisher's signature and puts it in its place.
pub async fn get_engine(
    layout: &Layout,
    tell: Tell<'_>,
    stop: &CancellationToken,
) -> Result<(), String> {
    addon::recover(layout).map_err(|error| error.to_string())?;
    let source = addon::Network::new().map_err(|error| error.to_string())?;
    let mut last = u64::MAX;
    let work = addon::install_runtime(
        layout,
        &source,
        local_setup::check_runtime_archive,
        |step, done, total| match step {
            addon::Step::Downloading(_) => {
                let total = total.unwrap_or_default();
                let part = done.saturating_mul(200) / total.max(1);
                if part != last {
                    last = part;
                    tell(Step::Downloading, done, total);
                }
            }
            _ => tell(Step::Checking, 0, 0),
        },
    );
    tokio::select! {
        done = work => done.map_err(|error| error.to_string()),
        () = stop.cancelled() => Err(STOPPED.to_owned()),
    }
}

/// Removes llama.cpp. The files of the models stay. Whatever runs is stopped first by
/// the caller.
pub fn remove_engine(layout: &Layout) -> Result<(), String> {
    addon::remove_runtime(layout).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
