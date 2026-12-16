// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The OpenCode Go allowance windows: rolling, weekly and monthly.
//!
//! They are read only when the owner opens Usage or a run finishes, from
//! `GET https://opencode.ai/zen/go/v1/usage`, with the key the owner saved for
//! the OpenCode Go profile. The key goes only into the authorization header; it
//! is never logged, stored or returned. The reply is untrusted: it is read with
//! a size bound, parsed strictly, and every number is clamped.

use argentum_domain::{GoUsage, GoUsageWindow, GoUsageWindowKind};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use url::Url;

use super::ProviderError;

/// The usage URL for an OpenCode Go endpoint, on the endpoint's own host.
pub(crate) fn url(endpoint: &Url) -> Result<Url, ProviderError> {
    Ok(endpoint.join("/zen/go/v1/usage")?)
}

/// Dates before this are not a reset time (2001-09-09 in seconds). It tells
/// seconds from milliseconds when the service sends a bare number.
const MILLISECOND_THRESHOLD: u64 = 100_000_000_000;
/// A reset more than ten years out is not believable.
const MAX_RESET_SECONDS: u64 = 4_102_444_800;

fn invalid(what: &str) -> ProviderError {
    ProviderError::InvalidResponse(format!("usage reply is not valid: {what}"))
}

fn reset_time(value: &serde_json::Value) -> Result<Option<u64>, ProviderError> {
    let seconds = match value {
        serde_json::Value::Null => return Ok(None),
        serde_json::Value::String(text) => {
            let parsed = OffsetDateTime::parse(text, &Rfc3339)
                .map_err(|_| invalid("reset time"))?
                .unix_timestamp();
            u64::try_from(parsed).map_err(|_| invalid("reset time"))?
        }
        serde_json::Value::Number(number) => {
            let raw = number.as_u64().ok_or_else(|| invalid("reset time"))?;
            if raw >= MILLISECOND_THRESHOLD {
                raw / 1000
            } else {
                raw
            }
        }
        _ => return Err(invalid("reset time")),
    };
    if seconds > MAX_RESET_SECONDS {
        return Err(invalid("reset time"));
    }
    Ok(Some(seconds))
}

fn window(
    kind: GoUsageWindowKind,
    value: &serde_json::Value,
) -> Result<GoUsageWindow, ProviderError> {
    let status = value
        .get("status")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| invalid("status"))?;
    let limited = match status {
        "ok" => false,
        "rate-limited" => true,
        _ => return Err(invalid("status")),
    };
    let percent = value
        .get("percent")
        .and_then(serde_json::Value::as_f64)
        .filter(|percent| percent.is_finite())
        .ok_or_else(|| invalid("percent"))?;
    Ok(GoUsageWindow {
        kind,
        // Clamped to 0 to 100, and a window the service calls limited shows full.
        percent: percent.clamp(0.0, 100.0).round() as u8,
        limited,
        resets_at_unix_seconds: value.get("resetsAt").map(reset_time).transpose()?.flatten(),
    })
}

/// The windows from the service's JSON reply. At least one must be present.
pub(crate) fn parse(body: &[u8]) -> Result<GoUsage, ProviderError> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| invalid("not JSON"))?;
    let usage = value.get("usage").ok_or_else(|| invalid("no usage"))?;
    let mut windows = Vec::new();
    for (key, kind) in [
        ("rolling", GoUsageWindowKind::Rolling),
        ("weekly", GoUsageWindowKind::Weekly),
        ("monthly", GoUsageWindowKind::Monthly),
    ] {
        match usage.get(key) {
            None | Some(serde_json::Value::Null) => {}
            Some(value) => windows.push(window(kind, value)?),
        }
    }
    if windows.is_empty() {
        return Err(invalid("no windows"));
    }
    Ok(GoUsage { windows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_reply_is_read_in_order() {
        let body = br#"{"usage":{"monthly":{"status":"ok","percent":12.4,"resetsAt":"2026-12-31T00:00:00Z"},"rolling":{"status":"ok","percent":3,"resetsAt":"2026-12-16T15:00:00.000Z"},"weekly":{"status":"ok","percent":40,"resetsAt":1797000000}}}"#;
        let usage = parse(body).unwrap();
        let kinds = usage.windows.iter().map(|w| w.kind).collect::<Vec<_>>();
        assert_eq!(
            kinds,
            [
                GoUsageWindowKind::Rolling,
                GoUsageWindowKind::Weekly,
                GoUsageWindowKind::Monthly
            ]
        );
        assert_eq!(usage.windows[0].percent, 3);
        assert_eq!(usage.windows[1].resets_at_unix_seconds, Some(1_797_000_000));
        assert_eq!(usage.windows[2].percent, 12);
        assert_eq!(usage.windows[2].resets_at_unix_seconds, Some(1_798_675_200));
        assert!(usage.windows.iter().all(|w| !w.limited));
    }

    #[test]
    fn rate_limited_window_is_flagged_and_percent_is_clamped() {
        let body = br#"{"usage":{"rolling":{"status":"rate-limited","percent":250,"resetsAt":"2026-12-16T15:00:00Z"},"weekly":{"status":"ok","percent":-5}}}"#;
        let usage = parse(body).unwrap();
        assert!(usage.windows[0].limited);
        assert_eq!(usage.windows[0].percent, 100);
        assert_eq!(usage.windows[1].percent, 0);
        assert_eq!(usage.windows[1].resets_at_unix_seconds, None);
    }

    #[test]
    fn millisecond_reset_times_become_seconds() {
        let body = br#"{"usage":{"rolling":{"status":"ok","percent":1,"resetsAt":1797000000000}}}"#;
        assert_eq!(
            parse(body).unwrap().windows[0].resets_at_unix_seconds,
            Some(1_797_000_000)
        );
    }

    #[test]
    fn malformed_replies_are_refused() {
        for body in [
            &b"not json"[..],
            b"{}",
            br#"{"usage":{}}"#,
            br#"{"usage":{"rolling":{"status":"ok"}}}"#,
            br#"{"usage":{"rolling":{"percent":5}}}"#,
            br#"{"usage":{"rolling":{"status":"weird","percent":5}}}"#,
            br#"{"usage":{"rolling":{"status":"ok","percent":"5"}}}"#,
            br#"{"usage":{"rolling":{"status":"ok","percent":5,"resetsAt":"yesterday"}}}"#,
            br#"{"usage":{"rolling":{"status":"ok","percent":5,"resetsAt":true}}}"#,
            br#"{"usage":{"rolling":{"status":"ok","percent":5,"resetsAt":99999999999999}}}"#,
            br#"{"usage":{"rolling":{"status":"ok","percent":5,"resetsAt":"1969-12-31T00:00:00Z"}}}"#,
        ] {
            assert!(parse(body).is_err(), "{}", String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn url_is_on_the_endpoints_host() {
        let endpoint = Url::parse("https://opencode.ai/inference/go/openai/v1/").unwrap();
        assert_eq!(
            url(&endpoint).unwrap().as_str(),
            "https://opencode.ai/zen/go/v1/usage"
        );
    }
}
