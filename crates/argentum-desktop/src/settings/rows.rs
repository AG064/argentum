// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One row for one setting, whatever its kind, and the rows that are not settings.

use argentum_view::settings::{Kind, Place, Reach, Refused, SETTINGS, Setting, Unit, Value, find};
use gpui::{
    AnyElement, Context, Div, Entity, FontWeight, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Role, SharedString, Window, div, prelude::*, px, relative,
    uniform_list,
};

use super::{Drag, Key, Settings, data::VOICES};
use crate::{
    field::Field,
    icons::{icon, icon_at},
    kit::{
        Named, Segments, below, button, floating, icon_button, input, name, panel, part_at, row,
        segments, select, slider, switch,
    },
    theme::{family, theme},
};

/// What is wrong with a value, in a few words.
pub fn why(id: &str, refused: Refused) -> String {
    match (refused, find(id).map(|setting| setting.kind)) {
        (Refused::OutOfRange { min, max }, Some(Kind::Amount { unit, .. })) => {
            format!("From {} to {}", unit.show(min), unit.show(max))
        }
        (Refused::NotANumber, _) => "Not a number".to_owned(),
        (Refused::Contrast, _) => "Text would be hard to read".to_owned(),
        _ => "Does not fit here".to_owned(),
    }
}

/// One line of an open list.
pub struct Choice {
    pub value: SharedString,
    pub label: SharedString,
    pub detail: SharedString,
}

impl Choice {
    fn new(value: &str, detail: &str) -> Self {
        Self {
            value: value.to_owned().into(),
            label: value.to_owned().into(),
            detail: detail.to_owned().into(),
        }
    }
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

impl Settings {
    /// A titled group of rows.
    pub fn section(
        &self,
        title: &'static str,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.section_with(title, None, rows, cx)
    }

    pub fn section_with(
        &self,
        title: &'static str,
        right: Option<AnyElement>,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        div()
            .pt(look.space(if title.is_empty() { 20. } else { 26. }))
            .when(!title.is_empty(), |section| {
                section.child(
                    div()
                        .pb(look.space(8.))
                        .px(px(2.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(look.size(12.5))
                        .text_color(look.text_2)
                        .child(
                            div()
                                .id(title)
                                .role(Role::Heading)
                                .named(title)
                                .font_weight(FontWeight::MEDIUM)
                                .child(title),
                        )
                        .children(right),
                )
            })
            .child(panel(rows, cx))
            .into_any_element()
    }

    /// The project a group counts for, beside its title.
    fn only_here(&self, cx: &Context<Self>) -> AnyElement {
        let look = theme(cx);
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(look.size(12.))
            .text_color(look.text_3)
            .child(icon_at("folder", px(12.), look.text_3))
            .child(self.data.projects.first().map_or("", |project| project.0))
            .into_any_element()
    }

    /// All settings of a page, by group.
    pub fn groups(&self, place: Place, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut names: Vec<&'static str> = Vec::new();
        for setting in SETTINGS.iter().filter(|setting| setting.place == place) {
            if !names.contains(&setting.group) {
                names.push(setting.group);
            }
        }
        names
            .into_iter()
            .filter_map(|group| self.group(place, group, Vec::new(), cx))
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
                setting.place == place && setting.group == group && self.book.is_shown(setting)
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
        Some(self.section_with(group, right, rows, cx))
    }

    pub fn one(&self, setting: &'static Setting, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let id = setting.id;
        let key = Key::Setting(id);
        let value = self.book.get(id);
        let control = match setting.kind {
            Kind::Switch => {
                let moved = self.moved.as_deref() == Some(id);
                switch(id, setting.label, value.on(), moved, cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let on = this.book.get(id).on();
                        this.moved = Some(id.into());
                        this.set(id, Value::On(!on), cx);
                    }))
                    .into_any_element()
            }
            Kind::Choice(choices) => {
                let long: usize = choices.iter().map(|(_, label)| label.len() + 4).sum();
                if long <= 46 {
                    let labels: Vec<&'static str> =
                        choices.iter().map(|(_, label)| *label).collect();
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
                            value: (*word).into(),
                            label: (*label).into(),
                            detail: "".into(),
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
                    SharedString::from(example)
                } else {
                    value.word().to_owned().into()
                };
                self.text_value(key, setting.label, shown, empty, Stands::Text(px(260.)), cx)
            }
        };
        let note = (!setting.note.is_empty()).then(|| SharedString::from(setting.note));
        let label = name(setting.label, note, cx);
        self.with_refusal(key, row(label, control, cx), cx)
    }

