// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What can be added to Argentum, what of it is here, and the rules between the two.
//!
//! Getting something never turns it on. Turning something on needs the access that
//! was read, word for word. The list describes and grants nothing: the persisted
//! policy decides, and the runtime checks each change again.

mod catalog;

use std::{borrow::Cow, collections::BTreeMap};

use argentum_domain::UiColor;

pub use crate::settings::By;
use crate::words::{rank, terms};

pub use catalog::{catalog, CHECKED, ENGINE, EXTENSIONS};

pub type Text = Cow<'static, str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Module,
    Server,
    Skill,
    Model,
    Theme,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Module,
        Self::Server,
        Self::Skill,
        Self::Model,
        Self::Theme,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Module => "Modules",
            Self::Server => "MCP servers",
            Self::Skill => "Skills",
            Self::Model => "Models",
            Self::Theme => "Themes",
        }
    }

    /// What one of them is called.
    pub const fn one(self) -> &'static str {
        match self {
            Self::Module => "Module",
            Self::Server => "MCP server",
            Self::Skill => "Skill",
            Self::Model => "Model",
            Self::Theme => "Theme",
        }
    }

    /// Models and themes are chosen where they are used. The others run or do not.
    pub fn has_switch(self) -> bool {
        matches!(self, Self::Module | Self::Server | Self::Skill)
    }
}

/// What an entry of the access is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Area {
    Sites,
    Files,
    Programs,
    Device,
    Sends,
    Keys,
    Tools,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sites => "Websites",
            Self::Files => "Files",
            Self::Programs => "Programs",
            Self::Device => "This computer",
            Self::Sends => "Sends",
            Self::Keys => "Keys",
            Self::Tools => "Tools",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub area: Area,
    pub what: Text,
    /// Each use waits for a yes, unless the owner's mode says otherwise.
    pub asks: bool,
}

/// What changes between the access that was agreed to and another one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Compared {
    pub new: Vec<Entry>,
    pub same: Vec<Entry>,
    pub gone: Vec<Entry>,
}

/// Something that asked and no longer does counts as new.
pub fn compare(agreed: &[Entry], next: &[Entry]) -> Compared {
    let covers = |one: &Entry, by: &[Entry]| {
        by.iter().any(|other| {
            other.area == one.area && other.what == one.what && (one.asks || !other.asks)
        })
    };
    let (same, new) = next.iter().cloned().partition(|one| covers(one, agreed));
    let named = |one: &Entry| {
        next.iter()
            .any(|other| other.area == one.area && other.what == one.what)
    };
    let gone = agreed.iter().filter(|one| !named(one)).cloned().collect();
    Compared { new, same, gone }
}

/// What has to be typed before it can work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub name: Text,
    pub example: Text,
    /// Never shown again after it was typed.
    pub secret: bool,
}

impl Need {
    /// Whether what was typed can be what is asked for.
    pub fn accepts(&self, text: &str) -> bool {
        let text = text.trim();
        let plain = !text.is_empty() && !text.contains(|c: char| c.is_control() || c == ' ');
        plain
            && match self.example.split_once("://") {
                Some(("https", _)) => host(text).is_some(),
                Some((scheme, _)) => text
                    .strip_prefix(scheme)
                    .and_then(|rest| rest.strip_prefix("://"))
                    .is_some_and(|rest| !rest.is_empty()),
                None => true,
            }
    }
}

/// How a model runs with the memory of this computer. The runtime works it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fits {
    Graphics,
    Split,
    Processor,
    TooLarge,
}

impl Fits {
    pub fn label(self) -> &'static str {
        match self {
            Self::Graphics => "Fits in graphics memory",
            Self::Split => "Partly in main memory, slower",
            Self::Processor => "On the processor, slow",
            Self::TooLarge => "Too large for this computer",
        }
    }
}

/// One way to have an item: another service, another place to run, another size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variant {
    pub id: Text,
    pub name: Text,
    pub version: Text,
    /// Size of the download. Nothing where there is none.
    pub bytes: Option<u64>,
    pub sha256: Option<Text>,
    pub cost: Option<Text>,
    /// What has to be there first, such as Node.js.
    pub requires: Option<Text>,
    pub need: Option<Need>,
    pub access: Vec<Entry>,
    pub fits: Option<Fits>,
    /// Not made with the service, so it may stop working.
    pub unofficial: bool,
}

