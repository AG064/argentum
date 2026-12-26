// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is asked over the page: what an item can reach before it is turned on or
//! updated, the key it needs, an own server or skill, and what a removal deletes. Like
//! every question about access it has its own colours, which a theme cannot change.

use argentum_view::market::{
    Area, By, ENGINE, Entry, Item, Kind, Need, PROGRAMS, Refused, Review, Shelf, Text, size,
};
use gpui::{
    AnimationExt, AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, IntoElement,
    PathPromptOptions, Role, SharedString, Stateful, Window, anchored, deferred, div, point,
    prelude::*, px, relative,
};

use super::{Market, Sheet, pages::lower};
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

/// The fields of an own server.
const NAME: usize = 0;
const ADDRESS: usize = 1;
const KEY: usize = 2;
const KEY_NAME: usize = 3;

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
                line(address(), "https://mcp.example.com", cx),
                cx.new(|cx| {
                    let field = Field::new("Key, if it needs one", "Paste the key", 1, cx);
                    field.asking().secret()
                }),
                line(
                    "Variable the program reads the key from",
                    "NOTES_API_KEY",
                    cx,
                ),
            ],
            Sheet::Add { skill: true } => vec![line("Folder", folder(), cx)],
            Sheet::TurnOn(_) | Sheet::Update(_) | Sheet::Remove(..) => Vec::new(),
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
        let back = self.from.take().unwrap_or_else(|| self.focus.clone());
        window.focus(&back, cx);
        cx.notify();
    }

    /// Says why not, and leads to the field it is about.
    fn refuse(
        &mut self,
        field: usize,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refused = Some(text.into());
        if let Some(field) = self.fields.get(field) {
            window.focus(&field.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn written(&self, ix: usize, cx: &App) -> String {
        self.fields
            .get(ix)
            .map_or_else(String::new, |field| field.read(cx).text().trim().to_owned())
    }

    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const CHANGED: &str = "This changed. Close it and look again";
        match &self.sheet {
            None => {}
            Some(Sheet::TurnOn(review)) => {
                let review = review.clone();
                let text = self.written(0, cx);
                if let Some(need) = &review.need
                    && !need.accepts(&text)
                {
                    return self.refuse(0, missing(need, &text), window, cx);
                }
                let done = self.act(cx, |shelf| shelf.turn_on(&review, Some(&text), By::Owner));
                if done.is_err() {
                    return self.refuse(0, CHANGED, window, cx);
                }
                self.moved = Some(review.item);
                self.looked = None;
                self.close_sheet(window, cx);
            }
            Some(Sheet::Update(review)) => {
                let review = review.clone();
                let done = self.act(cx, |shelf| {
                    shelf.update(&review.item, Some(&review), By::Owner)
                });
                if done.is_err() {
                    return self.refuse(0, CHANGED, window, cx);
                }
                self.close_sheet(window, cx);
            }
            Some(Sheet::Key(item, variant, need)) => {
                let (item, variant) = (item.clone(), variant.clone());
                let text = self.written(0, cx);
                if !need.accepts(&text) {
                    let why = missing(need, &text);
                    return self.refuse(0, why, window, cx);
                }
                let saved = self.act(cx, |shelf| {
                    shelf.save_key(&item, &variant, &text, By::Owner)
                });
                if saved.is_err() {
                    return self.refuse(0, CHANGED, window, cx);
                }
                self.close_sheet(window, cx);
            }
            Some(Sheet::Remove(item, variant)) => {
                let (item, variant) = (item.clone(), variant.clone());
                // Nothing to remove is what was wanted.
                let _ = self.act(cx, |shelf| shelf.remove(&item, &variant, By::Owner));
                self.close_sheet(window, cx);
            }
            Some(Sheet::Add { skill }) => self.add(*skill, window, cx),
        }
    }

    fn add(&mut self, skill: bool, window: &mut Window, cx: &mut Context<Self>) {
        let [first, at, key, variable] =
            [NAME, ADDRESS, KEY, KEY_NAME].map(|ix| self.written(ix, cx));
        if !skill && first.is_empty() {
            return self.refuse(NAME, "Enter a name", window, cx);
        }
        let added = self.change(cx, |shelf| {
            if skill {
                shelf.add_skill(&first, By::Owner)
            } else {
                let key = (!key.is_empty()).then_some((&*variable, &*key));
                shelf.add_server(&first, &at, key, By::Owner)
            }
        });
        let (field, why) = match added {
            Ok((id, orders)) => {
                self.send(orders, cx);
                self.close_sheet(window, cx);
                return self.show_item(id, window, cx);
            }
            Err(Refused::Name) => (NAME, "There is already one with this name"),
            Err(Refused::Key) => (KEY_NAME, "Enter a name in capitals, such as API_KEY"),
            Err(_) if skill => (NAME, "Enter the full path of a folder"),
            Err(_) if PROGRAMS => (ADDRESS, "Enter an https address or a program"),
            Err(_) => (ADDRESS, "Enter an https address"),
        };
        self.refuse(field, why, window, cx);
    }

    /// Whether a field is there now. A program is told its key by name.
    pub(super) fn is_asked(&self, field: usize, cx: &App) -> bool {
        let at = self.written(ADDRESS, cx);
        let program = !at.is_empty() && !at.contains("://");
        field != KEY_NAME || (program && !self.written(KEY, cx).is_empty())
    }

    /// Lets the person choose the folder with the system's own window.
    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else {
                return;
            };
            let folder = folders.first().map(|folder| folder.display().to_string());
            this.update_in(cx, |this, window, cx| {
                let skill = matches!(this.sheet, Some(Sheet::Add { skill: true }));
                if let (Some(folder), Some(field), true) = (folder, this.fields.first(), skill) {
                    field.update(cx, |field, cx| field.fill(&folder, window, cx));
                }
            })
            .ok();
        })
        .detach();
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
            Sheet::Remove(item, variant) => loses(shelf, item, variant),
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
                match sheet {
                    Sheet::TurnOn(_) | Sheet::Update(_) => "shield-check",
                    Sheet::Key(..) => "key",
                    Sheet::Add { .. } => "plus",
                    Sheet::Remove(..) => "trash",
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

    fn typing(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let own = matches!(self.sheet, Some(Sheet::Add { .. }));
        let shown = (0..self.fields.len()).filter(|ix| !own || self.is_asked(*ix, cx));
        let shown: Vec<usize> = shown.collect();
        shown
            .into_iter()
            .map(|ix| self.typing_line(ix, cx))
            .collect()
    }

    fn typing_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let trust = trust::colors();
        let field = &self.fields[ix];
        let folder = matches!(self.sheet, Some(Sheet::Add { skill: true }));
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
                    .child(div().flex_1().min_w_0().child(field.clone()))
                    .when(folder, |row| {
                        row.pr(px(5.)).child(
                            answer("choose-folder", "Choose", false)
                                .h(px(28.))
                                .px(px(11.))
                                .rounded(px(7.))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.choose_folder(window, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }

    /// What it can reach, read before it is turned on.
    fn reads(&self, review: &Review, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = self.typing(cx);
        body.push(table("Can reach", &review.access, None));
        let shelf = self.shelf.read(cx);
        let variant = shelf
            .find(&review.item)
            .and_then(|item| item.variant(&review.variant));
        let mut notes: Vec<SharedString> = Vec::new();
        if let Some(parent) = &review.parent {
            notes.push(format!("Also turns on {parent}").into());
        }
        if let Some(variant) = variant {
            let requires = variant.requires.as_ref();
            notes.extend(requires.map(|what| format!("Needs {what}").into()));
            notes.extend(variant.cost.clone().map(Into::into));
        }
        if !notes.is_empty() {
            body.push(notes_below(notes));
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

fn notes_below(notes: Vec<SharedString>) -> AnyElement {
    div()
        .pt(px(12.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .text_size(px(12.5))
        .text_color(trust::colors().text_2)
        .children(notes)
        .into_any_element()
}

const fn address() -> &'static str {
    if PROGRAMS {
        "Address or program"
    } else {
        "Address"
    }
}

const fn folder() -> &'static str {
    if cfg!(windows) {
        r"C:\skills\notes"
    } else {
        "/home/you/skills/notes"
    }
}

/// What goes with an item that is removed.
fn loses(shelf: &Shelf, item: &Text, variant: &Text) -> Vec<AnyElement> {
    let Some(item) = shelf.find(item) else {
        return Vec::new();
    };
    vec![notes_below(vec![gone_with(shelf, item, variant).into()])]
}

fn gone_with(shelf: &Shelf, item: &Item, variant: &str) -> String {
    let bytes = item.variant(variant).and_then(|one| one.bytes);
    let frees = bytes.map_or_else(String::new, |bytes| format!("Frees {}. ", size(bytes)));
    match item.kind {
        _ if item.id == ENGINE => {
            "Models that run on this computer stop. Their files stay.".to_owned()
        }
        Kind::Model => format!("{frees}Getting it back is a new download."),
        Kind::Skill if item.own => {
            "Its copy in this project is deleted. The folder it came from stays.".to_owned()
        }
        Kind::Skill => "Its files in this project are deleted.".to_owned(),
        _ if shelf.is_answered(&item.id, variant) => "Its key is deleted with it.".to_owned(),
        _ => "The agent can no longer use it in this project.".to_owned(),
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
        Sheet::Remove(item, variant) => {
            let found = shelf.find(item).filter(|item| item.kind == Kind::Model);
            let which = found.filter(|item| item.variants.len() > 1);
            let which = which.and_then(|item| item.variant(variant));
            Asked {
                title: format!("Remove {}?", called(item)).into(),
                about: which.map(|variant| variant.name.clone().into()),
                yes: "Remove",
                no: "Cancel",
            }
        }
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
