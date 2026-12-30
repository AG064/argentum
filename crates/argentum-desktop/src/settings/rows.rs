// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One row for one setting, whatever its kind, and the rows that are not settings.

use argentum_view::domain::{AppCommand, usage_settings::parse_price};
use argentum_view::forms::{shown_tokens, tokens};
use argentum_view::jobs::{Job, Secret};
use argentum_view::known::{Known, Listed, room};
use argentum_view::say::{self, Said};
use argentum_view::settings::{Book, Kind, Place, Reach, SETTINGS, Setting, Unit, Value, find};
use argentum_view::takes::Takes;
use gpui::{
    AnyElement, App, Context, Div, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels,
    Role, SharedString, Window, div, prelude::*, px, uniform_list,
};

use super::{Drag, Key, Settings};
use crate::{
    icons::{icon, icon_at},
    kit::{
        Named, Segments, below, button, floating, icon_button, input, models_width, name, panel,
        part_at, pressable, quiet, row, section, segments, select, slider, switch, takes,
    },
    theme::{family, theme},
};

/// One line of an open list.
pub struct Choice {
    pub value: SharedString,
    pub label: SharedString,
    pub detail: SharedString,
    /// What a model takes in.
    pub takes: Option<Takes>,
}

impl Choice {
    pub fn new(value: &str, detail: &str) -> Self {
        Self {
            value: value.to_owned().into(),
            label: value.to_owned().into(),
            detail: detail.to_owned().into(),
            takes: None,
        }
    }

    pub fn model(one: Listed, book: &Book) -> Self {
        Self {
            takes: Some(one.takes(book)),
            value: one.value.into(),
            label: one.name.into(),
            detail: one.provider.to_owned().into(),
        }
    }
}

/// Why something was not taken, under its row.
pub fn notice(why: SharedString, cx: &App) -> AnyElement {
    let look = theme(cx);
    div()
        .id("refused")
        .role(Role::Alert)
        .named(why.clone())
        .px(px(16.))
        .pb(look.space(11.))
        .mt(px(-4.))
        .flex()
        .justify_end()
        .text_size(look.size(12.))
        .text_color(look.danger)
        .child(why)
        .into_any_element()
}

/// How a value that can be typed stands in its row, and how wide it is.
#[derive(Clone, Copy)]
pub enum Stands {
    /// In a box, from the left.
    Text(Pixels),
    /// In a box, at its right end, so that numbers line up.
    Number(Pixels),
    /// Between two buttons.
    Middle(Pixels),
    /// Beside a slider, at the end of the row.
    End(Pixels),
}

/// Lists longer than this can be searched.
const SHORT: usize = 12;

