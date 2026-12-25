// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is asked over the page: what an item can reach before it is turned on or
//! updated, the key it needs, and an own server or skill. Like every question about
//! access it has its own colours, which a theme cannot change.

use argentum_view::market::{Area, By, Entry, Kind, Need, Refused, Review, Shelf, Text};
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, IntoElement,
    Role, SharedString, Stateful, Window, anchored, deferred, div, point, prelude::*, px, relative,
};

use super::{Market, MarketEvent, Sheet, pages::lower};
use crate::{
    field::{Field, FieldEvent},
    icons::icon_at,
    kit::{Named, Segments, segments},
    shell::{NextControl, PreviousControl},
    theme::{arrive, theme, trust},
};

/// Where the buttons of the window stand. They work while something is asked.
const WINDOW_BUTTONS: f32 = 146.;
const HEADER: f32 = 48.;

struct Asked {
    title: SharedString,
    /// The variant or version it is about.
    about: Option<SharedString>,
    yes: &'static str,
    no: &'static str,
}

impl Market {
    pub(super) fn open_sheet(&mut self, sheet: Sheet, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_none() {
            self.from = window.focused(cx);
        }
        self.refused = None;
        self.fields = match &sheet {
            Sheet::TurnOn(Review {
                need: Some(need), ..
            })
            | Sheet::Key(_, _, need) => vec![typed(need, cx)],
            Sheet::Add { skill: false } => vec![
                line("Name", "Notes", cx),
                line("Address or program", "https://mcp.example.com", cx),
            ],
            Sheet::Add { skill: true } => vec![line("Folder", r"C:\skills\notes", cx)],
            Sheet::TurnOn(_) | Sheet::Update(_) => Vec::new(),
        };
        self.field_watch = self
            .fields
            .iter()
            .map(|field| {
                cx.subscribe_in(field, window, |this, _, event, window, cx| match event {
                    FieldEvent::Changed => {
                        this.refused = None;
                        cx.notify();
                    }
                    FieldEvent::Submitted => this.confirm(window, cx),
                })
            })
            .collect();
        let first = self.fields.first().map(|field| field.focus_handle(cx));
        // Enter does nothing dangerous by itself.
        window.focus(first.as_ref().unwrap_or(&self.cancel), cx);
        self.sheet = Some(sheet);
        cx.notify();
    }