/// What a project shows about itself, found in its own files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    GitHub,
    Browser,
    Postgres,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: Text,
    pub kind: Kind,
    pub name: Text,
    /// What it does, in a few words.
    pub line: Text,
    /// The same in a sentence or two, on its own page.
    pub about: Text,
    /// The name of an icon, or two letters for what has none.
    pub mark: Text,
    pub publisher: Text,
    pub license: Text,
    pub source: Option<Text>,
    /// Other words it is found by.
    pub words: Text,
    /// What the variants are a choice of.
    pub choice: Text,
    pub variants: Vec<Variant>,
    /// The module that has to be on for this to work.
    pub parent: Option<Text>,
    pub suits: Option<(Sign, Text)>,
    /// Background, text and accent of a theme.
    pub colors: Option<[UiColor; 3]>,
    /// Added by the owner, so nobody else describes it.
    pub own: bool,
    /// Found on another site and not in the list of the program.
    pub found: bool,
}

impl Item {
    pub fn variant(&self, id: &str) -> Option<&Variant> {
        self.variants.iter().find(|variant| variant.id == id)
    }

    /// The largest that fits in graphics memory, or else the largest that runs. For
    /// everything but models the first one.
    pub fn best(&self) -> &Variant {
        let largest = |wanted: &[Fits]| {
            self.variants
                .iter()
                .filter(|one| one.fits.is_some_and(|fits| wanted.contains(&fits)))
                .max_by_key(|one| one.bytes)
        };
        largest(&[Fits::Graphics])
            .or_else(|| largest(&[Fits::Split, Fits::Processor]))
            .unwrap_or(&self.variants[0])
    }

    /// Whether it is part of Argentum and has nothing to download.
    pub fn comes_along(&self) -> bool {
        self.kind == Kind::Module && self.variants.iter().all(|one| one.bytes.is_none())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Text,
    pub bytes: Option<u64>,
    pub access: Vec<Entry>,
}

/// An item that is here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Have {
    pub variant: Text,
    pub version: Text,
    pub on: bool,
    /// The access that was read when it was last turned on.
    pub agreed: Vec<Entry>,
    /// The variants whose key or address is saved.
    pub answered: Vec<Text>,
    /// The variants that are downloaded.
    pub ready: Vec<Text>,
    pub update: Option<Release>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loading {
    pub variant: Text,
    pub done: u64,
    pub total: u64,
    /// Set where this replaces an older version.
    pub release: Option<Release>,
}

impl Loading {
    pub fn part(&self) -> f32 {
        self.done as f32 / self.total.max(1) as f32
    }
}

/// Everything there is to read before a yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Review {
    pub item: Text,
    pub variant: Text,
    /// What the yes agrees to, whole.
    pub access: Vec<Entry>,
    /// Against what was agreed before. All of it is new the first time.
    pub compared: Compared,
    /// What still has to be typed.
    pub need: Option<Need>,
    /// The module that is turned on with it.
    pub parent: Option<Text>,
    /// The new version, where this is an update.
    pub update: Option<Text>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Unknown,
    /// Only the owner adds, turns on, updates or removes.
    Owner,
    /// It was not downloaded yet.
    NotHere,
    /// A key or an address is missing.
    Missing,
    /// What was read is not what it can reach.
    Access,
    /// The address or program cannot be used.
    Address,
    /// There is one of that name.
    Name,
}

/// The items, and what of them is here.
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    items: Vec<Item>,
    have: BTreeMap<Text, Have>,
    loading: BTreeMap<Text, Loading>,
    /// What the last removal or module took.
    taken: Option<Taken>,
}

/// What one change took, so that only this comes back.
#[derive(Clone, Debug)]
struct Taken {
    /// It was removed from this place in the list.
    gone: Option<(usize, Item, Have)>,
    /// These were turned off.
    off: Vec<Text>,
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

    pub fn is_on(&self, id: &str) -> bool {
        self.have(id).is_some_and(|have| have.on)
    }

