// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The list of chats beside the page. The open one flows into the page, and those at work
//! say what they do.

use argentum_view::{
    desk::{State, ago},
    domain::SessionId,
    known, say,
};
use gpui::{ElementId, MouseButton, Stateful, list};

use super::*;
use crate::{
    kit::{FLOW, OnPane, below, flow, input, ring, tip},
    theme::Theme,
};

/// The new name of a chat, while it is written.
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

/// The column at the left, of the chats and of the settings. It lies on the window
/// itself, or stands apart as a card. In a drawer it lies over the page, so nothing may
/// show through.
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
        (false, true) => apart(column, look).mb(px(APART)).ml(px(APART)),
        (false, false) => column.h_full(),
    }
}

/// The place of a row in the column. One that is chosen flows into the page at its right.
pub fn placed(chosen: bool, flows: bool, look: &Theme) -> Div {
    let round = look.round(FLOW);
    let slot = div().relative().w_full().pl(px(8.));
    if !(chosen && flows) {
        return slot.pr(px(10.));
    }
    slot.child(flow(true, true, look).right_0().top(-round))
        .child(flow(false, true, look).right_0().bottom(-round))
}

/// The row in such a place.
pub fn chosen_row<E: Styled>(row: E, flows: bool, look: &Theme) -> E {
    if flows {
        let row = row.bg(look.sheet()).rounded_l(look.round(FLOW));
        // At the right it goes on in the page.
        row.rounded_r(px(0.))
    } else {
        row.bg(look.pressed).rounded(look.round(8.))
    }
}

/// What opens the menu of a chat. It is seen only where the pointer or the keyboard is.
pub(super) fn more_button(
    name: &SharedString,
    chat: SessionId,
    open: bool,
    group: SharedString,
    cx: &App,
) -> Stateful<Div> {
    let label = tr!("More for {name}", name);
    icon_button(key("chat more", chat), "ellipsis", label, cx)
        .size(theme(cx).space(25.))
        .when(!open, |button| {
            button
                .opacity(0.)
                .group_hover(group, |style| style.opacity(1.))
                .focus_visible(|style| style.opacity(1.))
        })
}

impl Shell {
    /// Puts the chats in order, and keeps the place in the list.
    pub(super) fn sort_chats(&mut self) {
        let lines = self.desk.list(&self.unfolding, now_ms(), offset());
        if lines != self.lines {
            let top = self.list.logical_scroll_top();
            self.list.reset(lines.len());
            self.list.scroll_to(top);
            self.lines = lines;
        }
    }

    pub(super) fn sidebar(&self, flows: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let shown = self.is_shown("shown.sessions", cx);
        let lines = list(
            self.list.clone(),
            cx.processor(move |this, ix: usize, _, cx| this.line(ix, flows, cx)),
        );
        let home = self.desk.is_home() && !self.in_market;
        let widgets = self.sidebar_widgets(cx);
        let any = widgets.is_some();
        let new = self
            .entry(
                "new",
                "square-pen",
                tr!("New chat"),
                Some(tr!("Ctrl N")),
                cx,
            )
            .when(home, |entry| chosen_row(entry, flows, &look))
            .on_click(cx.listener(|this, _, window, cx| {
                this.new_chat(window, cx);
            }));
        column(look.sidebar_width, self.drawer, &look)
            .when(self.drawer, |side| side.child(self.drawer_head(cx)))
            .child(
                div()
                    .flex_none()
                    .pt(px(if self.drawer { 4. } else { 12. }))
                    .child(placed(home, flows, &look).child(new)),
            )
            .child(
                div()
                    .id("sessions")
                    .flex_1()
                    .min_h_0()
                    .when(shown, |slot| slot.child(lines.size_full())),
            )
            .children(widgets)
            .children(self.budget(cx).map(|budget| {
                // What runs out of sight above it ends at a line.
                let runs = shown && self.list.max_offset_for_scrollbar().y > px(0.);
                let line = if runs || any {
                    look.line
                } else {
                    look.line.opacity(0.)
                };
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(line)
                    .child(budget)
            }))
            .when(!self.drawer, |side| {
                side.child(self.edge(argentum_view::settings::Width::Sidebar, true, cx))
            })
    }

