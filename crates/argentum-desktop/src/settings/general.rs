// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! General and the pages inside it, and paired devices.

use argentum_view::settings::{By, Place};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px,
};

use super::Settings;
use crate::{
    icons::{icon, icon_at, logo},
    kit::{main_button, name, row, switch},
    theme::theme,
};

const SOURCE: &str = "https://github.com/AG064/argentum";
const FACTS: [(&str, &str); 4] = [
    ("Version", concat!("Argentum ", env!("CARGO_PKG_VERSION"))),
    ("Started in", "0.1 s"),
    ("Memory in use", "98 MB"),
    ("Drawn with", "Direct3D 11"),
];

impl Settings {
    pub(super) fn general(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let update = row(
            name(FACTS[0].1, None, cx),
            if self.checked {
                let look = theme(cx);
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(look.size(13.))
                    .text_color(look.text_2)
                    .child(icon_at("check", px(14.), look.text_2))
                    .child("Up to date")
                    .into_any_element()
            } else {
                self.press("check", "Check for updates", cx, |this, _, cx| {
                    this.checked = true;
                    cx.notify();
                })
            },
            cx,
        )
        .into_any_element();
        let count = self.book.changes().len();
        let project = self.data.projects.first().map(|project| project.0.into());
        vec![
            self.section("", vec![update], cx),
            self.section(
                "",
                vec![
                    self.go(None, "Projects", project, Place::Projects, cx),
                    self.go(None, "Bring in from another app", None, Place::BringIn, cx),
                ],
                cx,
            ),
            self.section(
                "",
                vec![
                    self.go(
                        None,
                        "Recent changes",
                        (count > 0).then(|| count.to_string().into()),
                        Place::Changes,
                        cx,
                    ),
                    self.go(None, "Diagnostics", None, Place::Diagnostics, cx),
                ],
                cx,
            ),
            self.section(
                "",
                vec![
                    self.link(
                        "Help",
                        concat!("https://github.com/AG064/argentum", "#readme"),
                        cx,
                    ),
                    self.link(
                        "Report a problem",
                        concat!("https://github.com/AG064/argentum", "/issues/new/choose"),
                        cx,
                    ),
                    self.go(None, "About", None, Place::About, cx),
                ],
                cx,
            ),
        ]
    }

