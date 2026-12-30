// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent asks, on the message box: one question after the other, with numbered
//! answers and a line for one's own.

use argentum_view::{domain::questions::MAX_CHOICES, question::Question};
use gpui::{ClickEvent, KeyDownEvent};

use super::*;
use crate::{
    icons::icon_at,
    kit::{main_button, quiet},
    theme::Theme,
};

/// What the card needs beside the question itself.
pub(super) struct Answering {
    own: Entity<Field>,
    /// The answers, for the keyboard.
    rows: Vec<FocusHandle>,
    /// The question the field was filled for.
    shown: Option<(RunId, usize)>,
    _watch: Subscription,
}

impl Answering {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let own = cx.new(|cx| Field::new(said!("Another answer"), said!("Another answer"), 4, cx));
        Self {
            _watch: cx.subscribe_in(&own, window, |this, own, event, window, cx| match event {
                FieldEvent::Submitted => this.answer_question(window, cx),
                FieldEvent::Changed => {
                    let text = own.read(cx).text().to_owned();
                    let known = this.desk.question().map(Question::own);
                    if known.is_some_and(|known| known != text) {
                        this.desk.write_answer(&text);
                        cx.notify();
                    }
                }
            }),
            own,
            rows: (0..MAX_CHOICES)
                .map(|_| cx.focus_handle().tab_stop(true))
                .collect(),
            shown: None,
        }
    }
}

/// Whether the message box takes the answer, because there is nothing to choose from.
fn only_words(question: &Question) -> bool {
    question.count() == 1 && question.shown().choices.is_empty()
}

impl Shell {
    fn open_question(&self) -> Option<&Question> {
        self.desk.question().filter(|_| !self.live())
    }

    /// Whether the next message is the answer to a question.
    pub(super) fn waits_for_words(&self) -> bool {
        self.open_question().is_some_and(only_words)
    }

    /// The field shows what was written for this question.
    pub(super) fn watch_question(&mut self, window: &Window, cx: &mut Context<Self>) {
        let shown = self
            .desk
            .question()
            .map(|question| (question.run, question.at()));
        if self.answering.shown == shown {
            return;
        }
        self.answering.shown = shown;
        let question = self.desk.question();
        let own = question.map(Question::own).unwrap_or_default().to_owned();
        let hint = if question.is_some_and(|one| one.shown().choices.is_empty()) {
            said!("Your answer")
        } else {
            said!("Another answer")
        };
        self.answering.own.update(cx, |field, cx| {
            field.set_placeholder(hint, cx);
            field.put(&own, window, cx);
        });
    }

