// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The widgets of the project on a phone. Where a window has six places for them, a
//! phone has four: the list of chats, above the message, a new chat and the page beside
//! the chat, which also takes those of the status bar and those that float.

use std::collections::HashMap;

use argentum_view::{
    desk::{WIDGETS, in_short},
    domain::widgets::{
        DrawnPart, KeptWidget, WidgetAct, WidgetPlace, WidgetShape, WidgetSource, WidgetState,
        WidgetTone, figure_text, goes_on,
    },
    known::host,
    panel::Tab,
    say,
};
use serde::Serialize;
use tokio::time::Instant;

use crate::{
    Layer, Phone, SETTLES, now_ms,
    page::{Column, Deed, Line, Paper, Row, Tone},
    words::{Piece, Words},
};

/// The places a phone has for them.
const PLACES: [WidgetPlace; 4] = [
    WidgetPlace::Sidebar,
    WidgetPlace::AboveMessage,
    WidgetPlace::NewChat,
    WidgetPlace::SidePanel,
];

/// Where a widget stands here. A phone has no status bar and no window, so what belongs
/// there is in the side panel.
pub(crate) const fn place_here(place: WidgetPlace) -> WidgetPlace {
    match place {
        WidgetPlace::StatusBar | WidgetPlace::Floating => WidgetPlace::SidePanel,
        place => place,
    }
}

/// What the widgets of this phone remember while the app runs.
#[derive(Default)]
pub struct Widgets {
    folded: Vec<String>,
    /// Rows above the message that are open.
    opened: Vec<String>,
    /// Since when each of them asks for its yes.
    asks: HashMap<String, (WidgetSource, Instant)>,
    /// They are read again later.
    pub ticks: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Card {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub folded: bool,
    /// It wants a yes, so it wears the colors of approvals.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    pub rows: Vec<Line>,
}

/// How often a widget is read, in words.
fn often(kept: &KeptWidget) -> String {
    let every = kept.widget.reads_every().map(|seconds| match seconds {
        seconds if seconds % 3600 == 0 => count!(seconds / 3600, "every hour", "every {n} hours"),
        seconds if seconds % 60 == 0 => count!(seconds / 60, "every minute", "every {n} minutes"),
        seconds => count!(seconds, "every second", "every {n} seconds"),
    });
    match (kept.widget.after_reply, every) {
        (true, Some(every)) => tr!("When it opens, after each reply and {every}", every),
        (true, None) => tr!("When it opens and after each reply").to_owned(),
        (false, Some(every)) => tr!("When it opens and {every}", every),
        (false, None) => tr!("When it opens").to_owned(),
    }
}

fn plain(text: &str) -> Words {
    Words {
        text: text.to_owned(),
        parts: Vec::new(),
    }
}

/// One part of a widget as a row.
fn part(paper: &mut Paper, part: &DrawnPart, alone: bool) {
    let item = |text: &str, done: Option<bool>| Piece::Item {
        depth: 0,
        marker: String::new(),
        done,
        words: plain(text),
    };
    match part {
        DrawnPart::Text { text, tone } => {
            let id = paper.place("text");
            let row = Row::Words {
                bad: false,
                exact: false,
            };
            paper.row(id, text, row).tone(match tone {
                WidgetTone::Plain => "",
                WidgetTone::Strong => "strong",
                WidgetTone::Quiet => "quiet",
            });
        }
        DrawnPart::Value { label, value, note } if !alone && note.is_empty() && goes_on(label) => {
            let id = paper.place("value");
            let row = Row::Words {
                bad: false,
                exact: false,
            };
            paper.row(id, figure_text(label, value), row);
        }
        DrawnPart::Value { label, value, note } => {
            let value = value.clone();
            let id = paper.place("value");
            let row = if alone {
                Row::Figure { value }
            } else {
                Row::Fact { value }
            };
            paper.row(id, label, row).note(note);
        }
        DrawnPart::Progress {
            label,
            value,
            share,
        } => {
            let id = paper.place("progress");
            let row = Row::Bar {
                part: share.map(u32::from),
                shown: value.clone(),
                all: Vec::new(),
            };
            paper.row(id, label, row);
        }
        DrawnPart::List { items } => {
            for text in items {
                paper.piece(item(text, None));
            }
        }
        DrawnPart::Checklist { items } => {
            for (text, done) in items {
                paper.piece(item(text, Some(*done)));
            }
        }
        DrawnPart::Table { columns, rows } => {
            let all = |cells: &[String]| cells.iter().map(|cell| plain(cell)).collect();
            paper.piece(Piece::Table {
                align: vec![0; columns.len()],
                head: all(columns),
                rows: rows.iter().map(|row| all(row)).collect(),
            });
        }
        DrawnPart::Chart {
            shape,
            label,
            points,
            unit,
        } => {
            let number = |text: &String| text.parse::<f64>().unwrap_or(0.).max(0.);
            let most = points.iter().map(|(_, value)| number(value));
            let most = most.fold(0., f64::max);
            let columns = points.iter().map(|(name, value)| Column {
                label: name.clone(),
                about: format!("{name}: {value}{unit}"),
                height: if most > 0. {
                    (number(value) / most * 1000.).round() as u32
                } else {
                    0
                },
                second: 0,
            });
            let row = Row::Chart {
                columns: columns.collect(),
                top: points
                    .iter()
                    .max_by(|(_, a), (_, b)| number(a).total_cmp(&number(b)))
                    .map_or_else(String::new, |(_, value)| format!("{value}{unit}")),
                names: Vec::new(),
                at: None,
                line: *shape == WidgetShape::Line,
            };
            let id = paper.place("chart");
            paper.row(id, label, row);
        }
        DrawnPart::Button { .. } => {}
    }
}

impl Phone {
    fn has_widgets(&self) -> bool {
        self.book.has_module(WIDGETS)
    }

