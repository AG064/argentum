// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the model sees of an application, and how a step names a part of it.
//! Computer use on Windows and phone use on Android share it, so a model that
//! can use one can use the other.

use std::collections::HashMap;
use std::time::Duration;

use argentum_domain::desktop::{DesktopStep, DesktopStepKind};

const MAX_LINES: usize = 300;
const MAX_VIEW_BYTES: usize = 24 * 1024;
pub(crate) const MAX_NAME: usize = 160;
pub(crate) const MAX_VALUE: usize = 200;

pub(crate) const NOTHING_CHANGED: &str = "Nothing visible changed.\n";

/// How long a step waits for the kind of control it names, before the only one
/// with that name will do.
pub(crate) const KIND_WAIT: Duration = Duration::from_secs(1);

/// The role of text that was read from a picture.
pub(crate) const DRAWN: &str = "drawn";

/// One control, or one piece of text, as it looked once.
#[derive(Debug, Clone, Default)]
pub(crate) struct Control {
    pub role: &'static str,
    pub name: String,
    pub id: String,
    pub value: Option<String>,
    pub toggle: Option<bool>,
    pub expanded: Option<bool>,
    pub selected: bool,
    pub enabled: bool,
    pub focused: bool,
    pub offscreen: bool,
    pub password: bool,
    pub can: Can,
    pub depth: usize,
    /// For drawn text, the middle of it counted from the window's corner.
    pub at: Option<(i32, i32)>,
    /// Its number among controls with the same role and name, when there are
    /// more than one.
    pub number: usize,
}

impl AsRef<Control> for Control {
    fn as_ref(&self) -> &Control {
        self
    }
}

/// What a control can do.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Can {
    pub invoke: bool,
    pub toggle: bool,
    pub select: bool,
    pub expand: bool,
    pub set: bool,
    pub scroll: bool,
    pub scroll_to: bool,
}

pub(crate) enum Found {
    One(usize),
    None,
    Many(Vec<String>),
}

const ROLES: [&str; 41] = [
    DRAWN,
    "button",
    "calendar",
    "checkbox",
    "combobox",
    "edit",
    "link",
    "image",
    "item",
    "list",
    "menu",
    "menubar",
    "menuitem",
    "progress",
    "radio",
    "scrollbar",
    "slider",
    "spinner",
    "statusbar",
    "tabs",
    "tab",
    "text",
    "toolbar",
    "tree",
    "treeitem",
    "group",
    "thumb",
    "grid",
    "row",
    "document",
    "splitbutton",
    "window",
    "pane",
    "header",
    "column",
    "table",
    "titlebar",
    "separator",
    "control",
    "tooltip",
    "custom",
];

/// Two controls with the same role and name are told apart by their order.
pub(crate) fn number<T: AsRef<Control> + AsMut<Control>>(nodes: &mut [T]) {
    let mut seen: HashMap<(&'static str, String), Vec<usize>> = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        let node = node.as_ref();
        let name = if node.name.is_empty() {
            format!("id:{}", node.id)
        } else {
            plain(&node.name)
        };
        seen.entry((node.role, name)).or_default().push(index);
    }
    for same in seen.into_values().filter(|same| same.len() > 1) {
        for (position, index) in same.into_iter().enumerate() {
            nodes[index].as_mut().number = position + 1;
        }
    }
}

impl Control {
    /// How the model names this control.
    pub fn label(&self) -> String {
        let mut label = self.role.to_owned();
        if !self.name.is_empty() {
            label.push_str(&format!(" \"{}\"", self.name));
        } else if !self.id.is_empty() {
            label.push_str(&format!(" id:{}", self.id));
        }
        if self.number > 0 {
            label.push_str(&format!(" #{}", self.number));
        }
        label
    }

    pub fn acts(&self) -> bool {
        let can = self.can;
        self.at.is_some() || can.invoke || can.toggle || can.select || can.expand || can.set
    }

