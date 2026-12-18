// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A custom usage source: an address the owner added in Settings or with
//! `argentum usage source add`, read with a GET.
//!
//! The owner's own act of adding the address is the approval for this network
//! use, for that one address only. The saved key, when there is one, goes only
//! into the authorization header of the request to that exact address. The
//! request follows no redirect, so the key cannot reach another host, and the
//! reply is read with a size bound of 1 MiB and parsed strictly. A model, a
//! prompt, a provider reply or a remote client cannot add a source or change
//! its address.
//!
//! The reply is a small JSON document, described in `docs/PROVIDERS.md`:
//!
//! ```json
//! {
//!   "windows": [
//!     { "kind": "session", "label": "5-hour", "used_percent": 42, "resets_at": "2026-12-20T10:00:00Z" }
//!   ],
//!   "balance": { "amount": "12.40", "currency": "USD", "lines": ["Credits: $20.00"] }
//! }
//! ```

use argentum_domain::usage_settings::UsageSourceConfig;
use argentum_domain::{
    AccountBalance, UsageReport, UsageWindow, UsageWindowKind, MAX_USAGE_LABEL_CHARS,
};
use url::Url;

use super::ProviderError;

/// The most a custom source may answer with.
pub(crate) const MAX_SOURCE_BODY_BYTES: usize = 1024 * 1024;
const MAX_WINDOWS: usize = 12;
const MAX_LINES: usize = 12;
const MAX_LINE_CHARS: usize = 120;

fn invalid(what: &str) -> ProviderError {
    ProviderError::InvalidResponse(format!("usage source reply is not valid: {what}"))
}

/// The address of a source, checked again here even though settings checked it:
/// HTTPS, or plain HTTP only for this computer, with no user name, password,
/// query or fragment.
pub(crate) fn checked_url(source: &UsageSourceConfig) -> Result<Url, ProviderError> {
    source
        .validate()
        .map_err(|reason| ProviderError::UnsafeProbeEndpoint { reason })?;
    let url = Url::parse(&source.url)?;
    let loopback = match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => {
            return Err(ProviderError::UnsafeProbeEndpoint {
                reason: "the address has no host",
            })
        }
    };
    if !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(ProviderError::UnsafeProbeEndpoint {
            reason: "a usage source must be an https address, or http on this computer",
        });
    }
    Ok(url)
}

/// True when the address is on this computer, where no proxy is used.
pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// A printable text of at most `max` characters, trimmed.
fn text(value: &serde_json::Value, max: usize, what: &str) -> Result<String, ProviderError> {
    let text = value.as_str().ok_or_else(|| invalid(what))?;
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(invalid(what));
    }
    Ok(text.trim().to_owned())
}

fn kind(value: Option<&serde_json::Value>) -> Result<UsageWindowKind, ProviderError> {
    match value {
        None | Some(serde_json::Value::Null) => Ok(UsageWindowKind::Other),
        Some(serde_json::Value::String(name)) => match name.as_str() {
            "session" => Ok(UsageWindowKind::Session),
            "weekly" => Ok(UsageWindowKind::Weekly),
            "monthly" => Ok(UsageWindowKind::Monthly),
            "other" => Ok(UsageWindowKind::Other),
            _ => Err(invalid("kind")),
        },
        Some(_) => Err(invalid("kind")),
    }
}

fn window(value: &serde_json::Value) -> Result<UsageWindow, ProviderError> {
    if !value.is_object() {
        return Err(invalid("window"));
    }
    let percent = value
        .get("used_percent")
        .and_then(serde_json::Value::as_f64)
        .filter(|percent| percent.is_finite() && (0.0..=100.0).contains(percent))
        .ok_or_else(|| invalid("used_percent"))?;
    let label = match value.get("label") {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(label) => text(label, MAX_USAGE_LABEL_CHARS, "label")?,
    };
    let mut window = UsageWindow::new(kind(value.get("kind"))?, percent.round() as u8);
    window.label = label;
    window.resets_at_unix_seconds = match value.get("resets_at") {
        None | Some(serde_json::Value::Null) => None,
        Some(reset @ (serde_json::Value::String(_) | serde_json::Value::Number(_))) => {
            super::go_usage::reset_time(reset)?
        }
        Some(_) => return Err(invalid("resets_at")),
    };
    Ok(window)
}

