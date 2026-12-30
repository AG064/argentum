// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The quiet line under the message box: what is allowed at the left, and at the right how
//! full the context is, after the numbers of the status bar for who wants them. Each number
//! opens the place that tells more about it.

use argentum_view::market::size;
use argentum_view::panel::{Tab, short, total};
use argentum_view::say;

use gpui::{ElementId, Stateful};

use super::*;
use crate::kit::tip;

const BAR: &str = "shown.status-bar";

fn seconds() -> u64 {
    u64::try_from(now_ms() / 1_000).unwrap_or(0)
}

impl Shell {
    fn in_bar(&self, item: &str, cx: &App) -> bool {
        self.is_shown(BAR, cx) && self.is_shown(item, cx)
    }

    /// Asks for what the bar and the sidebar show, where it is not at hand or old.
    pub(super) fn follow_numbers(&mut self, cx: &mut Context<Self>) {
        let costs = self.in_bar("bar.cost", cx) || self.in_bar("bar.cache_hits", cx);
        self.desk.follow_use(costs);
        let ended = self.desk.take_ended();
        let reads = self
            .settings
            .update(cx, |settings, _| settings.read_left(ended, seconds()));
        self.desk.out.extend(reads);
    }

    pub(super) fn number(
        &self,
        id: impl Into<ElementId>,
        words: String,
        about: impl Into<SharedString>,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, text, focus) = (look.hover, look.text_2, look.accent_ink);
        let about = about.into();
        div()
            .id(id)
            .role(Role::Button)
            .named(words.clone())
            .aria_description(about.clone())
            .tab_index(0)
            .h(look.space(24.))
            .px(px(8.))
            .flex()
            .items_center()
            .rounded(look.round(7.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover).text_color(text))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .tooltip(tip(about))
            .child(words)
    }

    /// What holds for the whole chat and not only for the next message.
    pub(super) fn beneath(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let (mode, plans) = (self.mode_chip(cx), self.plans_chip(cx));
        let (folder, place) = (self.folder_chip(cx), self.place_chip(cx));
        let (numbers, meter) = (self.numbers(cx), self.meter(cx));
        let works = mode.is_some() || plans.is_some();
        let chips = works || folder.is_some() || place.is_some();
        if !chips && numbers.is_empty() && meter.is_none() {
            return None;
        }
        Some(
            div()
                .w_full()
                .max_w(look.chat_width)
                .pt(px(5.))
                .pl(px(8.))
                .pr(px(10.))
                .flex()
                .items_start()
                .gap(px(2.))
                .children(folder)
                .children(place)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h(look.space(30.))
                        .pl(px(8.))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap_x(px(4.))
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .children(numbers),
                )
                .children(plans)
                .children(mode)
                .children(meter),
        )
    }

    /// Nothing while the bar is off. A new chat has no numbers of its own yet.
    fn numbers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let items = ["context_left", "cost", "limits", "cache_hits"];
        let on = |item: &str| self.in_bar(&format!("bar.{item}"), cx);
        let [context, cost, limits, cached] = items.map(on);
        let widgets = self.widget_numbers(&look, cx);
        let memory = self.memory_number(cx);
        if !(context || cost || limits || cached) {
            return memory.into_iter().chain(widgets).collect();
        }
        let known = self.settings.read(cx).known();
        let prices = known.usage_settings();
        let currency = prices.map_or("$", |prices| prices.currency.as_str());
        let all = total(self.desk.side().used(), prices);
        let left = self.desk.meter().filter(|_| context);
        let left = left.and_then(|(used, window)| Some((window?.saturating_sub(used), window?)));
        let left = left.map(|(left, window)| {
            (
                "bar context",
                tr!("{left} tokens left", left = short(left)),
                tr!(
                    "Of {short} tokens the model can hold",
                    short = short(window)
                ),
            )
        });
        let cost = all.cost.filter(|_| cost).map(|cost| {
            let cost = say::cost(currency, cost);
            let about = if all.partly {
                tr!("Cost of this chat. Some models have no price.")
            } else {
                tr!("Cost of this chat")
            };
            let words = if all.partly {
                tr!("{cost} or more", cost)
            } else {
                cost
            };
            ("bar cost", words, about.to_owned())
        });
        let cached = (cached && all.tokens > 0).then(|| {
            (
                "bar cached",
                tr!("{percent}% from cache", percent = all.cached),
                tr!("Of what this chat sent").to_owned(),
            )
        });
        let tells = self.tabs(cx).contains(&Tab::Context);
        let chat = [left, cost, cached].into_iter().flatten();
        let mut row: Vec<AnyElement> = chat
            .map(|(id, words, about)| {
                self.number(id, words, about, cx)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if tells {
                            let on = this.tab(cx) == Some(Tab::Context);
                            this.show_panel((!on).then_some(Tab::Context), cx);
                        } else {
                            this.show_settings(Some(Place::Usage), window, cx);
                        }
                    }))
                    .into_any_element()
            })
            .collect();
        let known = self.settings.read(cx).known();
        if let Some(line) = known.limits_line(seconds()).filter(|_| limits) {
            let provider = self.desk.profile().map(say::provider);
            let read = self
                .desk
                .profile()
                .and_then(|profile| known.left(&profile.id, seconds()))
                .map(|left| left.read);
            let about = [provider, read.filter(|read| !read.is_empty())];
            let about = about.into_iter().flatten().collect::<Vec<_>>().join(". ");
            row.push(
                self.number("bar limits", line, about, cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_settings(Some(Place::Usage), window, cx);
                    }))
                    .into_any_element(),
            );
        }
        row.extend(memory);
        row.extend(widgets);
        row
    }

    /// How much a local model takes. It opens what tells more, at the message box.
    fn memory_number(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.is_shown(BAR, cx) {
            return None;
        }
        let (now, about) = self.in_memory(cx)?;
        let words = match now.bytes {
            _ if now.loading => tr!("Loading a model").to_owned(),
            Some(bytes) => tr!("{amount} in RAM", amount = size(bytes)),
            None => tr!("Model in RAM").to_owned(),
        };
        let number = self.number("bar memory", words, about, cx);
        let number = number.on_click(cx.listener(|this, _, window, cx| {
            this.toggle(Open::Memory, window, cx);
        }));
        Some(number.into_any_element())
    }
}
