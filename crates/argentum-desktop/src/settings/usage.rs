// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Usage and limits: what was used, what it cost, and where a run stops.

use argentum_view::say::{self, date, tokens};
use argentum_view::{
    domain::{
        UsageWindow,
        usage_settings::{ModelPrice, price_text},
    },
    forms::Form,
    jobs::Job,
    known::Day,
    panel::short,
    settings::Place,
};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Role, SharedString, div, prelude::*, px, relative,
};
use time::OffsetDateTime;

use super::{Key, Settings, SettingsEvent, rows::Stands};
use crate::{
    icons::{brand, icon, icon_at},
    kit::{Named, Segments, bar, counted, name, panel, row, segments},
    theme::theme,
};

pub(super) fn now() -> u64 {
    u64::try_from(OffsetDateTime::now_utc().unix_timestamp()).unwrap_or(0)
}

impl Settings {
    fn money(&self, amount: u64) -> SharedString {
        say::cost(self.book.get("usage.currency").word(), amount).into()
    }

    pub(super) fn usage(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = vec![self.spent(cx)];
        sections.extend(self.allowances(cx));
        sections.extend(self.by_project(cx));
        sections.extend(self.group(Place::Usage, said!("A run stops at"), Vec::new(), cx));
        let more = vec![
            self.go(None, tr!("Prices"), None, Place::Prices, cx),
            self.go(
                None,
                tr!("Usage sources"),
                self.known
                    .usage_settings()
                    .map(|usage| say::holds(Place::Sources, usage.sources.len()).into()),
                Place::Sources,
                cx,
            ),
        ];
        sections.extend(self.group(Place::Usage, said!("Costs"), more, cx));
        let limits = self.go(None, tr!("Tool limits"), None, Place::ToolLimits, cx);
        sections.push(self.section("", vec![limits], cx));
        sections
    }

