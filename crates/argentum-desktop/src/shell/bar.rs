// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The one bar at the top of the window: the menu of the app, and the window's own
//! buttons. While the list of chats is folded away, the chats stand here.

use argentum_view::desk::State;
use gpui::{MouseButton, Stateful};

use super::{
    side::{key, more_button, under},
    *,
};
use crate::kit::{FLOW, flow, tip};

/// With fewer chats than this the newest ones join them, so there is one to go to.
const FEW: usize = 4;
/// With more than this the first quiet one leaves.
const MOST: usize = 8;
/// How wide a chat is at most, and what one needs to be told from another.
const WIDE: f32 = 230.;
const NEEDS: f32 = 132.;

/// The chats of the bar, in an order that stays: a chat keeps its place, and a new one
/// comes to the end. `rows` are all chats, each with whether something works in it.
fn kept(
    before: &[SessionId],
    rows: &[(SessionId, bool)],
    open: Option<SessionId>,
) -> Vec<SessionId> {
    let is_there = |chat: &SessionId| rows.iter().any(|(row, _)| row == chat);
    let mut tabs: Vec<_> = before.iter().copied().filter(is_there).collect();
    let mut add = |chat: SessionId, most: usize| {
        if tabs.len() < most && !tabs.contains(&chat) {
            tabs.push(chat);
        }
    };
    if let Some(open) = open.filter(is_there) {
        add(open, usize::MAX);
    }
    for (chat, _) in rows.iter().filter(|(_, busy)| *busy) {
        add(*chat, usize::MAX);
    }
    for (chat, _) in rows {
        add(*chat, FEW);
    }
    let is_quiet = |chat: &SessionId| {
        Some(*chat) != open && rows.iter().any(|(row, busy)| row == chat && !busy)
    };
    while tabs.len() > MOST
        && let Some(ix) = tabs.iter().position(is_quiet)
    {
        tabs.remove(ix);
    }
    tabs
}

/// Those there is room for: the open one, then those at work, each in its place.
fn fitting(
    tabs: &[SessionId],
    room: usize,
    open: Option<SessionId>,
    is_busy: impl Fn(SessionId) -> bool,
) -> Vec<SessionId> {
    let mut order: Vec<_> = tabs.to_vec();
    order.sort_by_key(|chat| (Some(*chat) != open, !is_busy(*chat)));
    order.truncate(room.max(1));
    let mut shown = tabs.to_vec();
    shown.retain(|chat| order.contains(chat));
    shown
}

impl Shell {
    /// Whether the list of chats stands beside the page.
    pub(super) fn has_list(&self, window: &Window) -> bool {
        self.sidebar && !narrow(window) && !self.is_closed()
    }

    /// Whether the open chat flows from the list into the page. Another panel between the
    /// two would cut it off.
    pub(super) fn flows(&self, window: &Window, cx: &App) -> bool {
        let look = theme(cx);
        let between = look.panel_left && self.tab(cx).is_some() && !self.covers(window, cx);
        !look.apart() && !between && !self.drawer
    }

    /// Keeps the chats of the bar up to date while they are seen.
    pub(super) fn keep_tabs(&mut self, window: &Window, cx: &App) {
        if self.sidebar || narrow(window) || !self.is_shown("shown.sessions", cx) {
            return;
        }
        let busy = |chat| self.desk.state(chat) != State::Quiet;
        let rows = self.desk.rows();
        let rows: Vec<_> = rows.iter().map(|row| (row.id, busy(row.id))).collect();
        self.chats = kept(&self.chats, &rows, self.desk.open());
    }

