// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Usage and limits: what was used, what it cost, and where a run stops.

use argentum_view::settings::Place;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, Role, SharedString, div, prelude::*, px, relative,
};

use super::{
    Key, Settings,
    data::{DAYS, SHARES},
    rows::Stands,
};
use crate::{
    icons::icon_at,
    kit::{Named, Segments, bar, panel, row, segments},
    theme::theme,
};

/// "3.9 million", from thousands.
fn tokens(thousands: f64) -> String {
    if thousands >= 1_000. {
        format!("{:.1} million", thousands / 1_000.)
    } else {
        format!("{thousands:.0} thousand")
    }
}

/// The date of a day in the chart. The last one is 25 December.
fn date(ix: usize) -> String {
    let day = ix as i32 - 4;
    if day > 0 {
        format!("{day} December")
    } else {
        format!("{} November", day + 30)
    }
}

/// Dollars for thousands of tokens spread over the models as usual.
fn cost(thousands: f64) -> f64 {
    let millions = thousands / 1_000.;
    SHARES
        .iter()
        .map(|(_, share, price)| millions * share * price)
        .sum()
}

impl Settings {
    fn money(&self, amount: f64) -> SharedString {
        let sign = self.book.get("usage.currency").word().to_owned();
        format!("{sign}{amount:.2}").into()
    }

    pub(super) fn usage(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = vec![self.spent(cx)];
        sections.extend(self.group(Place::Usage, "A run stops at", Vec::new(), cx));
        let more = vec![
            self.go(None, "Prices", None, Place::Prices, cx),
            self.go(
                None,
                "Usage sources",
                Some(self.data.sources.len().to_string().into()),
                Place::Sources,
                cx,
            ),
        ];
        sections.extend(self.group(Place::Usage, "Costs", more, cx));
        let limits = self.go(None, "Tool limits", None, Place::ToolLimits, cx);
        sections.push(self.section("", vec![limits], cx));
        sections
    }

