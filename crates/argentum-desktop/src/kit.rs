// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The small parts every screen is made of.

use std::{cell::RefCell, collections::HashMap, rc::Rc, time::Duration};

use argentum_view::takes::Takes;
use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, AnyView, App, Bounds, Div, ElementId, FocusHandle,
    FontWeight, Hsla, IntoElement, PathBuilder, Pixels, Render, Role, SharedString, Stateful,
    Window, anchored, canvas, deferred, div, point, prelude::*, px, relative,
};

use crate::{
    frame::{Bar, corner, room},
    icons::{icon, icon_alone, icon_at},
    theme::{Paper, Theme, arrive, theme, trust},
};

/// A button that is only an icon. Its name is always there: for screen readers and,
/// after a moment, beside the pointer.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    icon_button_that(id, name, label.clone(), tip(label), cx)
}

/// The same, where more than its name stands beside the pointer.
pub fn icon_button_that(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    says: impl Fn(&mut Window, &mut App) -> AnyView + 'static,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(label)
        .tab_index(0)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(theme.space(30.))
        .rounded(theme.round(8.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .tooltip(says)
        .child(icon_alone(name, px(16.), theme.text_2))
}

/// How round the place is where a chat flows into the page.
pub const FLOW: f32 = 10.;

/// The small curve between the page and what flows into it, in the color of the page. It
/// is hollow toward one side: up or down, and left or right.
pub fn flow(up: bool, left: bool, look: &Theme) -> Div {
    let round = look.round(FLOW);
    // The inner edge of a thick border is such a curve. The rest of it is cut off.
    let near = -round;
    let far = -round * 2.;
    div().absolute().size(round).overflow_hidden().child(
        div()
            .absolute()
            .top(if up { far } else { near })
            .left(if left { far } else { near })
            .size(round * 4.)
            .rounded(round * 2.)
            .border(round)
            .border_color(look.sheet()),
    )
}

/// A quiet button inside a bar: an icon, a word, and an arrow when it opens a list.
pub fn chip(
    id: impl Into<ElementId>,
    name: Option<&'static str>,
    label: impl Into<SharedString>,
    detail: Option<&'static str>,
    opens: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(label.clone())
        .tab_index(0)
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(theme.space(30.))
        .px(px(8.))
        .rounded(theme.round(8.))
        .text_size(theme.size(13.))
        .text_color(theme.text_2)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .children(name.map(|name| icon_at(name, px(15.), theme.text_3)))
        .when(!label.is_empty(), |chip| {
            chip.child(div().min_w_0().truncate().child(label))
        })
        .children(detail.map(|detail| div().flex_none().text_color(theme.text_3).child(detail)))
        .when(opens, |chip| {
            chip.child(icon_at("chevron-down", px(13.), theme.text_3))
        })
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let label = label.into();
    button_for(id, label.clone(), label, cx)
}

/// A button among others with the same word, so its name says what it is for.
pub fn button_for(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    name: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(name)
        .tab_index(0)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(theme.space(30.))
        .px(px(12.))
        .rounded(theme.round(8.))
        .border_1()
        .border_color(theme.line)
        .text_size(theme.size(13.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .focus_visible(move |style| style.border_color(focus))
        .child(label)
}

/// The one thing a page is for.
pub fn main_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let focus = theme.accent_ink;
    div()
        .id(id)
        .role(Role::Button)
        .named(label.clone())
        .tab_index(0)
        .flex_none()
        .h(theme.space(34.))
        .px(px(18.))
        .flex()
        .items_center()
        .rounded(theme.round(9.))
        .bg(theme.text)
        .text_color(theme.canvas)
        .text_size(theme.size(13.5))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(|style| style.opacity(0.88))
        .focus_visible(move |style| style.border_2().border_color(focus))
        .child(label)
}

/// Where the buttons of the window stand. They work while a dialog is open.
const WINDOW_BUTTONS: f32 = 146.;
const HEADER: f32 = 48.;

/// A dialog in the middle of the window, over a shade that takes every click.
pub fn over_window(card: impl IntoElement, shade: Hsla, window: &Window) -> AnyElement {
    let whole = room(window);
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
                .moves_window()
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
    deferred(anchored().position(corner(window)).child(over))
        .with_priority(3)
        .into_any_element()
}

/// The next control inside a dialog. Tab does not leave it while it is open.
pub fn step_inside(
    on: bool,
    inside: &FocusHandle,
    or: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    for _ in 0..500 {
        if on {
            window.focus_next(cx);
        } else {
            window.focus_prev(cx);
        }
        if inside.contains_focused(window, cx) {
            return;
        }
    }
    window.focus(or, cx);
}

/// A button that is only a word.
pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let label = label.into();
    quiet_for(id, label.clone(), label, cx)
}

/// One of several with the same label. The name says which it is.
pub fn quiet_for(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    name: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, text, focus) = (theme.hover, theme.text, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(name)
        .tab_index(0)
        .flex_none()
        .h(theme.space(28.))
        .px(px(9.))
        .flex()
        .items_center()
        .rounded(theme.round(7.))
        .text_size(theme.size(12.5))
        .text_color(theme.text_2)
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(text))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .child(label)
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = theme(cx);
        div()
            .px(px(9.))
            .py(px(5.))
            .stands_on(theme.float(), theme.round(7.))
            .border_1()
            .border_color(theme.rim())
            .shadow(theme.floating())
            .font_family(theme.ui.clone())
            .text_size(theme.size(12.))
            .text_color(theme.text)
            .child(self.0.clone())
    }
}