    pub(super) fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let (small, closed) = (narrow(window), self.is_closed());
        let has_list = self.has_list(window);
        let turns = |name: &'static str, cx: &mut Context<Self>| {
            icon_button("list", "panel-left", name, cx)
                .stands_in_bar()
                .aria_expanded(has_list)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.turn_sidebar(window);
                    cx.notify();
                }))
        };
        div()
            .relative()
            .flex_none()
            .w_full()
            .h(px(HEAD))
            .pl(px(if small { 10. } else { 15. }))
            .flex()
            .items_center()
            .gap(px(4.))
            .moves_window()
            .when(!closed && !small, |bar| {
                bar.child(self.app_button(cx)).child(turns(
                    if has_list {
                        tr!("Hide sidebar")
                    } else {
                        tr!("Show sidebar")
                    },
                    cx,
                ))
            })
            .when(!closed && small, |bar| {
                bar.child(turns(tr!("Show sidebar"), cx))
                    .children(self.title(&look, cx))
            })
            .map(|bar| {
                if has_list || small || closed {
                    return bar.child(div().flex_1());
                }
                bar.child(self.tabs_row(window, &look, cx))
            })
            .when(!self.tabs(cx).is_empty(), |bar| {
                let open = self.tab(cx).is_some();
                bar.child(
                    icon_button("side panel", "panel-right", tr!("Side panel (Ctrl .)"), cx)
                        .stands_in_bar()
                        .aria_expanded(open)
                        .when(open, |button| button.bg(look.hover))
                        .on_click(cx.listener(|this, _, _, cx| this.turn_panel(cx))),
                )
            })
            .child(window_buttons(window, cx))
    }

    /// The app itself. What does not belong to one chat is behind it.
    pub(super) fn app_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let (hover, focus) = (look.hover, look.accent_ink);
        let open = self.open == Some(Open::App);
        div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id("app")
                    .role(Role::Button)
                    .named(tr!("Argentum menu"))
                    .aria_expanded(open)
                    .tab_index(0)
                    .h(look.space(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(look.round(8.))
                    .text_size(look.size(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .stands_in_bar()
                    .when(open, |button| button.bg(look.hover))
                    .hover(move |style| style.bg(hover))
                    .focus_visible(move |style| style.border_1().border_color(focus))
                    .child(logo(px(20.)))
                    .child(tr!("Argentum"))
                    .child(crate::icons::icon_at("chevron-down", px(14.), look.text_3))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle(Open::App, window, cx);
                    })),
            )
            .when(open, |slot| slot.child(under(self.app_menu(cx))))
    }

    fn app_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let line = |id, icon, label, keys: Option<&'static str>, cx: &App| {
            self.choice(id, icon, label, cx).children(keys.map(|keys| {
                div()
                    .flex_1()
                    .text_right()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(keys)
            }))
        };
        let body =
            div()
                .id("app menu")
                .role(Role::Menu)
                .w(px(232.))
                .p(px(5.))
                .text_size(look.size(13.5))
                .when(self.is_shown("shown.command-palette", cx), |menu| {
                    let keys = Some(tr!("Ctrl K"));
                    menu.child(line("search", "search", tr!("Search"), keys, cx).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.open = None;
                            this.toggle_search(window, cx);
                        }),
                    ))
                })
                .child(
                    line("market", "boxes", tr!("Marketplace"), None, cx).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.show_market(At::Home, window, cx);
                        },
                    )),
                )
                .child(
                    line(
                        "settings",
                        "settings",
                        tr!("Settings"),
                        Some(tr!("Ctrl ,")),
                        cx,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_settings(None, window, cx);
                    })),
                )
                .child(div().my(px(5.)).h(px(1.)).bg(look.line))
                .child(
                    line(
                        "open folder",
                        "folder",
                        tr!("Open another folder"),
                        None,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open = None;
                        this.choose_folder(cx);
                    })),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("app-open", body, cx)
    }

    /// The open chat, in a window that is too small for the others.
    fn title(&self, look: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let chat = self.desk.open().filter(|_| !self.in_market)?;
        if self.desk.is_home() {
            return None;
        }
        let opens = Open::Title(chat);
        Some(
            div()
                .pl(px(4.))
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(look.size(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(SharedString::from(self.desk.title().to_owned())),
                )
                .child(
                    div()
                        .relative()
                        .child(
                            icon_button("more", "ellipsis", tr!("More"), cx)
                                .stands_in_bar()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle(opens, window, cx);
                                })),
                        )
                        .when(self.open == Some(opens), |slot| {
                            slot.child(under(self.chat_menu(chat, cx)))
                        }),
                ),
        )
    }

    fn tabs_row(&self, window: &Window, look: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        // What stands at the left and at the right of them.
        let room = f32::from(room(window).width) - 220. - 220.;
        let open = self.desk.open().filter(|_| !self.desk.is_home());
        let is_busy = |chat| self.desk.state(chat) != State::Quiet;
        let home = !self.in_market && open.is_none();
        let fits = (room / NEEDS).max(1.) as usize - usize::from(home).min(1);
        let shown = if self.is_shown("shown.sessions", cx) {
            fitting(&self.chats, fits, open, is_busy)
        } else {
            open.into_iter().collect()
        };
        let label = tr!("New chat (Ctrl N)");
        div()
            .id("tabs")
            .role(Role::TabList)
            .named(tr!("Chats"))
            .flex_1()
            .min_w_0()
            .h_full()
            .pl(px(8.))
            .flex()
            .items_center()
            .children(shown.into_iter().map(|chat| self.tab_of(chat, look, cx)))
            .map(|row| {
                if home {
                    let name = div().flex_none().pr(px(4.)).child(tr!("New chat"));
                    let tab = self.tab_shape("tab new", true, look).named(tr!("New chat"));
                    return row.child(tab.child(name));
                }
                row.child(
                    icon_button("new", "square-pen", label, cx)
                        .ml(px(6.))
                        .stands_in_bar()
                        .on_click(cx.listener(|this, _, window, cx| this.new_chat(window, cx))),
                )
            })
    }

    /// A chat in the bar. The open one reaches down to the page and flows into it.
    fn tab_shape(&self, id: impl Into<gpui::ElementId>, on: bool, look: &Theme) -> Stateful<Div> {
        let joins = on && !look.apart();
        let hover = look.hover;
        let focus = look.accent_ink;
        div()
            .id(id)
            .role(Role::Tab)
            .aria_selected(on)
            .tab_index(0)
            .relative()
            .flex_shrink(1.)
            .min_w(px(64.))
            .max_w(px(WIDE))
            .pl(px(12.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(5.))
            .text_size(look.size(13.5))
            .cursor_pointer()
            .focus_visible(move |style| style.border_1().border_color(focus))
            .map(|tab| {
                if joins {
                    let color = look.sheet();
                    return tab
                        .h(px(HEAD - 7.))
                        .mt(px(7.))
                        // Its name stands on one line with those of the others.
                        .pb(px(7.))
                        .rounded_t(look.round(FLOW))
                        .bg(color)
                        .child(flow(true, true, look).left(-look.round(FLOW)).bottom_0())
                        .child(flow(true, false, look).right(-look.round(FLOW)).bottom_0());
                }
                tab.h(look.space(30.))
                    .rounded(look.round(8.))
                    .when(on, |tab| tab.bg(look.pressed))
                    .when(!on, |tab| tab.hover(move |style| style.bg(hover)))
            })
            .text_color(if on { look.text } else { look.text_2 })
            .stands_in_bar()
    }

    fn tab_of(&self, chat: SessionId, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.desk.row(chat) else {
            return div().into_any_element();
        };
        let on = self.desk.open() == Some(chat) && !self.in_market && !self.desk.is_home();
        let opens = Open::Title(chat);
        let menu = self.open == Some(opens);
        let name = SharedString::from(row.name().to_owned());
        let state = self.desk.state(chat);
        let doing = self.desk.doing(chat, now_ms()).map(SharedString::from);
        let group = SharedString::from(format!("tab {chat}"));
        let says = match &doing {
            Some(doing) => format!("{name}\n{doing}"),
            None => name.to_string(),
        };
        let mark = match state {
            State::Quiet => None,
            State::Live => Some(live_dot(key("tab live", chat), cx).into_any_element()),
            State::NeedsYou => Some(dot(look.warn).into_any_element()),
        };
        self.tab_shape(key("tab", chat), on, look)
            .group(group.clone())
            .named(name.clone())
            .when_some(doing, |tab, doing| tab.aria_description(doing))
            .tooltip(tip(says))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(on, |name| name.font_weight(FontWeight::MEDIUM))
                    .child(name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .relative()
                    .size(look.space(25.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(mark.map(|mark| {
                        div()
                            .when(menu, |slot| slot.invisible())
                            .group_hover(group.clone(), |style| style.invisible())
                            .child(mark)
                    }))
                    .child(div().absolute().inset_0().child(
                        more_button(&name, chat, menu, group, cx).on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.toggle(opens, window, cx);
                            },
                        )),
                    )),
            )
            .when(menu, |tab| tab.child(under(self.chat_menu(chat, cx))))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| this.show_open(opens, window, cx)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.show_chat(chat, cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chats<const N: usize>() -> [SessionId; N] {
        std::array::from_fn(|ix| SessionId::from_u128(ix as u128 + 1))
    }

    #[test]
    fn a_chat_keeps_its_place_in_the_bar() {
        let [a, b, c, d, e] = chats();
        let mut rows = vec![(a, false), (b, false), (c, true), (d, false), (e, false)];
        // The open one, those at work, then the newest.
        let first = kept(&[], &rows, Some(b));
        assert_eq!(first, [b, c, a, d]);
        // Another one is opened, and the order of the list changed meanwhile.
        rows.reverse();
        assert_eq!(kept(&first, &rows, Some(e)), [b, c, a, d, e]);
        // One that was put away is gone.
        rows.retain(|(chat, _)| *chat != c);
        assert_eq!(kept(&first, &rows, Some(a)), [b, a, d, e]);
        assert!(kept(&first, &[], None).is_empty());
    }

    #[test]
    fn the_first_quiet_chat_leaves_a_full_bar() {
        let all: [SessionId; 9] = chats();
        let rows: Vec<_> = all.iter().map(|chat| (*chat, *chat == all[0])).collect();
        let full = kept(&all[..8], &rows, Some(all[8]));
        assert_eq!(full.len(), MOST);
        assert!(full.contains(&all[0]) && !full.contains(&all[1]));
        assert_eq!(full.last(), Some(&all[8]));
    }

    #[test]
    fn the_open_chat_is_seen_in_the_smallest_bar() {
        let [a, b, c, d] = chats();
        let tabs = [a, b, c, d];
        let is_busy = |chat| chat == d;
        assert_eq!(fitting(&tabs, 0, Some(c), is_busy), [c]);
        assert_eq!(fitting(&tabs, 2, Some(c), is_busy), [c, d]);
        assert_eq!(fitting(&tabs, 3, Some(c), is_busy), [a, c, d]);
        assert_eq!(fitting(&tabs, 9, None, is_busy), tabs);
    }
}
