// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets: small parts of the window that the agent describes and Argentum draws.
//!
//! A widget is data. It names its parts and, if it has one, the source of its values: a
//! file of the project, a command, a web page, or what Argentum knows itself. It holds
//! no code, no colors and no permission. A command or a page is read only with the same
//! yes as anywhere else. See `docs/design/INTERFACE_020.md`.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::{ProjectId, SessionId};

pub const WIDGETS_MODULE_ID: &str = "widgets";
pub const WIDGETS_CAPABILITY: &str = "module.widgets";
pub const WIDGETS_TOOL: &str = "widgets";

/// Widgets one project can show, the ones of every project included.
pub const MAX_WIDGETS: usize = 24;
/// Most that a file, a command or a page may give.
pub const MAX_SOURCE_BYTES: usize = 256 * 1024;
const MAX_PARTS: usize = 24;
const MAX_ROWS: usize = 50;
const MAX_POINTS: usize = 120;
const MAX_COLUMNS: usize = 6;
const MAX_TITLE: usize = 40;
const MAX_TEXT: usize = 600;
const MAX_LABEL: usize = 60;
const MAX_PATH: usize = 1024;
const MAX_SAY: usize = 2000;
const MAX_ARGUMENTS: usize = 32;
const MAX_DAY: u32 = 86_400;

/// Where a widget stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetPlace {
    #[default]
    Sidebar,
    AboveMessage,
    SidePanel,
    StatusBar,
    NewChat,
    Floating,
}

impl WidgetPlace {
    pub const ALL: [Self; 6] = [
        Self::Sidebar,
        Self::AboveMessage,
        Self::SidePanel,
        Self::StatusBar,
        Self::NewChat,
        Self::Floating,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Sidebar => "sidebar",
            Self::AboveMessage => "above-message",
            Self::SidePanel => "side-panel",
            Self::StatusBar => "status-bar",
            Self::NewChat => "new-chat",
            Self::Floating => "floating",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sidebar => "Sidebar",
            Self::AboveMessage => "Above the message box",
            Self::SidePanel => "Side panel",
            Self::StatusBar => "Status bar",
            Self::NewChat => "New chat page",
            Self::Floating => "Over the window",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|place| place.id() == id)
    }
}

/// Where the values come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetSource {
    /// A file of the project.
    File(String),
    /// A program and its arguments, run in the project folder.
    Command(Vec<String>),
    /// An http or https address.
    Page(String),
    /// Chat, model, use and state of the project, as Argentum knows them.
    Argentum,
}

impl WidgetSource {
    /// Seconds between two readings that ask for nothing new too often.
    const fn least(&self) -> u32 {
        match self {
            Self::File(_) | Self::Argentum => 2,
            Self::Command(_) => 10,
            Self::Page(_) => 60,
        }
    }

    /// What it reads or runs, as the person sees it.
    pub fn words(&self) -> String {
        match self {
            Self::File(path) => path.clone(),
            Self::Command(argv) => argv
                .iter()
                .map(|word| quoted(word))
                .collect::<Vec<_>>()
                .join(" "),
            Self::Page(address) => address.clone(),
            Self::Argentum => "Argentum".to_owned(),
        }
    }
}

/// One word of a command. A word with spaces in it is shown as the one it is.
pub(crate) fn quoted(word: &str) -> std::borrow::Cow<'_, str> {
    if word.is_empty() || word.contains(|letter: char| letter.is_whitespace() || letter == '"') {
        format!("\"{}\"", word.replace('"', "\\\"")).into()
    } else {
        word.into()
    }
}

/// Text that a model may also write as a number or as true and false.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(transparent)]
pub struct Words(pub String);

impl<'de> Deserialize<'de> for Words {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(text) => Ok(Self(text)),
            value @ (Value::Number(_) | Value::Bool(_)) => Ok(Self(value.to_string())),
            _ => Err(serde::de::Error::custom("expected text or a number")),
        }
    }
}

