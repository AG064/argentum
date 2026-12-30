// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! General and the pages inside it, and paired devices.

use argentum_view::say;
use argentum_view::{
    domain::{AppCommand, imports::ImportItemView},
    forms::Form,
    jobs::{Job, Pairing, Update},
    settings::{By, Place, REMOVES_FOLDER},
};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, IntoElement, SharedString, div, prelude::*, px,
};

use super::{Asked, Settings, SettingsEvent, allow::Question};
use crate::{
    icons::{icon, icon_at, logo},
    kit::{live_dot, main_button, name, row, switch},
    theme::theme,
};

const SOURCE: &str = "https://github.com/AG064/argentum";
const VERSION: &str = concat!("Argentum ", env!("CARGO_PKG_VERSION"));

/// What kind of thing another app had.
fn kind(item: &ImportItemView) -> &'static str {
    match item.kind.as_str() {
        "instructions" => tr!("Instructions"),
        "mcp_server" => tr!("MCP server"),
        "skill" => tr!("Skill"),
        _ => tr!("Command"),
    }
}

impl Settings {
    pub(super) fn general(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let update = self.update_row(cx);
        let count = self.book.changes().len();
        let here = self.known.projects.iter().find(|project| project.current);
        let project = here.map(|project| project.name.clone().into());
        let language = self.setting_row("look.language", cx);
        vec![
            self.section("", vec![update], cx),
            self.section("", language.into_iter().collect(), cx),
            self.section(
                "",
                vec![
                    self.go(None, tr!("Projects"), project, Place::Projects, cx),
                    self.go(
                        None,
                        tr!("Bring in from another app"),
                        None,
                        Place::BringIn,
                        cx,
                    ),
                    self.opens(None, tr!("Set up again").into(), None, cx, |this, _, cx| {
                        this.set_up_again(cx)
                    }),
                ],
                cx,
            ),
            self.section(
                "",
                vec![
                    self.go(
                        None,
                        tr!("Recent changes"),
                        Some(say::holds(Place::Changes, count).into()),
                        Place::Changes,
                        cx,
                    ),
                    self.go(None, tr!("Diagnostics"), None, Place::Diagnostics, cx),
                ],
                cx,
            ),
            self.section(
                "",
                vec![
                    self.link(
                        tr!("Help"),
                        concat!("https://github.com/AG064/argentum", "#readme"),
                        cx,
                    ),
                    self.link(
                        tr!("Report a problem"),
                        argentum_platform::issue_report_url(
                            env!("CARGO_PKG_VERSION"),
                            std::env::consts::OS,
                        ),
                        cx,
                    ),
                    self.go(None, tr!("About"), None, Place::About, cx),
                ],
                cx,
            ),
        ]
    }

