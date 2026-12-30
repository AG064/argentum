// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The items, what of them is here, and what the owner's buttons ask of the runtime.
//!
//! The shelf shows what the runtime, the downloads and the credential store report. A
//! press changes it at once only where the runtime cannot say anything else about it.

use std::collections::{BTreeMap, BTreeSet};

use argentum_domain::{
    added::{AddedKind, AddedProblem, AddedState, AddedTool, AgreedAccess},
    code::{CodeServer, CODE_CAPABILITY},
    modules::{SearchService, SETTING_SEARCH_ADDRESS, SETTING_SEARCH_SERVICE, WEB_SEARCH},
    AppCommand,
};

use super::{
    catalog::{ENGINE, EXTENSIONS, PROGRAMS},
    compare, host, Area, By, Entry, Fits, Item, Kind, Need, Refused, Release, Review, Run, Sign,
    Text, Variant,
};
use crate::{
    desk::Order,
    jobs::{Added, Engine, Fit, FoundModel, Job, ModelFacts, Report, Secret, Step},
    known::Known,
    say::listed_both,
    takes::Takes,
    words::{rank, terms},
};

/// An item that is here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Have {
    pub variant: Text,
    pub version: Text,
    pub on: bool,
    /// The access that was read when it was last turned on.
    pub agreed: Vec<Entry>,
    /// The variants that are downloaded.
    pub ready: Vec<Text>,
    pub update: Option<Release>,
    /// Why it does not work although it is here.
    pub problem: Option<AddedProblem>,
    /// What a server offered when it was last turned on.
    pub tools: Vec<AddedTool>,
    /// The project brought it along, so it is not ours to delete.
    pub of_project: bool,
}

/// What an item is once something worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Ready,
    On,
    Key,
    Added,
    New,
    /// Without what lets it read pictures.
    Text,
    Gone,
}

/// Something that is under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loading {
    pub variant: Text,
    pub step: Step,
    pub done: u64,
    /// Nothing where nobody knows how much there is.
    pub total: u64,
    /// What to say once it worked.
    said: Then,
}

impl Loading {
    pub fn part(&self) -> Option<f32> {
        (self.step == Step::Downloading && self.total > 0)
            .then(|| (self.done as f32 / self.total as f32).min(1.))
    }
}

/// What was looked for on Hugging Face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hub {
    pub text: String,
    /// Nothing while it is looked for.
    pub found: Option<Result<Vec<Text>, String>>,
}

#[derive(Clone, Debug, Default)]
pub struct Shelf {
    items: Vec<Item>,
    have: BTreeMap<Text, Have>,
    loading: BTreeMap<Text, Loading>,
    /// What went wrong since an item was last touched.
    failed: BTreeMap<Text, String>,
    /// What was stopped and has not said its last word. Nobody waits for that word.
    left: BTreeMap<Text, usize>,
    /// The file of the model that runs.
    running: Option<String>,
    /// The model files that are here, and the size of what lets one read pictures.
    files: BTreeMap<String, Option<u64>>,
    /// The models the owner wants for text only.
    text_only: BTreeSet<Text>,
    /// The variants whose key or address is saved.
    answered: BTreeMap<Text, BTreeSet<Text>>,
    /// Modules that were turned here, until the runtime says the same.
    asked: BTreeMap<Text, bool>,
    /// Whether the module of the servers was on when they were read last.
    read_with: bool,
    /// The same for who runs the web search, and whether its address was typed with it.
    asked_search: Option<(Text, bool)>,
    /// Whether it is known which keys are saved.
    keys_read: bool,
    /// What a module took along when it was turned off: these come back with it.
    taken: Option<(Text, Vec<Text>)>,
    signs: Vec<Sign>,
    hub: Option<Hub>,
    /// What the code checks work with, once their page was opened.
    code_servers: Vec<CodeServer>,
}

fn turned(module: &str, on: bool) -> Order {
    Order::App(AppCommand::SetHarnessCapabilityEnabled {
        capability_id: module.to_owned(),
        enabled: on,
    })
}

fn search_setting(key: &str, value: &str) -> Order {
    Order::App(AppCommand::SetModuleSetting {
        module_id: WEB_SEARCH.id.to_owned(),
        key: key.to_owned(),
        value: value.to_owned(),
    })
}