    fn drawer_head(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .h(px(HEAD))
            .pl(px(15.))
            .pr(px(9.))
            .flex()
            .items_center()
            .gap(px(7.))
            .moves_window()
            .child(self.app_button(cx))
            .child(div().flex_1())
            .child(
                icon_button("hide", "panel-left", tr!("Hide sidebar"), cx)
                    .stands_in_bar()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_sidebar(false, window);
                        cx.notify();
                    })),
            )
    }

    fn line(&self, ix: usize, flows: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let last = ix + 1 == self.lines.len();
        let line = match self.lines.get(ix) {
            Some(Line::Heading(heading)) => div()
                .pt(look.space(18.))
                .pb(look.space(5.))
                .px(px(17.))
                .text_size(look.size(12.))
                .text_color(look.text_3)
                .child(*heading)
                .into_any_element(),
            Some(Line::Folder(path)) => self.folder(path, cx).into_any_element(),
            Some(Line::Rest(path, left)) => self.rest(path, *left, cx).into_any_element(),
            Some(Line::Chat(chat)) => self.row(*chat, flows, cx).into_any_element(),
            Some(Line::Archived(count)) => {
                let hover = look.hover;
                div()
                    .pt(look.space(14.))
                    .pl(px(8.))
                    .pr(px(10.))
                    .child(
                        div()
                            .id("archived")
                            .role(Role::Button)
                            .named(tr!("Archived, {count}", count))
                            .aria_expanded(self.unfolding.archived)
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
                            .child(count!(*count, "{n} chat", "{n} chats"))
                            .child(crate::icons::icon_at(
                                if self.unfolding.archived {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                px(13.),
                                look.text_3,
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.unfolding.archived = !this.unfolding.archived;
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

    /// A folder over its chats. It folds, and starts a new chat in it.
    fn folder(&self, path: &str, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let hover = look.hover;
        let here = self.desk.is_open_folder(path);
        let folded = self.unfolding.folded.contains(path);
        let name = SharedString::from(self.desk.folder_name(path));
        let group = SharedString::from(format!("folder {path}"));
        let (to_fold, to_open) = (path.to_owned(), PathBuf::from(path));
        let new = icon_button(
            ElementId::Name(format!("new in {path}").into()),
            "square-pen",
            tr!("New chat in {name}", name),
            cx,
        )
        .size(look.space(25.))
        .opacity(0.)
        .group_hover(group.clone(), |style| style.opacity(1.))
        .focus_visible(|style| style.opacity(1.))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if here {
                this.new_chat(window, cx);
            } else {
                this.go_to(to_open.clone(), None, cx);
            }
        }));
        div()
            .w_full()
            .pt(look.space(10.))
            .pl(px(8.))
            .pr(px(10.))
            .child(
                div()
                    .id(ElementId::Name(group.clone()))
                    .group(group)
                    .role(Role::Button)
                    .named(name.clone())
                    .aria_description(shown_folder(path))
                    .aria_expanded(!folded)
                    .tab_index(0)
                    .h(look.space(31.))
                    .pl(px(9.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(look.round(8.))
                    .text_size(look.size(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if here { look.text } else { look.text_2 })
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover))
                    .tooltip(tip(shown_folder(path)))
                    .child(crate::icons::icon_at("folder", px(14.), look.text_3))
                    .child(div().min_w_0().truncate().child(name))
                    .when(folded, |line| {
                        let icon = crate::icons::icon_at("chevron-right", px(13.), look.text_3);
                        line.child(div().flex_none().child(icon))
                    })
                    .child(div().flex_1())
                    .child(new)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.unfolding.fold(&to_fold);
                        this.sort_chats();
                        cx.notify();
                    })),
            )
    }

    /// Shows the other chats of a folder, or only the newest again.
    fn rest(&self, path: &str, left: usize, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let (hover, focus) = (look.hover, look.accent_ink);
        let path = path.to_owned();
        let label = match left {
            0 => tr!("Show less").to_owned(),
            left => count!(left, "Show {n} more", "Show {n} more"),
        };
        div().w_full().pl(px(8.)).pr(px(10.)).child(
            div()
                .id(ElementId::Name(format!("rest of {path}").into()))
                .role(Role::Button)
                .named(label.clone())
                .tab_index(0)
                .h(look.space(28.))
                .px(px(9.))
                .flex()
                .items_center()
                .rounded(look.round(8.))
                .text_size(look.size(12.5))
                .text_color(look.text_3)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.unfolding.show_rest(&path);
                    this.sort_chats();
                    cx.notify();
                })),
        )
    }

    fn row(&self, chat: SessionId, flows: bool, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let Some(row) = self.desk.any_row(chat) else {
            return div();
        };
        let near = self.desk.other_folder(chat).is_none();
        let active = (self.desk.open() == Some(chat) || self.desk.opening() == Some(chat))
            && !self.in_market;
        let opens = Open::Chat(chat);
        let menu = self.open == Some(opens);
        let hover = look.hover;
        let name = SharedString::from(row.name().to_owned());
        let state = self.desk.state(chat);
        let doing = self.desk.under(chat, now_ms()).map(SharedString::from);
        let group = SharedString::from(format!("chat {chat}"));
        let more = div()
            .absolute()
            .right(px(if active && flows { 14. } else { 4. }))
            .child(
                more_button(&name, chat, menu, group.clone(), cx).on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle(opens, window, cx);
                    },
                )),
            )
            .when(menu, |slot| slot.child(below(self.chat_menu(chat, cx))));
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .when(active, |name| name.font_weight(FontWeight::MEDIUM))
                    .child(name.clone()),
            )
            .children(doing.clone().map(|doing| {
                div()
                    .truncate()
                    .text_size(look.size(12.))
                    .line_height(relative(1.3))
                    .text_color(if active { look.text_2 } else { look.text_3 })
                    .child(doing)
            }));
        let line = div()
            .id(key("chat", chat))
            .group(group.clone())
            .role(Role::Button)
            .named(name)
            .aria_selected(active)
            .tab_index(0)
            .relative()
            .h(look.space(if doing.is_some() { 49. } else { 33. }))
            .pl(px(9.))
            // The page begins where the row ends, so the rest stays where it is.
            .pr(px(if active && flows { 16. } else { 6. }))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(look.round(8.))
            .text_size(look.size(13.5))
            .text_color(if active { look.text } else { look.text_2 })
            .cursor_pointer()
            .when(active, |row| chosen_row(row, flows, &look))
            .when(menu && !active, |row| row.bg(look.hover))
            .when(!active && !menu, |row| {
                row.hover(move |style| style.bg(hover))
            })
            .child(words)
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
                    .when(near, |slot| {
                        slot.group_hover(group, |style| style.invisible())
                    })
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
            .when_some(doing, |line, doing| line.aria_description(doing))
            // What the menu does, only the open folder can.
            .when(near, |line| {
                line.child(more).on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| this.show_open(opens, window, cx)),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show_any_chat(chat, cx)));
        placed(active, flows, &look).child(line)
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
        crate::kit::menu_line(id, name, label, cx)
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

    /// Where the project stands in Git, in a few words.
    pub(super) fn git_line(&self) -> Option<String> {
        self.desk.git().map(|(branch, changed)| {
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
        })
    }

    /// The folders to work in, for a new chat.
    pub(super) fn projects(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let home = self.desk.is_home() && !self.in_market;
        let rows = self
            .desk
            .folders()
            .into_iter()
            .enumerate()
            .map(|(ix, path)| {
                let here = self.desk.is_open_folder(&path);
                let chosen = here && home;
                let folder = shown_folder(&path);
                let name = SharedString::from(self.desk.folder_name(&path));
                let (hover, focus) = (look.hover, look.accent_ink);
                div()
                    .id(("project", ix))
                    .role(Role::MenuItemRadio)
                    .named(name.clone())
                    .aria_description(folder.clone())
                    .aria_selected(chosen)
                    .tab_index(0)
                    .min_h(look.space(46.))
                    .py(px(5.))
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
                    .when(chosen, |row| row.child(icon("check", look.text)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.dismiss(cx);
                        match here {
                            true if home => {}
                            true => this.new_chat(window, cx),
                            false => this.go_to(path.clone().into(), None, cx),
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
                    .px(px(9.))
                    .py(px(5.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(if home {
                        tr!("Work in")
                    } else {
                        tr!("New chat in")
                    }),
            )
            .child(
                div()
                    .id("known projects")
                    .max_h(px(330.))
                    .overflow_y_scroll()
                    .children(rows),
            )
            .child(div().my(px(5.)).h(px(1.)).bg(look.line))
            .child(
                self.choice("another", "plus", tr!("Open another folder"), cx)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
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
        let known::Standing {
            lines, about, part, ..
        } = known::standing(&say::provider(profile), left, self.desk.month(), now)?;
        let shown = lines.iter().enumerate().map(|(ix, words)| {
            div()
                .line_height(relative(1.3))
                .when(ix > 0, |line| line.text_color(look.text_3))
                .child(words.clone())
        });
        Some(
            div()
                .id("budget")
                .role(Role::Button)
                .named(lines.join(", "))
                .flex_none()
                .ml(px(8.))
                .mr(px(10.))
                .my(look.space(8.))
                .min_h(look.space(34.))
                .px(px(9.))
                .flex()
                .items_center()
                .gap(px(9.))
                .rounded(look.round(8.))
                .text_size(look.size(12.))
                .text_color(look.text_2)
                .tooltip(tip(about.join("\n")))
                .children(part.map(|part| ring(part, px(15.), cx)))
                .child(
                    // Side by side where there is room, and under each other where not.
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_wrap()
                        .justify_between()
                        .gap_x(px(12.))
                        .children(shown),
                )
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
