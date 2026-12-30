// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `argentum market`: the Marketplace of the window on the command line.
//!
//! It uses the shelf of the window, so the same things need a yes in both. That yes,
//! and every key, comes from a person at a console and never from an argument or a pipe.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use argentum_domain::{added::AddedProblem, AppCommand, AppEvent};
use argentum_platform::SecretStore;
use argentum_security::SecretValue;
use argentum_update::addon::Layout;
use argentum_view::{
    desk::Order,
    jobs::{Engine, Job, LocalModel, Report, Step},
    known::Known,
    market::{
        offered, size, By, Entry, Item, Kind, Need, Refused, Review, Run, Shelf, Variant, ENGINE,
    },
    takes,
};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{apart, fit_of, fits, get_engine, get_model, plain, remove_engine, Market, Wanted};
use crate::{
    local_hub::hub_token,
    local_setup::{self, memory_facts},
    local_use::{delete_model_files, local_model_files, set_projector},
    LocalCommandHandle,
};

pub const HELP: &str = "\
argentum market list [--json]
argentum market search [TEXT] [--kind module|server|skill|model] [--huggingface] [--json]
argentum market show ID [--json]
argentum market add ID [--variant NAME] [--text-only] [--yes]
argentum market add-server NAME ADDRESS [--key]
argentum market add-server NAME [--key VARIABLE] -- PROGRAM [ARGUMENT ...]
argentum market add-skill FOLDER
argentum market on ID [--variant NAME]
argentum market off ID
argentum market remove ID [--variant NAME] [--yes]
argentum market key ID [--variant NAME] [--remove]
argentum market tools ID [--without TOOL,TOOL | --all]

ID is the id or the name that `list` and `search` show.
Everything takes --workspace DIR and --database FILE. Servers and skills belong to one
project. Models are shared by all of them.
Adding, turning on and keys need a person at a terminal. Nothing is turned on before you
have read what it can reach and said yes. --yes agrees to a model download or a removal
only. `search` contacts nobody unless --huggingface is given.
A model that can read pictures comes with the file for it. --text-only leaves that out.
";

/// The person at the console.
pub trait Owner: Sync {
    fn say(&self, text: &str);
    /// How far something is. It is not part of the answer.
    fn hint(&self, text: &str);
    /// Asks for a yes. Nothing where there is no person to ask.
    fn agrees(&self, question: &str) -> Option<bool>;
    /// Asks for what an item needs. A secret is not shown while it is typed.
    fn types(&self, need: &Need) -> Result<SecretValue, String>;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asked {
    words: Vec<String>,
    kind: Option<Kind>,
    variant: Option<String>,
    /// The variable a program reads its key from. Empty for a server at an address.
    key: Option<String>,
    without: Option<Vec<String>>,
    json: bool,
    hub: bool,
    text_only: bool,
    remove: bool,
    yes: bool,
    pub workspace: Option<PathBuf>,
    pub database: Option<PathBuf>,
}

impl Asked {
    pub fn parse(values: &[String]) -> Result<Self, String> {
        let mut asked = Self::default();
        let mut values = values.iter().peekable();
        while let Some(value) = values.next() {
            let mut next = || {
                let value_of = values.next_if(|next| !next.starts_with("--"));
                value_of.cloned().ok_or(format!("{value} needs a value."))
            };
            match value.as_str() {
                "--" => {
                    asked.words.extend(values.by_ref().map(|word| {
                        let plain = !word.is_empty() && !word.contains(char::is_whitespace);
                        if plain {
                            word.clone()
                        } else {
                            format!("\"{word}\"")
                        }
                    }));
                }
                "--json" => asked.json = true,
                "--huggingface" => asked.hub = true,
                "--remove" => asked.remove = true,
                "--text-only" => asked.text_only = true,
                "--yes" => asked.yes = true,
                "--all" => asked.without = Some(Vec::new()),
                "--key" => asked.key = Some(next().unwrap_or_default()),
                "--variant" => asked.variant = Some(next()?),
                "--workspace" => asked.workspace = Some(next()?.into()),
                "--database" => asked.database = Some(next()?.into()),
                "--without" => {
                    let tools = next()?;
                    let tools = tools.split(',').map(str::trim);
                    asked.without = Some(tools.map(str::to_owned).collect());
                }
                "--kind" => {
                    let kind = next()?;
                    asked.kind = Some(match kind.as_str() {
                        "module" => Kind::Module,
                        "server" => Kind::Server,
                        "skill" => Kind::Skill,
                        "model" => Kind::Model,
                        _ => return Err("--kind is module, server, skill or model.".to_owned()),
                    });
                }
                option if option.starts_with("--") => {
                    return Err(format!("{option} is not an option of `argentum market`."));
                }
                word => asked.words.push(word.to_owned()),
            }
        }
        Ok(asked)
    }

