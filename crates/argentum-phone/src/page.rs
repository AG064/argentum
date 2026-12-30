// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A page as titled groups of rows. The settings, the Marketplace, the lists that open
//! from below and the first start are all made of the same few rows, so the screen draws
//! each kind once.

use std::{collections::HashMap, rc::Rc};

use argentum_view::takes::Takes;
use serde::{Deserialize, Serialize};

use crate::Phone;

/// What a person did with a row. It may be a key that was typed, so it is never printed.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Input {
    Press,
    On(bool),
    /// The place of a choice, an amount or a number of steps.
    Number(i64),
    /// What stands in a field. It was left, or its button was pressed.
    Is(String),
    /// The same while it is still written.
    Types(String),
}

impl Input {
    pub fn text(&self) -> &str {
        match self {
            Self::Is(text) | Self::Types(text) => text,
            _ => "",
        }
    }

    pub fn number(&self) -> i64 {
        match self {
            Self::Number(number) => *number,
            _ => 0,
        }
    }

    pub fn on(&self) -> bool {
        matches!(self, Self::On(true))
    }

    /// Whether a field still has the keyboard.
    pub const fn is_typing(&self) -> bool {
        matches!(self, Self::Types(_))
    }
}

pub type Deed = Rc<dyn Fn(&mut Phone, &Input)>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tone {
    #[default]
    Plain,
    /// The one thing the page is for.
    Main,
    /// Takes something away for good.
    Removes,
    Quiet,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Press {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "is_plain")]
    pub tone: Tone,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub icon: &'static str,
    /// What is read out in place of the label, where the label alone says too little.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
}

fn is_plain(tone: &Tone) -> bool {
    *tone == Tone::Plain
}

/// What a model takes in, as small icons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Inputs {
    pub icons: Vec<&'static str>,
    /// The same in words, read out in their place.
    pub words: String,
}

impl From<Takes> for Inputs {
    fn from(takes: Takes) -> Self {
        Self {
            icons: takes.icons,
            words: takes.words,
        }
    }
}

/// A theme as a small picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Swatch {
    pub name: String,
    /// The canvas, the panels, the message box, the text and the accent.
    pub colors: [String; 5],
    /// Light behind it, in the four corners.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
}

/// A number that says what it counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Count {
    pub label: &'static str,
    pub value: String,
    /// What of, or which part of it.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub note: &'static str,
}

/// One bar of a chart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Column {
    /// What stands under it, where there is room.
    pub label: String,
    /// What it stands for, in words and whole.
    pub about: String,
    /// The height in thousandths of the highest.
    pub height: u32,
    /// How much of the height has the second colour, in thousandths of the highest too.
    #[serde(skip_serializing_if = "is_none")]
    pub second: u32,
}

const fn is_flat(depth: &u8) -> bool {
    *depth == 0
}

const fn is_none(number: &u32) -> bool {
    *number == 0
}