pub fn tip(label: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label = label.into();
    move |_, cx| cx.new(|_| Tip(label.clone())).into()
}

/// The mark of a run that works: the logotype's red, breathing slowly. Nothing else
/// in the window moves by itself.
pub fn live_dot(id: impl Into<ElementId>, cx: &App) -> impl IntoElement {
    let accent = theme(cx).accent;
    div()
        .flex_none()
        .relative()
        .top(px(1.))
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div().size(px(8.)).rounded_full().bg(accent).with_animation(
                id,
                Animation::new(Duration::from_millis(1800))
                    .repeat_synced()
                    .with_max_fps(24.),
                move |dot, time| {
                    let glow = 0.5 - (time * std::f32::consts::TAU).cos() / 2.;
                    dot.opacity(0.55 + 0.45 * glow)
                },
            ),
        )
}

pub fn dot(color: Hsla) -> Div {
    div()
        .flex_none()
        .relative()
        .top(px(1.))
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(px(7.)).rounded_full().bg(color))
}

/// How full something is, as a ring. Track and arc share one circle.
pub fn ring(part: f32, size: Pixels, cx: &App) -> impl IntoElement {
    let theme = theme(cx);
    let part = part.clamp(0., 1.);
    let (track, arc) = (
        theme.line_strong,
        match part {
            part if part >= 0.9 => theme.danger,
            part if part >= 0.7 => theme.warn,
            _ => theme.silver,
        },
    );
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let width = px(2.5);
            let radius = (bounds.size.width - width) / 2.;
            let center = bounds.center();
            let on = |turn: f32| {
                let angle = turn * std::f32::consts::TAU;
                point(
                    center.x + radius * angle.sin(),
                    center.y - radius * angle.cos(),
                )
            };
            let mut draw = |to: f32, color: Hsla| {
                let mut path = PathBuilder::stroke(width);
                path.move_to(on(0.));
                // Short lines keep the arc on the same circle as the track.
                let steps = (72. * to).ceil().max(1.) as usize;
                for step in 1..=steps {
                    path.line_to(on(to * step as f32 / steps as f32));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            };
            draw(1., track);
            if part > 0. {
                draw(part, arc);
            }
        },
    )
    .flex_none()
    .size(size)
}

pub fn bar(part: f32, color: Hsla, track: Hsla) -> Div {
    div().h(px(3.)).w_full().rounded_full().bg(track).child(
        div()
            .h_full()
            .rounded_full()
            .bg(color)
            .w(relative(part.clamp(0., 1.))),
    )
}

