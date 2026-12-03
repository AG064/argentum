// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The rate limits a provider reports in the headers of replies the owner
//! already receives: OpenAI-style `x-ratelimit-*` and Anthropic-style
//! `anthropic-ratelimit-*` headers.
//!
//! Nothing is requested for this. The latest values for each endpoint are
//! kept in memory only, for this process. They are never written to the
//! store, logged or sent anywhere.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use argentum_domain::{ProviderRateLimits, RateLimitWindow};
use reqwest::header::HeaderMap;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use url::Url;

/// The header names one window uses, for each family of providers.
struct WindowHeaders {
    limit: &'static str,
    remaining: &'static str,
    reset: &'static str,
}

const REQUESTS: [WindowHeaders; 2] = [
    WindowHeaders {
        limit: "x-ratelimit-limit-requests",
        remaining: "x-ratelimit-remaining-requests",
        reset: "x-ratelimit-reset-requests",
    },
    WindowHeaders {
        limit: "anthropic-ratelimit-requests-limit",
        remaining: "anthropic-ratelimit-requests-remaining",
        reset: "anthropic-ratelimit-requests-reset",
    },
];

const TOKENS: [WindowHeaders; 2] = [
    WindowHeaders {
        limit: "x-ratelimit-limit-tokens",
        remaining: "x-ratelimit-remaining-tokens",
        reset: "x-ratelimit-reset-tokens",
    },
    WindowHeaders {
        limit: "anthropic-ratelimit-tokens-limit",
        remaining: "anthropic-ratelimit-tokens-remaining",
        reset: "anthropic-ratelimit-tokens-reset",
    },
];

/// The latest rate limits per endpoint, in this process only.
static LATEST: OnceLock<Mutex<BTreeMap<String, ProviderRateLimits>>> = OnceLock::new();

fn now_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Keeps the limits a reply carried for its endpoint. A reply without any
/// rate-limit header leaves the previous values in place; the time shown
/// tells the owner how old they are.
pub(crate) fn record_reply_headers(endpoint: &Url, headers: &HeaderMap) {
    let Some(limits) = rate_limits_from_headers(headers, now_unix_seconds()) else {
        return;
    };
    let latest = LATEST.get_or_init(|| Mutex::new(BTreeMap::new()));
    latest
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(endpoint_key(endpoint), limits);
}

/// Keeps `limits` as the latest for `endpoint`, as a reply's headers would.
/// Nothing is sent. Returns `false` when the endpoint is not a valid URL.
pub fn remember_rate_limits(endpoint: &str, limits: ProviderRateLimits) -> bool {
    let Ok(endpoint) = Url::parse(endpoint) else {
        return false;
    };
    let latest = LATEST.get_or_init(|| Mutex::new(BTreeMap::new()));
    latest
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(endpoint_key(&endpoint), limits);
    true
}

/// The latest rate limits this process saw from an endpoint, when it has seen
/// any. The endpoint is matched as a parsed URL.
pub fn latest_rate_limits(endpoint: &str) -> Option<ProviderRateLimits> {
    let endpoint = Url::parse(endpoint).ok()?;
    let latest = LATEST.get()?;
    latest
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&endpoint_key(&endpoint))
        .cloned()
}

/// The key for an endpoint: its URL with a trailing slash on the path, so
/// `https://host/v1` and `https://host/v1/` are one endpoint.
fn endpoint_key(endpoint: &Url) -> String {
    let mut key = endpoint.clone();
    if !key.path().ends_with('/') {
        let path = format!("{}/", key.path());
        key.set_path(&path);
    }
    key.to_string()
}

