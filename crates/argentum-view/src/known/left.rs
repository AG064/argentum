// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What accounts have left: when it is read, and how it reads at a glance.
//!
//! Only providers that say it are asked, each with its own key at its own address.
//! The rules of when are those of the terminal.

use std::collections::BTreeMap;

use argentum_domain::{
    usage_refresh::{usage_source, UsageRefresh},
    AccountBalance, AppCommand, ProviderRateLimits, RateLimitWindow, UsageReport, UsageWindow,
};

use super::Known;
use crate::{desk::Order, panel::short, say};

/// Readings that are on their way or here, with the time each was asked for.
#[derive(Clone, Debug, Default)]
pub(super) struct Reads {
    providers: BTreeMap<String, (UsageRefresh, u64)>,
    sources: (UsageRefresh, u64),
}

fn begin((refresh, at): &mut (UsageRefresh, u64), now: u64) -> bool {
    let begins = refresh.begin(now);
    if begins {
        *at = now;
    }
    begins
}

impl Reads {
    pub(super) fn came(&mut self, profile: &str, well: bool) {
        if let Some((refresh, at)) = self.providers.get_mut(profile) {
            refresh.finish(*at, well);
        }
    }

    pub(super) fn sources_came(&mut self) {
        let (refresh, at) = &mut self.sources;
        refresh.finish(*at, true);
    }
}

/// What the provider in use still allows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Left {
    pub windows: Vec<UsageWindow>,
    pub balance: Option<AccountBalance>,
    /// "Read 3 min ago". Empty where nothing was read apart from the replies.
    pub read: String,
}

/// How the owner stands with a provider, for a corner of the screen: the limit that is nearest,
/// and what is left to pay with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Standing {
    /// One or two short lines, each of which says what its number is.
    pub lines: Vec<String>,
    /// All of it, a line for each limit and for the balance.
    pub about: Vec<String>,
    /// How much of the nearest limit is used, from 0 to 1.
    pub part: Option<f32>,
    /// Nothing is left of one of them.
    pub full: bool,
}

/// `month` is what was used this month, and the owner's limit for it.
pub fn standing(
    provider: &str,
    left: Option<Left>,
    month: Option<(u64, Option<u64>)>,
    now: u64,
) -> Option<Standing> {
    let left = left.unwrap_or_default();
    let mut all = Standing::default();
    let nearest = |part: f32, full: bool, all: &mut Standing| {
        all.part = Some(all.part.map_or(part, |other| other.max(part)).clamp(0., 1.));
        all.full |= full;
    };
    for window in left.windows.iter().take(3) {
        let (name, percent) = (say::allowance(window), window.percent);
        all.about.push(match say::starts_anew_in(window, now) {
            Some(time) => tr!(
                "{name}: {percent}% used, resets in {time}",
                name,
                percent,
                time
            ),
            None => tr!("{name}: {percent}% used", name, percent),
        });
        nearest(f32::from(percent) / 100., window.limited, &mut all);
    }
    match month {
        Some((used, Some(limit))) => {
            all.about.push(tr!(
                "This month: {used} of {most} tokens with {name}",
                used = short(used),
                most = short(limit),
                name = provider
            ));
            let part = used as f64 / limit.max(1) as f64;
            nearest(part as f32, used >= limit, &mut all);
        }
        Some((used, None)) if left.windows.is_empty() => {
            all.about.push(tr!(
                "This month: {used} tokens with {name}",
                used = short(used),
                name = provider
            ));
            all.lines.push(tr!("{amount} tokens", amount = short(used)));
            all.lines.push(tr!("this month").to_owned());
        }
        _ => {}
    }
    if let Some(part) = all.part {
        let percent = (part * 100.).round() as u32;
        all.lines.insert(0, tr!("{percent}% of limit", percent));
    }
    if let Some(balance) = left.balance.filter(|one| !one.short.is_empty()) {
        let more = if balance.lines.is_empty() {
            say::amount(&balance.remaining)
        } else {
            let lines = balance.lines.iter().map(|line| say::of_account(line));
            lines.collect::<Vec<_>>().join(", ")
        };
        all.about
            .push(tr!("Balance with {label}: {more}", label = provider, more));
        // What is left to pay with says more than what was used.
        all.lines.truncate(usize::from(all.part.is_some()));
        all.lines
            .push(tr!("{left} left", left = say::amount(&balance.short)));
    }
    all.about
        .extend(Some(left.read).filter(|read| !read.is_empty()));
    (!all.lines.is_empty()).then_some(all)
}