    /// Why a value was not taken, under its row.
    pub fn with_refusal(&self, key: Key, row: Div, cx: &Context<Self>) -> AnyElement {
        let look = theme(cx);
        let refused = self.refused.as_ref().filter(|(at, _)| *at == key);
        div()
            .child(row)
            .children(refused.map(|(_, why)| {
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
                    .child(why.clone())
            }))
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
        let bar = slider(id, setting.label, part(amount), usual, &self.places, cx)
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
                setting.label,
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
                    format!("{label}: {}", setting.label),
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
            .child(one("less", "minus", "Less", -1, cx))
            .child(self.text_value(
                Key::Setting(id),
                setting.label,
                shown,
                value.amount().is_none(),
                Stands::Middle(px(112.)),
                cx,
            ))
            .child(one("more", "plus", "More", 1, cx))
            .into_any_element()
    }

    /// A value that turns into a field when it is pressed.
    pub fn text_value(
        &self,
        key: Key,
        label: &'static str,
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
        if let Some(field) = self.is_typing(key) {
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
            .on_click(cx.listener(move |this, _, window, cx| this.begin(key, window, cx)))
            .into_any_element()
    }

    /// Name, example and text of a field that is about to open.
    pub fn typed(&self, key: Key) -> (SharedString, SharedString, String) {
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
                    Kind::Text { example } => example,
                    Kind::Amount { empty, .. } => empty.unwrap_or(""),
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
                plain(setting.label, example, text)
            }
            Key::Three(_) | Key::Token(_) => plain(
                "Color",
                "#D2202E",
                argentum_view::palette::hex(self.picked()),
            ),
            Key::Provider(_) | Key::NewProvider(_) => {
                plain("API key", "Paste the key", String::new())
            }
            Key::HuggingFace => plain("Hugging Face token", "Paste the token", String::new()),
            Key::MonthLimit(ix) => {
                let limit = self.data.providers.get(ix).and_then(|one| one.limit);
                let text = limit.map_or_else(String::new, |limit| Unit::Tokens.show(limit));
                plain("Monthly limit", "No limit", text)
            }
            Key::NewMemory => plain("Add a memory", "Add a memory", String::new()),
            Key::Memory(ix) => plain(
                "Memory",
                "",
                self.data.memory.get(ix).cloned().unwrap_or_default(),
            ),
            Key::NewCorrection => plain(
                "What should it have done?",
                "What should it have done?",
                String::new(),
            ),
            Key::NewSource => plain("Address", "https://limits.example.com/you", String::new()),
            Key::Price(model, part) => plain(
                "Price",
                "0.00",
                self.data
                    .prices
                    .get(model)
                    .map_or_else(String::new, |(_, prices)| prices[part].clone()),
            ),
        }
    }

    /// Takes a typed value, or says why not.
    pub fn accept(
        &mut self,
        key: Key,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        match key {
            Key::Setting(id) => {
                let setting = find(id).ok_or("Does not fit here")?;
                let value = setting.read(text).map_err(|refused| why(id, refused))?;
                self.set(id, value, cx);
                match self.refused.take() {
                    Some((_, why)) => Err(why),
                    None => Ok(()),
                }
            }
            Key::Three(_) | Key::Token(_) => self.accept_color(text, cx),
            Key::Provider(ix) => {
                if text.is_empty() {
                    return Err("Paste a key first".into());
                }
                if let Some(provider) = self.data.providers.get_mut(ix) {
                    provider.key = true;
                    self.say("Key saved", false, cx);
                }
                Ok(())
            }
            Key::NewProvider(ix) => self.accept_provider(ix, text, cx),
            Key::HuggingFace => {
                if text.is_empty() {
                    return Err("Paste a token first".into());
                }
                self.data.token = true;
                self.say("Token saved", false, cx);
                Ok(())
            }
            Key::MonthLimit(ix) => {
                let limit = if text.is_empty() {
                    None
                } else {
                    find("usage.run-tokens")
                        .and_then(|tokens| tokens.read(text).ok())
                        .ok_or("From 1,000 to 1,000 million")?
                        .amount()
                };
                if let Some(provider) = self.data.providers.get_mut(ix) {
                    provider.limit = limit;
                }
                Ok(())
            }
            Key::NewMemory => {
                if !text.is_empty() {
                    self.data.memory.insert(0, text.to_owned());
                }
                Ok(())
            }
            Key::Memory(ix) => {
                if let Some(memory) = self.data.memory.get_mut(ix).filter(|_| !text.is_empty()) {
                    text.clone_into(memory);
                }
                Ok(())
            }
            Key::NewCorrection => {
                if !text.is_empty() {
                    self.data.corrections.insert(0, text.to_owned());
                }
                Ok(())
            }
            Key::NewSource => {
                if text.is_empty() {
                    return Ok(());
                }
                if !text.starts_with("https://") || text.len() < 12 || text.contains(' ') {
                    return Err("Starts with https://".into());
                }
                self.data.sources.push(text.to_owned());
                Ok(())
            }
            Key::Price(model, part) => {
                let price: f64 = text
                    .replace(',', ".")
                    .parse()
                    .ok()
                    .filter(|price| (0. ..=10_000.).contains(price))
                    .ok_or("Not a number")?;
                if let Some((_, prices)) = self.data.prices.get_mut(model) {
                    prices[part] = format!("{price:.2}");
                }
                Ok(())
            }
        }
    }

