// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Agent: what it is told, what it remembers and how it checks its work.

use argentum_view::settings::Place;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, relative};

use super::{Asked, Key, Settings};
use crate::{
    icons::icon_at,
    kit::{input, name, row},
    theme::theme,
};

const INSTRUCTIONS: [(&str, &str); 2] = [
    ("AGENTS.md", "argentum"),
    ("AGENTS.md", "argentum\\crates\\argentum-store"),
];

impl Settings {
    pub(super) fn agent(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = |number: usize| (number > 0).then(|| SharedString::from(number.to_string()));
        let mut rows = vec![
            self.go(
                None,
                "Instructions",
                count(INSTRUCTIONS.len()),
                Place::Instructions,
                cx,
            ),
            self.go(
                None,
                "Memory",
                count(self.data.memory.len()),
                Place::Memory,
                cx,
            ),
            self.go(
                None,
                "Corrections",
                count(self.data.corrections.len()),
                Place::Corrections,
                cx,
            ),
            self.go(
                None,
                "Checks",
                count(self.data.checks.len()),
                Place::Checks,
                cx,
            ),
        ];
        if self.book.has_place(Place::Voice) {
            let voice = self.book.get("voice.name").word().to_owned();
            rows.push(self.go(None, "Voice", Some(voice.into()), Place::Voice, cx));
        }
        let mut sections = vec![self.section("", rows, cx)];
        sections.extend(self.group(Place::Agent, "Web", Vec::new(), cx));
        sections
    }

    pub(super) fn instructions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = INSTRUCTIONS
            .iter()
            .enumerate()
            .map(|(ix, (file, folder))| {
                row(
                    name(*file, Some((*folder).into()), cx),
                    self.press(format!("open {ix}"), "Open", cx, move |this, _, cx| {
                        this.say(format!("Opened {}", INSTRUCTIONS[ix].0), false, cx);
                    }),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        vec![self.section("", rows, cx)]
    }

    pub(super) fn memory(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = vec![self.adding(
            Key::NewMemory,
            "Add a memory",
            self.is_typing(Key::NewMemory),
            cx,
        )];
        for (ix, memory) in self.data.memory.iter().enumerate() {
            let key = Key::Memory(ix);
            if let Some(field) = self.is_typing(key) {
                rows.push(
                    div()
                        .min_h(look.space(50.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .child(
                            input(&look)
                                .flex_1()
                                .min_w_0()
                                .border_color(look.silver)
                                .child(field.clone()),
                        )
                        .into_any_element(),
                );
                continue;
            }
            rows.push(
                self.line(memory.clone().into(), cx)
                    .child(self.pen(key, format!("Edit: {memory}"), cx))
                    .child(self.bin(
                        format!("memory {ix}"),
                        format!("Forget: {memory}"),
                        cx,
                        move |this, _, cx| {
                            this.remove("Forgotten", cx, |data| {
                                data.memory.remove(ix);
                            });
                        },
                    ))
                    .into_any_element(),
            );
        }
        vec![self.section("", rows, cx)]
    }

    /// A sentence with buttons after it.
    fn line(&self, text: SharedString, cx: &Context<Self>) -> gpui::Div {
        let look = theme(cx);
        div()
            .w_full()
            .min_h(look.space(50.))
            .pl(px(16.))
            .pr(px(10.))
            .py(look.space(9.))
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(10.))
                    .text_size(look.size(13.5))
                    .line_height(relative(1.45))
                    .child(text),
            )
    }

    pub(super) fn corrections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = vec![self.adding(
            Key::NewCorrection,
            "Add a correction",
            self.is_typing(Key::NewCorrection),
            cx,
        )];
        for (ix, correction) in self.data.corrections.iter().enumerate() {
            rows.push(
                self.line(correction.clone().into(), cx)
                    .child(self.bin(
                        format!("correction {ix}"),
                        format!("Remove: {correction}"),
                        cx,
                        move |this, _, cx| {
                            this.remove("Correction removed", cx, |data| {
                                data.corrections.remove(ix);
                            });
                        },
                    ))
                    .into_any_element(),
            );
        }
        let mut sections = vec![self.section("", rows, cx)];
        let version = self.data.version;
        let mut learned = Vec::new();
        if !self.data.corrections.is_empty() {
            learned.push(
                row(
                    name(
                        "Write better instructions from these",
                        Some("Up to 24 requests to DeepSeek V4.1 Flash".into()),
                        cx,
                    ),
                    self.press("compare", "Compare", cx, |this, _, cx| {
                        this.data.edit().version += 1;
                        this.say("New instructions are in use", false, cx);
                        cx.notify();
                    }),
                    cx,
                )
                .into_any_element(),
            );
        }
        learned.push(
            row(
                name(format!("Instructions, version {version}"), None, cx),
                if version > 1 {
                    self.press("older", "Go back", cx, |this, _, cx| {
                        this.data.edit().version -= 1;
                        cx.notify();
                    })
                } else {
                    div().into_any_element()
                },
                cx,
            )
            .into_any_element(),
        );
        sections.push(self.section("", learned, cx));
        sections
    }

    pub(super) fn checks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut sections = Vec::new();
        let rows = self
            .data
            .checks
            .iter()
            .enumerate()
            .map(|(ix, check)| {
                let command = check.command;
                let label = div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .child(icon_at("terminal", px(15.), look.text_3))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(look.mono.clone())
                            .font_weight(look.mono_weight)
                            .text_size(look.size(13.))
                            .child(command),
                    )
                    .into_any_element();
                let control = if check.approved {
                    self.bin(
                        format!("check {ix}"),
                        format!("Remove {command}"),
                        cx,
                        move |this, _, cx| {
                            this.remove("Check removed", cx, |data| {
                                data.checks[ix].approved = false;
                            });
                        },
                    )
                } else {
                    self.press(format!("approve {ix}"), "Review", cx, move |this, _, cx| {
                        this.asked = Some(Asked::Check(ix));
                        cx.notify();
                    })
                };
                row(label, control, cx).into_any_element()
            })
            .collect();
        sections.push(self.section("", rows, cx));
        if let Some(Asked::Check(ix)) = self.asked {
            sections.push(self.asks(
                "Use this check?",
                Some(self.data.checks[ix].command),
                "Runs in A:\\projects\\argentum without asking again",
                "Use it",
                cx,
                move |this, cx| {
                    this.data.edit().checks[ix].approved = true;
                    this.asked = None;
                    cx.notify();
                },
            ));
        }
        sections
    }
}