impl Known {
    /// Whether a provider says what is left, and can be asked for it.
    pub fn says_left(&self, profile: &str) -> bool {
        self.has_key(profile)
            && self
                .profile(profile)
                .is_some_and(|profile| usage_source(&profile.endpoint).is_some())
    }

    fn is_due(&self, reads: Option<&(UsageRefresh, u64)>, now: u64) -> bool {
        let every = self.usage.as_ref().map_or(0, |usage| usage.refresh_minutes);
        // What was never read is not known at all.
        reads.is_none_or(|(refresh, at)| *at == 0 || refresh.due(now, every))
    }

    /// The provider in use and the owner's sources, where it is time to read them.
    /// After a run it is.
    pub fn read_left(&mut self, after_run: bool, now: u64) -> Vec<Order> {
        if self.usage.is_none() {
            return Vec::new();
        }
        let mut orders = Vec::new();
        let selected = self.selected().map(|profile| profile.id.clone());
        if let Some(id) = selected.filter(|id| self.says_left(id)) {
            if after_run || self.is_due(self.reads.providers.get(&id), now) {
                orders.extend(self.read_account(&id, now));
            }
        }
        if after_run || self.is_due(Some(&self.reads.sources), now) {
            orders.extend(self.read_sources(now));
        }
        orders
    }

    /// One account now, unless its answer is still on the way.
    pub fn read_account(&mut self, profile: &str, now: u64) -> Option<Order> {
        if !self.says_left(profile) {
            return None;
        }
        let reads = self.reads.providers.entry(profile.to_owned()).or_default();
        begin(reads, now).then(|| {
            Order::App(AppCommand::LoadUsage {
                profile_id: profile.to_owned(),
            })
        })
    }

    fn read_sources(&mut self, now: u64) -> Option<Order> {
        let has = self
            .usage
            .as_ref()
            .is_some_and(|usage| !usage.sources.is_empty());
        (has && begin(&mut self.reads.sources, now))
            .then_some(Order::App(AppCommand::LoadUsageSources))
    }

    /// Every account, for the page that shows them all.
    pub fn read_accounts(&mut self, now: u64) -> Vec<Order> {
        let ids: Vec<String> = self.profiles.iter().map(|one| one.id.clone()).collect();
        let mut orders: Vec<Order> = ids
            .iter()
            .filter_map(|id| self.read_account(id, now))
            .collect();
        orders.extend(self.read_sources(now));
        orders
    }

    /// What was read of a provider's account.
    pub fn left(&self, profile: &str, now: u64) -> Option<Left> {
        let (report, _) = self.reports.get(profile)?;
        let report = report.as_ref().filter(|report| !report.is_empty())?;
        let read = self.reads.providers.get(profile);
        Some(Left {
            windows: report.windows.clone(),
            balance: report.balance.clone(),
            read: read.map_or_else(String::new, |(refresh, _)| refresh.note(now)),
        })
    }

    /// The limits of the provider in use on one short line: its allowances, else what
    /// its last reply said, else the money that is left.
    pub fn limits_line(&self, now: u64) -> Option<String> {
        let selected = self.selected()?;
        let report = self.reports.get(&selected.id);
        let report = report.and_then(|(report, _)| report.as_ref());
        report
            .filter(|report| !report.windows.is_empty())
            .map(allowances)
            .or_else(|| {
                let row = self.rows.iter().find(|row| row.profile_id == selected.id)?;
                replies(row.rate_limits.as_ref()?, now)
            })
            .or_else(|| {
                let left = say::amount(&report?.balance.as_ref()?.short);
                (!left.is_empty()).then(|| tr!("{left} left", left))
            })
    }
}