/// One part of a whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Share {
    pub label: String,
    pub shown: String,
    /// In thousandths of the whole.
    pub part: u32,
    /// The name of its colour.
    pub color: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Row {
    Switch {
        on: bool,
    },
    Choice {
        #[serde(skip_serializing_if = "Option::is_none")]
        chosen: Option<usize>,
        options: Vec<String>,
    },
    Slider {
        min: i64,
        max: i64,
        step: i64,
        now: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        usual: Option<i64>,
        shown: String,
    },
    /// An amount with two buttons, that can also be typed.
    Stepper {
        shown: String,
        /// Nothing was chosen, so this is what counts instead.
        empty: bool,
        text: String,
    },
    Text {
        text: String,
        example: String,
        /// It is a key: it is never shown, and the keyboard learns nothing from it.
        secret: bool,
        /// Only digits belong here.
        number: bool,
        lines: u8,
        /// Every letter counts, not only what stands there at the end.
        live: bool,
    },
    /// Opens a page or a list.
    Open {
        shown: String,
        #[serde(skip_serializing_if = "is_false")]
        chosen: bool,
        /// It opens rows under itself, and whether they are open.
        #[serde(skip_serializing_if = "Option::is_none")]
        open: Option<bool>,
        /// It does its work at once. Without this it leads to more, and has an arrow.
        #[serde(skip_serializing_if = "is_false")]
        acts: bool,
        /// Lines a change added and took away.
        #[serde(skip_serializing_if = "is_none")]
        added: u32,
        #[serde(skip_serializing_if = "is_none")]
        removed: u32,
    },
    /// A line with a button at its end, or several.
    Buttons {
        all: Vec<Press>,
    },
    Fact {
        value: String,
    },
    /// One number that is the point of it all.
    Figure {
        value: String,
    },
    /// A step of a run: how long it took, and its place in the whole.
    Step {
        shown: String,
        /// In thousandths of the whole.
        from: u32,
        width: u32,
        color: &'static str,
    },
    /// How much of something is used, or how far something is.
    Bar {
        /// In thousandths. Nothing while it is not known how much there is.
        #[serde(skip_serializing_if = "Option::is_none")]
        part: Option<u32>,
        shown: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        all: Vec<Press>,
    },
    Words {
        /// It says that something went wrong.
        bad: bool,
        /// Stands as it is, like a command.
        exact: bool,
    },
    Themes {
        #[serde(skip_serializing_if = "Option::is_none")]
        chosen: Option<usize>,
        all: Vec<Swatch>,
        /// A picture leads to the page of its theme. Without it, it is a choice.
        #[serde(skip_serializing_if = "is_false")]
        opens: bool,
    },
    /// A color, some that go with the others, and any other one.
    Color {
        color: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        choices: Vec<String>,
    },
    /// Some numbers side by side.
    Counts {
        all: Vec<Count>,
    },
    Chart {
        columns: Vec<Column>,
        /// How much the highest one is.
        #[serde(skip_serializing_if = "String::is_empty")]
        top: String,
        /// What the two colors of a column stand for, from the top.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        names: Vec<&'static str>,
        /// The column that is looked at until another one is touched.
        #[serde(skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
        /// A line through the points in place of columns.
        #[serde(skip_serializing_if = "is_false")]
        line: bool,
    },
    /// What a whole is made of: a strip, and its parts by name.
    Shares {
        all: Vec<Share>,
    },
    /// A picture whose bytes are asked for by the name of the row.
    Picture,
    /// Code, a text or a diff.
    Piece {
        piece: crate::words::Piece,
    },
    /// A row that is still being asked for.
    Waits,
}