    pub(super) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.take().is_none() {
            return;
        }
        // A key that was typed is gone with its field.
        self.fields.clear();
        self.field_watch.clear();
        self.refused = None;
        self.then_chat = None;
        let back = self.from.take().unwrap_or_else(|| self.focus.clone());
        window.focus(&back, cx);
        cx.notify();
    }

    fn refuse(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refused = Some(text.into());
        if let Some(first) = self.fields.first() {
            window.focus(&first.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn written(&self, ix: usize, cx: &App) -> String {
        self.fields
            .get(ix)
            .map_or_else(String::new, |field| field.read(cx).text().trim().to_owned())
    }

    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.sheet {
            None => {}
            Some(Sheet::TurnOn(review)) => {
                let review = review.clone();
                let text = self.written(0, cx);
                if let Some(need) = &review.need
                    && !need.accepts(&text)
                {
                    return self.refuse(missing(need, &text), window, cx);
                }
                let done = self.change(cx, |shelf| shelf.turn_on(&review, true, By::Owner));
                if done.is_err() {
                    return self.refuse("This changed. Close it and look again", window, cx);
                }
                if review.need.as_ref().is_some_and(|need| !need.secret) {
                    cx.emit(MarketEvent::SearchAddress(text));
                }
                self.moved = Some(review.item.clone());
                self.looked = None;
                let chat = self.then_chat.take();
                self.close_sheet(window, cx);
                if let Some(model) = chat {
                    cx.emit(MarketEvent::Chat(model));
                }
            }
            Some(Sheet::Update(review)) => {
                let review = review.clone();
                let got = self.change(cx, |shelf| {
                    shelf.update(&review.item, Some(&review), By::Owner)
                });
                if got.is_err() {
                    return self.refuse("This changed. Close it and look again", window, cx);
                }
                self.close_sheet(window, cx);
                self.after_update(&review.item, cx);
            }
            Some(Sheet::Key(item, variant, need)) => {
                let (item, variant) = (item.clone(), variant.clone());
                let text = self.written(0, cx);
                if !need.accepts(&text) {
                    let why = missing(need, &text);
                    return self.refuse(why, window, cx);
                }
                self.change(cx, |shelf| shelf.answer(&item, &variant, true));
                self.close_sheet(window, cx);
                self.say("Saved", cx);
            }
            Some(Sheet::Add { skill }) => {
                let (first, second) = (self.written(0, cx), self.written(1, cx));
                let skill = *skill;
                if !skill && first.is_empty() {
                    return self.refuse("Enter a name", window, cx);
                }
                let added = self.change(cx, |shelf| {
                    if skill {
                        shelf.add_skill(&first, By::Owner)
                    } else {
                        shelf.add_server(&first, &second, By::Owner)
                    }
                });
                match added {
                    Ok(id) => {
                        self.close_sheet(window, cx);
                        self.show_item(id, window, cx);
                    }
                    Err(why) => {
                        let text = match why {
                            Refused::Name => "There is already one with this name",
                            _ if skill => "Enter the full path of a folder",
                            _ => "Enter an https address or a program",
                        };
                        self.refuse(text, window, cx);
                    }
                }
            }
        }
    }

    pub(super) fn sheet(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sheet = self.sheet.as_ref()?;
        let look = theme(cx).clone();
        let trust = trust::colors();
        let shelf = self.shelf.read(cx);
        let asked = asked(sheet, shelf);
        let whole = window.viewport_size();
        let shade = gpui::black().opacity(0.56);
        let body = match sheet {
            Sheet::TurnOn(review) => self.reads(review, cx),
            Sheet::Update(review) => self.compares(review, cx),
            Sheet::Key(..) => self.typing(cx),
            Sheet::Add { skill } => {
                let choice = segments(
                    "own",
                    &["MCP server", "Skill"],
                    usize::from(*skill),
                    &Segments::asking(),
                    cx.listener(|this, ix: &usize, window, cx| {
                        let from = this.from.take();
                        this.open_sheet(Sheet::Add { skill: *ix == 1 }, window, cx);
                        this.from = from;
                    }),
                );
                let mut body = vec![choice.w_full().mt(px(16.)).into_any_element()];
                body.extend(self.typing(cx));
                body
            }
        };
        let head = div()
            .flex()
            .items_center()
            .gap(px(11.))
            .child(icon_at(
                if matches!(sheet, Sheet::TurnOn(_) | Sheet::Update(_)) {
                    "shield-check"
                } else if matches!(sheet, Sheet::Key(..)) {
                    "key"
                } else {
                    "plus"
                },
                px(19.),
                trust.mark,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(asked.title.clone()),
            )
            .children(asked.about.map(|about| {
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(trust.text_2)
                    .child(about)
            }));
        let refused = self.refused.clone().map(|text| {
            div()
                .id("refused")
                .role(Role::Alert)
                .named(text.clone())
                .pt(px(9.))
                .text_size(px(12.5))
                .text_color(trust.mark)
                .child(text)
        });
        let buttons = div()
            .flex_none()
            .pt(px(18.))
            .flex()
            .justify_end()
            .gap(px(8.))
            .child(
                answer("sheet-no", asked.no, false)
                    .track_focus(&self.cancel)
                    .on_click(cx.listener(|this, _, window, cx| this.close_sheet(window, cx))),
            )
            .child(
                answer("sheet-yes", asked.yes, true)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            );
        let card = div()
            .id("sheet")
            .role(Role::AlertDialog)
            .named(asked.title)
            .track_focus(&self.sheet_focus)
            .on_action(cx.listener(|this, _: &NextControl, window, cx| this.step(true, window, cx)))
            .on_action(
                cx.listener(|this, _: &PreviousControl, window, cx| this.step(false, window, cx)),
            )
            .w_full()
            .max_w(px(480.))
            .max_h(whole.height - px(2. * HEADER))
            .occlude()
            .flex()
            .flex_col()
            .p(px(20.))
            .rounded(px(16.))
            .bg(trust.surface)
            .border_1()
            .border_color(trust.line)
            .shadow(look.floating())
            .text_size(px(13.5))
            .line_height(relative(1.45))
            .text_color(trust.text)
            .child(head)
            .child(
                div()
                    .id("sheet-body")
                    .flex_initial()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(body)
                    .children(refused),
            )
            .child(buttons)
            .with_animation("sheet-opens", arrive(), |card, time| {
                card.opacity(time).mt(px(12. * (1. - time)))
            });
        let over = div()
            .w(whole.width)
            .h(whole.height)
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .px(px(24.))
            // The window can still be moved aside, made small or closed.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(px(WINDOW_BUTTONS))
                    .h(px(HEADER))
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(px(WINDOW_BUTTONS))
                    .h(px(HEADER))
                    .occlude()
                    .bg(shade),
            )
            .child(
                div()
                    .absolute()
                    .top(px(HEADER))
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .occlude()
                    .bg(shade),
            )
            .child(card);
        Some(
            deferred(anchored().position(point(px(0.), px(0.))).child(over))
                .with_priority(3)
                .into_any_element(),
        )
    }

    /// Tab stays inside while something is asked.
    fn step(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        for _ in 0..500 {
            if on {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if self.sheet_focus.contains_focused(window, cx) {
                return;
            }
        }
        window.focus(&self.cancel, cx);
    }

    fn typing(&self, cx: &App) -> Vec<AnyElement> {
        self.fields
            .iter()
            .map(|field| self.typing_line(field, cx))
            .collect()
    }

    fn typing_line(&self, field: &Entity<Field>, cx: &App) -> AnyElement {
        let trust = trust::colors();
        div()
            .pt(px(16.))
            .child(
                div()
                    .pb(px(6.))
                    .text_size(px(12.5))
                    .text_color(trust.text_2)
                    .child(field.read(cx).label()),
            )
            .child(
                div()
                    .h(px(38.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .rounded(px(9.))
                    .bg(trust.code)
                    .border_1()
                    .border_color(trust.line)
                    .child(div().flex_1().min_w_0().child(field.clone())),
            )
            .into_any_element()
    }

    /// What it can reach, read before it is turned on.
    fn reads(&self, review: &Review, cx: &App) -> Vec<AnyElement> {
        let mut body = self.typing(cx);
        body.push(table("Can reach", &review.access, None));
        let trust = trust::colors();
        let shelf = self.shelf.read(cx);
        let variant = shelf
            .find(&review.item)
            .and_then(|item| item.variant(&review.variant));
        let mut notes: Vec<SharedString> = Vec::new();
        if let Some(parent) = &review.parent {
            notes.push(format!("Also turns on {parent}").into());
        }
        if let Some(variant) = variant {
            notes.extend(variant.cost.clone().map(Into::into));
            if variant.unofficial {
                notes.push("Unofficial, so it may stop working".into());
            }
        }
        if !notes.is_empty() {
            body.push(
                div()
                    .pt(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .text_size(px(12.5))
                    .text_color(trust.text_2)
                    .children(notes)
                    .into_any_element(),
            );
        }
        body
    }

    /// What an update could reach that the version here cannot.
    fn compares(&self, review: &Review, _: &App) -> Vec<AnyElement> {
        let trust = trust::colors();
        let parts = [
            ("New access", &review.compared.new, Some(trust.mark)),
            ("Unchanged", &review.compared.same, None),
            ("No longer", &review.compared.gone, None),
        ];
        parts
            .into_iter()
            .filter(|(_, entries, _)| !entries.is_empty())
            .map(|(title, entries, color)| table(title, entries, color))
            .collect()
    }
}

fn line(label: &'static str, example: &'static str, cx: &mut App) -> Entity<Field> {
    cx.new(|cx| Field::new(label, example, 1, cx).asking())
}

fn typed(need: &Need, cx: &mut App) -> Entity<Field> {
    let need = need.clone();
    cx.new(|cx| {
        let field = Field::new(need.name, need.example, 1, cx).asking();
        if need.secret { field.secret() } else { field }
    })
}

/// Why what was typed is not enough.
fn missing(need: &Need, text: &str) -> String {
    if text.is_empty() {
        format!("Enter the {}", lower(&need.name))
    } else {
        "This is not a valid address".to_owned()
    }
}

fn asked(sheet: &Sheet, shelf: &Shelf) -> Asked {
    let called = |id: &Text| {
        shelf
            .find(id)
            .map_or_else(String::new, |item| item.name.to_string())
    };
    match sheet {
        Sheet::TurnOn(review) => {
            let item = shelf.find(&review.item);
            let variant = item.filter(|item| item.variants.len() > 1);
            let variant = variant.and_then(|item| item.variant(&review.variant));
            // "Turn on Nothing else" reads as a name, so a skill says what it is.
            let what = match item.map(|item| item.kind) {
                Some(Kind::Skill) => " skill",
                _ => "",
            };
            Asked {
                title: format!("Turn on {}{what}?", called(&review.item)).into(),
                about: variant.map(|variant| variant.name.clone().into()),
                yes: "Turn on",
                no: "Cancel",
            }
        }
        Sheet::Update(review) => Asked {
            title: format!("Update {}?", called(&review.item)).into(),
            about: review.update.clone().map(Into::into),
            yes: "Update",
            no: "Not now",
        },
        Sheet::Key(item, _, need) => Asked {
            title: format!("Replace the {}", lower(&need.name)).into(),
            about: Some(called(item).into()),
            yes: "Save",
            no: "Cancel",
        },
        Sheet::Add { .. } => Asked {
            title: "Add your own".into(),
            about: None,
            yes: "Add",
            no: "Cancel",
        },
    }
}

fn answer(id: &'static str, label: &'static str, main: bool) -> Stateful<gpui::Div> {
    let trust = trust::colors();
    let (hover, ring) = (trust.other_hover, trust.mark);
    div()
        .id(id)
        .role(Role::Button)
        .named(label)
        .tab_index(0)
        .h(px(36.))
        .px(px(16.))
        .flex()
        .items_center()
        .rounded(px(9.))
        .border_1()
        .border_color(gpui::transparent_black())
        .bg(if main { trust.yes } else { trust.other })
        .text_color(if main { trust.yes_text } else { trust.text })
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| {
            if main {
                style.opacity(0.9)
            } else {
                style.bg(hover)
            }
        })
        .focus_visible(move |style| style.border_color(ring))
        .child(label)
}

/// Access as rows: what it is about, what exactly, and whether it asks each time.
fn table(title: &'static str, entries: &[Entry], color: Option<gpui::Hsla>) -> AnyElement {
    let trust = trust::colors();
    let mut areas: Vec<Area> = entries.iter().map(|entry| entry.area).collect();
    areas.sort();
    areas.dedup();
    let rows = areas.into_iter().enumerate().map(|(ix, area)| {
        let lines = entries.iter().filter(|entry| entry.area == area);
        let lines = lines.map(|entry| {
            let what = SharedString::from(entry.what.clone());
            let asks = if entry.asks { ", asks first" } else { "" };
            div()
                .id(SharedString::from(format!("{title} {area:?} {what}")))
                .role(Role::Label)
                .aria_value(format!("{title}. {}: {what}{asks}", area.label()))
                .flex()
                .items_start()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(what))
                .when(entry.asks, |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            // As high as the first line beside it.
                            .line_height(px(19.6))
                            .text_color(trust.text_2)
                            .child("Asks first"),
                    )
                })
        });
        div()
            .px(px(13.))
            .py(px(10.))
            .flex()
            .gap(px(14.))
            .when(ix > 0, |row| {
                row.border_t_1().border_color(trust.line.opacity(0.1))
            })
            .child(
                div()
                    .flex_none()
                    .w(px(98.))
                    .text_color(trust.text_2)
                    .child(area.label()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(lines),
            )
    });
    div()
        .pt(px(16.))
        .child(
            div()
                .pb(px(6.))
                .text_size(px(12.5))
                .text_color(color.unwrap_or(trust.text_2))
                .child(title),
        )
        .child(
            div()
                .rounded(px(10.))
                .bg(trust.code)
                .border_1()
                .border_color(color.map_or(trust.line.opacity(0.1), |color| color.opacity(0.5)))
                .children(rows),
        )
        .into_any_element()
}
