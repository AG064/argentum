// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Permissions: what each mode lets happen, every tool, and what was always allowed.

use argentum_view::{
    access::{Access, Area, Mode},
    approvals::{Allowed, Filter, Kind, Line, ago, groups},
    settings::Place,
};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Role, SharedString, Window, div, prelude::*, px,
};

use super::{Asked, Settings};
use crate::{
    icons::icon_at,
    kit::{Named, Segments, icon_button, input, name, panel, row, segments, switch},
    shell::narrow,
    theme::{theme, trust},
};

impl Settings {
    pub(super) fn permissions(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let small = narrow(window);
        let mut sections = vec![
            div()
                .pt(look.space(20.))
                .child(panel(vec![self.table(small, cx)], cx))
                .into_any_element(),
        ];
        if let Some(Asked::Mode(mode)) = self.asked {
            sections.push(self.asks(
                match mode {
                    Mode::Developer => "Turn on Developer?",
                    _ => "Turn on Full access?",
                },
                None,
                match mode {
                    Mode::Developer => {
                        "Commands, network and other apps run without asking. Files stay in the project."
                    }
                    _ => "Commands, network and other apps run without asking, on the whole computer.",
                },
                "Turn on",
                cx,
                move |this, cx| this.set_mode(mode, cx),
            ));
        }
        if self.is_custom() {
            let many = self.data.switched.len();
            let from = self.data.mode;
            let differs = if many == 1 {
                format!("1 tool differs from {}", from.label())
            } else {
                format!("{many} tools differ from {}", from.label())
            };
            sections.push(self.section(
                "",
                vec![
                    row(
                        name("Custom", Some(differs.into()), cx),
                        self.press("as mode", "Undo", cx, move |this, _, cx| {
                            this.set_mode(from, cx)
                        }),
                        cx,
                    )
                    .into_any_element(),
                ],
                cx,
            ));
        }
        let folded = "more modes";
        let more =
            self.unfolded.iter().any(|name| name == folded) || Mode::MORE.contains(&self.data.mode);
        let mut modes = vec![
            self.pressable("More modes".into(), cx, move |this, _, cx| {
                this.fold(folded, cx)
            })
            .aria_expanded(more)
            .child(div().flex_1().child("More modes"))
            .child(icon_at(
                if more {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                px(14.),
                look.text_3,
            ))
            .into_any_element(),
        ];
        if more {
            modes.extend(Mode::MORE.into_iter().map(|mode| {
                let chosen = self.data.mode == mode;
                self.pressable(mode.label().into(), cx, move |this, _, cx| {
                    this.choose(mode, cx)
                })
                .role(Role::RadioButton)
                .aria_toggled(chosen.into())
                .child(
                    div()
                        .flex_1()
                        .child(name(mode.label(), Some(mode.line().into()), cx)),
                )
                .when(chosen, |row| {
                    row.child(icon_at("check", px(16.), look.text))
                })
                .into_any_element()
            }));
        }
        sections.push(self.section("", modes, cx));
        let allowed = self.data.allowed.len();
        sections.push(self.section(
            "",
            vec![
                self.go(
                    None,
                    "Always allowed",
                    Some(if allowed == 0 {
                        "None".into()
                    } else {
                        allowed.to_string().into()
                    }),
                    Place::Approvals,
                    cx,
                ),
                self.go(
                    None,
                    "Every tool",
                    Some(self.tools_count().into()),
                    Place::Tools,
                    cx,
                ),
            ],
            cx,
        ));
        sections
    }

    /// The two modes that ask nothing need a clear yes.
    fn choose(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if mode == self.data.mode && !self.is_custom() {
            return;
        }
        if matches!(mode, Mode::FullAccess | Mode::Developer) {
            self.asked = Some(Asked::Mode(mode));
            cx.notify();
        } else {
            self.set_mode(mode, cx);
        }
    }

    /// Four modes side by side, from careful to free.
    fn table(&self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let head = look.space(44.);
        let height = look.space(38.);
        let labels = div()
            .flex_none()
            .w(px(if small { 116. } else { 176. }))
            .pt(head)
            .children(Area::ALL.map(|area| {
                div()
                    .h(height)
                    .px(px(if small { 10. } else { 16. }))
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(look.line)
                    .text_size(look.size(if small { 12. } else { 13.5 }))
                    .child(area.label())
            }));
        let modes = Mode::SCALE.map(|mode| {
            let chosen = self.data.mode == mode;
            let (hover, focus) = (look.hover, look.accent_ink);
            let says = Area::ALL
                .map(|area| format!("{}: {}", area.label(), mode.access(area).label()))
                .join(", ");
            div()
                .id(mode.id())
                .role(Role::RadioButton)
                .named(mode.label())
                .aria_description(says)
                .aria_toggled(chosen.into())
                .tab_index(0)
                .flex_1()
                .min_w_0()
                .cursor_pointer()
                .when(mode == Mode::FullAccess, |column| {
                    column.rounded_r(look.round(11.))
                })
                .when(chosen, |column| column.bg(look.pressed))
                .when(!chosen, |column| column.hover(move |style| style.bg(hover)))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(
                    div()
                        .h(head)
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap(px(6.))
                        .whitespace_nowrap()
                        .text_size(look.size(if small { 11.5 } else { 13.5 }))
                        .font_weight(if chosen {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if chosen { look.text } else { look.text_2 })
                        .when(chosen && !small, |head| {
                            head.child(icon_at("check", px(14.), look.text))
                        })
                        .child(mode.label()),
                )
                .children(Area::ALL.map(|area| {
                    let access = mode.access(area);
                    div()
                        .h(height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_t_1()
                        .border_color(look.line)
                        .text_size(look.size(12.5))
                        .text_color(match access {
                            Access::Runs => look.text,
                            Access::Asks => look.warn,
                            Access::Off => look.text_3,
                        })
                        .child(access.label())
                }))
                .on_click(cx.listener(move |this, _, _, cx| this.choose(mode, cx)))
        });
        div()
            .id("modes")
            .role(Role::RadioGroup)
            .named("Mode")
            .flex()
            .child(labels)
            .children(modes)
            .into_any_element()
    }

    /// A question in fixed colours, so no theme can make it hard to read.
    pub(super) fn asks(
        &self,
        title: &'static str,
        command: Option<&'static str>,
        text: &'static str,
        yes: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let trust = trust::colors();
        let hover = trust.other_hover;
        let button = |id: &'static str, label: &'static str, main: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .named(label)
                .tab_index(0)
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .rounded(px(8.))
                .bg(if main { trust.yes } else { trust.other })
                .text_color(if main { trust.yes_text } else { trust.text })
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |style| {
                    if main {
                        style.opacity(0.9)
                    } else {
                        style.bg(hover)
                    }
                })
                .child(label)
        };
        div()
            .pt(px(12.))
            .child(
                div()
                    .id("asks")
                    .role(Role::AlertDialog)
                    .named(title)
                    .aria_description(text)
                    .p(px(16.))
                    .rounded(px(12.))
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
                            .child(icon_at("shield-check", px(18.), trust.mark))
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            ),
                    )
                    .children(command.map(|command| {
                        div()
                            .mt(px(12.))
                            .px(px(13.))
                            .py(px(11.))
                            .rounded(px(9.))
                            .bg(trust.code)
                            .font_family(look.mono.clone())
                            .font_weight(look.mono_weight)
                            .text_size(px(13.))
                            .child(command)
                    }))
                    .child(div().pt(px(9.)).text_color(trust.text_2).child(text))
                    .child(
                        div()
                            .pt(px(14.))
                            .flex()
                            .gap(px(8.))
                            .child(
                                button("yes", yes, true)
                                    .on_click(cx.listener(move |this, _, _, cx| act(this, cx))),
                            )
                            .child(button("no", "Cancel", false).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.asked = None;
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .into_any_element()
    }

    // Every tool

    pub(super) fn tools(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut names: Vec<&'static str> = Vec::new();
        for tool in self.tools_here() {
            if !names.contains(&tool.group) {
                names.push(tool.group);
            }
        }
        names
            .into_iter()
            .map(|group| {
                let rows = self
                    .tools_here()
                    .filter(|tool| tool.group == group)
                    .map(|tool| {
                        let id = tool.id;
                        let on = self.is_on(tool);
                        let moved = self.moved.as_deref() == Some(id);
                        // A tool that was switched on by hand still asks.
                        let access = self.data.mode.access(tool.area).max(Access::Asks);
                        row(
                            name(tool.label, None, cx),
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.))
                                .when(on, |row| {
                                    row.child(
                                        div()
                                            .text_size(look.size(12.5))
                                            .text_color(if access == Access::Asks {
                                                look.warn
                                            } else {
                                                look.text_3
                                            })
                                            .child(access.label()),
                                    )
                                })
                                .child(switch(id, tool.label, on, moved, cx).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        let switched = &mut this.data.edit().switched;
                                        if !switched.remove(id) {
                                            switched.insert(id);
                                        }
                                        this.moved = Some(id.into());
                                        cx.notify();
                                    }),
                                )),
                            cx,
                        )
                        .into_any_element()
                    })
                    .collect();
                self.section(group, rows, cx)
            })
            .collect()
    }

    // Always allowed

    fn take_away(&mut self, ids: &[u64], cx: &mut Context<Self>) {
        let many = ids.len();
        let text = if many == 1 {
            let one = self.data.allowed.iter().find(|one| one.id == ids[0]);
            format!("{} asks again", one.map_or("", |one| one.what.as_str()))
        } else {
            format!("{many} ask again")
        };
        self.remove(text, cx, |data| {
            data.allowed.retain(|one| !ids.contains(&one.id))
        });
    }

    pub(super) fn approvals(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        if self.data.allowed.is_empty() {
            return vec![self.nothing("Everything asks first", cx)];
        }
        let project = self.data.projects.first().map_or("", |project| project.0);
        let wanted = self.narrow.read(cx).text().trim().to_owned();
        let found = groups(&self.data.allowed, project, self.filter, &wanted);
        let shown: Vec<u64> = found.iter().flat_map(|group| group.ids()).collect();
        let narrowed = self.filter != Filter::All || !wanted.is_empty();
        let labels = Filter::ALL.map(Filter::label);
        let chosen = Filter::ALL
            .iter()
            .position(|filter| *filter == self.filter)
            .unwrap_or(0);
        let mut sections = vec![
            div()
                .pt(look.space(18.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(10.))
                .child(segments(
                    "filter",
                    &labels,
                    chosen,
                    &Segments::of(&look),
                    cx.listener(|this, ix: &usize, _, cx| {
                        this.filter = Filter::ALL[*ix];
                        cx.notify();
                    }),
                ))
                .child(
                    input(&look)
                        .flex_1()
                        .min_w(px(160.))
                        .child(icon_at("search", px(14.), look.text_3))
                        .child(div().flex_1().min_w_0().child(self.narrow.clone())),
                )
                .into_any_element(),
        ];
        if found.is_empty() {
            sections.push(self.nothing("Nothing found", cx));
            return sections;
        }
        for group in found {
            let ids = group.ids();
            // Other projects start closed, and stay as they were left.
            let turned = self
                .unfolded
                .contains(&format!("place {}", group.label).into());
            let open = narrowed || group.open != turned;
            let count = ids.len();
            let mark = SharedString::from(format!("place {}", group.label));
            let mut rows = vec![
                div()
                    .flex()
                    .items_center()
                    .pr(px(8.))
                    .child(
                        self.pressable(group.label.clone().into(), cx, {
                            let mark = mark.clone();
                            move |this, _, cx| this.fold(mark.clone(), cx)
                        })
                        .aria_expanded(open)
                        .flex_1()
                        .child(icon_at(
                            if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            px(14.),
                            look.text_3,
                        ))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(group.label.clone()),
                        )
                        .child(
                            div()
                                .text_size(look.size(12.5))
                                .text_color(look.text_3)
                                .child(count.to_string()),
                        ),
                    )
                    .child(self.quiet(
                        format!("all of {}", group.label),
                        "Revoke all",
                        cx,
                        move |this, _, cx| this.take_away(&ids, cx),
                    ))
                    .into_any_element(),
            ];
            if open {
                for line in &group.lines {
                    match line {
                        Line::One(one) => rows.push(self.allowed(one, false, cx)),
                        Line::Program { name, all } => {
                            let mark =
                                SharedString::from(format!("program {} {name}", group.label));
                            let open = narrowed || self.unfolded.contains(&mark);
                            rows.push(self.program(name, all, mark, open, cx));
                            if open {
                                rows.extend(all.iter().map(|one| self.allowed(one, true, cx)));
                            }
                        }
                    }
                }
            }
            sections.push(
                div()
                    .pt(look.space(14.))
                    .child(panel(rows, cx))
                    .into_any_element(),
            );
        }
        if narrowed && shown.len() > 1 {
            let label = format!("Revoke these {}", shown.len());
            sections.push(
                div()
                    .pt(look.space(14.))
                    .flex()
                    .justify_end()
                    .child(self.quiet("these", label, cx, move |this, _, cx| {
                        this.take_away(&shown, cx)
                    }))
                    .into_any_element(),
            );
        }
        sections
    }

    fn program(
        &self,
        name: &str,
        all: &[Allowed],
        mark: SharedString,
        open: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let ids: Vec<u64> = all.iter().map(|one| one.id).collect();
        let used = all.iter().map(|one| one.days_since_use).min().unwrap_or(0);
        div()
            .flex()
            .items_center()
            .pr(px(10.))
            .child(
                self.pressable(
                    format!("{name}, {}", all.len()).into(),
                    cx,
                    move |this, _, cx| this.fold(mark.clone(), cx),
                )
                .aria_expanded(open)
                .flex_1()
                .min_h(look.space(44.))
                .py(px(0.))
                .pr(px(12.))
                .child(icon_at("terminal", px(15.), look.text_3))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(
                            div()
                                .font_family(look.mono.clone())
                                .font_weight(look.mono_weight)
                                .text_size(look.size(13.))
                                .child(name.to_owned()),
                        )
                        .child(
                            div()
                                .text_size(look.size(12.5))
                                .text_color(look.text_3)
                                .child(all.len().to_string()),
                        )
                        .child(icon_at(
                            if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            px(13.),
                            look.text_3,
                        )),
                )
                .child(
                    div()
                        .text_size(look.size(12.5))
                        .text_color(look.text_3)
                        .child(ago(used)),
                ),
            )
            .child(
                icon_button(
                    SharedString::from(format!("no {name}")),
                    "x",
                    format!("Revoke all of {name}"),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.take_away(&ids, cx))),
            )
            .into_any_element()
    }

    fn allowed(&self, one: &Allowed, inside: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let id = one.id;
        let mark = match one.kind {
            Kind::Command => "terminal",
            Kind::Website => "globe",
            Kind::Files => "folder",
        };
        let times = if one.uses == 1 {
            "once".to_owned()
        } else {
            format!("{} times", one.uses)
        };
        div()
            .min_h(look.space(44.))
            .pl(px(if inside { 43. } else { 16. }))
            .pr(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .when(!inside, |row| {
                row.child(icon_at(mark, px(15.), look.text_3))
            })
            .child(
                div()
                    .id(("allowed", id))
                    .role(Role::Label)
                    .aria_value(one.what.clone())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(one.kind == Kind::Command, |what| {
                        what.font_family(look.mono.clone())
                            .font_weight(look.mono_weight)
                    })
                    .text_size(look.size(13.))
                    .child(one.what.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(format!("{}, {times}", ago(one.days_since_use))),
            )
            .child(
                icon_button(
                    ("revoke", id as usize),
                    "x",
                    format!("Revoke {}", one.what),
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.take_away(&[id], cx))),
            )
            .into_any_element()
    }
}
