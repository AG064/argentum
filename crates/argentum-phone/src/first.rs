// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The first start: one step to a page.

use argentum_view::{
    access::Mode,
    desk::News,
    first::{First, Folder, Step},
    known::Known,
    say,
    settings::Place,
};

use crate::{
    Phone, called, is_own,
    page::{Last, Paper, Tone},
    settings::PLAN,
};

impl Phone {
    /// Follows whether this project still has to be set up.
    pub(crate) fn look_at_first(&mut self, news: &News) {
        if matches!(news, News::NoProject) && self.first.is_none() {
            self.first = Some(First::from_the_start());
        }
        if let Some(first) = &mut self.first {
            first.see(&self.known);
        }
        if self.first_known {
            return;
        }
        let Some(done) = self.known.is_set_up() else {
            return;
        };
        self.first_known = true;
        if done {
            self.first = None;
            return;
        }
        self.first.get_or_insert_with(First::in_project);
        self.ask_for_first();
    }

    /// Goes through it again, from the settings.
    pub(crate) fn set_up_again(&mut self) {
        self.close_all();
        self.first = Some(First::in_project());
        self.ask_for_first();
    }

    fn ask_for_first(&mut self) {
        self.pass_all(Known::wanted(Place::AddProvider));
        self.desk.want_models();
    }

    pub(crate) fn first_back(&mut self) {
        self.first_more = false;
        if let Some(first) = &mut self.first {
            first.go_back();
        }
    }

    fn first_on(&mut self) {
        self.first_more = false;
        let Some(first) = &mut self.first else { return };
        if first.may_go_on() && !first.go_on() {
            self.first = None;
            let order = self.known.set_up();
            self.pass_all(order.into_iter().collect());
        }
    }
    pub(crate) fn first_page(&self) -> Option<Paper> {
        let first = self.first.as_ref()?;
        let step = first.step();
        let mut paper = Paper::new(format!("first:{step:?}"), step.title());
        match step {
            Step::Folder => which_folder(&mut paper, first.folder()),
            Step::Model => self.which_model(&mut paper),
            Step::Freedom => match self.known.mode() {
                Some(now) => {
                    let mut modes = Mode::SCALE.to_vec();
                    modes.extend((!modes.contains(&now)).then_some(now));
                    self.mode_rows(&mut paper, &modes, now);
                }
                None => paper.waits(),
            },
            Step::BringIn => {}
            Step::Look => {
                self.theme_row(&mut paper);
                self.set_row(&mut paper);
            }
        }
        self.first_foot(&mut paper, first);
        Some(paper)
    }

    fn first_foot(&self, paper: &mut Paper, first: &First) {
        let at = first.steps().position(|step| step == first.step());
        let at = at.unwrap_or_default();
        paper.page.step = Some((at + 1, first.steps().count()));
        if at > 0 {
            paper.foot("back", tr!("Back"), Tone::Quiet, Self::first_back);
        }
        if !first.may_go_on() {
            return;
        }
        let (label, tone) = if first.is_last() {
            (tr!("Start"), Tone::Main)
        } else if first.is_answered(&self.known) {
            (tr!("Continue"), Tone::Main)
        } else {
            (tr!("Skip"), Tone::Plain)
        };
        paper.foot("on", label, tone, Self::first_on);
    }

    fn which_model(&self, paper: &mut Paper) {
        let answers = self.known.can_answer();
        if let Some(profile) = self.known.selected().filter(|_| answers) {
            paper.section("");
            self.marked(
                paper.fact(say::provider(profile), tr!("Connected")),
                &profile.id,
            );
            self.setting_by(paper, "models.chat");
            if !self.first_more {
                paper.open("others", tr!("Connect another"), "", |phone| {
                    phone.first_more = true;
                });
                return;
            }
        }
        let presets = &self.known.presets;
        if presets.iter().any(|one| one.id == PLAN) && !self.known.has_key(PLAN) {
            paper.section("");
            self.sign_in(paper, tr!("ChatGPT"), false)
                .note(tr!("Uses your Plus or Pro plan"))
                .mark("openai")
                .icon("server");
        }
        paper.section(tr!("With a key"));
        let tested = presets
            .iter()
            .filter(|one| one.tested && !one.local && one.supported && one.id != PLAN);
        for preset in tested {
            self.preset_row(paper, preset);
        }
        let more = tr!("More providers and your own server");
        paper.open("more", more, "", |phone| phone.go(Place::AddProvider));
    }

    /// A row with the mark of its provider.
    fn marked(&self, row: Last<'_>, id: &str) {
        row.mark(self.known.profile(id).map_or("", |profile| {
            argentum_view::domain::model_names::provider_mark(&profile.endpoint, profile.kind)
                .unwrap_or_default()
        }))
        .icon("server");
    }
}

fn which_folder(paper: &mut Paper, folder: &Folder) {
    let picks = |phone: &mut Phone| phone.want(&serde_json::json!({ "kind": "folder" }));
    if let Folder::Not(why) = folder {
        paper.trouble(why);
    }
    match folder {
        Folder::Opening => {
            paper.words(tr!("Opening the folder"));
            paper.waits();
        }
        Folder::Here { name, path } => {
            let note = if is_own(path.as_ref()) { "" } else { path };
            let name = called(name, path.as_ref());
            paper
                .button("other", name, tr!("Change"), Tone::Plain, picks)
                .note(note)
                .icon("folder");
        }
        Folder::Wanted | Folder::Not(_) => {
            paper
                .open("open", tr!("Open a project folder"), "", picks)
                .at_once()
                .icon("folder");
            // A folder of the app's own needs no access to the storage.
            paper
                .open("fresh", tr!("Start in a new folder"), "", |phone| {
                    phone.want(&serde_json::json!({ "kind": "own-folder" }));
                })
                .at_once()
                .icon("plus");
        }
    }
}