/// Numbers side by side, each with its name over it and what it counts under it.
pub fn counted(all: Vec<(&'static str, String, &'static str)>, size: f32, look: &Theme) -> Div {
    div()
        .flex()
        .gap(px(16.))
        .children(
            all.into_iter()
                .enumerate()
                .map(|(ix, (name, value, about))| {
                    div()
                        .id(name)
                        .role(Role::Label)
                        .aria_value(format!("{name}: {value} {about}").trim_end().to_owned())
                        .flex_1()
                        .min_w_0()
                        .when(ix > 0, |one| {
                            one.pl(px(16.)).border_l_1().border_color(look.line)
                        })
                        .child(
                            div()
                                .text_size(look.size(12.5))
                                .text_color(look.text_2)
                                .child(name),
                        )
                        .child(
                            div()
                                .font_family(look.display.clone())
                                .font_weight(FontWeight(400.))
                                .text_size(look.size(size))
                                .line_height(relative(1.35))
                                .whitespace_nowrap()
                                .child(value),
                        )
                        .when(!about.is_empty(), |one| {
                            one.child(
                                div()
                                    .text_size(look.size(12.))
                                    .text_color(look.text_3)
                                    .child(about),
                            )
                        })
                }),
        )
}

/// "+73 −8", in the colours of a diff.
pub fn counts(added: u32, removed: u32, cx: &App) -> Div {
    let theme = theme(cx);
    div()
        .flex_none()
        .flex()
        .gap(px(6.))
        .relative()
        .top(px(1.))
        .font_family(theme.mono.clone())
        .font_weight(theme.mono_weight)
        .text_size(theme.size(12.))
        .when(added > 0, |row| {
            row.child(div().text_color(theme.add).child(format!("+{added}")))
        })
        .when(removed > 0, |row| {
            row.child(
                div()
                    .text_color(theme.remove)
                    .child(format!("\u{2212}{removed}")),
            )
        })
}

/// Elements that stand on a panel of their own.
pub trait OnPane: ParentElement + Styled {
    /// Has to come before the children, and the element has a border of one pixel.
    fn stands_on(self, paper: Paper, round: Pixels) -> Self {
        self.rounded(round).child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| paper.draw(bounds, round, window),
            )
            .absolute()
            .inset(px(-1.)),
        )
    }
}

impl<T: ParentElement + Styled> OnPane for T {}

/// A panel that floats over the window.
pub fn floating(id: impl Into<ElementId>, body: impl IntoElement, cx: &App) -> impl IntoElement {
    let theme = theme(cx);
    div()
        .occlude()
        .stands_on(theme.float(), theme.round(12.))
        .child(body)
        .border_1()
        .border_color(theme.rim())
        .shadow(theme.floating())
        .with_animation(id, arrive(), |panel, time| {
            panel.opacity(time).mt(px(6. * (1. - time)))
        })
}

/// How wide a list of models is. It grows with the text as far as the window goes.
pub fn models_width(look: &Theme, window: Pixels) -> Pixels {
    look.size(392.).min(window - px(16.))
}

