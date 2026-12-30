// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One summary in place of messages: the dialog that asks for it, with a note on what to
//! keep in detail.

use argentum_view::{
    desk::{sum_says, sum_title},
    domain::summary_ask::MAX_NOTE_BYTES,
};

use super::*;
use crate::kit::{OnPane, input, main_button, over_window, step_inside};

/// A summary that is being asked for.
pub(super) struct Summing {
    part: SummaryPart,
    note: Entity<Field>,
    focus: FocusHandle,
    /// Where the keyboard was before.
    from: Option<FocusHandle>,
    _watch: Subscription,
}

impl Summing {
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.note.focus_handle(cx)
    }
}

impl Shell {
    /// Opens the dialog for these messages.
    pub(super) fn ask_to_sum(
        &mut self,
        part: SummaryPart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.desk.can_sum(part) {
            return;
        }
        self.open = None;
        let from = window.focused(cx);
        let note = cx.new(|cx| {
            Field::new(
                said!("Keep in detail"),
                said!("Optional: names, numbers, open questions"),
                5,
                cx,
            )
        });
        let watch = cx.subscribe_in(&note, window, |this, _, event, window, cx| match event {
            FieldEvent::Submitted => this.sum_up(window, cx),
            FieldEvent::Changed => cx.notify(),
        });
        window.focus(&note.focus_handle(cx), cx);
        self.summing = Some(Summing {
            part,
            note,
            focus: cx.focus_handle(),
            from,
            _watch: watch,
        });
        cx.notify();
    }

    /// The same for a message of the chat, with those before it or with those after it.
    pub fn ask_to_sum_at(
        &mut self,
        row: usize,
        before: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(run) = self.desk.entries().get(row).map(|entry| entry.run) else {
            return;
        };
        let part = if before {
            SummaryPart::Before(run)
        } else {
            SummaryPart::From(run)
        };
        self.ask_to_sum(part, window, cx);
    }

    pub(super) fn close_summing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(summing) = self.summing.take() else {
            return;
        };
        let handle = summing.from.unwrap_or_else(|| self.place_focus(cx));
        window.focus(&handle, cx);
        cx.notify();
    }

    fn sum_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(summing) = &self.summing else {
            return;
        };
        let part = summing.part;
        let note = summing.note.read(cx).text().trim().to_owned();
        if note.len() > MAX_NOTE_BYTES {
            // It is shortened first.
            window.focus(&summing.note.focus_handle(cx), cx);
            return;
        }
        if !self.desk.can_sum(part) {
            return;
        }
        self.desk.sum_up(part, &note);
        self.summing = None;
        window.focus(&self.field.focus_handle(cx), cx);
        self.settle(cx);
        cx.notify();
    }

    /// Lets the model read the messages of a summary again.
    pub(super) fn take_back_summary(&mut self, mark: uuid::Uuid, cx: &mut Context<Self>) {
        self.desk.take_back(mark);
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn sum_dialog(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let summing = self.summing.as_ref()?;
        let look = theme(cx).clone();
        let title = sum_title(summing.part);
        let long = summing.note.read(cx).text().trim().len() > MAX_NOTE_BYTES;
        let can = !long && self.desk.can_sum(summing.part);
        let handle = summing.note.focus_handle(cx);
        let note = div()
            .flex()
            .flex_col()
            .gap(look.space(6.))
            .child(
                div()
                    .text_size(look.size(12.5))
                    .text_color(look.text_2)
                    .child(tr!("Keep in detail")),
            )
            .child(
                input(&look)
                    .id("sum note")
                    .h_auto()
                    .min_h(look.space(54.))
                    .py(look.space(8.))
                    .items_start()
                    .line_height(relative(1.5))
                    .when(long, |frame| frame.border_color(look.danger))
                    .on_click(move |_, window, cx| window.focus(&handle, cx))
                    .child(div().flex_1().min_w_0().child(summing.note.clone())),
            )
            .when(long, |note| {
                note.child(
                    div()
                        .id("sum refused")
                        .role(Role::Alert)
                        .named(tr!("This is too long. Shorten it."))
                        .text_size(look.size(12.))
                        .text_color(look.danger)
                        .child(tr!("This is too long. Shorten it.")),
                )
            });
        let (inside, back) = (summing.focus.clone(), summing.focus.clone());
        let (first, last) = (summing.focus(cx), summing.focus(cx));
        let card = div()
            .id("sum dialog")
            .role(Role::Dialog)
            .named(title)
            .track_focus(&summing.focus)
            .on_action(move |_: &NextControl, window, cx| {
                step_inside(true, &inside, &first, window, cx);
            })
            .on_action(move |_: &PreviousControl, window, cx| {
                step_inside(false, &back, &last, window, cx);
            })
            .w_full()
            .max_w(px(440.))
            .max_h(room(window).height - px(96.))
            .occlude()
            .flex()
            .flex_col()
            .gap(look.space(16.))
            .p(px(20.))
            .stands_on(look.float(), look.round(16.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.floating())
            .text_size(look.size(13.5))
            .text_color(look.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(look.size(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(icon_alone("fold-vertical", px(18.), look.text_2))
                    .child(title),
            )
            .child(
                div()
                    .line_height(relative(1.5))
                    .text_color(look.text_2)
                    .child(sum_says(self.desk.sums(summing.part))),
            )
            .child(note)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        button("sum cancel", tr!("Cancel"), cx)
                            .h(look.space(34.))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_summing(window, cx)),
                            ),
                    )
                    .child(
                        main_button("sum start", tr!("Summarize"), cx)
                            .when(!can, |start| start.opacity(0.45).cursor_default())
                            .on_click(cx.listener(|this, _, window, cx| this.sum_up(window, cx))),
                    ),
            )
            .with_animation("sum opens", arrive(), |card, time| {
                card.opacity(time).mt(px(12. * (1. - time)))
            });
        Some(over_window(card, gpui::black().opacity(0.45), window))
    }

    /// Sums up a message and all after it at once.
    #[cfg(feature = "pictures")]
    pub fn sum_part_for_picture(
        &mut self,
        row: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rush = true;
        self.ask_to_sum_at(row, false, window, cx);
        self.sum_up(window, cx);
    }

    /// Writes into the note of the open dialog.
    #[cfg(any(test, feature = "pictures"))]
    pub fn note_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(summing) = &self.summing {
            let note = summing.note.clone();
            note.update(cx, |field, cx| field.put(text, window, cx));
        }
    }
}