    /// Whether it only shows something.
    pub fn only_reads(&self) -> bool {
        let first = self.words.first().map(String::as_str);
        matches!(first, Some("list" | "search" | "show"))
            || first == Some("tools") && self.without.is_none()
    }

    /// The words after the command, which must be this many.
    fn exactly<const N: usize>(&self) -> Result<[&str; N], String> {
        let words: Vec<&str> = self.words[1..].iter().map(String::as_str).collect();
        words
            .try_into()
            .map_err(|_| "See `argentum market help` for what this needs.".to_owned())
    }
}

/// The Marketplace of one project.
pub struct Desk<'a> {
    pub local: LocalCommandHandle,
    pub market: Market,
    /// Where models and what runs them are kept.
    pub models: Option<Layout>,
    pub secrets: Arc<dyn SecretStore>,
    pub shelf: Shelf,
    pub owner: &'a dyn Owner,
}

const NOBODY: &str = "This needs a person at a terminal. Nothing was changed.";

impl<'a> Desk<'a> {
    pub fn new(
        local: LocalCommandHandle,
        market: Market,
        data: Option<&Path>,
        secrets: Arc<dyn SecretStore>,
        owner: &'a dyn Owner,
    ) -> Self {
        let mut items = offered();
        // There is nothing here that could wear a theme.
        items.retain(|item| item.kind != Kind::Theme);
        let data = data.filter(|_| cfg!(windows));
        Self {
            local,
            market,
            models: data.and_then(local_setup::layout),
            secrets,
            shelf: Shelf::new(items),
            owner,
        }
    }

    pub async fn run(&mut self, asked: &Asked) -> Result<(), String> {
        Box::pin(self.look()).await?;
        Box::pin(self.answer(asked)).await
    }

    async fn answer(&mut self, asked: &Asked) -> Result<(), String> {
        match asked.words.first().map(String::as_str) {
            Some("list") => self.list(asked),
            Some("search") => Box::pin(self.search(asked)).await,
            Some("show") => Box::pin(self.show(asked)).await,
            Some("add") => {
                let [text] = asked.exactly()?;
                Box::pin(self.add(text, asked)).await
            }
            Some("add-server") => Box::pin(self.add_server(asked)).await,
            Some("add-skill") => {
                let [folder] = asked.exactly()?;
                self.person()?;
                let folder = std::path::absolute(folder).map_err(plain)?;
                let folder = folder.to_string_lossy();
                let (id, orders) = self.shelf.add_skill(&folder, By::Owner).map_err(refused)?;
                self.act(orders).await?;
                self.turn_on(&id, None).await
            }
            Some("on") => {
                let [text] = asked.exactly()?;
                let id = self.item(text)?.id.to_string();
                if self.shelf.have(&id).is_none() && !self.item(text)?.comes_along() {
                    return Err(format!("It is not here. Try `argentum market add {id}`."));
                }
                self.turn_on(&id, asked.variant.as_deref()).await
            }
            Some("off") => {
                let [text] = asked.exactly()?;
                let item = self.here(text)?.clone();
                if !item.has_switch() {
                    return Err(format!("{} has no switch.", item.name));
                }
                let orders = self.shelf.turn_off(&item.id, By::Owner).map_err(refused)?;
                self.act(orders).await?;
                self.owner.say(&format!("{} is off.", item.name));
                Ok(())
            }
            Some("remove") => self.remove(asked).await,
            Some("key") => self.key(asked).await,
            Some("tools") => self.tools(asked).await,
            _ => Err("See `argentum market help`.".to_owned()),
        }
    }

    /// Reads everything that is here, as the window does at its start.
    async fn look(&mut self) -> Result<(), String> {
        let mut known = Known::default();
        let mut events = self.local.subscribe();
        let load = AppCommand::LoadModuleSettings;
        self.local.dispatch(load).await.map_err(plain)?;
        while let Ok(event) = events.try_recv() {
            if matches!(event, AppEvent::ModuleSettingsSnapshot { .. }) {
                known.take(&event);
            }
        }
        let snapshot = self.local.harness_snapshot().map_err(plain)?;
        known.take(&AppEvent::HarnessSnapshotLoaded(snapshot));
        self.shelf.see(&known);
        let added = self.market.added()?;
        self.shelf.hear(&Report::Added(added));
        let keys = self.market.search_keys();
        self.shelf.hear(&Report::SearchKeys(keys));
        let layout = self.models.clone();
        let engine = apart(move || Ok(layout.as_ref().map(engine).unwrap_or_default())).await?;
        self.shelf.hear(&Report::Engine(engine));
        Ok(())
    }

