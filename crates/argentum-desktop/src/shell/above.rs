// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What stands above the message box while there is something: a problem, the plan,
//! messages that wait, and questions.

use argentum_view::{
    desk::Note, domain::DEFAULT_PROVIDER_ID, first::for_this_computer, jobs::Start, market::size,
};

use super::*;
use crate::{
    kit::{OnPane, main_button, quiet},
    theme::Theme,
};

/// What is missing before the chosen model can answer.
enum Lack {
    Model,
    Key(SharedString),
    /// The model is here, in this file, and does not run.
    Start(String),
}

impl Shell {
    pub(super) fn above(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = self.widget_rows(&look, cx);
        rows.extend(self.notice(&look, cx).map(IntoElement::into_any_element));
        rows.extend(self.no_model(&look, cx).map(IntoElement::into_any_element));
        rows.extend(
            self.voice_trouble(&look, cx)
                .map(IntoElement::into_any_element),
        );
        rows.extend(self.elsewhere(&look, cx).map(IntoElement::into_any_element));
        rows.extend(self.speaking(&look, cx).map(IntoElement::into_any_element));
        rows.extend(self.recap(&look, cx).map(IntoElement::into_any_element));
        rows.extend(self.goal_row(&look, cx).map(IntoElement::into_any_element));
        rows.extend(self.plan(&look, cx).map(IntoElement::into_any_element));
        rows.extend(
            self.plan_ready(&look, cx)
                .map(IntoElement::into_any_element),
        );
        let notes = self.desk.notes();
        rows.extend(
            notes
                .iter()
                .enumerate()
                .map(|(ix, note)| self.note(ix, note, &look, cx).into_any_element()),
        );
        rows.extend(
            self.taken_back(&look, cx)
                .map(IntoElement::into_any_element),
        );
        rows.extend(self.rewrites(&look, cx));
        let trouble = self.file_trouble(&look, cx);
        rows.extend(trouble.map(IntoElement::into_any_element));
        let pictures = self.no_pictures(&look, cx);
        rows.extend(pictures.map(IntoElement::into_any_element));
        let mut all: Vec<AnyElement> = Vec::new();
        if !rows.is_empty() {
            all.push(
                div()
                    .w_full()
                    .max_w(look.chat_width)
                    .mb(px(8.))
                    .stands_on(look.writing(), look.round(12.))
                    .border_1()
                    .border_color(look.rim())
                    .shadow(look.resting())
                    .block_mouse_except_scroll()
                    .text_size(look.size(13.))
                    .children(rows.into_iter().enumerate().map(|(ix, row)| {
                        div()
                            .w_full()
                            .when(ix > 0, |slot| slot.border_t_1().border_color(look.line))
                            .child(row)
                    }))
                    .into_any_element(),
            );
        }
        if let Some(ask) = self.desk.ask() {
            all.push(self.question(ask, cx).into_any_element());
        } else if let Some(asks) = self.asks_to_restore(&look, cx) {
            all.push(asks.into_any_element());
        } else if let Some(asks) = self.asks_back(&look, cx) {
            all.push(asks.into_any_element());
        }
        all
    }

