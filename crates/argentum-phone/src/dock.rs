// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The message box and what stands above it: what needs an answer, what waits and what
//! went wrong. Each row above it has one line, and at most one thing to press beside it.

use std::{collections::HashMap, rc::Rc};

use argentum_view::{
    compose::about,
    desk::{Ask, Back, Blind, Changing, Earlier, Rewriting, Sign},
    domain::{
        DEFAULT_PROVIDER_ID, ThinkingMode, attachments::AttachmentKind, widgets::WidgetPlace,
    },
    goal::{self, Aim, Shown, Stand, Word},
    panel::{Tab, short, total},
    question::Question as Asked,
    say,
    settings::Place,
    turn::Step,
    voice::{Ear, Fix, Heard, Reading},
};
use argentum_view::{domain::model_tiers::ChosenModel, jobs::Report};
use serde::Serialize;
use tokio::time::Instant;
use uuid::Uuid;

use crate::{
    Phone,
    act::mark,
    chat::Chat,
    name_of, now_ms,
    page::{Deed, Input, Line, Paper, Press, Row, Tone},
    panel::{asks_back, loses},
    seconds,
    widgets::Card,
};

/// A row above the message box.
#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Bar {
    id: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    icon: &'static str,
    /// Something goes on.
    #[serde(skip_serializing_if = "is_false")]
    live: bool,
    text: String,
    /// The text may take as many lines as it needs.
    #[serde(skip_serializing_if = "is_false")]
    whole: bool,
    /// A quieter line under it.
    #[serde(skip_serializing_if = "String::is_empty")]
    more: String,
    /// A few quiet words at the end.
    #[serde(skip_serializing_if = "String::is_empty")]
    end: String,
    /// Whether what is behind it can be seen. Nothing when there is nothing behind it.
    #[serde(skip_serializing_if = "Option::is_none")]
    open: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    on: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rows: Vec<Line>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    acts: Vec<Press>,
    /// A widget, with the menu that belongs to it.
    #[serde(skip_serializing_if = "is_false")]
    widget: bool,
    /// The widget wants a yes.
    #[serde(skip_serializing_if = "is_false")]
    asks: bool,
    /// It stands on the message box.
    #[serde(skip_serializing_if = "is_false")]
    on_box: bool,
}

fn is_false(is: &bool) -> bool {
    !is
}

/// The rows while they are written, with what each button does.
#[derive(Default)]
struct Rows {
    bars: Vec<Bar>,
    deeds: HashMap<String, Deed>,
}

impl Rows {
    fn bar(&mut self, id: &str, icon: &'static str, text: impl Into<String>) -> &mut Self {
        self.bars.push(Bar {
            id: id.to_owned(),
            icon,
            text: text.into(),
            ..Bar::default()
        });
        self
    }

    fn last(&mut self) -> &mut Bar {
        self.bars.last_mut().expect("a row was just written")
    }

    fn with(&mut self, change: impl FnOnce(&mut Bar)) -> &mut Self {
        change(self.last());
        self
    }

    fn does(&mut self, id: String, deed: impl Fn(&mut Phone, &Input) + 'static) {
        self.deeds.insert(id, Rc::new(deed));
    }

    fn press(
        &mut self,
        name: &str,
        label: impl Into<String>,
        tone: Tone,
        icon: &'static str,
        deed: impl Fn(&mut Phone) + 'static,
    ) -> &mut Self {
        let id = format!("{}:{name}", self.last().id);
        self.does(id.clone(), move |phone, _| deed(phone));
        self.last().acts.push(Press {
            id,
            label: label.into(),
            tone,
            icon,
            about: String::new(),
        });
        self
    }

    fn close(&mut self, deed: impl Fn(&mut Phone) + 'static) -> &mut Self {
        self.press("close", tr!("Dismiss"), Tone::Quiet, "x", deed)
    }

    /// The row opens and closes. What is behind it is written only while it is open.
    fn folds(&mut self, name: &'static str, open: bool, inside: impl FnOnce(&mut Paper)) {
        let id = self.last().id.clone();
        self.does(id, move |phone, _| phone.fold_bar(name));
        self.last().open = Some(open);
        if open {
            let mut paper = Paper::new(name, "");
            inside(&mut paper);
            self.deeds.extend(paper.deeds);
            let sections = paper.page.sections.into_iter();
            self.last().rows = sections.flat_map(|section| section.rows).collect();
        }
    }
}

/// One of the answers that allow something.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Answer<'a> {
    /// What it is given back as.
    how: String,
    /// How long it counts, in a word or two.
    time: &'a str,
    /// The button that gives it.
    label: &'a str,
    covers: &'a str,
    /// It covers more than what is asked about now.
    #[serde(skip_serializing_if = "is_false")]
    wide: bool,
}

/// A file that would change, line by line.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Touched<'a> {
    path: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    word: Option<&'static str>,
    added: u32,
    removed: u32,
    /// Each line behind its sign: `+`, `-`, a space, or `@` for the place it goes on at.
    lines: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'static str>,
}