/// The rate limits in one reply's headers, or `None` when it has none.
pub(crate) fn rate_limits_from_headers(
    headers: &HeaderMap,
    now_unix: u64,
) -> Option<ProviderRateLimits> {
    let text = |name: &str| headers.get(name).and_then(|value| value.to_str().ok());
    let window = |names: &[WindowHeaders; 2]| {
        names.iter().find_map(|names| {
            let limit = text(names.limit);
            let remaining = text(names.remaining);
            let reset = text(names.reset);
            if limit.is_none() && remaining.is_none() && reset.is_none() {
                return None;
            }
            Some(RateLimitWindow {
                limit: limit.and_then(parse_count),
                remaining: remaining.and_then(parse_count),
                resets_at_unix_seconds: reset.and_then(|reset| parse_reset(reset, now_unix)),
            })
        })
    };
    let requests = window(&REQUESTS);
    let tokens = window(&TOKENS);
    if requests.is_none() && tokens.is_none() {
        return None;
    }
    Some(ProviderRateLimits {
        requests,
        tokens,
        observed_at_unix_seconds: now_unix,
    })
}

fn parse_count(text: &str) -> Option<u64> {
    text.trim().parse().ok()
}

/// A reset time: a relative duration such as `20ms`, `1.5s`, `6m0s` or
/// `1h2m3s` (OpenAI), or an RFC 3339 instant (Anthropic). Returns Unix
/// seconds, rounded up.
pub(crate) fn parse_reset(text: &str, now_unix: u64) -> Option<u64> {
    let text = text.trim();
    if let Some(seconds) = parse_duration_seconds(text) {
        return Some(now_unix.saturating_add(seconds));
    }
    let instant = OffsetDateTime::parse(text, &Rfc3339).ok()?;
    u64::try_from(instant.unix_timestamp()).ok()
}

