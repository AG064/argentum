// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The widgets of the open project: where each one stands, what it shows, and when its
//! source is read again. Only what is on screen is read.

use std::collections::BTreeMap;

use argentum_domain::widgets::{
    figure_text, DrawnPart, KeptWidget, WidgetChange, WidgetPlace, WidgetReading, WidgetSource,
    WidgetState,
};
use argentum_domain::{AppCommand, AppEvent};

use super::{trouble, Desk, Order};

/// The module they belong to.
pub const WIDGETS: &str = "module.widgets";
/// How long an answer may take, in milliseconds, before it is asked for again.
const LONGEST: i64 = 90_000;

/// The one line that stands for all of it: the first figure, or the first words.
pub fn in_short(parts: &[DrawnPart]) -> String {
    let line = |part: &DrawnPart| match part {
        DrawnPart::Value { label, value, .. } | DrawnPart::Progress { label, value, .. } => {
            Some(figure_text(label, value))
        }
        _ => None,
    };
    let words = |part: &DrawnPart| match part {
        DrawnPart::Text { text, .. } => text.lines().next().map(str::to_owned),
        DrawnPart::List { items } => items.first().cloned(),
        DrawnPart::Checklist { items } => {
            let done = items.iter().filter(|(_, done)| *done).count();
            Some(tr!("{done} of {items} done", done, items = items.len()))
        }
        DrawnPart::Table { rows, .. } => rows.first().map(|row| row.join(" ")),
        DrawnPart::Chart { points, unit, .. } => points
            .last()
            .map(|(name, value)| figure_text(name, &format!("{value}{unit}"))),
        _ => None,
    };
    let first = parts.iter().find_map(line);
    first
        .or_else(|| parts.iter().find_map(words))
        .unwrap_or_default()
}

/// The same where the title does not stand beside it. What has no name takes the title.
pub fn in_short_named(title: &str, parts: &[DrawnPart]) -> String {
    let label = parts.iter().find_map(|part| match part {
        DrawnPart::Value { label, .. } | DrawnPart::Progress { label, .. } => Some(label.trim()),
        _ => None,
    });
    let short = in_short(parts);
    match label {
        _ if short.is_empty() => short,
        Some(label) if !label.is_empty() => short,
        _ => figure_text(title, &short),
    }
}

#[derive(Debug, Default)]
struct Read {
    reading: Option<WidgetReading>,
    /// When it was asked for last, and whether the answer is still on its way.
    asked: Option<i64>,
    waits: bool,
}

#[derive(Debug, Default)]
pub(super) struct Widgets {
    list: Vec<KeptWidget>,
    /// Whether the module was on when it was last told.
    on: Option<bool>,
    reads: BTreeMap<String, Read>,
    changed: Option<WidgetChange>,
}

/// What waits for a yes or is off has nothing new until something is done.
fn rests(reading: &WidgetReading) -> bool {
    matches!(reading.state, WidgetState::Asks | WidgetState::Off(_))
}

impl Widgets {
    fn find(&self, id: &str) -> Option<&KeptWidget> {
        self.list.iter().find(|kept| kept.widget.id == id)
    }
}

impl Desk {
    pub fn widgets(&self) -> &[KeptWidget] {
        &self.widgets.list
    }

    pub fn widgets_at(&self, place: WidgetPlace) -> impl Iterator<Item = &KeptWidget> {
        self.widgets
            .list
            .iter()
            .filter(move |kept| kept.widget.place == place)
    }

    pub fn widget(&self, id: &str) -> Option<&KeptWidget> {
        self.widgets.find(id)
    }

    /// What it shows, or nothing before the first answer.
    pub fn widget_shows(&self, id: &str) -> Option<&WidgetReading> {
        self.widgets.reads.get(id)?.reading.as_ref()
    }

    pub fn widget_is_read(&self, id: &str) -> bool {
        self.widgets.reads.get(id).is_some_and(|read| read.waits)
    }

    /// What the agent changed since the last look, to be told and taken back.
    pub fn take_widget_change(&mut self) -> Option<WidgetChange> {
        self.widgets.changed.take()
    }

    fn ask_widget(&mut self, id: &str, now: i64) {
        let read = self.widgets.reads.entry(id.to_owned()).or_default();
        read.asked = Some(now);
        read.waits = true;
        self.out
            .push(Order::App(AppCommand::RefreshWidget { id: id.to_owned() }));
    }

    /// Reads those of the shown widgets whose time has come. Says whether one of them
    /// has to be looked at again later.
    pub fn read_widgets(&mut self, shown: &[String], now: i64) -> bool {
        let mut again = false;
        let mut due = Vec::new();
        for id in shown {
            let Some(kept) = self.widgets.find(id) else {
                continue;
            };
            let every = kept.widget.reads_every();
            let read = self.widgets.reads.get(id);
            let asked = read.and_then(|read| read.asked);
            let waits = read.is_some_and(|read| read.waits);
            again |= every.is_some() || waits;
            let rests = read
                .and_then(|read| read.reading.as_ref())
                .is_some_and(rests);
            let is_due = match (asked, every) {
                (None, _) => true,
                (Some(asked), _) if waits => now - asked > LONGEST,
                (Some(asked), Some(every)) if !rests => now - asked >= i64::from(every) * 1_000,
                _ => false,
            };
            if is_due {
                due.push(id.clone());
            }
        }
        for id in &due {
            self.ask_widget(id, now);
        }
        again
    }

    /// Reads one now, because the person asked for it.
    pub fn read_widget(&mut self, id: &str, now: i64) {
        if self.widgets.find(id).is_some() && !self.widget_is_read(id) {
            self.ask_widget(id, now);
        }
    }