    /// The next question, or the answers on their way. The keyboard stays where the
    /// answers are.
    pub(super) fn answer_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.question().is_some_and(Question::is_answered) {
            let sent = self.desk.answer_question(now_ms());
            self.after_question(sent, window, cx);
        }
    }

    fn after_question(&mut self, sent: bool, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.field.focus_handle(cx);
        if sent {
            self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
            window.focus(&field, cx);
        } else if !field.is_focused(window) {
            let choices = self.desk.question().map(|one| one.shown().choices.len());
            let next = if choices == Some(0) {
                self.answering.own.focus_handle(cx)
            } else {
                self.answering.rows[0].clone()
            };
            window.focus(&next, cx);
        }
        self.settle(cx);
        cx.notify();
    }

    fn choose_answer(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.choose_answer(ix);
        if let Some(row) = self.answering.rows.get(ix) {
            window.focus(row, cx);
        }
        cx.notify();
    }

    /// The numbers choose, and the arrows go from answer to answer.
    fn question_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let held = event.keystroke.modifiers;
        let writes = self.answering.own.focus_handle(cx).is_focused(window);
        let count = self
            .open_question()
            .map_or(0, |question| question.shown().choices.len());
        if writes || held.modified() || count == 0 {
            return;
        }
        match event.keystroke.key.as_str() {
            "down" => window.focus_next(cx),
            "up" => window.focus_prev(cx),
            key => match key.parse::<usize>() {
                Ok(number) if (1..=count).contains(&number) => {
                    self.choose_answer(number - 1, window, cx);
                }
                Ok(number) if number == count + 1 => {
                    window.focus(&self.answering.own.focus_handle(cx), cx);
                }
                _ => return,
            },
        }
        cx.stop_propagation();
    }

    pub(super) fn question_card(&self, look: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let question = self.open_question()?;
        let words = only_words(question);
        let folded = question.folded && !words;
        Some(
            div()
                .id("agent asks")
                .role(Role::Group)
                .named(question.shown().text.clone())
                .w_full()
                .on_key_down(cx.listener(|this, event, window, cx| {
                    this.question_key(event, window, cx);
                }))
                .child(self.question_head(question, folded, look, cx))
                .when(!folded && !words, |card| {
                    card.child(self.question_answers(question, look, cx))
                })
                .into_any_element(),
        )
    }

    fn question_head(
        &self,
        question: &Question,
        folded: bool,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let small = look.space(28.);
        let words = only_words(question);
        let text = question.shown().text.clone();
        let (at, count) = (question.at() + 1, question.count());
        let turns = |id: &'static str, mark: &'static str, label: &'static str, by: isize| {
            let can = if by < 0 { at > 1 } else { at < count };
            icon_button(id, mark, label, cx)
                .size(small)
                .when(!can, |button| button.opacity(0.35).cursor_default())
        };
        let steps = (count > 1).then(|| {
            div()
                .flex()
                .items_center()
                .child(
                    turns(
                        "question before",
                        "chevron-left",
                        tr!("Previous question"),
                        -1,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.desk.turn_question(-1);
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .id("question place")
                        .role(Role::Status)
                        .named(tr!("Question {at} of {count}", at, count))
                        .text_size(look.size(12.5))
                        .text_color(look.text_2)
                        .child(tr!("{at} of {count}", at, count)),
                )
                .child(
                    turns("question after", "chevron-right", tr!("Next question"), 1).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.desk.turn_question(1);
                            cx.notify();
                        }),
                    ),
                )
        });
        let title = div()
            .id("question text")
            .flex_1()
            .min_w_0()
            .pl(px(12.))
            .py(look.space(8.))
            .flex()
            .gap(px(9.))
            .when(folded, |title| title.items_center().cursor_pointer())
            .child(
                div()
                    .flex_none()
                    .when(!folded, |mark| mark.pt(px(2.)))
                    .child(icon_at("circle-question-mark", px(15.), look.text_2)),
            )
            .child(
                div()
                    .id("question words")
                    .flex_1()
                    .min_w_0()
                    .text_size(look.size(13.5))
                    .line_height(relative(1.45))
                    .font_weight(FontWeight::MEDIUM)
                    .map(|line| {
                        if folded {
                            let text = text.split_whitespace().collect::<Vec<_>>();
                            line.truncate().child(text.join(" "))
                        } else {
                            line.max_h(look.size(13.5 * 1.45 * 8.))
                                .overflow_y_scroll()
                                .child(text)
                                .when(question.shown().several, |line| {
                                    line.child(
                                        div()
                                            .text_size(look.size(12.5))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_color(look.text_3)
                                            .child(tr!("Choose one or more")),
                                    )
                                })
                        }
                    }),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if folded {
                    this.desk.fold_question();
                    cx.notify();
                }
            }));
        let (mark, label) = if folded {
            ("chevron-up", tr!("Show answers"))
        } else {
            ("chevron-down", tr!("Fold"))
        };
        div().w_full().flex().items_start().child(title).child(
            div()
                .flex_none()
                .h(look.space(36.))
                .pl(px(8.))
                .pr(px(5.))
                .flex()
                .items_center()
                .gap(px(2.))
                .when(words, |row| row.child(self.skips(cx)))
                .children(steps)
                .when(!words, |row| {
                    row.child(
                        icon_button("fold question", mark, label, cx)
                            .size(small)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.desk.fold_question();
                                cx.notify();
                            })),
                    )
                })
                .child(
                    icon_button("close question", "x", tr!("Close question"), cx)
                        .size(small)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.desk.close_question();
                            window.focus(&this.field.focus_handle(cx), cx);
                            this.settle(cx);
                            cx.notify();
                        })),
                ),
        )
    }

    fn skips(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        quiet("skip question", tr!("Skip"), cx).on_click(cx.listener(|this, _, window, cx| {
            let sent = this.desk.skip_question(now_ms());
            this.after_question(sent, window, cx);
        }))
    }

    fn question_answers(
        &self,
        question: &Question,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let shown = question.shown();
        let count = shown.choices.len();
        // A number in the message box points at its answer.
        let named = self.desk.numbered_answers();
        let number = |ix: usize, on: bool| {
            div()
                .flex_none()
                .size(look.space(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(look.round(6.))
                .text_size(look.size(11.5))
                .map(|badge| {
                    if on {
                        badge
                            .bg(look.text)
                            .child(icon_at("check", px(12.), look.canvas))
                    } else {
                        badge
                            .bg(look.hover)
                            .text_color(look.text_2)
                            .child((ix + 1).to_string())
                    }
                })
        };
        let choices = shown.choices.iter().enumerate().map(|(ix, choice)| {
            let on = question.is_chosen(ix);
            let (hover, focus) = (look.hover, look.accent_ink);
            let name = if choice.recommended {
                tr!("{answer}, recommended", answer = choice.text)
            } else {
                choice.text.clone()
            };
            div()
                .id(("answer", ix))
                .role(if shown.several {
                    Role::CheckBox
                } else {
                    Role::RadioButton
                })
                .named(name)
                .aria_toggled(on.into())
                .when_some(self.answering.rows.get(ix), |row, handle| {
                    row.track_focus(handle)
                })
                .tab_index(0)
                .w_full()
                .px(px(8.))
                .py(look.space(6.))
                .flex()
                .items_start()
                .gap(px(10.))
                .rounded(look.round(8.))
                .line_height(relative(1.5))
                .text_color(if on { look.text } else { look.text_2 })
                .cursor_pointer()
                .when(on || named.contains(&ix), |row| row.bg(hover))
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(number(ix, on))
                .child(div().flex_1().min_w_0().child(choice.text.clone()))
                .when(choice.recommended, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .pr(px(4.))
                            .text_size(look.size(12.))
                            .line_height(look.size(13.5 * 1.5))
                            .text_color(look.text_3)
                            .child(tr!(in "answer", "Recommended")),
                    )
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    // Enter on the answer that is chosen goes on with it.
                    let again = this
                        .desk
                        .question()
                        .is_some_and(|question| question.is_chosen(ix));
                    if again && !this.takes_several() && event.is_keyboard() {
                        this.answer_question(window, cx);
                    } else {
                        this.choose_answer(ix, window, cx);
                    }
                }))
        });
        let choices: Vec<_> = choices.collect();
        let ready = question.is_answered();
        let label = if question.is_last() {
            tr!("Send")
        } else {
            tr!("Continue")
        };
        div()
            .px(px(6.))
            .pb(look.space(7.))
            .child(
                div()
                    .id("answers")
                    .role(if shown.several {
                        Role::Group
                    } else {
                        Role::RadioGroup
                    })
                    .named(tr!("Answers"))
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(choices),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_end()
                    .gap_x(px(6.))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(180.))
                            .min_h(look.space(34.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .cursor_text()
                            .child(if count > 0 || question.takes_own() {
                                number(count, question.takes_own())
                            } else {
                                div()
                                    .flex_none()
                                    .size(look.space(20.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon_at("pencil", px(14.), look.text_3))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .line_height(relative(1.5))
                                    .child(self.answering.own.clone()),
                            ),
                    )
                    .child(self.skips(cx))
                    .child(
                        main_button("answer question", label, cx)
                            .h(look.space(28.))
                            .px(px(14.))
                            .text_size(look.size(13.))
                            .when(!ready, |button| button.opacity(0.45).cursor_default())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.answer_question(window, cx);
                            })),
                    ),
            )
    }

    fn takes_several(&self) -> bool {
        self.desk
            .question()
            .is_some_and(|question| question.shown().several)
    }
}