    /// The widgets that stand in one of the four places of a phone.
    fn widgets_in(&self, place: WidgetPlace) -> impl Iterator<Item = &KeptWidget> {
        let here = move |kept: &&KeptWidget| place_here(kept.widget.place) == place;
        let shown = self.has_widgets();
        self.desk
            .widgets()
            .iter()
            .filter(here)
            .filter(move |_| shown)
    }

    pub(crate) fn has_widgets_in_panel(&self) -> bool {
        self.widgets_in(WidgetPlace::SidePanel).next().is_some()
    }

    /// Those that can be seen now. Only they are read.
    fn seen_widgets(&self) -> Vec<String> {
        if !self.desk.ready() || !self.front {
            return Vec::new();
        }
        let panel = self.pages.last().is_some_and(|page| page.name == "panel");
        let shown = |place| match place {
            WidgetPlace::Sidebar => self.pages.is_empty(),
            WidgetPlace::AboveMessage => self.pages.is_empty(),
            WidgetPlace::NewChat => self.pages.is_empty() && self.desk.is_home(),
            _ => panel && self.desk.side().tab() == Some(Tab::Widgets),
        };
        let folded = |id: &String| self.widgets.folded.contains(id);
        let seen = PLACES.into_iter().filter(|place| shown(*place));
        let seen = seen.flat_map(|place| {
            let folds = place != WidgetPlace::AboveMessage;
            let kept = self.widgets_in(place).map(|kept| &kept.widget.id);
            kept.filter(move |id| !folds || !folded(id)).cloned()
        });
        seen.collect()
    }

    /// Reads what can be seen when it is due, and says what an agent changed.
    pub(crate) fn follow_widgets(&mut self) {
        if let Some(change) = self.desk.take_widget_change() {
            let name = &change.title;
            let words = match (&change.before, change.gone) {
                (_, true) => tr!("{name} removed", name),
                (Some(_), _) => tr!("{name} changed", name),
                (None, _) => tr!("{name} added", name),
            };
            let (id, before) = (change.id, change.before);
            self.say_with(words, tr!("Undo"), move |phone| match &before {
                Some(kept) => phone.desk.save_widget((**kept).clone()),
                None => drop(phone.desk.remove_widget(&id)),
            });
        }
        let seen = self.seen_widgets();
        for id in &seen {
            let reading = self.desk.widget_shows(id);
            let asks = reading.is_some_and(|reading| reading.state == WidgetState::Asks);
            let kept = self.desk.widget(id).filter(|_| asks);
            match kept.and_then(|kept| kept.widget.source.clone()) {
                Some(source) => {
                    let known = self.widgets.asks.get(id);
                    if known.is_none_or(|(known, _)| *known != source) {
                        let asked = (source, Instant::now());
                        self.widgets.asks.insert(id.clone(), asked);
                    }
                }
                None => drop(self.widgets.asks.remove(id)),
            }
        }
        self.widgets.ticks = self.desk.read_widgets(&seen, now_ms());
    }

    fn press_widget(&mut self, act: &WidgetAct) {
        match act {
            WidgetAct::Say(text) => {
                self.close_all();
                self.put_words(text);
            }
            WidgetAct::File(path) => {
                if !self.is_shown("shown.files") {
                    self.turn_on("shown.files");
                }
                self.desk.look_into(Some(&path.replace('\\', "/")));
                self.show_panel(Some(Tab::Files));
            }
            WidgetAct::Page(address) => self.open_address(address),
        }
    }