    pub(super) fn bar(&self, look: &Theme) -> Div {
        div()
            .w_full()
            .min_h(look.space(40.))
            .pl(px(13.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(10.))
    }

    fn notice(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let notice = self.desk.notice()?;
        let act = notice.act;
        Some(
            self.bar(look)
                .child(icon("triangle-alert", look.danger))
                .child(
                    div()
                        .id("notice")
                        .role(Role::Alert)
                        .aria_value(notice.text.clone())
                        .flex_1()
                        .min_w_0()
                        .py(look.space(9.))
                        .line_height(relative(1.45))
                        .child(notice.text.clone()),
                )
                .children(act.map(|act| {
                    button("notice act", act.label(), cx).on_click(
                        cx.listener(move |this, _, window, cx| this.act(act, None, window, cx)),
                    )
                }))
                .child(
                    icon_button("close notice", "x", tr!("Dismiss"), cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.desk.close_notice();
                            this.settle(cx);
                        },
                    )),
                ),
        )
    }

    /// No answer can come yet, and what to do about it.
    fn no_model(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let known = self.settings.read(cx).known();
        if !known.cannot_answer() {
            return None;
        }
        let profile = known.selected()?;
        let starts = matches!(known.start, Start::Checking(_) | Start::Starting(_));
        let shelf = self.shelf.read(cx);
        let here = (profile.id == DEFAULT_PROVIDER_ID)
            .then(|| for_this_computer(shelf))
            .flatten();
        let (mut text, mut act) = (String::new(), None);
        if let Some((item, variant)) = here {
            if let Some(loading) = shelf.loading(&item.id) {
                text = match loading.part() {
                    Some(_) => {
                        let (done, total) = (size(loading.done), size(loading.total));
                        tr!(
                            "{name} is on its way, {done} of {total}",
                            name = item.title(),
                            done,
                            total
                        )
                    }
                    None => format!("{}: {}", item.title(), loading.step.label()),
                };
            } else if starts {
                text = tr!("{name} is starting", name = item.title());
            } else if let Some(file) = variant.file().filter(|_| shelf.have(&item.id).is_some()) {
                text = tr!("{name} is not running", name = item.title());
                act = Some((tr!("Start"), Lack::Start(file.to_owned())));
            }
        }
        if text.is_empty() {
            let missing = profile.id != DEFAULT_PROVIDER_ID;
            (text, act) = if missing {
                let provider = profile.id.clone().into();
                (
                    tr!("{name} has no key", name = profile.label),
                    Some((tr!("Add the key"), Lack::Key(provider))),
                )
            } else {
                (
                    tr!("Connect a model to start").to_owned(),
                    Some((tr!("Connect"), Lack::Model)),
                )
            };
        }
        Some(
            self.bar(look)
                .child(icon("server", look.text_3))
                .child(
                    div()
                        .id("no-model")
                        .role(Role::Status)
                        .aria_value(text.clone())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(text),
                )
                .children(act.map(|(label, lack)| {
                    button("connect", label, cx).on_click(
                        cx.listener(move |this, _, window, cx| this.connect(&lack, window, cx)),
                    )
                })),
        )
    }

    fn connect(&mut self, lack: &Lack, window: &mut Window, cx: &mut Context<Self>) {
        match lack {
            Lack::Start(file) => {
                self.market_says(&MarketEvent::Start(file.clone()), window, cx);
            }
            Lack::Key(provider) => {
                self.show_settings(Some(Place::Models), window, cx);
                self.settings.clone().update(cx, |settings, cx| {
                    settings.show_provider(provider.clone(), window, cx);
                });
            }
            Lack::Model => self.show_settings(Some(Place::Models), window, cx),
        }
    }

    /// Another chat that needs an answer, when the list does not show it.
    fn elsewhere(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.sidebar {
            return None;
        }
        let row = self.desk.elsewhere()?;
        let (chat, name) = (row.id, row.name().to_owned());
        Some(
            self.bar(look)
                .child(dot(look.warn))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(tr!("{name} needs you", name)),
                )
                .child(
                    button("elsewhere", tr!("Open"), cx)
                        .on_click(cx.listener(move |this, _, _, cx| this.show_chat(chat, cx))),
                ),
        )
    }

    /// A plan that waits for the owner's word. Another message changes it.
    fn plan_ready(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if !self.desk.has_plan() {
            return None;
        }
        Some(
            self.bar(look)
                .child(icon("list-checks", look.text_2))
                .child(
                    div()
                        .id("plan ready")
                        .role(Role::Status)
                        .named(tr!("Plan ready"))
                        .flex_1()
                        .min_w_0()
                        .child(tr!("Plan ready")),
                )
                .child(
                    main_button("start work", tr!("Start work"), cx)
                        .h(look.space(28.))
                        .px(px(13.))
                        .text_size(look.size(13.))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.desk.start_work(now_ms());
                            this.settle(cx);
                            window.focus(&this.field.focus_handle(cx), cx);
                            cx.notify();
                        })),
                ),
        )
    }

    /// Where the chat stands, until the next message.
    fn recap(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let writes = self.desk.writes_recap();
        let text = self.desk.recap().map(SharedString::from);
        if !writes && text.is_none() {
            return None;
        }
        let words = text
            .clone()
            .unwrap_or_else(|| tr!("Writing a recap").into());
        let line = look.size(13. * 1.45);
        Some(
            self.bar(look)
                .items_start()
                .py(look.space(9.))
                .child(
                    // Beside the first line of the text.
                    div()
                        .flex_none()
                        .h(line)
                        .flex()
                        .items_center()
                        .child(icon("align-left", look.text_2)),
                )
                .child(
                    div()
                        .id("recap")
                        .role(Role::Status)
                        .named(tr!("Recap"))
                        .aria_value(words.clone())
                        .flex_1()
                        .min_w_0()
                        .max_h(line * 8.)
                        .overflow_y_scroll()
                        .line_height(line)
                        .when(writes, |body| body.text_color(look.text_2))
                        .child(words),
                )
                .children(text.map(|_| {
                    div().flex_none().h(line).flex().items_center().child(
                        icon_button("close recap", "x", tr!("Dismiss"), cx).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.desk.close_recap();
                                this.settle(cx);
                                cx.notify();
                            },
                        )),
                    )
                })),
        )
    }

    /// The steps of the plan, as the chat and the panel show them.
    pub(super) fn plan_steps(&self, look: &Theme) -> Vec<AnyElement> {
        let plan = self.desk.plan();
        let first = plan.iter().position(|step| !step.complete);
        let now = first.unwrap_or(plan.len());
        let live = self.live();
        let steps = plan.iter().enumerate().map(|(ix, step)| {
            let here = ix == now && !step.complete;
            let color = if step.complete {
                look.text_3
            } else if here {
                look.text
            } else {
                look.text_2
            };
            div()
                .id(("step", ix))
                .role(Role::ListItem)
                .aria_value(step.title.clone())
                .aria_description(match (step.complete, step.blocked) {
                    (true, _) => tr!("Done"),
                    (_, true) => tr!("Blocked"),
                    _ if here => tr!("Now"),
                    _ => tr!("Later"),
                })
                .flex()
                .gap(px(10.))
                .py(look.space(4.))
                .line_height(relative(1.45))
                .text_color(color)
                .child(
                    // Beside the first line, also when the title takes several.
                    div()
                        .flex_none()
                        .h(look.size(13. * 1.45))
                        .flex()
                        .items_center()
                        .child(if step.complete {
                            icon("check", look.text_3).into_any_element()
                        } else {
                            dot(if step.blocked {
                                look.warn
                            } else if here && live {
                                look.accent
                            } else {
                                look.line_strong
                            })
                            .into_any_element()
                        }),
                )
                .child(div().flex_1().min_w_0().child(step.title.clone()))
                .into_any_element()
        });
        steps.collect()
    }

    /// The plan as one line, which opens to all its steps.
    fn plan(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let plan = self.desk.plan();
        let first = plan.iter().position(|step| !step.complete);
        let now = first.or(plan.len().checked_sub(1))?;
        // The panel shows the same steps already.
        if self.tab(cx) == Some(argentum_view::panel::Tab::Work) && self.is_shown("shown.plan", cx)
        {
            return None;
        }
        let open = self.unfolded;
        let words = tr!(
            "Step {now} of {plan}: {title}",
            now = now + 1,
            plan = plan.len(),
            title = plan[now].title
        );
        let hover = look.hover;
        Some(
            div()
                .w_full()
                .child(
                    self.bar(look)
                        .id("plan")
                        .role(Role::Button)
                        .named(tr!("Plan. {words}", words))
                        .aria_expanded(open)
                        .tab_index(0)
                        .pr(px(13.))
                        .rounded(look.round(11.))
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child(icon("list-checks", look.text_2))
                        .child(div().flex_1().min_w_0().truncate().child(if open {
                            tr!("Plan").to_owned()
                        } else {
                            words
                        }))
                        .child(crate::icons::icon_at(
                            if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            px(14.),
                            look.text_3,
                        ))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.unfolded = !this.unfolded;
                            cx.notify();
                        })),
                )
                .when(open, |slot| {
                    slot.child(
                        div()
                            .id("steps")
                            .role(Role::List)
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .px(px(13.))
                            .pb(look.space(9.))
                            .children(self.plan_steps(look)),
                    )
                }),
        )
    }

    /// A message that was not sent yet.
    fn note(
        &self,
        ix: usize,
        note: &Note,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, joins, ours) = (note.id, note.into.is_some(), !note.given);
        let first = self
            .desk
            .notes()
            .iter()
            .position(|note| note.into.is_none())
            == Some(ix);
        self.bar(look)
            .child(icon(
                if joins { "message-circle" } else { "clock" },
                look.text_3,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(note.text.lines().next().unwrap_or_default().to_owned()),
            )
            .children(note.skill.clone().map(|skill| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(crate::icons::icon_at("book-open", px(13.), look.text_3))
                    .child(div().max_w(px(140.)).truncate().child(skill))
            }))
            .when(!note.files.is_empty(), |row| {
                let count = note.files.len();
                row.child(
                    div()
                        .id(("note files", ix))
                        .named(count!(count, "{n} file", "{n} files"))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .child(crate::icons::icon_at("paperclip", px(13.), look.text_3))
                        .child(count.to_string()),
                )
            })
            .child(
                div()
                    .flex_none()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .when(!ours, |word| word.pr(px(7.)))
                    .child(if joins {
                        tr!("At the next step")
                    } else {
                        tr!("After this run")
                    }),
            )
            .when(!joins && first && !self.live(), |row| {
                row.child(
                    quiet("send note", tr!("Send now"), cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.desk.send_waiting(now_ms());
                            this.chat.update(cx, |chat, cx| chat.go_to_end(cx));
                            this.settle(cx);
                        },
                    )),
                )
            })
            .when(ours, |row| {
                row.child(
                    icon_button(("edit note", ix), "pencil", tr!("Edit"), cx).on_click(
                        cx.listener(move |this, _, window, cx| {
                            // Files cannot be kept among the earlier drafts.
                            if !this.desk.compose.files().is_empty() {
                                this.say(
                                    tr!("Send or remove the attached files first").into(),
                                    None,
                                    cx,
                                );
                                return;
                            }
                            if let Some(message) = this.desk.take_note(id) {
                                this.desk.compose.give_back(message);
                                window.focus(&this.field.focus_handle(cx), cx);
                            }
                            this.settle(cx);
                        }),
                    ),
                )
                .child(
                    icon_button(("remove note", ix), "x", tr!("Remove"), cx).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.desk.take_note(id);
                            this.settle(cx);
                        },
                    )),
                )
            })
    }

    /// The agent asks something, with answers to choose from. The message box takes
    /// any other answer.
    fn asks_back(&self, look: &Theme, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let question = self.desk.question()?;
        if self.live() {
            return None;
        }
        Some(
            div()
                .id("agent asks")
                .role(Role::Group)
                .named(question.text.clone())
                .w_full()
                .max_w(look.chat_width)
                .mb(px(10.))
                .p(px(15.))
                .stands_on(look.writing(), look.round(14.))
                .border_1()
                .border_color(look.rim())
                .shadow(look.resting())
                .block_mouse_except_scroll()
                .child(
                    div()
                        .line_height(relative(1.5))
                        .text_size(look.size(14.))
                        .child(question.text.clone()),
                )
                .when(!question.choices.is_empty(), |card| {
                    card.child(
                        div()
                            .pt(look.space(12.))
                            .flex()
                            .flex_wrap()
                            .gap(px(8.))
                            .children(question.choices.iter().enumerate().map(|(ix, choice)| {
                                let text = choice.clone();
                                button(("choice", ix), choice.clone(), cx).on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        if this.desk.send(&text, now_ms()) {
                                            this.chat.update(cx, |chat, cx| chat.go_to_end(cx));
                                        }
                                        this.settle(cx);
                                    },
                                ))
                            })),
                    )
                }),
        )
    }
}
