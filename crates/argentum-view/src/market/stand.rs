// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How an item stands, in words, and the one thing its button does. Every screen shows
//! it the same way.

use argentum_domain::{added::AddedProblem, helpers::HELPERS_CAPABILITY};

use super::{size, Fits, Item, Kind, Loading, Need, Run, Shelf, Variant, ENGINE};
use crate::{
    desk::widgets::WIDGETS,
    hooks::HOOKS,
    jobs::Step,
    say::{inside, listed},
    settings::Place,
};

/// The one thing a button does with an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Use,
    Get,
    Chat,
    Start,
    Switch,
    TurnOn,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Self::Use => tr!("Use"),
            Self::Get => tr!("Get"),
            Self::Chat => tr!(in "start", "Chat"),
            Self::Start => tr!("Start"),
            Self::Switch => tr!("Switch"),
            Self::TurnOn => tr!("Turn on"),
        }
    }

    /// The same with what it is done to, for a button in a list.
    pub fn of(self, name: &str) -> String {
        match self {
            Self::Use => tr!("Use {name}", name),
            Self::Get => tr!("Get {name}", name),
            Self::TurnOn => tr!("Turn on {name}", name),
            _ => format!("{}: {name}", self.label()),
        }
    }
}

/// What stands at the end of an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stand {
    Does(Act),
    Says(&'static str),
    /// It is turned on and off here.
    Turns,
    /// Its page has more to say.
    Opens,
}

/// What helps where an item does not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    LookAgain,
    AddKey(Need),
    Review,
    Get,
}

impl Fix {
    pub fn label(&self) -> &'static str {
        match self {
            Self::LookAgain => tr!("Try again"),
            Self::AddKey(_) => tr!("Add it"),
            Self::Review => tr!("Review"),
            Self::Get => tr!("Get it again"),
        }
    }
}

impl Need {
    /// Why what was typed is not enough.
    pub fn missing(&self, text: &str) -> String {
        if text.is_empty() {
            tr!("Enter the {name}", name = inside(&self.name))
        } else {
            tr!("This is not a valid address").to_owned()
        }
    }
}

impl Loading {
    pub fn in_words(&self) -> String {
        match self.part() {
            Some(_) => tr!(
                "{done} of {total}",
                done = size(self.done),
                total = size(self.total)
            ),
            None => self.step.label().to_owned(),
        }
    }

    pub fn can_stop(&self) -> bool {
        self.step != Step::Removing
    }
}

impl Item {
    /// The page of the settings that belongs to it.
    pub fn settings(&self) -> Option<Place> {
        match &*self.id {
            "module.web-search" | "module.web-fetch" => Some(Place::Agent),
            "module.read-aloud" => Some(Place::Voice),
            "module.learn-corrections" => Some(Place::Corrections),
            WIDGETS => Some(Place::Widgets),
            HELPERS_CAPABILITY => Some(Place::Models),
            HOOKS => Some(Place::Hooks),
            ENGINE => Some(Place::LocalModels),
            _ => None,
        }
    }

    /// Who made it, and what it is.
    pub fn by_line(&self) -> String {
        if self.own {
            format!("{}, {}", self.kind.one(), inside(&self.publisher))
        } else {
            let publisher = match self.publisher.split_once(", packed by ") {
                Some((maker, packer)) => tr!("{maker}, packed by {packer}", maker, packer),
                None => listed(&self.publisher).into_owned(),
            };
            tr!("{kind} by {publisher}", kind = self.kind.one(), publisher)
        }
    }

    /// What there is to know before one of its variants is chosen.
    pub fn notes(&self, variant: &Variant) -> String {
        let mut notes = Vec::new();
        notes.extend(variant.cost.as_ref().map(|cost| listed(cost).into_owned()));
        if self.kind == Kind::Model && !self.found && self.best().id == variant.id {
            notes.push(tr!("Recommended").to_owned());
        }
        if self.kind != Kind::Model {
            notes.extend(variant.bytes.map(size));
        }
        notes.join(". ")
    }
}

impl Shelf {
    /// How an item stands in a list. `worn` is the theme that is in use.
    pub fn stands_in_list(&self, item: &Item, worn: &str) -> Stand {
        let have = self.have(&item.id);
        let best = self.chosen(item);
        match item.kind {
            Kind::Theme if worn == item.name.as_ref() => Stand::Says(tr!("In use")),
            Kind::Theme => Stand::Does(Act::Use),
            Kind::Model if have.is_some() => {
                let runs = best.file().is_some_and(|file| self.is_running(file));
                Stand::Says(if runs {
                    tr!("Running")
                } else {
                    tr!("Installed")
                })
            }
            // Its sizes are read when it is opened.
            Kind::Model if item.unread().is_some() => Stand::Opens,
            Kind::Model if best.fits == Some(Fits::TooLarge) => Stand::Says(tr!("Too large")),
            _ if item.id == ENGINE && have.is_some() => Stand::Says(tr!("Installed")),
            _ => match have {
                Some(have) if have.on => Stand::Says(tr!("On")),
                Some(_) if !item.comes_along() => Stand::Says(tr!("Off")),
                _ if best.bytes.is_some() => Stand::Does(Act::Get),
                _ => Stand::Does(Act::TurnOn),
            },
        }
    }

