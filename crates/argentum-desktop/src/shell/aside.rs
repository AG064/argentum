// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What starts from a selected part of the chat: a quote for the next message, and a
//! question on the side. Its card lies over the chat, so nothing moves for it.

use argentum_view::desk::{Redraw, quoted};

use super::*;
use crate::{
    chat::{ModelName, Pick},
    kit::{OnPane, tip},
    theme::Theme,
};

/// The room the card takes at most, and what it leaves free around it.
const WIDTH: f32 = 440.;
const EDGE: f32 = 24.;

impl Shell {
    /// Something is to be done with a selected part of the chat.
    pub(super) fn picked(
        &mut self,
        pick: Pick,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pick {
            Pick::Quote => self.quote(text, window, cx),
            Pick::Aside => self.open_aside(Some(text), window, cx),
            Pick::New => {
                self.new_chat(window, cx);
                // The message box turns to the new chat first.
                let text = text.to_owned();
                cx.defer_in(window, move |this, window, cx| {
                    this.quote(&text, window, cx)
                });
            }
        }
    }

    /// Puts a part of the chat under what is written already.
    fn quote(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |field, cx| {
            let before = field.text().trim_end();
            let gap = if before.is_empty() { "" } else { "\n\n" };
            let text = format!("{before}{gap}{}\n", quoted(text));
            field.put(&text, window, cx);
        });
        window.focus(&self.field.focus_handle(cx), cx);
    }

    pub fn open_aside(&mut self, quote: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        if self.desk.open_aside(quote) {
            window.focus(&self.aside_field.focus_handle(cx), cx);
        }
        self.settle(cx);
        cx.notify();
    }

    /// Opens the card with what is selected, or closes it.
    pub(super) fn turn_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let writes = self.aside_field.focus_handle(cx).is_focused(window);
        if self.desk.aside().is_some() && writes {
            return self.close_aside(window, cx);
        }
        let part = self.chat.read(cx).selected_text();
        self.open_aside(part.as_deref(), window, cx);
    }

    pub(super) fn close_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.close_aside();
        self.aside_field.update(cx, |field, cx| {
            field.take(window, cx);
        });
        window.focus(&self.field.focus_handle(cx), cx);
        self.settle(cx);
        cx.notify();
    }

    /// Whether the keyboard is in the card.
    pub(super) fn is_in_aside(&self, window: &Window, cx: &App) -> bool {
        self.desk.aside().is_some()
            && (self.aside_field.focus_handle(cx).is_focused(window)
                || self.aside.focus_handle(cx).is_focused(window))
    }

    /// Stops the answer first, and closes the card after that.
    pub(super) fn leave_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.aside().is_some_and(|talk| talk.works()) {
            self.stop_aside(cx);
        } else {
            self.close_aside(window, cx);
        }
    }

    #[cfg(feature = "pictures")]
    pub fn aside_for_picture(&mut self, questions: &[&str], cx: &mut Context<Self>) {
        self.rush = true;
        for question in questions {
            self.desk.ask_aside(question, now_ms()).expect("asked");
            self.settle(cx);
        }
        self.rush = false;
    }

    #[cfg(feature = "pictures")]
    pub fn send_for_picture(&mut self, text: &str, cx: &mut Context<Self>) {
        self.desk.compose.write(text);
        let message = self.desk.compose.take().expect("a message");
        self.rush = true;
        self.desk.send(message, now_ms());
        self.settle(cx);
        self.rush = false;
    }

    fn stop_aside(&mut self, cx: &mut Context<Self>) {
        self.desk.stop_aside(now_ms());
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn ask_aside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.aside_field.read(cx).text().to_owned();
        match self.desk.ask_aside(&text, now_ms()) {
            Ok(()) => {
                self.aside_field.update(cx, |field, cx| {
                    field.take(window, cx);
                });
                self.aside.update(cx, |chat, cx| chat.go_to_end(cx));
            }
            Err("") => {}
            Err(why) => self.say(why.into(), None, cx),
        }
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn aside_says(
        &mut self,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChatEvent::Said(text) => self.say(text.clone(), None, cx),
            ChatEvent::Act(_, Act::TryAgain) => self.desk.ask_aside_again(now_ms()),
            ChatEvent::Act(_, act) => self.act(*act, None, window, cx),
            ChatEvent::Picked(pick, text) => self.picked(*pick, text, window, cx),
            ChatEvent::Follow(link) => self.open_link(link, cx),
            _ => {}
        }
        self.settle(cx);
        cx.notify();
    }

    /// Draws what came in for the card.
    pub(super) fn show_aside(&mut self, cx: &mut Context<Self>) {
        let redraw = self.desk.take_aside_redraw();
        if redraw == Redraw::None {
            return;
        }
        let turns = self.desk.aside().map(|talk| talk.turns()).unwrap_or(&[]);
        let one = |(turn, model): &(std::sync::Arc<Turn>, String)| {
            (turn.clone(), ModelName::from(model.as_str()))
        };
        self.aside.update(cx, |chat, cx| {
            if redraw == Redraw::Last && chat.len() == turns.len() {
                if let Some((turn, model)) = turns.last().map(one) {
                    chat.set(turns.len() - 1, turn, model, cx);
                }
            } else {
                chat.show(turns.iter().map(one).collect(), cx);
            }
        });
        cx.notify();
    }

    /// The card with the questions on the side of this chat.
    pub(super) fn aside_card(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let talk = self.desk.aside()?;
        let look = theme(cx).clone();
        let works = talk.works();
        let asked = !talk.turns().is_empty();
        let hint = match (talk.quote(), asked) {
            (Some(_), _) => EXPLAIN,
            (None, true) => said!("Ask more"),
            (None, false) => said!("Ask about this chat"),
        };
        self.aside_field
            .update(cx, |field, cx| field.set_placeholder(hint, cx));
        let head = div()
            .flex_none()
            .h(look.space(40.))
            .pl(px(14.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(9.))
            .when(asked, |head| head.border_b_1().border_color(look.line))
            .child(icon("message-circle-question", look.text_2))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(tr!("Side question")),
            )
            .child(
                icon_button("close aside", "x", tr!("Close side question"), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.close_aside(window, cx))),
            );
        let about = talk.quote().map(|quote| self.aside_quote(quote, &look, cx));
        let ready = talk.quote().is_some() || !self.aside_field.read(cx).text().trim().is_empty();
        let act = if works {
            icon_button("stop aside", "square", tr!("Stop the answer"), cx)
                .on_click(cx.listener(|this, _, _, cx| this.stop_aside(cx)))
        } else {
            let color = if ready { look.text } else { look.text_3 };
            let ask = self
                .round("ask aside", tr!("Ask"), cx)
                .size(look.space(30.));
            ask.child(icon_alone("send", px(17.), color))
                .when(ready, |button| {
                    let hover = look.hover;
                    button
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .on_click(cx.listener(|this, _, window, cx| this.ask_aside(window, cx)))
                })
        };
        let write = div()
            .flex_none()
            .pl(px(14.))
            .pr(px(8.))
            .py(look.space(8.))
            .flex()
            .items_end()
            .gap(px(8.))
            .when(asked || talk.quote().is_some(), |row| {
                row.border_t_1().border_color(look.line)
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .py(look.space(5.))
                    .line_height(relative(1.5))
                    .child(self.aside_field.clone()),
            )
            .child(act);
        let card = div()
            .id("aside")
            .role(Role::Dialog)
            .named(tr!("Side question"))
            .w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .stands_on(look.float(), look.round(14.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.floating())
            .occlude()
            .text_size(look.size(13.5))
            .child(head)
            .when(asked, |card| {
                card.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink(1.)
                        .min_h_0()
                        .max_h(look.space(420.))
                        .child(self.aside.clone()),
                )
            })
            .children(about)
            .child(write);
        Some(
            div()
                .absolute()
                .inset_0()
                .p(px(EDGE))
                .pb(px(6.))
                .flex()
                .flex_col()
                .justify_end()
                .items_end()
                .child(
                    div()
                        .w_full()
                        .max_w(look.space(WIDTH))
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .child(card)
                        .with_animation("aside comes", arrive(), |card, time| {
                            card.opacity(time).mt(px(6. * (1. - time)))
                        }),
                ),
        )
    }

    /// What the next question is about.
    fn aside_quote(
        &self,
        quote: &str,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let line = quote.lines().map(str::trim).find(|line| !line.is_empty());
        let line = SharedString::from(line.unwrap_or_default().to_owned());
        div()
            .flex_none()
            .pl(px(14.))
            .pr(px(6.))
            .py(px(3.))
            .flex()
            .items_center()
            .gap(px(9.))
            .border_t_1()
            .border_color(look.line)
            .child(icon("text-quote", look.text_3))
            .child(
                div()
                    .id("about")
                    .role(Role::Note)
                    .named(line.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(look.text_2)
                    .tooltip(tip(quote.to_owned()))
                    .child(line),
            )
            .child(
                icon_button("drop quote", "x", tr!("Ask about the whole chat"), cx).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.desk.drop_aside_quote();
                        cx.notify();
                    }),
                ),
            )
    }
}