    /// Adds words to the message, after what is there.
    pub(crate) fn put_words(&mut self, text: &str) {
        let before = self.desk.compose.text().trim_end();
        let gap = if before.is_empty() { "" } else { "\n\n" };
        let text = format!("{before}{gap}{text}");
        self.desk.compose.write(&text);
        self.draft_written();
    }

    fn body(&self, paper: &mut Paper, kept: &KeptWidget) {
        let id = kept.widget.id.clone();
        let Some(reading) = self.desk.widget_shows(&id) else {
            return paper.waits();
        };
        match &reading.state {
            WidgetState::Asks => self.widget_asks(paper, kept),
            WidgetState::Off(why) => drop(paper.words(why)),
            WidgetState::Failed(why) => {
                let again = format!("widget:{id}:again");
                paper
                    .words(why)
                    .press(again, tr!("Try again"), Tone::Quiet, move |phone| {
                        phone.desk.read_widget(&id, now_ms())
                    });
            }
            WidgetState::Ready => {
                let parts = &reading.parts;
                let figure = |part: &&DrawnPart| matches!(part, DrawnPart::Value { .. });
                let alone = parts.iter().filter(figure).count() == 1
                    && matches!(parts[0], DrawnPart::Value { .. })
                    && kept.widget.place != WidgetPlace::AboveMessage;
                for one in parts {
                    part(paper, one, alone);
                }
                let buttons = parts.iter().enumerate().filter_map(|(ix, one)| match one {
                    DrawnPart::Button { label, act } => Some((ix, label, act.clone())),
                    _ => None,
                });
                let buttons: Vec<_> = buttons.collect();
                if !buttons.is_empty() {
                    let mut row = paper.row(
                        format!("widget:{id}:buttons"),
                        "",
                        Row::Buttons { all: Vec::new() },
                    );
                    for (ix, label, act) in buttons {
                        let press = format!("widget:{id}:{ix}");
                        row = row.press(press, label, Tone::Plain, move |phone| {
                            phone.press_widget(&act);
                        });
                    }
                }
                if parts.is_empty() {
                    paper.words(tr!("Nothing to show"));
                }
                let missing = reading.missing.join(", ");
                if !missing.is_empty() {
                    paper.words(tr!("Not found: {missing}", missing));
                }
            }
        }
    }

    /// It wants to run a command or read a page. The whole of it stands there.
    fn widget_asks(&self, paper: &mut Paper, kept: &KeptWidget) {
        let id = kept.widget.id.clone();
        let Some(source) = &kept.widget.source else {
            return;
        };
        let (what, covers) = match source {
            WidgetSource::Command(_) => (
                tr!("Runs a command"),
                tr!("Exactly this command in this project").to_owned(),
            ),
            WidgetSource::Page(address) => {
                let host = host(address).unwrap_or(address.as_str());
                let covers = tr!("Allows every page of {host} in this project", host);
                (tr!("Reads a page"), covers)
            }
            // These two need no yes.
            WidgetSource::File(_) | WidgetSource::Argentum => return,
        };
        paper.words(what);
        paper.exact(source.words());
        paper.words(often(kept));
        paper.button(
            format!("widget:{id}:allow"),
            covers,
            tr!("Always allow"),
            Tone::Main,
            move |phone| {
                let asked = phone.widgets.asks.get(&id);
                if asked.is_some_and(|(_, since)| since.elapsed() >= SETTLES) {
                    phone.desk.allow_widget(&id);
                }
            },
        );
    }

    fn card(&self, kept: &KeptWidget, deeds: &mut HashMap<String, Deed>) -> Card {
        let id = &kept.widget.id;
        let folded = self.widgets.folded.contains(id);
        let mut paper = Paper::new("widget", "");
        if !folded {
            self.body(&mut paper, kept);
        }
        let (own, menu) = (id.clone(), id.clone());
        paper.acts_alone(format!("widget:{id}"), move |phone| {
            let folded = &mut phone.widgets.folded;
            match folded.iter().position(|one| *one == own) {
                Some(ix) => drop(folded.remove(ix)),
                None => folded.push(own.clone()),
            }
        });
        paper.acts_alone(format!("widget:{id}:menu"), move |phone| {
            phone.widget_menu(&menu);
        });
        deeds.extend(paper.deeds);
        let reading = self.desk.widget_shows(id);
        Card {
            id: id.clone(),
            title: kept.widget.title.clone(),
            folded,
            asks: !folded && reading.is_some_and(|reading| reading.state == WidgetState::Asks),
            rows: paper
                .page
                .sections
                .into_iter()
                .flat_map(|section| section.rows)
                .collect(),
        }
    }