/// "5h 42%, wk 18%"
fn allowances(report: &UsageReport) -> String {
    let words = report.windows.iter().map(|window| {
        let name = say::allowance_in_short(window);
        if window.limited {
            tr!("{name} used up", name)
        } else {
            format!("{name} {}%", window.percent)
        }
    });
    words.collect::<Vec<_>>().join(", ")
}

/// The tighter of the two limits a reply told, unless it started anew since.
fn replies(limits: &ProviderRateLimits, now: u64) -> Option<String> {
    let line = |requests: bool, window: &Option<RateLimitWindow>| {
        let window = window.as_ref()?;
        if window.resets_at_unix_seconds.is_some_and(|at| at <= now) {
            return None;
        }
        let (left, of) = (window.remaining?, window.limit?);
        let share = left.saturating_mul(1_000) / of.max(1);
        let (left, of) = (short(left), short(of));
        let text = if requests {
            tr!("{left} of {of} requests left", left, of)
        } else {
            tr!("{left} of {of} tokens left", left, of)
        };
        Some((share, text))
    };
    let both = [line(true, &limits.requests), line(false, &limits.tokens)];
    let tightest = both.into_iter().flatten().min_by_key(|(share, _)| *share);
    tightest.map(|(_, line)| line)
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        usage_settings::UsageSettings, AppEvent, ProviderKind, ProviderProfile, ProviderUsageRow,
        UsageWindowKind,
    };

    use super::*;

    fn known() -> Known {
        let mut known = Known::default();
        known.take(&AppEvent::UsageSettingsLoaded {
            settings: UsageSettings::default(),
        });
        known.profiles.push(ProviderProfile {
            id: "deepseek".into(),
            label: "DeepSeek".into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: "https://api.deepseek.com/v1/".into(),
            model: "deepseek-v4".into(),
            selected: true,
        });
        known.keys.insert("deepseek".into(), true);
        known
    }

    fn account() -> Vec<Order> {
        vec![Order::App(AppCommand::LoadUsage {
            profile_id: "deepseek".into(),
        })]
    }

    fn came(known: &mut Known, report: Option<UsageReport>, error: &str) {
        known.take(&AppEvent::UsageLoaded {
            profile_id: "deepseek".into(),
            report,
            error: error.into(),
        });
    }

    fn money(short: &str) -> UsageReport {
        UsageReport {
            balance: Some(AccountBalance {
                remaining: format!("{short} USD"),
                short: short.into(),
                ..AccountBalance::default()
            }),
            ..UsageReport::default()
        }
    }

    #[test]
    fn an_account_is_read_at_first_then_on_time_and_after_a_run() {
        let mut known = known();
        assert_eq!(known.read_left(false, 1_000), account());
        // The answer is on its way.
        assert!(known.read_left(true, 1_010).is_empty());
        came(&mut known, Some(money("$4.20")), "");
        assert!(known.read_left(false, 1_020).is_empty());
        assert_eq!(known.read_left(true, 1_020), account());
        came(&mut known, Some(money("$4.10")), "");
        assert!(known.read_left(false, 1_019 + 15 * 60).is_empty());
        assert_eq!(known.read_left(false, 1_020 + 15 * 60), account());
    }

    #[test]
    fn nobody_is_asked_without_a_key_or_when_the_provider_never_says_it() {
        let mut known = known();
        known.keys.clear();
        assert!(known.read_left(true, 1_000).is_empty());
        assert_eq!(known.read_account("deepseek", 1_000), None);
        known.keys.insert("deepseek".into(), true);
        for profile in &mut known.profiles {
            profile.endpoint = "https://models.example.com/v1/".into();
        }
        assert!(known.read_accounts(1_000).is_empty());
    }

    #[test]
    fn what_was_read_stays_when_the_next_reading_fails() {
        let mut known = known();
        known.read_left(false, 1_000);
        came(&mut known, Some(money("$4.20")), "");
        assert_eq!(known.limits_line(1_000).as_deref(), Some("$4.20 left"));
        known.read_left(true, 1_300);
        came(&mut known, None, "the provider did not answer");
        let left = known.left("deepseek", 1_300).unwrap();
        assert_eq!(left.balance.unwrap().short, "$4.20");
        assert_eq!(left.read, "Last read 5 min ago. The latest read failed.");
        let accounts = known.accounts();
        assert!(accounts[0].trouble.is_some());
    }

    #[test]
    fn the_line_shows_allowances_before_replies_before_money() {
        let mut known = known();
        let mut report = money("$4.20");
        came(&mut known, Some(report.clone()), "");
        let window = |remaining, limit, resets| {
            Some(RateLimitWindow {
                limit: Some(limit),
                remaining: Some(remaining),
                resets_at_unix_seconds: Some(resets),
            })
        };
        let row = ProviderUsageRow {
            profile_id: "deepseek".into(),
            turns: 1,
            input_tokens: 0,
            output_tokens: 0,
            total_tokens: 0,
            compaction_tokens: 0,
            month_tokens: 0,
            monthly_limit: None,
            rate_limits: Some(ProviderRateLimits {
                requests: window(40, 50, 2_000),
                tokens: window(5_000, 100_000, 1_500),
                observed_at_unix_seconds: 1_000,
            }),
        };
        known.rows = vec![row];
        let line = |known: &Known, now| known.limits_line(now).unwrap();
        assert_eq!(line(&known, 1_000), "5k of 100k tokens left");
        assert_eq!(line(&known, 1_600), "40 of 50 requests left");
        assert_eq!(line(&known, 2_000), "$4.20 left");
        report.windows = vec![
            UsageWindow::new(UsageWindowKind::Session, 42).named("5-hour", "5h"),
            UsageWindow {
                limited: true,
                ..UsageWindow::new(UsageWindowKind::Weekly, 100)
            },
        ];
        came(&mut known, Some(report), "");
        assert_eq!(line(&known, 1_000), "5h 42%, wk used up");
    }

    #[test]
    fn a_corner_says_what_each_number_is() {
        let weekly = |percent| UsageWindow::new(UsageWindowKind::Weekly, percent);
        let money = AccountBalance {
            remaining: "18.40 USD".into(),
            short: "$18.40".into(),
            ..AccountBalance::default()
        };
        let with = |windows: Vec<UsageWindow>, balance: Option<&AccountBalance>| {
            let balance = balance.cloned();
            Some(Left {
                windows,
                balance,
                read: String::new(),
            })
        };
        let lines = |left, month| standing("DeepSeek", left, month, 0).map(|all| all.lines);
        assert_eq!(lines(None, None), None);
        let used = Some((57_800_000, None));
        assert_eq!(
            lines(None, used),
            Some(vec!["57.8M tokens".into(), "this month".into()])
        );
        assert_eq!(
            lines(with(Vec::new(), Some(&money)), used),
            Some(vec!["$18.40 left".into()])
        );
        assert_eq!(
            lines(with(vec![weekly(42)], Some(&money)), used),
            Some(vec!["42% of limit".into(), "$18.40 left".into()])
        );

        // The limit that is nearest is the one that is shown.
        let near = Some((90, Some(100)));
        let all = standing("DeepSeek", with(vec![weekly(42)], None), near, 0).unwrap();
        assert_eq!(all.lines, ["90% of limit"]);
        assert_eq!((all.part, all.full, all.about.len()), (Some(0.9), false, 2));
        let over = standing("DeepSeek", None, Some((300, Some(100))), 0).unwrap();
        assert_eq!((over.part, over.full), (Some(1.), true));
        assert_eq!(over.lines, ["100% of limit"]);
    }
}