/// A plain decimal such as "12.40": digits with an optional sign and fraction.
fn plain_decimal(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit())
        && fraction.chars().all(|c| c.is_ascii_digit())
        && text.len() <= 24
}

fn symbol(code: &str) -> String {
    match code {
        "USD" => "$".to_owned(),
        "EUR" => "\u{20ac}".to_owned(),
        "GBP" => "\u{a3}".to_owned(),
        "CNY" | "JPY" => "\u{a5}".to_owned(),
        other => format!("{other} "),
    }
}

fn balance(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    if !value.is_object() {
        return Err(invalid("balance"));
    }
    // The amount is a string, or a plain finite JSON number.
    let amount = match value.get("amount") {
        Some(serde_json::Value::String(amount)) if plain_decimal(amount) => amount.clone(),
        Some(serde_json::Value::Number(number)) => number
            .as_f64()
            .filter(|number| number.is_finite() && number.abs() < 1e12)
            .map(|number| format!("{number:.2}"))
            .ok_or_else(|| invalid("amount"))?,
        _ => return Err(invalid("amount")),
    };
    let currency = match value.get("currency") {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(code))
            if (1..=8).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            code.clone()
        }
        Some(_) => return Err(invalid("currency")),
    };
    let short = match (currency.as_str(), amount.strip_prefix('-')) {
        ("", _) => amount.clone(),
        (code, Some(rest)) => format!("-{}{rest}", symbol(code)),
        (code, None) => format!("{}{amount}", symbol(code)),
    };
    let lines = match value.get("lines") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(lines)) if lines.len() <= MAX_LINES => lines
            .iter()
            .map(|line| text(line, MAX_LINE_CHARS, "lines"))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(invalid("lines")),
    };
    Ok(AccountBalance {
        remaining: if currency.is_empty() {
            amount
        } else {
            format!("{amount} {currency}")
        },
        detail: String::new(),
        lines: if lines.is_empty() {
            vec![format!("Balance: {short}")]
        } else {
            lines
        },
        short,
    })
}

