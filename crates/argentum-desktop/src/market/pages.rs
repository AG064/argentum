// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The pages: what there is, what is here, and one item.

use argentum_view::say::{self, inside, listed};
use argentum_view::{
    domain::{
        DEFAULT_UI_PRESET, UiPreferences,
        added::{AddedProblem, AddedTool},
    },
    jobs::Step,
    market::{Area, By, CHECKED, ENGINE, Entry, Fits, Item, Kind, Shelf, Text, Variant, size},
};
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, FontWeight, IntoElement, Role, SharedString,
    Stateful, Window, div, prelude::*, px, relative,
};

use super::{Market, MarketEvent, Sheet, Tab, settings_of};
use crate::{
    icons::{icon, icon_alone, icon_at, known},
    kit::{
        Named, OnPane, bar, button, button_for, icon_button, input, live_dot, main_button, name,
        panel, pressable, quiet, row, section, switch,
    },
    settings::small_window,
    shell::narrow,
    theme::{Theme, theme},
};

/// Items, and for some why they are suggested.
type Listed = Vec<(Item, Option<Text>)>;

/// An icon, or the two letters of what has none, on a small plate.
pub(super) fn plate(mark: &str, side: f32, cx: &App) -> Div {
    let look = theme(cx);
    let plate = div()
        .flex_none()
        .size(px(side))
        .flex()
        .items_center()
        .justify_center()
        .rounded(look.round(side * 0.26))
        .bg(look.metal(look.raised))
        .border_1()
        .border_color(look.line)
        .shadow(vec![look.edge()]);
    match known(mark) {
        Some(mark) => plate.child(icon_alone(mark, px(side * 0.46), look.text_2)),
        None => plate
            .font_family(look.display.clone())
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(side * 0.4))
            .line_height(relative(1.))
            .text_color(look.silver)
            .child(SharedString::from(mark.to_owned())),
    }
}

fn colors_of(item: &Item) -> Theme {
    let preset = item.preset.unwrap_or(DEFAULT_UI_PRESET).to_owned();
    Theme::new(&UiPreferences {
        preset,
        ..UiPreferences::default()
    })
}

/// The window in the colours of a theme.
fn preview(item: &Item, cx: &App) -> Div {
    let look = theme(cx);
    let round = look.round(9.);
    div()
        .rounded(round)
        .border_1()
        .border_color(look.line_strong)
        .child(small_window(&colors_of(item), round, px(108.)))
}

/// A part of the window in the colours of a theme, large enough to read.
fn try_on(item: &Item, small: bool, cx: &App) -> Div {
    let look = theme(cx);
    let theirs = colors_of(item);
    let round = look.round(12.);
    let entry = |mark: &'static str, label: &'static str, chosen: bool| {
        div()
            .h(px(30.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(9.))
            .rounded(px(7.))
            .when(chosen, |entry| entry.bg(theirs.pressed))
            .text_color(if chosen { theirs.text } else { theirs.text_2 })
            .child(icon_at(mark, px(14.), theirs.text_2))
            .child(label)
    };
    let side = div()
        .flex_none()
        .w(px(164.))
        .p(px(9.))
        .flex()
        .flex_col()
        .gap(px(2.))
        .border_color(theirs.line)
        .map(|side| match theirs.apart() {
            true => side
                .m(px(7.))
                .stands_on(theirs.pane(), theirs.round(10.))
                .border_1()
                .shadow(theirs.standing()),
            false => side.border_r_1().rounded_l(round).bg(theirs.sidebar),
        })
        .child(entry("square-pen", tr!("New chat"), false))
        .child(entry("boxes", tr!("Marketplace"), false))
        .child(
            div()
                .pt(px(12.))
                .pb(px(4.))
                .px(px(9.))
                .text_size(px(11.5))
                .text_color(theirs.text_3)
                .child(tr!("Today")),
        )
        .child(entry("message-circle", tr!("Slow import"), true))
        .child(entry("message-circle", tr!("Release notes"), false));
    let talk = div()
        .flex_1()
        .min_w_0()
        .p(px(18.))
        .flex()
        .flex_col()
        .gap(px(13.))
        .child(
            div().flex().justify_end().child(
                div()
                    .px(px(13.))
                    .py(px(8.))
                    .rounded(px(12.))
                    .bg(theirs.raised)
                    .child(tr!("Why is the import slow?")),
            ),
        )
        .child(tr!("Every file was read twice. Now it is read once."))
        .child(
            div()
                .px(px(12.))
                .py(px(9.))
                .flex()
                .gap(px(12.))
                .rounded(px(9.))
                .bg(theirs.surface)
                .border_1()
                .border_color(theirs.line)
                .font_family(theirs.mono.clone())
                .text_size(px(12.))
                .child(div().flex_1().child("src/import.rs"))
                .child(counts_in(&theirs)),
        )
        .child(div().flex_1())
        .child(
            div()
                .h(px(42.))
                .pl(px(14.))
                .pr(px(7.))
                .flex()
                .items_center()
                .stands_on(theirs.writing(), px(12.))
                .border_1()
                .border_color(theirs.rim())
                .shadow(theirs.resting())
                .text_color(theirs.text_3)
                .child(div().flex_1().child(tr!("Message Argentum")))
                .child(
                    div()
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(theirs.accent)
                        .child(icon_alone("send", px(15.), theirs.accent_text)),
                ),
        );
    div()
        .h(px(296.))
        .flex()
        .rounded(round)
        .border_1()
        .border_color(look.line_strong)
        .relative()
        .overflow_hidden()
        .bg(theirs.canvas)
        .children(theirs.backdrop(0.4))
        .text_color(theirs.text)
        .text_size(px(13.))
        .line_height(relative(1.45))
        .when(!small, |window| window.child(side))
        .child(talk)
}

fn counts_in(theirs: &Theme) -> Div {
    div()
        .flex()
        .gap(px(8.))
        .child(div().text_color(theirs.add).child("+18"))
        .child(div().text_color(theirs.remove).child("\u{2212}31"))
}

fn quietly(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let look = theme(cx);
    div()
        .flex_none()
        .text_size(look.size(12.5))
        .text_color(look.text_3)
        .child(text.into())
        .into_any_element()
}

/// What is being done with an item now.
struct Progress {
    /// Nothing where nobody knows how much is left.
    part: Option<f32>,
    step: &'static str,
    text: SharedString,
    can_stop: bool,
}

fn how_much(shelf: &Shelf, item: &Item) -> Option<Progress> {
    let loading = shelf.loading(&item.id)?;
    let part = loading.part();
    let step = loading.step.label();
    Some(Progress {
        part,
        step,
        text: match part {
            Some(_) => tr!(
                "{done} of {total}",
                done = size(loading.done),
                total = size(loading.total)
            )
            .into(),
            None => step.into(),
        },
        can_stop: loading.step != Step::Removing,
    })
}

/// Why an item that is here does not work, in a word or two.
fn trouble(shelf: &Shelf, item: &Item) -> Option<SharedString> {
    if let Some(problem) = shelf.problem(&item.id) {
        let need = shelf.chosen(item).need.as_ref();
        return Some(match problem {
            AddedProblem::NoKey => {
                let need = need.map_or_else(|| inside(said!("Key")), |need| inside(&need.name));
                tr!("Needs a {name}", name = need).into()
            }
            AddedProblem::Changed => tr!("Changed").into(),
            AddedProblem::Missing => tr!("Missing").into(),
            AddedProblem::ReadOnly => tr!("Not in this mode").into(),
        });
    }
    shelf.failed(&item.id).map(|_| tr!("Failed").into())
}

/// The first words of a text that somebody else wrote.
fn brief(text: &str) -> String {
    const MOST: usize = 150;
    let line = text.lines().map(str::trim).find(|line| !line.is_empty());
    let line = line.unwrap_or_default();
    let Some((end, _)) = line.char_indices().nth(MOST) else {
        return line.to_owned();
    };
    let whole = line[..end]
        .rsplit_once(' ')
        .map_or(&line[..end], |(most, _)| most);
    format!("{}\u{2026}", whole.trim_end_matches([',', '.', ':', ';']))
}

/// What a switch that is on or off does when it is pressed.
fn turn(name: &str, on: bool) -> String {
    if on {
        tr!("Turn {name} off", name)
    } else {
        tr!("Turn {name} on", name)
    }
}

/// The one thing a button does with an item.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
    Use,
    Get,
    Chat,
    Start,
    Switch,
    TurnOn,
}

