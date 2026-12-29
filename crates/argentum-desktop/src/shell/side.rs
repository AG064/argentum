// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The sidebar: the project, the chats and what this month used.

use argentum_view::say;
use argentum_view::{
    desk::{State, ago, group},
    domain::SessionId,
    settings::Unit,
};
use gpui::{MouseButton, Stateful, list};

use super::*;
use crate::{
    kit::{OnPane, below, input, ring, tip},
    theme::Theme,
};

/// One line of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(&'static str),
    Chat(SessionId),
    /// Opens the chats that were put away.
    Archived(usize),
}

pub struct Renaming {
    pub chat: SessionId,
    pub field: Entity<Field>,
    _watch: Subscription,
}

pub fn key(name: &'static str, chat: SessionId) -> gpui::ElementId {
    (name, chat.as_u64_pair().1).into()
}

/// A menu under the button at the left of a bar.
pub fn under(panel: impl IntoElement) -> impl IntoElement {
    deferred(
        div().absolute().top(relative(1.)).left_0().child(
            anchored()
                .anchor(Anchor::TopLeft)
                .offset(point(px(0.), px(6.)))
                .snap_to_window_with_margin(px(8.))
                .child(panel),
        ),
    )
    .with_priority(2)
}

/// A folder as it is shown: without the prefix Windows puts before long paths.
pub(super) fn shown_folder(folder: &str) -> SharedString {
    folder
        .strip_prefix(r"\\?\")
        .unwrap_or(folder)
        .to_owned()
        .into()
}

/// How far panels stand from the edge of the window and from each other.
pub const APART: f32 = 8.;

/// A panel that stands apart, as a card.
pub fn apart(panel: Stateful<Div>, look: &Theme) -> Stateful<Div> {
    panel
        .stands_on(look.pane(), look.round(14.))
        .border_1()
        .border_color(if look.is_glass() {
            look.rim()
        } else {
            look.line
        })
        .shadow(look.standing())
}

/// The column at the left, of the chat and of the settings. In a drawer it lies over the
/// page, so nothing may show through.
pub fn column(width: Pixels, drawer: bool, look: &Theme) -> Stateful<Div> {
    let column = div()
        .id("column")
        .relative()
        .flex_none()
        .flex()
        .flex_col()
        .w(width);
    match (drawer, look.apart()) {
        (true, _) => column.h_full().bg(look.sidebar),
        (false, true) => apart(column, look).my(px(APART)).ml(px(APART)),
        (false, false) => column
            .h_full()
            .bg(look.pane().square())
            .border_r_1()
            .border_color(look.line),
    }
}

/// The height of its first row, so that its middle is that of the window's own buttons.
pub fn head(look: &Theme, drawer: bool) -> Pixels {
    if look.apart() && !drawer {
        px(HEAD - 2. * APART)
    } else {
        px(HEAD)
    }
}

impl Shell {
    /// Puts the chats in order, and keeps the place in the list.
    pub(super) fn sort_chats(&mut self) {
        let (now, offset) = (now_ms(), offset());
        let mut lines = Vec::new();
        let mut heading = "";
        for row in self.desk.rows() {
            let group = group(row, now, offset);
            if group != heading {
                heading = group;
                lines.push(Line::Heading(group));
            }
            lines.push(Line::Chat(row.id));
        }
        let archived = self.desk.archived();
        if !archived.is_empty() {
            lines.push(Line::Archived(archived.len()));
            if self.archived {
                lines.extend(archived.iter().map(|row| Line::Chat(row.id)));
            }
        }
        if lines != self.lines {
            let top = self.list.logical_scroll_top();
            self.list.reset(lines.len());
            self.list.scroll_to(top);
            self.lines = lines;
        }
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let shown = self.is_shown("shown.sessions", cx);
        let lines = list(
            self.list.clone(),
            cx.processor(|this, ix: usize, _, cx| this.line(ix, cx)),
        );
        column(look.sidebar_width, self.drawer, &look)
            .child(
                div()
                    .h(head(&look, self.drawer))
                    .pl(px(16.))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .moves_window()
                    .child(logo(px(22.)))
                    .child(
                        div()
                            .flex_1()
                            .text_size(look.size(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr!("Argentum")),
                    )
                    .child(
                        icon_button("hide", "panel-left", tr!("Hide sidebar"), cx)
                            .stands_in_bar()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_sidebar(false, window);
                                cx.notify();
                            })),
                    ),
            )
            .children(self.desk.project().map(|_| self.project(cx)))
            .child(
                div()
                    .px(px(8.))
                    .pt(look.space(8.))
                    .flex()
                    .flex_col()
                    .child(
                        self.entry(
                            "new",
                            "square-pen",
                            tr!("New chat"),
                            Some(tr!("Ctrl N")),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.new_chat(window, cx);
                        })),
                    )
                    .children(self.is_shown("shown.command-palette", cx).then(|| {
                        self.entry("search", "search", tr!("Search"), Some(tr!("Ctrl K")), cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_search(window, cx);
                            }))
                    }))
                    .child(
                        self.entry("market", "boxes", tr!("Marketplace"), None, cx)
                            .aria_selected(self.in_market)
                            .when(self.in_market, |entry| entry.bg(look.pressed))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_market(At::Home, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .id("sessions")
                    .flex_1()
                    .min_h_0()
                    .px(px(8.))
                    .when(shown, |slot| slot.child(lines.size_full())),
            )
            .children(self.sidebar_widgets(cx))
            .child(
                div()
                    .px(px(8.))
                    .py(look.space(8.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(
                        self.entry("settings", "settings", tr!("Settings"), None, cx)
                            .flex_1()
                            .min_w_0()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_settings(None, window, cx);
                            })),
                    )
                    .children(self.budget(cx)),
            )
            .when(!self.drawer, |side| {
                side.child(self.edge(argentum_view::settings::Width::Sidebar, true, cx))
            })
    }

    fn line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let last = ix + 1 == self.lines.len();
        let line = match self.lines.get(ix) {
            Some(Line::Heading(heading)) => div()
                .pt(look.space(18.))
                .pb(look.space(5.))
                .px(px(9.))
                .text_size(look.size(12.))
                .text_color(look.text_3)
                .child(*heading)
                .into_any_element(),
            Some(Line::Chat(chat)) => self.row(*chat, cx).into_any_element(),
            Some(Line::Archived(count)) => {
                let hover = look.hover;
                div()
                    .pt(look.space(14.))
                    .child(
                        div()
                            .id("archived")
                            .role(Role::Button)
                            .named(tr!("Archived, {count}", count))
                            .aria_expanded(self.archived)
                            .tab_index(0)
                            .h(look.space(30.))
                            .px(px(9.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .rounded(look.round(8.))
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .cursor_pointer()
                            .hover(move |style| style.bg(hover))
                            .child(div().flex_1().child(tr!("Archived")))
                            .child(count.to_string())
                            .child(crate::icons::icon_at(
                                if self.archived {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                px(13.),
                                look.text_3,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.archived = !this.archived;
                                this.sort_chats();
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            None => div().into_any_element(),
        };
        div()
            .w_full()
            .when(last, |slot| slot.pb(px(12.)))
            .child(line)
            .into_any_element()
    }

    fn row(&self, chat: SessionId, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let Some(row) = self.desk.row(chat) else {
            return div();
        };
        let active = self.desk.open() == Some(chat) && !self.in_market;
        let opens = Open::Chat(chat);
        let menu = self.open == Some(opens);
        let hover = look.hover;
        let name = SharedString::from(row.name().to_owned());
        let state = self.desk.state(chat);
        let group = SharedString::from(format!("chat {chat}"));
        let quiet = state == State::Quiet;
        let more = div()
            .absolute()
            .right(px(4.))
            .child(
                icon_button(
                    key("chat more", chat),
                    "ellipsis",
                    tr!("More for {name}", name),
                    cx,
                )
                .size(look.space(25.))
                // Seen only where the pointer or the keyboard is.
                .when(!menu, |button| {
                    button
                        .opacity(0.)
                        .group_hover(group.clone(), |style| style.opacity(1.))
                        .focus_visible(|style| style.opacity(1.))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.toggle(opens, window, cx);
                })),
            )
            .when(menu, |slot| slot.child(below(self.chat_menu(chat, cx))));
        div().relative().child(
            div()
                .id(key("chat", chat))
                .group(group.clone())
                .role(Role::Button)
                .named(name.clone())
                .aria_selected(active)
                .tab_index(0)
                .h(look.space(33.))
                .pl(px(9.))
                .pr(px(6.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(look.round(8.))
                .text_size(look.size(13.5))
                .text_color(if active { look.text } else { look.text_2 })
                .cursor_pointer()
                .when(active, |row| row.bg(look.pressed))
                .when(menu && !active, |row| row.bg(look.hover))
                .when(!active && !menu, |row| {
                    row.hover(move |style| style.bg(hover))
                })
                .child(div().flex_1().min_w_0().truncate().child(name))
                .when(self.desk.worktrees().of(chat).is_some(), |line| {
                    line.child(div().flex_none().mr(px(-2.)).child(crate::icons::icon_at(
                        "git-branch",
                        px(12.),
                        look.text_3,
                    )))
                })
                .child(
                    div()
                        .flex_none()
                        .when(menu, |slot| slot.invisible())
                        .group_hover(group, |style| style.invisible())
                        .child(match state {
                            State::Live => live_dot(key("live", chat), cx).into_any_element(),
                            State::NeedsYou => dot(look.warn).into_any_element(),
                            State::Quiet => div()
                                .pr(px(3.))
                                .text_size(look.size(11.5))
                                .text_color(look.text_3)
                                .child(ago(row.updated, now_ms(), offset()))
                                .into_any_element(),
                        }),
                )
                .when(!quiet, |line| {
                    line.aria_description(match state {
                        State::Live => tr!("Working"),
                        _ => tr!("Needs you"),
                    })
                })
                .child(more)
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| this.show_open(opens, window, cx)),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show_chat(chat, cx))),
        )
    }

    /// Rename, pin and archive.
    pub(super) fn chat_menu(&self, chat: SessionId, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let row = self.desk.row(chat);
        let (pinned, archived) = row.map_or((false, false), |row| (row.pinned, row.archived));
        let body = div()
            .id("chat menu")
            .p(px(5.))
            .text_size(look.size(13.5))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        let renaming = self
            .renaming
            .as_ref()
            .filter(|renaming| renaming.chat == chat);
        let body = match renaming {
            Some(renaming) => body
                .w(px(280.))
                .child(input(&look).child(div().flex_1().min_w_0().child(renaming.field.clone()))),
            None => body
                .w(px(214.))
                .role(Role::Menu)
                .child(self.choice("rename", "pencil", tr!("Rename"), cx).on_click(
                    cx.listener(move |this, _, window, cx| this.begin_rename(chat, window, cx)),
                ))
                .when(!archived, |menu| {
                    menu.child(
                        self.choice(
                            "pin",
                            "pin",
                            if pinned { tr!("Unpin") } else { tr!("Pin") },
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.desk.pin(chat, !pinned);
                            this.settle(cx);
                            cx.notify();
                        })),
                    )
                })
                .when(
                    self.desk.open() == Some(chat) && self.desk.can_recap(),
                    |menu| {
                        menu.child(
                            self.choice("recap it", "align-left", tr!("Recap"), cx)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open = None;
                                    this.desk.ask_recap();
                                    this.settle(cx);
                                    cx.notify();
                                })),
                        )
                    },
                )
                .when(self.desk.can_continue_chat(chat), |menu| {
                    let label = tr!("Continue in a new chat");
                    menu.child(self.choice("continue", "git-fork", label, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.leave_place();
                            this.desk.continue_chat(chat);
                            this.settle(cx);
                            cx.notify();
                        }),
                    ))
                })
                .child(
                    self.choice("export", "download", tr!("Export"), cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.export(chat, cx);
                            cx.notify();
                        })),
                )
                .child(
                    self.choice(
                        "archive",
                        if archived { "undo" } else { "archive" },
                        if archived {
                            tr!("Bring back")
                        } else {
                            tr!("Archive")
                        },
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = None;
                        this.desk.archive(chat, !archived);
                        this.settle(cx);
                        if !archived {
                            this.say(tr!("Archived").into(), Some(Undo::Archive(chat)), cx);
                        }
                        cx.notify();
                    })),
                ),
        };
        floating("chat-menu", body, cx)
    }

    /// One line of a small menu.
    pub(super) fn choice(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, focus) = (look.hover, look.accent_ink);
        div()
            .id(id)
            .role(Role::MenuItem)
            .named(label)
            .tab_index(0)
            .h(look.space(33.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(if name.is_empty() {
                div().size(px(16.)).into_any_element()
            } else {
                icon(name, look.text_2).into_any_element()
            })
            .child(label)
    }

    pub(super) fn begin_rename(
        &mut self,
        chat: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self.desk.row(chat).map(|row| row.name().to_owned());
        let field = cx.new(|cx| Field::new(said!("Name of the chat"), said!("Name"), 1, cx));
        field.update(cx, |field, cx| {
            field.fill(&name.unwrap_or_default(), window, cx)
        });
        window.focus(&field.focus_handle(cx), cx);
        let watch = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            if let FieldEvent::Submitted = event
                && let Some(renaming) = this.renaming.take()
            {
                let name = field.read(cx).text().to_owned();
                this.desk.rename(renaming.chat, &name);
                this.open = None;
                this.settle(cx);
                window.focus(&this.field.focus_handle(cx), cx);
                cx.notify();
            }
        });
        self.renaming = Some(Renaming {
            chat,
            field,
            _watch: watch,
        });
        cx.notify();
    }

    fn project(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let hover = look.raised;
        let project = self.desk.project();
        let name: SharedString = project
            .map_or("", |project| &project.name)
            .to_owned()
            .into();
        let git = self.desk.git().map(|(branch, changed)| {
            let branch = place::short(branch);
            match changed {
                0 => branch.to_owned(),
                changed => count!(
                    changed,
                    "{branch}, {n} changed",
                    "{branch}, {n} changed",
                    branch
                ),
            }
        });
        div()
            .mx(px(10.))
            .mt(px(4.))
            .relative()
            .child(
                div()
                    .id("project")
                    .role(Role::Button)
                    .named(tr!("Project {name}", name))
                    .tab_index(0)
                    .min_h(look.space(48.))
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(11.))
                    .py(look.space(7.))
                    .rounded(look.round(10.))
                    .bg(look.surface)
                    .border_1()
                    .border_color(look.line)
                    .shadow(vec![look.edge()])
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .child(icon("folder", look.silver))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(look.size(13.5))
                                    .line_height(relative(1.3))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .children(git.map(|git| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .text_size(look.size(12.))
                                    .line_height(relative(1.4))
                                    .text_color(look.text_3)
                                    .child(crate::icons::icon_at(
                                        "git-branch",
                                        px(12.),
                                        look.text_3,
                                    ))
                                    .child(div().min_w_0().truncate().child(git))
                            })),
                    )
                    .child(crate::icons::icon_at("chevron-down", px(14.), look.text_3))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle(Open::Projects, window, cx);
                    })),
            )
            .when(self.open == Some(Open::Projects), |slot| {
                slot.child(under(self.projects(cx)))
            })
    }

    fn projects(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let mut all: Vec<_> = self.desk.projects().iter().collect();
        all.sort_by_key(|project| (!project.current, std::cmp::Reverse(project.last_activity)));
        let rows = all.into_iter().enumerate().map(|(ix, project)| {
            let folder = shown_folder(&project.workspace_root);
            let (path, current) = (project.workspace_root.clone(), project.current);
            let name = SharedString::from(project.name.clone());
            let (hover, focus) = (look.hover, look.accent_ink);
            div()
                .id(("project", ix))
                .role(Role::MenuItemRadio)
                .named(name.clone())
                .aria_description(folder.clone())
                .aria_selected(current)
                .tab_index(0)
                .min_h(look.space(46.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(look.round(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(icon("folder", look.text_2))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_height(relative(1.35))
                        .child(div().truncate().child(name))
                        .child(
                            div()
                                .truncate()
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(folder),
                        ),
                )
                .when(current, |row| row.child(icon("check", look.text)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if current {
                        this.dismiss(cx);
                    } else {
                        this.show_project(path.clone().into(), cx);
                    }
                }))
        });
        let body = div()
            .id("projects")
            .role(Role::Menu)
            .w(px(320.))
            .p(px(5.))
            .text_size(look.size(13.5))
            .child(
                div()
                    .id("known projects")
                    .max_h(px(380.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(
                div()
                    .mt(px(5.))
                    .pt(px(5.))
                    .border_t_1()
                    .border_color(look.line)
                    .child(
                        self.choice("another", "plus", tr!("Open another folder"), cx)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                    )
                    .when(self.desk.is_working(), |foot| {
                        foot.child(
                            div()
                                .px(px(9.))
                                .pt(px(4.))
                                .pb(px(5.))
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(tr!("Another project stops the work in this one")),
                        )
                    }),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("projects-open", body, cx)
    }

    fn entry(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        keys: Option<&'static str>,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, pressed) = (look.hover, look.pressed);
        div()
            .id(id)
            .group("entry")
            .role(Role::Button)
            .named(label)
            .tab_index(0)
            .h(look.space(34.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(look.round(8.))
            .text_size(look.size(13.5))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .child(icon(name, look.text_2))
            .child(div().flex_1().child(label))
            .children(keys.map(|keys| {
                div()
                    .invisible()
                    .group_hover("entry", |style| style.visible())
                    .text_size(look.size(11.5))
                    .text_color(look.text_3)
                    .child(keys)
            }))
    }

    /// What the provider in use still allows, and what this month used of it.
    fn budget(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        let (hover, focus) = (look.hover, look.accent_ink);
        let profile = self.desk.profile()?;
        let now = u64::try_from(now_ms() / 1_000).unwrap_or(0);
        let left = self.settings.read(cx).known().left(&profile.id, now);
        let left = left.unwrap_or_default();
        let short = |tokens: u64| {
            let shown = Unit::Tokens.show(i64::try_from(tokens).unwrap_or(i64::MAX));
            shown.replace(&tr!("{amount} million", amount = ""), "M")
        };
        // What it is, how much, how much of what, how full, and more about it.
        type Line = (String, String, String, Option<(f32, bool)>, String);
        let mut lines: Vec<Line> = Vec::new();
        for window in left.windows.iter().take(3) {
            let resets = say::starts_anew_in(window, now);
            let (name, percent) = (say::allowance(window), window.percent);
            let about = match resets {
                Some(time) => tr!(
                    "{name}: {percent}% used, resets in {time}",
                    name,
                    percent,
                    time
                ),
                None => tr!("{name}: {percent}% used", name, percent),
            };
            lines.push((
                say::allowance(window),
                format!("{}%", window.percent),
                String::new(),
                Some((f32::from(window.percent) / 100., window.limited)),
                about,
            ));
        }
        if let Some((used, limit)) = self.desk.month()
            && (lines.is_empty() || limit.is_some())
        {
            lines.push((
                say::month_alone(time::OffsetDateTime::now_utc().month()).to_owned(),
                short(used),
                limit.map_or_else(String::new, |limit| tr!("of {limit}", limit = short(limit))),
                limit.map(|limit| (used as f32 / limit.max(1) as f32, used >= limit)),
                match limit {
                    Some(limit) => tr!(
                        "This month: {used} of {most} tokens with {name}",
                        used = short(used),
                        most = short(limit),
                        name = profile.label
                    ),
                    None => tr!(
                        "This month: {used} tokens with {name}",
                        used = short(used),
                        name = profile.label
                    ),
                },
            ));
        }
        if let Some(balance) = left.balance.filter(|one| !one.short.is_empty()) {
            let more = match balance.lines.is_empty() {
                true => say::amount(&balance.remaining),
                false => {
                    let lines = balance.lines.iter().map(|line| say::of_account(line));
                    lines.collect::<Vec<_>>().join(", ")
                }
            };
            lines.push((
                tr!("Balance").to_owned(),
                say::amount(&balance.short),
                String::new(),
                None,
                tr!("Balance with {label}: {more}", label = profile.label, more),
            ));
        }
        if lines.is_empty() {
            return None;
        }
        // The limit that is nearest, and what is left to pay with.
        let parts = lines
            .iter()
            .filter_map(|(.., full, _)| full.map(|(part, _)| part));
        let fullest = parts.reduce(f32::max);
        let mut shown: Vec<String> = Vec::new();
        shown.extend(fullest.map(|part| format!("{:.0}%", part.min(1.) * 100.)));
        let last = lines.last().filter(|(.., full, _)| full.is_none());
        shown.extend(last.map(|(_, much, ..)| much.clone()));
        let says = lines
            .iter()
            .map(|(what, much, of, ..)| format!("{what} {much} {of}").trim_end().to_owned());
        let says = says.collect::<Vec<_>>().join(", ");
        let about = lines.iter().map(|(.., about)| about.clone());
        let mut about = about.collect::<Vec<_>>();
        about.extend(Some(left.read).filter(|read| !read.is_empty()));
        Some(
            div()
                .id("budget")
                .role(Role::Button)
                .named(says)
                .flex_none()
                .h(look.space(34.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(7.))
                .rounded(look.round(8.))
                .text_size(look.size(12.))
                .text_color(look.text_2)
                .tooltip(tip(about.join("\n")))
                .children(fullest.map(|part| ring(part, px(15.), cx)))
                .children(shown)
                .tab_index(0)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.show_settings(Some(Place::Usage), window, cx);
                })),
        )
    }
}