// The settings that had a row since the test began.
#[cfg(test)]
thread_local! {
    pub static DRAWN: std::cell::RefCell<std::collections::BTreeSet<&'static str>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

impl Settings {
    /// A titled group of rows.
    pub fn section(
        &self,
        title: impl Into<SharedString>,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.section_with(title, None, rows, cx)
    }

    pub fn section_with(
        &self,
        title: impl Into<SharedString>,
        right: Option<AnyElement>,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        section(title, right, panel(rows, cx), cx)
    }

    /// The project a group counts for, beside its title.
    pub fn only_here(&self, cx: &Context<Self>) -> AnyElement {
        let look = theme(cx);
        let here = self.known.projects.iter().find(|project| project.current);
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(look.size(12.))
            .text_color(look.text_3)
            .children(here.map(|project| {
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .child(icon_at("folder", px(12.), look.text_3))
                    .child(SharedString::from(project.name.clone()))
            }))
            .into_any_element()
    }

    /// Something that did not work, on top of the page it belongs to.
    pub fn trouble(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let why = self.failed.clone()?;
        let look = theme(cx).clone();
        Some(
            div()
                .id("trouble")
                .role(Role::Alert)
                .named(why.clone())
                .mt(look.space(14.))
                .pl(px(14.))
                .pr(px(8.))
                .py(look.space(8.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(look.round(9.))
                .border_1()
                .border_color(look.line)
                .text_size(look.size(13.))
                .child(icon("triangle-alert", look.danger))
                .child(div().flex_1().min_w_0().child(why))
                .child(
                    icon_button("hide-trouble", "x", tr!("Dismiss"), cx)
                        .size(px(26.))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.failed = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    /// All settings of a page, by group.
    pub fn groups(&self, place: Place, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut names: Vec<Said> = Vec::new();
        for setting in SETTINGS.iter().filter(|setting| setting.place == place) {
            if !names.contains(&setting.group) {
                names.push(setting.group);
            }
        }
        names
            .into_iter()
            .filter_map(|group| self.group(place, group.english(), Vec::new(), cx))
            .collect()
    }

    /// One group, with rows of another kind after it.
    pub fn group(
        &self,
        place: Place,
        group: &'static str,
        more: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown: Vec<&'static Setting> = SETTINGS
            .iter()
            .filter(|setting| {
                setting.place == place
                    && setting.group.english() == group
                    && self.book.is_shown(setting)
            })
            .collect();
        if shown.is_empty() && more.is_empty() {
            return None;
        }
        let here = !shown.is_empty() && shown.iter().all(|s| s.reach == Reach::Project);
        let mut rows: Vec<AnyElement> = shown
            .into_iter()
            .filter(|setting| setting.id != "look.theme")
            .map(|setting| self.one(setting, cx))
            .collect();
        rows.extend(more);
        let right = here.then(|| self.only_here(cx));
        Some(self.section_with(say::text(group), right, rows, cx))
    }

    pub fn one(&self, setting: &'static Setting, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let id = setting.id;
        #[cfg(test)]
        DRAWN.with_borrow_mut(|drawn| drawn.insert(id));
        let key = Key::Setting(id);
        let value = self.book.get(id);
        let control = match setting.kind {
            Kind::Switch => {
                let moved = self.moved.as_deref() == Some(id);
                switch(id, setting.label.now(), value.on(), moved, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let on = this.book.get(id).on();
                        this.moved = Some(id.into());
                        this.set(id, Value::On(!on), cx);
                    }))
                    .into_any_element()
            }
            Kind::Choice(choices) => {
                let long: usize = choices
                    .iter()
                    .map(|(_, label)| say::look(label).chars().count() + 4)
                    .sum();
                if long <= 46 {
                    let labels: Vec<&'static str> =
                        choices.iter().map(|(_, label)| say::look(label)).collect();
                    let chosen = choices
                        .iter()
                        .position(|(word, _)| *word == value.word())
                        .unwrap_or(usize::MAX);
                    segments(
                        id,
                        &labels,
                        chosen,
                        &Segments::of(&look),
                        cx.listener(move |this, ix: &usize, _, cx| {
                            this.set(id, Value::is(choices[*ix].0), cx);
                        }),
                    )
                    .into_any_element()
                } else {
                    let list = choices
                        .iter()
                        .map(|(word, label)| Choice {
                            label: say::look(label).into(),
                            ..Choice::new(word, "")
                        })
                        .collect();
                    self.picker(setting, &value, list, cx)
                }
            }
            Kind::Pick { .. } => self.picker(setting, &value, self.choices(setting), cx),
            Kind::Amount { min, max, unit, .. } => {
                let slides = matches!(unit, Unit::Percent | Unit::Pixels | Unit::Step);
                if let (true, Some(amount)) = (slides, value.amount()) {
                    self.sliding(setting, amount, min, max, cx)
                } else {
                    self.stepping(setting, &value, cx)
                }
            }
            Kind::Text { example } => {
                let empty = value.word().is_empty();
                let shown = if empty {
                    SharedString::from(say::look(example))
                } else {
                    value.word().to_owned().into()
                };
                self.text_value(
                    key.clone(),
                    setting.label.now(),
                    shown,
                    empty,
                    Stands::Text(px(260.)),
                    cx,
                )
            }
        };
        let note = Some(setting.note.now())
            .filter(|note| !note.is_empty())
            .map(SharedString::from);
        let note = note.or_else(|| self.known.told(setting.id).map(SharedString::from));
        let label = name(setting.label.now(), note, cx);
        self.with_refusal(&key, row(label, control, cx), cx)
    }

    /// Why a value was not taken, under its row.
    pub fn with_refusal(&self, key: &Key, row: Div, cx: &Context<Self>) -> AnyElement {
        let refused = self.refused.as_ref().filter(|(at, _)| at == key);
        div()
            .child(row)
            .children(refused.map(|(_, why)| notice(why.clone(), cx)))
            .into_any_element()
    }

    fn sliding(
        &self,
        setting: &'static Setting,
        amount: i64,
        min: i64,
        max: i64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = setting.id;
        let part = |amount: i64| (amount - min) as f32 / (max - min) as f32;
        let usual = setting.default().amount().map(part);
        let shown: SharedString = setting.show(&Value::Amount(Some(amount))).into();
        let bar = slider(
            id,
            setting.label.now(),
            part(amount),
            usual,
            &self.places,
            cx,
        )
        .aria_numeric_value(amount as f64)
        .aria_min_numeric_value(min as f64)
        .aria_max_numeric_value(max as f64)
        .aria_value(shown.clone())
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let track = this.places.borrow().get(id).copied();
                if let Some(track) = track {
                    this.drag = Some(Drag::Slider(id, track));
                    this.slide(id, part_at(event.position.x, track), cx);
                }
            }),
        )
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
            let steps = match event.keystroke.key.as_str() {
                "left" | "down" => -1,
                "right" | "up" => 1,
                "pagedown" => -5,
                "pageup" => 5,
                "home" => i64::MIN,
                "end" => i64::MAX,
                _ => return,
            };
            cx.stop_propagation();
            this.step(id, steps, cx);
        }));
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(bar)
            .child(self.text_value(
                Key::Setting(id),
                setting.label.now(),
                shown,
                false,
                Stands::End(px(72.)),
                cx,
            ))
            .into_any_element()
    }

    /// Moves an amount by its steps. The ends of the range are the ends of the move.
    pub fn step(&mut self, id: &'static str, steps: i64, cx: &mut Context<Self>) {
        let Some(Kind::Amount {
            min,
            max,
            step,
            empty,
            ..
        }) = find(id).map(|setting| setting.kind)
        else {
            return;
        };
        let next = match (self.book.get(id).amount(), steps) {
            (_, i64::MIN) => Some(min),
            (_, i64::MAX) => Some(max),
            (None, steps) if steps < 0 => None,
            (None, _) => Some(min),
            (Some(amount), steps) if steps < 0 && amount == min && empty.is_some() => None,
            (Some(amount), steps) => Some((amount + steps * step).clamp(min, max)),
        };
        self.set(id, Value::Amount(next), cx);
    }

    pub fn slide(&mut self, id: &'static str, part: f32, cx: &mut Context<Self>) {
        let Some(Kind::Amount { min, max, step, .. }) = find(id).map(|setting| setting.kind) else {
            return;
        };
        let steps = ((max - min) as f32 * part / step as f32).round() as i64;
        self.set(id, Value::Amount(Some((min + steps * step).min(max))), cx);
    }

    fn stepping(
        &self,
        setting: &'static Setting,
        value: &Value,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let id = setting.id;
        let shown: SharedString = setting.show(value).into();
        let one =
            |name: &'static str, icon: &'static str, label: &str, steps, cx: &mut Context<Self>| {
                icon_button(
                    SharedString::from(format!("{id} {name}")),
                    icon,
                    format!("{label}: {}", setting.label.now()),
                    cx,
                )
                .size(look.space(28.))
                .on_click(cx.listener(move |this, _, _, cx| this.step(id, steps, cx)))
            };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(1.))
            .rounded(look.round(8.))
            .bg(look.hover)
            .child(one("less", "minus", tr!("Less"), -1, cx))
            .child(self.text_value(
                Key::Setting(id),
                setting.label.now(),
                shown,
                value.amount().is_none(),
                Stands::Middle(px(112.)),
                cx,
            ))
            .child(one("more", "plus", tr!("More"), 1, cx))
            .into_any_element()
    }

    /// A value that turns into a field when it is pressed.
    pub fn text_value(
        &self,
        key: Key,
        label: &str,
        shown: SharedString,
        quiet: bool,
        stands: Stands,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let (Stands::Text(width)
        | Stands::Number(width)
        | Stands::Middle(width)
        | Stands::End(width)) = stands;
        let boxed = matches!(stands, Stands::Text(_) | Stands::Number(_));
        if let Some(field) = self.is_typing(&key) {
            return input(&look)
                .w(width)
                .h(look.space(28.))
                .px(px(8.))
                .border_color(look.silver)
                .child(field.clone())
                .into_any_element();
        }
        let (hover, focus) = (look.pressed, look.accent_ink);
        div()
            .id(key.id())
            .role(Role::Button)
            .named(format!("{label}: {shown}"))
            .tab_index(0)
            .w(width)
            .h(look.space(28.))
            .px(px(8.))
            .flex()
            .items_center()
            .when(matches!(stands, Stands::Middle(_)), |value| {
                value.justify_center()
            })
            .when(
                matches!(stands, Stands::Number(_) | Stands::End(_)),
                |value| value.justify_end(),
            )
            // The number itself ends where every other control ends.
            .when(matches!(stands, Stands::End(_)), |value| value.mr(px(-8.)))
            .when(boxed, |value| value.bg(look.hover))
            .rounded(look.round(7.))
            .text_size(look.size(13.))
            .text_color(if quiet { look.text_3 } else { look.text })
            .cursor_text()
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(div().min_w_0().truncate().child(shown))
            .on_click(cx.listener(move |this, _, window, cx| this.begin(key.clone(), window, cx)))
            .into_any_element()
    }

    /// Name, example and text of a field that is about to open.
    pub fn typed(&self, key: &Key) -> (SharedString, SharedString, String) {
        let plain = |label: &str, example: &str, text: String| {
            (
                SharedString::from(label.to_owned()),
                SharedString::from(example.to_owned()),
                text,
            )
        };
        match key {
            Key::Setting(id) => {
                let Some(setting) = find(id) else {
                    return plain("", "", String::new());
                };
                let value = self.book.get(id);
                let example = match setting.kind {
                    Kind::Text { example } => say::text(example),
                    Kind::Amount { empty, .. } => empty.map_or("", say::text),
                    _ => "",
                };
                let text = match (&value, value.amount()) {
                    (Value::Amount(None), _) => String::new(),
                    (_, Some(amount)) => {
                        let shown = setting.show(&value);
                        if setting.read(&shown).as_ref() == Ok(&value) {
                            shown
                        } else {
                            amount.to_string()
                        }
                    }
                    _ => value.word().to_owned(),
                };
                plain(setting.label.now(), example, text)
            }
            Key::Three(_) | Key::Token(_) => plain(
                tr!("Color"),
                "#D2202E",
                argentum_view::palette::hex(self.picked()),
            ),
            Key::Secret(_) => plain(tr!("API key"), tr!("Paste the key"), String::new()),
            Key::HuggingFace => plain(
                tr!("Hugging Face token"),
                tr!("Paste the token"),
                String::new(),
            ),
            Key::MonthLimit(id) => {
                let row = self.known.rows.iter().find(|row| row.profile_id == **id);
                let limit = row.and_then(|row| row.monthly_limit);
                let text = limit.map_or_else(String::new, shown_tokens);
                plain(tr!("Monthly limit"), tr!("No limit"), text)
            }
            Key::Room(id) => {
                let room = self.known.budgets.get(id.as_ref());
                let text =
                    room.map_or_else(String::new, |room| shown_tokens(room.usable_context_tokens));
                plain(tr!("Context size"), "32,768", text)
            }
            Key::Memory(id) => {
                let note = self.known.memory.iter().find(|note| note.id == *id);
                plain(
                    tr!("Memory"),
                    "",
                    note.map_or_else(String::new, |note| note.text.clone()),
                )
            }
            Key::Price(model, part) => plain(
                tr!("Price"),
                &say::decimal(0., 2),
                self.price(model, *part)
                    .map_or_else(String::new, |price| price.to_string()),
            ),
            Key::Steps => plain(
                tr!("Steps"),
                tr!("1. Look at the changed files"),
                self.steps(),
            ),
            Key::CompactAt(model) => {
                let mut points = self.known.compact_points();
                let point = points.find(|(value, _, _)| value == model.as_ref());
                point.map_or_else(
                    || plain("", "", String::new()),
                    |(_, short, percent)| {
                        plain(
                            &tr!("With {model} at", model = short),
                            "",
                            percent.to_string(),
                        )
                    },
                )
            }
            // Chosen from a list.
            Key::CompactWith | Key::Widget(_) | Key::HookPoint | Key::HookTool => {
                plain("", "", String::new())
            }
        }
    }

    /// Takes a typed value, or says why not.
    pub fn accept(
        &mut self,
        key: &Key,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        match key {
            Key::Setting(id) => {
                let id = *id;
                let setting = find(id).ok_or(tr!("Does not fit here"))?;
                let value = setting.read(text).map_err(|refused| refused.why(id))?;
                self.set(id, value, cx);
                match self.refused.take() {
                    Some((_, why)) => Err(why),
                    None => Ok(()),
                }
            }
            Key::Three(_) | Key::Token(_) => self.accept_color(text, cx),
            Key::Secret(provider) => {
                if text.is_empty() {
                    return Err(tr!("Paste a key first").into());
                }
                let provider = provider.to_string();
                let key = Secret::new(text.to_owned());
                self.job(Job::SaveKey { provider, key }, cx);
                Ok(())
            }
            Key::HuggingFace => {
                if text.is_empty() {
                    return Err(tr!("Paste a token first").into());
                }
                let token = Secret::new(text.to_owned());
                self.job(Job::SaveToken { token }, cx);
                Ok(())
            }
            Key::MonthLimit(id) => {
                let monthly_tokens = if text.is_empty() {
                    None
                } else {
                    let limit = Unit::Tokens.read(text).filter(|limit| *limit >= 1000);
                    Some(
                        limit
                            .and_then(|limit| u64::try_from(limit).ok())
                            .ok_or(tr!("At least 1,000 tokens"))?,
                    )
                };
                let profile_id = id.to_string();
                self.command(
                    AppCommand::SetProviderSpendLimit {
                        profile_id,
                        monthly_tokens,
                    },
                    cx,
                );
                Ok(())
            }
            Key::Room(id) => {
                let size = tokens(text).ok_or(tr!("From 1,024 to 100 million tokens"))?;
                let (profile_id, limits) = (id.to_string(), room(size));
                self.command(AppCommand::SaveProviderBudget { profile_id, limits }, cx);
                Ok(())
            }
            Key::Memory(id) => {
                let note = self.known.memory.iter().find(|note| note.id == *id);
                if !text.is_empty() && note.is_some_and(|note| note.text != text) {
                    let (id, text) = (*id, text.to_owned());
                    self.command(AppCommand::UpdateMemoryNote { id, text }, cx);
                }
                Ok(())
            }
            Key::Price(model, part) => {
                let price = if text.is_empty() {
                    None
                } else {
                    parse_price(&text.replace(',', ".")).map_err(|_| tr!("Not a price"))?
                };
                self.set_price(model, *part, price, cx);
                Ok(())
            }
            Key::Steps => {
                if !text.is_empty() && text != self.steps() {
                    let text = Some(text.to_owned());
                    self.command(AppCommand::DraftWorkflow { text }, cx);
                }
                Ok(())
            }
            Key::CompactAt(model) => {
                if let Some(command) = Known::read_compact_point(model, text)? {
                    self.command(command, cx);
                }
                Ok(())
            }
            Key::CompactWith | Key::Widget(_) | Key::HookPoint | Key::HookTool => Ok(()),
        }
    }

    // Lists

    fn choices(&self, setting: &Setting) -> Vec<Choice> {
        let mut list: Vec<Choice> = match setting.id {
            _ if setting.is_font() => {
                let default = setting.default();
                let best = Choice {
                    label: tr!("Recommended").into(),
                    ..Choice::new(default.word(), default.word())
                };
                let others = self.fonts.iter().filter(|font| **font != best.value);
                let others: Vec<Choice> = others.map(|font| Choice::new(font, "")).collect();
                std::iter::once(best).chain(others).collect()
            }
            "voice.name" => self
                .known
                .voices
                .iter()
                .map(|voice| Choice::new(voice, ""))
                .collect(),
            _ => {
                let models = self.known.models(setting.id);
                models.map(|one| Choice::model(one, &self.book)).collect()
            }
        };
        if let Kind::Pick { empty: Some(empty) } = setting.kind {
            list.insert(
                0,
                Choice {
                    value: "".into(),
                    label: say::look(empty).into(),
                    ..Choice::new("", "")
                },
            );
        }
        list
    }

    /// Whether the list of a setting is long enough to have a search.
    pub fn is_long(&mut self, id: &str, window: &Window) -> bool {
        let Some(setting) = find(id).filter(|one| matches!(one.kind, Kind::Pick { .. })) else {
            return false;
        };
        if setting.is_font() {
            self.read_fonts(window);
        }
        self.choices(setting).len() > SHORT
    }

    fn read_fonts(&mut self, window: &Window) {
        if self.fonts.is_empty() {
            let mut fonts: Vec<SharedString> = window
                .text_system()
                .all_font_names()
                .into_iter()
                .filter(|font| !font.starts_with(['@', '.']))
                .map(SharedString::from)
                .collect();
            fonts.sort_by_key(|font| font.to_lowercase());
            fonts.dedup();
            self.fonts = fonts;
        }
    }

    #[cfg(test)]
    pub fn list_fonts(&mut self, names: impl Iterator<Item = &'static str>) {
        self.fonts = names.map(SharedString::from).collect();
    }

    fn picker(
        &self,
        setting: &'static Setting,
        value: &Value,
        list: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = setting.id;
        let shown = match value.word().split_once('/') {
            Some((provider, model)) if setting.is_model() => {
                self.known.short_model_name(provider, model)
            }
            _ => setting.show(value),
        };
        let chosen = value.word().to_owned();
        self.pick(
            Key::Setting(id),
            setting.label.now(),
            shown,
            (setting.is_font(), chosen.into()),
            list,
            cx,
            move |this, value, cx| this.set(id, Value::Is(value), cx),
        )
    }

    /// A list to choose from, under its button.
    #[allow(clippy::too_many_arguments)]
    pub fn pick(
        &self,
        key: Key,
        label: impl Into<SharedString>,
        shown: impl Into<SharedString>,
        (fonts, chosen): (bool, SharedString),
        list: Vec<Choice>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let label = label.into();
        let open = self.open.as_ref() == Some(&key);
        let id = match &key {
            Key::Setting(id) => SharedString::from(*id),
            key => key.id(),
        };
        div()
            .relative()
            .min_w_0()
            .child(select(id.clone(), label.clone(), shown, open, cx).on_click(
                cx.listener(move |this, _, window, cx| this.toggle(key.clone(), window, cx)),
            ))
            .when(open, |slot| {
                let list = self.list(id, label, (fonts, chosen), list, cx, act);
                slot.child(below(list))
            })
            .into_any_element()
    }

    fn list(
        &self,
        id: SharedString,
        label: SharedString,
        (fonts, chosen): (bool, SharedString),
        list: Vec<Choice>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, String, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let look = theme(cx).clone();
        let act = std::rc::Rc::new(act);
        let long = list.len() > SHORT;
        let wanted = self.narrow.read(cx).text().trim().to_lowercase();
        let shown: std::rc::Rc<Vec<Choice>> = std::rc::Rc::new(
            list.into_iter()
                .filter(|one| {
                    let has = |text: &SharedString| text.to_lowercase().contains(&wanted);
                    !long || has(&one.label) || (fonts && has(&one.detail))
                })
                .collect(),
        );
        let places = shown.iter().filter_map(|one| one.takes.as_ref());
        let places = places.map(Takes::places).max().unwrap_or_default();
        let line = {
            let (look, shown) = (look.clone(), shown.clone());
            move |ix: usize, cx: &mut Context<Self>| {
                let one = &shown[ix];
                let is = one.value == chosen;
                let (value, act) = (one.value.clone(), act.clone());
                let (hover, focus) = (look.hover, look.accent_ink);
                div()
                    .id(("choice", ix))
                    .role(Role::ListBoxOption)
                    .named(one.label.clone())
                    .aria_selected(is)
                    .tab_index(0)
                    .w_full()
                    .h(look.space(34.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(look.round(7.))
                    .text_size(look.size(13.5))
                    .cursor_pointer()
                    .when(is, |row| row.bg(look.hover))
                    .hover(move |style| style.bg(hover))
                    .focus_visible(move |style| style.border_1().border_color(focus))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(fonts, |name| name.font_family(family(&one.value)))
                            .child(one.label.clone()),
                    )
                    .children(
                        one.takes
                            .clone()
                            .map(|one| takes(("takes", ix), one, places, cx)),
                    )
                    .when(!one.detail.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(one.detail.clone()),
                        )
                    })
                    .child(if is {
                        icon("check", look.text).into_any_element()
                    } else {
                        div().w(px(16.)).into_any_element()
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        act(this, value.to_string(), cx);
                        this.close_open(window, cx);
                    }))
            }
        };
        let count = shown.len();
        let height = look.space(34.) * count.min(9) as f32;
        let wide = if places > 0 {
            models_width(&look, self.across)
        } else if long {
            px(300.)
        } else {
            px(280.)
        };
        let body = div()
            .id("list")
            .role(Role::ListBox)
            .named(label)
            .w(wide)
            .p(px(5.))
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "down" => window.focus_next(cx),
                    "up" => window.focus_prev(cx),
                    _ => return,
                }
                cx.stop_propagation();
            })
            .when(long, |body| {
                body.child(
                    input(&look)
                        .mb(px(5.))
                        .child(icon_at("search", px(14.), look.text_3))
                        .child(div().flex_1().min_w_0().child(self.narrow.clone())),
                )
            })
            .child(if count == 0 {
                div()
                    .h(look.space(34.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .text_color(look.text_3)
                    .child(tr!("Nothing found"))
                    .into_any_element()
            } else if long {
                uniform_list(
                    "choices",
                    count,
                    cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                        range.map(|ix| line(ix, cx)).collect::<Vec<_>>()
                    }),
                )
                .h(height)
                .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .children((0..count).map(|ix| line(ix, cx)))
                    .into_any_element()
            });
        let body = div()
            .child(body)
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_open(window, cx)));
        floating(SharedString::from(format!("list {id}")), body, cx)
    }

    // Rows that are not settings

    /// A row that opens a page.
    pub fn go(
        &self,
        mark: Option<&'static str>,
        label: impl Into<SharedString>,
        value: Option<SharedString>,
        place: Place,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.opens(mark, label.into(), value, cx, move |this, window, cx| {
            this.show(place, window, cx)
        })
    }

    pub fn opens(
        &self,
        mark: Option<&'static str>,
        label: SharedString,
        value: Option<SharedString>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let look = theme(cx);
        self.pressable(label.clone(), cx, act)
            .children(mark.map(|mark| icon(mark, look.text_2)))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(value.filter(|value| !value.is_empty()).map(|value| {
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(look.size(13.))
                    .text_color(look.text_3)
                    .child(value)
            }))
            .child(icon_at("chevron-right", px(14.), look.text_3))
            .into_any_element()
    }

    /// A whole row that can be pressed.
    pub fn pressable(
        &self,
        label: SharedString,
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        pressable(label, cx).on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    /// Opens a page in the browser.
    pub fn link(
        &self,
        label: &'static str,
        address: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        let address = address.into();
        self.pressable(label.into(), cx, move |_, _, cx| cx.open_url(&address))
            .child(div().flex_1().child(label))
            .child(icon_at("external-link", px(14.), look.text_3))
            .into_any_element()
    }

    /// Something that is only read.
    pub fn fact(
        &self,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        let (label, value) = (label.into(), value.into());
        row(
            name(label.clone(), None, cx),
            div()
                .id(SharedString::from(format!("fact {label}")))
                .role(Role::Label)
                .aria_value(value.clone())
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(value),
            cx,
        )
        .into_any_element()
    }

    /// A button in a row.
    pub fn press(
        &self,
        id: impl Into<SharedString>,
        label: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        button(id.into(), label, cx)
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
            .into_any_element()
    }

    /// A button that is only a word.
    pub fn quiet(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        quiet(id.into(), label, cx)
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
            .into_any_element()
    }

    /// Takes something away. Quiet until the pointer is on it.
    pub fn bin(
        &self,
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        icon_button(id.into(), "trash", label.into(), cx)
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
            .into_any_element()
    }
}