impl From<&str> for Words {
    fn from(text: &str) -> Self {
        Self(text.to_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetTone {
    #[default]
    Plain,
    Strong,
    Quiet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetShape {
    #[default]
    Bars,
    Line,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetCheck {
    pub text: Words,
    #[serde(default)]
    pub done: Words,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetPoint {
    #[serde(default)]
    pub label: Words,
    pub value: Words,
}

/// One part, as it is written. Any text can hold `{{path}}`, which is a value of the
/// source. `each` names a list in the source: what stands in the part is then used for
/// every element, and `{{.name}}` is a value of that element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum WidgetPart {
    Text {
        text: Words,
        #[serde(default)]
        tone: WidgetTone,
    },
    /// One figure with its name.
    Value {
        label: Words,
        value: Words,
        #[serde(default)]
        note: Words,
    },
    Progress {
        #[serde(default)]
        label: Words,
        value: Words,
        #[serde(default)]
        of: Option<Words>,
    },
    List {
        items: Vec<Words>,
        #[serde(default)]
        each: Option<String>,
    },
    Checklist {
        items: Vec<WidgetCheck>,
        #[serde(default)]
        each: Option<String>,
    },
    Table {
        #[serde(default)]
        columns: Vec<Words>,
        rows: Vec<Vec<Words>>,
        #[serde(default)]
        each: Option<String>,
    },
    Chart {
        #[serde(default)]
        shape: WidgetShape,
        #[serde(default)]
        label: Words,
        points: Vec<WidgetPoint>,
        #[serde(default)]
        each: Option<String>,
        #[serde(default)]
        unit: Words,
    },
    /// Puts text into the message box, or opens a file or an address. It never sends.
    Button {
        label: Words,
        #[serde(default)]
        say: Option<Words>,
        #[serde(default)]
        open: Option<Words>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Widget {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub place: WidgetPlace,
    #[serde(default)]
    pub parts: Vec<WidgetPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<WidgetSource>,
    /// Seconds between two readings while the widget is on screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<u32>,
    /// Reads again when a run has ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after_reply: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetAuthor {
    #[default]
    Agent,
    Owner,
}

/// A widget as it is kept, with who made it and where it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeptWidget {
    pub widget: Widget,
    #[serde(default)]
    pub by: WidgetAuthor,
    /// The chat the agent made it in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<SessionId>,
    /// The one project it shows in. Without one it shows in every project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    /// Where one that floats stands, in thousandths of the free room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<(u16, u16)>,
}

/// One part with its values in it, ready to be drawn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DrawnPart {
    Text {
        text: String,
        tone: WidgetTone,
    },
    Value {
        label: String,
        value: String,
        note: String,
    },
    /// `share` is in thousandths, or nothing while the value is no number.
    Progress {
        label: String,
        value: String,
        share: Option<u16>,
    },
    List {
        items: Vec<String>,
    },
    Checklist {
        items: Vec<(String, bool)>,
    },
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    /// Each point is its label and its number as text.
    Chart {
        shape: WidgetShape,
        label: String,
        points: Vec<(String, String)>,
        unit: String,
    },
    Button {
        label: String,
        act: WidgetAct,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetAct {
    Say(String),
    File(String),
    Page(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetState {
    Ready,
    /// The owner has not said yes to this command or address yet.
    Asks,
    /// Something is off that it needs. The words say what.
    Off(String),
    Failed(String),
}

/// What a widget shows now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetReading {
    pub id: String,
    pub state: WidgetState,
    pub parts: Vec<DrawnPart>,
    /// Paths that its source does not have.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

/// A change that can be taken back: what stood there before, or nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetChange {
    pub by: WidgetAuthor,
    pub id: String,
    pub title: String,
    pub before: Option<Box<KeptWidget>>,
    pub gone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WidgetAction {
    List,
    Show,
    Write,
    Remove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetCall {
    pub action: WidgetAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<Widget>,
    /// The call named no place, so one that is already there stays where it is.
    #[serde(default)]
    pub keep_place: bool,
}

impl WidgetCall {
    /// Reads a call and says what is wrong with it.
    pub fn read(arguments: &Value) -> Result<Self, String> {
        let mut call = Self::deserialize(arguments).map_err(|error| error.to_string())?;
        match (call.action, &call.id, &call.widget) {
            (WidgetAction::List, ..) => {}
            (WidgetAction::Show | WidgetAction::Remove, Some(_), None) => {}
            (WidgetAction::Write, _, Some(widget)) => {
                widget.check()?;
                call.keep_place |= arguments
                    .get("widget")
                    .is_some_and(|widget| widget.get("place").is_none());
            }
            (WidgetAction::Write, ..) => return Err("write needs widget".into()),
            _ => return Err("show and remove need id and nothing else".into()),
        }
        Ok(call)
    }

    pub fn changes(&self) -> bool {
        matches!(self.action, WidgetAction::Write | WidgetAction::Remove)
    }
}

/// Text as it can be shown: nothing that moves the cursor or turns the direction of
/// what follows, and no longer than there is room for.
fn clean(text: &str, most: usize) -> String {
    let harmless = |letter: &char| {
        (!letter.is_control() || *letter == '\n') && !crate::undo::turns_direction(*letter)
    };
    let mut letters = text.trim().chars().filter(harmless);
    let mut shown: String = letters.by_ref().take(most).collect();
    if letters.next().is_some() {
        shown.pop();
        shown.push('\u{2026}');
    }
    shown
}

fn short(text: &str, most: usize, what: &str) -> Result<(), String> {
    if text.chars().count() > most {
        return Err(format!("{what} is longer than {most} characters"));
    }
    Ok(())
}

impl Widget {
    /// Says what is wrong in words that help to write it right.
    pub fn check(&self) -> Result<(), String> {
        let named = !self.id.is_empty()
            && self.id.len() <= 48
            && self
                .id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
        if !named {
            return Err("id is 1 to 48 letters a-z, digits and dashes".into());
        }
        if self.title.trim().is_empty() || clean(&self.title, MAX_TITLE) != self.title.trim() {
            return Err(format!("title is 1 to {MAX_TITLE} plain characters"));
        }
        if self.parts.is_empty() && matches!(self.source, None | Some(WidgetSource::Argentum)) {
            return Err("parts is empty".into());
        }
        if self.parts.len() > MAX_PARTS {
            return Err(format!("a widget has at most {MAX_PARTS} parts"));
        }
        for part in &self.parts {
            part.check(self.source.is_some())?;
        }
        if let Some(source) = &self.source {
            source.check()?;
            if self
                .every
                .is_some_and(|seconds| seconds < source.least() || seconds > MAX_DAY)
            {
                return Err(format!(
                    "every is {} to {MAX_DAY} seconds for this source",
                    source.least()
                ));
            }
        } else if self.every.is_some() || self.after_reply {
            return Err("every and after_reply need a source".into());
        }
        Ok(())
    }

    /// Seconds between two readings while it is on screen. What costs nothing is looked
    /// at often, a command or a page only when it says so.
    pub fn reads_every(&self) -> Option<u32> {
        match &self.source {
            None => None,
            Some(WidgetSource::File(_) | WidgetSource::Argentum) => Some(self.every.unwrap_or(3)),
            Some(_) => self.every,
        }
    }

    /// The parts with the values of the source in them, and what the source has not.
    ///
    /// A widget without parts shows what its source gives: the parts in it, or its text.
    pub fn draw(&self, data: &Value) -> (Vec<DrawnPart>, Vec<String>) {
        let own;
        let parts = if self.parts.is_empty() {
            own = parts_of(data);
            &own
        } else {
            &self.parts
        };
        let mut fill = Fill {
            data,
            missing: Vec::new(),
        };
        let drawn = parts
            .iter()
            .take(MAX_PARTS)
            .filter_map(|part| fill.part(part))
            .collect();
        (drawn, fill.missing)
    }
}

/// What a command, a file or a page gave, as values. Text that is no JSON is `text`, and
/// its lines are `lines`.
pub fn widget_data(text: &str) -> Value {
    let text = text.trim_start_matches('\u{feff}').trim();
    match serde_json::from_str::<Value>(text) {
        Ok(value @ (Value::Object(_) | Value::Array(_))) => value,
        _ => serde_json::json!({
            "text": text,
            "lines": text.lines().take(MAX_ROWS).collect::<Vec<_>>(),
        }),
    }
}

/// The parts that a source brings itself, or its text.
fn parts_of(data: &Value) -> Vec<WidgetPart> {
    let list = data.get("parts").or(Some(data)).and_then(Value::as_array);
    let brought: Vec<WidgetPart> = list
        .into_iter()
        .flatten()
        .take(MAX_PARTS)
        .filter_map(|part| WidgetPart::deserialize(part).ok())
        .filter(|part| part.check(true).is_ok())
        .collect();
    if !brought.is_empty() {
        return brought;
    }
    let text = data.get("text").and_then(Value::as_str).unwrap_or_default();
    vec![WidgetPart::Text {
        text: Words(clean(text, MAX_TEXT).replace("{{", "{ {")),
        tone: WidgetTone::Plain,
    }]
}

impl WidgetSource {
    fn check(&self) -> Result<(), String> {
        let plain = |text: &str| !text.trim().is_empty() && !text.chars().any(char::is_control);
        match self {
            Self::Argentum => Ok(()),
            Self::File(path) if plain(path) && path.len() <= MAX_PATH => Ok(()),
            Self::File(_) => Err("file is a path inside the project".into()),
            Self::Command(argv) => {
                let fits = argv.first().is_some_and(|program| plain(program))
                    && argv.len() <= MAX_ARGUMENTS
                    && argv
                        .iter()
                        .all(|word| word.len() <= MAX_PATH && !word.chars().any(char::is_control));
                fits.then_some(()).ok_or_else(|| {
                    format!("command is a program and up to {MAX_ARGUMENTS} arguments, as a list")
                })
            }
            Self::Page(address) => {
                let web = ["http://", "https://"]
                    .iter()
                    .any(|start| address.starts_with(start));
                (web && plain(address) && address.len() <= 2048)
                    .then_some(())
                    .ok_or_else(|| "page is a full http or https address".into())
            }
        }
    }
}

impl WidgetPart {
    fn check(&self, has_source: bool) -> Result<(), String> {
        let each = match self {
            Self::List { items, each } => each.as_ref().map(|path| (path, items.len())),
            Self::Checklist { items, each } => each.as_ref().map(|path| (path, items.len())),
            Self::Table { rows, each, .. } => each.as_ref().map(|path| (path, rows.len())),
            Self::Chart { points, each, .. } => each.as_ref().map(|path| (path, points.len())),
            _ => None,
        };
        if let Some((path, written)) = each {
            if !has_source {
                return Err("each needs a source".into());
            }
            if path.len() > MAX_PATH || written != 1 {
                return Err("with each, write exactly one item, row or point".into());
            }
        }
        let rows = |count: usize, most: usize, what: &str| {
            (count <= most)
                .then_some(())
                .ok_or_else(|| format!("at most {most} {what}"))
        };
        match self {
            Self::Text { text, .. } => short(&text.0, MAX_TEXT, "text"),
            Self::Value { label, value, note } => {
                short(&label.0, MAX_LABEL, "label")?;
                short(&value.0, MAX_LABEL, "value")?;
                short(&note.0, MAX_TEXT, "note")
            }
            Self::Progress { label, value, of } => {
                short(&label.0, MAX_LABEL, "label")?;
                short(&value.0, MAX_LABEL, "value")?;
                short(of.as_ref().map_or("", |of| &of.0), MAX_LABEL, "of")
            }
            Self::List { items, .. } => {
                rows(items.len(), MAX_ROWS, "items")?;
                items
                    .iter()
                    .try_for_each(|item| short(&item.0, MAX_TEXT, "an item"))
            }
            Self::Checklist { items, .. } => {
                rows(items.len(), MAX_ROWS, "items")?;
                items
                    .iter()
                    .try_for_each(|item| short(&item.text.0, MAX_TEXT, "an item"))
            }
            Self::Table {
                columns, rows: all, ..
            } => {
                rows(all.len(), MAX_ROWS, "rows")?;
                rows(columns.len(), MAX_COLUMNS, "columns")?;
                all.iter()
                    .try_for_each(|row| rows(row.len(), MAX_COLUMNS, "columns"))?;
                all.iter()
                    .flatten()
                    .chain(columns)
                    .try_for_each(|cell| short(&cell.0, MAX_TEXT, "a cell"))
            }
            Self::Chart {
                label,
                points,
                unit,
                ..
            } => {
                rows(points.len(), MAX_POINTS, "points")?;
                short(&label.0, MAX_LABEL, "label")?;
                short(&unit.0, 12, "unit")
            }
            Self::Button { label, say, open } => {
                short(&label.0, 32, "the label of a button")?;
                if label.0.trim().is_empty() || say.is_some() == open.is_some() {
                    return Err("a button has a label and either say or open".into());
                }
                let text = say.as_ref().or(open.as_ref()).map_or("", |text| &text.0);
                short(text, MAX_SAY, "say")
            }
        }
    }
}

/// A number the way a person writes it: `1.50` is `1.5`, and `2.0` is `2`.
fn number(value: f64) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The number in a text such as `42`, `42.5%` or `1,200`.
fn amount(text: &str) -> Option<f64> {
    let digits: String = text
        .trim()
        .trim_end_matches('%')
        .chars()
        .filter(|letter| !matches!(letter, ',' | ' ' | '_'))
        .collect();
    digits.parse().ok().filter(|value: &f64| value.is_finite())
}

fn yes(text: &str) -> bool {
    !matches!(
        text.trim().to_ascii_lowercase().as_str(),
        "" | "false" | "0" | "no" | "null"
    )
}

struct Fill<'a> {
    data: &'a Value,
    missing: Vec<String>,
}

impl Fill<'_> {
    fn miss(&mut self, path: &str) {
        if self.missing.len() < 16 && !self.missing.iter().any(|known| known == path) {
            self.missing.push(clean(path, MAX_LABEL));
        }
    }

    /// The value at `a.b.0`, from the element for a path that starts with a dot. A dot
    /// alone without an element is all there is, which for plain text is the text.
    fn at<'v>(&'v self, path: &str, element: Option<&'v Value>) -> Option<&'v Value> {
        let (mut value, path) = match (path.strip_prefix('.'), element) {
            (Some(rest), Some(element)) => (element, rest),
            _ => (self.data, path),
        };
        for name in path.split('.').filter(|name| !name.is_empty()) {
            value = match value {
                Value::Array(list) => list.get(name.parse::<usize>().ok()?)?,
                value => value.get(name)?,
            };
        }
        if path.trim_matches('.').is_empty() && element.is_none() {
            value = value.get("text").unwrap_or(value);
        }
        Some(value)
    }

    fn text(&mut self, words: &Words, element: Option<&Value>, most: usize) -> String {
        let mut rest = words.0.as_str();
        let mut text = String::new();
        while let Some((before, after)) = rest.split_once("{{") {
            let Some((path, after)) = after.split_once("}}") else {
                break;
            };
            text.push_str(before);
            let path = path.trim();
            match self.at(path, element) {
                Some(Value::String(value)) => text.push_str(value),
                Some(Value::Number(value)) => match value.as_f64() {
                    Some(value) if !(value.fract() == 0.0) => text.push_str(&number(value)),
                    _ => text.push_str(&value.to_string()),
                },
                Some(Value::Bool(value)) => text.push_str(if *value { "true" } else { "false" }),
                Some(Value::Array(list)) => text.push_str(&list.len().to_string()),
                Some(Value::Null) => {}
                Some(Value::Object(_)) | None => self.miss(path),
            }
            rest = after;
        }
        text.push_str(rest);
        clean(&text, most)
    }

    /// The elements that a part is repeated for, or one time nothing.
    fn elements(&mut self, each: &Option<String>, most: usize) -> Vec<Option<Value>> {
        let Some(path) = each else {
            return vec![None];
        };
        let path = path.trim().trim_start_matches("{{").trim_end_matches("}}");
        let list = match self.at(path.trim(), None) {
            Some(Value::Array(list)) => list.iter().take(most).cloned().map(Some).collect(),
            Some(Value::Null) => Vec::new(),
            _ => {
                self.miss(path.trim());
                Vec::new()
            }
        };
        list
    }

    fn part(&mut self, part: &WidgetPart) -> Option<DrawnPart> {
        Some(match part {
            WidgetPart::Text { text, tone } => DrawnPart::Text {
                text: Some(self.text(text, None, MAX_TEXT)).filter(|text| !text.is_empty())?,
                tone: *tone,
            },
            WidgetPart::Value { label, value, note } => DrawnPart::Value {
                label: self.text(label, None, MAX_LABEL),
                value: self.text(value, None, MAX_LABEL),
                note: self.text(note, None, MAX_TEXT),
            },
            WidgetPart::Progress { label, value, of } => {
                let label = self.text(label, None, MAX_LABEL);
                let done = self.text(value, None, MAX_LABEL);
                let of = of.as_ref().map(|of| self.text(of, None, MAX_LABEL));
                let whole = of.as_deref().map_or(Some(100.0), amount);
                let share = amount(&done)
                    .zip(whole)
                    .filter(|(_, whole)| *whole > 0.0)
                    .map(|(done, whole)| ((done / whole).clamp(0.0, 1.0) * 1000.0).round() as u16);
                let value = match of {
                    Some(of) => format!("{done} of {of}"),
                    None if share.is_some() => format!("{}%", done.trim_end_matches('%')),
                    None => done,
                };
                DrawnPart::Progress {
                    label,
                    value,
                    share,
                }
            }
            WidgetPart::List { items, each } => {
                let mut drawn = Vec::new();
                for element in self.elements(each, MAX_ROWS) {
                    for item in items {
                        drawn.push(self.text(item, element.as_ref(), MAX_TEXT));
                    }
                }
                DrawnPart::List { items: drawn }
            }
            WidgetPart::Checklist { items, each } => {
                let mut drawn = Vec::new();
                for element in self.elements(each, MAX_ROWS) {
                    for item in items {
                        let text = self.text(&item.text, element.as_ref(), MAX_TEXT);
                        let done = self.text(&item.done, element.as_ref(), MAX_LABEL);
                        drawn.push((text, yes(&done)));
                    }
                }
                DrawnPart::Checklist { items: drawn }
            }
            WidgetPart::Table {
                columns,
                rows,
                each,
            } => {
                let mut drawn = Vec::new();
                for element in self.elements(each, MAX_ROWS) {
                    for row in rows {
                        drawn.push(
                            row.iter()
                                .map(|cell| self.text(cell, element.as_ref(), MAX_TEXT))
                                .collect(),
                        );
                    }
                }
                DrawnPart::Table {
                    columns: columns
                        .iter()
                        .map(|name| self.text(name, None, MAX_LABEL))
                        .collect(),
                    rows: drawn,
                }
            }
            WidgetPart::Chart {
                shape,
                label,
                points,
                each,
                unit,
            } => {
                let mut drawn = Vec::new();
                for element in self.elements(each, MAX_POINTS) {
                    for point in points {
                        let label = self.text(&point.label, element.as_ref(), MAX_LABEL);
                        let value = self.text(&point.value, element.as_ref(), MAX_LABEL);
                        if let Some(value) = amount(&value) {
                            drawn.push((label, number(value)));
                        }
                    }
                }
                DrawnPart::Chart {
                    shape: *shape,
                    label: self.text(label, None, MAX_LABEL),
                    points: drawn,
                    unit: self.text(unit, None, 12),
                }
            }
            WidgetPart::Button { label, say, open } => {
                let act = match (say, open) {
                    (Some(say), _) => WidgetAct::Say(self.text(say, None, MAX_SAY)),
                    (_, Some(open)) => {
                        let target = self.text(open, None, MAX_SAY);
                        if target.starts_with("https://") || target.starts_with("http://") {
                            WidgetAct::Page(target)
                        } else {
                            WidgetAct::File(target)
                        }
                    }
                    (None, None) => return None,
                };
                DrawnPart::Button {
                    label: self.text(label, None, 32),
                    act,
                }
            }
        })
    }
}

/// A whole list of widgets, before it is kept.
pub fn check_widgets(list: &[KeptWidget]) -> Result<(), String> {
    for (ix, kept) in list.iter().enumerate() {
        kept.widget.check()?;
        let meets = |other: &&KeptWidget| {
            other.widget.id == kept.widget.id
                && (other.project == kept.project
                    || other.project.is_none()
                    || kept.project.is_none())
        };
        if list[..ix].iter().any(|other| meets(&other)) {
            return Err(format!("{} is there twice", kept.widget.id));
        }
    }
    Ok(())
}

/// Whether a name is read after its value, as in "2 waiting for review".
pub fn goes_on(name: &str) -> bool {
    name.trim().chars().next().is_some_and(char::is_lowercase)
}

/// A figure with what it is about: "Failed: 2" or "2 waiting for review".
pub fn figure_text(name: &str, value: &str) -> String {
    let (name, value) = (name.trim(), value.trim());
    match (name, value) {
        ("", only) | (only, "") => only.to_owned(),
        _ if goes_on(name) => format!("{value} {name}"),
        _ => format!("{name}: {value}"),
    }
}

/// The parts as text, for a terminal and for the agent.
pub fn widget_text(parts: &[DrawnPart]) -> String {
    let mut lines = Vec::new();
    for part in parts {
        match part {
            DrawnPart::Text { text, .. } => lines.push(text.clone()),
            DrawnPart::Value { label, value, note } => {
                let note = if note.is_empty() {
                    String::new()
                } else {
                    format!("  {note}")
                };
                lines.push(format!("{}{note}", figure_text(label, value)));
            }
            DrawnPart::Progress {
                label,
                value,
                share,
            } => {
                let full = usize::from(share.unwrap_or_default()) / 50;
                let bar = format!("[{}{}]", "#".repeat(full), "-".repeat(20 - full));
                lines.push(format!("{label} {bar} {value}").trim().to_owned());
            }
            DrawnPart::List { items } => {
                lines.extend(items.iter().map(|item| format!("- {item}")));
            }
            DrawnPart::Checklist { items } => {
                let mark = |done: bool| if done { "x" } else { " " };
                lines.extend(
                    items
                        .iter()
                        .map(|(text, done)| format!("[{}] {text}", mark(*done))),
                );
            }
            DrawnPart::Table { columns, rows } => lines.extend(columned(columns, rows)),
            DrawnPart::Chart {
                label,
                points,
                unit,
                ..
            } => {
                if !label.is_empty() {
                    lines.push(label.clone());
                }
                let value = |text: &str| text.parse::<f64>().unwrap_or_default().max(0.0);
                let most = points
                    .iter()
                    .map(|(_, text)| value(text))
                    .fold(0.0, f64::max);
                let wide = points
                    .iter()
                    .map(|(name, _)| name.chars().count())
                    .max()
                    .unwrap_or_default();
                lines.extend(points.iter().map(|(name, text)| {
                    let long = if most > 0.0 {
                        (value(text) / most * 24.0).round() as usize
                    } else {
                        0
                    };
                    format!("{name:<wide$} {} {text}{unit}", "#".repeat(long))
                }));
            }
            DrawnPart::Button { label, act } => lines.push(match act {
                WidgetAct::Say(_) => format!("({label})"),
                WidgetAct::File(target) | WidgetAct::Page(target) => {
                    format!("({label}: {target})")
                }
            }),
        }
    }
    lines.join("\n")
}

fn columned(columns: &[String], rows: &[Vec<String>]) -> Vec<String> {
    let head = (!columns.is_empty()).then(|| columns.to_vec());
    let all: Vec<&Vec<String>> = head.iter().chain(rows).collect();
    let wide = |ix: usize| {
        all.iter()
            .filter_map(|row| row.get(ix))
            .map(|cell| cell.chars().count())
            .max()
            .unwrap_or_default()
    };
    all.iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .enumerate()
                .map(|(ix, cell)| format!("{cell:<width$}", width = wide(ix)))
                .collect();
            cells.join("  ").trim_end().to_owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn widget(value: Value) -> Result<Widget, String> {
        let mut whole = json!({"id": "build", "title": "Build"});
        whole
            .as_object_mut()
            .unwrap()
            .extend(value.as_object().unwrap().clone());
        let widget: Widget = serde_json::from_value(whole).map_err(|error| error.to_string())?;
        widget.check().map(|()| widget)
    }

    #[test]
    fn values_of_the_source_take_their_places() {
        let widget = widget(json!({
            "source": {"file": "target/report.json"},
            "parts": [
                {"kind": "value", "label": "Passed", "value": "{{tests.passed}}", "note": "of {{ tests.all }}"},
                {"kind": "progress", "value": "{{tests.passed}}", "of": "{{tests.all}}"},
                {"kind": "progress", "label": "Covered", "value": 71.25},
                {"kind": "list", "each": "failed", "items": ["{{.name}} in {{.file}}"]},
                {"kind": "checklist", "items": [{"text": "Lint", "done": true}, {"text": "Docs"}]},
                {"kind": "table", "columns": ["File", "Lines"], "each": "files", "rows": [["{{.0}}", "{{.1}}"]]},
                {"kind": "chart", "each": "days", "points": [{"label": "{{.day}}", "value": "{{.runs}}"}]},
                {"kind": "button", "label": "Fix", "say": "Fix {{failed.0.name}}"},
                {"kind": "button", "label": "Report", "open": "target/report.json"},
                {"kind": "text", "text": "{{branch}}"},
            ],
        }))
        .expect("it is a widget");
        let (parts, missing) = widget.draw(&json!({
            "tests": {"passed": 3, "all": 4},
            "failed": [{"name": "limits", "file": "bucket.rs"}],
            "files": [["a.rs", 12], ["b.rs", 7.5]],
            "days": [{"day": "Mon", "runs": 2}, {"day": "Tue", "runs": "1,200"}, {"day": "Wed", "runs": "none"}],
        }));
        assert_eq!(missing, ["branch"]);
        assert_eq!(
            widget_text(&parts),
            "Passed: 3  of 4\n\
             [###############-----] 3 of 4\n\
             Covered [##############------] 71.25%\n\
             - limits in bucket.rs\n\
             [x] Lint\n\
             [ ] Docs\n\
             File  Lines\n\
             a.rs  12\n\
             b.rs  7.5\n\
             Mon  2\n\
             Tue ######################## 1200\n\
             (Fix)\n\
             (Report: target/report.json)"
        );
        assert!(parts.contains(&DrawnPart::Button {
            label: "Fix".into(),
            act: WidgetAct::Say("Fix limits".into())
        }));
    }

    #[test]
    fn a_source_can_bring_its_own_parts_or_just_text() {
        let widget = widget(json!({"source": {"command": ["git", "status", "--short"]}}))
            .expect("the command says what is shown");
        let draw = |text: &str| widget_text(&widget.draw(&widget_data(text)).0);
        assert_eq!(draw(" M a.rs\n?? b.rs\n"), "M a.rs\n?? b.rs");
        assert_eq!(
            draw(
                r#"{"parts": [{"kind": "value", "label": "Open", "value": 3}, {"kind": "code"}]}"#
            ),
            "Open: 3"
        );
        // Words in the output are no template.
        assert_eq!(draw("{{text}}"), "{ {text}}");
        // A dot alone is the text too.
        let named = self::widget(json!({"source": {"command": ["git", "branch"]},
            "parts": [{"kind": "value", "label": "On", "value": "{{.}}"}]}))
        .unwrap();
        let (parts, missing) = named.draw(&widget_data("main\r\n"));
        assert_eq!(
            (widget_text(&parts).as_str(), missing.len()),
            ("On: main", 0)
        );
    }

    #[test]
    fn what_a_widget_shows_cannot_move_the_cursor_or_turn_the_text() {
        let widget = widget(json!({"source": {"file": "notes.txt"}})).unwrap();
        let (parts, _) = widget.draw(&widget_data("on\u{1b}[2J \u{202e}line"));
        assert_eq!(widget_text(&parts), "on[2J line");
        let (parts, _) = widget.draw(&widget_data(&"a".repeat(5000)));
        assert_eq!(widget_text(&parts).chars().count(), MAX_TEXT);
    }

    #[test]
    fn what_is_wrong_with_a_widget_is_said() {
        for (value, why) in [
            (
                json!({"id": "My Build", "parts": [{"kind": "text", "text": "a"}]}),
                "id is",
            ),
            (
                json!({"title": "", "parts": [{"kind": "text", "text": "a"}]}),
                "title is",
            ),
            (json!({}), "parts is empty"),
            (
                json!({"parts": [{"kind": "html", "text": "a"}]}),
                "unknown variant",
            ),
            (
                json!({"parts": [{"kind": "text", "text": "a", "color": "red"}]}),
                "unknown field",
            ),
            (
                json!({"parts": [{"kind": "button", "label": "Go"}]}),
                "either say or open",
            ),
            (
                json!({"parts": [{"kind": "list", "items": ["a"], "each": "b"}]}),
                "needs a source",
            ),
            (
                json!({"every": 60, "parts": [{"kind": "text", "text": "a"}]}),
                "need a source",
            ),
            (
                json!({"source": {"command": ["a"]}, "every": 1}),
                "every is 10",
            ),
            (json!({"source": {"command": []}}), "command is"),
            (json!({"source": {"page": "file:///c:/keys"}}), "full http"),
            (
                json!({"source": {"page": "https://a.example"}, "every": 30}),
                "every is 60",
            ),
        ] {
            let said = widget(value.clone()).expect_err("it is refused");
            assert!(said.contains(why), "{value}: {said}");
        }
    }

    #[test]
    fn a_name_is_taken_once_where_both_would_show() {
        let kept = |project: Option<u128>| KeptWidget {
            widget: widget(json!({"parts": [{"kind": "text", "text": "a"}]})).unwrap(),
            by: WidgetAuthor::Agent,
            chat: None,
            project: project.map(ProjectId::from_u128),
            at: None,
        };
        assert!(check_widgets(&[kept(Some(1)), kept(Some(2))]).is_ok());
        assert!(check_widgets(&[kept(Some(1)), kept(Some(1))]).is_err());
        assert!(check_widgets(&[kept(None), kept(Some(1))]).is_err());
    }
}
