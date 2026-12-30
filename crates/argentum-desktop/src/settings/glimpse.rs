// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window in small, beside the questions of the first start. What is not chosen
//! yet is a bar, and each answer takes the place of one. It is a picture: nothing in it
//! can be pressed, and a screen reader does not meet it.

use argentum_view::access::{Access, Area, Mode};
use gpui::{
    AnimationExt, AnyElement, Div, FontWeight, Hsla, SharedString, div, prelude::*, px, relative,
};

use crate::{
    icons::{icon_at, logo},
    kit::{OnPane, ring},
    theme::{Theme, arrive, trust},
};

/// What the small window shows so far.
pub struct Glimpse {
    pub look: Theme,
    pub folder: Option<SharedString>,
    /// The mark of who made it, and its name.
    pub model: Option<(&'static str, SharedString)>,
    pub mode: Option<Mode>,
    /// The list of chats, and the ring that shows how full the context is.
    pub chats: bool,
    pub ring: bool,
}

/// Something that is not chosen yet.
fn blank(width: f32, look: &Theme) -> Div {
    div()
        .flex_none()
        .h(px(6.))
        .w(px(width))
        .rounded(px(3.))
        .bg(look.pressed)
}

/// Lets an answer appear when it is given.
fn shows(what: impl Into<SharedString>, part: Div) -> AnyElement {
    part.with_animation(what.into(), arrive(), |part, time| part.opacity(time))
        .into_any_element()
}

impl Glimpse {
    fn text(&self, size: f32, color: Hsla) -> Div {
        div().text_size(self.look.size(size)).text_color(color)
    }

    pub fn draw(self, cx: &gpui::App) -> impl IntoElement {
        let look = &self.look;
        div()
            .w_full()
            .h(px(468.))
            .flex()
            .overflow_hidden()
            .rounded(look.round(14.))
            .relative()
            .bg(if look.apart() {
                look.canvas
            } else {
                look.sidebar
            })
            .children(look.backdrop(0.5))
            .border_1()
            .border_color(look.line_strong)
            .shadow(look.floating())
            .line_height(relative(1.35))
            .child(self.side())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(!look.apart(), |page| {
                        page.mt(px(28.))
                            .rounded_tl(look.round(10.))
                            .rounded_br(look.round(14.))
                            .bg(look.sheet())
                    })
                    .p(px(18.))
                    .flex()
                    .flex_col()
                    .child(self.chat())
                    .child(self.message_box(cx)),
            )
    }

    fn side(&self) -> impl IntoElement {
        let look = &self.look;
        div()
            .flex_none()
            .w(relative(0.29))
            .px(px(10.))
            .py(px(14.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .border_color(look.line)
            .map(|side| match look.apart() {
                true => side
                    .m(px(7.))
                    .stands_on(look.pane(), look.round(10.))
                    .border_1()
                    .shadow(look.standing()),
                false => side,
            })
            .child(
                div()
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .child(logo(px(15.)))
                    .child(
                        self.text(12., look.text)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("Argentum")),
                    )
                    .child(icon_at("chevron-down", px(11.), look.text_3)),
            )
            .child(
                div()
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon_at("square-pen", px(13.), look.text_3))
                    .child(self.text(11.5, look.text_2).child(tr!("New chat"))),
            )
            .when(self.chats, |side| side.child(self.list()))
    }

    /// The chats under their folder. The open one flows into the page.
    fn list(&self) -> impl IntoElement {
        let look = &self.look;
        let folder = div()
            .pt(px(4.))
            .pb(px(5.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon_at("folder", px(13.), look.text_3))
            .child(match &self.folder {
                Some(name) => shows(
                    format!("folder {name}"),
                    self.text(11.5, look.text)
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.clone()),
                ),
                None => blank(62., look).into_any_element(),
            });
        let rows = [88., 66., 104., 74.].into_iter().enumerate();
        div().child(folder).children(rows.map(|(ix, width)| {
            div()
                .h(px(24.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded_l(look.round(7.))
                .when(ix == 0, |row| match look.apart() {
                    true => row.rounded_r(look.round(7.)).bg(look.pressed),
                    false => row.mr(px(-10.)).bg(look.sheet()),
                })
                .child(blank(width, look))
        }))
    }

    /// What it did by itself, as the chat shows it.
    fn did(&self, icon: &'static str, text: &'static str, added: Option<&'static str>) -> Div {
        let look = &self.look;
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icon_at(icon, px(13.), look.text_3))
            .child(self.text(12., look.text_2).child(text))
            .children(added.map(|added| self.text(11., look.add).child(added)))
    }

    fn asks(&self, question: &'static str) -> Div {
        let look = &self.look;
        let trust = trust::colors();
        let button = |label: &'static str, main: bool| {
            self.text(11., if main { trust.yes_text } else { trust.text })
                .px(px(10.))
                .py(px(5.))
                .rounded(px(6.))
                .bg(if main { trust.yes } else { trust.other })
                .font_weight(FontWeight::MEDIUM)
                .child(label)
        };
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .rounded(px(10.))
            .bg(trust.surface)
            .border_1()
            .border_color(trust.line)
            .shadow(look.resting())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(icon_at("shield-check", px(14.), trust.mark))
                    .child(
                        self.text(12., trust.text)
                            .font_weight(FontWeight::MEDIUM)
                            .child(question),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(button(tr!("Allow once"), true))
                    .child(button(tr!("Deny"), false)),
            )
    }

