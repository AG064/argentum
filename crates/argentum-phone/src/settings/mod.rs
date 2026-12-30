// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The settings of a phone: the same ones as in the window, in one column. What does
//! nothing on a phone is not there.

mod agent;
mod allow;
mod general;
mod look;
mod models;
mod usage;

pub(crate) use models::PLAN;

use argentum_view::{
    jobs::Start,
    known::{Known, Listed},
    say,
    settings::{Book, Hit, Kind, Place, Reach, SETTINGS, Setting, Unit, Value, find, search},
    takes::Takes,
};

use crate::{
    Layer, Phone, called,
    market::At,
    page::{Input, Paper, Row},
    seconds,
};

/// What a phone has. It cannot run a model by itself and has no other apps to bring
/// something in from.
pub const PLACES: [Place; 27] = [
    Place::General,
    Place::Appearance,
    Place::Models,
    Place::Agent,
    Place::Permissions,
    Place::Usage,
    Place::Devices,
    Place::Projects,
    Place::Changes,
    Place::Diagnostics,
    Place::About,
    Place::YourTheme,
    Place::Shown,
    Place::Widgets,
    Place::Provider,
    Place::AddProvider,
    Place::Instructions,
    Place::Memory,
    Place::Corrections,
    Place::Checks,
    Place::Hooks,
    Place::Voice,
    Place::Tools,
    Place::Approvals,
    Place::Sources,
    Place::Prices,
    Place::ToolLimits,
];

/// Settings of a window: its sidebar, its fonts and how wide things are.
pub const LEFT_OUT: [&str; 11] = [
    "look.panels",
    "look.panes",
    "look.chat-width",
    "look.font",
    "look.code-font",
    "look.side-panel",
    "shown.sessions",
    "shown.command-palette",
    "shown.git",
    "local.preset",
    "projects.new-chats",
];

/// More choices than this are searched for, not looked through.
const LONG: usize = 12;
/// Labels up to this many letters stand side by side. Longer ones open a list.
const SIDE_BY_SIDE: usize = 30;

pub const fn page_icon(place: Place) -> &'static str {
    match place {
        Place::General => "sliders-horizontal",
        Place::Appearance => "palette",
        Place::Models => "cpu",
        Place::Agent => "workflow",
        Place::Permissions => "shield-check",
        Place::Usage => "gauge",
        Place::Devices => "phone",
        _ => "settings",
    }
}

/// One line of a list to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
    pub note: String,
    /// What a model takes in.
    pub takes: Option<Takes>,
}

impl Choice {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            note: String::new(),
            takes: None,
        }
    }

    pub(super) fn model(one: Listed, book: &Book) -> Self {
        Self {
            note: one.provider.to_owned(),
            takes: Some(one.takes(book)),
            ..Self::new(one.value, one.name)
        }
    }
}

impl Phone {
    // The pages

    pub(crate) fn settings_list(&mut self) {
        self.page("settings", |phone, layer| {
            let mut paper = Paper::new("settings", tr!("Settings"));
            paper.finds(tr!("Find a setting"));
            if !layer.wanted().is_empty() {
                phone.found(&mut paper, layer);
                return Some(paper);
            }
            for page in Place::PAGES {
                if phone.book.has_place(page) {
                    paper
                        .open(page.label(), page.label(), "", move |phone| phone.go(page))
                        .icon(page_icon(page));
                }
            }
            Some(paper)
        });
    }

    /// Opens a page of the settings and asks for what it shows.
    pub(crate) fn go(&mut self, place: Place) {
        if !matches!(self.known.start, Start::Starting(_)) {
            self.known.start = Start::Idle;
        }
        if matches!(place, Place::Models | Place::AddProvider) {
            self.desk.want_models();
        }
        let mut orders = Known::wanted(place);
        if matches!(place, Place::Usage | Place::Sources) {
            orders.extend(self.known.read_accounts(seconds()));
        }
        self.pass_all(orders);
        self.page(
            format!("settings:{}", place.label()),
            move |phone, layer| phone.place_page(place, layer),
        );
    }

