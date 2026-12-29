// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Going back in the chat on screen: a sent message in the message box, what was there
//! before, and what the model reads.

use argentum_view::{
    desk::{Before, Rewriting, Taken},
    panel::short,
};

use super::*;
use crate::{
    chat::{Stand, Stands},
    kit::{quiet, switch, tip},
    theme::Theme,
};

/// How many messages the list shows before all are asked for.
const FEW: usize = 6;

fn messages(count: usize) -> String {
    count!(count, "{n} message", "{n} messages")
}

fn files(count: usize) -> String {
    count!(count, "{n} file", "{n} files")
}

/// What a button says that returns what was there before.
fn returns(before: &Before) -> String {
    let messages = messages(before.messages as usize);
    match before.files.len() {
        0 => tr!("Bring back {messages} that stood here", messages),
        count => tr!(
            "Bring back {messages} and {files} from before",
            messages,
            files = files(count)
        ),
    }
}

impl Shell {
    /// What can be done with each message now, for the chat.
    pub(super) fn stands(&self) -> Stands {
        let desk = &self.desk;
        let before = desk.before().filter(|_| desk.can_bring_back());
        let place = before.as_ref().and_then(|before| before.ix);
        let row = |ix: usize| Stand {
            rewrite: desk.can_rewrite(ix),
            goes_on: desk.can_continue(ix),
            left_out: desk.is_left_out(ix),
            include: desk.can_leave_out(ix),
            before: before
                .as_ref()
                .filter(|_| place == Some(ix))
                .map(|before| returns(before).into()),
        };
        let from = desk.continues();
        Stands {
            rows: (0..desk.entries().len()).map(row).collect(),
            edited: desk.rewriting().map(|at| at.ix),
            from: from.map(|(from, ix)| (ix, from.title.clone().into())),
        }
    }

    #[cfg(test)]
    pub fn returns_for_test(&self) -> String {
        returns(&self.desk.before().expect("something was taken back"))
    }

