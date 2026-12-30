// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Permission questions, in colours no theme can change. A question never takes the
//! keyboard, so nothing that is typed can answer it.

use argentum_view::desk::{Ask, Changing, Kind, Offer, Sign};
use gpui::{Hsla, Stateful};

use super::*;
use crate::{
    icons::icon_at,
    theme::trust::{self, Trust},
};

/// A button of a question.
pub fn press(
    id: impl Into<gpui::ElementId>,
    label: &str,
    yes: bool,
    trust: &Trust,
) -> Stateful<Div> {
    let (hover, ring) = (trust.other_hover, trust.text);
    div()
        .id(id)
        .role(Role::Button)
        .named(label.to_owned())
        .tab_index(0)
        .h(px(34.))
        .px(px(14.))
        .flex()
        .items_center()
        .justify_center()
        .bg(if yes { trust.yes } else { trust.other })
        .text_color(if yes { trust.yes_text } else { trust.text })
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .hover(move |style| {
            if yes {
                style.opacity(0.9)
            } else {
                style.bg(hover)
            }
        })
        .focus_visible(move |style| style.border_1().border_color(ring))
}

const fn mark(kind: Kind) -> &'static str {
    match kind {
        Kind::Command => "terminal",
        Kind::Files => "file-diff",
        Kind::Web => "globe",
        Kind::Computer => "mouse-pointer",
        Kind::Server => "plug",
        Kind::Code => "code",
        Kind::App | Kind::Other => "shield-check",
    }
}

fn count_of(count: u32, sign: Sign, color: Hsla, look: &Theme) -> Option<Div> {
    (count > 0).then(|| {
        div()
            .flex_none()
            .font_family(look.mono.clone())
            .text_size(px(12.5))
            .text_color(color)
            .child(format!("{}{count}", sign.mark()))
    })
}