    async fn act(&mut self, orders: Vec<Order>) -> Result<(), String> {
        Box::pin(self.act_all(orders)).await
    }

    async fn act_all(&mut self, orders: Vec<Order>) -> Result<(), String> {
        for order in orders {
            let job = match order {
                Order::App(command) => {
                    self.local.dispatch(command).await.map_err(plain)?;
                    self.look().await?;
                    continue;
                }
                Order::Job(job) => job,
                _ => continue,
            };
            let stop = CancellationToken::new();
            let interrupted = tokio::spawn({
                let stop = stop.clone();
                async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        stop.cancel();
                    }
                }
            });
            let done = Box::pin(self.job(&job, &stop)).await;
            interrupted.abort();
            self.look().await?;
            match done {
                Ok(note) => {
                    self.shelf.hear(&Report::Done(job));
                    if let Some(note) = note {
                        self.owner.say(&note);
                    }
                }
                Err(why) => return Err(why),
            }
        }
        Ok(())
    }

    async fn job(&self, job: &Job, stop: &CancellationToken) -> Result<Option<String>, String> {
        let owner = self.owner;
        let last = Mutex::new(None);
        let tell = move |step: Step, done: u64, total: u64| {
            let tenth = (done * 10).checked_div(total).unwrap_or(0);
            let now = Some((step.label(), tenth));
            let mut last = last.lock().unwrap_or_else(|broken| broken.into_inner());
            if std::mem::replace(&mut *last, now) == now {
                return;
            }
            let how_far = match total {
                0 => String::new(),
                _ => format!(" {} of {}", size(done), size(total)),
            };
            owner.hint(&format!("{}{how_far}", step.label()));
        };
        let models = || {
            let models = self.models.clone();
            models.ok_or("Models on this computer need Windows.".to_owned())
        };
        match job {
            Job::GetEngine => get_engine(&models()?, &tell, stop).await?,
            Job::GetModel {
                repo,
                file,
                sha256,
                pictures,
                ..
            } => {
                let model = Wanted {
                    repo,
                    file,
                    sha256,
                    pictures: pictures.as_deref(),
                };
                let token = hub_token(self.secrets.as_ref());
                get_model(&models()?, token, model, &tell, stop).await?;
            }
            Job::RemoveEngine => {
                let layout = models()?;
                self.local.unload_local_model().await.map_err(plain)?;
                apart(move || remove_engine(&layout)).await?;
            }
            Job::LeavePictures { file, .. } => {
                if self.local.local_model_ready(file).await {
                    self.local.unload_local_model().await.map_err(plain)?;
                }
                set_projector(&models()?.models_dir, file, None).map_err(plain)?;
            }
            Job::DeleteModel { name } => {
                if self.local.local_model_ready(name).await {
                    self.local.unload_local_model().await.map_err(plain)?;
                }
                delete_model_files(&models()?.models_dir, name).map_err(plain)?;
            }
            job => return self.market.work(job, &tell, stop).await,
        }
        Ok(None)
    }

    // Finding

    /// The item of this id or name.
    fn item(&self, text: &str) -> Result<&Item, String> {
        let text = text.trim();
        if let Some(item) = self.shelf.find(text) {
            return Ok(item);
        }
        let items = self.shelf.items().iter();
        let named = |item: &&Item| {
            let end = item.id.rsplit('.').next().unwrap_or_default();
            item.name.eq_ignore_ascii_case(text) || end.eq_ignore_ascii_case(text)
        };
        let found: Vec<&Item> = items.filter(named).collect();
        match found[..] {
            [item] => Ok(item),
            [] => Err(format!(
                "There is no {text}. `argentum market search` shows what there is."
            )),
            _ => {
                let ids: Vec<&str> = found.iter().map(|item| &*item.id).collect();
                Err(format!("Which one: {}?", ids.join(", ")))
            }
        }
    }

    fn here(&self, text: &str) -> Result<&Item, String> {
        let item = self.item(text)?;
        let here = self.shelf.have(&item.id).is_some();
        here.then_some(item)
            .ok_or(format!("{} is not here.", item.name))
    }

    /// The variant of this id, name or file, or the one that is chosen or suggested.
    fn variant(&self, item: &Item, text: Option<&str>) -> Result<Variant, String> {
        let Some(text) = text else {
            return Ok(self.shelf.chosen(item).clone());
        };
        let is = |one: &&Variant| {
            let names = [&*one.id, &*one.name, one.file().unwrap_or_default()];
            names.iter().any(|name| name.eq_ignore_ascii_case(text))
        };
        item.variants.iter().find(is).cloned().ok_or_else(|| {
            let names: Vec<&str> = item.variants.iter().map(|one| &*one.id).collect();
            format!("--variant is one of {}.", names.join(", "))
        })
    }

    /// A model that was only found, with its files.
    async fn read_files(&mut self, id: &str) -> Result<(), String> {
        let Some(repo) = self.shelf.find(id).and_then(Item::unread) else {
            return Ok(());
        };
        let repo = repo.to_owned();
        let memory = memory_facts(&argentum_platform::detect_hardware());
        let token = hub_token(self.secrets.as_ref());
        let facts = super::look_at_model(token, &repo, &memory).await?;
        self.shelf.hear(&Report::Model(facts));
        Ok(())
    }

    // Showing

    fn state(&self, item: &Item) -> &'static str {
        match self.shelf.have(&item.id) {
            None if item.comes_along() => "off",
            None => "",
            Some(_) if !item.has_switch() => "here",
            Some(have) if have.on => "on",
            Some(_) => "off",
        }
    }

    fn rows(&self, items: &[&Item]) {
        let mut text = String::new();
        let width = |of: fn(&Item) -> &str| {
            let widths = items.iter().map(|item| of(item).chars().count());
            widths.max().unwrap_or(0).min(40)
        };
        let (ids, names) = (width(|item| &item.id), width(|item| &item.name));
        for kind in Kind::ALL {
            let mut of_kind = items.iter().filter(|item| item.kind == kind).peekable();
            if of_kind.peek().is_none() {
                continue;
            }
            if !text.is_empty() {
                text.push('\n');
            }
            let _ = writeln!(text, "{}", kind.label());
            for item in of_kind {
                let problem = self.shelf.problem(&item.id).map(trouble);
                let line = problem.unwrap_or(&item.line);
                let state = self.state(item);
                let _ = writeln!(
                    text,
                    "  {state:<4}  {:<ids$}  {:<names$}  {line}",
                    item.id, item.name
                );
            }
        }
        self.owner.say(text.trim_end());
    }

    fn list(&self, asked: &Asked) -> Result<(), String> {
        let [] = asked.exactly()?;
        let mut items = Vec::new();
        for kind in Kind::ALL {
            if asked.kind.is_none_or(|one| one == kind) {
                items.extend(self.shelf.here(kind));
            }
        }
        if asked.json {
            self.print(&items);
        } else if items.is_empty() {
            self.owner
                .say("There is nothing yet. `argentum market search` shows what there is.");
        } else {
            self.rows(&items);
        }
        Ok(())
    }

    async fn search(&mut self, asked: &Asked) -> Result<(), String> {
        let text = asked.words[1..].join(" ");
        let mut ids: Vec<String> = Vec::new();
        if asked.hub {
            if text.trim().is_empty() {
                return Err("Enter what to look for on Hugging Face.".to_owned());
            }
            self.shelf.ask_hub(&text);
            let token = hub_token(self.secrets.as_ref());
            let models = super::find_models(token, text.trim()).await?;
            let text = text.trim().to_owned();
            self.shelf.hear(&Report::Found { text, models });
            let found = self.shelf.hub().and_then(|hub| hub.found.clone());
            let found = found.and_then(Result::ok).unwrap_or_default();
            ids.extend(found.iter().map(|id| id.to_string()));
        } else {
            let found = self.shelf.search(&text, asked.kind);
            ids.extend(found.iter().map(|item| item.id.to_string()));
        }
        let items: Vec<&Item> = ids.iter().filter_map(|id| self.shelf.find(id)).collect();
        if asked.json {
            self.print(&items);
        } else if items.is_empty() {
            self.owner.say("Nothing found.");
        } else {
            self.rows(&items);
        }
        Ok(())
    }

    fn print(&self, items: &[&Item]) {
        let items: Vec<serde_json::Value> = items.iter().map(|item| self.written(item)).collect();
        self.owner.say(&json!({ "items": items }).to_string());
    }

    fn written(&self, item: &Item) -> serde_json::Value {
        let have = self.shelf.have(&item.id);
        let variant = self.shelf.chosen(item);
        let access = |variant: &Variant| {
            let entries = variant.access.iter().map(
                |entry| json!({"area": entry.area.label(), "what": entry.what, "asks": entry.asks}),
            );
            entries.collect::<Vec<_>>()
        };
        let variants = item.variants.iter().map(|one| {
            json!({
                "id": one.id,
                "name": one.name,
                "version": one.version,
                "bytes": one.bytes,
                "reads_pictures": match item.kind {
                    Kind::Model => self.shelf.reads_pictures(item, one),
                    _ => None,
                },
                "picture_bytes": one.pictures.as_ref().map(|part| part.bytes),
                "file": one.file(),
                "cost": one.cost,
                "fits": one.fits.map(|fits| fits.label()),
                "here": self.shelf.is_ready(&item.id, &one.id),
                "needs": one.need.as_ref().map(|need| &need.name),
                "answered": self.shelf.is_answered(&item.id, &one.id),
                "access": access(one),
            })
        });
        json!({
            "id": item.id,
            "kind": item.kind.one(),
            "name": item.name,
            "line": item.line,
            "publisher": item.publisher,
            "license": item.license,
            "source": item.source,
            "own": item.own,
            "state": match self.state(item) {
                "" => "not here",
                state => state,
            },
            "variant": have.map(|_| &variant.id),
            "version": have.map(|have| &have.version),
            "update": have.and_then(|have| have.update.as_ref()).map(|update| &update.version),
            "problem": self.shelf.problem(&item.id).map(trouble),
            "tools": have.map(|have| &have.tools),
            "variants": variants.collect::<Vec<_>>(),
        })
    }

    async fn show(&mut self, asked: &Asked) -> Result<(), String> {
        let [text] = asked.exactly()?;
        let id = match self.item(text) {
            Ok(item) => item.id.to_string(),
            // A model of Hugging Face by its owner and name.
            Err(_) if is_repo(text) => self.found(text),
            Err(why) => return Err(why),
        };
        self.read_files(&id).await?;
        let item = self.item(&id)?;
        if asked.json {
            self.owner.say(&self.written(item).to_string());
            return Ok(());
        }
        let variant = self.variant(item, asked.variant.as_deref())?;
        let mut text = self.facts(item, &variant);
        let _ = write!(text, "\n{}", reaches(&variant.access));
        if item.variants.len() > 1 {
            let _ = write!(text, "\n{}\n", item.choice);
            for one in &item.variants {
                let mut facts = vec![one.name.to_string()];
                facts.extend(self.shelf.size(item, one).map(size));
                facts.extend(one.fits.map(|fits| fits.label().to_owned()));
                facts.extend(one.cost.as_ref().map(ToString::to_string));
                if self.shelf.is_ready(&item.id, &one.id) && !item.comes_along() {
                    facts.push("here".to_owned());
                }
                let _ = writeln!(text, "  {:<12}  {}", one.id, facts.join(", "));
            }
        }
        let tools = self.shelf.have(&item.id).map(|have| &have.tools[..]);
        if let Some(tools) = tools.filter(|tools| !tools.is_empty()) {
            text.push_str("\nTools\n");
            for tool in tools {
                let on = if tool.on { "on" } else { "off" };
                let _ = writeln!(text, "  {on:<3}  {}  {}", tool.name, tool.description);
            }
        }
        self.owner.say(text.trim_end());
        Ok(())
    }

    /// Puts a model of Hugging Face on the shelf and returns its id.
    fn found(&mut self, repo: &str) -> String {
        self.shelf.ask_hub(repo);
        self.shelf.hear(&Report::Found {
            text: repo.to_owned(),
            models: vec![argentum_view::jobs::FoundModel {
                repo: repo.to_owned(),
                license: String::new(),
                gated: false,
                pictures: None,
            }],
        });
        let of = |item: &&Item| item.repo() == Some(repo);
        let item = self.shelf.items().iter().find(of);
        item.map(|item| item.id.to_string()).unwrap_or_default()
    }

    /// What there is to know before a yes.
    fn facts(&self, item: &Item, variant: &Variant) -> String {
        let mut text = format!("{} ({})\n", item.name, item.id);
        let about = if item.about.is_empty() {
            &item.line
        } else {
            &item.about
        };
        if !about.is_empty() {
            let _ = writeln!(text, "{about}");
        }
        text.push('\n');
        let runs = match &variant.run {
            Run::Remote(address) => address.to_string(),
            Run::Node { package, day, .. } => format!("npm package {package}, as of {day}"),
            Run::Program(line) => line.to_string(),
            Run::Folder(folder) => folder.to_string(),
            Run::Files { base, .. } => base.to_string(),
            Run::Hub { repo, .. } => format!("huggingface.co/{repo}"),
            Run::Packed(_) => "comes with Argentum".to_owned(),
            Run::Built | Run::Engine => String::new(),
        };
        let state = match self.shelf.problem(&item.id) {
            Some(problem) => trouble(problem),
            None => self.state(item),
        };
        let bytes = self.shelf.size(item, variant).map(size);
        let bytes = bytes.unwrap_or_default();
        let takes = if item.kind == Kind::Model {
            let reads = takes::with_pictures(self.shelf.reads_pictures(item, variant));
            let part = self.shelf.picture_choice(item, variant);
            let part = part
                .filter(|(reads, _)| *reads)
                .map(|(_, bytes)| size(bytes));
            let part = part.map(|size| format!(" ({size} of the size are for pictures)"));
            let words = takes::in_words(reads.as_deref());
            let words = words.strip_prefix("Takes ").unwrap_or(&words);
            format!("{words}{}", part.unwrap_or_default())
        } else {
            String::new()
        };
        let fits = variant.fits.map(|fits| fits.label()).unwrap_or_default();
        let facts: [(&str, &str); 12] = [
            ("Kind", item.kind.one()),
            ("State", state),
            ("From", &item.publisher),
            ("License", &item.license),
            ("Source", item.source.as_deref().unwrap_or_default()),
            ("Place", &runs),
            ("Version", &variant.version),
            ("Size", &bytes),
            ("Takes", &takes),
            ("Memory", fits),
            ("Price", variant.cost.as_deref().unwrap_or_default()),
            ("Needs", variant.requires.as_deref().unwrap_or_default()),
        ];
        for (name, value) in facts.iter().filter(|(_, value)| !value.is_empty()) {
            let _ = writeln!(text, "{name:<9}{value}");
        }
        text
    }

    // Changing

    /// Whether anybody is there to say yes.
    fn person(&self) -> Result<(), String> {
        self.owner.agrees("").map(drop).ok_or(NOBODY.to_owned())
    }

    fn agreed(&self, question: &str) -> Result<(), String> {
        match self.owner.agrees(question) {
            Some(true) => Ok(()),
            Some(false) => Err("Nothing was changed.".to_owned()),
            None => Err(NOBODY.to_owned()),
        }
    }

    async fn add(&mut self, text: &str, asked: &Asked) -> Result<(), String> {
        let id = match self.item(text) {
            Ok(item) => item.id.to_string(),
            Err(_) if is_repo(text) => self.found(text),
            Err(why) => return Err(why),
        };
        // A download by itself gives the agent nothing, so a script may agree to it.
        if self.item(&id)?.has_switch() || !asked.yes {
            self.person()?;
        }
        self.read_files(&id).await?;
        let item = self.item(&id)?.clone();
        let variant = self.variant(&item, asked.variant.as_deref())?;
        let ready = self.shelf.is_ready(&id, &variant.id);
        let pictures = self.shelf.picture_choice(&item, &variant);
        if asked.text_only && pictures.is_none() {
            return Err("--text-only is for a model that can read pictures.".to_owned());
        }
        // The model that is here gets what it needs to read pictures, or loses it.
        let part = pictures.filter(|(reads, _)| ready && *reads == asked.text_only);
        if let Some((reads, bytes)) = part {
            let question = if reads {
                format!("Remove what lets {} read pictures?", item.name)
            } else {
                format!(
                    "Download {} so {} can read pictures?",
                    size(bytes),
                    item.name
                )
            };
            if !asked.yes {
                self.agreed(&question)?;
            }
            let orders = self.shelf.set_pictures(&id, &variant.id, !reads, By::Owner);
            self.act(orders.map_err(refused)?).await?;
            let now = if reads { "text only" } else { "pictures too" };
            self.owner.say(&format!("{} now reads {now}.", item.name));
            return Ok(());
        }
        if asked.text_only {
            let orders = self.shelf.set_pictures(&id, &variant.id, false, By::Owner);
            orders.map_err(refused)?;
        }
        if ready && !item.has_switch() {
            self.owner.say(&format!("{} is already here.", item.name));
            return Ok(());
        }
        if !item.has_switch() {
            self.owner.say(&self.facts(&item, &variant));
            let mut question = format!("Download {}?", item.name);
            if item.kind == Kind::Model && self.shelf.have(ENGINE).is_none() {
                question = format!("Download {} and llama.cpp, which runs it?", item.name);
            }
            if !asked.yes {
                self.agreed(&question)?;
            }
            let orders = self.shelf.get(&id, &variant.id, By::Owner);
            self.act(orders.map_err(refused)?).await?;
            self.owner.say(&format!("{} is ready.", item.name));
            return Ok(());
        }
        if matches!(variant.run, Run::Files { .. }) && !ready {
            // Its text is downloaded and checked first, and off until the yes below.
            let orders = self.shelf.get(&id, &variant.id, By::Owner);
            self.act(orders.map_err(refused)?).await?;
        }
        self.turn_on(&id, Some(&variant.id)).await
    }

    async fn add_server(&mut self, asked: &Asked) -> Result<(), String> {
        let [name, at @ ..] = &asked.words[1..] else {
            return Err("Enter a name and an address or a program.".to_owned());
        };
        let at = at.join(" ");
        self.person()?;
        let key = asked.key.as_deref().map(|variable| (variable, ""));
        let (id, orders) = self
            .shelf
            .add_server(name, &at, key, By::Owner)
            .map_err(refused)?;
        // The key is asked for with the yes. Until then there is none.
        let orders = orders.into_iter().map(|order| match order {
            Order::Job(Job::PutItem {
                item,
                variant,
                left_out,
                on,
                ..
            }) => Order::Job(Job::PutItem {
                item,
                variant,
                key: None,
                left_out,
                on,
            }),
            order => order,
        });
        self.act(orders.collect()).await?;
        self.turn_on(&id, None).await
    }

    /// Shows what an item can reach, asks for a yes and turns it on.
    async fn turn_on(&mut self, id: &str, variant: Option<&str>) -> Result<(), String> {
        let item = self.item(id)?.clone();
        if !item.has_switch() {
            return Err(format!("{} has no switch.", item.name));
        }
        let variant = self.variant(&item, variant)?;
        let have = self.shelf.have(id);
        let same = have.is_some_and(|have| have.on && have.variant == variant.id);
        if same && self.shelf.problem(id).is_none() {
            self.owner.say(&format!("{} is already on.", item.name));
            return Ok(());
        }
        let review = self
            .shelf
            .review(id, &variant.id)
            .ok_or("It is not here.")?;
        self.owner.say(&self.question(&item, &variant, &review));
        self.agreed(&format!("Turn on {}?", item.name))?;
        let typed = match &review.need {
            Some(need) => Some(self.owner.types(need)?),
            None => None,
        };
        let typed = typed.as_ref().map(SecretValue::expose);
        let orders = self.shelf.turn_on(&review, typed, By::Owner);
        self.act(orders.map_err(refused)?).await?;
        let tools = self.shelf.have(id).map_or(0, |have| have.tools.len());
        self.owner.say(&match tools {
            0 => format!("{} is on.", item.name),
            1 => format!("{} is on, with 1 tool.", item.name),
            tools => format!("{} is on, with {tools} tools.", item.name),
        });
        Ok(())
    }

    fn question(&self, item: &Item, variant: &Variant, review: &Review) -> String {
        let mut text = self.facts(item, variant);
        let _ = write!(text, "\n{}", reaches(&review.access));
        if !review.compared.same.is_empty() && !review.compared.new.is_empty() {
            text.push_str("\nNew since you agreed\n");
            for entry in &review.compared.new {
                let _ = writeln!(text, "  {}: {}", entry.area.label(), entry.what);
            }
        }
        if let Some(parent) = &review.parent {
            let _ = write!(text, "\n{parent} is turned on with it.\n");
        }
        text
    }

    async fn remove(&mut self, asked: &Asked) -> Result<(), String> {
        let [text] = asked.exactly()?;
        if self.item(text)?.comes_along() {
            return Err("It is part of Argentum. You can turn it off.".to_owned());
        }
        let item = self.here(text)?.clone();
        let variant = self.variant(&item, asked.variant.as_deref())?;
        if !self.shelf.can_remove(&item.id) {
            return Err("It belongs to the project. You can turn it off.".to_owned());
        }
        if !asked.yes {
            let what = match item.kind {
                Kind::Server => "its key",
                _ => "its files",
            };
            self.agreed(&format!("Remove {} with {what}?", item.name))?;
        }
        let orders = self.shelf.remove(&item.id, &variant.id, By::Owner);
        self.act(orders.map_err(refused)?).await?;
        self.owner.say(&format!("{} is removed.", item.name));
        Ok(())
    }

    async fn key(&mut self, asked: &Asked) -> Result<(), String> {
        let [text] = asked.exactly()?;
        let item = self.item(text)?.clone();
        let variant = self.variant(&item, asked.variant.as_deref())?;
        let need = variant.need.as_ref().filter(|need| need.secret);
        let need = need.ok_or(format!("{} needs no key.", item.name))?;
        if item.kind != Kind::Module {
            self.here(text)?;
        }
        if asked.remove {
            let orders = self.shelf.forget_key(&item.id, &variant.id, By::Owner);
            self.act(orders.map_err(refused)?).await?;
            self.owner.say("The key is removed.");
            return Ok(());
        }
        self.person()?;
        let key = self.owner.types(need)?;
        let orders = self
            .shelf
            .save_key(&item.id, &variant.id, key.expose(), By::Owner);
        self.act(orders.map_err(refused)?).await?;
        self.owner.say("The key is saved.");
        Ok(())
    }

    async fn tools(&mut self, asked: &Asked) -> Result<(), String> {
        let [text] = asked.exactly()?;
        let item = self.here(text)?.clone();
        let have = self.shelf.have(&item.id).ok_or("It is not here.")?;
        let tools = have.tools.clone();
        if tools.is_empty() {
            return Err("Its tools are known once it was turned on.".to_owned());
        }
        if let Some(without) = &asked.without {
            let unknown = |name: &&String| tools.iter().all(|tool| tool.name != **name);
            if let Some(name) = without.iter().find(unknown) {
                return Err(format!("{} has no tool {name}.", item.name));
            }
            let stays = |name: &String| !without.contains(name);
            let more: Vec<&str> = tools
                .iter()
                .filter(|tool| !tool.on && stays(&tool.name))
                .map(|tool| tool.name.as_str())
                .collect();
            if !more.is_empty() {
                self.agreed(&format!("Let the agent use {} too?", more.join(", ")))?;
            }
            // One change for all of them.
            let id = item.id.to_string();
            let left_out = without.clone();
            self.act(vec![Order::Job(Job::SetTools { item: id, left_out })])
                .await?;
        }
        let have = self.shelf.have(&item.id).ok_or("It is not here.")?;
        if asked.json {
            self.owner.say(&json!({ "tools": have.tools }).to_string());
            return Ok(());
        }
        let lines = have.tools.iter().map(|tool| {
            let on = if tool.on { "on" } else { "off" };
            format!("{on:<3}  {}  {}", tool.name, tool.description)
        });
        self.owner.say(&lines.collect::<Vec<_>>().join("\n"));
        Ok(())
    }
}