    // Lists

    fn choices(&self, setting: &Setting) -> Vec<Choice> {
        let mut list: Vec<Choice> = match setting.id {
            _ if setting.is_font() => {
                let default = setting.default();
                let best = Choice {
                    label: "Recommended".into(),
                    ..Choice::new(default.word(), default.word())
                };
                let others = self.fonts.iter().filter(|font| **font != best.value);
                let others: Vec<Choice> = others.map(|font| Choice::new(font, "")).collect();
                std::iter::once(best).chain(others).collect()
            }
            "voice.name" => VOICES
                .iter()
                .map(|(voice, language)| Choice::new(voice, language))
                .collect(),
            _ => {
                let hosted = self.data.providers.iter().flat_map(|provider| {
                    provider
                        .models
                        .iter()
                        .map(|(model, _)| Choice::new(model, provider.name))
                });
                let local = self
                    .data
                    .local
                    .iter()
                    .map(|model| Choice::new(model.name, "This computer"));
                hosted.chain(local).collect()
            }
        };
        if let Kind::Pick { empty: Some(empty) } = setting.kind {
            list.insert(
                0,
                Choice {
                    value: "".into(),
                    label: empty.into(),
                    detail: "".into(),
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
        let key = Key::Setting(setting.id);
        let open = self.open == Some(key);
        let shown = setting.show(value);
        div()
            .relative()
            .min_w_0()
            .child(
                select(setting.id, setting.label, shown, open, cx)
                    .on_click(cx.listener(move |this, _, window, cx| this.toggle(key, window, cx))),
            )
            .when(open, |slot| {
                slot.child(below(self.list(setting, value.word(), list, cx)))
            })
            .into_any_element()
    }

    fn list(
        &self,
        setting: &'static Setting,
        chosen: &str,
        list: Vec<Choice>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let look = theme(cx).clone();
        let id = setting.id;
        let fonts = setting.is_font();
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
        let chosen: SharedString = chosen.to_owned().into();
        let line = {
            let (look, shown) = (look.clone(), shown.clone());
            move |ix: usize, cx: &mut Context<Self>| {
                let one = &shown[ix];
                let is = one.value == chosen;
                let value = one.value.clone();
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
                        this.set(id, Value::Is(value.to_string()), cx);
                        this.close_open(window, cx);
                    }))
            }
        };
        let count = shown.len();
        let height = look.space(34.) * count.min(9) as f32;
        let body = div()
            .id("list")
            .role(Role::ListBox)
            .named(setting.label)
            .w(px(if long { 300. } else { 280. }))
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
                    .child("Nothing found")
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
            .children(value.map(|value| {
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
        let look = theme(cx);
        let (hover, pressed, focus) = (look.hover, look.pressed, look.accent_ink);
        let id = SharedString::from(format!("row {label}"));
        div()
            .id(id.clone())
            .group(id.clone())
            .relative()
            .role(Role::Button)
            .named(label)
            .tab_index(0)
            .w_full()
            .min_h(look.space(50.))
            .px(px(16.))
            .py(look.space(9.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(look.round(11.))
            .text_size(look.size(13.5))
            .line_height(relative(1.4))
            .cursor_pointer()
            .focus_visible(move |style| style.border_1().border_color(focus))
            // Stands inside the panel, so its corners never meet the panel's.
            .child(
                div()
                    .absolute()
                    .inset(px(4.))
                    .rounded(look.round(8.))
                    .group_hover(id.clone(), move |style| style.bg(hover))
                    .id("over")
                    .group_active(id, move |style| style.bg(pressed)),
            )
            .on_click(cx.listener(move |this, _, window, cx| act(this, window, cx)))
    }

    /// Opens a page in the browser.
    pub fn link(
        &self,
        label: &'static str,
        address: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        self.pressable(label.into(), cx, move |_, _, cx| cx.open_url(address))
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
        let look = theme(cx);
        let label = label.into();
        let (hover, text, focus) = (look.hover, look.text, look.accent_ink);
        div()
            .id(id.into())
            .role(Role::Button)
            .named(label.clone())
            .tab_index(0)
            .flex_none()
            .h(look.space(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .rounded(look.round(7.))
            .text_size(look.size(12.5))
            .text_color(look.text_2)
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(text))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(label)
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

    /// A field that is always open, for adding to a list.
    pub fn adding(
        &self,
        key: Key,
        label: &'static str,
        field: Option<&Entity<Field>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        match field {
            Some(field) => {
                let frame = div()
                    .w_full()
                    .min_h(look.space(50.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .child(
                        input(look)
                            .flex_1()
                            .min_w_0()
                            .border_color(look.silver)
                            .child(field.clone()),
                    );
                self.with_refusal(key, frame, cx)
            }
            None => self
                .pressable(label.into(), cx, move |this, window, cx| {
                    this.begin(key, window, cx)
                })
                .text_color(look.text_2)
                .child(icon("plus", look.text_2))
                .child(label)
                .into_any_element(),
        }
    }
}