    /// Everything of a kind that is here or on its way, by name.
    pub fn here(&self, kind: Kind) -> Vec<&Item> {
        let mut here: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| item.kind == kind)
            .filter(|item| self.have(&item.id).is_some() || self.loading(&item.id).is_some())
            .collect();
        here.sort_by_key(|item| item.name.to_lowercase());
        here
    }

    /// The modules that are on.
    pub fn modules(&self) -> impl Iterator<Item = &str> {
        self.items
            .iter()
            .filter(|item| item.kind == Kind::Module && self.is_on(&item.id))
            .map(|item| item.id.as_ref())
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
    pub fn suggested(&self, signs: &[Sign]) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|item| self.have(&item.id).is_none() && !item.found)
            .filter(|item| {
                item.suits
                    .as_ref()
                    .is_some_and(|one| signs.contains(&one.0))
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
                    item.line,
                    item.publisher,
                    item.words,
                    item.kind.label(),
                    variants.join(" ")
                );
                rank(&terms, &item.name, &around).map(|rank| (rank, item))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, item)| item).collect()
    }

    // Changes

    fn known(&self, id: &str, by: By) -> Result<&Item, Refused> {
        if by == By::Agent {
            return Err(Refused::Owner);
        }
        self.find(id).ok_or(Refused::Unknown)
    }

    /// Gets an item. It is off when it arrives.
    pub fn get(&mut self, id: &str, variant: &str, by: By) -> Result<(), Refused> {
        let item = self.known(id, by)?;
        let variant = item.variant(variant).ok_or(Refused::Unknown)?.clone();
        let id = item.id.clone();
        self.touched(&id);
        if let Some(total) = variant.bytes {
            let started = Loading {
                variant: variant.id,
                done: 0,
                total,
                release: None,
            };
            self.loading.insert(id, started);
        } else {
            self.put(id, &variant);
        }
        Ok(())
    }

    /// Something is here. Where another variant runs, that one goes on until the owner
    /// turns this one on.
    fn put(&mut self, id: Text, variant: &Variant) {
        let runs = self.find(&id).is_some_and(|item| item.kind.has_switch());
        match self.have.get_mut(&id) {
            Some(have) if runs => {
                if !have.ready.contains(&variant.id) {
                    have.ready.push(variant.id.clone());
                }
            }
            _ => {
                self.have.insert(
                    id,
                    Have {
                        variant: variant.id.clone(),
                        version: variant.version.clone(),
                        on: false,
                        agreed: Vec::new(),
                        answered: Vec::new(),
                        ready: vec![variant.id.clone()],
                        update: None,
                    },
                );
            }
        }
    }

    /// More of a download is here. True when it was the last part, checked.
    pub fn arrived(&mut self, id: &str, bytes: u64) -> bool {
        let Some(loading) = self.loading.get_mut(id) else {
            return false;
        };
        loading.done = loading.total.min(loading.done + bytes);
        if loading.done < loading.total {
            return false;
        }
        let (variant, release) = (loading.variant.clone(), loading.release.take());
        self.loading.remove(id);
        if let Some(release) = release {
            self.replace(id, release);
            return true;
        }
        let found = self.find(id).and_then(|item| {
            let variant = item.variant(&variant)?.clone();
            Some((item.id.clone(), variant))
        });
        if let Some((id, variant)) = found {
            self.put(id, &variant);
        }
        true
    }

    pub fn cancel(&mut self, id: &str) {
        self.loading.remove(id);
    }

    /// What there is to read before an item is turned on with this variant.
    pub fn review(&self, id: &str, variant: &str) -> Option<Review> {
        let item = self.find(id)?;
        let variant = item.variant(variant)?;
        let have = self.have(id).filter(|have| have.variant == variant.id);
        let parent = item.parent.as_deref().filter(|parent| !self.is_on(parent));
        let parent = parent.and_then(|parent| self.find(parent));
        let mut access = variant.access.clone();
        // What a module reaches only through this item is already said.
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

    pub fn is_ready(&self, id: &str, variant: &str) -> bool {
        self.have(id)
            .is_some_and(|have| have.ready.iter().any(|one| one == variant))
    }

    pub fn is_answered(&self, id: &str, variant: &str) -> bool {
        self.have(id)
            .is_some_and(|have| have.answered.iter().any(|one| one == variant))
    }

    /// Whether a switch can turn it on at once: nothing is missing, and it reaches
    /// nothing that was not agreed to before.
    pub fn is_agreed(&self, id: &str) -> bool {
        self.have(id)
            .and_then(|have| self.review(id, &have.variant))
            .is_some_and(|review| {
                review.need.is_none()
                    && review.parent.is_none()
                    && review.compared.new.is_empty()
                    && self.have(id).is_some_and(|have| !have.agreed.is_empty())
            })
    }

    /// Turns an item on after its access was read. `answered` says that what it needs
    /// was typed and saved.
    pub fn turn_on(&mut self, review: &Review, answered: bool, by: By) -> Result<(), Refused> {
        let item = self.known(&review.item, by)?;
        let variant = item.variant(&review.variant).ok_or(Refused::Unknown)?;
        if !item.kind.has_switch() {
            return Err(Refused::Unknown);
        }
        let now = self
            .review(&review.item, &review.variant)
            .ok_or(Refused::Unknown)?;
        if now.access != review.access || now.parent != review.parent {
            return Err(Refused::Access);
        }
        if now.need.is_some() && !answered {
            return Err(Refused::Missing);
        }
        if variant.bytes.is_some() && !self.is_ready(&review.item, &variant.id) {
            return Err(Refused::NotHere);
        }
        let (id, parent, variant) = (item.id.clone(), item.parent.clone(), variant.clone());
        self.touched(&id);
        if let Some(parent) = parent.filter(|parent| !self.is_on(parent)) {
            let first = self.find(&parent).map(|parent| parent.best().clone());
            let first = first.ok_or(Refused::Unknown)?;
            self.touched(&parent);
            if self.have(&parent).is_none() {
                self.put(parent.clone(), &first);
            }
            if let Some(have) = self.have.get_mut(&parent) {
                have.on = true;
                have.agreed = first.access;
            }
        }
        self.put(id.clone(), &variant);
        if let Some(have) = self.have.get_mut(&id) {
            if have.variant != variant.id {
                have.variant = variant.id.clone();
                have.version = variant.version;
                have.update = None;
            }
            have.on = true;
            have.agreed = now.access;
            if variant.need.is_some() && !have.answered.contains(&variant.id) {
                have.answered.push(variant.id);
            }
        }
        Ok(())
    }

    /// Notes that a key was saved, or removed. Without it the item cannot run.
    pub fn answer(&mut self, id: &str, variant: &str, saved: bool) {
        self.touched(id);
        if let Some(have) = self.have.get_mut(id) {
            have.answered.retain(|one| one != variant);
            if saved {
                have.answered.push(variant.to_owned().into());
            } else if have.variant == variant {
                have.on = false;
            }
        }
    }

    /// Turns an item off, and with a module everything that works through it. Returns
    /// how many others went off with it, which can be taken back.
    pub fn turn_off(&mut self, id: &str) -> usize {
        self.touched(id);
        let off: Vec<Text> = self
            .items
            .iter()
            .filter(|item| item.id == id || item.parent.as_deref() == Some(id))
            .filter(|item| self.is_on(&item.id))
            .map(|item| item.id.clone())
            .collect();
        for id in &off {
            if let Some(have) = self.have.get_mut(id) {
                have.on = false;
            }
        }
        let others = off.iter().filter(|one| *one != id).count();
        if others > 0 {
            self.taken = Some(Taken { gone: None, off });
        }
        others
    }

    /// The owner changed this one since, so what was taken stays as it is now.
    fn touched(&mut self, id: &str) {
        let about = |one: &str| {
            one == id || self.find(one).and_then(|item| item.parent.as_deref()) == Some(id)
        };
        let changed = self.taken.as_ref().is_some_and(|taken| {
            taken.off.iter().any(|one| about(one))
                || taken
                    .gone
                    .as_ref()
                    .is_some_and(|(_, item, _)| item.id == id || item.parent.as_deref() == Some(id))
        });
        if changed {
            self.taken = None;
        }
    }

    // Updates

    /// A newer version was found.
    pub fn offer(&mut self, id: &str, release: Release) {
        if let Some(have) = self.have.get_mut(id) {
            have.update = Some(release);
        }
    }

    pub fn updates(&self) -> Vec<&Item> {
        self.items
            .iter()
            .filter(|item| {
                self.have(&item.id)
                    .is_some_and(|have| have.update.is_some())
            })
            .collect()
    }

    /// What an update changes in what an item can reach.
    pub fn update_review(&self, id: &str) -> Option<Review> {
        let have = self.have(id)?;
        let update = have.update.as_ref()?;
        let old = self.find(id)?.variant(&have.variant)?;
        let mut access = update.access.clone();
        access.sort_by_key(|entry| entry.area);
        // One that was never on is compared with what its page says.
        let before = if have.agreed.is_empty() {
            &old.access
        } else {
            &have.agreed
        };
        Some(Review {
            item: self.find(id)?.id.clone(),
            variant: have.variant.clone(),
            compared: compare(before, &access),
            access,
            need: None,
            parent: None,
            update: Some(update.version.clone()),
        })
    }

    /// Whether an update can be put in without a question.
    pub fn is_plain_update(&self, id: &str) -> bool {
        self.update_review(id)
            .is_some_and(|review| review.compared.new.is_empty())
    }

    /// Gets an update. One that reaches more needs its review read first. The old
    /// version keeps working until the new one is here.
    pub fn update(&mut self, id: &str, read: Option<&Review>, by: By) -> Result<(), Refused> {
        let id = self.known(id, by)?.id.clone();
        let now = self.update_review(&id).ok_or(Refused::Unknown)?;
        if !now.compared.new.is_empty() && read != Some(&now) {
            return Err(Refused::Access);
        }
        let have = self.have(&id).ok_or(Refused::Unknown)?;
        let release = have.update.clone().ok_or(Refused::Unknown)?;
        if let Some(total) = release.bytes {
            let started = Loading {
                variant: have.variant.clone(),
                done: 0,
                total,
                release: Some(release),
            };
            self.loading.insert(id, started);
        } else {
            self.replace(&id, release);
        }
        Ok(())
    }

    /// The new version is here. What it reaches was read before it was fetched.
    fn replace(&mut self, id: &str, release: Release) {
        self.touched(id);
        let Some(have) = self.have.get_mut(id) else {
            return;
        };
        // One that was found meanwhile waits for its own yes.
        if have.update.as_ref() == Some(&release) {
            have.update = None;
        }
        have.version = release.version.clone();
        let mut access = release.access.clone();
        access.sort_by_key(|entry| entry.area);
        if !have.agreed.is_empty() {
            have.agreed = access;
        }
        let variant = have.variant.clone();
        let item = self.items.iter_mut().find(|item| item.id == id);
        if let Some(variant) =
            item.and_then(|item| item.variants.iter_mut().find(|one| one.id == variant))
        {
            variant.version = release.version;
            variant.bytes = release.bytes;
            variant.access = release.access;
        }
    }

    /// Removes an item with its key. An item of the owner's own is gone with it.
    pub fn remove(&mut self, id: &str, by: By) -> Result<(), Refused> {
        let item = self.known(id, by)?;
        let (item, own) = (item.clone(), item.own);
        let at = self.items.iter().position(|one| one.id == id);
        let have = self.have.get(id).cloned();
        self.turn_off(id);
        let off = self.taken.take().map_or(Vec::new(), |taken| taken.off);
        self.taken = at.zip(have).map(|(at, have)| Taken {
            gone: Some((at, item, have)),
            off,
        });
        self.have.remove(id);
        self.loading.remove(id);
        if own {
            self.items.retain(|item| item.id != id);
        }
        Ok(())
    }

    /// Whether there is something to put back.
    pub fn can_take_back(&self) -> bool {
        self.taken.is_some()
    }

    /// Puts back what the last removal or module took, and nothing else. Files are kept
    /// until then.
    pub fn take_back(&mut self) {
        let Some(taken) = self.taken.take() else {
            return;
        };
        if let Some((at, item, have)) = taken.gone {
            let id = item.id.clone();
            if self.find(&id).is_none() {
                self.items.insert(at.min(self.items.len()), item);
            }
            self.have.insert(id, have);
        }
        for id in taken.off {
            if let Some(have) = self.have.get_mut(&id) {
                have.on = true;
            }
        }
    }

    /// Adds what another site listed, so it has a page and can be got.
    pub fn list(&mut self, items: Vec<Item>) {
        for item in items {
            if self.find(&item.id).is_none() {
                self.items.push(item);
            }
        }
    }

    // The owner's own

    fn add(&mut self, item: Item, by: By) -> Result<Text, Refused> {
        if by == By::Agent {
            return Err(Refused::Owner);
        }
        let taken = |one: &Item| one.id == item.id || one.name == item.name;
        if item.name.is_empty() || self.items.iter().any(taken) {
            return Err(Refused::Name);
        }
        let id = item.id.clone();
        self.items.push(item);
        self.get(&id, "own", by)?;
        Ok(id)
    }

    /// Adds an MCP server at an address, or one that is a program with arguments.
    pub fn add_server(&mut self, name: &str, at: &str, by: By) -> Result<Text, Refused> {
        let (name, at) = (name.trim(), at.trim());
        let reaches = |area, what: &str, asks| Entry {
            area,
            what: Text::Owned(what.to_owned()),
            asks,
        };
        let first = if at.contains("://") {
            reaches(Area::Sites, &host(at).ok_or(Refused::Address)?, false)
        } else if at.is_empty() || at.chars().any(char::is_control) {
            return Err(Refused::Address);
        } else {
            reaches(Area::Programs, at, false)
        };
        let item = own(Kind::Server, name, "server", at);
        let access = vec![first, reaches(Area::Tools, "Every tool it offers", true)];
        self.add(with_access(item, access), by)
    }

    /// Adds a skill from a folder. It is called what the folder is called.
    pub fn add_skill(&mut self, folder: &str, by: By) -> Result<Text, Refused> {
        let folder = folder.trim().trim_end_matches(['\\', '/']);
        let name = folder.rsplit(['\\', '/']).next().unwrap_or_default();
        if !folder.contains(['\\', '/']) || folder.chars().any(char::is_control) {
            return Err(Refused::Address);
        }
        let access = vec![Entry {
            area: Area::Files,
            what: format!("Reads {folder}").into(),
            asks: false,
        }];
        let item = own(Kind::Skill, name, "skill", folder);
        self.add(with_access(item, access), by)
    }
}