impl Shelf {
    pub fn new(items: Vec<Item>) -> Self {
        Self {
            items,
            ..Self::default()
        }
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn find(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn have(&self, id: &str) -> Option<&Have> {
        self.have.get(id)
    }

    pub fn loading(&self, id: &str) -> Option<&Loading> {
        self.loading.get(id)
    }

    /// Why the last thing that was done with an item did not work.
    pub fn failed(&self, id: &str) -> Option<&str> {
        self.failed.get(id).map(String::as_str)
    }

    /// Why an item does not work although it is here.
    pub fn problem(&self, id: &str) -> Option<AddedProblem> {
        let have = self.have(id)?;
        let item = self.find(id)?;
        let needs = item.variant(&have.variant)?.need.is_some();
        let known = self.keys_read && item.kind == Kind::Module && have.on;
        let lacks = known && needs && !self.is_answered(id, &have.variant);
        have.problem.or(lacks.then_some(AddedProblem::NoKey))
    }

    /// Whether a model runs now.
    pub fn is_running(&self, file: &str) -> bool {
        self.running.as_deref() == Some(file)
    }

    pub fn is_on(&self, id: &str) -> bool {
        self.have(id).is_some_and(|have| have.on)
    }

    /// Everything of a kind that is here or on its way, by name.
    pub fn here(&self, kind: Kind) -> Vec<&Item> {
        let mut here: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| item.kind == kind)
            .filter(|item| {
                kind == Kind::Theme
                    || self.have(&item.id).is_some()
                    || self.loading(&item.id).is_some()
            })
            .collect();
        here.sort_by_key(|item| item.title().to_lowercase());
        here
    }

    /// The variant that is here, or the one to suggest.
    pub fn chosen<'a>(&'a self, item: &'a Item) -> &'a Variant {
        self.have(&item.id)
            .map(|have| have.variant.as_ref())
            .or_else(|| self.loading(&item.id).map(|one| one.variant.as_ref()))
            .and_then(|id| item.variant(id))
            .unwrap_or_else(|| item.best())
    }

    /// What this project could use and does not have.
    pub fn suggested(&self) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|item| self.have(&item.id).is_none() && !item.found)
            .filter(|item| {
                item.suits
                    .as_ref()
                    .is_some_and(|one| self.signs.contains(&one.0))
            })
            .collect()
    }

    /// Finds items by name, by what they do and by who makes them. Asks nobody.
    pub fn search(&self, text: &str, kind: Option<Kind>) -> Vec<&Item> {
        let terms = terms(text);
        let mut found: Vec<(usize, &Item)> = self
            .items
            .iter()
            .filter(|item| kind.is_none_or(|kind| item.kind == kind))
            .filter(|item| !item.found || self.have(&item.id).is_some())
            .filter_map(|item| {
                let variants: Vec<&str> = item.variants.iter().map(|one| &*one.name).collect();
                let around = format!(
                    "{} {} {} {} {}",
                    listed_both(&item.line),
                    item.publisher,
                    listed_both(&item.words),
                    item.kind.label(),
                    variants.join(" ")
                );
                rank(&terms, &listed_both(&item.name), &around).map(|rank| (rank, item))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, item)| item).collect()
    }

    pub fn is_ready(&self, id: &str, variant: &str) -> bool {
        self.have(id)
            .is_some_and(|have| have.ready.iter().any(|one| one == variant))
    }

    /// Whether a model reads pictures: the one that is here as it is, any other as it would
    /// be fetched. Nothing where its page does not say.
    pub fn reads_pictures(&self, item: &Item, variant: &Variant) -> Option<bool> {
        if let Some(part) = variant.file().and_then(|file| self.files.get(file)) {
            return Some(part.is_some());
        }
        if item.unread().is_some() {
            return item.pictures;
        }
        Some(variant.pictures.is_some() && !self.text_only.contains(&item.id))
    }

    /// What a model takes in, for its row and its page.
    pub fn takes(&self, item: &Item, variant: &Variant) -> Option<Takes> {
        let is_model = item.kind == Kind::Model;
        is_model.then(|| Takes::pictures(self.reads_pictures(item, variant)))
    }

    /// Whether the owner can choose if this model reads pictures, and what that takes.
    pub fn picture_choice(&self, item: &Item, variant: &Variant) -> Option<(bool, u64)> {
        let part = variant.pictures.as_ref()?;
        Some((self.reads_pictures(item, variant)?, part.bytes))
    }

    /// The size of a model with what it needs to read pictures, where it does.
    pub fn size(&self, item: &Item, variant: &Variant) -> Option<u64> {
        let here = variant.file().and_then(|file| self.files.get(file));
        let part = match here {
            Some(part) => *part,
            None if self.reads_pictures(item, variant) == Some(true) => {
                variant.pictures.as_ref().map(|part| part.bytes)
            }
            None => None,
        };
        Some(variant.bytes? + part.unwrap_or_default())
    }

    /// Whether the key or the address of a variant is saved.
    pub fn is_answered(&self, id: &str, variant: &str) -> bool {
        self.answered
            .get(id)
            .is_some_and(|variants| variants.contains(variant))
    }

    // What is read before a yes

    /// What there is to read before an item is turned on with this variant.
    pub fn review(&self, id: &str, variant: &str) -> Option<Review> {
        let item = self.find(id)?;
        let variant = item.variant(variant)?;
        let have = self.have(id).filter(|have| have.variant == variant.id);
        let parent = item.parent.as_deref().filter(|parent| !self.is_on(parent));
        let parent = parent.and_then(|parent| self.find(parent));
        let mut access = variant.access.clone();
        access.sort_by_key(|entry| entry.area);
        let compared = compare(have.map_or(&[], |have| &have.agreed), &access);
        Some(Review {
            item: item.id.clone(),
            variant: variant.id.clone(),
            access,
            compared,
            need: variant
                .need
                .clone()
                .filter(|_| !self.is_answered(id, &variant.id)),
            parent: parent.map(|parent| parent.name.clone()),
            update: None,
        })
    }

    /// Whether a switch can turn it on at once: nothing is missing, and it reaches
    /// nothing that was not agreed to before.
    pub fn is_agreed(&self, id: &str) -> bool {
        self.have(id)
            .filter(|have| !have.agreed.is_empty())
            .and_then(|have| self.review(id, &have.variant))
            .is_some_and(|review| {
                review.need.is_none() && review.parent.is_none() && review.compared.new.is_empty()
            })
    }

    // What the buttons do

    fn known(&self, id: &str, by: By) -> Result<&Item, Refused> {
        if by == By::Agent {
            return Err(Refused::Owner);
        }
        self.find(id).ok_or(Refused::Unknown)
    }

    fn begin(&mut self, id: &Text, variant: &Variant, step: Step, said: Then) {
        let total = self.find(id).and_then(|item| self.size(item, variant));
        let started = Loading {
            variant: variant.id.clone(),
            step,
            done: 0,
            total: total.or(variant.bytes).unwrap_or_default(),
            said,
        };
        self.failed.remove(id);
        self.loading.insert(id.clone(), started);
    }

    /// The owner changed this one since, so what was taken stays as it is now.
    fn touched(&mut self, id: &str) {
        let about = self
            .taken
            .as_ref()
            .is_some_and(|(module, off)| module == id || off.iter().any(|one| one == id));
        if about {
            self.taken = None;
        }
    }

    /// Fetches an item. It is off when it arrives.
    pub fn get(&mut self, id: &str, variant: &str, by: By) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.clone();
        let variant = item.variant(variant).ok_or(Refused::Unknown)?.clone();
        self.touched(&item.id);
        let mut orders = Vec::new();
        match &variant.run {
            Run::Engine => orders.push(Order::Job(Job::GetEngine)),
            Run::Hub { repo, file } => {
                if variant.fits == Some(Fits::TooLarge) || repo.is_empty() {
                    return Err(Refused::Unknown);
                }
                // A model needs what runs it.
                if self.have(ENGINE).is_none() && self.loading(ENGINE).is_none() {
                    orders.extend(self.get_engine(by));
                }
                let part = variant.pictures.as_ref();
                let part = part.filter(|_| !self.text_only.contains(&item.id));
                orders.push(Order::Job(Job::GetModel {
                    item: item.id.to_string(),
                    repo: repo.to_string(),
                    file: file.to_string(),
                    sha256: variant.sha256.clone().unwrap_or_default().into_owned(),
                    pictures: part.map(|part| part.sha256.clone()),
                }));
            }
            Run::Files { .. } | Run::Folder(_) | Run::Packed(_) => {
                orders.push(put(&item, &variant, None, false));
            }
            _ => return Err(Refused::Unknown),
        }
        self.begin(&item.id, &variant, first_step(&variant), Then::Ready);
        Ok(orders)
    }

    /// Has a model read pictures, or text only. One that is here gets the file for it, or
    /// loses it. Any other is fetched that way.
    pub fn set_pictures(
        &mut self,
        id: &str,
        variant: &str,
        on: bool,
        by: By,
    ) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.clone();
        let variant = item.variant(variant).ok_or(Refused::Unknown)?.clone();
        let (now, _) = self
            .picture_choice(&item, &variant)
            .ok_or(Refused::Unknown)?;
        if on {
            self.text_only.remove(&item.id);
        } else {
            self.text_only.insert(item.id.clone());
        }
        if now == on || !self.is_ready(&item.id, &variant.id) {
            return Ok(Vec::new());
        }
        if on {
            return self.get(id, &variant.id, by);
        }
        self.begin(&item.id, &variant, Step::Removing, Then::Text);
        Ok(vec![Order::Job(Job::LeavePictures {
            item: item.id.to_string(),
            file: variant.file().unwrap_or_default().to_owned(),
        })])
    }

    fn get_engine(&mut self, by: By) -> Vec<Order> {
        let best = self.find(ENGINE).map(|engine| engine.best().id.clone());
        best.and_then(|best| self.get(ENGINE, &best, by).ok())
            .unwrap_or_default()
    }

    /// Stops what is under way.
    pub fn cancel(&mut self, id: &str) -> Vec<Order> {
        if self.loading.remove(id).is_none() {
            return Vec::new();
        }
        *self.left.entry(id.to_owned().into()).or_default() += 1;
        vec![Order::Job(Job::LeaveItem { item: id.into() })]
    }

    /// Turns an item on after its access was read. `typed` is the key or the address it
    /// asked for.
    pub fn turn_on(
        &mut self,
        review: &Review,
        typed: Option<&str>,
        by: By,
    ) -> Result<Vec<Order>, Refused> {
        let item = self.known(&review.item, by)?.clone();
        let variant = item.variant(&review.variant).ok_or(Refused::Unknown)?;
        let variant = variant.clone();
        if !item.has_switch() {
            return Err(Refused::Unknown);
        }
        let now = self
            .review(&review.item, &review.variant)
            .ok_or(Refused::Unknown)?;
        if now.access != review.access || now.parent != review.parent {
            return Err(Refused::Access);
        }
        let typed = typed.map(str::trim).filter(|text| !text.is_empty());
        if let Some(need) = &now.need {
            if !typed.is_some_and(|text| need.accepts(text)) {
                return Err(Refused::Missing);
            }
        }
        if matches!(variant.run, Run::Files { .. }) && self.have(&item.id).is_none() {
            return Err(Refused::NotHere);
        }
        self.touched(&item.id);
        if item.kind != Kind::Module {
            let key = typed.map(Secret::new);
            let have = self.have(&item.id);
            let left_out = have.map(left_out).unwrap_or_default();
            self.begin(&item.id, &variant, Step::Starting, Then::On);
            return Ok(vec![Order::Job(Job::PutItem {
                item: Box::new(item),
                variant: variant.id.into_owned(),
                key,
                left_out,
                on: true,
            })]);
        }
        let mut orders = Vec::new();
        if let (Some(need), Some(text)) = (&now.need, typed) {
            orders.push(if need.secret {
                Order::Job(Job::SaveSearchKey {
                    service: variant.id.to_string(),
                    key: Secret::new(text),
                })
            } else {
                search_setting(SETTING_SEARCH_ADDRESS, text)
            });
            self.answer(&item.id, &variant.id, true);
        }
        if item.variants.len() > 1 {
            orders.push(search_setting(SETTING_SEARCH_SERVICE, &variant.id));
            let address = now.need.as_ref().is_some_and(|need| !need.secret);
            self.asked_search = Some((variant.id.clone(), address));
        }
        if !self.is_on(&item.id) {
            orders.push(turned(&item.id, true));
            self.asked.insert(item.id.clone(), true);
        }
        self.failed.remove(&item.id);
        let have = self.have.entry(item.id).or_default();
        have.ready = vec![variant.id.clone()];
        have.variant = variant.id;
        have.on = true;
        have.agreed = now.access;
        Ok(orders)
    }

    /// Turns an item off, and with a module everything that works through it.
    pub fn turn_off(&mut self, id: &str, by: By) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.clone();
        self.touched(id);
        self.failed.remove(id);
        let through: Vec<Text> = self
            .items
            .iter()
            .filter(|one| one.parent.as_deref() == Some(id) && self.is_on(&one.id))
            .map(|one| one.id.clone())
            .collect();
        for id in through.iter().chain([&item.id]) {
            if let Some(have) = self.have.get_mut(id) {
                have.on = false;
            }
        }
        if item.kind != Kind::Module {
            return Ok(vec![Order::Job(Job::TurnOff { item: id.into() })]);
        }
        if !through.is_empty() {
            self.taken = Some((item.id.clone(), through));
        }
        self.asked.insert(item.id, false);
        Ok(vec![turned(id, false)])
    }

    /// How many others went off with the last module, and can come back with it.
    pub fn took(&self) -> usize {
        self.taken.as_ref().map_or(0, |(_, off)| off.len())
    }

    /// Turns the last module on again, with what it took.
    pub fn take_back(&mut self) -> Vec<Order> {
        let Some((module, off)) = self.taken.take() else {
            return Vec::new();
        };
        let mut orders = vec![turned(&module, true)];
        self.asked.insert(module.clone(), true);
        if let Some(have) = self.have.get_mut(&module) {
            have.on = true;
        }
        for id in off {
            let Some(item) = self.find(&id).cloned() else {
                continue;
            };
            // A skill is still agreed to and comes back by itself.
            if item.kind != Kind::Server {
                continue;
            }
            let variant = self.chosen(&item).clone();
            let have = self.have(&id);
            let left_out = have.map(left_out).unwrap_or_default();
            self.begin(&id, &variant, Step::Starting, Then::On);
            orders.push(Order::Job(Job::PutItem {
                item: Box::new(item),
                variant: variant.id.into_owned(),
                key: None,
                left_out,
                on: true,
            }));
        }
        orders
    }

    fn answer(&mut self, id: &str, variant: &str, saved: bool) {
        let variants = self.answered.entry(id.to_owned().into()).or_default();
        if saved {
            variants.insert(variant.to_owned().into());
        } else {
            variants.remove(variant);
        }
    }

    /// Puts another key in the place of the one that is saved.
    pub fn save_key(
        &mut self,
        id: &str,
        variant: &str,
        typed: &str,
        by: By,
    ) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?;
        let variant = item.variant(variant).ok_or(Refused::Unknown)?.clone();
        let need = variant.need.as_ref().filter(|need| need.secret);
        if !need.ok_or(Refused::Unknown)?.accepts(typed) {
            return Err(Refused::Missing);
        }
        let (kind, id, key) = (item.kind, item.id.clone(), Secret::new(typed.trim()));
        self.failed.remove(&id);
        if kind == Kind::Module {
            self.answer(&id, &variant.id, true);
            let service = variant.id.into_owned();
            return Ok(vec![Order::Job(Job::SaveSearchKey { service, key })]);
        }
        self.begin(&id, &variant, Step::Starting, Then::Key);
        let item = id.into_owned();
        Ok(vec![Order::Job(Job::SaveItemKey { item, key })])
    }

    /// Removes a key. What needs it goes off.
    pub fn forget_key(&mut self, id: &str, variant: &str, by: By) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?;
        let (kind, id) = (item.kind, item.id.clone());
        self.answer(&id, variant, false);
        let uses = self.have(&id).is_some_and(|have| have.variant == variant);
        if kind != Kind::Module {
            if let Some(have) = self.have.get_mut(&id).filter(|_| uses) {
                have.on = false;
            }
            let item = id.into_owned();
            return Ok(vec![Order::Job(Job::RemoveItemKey { item })]);
        }
        let mut orders = Vec::new();
        if uses && self.is_on(&id) {
            orders = self.turn_off(&id, by)?;
        }
        orders.push(Order::Job(Job::RemoveSearchKey {
            service: variant.to_owned(),
        }));
        Ok(orders)
    }

    /// Lets the agent see a tool of a server, or not.
    pub fn set_tool(
        &mut self,
        id: &str,
        tool: &str,
        on: bool,
        by: By,
    ) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.id.clone();
        let have = self.have.get_mut(&item).ok_or(Refused::Unknown)?;
        let one = have.tools.iter_mut().find(|one| one.name == tool);
        one.ok_or(Refused::Unknown)?.on = on;
        let left_out = left_out(have);
        self.failed.remove(&item);
        let item = item.into_owned();
        Ok(vec![Order::Job(Job::SetTools { item, left_out })])
    }

    /// Whether an item can be removed. What is part of Argentum is turned off instead.
    pub fn can_remove(&self, id: &str) -> bool {
        let Some(item) = self.find(id) else {
            return false;
        };
        match self.have(id) {
            Some(have) => !have.of_project && !item.comes_along() && item.kind != Kind::Theme,
            None => self.never_came(item),
        }
    }

    /// An own item that could not be added is only on this list.
    fn never_came(&self, item: &Item) -> bool {
        item.own && self.failed.contains_key(&*item.id) && !self.loading.contains_key(&*item.id)
    }

    /// Removes an item with its files and its key. It cannot be taken back.
    pub fn remove(&mut self, id: &str, variant: &str, by: By) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.clone();
        if !self.can_remove(id) {
            return Err(Refused::Unknown);
        }
        let variant = item.variant(variant).ok_or(Refused::Unknown)?.clone();
        if self.have(id).is_none() {
            self.failed.remove(id);
            self.items.retain(|item| item.id != id);
            return Ok(Vec::new());
        }
        self.touched(id);
        let job = match &variant.run {
            Run::Engine => Job::RemoveEngine,
            Run::Hub { file, .. } => Job::DeleteModel {
                name: file.to_string(),
            },
            _ => Job::RemoveItem { item: id.into() },
        };
        self.begin(&item.id, &variant, Step::Removing, Then::Gone);
        Ok(vec![Order::Job(job)])
    }

    // Updates

    pub fn updates(&self) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|item| {
                self.have(&item.id)
                    .is_some_and(|have| have.update.is_some())
            })
            .collect()
    }

    /// From which version to which an update goes. A version that is only a commit says nothing
    /// to a reader, so then it is a newer one.
    pub fn update_note(&self, id: &str) -> String {
        let Some((old, new)) = self
            .have(id)
            .and_then(|have| Some((&have.version, &have.update.as_ref()?.version)))
        else {
            return String::new();
        };
        let commit = |version: &str| {
            version.len() >= 7 && version.bytes().all(|byte| byte.is_ascii_hexdigit())
        };
        if commit(new) {
            tr!("Newer version").to_owned()
        } else {
            tr!("{old} to {new}", old, new)
        }
    }

    /// What an update changes in what an item can reach.
    pub fn update_review(&self, id: &str) -> Option<Review> {
        let have = self.have(id)?;
        let update = have.update.as_ref()?;
        let mut access = update.access.clone();
        access.sort_by_key(|entry| entry.area);
        Some(Review {
            item: self.find(id)?.id.clone(),
            variant: have.variant.clone(),
            compared: compare(&have.agreed, &access),
            access,
            need: None,
            parent: None,
            update: Some(update.version.clone()),
        })
    }

    /// Whether an update can be put in without a question: it reaches nothing new, or
    /// it is off and asks when it is turned on.
    pub fn is_plain_update(&self, id: &str) -> bool {
        self.update_review(id)
            .is_some_and(|review| review.compared.new.is_empty() || !self.is_on(id))
    }

    /// Gets an update. One that reaches more needs its review read first. The old
    /// version keeps working until the new one is here.
    pub fn update(
        &mut self,
        id: &str,
        read: Option<&Review>,
        by: By,
    ) -> Result<Vec<Order>, Refused> {
        let item = self.known(id, by)?.clone();
        let now = self.update_review(id).ok_or(Refused::Unknown)?;
        if !self.is_plain_update(id) && read != Some(&now) {
            return Err(Refused::Access);
        }
        let variant = item.variant(&now.variant).ok_or(Refused::Unknown)?.clone();
        let on = self.is_on(id);
        let order = match variant.run {
            Run::Engine => Order::Job(Job::GetEngine),
            _ => put(&item, &variant, self.have(id), on),
        };
        self.begin(&item.id, &variant, first_step(&variant), Then::New);
        Ok(vec![order])
    }

    // The owner's own

    fn add(&mut self, item: Item, key: Option<Secret>, by: By) -> Result<Vec<Order>, Refused> {
        if by == By::Agent {
            return Err(Refused::Owner);
        }
        let taken = |one: &Item| one.id == item.id || one.name == item.name;
        if item.name.is_empty() || self.items.iter().any(taken) {
            return Err(Refused::Name);
        }
        let variant = item.variants[0].clone();
        let order = Order::Job(Job::PutItem {
            item: Box::new(item.clone()),
            variant: variant.id.to_string(),
            key,
            left_out: Vec::new(),
            on: false,
        });
        self.items.push(item.clone());
        self.begin(&item.id, &variant, Step::Adding, Then::Added);
        Ok(vec![order])
    }

    /// Adds an MCP server at an address, or one that is a program with arguments. The
    /// key goes to it alone; a program reads it from the variable of that name.
    pub fn add_server(
        &mut self,
        name: &str,
        at: &str,
        key: Option<(&str, &str)>,
        by: By,
    ) -> Result<(Text, Vec<Order>), Refused> {
        let (name, at) = (name.trim(), at.trim());
        // Where programs cannot run, that comes before anything else about them.
        let runs = |item: &Item| matches!(item.variants[0].run, Run::Program(_));
        if !PROGRAMS && own_server(name, at, None).is_ok_and(|item| runs(&item)) {
            return Err(Refused::Address);
        }
        let item = own_server(name, at, key.map(|(variable, _)| variable))?;
        let id = item.id.clone();
        let key = key.map(|(_, key)| Secret::new(key.trim()));
        let orders = self.add(item, key, by)?;
        Ok((id, orders))
    }

    /// Adds a skill from a folder. It is called what the folder is called.
    pub fn add_skill(&mut self, folder: &str, by: By) -> Result<(Text, Vec<Order>), Refused> {
        let folder = folder.trim().trim_end_matches(['\\', '/']);
        let name = folder.rsplit(['\\', '/']).next().unwrap_or_default();
        if !folder.contains(['\\', '/']) || folder.chars().any(char::is_control) {
            return Err(Refused::Address);
        }
        let mut item = own_skill(name, "own.skill");
        item.line = folder.to_owned().into();
        item.variants[0].run = Run::Folder(folder.to_owned().into());
        let id = item.id.clone();
        let orders = self.add(item, None, by)?;
        Ok((id, orders))
    }

    // Hugging Face

    pub fn hub(&self) -> Option<&Hub> {
        self.hub.as_ref()
    }

    pub fn leave_hub(&mut self) {
        self.hub = None;
    }

    /// Looks for models on Hugging Face. Nothing else here contacts anyone.
    pub fn ask_hub(&mut self, text: &str) -> Vec<Order> {
        let text = text.trim().to_owned();
        self.hub = Some(Hub {
            text: text.clone(),
            found: None,
        });
        vec![Order::Job(Job::FindModels { text })]
    }

    /// Asks for the files of a model that was found there and is opened.
    /// The language servers of an item, if it works with them.
    pub fn code_servers(&self, id: &str) -> &[CodeServer] {
        if id == CODE_CAPABILITY {
            &self.code_servers
        } else {
            &[]
        }
    }

    pub fn look_at(&mut self, id: &str) -> Vec<Order> {
        if id == CODE_CAPABILITY {
            return vec![Order::App(AppCommand::ListCodeServers)];
        }
        let Some(repo) = self.find(id).and_then(Item::unread) else {
            return Vec::new();
        };
        let repo = repo.to_owned();
        self.failed.remove(id);
        vec![Order::Job(Job::LookAtModel { repo })]
    }

    fn list(&mut self, found: &[FoundModel]) -> Vec<Text> {
        let mut ids = Vec::new();
        for model in found {
            let there = self
                .items
                .iter()
                .find(|item| item.repo() == Some(&*model.repo));
            if let Some(item) = there {
                ids.push(item.id.clone());
                continue;
            }
            let item = from_hub(model);
            ids.push(item.id.clone());
            self.items.push(item);
        }
        ids
    }

    fn describe(&mut self, facts: &ModelFacts) {
        let item = self.items.iter_mut();
        let Some(item) = item
            .filter(|item| item.found)
            .find(|item| item.repo() == Some(&*facts.repo))
        else {
            return;
        };
        item.license = facts.license.clone().into();
        let files = facts.files.iter().map(|file| Variant {
            id: file.name.clone().into(),
            name: file.name.clone().into(),
            bytes: Some(file.bytes),
            pictures: file.pictures.clone(),
            sha256: Some(file.sha256.clone().into()),
            fits: Some(fits(file.fit)),
            run: Run::Hub {
                repo: facts.repo.clone().into(),
                file: file.file.clone().into(),
            },
            ..Variant::default()
        });
        let files: Vec<Variant> = files.collect();
        if files.is_empty() {
            let id = item.id.clone();
            let why = tr!("There is no file here that llama.cpp can run").to_owned();
            self.failed.insert(id, why);
        } else {
            item.variants = files;
        }
    }

    // What the runtime says

    /// Takes what a job reported. Says what there is to say about it.
    pub fn hear(&mut self, report: &Report) -> Option<String> {
        match report {
            Report::Added(added) => self.see_added(added),
            Report::Engine(engine) => self.see_engine(engine),
            Report::SearchKeys(services) => {
                for service in SearchService::ALL.iter().filter(|one| one.host().is_some()) {
                    let saved = services.iter().any(|one| one == service.id());
                    self.answer(WEB_SEARCH.capability_id, service.id(), saved);
                }
                self.keys_read = true;
            }
            Report::Coming {
                item,
                step,
                done,
                total,
            } => {
                if let Some(loading) = self.loading.get_mut(&**item) {
                    loading.step = *step;
                    loading.done = *done;
                    if *total > 0 {
                        loading.total = *total;
                    }
                }
            }
            Report::Found { text, models } => {
                let asked = self.hub.as_ref().is_some_and(|hub| hub.text == *text);
                if asked {
                    let found = Some(Ok(self.list(models)));
                    self.hub = Some(Hub {
                        text: text.clone(),
                        found,
                    });
                }
            }
            Report::Model(facts) => self.describe(facts),
            Report::Done(job) => return self.ended(job, None),
            Report::Failed { job, why } => return self.ended(job, Some(why)),
            _ => {}
        }
        None
    }

    fn ended(&mut self, job: &Job, why: Option<&String>) -> Option<String> {
        if let (Job::FindModels { text }, Some(why)) = (job, why) {
            let hub = self.hub.as_mut().filter(|hub| hub.text == *text);
            hub?.found = Some(Err(why.clone()));
            return None;
        }
        let id = match job {
            Job::GetEngine | Job::RemoveEngine => ENGINE.to_owned(),
            Job::PutItem { item, .. } => item.id.to_string(),
            Job::GetModel { item, .. }
            | Job::LeavePictures { item, .. }
            | Job::SaveItemKey { item, .. }
            | Job::RemoveItemKey { item }
            | Job::SetTools { item, .. }
            | Job::TurnOff { item }
            | Job::RemoveItem { item } => item.clone(),
            Job::DeleteModel { name } => {
                let of = |item: &&Item| item.variants.iter().any(|one| one.file() == Some(name));
                self.items.iter().find(of)?.id.to_string()
            }
            Job::LookAtModel { repo } => {
                let of = |item: &&Item| item.repo() == Some(repo);
                self.items.iter().find(of)?.id.to_string()
            }
            Job::SaveSearchKey { .. } | Job::RemoveSearchKey { .. } => {
                WEB_SEARCH.capability_id.to_owned()
            }
            _ => return None,
        };
        let can_stop = matches!(
            job,
            Job::GetEngine | Job::GetModel { .. } | Job::PutItem { .. } | Job::SaveItemKey { .. }
        );
        if let Some(left) = self.left.get_mut(&*id).filter(|_| can_stop) {
            *left -= 1;
            if *left == 0 {
                self.left.remove(&*id);
            }
            return None;
        }
        let loading = self.loading.remove(&*id);
        if let Some(why) = why {
            self.failed.insert(id.into(), why.clone());
            return None;
        }
        let said = loading?.said;
        let name = match self.find(&id) {
            Some(item) => item.title().into_owned(),
            // An own item that was removed is no longer in the list.
            None => id.rsplit('.').next().unwrap_or_default().to_owned(),
        };
        Some(match said {
            Then::Ready => tr!("{name} is ready", name),
            Then::On => tr!("{name} is on", name),
            Then::Key => tr!("{name} has the new key", name),
            Then::Added => tr!("{name} added", name),
            Then::New => tr!("{name} updated", name),
            Then::Text => tr!("{name} now reads text only", name),
            Then::Gone => tr!("{name} removed", name),
        })
    }

    /// Takes which modules are on. Returns what has to be asked because of it.
    pub fn see(&mut self, known: &Known) -> Vec<Order> {
        self.code_servers.clone_from(&known.code_servers);
        let Some(mut service) = known.search_service().filter(|_| known.harness().is_some()) else {
            return Vec::new();
        };
        // What this system does not offer is not in the list.
        self.items.retain(|item| {
            item.kind != Kind::Module || item.id == ENGINE || known.offers(&item.id)
        });
        let mut own = known.search_address().is_some_and(|at| !at.is_empty());
        if let Some((asked, address)) = self.asked_search.take() {
            if asked != service || (address && !own) {
                service = SearchService::from_id(&asked)
                    .unwrap_or(SearchService::Searxng)
                    .id();
                own |= address;
                self.asked_search = Some((asked, address));
            }
        }
        self.answer(WEB_SEARCH.capability_id, SearchService::Searxng.id(), own);
        let mut orders = Vec::new();
        let modules = self.items.iter();
        let modules: Vec<Item> = modules
            .filter(|item| item.kind == Kind::Module && item.id != ENGINE)
            .cloned()
            .collect();
        for item in modules {
            let mut on = known.is_on(&item.id);
            match self.asked.get(&item.id) {
                Some(asked) if *asked == on => {
                    self.asked.remove(&item.id);
                }
                Some(asked) => on = *asked,
                None => {}
            }
            if item.id == EXTENSIONS {
                // Also once it is really so: what was read before that is of no use.
                let is = known.is_on(&item.id);
                if self.is_on(&item.id) != on || self.read_with != is {
                    orders.push(Order::Job(Job::LoadAdded));
                }
                self.read_with = is;
            }
            if !on && self.have(&item.id).is_none() {
                continue;
            }
            let variant = item.variant(service).unwrap_or_else(|| item.best());
            let mut access = variant.access.clone();
            access.sort_by_key(|entry| entry.area);
            let have = self.have.entry(item.id.clone()).or_default();
            if on {
                // What is on was agreed to, here or elsewhere.
                have.agreed = access;
            } else if have.variant != variant.id {
                have.agreed.clear();
            }
            have.on = on;
            have.variant = variant.id.clone();
            have.ready = vec![variant.id.clone()];
        }
        orders
    }

    /// A change of a module was refused, so it is as the runtime says.
    pub fn forget(&mut self, order: &Order) {
        match order {
            Order::App(AppCommand::SetHarnessCapabilityEnabled { capability_id, .. }) => {
                self.asked.remove(&**capability_id);
            }
            Order::App(AppCommand::SetModuleSetting { module_id, .. })
                if module_id == WEB_SEARCH.id =>
            {
                self.asked_search = None;
            }
            _ => {}
        }
    }

    fn see_engine(&mut self, engine: &Engine) {
        self.running.clone_from(&engine.running);
        let files = engine.models.iter();
        self.files = files.map(|one| (one.name.clone(), one.pictures)).collect();
        if let Some(item) = self.find(ENGINE) {
            let variant = item.best().clone();
            let update = engine
                .version
                .as_ref()
                .is_some_and(|is| *is != variant.version);
            match &engine.version {
                Some(version) => {
                    let mut agreed = variant.access.clone();
                    agreed.sort_by_key(|entry| entry.area);
                    let have = Have {
                        variant: variant.id.clone(),
                        version: version.clone().into(),
                        on: true,
                        agreed,
                        ready: vec![variant.id.clone()],
                        update: update.then(|| variant.release()),
                        ..Have::default()
                    };
                    self.have.insert(ENGINE.into(), have);
                }
                None => {
                    self.have.remove(ENGINE);
                }
            }
        }
        // How each size runs on this computer, where that was worked out.
        for variant in self.items.iter_mut().flat_map(|item| &mut item.variants) {
            let fit = variant.file().and_then(|file| engine.fits.get(file));
            if let Some(fit) = fit {
                variant.fits = Some(fits(*fit));
            }
        }
        let is_known = |items: &[Item], name: &str| {
            let mut variants = items.iter().flat_map(|item| &item.variants);
            variants.any(|variant| variant.file() == Some(name))
        };
        // A file nobody describes is one of its own.
        self.items.retain(|item| {
            !item.id.starts_with("file.")
                || engine.models.iter().any(|one| item.id[5..] == one.name)
        });
        for model in &engine.models {
            if !is_known(&self.items, &model.name) {
                self.items
                    .push(own_file(&model.name, model.bytes, model.fit));
            }
        }
        for item in &self.items {
            if item.kind != Kind::Model {
                continue;
            }
            let here = |variant: &&Variant| {
                engine
                    .models
                    .iter()
                    .any(|one| variant.file() == Some(&one.name))
            };
            let ready: Vec<Text> = item
                .variants
                .iter()
                .filter(here)
                .map(|variant| variant.id.clone())
                .collect();
            let Some(last) = ready.last().cloned() else {
                self.have.remove(&item.id);
                continue;
            };
            let have = self.have.entry(item.id.clone()).or_default();
            // The one that has just arrived is the one that was wanted.
            let new = ready.iter().find(|one| !have.ready.contains(one));
            if let Some(new) = new.filter(|_| !have.ready.is_empty()) {
                have.variant = new.clone();
            } else if !ready.contains(&have.variant) {
                have.variant = last;
            }
            have.ready = ready;
        }
    }

    fn see_added(&mut self, added: &Added) {
        self.signs.clone_from(&added.signs);
        let theirs: Vec<String> = added
            .skills
            .iter()
            .map(|one| project_id(&one.name))
            .collect();
        let is_there = |id: &str| {
            added.items.iter().any(|state| state.item.id == id)
                || theirs.iter().any(|one| one == id)
        };
        let ours: Vec<Text> = self
            .items
            .iter()
            .filter(|item| matches!(item.kind, Kind::Server | Kind::Skill))
            .filter(|item| !is_there(&item.id))
            .map(|item| item.id.clone())
            .collect();
        for id in ours {
            self.have.remove(&id);
            self.answered.remove(&id);
            // One that is being added, or could not be, stays until it was seen.
            let coming = |one: &Loading| one.step != Step::Removing;
            let waits = self.loading.get(&id).is_some_and(coming) || self.failed.contains_key(&id);
            self.items
                .retain(|item| item.id != id || !item.own || waits);
        }
        for state in &added.items {
            self.see_one(state);
        }
        for skill in &added.skills {
            let id = project_id(&skill.name);
            if self.find(&id).is_none() {
                let mut item = own_skill(&skill.name, "project.skill");
                item.publisher = said!("In this project").into();
                item.line = skill.about.clone().into();
                self.items.push(item);
            }
            let have = self.have.entry(id.into()).or_default();
            *have = Have {
                variant: "own".into(),
                ready: vec!["own".into()],
                of_project: true,
                ..Have::default()
            };
        }
    }

    fn see_one(&mut self, state: &AddedState) {
        let added = &state.item;
        let agreed: Vec<Entry> = added.agreed.iter().filter_map(entry_of).collect();
        if self.find(&added.id).is_none() {
            self.items.push(item_of(state, &agreed));
        }
        let Some(item) = self.find(&added.id) else {
            return;
        };
        let variant = item.variant(&added.variant).unwrap_or_else(|| item.best());
        let old = !variant.version.is_empty() && variant.version != added.version;
        let have = Have {
            variant: variant.id.clone(),
            version: added.version.clone().into(),
            on: state.on,
            agreed,
            ready: vec![variant.id.clone()],
            update: old.then(|| variant.release()),
            problem: state.problem,
            tools: added.tools.clone(),
            of_project: added.kind == AddedKind::Skill && added.files.is_empty(),
        };
        let (id, variant) = (item.id.clone(), variant.id.clone());
        self.answer(&id, &variant, state.has_key);
        self.have.insert(id, have);
    }
}

