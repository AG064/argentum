// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A web page as text in the panel. It is there while its module is on.

use argentum_view::desk::READER;

use argentum_view::panel::Tab;

use super::{
    panel::{nothing, waits},
    *,
};
use crate::{chat::ModelName, icons::icon_at, kit::input, theme::Theme};

impl Shell {
    #[cfg(test)]
    pub fn sheet(&self) -> &Entity<Chat> {
        &self.sheet
    }

    pub(super) fn has_reader(&self, cx: &App) -> bool {
        self.settings.read(cx).book().has_module(READER)
    }

    /// Opens a link of a text: in the panel with the module, in the browser without.
    pub fn open_link(&mut self, link: &str, cx: &mut Context<Self>) {
        if self.has_reader(cx) {
            self.desk.read_page(link);
            self.show_panel(Some(Tab::Reader), cx);
            self.show_address(cx);
        } else {
            cx.open_url(link);
        }
    }

    pub(super) fn open_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx).text().trim().to_owned();
        if !address.is_empty() {
            self.desk.read_page(&address);
            window.focus(&self.sheet.focus_handle(cx), cx);
            self.settle(cx);
            cx.notify();
        }
    }

    /// Without a page the first thing to do is to say which.
    pub(super) fn wants_address(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.desk.reader().sheet().is_none() {
            window.focus(&self.address.focus_handle(cx), cx);
        }
    }

    #[cfg(test)]
    pub fn write_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.address.focus_handle(cx), cx);
    }

    pub(super) fn page_says(
        &mut self,
        event: &ChatEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ChatEvent::Said(text) => self.say(text.clone(), None, cx),
            ChatEvent::Follow(link) => self.open_link(link, cx),
            ChatEvent::Picked(pick, text) => self.picked(*pick, text, window, cx),
            _ => {}
        }
        self.settle(cx);
        cx.notify();
    }

    fn turn_page(&mut self, back: bool, cx: &mut Context<Self>) {
        self.desk.turn_page(back);
        self.settle(cx);
        cx.notify();
    }

    /// Draws the page that came, or that is gone back to.
    pub(super) fn show_sheet(&mut self, cx: &mut Context<Self>) {
        if !self.desk.reader_mut().take_fresh() {
            return;
        }
        let parts = self.desk.reader().sheet().map(|sheet| sheet.parts());
        let parts = parts.unwrap_or_default().iter().cloned();
        let parts = parts.map(|part| (part, ModelName::from(""))).collect();
        self.sheet.update(cx, |sheet, cx| sheet.show(parts, cx));
        self.show_address(cx);
        cx.notify();
    }

    /// Writes where the page is from into the field above it.
    fn show_address(&mut self, cx: &mut Context<Self>) {
        let address = self.desk.reader().address().to_owned();
        let (field, window) = (self.address.clone(), self.window);
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    field.update(cx, |field, cx| field.fill(&address, window, cx));
                })
                .ok();
        });
    }

    pub(super) fn reader_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let reader = self.desk.reader();
        let loads = reader.loads();
        let sheet = reader.sheet().cloned();
        let turn = |back: bool, label: &'static str, mark: &'static str, cx: &mut Context<Self>| {
            let can = reader.can_go(back);
            icon_button(label, mark, label, cx)
                .when(!can, |button| button.opacity(0.35).cursor_default())
                .when(can, |button| {
                    button.on_click(cx.listener(move |this, _, _, cx| this.turn_page(back, cx)))
                })
        };
        let act = if loads {
            icon_button("stop page", "x", tr!("Stop loading"), cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.desk.stop_page();
                    this.show_address(cx);
                    cx.notify();
                },
            ))
        } else {
            icon_button("load again", "refresh", tr!("Load again"), cx).on_click(cx.listener(
                |this, _, _, cx| {
                    this.desk.read_page_again();
                    this.settle(cx);
                    cx.notify();
                },
            ))
        };
        let there = sheet.is_some() || loads;
        let head = div()
            .flex_none()
            .px(px(10.))
            .pt(px(10.))
            .pb(px(8.))
            .flex()
            .items_center()
            .gap(px(2.))
            .when(there, |head| {
                head.child(turn(true, tr!("Page before"), "chevron-left", cx))
                    .child(turn(false, tr!("Next page"), "chevron-right", cx))
                    .child(act)
            })
            .child(
                input(look)
                    .flex_1()
                    .min_w_0()
                    .ml(px(if there { 6. } else { 0. }))
                    .child(icon_at("globe", px(14.), look.text_3))
                    .child(div().flex_1().min_w_0().child(self.address.clone())),
            )
            .children(sheet.as_ref().map(|sheet| {
                let address = sheet.address.clone();
                icon_button(
                    "in browser",
                    "external-link",
                    tr!("Open in the browser"),
                    cx,
                )
                .ml(px(4.))
                .on_click(move |_, _, cx| cx.open_url(&address))
            }));
        let body = match sheet {
            Some(sheet) => match &sheet.trouble {
                Some(why) => nothing(why.clone(), look).into_any_element(),
                None => self.sheet.clone().into_any_element(),
            },
            None if loads => div().into_any_element(),
            None => nothing(
                tr!("Pages open as text, without pictures, scripts or cookies"),
                look,
            )
            .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .size_full()
                            .when(loads, |page| page.opacity(0.45))
                            .child(body),
                    )
                    .when(loads, |page| {
                        page.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .child(waits("loads a page", cx)),
                        )
                    }),
            )
            .into_any_element()
    }
}