    /// Frames and decoration tell the model nothing.
    pub fn shown(&self) -> bool {
        if self.depth == 0 {
            return true;
        }
        if self.offscreen || matches!(self.role, "scrollbar" | "thumb" | "titlebar" | "separator") {
            return false;
        }
        self.password
            || self.acts()
            // Without it, nobody could tell that there is something to scroll.
            || (self.role == "list" && self.can.scroll)
            || self.value.as_deref().is_some_and(|value| !value.is_empty())
            || (!self.name.is_empty() && !matches!(self.role, "pane" | "group" | "image"))
    }

    pub fn line(&self) -> String {
        use std::fmt::Write as _;
        let mut line = self.label();
        if let Some((x, y)) = self.at {
            let _ = write!(line, " at {x},{y}");
            return line;
        }
        if self.password {
            line.push_str(" password, not usable");
            return line;
        }
        if let Some(value) = self.value.as_deref().filter(|value| *value != self.name) {
            let _ = write!(line, " = \"{value}\"");
        }
        match self.toggle {
            Some(true) => line.push_str(" on"),
            Some(false) => line.push_str(" off"),
            None => {}
        }
        match self.expanded {
            Some(true) => line.push_str(" open"),
            Some(false) => line.push_str(" closed"),
            None => {}
        }
        if self.selected {
            line.push_str(" selected");
        }
        if !self.enabled {
            line.push_str(" disabled");
        }
        if self.focused {
            line.push_str(" focused");
        }
        line
    }
}

pub(crate) fn lines<T: AsRef<Control>>(nodes: &[T]) -> Vec<String> {
    let mut lines = nodes
        .iter()
        .map(AsRef::as_ref)
        .filter(|node| node.shown())
        .map(Control::line)
        .collect::<Vec<_>>();
    let hidden = nodes
        .iter()
        .map(AsRef::as_ref)
        .filter(|node| node.offscreen && node.acts())
        .count();
    if hidden > 0 {
        lines.push(format!("({hidden} more controls are scrolled out of view)"));
    }
    lines
}