/// What comes with Argentum is not downloaded.
fn first_step(variant: &Variant) -> Step {
    match variant.run {
        Run::Packed(_) => Step::Adding,
        _ => Step::Downloading,
    }
}

fn put(item: &Item, variant: &Variant, have: Option<&Have>, on: bool) -> Order {
    Order::Job(Job::PutItem {
        item: Box::new(item.clone()),
        variant: variant.id.to_string(),
        key: None,
        left_out: have.map(left_out).unwrap_or_default(),
        on,
    })
}

/// The tools of a server the agent does not see.
fn left_out(have: &Have) -> Vec<String> {
    let off = have.tools.iter().filter(|tool| !tool.on);
    off.map(|tool| tool.name.clone()).collect()
}

const fn fits(fit: Fit) -> Fits {
    match fit {
        Fit::Graphics => Fits::Graphics,
        Fit::Shared => Fits::Split,
        Fit::Processor => Fits::Processor,
        Fit::TooLarge => Fits::TooLarge,
    }
}

/// The access that was agreed to, as it is kept.
pub fn agreed_to(access: &[Entry]) -> Vec<AgreedAccess> {
    let entries = access.iter().map(|entry| AgreedAccess {
        area: entry.area.kept().to_owned(),
        what: entry.what.to_string(),
        asks: entry.asks,
    });
    entries.collect()
}

