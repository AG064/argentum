// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was used, by day and by model, and what it cost where a price is known.

use argentum_domain::{
    model_names::{model_maker, short_model_name, Maker},
    usage_settings::{estimated_cost, TokenCounts},
    AccountBalance, UsageDayRow, UsageWindow,
};
use time::{Date, Duration};

use super::Known;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Day {
    pub date: Date,
    pub tokens: u64,
    /// Millionths of the currency. `None` when nothing of it has a price.
    pub cost: Option<u64>,
}

/// The part of one model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub model: String,
    /// Short where that says enough. Two models never share a name.
    pub name: String,
    pub maker: Option<Maker>,
    /// It runs on hardware of the owner, so it costs nothing.
    pub local: bool,
    pub tokens: u64,
    pub cost: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spent {
    /// Oldest first, days without use too.
    pub days: Vec<Day>,
    /// The most used first.
    pub models: Vec<Share>,
    pub tokens: u64,
    pub cost: Option<u64>,
}

impl Spent {
    /// How much of all tokens went to one model: "58%", "<1%".
    pub fn percent(&self, one: &Share) -> String {
        let all = self.tokens.max(1);
        match (one.tokens.saturating_mul(100) + all / 2) / all {
            0 if one.tokens > 0 => "<1%".to_owned(),
            percent => format!("{percent}%"),
        }
    }

    /// Whether the sum of money leaves out a model, because it has no price.
    pub fn is_partly(&self) -> bool {
        let unknown = |one: &Share| one.cost.is_none() && !one.local && one.tokens > 0;
        self.cost.is_some() && self.models.iter().any(unknown)
    }
}

/// What an account has left, as its service says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub windows: Vec<UsageWindow>,
    pub balance: Option<AccountBalance>,
    /// Why nothing could be read.
    pub trouble: Option<String>,
}

fn add(sum: &mut Option<u64>, cost: Option<u64>) {
    if let Some(cost) = cost {
        *sum = Some(sum.unwrap_or(0).saturating_add(cost));
    }
}

impl Known {
    /// The last days up to today. Days are counted in UTC, as they are stored.
    pub fn spent(&self, days: usize, today: Date) -> Spent {
        let mut spent = Spent {
            days: (0..days)
                .rev()
                .filter_map(|ago| {
                    let date = today.checked_sub(Duration::days(i64::try_from(ago).ok()?))?;
                    Some(Day {
                        date,
                        tokens: 0,
                        cost: None,
                    })
                })
                .collect(),
            ..Spent::default()
        };
        for row in &self.days {
            let Some(day) = spent
                .days
                .iter_mut()
                .find(|day| day.date.to_string() == row.day)
            else {
                continue;
            };
            let tokens = row.input_tokens.saturating_add(row.output_tokens);
            let cost = self.cost(row);
            day.tokens = day.tokens.saturating_add(tokens);
            add(&mut day.cost, cost);
            spent.tokens = spent.tokens.saturating_add(tokens);
            add(&mut spent.cost, cost);
            match spent.models.iter_mut().find(|one| one.model == row.model) {
                Some(share) => {
                    share.tokens = share.tokens.saturating_add(tokens);
                    add(&mut share.cost, cost);
                }
                None => {
                    let name = self.name_of(&row.model);
                    spent.models.push(Share {
                        model: row.model.clone(),
                        maker: model_maker(&row.model).or_else(|| model_maker(&name)),
                        local: self.runs_here(&row.model),
                        name,
                        tokens,
                        cost,
                    });
                }
            }
        }
        let short: Vec<Option<String>> = spent
            .models
            .iter()
            .map(|one| short_model_name(&one.name, false))
            .collect();
        for (ix, one) in spent.models.iter_mut().enumerate() {
            let alone = short.iter().filter(|name| **name == short[ix]).count() == 1;
            if let (Some(name), true) = (&short[ix], alone) {
                one.name.clone_from(name);
            }
        }
        spent
            .models
            .sort_by(|a, b| b.tokens.cmp(&a.tokens).then_with(|| a.model.cmp(&b.model)));
        spent
    }

    fn cost(&self, row: &UsageDayRow) -> Option<u64> {
        let price = self.usage.as_ref()?.price_for(&row.model)?;
        Some(estimated_cost(
            price,
            TokenCounts {
                input: row.input_tokens,
                cached_input: row.cached_input_tokens,
                output: row.output_tokens,
            },
        ))
    }

    fn runs_here(&self, model: &str) -> bool {
        self.providers
            .iter()
            .any(|one| one.local && one.models.iter().any(|known| known.id == model))
    }

    /// The name of a model when only its ID was kept.
    pub fn name_of(&self, model: &str) -> String {
        self.providers
            .iter()
            .find_map(|provider| provider.models.iter().find(|known| known.id == model))
            .map_or_else(
                || {
                    let name = argentum_domain::model_display_name("", model);
                    name.trim_end_matches(".gguf").to_owned()
                },
                |known| known.name.clone(),
            )
    }

    /// Models that can have a price: those that were used, then those that have one.
    pub fn priced_models(&self) -> Vec<String> {
        let mut models: Vec<String> = Vec::new();
        let used = self.days.iter().map(|row| &row.model);
        let priced = self.usage.iter().flat_map(|usage| &usage.prices);
        let chosen = self.selected().map(|profile| &profile.model);
        for model in chosen
            .into_iter()
            .chain(used)
            .chain(priced.map(|price| &price.model))
        {
            if !model.is_empty() && !models.contains(model) {
                models.push(model.clone());
            }
        }
        models
    }

    /// What each account has left: providers that say it, then the owner's sources.
    pub fn accounts(&self) -> Vec<Account> {
        let providers = self.profiles.iter().filter_map(|profile| {
            let (report, trouble) = self.reports.get(&profile.id)?;
            let report = report.clone().unwrap_or_default();
            // Some keys see nothing of the account, and that is no trouble.
            if report.is_empty() && trouble.is_empty() {
                return None;
            }
            Some(Account {
                name: crate::say::provider(profile),
                windows: report.windows,
                balance: report.balance,
                trouble: Some(trouble.clone()).filter(|why| !why.is_empty()),
            })
        });
        let sources = self.readings.iter().map(|reading| {
            let report = reading.report.clone().unwrap_or_default();
            Account {
                name: reading.label.clone(),
                windows: report.windows,
                balance: report.balance,
                trouble: Some(reading.error.clone()).filter(|why| !why.is_empty()),
            }
        });
        providers.chain(sources).collect()
    }
}