impl<'a> Touched<'a> {
    fn new(one: &'a Changing) -> Self {
        let line = |(sign, text): &(Sign, String)| {
            let sign = match sign {
                Sign::Same => ' ',
                Sign::Added => '+',
                Sign::Removed => '-',
                Sign::Place => '@',
            };
            format!("{sign}{text}")
        };
        Self {
            path: &one.path,
            word: one.word,
            added: one.added,
            removed: one.removed,
            lines: one.lines.iter().map(line).collect(),
            note: one.note,
        }
    }
}

/// A question about an approval. It is never short of what it is about.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Question<'a> {
    id: Uuid,
    icon: &'static str,
    title: &'a str,
    what: &'a str,
    /// The files that would change. They say more than their names in `what`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<Touched<'a>>,
    notes: &'a [String],
    /// It was answered and is on its way.
    sent: bool,
    /// The project it happens in.
    #[serde(skip_serializing_if = "str::is_empty")]
    project: &'a str,
    /// For this once, and then for longer and longer.
    answers: Vec<Answer<'a>>,
}

impl<'a> Question<'a> {
    fn new(ask: &'a Ask, project: &'a str, sent: bool) -> Self {
        let offer = |how: String, offer: &'a argentum_view::desk::Offer| Answer {
            wide: how != "always",
            how,
            time: offer.time,
            label: offer.label,
            covers: &offer.covers,
        };
        let once = Answer {
            how: "once".to_owned(),
            time: tr!("Once"),
            label: tr!("Allow once"),
            covers: tr!("Only this time"),
            wide: false,
        };
        let wider = ask.wider.iter().enumerate();
        let wider = wider.map(|(ix, one)| offer(format!("wider:{ix}"), one));
        let always = ask.always.iter().map(|one| offer("always".to_owned(), one));
        Self {
            id: ask.id,
            icon: mark(ask.kind),
            title: &ask.title,
            what: ask.what.trim_end(),
            files: ask.changes.iter().map(Touched::new).collect(),
            notes: &ask.notes,
            sent,
            project,
            answers: std::iter::once(once).chain(wider).chain(always).collect(),
        }
    }
}

/// What the agent asks, one question after the other. It stands on the message box.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Asking<'a> {
    /// Another one for each question, so a press is never an answer to the next one.
    id: String,
    text: &'a str,
    /// More than one answer can be right.
    several: bool,
    /// Which question of how many. Nothing where there is only one.
    #[serde(skip_serializing_if = "String::is_empty")]
    place: String,
    first: bool,
    last: bool,
    folded: bool,
    /// There is nothing to choose from, so the message box takes the answer.
    words: bool,
    choices: Vec<Choice<'a>>,
    own: &'a str,
    takes_own: bool,
    /// It has an answer.
    ready: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Choice<'a> {
    text: &'a str,
    on: bool,
    #[serde(skip_serializing_if = "is_false")]
    recommended: bool,
}

impl<'a> Asking<'a> {
    fn new(asked: &'a Asked) -> Self {
        let shown = asked.shown();
        let (at, count) = (asked.at() + 1, asked.count());
        let choices = shown.choices.iter().enumerate();
        let choices = choices.map(|(ix, choice)| Choice {
            text: &choice.text,
            on: asked.is_chosen(ix),
            recommended: choice.recommended,
        });
        let words = count == 1 && shown.choices.is_empty();
        Self {
            id: format!("{}:{at}", asked.run),
            text: &shown.text,
            several: shown.several,
            place: if count > 1 {
                tr!("{at} of {count}", at, count)
            } else {
                String::new()
            },
            first: at == 1,
            last: asked.is_last(),
            folded: asked.folded && !words,
            words,
            choices: choices.collect(),
            own: asked.own(),
            takes_own: asked.takes_own(),
            ready: asked.is_answered(),
        }
    }

    /// What can be done with it, each by the name of the question.
    fn deeds(&self) -> HashMap<String, Deed> {
        let mut deeds: HashMap<String, Deed> = HashMap::new();
        let mut does = |name: String, deed: Deed| {
            deeds.insert(format!("{}:{name}", self.id), deed);
        };
        for ix in 0..self.choices.len() {
            does(
                ix.to_string(),
                Rc::new(move |phone, _| phone.desk.choose_answer(ix)),
            );
        }
        does(
            "own".into(),
            Rc::new(|phone, input| phone.desk.write_answer(input.text())),
        );
        does(
            "back".into(),
            Rc::new(|phone, _| phone.desk.turn_question(-1)),
        );
        does(
            "next".into(),
            Rc::new(|phone, _| phone.desk.turn_question(1)),
        );
        does(
            "fold".into(),
            Rc::new(|phone, _| phone.desk.fold_question()),
        );
        does(
            "close".into(),
            Rc::new(|phone, _| phone.desk.close_question()),
        );
        does(
            "skip".into(),
            Rc::new(|phone, _| {
                phone.desk.skip_question(now_ms());
            }),
        );
        does(
            "go".into(),
            Rc::new(|phone, _| {
                phone.desk.answer_question(now_ms());
            }),
        );
        deeds
    }
}