pub(super) fn entry_of(agreed: &AgreedAccess) -> Option<Entry> {
    let area = Area::ALL.into_iter();
    let area = area.into_iter().find(|area| area.kept() == agreed.area)?;
    Some(Entry {
        area,
        what: agreed.what.clone().into(),
        asks: agreed.asks,
    })
}

fn project_id(folder: &str) -> String {
    format!("project.skill.{}", folder.to_lowercase())
}

/// An item that was added before and that no list describes.
fn item_of(state: &AddedState, agreed: &[Entry]) -> Item {
    let added = &state.item;
    let mut item = match added.kind {
        AddedKind::Server => {
            let key = Some(&*added.key_name).filter(|name| !name.is_empty());
            own_server(&added.name, &added.source, key)
                .unwrap_or_else(|_| own(Kind::Server, &added.name, "own.server"))
        }
        AddedKind::Skill => {
            let mut item = own_skill(&added.name, "own.skill");
            if added.files.is_empty() {
                item.publisher = said!("In this project").into();
            }
            item
        }
    };
    item.id = added.id.clone().into();
    item.line = added.source.clone().into();
    if item.variants[0].access.is_empty() {
        item.variants[0].access = agreed.to_vec();
    }
    item
}

fn own(kind: Kind, name: &str, of: &str) -> Item {
    Item {
        id: format!("{of}.{}", name.to_lowercase()).into(),
        kind,
        name: name.to_owned().into(),
        line: "".into(),
        about: "".into(),
        mark: mark(name),
        publisher: said!("Added by you").into(),
        license: "".into(),
        source: None,
        words: "".into(),
        choice: "".into(),
        variants: vec![Variant {
            id: "own".into(),
            ..Variant::default()
        }],
        parent: Some(EXTENSIONS.into()),
        suits: None,
        preset: None,
        own: true,
        found: false,
        pictures: None,
    }
}