    pub(crate) fn show_setting(&mut self, id: &str) {
        if let Some(setting) = find(id) {
            self.go(setting.place);
        }
    }

    /// Closes what a page left open when it was closed.
    pub(crate) fn left(&mut self, name: &str) {
        if name == "market:find" || name == "market" {
            self.shelf.leave_hub();
        }
        if name.starts_with("settings:") || name == "form" {
            self.stop_waiting();
        }
        if name == "viewed" {
            self.desk.look_into(None);
        }
        if name == crate::panel::PANEL {
            self.desk.show_side(None);
        }
    }

    fn place_page(&self, place: Place, layer: &Layer) -> Option<Paper> {
        if !self.book.has_place(place) {
            return None;
        }
        let mut paper = Paper::new(format!("settings:{}", place.label()), place.label());
        match place {
            Place::General => self.general(&mut paper),
            Place::Projects => self.projects(&mut paper),
            Place::Changes => self.undone(&mut paper),
            Place::Diagnostics => self.diagnostics(&mut paper),
            Place::About => self.about(&mut paper),
            Place::Appearance => self.appearance(&mut paper),
            Place::YourTheme => self.your_theme(&mut paper, layer),
            Place::Shown => self.shown_parts(&mut paper),
            Place::Widgets => self.widget_list(&mut paper),
            Place::Models => self.model_page(&mut paper),
            Place::AddProvider => self.more_providers(&mut paper, layer),
            Place::Agent => self.agent(&mut paper),
            Place::Instructions => self.instructions(&mut paper),
            Place::Memory => self.memory(&mut paper),
            Place::Corrections => self.corrections(&mut paper, layer),
            Place::Checks => self.checks(&mut paper),
            Place::Hooks => self.hooks(&mut paper),
            Place::Voice => self.voice_page(&mut paper),
            Place::Permissions => self.permissions(&mut paper, layer),
            Place::Tools => self.tools(&mut paper),
            Place::Approvals => self.approvals(&mut paper, layer),
            Place::Usage => self.usage(&mut paper, layer),
            Place::Sources => self.sources(&mut paper),
            Place::Prices => self.prices(&mut paper),
            Place::Devices => self.devices(&mut paper),
            _ => self.groups(&mut paper, place),
        }
        if place.parent().is_none() && self.book.is_changed(place) {
            paper
                .section("")
                .open("reset", tr!("Use defaults"), "", move |phone| {
                    phone.book.reset(place);
                    phone.store();
                })
                .at_once()
                .icon("undo");
        }
        Some(paper)
    }

