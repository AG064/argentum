// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The first start: a folder, a model, how much the agent may do on its own, and the
//! look. Each step sets ordinary settings, so nothing here has to be right at once.

use argentum_domain::{AppCommand, DEFAULT_PROVIDER_ID};

use crate::{
    desk::{Desk, Order},
    known::Known,
    market::{Fits, Item, Kind, Shelf, Variant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Folder,
    Model,
    Freedom,
    /// Only where another app left something this project can use.
    BringIn,
    Look,
}

impl Step {
    pub fn title(self) -> &'static str {
        match self {
            Self::Folder => tr!("Choose a folder to work in"),
            Self::Model => tr!("Connect a model"),
            Self::Freedom => tr!("What may it do without asking?"),
            Self::BringIn => tr!("Bring in what you have"),
            Self::Look => tr!("Choose a look"),
        }
    }
}

/// Where the choice of the folder stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Folder {
    #[default]
    Wanted,
    Opening,
    Here {
        name: String,
        path: String,
    },
    /// Why it could not be opened.
    Not(String),
}

impl From<&Desk> for Folder {
    fn from(desk: &Desk) -> Self {
        if let Some(project) = desk.project() {
            let path = project.workspace_root.display().to_string();
            Self::Here {
                name: project.name.clone(),
                path: path.trim_start_matches(r"\\?\").to_owned(),
            }
        } else if let Some(why) = desk.not_started() {
            Self::Not(why.to_owned())
        } else if desk.needs_project() {
            Self::Wanted
        } else {
            Self::Opening
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First {
    step: Step,
    folder: Folder,
    /// Another app has something for this project.
    brings: bool,
}

impl First {
    /// There is no project yet.
    pub fn from_the_start() -> Self {
        Self {
            step: Step::Folder,
            folder: Folder::Wanted,
            brings: false,
        }
    }

    /// The project is open, and the rest is still to be chosen.
    pub fn in_project() -> Self {
        Self {
            step: Step::Model,
            folder: Folder::Opening,
            brings: false,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn folder(&self) -> &Folder {
        &self.folder
    }

    /// Another app's things are looked for once. Their step stays when they are taken.
    pub fn see(&mut self, known: &Known) {
        self.brings |= known
            .imports
            .as_ref()
            .is_some_and(|imports| imports.items.iter().any(|item| item.importable));
    }

    pub fn steps(&self) -> impl DoubleEndedIterator<Item = Step> + '_ {
        [
            Step::Folder,
            Step::Model,
            Step::Freedom,
            Step::BringIn,
            Step::Look,
        ]
        .into_iter()
        .filter(|step| *step != Step::BringIn || self.brings)
    }

    /// Whether the step has its answer. A step without one can be skipped, except the
    /// folder: nothing works without it.
    pub fn is_answered(&self, known: &Known) -> bool {
        match self.step {
            Step::Folder => matches!(self.folder, Folder::Here { .. }),
            Step::Model => known.can_answer(),
            Step::Freedom => known.mode().is_some(),
            Step::BringIn => known
                .imports
                .as_ref()
                .is_none_or(|imports| imports.results.iter().any(|one| one.imported)),
            Step::Look => true,
        }
    }

    pub fn may_go_on(&self) -> bool {
        self.step != Step::Folder || matches!(self.folder, Folder::Here { .. })
    }

    pub fn is_last(&self) -> bool {
        self.steps().last() == Some(self.step)
    }

    /// Goes to the next step. Says no when this was the last one.
    pub fn go_on(&mut self) -> bool {
        let next = self.steps().find(|step| *step > self.step);
        next.inspect(|step| self.step = *step).is_some()
    }

    pub fn go_back(&mut self) -> bool {
        let before = self.steps().rev().find(|step| *step < self.step);
        before.inspect(|step| self.step = *step).is_some()
    }

    /// Takes how the folder stands. A folder that was just opened leads on by itself.
    pub fn stands(&mut self, folder: Folder) -> bool {
        if folder == self.folder {
            return false;
        }
        let is_open = |folder: &Folder| matches!(folder, Folder::Here { .. });
        let opened = !is_open(&self.folder) && is_open(&folder);
        if opened && self.step == Step::Folder {
            self.step = Step::Model;
        }
        self.folder = folder;
        true
    }
}

impl Known {
    /// Whether the first start was gone through, or is not needed because a provider
    /// was chosen elsewhere. `None` until that was read.
    pub fn is_set_up(&self) -> Option<bool> {
        let done = self.look()?.first_run_complete;
        Some(done || self.selected()?.id != DEFAULT_PROVIDER_ID)
    }

    /// The first start is over and does not come again by itself.
    pub fn set_up(&mut self) -> Option<Order> {
        let patch = argentum_domain::UiPatch {
            first_run_complete: Some(true),
            ..argentum_domain::UiPatch::default()
        };
        self.wear(&patch).then(|| {
            Order::App(AppCommand::UpdateUiPreferences {
                patch: Box::new(patch),
            })
        })
    }

    /// Whether the chosen model can answer.
    pub fn can_answer(&self) -> bool {
        self.selected().is_some_and(|profile| {
            if self.wants_key(&profile.id) {
                self.has_key(&profile.id)
            } else {
                let tested = self.tested.get(&profile.id).map(|one| one.works);
                // A server of this computer may also be one the owner started.
                let runs = profile.id != DEFAULT_PROVIDER_ID || self.engine.running.is_some();
                tested.unwrap_or(runs)
            }
        })
    }

    /// Whether it is known that no answer can come: a key is missing, or no model runs.
    pub fn cannot_answer(&self) -> bool {
        self.selected().is_some_and(|profile| {
            let read = if self.wants_key(&profile.id) {
                self.keys.contains_key(&profile.id)
            } else {
                self.engine_read
            };
            read && !self.can_answer()
        })
    }
}

/// The model to offer for this computer: the first of the list that fits its graphics
/// memory, or else the smallest that runs at all.
pub fn for_this_computer(shelf: &Shelf) -> Option<(&Item, &Variant)> {
    let models = || {
        shelf
            .items()
            .iter()
            .filter(|item| item.kind == Kind::Model && !item.found)
            .map(|item| (item, shelf.chosen(item)))
    };
    let runs = |fits: Option<Fits>| fits.is_some_and(|fits| fits != Fits::TooLarge);
    // One that is here or on its way needs no second one.
    models()
        .find(|(item, _)| shelf.have(&item.id).is_some() || shelf.loading(&item.id).is_some())
        .or_else(|| models().find(|(_, one)| one.fits == Some(Fits::Graphics)))
        .or_else(|| {
            models()
                .filter(|(_, one)| runs(one.fits))
                .min_by_key(|(_, one)| one.bytes)
        })
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        imports::{ImportItemView, ImportOrigin},
        AppEvent, ProviderProfile, UiPreferences,
    };

    use super::*;
    use crate::{known::Imports, market::catalog};

    fn knows(done: bool, provider: &str) -> Known {
        let mut known = Known::default();
        assert_eq!(known.is_set_up(), None);
        known.take(&AppEvent::UiPreferencesLoaded {
            preferences: Box::new(UiPreferences {
                first_run_complete: done,
                ..UiPreferences::default()
            }),
            source: argentum_domain::UiChangeSource::User,
            summary: String::new(),
            undo: None,
        });
        assert_eq!(
            known.is_set_up(),
            done.then_some(true),
            "no provider was read"
        );
        known.profiles = vec![ProviderProfile {
            id: provider.into(),
            selected: true,
            ..crate::known::own_server("http://127.0.0.1:1/v1", "m", |_| false, true)
                .expect("a profile")
        }];
        known
    }

    #[test]
    fn it_comes_once_and_only_where_nothing_was_chosen() {
        assert_eq!(knows(true, DEFAULT_PROVIDER_ID).is_set_up(), Some(true));
        assert_eq!(knows(false, "deepseek").is_set_up(), Some(true));
        let mut known = knows(false, DEFAULT_PROVIDER_ID);
        assert_eq!(known.is_set_up(), Some(false));
        let Some(Order::App(AppCommand::UpdateUiPreferences { patch })) = known.set_up() else {
            panic!("it is stored");
        };
        assert_eq!(patch.first_run_complete, Some(true));
        assert_eq!(known.is_set_up(), Some(true));
        assert_eq!(known.set_up(), None, "it is stored once");
    }

    #[test]
    fn a_folder_that_opens_leads_to_the_model() {
        let known = Known::default();
        let mut first = First::from_the_start();
        assert!(!first.may_go_on());
        assert!(!first.go_back());
        first.stands(Folder::Opening);
        first.stands(Folder::Not("It is gone".into()));
        assert_eq!(first.step(), Step::Folder);
        first.stands(Folder::Opening);
        let here = Folder::Here {
            name: "shop".into(),
            path: "C:\\shop".into(),
        };
        assert!(first.stands(here.clone()));
        assert_eq!(first.step(), Step::Model);
        assert!(!first.stands(here), "nothing new");
        // Going back to look at the folder stays there.
        assert!(first.go_back());
        assert_eq!(first.step(), Step::Folder);
        assert!(first.may_go_on() && first.is_answered(&known));
    }

    #[test]
    fn what_another_app_has_is_a_step_only_when_there_is_something() {
        let mut known = Known::default();
        let mut first = First::in_project();
        first.see(&known);
        assert!(first.steps().all(|step| step != Step::BringIn));
        let item = ImportItemView {
            id: "1".into(),
            kind: "skill".into(),
            name: "Review".into(),
            origin: ImportOrigin::ClaudeCodeUser,
            summary: String::new(),
            source_path: String::new(),
            destination: None,
            dropped: Vec::new(),
            conflict: None,
            importable: true,
        };
        known.imports = Some(Imports {
            items: vec![item],
            ..Imports::default()
        });
        first.see(&known);
        let mut seen = vec![first.step()];
        while first.go_on() {
            seen.push(first.step());
        }
        assert_eq!(
            seen,
            [Step::Model, Step::Freedom, Step::BringIn, Step::Look]
        );
        assert!(first.is_last());
        // It stays a step after it was brought in.
        known.imports = Some(Imports::default());
        first.see(&known);
        assert!(first.go_back());
        assert_eq!(first.step(), Step::BringIn);
    }

    #[test]
    fn a_model_that_fits_is_offered() {
        let shelf = Shelf::new(catalog());
        let (_, variant) = for_this_computer(&shelf).expect("a model");
        assert_eq!(variant.fits, Some(Fits::Graphics));
        let mut items = catalog();
        for item in &mut items {
            for variant in &mut item.variants {
                variant.fits = variant.fits.map(|_| Fits::Processor);
            }
        }
        let shelf = Shelf::new(items.clone());
        let (_, small) = for_this_computer(&shelf).expect("a small one");
        let smallest = items.iter().filter(|item| item.kind == Kind::Model);
        let smallest = smallest.filter_map(|item| item.best().bytes).min();
        assert_eq!(small.bytes, smallest);
        for variant in items.iter_mut().flat_map(|item| &mut item.variants) {
            variant.fits = variant.fits.map(|_| Fits::TooLarge);
        }
        assert!(for_this_computer(&Shelf::new(items)).is_none());
    }
}