/// Two letters for what has no icon.
fn mark(name: &str) -> Text {
    let mut letters = name.chars().filter(|letter| letter.is_alphanumeric());
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    let mark: String = first.chain(letters.next()).collect();
    mark.into()
}

fn own_skill(name: &str, of: &str) -> Item {
    let mut item = own(Kind::Skill, name, of);
    item.variants[0].access = vec![Entry {
        area: Area::Files,
        what: said!("Reads its own folder").into(),
        asks: false,
    }];
    item
}

fn own_server(name: &str, at: &str, key: Option<&str>) -> Result<Item, Refused> {
    let mut item = own(Kind::Server, name, "own.server");
    item.line = at.to_owned().into();
    let reaches = |area, what: Text, asks| Entry { area, what, asks };
    let scheme = at.split_once("://").map(|(scheme, _)| scheme);
    let is_address = scheme.is_some_and(|scheme| scheme.chars().all(|c| c.is_ascii_alphabetic()));
    let (first, run) = if is_address {
        let host = host(at).ok_or(Refused::Address)?;
        let run = Run::Remote(at.to_owned().into());
        (reaches(Area::Sites, host.into(), false), run)
    } else if at.is_empty() || at.chars().any(char::is_control) {
        return Err(Refused::Address);
    } else {
        let run = Run::Program(at.to_owned().into());
        (reaches(Area::Programs, at.to_owned().into(), false), run)
    };
    let variant = &mut item.variants[0];
    variant.run = run;
    variant.access = vec![first];
    if let Some(name) = key {
        // A program is told its key by name, so the name has to be one.
        let named = !name.is_empty()
            && name.starts_with(|c: char| c.is_ascii_uppercase())
            && name
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !is_address && !named {
            return Err(Refused::Key);
        }
        let shown = if is_address {
            Text::Borrowed(said!("Key"))
        } else {
            Text::Owned(name.to_owned())
        };
        variant
            .access
            .push(reaches(Area::Keys, shown.clone(), false));
        variant.need = Some(Need {
            name: shown,
            example: said!("Paste it here").into(),
            secret: true,
            variable: if is_address { "" } else { name }.to_owned().into(),
        });
    }
    let tools = reaches(Area::Tools, said!("Every tool it offers").into(), true);
    variant.access.push(tools);
    Ok(item)
}