impl Act {
    fn label(self) -> &'static str {
        match self {
            Self::Use => tr!("Use"),
            Self::Get => tr!("Get"),
            Self::Chat => tr!(in "start", "Chat"),
            Self::Start => tr!("Start"),
            Self::Switch => tr!("Switch"),
            Self::TurnOn => tr!("Turn on"),
        }
    }

    /// The same with what it is done to, for a button in a list.
    fn of(self, name: &str) -> String {
        match self {
            Self::Use => tr!("Use {name}", name),
            Self::Get => tr!("Get {name}", name),
            Self::TurnOn => tr!("Turn on {name}", name),
            _ => format!("{}: {name}", self.label()),
        }
    }
}

impl Market {
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let small = narrow(window);
        let item = self.item.clone();
        let item = item.and_then(|id| self.shelf.read(cx).find(&id).cloned());
        // An item that is gone leaves its page.
        if self.item.is_some() && item.is_none() {
            self.item = None;
        }
        let width = if item.is_some() { 760. } else { 900. };
        let title = item
            .as_ref()
            .map_or(SharedString::from(tr!("Marketplace")), |item| {
                item.title().into()
            });
        let body = match &item {
            Some(item) => self.item_page(item, small, cx),
            None => self.lists(small, window, cx),
        };
        div()
            .id("market-page")
            .role(Role::TabPanel)
            .named(title)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .max_w(px(width))
                    .mx_auto()
                    .px(px(24.))
                    .pt(look.space(14.))
                    .pb(px(72.))
                    .flex()
                    .flex_col()
                    .children(body),
            )
            .into_any_element()
    }

    // The lists

    fn lists(&self, small: bool, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut page = vec![self.head(small, cx)];
        let text = self.find.read(cx).text().trim().to_owned();
        page.push(self.narrowing(small, cx));
        page.extend(match (self.tab, text.is_empty()) {
            (Tab::Discover, true) => self.discover(small, cx),
            (Tab::Discover, false) => self.finds(&text, small, cx),
            (Tab::Installed, _) => self.installed(&text, small, window, cx),
        });
        page
    }

    fn head(&self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let updates = self.shelf.read(cx).updates().len();
        let tab = |id: &'static str, label: &'static str, tab: Tab, count: usize| {
            let chosen = self.tab == tab;
            let (text, focus) = (look.text, look.accent_ink);
            let named = match count {
                0 => SharedString::from(label),
                many => count!(many, "{label}, {n} update", "{label}, {n} updates", label).into(),
            };
            div()
                .id(id)
                .role(Role::Tab)
                .named(named)
                .aria_selected(chosen)
                .tab_index(0)
                .h(look.space(29.))
                .px(px(12.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(look.round(7.))
                .text_size(look.size(13.))
                .text_color(if chosen { look.text } else { look.text_2 })
                .when(chosen, |tab| tab.bg(look.pressed))
                .cursor_pointer()
                .hover(move |style| style.text_color(text))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(label)
                .when(count > 0, |tab| {
                    tab.child(
                        div()
                            .min_w(px(18.))
                            .h(px(18.))
                            .px(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(9.))
                            .bg(look.silver)
                            .text_color(look.canvas)
                            .text_size(px(11.))
                            .line_height(relative(1.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(count.to_string()),
                    )
                })
        };
        let tabs = div()
            .id("tabs")
            .role(Role::TabList)
            .named(tr!("Marketplace"))
            .flex_none()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(look.round(9.))
            .bg(look.hover)
            .child(
                tab("discover", tr!("Discover"), Tab::Discover, 0)
                    .on_click(cx.listener(|this, _, _, cx| this.show_tab(Tab::Discover, cx))),
            )
            .child(
                tab("installed", tr!("Installed"), Tab::Installed, updates)
                    .on_click(cx.listener(|this, _, _, cx| this.show_tab(Tab::Installed, cx))),
            );
        let title = div()
            .id("title")
            .role(Role::Heading)
            .named(tr!("Marketplace"))
            .flex_1()
            .font_family(look.display.clone())
            .font_weight(FontWeight(350.))
            .text_size(look.size(28.))
            .line_height(relative(1.3))
            .child(tr!("Marketplace"));
        let find = input(&look)
            .child(icon_at("search", px(15.), look.text_3))
            .child(div().flex_1().min_w_0().child(self.find.clone()))
            .when(!self.find.read(cx).text().is_empty(), |row| {
                row.child(
                    icon_button("clear", "x", tr!("Clear"), cx)
                        .size(px(22.))
                        .mr(px(-5.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear(window, cx);
                            window
                                .focus(&gpui::Focusable::focus_handle(this.find.read(cx), cx), cx);
                            cx.notify();
                        })),
                )
            });
        let head = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(12.))
            .child(title);
        if small {
            let row = div().w_full().flex().items_center().gap(px(6.));
            head.child(tabs)
                .child(row.child(find.flex_1()).child(self.adder(true, cx)))
        } else {
            head.child(find.w(px(240.)).h(look.space(33.))).child(tabs)
        }
        .into_any_element()
    }

    /// The kinds, and a way to add something that is not listed.
    fn narrowing(&self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let one = |ix: usize, label: &'static str, kind: Option<Kind>, cx: &mut Context<Self>| {
            let chosen = self.kind == kind;
            let (hover, focus) = (look.hover, look.accent_ink);
            div()
                .id(("kind", ix))
                .role(Role::RadioButton)
                .named(label)
                .aria_toggled(chosen.into())
                .tab_index(0)
                .h(look.space(29.))
                .px(px(12.))
                .flex()
                .items_center()
                .rounded(look.round(15.))
                .border_1()
                .border_color(if chosen {
                    gpui::transparent_black()
                } else {
                    look.line
                })
                .text_size(look.size(12.5))
                .text_color(if chosen { look.canvas } else { look.text_2 })
                .when(chosen, |chip| {
                    chip.bg(look.silver).font_weight(FontWeight::MEDIUM)
                })
                .when(!chosen, |chip| chip.hover(move |style| style.bg(hover)))
                .cursor_pointer()
                .focus_visible(move |style| style.border_color(focus))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.show_kind(kind, cx)))
        };
        let kinds: Vec<Stateful<Div>> = std::iter::once((None, tr!("All")))
            .chain(Kind::ALL.map(|kind| (Some(kind), kind.label())))
            .enumerate()
            .map(|(ix, (kind, label))| one(ix, label, kind, cx))
            .collect();
        div()
            .pt(look.space(16.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .children(kinds)
            // Beside the search where the window is narrow.
            .when(!small, |row| {
                row.child(div().flex_1()).child(self.adder(false, cx))
            })
            .into_any_element()
    }

    fn adder(&self, small: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        if small {
            icon_button("add-own", "plus", tr!("Add your own"), cx)
        } else {
            quiet("add-own", tr!("Add your own"), cx)
        }
        .on_click(cx.listener(|this, _, window, cx| {
            let skill = this.kind == Some(Kind::Skill);
            this.open_sheet(Sheet::Add { skill }, window, cx);
        }))
    }

    fn discover(&self, small: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shelf = self.shelf.read(cx);
        let mut sections: Vec<(SharedString, Kind, Listed)> = Vec::new();
        let mut shown: Vec<Text> = Vec::new();
        if self.kind.is_none() {
            let suited: Listed = shelf
                .suggested()
                .into_iter()
                .map(|item| (item.clone(), item.suits.clone().map(|(_, why)| why)))
                .collect();
            shown.extend(suited.iter().map(|(item, _)| item.id.clone()));
            if !suited.is_empty() {
                sections.push((tr!("For this project").into(), Kind::Server, suited));
            }
        }
        for kind in Kind::ALL {
            if self.kind.is_some_and(|chosen| chosen != kind) {
                continue;
            }
            let items: Listed = shelf
                .items()
                .iter()
                .filter(|item| item.kind == kind && !item.found && !item.own)
                .filter(|item| !shown.contains(&item.id))
                .map(|item| (item.clone(), None))
                .collect();
            if !items.is_empty() {
                // With one kind chosen, its name is already on the page.
                let title = if self.kind.is_some() {
                    ""
                } else {
                    kind.label()
                };
                sections.push((title.into(), kind, items));
            }
        }
        sections
            .into_iter()
            .map(|(title, kind, items)| {
                let body = self.shape(kind, &items, small, cx);
                section(title, None, body, cx)
            })
            .collect()
    }

    /// Items of one kind, in the form that suits it.
    fn shape(
        &self,
        kind: Kind,
        items: &[(Item, Option<Text>)],
        small: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match kind {
            Kind::Theme => {
                let tiles: Vec<AnyElement> = items
                    .iter()
                    .map(|(item, _)| self.theme_tile(item, cx))
                    .collect();
                div()
                    .grid()
                    .grid_cols(if small { 2 } else { 4 })
                    .gap(px(14.))
                    .pt(px(2.))
                    .children(tiles)
                    .into_any_element()
            }
            Kind::Model => {
                let rows = items
                    .iter()
                    .map(|(item, _)| self.model_row(item, small, cx))
                    .collect();
                panel(rows, cx).into_any_element()
            }
            _ => {
                let rows: Vec<AnyElement> = items
                    .iter()
                    .map(|(item, why)| self.entry(item, why.clone(), cx))
                    .collect();
                div()
                    .grid()
                    .grid_cols(if small { 1 } else { 2 })
                    .gap_x(px(14.))
                    .gap_y(px(2.))
                    // The plates stand under the title, not the hover around them.
                    .mx(px(-10.))
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    fn entry(&self, item: &Item, why: Option<Text>, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let (hover, pressed, focus) = (look.hover, look.pressed, look.accent_ink);
        let id = item.id.clone();
        div()
            .id(SharedString::from(format!("item {}", item.id)))
            .role(Role::Button)
            .named(item.title())
            .aria_description(listed(&item.line))
            .tab_index(0)
            .min_w_0()
            .h(look.space(60.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(look.round(11.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(plate(&item.mark, 38., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.4))
                    .child(
                        div()
                            .truncate()
                            .text_size(look.size(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child(SharedString::from(item.title())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(look.size(12.5))
                            .text_color(look.text_2)
                            .child(SharedString::from(listed(
                                why.as_ref().unwrap_or(&item.line),
                            ))),
                    ),
            )
            .child(self.short(item, cx))
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_item(id.clone(), window, cx)),
            )
            .into_any_element()
    }

    fn model_row(&self, item: &Item, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let best = self.shelf.read(cx).chosen(item).clone();
        let fits = best.fits.filter(|_| !small);
        let id = item.id.clone();
        pressable(item.title(), cx)
            .pl(px(12.))
            .child(plate(&item.mark, 34., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(SharedString::from(item.title())))
                    .child(
                        div()
                            .truncate()
                            .text_size(look.size(12.5))
                            .text_color(look.text_2)
                            .child(SharedString::from(listed(&item.line))),
                    ),
            )
            .children(fits.map(|fits| quietly(fits.label(), cx)))
            .children(best.bytes.map(|bytes| {
                div()
                    .flex_none()
                    .w(px(58.))
                    .text_right()
                    .text_size(look.size(12.5))
                    .text_color(look.text_2)
                    .child(size(bytes))
            }))
            .child(
                div()
                    .flex_none()
                    .w(px(94.))
                    .flex()
                    .justify_end()
                    .child(self.short(item, cx)),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_item(id.clone(), window, cx)),
            )
            .into_any_element()
    }

    fn theme_tile(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let focus = look.accent_ink;
        let id = item.id.clone();
        div()
            .id(SharedString::from(format!("item {}", item.id)))
            .role(Role::Button)
            .named(item.title())
            .tab_index(0)
            .min_w_0()
            .cursor_pointer()
            .rounded(look.round(9.))
            .hover(|style| style.opacity(0.92))
            .focus_visible(move |style| style.bg(focus.opacity(0.25)))
            .child(preview(item, cx))
            .child(
                div()
                    .pt(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(look.size(13.))
                            .child(SharedString::from(item.title())),
                    )
                    .child(self.short(item, cx)),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_item(id.clone(), window, cx)),
            )
            .into_any_element()
    }

    /// How an item stands, or the one thing to do with it, in a list.
    fn short(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let shelf = self.shelf.read(cx);
        if let Some(progress) = how_much(shelf, item) {
            return self.progress(item, progress, false, cx);
        }
        let have = shelf.have(&item.id);
        let best = shelf.chosen(item).clone();
        let act = match item.kind {
            Kind::Theme if self.worn == item.name.as_ref() => return quietly(tr!("In use"), cx),
            Kind::Theme => Act::Use,
            Kind::Model if have.is_some() => {
                let runs = best.file().is_some_and(|file| shelf.is_running(file));
                return quietly(
                    if runs {
                        tr!("Running")
                    } else {
                        tr!("Installed")
                    },
                    cx,
                );
            }
            // Its sizes are read when it is opened.
            Kind::Model if item.unread().is_some() => {
                let mark = icon_at("chevron-right", px(14.), theme(cx).text_3);
                return mark.into_any_element();
            }
            Kind::Model if best.fits == Some(Fits::TooLarge) => {
                return quietly(tr!("Too large"), cx);
            }
            _ if item.id == ENGINE && have.is_some() => return quietly(tr!("Installed"), cx),
            _ => match have {
                Some(have) if have.on => return quietly(tr!("On"), cx),
                Some(_) if !item.comes_along() => return quietly(tr!("Off"), cx),
                _ if best.bytes.is_some() => Act::Get,
                _ => Act::TurnOn,
            },
        };
        let (item, called) = (item.clone(), act.of(&item.title()));
        button_for(
            SharedString::from(format!("do {}", item.id)),
            act.label(),
            called,
            cx,
        )
        .h(theme(cx).space(28.))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            match act {
                Act::Use => this.wear(&item, cx),
                Act::Get => this.get(&item.id, &best.id, cx),
                _ => this.turn_on(&item.id, &best.id, window, cx),
            }
        }))
        .into_any_element()
    }

    fn progress(
        &self,
        item: &Item,
        Progress {
            part,
            step,
            text,
            can_stop,
        }: Progress,
        long: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let id = item.id.clone();
        let works = div()
            .id(SharedString::from(format!("part {id}")))
            .role(Role::ProgressIndicator)
            .named(tr!("{step} {name}", step, name = item.title()))
            .aria_value(text.clone());
        let works = match part {
            Some(part) => works.w(px(if long { 130. } else { 52. })).child(bar(
                part,
                look.silver,
                look.line_strong,
            )),
            None => works.child(live_dot(SharedString::from(format!("live {id}")), cx)),
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(if long { 12. } else { 4. }))
            .when(long || part.is_none(), |row| {
                row.child(
                    div()
                        .text_size(look.size(12.5))
                        .text_color(look.text_2)
                        .child(text),
                )
            })
            .child(works)
            .when(can_stop, |row| {
                row.child(
                    icon_button(
                        SharedString::from(format!("cancel {id}")),
                        "x",
                        tr!("Cancel {name}", name = item.title()),
                        cx,
                    )
                    .size(look.space(26.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.cancel(&id, cx);
                    })),
                )
            })
            .into_any_element()
    }

    fn finds(&self, text: &str, small: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let shelf = self.shelf.read(cx);
        let found: Vec<Item> = shelf.search(text, self.kind).into_iter().cloned().collect();
        let mut sections = Vec::new();
        for kind in Kind::ALL {
            let items: Listed = found
                .iter()
                .filter(|item| item.kind == kind)
                .map(|item| (item.clone(), None))
                .collect();
            if !items.is_empty() {
                let body = self.shape(kind, &items, small, cx);
                sections.push(section(kind.label(), None, body, cx));
            }
        }
        if found.is_empty() && self.shelf.read(cx).hub().is_none() {
            sections.push(self.nothing(tr!("Nothing found"), cx));
        }
        // Without what runs models there is nothing to look for.
        let runs = self.shelf.read(cx).find(ENGINE).is_some();
        if runs && self.kind.is_none_or(|kind| kind == Kind::Model) {
            sections.push(self.hub(text, small, cx));
        }
        sections
    }

    /// Something that did not work, with what helps.
    fn notice(
        &self,
        text: impl Into<SharedString>,
        action: Option<AnyElement>,
        cx: &App,
    ) -> AnyElement {
        let look = theme(cx);
        let text = text.into();
        panel(
            vec![
                div()
                    .id("notice")
                    .role(Role::Status)
                    .named(text.clone())
                    .min_h(look.space(50.))
                    .px(px(16.))
                    .py(look.space(9.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .text_size(look.size(13.5))
                    .line_height(relative(1.45))
                    .child(icon("triangle-alert", look.warn))
                    .child(div().flex_1().min_w_0().child(text))
                    .children(action)
                    .into_any_element(),
            ],
            cx,
        )
        .into_any_element()
    }

    fn nothing(&self, text: &'static str, cx: &App) -> AnyElement {
        let look = theme(cx);
        div()
            .id("nothing")
            .role(Role::Status)
            .named(text)
            .pt(look.space(34.))
            .pb(look.space(8.))
            .text_center()
            .text_size(look.size(13.5))
            .text_color(look.text_3)
            .child(text)
            .into_any_element()
    }

    /// Models of Hugging Face. Nothing goes there before this row is pressed.
    fn hub(&self, text: &str, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let hub = self.shelf.read(cx).hub().cloned();
        let Some(hub) = hub else {
            let ask = pressable(tr!("Search Hugging Face"), cx)
                .child(icon("search", look.text_2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(tr!("Search Hugging Face for \u{201c}{text}\u{201d}", text)),
                )
                .child(icon_at("chevron-right", px(14.), look.text_3))
                .on_click(cx.listener(|this, _, _, cx| this.ask_hub(cx)));
            return section("", None, panel(vec![ask.into_any_element()], cx), cx);
        };
        let body = match &hub.found {
            None => self.nothing(tr!("Searching"), cx),
            Some(Ok(found)) if found.is_empty() => self.nothing(tr!("Nothing found"), cx),
            Some(Err(why)) => {
                let again = button("hub-again", tr!("Try again"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.ask_hub(cx)));
                self.notice(why.clone(), Some(again.into_any_element()), cx)
            }
            Some(Ok(found)) => {
                let shelf = self.shelf.read(cx);
                let items: Listed = found
                    .iter()
                    .filter_map(|id| Some((shelf.find(id)?.clone(), None)))
                    .collect();
                self.shape(Kind::Model, &items, small, cx)
            }
        };
        section(tr!("On Hugging Face"), None, body, cx)
    }

    // What is here

    fn installed(
        &self,
        text: &str,
        small: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let shelf = self.shelf.read(cx);
        let wanted = text.to_lowercase();
        let is_wanted = |item: &Item| {
            self.kind.is_none_or(|kind| kind == item.kind)
                && (wanted.is_empty() || item.title().to_lowercase().contains(&wanted))
        };
        let updates: Vec<Item> = shelf
            .updates()
            .into_iter()
            .filter(|item| is_wanted(item))
            .cloned()
            .collect();
        // Every theme is here, so there is nothing to say about it.
        let groups: Vec<(Kind, Vec<Item>)> = Kind::ALL
            .into_iter()
            .filter(|kind| *kind != Kind::Theme)
            .map(|kind| {
                let items = shelf.here(kind).into_iter().filter(|item| {
                    // A part of Argentum that is off is only in the list of all.
                    !item.comes_along() || shelf.is_on(&item.id) || self.kept.contains(&item.id)
                });
                (
                    kind,
                    items.filter(|item| is_wanted(item)).cloned().collect(),
                )
            })
            .filter(|(_, items): &(Kind, Vec<Item>)| !items.is_empty())
            .collect();
        let used: u64 = shelf
            .here(Kind::Model)
            .into_iter()
            .filter(|item| shelf.have(&item.id).is_some())
            .filter_map(|item| shelf.chosen(item).bytes)
            .sum();
        let mut sections = Vec::new();
        if !updates.is_empty() {
            let plain = self.plain_updates(cx);
            let all = (plain.len() > 1).then(|| {
                quiet("update-all", tr!("Update all"), cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        for id in this.plain_updates(cx) {
                            this.update(&id, window, cx);
                        }
                    }))
                    .into_any_element()
            });
            let rows = updates
                .iter()
                .map(|item| self.update_row(item, cx))
                .collect();
            sections.push(section(tr!("Updates"), all, panel(rows, cx), cx));
        }
        for (kind, items) in groups {
            let right = (kind == Kind::Model && used > 0).then(|| quietly(size(used), cx));
            let rows = items
                .iter()
                .map(|item| self.here_row(item, small, cx))
                .collect();
            sections.push(section(kind.label(), right, panel(rows, cx), cx));
        }
        if sections.is_empty() {
            sections.push(self.nothing(
                if wanted.is_empty() {
                    tr!("Nothing here yet")
                } else {
                    tr!("Nothing found")
                },
                cx,
            ));
        }
        sections
    }

    fn update_row(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let have = shelf.have(&item.id);
        let old = have.map(|have| have.version.clone()).unwrap_or_default();
        let new = have.and_then(|have| have.update.clone());
        let new = new.map(|new| new.version).unwrap_or_default();
        let plain = shelf.is_plain_update(&item.id);
        let control = if let Some(progress) = how_much(shelf, item) {
            self.progress(item, progress, false, cx)
        } else {
            let (label, named) = if plain {
                (tr!("Update"), tr!("Update {name}", name = item.title()))
            } else {
                (tr!("Review"), tr!("Review {name}", name = item.title()))
            };
            let id = item.id.clone();
            button_for(SharedString::from(format!("update {id}")), label, named, cx)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.update(&id, window, cx);
                }))
                .into_any_element()
        };
        let id = item.id.clone();
        pressable(tr!("{name}, update", name = item.title()), cx)
            .pl(px(12.))
            .child(plate(&item.mark, 34., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(SharedString::from(item.title())))
                    .child(quietly(tr!("{old} to {new}", old, new), cx)),
            )
            .when(!plain, |row| {
                row.child(
                    div()
                        .flex_none()
                        .text_size(look.size(12.5))
                        .text_color(look.warn)
                        .child(tr!("New access")),
                )
            })
            .child(control)
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_item(id.clone(), window, cx)),
            )
            .into_any_element()
    }

    fn here_row(&self, item: &Item, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let variant = shelf.chosen(item).clone();
        let detail = match item.kind {
            Kind::Model => listed(&variant.name),
            _ if item.variants.len() > 1 => listed(&variant.name),
            _ => listed(&item.line),
        };
        let trouble = trouble(shelf, item).filter(|_| !small).map(|why| {
            div()
                .flex_none()
                .text_size(look.size(12.5))
                .text_color(look.warn)
                .child(why)
        });
        let id = item.id.clone();
        pressable(item.title(), cx)
            .pl(px(12.))
            .child(plate(&item.mark, 34., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(SharedString::from(item.title())))
                    .when(!detail.is_empty(), |text| {
                        text.child(
                            div()
                                .truncate()
                                .text_size(look.size(12.5))
                                .text_color(look.text_2)
                                .child(SharedString::from(detail)),
                        )
                    }),
            )
            .children(trouble)
            .children(
                variant
                    .bytes
                    .filter(|_| item.kind == Kind::Model)
                    .map(|bytes| quietly(size(bytes), cx)),
            )
            .children(self.stands(item, cx))
            .on_click(
                cx.listener(move |this, _, window, cx| this.show_item(id.clone(), window, cx)),
            )
            .into_any_element()
    }

    /// The control of something that is here.
    fn stands(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Some(progress) = how_much(self.shelf.read(cx), item) {
            return Some(self.progress(item, progress, false, cx));
        }
        item.has_switch().then(|| self.turns(item, cx))
    }

    fn turns(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let shelf = self.shelf.read(cx);
        let on = shelf.is_on(&item.id);
        let variant = shelf.chosen(item).id.clone();
        let id = item.id.clone();
        let moved = self.moved.as_ref() == Some(&id);
        switch(
            SharedString::from(format!("switch {id}")),
            turn(&item.title(), on),
            on,
            moved,
            cx,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if on {
                this.turn_off(&id, cx);
            } else {
                this.turn_on(&id, &variant, window, cx);
            }
        }))
        .into_any_element()
    }

    // One item

    fn item_page(&self, item: &Item, small: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let variant = self
            .looked
            .as_ref()
            .and_then(|id| item.variant(id))
            .unwrap_or_else(|| shelf.chosen(item))
            .clone();
        let text = look.text;
        let from = match self.tab {
            Tab::Discover => tr!("Marketplace"),
            Tab::Installed => tr!("Installed"),
        };
        let mut page = vec![
            div()
                .flex()
                .child(
                    div()
                        .id("to-list")
                        .role(Role::Button)
                        .named(tr!("Back to {from}", from))
                        .tab_index(0)
                        .ml(px(-4.))
                        .mb(look.space(14.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .rounded(look.round(6.))
                        .text_size(look.size(13.))
                        .text_color(look.text_3)
                        .cursor_pointer()
                        .hover(move |style| style.text_color(text))
                        .child(icon_at("chevron-left", px(14.), look.text_3))
                        .child(from)
                        .on_click(cx.listener(|this, _, window, cx| this.leave_item(window, cx))),
                )
                .into_any_element(),
            self.item_head(item, &variant, small, cx),
        ];
        page.extend(self.stuck(item, cx));
        if !item.about.is_empty() {
            page.push(
                div()
                    .pt(look.space(18.))
                    .max_w(px(620.))
                    .text_size(look.size(14.))
                    .line_height(relative(1.6))
                    .text_color(look.text_2)
                    .child(SharedString::from(listed(&item.about)))
                    .into_any_element(),
            );
        }
        if item.kind == Kind::Theme {
            page.push(
                div()
                    .pt(look.space(22.))
                    .child(try_on(item, small, cx))
                    .into_any_element(),
            );
        }
        if item.variants.len() > 1 {
            let rows = item
                .variants
                .iter()
                .enumerate()
                .map(|(ix, one)| self.variant_row(item, one, one.id == variant.id, ix, small, cx))
                .collect();
            let title = SharedString::from(listed(&item.choice));
            page.push(section(title, None, panel(rows, cx), cx));
        }
        page.extend(self.saved(item, &variant, cx));
        page.extend(self.tools(item, cx));
        page.extend(self.languages(item, cx));
        if !variant.access.is_empty() {
            page.push(section(
                tr!("Can reach"),
                None,
                panel(self.reaches(&variant.access, cx), cx),
                cx,
            ));
        }
        let place = settings_of(&item.id).filter(|_| self.shelf.read(cx).is_on(&item.id));
        if let Some(place) = place {
            let open = pressable(tr!("Settings"), cx)
                .child(div().flex_1().child(tr!("Settings")))
                .child(icon_at("chevron-right", px(14.), look.text_3))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(MarketEvent::Settings(place))));
            page.push(section(
                "",
                None,
                panel(vec![open.into_any_element()], cx),
                cx,
            ));
        }
        page.push(section(
            tr!("Details"),
            None,
            panel(self.details(item, &variant, cx), cx),
            cx,
        ));
        let shelf = self.shelf.read(cx);
        // Of a model, the size that is looked at.
        let there = item.kind != Kind::Model || shelf.is_ready(&item.id, &variant.id);
        let waits = shelf.loading(&item.id).is_some();
        if there && !waits && shelf.can_remove(&item.id) {
            let (gone, which) = (item.clone(), variant.clone());
            let danger = look.danger;
            let remove = pressable(tr!("Remove {name}", name = item.title()), cx)
                .text_color(danger)
                .child(icon("trash", danger))
                .child(tr!("Remove"))
                .on_click(
                    cx.listener(move |this, _, window, cx| this.remove(&gone, &which, window, cx)),
                );
            page.push(section(
                "",
                None,
                panel(vec![remove.into_any_element()], cx),
                cx,
            ));
        }
        page
    }

    fn item_head(
        &self,
        item: &Item,
        variant: &Variant,
        small: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(16.))
            .gap_y(px(14.))
            .when(item.kind != Kind::Theme, |head| {
                head.child(plate(&item.mark, 56., cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_w(px(if small { 200. } else { 260. }))
                    .child(
                        div()
                            .id("title")
                            .role(Role::Heading)
                            .named(item.title())
                            .truncate()
                            .font_family(look.display.clone())
                            .font_weight(FontWeight(350.))
                            .text_size(look.size(26.))
                            .line_height(relative(1.25))
                            .child(SharedString::from(item.title())),
                    )
                    .child(
                        div()
                            .pt(px(2.))
                            .text_size(look.size(13.))
                            .text_color(look.text_3)
                            .child(if item.own {
                                format!("{}, {}", item.kind.one(), inside(&item.publisher))
                            } else {
                                tr!(
                                    "{kind} by {publisher}",
                                    kind = item.kind.one(),
                                    publisher = listed(&item.publisher)
                                )
                            }),
                    ),
            )
            .child(self.main_action(item, variant, cx))
            .into_any_element()
    }

    /// The one thing the page is for.
    fn main_action(&self, item: &Item, variant: &Variant, cx: &mut Context<Self>) -> AnyElement {
        let shelf = self.shelf.read(cx);
        if let Some(progress) = how_much(shelf, item) {
            return self.progress(item, progress, true, cx);
        }
        let have = shelf.have(&item.id);
        let ready = shelf.is_ready(&item.id, &variant.id);
        let is_it = have.is_some_and(|have| have.variant == variant.id);
        let on = have.is_some_and(|have| have.on);
        if have.is_some_and(|have| have.update.is_some()) && is_it {
            let plain = shelf.is_plain_update(&item.id);
            let id = item.id.clone();
            let label = if plain {
                tr!("Update")
            } else {
                tr!("Review update")
            };
            return div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    main_button("main", label, cx).on_click(
                        cx.listener(move |this, _, window, cx| this.update(&id, window, cx)),
                    ),
                )
                .when(item.has_switch(), |row| row.child(self.turns(item, cx)))
                .into_any_element();
        }
        let act = match item.kind {
            Kind::Theme if self.worn == item.name.as_ref() => return quietly(tr!("In use"), cx),
            Kind::Theme => Act::Use,
            Kind::Model if ready && variant.file().is_some_and(|file| shelf.is_running(file)) => {
                Act::Chat
            }
            Kind::Model if ready => Act::Start,
            Kind::Model if item.unread().is_some() => return div().into_any_element(),
            Kind::Model if variant.fits == Some(Fits::TooLarge) => {
                return quietly(Fits::TooLarge.label(), cx);
            }
            Kind::Model => Act::Get,
            _ if item.id == ENGINE && have.is_some() => return quietly(tr!("Installed"), cx),
            _ if is_it && (on || !item.comes_along()) => return self.turns(item, cx),
            _ if variant.bytes.is_some() && !ready => Act::Get,
            _ if on => Act::Switch,
            _ => Act::TurnOn,
        };
        let (item, variant) = (item.clone(), variant.clone());
        main_button("main", act.label(), cx)
            .on_click(cx.listener(move |this, _, window, cx| match act {
                Act::Use => this.wear(&item, cx),
                Act::Chat | Act::Start => this.use_model(&variant, window, cx),
                Act::Get => this.get(&item.id, &variant.id, cx),
                _ => this.turn_on(&item.id, &variant.id, window, cx),
            }))
            .into_any_element()
    }

    fn variant_row(
        &self,
        item: &Item,
        variant: &Variant,
        chosen: bool,
        ix: usize,
        small: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let state = match shelf.have(&item.id) {
            Some(have) if have.variant == variant.id && have.on => tr!("In use"),
            Some(have) if have.variant == variant.id => tr!("Installed"),
            Some(_) if variant.bytes.is_some() && shelf.is_ready(&item.id, &variant.id) => {
                tr!("Installed")
            }
            _ => "",
        };
        let mut notes: Vec<SharedString> = Vec::new();
        notes.extend(variant.cost.as_ref().map(|cost| listed(cost).into()));
        if item.kind == Kind::Model && !item.found && item.best().id == variant.id {
            notes.push(tr!("Recommended").into());
        }
        if item.kind != Kind::Model {
            notes.extend(variant.bytes.map(|bytes| size(bytes).into()));
        }
        let fits = variant.fits.filter(|_| !small);
        let id = variant.id.clone();
        let note = (!notes.is_empty()).then(|| SharedString::from(notes.join(". ")));
        pressable(listed(&variant.name), cx)
            .id(("variant", ix))
            .role(Role::RadioButton)
            .aria_toggled(chosen.into())
            .child(
                div()
                    .flex_none()
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(if chosen { look.silver } else { look.text_3 })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(chosen, |ring| {
                        ring.child(div().size(px(8.)).rounded_full().bg(look.silver))
                    }),
            )
            .child(div().flex_1().child(name(listed(&variant.name), note, cx)))
            .when(!state.is_empty(), |row| row.child(quietly(state, cx)))
            .children(fits.map(|fits| {
                div()
                    .flex_none()
                    .text_size(look.size(12.5))
                    .text_color(if fits == Fits::TooLarge {
                        look.warn
                    } else {
                        look.text_3
                    })
                    .child(fits.label())
            }))
            .children(
                variant
                    .bytes
                    .filter(|_| variant.fits.is_some())
                    .map(|bytes| {
                        div()
                            .flex_none()
                            .w(px(58.))
                            .text_right()
                            .text_size(look.size(12.5))
                            .text_color(look.text_2)
                            .child(size(bytes))
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.looked = Some(id.clone());
                cx.notify();
            }))
            .into_any_element()
    }

    /// The key or address that was typed for a variant.
    fn saved(&self, item: &Item, variant: &Variant, cx: &mut Context<Self>) -> Option<AnyElement> {
        // An address that is no secret stands in the settings.
        let need = variant.need.clone().filter(|need| need.secret)?;
        if !self.shelf.read(cx).is_answered(&item.id, &variant.id) {
            return None;
        }
        let (id, which, called) = (item.id.clone(), variant.id.clone(), listed(&need.name));
        let forget = tr!("Remove the {name}", name = inside(&need.name));
        let (gone, gone_which) = (id.clone(), which.clone());
        let control = div()
            .flex()
            .gap(px(6.))
            .child(button("replace", tr!("Replace"), cx).on_click(cx.listener(
                move |this, _, window, cx| {
                    let sheet = Sheet::Key(id.clone(), which.clone(), need.clone());
                    this.open_sheet(sheet, window, cx);
                },
            )))
            .child(
                icon_button("forget", "trash", forget, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        let _ =
                            this.act(cx, |shelf| shelf.forget_key(&gone, &gone_which, By::Owner));
                        this.moved = Some(gone.clone());
                    },
                )),
            );
        let saved = row(
            name(called.clone(), Some(tr!("Saved").into()), cx),
            control,
            cx,
        );
        Some(section(
            "",
            None,
            panel(vec![saved.into_any_element()], cx),
            cx,
        ))
    }

    /// Why an item does not work, or why the last thing done with it did not.
    fn stuck(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        if shelf.loading(&item.id).is_some() {
            return None;
        }
        let id = item.id.clone();
        let variant = shelf.chosen(item).clone();
        let act = |label: &'static str, cx: &mut Context<Self>, sheet: Option<Sheet>| {
            let id = id.clone();
            let variant = variant.id.clone();
            button("notice-act", label, cx)
                .on_click(cx.listener(move |this, _, window, cx| match sheet.clone() {
                    Some(sheet) => this.open_sheet(sheet, window, cx),
                    None => this.get(&id, &variant, cx),
                }))
                .into_any_element()
        };
        let review = shelf.review(&item.id, &variant.id).map(Sheet::TurnOn);
        let (text, action) = if let Some(why) = shelf.failed(&item.id) {
            // The button of the page does it again. Only reading has none.
            let read = item.unread().is_some();
            let why = why.to_owned();
            let again = read.then(|| {
                let id = id.clone();
                button("notice-act", tr!("Try again"), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let orders = this.change(cx, |shelf| shelf.look_at(&id));
                        this.send(orders, cx);
                    }))
                    .into_any_element()
            });
            (why, again)
        } else if let Some(problem) = shelf.problem(&item.id) {
            match problem {
                AddedProblem::NoKey => {
                    let need = variant.need.clone()?;
                    let text = tr!("The {name} is missing", name = inside(&need.name));
                    let sheet = Sheet::Key(id.clone(), variant.id.clone(), need);
                    (text, Some(act(tr!("Add it"), cx, Some(sheet))))
                }
                AddedProblem::Changed if item.kind == Kind::Skill => (
                    tr!("Its text changed since you turned it on").to_owned(),
                    review.map(|sheet| act(tr!("Review"), cx, Some(sheet))),
                ),
                AddedProblem::Changed => (
                    tr!("Its program changed since you turned it on").to_owned(),
                    review.map(|sheet| act(tr!("Review"), cx, Some(sheet))),
                ),
                AddedProblem::Missing if item.kind == Kind::Skill => {
                    let again = variant.bytes.is_some();
                    let again = again.then(|| act(tr!("Get it again"), cx, None));
                    (tr!("Its files are no longer there").to_owned(), again)
                }
                AddedProblem::Missing => (tr!("Its program is no longer there").to_owned(), None),
                AddedProblem::ReadOnly => (
                    tr!("It does not run while Argentum may only read").to_owned(),
                    None,
                ),
            }
        } else if item.unread().is_some() {
            let reads = div()
                .id("reads")
                .role(Role::Status)
                .named(tr!("Looking at its files"))
                .pt(look.space(22.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(live_dot("reading", cx))
                .child(tr!("Looking at its files"));
            return Some(reads.into_any_element());
        } else {
            return None;
        };
        let notice = div().pt(look.space(20.));
        Some(
            notice
                .child(self.notice(text, action, cx))
                .into_any_element(),
        )
    }

    /// What a server offers. The agent sees the tools that are on.
    fn tools(&self, item: &Item, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tools = self.shelf.read(cx).have(&item.id)?.tools.clone();
        if tools.is_empty() {
            return None;
        }
        let on = tools.iter().filter(|tool| tool.on).count();
        let some =
            (on < tools.len()).then(|| quietly(tr!("{on} of {all}", on, all = tools.len()), cx));
        let rows = tools
            .into_iter()
            .map(|tool| self.tool_row(&item.id, tool, cx))
            .collect();
        Some(section(tr!("Tools"), some, panel(rows, cx), cx))
    }

    /// The languages that the agent can check, and where to get what is missing.
    fn languages(&self, item: &Item, cx: &App) -> Option<AnyElement> {
        let look = theme(cx).clone();
        let servers = self.shelf.read(cx).code_servers(&item.id);
        if servers.is_empty() {
            return None;
        }
        let rows = servers.iter().map(|one| {
            let (server, home) = (SharedString::from(one.server.clone()), one.home.clone());
            let state = if one.found {
                div()
                    .id(SharedString::from(format!("language {}", one.language)))
                    .role(Role::Label)
                    .aria_value(server.clone())
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .child(server)
            } else {
                let id = SharedString::from(format!("get {server}"));
                button(id, tr!("Get {server}", server), cx)
                    .child(icon_at("external-link", px(13.), look.text_3))
                    .on_click(move |_, _, cx| cx.open_url(&home))
            };
            row(name(one.language.clone(), None, cx), state, cx).into_any_element()
        });
        let rows = rows.collect();
        Some(section(tr!("Languages"), None, panel(rows, cx), cx))
    }

    fn tool_row(&self, item: &Text, tool: AddedTool, cx: &mut Context<Self>) -> AnyElement {
        let note = brief(&tool.description);
        let note = (!note.is_empty()).then(|| note.into());
        let (item, called, on) = (item.clone(), tool.name, tool.on);
        let control = switch(
            SharedString::from(format!("tool {called}")),
            turn(&called, on),
            on,
            self.moved.as_deref() == Some(&*called),
            cx,
        );
        let label = name(called.clone(), note, cx);
        let control = control.on_click(cx.listener(move |this, _, _, cx| {
            this.set_tool(&item, &called, !on, cx);
        }));
        row(label, control, cx).into_any_element()
    }

    /// The access in groups: what it is about on the left, what exactly on the right.
    fn reaches(&self, access: &[Entry], cx: &App) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut areas: Vec<Area> = access.iter().map(|entry| entry.area).collect();
        areas.sort();
        areas.dedup();
        areas
            .into_iter()
            .map(|area| {
                let entries = access.iter().filter(|entry| entry.area == area);
                let lines = entries.map(|entry| {
                    let what = SharedString::from(entry.shown());
                    div()
                        .id(SharedString::from(format!("{area:?} {what}")))
                        .role(Role::Label)
                        .aria_value(entry.in_words())
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        .child(div().flex_1().min_w_0().child(what))
                        .when(entry.asks, |line| {
                            line.child(
                                div()
                                    .flex_none()
                                    .text_size(look.size(12.5))
                                    // As high as the first line beside it.
                                    .line_height(look.size(13.5 * 1.45))
                                    .text_color(look.text_3)
                                    .child(tr!("Asks first")),
                            )
                        })
                });
                div()
                    .min_h(look.space(46.))
                    .px(px(16.))
                    .py(look.space(12.))
                    .flex()
                    .gap(px(16.))
                    .text_size(look.size(13.5))
                    .line_height(relative(1.45))
                    .child(
                        div()
                            .flex_none()
                            .w(px(112.))
                            .text_color(look.text_2)
                            .child(area.label()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(look.space(5.))
                            .children(lines),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn details(&self, item: &Item, variant: &Variant, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let fact = |label: &'static str, value: SharedString| {
            row(
                name(label, None, cx),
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
        };
        let mut facts = Vec::new();
        let shelf = self.shelf.read(cx);
        let version = shelf
            .have(&item.id)
            .filter(|have| have.variant == variant.id)
            .map_or_else(|| variant.version.clone(), |have| have.version.clone());
        if item.comes_along() {
            facts.push(fact(tr!("Version"), tr!("Part of Argentum").into()));
        } else if !version.is_empty() {
            facts.push(fact(tr!("Version"), version.into()));
        }
        if let Some(requires) = &variant.requires {
            facts.push(fact(tr!("Needs"), listed(requires).into()));
        }
        if let Some(bytes) = variant.bytes.filter(|_| item.kind != Kind::Model) {
            facts.push(fact(tr!("Download"), size(bytes).into()));
        }
        if !item.license.is_empty() && !item.comes_along() {
            facts.push(fact(tr!("License"), item.license.clone().into()));
        }
        if let Some(sum) = variant.sha256.clone() {
            let shown = format!("{}\u{2026}{}", &sum[..8], &sum[sum.len() - 8..]);
            facts.push(
                row(
                    name("SHA-256", None, cx),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .mr(px(-7.))
                        .child(
                            div()
                                .id("sum")
                                .role(Role::Label)
                                .aria_value(sum.clone())
                                .font_family(look.mono.clone())
                                .font_weight(look.mono_weight)
                                .text_size(look.size(12.5))
                                .text_color(look.text_2)
                                .child(shown),
                        )
                        .child(
                            icon_button("copy-sum", "copy", tr!("Copy SHA-256"), cx).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        sum.to_string(),
                                    ));
                                    this.say(tr!("Copied"), cx);
                                }),
                            ),
                        ),
                    cx,
                )
                .into_any_element(),
            );
        }
        if variant.cost.is_some() {
            facts.push(fact(tr!("Prices checked"), say::day(CHECKED).into()));
        }
        if let Some(source) = item.source.clone() {
            let shown = source.trim_start_matches("https://").to_owned();
            facts.push(
                pressable(tr!("Open {shown}", shown), cx)
                    .child(div().flex_none().child(tr!("Source")))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_size(look.size(13.))
                            .text_color(look.text_2)
                            .child(shown),
                    )
                    .child(icon_at("external-link", px(14.), look.text_3))
                    .on_click(move |_, _, cx| cx.open_url(&source))
                    .into_any_element(),
            );
        }
        if facts.is_empty() {
            facts.push(fact(tr!("Publisher"), listed(&item.publisher).into()));
        }
        facts
    }
}
