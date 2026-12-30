// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What can be added to Argentum, what of it is here, and the rules between the two.
//!
//! Getting something never turns it on. Turning something on needs the access that
//! was read, word for word. The list describes and grants nothing: the persisted
//! policy decides, and the runtime checks each change again.

mod catalog;
mod shelf;
mod stand;

use std::borrow::Cow;

pub use crate::settings::By;
use crate::{jobs::PicturePart, say};

pub use catalog::{
    catalog, offered, offered_on_phone, CHECKED, CONTROL, ENGINE, EXTENSIONS, PROGRAMS,
};
pub use shelf::{agreed_to, Have, Hub, Loading, Shelf};
pub use stand::{brief, Act, Fix, Stand};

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
            Self::Module => tr!("Modules"),
            Self::Server => tr!("MCP servers"),
            Self::Skill => tr!("Skills"),
            Self::Model => tr!("Models"),
            Self::Theme => tr!("Themes"),
        }
    }

    /// What one of them is called.
    pub fn one(self) -> &'static str {
        match self {
            Self::Module => tr!("Module"),
            Self::Server => tr!("MCP server"),
            Self::Skill => tr!("Skill"),
            Self::Model => tr!("Model"),
            Self::Theme => tr!("Theme"),
        }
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
    pub const ALL: [Self; 7] = [
        Self::Sites,
        Self::Files,
        Self::Programs,
        Self::Device,
        Self::Sends,
        Self::Keys,
        Self::Tools,
    ];

    /// The word that is kept with what was agreed to. It is the same in every language.
    pub const fn kept(self) -> &'static str {
        match self {
            Self::Sites => said!("Websites"),
            Self::Files => said!("Files"),
            Self::Programs => said!("Programs"),
            Self::Device => said!("This computer"),
            Self::Sends => said!("Sends"),
            Self::Keys => said!("Keys"),
            Self::Tools => said!("Tools"),
        }
    }

    pub fn label(self) -> &'static str {
        say::look(self.kept())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub area: Area,
    pub what: Text,
    /// Each use waits for a yes, unless the owner's mode says otherwise.
    pub asks: bool,
}

impl Entry {
    /// What it reaches, in the language of the window. The list keeps the English words,
    /// and those were agreed to.
    pub fn shown(&self) -> String {
        say::look(&self.what).to_owned()
    }

    /// The whole line, for someone who hears it.
    pub fn in_words(&self) -> String {
        let (area, what) = (self.area.label(), self.shown());
        if self.asks {
            tr!("{area}: {what}, asks first", area, what)
        } else {
            format!("{area}: {what}")
        }
    }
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
    /// The environment variable a program reads it from.
    pub variable: Text,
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
            Self::Graphics => tr!("Fits in graphics memory"),
            Self::Split => tr!("Partly in main memory, slower"),
            Self::Processor => tr!("On the processor, slow"),
            Self::TooLarge => tr!("Too large for this computer"),
        }
    }
}

/// Where an item comes from, and how it runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Run {
    /// It is part of Argentum.
    #[default]
    Built,
    /// llama.cpp, from its own releases.
    Engine,
    /// A model file on Hugging Face.
    Hub { repo: Text, file: Text },
    /// An MCP server at an address.
    Remote(Text),
    /// An MCP server that Node.js gets and runs. Nothing newer than the day is used.
    Node {
        package: Text,
        day: Text,
        args: Vec<Text>,
    },
    /// A program of this computer, with its arguments.
    Program(Text),
    /// Files below an address, each with its checksum.
    Files {
        base: Text,
        files: Vec<(Text, Text)>,
    },
    /// A folder of this computer.
    Folder(Text),
    /// Files that are part of Argentum, each with its text.
    Packed(Vec<(Text, Text)>),
}

/// One way to have an item: another service, another place to run, another size.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variant {
    pub id: Text,
    pub name: Text,
    pub version: Text,
    /// Size of the download. Nothing where there is none.
    pub bytes: Option<u64>,
    /// What a model needs besides, to read pictures. Nothing where it reads text only.
    pub pictures: Option<PicturePart>,
    pub sha256: Option<Text>,
    pub cost: Option<Text>,
    /// What has to be there first, such as Node.js.
    pub requires: Option<Text>,
    pub need: Option<Need>,
    pub access: Vec<Entry>,
    pub fits: Option<Fits>,
    pub run: Run,
}

impl Variant {
    /// The file of a model.
    pub fn file(&self) -> Option<&str> {
        match &self.run {
            Run::Hub { file, .. } if !file.is_empty() => Some(file),
            _ => None,
        }
    }

    /// What the list has of it now.
    pub fn release(&self) -> Release {
        Release {
            version: self.version.clone(),
            bytes: self.bytes,
            access: self.access.clone(),
        }
    }
}

/// What a project shows about itself, found in its own files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    GitHub,
    Browser,
    Microsoft,
    Cloudflare,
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
    /// The theme this is.
    pub preset: Option<&'static str>,
    /// Added by the owner, so nobody else describes it.
    pub own: bool,
    /// Found on another site and not in the list of the program.
    pub found: bool,
    /// Whether its page there says that it reads pictures.
    pub pictures: Option<bool>,
}

impl Item {
    /// Its name in the language of the window. Names of products have only one.
    pub fn title(&self) -> Text {
        match self.kind {
            // "Silver" is one theme in every language.
            Kind::Theme => self.name.clone(),
            _ => say::listed(&self.name),
        }
    }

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
        self.kind == Kind::Module && self.id != ENGINE
    }

    /// Whether it is on or off. Models, themes and what runs the models are here or not.
    pub fn has_switch(&self) -> bool {
        matches!(self.kind, Kind::Module | Kind::Server | Kind::Skill) && self.id != ENGINE
    }

    /// Where a model is on Hugging Face.
    pub fn repo(&self) -> Option<&str> {
        self.variants.iter().find_map(|variant| match &variant.run {
            Run::Hub { repo, .. } if !repo.is_empty() => Some(repo.as_ref()),
            _ => None,
        })
    }

    /// The place of a model whose files were not read yet.
    pub fn unread(&self) -> Option<&str> {
        let none = self.variants.iter().all(|variant| variant.file().is_none());
        self.repo().filter(|_| none)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Text,
    pub bytes: Option<u64>,
    pub access: Vec<Entry>,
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
    /// The name of a key is not one a program can read.
    Key,
    /// There is one of that name.
    Name,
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
        0..1_000_000 => (bytes as f64 / 1e3, tr!("KB")),
        1_000_000..1_000_000_000 => (bytes as f64 / 1e6, tr!("MB")),
        _ => (bytes as f64 / 1e9, tr!("GB")),
    };
    if value < 100. && bytes >= 1_000_000 {
        format!("{} {unit}", say::decimal(value, 1))
    } else {
        format!("{value:.0} {unit}")
    }
}

#[cfg(test)]
mod tests;