/// The text of the message, sent only when it was the core that changed it.
#[derive(Serialize)]
struct Text<'a> {
    turned: u64,
    text: &'a str,
}

#[derive(Debug, PartialEq, Serialize)]
struct Composer {
    files: Vec<Tile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skill: Option<String>,
    model: Model,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<&'static str>,
    /// What the folder is called.
    folder: String,
    plans: bool,
    numbers: Vec<Chip>,
    /// The big button: talk, send or stop.
    main: &'static str,
    /// It can be sent as it is.
    ready: bool,
    /// The microphone is offered.
    listens: bool,
    /// Something is being said since then, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    dictates: Option<i64>,
    /// What was said is written down now.
    writes: bool,
    /// The agent listens to every sentence, so the screen stays on.
    talks: bool,
    /// What fits what is written after a slash: a goal, and skills.
    #[serde(skip_serializing_if = "Option::is_none")]
    slash: Option<Vec<Chip>>,
    /// The message is the answer to a question.
    #[serde(skip_serializing_if = "is_false")]
    answers: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Tile {
    id: u64,
    name: String,
    /// What it is and how large. Nothing while it is read.
    about: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    picture: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Model {
    /// The short name, and the whole one that is read out.
    name: String,
    full: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    mark: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    level: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Chip {
    id: String,
    text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    about: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    icon: &'static str,
}

impl Phone {
    fn fold_bar(&mut self, name: &'static str) {
        match self.unfolded.iter().position(|one| *one == name) {
            Some(ix) => drop(self.unfolded.remove(ix)),
            None => self.unfolded.push(name),
        }
    }

    pub(crate) fn planner(&self) -> Option<&ChosenModel> {
        self.known.planner().filter(|_| self.desk.plans_first())
    }

    /// The model that takes the next message, and its provider.
    pub(crate) fn next_model(&self) -> Option<(String, String)> {
        if let Some(planner) = self.planner() {
            return Some((planner.profile_id.clone(), planner.model.clone()));
        }
        let (profile, model) = self.desk.profile().zip(self.desk.model())?;
        Some((profile.id.clone(), model.to_owned()))
    }

    pub(crate) fn draw_dock(&mut self) {
        let mut rows = Rows::default();
        self.above(&mut rows);
        let mut home = Vec::new();
        if self.desk.is_home() {
            home = self.cards(WidgetPlace::NewChat, &mut rows.deeds);
        }
        let beside: Vec<Card> = self.cards(WidgetPlace::Sidebar, &mut rows.deeds);
        let composer = self.composer(&mut rows.deeds);
        self.dock_deeds = rows.deeds;
        let above = (self.desk.ask().is_none())
            .then(|| self.card_above())
            .flatten();
        let above = above.map(|(bar, deeds)| {
            self.dock_deeds.extend(deeds);
            bar
        });
        let asking = (self.desk.ask().is_none())
            .then(|| self.open_question().map(Asking::new))
            .flatten();
        let deeds = asking.as_ref().map(Asking::deeds).unwrap_or_default();
        let asking = serde_json::to_string(&asking).unwrap_or_default();
        self.dock_deeds.extend(deeds);
        self.give("asking", asking);
        self.give_as("above", &rows.bars);
        self.give_as("card", &above);
        self.give_as("home", &home);
        self.give_as("beside", &beside);
        self.give_as("box", &composer);

        let ask = self.desk.ask();
        let id = ask.map(|ask| ask.id);
        let project = self.here();
        let question = ask.map(|ask| Question::new(ask, project, self.desk.answering(ask)));
        let question = serde_json::to_string(&question).unwrap_or_default();
        if self.asked.map(|(id, _)| id) != id {
            self.asked = id.map(|id| (id, Instant::now()));
        }
        self.give("ask", question);

        if self.desk.compose.text() != self.wrote || !self.given.contains_key("text") {
            self.desk.compose.text().clone_into(&mut self.wrote);
            self.turned += 1;
            let text = Text {
                turned: self.turned,
                text: &self.wrote,
            };
            let text = serde_json::to_string(&text).unwrap_or_default();
            self.give("text", text);
        }
        for file in self.desk.compose.files() {
            let Some(loaded) = &file.loaded else { continue };
            let seen = self.desk.seen(loaded).flatten();
            if let Some(small) = seen.and_then(|seen| seen.small.as_ref()) {
                self.keep_picture(&Chat::file_id(loaded), small);
            }
        }
    }

    // The message box

    fn composer(&self, deeds: &mut HashMap<String, Deed>) -> Composer {
        let compose = &self.desk.compose;
        let live = self.live();
        let written = !compose.text().trim().is_empty() || !compose.files().is_empty();
        let listens = self.voice.listens() && self.voice.ear() == Ear::Closed;
        let files = compose.files().iter().map(|file| {
            let picture = file.loaded.as_ref().filter(|loaded| {
                loaded.meta.kind == AttachmentKind::Image
                    && self.desk.seen(loaded).flatten().is_some()
            });
            Tile {
                id: file.id,
                name: file.name.clone(),
                about: file
                    .loaded
                    .as_ref()
                    .map_or_else(String::new, |loaded| about(&loaded.meta)),
                picture: picture.map_or_else(String::new, Chat::file_id),
            }
        });
        let slash = self.desk.slashed().map(|found| {
            let goal = found.goal.then(|| {
                let id = "slash-goal".to_owned();
                deeds.insert(
                    id.clone(),
                    Rc::new(|phone: &mut Phone, _| phone.choose_goal()),
                );
                Chip {
                    id,
                    text: tr!("Goal").to_owned(),
                    about: tr!("Keep working until it is reached").to_owned(),
                    icon: "target",
                }
            });
            let chip = |skill: &argentum_view::desk::Skill| {
                let (id, name) = (format!("slash:{}", skill.name), skill.name.clone());
                deeds.insert(
                    id.clone(),
                    Rc::new(move |phone: &mut Phone, _| phone.choose_skill(&name)),
                );
                Chip {
                    id,
                    text: skill.name.clone(),
                    about: skill.about.clone(),
                    icon: "book-open",
                }
            };
            let skills = found.skills.iter().take(30).map(chip);
            goal.into_iter().chain(skills).collect()
        });
        Composer {
            files: files.collect(),
            skill: compose.skill().map(str::to_owned),
            model: self.model_chip(),
            mode: self.desk.mode().map(argentum_view::access::Mode::label),
            folder: self.here().to_owned(),
            plans: self.desk.plans_first(),
            numbers: self.numbers(),
            main: if live {
                "stop"
            } else if written || !listens {
                "send"
            } else {
                "talk"
            },
            ready: compose.is_ready() && !self.blind(),
            listens,
            dictates: match self.voice.ear() {
                Ear::Dictating(since) => Some(since),
                _ => None,
            },
            writes: self.voice.ear() == Ear::Writing,
            talks: self.voice.ear() == Ear::Live,
            slash,
            answers: self
                .open_question()
                .is_some_and(|asked| asked.count() == 1 && asked.shown().choices.is_empty()),
        }
    }

    fn open_question(&self) -> Option<&Asked> {
        self.desk.question().filter(|_| !self.live())
    }

    /// Writes the word for a goal, so that only what it is has to follow.
    fn choose_goal(&mut self) {
        if goal::asked(self.desk.compose.text()).is_some() {
            return self.submit_message(false);
        }
        self.desk.compose.write(&format!("{} ", goal::WORD));
        self.draft_written();
    }

    pub(crate) fn choose_skill(&mut self, name: &str) {
        // The slash only asked for the list.
        if self.desk.slashed().is_some() {
            self.desk.compose.write("");
        }
        self.desk.compose.choose_skill(Some(name.to_owned()));
        self.sheet = None;
        self.draft_written();
    }

    fn model_chip(&self) -> Model {
        let Some((profile, model)) = self.next_model() else {
            return Model {
                name: tr!("Choose a model").to_owned(),
                full: tr!("Choose a model").to_owned(),
                mark: "",
                level: String::new(),
            };
        };
        let mark = self.desk.maker(&profile, &model).map(|maker| maker.mark());
        let level = self.desk.thinking_of(&profile, &model);
        let thinks =
            level != ThinkingMode::Off && !self.desk.levels_of(&profile, &model).is_empty();
        Model {
            name: self.desk.short_name(&profile, &model, mark.is_some()),
            full: self.desk.name(&profile, &model),
            mark: mark.unwrap_or_default(),
            level: if thinks { say::thinking(level) } else { "" }.to_owned(),
        }
    }

    /// The numbers that were chosen for the line under the message.
    fn numbers(&self) -> Vec<Chip> {
        let on = |item: &str| self.is_shown("shown.status-bar") && self.is_shown(item);
        let chip = |id: &str, text: String, about: String| Chip {
            id: id.to_owned(),
            text,
            about,
            icon: "",
        };
        let prices = self.known.usage_settings();
        let currency = prices.map_or("$", |prices| prices.currency.as_str());
        let all = total(self.desk.side().used(), prices);
        let mut numbers = Vec::new();
        if on("bar.context_left")
            && let Some((used, Some(window))) = self.desk.meter()
        {
            numbers.push(chip(
                "context",
                tr!(
                    "{left} tokens left",
                    left = short(window.saturating_sub(used))
                ),
                tr!(
                    "Of {short} tokens the model can hold",
                    short = short(window)
                ),
            ));
        }
        if on("bar.cost")
            && let Some(cost) = all.cost
        {
            let cost = say::cost(currency, cost);
            let (text, about) = if all.partly {
                (
                    tr!("{cost} or more", cost),
                    tr!("Cost of this chat. Some models have no price."),
                )
            } else {
                (cost, tr!("Cost of this chat"))
            };
            numbers.push(chip("cost", text, about.to_owned()));
        }
        if on("bar.cache_hits") && all.tokens > 0 {
            numbers.push(chip(
                "cached",
                tr!("{percent}% from cache", percent = all.cached),
                tr!("Of what this chat sent").to_owned(),
            ));
        }
        if on("bar.limits")
            && let Some(line) = self.known.limits_line(seconds())
        {
            let provider = self.desk.profile().map(|profile| profile.label.clone());
            numbers.push(chip("limits", line, provider.unwrap_or_default()));
        }
        numbers
    }

    // Above the message box

    fn above(&self, rows: &mut Rows) {
        self.widget_bars(rows);
        if let Some(notice) = self.desk.notice() {
            let act = notice.act;
            rows.bar("notice", "triangle-alert", notice.text.clone())
                .with(|bar| bar.whole = true);
            if let Some(act) = act {
                rows.press("act", act.label(), Tone::Plain, "", move |phone| {
                    phone.help(act, None);
                });
            }
            rows.close(|phone| phone.desk.close_notice());
        }
        self.no_model(rows);
        if let Some(trouble) = self.voice.trouble() {
            rows.bar("voice", "triangle-alert", trouble.text.clone())
                .with(|bar| bar.whole = true);
            if let Some(fix) = trouble.fix {
                rows.press("fix", fix.label(), Tone::Plain, "", move |phone| {
                    phone.voice.close_trouble();
                    phone.fix_voice(fix);
                });
            }
            rows.close(|phone| phone.voice.close_trouble());
        }
        if let Some(row) = self.desk.elsewhere() {
            let (chat, name) = (row.id, row.name().to_owned());
            rows.bar("elsewhere", "message-circle", tr!("{name} needs you", name))
                .press("open", tr!("Open"), Tone::Plain, "", move |phone| {
                    phone.show_chat(chat);
                });
        }
        self.speaking(rows);
        if self.desk.writes_recap() || self.desk.recap().is_some() {
            let text = self.desk.recap().map(str::to_owned);
            let writes = text.is_none();
            let words = text.unwrap_or_else(|| tr!("Writing a recap").to_owned());
            rows.bar("recap", "clock", words).with(|bar| {
                bar.whole = true;
                bar.live = writes;
            });
            if !writes {
                rows.close(|phone| phone.desk.close_recap());
            }
        }
        self.goal_bar(rows);
        self.plan_bar(rows);
        if self.desk.has_plan() {
            rows.bar("ready", "list-checks", tr!("Plan ready")).press(
                "start",
                tr!("Start work"),
                Tone::Main,
                "",
                |phone| {
                    phone.desk.start_work(now_ms());
                },
            );
        }
        self.notes(rows);
        self.rewinds(rows);
        if let Some(why) = self.desk.compose.trouble() {
            rows.bar("files", "paperclip", why)
                .with(|bar| bar.whole = true)
                .close(|phone| phone.desk.compose.close_trouble());
        }
        if let Some((blind, why)) = self.desk.blind(&self.book) {
            rows.bar("pictures", "image", why)
                .with(|bar| bar.whole = true);
            if blind == Blind::Off {
                rows.press("on", tr!("Turn on"), Tone::Plain, "", |phone| {
                    phone.turn_module_on("module.images");
                });
            } else {
                rows.press("model", tr!("Choose a model"), Tone::Plain, "", |phone| {
                    phone.models();
                });
            }
        }
    }

    fn widget_bars(&self, rows: &mut Rows) {
        for (card, open, short) in self.widget_rows(&mut rows.deeds) {
            rows.bars.push(Bar {
                id: format!("widget:{}", card.id),
                icon: "layout-dashboard",
                text: card.title,
                end: if open { String::new() } else { short },
                open: Some(open),
                asks: card.asks,
                rows: card.rows,
                widget: true,
                ..Bar::default()
            });
        }
    }

    fn no_model(&self, rows: &mut Rows) {
        if !self.known.cannot_answer() {
            return;
        }
        let Some(profile) = self.known.selected() else {
            return;
        };
        if profile.id == DEFAULT_PROVIDER_ID {
            rows.bar("no-model", "plug", tr!("Connect a model to start"))
                .press("add", tr!("Connect"), Tone::Main, "", |phone| {
                    phone.go(Place::Models);
                });
        } else {
            let id = profile.id.clone();
            rows.bar(
                "no-model",
                "key",
                tr!("{name} has no key", name = profile.label),
            )
            .press("add", tr!("Add the key"), Tone::Main, "", move |phone| {
                phone.show_provider(&id);
            });
        }
    }

    fn plan_bar(&self, rows: &mut Rows) {
        let plan = self.desk.plan();
        let first = plan.iter().position(|step| !step.complete);
        let Some(now) = first.or(plan.len().checked_sub(1)) else {
            return;
        };
        let open = self.unfolded.contains(&"plan");
        let words = tr!(
            "Step {now} of {plan}: {title}",
            now = now + 1,
            plan = plan.len(),
            title = plan[now].title
        );
        let words = if open { tr!("Plan").to_owned() } else { words };
        rows.bar("plan", "list-checks", words)
            .folds("plan", open, |paper| self.plan_steps(paper));
    }

    pub(crate) fn plan_steps(&self, paper: &mut Paper) {
        let plan = self.desk.plan();
        let now = plan.iter().position(|step| !step.complete);
        for (ix, step) in plan.iter().enumerate() {
            let here = Some(ix) == now;
            let (icon, state) = match (step.complete, step.blocked) {
                (true, _) => ("check", tr!("Done")),
                (_, true) => ("dot-blocked", tr!("Blocked")),
                _ if here && self.live() => ("dot-live", tr!("Now")),
                _ if here => ("dot-here", tr!("Now")),
                _ => ("dot", tr!("Later")),
            };
            let row = Row::Words {
                bad: false,
                exact: false,
            };
            paper
                .row(format!("step:{ix}"), step.title.clone(), row)
                .icon(icon)
                .state(state)
                .tone(if here { "strong" } else { "quiet" });
        }
    }

    fn notes(&self, rows: &mut Rows) {
        let notes = self.desk.notes();
        let first = notes.iter().position(|note| note.into.is_none());
        for (ix, note) in notes.iter().enumerate() {
            let (id, joins) = (note.id, note.into.is_some());
            let when = if joins {
                tr!("At the next step")
            } else {
                tr!("After this run")
            };
            let files = (!note.files.is_empty()).then(|| {
                let count = note.files.len();
                count!(count, "{n} file", "{n} files")
            });
            let facts = [note.skill.clone(), files, Some(when.to_owned())];
            let facts: Vec<_> = facts.into_iter().flatten().collect();
            let line = note.text.lines().next().unwrap_or_default();
            rows.bar(
                &format!("note:{id}"),
                if joins { "message-circle" } else { "clock" },
                line,
            )
            .with(|bar| bar.more = facts.join(", "));
            if !joins && first == Some(ix) && !self.live() {
                rows.press("send", tr!("Send now"), Tone::Plain, "", |phone| {
                    phone.desk.send_waiting(now_ms());
                });
            }
            if !note.given {
                rows.press("edit", tr!("Edit"), Tone::Quiet, "pencil", move |phone| {
                    if !phone.desk.compose.files().is_empty() {
                        return phone.say(tr!("Send or remove the attached files first"));
                    }
                    if let Some(message) = phone.desk.take_note(id) {
                        phone.desk.compose.give_back(message);
                    }
                })
                .press("drop", tr!("Remove"), Tone::Quiet, "x", move |phone| {
                    phone.desk.take_note(id);
                });
            }
        }
    }

    fn rewinds(&self, rows: &mut Rows) {
        if let Some(at) = self.desk.rewriting() {
            let goes = match at.later {
                0 => String::new(),
                count => count!(
                    count,
                    "Takes back {n} later message",
                    "Takes back {n} later messages"
                ),
            };
            rows.bar("edits", "pencil", tr!("Editing a sent message"))
                .with(|bar| bar.more = goes)
                .press("stop", tr!("Stop editing"), Tone::Quiet, "x", |phone| {
                    phone.desk.stop_rewriting();
                });
            if !at.files.is_empty() {
                files_go(&at, rows);
            }
            return;
        }
        let Some(before) = self.desk.before().filter(|before| before.ix.is_none()) else {
            return;
        };
        let words = count!(
            before.messages,
            "{n} message taken back",
            "{n} messages taken back"
        );
        rows.bar("taken-back", "undo", words);
        if self.desk.can_bring_back() {
            rows.press("bring", tr!("Bring back"), Tone::Plain, "", |phone| {
                phone.desk.bring_back();
            });
        }
    }

    /// Files to restore. This is no approval.
    fn card_above(&self) -> Option<(Bar, HashMap<String, Deed>)> {
        let mut rows = Rows::default();
        if let Some(Back::Asks(files)) = self.desk.side().back() {
            self.asks_to_restore(files, &mut rows);
        }
        let bar = rows.bars.pop()?;
        Some((bar, rows.deeds))
    }

    fn asks_to_restore(&self, files: &[Earlier], rows: &mut Rows) {
        let (title, yes, no) = asks_back(files);
        let mut paper = Paper::new("restore", "");
        for file in files {
            paper.exact(file.path.clone()).note(loses(file));
        }
        let sections = paper.page.sections.into_iter();
        let lines = sections.flat_map(|section| section.rows).collect();
        rows.bar("restore", "undo", title)
            .with(|bar| {
                bar.whole = true;
                bar.rows = lines;
            })
            .press("yes", yes, Tone::Main, "", |phone| {
                phone.desk.answer_back(true);
            })
            .press("no", no, Tone::Plain, "", |phone| {
                phone.desk.answer_back(false);
            });
    }

    // The goal

    pub(crate) fn takes_goal(&self) -> bool {
        self.is_shown("shown.goal") && self.desk.ready() && !self.desk.is_busy()
    }

    fn goal_bar(&self, rows: &mut Rows) {
        if !self.is_shown("shown.goal") {
            return;
        }
        let Some(shown) = self.desk.goal_shown(now_ms()) else {
            return;
        };
        let open = self.unfolded.contains(&"goal");
        let icon = if shown.stand == Stand::Reached {
            "check"
        } else {
            "target"
        };
        // While it is worked on, the sign says enough and the goal has the whole line.
        let plain = shown.stand == Stand::Working && shown.word.is_none();
        let (text, more) = if plain {
            (shown.text.clone(), String::new())
        } else {
            (shown.name().to_owned(), shown.line().to_owned())
        };
        rows.bar("goal", icon, text).with(|bar| {
            bar.on_box = true;
            bar.end = shown.used.clone().unwrap_or_default();
            if open {
                // Opened, the whole goal stands below.
                shown.name().clone_into(&mut bar.text);
            } else {
                bar.more = more;
            }
        });
        goal_answers(&shown, rows);
        rows.folds("goal", open, |paper| self.goal_more(&shown, paper));
    }

    fn goal_more(&self, shown: &Shown, paper: &mut Paper) {
        paper.words(shown.text.clone());
        if let Some(word) = &shown.word {
            paper.words(word.said());
        }
        for fact in self.desk.goal_facts(now_ms()) {
            paper.fact(fact.name, fact.value);
        }
        for (ix, check) in self.desk.goal_checks().into_iter().enumerate() {
            let (icon, state) = match check.passes {
                None => ("dot", tr!("Not run yet")),
                Some(true) => ("check", tr!("Passed")),
                Some(false) => ("x", tr!("Failed")),
            };
            let row = Row::Fact {
                value: state.to_owned(),
            };
            paper
                .row(format!("goal-check:{ix}"), check.name, row)
                .icon(icon);
        }
        // While a run works for it, it can only be paused.
        if shown.stand == Stand::Working {
            return;
        }
        let back = shown.stand != Stand::Reached;
        let mut row = paper.row("goal-more", "", Row::Buttons { all: Vec::new() });
        if !self.desk.is_busy() {
            row = row.press("goal-edit", tr!("Edit goal"), Tone::Quiet, Self::write_goal);
        }
        row.press(
            "goal-remove",
            tr!("Remove goal"),
            Tone::Quiet,
            move |phone| {
                phone.remove_goal(back);
            },
        );
    }

    /// A goal that is not reached can come back.
    fn remove_goal(&mut self, back: bool) {
        let known = self.desk.open().zip(self.desk.goal().map(Aim::of));
        self.unfolded.retain(|name| *name != "goal");
        self.desk.remove_goal();
        if let Some((chat, aim)) = known.filter(|_| back) {
            self.say_with(tr!("Goal removed"), tr!("Undo"), move |phone| {
                if phone.desk.open() == Some(chat) && phone.desk.goal().is_none() {
                    phone.desk.return_goal(aim.clone());
                }
            });
        }
    }

    /// What the message "/goal" alone asks for.
    pub(crate) fn show_goal(&mut self) {
        if self.desk.goal().is_none() {
            self.write_goal();
        } else if !self.unfolded.contains(&"goal") {
            self.unfolded.push("goal");
        }
    }

    // The voice

    fn speaking(&self, rows: &mut Rows) {
        let live = self.voice.ear() == Ear::Live;
        let reads = self.voice.reading().is_some();
        if reads {
            rows.bar("speaking", "volume-2", tr!("Reading aloud"));
            rows.press("hush", tr!("Stop reading"), Tone::Plain, "", |phone| {
                phone.voice.stop_reading();
            });
        } else if live {
            rows.bar("speaking", "mic", tr!("Listening. Each sentence is sent"))
                .with(|bar| bar.live = true);
        }
        if live {
            rows.press("end", tr!("End talk"), Tone::Plain, "", |phone| {
                phone.voice.talk();
            });
        }
    }

    pub(crate) fn hear_voice(&mut self, report: &Report) {
        match self.voice.hear(report) {
            Some(Heard::Write(words)) => {
                self.desk.compose.add_words(&words);
                self.draft_written();
            }
            Some(Heard::StopRun) => {
                if self.live() {
                    self.desk.stop();
                }
            }
            Some(Heard::Tell(text)) => self.say(text),
            None => {}
        }
        // Over the chat lies a page, so nobody would see the row.
        if !self.pages.is_empty()
            && let Some(trouble) = self.voice.trouble()
        {
            let text = trouble.text.clone();
            self.voice.close_trouble();
            self.say(text);
        }
    }

    pub(crate) fn follow_voice(&mut self) {
        let listens = self.book.has_module("module.voice-input") && self.system.speech;
        let speaks = self.book.has_module("module.read-aloud") && self.system.speech;
        self.voice.allow(listens, speaks);
        self.voice.choose(self.known.voice());
        self.voice.watch(&self.desk);
        if let Some(text) = self.voice.to_send() {
            if !self.live() && self.desk.ready() && self.desk.model().is_none() {
                self.voice.close_ear();
                self.say(tr!("Choose a model first"));
            } else if self.desk.send(&text, now_ms()) {
                self.voice.sent();
            }
        }
    }

    pub(crate) fn dictate(&mut self) {
        if self.voice.ear() == Ear::Closed {
            self.desk.compose.listen();
        }
        self.voice.dictate(now_ms());
    }

    /// Ends what is being said or read, whichever it is.
    pub(crate) fn hush(&mut self) {
        if matches!(self.voice.ear(), Ear::Dictating(_) | Ear::Writing) {
            self.voice.close_ear();
        } else if self.voice.reading().is_some() {
            self.voice.stop_reading();
        } else if self.voice.ear() == Ear::Live {
            self.voice.close_ear();
        }
    }

    pub(crate) fn leave_voice(&mut self) {
        if let Ear::Dictating(since) = self.voice.ear() {
            self.voice.dictate(since);
        } else if self.voice.ear() == Ear::Live {
            self.voice.close_ear();
        }
        self.voice.stop_reading();
    }

    /// Reads an answer aloud, or stops when it is the one being read.
    pub(crate) fn read_aloud(&mut self, run: argentum_view::domain::RunId) {
        if self.voice.reading() == Some(Reading::Reply(run)) {
            return self.voice.stop_reading();
        }
        let row = self
            .desk
            .entries()
            .iter()
            .position(|entry| entry.run == run);
        let Some(turn) = row.and_then(|row| self.desk.turn(row)) else {
            return;
        };
        let said = turn.answer().and_then(|ix| match &turn.steps()[ix].1 {
            Step::Said { text, .. } => Some(turn.read(text)),
            _ => None,
        });
        if let Some(text) = said.filter(|text| !text.is_empty()) {
            self.voice.read(Reading::Reply(run), text);
        }
    }

    /// The answer that is read aloud now.
    pub(crate) fn reading(&self) -> Option<argentum_view::domain::RunId> {
        match self.voice.reading() {
            Some(Reading::Reply(run)) => Some(run),
            _ => None,
        }
    }

    fn fix_voice(&mut self, fix: Fix) {
        match fix {
            Fix::Microphone | Fix::Speech => {
                let kind = if fix == Fix::Microphone {
                    "microphone"
                } else {
                    "speech"
                };
                self.want(&serde_json::json!({ "kind": kind }));
            }
            Fix::Voice => self.go(Place::Voice),
        }
    }

    // What a number of the message box opens

    pub(crate) fn show_number(&mut self, id: &str) {
        if id != "limits" && self.tabs().contains(&Tab::Context) {
            self.show_panel(Some(Tab::Context));
        } else {
            self.go(Place::Usage);
        }
    }
}

/// Whether the files of a message that is rewritten go back to what they were.
fn files_go(at: &Rewriting, rows: &mut Rows) {
    let label = count!(at.files.len(), "Put the file back", "Put {n} files back");
    let names = at.files.iter().map(|file| {
        let name = name_of(&file.path).to_owned();
        if file.removes {
            tr!("{name} (removed)", name)
        } else {
            name
        }
    });
    let mut names = names.collect::<Vec<_>>().join(", ");
    if at.commands {
        names = format!("{names}\n{}", tr!("Changes made by commands stay."));
    }
    let on = at.with_files;
    rows.bar("files-go", "", label).with(|bar| {
        bar.more = names;
        bar.on = Some(on);
    });
    rows.does("files-go".into(), |phone, input| {
        phone.desk.rewrite_files(input.on());
    });
}

/// The one thing that is done most with a goal as it stands. The rest is behind the row.
fn goal_answers(shown: &Shown, rows: &mut Rows) {
    match (&shown.word, shown.stand) {
        (Some(Word::Reached(_) | Word::Passes), _) => {
            rows.press("yes", tr!("Confirm"), Tone::Main, "", |phone| {
                phone.desk.answer_goal(true, now_ms());
            })
            .press("no", tr!("Not yet"), Tone::Quiet, "", |phone| {
                phone.desk.answer_goal(false, now_ms());
            });
        }
        (_, Stand::Working) => {
            rows.press("pause", tr!("Pause goal"), Tone::Quiet, "pause", |phone| {
                phone.desk.pause_goal();
            });
        }
        (_, Stand::Reached) => {
            rows.press("remove", tr!("Remove goal"), Tone::Quiet, "x", |phone| {
                phone.remove_goal(false);
            });
        }
        (_, Stand::Waits | Stand::Paused) if shown.goes => {
            rows.press("on", tr!("Continue goal"), Tone::Quiet, "play", |phone| {
                phone.desk.go_on(now_ms());
            });
        }
        (_, Stand::Waits | Stand::Paused) => {}
    }
}