pub(crate) fn whole_view(lines: &[String]) -> String {
    let mut text = String::new();
    for (index, line) in lines.iter().enumerate() {
        if index >= MAX_LINES || text.len() + line.len() > MAX_VIEW_BYTES {
            text.push_str(&format!("({} more lines left out)\n", lines.len() - index));
            break;
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// Lines that went and lines that came, or `None` when most of it changed and
/// the whole view is shorter.
pub(crate) fn changes(before: &[String], after: &[String]) -> Option<String> {
    let count = |lines: &[String]| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for line in lines {
            *counts.entry(line.clone()).or_default() += 1;
        }
        counts
    };
    let left_out = |from: &[String], mut other: HashMap<String, usize>| {
        from.iter()
            .filter(|line| match other.get_mut(*line) {
                Some(count) if *count > 0 => {
                    *count -= 1;
                    false
                }
                _ => true,
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    let gone = left_out(before, count(after));
    let new = left_out(after, count(before));
    if gone.is_empty() && new.is_empty() {
        return Some(NOTHING_CHANGED.into());
    }
    if gone.len() + new.len() > after.len() {
        return None;
    }
    let mut text = String::from("Changed:\n");
    for line in &gone {
        text.push_str(&format!("- {line}\n"));
    }
    for line in &new {
        text.push_str(&format!("+ {line}\n"));
    }
    (text.len() <= MAX_VIEW_BYTES).then_some(text)
}

/// A control as a step names it: a role, a name or `id:`, and a number, each
/// optional.
pub(crate) struct Target {
    role: Option<String>,
    name: String,
    id: Option<String>,
    number: usize,
}

impl Target {
    pub fn parse(text: &str) -> Self {
        let mut rest = text.trim();
        let mut number = 0;
        if let Some((head, tail)) = rest.rsplit_once('#') {
            if let Ok(value) = tail.trim().parse::<usize>() {
                if head.is_empty() || head.ends_with(char::is_whitespace) {
                    number = value;
                    rest = head.trim_end();
                }
            }
        }
        let first = rest.split_whitespace().next().unwrap_or("");
        let word = first.to_ascii_lowercase();
        let after = rest[first.len()..].trim_start();
        // "Menu" alone is a name. A role is followed by a name, or numbered.
        let mut role = None;
        if ROLES.contains(&word.as_str())
            && (after.starts_with('"')
                || after.starts_with("id:")
                || (after.is_empty() && number > 0))
        {
            role = Some(word);
            rest = after;
        }
        if let Some(id) = rest.strip_prefix("id:") {
            return Self {
                role,
                name: String::new(),
                id: Some(id.trim().to_owned()),
                number,
            };
        }
        // A line of the view goes on after the name: a value, a state, a place.
        let mut name = rest;
        if let Some(quoted) = rest.strip_prefix('"') {
            let end = quoted.find("\" = ").or_else(|| quoted.rfind('"'));
            if let Some(end) = end {
                name = &quoted[..end];
                let after = quoted[end + 1..].split_whitespace().next();
                if let Some(value) = after.and_then(|word| word.strip_prefix('#')?.parse().ok()) {
                    number = value;
                }
            }
        }
        Self {
            role,
            name: plain(name),
            id: None,
            number,
        }
    }

    /// For a step that waited a moment in vain for a control of the kind it names: when
    /// exactly one control has that name, it is the one, whatever its kind.
    pub fn any_kind<T: AsRef<Control>>(
        &mut self,
        nodes: &[T],
        kind: DesktopStepKind,
        ready: &dyn Fn(&T) -> bool,
    ) -> bool {
        if self.role.is_none()
            || self.id.is_some()
            || self.number > 0
            || self.name.is_empty()
            || kind == DesktopStepKind::Wait
        {
            return false;
        }
        let mut same = nodes
            .iter()
            .filter(|node| {
                let control = node.as_ref();
                control.acts() && plain(&control.name) == self.name
            })
            .collect::<Vec<_>>();
        // Not when a control of the named kind is there, but cannot be used now.
        if same
            .iter()
            .any(|node| Some(node.as_ref().role) == self.role.as_deref())
        {
            return false;
        }
        // Windows lists a dialog a second time below its owner, which is disabled.
        same.retain(|node| ready(node));
        let only = same.len() == 1;
        if only {
            self.role = None;
        }
        only
    }

    /// Finds the control a step means. `ready` says whether one can be used now.
    pub fn find<T: AsRef<Control>>(
        &self,
        nodes: &[T],
        kind: DesktopStepKind,
        ready: &dyn Fn(&T) -> bool,
    ) -> Found {
        let shown = nodes.iter().map(AsRef::as_ref).collect::<Vec<&Control>>();
        let role = |node: &Control| self.role.as_deref().is_none_or(|role| role == node.role);
        let mut matches = shown
            .iter()
            .enumerate()
            .filter(|(_, node)| role(node))
            .filter(|(_, node)| match &self.id {
                Some(id) => node.id == *id,
                None => plain(&node.name) == self.name,
            })
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        if self.number > 0 {
            return matches
                .iter()
                .copied()
                .find(|index| shown[*index].number == self.number)
                .map_or(Found::None, Found::One);
        }
        if matches.is_empty() && self.role.is_none() && ROLES.contains(&self.name.as_str()) {
            // A control without a name is shown as its role alone.
            matches = shown
                .iter()
                .enumerate()
                .filter(|(_, node)| node.role == self.name)
                .map(|(index, _)| index)
                .collect();
        }
        if matches.is_empty() && self.id.is_none() && self.name.chars().count() >= 3 {
            // A part of a name is enough when only one control has it.
            matches = shown
                .iter()
                .enumerate()
                .filter(|(_, node)| role(node) && plain(&node.name).contains(&self.name))
                .map(|(index, _)| index)
                .collect();
        }
        // A label and its button often share a name. Take the one that can do
        // what the step asks.
        let able = |node: &Control| match kind {
            DesktopStepKind::Press => node.acts(),
            DesktopStepKind::Set => node.can.set || node.password,
            DesktopStepKind::Check => node.can.toggle || node.can.select,
            DesktopStepKind::Expand | DesktopStepKind::Collapse => node.can.expand,
            DesktopStepKind::Scroll => node.can.scroll,
            _ => true,
        };
        let mut narrow = |keep: &dyn Fn(usize) -> bool| {
            if matches.len() > 1 {
                let kept = matches
                    .iter()
                    .copied()
                    .filter(|index| keep(*index))
                    .collect::<Vec<_>>();
                if !kept.is_empty() {
                    matches = kept;
                }
            }
        };
        narrow(&|index| able(shown[index]));
        narrow(&|index| ready(&nodes[index]));
        narrow(&|index| shown[index].acts());
        match matches.as_slice() {
            [] => Found::None,
            [one] => Found::One(*one),
            // Waiting for a name is over when any control has it.
            [first, ..] if kind == DesktopStepKind::Wait => Found::One(*first),
            many => Found::Many(many.iter().take(6).map(|i| shown[*i].label()).collect()),
        }
    }
}

/// A window title out of a line of the view, such as `window "Settings" #1`.
#[cfg(windows)]
pub(crate) fn window_title(line: &str) -> Option<&str> {
    let title = line.trim().strip_prefix("window \"")?;
    title.rfind('"').map(|end| &title[..end])
}

/// Names without the marks that differ between what is shown and what a
/// person writes: access keys, trailing dots and colons, case.
pub(crate) fn plain(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('&', "")
        .trim_end_matches(['.', '\u{2026}', ':'])
        .to_lowercase()
}

pub(crate) fn one_line(text: &str, limit: usize) -> String {
    let text = text
        .chars()
        .take(limit * 4)
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>();
    clip(
        &text.split_whitespace().collect::<Vec<_>>().join(" "),
        limit,
    )
}

/// Beside the cursor while the model decides what to do next.
pub(crate) const THINKING: &str = "Thinking about the next step";
const MAX_WORDS_NAME: usize = 32;

/// What a step does, in a few words for the person at the screen. It never says
/// what is typed, because that can be a secret.
pub(crate) fn words(step: &DesktopStep, name: &str, number: usize, steps: usize) -> String {
    use DesktopStepKind as K;
    let on = step.on.as_deref().unwrap_or("").trim();
    // `button "Save" #2` is Save to a person.
    let quoted = on
        .split_once('"')
        .and_then(|(_, rest)| rest.rsplit_once('"'))
        .map_or(on, |(name, _)| name);
    let name = one_line(
        if name.trim().is_empty() { quoted } else { name },
        MAX_WORDS_NAME,
    );
    let text = step.text.as_deref().unwrap_or("");
    let doing = match step.kind {
        K::Press => format!("Pressing {name}"),
        K::Click => format!("Clicking {name}"),
        K::Set => format!("Filling in {name}"),
        K::Check => format!(
            "Turning {} {name}",
            if text == "off" { "off" } else { "on" }
        ),
        K::Expand => format!("Opening {name}"),
        K::Collapse => format!("Closing {name}"),
        K::Scroll => format!("Scrolling {}", one_line(text, 8)),
        K::Wait => format!("Waiting for {name}"),
        K::Keys => format!("Pressing {}", one_line(text, MAX_WORDS_NAME)),
        K::Type if name.is_empty() => "Typing".to_owned(),
        K::Type => format!("Typing in {name}"),
    };
    if steps > 1 {
        format!("{doing} ({number} of {steps})")
    } else {
        doing
    }
}

pub(crate) fn clip(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    text.chars().take(limit).chain("...".chars()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_beside_the_cursor_name_the_step_and_never_what_is_typed() {
        let step = |step: &str| serde_json::from_str::<DesktopStep>(step).unwrap();
        for (one, name, said) in [
            (
                r#"{"do":"press","on":"button \"Save\" #2"}"#,
                "",
                "Pressing Save",
            ),
            (r#"{"do":"press","on":"id:ok"}"#, "OK", "Pressing OK"),
            (
                r#"{"do":"set","on":"Name","text":"hunter2"}"#,
                "",
                "Filling in Name",
            ),
            (r#"{"do":"type","text":"hunter2"}"#, "", "Typing"),
            (
                r#"{"do":"check","on":"Gift","text":"off"}"#,
                "",
                "Turning off Gift",
            ),
            (r#"{"do":"keys","text":"Ctrl+S"}"#, "", "Pressing Ctrl+S"),
        ] {
            assert_eq!(words(&step(one), name, 1, 1), said);
        }
        let last = words(&step(r#"{"do":"wait","on":"Done"}"#), "", 2, 5);
        assert_eq!(last, "Waiting for Done (2 of 5)");
    }

    fn text(lines: &[&str]) -> Vec<String> {
        lines.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn targets_are_read_the_way_a_view_shows_them() {
        let target = Target::parse("button \"Save &As...\" #2");
        assert_eq!(target.role.as_deref(), Some("button"));
        assert_eq!((target.name.as_str(), target.number), ("save as", 2));
        let target = Target::parse("Menu");
        assert_eq!((target.role, target.name.as_str()), (None, "menu"));
        let target = Target::parse("edit #3");
        assert_eq!(target.role.as_deref(), Some("edit"));
        assert_eq!((target.name.as_str(), target.number), ("", 3));
        let target = Target::parse("edit id:first name");
        assert_eq!(target.id.as_deref(), Some("first name"));
        // Whole lines of a view.
        for (line, name, number) in [
            ("drawn \"Reveal\" at 201,114", "reveal", 0),
            ("edit \"Code\" = \"12\"", "code", 0),
            ("button \"OK\" #2 disabled", "ok", 2),
            ("text \"Say \"hi\" now\"", "say \"hi\" now", 0),
        ] {
            let target = Target::parse(line);
            assert_eq!((target.name.as_str(), target.number), (name, number));
            assert!(target.role.is_some());
        }
        // A name with a number sign in it stays a name.
        assert_eq!(Target::parse("Issue#12").name, "issue#12");
    }

    #[test]
    fn a_wrong_kind_is_forgiven_when_only_one_control_has_the_name() {
        let one = |role, name: &str, invoke| Control {
            role,
            name: name.into(),
            enabled: true,
            can: Can {
                invoke,
                ..Can::default()
            },
            ..Control::default()
        };
        let nodes = [
            one("text", "OK", false),
            one("button", "OK", true),
            one("button", "Delete", true),
            one("menuitem", "Delete", true),
        ];
        let press = DesktopStepKind::Press;
        let mut target = Target::parse("drawn \"OK\"");
        assert!(matches!(target.find(&nodes, press, &|_| true), Found::None));
        assert!(!target.any_kind(&nodes, DesktopStepKind::Wait, &|_| true));
        assert!(target.any_kind(&nodes, press, &|_| true));
        assert!(matches!(
            target.find(&nodes, press, &|_| true),
            Found::One(1)
        ));
        // A second copy that cannot be used does not count.
        assert!(Target::parse("link \"Delete\"")
            .any_kind(&nodes, press, &|node| { node.role == "button" }));
        // A disabled control of the named kind is the one that was meant.
        assert!(!Target::parse("button \"Delete\"")
            .any_kind(&nodes, press, &|node| { node.role == "menuitem" }));
        // Two could be meant, or only a part of the name is right.
        assert!(!Target::parse("link \"Delete\"").any_kind(&nodes, press, &|_| true));
        assert!(!Target::parse("link \"Del\"").any_kind(&nodes, press, &|_| true));
        assert!(!Target::parse("OK").any_kind(&nodes, press, &|_| true));
    }

    #[cfg(windows)]
    #[test]
    fn a_window_can_be_named_by_its_line() {
        assert_eq!(window_title("window \"Settings\" #1"), Some("Settings"));
        assert_eq!(window_title("window \"A \"b\" c\""), Some("A \"b\" c"));
        assert_eq!(window_title("Settings"), None);
        assert_eq!(window_title("window cleaner"), None);
    }

    #[test]
    fn only_what_changed_is_sent() {
        let before = text(&["window \"A\"", "edit \"Name\"", "button \"Save\" disabled"]);
        let after = text(&[
            "window \"A\"",
            "edit \"Name\" = \"x\"",
            "button \"Save\" disabled",
        ]);
        assert_eq!(
            changes(&before, &after).unwrap(),
            "Changed:\n- edit \"Name\"\n+ edit \"Name\" = \"x\"\n"
        );
        assert!(changes(&before, &before).unwrap().contains("Nothing"));
        assert!(changes(&before, &text(&["window \"B\""])).is_none());
    }
}