    fn update_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let says = |text: SharedString| {
            div()
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(text)
        };
        let (detail, control): (Option<SharedString>, AnyElement) = match &self.known.update {
            Update::Unknown => (
                None,
                self.press("check", tr!("Check for updates"), cx, |this, _, cx| {
                    this.job(Job::CheckUpdate, cx)
                }),
            ),
            Update::Checking => (None, says(tr!("Checking").into()).into_any_element()),
            Update::Current => (
                None,
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(icon_at("check", px(14.), look.text_2))
                    .child(says(tr!("Up to date").into()))
                    .into_any_element(),
            ),
            Update::Found {
                version,
                page,
                by_hand,
            } => {
                let detail = match by_hand {
                    Some(why) => tr!("Version {version} is there. {why}", version, why),
                    None => tr!("Version {version} is there", version),
                };
                let (notes, by_hand) = (page.clone(), by_hand.is_some());
                let more = self.quiet("new", tr!("What is new"), cx, move |_, _, cx| {
                    cx.open_url(&notes)
                });
                let page = page.clone();
                let label = if by_hand {
                    tr!("Open the page")
                } else {
                    tr!("Download")
                };
                let get = self.press("get", label, cx, move |this, _, cx| {
                    if by_hand {
                        cx.open_url(&page);
                    } else {
                        this.job(Job::GetUpdate, cx);
                    }
                });
                let end = div().flex().items_center().gap(px(6.));
                (
                    Some(detail.into()),
                    end.child(more).child(get).into_any_element(),
                )
            }
            Update::Loading(percent) => (
                None,
                says(tr!("Downloading, {percent}%", percent).into()).into_any_element(),
            ),
            Update::Ready(version) => (
                Some(tr!("Version {version} is ready", version).into()),
                main_button("install", tr!("Restart and update"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.job(Job::InstallUpdate, cx)))
                    .into_any_element(),
            ),
            Update::Installed => (None, says(tr!("Restarting").into()).into_any_element()),
            Update::Failed(why) => (
                Some(why.clone().into()),
                self.press("check", tr!("Try again"), cx, |this, _, cx| {
                    this.job(Job::CheckUpdate, cx)
                }),
            ),
        };
        row(name(VERSION, detail, cx), control, cx).into_any_element()
    }

    pub(super) fn projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows: Vec<AnyElement> = self
            .known
            .projects
            .iter()
            .map(|project| {
                let (called, folder) = (project.name.clone(), project.workspace_root.clone());
                let end = if project.current {
                    div()
                        .text_size(look.size(13.))
                        .text_color(look.text_3)
                        .child(tr!("Current"))
                        .into_any_element()
                } else {
                    let (root, gone) = (folder.clone(), called.clone());
                    let open = folder.clone();
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(self.press(
                            format!("open {folder}"),
                            tr!("Open"),
                            cx,
                            move |_, _, cx| {
                                cx.emit(SettingsEvent::Project(Some(open.clone().into())));
                            },
                        ))
                        .child(self.bin(
                            format!("forget {folder}"),
                            tr!("Remove {called} from the list", called),
                            cx,
                            move |this, _, cx| {
                                let listed = |listed| AppCommand::SetProjectListed {
                                    workspace_root: root.clone(),
                                    listed,
                                };
                                let text = tr!("{name} removed from the list", name = gone);
                                this.remove(text, listed(false), listed(true), cx);
                            },
                        ))
                        .into_any_element()
                };
                row(name(called, Some(folder.into()), cx), end, cx).into_any_element()
            })
            .collect();
        rows.push(
            self.pressable(tr!("Open a folder").into(), cx, |_, _, cx| {
                cx.emit(SettingsEvent::Project(None));
            })
            .text_color(look.text_2)
            .child(icon("plus", look.text_2))
            .child(tr!("Open a folder"))
            .into_any_element(),
        );
        let mut sections = vec![self.section("", rows, cx)];
        sections.extend(self.worktrees(cx));
        sections
    }

    /// Whether new chats get one, and the chats that work in one.
    fn worktrees(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let known = self.known.worktrees.iter().flat_map(|all| &all.chats);
        let made: Vec<_> = known
            .filter_map(|chat| Some((chat.session_id, &chat.title, chat.made.as_ref()?)))
            .collect();
        let mut sections = Vec::new();
        if let Some(Asked::RemoveWorktree(chat)) = self.asked
            && let Some((_, title, _)) = made.iter().find(|(id, ..)| *id == chat)
        {
            sections.push(self.asks(
                Question {
                    title: tr!("Remove the folder of {title}?", title).into(),
                    command: None,
                    facts: Vec::new(),
                    text: say::look(REMOVES_FOLDER).into(),
                    yes: tr!("Remove"),
                },
                cx,
                move |this, cx| {
                    this.asked = None;
                    this.command(AppCommand::RemoveWorktree { session_id: chat }, cx);
                    cx.notify();
                },
            ));
        }
        let rows: Vec<_> =
            made.into_iter()
                .map(|(chat, title, made)| {
                    let about = match made.away {
                        true => tr!("{branch}, folder removed", branch = made.branch),
                        false => made.branch.clone(),
                    };
                    let open = self.press(
                        format!("open chat {chat}"),
                        tr!("Open"),
                        cx,
                        move |_, _, cx| {
                            cx.emit(SettingsEvent::Chat(chat));
                        },
                    );
                    let end = div().flex().items_center().gap(px(6.)).child(open).when(
                        !made.away,
                        |end| {
                            let label = tr!("Remove the folder of {title}", title);
                            let id = format!("remove worktree {chat}");
                            end.child(self.bin(id, label, cx, move |this, _, cx| {
                                this.asked = Some(Asked::RemoveWorktree(chat));
                                cx.notify();
                            }))
                        },
                    );
                    row(name(title.clone(), Some(about.into()), cx), end, cx).into_any_element()
                })
                .collect();
        sections.extend(self.group(Place::Projects, said!("Worktrees"), rows, cx));
        sections
    }

    pub(super) fn bring_in(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let Some(imports) = &self.known.imports else {
            return vec![
                div()
                    .pt(look.space(20.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .text_size(look.size(13.5))
                    .text_color(look.text_3)
                    .child(live_dot("looking", cx))
                    .child(tr!("Looking for other apps"))
                    .into_any_element(),
            ];
        };
        let mut apps: Vec<&'static str> = Vec::new();
        for item in &imports.items {
            if !apps.contains(&say::look(item.origin.label())) {
                apps.push(say::look(item.origin.label()));
            }
        }
        let mut sections: Vec<AnyElement> = Vec::new();
        if apps.is_empty() {
            sections.push(self.nothing(tr!("Nothing to bring in"), cx));
        }
        for app in apps {
            let items = imports
                .items
                .iter()
                .filter(|one| say::look(one.origin.label()) == app);
            let rows = items
                .map(|item| {
                    let result = imports.results.iter().find(|one| one.id == item.id);
                    self.import_row(item, result.map(|one| (one.imported, &one.detail)), cx)
                })
                .collect();
            sections.push(self.section(app, rows, cx));
        }
        for problem in &imports.problems {
            sections.push(
                div()
                    .pt(look.space(10.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(problem.clone())
                    .into_any_element(),
            );
        }
        let ids = self.to_bring();
        if !ids.is_empty() {
            let label = count!(ids.len(), "Bring in {n}", "Bring in {n}");
            sections.push(
                div()
                    .pt(look.space(18.))
                    .flex()
                    .justify_end()
                    .child(main_button("bring", label, cx).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let ids = ids.clone();
                            this.command(AppCommand::ImportItems { ids }, cx);
                        },
                    )))
                    .into_any_element(),
            );
        }
        sections
    }

    /// Everything that can be brought in and was not turned off.
    fn to_bring(&self) -> Vec<String> {
        let imports = self.known.imports.iter();
        imports
            .flat_map(|imports| {
                let done = |id: &str| {
                    imports
                        .results
                        .iter()
                        .any(|one| one.id == id && one.imported)
                };
                let items = imports.items.iter();
                items.filter(move |item| item.importable && !done(&item.id))
            })
            .map(|item| item.id.clone())
            .filter(|id| !self.left_out.contains(id))
            .collect()
    }

    fn import_row(
        &self,
        item: &ImportItemView,
        result: Option<(bool, &String)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let detail = match (result, &item.conflict) {
            (Some((false, why)), _) => why.clone(),
            (_, Some(conflict)) => conflict.clone(),
            _ if !item.dropped.is_empty() => {
                tr!(
                    "{kind}, without {parts}",
                    kind = kind(item),
                    parts = item.dropped.join(", ")
                )
            }
            _ => kind(item).to_owned(),
        };
        let end = if result.is_some_and(|(imported, _)| imported) {
            icon("check", look.text_2).into_any_element()
        } else if item.importable {
            let id = item.id.clone();
            let mark = SharedString::from(format!("import {id}"));
            let moved = self.moved.as_ref() == Some(&mark);
            let on = !self.left_out.contains(&id);
            switch(mark.clone(), item.name.clone(), on, moved, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.left_out.remove(&id) {
                        this.left_out.insert(id.clone());
                    }
                    this.moved = Some(mark.clone());
                    cx.notify();
                }))
                .into_any_element()
        } else {
            div().into_any_element()
        };
        row(name(item.name.clone(), Some(detail.into()), cx), end, cx).into_any_element()
    }

    pub(super) fn changes(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let changes = self.book.changes();
        if changes.is_empty() {
            return vec![self.nothing(tr!("No changes"), cx)];
        }
        let rows = changes
            .iter()
            .enumerate()
            .rev()
            .map(|(ix, change)| {
                let who = match change.by {
                    By::Owner => tr!("You"),
                    By::Agent => tr!("Argentum"),
                    By::Elsewhere => tr!("Another window"),
                };
                let values = div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(change.from())
                    .child(icon_at("chevron-right", px(11.), look.text_3))
                    .child(div().text_color(look.text_2).child(change.to()));
                row(
                    div()
                        .child(name(change.what(), None, cx))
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
                        .child(self.press(
                            format!("undo {ix}"),
                            tr!("Undo"),
                            cx,
                            move |this, _, cx| {
                                if this.book.undo(ix).is_err() {
                                    this.say(tr!("Text would be hard to read"), false, cx);
                                }
                                this.apply(cx);
                                cx.notify();
                            },
                        )),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        vec![self.section("", rows, cx)]
    }

    fn facts(&self) -> Vec<(String, String)> {
        let version = (tr!("Version").to_owned(), VERSION.to_owned());
        std::iter::once(version)
            .chain(self.known.facts.iter().cloned())
            .collect()
    }

    pub(super) fn diagnostics(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let facts = self.facts();
        let rows = facts
            .iter()
            .map(|(label, value)| self.fact(label.clone(), value.clone(), cx))
            .collect();
        vec![
            self.section("", rows, cx),
            self.section(
                "",
                vec![
                    row(
                        name(tr!("These details"), None, cx),
                        self.press("copy facts", tr!("Copy"), cx, |this, _, cx| {
                            let lines = this.facts().into_iter();
                            let text = lines
                                .map(|(label, value)| format!("{label}: {value}"))
                                .collect::<Vec<_>>()
                                .join("\n");
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            this.say(tr!("Copied"), false, cx);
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
                                .child(VERSION),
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
                    self.link(tr!("Source code"), SOURCE, cx),
                    self.link(
                        tr!("License"),
                        concat!("https://github.com/AG064/argentum", "/blob/main/LICENSE"),
                        cx,
                    ),
                    self.link(
                        tr!("Third-party notices"),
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
        let mut sections = Vec::new();
        if let Pairing::Compare { number, other } = &self.known.pairing {
            let device = other.clone();
            let mut number = number.clone();
            if number.len() == 6 {
                number.insert(3, ' ');
            }
            sections.push(
                self.asks(
                    Question {
                        title: tr!("Does the other device show {number}?", number).into(),
                        command: None,
                        facts: Vec::new(),
                        text: tr!(
                            "A paired device can read and steer your chats. Only go on when both \
                           numbers are the same."
                        )
                        .into(),
                        yes: tr!("They are the same"),
                    },
                    cx,
                    move |this, cx| {
                        let name = device.clone();
                        this.job(Job::KeepDevice { name }, cx);
                    },
                ),
            );
        }
        let mut rows: Vec<AnyElement> = self
            .known
            .paired()
            .iter()
            .map(|device| {
                let id = device.id.clone();
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(13.))
                        .child(icon("phone", look.text_2))
                        .child(name(device.name.clone(), None, cx))
                        .into_any_element(),
                    self.press(
                        format!("forget {id}"),
                        tr!("Forget"),
                        cx,
                        move |this, _, cx| {
                            this.job(Job::ForgetDevice { id: id.clone() }, cx);
                        },
                    ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        match &self.known.pairing {
            Pairing::Waiting(address) => rows.push(
                div()
                    .p(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex_1()
                            .child(name(
                                tr!("On the other device, open Devices and enter"),
                                None,
                                cx,
                            ))
                            .child(
                                div()
                                    .pt(px(4.))
                                    .font_family(look.mono.clone())
                                    .font_weight(look.mono_weight)
                                    .text_size(look.size(17.))
                                    .child(address.clone()),
                            ),
                    )
                    .child(
                        self.press("stop pairing", tr!("Cancel"), cx, |this, _, cx| {
                            this.close_form(cx);
                        }),
                    )
                    .into_any_element(),
            ),
            Pairing::Connecting => rows.push(
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(live_dot("connecting", cx))
                        .child(name(tr!("Connecting"), None, cx))
                        .into_any_element(),
                    self.press("stop pairing", tr!("Cancel"), cx, |this, _, cx| {
                        this.close_form(cx);
                    }),
                    cx,
                )
                .into_any_element(),
            ),
            Pairing::Compare { .. } => {}
            Pairing::Idle | Pairing::Failed(_) => {
                if let Pairing::Failed(why) = &self.known.pairing {
                    rows.push(
                        self.line(why.clone().into(), cx)
                            .text_color(look.danger)
                            .into_any_element(),
                    );
                }
                rows.push(
                    self.pressable(tr!("Pair a device").into(), cx, |this, _, cx| {
                        this.job(Job::WaitForDevice, cx);
                    })
                    .text_color(look.text_2)
                    .child(icon("plus", look.text_2))
                    .child(tr!("Pair a device"))
                    .into_any_element(),
                );
                rows.extend(self.adding(Form::Pair, tr!("Enter another device's address"), cx));
            }
        }
        sections.push(self.section("", rows, cx));
        let address = self
            .known
            .open_at()
            .map(|address| self.fact(tr!("Address"), address.to_owned(), cx));
        sections.extend(self.group(Place::Devices, "", address.into_iter().collect(), cx));
        sections
    }

    /// An empty page says so and nothing more.
    pub(super) fn nothing(&self, text: impl Into<SharedString>, cx: &Context<Self>) -> AnyElement {
        let look = theme(cx);
        div()
            .pt(look.space(20.))
            .text_size(look.size(13.5))
            .text_color(look.text_3)
            .child(text.into())
            .into_any_element()
    }
}