/// One line of a change. What does not fit goes on under the text, not under the sign.
fn changed_line((sign, text): &(Sign, String), trust: &Trust) -> Div {
    let (color, back) = match sign {
        Sign::Added => (trust.added, Some(trust.added.opacity(0.11))),
        Sign::Removed => (trust.removed, Some(trust.removed.opacity(0.11))),
        Sign::Same => (trust.text, None),
        Sign::Place => (trust.text_2, None),
    };
    div()
        .w_full()
        .px(px(13.))
        .flex()
        .text_color(color)
        .when_some(back, |line, back| line.bg(back))
        .when(*sign != Sign::Place, |line| {
            line.child(div().flex_none().w(px(17.)).child(sign.mark()))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .min_h(px(18.75))
                .child(text.clone()),
        )
}

impl Shell {
    pub(super) fn question(&self, ask: &Ask, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let trust = trust::colors();
        let sent = self.desk.answering(ask);
        let title = SharedString::from(ask.title.clone());
        let mut buttons = div().flex().flex_wrap().gap(px(8.)).child(
            press("once", tr!("Allow once"), true, &trust)
                .rounded(px(8.))
                .child(tr!("Allow once"))
                .on_click(cx.listener(|this, _, _, cx| this.answer(Some(ApprovalScope::Once), cx))),
        );
        if ask.always.is_some() || !ask.wider.is_empty() {
            let more = !ask.wider.is_empty();
            let label = ask.always.as_ref().map(|offer| offer.label);
            buttons = buttons.child(
                div()
                    .relative()
                    .flex()
                    .gap(px(1.))
                    .children(ask.always.as_ref().map(|offer| {
                        let scope = offer.scope.clone();
                        press("always", offer.label, false, &trust)
                            .map(|part| {
                                if more {
                                    part.rounded_l(px(8.))
                                } else {
                                    part.rounded(px(8.))
                                }
                            })
                            .aria_description(offer.covers.clone())
                            .tooltip(crate::kit::tip(offer.covers.clone()))
                            .child(offer.label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.answer(Some(scope.clone()), cx);
                            }))
                    }))
                    .when(more, |slot| {
                        slot.child(
                            press("wider", tr!("Allow more"), false, &trust)
                                .map(|part| match label {
                                    Some(_) => part.rounded_r(px(8.)).px(px(9.)),
                                    None => {
                                        part.rounded(px(8.)).gap(px(7.)).child(tr!("Allow more"))
                                    }
                                })
                                .child(icon_alone("chevron-down", px(14.), trust.text_2))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle(Open::Wider, window, cx)
                                })),
                        )
                    })
                    .when(self.open == Some(Open::Wider), |slot| {
                        slot.child(self.over(self.wider(&ask.wider, cx)))
                    }),
            );
        }
        let buttons = buttons.child(
            press("deny", tr!("Deny"), false, &trust)
                .rounded(px(8.))
                .child(tr!("Deny"))
                .on_click(cx.listener(|this, _, _, cx| this.answer(None, cx))),
        );
        div()
            .id("question")
            .role(Role::AlertDialog)
            .named(title.clone())
            .w_full()
            .max_w(look.chat_width)
            .mb(px(10.))
            .p(px(16.))
            .rounded(px(14.))
            .bg(trust.surface)
            .border_1()
            .border_color(trust.line)
            .shadow(look.floating())
            .text_size(px(13.5))
            .text_color(trust.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_at(mark(ask.kind), px(18.), trust.mark))
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    ),
            )
            .when(!ask.changes.is_empty(), |card| {
                card.child(self.asked_changes(&ask.changes, &trust, &look))
            })
            .when(
                ask.changes.is_empty() && !ask.what.trim().is_empty(),
                |card| {
                    card.child(
                        // All of it can be read before the answer.
                        div()
                            .relative()
                            .mt(px(12.))
                            .rounded(px(9.))
                            .bg(trust.code)
                            .child(
                                div()
                                    .id("what")
                                    .role(Role::Label)
                                    .aria_value(ask.what.clone())
                                    .px(px(13.))
                                    .py(px(11.))
                                    .max_h(px(190.))
                                    .overflow_y_scroll()
                                    .track_scroll(&self.asked_scroll)
                                    .font_family(look.mono.clone())
                                    .font_weight(look.mono_weight)
                                    .text_size(px(13.))
                                    .line_height(relative(1.5))
                                    .child(ask.what.clone()),
                            )
                            .children(self.asked_more(&trust)),
                    )
                },
            )
            .when(!ask.notes.is_empty(), |card| {
                card.child(
                    div()
                        .pt(px(11.))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .text_color(trust.text_2)
                        .children(ask.notes.iter().enumerate().map(|(ix, note)| {
                            div()
                                .id(("note", ix))
                                .role(Role::Label)
                                .aria_value(note.clone())
                                .line_height(relative(1.45))
                                .child(note.clone())
                        })),
                )
            })
            .child(if sent {
                div()
                    .pt(px(14.))
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .text_color(trust.text_2)
                    .child(tr!("Answered"))
                    .into_any_element()
            } else {
                div().pt(px(14.)).child(buttons).into_any_element()
            })
            .with_animation(
                SharedString::from(format!("asks {}", ask.id)),
                arrive(),
                |card, time| card.opacity(time),
            )
    }

    /// What would become of each file, line by line. Nothing is cut off at the side.
    fn asked_changes(&self, all: &[Changing], trust: &Trust, look: &Theme) -> impl IntoElement {
        let files = all.iter().enumerate().map(|(ix, one)| {
            let mut says = one.path.clone();
            for word in one.word.iter().chain(&one.note) {
                says = format!("{says}, {word}");
            }
            let text: Vec<String> = one
                .lines
                .iter()
                .map(|(sign, line)| format!("{} {line}", sign.mark()))
                .collect();
            div()
                .id(("file", ix))
                .role(Role::Label)
                .named(says)
                .aria_value(text.join("\n"))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    // The mark of the scroll area stands at the right edge.
                    div()
                        .pl(px(13.))
                        .pr(px(18.))
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(one.path.clone()),
                        )
                        .children(one.word.map(|word| {
                            div()
                                .flex_none()
                                .text_size(px(12.5))
                                .text_color(trust.text_2)
                                .child(word)
                        }))
                        .children(count_of(one.added, Sign::Added, trust.added, look))
                        .children(count_of(one.removed, Sign::Removed, trust.removed, look)),
                )
                .when(!one.lines.is_empty(), |file| {
                    file.child(
                        div()
                            .font_family(look.mono.clone())
                            .font_weight(look.mono_weight)
                            .text_size(px(12.5))
                            .line_height(relative(1.5))
                            .children(one.lines.iter().map(|line| changed_line(line, trust))),
                    )
                })
                .children(one.note.map(|note| {
                    div()
                        .px(px(13.))
                        .text_size(px(12.5))
                        .text_color(trust.text_2)
                        .child(note)
                }))
        });
        // The colored lines end before the round corners, which cut nothing off.
        div()
            .mt(px(12.))
            .py(px(9.))
            .rounded(px(9.))
            .bg(trust.code)
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("what")
                            .py(px(2.))
                            .max_h(px(266.))
                            .overflow_y_scroll()
                            .track_scroll(&self.asked_scroll)
                            .flex()
                            .flex_col()
                            .gap(px(13.))
                            .children(files),
                    )
                    .children(self.asked_more(trust)),
            )
    }

    /// Shows that there is more of the command than fits, and where in it this is.
    fn asked_more(&self, trust: &Trust) -> Option<impl IntoElement> {
        let more = self.asked_scroll.max_offset().y;
        if more < px(1.) {
            return None;
        }
        let height = self.asked_scroll.bounds().size.height;
        let handle = (height * (height / (height + more))).max(px(28.));
        let part = (-self.asked_scroll.offset().y / more).clamp(0., 1.);
        Some(
            div()
                .id("more of it")
                .absolute()
                .top((height - handle) * part)
                .right(px(4.))
                .w(px(5.))
                .h(handle)
                .py(px(2.))
                .child(div().size_full().rounded_full().bg(trust.text_2)),
        )
    }

    /// Answers that cover more than this one call, each with what it covers.
    fn wider(&self, offers: &[Offer], cx: &mut Context<Self>) -> impl IntoElement {
        let trust = trust::colors();
        let (hover, ring) = (trust.other_hover, trust.text);
        let rows = offers.iter().enumerate().map(|(ix, offer)| {
            let scope = offer.scope.clone();
            div()
                .id(("offer", ix))
                .role(Role::MenuItem)
                .named(offer.label)
                .aria_description(offer.covers.clone())
                .tab_index(0)
                .px(px(11.))
                .py(px(8.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(ring))
                .child(div().font_weight(FontWeight::MEDIUM).child(offer.label))
                .child(
                    div()
                        .text_size(px(12.5))
                        .line_height(relative(1.4))
                        .text_color(trust.text_2)
                        .child(offer.covers.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.answer(Some(scope.clone()), cx)))
        });
        card(
            div()
                .id("offers")
                .role(Role::Menu)
                .w(px(330.))
                .p(px(6.))
                .text_size(px(13.5))
                .text_color(trust.text)
                .children(rows)
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx))),
            &trust,
            cx,
        )
    }

    /// A mode that asks nothing has to be wanted.
    pub(super) fn wants_mode(&self, mode: Mode, cx: &mut Context<Self>) -> impl IntoElement {
        self.wants_yes(
            tr!("Turn on {label}?", label = mode.label()),
            mode.warning(),
            ("turn on", tr!("Turn on")),
            move |this, cx| this.choose_mode(mode, cx),
            cx,
        )
    }

    /// Something that needs a clear yes, where it was pressed.
    pub(super) fn wants_yes(
        &self,
        title: String,
        text: &'static str,
        (id, yes): (&'static str, &'static str),
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let trust = trust::colors();
        card(
            div()
                .id("wants yes")
                .role(Role::AlertDialog)
                .named(title.clone())
                .aria_description(text)
                .w(px(360.))
                .p(px(16.))
                .text_size(px(13.5))
                .text_color(trust.text)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon_at("shield-check", px(18.), trust.mark))
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        ),
                )
                .child(
                    div()
                        .pt(px(10.))
                        .line_height(relative(1.45))
                        .text_color(trust.text_2)
                        .child(text),
                )
                .child(
                    div()
                        .pt(px(14.))
                        .flex()
                        .gap(px(8.))
                        .child(
                            press(id, yes, true, &trust)
                                .rounded(px(8.))
                                .child(yes)
                                .on_click(cx.listener(move |this, _, _, cx| act(this, cx))),
                        )
                        .child(
                            press("cancel", tr!("Cancel"), false, &trust)
                                .rounded(px(8.))
                                .child(tr!("Cancel"))
                                .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                        ),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx))),
            &trust,
            cx,
        )
    }
}

fn card(body: impl IntoElement, trust: &Trust, cx: &App) -> Div {
    div()
        .rounded(px(12.))
        .bg(trust.surface)
        .border_1()
        .border_color(trust.line)
        .shadow(theme(cx).floating())
        .occlude()
        .child(body)
}