    pub fn rewrite(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.desk.rewrite(row);
        self.settle(cx);
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    /// Leaves a message as it was sent. Says whether one was being written anew.
    pub(super) fn stop_rewriting(&mut self, cx: &mut Context<Self>) -> bool {
        let is_one = self.desk.rewriting().is_some();
        if is_one {
            self.desk.stop_rewriting();
            self.settle(cx);
            cx.notify();
        }
        is_one
    }

    pub(super) fn bring_back(&mut self, cx: &mut Context<Self>) {
        self.desk.bring_back();
        self.settle(cx);
        cx.notify();
    }

    /// Says above the message box that it holds a sent message, and what goes with it.
    pub(super) fn rewrites(&self, look: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(at) = self.desk.rewriting() else {
            return Vec::new();
        };
        let goes = match at.later {
            0 => None,
            count => Some(count!(
                count,
                "Takes back {n} later message",
                "Takes back {n} later messages"
            )),
        };
        let head = self
            .bar(look)
            .child(icon("pencil", look.text_2))
            .child(
                div()
                    .id("edits")
                    .role(Role::Status)
                    .named(tr!("Editing a sent message"))
                    .flex_none()
                    .child(tr!("Editing a sent message")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .children(goes),
            )
            .child(
                icon_button("stop editing", "x", tr!("Stop editing"), cx).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.stop_rewriting(cx);
                        window.focus(&this.field.focus_handle(cx), cx);
                    },
                )),
            );
        let mut rows = vec![head.into_any_element()];
        if !at.files.is_empty() {
            rows.push(self.files_go(&at, look, cx).into_any_element());
        }
        rows
    }

    /// Whether the files go back with the message.
    fn files_go(&self, at: &Rewriting, look: &Theme, cx: &mut Context<Self>) -> Div {
        let count = at.files.len();
        let label = count!(count, "Put the file back", "Put {n} files back");
        let names = |file: &argentum_view::desk::Earlier| {
            let name = super::panel::name_of(&file.path).to_owned();
            if file.removes {
                tr!("{name} (removed)", name)
            } else {
                name
            }
        };
        let names = at.files.iter().map(names).collect::<Vec<_>>().join(", ");
        let on = at.with_files;
        self.bar(look)
            .pr(px(13.))
            .child(icon("undo", look.text_2))
            .child(
                div()
                    .id("files that go")
                    .flex_1()
                    .min_w_0()
                    .py(look.space(8.))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(10.))
                            .child(div().flex_none().child(label.clone()))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(look.size(12.))
                                    .text_color(look.text_3)
                                    .child(names.clone()),
                            ),
                    )
                    .when(at.commands, |words| {
                        words.child(
                            div()
                                .pt(px(2.))
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(tr!("Changes made by commands stay.")),
                        )
                    })
                    .when(count > 1, |words| words.tooltip(tip(names))),
            )
            .child(
                switch("files go", label, on, false, cx).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.desk.rewrite_files(!on);
                        this.settle(cx);
                        cx.notify();
                    },
                )),
            )
    }

    /// Messages that were taken back while nothing was sent instead.
    pub(super) fn taken_back(
        &self,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let before = self.desk.before().filter(|before| before.ix.is_none())?;
        if self.desk.rewriting().is_some() {
            return None;
        }
        let words = count!(
            before.messages,
            "{n} message taken back",
            "{n} messages taken back"
        );
        Some(
            self.bar(look)
                .child(icon("undo", look.text_2))
                .child(
                    div()
                        .id("taken back")
                        .role(Role::Status)
                        .named(words.clone())
                        .flex_1()
                        .min_w_0()
                        .child(words),
                )
                .when(self.desk.can_bring_back(), |row| {
                    row.child(
                        button("bring back", tr!("Bring back"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.bring_back(cx))),
                    )
                }),
        )
    }

    /// What each message takes of a request, largest first, and whether the model
    /// reads it.
    pub(super) fn message_list(&self, look: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let all = self.desk.sizes();
        if all.is_empty() {
            return None;
        }
        let most = all.iter().map(|one| one.tokens).max().unwrap_or(0).max(1);
        let read = all.iter().filter(|one| !one.left_out).count();
        let shows = if self.beside.all_messages { read } else { FEW };
        let hidden = read.saturating_sub(shows);
        let rows = all
            .iter()
            .enumerate()
            .filter(|(at, one)| one.left_out || *at < shows)
            .filter_map(|(_, one)| self.message_row(one, most, look, cx));
        let rows: Vec<_> = rows.collect();
        Some(
            div()
                .pt(look.space(24.))
                .child(
                    div()
                        .pb(look.space(6.))
                        .text_size(look.size(12.5))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(look.text_2)
                        .child(tr!("Messages")),
                )
                .children(rows)
                .when(hidden > 0, |list| {
                    list.child(div().pt(look.space(4.)).flex().child(
                        quiet("all messages", tr!("Show {hidden} more", hidden), cx).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.beside.all_messages = true;
                                cx.notify();
                            }),
                        ),
                    ))
                }),
        )
    }

    fn message_row(
        &self,
        one: &Taken,
        most: u64,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Stateful<Div>> {
        let (ix, left_out) = (one.ix, one.left_out);
        let turn = self.desk.turn(ix)?;
        let text = match turn.own {
            Some(own) => own.label().to_owned(),
            None => turn.prompt.lines().next().unwrap_or_default().to_owned(),
        };
        let size = if left_out {
            tr!("Left out").to_owned()
        } else {
            short(one.tokens)
        };
        let part = if left_out {
            0.
        } else {
            one.tokens as f32 / most as f32
        };
        let (hover, focus) = (look.hover, look.accent_ink);
        let can = self.desk.can_leave_out(ix);
        let (mark, label) = if left_out {
            ("eye-off", tr!("Include {text}", text))
        } else {
            ("eye", tr!("Leave out {text}", text))
        };
        Some(
            div()
                .id(("takes", ix))
                .role(Role::Button)
                .named(format!("{text}, {size}"))
                .tab_index(0)
                .relative()
                .h(look.space(36.))
                .ml(px(-8.))
                .pl(px(8.))
                .pr(px(2.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(look.round(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.chat.update(cx, |chat, cx| chat.go_to(ix, cx));
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(if left_out { look.text_3 } else { look.text })
                        .child(text),
                )
                .child(
                    div().flex_none().w(px(44.)).flex().justify_end().child(
                        div()
                            .h(px(4.))
                            .w(relative(part))
                            .when(part > 0., |bar| bar.min_w(px(2.)))
                            .rounded(px(2.))
                            .bg(look.parts[0]),
                    ),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(52.))
                        .flex()
                        .justify_end()
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .child(size),
                )
                .child(
                    icon_button(("reads", ix), mark, label, cx)
                        .size(look.space(26.))
                        .when(!can, |button| button.opacity(0.4).cursor_default())
                        .when(can, |button| {
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.desk.leave_out(ix, !left_out);
                                this.settle(cx);
                                cx.notify();
                            }))
                        }),
                ),
        )
    }
}