    /// The one thing the page of an item is for. Nothing while its files are read.
    pub fn stands_on_page(&self, item: &Item, variant: &Variant, worn: &str) -> Option<Stand> {
        let have = self.have(&item.id);
        let ready = self.is_ready(&item.id, &variant.id);
        let is_it = have.is_some_and(|have| have.variant == variant.id);
        let on = have.is_some_and(|have| have.on);
        let runs = || variant.file().is_some_and(|file| self.is_running(file));
        Some(match item.kind {
            Kind::Theme if worn == item.name.as_ref() => Stand::Says(tr!("In use")),
            Kind::Theme => Stand::Does(Act::Use),
            Kind::Model if ready && runs() => Stand::Does(Act::Chat),
            Kind::Model if ready => Stand::Does(Act::Start),
            Kind::Model if item.unread().is_some() => return None,
            Kind::Model if variant.fits == Some(Fits::TooLarge) => {
                Stand::Says(Fits::TooLarge.label())
            }
            Kind::Model => Stand::Does(Act::Get),
            _ if item.id == ENGINE && have.is_some() => Stand::Says(tr!("Installed")),
            _ if is_it && (on || !item.comes_along()) => Stand::Turns,
            _ if variant.bytes.is_some() && !ready => Stand::Does(Act::Get),
            _ if on => Stand::Does(Act::Switch),
            _ => Stand::Does(Act::TurnOn),
        })
    }

    /// How one of the variants of an item stands. Empty for one that is only offered.
    pub fn variant_stands(&self, item: &Item, variant: &Variant) -> &'static str {
        match self.have(&item.id) {
            Some(have) if have.variant == variant.id && have.on => tr!("In use"),
            Some(have) if have.variant == variant.id => tr!("Installed"),
            Some(_) if variant.bytes.is_some() && self.is_ready(&item.id, &variant.id) => {
                tr!("Installed")
            }
            _ => "",
        }
    }

    /// Why an item that is here does not work, in a word or two.
    pub fn trouble(&self, item: &Item) -> Option<String> {
        if let Some(problem) = self.problem(&item.id) {
            let need = self.chosen(item).need.as_ref();
            return Some(match problem {
                AddedProblem::NoKey => {
                    let need = need.map_or_else(|| inside(said!("Key")), |need| inside(&need.name));
                    tr!("Needs a {name}", name = need)
                }
                AddedProblem::Changed => tr!("Changed").to_owned(),
                AddedProblem::Missing => tr!("Missing").to_owned(),
                AddedProblem::ReadOnly => tr!("Not in this mode").to_owned(),
            });
        }
        self.failed(&item.id).map(|_| tr!("Failed").to_owned())
    }

    /// The same in a sentence, and what helps.
    pub fn stuck(&self, item: &Item) -> Option<(String, Option<Fix>)> {
        if self.loading(&item.id).is_some() {
            return None;
        }
        let variant = self.chosen(item);
        if let Some(why) = self.failed(&item.id) {
            // The button of the page does it again. Only reading has none.
            let again = item.unread().map(|_| Fix::LookAgain);
            return Some((why.to_owned(), again));
        }
        let review = || {
            let review = self.review(&item.id, &variant.id);
            review.map(|_| Fix::Review)
        };
        let skill = item.kind == Kind::Skill;
        Some(match self.problem(&item.id)? {
            AddedProblem::NoKey => {
                let need = variant.need.clone()?;
                let text = tr!("The {name} is missing", name = inside(&need.name));
                (text, Some(Fix::AddKey(need)))
            }
            AddedProblem::Changed if skill => (
                tr!("Its text changed since you turned it on").to_owned(),
                review(),
            ),
            AddedProblem::Changed => (
                tr!("Its program changed since you turned it on").to_owned(),
                review(),
            ),
            AddedProblem::Missing if skill => (
                tr!("Its files are no longer there").to_owned(),
                matches!(variant.run, Run::Files { .. } | Run::Packed(_)).then_some(Fix::Get),
            ),
            AddedProblem::Missing => (tr!("Its program is no longer there").to_owned(), None),
            AddedProblem::ReadOnly => (
                tr!("It does not run while Argentum may only read").to_owned(),
                None,
            ),
        })
    }

    /// What goes with an item that is removed.
    pub fn lost_with(&self, item: &Item, variant: &str) -> String {
        let one = item.variant(variant);
        let bytes = one.and_then(|one| self.size(item, one));
        match item.kind {
            _ if item.id == ENGINE => {
                tr!("Models that run on this computer stop. Their files stay.").to_owned()
            }
            Kind::Model => match bytes {
                Some(bytes) => tr!(
                    "Frees {size}. Getting it back is a new download.",
                    size = size(bytes)
                ),
                None => tr!("Getting it back is a new download.").to_owned(),
            },
            Kind::Skill if item.own => {
                tr!("Its copy in this project is deleted. The folder it came from stays.")
                    .to_owned()
            }
            Kind::Skill => tr!("Its files in this project are deleted.").to_owned(),
            _ if self.is_answered(&item.id, variant) => {
                tr!("Its key is deleted with it.").to_owned()
            }
            _ => tr!("The agent can no longer use it in this project.").to_owned(),
        }
    }
}

/// The first words of a text that somebody else wrote.
pub fn brief(text: &str) -> String {
    const MOST: usize = 150;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    let Some((end, _)) = line.char_indices().nth(MOST) else {
        return line.to_owned();
    };
    let whole = line[..end]
        .rsplit_once(' ')
        .map_or(&line[..end], |(most, _)| most);
    format!("{}\u{2026}", whole.trim_end_matches([',', '.', ':', ';']))
}