    fn found(&self, paper: &mut Paper, layer: &Layer) {
        let wanted = layer.wanted();
        let mut any = false;
        for profile in &self.known.profiles {
            if say::provider(profile).to_lowercase().starts_with(&wanted) {
                any = true;
                self.provider_row(paper, profile);
            }
        }
        let mut places: Vec<(Place, Vec<&'static Setting>)> = Vec::new();
        for hit in search(&layer.find, &self.book) {
            any = true;
            match hit {
                Hit::Place(place) => {
                    paper
                        .open(place.label(), place.label(), "", move |phone| {
                            phone.go(place)
                        })
                        .note(place.parent().map_or("", Place::label))
                        .icon(page_icon(place.page()));
                }
                Hit::Setting(setting) => {
                    match places.iter_mut().find(|(place, _)| *place == setting.place) {
                        Some((_, all)) => all.push(setting),
                        None => places.push((setting.place, vec![setting])),
                    }
                }
            }
        }
        for (place, all) in places {
            paper.section(place.label());
            for setting in all {
                self.setting(paper, setting);
            }
        }
        if !any {
            paper.section("").words(tr!("Nothing found"));
        }
        let text = layer.find.trim().to_owned();
        paper
            .section("")
            .open(
                "in-market",
                tr!("Search the Marketplace"),
                "",
                move |phone| {
                    phone.market(Some(At::Search(text.clone())));
                },
            )
            .icon("boxes");
    }

    // The rows

    /// A row that opens another page of the settings.
    pub(crate) fn way(&self, paper: &mut Paper, place: Place, shown: impl Into<String>) {
        if self.book.has_place(place) {
            paper.open(place.label(), place.label(), shown, move |phone| {
                phone.go(place);
            });
        }
    }

    pub(crate) fn groups(&self, paper: &mut Paper, place: Place) {
        let mut names = Vec::new();
        for setting in SETTINGS.iter().filter(|setting| setting.place == place) {
            if !names.contains(&setting.group.english()) {
                names.push(setting.group.english());
                self.group(paper, place, setting.group.english());
            }
        }
    }

    /// One titled group of settings. More rows can follow in it.
    pub(crate) fn group(&self, paper: &mut Paper, place: Place, group: &'static str) {
        let shown: Vec<&'static Setting> = SETTINGS
            .iter()
            .filter(|setting| {
                setting.place == place
                    && setting.group.english() == group
                    && self.book.is_shown(setting)
            })
            .collect();
        paper.section(say::text(group));
        if !shown.is_empty() && shown.iter().all(|one| one.reach == Reach::Project) {
            paper.only(self.project_name());
        }
        for setting in shown {
            self.setting(paper, setting);
        }
    }

    pub(crate) fn project_name(&self) -> &str {
        let here = self.known.projects.iter().find(|project| project.current);
        here.map_or("", |project| {
            called(&project.name, project.workspace_root.as_ref())
        })
    }

    pub(crate) fn setting_by(&self, paper: &mut Paper, id: &str) {
        if let Some(setting) = find(id).filter(|setting| self.book.is_shown(setting)) {
            self.setting(paper, setting);
        }
    }

    fn setting(&self, paper: &mut Paper, setting: &'static Setting) {
        let id = setting.id;
        let label = setting.label.now();
        let value = self.book.get(id);
        let shown = || setting.show(&value);
        let last = match setting.kind {
            Kind::Switch => paper.switch(id, label, value.on(), move |phone, on| {
                phone.choose(id, Value::On(on));
            }),
            Kind::Choice(choices) => {
                let labels = choices.iter().map(|(_, label)| say::look(label));
                let labels: Vec<String> = labels.map(str::to_owned).collect();
                let long: usize = labels.iter().map(|label| label.chars().count() + 3).sum();
                if long <= SIDE_BY_SIDE {
                    let row = Row::Choice {
                        chosen: choices.iter().position(|(word, _)| *word == value.word()),
                        options: labels,
                    };
                    paper.acts(id, label, row, move |phone, input| {
                        let ix = usize::try_from(input.number()).unwrap_or(usize::MAX);
                        if let Some((word, _)) = choices.get(ix) {
                            phone.choose(id, Value::is(word));
                        }
                    })
                } else {
                    paper.open(id, label, shown(), move |phone| phone.pick_setting(setting))
                }
            }
            Kind::Pick { .. } => {
                let shown = match value.word().split_once('/') {
                    Some((provider, model)) if setting.is_model() => {
                        self.known.short_model_name(provider, model)
                    }
                    _ => shown(),
                };
                paper.open(id, label, shown, move |phone| phone.pick_setting(setting))
            }
            Kind::Amount {
                min,
                max,
                step,
                unit,
                ..
            } => {
                let slides = matches!(unit, Unit::Percent | Unit::Pixels | Unit::Step);
                if let (true, Some(now)) = (slides, value.amount()) {
                    let row = Row::Slider {
                        min,
                        max,
                        step,
                        now,
                        usual: setting.default().amount(),
                        shown: shown(),
                    };
                    paper.acts(id, label, row, move |phone, input| {
                        phone.choose(id, Value::Amount(Some(input.number().clamp(min, max))));
                    })
                } else {
                    // It is typed as it is shown, unless that would lose something.
                    let text = match value.amount() {
                        Some(_) if setting.read(&shown()).as_ref() == Ok(&value) => shown(),
                        Some(amount) => amount.to_string(),
                        None => String::new(),
                    };
                    let row = Row::Stepper {
                        shown: shown(),
                        empty: value.amount().is_none(),
                        text,
                    };
                    paper.acts(id, label, row, move |phone, input| match input {
                        Input::Number(steps) => phone.step(setting, *steps),
                        Input::Is(text) => phone.read_setting(setting, text),
                        _ => {}
                    })
                }
            }
            Kind::Text { example } => {
                let row = Row::Text {
                    text: value.word().to_owned(),
                    example: say::look(example).to_owned(),
                    secret: false,
                    number: false,
                    lines: 1,
                    live: false,
                };
                paper.acts(id, label, row, move |phone, input| {
                    if !input.is_typing() {
                        phone.read_setting(setting, input.text());
                    }
                })
            }
        };
        let note = Some(setting.note.now()).filter(|note| !note.is_empty());
        let note = note.map(str::to_owned).or_else(|| self.known.told(id));
        last.note(note.unwrap_or_default());
    }

    /// Sets a setting, or says on its row why it cannot be so.
    fn choose(&mut self, id: &'static str, value: Value) {
        if let Err(why) = self.set(id, value) {
            self.refuse(id, why);
        }
    }

    fn read_setting(&mut self, setting: &'static Setting, text: &str) {
        match setting.read(text) {
            Ok(value) => self.choose(setting.id, value),
            Err(refused) => self.refuse(setting.id, refused.why(setting.id)),
        }
    }

    fn step(&mut self, setting: &'static Setting, steps: i64) {
        let Kind::Amount {
            min,
            max,
            step,
            empty,
            ..
        } = setting.kind
        else {
            return;
        };
        let next = match self.book.get(setting.id).amount() {
            None if steps < 0 => None,
            None => Some(min),
            // Below the least there is "none", where there is one.
            Some(amount) if steps < 0 && amount == min && empty.is_some() => None,
            Some(amount) => Some((amount + steps * step).clamp(min, max)),
        };
        self.choose(setting.id, Value::Amount(next));
    }

    // Lists to choose from

    /// Opens a list. What it holds is asked for each time it is drawn.
    pub(crate) fn pick(
        &mut self,
        title: &str,
        list: impl Fn(&Self) -> (Vec<Choice>, String) + 'static,
        act: impl Fn(&mut Self, &str) + 'static,
    ) {
        let title = title.to_owned();
        let act = std::rc::Rc::new(act);
        self.show_sheet("pick", move |phone, layer| {
            let mut paper = Paper::new("pick", title.clone());
            let (list, chosen) = list(phone);
            if list.len() > LONG {
                paper.finds(tr!("Search"));
            }
            let wanted = layer.wanted();
            let mut any = false;
            for one in list {
                if !one.label.to_lowercase().contains(&wanted) {
                    continue;
                }
                any = true;
                let (act, value) = (act.clone(), one.value.clone());
                paper
                    .open(format!("pick:{value}"), one.label, "", move |phone| {
                        phone.sheet = None;
                        act(phone, &value);
                    })
                    .note(one.note)
                    .takes(one.takes)
                    .chosen(one.value == chosen);
            }
            if !any {
                paper.words(tr!("Nothing found"));
            }
            Some(paper)
        });
    }

    fn pick_setting(&mut self, setting: &'static Setting) {
        if setting.is_model() {
            self.desk.want_models();
        }
        self.pick(
            setting.label.now(),
            move |phone| {
                let now = phone.book.get(setting.id).word().to_owned();
                (phone.choices(setting), now)
            },
            move |phone, value| {
                if let Err(why) = phone.set(setting.id, Value::is(value)) {
                    phone.say(why);
                }
            },
        );
    }

    fn choices(&self, setting: &Setting) -> Vec<Choice> {
        if let Kind::Choice(choices) = setting.kind {
            let choices = choices.iter();
            return choices
                .map(|(word, label)| Choice::new(*word, say::look(label)))
                .collect();
        }
        let mut list: Vec<Choice> = match setting.id {
            "voice.name" => {
                let voices = self.known.voices.iter();
                voices.map(|voice| Choice::new(voice, voice)).collect()
            }
            id => {
                let models = self.known.models(id);
                models.map(|one| Choice::model(one, &self.book)).collect()
            }
        };
        if let Kind::Pick { empty: Some(empty) } = setting.kind {
            list.insert(0, Choice::new("", say::look(empty)));
        }
        list
    }
}