fn own(kind: Kind, name: &str, of: &str, source: &str) -> Item {
    let mut letters = name.chars().filter(|letter| letter.is_alphanumeric());
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    let mark: String = first.chain(letters.next()).collect();
    Item {
        id: format!("own.{of}.{}", name.to_lowercase()).into(),
        kind,
        name: name.to_owned().into(),
        line: source.to_owned().into(),
        about: "".into(),
        mark: mark.into(),
        publisher: "Added by you".into(),
        license: "".into(),
        source: None,
        words: "".into(),
        choice: "".into(),
        variants: vec![Variant {
            id: "own".into(),
            ..Variant::default()
        }],
        parent: Some(catalog::EXTENSIONS.into()),
        suits: None,
        colors: None,
        own: true,
        found: false,
    }
}

fn with_access(mut item: Item, access: Vec<Entry>) -> Item {
    item.variants[0].access = access;
    item
}

/// The host of an address that can be used: https, or this computer. No name and
/// password in it.
fn host(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?.to_lowercase();
    let name = host.rsplit_once(':').map_or(host.as_str(), |(name, port)| {
        if port.chars().all(|digit| digit.is_ascii_digit()) {
            name
        } else {
            host.as_str()
        }
    });
    let here = matches!(name, "localhost" | "127.0.0.1" | "[::1]");
    let known = name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '[' | ']' | ':'));
    (!name.is_empty() && known && (scheme == "https" || scheme == "http" && here)).then_some(host)
}

/// A size as people read it.
pub fn size(bytes: u64) -> String {
    let (value, unit) = match bytes {
        0..1_000_000 => (bytes as f64 / 1e3, "KB"),
        1_000_000..1_000_000_000 => (bytes as f64 / 1e6, "MB"),
        _ => (bytes as f64 / 1e9, "GB"),
    };
    if value < 100. && unit != "KB" {
        format!("{value:.1} {unit}")
    } else {
        format!("{value:.0} {unit}")
    }
}

#[cfg(test)]
mod tests;