    pub(crate) fn cards(&self, place: WidgetPlace, deeds: &mut HashMap<String, Deed>) -> Vec<Card> {
        self.widgets_in(place)
            .map(|kept| self.card(kept, deeds))
            .collect()
    }

    /// The rows above the message: closed ones say the most important thing.
    pub(crate) fn widget_rows(
        &self,
        deeds: &mut HashMap<String, Deed>,
    ) -> Vec<(Card, bool, String)> {
        let rows = self.widgets_in(WidgetPlace::AboveMessage).map(|kept| {
            let id = kept.widget.id.clone();
            let reading = self.desk.widget_shows(&id);
            let asks = reading.is_some_and(|reading| reading.state == WidgetState::Asks);
            let open = asks || self.widgets.opened.contains(&id);
            let short = match reading.map(|reading| (&reading.state, &reading.parts)) {
                Some((WidgetState::Ready, parts)) => in_short(parts),
                Some((WidgetState::Off(why) | WidgetState::Failed(why), _)) => why.clone(),
                _ => String::new(),
            };
            let mut card = self.card(kept, deeds);
            if !open {
                card.rows.clear();
            }
            deeds.insert(
                format!("widget:{id}"),
                std::rc::Rc::new(move |phone: &mut Phone, _| {
                    let opened = &mut phone.widgets.opened;
                    match opened.iter().position(|one| *one == id) {
                        Some(ix) => drop(opened.remove(ix)),
                        None => opened.push(id.clone()),
                    }
                }),
            );
            (card, open, short)
        });
        rows.collect()
    }

    pub(crate) fn widget_menu(&mut self, id: &str) {
        let id = id.to_owned();
        self.show_sheet("widget", move |phone, layer| phone.widget_page(&id, layer));
    }

    fn widget_page(&self, id: &str, layer: &Layer) -> Option<Paper> {
        let kept = self.desk.widget(id)?;
        let widget = &kept.widget;
        let mut paper = Paper::new("widget", widget.title.clone());
        let own = || id.to_owned();
        let place = place_here(widget.place);
        if layer.is_open("moves") {
            paper.page.name = "widget-moves".into();
            paper.page.title = tr!("Move to").to_owned();
            for to in PLACES {
                let id = own();
                paper
                    .open(to.id(), say::widget_place(to), "", move |phone| {
                        phone.desk.move_widget(&id, to, None, None);
                        phone.sheet = None;
                    })
                    .chosen(to == place);
            }
            return Some(paper);
        }
        paper
            .open("move", tr!("Move to"), say::widget_place(place), |phone| {
                phone.unfold("moves");
            })
            .icon("arrow-right-left");
        let mut others = self.widgets_in(place).map(|other| &other.widget.id);
        let before = others.by_ref().take_while(|other| *other != id).last();
        if let Some(before) = before.cloned() {
            let (id, place) = (own(), widget.place);
            paper
                .open("up", tr!("Move up"), "", move |phone| {
                    phone.desk.move_widget(&id, place, Some(&before), None);
                    phone.sheet = None;
                })
                .at_once()
                .icon("arrow-up");
        }
        if widget.source.is_some() {
            let id = own();
            paper
                .open("read", tr!("Refresh"), "", move |phone| {
                    phone.desk.read_widget(&id, now_ms());
                    phone.sheet = None;
                })
                .at_once()
                .icon("refresh");
        }
        let (id, everywhere) = (own(), kept.project.is_none());
        paper
            .switch(
                "everywhere",
                tr!("Show in every project"),
                everywhere,
                move |phone, on| phone.desk.show_widget_everywhere(&id, on),
            )
            .icon("folder");
        let made = kept.chat.and_then(|chat| {
            let name = self.desk.row(chat)?.name().to_owned();
            Some((chat, name))
        });
        if let Some((chat, name)) = made {
            paper
                .open("chat", tr!("Made in {name}", name), "", move |phone| {
                    phone.show_chat(chat);
                })
                .icon("message-circle");
        }
        let id = own();
        paper
            .open("remove", tr!("Remove"), "", move |phone| {
                phone.sheet = None;
                phone.take_widget_away(&id);
            })
            .at_once()
            .icon("trash");
        Some(paper)
    }

    pub(crate) fn take_widget_away(&mut self, id: &str) {
        if let Some(kept) = self.desk.remove_widget(id) {
            let words = tr!("{name} removed", name = kept.widget.title);
            self.say_with(words, tr!("Undo"), move |phone| {
                phone.desk.save_widget(kept.clone());
            });
        }
    }
}
