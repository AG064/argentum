// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The small parts every screen is made of.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyView, App, Div, ElementId, FontWeight, Hsla, IntoElement,
    PathBuilder, Pixels, Render, Role, SharedString, Stateful, Window, canvas, div, point,
    prelude::*, px, relative,
};

use crate::{
    icons::{icon_alone, icon_at},
    theme::{arrive, theme},
};

/// A button that is only an icon. Its name is always there: for screen readers and,
/// after a moment, beside the pointer.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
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
        .tooltip(tip(label))
        .child(icon_alone(name, px(16.), theme.text_2))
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
        .aria_label(label.clone())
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
        .child(div().min_w_0().truncate().child(label))
        .children(detail.map(|detail| div().flex_none().text_color(theme.text_3).child(detail)))
        .when(opens, |chip| {
            chip.child(icon_at("chevron-down", px(13.), theme.text_3))
        })
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let theme = theme(cx);
    let label = label.into();
    let (hover, pressed, focus) = (theme.hover, theme.pressed, theme.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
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
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(pressed))
        .focus_visible(move |style| style.border_color(focus))
        .child(label)
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut gpui::Context<Self>) -> impl IntoElement {
        let theme = theme(cx);
        div()
            .px(px(9.))
            .py(px(5.))
            .rounded(theme.round(7.))
            .bg(theme.overlay)
            .border_1()
            .border_color(theme.line_strong)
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

/// A panel that floats over the window.
pub fn floating(id: impl Into<ElementId>, body: Div, cx: &App) -> impl IntoElement {
    let theme = theme(cx);
    body.occlude()
        .rounded(theme.round(12.))
        .bg(theme.overlay)
        .border_1()
        .border_color(theme.line_strong)
        .shadow(theme.floating())
        .with_animation(id, arrive(), |panel, time| {
            panel.opacity(time).mt(px(6. * (1. - time)))
        })
}