/// The report from a source's JSON reply. Both parts are optional, but a reply
/// with neither is refused, and so is any part that is malformed.
pub(crate) fn parse(body: &[u8]) -> Result<UsageReport, ProviderError> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|_| invalid("not JSON"))?;
    if !value.is_object() {
        return Err(invalid("not an object"));
    }
    let windows = match value.get("windows") {
        None | Some(serde_json::Value::Null) => Vec::new(),
        Some(serde_json::Value::Array(windows)) if windows.len() <= MAX_WINDOWS => {
            windows.iter().map(window).collect::<Result<Vec<_>, _>>()?
        }
        Some(_) => return Err(invalid("windows")),
    };
    let balance = match value.get("balance") {
        None | Some(serde_json::Value::Null) => None,
        Some(balance_value) => Some(balance(balance_value)?),
    };
    if windows.is_empty() && balance.is_none() {
        return Err(invalid("no windows and no balance"));
    }
    Ok(UsageReport { windows, balance })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str) -> UsageSourceConfig {
        UsageSourceConfig {
            id: "usage-1".into(),
            label: "Team".into(),
            url: url.into(),
        }
    }

    #[test]
    fn a_documented_reply_is_read() {
        let body = br#"{"windows":[{"kind":"session","label":"5-hour","used_percent":42.4,"resets_at":"2026-12-20T10:00:00Z"},{"kind":"weekly","used_percent":7},{"label":"Seats","used_percent":100,"resets_at":1797000000}],"balance":{"amount":"12.40","currency":"USD","lines":["Credits: $20.00","Used: $7.60"]}}"#;
        let report = parse(body).unwrap();
        assert_eq!(report.windows.len(), 3);
        assert_eq!(report.windows[0].name(), "5-hour");
        assert_eq!(report.windows[0].percent, 42);
        assert_eq!(
            report.windows[0].resets_at_unix_seconds,
            Some(1_797_760_800)
        );
        assert_eq!(report.windows[1].name(), "Weekly");
        assert_eq!(report.windows[2].kind, UsageWindowKind::Other);
        assert_eq!(report.windows[2].short_name(), "Sea");
        assert_eq!(
            report.windows[2].resets_at_unix_seconds,
            Some(1_797_000_000)
        );
        let balance = report.balance.unwrap();
        assert_eq!(balance.short, "$12.40");
        assert_eq!(balance.remaining, "12.40 USD");
        assert_eq!(balance.lines, ["Credits: $20.00", "Used: $7.60"]);
    }

    #[test]
    fn either_part_alone_is_enough_and_a_bare_amount_has_no_sign() {
        let only_windows = parse(br#"{"windows":[{"used_percent":5}]}"#).unwrap();
        assert!(only_windows.balance.is_none());
        let only_balance = parse(br#"{"balance":{"amount":"3"}}"#).unwrap();
        let balance = only_balance.balance.unwrap();
        assert_eq!(balance.short, "3");
        assert_eq!(balance.lines, ["Balance: 3"]);
        let number = parse(br#"{"balance":{"amount":2.5,"currency":"EUR"}}"#).unwrap();
        assert_eq!(number.balance.unwrap().short, "\u{20ac}2.50");
        let negative = parse(br#"{"balance":{"amount":"-0.5","currency":"USD"}}"#).unwrap();
        assert_eq!(negative.balance.unwrap().short, "-$0.5");
    }

    #[test]
    fn malformed_replies_are_refused_not_shown_as_zero() {
        for body in [
            &b"not json"[..],
            b"[]",
            b"{}",
            br#"{"windows":[]}"#,
            br#"{"windows":[{}]}"#,
            br#"{"windows":[{"used_percent":"5"}]}"#,
            br#"{"windows":[{"used_percent":101}]}"#,
            br#"{"windows":[{"used_percent":-1}]}"#,
            br#"{"windows":[{"used_percent":5,"kind":"daily"}]}"#,
            br#"{"windows":[{"used_percent":5,"label":7}]}"#,
            br#"{"windows":[{"used_percent":5,"resets_at":"soon"}]}"#,
            br#"{"windows":[{"used_percent":5,"resets_at":true}]}"#,
            br#"{"windows":5}"#,
            br#"{"balance":5}"#,
            br#"{"balance":{}}"#,
            br#"{"balance":{"amount":""}}"#,
            br#"{"balance":{"amount":"1e9"}}"#,
            br#"{"balance":{"amount":"12,5"}}"#,
            br#"{"balance":{"amount":null}}"#,
            br#"{"balance":{"amount":"1","currency":"US D"}}"#,
            br#"{"balance":{"amount":"1","lines":"x"}}"#,
            br#"{"balance":{"amount":"1","lines":[1]}}"#,
        ] {
            assert!(parse(body).is_err(), "{}", String::from_utf8_lossy(body));
        }
        let many = format!(
            r#"{{"windows":[{}]}}"#,
            vec![r#"{"used_percent":1}"#; MAX_WINDOWS + 1].join(",")
        );
        assert!(parse(many.as_bytes()).is_err());
        let long = format!(
            r#"{{"windows":[{{"used_percent":1,"label":"{}"}}]}}"#,
            "x".repeat(41)
        );
        assert!(parse(long.as_bytes()).is_err());
        let control = r#"{"windows":[{"used_percent":1,"label":"a\u0007b"}]}"#;
        assert!(parse(control.as_bytes()).is_err());
    }

    #[test]
    fn only_https_or_this_computer_may_be_read() {
        assert!(checked_url(&source("https://usage.example.com/me")).is_ok());
        assert!(checked_url(&source("http://127.0.0.1:8080/usage")).is_ok());
        assert!(checked_url(&source("http://localhost:8080/usage")).is_ok());
        assert!(checked_url(&source("http://[::1]:8080/usage")).is_ok());
        for refused in [
            "http://usage.example.com/me",
            "http://10.0.0.5/usage",
            "https://user:secret@usage.example.com/",
            "https://usage.example.com/?key=1",
            "ftp://usage.example.com/",
            "",
        ] {
            assert!(checked_url(&source(refused)).is_err(), "{refused}");
        }
        assert!(is_loopback(&Url::parse("http://127.0.0.1:1/").unwrap()));
        assert!(!is_loopback(&Url::parse("https://example.com/").unwrap()));
    }
}