/// One line of a small menu.
pub fn menu_line(
    id: impl Into<ElementId>,
    name: &'static str,
    label: &'static str,
    cx: &App,
) -> Stateful<Div> {
    let look = theme(cx);
    let (hover, focus) = (look.hover, look.accent_ink);
    div()
        .id(id)
        .role(Role::MenuItem)
        .named(label)
        .tab_index(0)
        .h(look.space(33.))
        .px(px(9.))
        .flex()
        .items_center()
        .gap(px(10.))
        .rounded(look.round(8.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .child(if name.is_empty() {
            div().size(px(16.)).into_any_element()
        } else {
            icon(name, look.text_2).into_any_element()
        })
        .child(label)
}

/// How a row of choices is drawn.
pub struct Segments {
    back: Hsla,
    text: Hsla,
    quiet: Hsla,
    track: Hsla,
    size: Pixels,
    height: Pixels,
    round: Pixels,
}

impl Segments {
    pub fn of(theme: &Theme) -> Self {
        Self {
            back: theme.pressed,
            text: theme.text,
            quiet: theme.text_2,
            track: theme.hover,
            size: theme.size(12.5),
            height: theme.space(27.),
            round: theme.round(8.),
        }
    }

    /// In the fixed colours of a permission question.
    pub fn asking() -> Self {
        let trust = trust::colors();
        Self {
            back: trust.other_hover,
            text: trust.text,
            quiet: trust.text_2,
            track: trust.code,
            size: px(12.5),
            height: px(27.),
            round: px(8.),
        }
    }
}

/// One choice out of a few, side by side.
pub fn segments(
    id: &'static str,
    labels: &[&'static str],
    chosen: usize,
    look: &Segments,
    choose: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> Div {
    let choose = Rc::new(choose);
    let inside = (look.round - px(2.)).max(px(0.));
    div()
        .flex()
        .flex_none()
        .gap(px(2.))
        .p(px(2.))
        .rounded(look.round)
        .bg(look.track)
        .children(labels.iter().enumerate().map(|(ix, label)| {
            let choose = choose.clone();
            let text = look.text;
            div()
                .id((id, ix))
                .role(Role::RadioButton)
                .named(*label)
                .aria_toggled((ix == chosen).into())
                .tab_index(0)
                .flex_1()
                .h(look.height)
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .rounded(inside)
                .text_size(look.size)
                .cursor_pointer()
                .text_color(if ix == chosen { text } else { look.quiet })
                .when(ix == chosen, |part| part.bg(look.back))
                .hover(move |style| style.text_color(text))
                .focus_visible(move |style| style.border_1().border_color(text))
                .child(*label)
                .on_click(move |_, window, cx| choose(&ix, window, cx))
        }))
}

/// On or off. A switch that is on is silver: red is kept for what runs or was removed.
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on: bool,
    moved: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let focus = theme.accent_ink;
    let (track, thumb) = if on {
        (theme.silver, theme.canvas)
    } else {
        (theme.line_strong, theme.text_2)
    };
    let (from, to) = if on { (3., 17.) } else { (17., 3.) };
    let thumb = div()
        .size(px(14.))
        .rounded(theme.round(7.).min(px(7.)))
        .bg(thumb);
    div()
        .id(id)
        .role(Role::Switch)
        .named(label)
        .aria_toggled(on.into())
        .tab_index(0)
        .flex_none()
        .w(px(34.))
        .h(px(20.))
        .flex()
        .items_center()
        .rounded(theme.round(10.).min(px(10.)))
        .bg(track)
        .cursor_pointer()
        .hover(|style| style.opacity(0.88))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .child(if moved {
            thumb
                .with_animation(
                    ("thumb", usize::from(on)),
                    Animation::new(Duration::from_millis(140)).with_easing(gpui::ease_out_quint()),
                    move |thumb, time| thumb.ml(px(from + (to - from) * time)),
                )
                .into_any_element()
        } else {
            thumb.ml(px(to)).into_any_element()
        })
}

/// A control's name, for a screen reader and for the tests, which press it by name.
pub trait Named: Sized {
    fn named(self, name: impl Into<SharedString>) -> Self;
}

impl Named for Stateful<Div> {
    #[cfg(not(test))]
    fn named(self, name: impl Into<SharedString>) -> Self {
        self.aria_label(name)
    }

    #[cfg(test)]
    fn named(self, name: impl Into<SharedString>) -> Self {
        let name = name.into();
        let spot = name.clone();
        self.aria_label(name).child(
            canvas(
                move |bounds, _, _| SPOTS.with_borrow_mut(|spots| spots.push((spot, bounds))),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    }
}

#[cfg(test)]
thread_local! {
    /// Every named control of the last picture and where it stands.
    pub static SPOTS: RefCell<Vec<(SharedString, Bounds<Pixels>)>> =
        const { RefCell::new(Vec::new()) };
}

/// Where controls stand that are dragged.
pub type Places = Rc<RefCell<HashMap<&'static str, Bounds<Pixels>>>>;

/// Remembers where its parent stands.
pub fn remember(id: &'static str, places: &Places) -> impl IntoElement {
    let places = places.clone();
    canvas(
        move |bounds, _, _| {
            places.borrow_mut().insert(id, bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

const THUMB: f32 = 16.;

/// The part of a track that lies left of a place, from 0 to 1.
pub fn part_at(x: Pixels, track: Bounds<Pixels>) -> f32 {
    let width = track.size.width - px(THUMB);
    ((x - track.left() - px(THUMB / 2.)) / width).clamp(0., 1.)
}

/// A track with a thumb. The caller handles pressing, dragging and keys.
pub fn slider(
    id: &'static str,
    label: &'static str,
    part: f32,
    usual: Option<f32>,
    places: &Places,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let focus = theme.accent_ink;
    let part = part.clamp(0., 1.);
    let line = |color: Hsla| div().h(px(4.)).rounded(px(2.)).bg(color);
    div()
        .id(id)
        .role(Role::Slider)
        .named(label)
        .tab_index(0)
        .relative()
        .flex_none()
        .w(px(188.))
        .h(px(24.))
        .rounded(theme.round(7.))
        .cursor_pointer()
        .focus_visible(move |style| style.border_1().border_color(focus))
        .child(remember(id, places))
        .child(
            div()
                .absolute()
                .inset_0()
                .px(px(THUMB / 2.))
                .flex()
                .items_center()
                .child(
                    line(theme.line_strong)
                        .w_full()
                        .child(line(theme.silver).w(relative(part))),
                ),
        )
        .children(
            usual
                .filter(|usual| (usual - part).abs() > 0.02)
                .map(|usual| {
                    // Where it stands by default.
                    div()
                        .absolute()
                        .top(px(7.))
                        .left(px(THUMB / 2. - 1.))
                        .right(px(THUMB / 2. + 1.))
                        .child(
                            div()
                                .absolute()
                                .left(relative(usual))
                                .w(px(2.))
                                .h(px(10.))
                                .rounded(px(1.))
                                .bg(theme.text_3),
                        )
                }),
        )
        .child(
            div()
                .absolute()
                .top(px(4.))
                .left_0()
                .right(px(THUMB))
                .child(
                    div()
                        .absolute()
                        .left(relative(part))
                        .size(px(THUMB))
                        .rounded_full()
                        .bg(if theme.light {
                            gpui::white()
                        } else {
                            theme.text
                        })
                        .border_1()
                        .border_color(theme.line_strong)
                        .shadow(theme.resting()),
                ),
        )
}

/// A button that shows a value and opens a list.
pub fn select(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    open: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let (hover, focus) = (theme.pressed, theme.accent_ink);
    let value = value.into();
    div()
        .id(id)
        .role(Role::ComboBox)
        .named(label)
        .aria_value(value.clone())
        .aria_expanded(open)
        .tab_index(0)
        .min_w_0()
        .max_w(px(280.))
        .h(theme.space(31.))
        .pl(px(11.))
        .pr(px(8.))
        .flex()
        .items_center()
        .gap(px(7.))
        .rounded(theme.round(8.))
        .bg(theme.hover)
        .text_size(theme.size(13.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .focus_visible(move |style| style.border_1().border_color(focus))
        .child(div().min_w_0().truncate().child(value))
        .child(icon_at("chevron-down", px(13.), theme.text_3))
}

/// Opens under its button, or above it where there is no room.
pub fn below(panel: impl IntoElement) -> impl IntoElement {
    deferred(
        div().absolute().top(relative(1.)).right_0().child(
            anchored()
                .anchor(Anchor::TopRight)
                .offset(point(px(0.), px(6.)))
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        ),
    )
    .with_priority(2)
}

/// The frame of a text field.
pub fn input(theme: &Theme) -> Div {
    div()
        .h(theme.space(32.))
        .px(px(11.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(theme.round(8.))
        .bg(if theme.light {
            theme.overlay
        } else {
            theme.code_bg
        })
        .border_1()
        .border_color(theme.line_strong)
        .text_size(theme.size(13.))
        // A whole, even number of pixels keeps the text in the middle.
        .line_height(px((f32::from(theme.size(13.)) * 0.75).round() * 2.))
        .cursor_text()
}

/// Rows that belong together, on one raised surface.
pub fn panel(rows: Vec<AnyElement>, cx: &App) -> Div {
    let theme = theme(cx);
    let line = theme.line;
    div()
        .w_full()
        .rounded(theme.round(12.))
        .bg(theme.metal(theme.surface))
        .border_1()
        .border_color(theme.line)
        .shadow(theme.resting())
        .flex()
        .flex_col()
        .children(rows.into_iter().enumerate().map(move |(ix, row)| {
            div()
                .w_full()
                .when(ix > 0, |row| row.border_t_1().border_color(line))
                .child(row)
        }))
}

/// A whole row of a panel that can be pressed.
pub fn pressable(label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    let id = SharedString::from(format!("row {label}"));
    div()
        .id(id.clone())
        .group(id.clone())
        .relative()
        .role(Role::Button)
        .named(label)
        .tab_index(0)
        .w_full()
        .min_h(theme.space(50.))
        .px(px(16.))
        .py(theme.space(9.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(theme.round(11.))
        .text_size(theme.size(13.5))
        .line_height(relative(1.4))
        .cursor_pointer()
        .focus_visible(move |style| style.border_1().border_color(focus))
        // Stands inside the panel, so its corners never meet the panel's.
        .child(
            div()
                .absolute()
                .inset(px(4.))
                .rounded(theme.round(8.))
                .group_hover(id.clone(), move |style| style.bg(hover))
                .id("over")
                .group_active(id, move |style| style.bg(pressed)),
        )
}

/// A titled part of a page.
pub fn section(
    title: impl Into<SharedString>,
    right: Option<AnyElement>,
    body: impl IntoElement,
    cx: &App,
) -> AnyElement {
    let theme = theme(cx);
    let title = title.into();
    div()
        .pt(theme.space(if title.is_empty() { 20. } else { 26. }))
        .when(!title.is_empty(), |section| {
            section.child(
                div()
                    .pb(theme.space(8.))
                    .px(px(2.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(theme.size(12.5))
                    .text_color(theme.text_2)
                    .child(
                        div()
                            .id(title.clone())
                            .role(Role::Heading)
                            .named(title.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .children(right),
            )
        })
        .child(body)
        .into_any_element()
}

/// A label on the left and a control on the right. In a small window the control goes
/// under its label.
pub fn row(label: AnyElement, control: impl IntoElement, cx: &App) -> Div {
    let theme = theme(cx);
    div()
        .w_full()
        .min_h(theme.space(50.))
        .px(px(16.))
        .py(theme.space(9.))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x(px(16.))
        .gap_y(px(6.))
        .child(div().flex_1().min_w(px(150.)).child(label))
        .child(div().flex_none().max_w_full().flex().child(control))
}

/// What a model takes in, as small icons with the words behind them. In a list all rows
/// keep the same number of places, so that the icons stand under each other.
pub fn takes(id: impl Into<ElementId>, takes: Takes, places: usize, cx: &App) -> AnyElement {
    let theme = theme(cx);
    let color = theme.text_3;
    let places = places as f32;
    let words = SharedString::from(takes.words);
    div()
        .id(id)
        .role(Role::Label)
        .named(words.clone())
        .tooltip(tip(words))
        .flex_none()
        .min_w(px((places * 18. - 5.).max(0.)))
        .flex()
        .items_center()
        .gap(px(5.))
        .children(
            takes
                .icons
                .into_iter()
                .map(|one| icon_at(one, px(13.), color)),
        )
        .when(takes.unsure, |row| {
            row.child(
                div()
                    .w(px(13.))
                    .text_size(theme.size(11.5))
                    .text_color(color)
                    .child("?"),
            )
        })
        .into_any_element()
}

/// The second line of a model: what it takes in and a few words.
pub fn describes(id: impl Into<ElementId>, one: Takes, words: SharedString, cx: &App) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(takes(id, one, 0, cx))
        .child(div().min_w_0().truncate().child(words))
}

/// A name, and under it only what costs money, sends data out or is a value itself.
pub fn name(label: impl Into<SharedString>, note: Option<SharedString>, cx: &App) -> AnyElement {
    let theme = theme(cx);
    div()
        .min_w_0()
        .text_size(theme.size(13.5))
        .line_height(relative(1.4))
        .child(label.into())
        .children(note.map(|note| {
            div()
                .text_size(theme.size(12.))
                .line_height(relative(1.45))
                .text_color(theme.text_3)
                .child(note)
        }))
        .into_any_element()
}