    pub(super) fn projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let rows = self
            .data
            .projects
            .iter()
            .enumerate()
            .map(|(ix, (project, folder))| {
                let project = *project;
                let end = if ix == 0 {
                    div()
                        .text_size(look.size(13.))
                        .text_color(look.text_3)
                        .child("Current")
                        .into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.press(
                            format!("open {project}"),
                            "Open",
                            cx,
                            move |this, _, cx| {
                                let projects = &mut this.data.edit().projects;
                                let project = projects.remove(ix);
                                projects.insert(0, project);
                                cx.notify();
                            },
                        ))
                        .child(self.bin(
                            format!("forget {project}"),
                            format!("Remove {project} from the list"),
                            cx,
                            move |this, _, cx| {
                                this.remove(
                                    format!("{project} removed from the list"),
                                    cx,
                                    |data| {
                                        data.projects.remove(ix);
                                    },
                                );
                            },
                        ))
                        .into_any_element()
                };
                row(name(project, Some((*folder).into()), cx), end, cx).into_any_element()
            })
            .collect();
        vec![self.section("", rows, cx)]
    }

    pub(super) fn bring_in(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut apps: Vec<&'static str> = Vec::new();
        for one in &self.data.imports {
            if !apps.contains(&one.app) {
                apps.push(one.app);
            }
        }
        if apps.is_empty() {
            return vec![self.nothing("Nothing left to bring in", cx)];
        }
        let mut sections: Vec<AnyElement> = apps
            .into_iter()
            .map(|app| {
                let rows = self
                    .data
                    .imports
                    .iter()
                    .enumerate()
                    .filter(|(_, one)| one.app == app)
                    .map(|(ix, one)| {
                        let id = SharedString::from(format!("{app} {}", one.what));
                        let moved = self.moved.as_ref() == Some(&id);
                        let key = id.clone();
                        row(
                            name(one.what, None, cx),
                            switch(id.clone(), id, one.on, moved, cx).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    let one = &mut this.data.edit().imports[ix];
                                    one.on = !one.on;
                                    this.moved = Some(key.clone());
                                    cx.notify();
                                },
                            )),
                            cx,
                        )
                        .into_any_element()
                    })
                    .collect();
                self.section(app, rows, cx)
            })
            .collect();
        let chosen = self.data.imports.iter().filter(|one| one.on).count();
        if chosen > 0 {
            let look = theme(cx).clone();
            sections.push(
                div()
                    .pt(look.space(18.))
                    .flex()
                    .justify_end()
                    .child(main_button("bring", "Bring in", cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.remove("Added, turned off", cx, |data| {
                                data.imports.retain(|one| !one.on);
                            });
                        },
                    )))
                    .into_any_element(),
            );
        }
        sections
    }

    pub(super) fn changes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let changes = self.book.changes();
        if changes.is_empty() {
            return vec![self.nothing("No changes", cx)];
        }
        let rows = changes
            .iter()
            .enumerate()
            .rev()
            .map(|(ix, change)| {
                let who = match change.by {
                    By::Owner => "You",
                    By::Agent => "Argentum",
                };
                let values = div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(change.from.clone())
                    .child(icon_at("chevron-right", px(11.), look.text_3))
                    .child(div().text_color(look.text_2).child(change.to.clone()));
                row(
                    div()
                        .child(name(change.what.clone(), None, cx))
                        .child(values)
                        .into_any_element(),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(
                            div()
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(who),
                        )
                        .child(
                            self.press(format!("undo {ix}"), "Undo", cx, move |this, _, cx| {
                                if this.book.undo(ix).is_err() {
                                    this.say("Text would be hard to read", false, cx);
                                }
                                this.apply(cx);
                                cx.notify();
                            }),
                        ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        vec![self.section("", rows, cx)]
    }

    pub(super) fn diagnostics(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let facts = FACTS
            .iter()
            .map(|(label, value)| self.fact(*label, *value, cx))
            .collect();
        vec![
            self.section("", facts, cx),
            self.section(
                "",
                vec![
                    row(
                        name("These details", None, cx),
                        self.press("copy facts", "Copy", cx, |this, _, cx| {
                            let text = FACTS
                                .map(|(label, value)| format!("{label}: {value}"))
                                .join("\n");
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.say("Copied", false, cx);
                        }),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ),
        ]
    }

    pub(super) fn about(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        vec![
            div()
                .pt(look.space(26.))
                .pb(look.space(6.))
                .flex()
                .items_center()
                .gap(px(18.))
                .child(logo(px(64.)))
                .child(
                    div()
                        .child(
                            div()
                                .text_size(look.size(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(FACTS[0].1),
                        )
                        .child(
                            div()
                                .text_size(look.size(12.5))
                                .text_color(look.text_3)
                                .child("\u{a9} 2026 AG064, AGPL-3.0"),
                        ),
                )
                .into_any_element(),
            self.section(
                "",
                vec![
                    self.link("Source code", SOURCE, cx),
                    self.link(
                        "License",
                        concat!("https://github.com/AG064/argentum", "/blob/main/LICENSE"),
                        cx,
                    ),
                    self.link(
                        "Third-party notices",
                        concat!(
                            "https://github.com/AG064/argentum",
                            "/blob/main/THIRD_PARTY_NOTICES.md"
                        ),
                        cx,
                    ),
                ],
                cx,
            ),
        ]
    }

    pub(super) fn devices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows: Vec<AnyElement> = self
            .data
            .devices
            .iter()
            .enumerate()
            .map(|(ix, (device, seen))| {
                let device = *device;
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(13.))
                        .child(icon("phone", look.text_2))
                        .child(name(device, Some((*seen).into()), cx))
                        .into_any_element(),
                    self.press(
                        format!("forget {device}"),
                        "Forget",
                        cx,
                        move |this, _, cx| {
                            this.remove(format!("{device} forgotten"), cx, |data| {
                                data.devices.remove(ix);
                            });
                        },
                    ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        rows.push(if self.pairing {
            div()
                .p(px(16.))
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .flex_1()
                        .child(name("On the phone, open Devices and enter", None, cx))
                        .child(
                            div()
                                .pt(px(4.))
                                .font_family(look.mono.clone())
                                .font_weight(look.mono_weight)
                                .text_size(look.size(17.))
                                .child("192.168.1.20:47600"),
                        ),
                )
                .child(self.press("stop pairing", "Cancel", cx, |this, _, cx| {
                    this.pairing = false;
                    cx.notify();
                }))
                .into_any_element()
        } else {
            self.pressable("Pair a phone".into(), cx, |this, _, cx| {
                this.pairing = true;
                cx.notify();
            })
            .text_color(look.text_2)
            .child(icon("plus", look.text_2))
            .child("Pair a phone")
            .into_any_element()
        });
        let mut sections = vec![self.section("", rows, cx)];
        sections.extend(self.group(Place::Devices, "", Vec::new(), cx));
        sections
    }

    /// An empty page says so and nothing more.
    pub(super) fn nothing(&self, text: &'static str, cx: &Context<Self>) -> AnyElement {
        let look = theme(cx);
        div()
            .pt(look.space(20.))
            .text_size(look.size(13.5))
            .text_color(look.text_3)
            .child(text)
            .into_any_element()
    }
}