fn is_false(is: &bool) -> bool {
    !is
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Line {
    pub id: String,
    pub label: String,
    /// The second line.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// The mark of a provider or of whoever made a model.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub mark: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<Inputs>,
    /// What the icon stands for, read out with the row.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub tone: &'static str,
    #[serde(skip_serializing_if = "is_flat")]
    pub depth: u8,
    /// Why what was typed was not taken.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub refused: String,
    /// A button at the end of the row beside what it does itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub more: Option<Press>,
    #[serde(flatten)]
    pub row: Row,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Section {
    pub title: String,
    /// The project the group counts for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub only: String,
    /// What its numbers count, or since when.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub counts: String,
    pub rows: Vec<Line>,
}

/// The field of a side question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Write {
    /// How often something was sent. The field is empty again each time.
    pub turned: usize,
    pub hint: String,
    /// An answer is on its way, so the button stops it.
    pub works: bool,
    pub ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Page {
    /// Tells pages apart, so the screen knows when to start at the top.
    pub name: String,
    pub title: String,
    /// What it is about, under the title.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// The picture of what it is about.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// What it takes in, when it is a model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes: Option<Inputs>,
    /// It asks for access, so it has the colors no theme can change.
    #[serde(skip_serializing_if = "is_false")]
    pub trust: bool,
    /// What is searched for here, on a page that can be searched.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub find: Option<String>,
    /// What the search field says while it is empty.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub finds: String,
    /// Something that did not work.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub trouble: String,
    pub sections: Vec<Section>,
    /// Widgets, each under its own name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<crate::widgets::Card>,
    /// Something is written at the lower edge, as in a chat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub write: Option<Write>,
    /// Buttons at the lower edge.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub foot: Vec<Press>,
    /// How far the first start is: this step of so many.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<(usize, usize)>,
}

/// A page while it is written, with what each of its rows does.
#[derive(Default)]
pub struct Paper {
    pub page: Page,
    pub deeds: HashMap<String, Deed>,
}

impl Paper {
    pub fn new(name: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            page: Page {
                name: name.into(),
                title: title.into(),
                ..Page::default()
            },
            deeds: HashMap::new(),
        }
    }

    pub fn section(&mut self, title: impl Into<String>) -> &mut Self {
        self.page.sections.push(Section {
            title: title.into(),
            ..Section::default()
        });
        self
    }

    /// The page can be searched.
    pub fn finds(&mut self, hint: &str) {
        self.page.find = Some(String::new());
        hint.clone_into(&mut self.page.finds);
    }

    /// Something can be written at the lower edge.
    pub fn writes(
        &mut self,
        write: Write,
        send: impl Fn(&mut Phone) + 'static,
        stop: impl Fn(&mut Phone) + 'static,
    ) {
        self.page.write = Some(write);
        self.deeds.insert(
            "write".into(),
            Rc::new(|phone, input| {
                if let Some(layer) = phone.top() {
                    layer.typed.insert("write".into(), input.text().to_owned());
                }
            }),
        );
        self.acts_alone("write:send", send);
        self.acts_alone("write:stop", stop);
    }

    /// The last group counts for this project alone.
    pub fn only(&mut self, project: &str) {
        if let Some(section) = self.page.sections.last_mut() {
            section.only = project.to_owned();
        }
    }

    /// What the numbers of the last group count, or since when.
    pub fn counts(&mut self, what: &str) -> &mut Self {
        if let Some(section) = self.page.sections.last_mut() {
            what.clone_into(&mut section.counts);
        }
        self
    }

    /// The page without the groups that have nothing in them.
    pub fn done(mut self) -> Self {
        self.page
            .sections
            .retain(|section| !section.rows.is_empty());
        self
    }

    fn line(&mut self, line: Line) -> Last<'_> {
        if self.page.sections.is_empty() {
            self.section("");
        }
        let section = self.page.sections.last_mut().expect("there is one");
        section.rows.push(line);
        Last {
            line: section.rows.last_mut().expect("just written"),
            deeds: &mut self.deeds,
        }
    }

    pub fn row(&mut self, id: impl Into<String>, label: impl Into<String>, row: Row) -> Last<'_> {
        self.line(Line {
            takes: None,
            id: id.into(),
            label: label.into(),
            note: String::new(),
            icon: String::new(),
            mark: String::new(),
            state: String::new(),
            tone: "",
            depth: 0,
            refused: String::new(),
            more: None,
            row,
        })
    }

    pub fn acts(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        row: Row,
        deed: impl Fn(&mut Phone, &Input) + 'static,
    ) -> Last<'_> {
        let id = id.into();
        self.deeds.insert(id.clone(), Rc::new(deed));
        self.row(id, label, row)
    }

    /// A row that opens others under itself, and whether they are open.
    pub fn fold(&mut self, layer: &crate::Layer, name: &str, label: &str, shown: &str) -> bool {
        let open = layer.is_open(name);
        let group = name.to_owned();
        self.open(format!("fold:{name}"), label, shown, move |phone| {
            phone.unfold(&group);
        })
        .folds(open);
        open
    }

    /// Something to press that is no row of the page.
    pub fn acts_alone(&mut self, id: impl Into<String>, deed: impl Fn(&mut Phone) + 'static) {
        self.deeds
            .insert(id.into(), Rc::new(move |phone, _| deed(phone)));
    }

    pub fn open(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        shown: impl Into<String>,
        deed: impl Fn(&mut Phone) + 'static,
    ) -> Last<'_> {
        let row = Row::Open {
            shown: shown.into(),
            chosen: false,
            open: None,
            acts: false,
            added: 0,
            removed: 0,
        };
        self.acts(id, label, row, move |phone, _| deed(phone))
    }

    pub fn switch(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        on: bool,
        deed: impl Fn(&mut Phone, bool) + 'static,
    ) -> Last<'_> {
        self.acts(id, label, Row::Switch { on }, move |phone, input| {
            deed(phone, input.on());
        })
    }

    pub fn fact(&mut self, label: impl Into<String>, value: impl Into<String>) -> Last<'_> {
        let label = label.into();
        let row = Row::Fact {
            value: value.into(),
        };
        self.row(format!("fact:{label}"), label, row)
    }

    pub fn words(&mut self, text: impl Into<String>) -> Last<'_> {
        let text = text.into();
        let row = Row::Words {
            bad: false,
            exact: false,
        };
        let id = self.place("words");
        self.row(id, text, row)
    }

    /// A line that says that something went wrong.
    pub fn trouble(&mut self, text: impl Into<String>) -> Last<'_> {
        let last = self.words(text);
        if let Row::Words { bad, .. } = &mut last.line.row {
            *bad = true;
        }
        last
    }

    /// A command, an address or a file, as it is.
    pub fn exact(&mut self, text: impl Into<String>) -> Last<'_> {
        let last = self.words(text);
        if let Row::Words { exact, .. } = &mut last.line.row {
            *exact = true;
        }
        last
    }

    pub fn piece(&mut self, piece: crate::words::Piece) -> Last<'_> {
        let id = self.place("piece");
        self.row(id, "", Row::Piece { piece })
    }

    pub fn waits(&mut self) {
        let id = self.place("waits");
        self.row(id, "", Row::Waits);
    }

    /// A picture, with the words that are read out in its place.
    pub fn picture(&mut self, id: &str, name: &str) {
        self.row(id, name, Row::Picture);
    }

    /// A field. What it does learns every letter.
    pub fn field(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        text: impl Into<String>,
        example: impl Into<String>,
    ) -> Last<'_> {
        let id = id.into();
        let field = id.clone();
        let row = Row::Text {
            text: text.into(),
            example: example.into(),
            secret: false,
            number: false,
            lines: 1,
            live: true,
        };
        self.acts(id, label, row, move |phone, input| {
            if let Some(layer) = phone.top() {
                layer.typed.insert(field.clone(), input.text().to_owned());
            }
        })
    }

    /// A name for a row without one of its own.
    pub fn place(&self, kind: &str) -> String {
        let rows = self.page.sections.last().map_or(0, |last| last.rows.len());
        format!("{kind}:{}.{rows}", self.page.sections.len())
    }

    /// A button with a line of its own.
    pub fn button(
        &mut self,
        id: impl Into<String>,
        label: impl Into<String>,
        press: impl Into<String>,
        tone: Tone,
        deed: impl Fn(&mut Phone) + 'static,
    ) -> Last<'_> {
        let id = id.into();
        let row = self.row(format!("{id}:row"), label, Row::Buttons { all: Vec::new() });
        row.press(id, press, tone, deed)
    }

    pub fn foot(
        &mut self,
        id: &str,
        label: impl Into<String>,
        tone: Tone,
        deed: impl Fn(&mut Phone) + 'static,
    ) {
        self.deeds
            .insert(id.to_owned(), Rc::new(move |phone, _| deed(phone)));
        self.page.foot.push(Press {
            id: id.to_owned(),
            label: label.into(),
            tone,
            icon: "",
            about: String::new(),
        });
    }
}