    /// The sum, a bar for each day, and the models it went to.
    fn spent(&self, cx: &mut Context<Self>) -> AnyElement {
        const HEIGHT: f32 = 116.;
        let look = theme(cx).clone();
        let spent = self.known.spent(
            if self.week { 7 } else { 30 },
            OffsetDateTime::now_utc().date(),
        );
        let days: &[Day] = &spent.days;
        let most = days.iter().map(|day| day.tokens).max().unwrap_or(1).max(1);
        // The day under the pointer takes the place of the sum.
        let day = self.day.and_then(|ix| days.get(ix));
        let (used, cost, when) = match day {
            Some(day) => (day.tokens, day.cost, Some(date(day.date))),
            None => (spent.tokens, spent.cost, None),
        };
        let when = match when {
            Some(when) => when,
            None if self.week => tr!("Last 7 days").to_owned(),
            None => tr!("Last 30 days").to_owned(),
        };
        // Without prices there is no sum of money to show.
        let mut counts = Vec::new();
        counts.extend(cost.map(|cost| {
            let about = if spent.is_partly() {
                tr!("Some models have no price")
            } else {
                ""
            };
            (tr!("Cost"), self.money(cost).to_string(), about)
        }));
        counts.push((tr!("Tokens"), tokens(used), tr!("read and written")));
        let head = div()
            .px(px(16.))
            .pt(look.space(15.))
            .flex()
            .items_start()
            .gap(px(20.))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(look.space(10.))
                    .child(
                        div()
                            .id("period")
                            .role(Role::Heading)
                            .named(when.clone())
                            .font_weight(FontWeight::MEDIUM)
                            .child(when),
                    )
                    .child(
                        div()
                            .max_w(look.size(400.))
                            .child(counted(counts, 25., &look)),
                    ),
            )
            .child(segments(
                "days",
                &[tr!("7 days"), tr!("30 days")],
                usize::from(!self.week),
                &Segments::of(&look),
                cx.listener(|this, ix: &usize, _, cx| {
                    this.week = *ix == 0;
                    this.day = None;
                    cx.notify();
                }),
            ));
        let gap = if self.week { 10. } else { 3. };
        let bars = div()
            .id("chart")
            .role(Role::Figure)
            .named(tr!("Tokens for each day"))
            .h(px(HEIGHT))
            .flex()
            .items_end()
            .border_t_1()
            .border_b_1()
            .border_color(look.line)
            .children(days.iter().enumerate().map(|(ix, one)| {
                let part = one.tokens as f32 / most as f32;
                let lit = self.day == Some(ix);
                div()
                    .id(("day", ix))
                    .role(Role::Image)
                    .named(tr!(
                        "{name}: {used} tokens",
                        name = date(one.date),
                        used = tokens(one.tokens)
                    ))
                    // The whole column answers the pointer, not only the bar.
                    .flex_1()
                    .h_full()
                    .px(px(gap / 2.))
                    .flex()
                    .items_end()
                    .justify_center()
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.day = Some(ix);
                        } else if this.day == Some(ix) {
                            this.day = None;
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(44.))
                            .h(relative(part))
                            .when(one.tokens > 0, |bar| bar.min_h(px(2.)))
                            .rounded_t(px(3.))
                            .bg(if lit {
                                look.text
                            } else if day.is_some() {
                                look.silver.opacity(0.4)
                            } else {
                                look.silver.opacity(0.72)
                            }),
                    )
            }));
        let named = |ix: usize| days.get(ix).map_or_else(String::new, |day| date(day.date));
        let axis = div()
            .pt(px(6.))
            .flex()
            .justify_between()
            .text_size(look.size(11.5))
            .text_color(look.text_3)
            .child(named(0))
            .child(named(days.len() / 2))
            .child(tr!("Today"));
        let top = div()
            .child(head)
            .child(
                div()
                    .px(px(16.))
                    .pt(look.space(20.))
                    .pb(look.space(14.))
                    .child(
                        div()
                            .pb(px(4.))
                            .flex()
                            .justify_between()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(tr!("Tokens for each day"))
                            // How much the highest day is, where its top is.
                            .child(short(most)),
                    )
                    .child(bars)
                    .child(axis),
            )
            .into_any_element();
        let all = spent.tokens.max(1) as f32;
        let [wide, narrow, price_wide] = [96., 52., 72.].map(|wide| look.size(wide));
        let at_end = |wide| div().w(wide).flex_none().flex().justify_end();
        let titles = div()
            .flex()
            .gap(px(12.))
            .text_size(look.size(12.))
            .text_color(look.text_3)
            .child(div().flex_1().child(tr!("Model")))
            .child(at_end(wide).child(tr!("Tokens")))
            .child(at_end(narrow).child(tr!(in "numbers", "Share")))
            .child(at_end(price_wide).child(tr!("Cost")));
        let models = div()
            .px(px(16.))
            .py(look.space(13.))
            .flex()
            .flex_col()
            .gap(look.space(13.))
            .child(titles)
            .children(spent.models.iter().map(|one| {
                let price = match one.cost {
                    Some(cost) => self.money(cost),
                    None if one.local => tr!("Free").into(),
                    None => tr!("No price").into(),
                };
                let (used, share) = (tokens(one.tokens), spent.percent(one));
                let says = tr!(
                    "{name}: {used} tokens, {price}",
                    name = one.name,
                    used,
                    price
                );
                let mark = one.maker.and_then(|maker| brand(maker.mark()));
                let mark = mark.unwrap_or(if one.local { "cpu" } else { "server" });
                div()
                    .id(SharedString::from(format!("share {}", one.model)))
                    .role(Role::Label)
                    .aria_value(says)
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .text_size(look.size(13.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .child(icon(mark, look.text_2))
                                    .child(div().min_w_0().truncate().child(one.name.clone())),
                            )
                            .child(at_end(wide).text_color(look.text_2).child(used))
                            .child(at_end(narrow).text_color(look.text_2).child(share))
                            .child(
                                at_end(price_wide)
                                    .when(one.cost.is_none(), |cost| cost.text_color(look.text_3))
                                    .child(price),
                            ),
                    )
                    .child(bar(one.tokens as f32 / all, look.silver, look.line_strong))
            }))
            .into_any_element();
        div()
            .pt(look.space(20.))
            .child(panel(
                if spent.models.is_empty() {
                    vec![top]
                } else {
                    vec![top, models]
                },
                cx,
            ))
            .into_any_element()
    }

    /// What the plans and accounts still allow, as they say it.
    fn allowances(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut rows = Vec::new();
        for account in self.known.accounts() {
            if let Some(why) = account.trouble {
                let why = argentum_view::desk::problem(&why).text;
                rows.push(
                    row(name(account.name, Some(why.into()), cx), div(), cx).into_any_element(),
                );
                continue;
            }
            if let Some(balance) = &account.balance {
                let left = say::amount(&balance.remaining);
                rows.push(self.fact(account.name.clone(), tr!("{left} left", left), cx));
            }
            for window in &account.windows {
                let label = format!("{}, {}", account.name, say::allowance(window));
                rows.push(self.window_row(label, window, cx));
            }
        }
        (!rows.is_empty()).then(|| self.section(tr!("Limits"), rows, cx))
    }

    /// How much of an allowance is used, and when it starts anew.
    pub(super) fn window_row(
        &self,
        label: String,
        window: &UsageWindow,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let part = f32::from(window.percent) / 100.;
        let resets = say::starts_anew_in(window, now());
        let line = row(
            name(
                label,
                resets.map(|time| tr!("Resets in {time}", time).into()),
                cx,
            ),
            div()
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(tr!("{percent}% used", percent = window.percent)),
            cx,
        );
        let color = if window.limited || part >= 0.9 {
            look.danger
        } else {
            look.silver
        };
        div()
            .child(line)
            .child(
                div()
                    .px(px(16.))
                    .pb(look.space(14.))
                    .child(bar(part, color, look.line_strong)),
            )
            .into_any_element()
    }

    fn by_project(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let mut used: Vec<(SharedString, u64)> = self
            .known
            .projects
            .iter()
            .map(|one| {
                (
                    one.name.clone().into(),
                    one.input_tokens + one.output_tokens,
                )
            })
            .filter(|(_, tokens)| *tokens > 0)
            .collect();
        used.sort_by_key(|(_, tokens)| std::cmp::Reverse(*tokens));
        let rows: Vec<AnyElement> = used
            .iter()
            .take(6)
            .map(|(project, used)| {
                self.fact(
                    project.clone(),
                    tr!("{amount} tokens", amount = tokens(*used)),
                    cx,
                )
            })
            .collect();
        let title = tr!("Projects since the start");
        (rows.len() > 1).then(|| self.section(title, rows, cx))
    }

    /// One of the three prices of a model, as it is typed.
    pub fn price(&self, model: &str, part: usize) -> Option<String> {
        let prices = &self.known.usage_settings()?.prices;
        let price = prices.iter().find(|price| price.model == model)?;
        match part {
            0 => Some(price.input),
            1 => price.cached_input,
            _ => Some(price.output),
        }
        .map(price_text)
    }

    pub fn set_price(
        &mut self,
        model: &str,
        part: usize,
        value: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let order = self.known.change_usage(|usage| {
            let found = usage.prices.iter().find(|price| price.model == model);
            let mut price = found.cloned().unwrap_or(ModelPrice {
                model: model.to_owned(),
                input: 0,
                cached_input: None,
                output: 0,
            });
            match part {
                0 => price.input = value.unwrap_or(0),
                1 => price.cached_input = value,
                _ => price.output = value.unwrap_or(0),
            }
            let none = price.input == 0 && price.output == 0 && price.cached_input.is_none();
            usage.set_price(model, (!none).then_some(price));
        });
        if let Some(order) = order {
            cx.emit(SettingsEvent::Order(vec![order]));
        }
        cx.notify();
    }

    pub(super) fn prices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let columns = [
            tr!(in "tokens", "Read"),
            tr!(in "tokens", "Cached"),
            tr!(in "tokens", "Written"),
        ];
        let look = theme(cx).clone();
        let width = px(74.);
        let head = div()
            .h(look.space(36.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(look.size(12.))
            .text_color(look.text_3)
            .child(div().flex_1().child(tr!("For a million tokens")))
            .children(
                columns.map(|column| div().w(width).px(px(8.)).flex().justify_end().child(column)),
            )
            .into_any_element();
        let mut rows = vec![head];
        let models = self.known.priced_models();
        if models.is_empty() {
            return vec![self.nothing(tr!("No models yet"), cx)];
        }
        for model in models {
            let id = SharedString::from(model.clone());
            let cells: Vec<AnyElement> = (0..3)
                .map(|part| {
                    let price = self.price(&model, part);
                    self.text_value(
                        Key::Price(id.clone(), part),
                        columns[part],
                        price.clone().unwrap_or_else(|| tr!("None").into()).into(),
                        price.is_none(),
                        Stands::Number(width),
                        cx,
                    )
                })
                .collect();
            let refused = (0..3)
                .map(|part| Key::Price(id.clone(), part))
                .find(|key| self.refused.as_ref().is_some_and(|(at, _)| at == key));
            let line = div()
                .min_h(look.space(46.))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(look.size(13.5))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.known.name_of(&model)),
                )
                .children(cells);
            rows.push(self.with_refusal(&refused.unwrap_or(Key::Price(id, 0)), line, cx));
        }
        vec![self.section("", rows, cx)]
    }

    pub(super) fn sources(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let sources = self.known.usage_settings();
        let mut rows: Vec<AnyElement> = sources
            .map(|usage| usage.sources.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|source| {
                let reading = self.known.readings.iter().find(|one| one.id == source.id);
                let trouble = reading
                    .map(|one| one.error.clone())
                    .filter(|error| !error.is_empty());
                let label = if source.label.is_empty() {
                    &source.url
                } else {
                    &source.label
                };
                let id = source.id.clone();
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(icon_at("globe", px(15.), look.text_3))
                        .child(name(label.clone(), trouble.map(Into::into), cx))
                        .into_any_element(),
                    self.bin(
                        format!("source {id}"),
                        tr!("Remove {label}", label),
                        cx,
                        move |this, _, cx| this.job(Job::RemoveSource { id: id.clone() }, cx),
                    ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        rows.extend(self.adding(Form::Source, tr!("Add an address"), cx));
        vec![self.section("", rows, cx)]
    }
}