    /// The person's yes to what it runs or reads, as it stands there now.
    pub fn allow_widget(&mut self, id: &str) {
        let source = self
            .widgets
            .find(id)
            .and_then(|kept| kept.widget.source.clone());
        if let Some(source) = source {
            let id = id.to_owned();
            self.widgets.reads.entry(id.clone()).or_default().waits = true;
            self.out
                .push(Order::App(AppCommand::AllowWidget { id, source }));
        }
    }

    /// Moves it at once. The runtime says the whole list again afterwards.
    pub fn move_widget(
        &mut self,
        id: &str,
        place: WidgetPlace,
        before: Option<&str>,
        at: Option<(u16, u16)>,
    ) {
        let Some(ix) = self
            .widgets
            .list
            .iter()
            .position(|kept| kept.widget.id == id)
        else {
            return;
        };
        if before == Some(id) {
            return;
        }
        let mut kept = self.widgets.list.remove(ix);
        kept.widget.place = place;
        kept.at = at.or(kept.at);
        let next = before.and_then(|before| {
            let mut list = self.widgets.list.iter();
            list.position(|other| other.widget.id == before)
        });
        let floats = place == WidgetPlace::Floating && before.is_none();
        let end = self.widgets.list.len();
        let ix = next.unwrap_or(if floats { ix } else { end });
        self.widgets.list.insert(ix, kept);
        self.out.push(Order::App(AppCommand::MoveWidget {
            id: id.to_owned(),
            place,
            before: before.map(str::to_owned),
            at,
        }));
        self.dirty.head = true;
    }

    pub fn show_widget_everywhere(&mut self, id: &str, on: bool) {
        self.out.push(Order::App(AppCommand::ShowWidgetEverywhere {
            id: id.to_owned(),
            on,
        }));
    }

    /// Takes it away at once and gives it, so that it can be brought back.
    pub fn remove_widget(&mut self, id: &str) -> Option<KeptWidget> {
        let mut list = self.widgets.list.iter();
        let ix = list.position(|kept| kept.widget.id == id)?;
        let kept = self.widgets.list.remove(ix);
        self.widgets.reads.remove(id);
        self.out
            .push(Order::App(AppCommand::RemoveWidget { id: id.to_owned() }));
        self.dirty.head = true;
        Some(kept)
    }

    pub fn save_widget(&mut self, kept: KeptWidget) {
        self.out.push(Order::App(AppCommand::SaveWidget {
            kept: Box::new(kept),
        }));
    }

    pub(super) fn widget_event(&mut self, event: &AppEvent) {
        match event {
            AppEvent::WidgetsLoaded { widgets, change } => {
                let old = std::mem::replace(&mut self.widgets.list, widgets.clone());
                // One that shows something else now is read anew.
                self.widgets.reads.retain(|id, _| {
                    let of = |list: &[KeptWidget]| {
                        let kept = list.iter().find(|kept| kept.widget.id == *id)?;
                        Some((kept.widget.source.clone(), kept.widget.parts.clone()))
                    };
                    let now = of(widgets);
                    now.is_some() && now == of(&old)
                });
                if change.is_some() {
                    self.widgets.changed = change.clone();
                }
            }
            AppEvent::WidgetRead(reading) => {
                if self.widgets.find(&reading.id).is_none() {
                    return;
                }
                let read = self.widgets.reads.entry(reading.id.clone()).or_default();
                let waited = std::mem::take(&mut read.waits);
                if !waited && read.reading.as_ref() == Some(&**reading) {
                    return;
                }
                read.reading = Some((**reading).clone());
            }
            AppEvent::HarnessSnapshotLoaded(harness) => {
                let mut all = harness.capabilities.iter();
                let on = all.any(|capability| capability.id == WIDGETS && capability.enabled);
                if self.widgets.on.replace(on).is_some_and(|was| was != on) {
                    self.out.push(Order::App(AppCommand::ListWidgets));
                }
                self.look_again();
                return;
            }
            AppEvent::ApprovalGrantIssued(_) | AppEvent::ApprovalGrantRevoked { .. } => {
                self.look_again();
                return;
            }
            _ => return,
        }
        self.dirty.head = true;
    }

    /// What was refused before may be allowed now, or the other way round.
    fn look_again(&mut self) {
        for read in self.widgets.reads.values_mut().filter(|read| !read.waits) {
            read.asked = None;
        }
    }

    /// A run is over: what follows it is read again.
    pub(super) fn widgets_after_run(&mut self) {
        for kept in &self.widgets.list {
            let widget = &kept.widget;
            if widget.after_reply || matches!(widget.source, Some(WidgetSource::Argentum)) {
                if let Some(read) = self.widgets.reads.get_mut(&widget.id) {
                    read.asked = None;
                }
            }
        }
    }

    /// Whether the widget says itself why an order for it failed.
    pub(super) fn widget_failed(&mut self, order: &AppCommand, error: &str) -> bool {
        let (AppCommand::RefreshWidget { id } | AppCommand::AllowWidget { id, .. }) = order else {
            return false;
        };
        if self.widgets.find(id).is_some() {
            let read = self.widgets.reads.entry(id.clone()).or_default();
            read.waits = false;
            read.reading = Some(WidgetReading {
                id: id.clone(),
                state: WidgetState::Failed(trouble::problem(error).text),
                parts: Vec::new(),
                missing: Vec::new(),
            });
            self.dirty.head = true;
        }
        true
    }
}

#[cfg(test)]
mod tests;
