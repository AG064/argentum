// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was used, what it cost, and where a run stops.

use argentum_view::{
    desk::problem,
    domain::{
        UsageWindow,
        usage_settings::{ModelPrice, parse_price, price_text},
    },
    forms::Form,
    jobs::Job,
    panel::short,
    say::{self, date, tokens},
    settings::Place,
};
use time::OffsetDateTime;

use crate::{
    Layer, Phone, called,
    page::{Column, Count, Paper, Row, Tone},
    seconds,
};

/// A part of a whole in thousandths.
pub(crate) fn part_of(some: u64, all: u64) -> u32 {
    let part = some.saturating_mul(1000) / all.max(1);
    u32::try_from(part.min(1000)).unwrap_or(1000)
}

impl Phone {
    fn money(&self, amount: u64) -> String {
        say::cost(self.book.get("usage.currency").word(), amount)
    }

    pub(super) fn usage(&self, paper: &mut Paper, layer: &Layer) {
        self.spent(paper, layer);
        self.allowances(paper);
        self.by_project(paper);
        self.group(paper, Place::Usage, "A run stops at");
        self.group(paper, Place::Usage, "Costs");
        self.way(paper, Place::Prices, "");
        let sources = self.known.usage_settings().map(|usage| usage.sources.len());
        self.way(
            paper,
            Place::Sources,
            say::holds(Place::Sources, sources.unwrap_or(0)),
        );
        paper.section("");
        self.way(paper, Place::ToolLimits, "");
    }

    fn spent(&self, paper: &mut Paper, layer: &Layer) {
        let month = layer.is_open("month");
        // The days are kept in UTC, so the last one is the one of UTC too.
        let today = OffsetDateTime::now_utc().date();
        let spent = self.known.spent(if month { 30 } else { 7 }, today);
        let row = Row::Choice {
            chosen: Some(usize::from(month)),
            options: vec![tr!("7 days").to_owned(), tr!("30 days").to_owned()],
        };
        paper
            .section("")
            .acts("days", "", row, move |phone, input| {
                if (input.number() == 1) != month {
                    phone.unfold("month");
                }
            });
        let mut all: Vec<Count> = Vec::new();
        all.extend(spent.cost.map(|cost| Count {
            label: tr!("Cost"),
            value: self.money(cost),
            note: if spent.is_partly() {
                tr!("Some models have no price")
            } else {
                ""
            },
        }));
        all.push(Count {
            label: tr!("Tokens"),
            value: short(spent.tokens),
            note: tr!("read and written"),
        });
        let period = if month {
            tr!("Last 30 days")
        } else {
            tr!("Last 7 days")
        };
        paper.section(period).row("spent", "", Row::Counts { all });
        let most = spent.days.iter().map(|day| day.tokens).max().unwrap_or(0);
        let last = spent.days.len().saturating_sub(1);
        let columns = spent.days.iter().enumerate().map(|(ix, day)| {
            let when = date(day.date);
            let used = tokens(day.tokens);
            Column {
                about: match day.cost {
                    Some(cost) => tr!(
                        "{name}: {used} tokens, {price}",
                        name = when,
                        used,
                        price = self.money(cost)
                    ),
                    None => tr!("{name}: {used} tokens", name = when, used),
                },
                label: if ix == last {
                    tr!("Today").to_owned()
                } else {
                    when
                },
                height: part_of(day.tokens, most),
                second: 0,
            }
        });
        let row = Row::Chart {
            columns: columns.collect(),
            top: short(most),
            names: Vec::new(),
            at: None,
            line: false,
        };
        paper.row("chart", tr!("Tokens for each day"), row);
        paper.section(tr!("Models")).counts(period);
        for one in &spent.models {
            let amount = tr!("{amount} tokens", amount = tokens(one.tokens));
            let row = Row::Bar {
                part: Some(part_of(one.tokens, spent.tokens)),
                shown: match one.cost {
                    Some(cost) => self.money(cost),
                    None if one.local => tr!("Free").to_owned(),
                    None => tr!("No price").to_owned(),
                },
                all: Vec::new(),
            };
            paper
                .row(format!("model:{}", one.model), &one.name, row)
                .note(format!("{amount}, {}", spent.percent(one)))
                .mark(one.maker.map_or("", |maker| maker.mark()))
                .icon(if one.local { "cpu" } else { "server" });
        }
    }