    /// The sum, a bar for each day, and the models it went to.
    fn spent(&self, cx: &mut Context<Self>) -> AnyElement {
        const HEIGHT: f32 = 116.;
        let look = theme(cx).clone();
        let from = if self.week { DAYS.len() - 7 } else { 0 };
        let days = &DAYS[from..];
        let total: f64 = days.iter().copied().map(f64::from).sum();
        let most = f64::from(days.iter().copied().max().unwrap_or(1).max(1));
        // The day under the pointer takes the place of the sum.
        let day = self.day.filter(|day| *day >= from);
        let (sum, about) = match day {
            Some(day) => {
                let used = f64::from(DAYS[day]);
                (
                    self.money(cost(used)),
                    format!("{}, {} tokens", date(day), tokens(used)),
                )
            }
            None => (self.money(cost(total)), format!("{} tokens", tokens(total))),
        };
        let head = div()
            .px(px(16.))
            .pt(look.space(15.))
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(
                        div()
                            .font_family(look.display.clone())
                            .font_weight(FontWeight(350.))
                            .text_size(look.size(26.))
                            .line_height(relative(1.25))
                            .child(sum),
                    )
                    .child(
                        div()
                            .text_size(look.size(12.5))
                            .text_color(look.text_3)
                            .child(about),
                    ),
            )
            .child(segments(
                "days",
                &["7 days", "30 days"],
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
            .named("Tokens for each day")
            .h(px(HEIGHT))
            .flex()
            .items_end()
            .border_b_1()
            .border_color(look.line_strong)
            .children(days.iter().enumerate().map(|(ix, used)| {
                let ix = ix + from;
                let part = (f64::from(*used) / most) as f32;
                let lit = day == Some(ix);
                div()
                    .id(("day", ix))
                    .role(Role::Image)
                    .named(format!("{}: {} tokens", date(ix), tokens(f64::from(*used))))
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
                            .when(*used > 0, |bar| bar.min_h(px(2.)))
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
        let middle = from + days.len() / 2;
        let axis = div()
            .pt(px(6.))
            .flex()
            .justify_between()
            .text_size(look.size(11.5))
            .text_color(look.text_3)
            .child(date(from))
            .child(date(middle))
            .child("Today");
        let top = div()
            .child(head)
            .child(
                div()
                    .px(px(16.))
                    .pt(look.space(16.))
                    .pb(look.space(14.))
                    .child(bars)
                    .child(axis),
            )
            .into_any_element();
        let models = div()
            .px(px(16.))
            .py(look.space(13.))
            .flex()
            .flex_col()
            .gap(look.space(12.))
            .children(SHARES.map(|(model, share, price)| {
                let used = total * share;
                let price = if price == 0. {
                    SharedString::from("Free")
                } else {
                    self.money(used / 1_000. * price)
                };
                div()
                    .id(model)
                    .role(Role::Label)
                    .aria_value(format!("{model}: {} tokens, {price}", tokens(used)))
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .gap(px(12.))
                            .text_size(look.size(13.))
                            .child(div().flex_1().min_w_0().truncate().child(model))
                            .child(div().text_color(look.text_3).child(tokens(used)))
                            .child(
                                div()
                                    .w(look.size(56.))
                                    .flex()
                                    .justify_end()
                                    .text_color(look.text_2)
                                    .child(price),
                            ),
                    )
                    .child(bar(share as f32, look.silver, look.line_strong))
            }))
            .into_any_element();
        div()
            .pt(look.space(20.))
            .child(panel(vec![top, models], cx))
            .into_any_element()
    }

    pub(super) fn prices(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        const COLUMNS: [&str; 3] = ["Read", "Cached", "Written"];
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
            .child(div().flex_1().child("For a million tokens"))
            .children(
                COLUMNS.map(|column| div().w(width).px(px(8.)).flex().justify_end().child(column)),
            )
            .into_any_element();
        let mut rows = vec![head];
        for (ix, (model, prices)) in self.data.prices.iter().enumerate() {
            let cells: Vec<AnyElement> = prices
                .iter()
                .enumerate()
                .map(|(part, price)| {
                    self.text_value(
                        Key::Price(ix, part),
                        COLUMNS[part],
                        price.clone().into(),
                        false,
                        Stands::Number(width),
                        cx,
                    )
                })
                .collect();
            let refused = (0..3)
                .map(|part| Key::Price(ix, part))
                .find(|key| self.refused.as_ref().is_some_and(|(at, _)| at == key));
            let line = div()
                .min_h(look.space(46.))
                .px(px(16.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(look.size(13.5))
                .child(div().flex_1().min_w_0().truncate().child(*model))
                .children(cells);
            rows.push(self.with_refusal(refused.unwrap_or(Key::Price(ix, 0)), line, cx));
        }
        vec![self.section("", rows, cx)]
    }

    pub(super) fn sources(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows: Vec<AnyElement> = self
            .data
            .sources
            .iter()
            .enumerate()
            .map(|(ix, address)| {
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .text_size(look.size(13.5))
                        .child(icon_at("globe", px(15.), look.text_3))
                        .child(div().min_w_0().truncate().child(address.clone()))
                        .into_any_element(),
                    self.bin(
                        format!("source {ix}"),
                        format!("Remove {address}"),
                        cx,
                        move |this, _, cx| {
                            this.remove("Source removed", cx, |data| {
                                data.sources.remove(ix);
                            });
                        },
                    ),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        rows.push(self.adding(
            Key::NewSource,
            "Add an address",
            self.is_typing(Key::NewSource),
            cx,
        ));
        vec![self.section("", rows, cx)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_and_shares_add_up() {
        assert_eq!(date(29), "25 December");
        assert_eq!(date(5), "1 December");
        assert_eq!(date(4), "30 November");
        assert_eq!(date(0), "26 November");
        let shares: f64 = SHARES.iter().map(|(_, share, _)| share).sum();
        assert!((shares - 1.).abs() < 1e-9);
    }
}