/// The row that was just written, to add to it.
pub struct Last<'a> {
    line: &'a mut Line,
    deeds: &'a mut HashMap<String, Deed>,
}

impl Last<'_> {
    pub fn note(self, note: impl Into<String>) -> Self {
        self.line.note = note.into();
        self
    }

    pub fn icon(self, icon: &str) -> Self {
        icon.clone_into(&mut self.line.icon);
        self
    }

    pub fn mark(self, mark: &str) -> Self {
        mark.clone_into(&mut self.line.mark);
        self
    }

    /// What a model takes in, before its note.
    pub fn takes(self, takes: Option<Takes>) -> Self {
        if takes.as_ref().is_some_and(|takes| takes.unsure) {
            let note = std::mem::take(&mut self.line.note);
            let unsure = tr!("Pictures not known").to_owned();
            let all = [unsure, note].into_iter().filter(|one| !one.is_empty());
            self.line.note = all.collect::<Vec<_>>().join(", ");
        }
        self.line.takes = takes.map(Inputs::from);
        self
    }

    /// It is one of several to choose from.
    pub fn chosen(self, is: bool) -> Self {
        if let Row::Open { chosen, acts, .. } = &mut self.line.row {
            *chosen = is;
            *acts = true;
        }
        self
    }

    /// How many lines a change added and took away.
    pub fn lines(self, (plus, minus): (u32, u32)) -> Self {
        if let Row::Open { added, removed, .. } = &mut self.line.row {
            (*added, *removed) = (plus, minus);
        }
        self
    }

    /// It does its work at once and leads to no other list or page.
    pub fn at_once(self) -> Self {
        if let Row::Open { acts, .. } = &mut self.line.row {
            *acts = true;
        }
        self
    }

    /// It opens rows under itself.
    pub fn folds(self, is: bool) -> Self {
        if let Row::Open { open, .. } = &mut self.line.row {
            *open = Some(is);
        }
        self
    }

    /// It stands under a row above, this many steps in.
    pub fn deep(self, depth: usize) -> Self {
        self.line.depth = u8::try_from(depth).unwrap_or(u8::MAX);
        self
    }

    /// What its picture means, for those who hear the page.
    pub fn state(self, state: impl Into<String>) -> Self {
        self.line.state = state.into();
        self
    }

    /// How words stand out: strong or quiet.
    pub fn tone(self, tone: &'static str) -> Self {
        self.line.tone = tone;
        self
    }

    /// A field with room for more than one line.
    pub fn tall(self, count: u8) -> Self {
        if let Row::Text { lines, .. } = &mut self.line.row {
            *lines = count;
        }
        self
    }

    /// A field for a key. What it holds is never shown and never sent back.
    pub fn hidden(self) -> Self {
        if let Row::Text { text, secret, .. } = &mut self.line.row {
            text.clear();
            *secret = true;
        }
        self
    }

    /// A field for a number.
    pub fn digits(self) -> Self {
        if let Row::Text { number, .. } = &mut self.line.row {
            *number = true;
        }
        self
    }

    /// One more button at the end of the row.
    pub fn press(
        self,
        id: impl Into<String>,
        label: impl Into<String>,
        tone: Tone,
        deed: impl Fn(&mut Phone) + 'static,
    ) -> Self {
        let id = id.into();
        self.deeds
            .insert(id.clone(), Rc::new(move |phone, _| deed(phone)));
        let press = Press {
            id,
            label: label.into(),
            tone,
            icon: "",
            about: String::new(),
        };
        match &mut self.line.row {
            Row::Buttons { all } | Row::Bar { all, .. } => all.push(press),
            _ => self.line.more = Some(press),
        }
        self
    }

    fn last_press(&mut self) -> Option<&mut Press> {
        match &mut self.line.row {
            Row::Buttons { all } | Row::Bar { all, .. } => all.last_mut(),
            _ => self.line.more.as_mut(),
        }
    }

    /// The last button shows this instead of its words, which are still read out.
    pub fn with_icon(mut self, icon: &'static str) -> Self {
        if let Some(press) = self.last_press() {
            press.icon = icon;
        }
        self
    }

    /// What the last button is about, for those who hear the page.
    pub fn about(mut self, about: String) -> Self {
        if let Some(press) = self.last_press() {
            press.about = about;
        }
        self
    }
}