    /// What each account still allows.
    fn allowances(&self, paper: &mut Paper) {
        paper.section(tr!("Limits"));
        for account in self.known.accounts() {
            if let Some(why) = account.trouble {
                paper.trouble(format!("{}: {}", account.name, problem(&why).text));
                continue;
            }
            if let Some(balance) = &account.balance {
                let left = say::amount(&balance.remaining);
                paper.fact(account.name.clone(), tr!("{left} left", left));
            }
            for window in &account.windows {
                let label = format!("{}, {}", account.name, say::allowance(window));
                self.window_row(paper, label, window);
            }
        }
    }

    pub(super) fn window_row(&self, paper: &mut Paper, label: String, window: &UsageWindow) {
        let resets = say::starts_anew_in(window, seconds());
        let row = Row::Bar {
            part: Some(u32::from(window.percent).min(100) * 10),
            shown: tr!("{percent}% used", percent = window.percent),
            all: Vec::new(),
        };
        let full = window.limited || window.percent >= 90;
        paper
            .row(format!("window:{label}"), label.clone(), row)
            .note(resets.map_or_else(String::new, |time| tr!("Resets in {time}", time)))
            .tone(if full { "danger" } else { "" });
    }

    fn by_project(&self, paper: &mut Paper) {
        let mut used: Vec<(&str, u64)> = self
            .known
            .projects
            .iter()
            .map(|one| {
                let name = called(&one.name, one.workspace_root.as_ref());
                (name, one.input_tokens + one.output_tokens)
            })
            .filter(|(_, tokens)| *tokens > 0)
            .collect();
        // One project alone is the sum above.
        if used.len() < 2 {
            return;
        }
        used.sort_by_key(|(_, tokens)| std::cmp::Reverse(*tokens));
        paper
            .section(tr!("Projects"))
            .counts(tr!("Since the start"));
        for (project, used) in used.into_iter().take(6) {
            paper.fact(project, tr!("{amount} tokens", amount = tokens(used)));
        }
    }

    // Prices

    fn price(&self, model: &str, part: usize) -> Option<String> {
        let prices = &self.known.usage_settings()?.prices;
        let price = prices.iter().find(|price| price.model == model)?;
        match part {
            0 => Some(price.input),
            1 => price.cached_input,
            _ => Some(price.output),
        }
        .map(price_text)
    }

    fn set_price(&mut self, model: &str, part: usize, value: Option<u64>) {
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
            self.pass(order);
        }
    }

    pub(super) fn prices(&self, paper: &mut Paper) {
        let models = self.known.priced_models();
        if models.is_empty() {
            paper.words(tr!("No models yet"));
            return;
        }
        paper.page.about = tr!("For a million tokens").to_owned();
        let parts = [
            tr!(in "tokens", "Read"),
            tr!(in "tokens", "Cached"),
            tr!(in "tokens", "Written"),
        ];
        for model in models {
            paper.section(self.known.name_of(&model));
            for (part, label) in parts.into_iter().enumerate() {
                let id = format!("price:{part}:{model}");
                let (field, model) = (id.clone(), model.clone());
                let row = Row::Text {
                    text: self.price(&model, part).unwrap_or_default(),
                    example: tr!("None").to_owned(),
                    secret: false,
                    number: true,
                    lines: 1,
                    live: false,
                };
                paper.acts(id, label, row, move |phone, input| {
                    if input.is_typing() {
                        return;
                    }
                    let text = input.text().trim().replace(',', ".");
                    match (text.is_empty(), parse_price(&text)) {
                        (true, _) => phone.set_price(&model, part, None),
                        (_, Ok(price)) => phone.set_price(&model, part, price),
                        (_, Err(_)) => phone.refuse(&field, tr!("Not a price")),
                    }
                });
            }
        }
    }

    // Addresses that tell what was used

    pub(super) fn sources(&self, paper: &mut Paper) {
        let sources = self.known.usage_settings().map(|usage| &usage.sources);
        for source in sources.into_iter().flatten() {
            let mut readings = self.known.readings.iter();
            let reading = readings.find(|one| one.id == source.id);
            let trouble = reading.map_or("", |one| one.error.as_str());
            let label = if source.label.is_empty() {
                &source.url
            } else {
                &source.label
            };
            let id = source.id.clone();
            paper
                .button(
                    format!("source:{id}"),
                    label,
                    tr!("Remove {label}", label),
                    Tone::Quiet,
                    move |phone| phone.job(Job::RemoveSource { id: id.clone() }),
                )
                .with_icon("trash")
                .note(trouble)
                .icon("globe");
        }
        paper
            .open("add", tr!("Add an address"), "", |phone| {
                phone.open_form(Form::Source);
            })
            .at_once()
            .icon("plus");
    }
}
