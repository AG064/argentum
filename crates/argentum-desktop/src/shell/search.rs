// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The search over the whole window: chats, actions, settings and the Marketplace.

use argentum_view::{
    find::{Around, Deed, Go, Group, Row},
    jobs::Job,
    settings::find,
};

use super::*;
use crate::{field, icons::known, settings::page_icon};

impl Shell {
    pub(super) fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching.is_some() {
            return self.close_search(window, cx);
        }
        let shown = self.is_shown("shown.command-palette", cx);
        if !shown || self.is_closed() || self.settings.read(cx).is_first() {
            return;
        }
        self.close_file(cx);
        self.open = None;
        self.drawer = false;
        self.searching = Some(0);
        self.seek.update(cx, |field, cx| {
            field.take(window, cx);
        });
        self.desk.want_skills();
        window.focus(&self.seek.focus_handle(cx), cx);
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching.take().is_some() {
            let handle = self.place_focus(cx);
            window.focus(&handle, cx);
            cx.notify();
        }
    }

    /// Something else is looked for, so the best answer is marked again.
    pub(super) fn sought(&mut self, cx: &mut Context<Self>) {
        if self.searching.is_none() {
            return;
        }
        self.searching = Some(0);
        self.seek_scroll.scroll_to_item(0);
        let text = self.seek.read(cx).text().to_owned();
        self.desk.look_for(&text);
        self.settle(cx);
        cx.notify();
    }

    fn found(&self, cx: &App) -> Vec<Group> {
        let settings = self.settings.read(cx);
        Around {
            desk: &self.desk,
            book: settings.book(),
            shelf: self.shelf.read(cx),
            listens: self.voice.listens(),
            now: now_ms(),
            offset: offset(),
        }
        .find(self.seek.read(cx).text())
    }

    fn seek_move(&mut self, by: isize, cx: &mut Context<Self>) {
        let groups = self.found(cx);
        let count: usize = groups.iter().map(|group| group.rows.len()).sum();
        let Some(at) = self.searching.filter(|_| count > 0) else {
            return;
        };
        let at = (at.min(count - 1) as isize + by).rem_euclid(count as isize) as usize;
        self.searching = Some(at);
        // Headings stand among the rows.
        let mut rows = at;
        let mut headings = 1;
        for group in &groups {
            if rows < group.rows.len() {
                break;
            }
            rows -= group.rows.len();
            headings += 1;
        }
        self.seek_scroll
            .scroll_to_item(if at == 0 { 0 } else { at + headings });
        cx.notify();
    }

    pub(super) fn seek_take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows: Vec<_> = self
            .found(cx)
            .into_iter()
            .flat_map(|one| one.rows)
            .collect();
        let at = self.searching.unwrap_or_default();
        if let Some(row) = rows.get(at.min(rows.len().saturating_sub(1))) {
            self.go(row.go.clone(), window, cx);
        }
    }

    /// Back to the chat, from the settings or the Marketplace.
    fn back_to_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_settings {
            self.leave_settings(window, cx);
        }
        self.leave_place();
        window.focus(&self.field.focus_handle(cx), cx);
    }

    fn go(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        self.close_search(window, cx);
        match go {
            Go::Chat(chat) => {
                self.back_to_chat(window, cx);
                self.show_chat(chat, cx);
            }
            Go::Do(deed) => self.do_deed(deed, window, cx),
            Go::Page(place) => self.show_settings(Some(place), window, cx),
            Go::Setting(id) => {
                let Some(setting) = find(id) else { return };
                self.show_settings(Some(setting.place), window, cx);
                self.settings.update(cx, |settings, cx| {
                    settings.look_for(setting.label.now(), window, cx);
                });
            }
            Go::Item(id) => self.show_market(At::Item(id.into()), window, cx),
            Go::Project(folder) => {
                self.back_to_chat(window, cx);
                self.show_project(folder.into(), cx);
            }
            Go::Skill(name) => {
                self.back_to_chat(window, cx);
                self.choose_skill(name, window, cx);
            }
        }
        cx.notify();
    }

    fn do_deed(&mut self, deed: Deed, window: &mut Window, cx: &mut Context<Self>) {
        match deed {
            Deed::NewChat => self.new_chat(window, cx),
            Deed::Attach => {
                self.back_to_chat(window, cx);
                self.choose_files(cx);
            }
            Deed::Model => {
                self.back_to_chat(window, cx);
                self.show_open(Open::Models, window, cx);
            }
            Deed::Permissions => {
                self.back_to_chat(window, cx);
                self.show_open(Open::Modes, window, cx);
            }
            Deed::Dictate => {
                self.back_to_chat(window, cx);
                self.dictate(cx);
            }
            Deed::Goal => {
                self.back_to_chat(window, cx);
                self.write_goal(window, cx);
            }
            Deed::Plan => {
                self.back_to_chat(window, cx);
                self.turn_plan_first(cx);
            }
            Deed::Panel(tab) => {
                self.back_to_chat(window, cx);
                self.show_panel(Some(tab), cx);
                if tab == argentum_view::panel::Tab::Reader {
                    self.wants_address(window, cx);
                }
            }
            Deed::Recap => {
                self.back_to_chat(window, cx);
                self.desk.ask_recap();
                self.settle(cx);
            }
            Deed::SumUp => {
                self.back_to_chat(window, cx);
                self.desk.sum_up();
                self.settle(cx);
            }
            Deed::GoOn => {
                self.back_to_chat(window, cx);
                if let Some(chat) = self.desk.open() {
                    self.desk.continue_chat(chat);
                }
                self.settle(cx);
            }
            Deed::Aside => {
                self.back_to_chat(window, cx);
                let part = self.chat.read(cx).selected_text();
                self.open_aside(part.as_deref(), window, cx);
            }
            Deed::Export => {
                if let Some(chat) = self.desk.open() {
                    self.export(chat, cx);
                }
            }
            Deed::Report => cx.open_url(&argentum_platform::issue_report_url(
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
            )),
            Deed::Folder => self.choose_folder(cx),
            Deed::Sidebar => self.turn_sidebar(window),
            Deed::Market => self.show_market(At::Home, window, cx),
            Deed::Settings => self.show_settings(None, window, cx),
            Deed::Update => {
                self.show_settings(Some(Place::About), window, cx);
                self.pass(Order::Job(Job::CheckUpdate), cx);
                self.settle(cx);
            }
        }
    }

    fn mark_of(&self, go: &Go, cx: &App) -> &'static str {
        match go {
            Go::Chat(_) => "message-circle",
            Go::Do(deed) => deed.icon(),
            Go::Page(place) => page_icon(place.page()),
            Go::Setting(id) => find(id).map_or("settings", |one| page_icon(one.place.page())),
            Go::Item(id) => self
                .shelf
                .read(cx)
                .find(id)
                .and_then(|item| known(&item.mark))
                .unwrap_or("boxes"),
            Go::Project(_) => "folder",
            Go::Skill(_) => "book-open",
        }
    }

    fn found_row(&self, ix: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let marked = self.searching == Some(ix);
        let (hover, focus) = (look.hover, look.accent_ink);
        let keys = match row.go {
            Go::Do(deed) => deed.keys(),
            _ => None,
        };
        let go = row.go.clone();
        div()
            .id(("found", ix))
            .role(Role::ListBoxOption)
            .named(row.name.clone())
            .when(!row.note.is_empty(), |line| {
                line.aria_description(row.note.clone())
            })
            .aria_selected(marked)
            .h(look.space(38.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(look.round(9.))
            .cursor_pointer()
            .when(marked, |line| line.bg(look.pressed))
            .when(!marked, |line| line.hover(move |style| style.bg(hover)))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(icon(self.mark_of(&row.go, cx), look.text_3))
            .child(div().min_w_0().truncate().child(row.name.clone()))
            // Words from a message follow the name. Where something is stands at the end.
            .child(
                div()
                    .flex_1()
                    .min_w(px(60.))
                    .truncate()
                    .when(!row.quotes, |note| note.text_right())
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(row.note.replace('\n', " ")),
            )
            .children(keys.map(|keys| {
                div()
                    .flex_none()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(keys)
            }))
            .on_click(cx.listener(move |this, _, window, cx| this.go(go.clone(), window, cx)))
            .into_any_element()
    }

    pub(super) fn search(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        self.searching?;
        let look = theme(cx).clone();
        let groups = self.found(cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut ix = 0;
        for group in &groups {
            rows.push(
                div()
                    .px(px(12.))
                    .pt(look.space(if rows.is_empty() { 6. } else { 12. }))
                    .pb(look.space(4.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(group.title)
                    .into_any_element(),
            );
            for row in &group.rows {
                rows.push(self.found_row(ix, row, cx));
                ix += 1;
            }
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .h(look.space(64.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(look.text_3)
                    .child(tr!("Nothing found"))
                    .into_any_element(),
            );
        }
        let size = room(window);
        let small = narrow(window);
        let top = if small { px(56.) } else { size.height * 0.14 };
        let body = div()
            .id("search panel")
            .role(Role::Dialog)
            .named(tr!("Search"))
            .w(size.width.min(px(664.)) - px(24.))
            .flex()
            .flex_col()
            .text_size(look.size(13.5))
            .on_click(|_, _, cx| cx.stop_propagation())
            .capture_action(cx.listener(|this, _: &field::Up, _, cx| {
                this.seek_move(-1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &field::Down, _, cx| {
                this.seek_move(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &NextControl, _, cx| {
                this.seek_move(1, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &PreviousControl, _, cx| {
                this.seek_move(-1, cx);
                cx.stop_propagation();
            }))
            .child(
                div()
                    .flex_none()
                    .h(look.space(52.))
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .border_b_1()
                    .border_color(look.line)
                    .text_size(look.size(15.))
                    .child(icon_alone("search", px(17.), look.text_3))
                    .child(div().flex_1().min_w_0().child(self.seek.clone())),
            )
            .child(
                div()
                    .id("search results")
                    .role(Role::ListBox)
                    .named(tr!("Results"))
                    .max_h((size.height - top - px(110.)).min(px(456.)))
                    .overflow_y_scroll()
                    .track_scroll(&self.seek_scroll)
                    .px(px(7.))
                    .pb(px(7.))
                    .children(rows),
            );
        Some(
            div()
                .id("search back")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::black().opacity(0.4))
                .pt(top)
                .flex()
                .justify_center()
                .items_start()
                .on_click(cx.listener(|this, _, window, cx| this.close_search(window, cx)))
                .child(floating("search opens", body, cx)),
        )
    }

    #[cfg(feature = "pictures")]
    pub fn show_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_search(window, cx);
        self.seek
            .update(cx, |field, cx| field.put(text, window, cx));
    }
}