    fn chat(&self) -> impl IntoElement {
        let look = &self.look;
        let bubble = || {
            div()
                .px(px(12.))
                .py(px(8.))
                .rounded(look.round(11.))
                .bg(look.raised)
        };
        let said = |width| {
            div()
                .flex()
                .flex_none()
                .justify_end()
                .child(bubble().child(blank(width, look)))
        };
        // What was talked about before stands above, and leaves over the upper edge.
        let column = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .justify_end()
            .pb(px(16.))
            .gap(px(12.))
            .child(said(104.))
            .children([246., 196., 272., 128.].map(|width| blank(width, look)));
        let Some(mode) = self.mode else {
            return column
                .child(said(150.))
                .children([230., 268., 184.].map(|width| blank(width, look)));
        };
        let runs = |area| mode.access(area) == Access::Runs;
        let mut rows = vec![self.did("file", tr!("Read parser.rs"), None)];
        if mode.access(Area::Change) == Access::Off {
            rows.push(
                self.text(12.5, look.text)
                    .child(tr!("Add this test to parser_tests.rs:")),
            );
            rows.push(
                div()
                    .p(px(11.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .rounded(look.round(8.))
                    .bg(look.code_bg)
                    .border_1()
                    .border_color(look.line)
                    .children([128., 196., 92.].map(|width| blank(width, look))),
            );
        } else if !runs(Area::Change) {
            rows.push(self.asks(tr!("Edit parser_tests.rs?")));
        } else {
            rows.push(self.did("file-diff", tr!("Edited parser_tests.rs"), Some("+24")));
            if runs(Area::Commands) {
                rows.push(self.did("terminal", tr!("Ran cargo test"), None));
                rows.push(
                    self.text(12.5, look.text)
                        .child(tr!("The new test passes, and so do the others.")),
                );
            } else {
                rows.push(self.asks(tr!("Run cargo test?")));
            }
        }
        column
            .child(
                div().flex().justify_end().child(
                    bubble().child(
                        self.text(12.5, look.text)
                            .child(tr!("Add a test for an empty file.")),
                    ),
                ),
            )
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(ix, row)| shows(format!("{} {ix}", mode.id()), row)),
            )
    }

    /// The box, and under it what holds for the whole chat.
    fn message_box(&self, cx: &gpui::App) -> impl IntoElement {
        let look = &self.look;
        let part = |icon: &'static str, chosen: Option<SharedString>, width: f32| {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(icon_at(icon, px(12.), look.text_3))
                .child(match chosen {
                    Some(chosen) => shows(
                        format!("{icon} {chosen}"),
                        self.text(11., look.text_2)
                            .min_w_0()
                            .truncate()
                            .child(chosen),
                    ),
                    None => blank(width, look).into_any_element(),
                })
        };
        let writes = div()
            .px(px(13.))
            .py(px(11.))
            .flex()
            .flex_col()
            .gap(px(13.))
            .stands_on(look.writing(), look.round(13.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.resting())
            .child(self.text(12.5, look.text_3).child(tr!("Message Argentum")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(icon_at("plus", px(13.), look.text_2))
                    .child(div().flex_1())
                    .child(match &self.model {
                        Some((mark, name)) => part(mark, Some(name.clone()), 0.),
                        None => part("server", None, 74.),
                    })
                    .child(
                        div()
                            .flex_none()
                            .size(px(23.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(look.round(7.))
                            .bg(look.text)
                            .child(icon_at("send", px(13.), look.canvas)),
                    ),
            );
        let mode = self.mode.map(|mode| mode.label().into());
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(9.))
            .child(writes)
            .child(
                div()
                    .h(px(15.))
                    .px(px(13.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(part("folder", self.folder.clone(), 46.))
                    .child(div().flex_1())
                    .child(part("shield-check", mode, 46.))
                    .when(self.ring, |under| under.child(ring(0.24, px(13.), cx))),
            )
    }
}
