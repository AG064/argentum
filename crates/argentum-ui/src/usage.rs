// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Usage while you work: context left and the distance to compaction, a
//! session's tokens by model with cache hits, and a cost estimated from
//! prices the owner typed. Nothing here is fetched or sent.

use std::collections::BTreeMap;

use argentum_domain::context_budget::RequestAccounting;
use argentum_domain::usage_settings::{
    cost_text, estimated_cost, price_text, TokenCounts, UsageSettings,
};
use argentum_domain::{ModelUsage, ProviderRateLimits, SessionModelUsage};

use crate::workbench::compact_count;

/// The accounted input at which a request no longer fits and the run
/// compacts its context with a model summary. The same rule the runtime
/// admits requests by: input, its uncertainty allowance and the output
/// reserve must fit the usable context, and input must fit a separate limit.
pub(crate) fn compaction_threshold(accounting: &RequestAccounting) -> u64 {
    let reserved =
        u64::from(accounting.output_reserve).saturating_add(accounting.uncertainty_allowance);
    let by_context = accounting.usable_context.saturating_sub(reserved);
    accounting.separate_input_limit.map_or(by_context, |limit| {
        by_context.min(limit.saturating_sub(accounting.uncertainty_allowance))
    })
}

/// The meter's text, one fact per line.
pub(crate) fn context_detail(
    usage: Option<&ModelUsage>,
    accounting: Option<&RequestAccounting>,
    session_tokens: u64,
) -> String {
    let mut lines = Vec::new();
    match usage {
        None => lines.push("Session context: not reported yet".to_owned()),
        Some(usage) => match usage.context_window_tokens.filter(|window| *window > 0) {
            None => lines.push(format!(
                "Session context: {} tokens, limit not reported",
                compact_count(usage.total_tokens)
            )),
            Some(window) => {
                let percent = usage.total_tokens.saturating_mul(100) / window;
                lines.push(format!(
                    "Used: {} of {} tokens ({percent}%)",
                    compact_count(usage.total_tokens),
                    compact_count(window)
                ));
                lines.push(format!(
                    "Free: {} tokens",
                    compact_count(window.saturating_sub(usage.total_tokens))
                ));
            }
        },
    }
    match accounting {
        Some(accounting) if accounting.usable_context > 0 => {
            let threshold = compaction_threshold(accounting);
            let away = threshold.saturating_sub(accounting.accounted_input);
            lines.push(if away == 0 {
                "Compaction: due at the next request".to_owned()
            } else {
                format!(
                    "Compaction: in about {} tokens, at {}",
                    compact_count(away),
                    compact_count(threshold)
                )
            });
        }
        _ if usage.is_some() => {
            lines.push("Compaction: known after the next request".to_owned());
        }
        _ => {}
    }
    if session_tokens > 0 {
        lines.push(format!(
            "Used this session: {} tokens",
            compact_count(session_tokens)
        ));
    }
    lines.join("\n")
}

/// "13.8k / 100k": used and the window, shown beside the meter ring. Empty when
/// the window or usage is not reported.
pub(crate) fn context_meter_label(usage: Option<&ModelUsage>) -> String {
    usage
        .and_then(|usage| {
            let window = usage.context_window_tokens.filter(|window| *window > 0)?;
            Some(format!(
                "{} / {}",
                compact_count(usage.total_tokens),
                compact_count(window)
            ))
        })
        .unwrap_or_default()
}

/// "86.2k left", or "" when the window or usage is not reported.
pub(crate) fn context_left_label(usage: Option<&ModelUsage>) -> String {
    usage
        .and_then(|usage| {
            let window = usage.context_window_tokens.filter(|window| *window > 0)?;
            Some(format!(
                "{} left",
                compact_count(window.saturating_sub(usage.total_tokens))
            ))
        })
        .unwrap_or_default()
}

/// One reply's tokens: every request of its turn when recorded, else the
/// latest request.
pub(crate) fn turn_counts(usage: &ModelUsage) -> TokenCounts {
    usage.turn_total.map_or_else(
        || TokenCounts {
            input: usage.input_tokens,
            cached_input: usage.cached_input_tokens.unwrap_or(0),
            output: usage.output_tokens,
        },
        |total| TokenCounts {
            input: total.input_tokens,
            cached_input: total.cached_input_tokens,
            output: total.output_tokens,
        },
    )
}

pub(crate) fn add_counts(into: &mut TokenCounts, more: TokenCounts) {
    into.input = into.input.saturating_add(more.input);
    into.cached_input = into.cached_input.saturating_add(more.cached_input);
    into.output = into.output.saturating_add(more.output);
}