/// A model file nobody describes.
fn own_file(file: &str, bytes: u64, fit: Fit) -> Item {
    let name = file.strip_suffix(".gguf").unwrap_or(file);
    let mut item = own(Kind::Model, name, "file");
    item.id = format!("file.{file}").into();
    item.publisher = said!("On this computer").into();
    item.parent = Some(ENGINE.into());
    let variant = &mut item.variants[0];
    variant.bytes = Some(bytes);
    variant.fits = Some(fits(fit));
    variant.run = Run::Hub {
        repo: "".into(),
        file: file.to_owned().into(),
    };
    item
}

/// A model as a search there lists it. Its files are read when it is opened.
fn from_hub(model: &FoundModel) -> Item {
    let (owner, name) = model.repo.split_once('/').unwrap_or(("", &model.repo));
    let short = name
        .strip_suffix("-GGUF")
        .or_else(|| name.strip_suffix("-gguf"))
        .unwrap_or(name);
    let mut item = own(Kind::Model, short, "hub");
    item.id = format!("hub.{}", model.repo).into();
    item.line = if model.gated {
        tr!("{owner}, asks for a token", owner).into()
    } else {
        owner.to_owned().into()
    };
    item.publisher = tr!("{owner} on Hugging Face", owner).into();
    item.license = model.license.clone().into();
    item.source = Some(format!("https://huggingface.co/{}", model.repo).into());
    item.choice = said!("Size").into();
    item.parent = Some(ENGINE.into());
    item.own = false;
    item.found = true;
    item.pictures = model.pictures;
    let variant = &mut item.variants[0];
    variant.id = "".into();
    variant.run = Run::Hub {
        repo: model.repo.clone().into(),
        file: "".into(),
    };
    item
}