/// Seconds in a duration written as one or more number and unit pairs, with
/// units `h`, `m`, `s` and `ms`. Rounded up to whole seconds.
fn parse_duration_seconds(text: &str) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    let mut total_ms: f64 = 0.0;
    let mut rest = text;
    while !rest.is_empty() {
        let number_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        if number_end == 0 {
            return None;
        }
        let number: f64 = rest[..number_end].parse().ok()?;
        rest = &rest[number_end..];
        let unit_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let factor_ms = match &rest[..unit_end] {
            "ms" => 1.0,
            "s" => 1_000.0,
            "m" => 60_000.0,
            "h" => 3_600_000.0,
            _ => return None,
        };
        total_ms += number * factor_ms;
        rest = &rest[unit_end..];
    }
    if !total_ms.is_finite() || total_ms < 0.0 {
        return None;
    }
    Some((total_ms / 1_000.0).ceil() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::{HeaderName, HeaderValue};

    /// Headers as OpenAI sends them on a chat completion reply.
    fn openai_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("x-ratelimit-limit-requests", "500"),
            ("x-ratelimit-remaining-requests", "499"),
            ("x-ratelimit-reset-requests", "120ms"),
            ("x-ratelimit-limit-tokens", "200000"),
            ("x-ratelimit-remaining-tokens", "187452"),
            ("x-ratelimit-reset-tokens", "6m0s"),
        ] {
            headers.insert(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
        headers
    }

    /// Headers as Anthropic sends them on a Messages reply.
    fn anthropic_headers() -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("anthropic-ratelimit-requests-limit", "1000"),
            ("anthropic-ratelimit-requests-remaining", "998"),
            ("anthropic-ratelimit-requests-reset", "2026-12-01T10:00:30Z"),
            ("anthropic-ratelimit-tokens-limit", "80000"),
            ("anthropic-ratelimit-tokens-remaining", "0"),
            ("anthropic-ratelimit-tokens-reset", "2026-12-01T10:01:00Z"),
        ] {
            headers.insert(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
        }
        headers
    }

    #[test]
    fn openai_headers_give_requests_and_tokens_with_relative_resets() {
        let now = 1_000;
        let limits = rate_limits_from_headers(&openai_headers(), now).unwrap();
        assert_eq!(limits.observed_at_unix_seconds, now);
        let requests = limits.requests.unwrap();
        assert_eq!(requests.limit, Some(500));
        assert_eq!(requests.remaining, Some(499));
        // 120 ms rounds up to the next whole second.
        assert_eq!(requests.resets_at_unix_seconds, Some(1_001));
        let tokens = limits.tokens.unwrap();
        assert_eq!(tokens.limit, Some(200_000));
        assert_eq!(tokens.remaining, Some(187_452));
        assert_eq!(tokens.resets_at_unix_seconds, Some(1_360));
    }

    #[test]
    fn anthropic_headers_give_absolute_resets() {
        let now = 1_000;
        let limits = rate_limits_from_headers(&anthropic_headers(), now).unwrap();
        let requests = limits.requests.unwrap();
        assert_eq!(requests.limit, Some(1_000));
        assert_eq!(requests.remaining, Some(998));
        assert_eq!(requests.resets_at_unix_seconds, Some(1_796_119_230));
        let tokens = limits.tokens.unwrap();
        assert_eq!(tokens.remaining, Some(0));
        assert_eq!(tokens.resets_at_unix_seconds, Some(1_796_119_260));
    }

    #[test]
    fn a_reply_without_rate_limit_headers_gives_none() {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static("content-type"),
            HeaderValue::from_static("text/event-stream"),
        );
        assert_eq!(rate_limits_from_headers(&headers, 1_000), None);
    }

    #[test]
    fn a_window_with_only_some_headers_keeps_only_those_values() {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static("x-ratelimit-remaining-requests"),
            HeaderValue::from_static("3"),
        );
        let limits = rate_limits_from_headers(&headers, 5).unwrap();
        assert_eq!(limits.tokens, None);
        let requests = limits.requests.unwrap();
        assert_eq!(requests.limit, None);
        assert_eq!(requests.remaining, Some(3));
        assert_eq!(requests.resets_at_unix_seconds, None);
    }

    #[test]
    fn unreadable_values_are_left_out_instead_of_guessed() {
        let mut headers = HeaderMap::new();
        headers.insert(
            HeaderName::from_static("x-ratelimit-limit-tokens"),
            HeaderValue::from_static("many"),
        );
        headers.insert(
            HeaderName::from_static("x-ratelimit-reset-tokens"),
            HeaderValue::from_static("soon"),
        );
        let tokens = rate_limits_from_headers(&headers, 5)
            .unwrap()
            .tokens
            .unwrap();
        assert_eq!(tokens.limit, None);
        assert_eq!(tokens.resets_at_unix_seconds, None);
    }

    #[test]
    fn duration_resets_accept_openai_units() {
        assert_eq!(parse_duration_seconds("20ms"), Some(1));
        assert_eq!(parse_duration_seconds("1.5s"), Some(2));
        assert_eq!(parse_duration_seconds("6m0s"), Some(360));
        assert_eq!(parse_duration_seconds("1h2m3s"), Some(3_723));
        assert_eq!(parse_duration_seconds(""), None);
        assert_eq!(parse_duration_seconds("6"), None);
        assert_eq!(parse_duration_seconds("6d"), None);
    }

    fn seen_key() -> Option<ProviderRateLimits> {
        latest_rate_limits("https://rate-limit-test.invalid/v1/")
    }

    #[test]
    fn the_latest_limits_are_kept_per_endpoint_in_memory() {
        let endpoint = Url::parse("https://rate-limit-test.invalid/v1/").unwrap();
        record_reply_headers(&endpoint, &openai_headers());
        let seen = latest_rate_limits("https://rate-limit-test.invalid/v1/").unwrap();
        assert_eq!(seen.requests.clone().unwrap().remaining, Some(499));
        assert_eq!(
            latest_rate_limits("https://rate-limit-test.invalid/v1"),
            seen_key()
        );
        assert_eq!(
            latest_rate_limits("https://rate-limit-test.invalid/other/"),
            None
        );
        assert_eq!(latest_rate_limits("not a url"), None);
        // A reply without limit headers keeps the values already seen.
        record_reply_headers(&endpoint, &HeaderMap::new());
        assert_eq!(
            latest_rate_limits("https://rate-limit-test.invalid/v1/"),
            Some(seen)
        );
    }
}