/// Tokens by model ID for every stored reply of a session, as the store
/// counted them for the whole session rather than the loaded page.
pub(crate) fn session_usage(totals: &[SessionModelUsage]) -> BTreeMap<String, TokenCounts> {
    let mut by_model = BTreeMap::<String, TokenCounts>::new();
    for total in totals {
        let model = if total.model.is_empty() {
            "Unknown model".to_owned()
        } else {
            total.model.clone()
        };
        add_counts(
            by_model.entry(model).or_default(),
            TokenCounts {
                input: total.input_tokens,
                cached_input: total.cached_input_tokens,
                output: total.output_tokens,
            },
        );
    }
    by_model
}

/// Every token the session's stored replies used.
pub(crate) fn session_tokens(totals: &[SessionModelUsage]) -> u64 {
    totals
        .iter()
        .map(|total| total.total_tokens)
        .fold(0, u64::saturating_add)
}

/// One row of the session's usage, ready for the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ModelRow {
    pub model: String,
    pub tokens: String,
    pub cached: String,
    pub cost: String,
    pub input_price: String,
    pub cached_price: String,
    pub output_price: String,
}

/// The session's usage as the panel and status bar show it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SessionReport {
    pub rows: Vec<ModelRow>,
    pub summary: String,
    pub cache: String,
    pub cache_short: String,
    pub cost: String,
    pub cost_short: String,
    pub cost_partial: bool,
}

fn cached_text(counts: TokenCounts) -> String {
    if counts.cached_input == 0 || counts.input == 0 {
        return String::new();
    }
    format!(
        "{} cached ({}%)",
        compact_count(counts.cached_input),
        counts.cached_input.saturating_mul(100) / counts.input
    )
}