/// llama.cpp and the models beside it.
fn engine(layout: &Layout) -> Engine {
    let memory = memory_facts(&argentum_platform::detect_hardware());
    let models = local_model_files(&layout.models_dir).into_iter();
    let models = models.map(|model| LocalModel {
        fit: fit_of(model.size_bytes, model.projector_bytes, &memory),
        name: model.name,
        bytes: model.size_bytes,
        pictures: model.projector_bytes,
        context: 0,
    });
    let offer = argentum_providers::local_runtime_offers().first();
    Engine {
        version: offer
            .filter(|_| local_setup::runtime_installed(layout))
            .map(|offer| offer.version.to_owned()),
        models: models.collect(),
        running: None,
        fits: fits(&memory),
    }
}

/// Owner and name of a model on Hugging Face.
fn is_repo(text: &str) -> bool {
    let named = |part: &str| {
        let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        !part.is_empty() && !part.starts_with('.') && part.chars().all(known)
    };
    text.split_once('/')
        .is_some_and(|(owner, name)| named(owner) && named(name))
}

fn reaches(access: &[Entry]) -> String {
    let mut access: Vec<&Entry> = access.iter().collect();
    access.sort_by_key(|entry| entry.area);
    let mut text = "It can reach\n".to_owned();
    for entry in access {
        let asks = if entry.asks { ", asks first" } else { "" };
        let _ = writeln!(text, "  {}: {}{asks}", entry.area.label(), entry.what);
    }
    text
}

const fn trouble(problem: AddedProblem) -> &'static str {
    match problem {
        AddedProblem::Changed => "It is not what you agreed to. Turn it on again to use it.",
        AddedProblem::Missing => "Its program or its files are no longer there.",
        AddedProblem::ReadOnly => "This access mode only reads, so it cannot be used.",
        AddedProblem::NoKey => "Its key is missing.",
    }
}

fn refused(refused: Refused) -> String {
    match refused {
        Refused::Unknown => "That cannot be done with it.",
        Refused::Owner => NOBODY,
        Refused::NotHere => "It was not downloaded yet.",
        Refused::Missing => "What it needs was not entered, or cannot be right.",
        Refused::Access => "What it can reach has changed. Try again.",
        Refused::Address => {
            "This cannot be used. Enter an address that starts with https://, or a program or folder on this computer."
        }
        Refused::Key => "A program needs the name of its variable: --key API_KEY",
        Refused::Name => "There is already one with this name.",
    }
    .to_owned()
}

#[cfg(test)]
mod tests;