pub(crate) fn session_report(
    by_model: &BTreeMap<String, TokenCounts>,
    settings: &UsageSettings,
) -> SessionReport {
    let mut total = TokenCounts::default();
    let mut cost = 0_u64;
    let mut priced = 0_usize;
    let rows = by_model
        .iter()
        .map(|(model, counts)| {
            add_counts(&mut total, *counts);
            let price = settings.price_for(model);
            let row_cost = price.map(|price| estimated_cost(price, *counts));
            if let Some(row_cost) = row_cost {
                cost = cost.saturating_add(row_cost);
                priced += 1;
            }
            ModelRow {
                model: model.clone(),
                tokens: format!(
                    "{} in, {} out",
                    compact_count(counts.input),
                    compact_count(counts.output)
                ),
                cached: cached_text(*counts),
                cost: row_cost
                    .map_or_else(String::new, |value| cost_text(&settings.currency, value)),
                input_price: price.map_or_else(String::new, |price| price_text(price.input)),
                cached_price: price
                    .and_then(|price| price.cached_input)
                    .map_or_else(String::new, price_text),
                output_price: price.map_or_else(String::new, |price| price_text(price.output)),
            }
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return SessionReport::default();
    }
    let summary = format!(
        "{} tokens: {} in, {} out",
        compact_count(total.input.saturating_add(total.output)),
        compact_count(total.input),
        compact_count(total.output)
    );
    let cache = if total.cached_input == 0 {
        "Cache hits: none reported".to_owned()
    } else {
        format!("Cache hits: {}", cached_text(total))
    };
    let cache_short = total
        .cached_input
        .saturating_mul(100)
        .checked_div(total.input)
        .map_or_else(String::new, |percent| format!("{percent}% cached"));
    let partial = priced > 0 && priced < rows.len();
    let (cost, cost_short) = if priced == 0 {
        (String::new(), String::new())
    } else {
        let text = cost_text(&settings.currency, cost);
        (
            format!(
                "{text} estimated{}",
                if partial {
                    ", models without a price not counted"
                } else {
                    ""
                }
            ),
            if partial { format!("{text}+") } else { text },
        )
    };
    SessionReport {
        rows,
        summary,
        cache,
        cache_short,
        cost,
        cost_short,
        cost_partial: partial,
    }
}

/// The status bar's limits text: the tighter window as "Requests 40 of 50
/// left", or "" when the provider reported none.
pub(crate) fn status_limits_label(limits: Option<&ProviderRateLimits>) -> String {
    let Some(limits) = limits else {
        return String::new();
    };
    let window_text = |name: &str, window: &argentum_domain::RateLimitWindow| {
        Some((
            window
                .remaining
                .zip(window.limit)
                .map(|(left, limit)| left.saturating_mul(1000) / limit.max(1))?,
            format!(
                "{name} {} of {} left",
                compact_count(window.remaining?),
                compact_count(window.limit?)
            ),
        ))
    };
    [
        limits
            .requests
            .as_ref()
            .and_then(|window| window_text("Requests", window)),
        limits
            .tokens
            .as_ref()
            .and_then(|window| window_text("Tokens", window)),
    ]
    .into_iter()
    .flatten()
    .min_by_key(|(share, _)| *share)
    .map(|(_, text)| text)
    .unwrap_or_default()
}

/// The OpenCode Go windows as the Usage panel shows them: label, value text,
/// share used, reset text and whether requests are refused.
pub(crate) struct GoWindowRow {
    pub label: String,
    pub value: String,
    pub fraction: f32,
    pub reset: String,
    pub limited: bool,
}

pub(crate) fn go_window_rows(usage: &argentum_domain::GoUsage, now: u64) -> Vec<GoWindowRow> {
    usage
        .windows
        .iter()
        .map(|window| GoWindowRow {
            label: window.kind.label().to_owned(),
            value: if window.limited {
                "Limit reached".to_owned()
            } else {
                format!("{}% used", window.percent)
            },
            fraction: f32::from(window.percent) / 100.0,
            reset: window
                .resets_in_text(now)
                .map(|text| format!("Resets in {text}"))
                .unwrap_or_default(),
            limited: window.limited,
        })
        .collect()
}

/// The status bar's OpenCode Go reading: the text, a tooltip with every window,
/// the most used share (0 to 1) and whether any window refuses requests. Empty
/// text when there are no windows.
pub(crate) fn go_status(usage: &argentum_domain::GoUsage, now: u64) -> (String, String, f32, bool) {
    let tip = usage
        .windows
        .iter()
        .map(|window| window.summary(now))
        .collect::<Vec<_>>()
        .join(". ");
    // While limited, the owner can send again once the last limited window resets.
    let blocking = usage
        .windows
        .iter()
        .filter(|window| window.limited)
        .max_by_key(|window| window.resets_at_unix_seconds.unwrap_or(0));
    if let Some(window) = blocking {
        let label = window.resets_in_text(now).map_or_else(
            || "Go limited".to_owned(),
            |text| format!("Go limited, resets in {text}"),
        );
        return (label, tip, 1.0, true);
    }
    let Some(most) = usage.windows.iter().map(|window| window.percent).max() else {
        return (String::new(), String::new(), 0.0, false);
    };
    (format!("Go {most}%"), tip, f32::from(most) / 100.0, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accounting(input: u64) -> RequestAccounting {
        RequestAccounting {
            method: String::new(),
            capacity_source: String::new(),
            budget_revision: uuid::Uuid::nil(),
            profile_id: String::new(),
            model: String::new(),
            provider_endpoint: String::new(),
            provider_kind: argentum_domain::ProviderKind::OpenAiCompatible,
            accounted_input: input,
            serialized_message_bytes: 0,
            message_components: BTreeMap::new(),
            serialized_catalog_bytes: 0,
            serialized_envelope_bytes: 0,
            output_reserve: 8_000,
            uncertainty_allowance: 2_000,
            usable_context: 128_000,
            separate_input_limit: None,
            maximum_output: 8_000,
            bundled_model_context_limit: None,
            profile_catalog_context_limit: None,
            profile_catalog_source: None,
            fits: true,
        }
    }

    #[test]
    fn the_meter_label_says_used_over_window() {
        let usage = ModelUsage {
            input_tokens: 40_000,
            output_tokens: 2_000,
            total_tokens: 42_000,
            reasoning_tokens: None,
            cached_input_tokens: None,
            context_window_tokens: Some(128_000),
            turn_total: None,
        };
        assert_eq!(context_meter_label(Some(&usage)), "42k / 128k");
        assert_eq!(context_meter_label(None), "");
    }

    #[test]
    fn compaction_starts_where_a_request_stops_fitting() {
        let mut accounting = accounting(50_000);
        assert_eq!(compaction_threshold(&accounting), 118_000);
        accounting.separate_input_limit = Some(100_000);
        assert_eq!(compaction_threshold(&accounting), 98_000);
    }

    #[test]
    fn the_meter_says_what_is_left_and_how_far_compaction_is() {
        let usage = ModelUsage {
            input_tokens: 40_000,
            output_tokens: 2_000,
            total_tokens: 42_000,
            reasoning_tokens: None,
            cached_input_tokens: None,
            context_window_tokens: Some(128_000),
            turn_total: None,
        };
        let text = context_detail(Some(&usage), Some(&accounting(50_000)), 90_000);
        assert!(text.contains("42k of 128k tokens (32%)"), "{text}");
        assert!(text.contains("Free: 86k tokens"), "{text}");
        assert!(
            text.contains("Compaction: in about 68k tokens, at 118k"),
            "{text}"
        );
        assert!(text.contains("Used this session: 90k tokens"), "{text}");
        assert_eq!(context_left_label(Some(&usage)), "86k left");
        let unknown = context_detail(Some(&usage), None, 0);
        assert!(
            unknown.contains("known after the next request"),
            "{unknown}"
        );
        assert_eq!(
            context_detail(None, None, 0),
            "Session context: not reported yet"
        );
    }

    #[test]
    fn the_session_cost_counts_only_priced_models_and_says_so() {
        let mut by_model = BTreeMap::new();
        by_model.insert(
            "a".to_owned(),
            TokenCounts {
                input: 1_000_000,
                cached_input: 250_000,
                output: 100_000,
            },
        );
        by_model.insert(
            "b".to_owned(),
            TokenCounts {
                input: 10,
                cached_input: 0,
                output: 10,
            },
        );
        let mut settings = UsageSettings::default();
        let empty = session_report(&by_model, &settings);
        assert!(empty.cost.is_empty() && !empty.cost_partial);
        assert_eq!(empty.cache, "Cache hits: 250k cached (24%)");
        settings.set_price(
            "a",
            Some(argentum_domain::usage_settings::ModelPrice {
                model: "a".into(),
                input: 1_000_000,
                cached_input: None,
                output: 2_000_000,
            }),
        );
        let report = session_report(&by_model, &settings);
        assert_eq!(report.rows[0].cost, "$1.20");
        assert!(report.cost_partial);
        assert_eq!(report.cost_short, "$1.20+");
        assert!(report.cost.contains("without a price"), "{}", report.cost);
        assert_eq!(report.rows[0].input_price, "1");
        assert_eq!(report.rows[1].input_price, "");
    }

    #[test]
    fn the_status_bar_shows_the_tighter_limit() {
        let window = |limit, remaining| argentum_domain::RateLimitWindow {
            limit: Some(limit),
            remaining: Some(remaining),
            resets_at_unix_seconds: None,
        };
        let limits = ProviderRateLimits {
            requests: Some(window(50, 40)),
            tokens: Some(window(100_000, 5_000)),
            observed_at_unix_seconds: 0,
        };
        assert_eq!(status_limits_label(Some(&limits)), "Tokens 5k of 100k left");
        assert_eq!(status_limits_label(None), "");
    }

    #[test]
    fn go_status_shows_the_most_used_window_or_when_the_limit_lifts() {
        use argentum_domain::{GoUsage, GoUsageWindow, GoUsageWindowKind};
        let window = |kind, percent, limited, resets| GoUsageWindow {
            kind,
            percent,
            limited,
            resets_at_unix_seconds: resets,
        };
        let ok = GoUsage {
            windows: vec![
                window(
                    GoUsageWindowKind::Rolling,
                    12,
                    false,
                    Some(1_000 + 3 * 3600 + 1200),
                ),
                window(GoUsageWindowKind::Weekly, 41, false, None),
            ],
        };
        let (label, tip, fraction, limited) = go_status(&ok, 1_000);
        assert_eq!(label, "Go 41%");
        assert_eq!(tip, "Rolling 12% used, resets in 3h 20m. Weekly 41% used");
        assert!(!limited && (fraction - 0.41).abs() < 1e-6);
        let rows = go_window_rows(&ok, 1_000);
        assert_eq!(rows[0].value, "12% used");
        assert_eq!(rows[0].reset, "Resets in 3h 20m");
        assert_eq!(rows[1].reset, "");
        let blocked = GoUsage {
            windows: vec![
                window(GoUsageWindowKind::Rolling, 100, true, Some(1_000 + 600)),
                window(
                    GoUsageWindowKind::Weekly,
                    100,
                    true,
                    Some(1_000 + 2 * 86_400 + 3600),
                ),
                window(GoUsageWindowKind::Monthly, 30, false, None),
            ],
        };
        let (label, _, fraction, limited) = go_status(&blocked, 1_000);
        assert_eq!(label, "Go limited, resets in 2d 1h");
        assert!(limited && fraction == 1.0);
        assert_eq!(go_window_rows(&blocked, 1_000)[0].value, "Limit reached");
        assert_eq!(go_status(&GoUsage { windows: vec![] }, 0).0, "");
    }
}
