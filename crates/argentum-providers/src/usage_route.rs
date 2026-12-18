// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a provider reports about usage, in one shape.
//!
//! Each provider with a known usage address answers with allowance windows,
//! an account balance, or both, and every answer is turned into one
//! `UsageReport`. The report is read for the selected provider (OpenCode Go
//! also when it is not selected), from the provider's own read-only endpoint on
//! the provider's own host, with the key the owner configured for that
//! provider. The key goes only into the request's authorization header; it is
//! never logged, stored or returned. Replies are untrusted: they are read with
//! a size bound and parsed strictly, and an amount that is malformed or
//! missing is refused, never shown as zero.

use argentum_domain::usage_refresh::{usage_source, UsageSource};
use argentum_domain::{AccountBalance, UsageReport, UsageWindow, UsageWindowKind};
use url::Url;

use super::ProviderError;

/// The source for a provider endpoint, by its host. Other providers report
/// nothing, and a custom endpoint never receives the key: the endpoint must be
/// HTTPS on the provider's official host, on the default port and without
/// embedded credentials.
pub(crate) fn for_endpoint(endpoint: &Url) -> Option<UsageSource> {
    if endpoint.scheme() != "https"
        || endpoint.port().is_some()
        || !endpoint.username().is_empty()
        || endpoint.password().is_some()
    {
        return None;
    }
    usage_source(endpoint.as_str())
}

/// The usage URL on the same host as the endpoint.
pub(crate) fn url(source: UsageSource, endpoint: &Url) -> Result<Url, ProviderError> {
    Ok(endpoint.join(match source {
        UsageSource::OpenCodeGo => "/zen/go/v1/usage",
        UsageSource::DeepSeek => "/user/balance",
        UsageSource::OpenRouter => "/api/v1/credits",
        UsageSource::Moonshot => "/v1/users/me/balance",
        UsageSource::SiliconFlow => "/v1/user/info",
        UsageSource::Novita => "/openapi/v1/billing/balance/detail",
        UsageSource::VercelGateway => "/v1/credits",
        UsageSource::MiniMax => "/backend/account/token_plan/remains_percent",
    })?)
}

/// The second place to ask when the first refuses the key. Only OpenRouter
/// has one: the key's own spending limit and use.
pub(crate) fn fallback_url(
    source: UsageSource,
    endpoint: &Url,
) -> Result<Option<Url>, ProviderError> {
    Ok(match source {
        UsageSource::OpenRouter => Some(endpoint.join("/api/v1/key")?),
        _ => None,
    })
}

/// True when this refusal means the key has nothing to report, not that the
/// read failed: an OpenCode Go key without a Go allowance, or a MiniMax key
/// that is not a coding plan key.
pub(crate) fn refusal_means_nothing(source: UsageSource, status: u16) -> bool {
    match source {
        UsageSource::OpenCodeGo => status == 403,
        UsageSource::MiniMax => matches!(status, 401 | 403),
        _ => false,
    }
}

/// The report from the provider's JSON reply.
pub(crate) fn parse(source: UsageSource, body: &[u8]) -> Result<UsageReport, ProviderError> {
    if source == UsageSource::OpenCodeGo {
        return super::go_usage::parse(body);
    }
    let value = json(body)?;
    let report = |balance: AccountBalance| UsageReport {
        windows: Vec::new(),
        balance: Some(balance),
    };
    match source {
        UsageSource::OpenCodeGo => unreachable!("handled above"),
        UsageSource::DeepSeek => parse_deepseek(&value).map(report),
        UsageSource::OpenRouter => parse_credits(&value).map(report),
        UsageSource::Moonshot => parse_moonshot(&value).map(report),
        UsageSource::SiliconFlow => parse_siliconflow(&value).map(report),
        UsageSource::Novita => parse_novita(&value).map(report),
        UsageSource::VercelGateway => parse_vercel(&value),
        UsageSource::MiniMax => parse_minimax(&value),
    }
}

/// The report from the reply of the fallback URL.
pub(crate) fn parse_fallback(
    source: UsageSource,
    body: &[u8],
) -> Result<UsageReport, ProviderError> {
    let value = json(body)?;
    match source {
        UsageSource::OpenRouter => parse_key(&value).map(|balance| UsageReport {
            windows: Vec::new(),
            balance: Some(balance),
        }),
        _ => Err(invalid()),
    }
}

fn invalid() -> ProviderError {
    ProviderError::InvalidResponse("balance reply has an unknown shape".into())
}

fn json(body: &[u8]) -> Result<serde_json::Value, ProviderError> {
    serde_json::from_slice(body).map_err(|_| invalid())
}

/// The symbol for a currency code, or the code and a space for any other.
fn symbol(code: &str) -> String {
    match code {
        "USD" => "$".to_owned(),
        "CNY" => "\u{a5}".to_owned(),
        "EUR" => "\u{20ac}".to_owned(),
        "GBP" => "\u{a3}".to_owned(),
        other => format!("{other} "),
    }
}

/// A plain decimal string such as "110.00": digits with an optional sign and
/// fraction, and nothing else.
fn decimal(text: &str) -> Option<&str> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let plain = !whole.is_empty()
        && whole.chars().all(|c| c.is_ascii_digit())
        && fraction.chars().all(|c| c.is_ascii_digit())
        && text.len() <= 24;
    plain.then_some(text)
}

/// An amount with its symbol, the minus sign first: "-$0.50".
fn money(code: &str, amount: &str) -> String {
    match amount.strip_prefix('-') {
        Some(rest) => format!("-{}{rest}", symbol(code)),
        None => format!("{}{amount}", symbol(code)),
    }
}

fn parse_deepseek(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    let infos = value
        .get("balance_infos")
        .and_then(serde_json::Value::as_array)
        .filter(|infos| !infos.is_empty() && infos.len() <= 8)
        .ok_or_else(invalid)?;
    let several = infos.len() > 1;
    let mut balance = AccountBalance::default();
    let mut shorts = Vec::new();
    for (index, info) in infos.iter().enumerate() {
        let text = |key: &str| info.get(key).and_then(serde_json::Value::as_str);
        let currency = text("currency")
            .filter(|code| {
                (1..=8).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric())
            })
            .ok_or_else(invalid)?;
        let total = text("total_balance")
            .and_then(decimal)
            .ok_or_else(invalid)?;
        // Granted and topped up are optional, but never malformed.
        let part = |key: &str| match info.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(text)) => decimal(text).map(Some).ok_or_else(invalid),
            Some(_) => Err(invalid()),
        };
        let granted = part("granted_balance")?;
        let topped_up = part("topped_up_balance")?;
        if index == 0 {
            balance.remaining = format!("{total} {currency}");
        }
        shorts.push(money(currency, total));
        let label = |name: &str| {
            if several {
                format!("{currency} {}", name.to_lowercase())
            } else {
                name.to_owned()
            }
        };
        balance
            .lines
            .push(format!("{}: {}", label("Total"), money(currency, total)));
        if let Some(granted) = granted {
            balance.lines.push(format!(
                "{}: {}",
                label("Granted"),
                money(currency, granted)
            ));
        }
        if let Some(topped_up) = topped_up {
            balance.lines.push(format!(
                "{}: {}",
                label("Topped up"),
                money(currency, topped_up)
            ));
        }
    }
    balance.short = shorts.join(" \u{b7} ");
    if value.get("is_available") == Some(&serde_json::Value::Bool(false)) {
        balance.detail = "The provider says the balance is not enough to send requests.".into();
        balance
            .lines
            .push("The balance is not enough to send requests.".into());
    }
    Ok(balance)
}

fn number(data: &serde_json::Value, key: &str) -> Result<Option<f64>, ProviderError> {
    match data.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|number| number.is_finite() && number.abs() < 1e12)
            .map(Some)
            .ok_or_else(invalid),
    }
}

fn parse_credits(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    let data = value.get("data").ok_or_else(invalid)?;
    let total = number(data, "total_credits")?.ok_or_else(invalid)?;
    let used = number(data, "total_usage")?.ok_or_else(invalid)?;
    let left = total - used;
    let mut lines = vec![
        format!("Credits: ${total:.2}"),
        format!("Used: ${used:.2}"),
        format!("Remaining: {}", dollars(left)),
    ];
    if total <= 0.0 {
        lines.push("No credits bought yet. Free tier limits apply.".into());
    }
    Ok(AccountBalance {
        remaining: format!("{left:.2} USD"),
        detail: format!("{used:.2} of {total:.2} USD in credits used"),
        short: dollars(left),
        lines,
    })
}

fn parse_key(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    let data = value.get("data").ok_or_else(invalid)?;
    let used = number(data, "usage")?.ok_or_else(invalid)?;
    let limit = number(data, "limit")?;
    let left = number(data, "limit_remaining")?;
    let free = data.get("is_free_tier") == Some(&serde_json::Value::Bool(true));
    let mut lines = Vec::new();
    let (remaining, short, detail) = match (left, limit) {
        (Some(left), limit) => {
            lines.push(match limit {
                Some(limit) => format!("Key limit remaining: {} of ${limit:.2}", dollars(left)),
                None => format!("Key limit remaining: {}", dollars(left)),
            });
            (
                format!("{left:.2} USD"),
                dollars(left),
                format!("{used:.2} USD used by this key"),
            )
        }
        (None, _) => {
            lines.push("This key has no spending limit.".into());
            (
                format!("{used:.2} USD used"),
                format!("${used:.2} used"),
                String::new(),
            )
        }
    };
    lines.push(format!("Used by this key: ${used:.2}"));
    if free {
        lines.push("Free tier key. Buy credits to raise the free limits.".into());
    }
    Ok(AccountBalance {
        remaining,
        detail,
        short,
        lines,
    })
}

/// A JSON number as dollars, refusing anything that is not a plain finite
/// amount.
fn required_number(data: &serde_json::Value, key: &str) -> Result<f64, ProviderError> {
    number(data, key)?.ok_or_else(invalid)
}

/// Moonshot: `GET /v1/users/me/balance`. The amounts are JSON numbers in USD.
fn parse_moonshot(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    if value
        .get("code")
        .is_some_and(|code| code.as_i64() != Some(0))
    {
        return Err(invalid());
    }
    let data = value.get("data").ok_or_else(invalid)?;
    let available = required_number(data, "available_balance")?;
    let voucher = number(data, "voucher_balance")?;
    let cash = number(data, "cash_balance")?;
    let mut lines = vec![format!("Available: {}", dollars(available))];
    if let Some(voucher) = voucher {
        lines.push(format!("Voucher: {}", dollars(voucher)));
    }
    if let Some(cash) = cash {
        lines.push(format!("Cash: {}", dollars(cash)));
    }
    let mut detail = String::new();
    if available <= 0.0 {
        detail = "The provider says the balance is not enough to send requests.".into();
        lines.push("The balance is not enough to send requests.".into());
    }
    Ok(AccountBalance {
        remaining: format!("{available:.2} USD"),
        detail,
        short: dollars(available),
        lines,
    })
}

/// SiliconFlow: `GET /v1/user/info`. The amounts are strings and the reply
/// does not say in which currency, so no currency sign is shown.
fn parse_siliconflow(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    if value
        .get("code")
        .is_some_and(|code| code.as_i64() != Some(20000))
    {
        return Err(invalid());
    }
    let data = value.get("data").ok_or_else(invalid)?;
    let text = |key: &str| match data.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(text)) => decimal(text).map(Some).ok_or_else(invalid),
        Some(_) => Err(invalid()),
    };
    let total = text("totalBalance")?.ok_or_else(invalid)?;
    let mut lines = vec![format!("Total: {total}")];
    if let Some(charged) = text("chargeBalance")? {
        lines.push(format!("Charged balance: {charged}"));
    }
    if let Some(balance) = text("balance")? {
        lines.push(format!("Balance: {balance}"));
    }
    Ok(AccountBalance {
        remaining: total.to_owned(),
        detail: String::new(),
        short: total.to_owned(),
        lines,
    })
}

/// An amount in 1/10000 USD, as a string of digits with an optional minus
/// sign, in dollars to the cent: "1000000" is "$100.00".
fn tenths_of_a_cent(text: &str) -> Option<String> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || digits.len() > 15 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let units = digits.parse::<u64>().ok()?;
    let cents = (units + 50) / 100;
    let sign = if text.starts_with('-') && cents > 0 {
        "-"
    } else {
        ""
    };
    Some(format!("{sign}${}.{:02}", cents / 100, cents % 100))
}

/// Novita: `GET /openapi/v1/billing/balance/detail`. Every amount is a string
/// in 1/10000 USD.
fn parse_novita(value: &serde_json::Value) -> Result<AccountBalance, ProviderError> {
    let text = |key: &str| match value.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(text)) => {
            tenths_of_a_cent(text).map(Some).ok_or_else(invalid)
        }
        Some(_) => Err(invalid()),
    };
    let available = text("availableBalance")?.ok_or_else(invalid)?;
    let mut lines = vec![format!("Available: {available}")];
    for (key, name, only_when_set) in [
        ("cashBalance", "Cash", false),
        ("creditLimit", "Credit limit", false),
        ("pendingCharges", "Pending charges", true),
        ("outstandingInvoices", "Outstanding invoices", true),
    ] {
        if let Some(amount) = text(key)? {
            if !(only_when_set && amount == "$0.00") {
                lines.push(format!("{name}: {amount}"));
            }
        }
    }
    let plain = available.replace('$', "");
    Ok(AccountBalance {
        remaining: format!("{plain} USD"),
        detail: String::new(),
        short: available,
        lines,
    })
}

/// A plain decimal string as a number, or a refusal.
fn decimal_value(text: &str) -> Result<f64, ProviderError> {
    decimal(text)
        .and_then(|plain| plain.parse::<f64>().ok())
        .filter(|number| number.is_finite())
        .ok_or_else(invalid)
}

/// Vercel AI Gateway: `GET /v1/credits`. A balance in USD and the total used,
/// both strings, and optionally a token pass that becomes a window.
fn parse_vercel(value: &serde_json::Value) -> Result<UsageReport, ProviderError> {
    fn text<'a>(data: &'a serde_json::Value, key: &str) -> Result<Option<&'a str>, ProviderError> {
        match data.get(key) {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(text)) => decimal(text).map(Some).ok_or_else(invalid),
            Some(_) => Err(invalid()),
        }
    }
    let balance = text(value, "balance")?.ok_or_else(invalid)?;
    let used = text(value, "total_used")?.ok_or_else(invalid)?;
    let mut lines = vec![
        format!("Balance: {}", money("USD", balance)),
        format!("Used: {}", money("USD", used)),
    ];
    let mut windows = Vec::new();
    match value.get("token_pass") {
        None | Some(serde_json::Value::Null) => {}
        Some(pass @ serde_json::Value::Object(_)) => {
            let granted = text(pass, "granted")?;
            let remaining = text(pass, "remaining")?;
            let resets = match pass.get("resets_at") {
                None | Some(serde_json::Value::Null) => None,
                Some(serde_json::Value::String(_)) => {
                    super::go_usage::reset_time(&pass["resets_at"])?
                }
                Some(_) => return Err(invalid()),
            };
            if let Some(remaining) = remaining {
                lines.push(match granted {
                    Some(granted) => format!(
                        "Token pass left: {} of {}",
                        money("USD", remaining),
                        money("USD", granted)
                    ),
                    None => format!("Token pass left: {}", money("USD", remaining)),
                });
            }
            // The share used is known only when both amounts are, and the pass
            // has a grant to measure against.
            if let (Some(granted), Some(remaining)) = (granted, remaining) {
                let (granted, remaining) = (decimal_value(granted)?, decimal_value(remaining)?);
                if granted > 0.0 {
                    let share = ((granted - remaining) / granted * 100.0).clamp(0.0, 100.0);
                    let mut window = UsageWindow::new(UsageWindowKind::Other, share.round() as u8)
                        .named("Token pass", "Pass");
                    window.resets_at_unix_seconds = resets;
                    windows.push(window);
                }
            }
        }
        Some(_) => return Err(invalid()),
    }
    Ok(UsageReport {
        windows,
        balance: Some(AccountBalance {
            remaining: format!("{balance} USD"),
            detail: format!("{} used in total", money("USD", used)),
            short: money("USD", balance),
            lines,
        }),
    })
}

/// A share such as "8%" or "100%" as a number.
fn percent_text(value: &serde_json::Value, key: &str) -> Result<f64, ProviderError> {
    let text = value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(invalid)?;
    let plain = text.strip_suffix('%').unwrap_or(text);
    let number = decimal_value(plain)?;
    if number.is_sign_negative() && number != 0.0 {
        return Err(invalid());
    }
    Ok(number)
}

/// One MiniMax window: its used and total share, status and reset time.
fn minimax_window(
    entry: &serde_json::Value,
    prefix: &str,
    end_key: &str,
    window: UsageWindow,
) -> Result<Option<UsageWindow>, ProviderError> {
    let status = entry
        .get(format!("{prefix}_status"))
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(invalid)?;
    // 3 means the window has no limit, so there is nothing to draw.
    let limited = match status {
        1 => false,
        2 => true,
        3 => return Ok(None),
        _ => return Err(invalid()),
    };
    let used = percent_text(entry, &format!("{prefix}_used_percent"))?;
    let total = percent_text(entry, &format!("{prefix}_total_percent"))?;
    if total <= 0.0 {
        return Err(invalid());
    }
    let share = (used / total * 100.0).clamp(0.0, 100.0);
    let resets_at_unix_seconds = match entry.get(end_key) {
        None | Some(serde_json::Value::Null) => None,
        Some(number @ serde_json::Value::Number(_)) => super::go_usage::reset_time(number)?,
        Some(_) => return Err(invalid()),
    };
    Ok(Some(UsageWindow {
        percent: if limited { 100 } else { share.round() as u8 },
        limited,
        resets_at_unix_seconds,
        ..window
    }))
}

/// MiniMax coding plan: `GET /backend/account/token_plan/remains_percent`. The
/// 5-hour and weekly windows, with shares as strings such as "8%" and reset
/// times in Unix milliseconds. A key that is not a coding plan key is answered
/// with result code 1003 or 1016 and reports nothing.
fn parse_minimax(value: &serde_json::Value) -> Result<UsageReport, ProviderError> {
    let code = value
        .get("base_resp")
        .and_then(|resp| resp.get("status_code"))
        .and_then(serde_json::Value::as_i64)
        .ok_or_else(invalid)?;
    match code {
        0 => {}
        1003 | 1016 => return Ok(UsageReport::default()),
        _ => return Err(invalid()),
    }
    let entries = value
        .get("model_remains")
        .and_then(serde_json::Value::as_array)
        .filter(|entries| !entries.is_empty() && entries.len() <= 16)
        .ok_or_else(invalid)?;
    // The plan has one pool, named general.
    let entry = entries
        .iter()
        .find(|entry| {
            entry.get("model_name").and_then(serde_json::Value::as_str) == Some("general")
        })
        .unwrap_or(&entries[0]);
    let mut windows = Vec::new();
    windows.extend(minimax_window(
        entry,
        "current_interval",
        "end_time",
        UsageWindow::new(UsageWindowKind::Session, 0).named("5-hour", "5h"),
    )?);
    windows.extend(minimax_window(
        entry,
        "current_weekly",
        "weekly_end_time",
        UsageWindow::new(UsageWindowKind::Weekly, 0),
    )?);
    Ok(UsageReport {
        windows,
        balance: None,
    })
}

/// "$22.25", or "-$0.50" when the account is overdrawn.
fn dollars(amount: f64) -> String {
    if amount < 0.0 {
        format!("-${:.2}", -amount)
    } else {
        format!("${amount:.2}")
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    fn parse_balance(source: UsageSource, body: &[u8]) -> Result<AccountBalance, ProviderError> {
        parse(source, body).and_then(|report| report.balance.ok_or_else(invalid))
    }

    fn parse_fallback_balance(
        source: UsageSource,
        body: &[u8],
    ) -> Result<AccountBalance, ProviderError> {
        parse_fallback(source, body).and_then(|report| report.balance.ok_or_else(invalid))
    }

    #[test]
    fn only_the_official_hosts_over_https_have_a_usage_source() {
        assert_eq!(
            for_endpoint(&url("https://api.deepseek.com/")),
            Some(UsageSource::DeepSeek)
        );
        assert_eq!(
            for_endpoint(&url("https://openrouter.ai/api/v1/")),
            Some(UsageSource::OpenRouter)
        );
        assert_eq!(
            for_endpoint(&url("https://opencode.ai/inference/go/openai/v1/")),
            Some(UsageSource::OpenCodeGo)
        );
        for (endpoint, expected) in [
            ("https://api.moonshot.ai/v1/", UsageSource::Moonshot),
            ("https://api.siliconflow.com/v1/", UsageSource::SiliconFlow),
            ("https://api.novita.ai/openai/v1/", UsageSource::Novita),
            (
                "https://ai-gateway.vercel.sh/v1/",
                UsageSource::VercelGateway,
            ),
            ("https://api.minimax.io/v1/", UsageSource::MiniMax),
        ] {
            assert_eq!(for_endpoint(&url(endpoint)), Some(expected), "{endpoint}");
        }
        for refused in [
            "http://api.deepseek.com/",
            "https://api.openai.com/v1/",
            "https://api.deepseek.com.evil.example/",
            "https://evil.example/api.deepseek.com/",
            "https://api.deepseek.com:8443/",
            "https://user:pass@openrouter.ai/api/v1/",
            "https://proxy.example/openrouter.ai/",
            "https://127.0.0.1:1234/v1/",
            "http://api.moonshot.ai/v1/",
            "https://api.moonshot.ai:8443/v1/",
            "https://token@api.novita.ai/openai/v1/",
            "https://api.minimax.io.evil.example/v1/",
            "https://opencode.ai/zen/v1/",
        ] {
            assert_eq!(for_endpoint(&url(refused)), None, "{refused}");
        }
        for (source, endpoint, expected) in [
            (
                UsageSource::DeepSeek,
                "https://api.deepseek.com/v1/",
                "https://api.deepseek.com/user/balance",
            ),
            (
                UsageSource::OpenRouter,
                "https://openrouter.ai/api/v1/",
                "https://openrouter.ai/api/v1/credits",
            ),
            (
                UsageSource::OpenCodeGo,
                "https://opencode.ai/inference/go/openai/v1/",
                "https://opencode.ai/zen/go/v1/usage",
            ),
            (
                UsageSource::Moonshot,
                "https://api.moonshot.ai/v1/",
                "https://api.moonshot.ai/v1/users/me/balance",
            ),
            (
                UsageSource::SiliconFlow,
                "https://api.siliconflow.com/v1/",
                "https://api.siliconflow.com/v1/user/info",
            ),
            (
                UsageSource::Novita,
                "https://api.novita.ai/openai/v1/",
                "https://api.novita.ai/openapi/v1/billing/balance/detail",
            ),
            (
                UsageSource::VercelGateway,
                "https://ai-gateway.vercel.sh/v1/",
                "https://ai-gateway.vercel.sh/v1/credits",
            ),
            (
                UsageSource::MiniMax,
                "https://api.minimax.io/v1/",
                "https://api.minimax.io/backend/account/token_plan/remains_percent",
            ),
        ] {
            assert_eq!(
                super::url(source, &url(endpoint)).unwrap().as_str(),
                expected
            );
        }
        let router = url("https://openrouter.ai/api/v1/");
        assert_eq!(
            fallback_url(UsageSource::OpenRouter, &router)
                .unwrap()
                .unwrap()
                .as_str(),
            "https://openrouter.ai/api/v1/key"
        );
        assert!(
            fallback_url(UsageSource::DeepSeek, &url("https://api.deepseek.com/"))
                .unwrap()
                .is_none()
        );
        assert!(refusal_means_nothing(UsageSource::OpenCodeGo, 403));
        assert!(!refusal_means_nothing(UsageSource::OpenCodeGo, 401));
        assert!(refusal_means_nothing(UsageSource::MiniMax, 401));
        assert!(refusal_means_nothing(UsageSource::MiniMax, 403));
        assert!(!refusal_means_nothing(UsageSource::MiniMax, 500));
        assert!(!refusal_means_nothing(UsageSource::Moonshot, 403));
    }

    #[test]
    fn moonshot_balance_is_read_from_the_documented_reply() {
        let body = br#"{"code":0,"data":{"available_balance":49.58894,"voucher_balance":46.58893,"cash_balance":3.00001},"scode":"0x0","status":true}"#;
        let balance = parse_balance(UsageSource::Moonshot, body).unwrap();
        assert_eq!(balance.short, "$49.59");
        assert_eq!(balance.remaining, "49.59 USD");
        assert_eq!(
            balance.lines,
            ["Available: $49.59", "Voucher: $46.59", "Cash: $3.00"]
        );
        assert!(balance.detail.is_empty());
        let owing = br#"{"code":0,"data":{"available_balance":-1.5,"voucher_balance":0,"cash_balance":-1.5}}"#;
        let balance = parse_balance(UsageSource::Moonshot, owing).unwrap();
        assert_eq!(balance.short, "-$1.50");
        assert!(!balance.detail.is_empty());
        for malformed in [
            &br#"{}"#[..],
            br#"{"data":{}}"#,
            br#"{"data":{"available_balance":"49.5"}}"#,
            br#"{"data":{"available_balance":1e300}}"#,
            br#"{"data":{"available_balance":1,"voucher_balance":"x"}}"#,
            br#"{"code":7,"data":{"available_balance":1}}"#,
            br#"[]"#,
        ] {
            assert!(
                parse_balance(UsageSource::Moonshot, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn siliconflow_balance_has_no_currency_sign() {
        let body = br#"{"code":20000,"message":"OK","status":true,"data":{"id":"u","isAdmin":false,"balance":"0.88","status":"normal","chargeBalance":"88.00","totalBalance":"88.88"}}"#;
        let balance = parse_balance(UsageSource::SiliconFlow, body).unwrap();
        assert_eq!(balance.short, "88.88");
        assert_eq!(balance.remaining, "88.88");
        assert_eq!(
            balance.lines,
            ["Total: 88.88", "Charged balance: 88.00", "Balance: 0.88"]
        );
        assert!(!balance.lines.join("").contains('$'));
        for malformed in [
            &br#"{}"#[..],
            br#"{"data":{}}"#,
            br#"{"data":{"totalBalance":88.88}}"#,
            br#"{"data":{"totalBalance":"12,5"}}"#,
            br#"{"data":{"totalBalance":""}}"#,
            br#"{"data":{"totalBalance":"1","balance":"abc"}}"#,
            br#"{"code":50000,"data":{"totalBalance":"1"}}"#,
        ] {
            assert!(
                parse_balance(UsageSource::SiliconFlow, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn novita_amounts_are_tenths_of_a_cent() {
        let body = br#"{"availableBalance":"1000000","cashBalance":"800000","creditLimit":"200000","pendingCharges":"0","outstandingInvoices":"0"}"#;
        let balance = parse_balance(UsageSource::Novita, body).unwrap();
        assert_eq!(balance.short, "$100.00");
        assert_eq!(balance.remaining, "100.00 USD");
        assert_eq!(
            balance.lines,
            ["Available: $100.00", "Cash: $80.00", "Credit limit: $20.00"]
        );
        let owing = br#"{"availableBalance":"-12345","outstandingInvoices":"500"}"#;
        let balance = parse_balance(UsageSource::Novita, owing).unwrap();
        assert_eq!(balance.short, "-$1.23");
        assert!(balance
            .lines
            .contains(&"Outstanding invoices: $0.05".to_owned()));
        assert_eq!(tenths_of_a_cent("49"), Some("$0.00".into()));
        assert_eq!(tenths_of_a_cent("50"), Some("$0.01".into()));
        assert_eq!(tenths_of_a_cent("-0"), Some("$0.00".into()));
        for malformed in [
            &br#"{}"#[..],
            br#"{"availableBalance":1000000}"#,
            br#"{"availableBalance":"1e6"}"#,
            br#"{"availableBalance":"10.5"}"#,
            br#"{"availableBalance":""}"#,
            br#"{"availableBalance":"1","cashBalance":"x"}"#,
            br#"{"availableBalance":"9999999999999999"}"#,
        ] {
            assert!(
                parse_balance(UsageSource::Novita, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn vercel_credits_have_a_balance_and_a_token_pass_window() {
        let body = br#"{"balance":"95.50","token_pass":{"granted":"30","remaining":"12.34","resets_at":"2026-12-01T00:00:00.000Z"},"total_used":"4.50"}"#;
        let report = parse(UsageSource::VercelGateway, body).unwrap();
        let balance = report.balance.as_ref().unwrap();
        assert_eq!(balance.short, "$95.50");
        assert_eq!(balance.remaining, "95.50 USD");
        assert_eq!(
            balance.lines,
            [
                "Balance: $95.50",
                "Used: $4.50",
                "Token pass left: $12.34 of $30"
            ]
        );
        assert_eq!(report.windows.len(), 1);
        let pass = &report.windows[0];
        assert_eq!(pass.name(), "Token pass");
        // (30 - 12.34) / 30 is 58.87 percent.
        assert_eq!(pass.percent, 59);
        assert_eq!(pass.resets_at_unix_seconds, Some(1_796_083_200));

        // No pass: a balance and no window.
        let plain = br#"{"balance":"1.00","token_pass":null,"total_used":"0"}"#;
        let report = parse(UsageSource::VercelGateway, plain).unwrap();
        assert!(report.windows.is_empty());
        assert_eq!(report.balance.unwrap().short, "$1.00");
        // A pass the service cannot read right now has no ring, only a line.
        let unreadable = br#"{"balance":"1.00","token_pass":{"granted":null,"remaining":"5","resets_at":null},"total_used":"0"}"#;
        let report = parse(UsageSource::VercelGateway, unreadable).unwrap();
        assert!(report.windows.is_empty());
        assert!(report
            .balance
            .unwrap()
            .lines
            .contains(&"Token pass left: $5".to_owned()));
        // More left than granted reads as nothing used, and a used up pass as full.
        let over =
            br#"{"balance":"1","token_pass":{"granted":"10","remaining":"15"},"total_used":"0"}"#;
        assert_eq!(
            parse(UsageSource::VercelGateway, over).unwrap().windows[0].percent,
            0
        );
        let spent =
            br#"{"balance":"1","token_pass":{"granted":"10","remaining":"0"},"total_used":"0"}"#;
        assert_eq!(
            parse(UsageSource::VercelGateway, spent).unwrap().windows[0].percent,
            100
        );
        for malformed in [
            &br#"{}"#[..],
            br#"{"balance":"1"}"#,
            br#"{"balance":1,"total_used":"0"}"#,
            br#"{"balance":"1,5","total_used":"0"}"#,
            br#"{"balance":"1","total_used":"0","token_pass":5}"#,
            br#"{"balance":"1","total_used":"0","token_pass":{"granted":10,"remaining":"1"}}"#,
            br#"{"balance":"1","total_used":"0","token_pass":{"granted":"10","remaining":"1","resets_at":"someday"}}"#,
            br#"{"balance":"1","total_used":"0","token_pass":{"granted":"10","remaining":"1","resets_at":17}}"#,
        ] {
            assert!(
                parse(UsageSource::VercelGateway, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn minimax_coding_plan_windows_follow_the_documented_reply() {
        let body = br#"{"model_remains":[{"model_name":"general","current_interval_used_percent":"8%","current_interval_total_percent":"100%","current_interval_status":1,"end_time":1796731215319,"remains_time":1553506,"current_weekly_used_percent":"19%","current_weekly_total_percent":"100%","current_weekly_status":1,"weekly_end_time":1797274352477,"weekly_remains_time":544690664}],"base_resp":{"status_code":0,"status_msg":"success"}}"#;
        let report = parse(UsageSource::MiniMax, body).unwrap();
        assert!(report.balance.is_none());
        assert_eq!(report.windows.len(), 2);
        assert_eq!(report.windows[0].name(), "5-hour");
        assert_eq!(report.windows[0].short_name(), "5h");
        assert_eq!(report.windows[0].percent, 8);
        assert_eq!(
            report.windows[0].resets_at_unix_seconds,
            Some(1_796_731_215)
        );
        assert_eq!(report.windows[1].name(), "Weekly");
        assert_eq!(report.windows[1].percent, 19);
        assert_eq!(
            report.windows[1].resets_at_unix_seconds,
            Some(1_797_274_352)
        );
        assert!(!report.windows[0].limited);

        // An exhausted window refuses requests, and one with no limit is left out.
        let spent = br#"{"model_remains":[{"model_name":"general","current_interval_used_percent":"100%","current_interval_total_percent":"100%","current_interval_status":2,"end_time":1796731215319,"current_weekly_used_percent":"0%","current_weekly_total_percent":"0%","current_weekly_status":3,"weekly_end_time":0}],"base_resp":{"status_code":0}}"#;
        let report = parse(UsageSource::MiniMax, spent).unwrap();
        assert_eq!(report.windows.len(), 1);
        assert!(report.windows[0].limited);
        assert_eq!(report.windows[0].percent, 100);

        // A key that is not a coding plan key reports nothing, without an error.
        for code in [1003, 1016] {
            let refused = format!(r#"{{"base_resp":{{"status_code":{code}}}}}"#);
            assert!(parse(UsageSource::MiniMax, refused.as_bytes())
                .unwrap()
                .is_empty());
        }
        for malformed in [
            &br#"{}"#[..],
            br#"{"base_resp":{"status_code":0}}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[]}"#,
            br#"{"base_resp":{"status_code":2013},"model_remains":[{}]}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[{"current_interval_used_percent":"8%","current_interval_total_percent":"100%","current_interval_status":1,"current_weekly_used_percent":"x","current_weekly_total_percent":"100%","current_weekly_status":1}]}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[{"current_interval_used_percent":8,"current_interval_total_percent":"100%","current_interval_status":1,"current_weekly_used_percent":"1%","current_weekly_total_percent":"100%","current_weekly_status":1}]}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[{"current_interval_used_percent":"8%","current_interval_total_percent":"0%","current_interval_status":1,"current_weekly_used_percent":"1%","current_weekly_total_percent":"100%","current_weekly_status":1}]}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[{"current_interval_used_percent":"8%","current_interval_total_percent":"100%","current_interval_status":9,"current_weekly_used_percent":"1%","current_weekly_total_percent":"100%","current_weekly_status":1}]}"#,
            br#"{"base_resp":{"status_code":0},"model_remains":[{"current_interval_used_percent":"8%","current_interval_total_percent":"100%","current_interval_status":1,"end_time":"soon","current_weekly_used_percent":"1%","current_weekly_total_percent":"100%","current_weekly_status":1}]}"#,
        ] {
            assert!(
                parse(UsageSource::MiniMax, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn deepseek_replies_keep_every_currency_and_refuse_malformed_amounts() {
        let one = br#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}]}"#;
        let balance = parse_balance(UsageSource::DeepSeek, one).unwrap();
        assert_eq!(balance.remaining, "110.00 USD");
        assert_eq!(balance.short, "$110.00");
        assert_eq!(
            balance.lines,
            ["Total: $110.00", "Granted: $10.00", "Topped up: $100.00"]
        );
        assert!(balance.detail.is_empty());

        let two = br#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"},{"currency":"USD","total_balance":"5.25"}]}"#;
        let balance = parse_balance(UsageSource::DeepSeek, two).unwrap();
        assert_eq!(balance.short, "\u{a5}110.00 \u{b7} $5.25");
        assert_eq!(balance.remaining, "110.00 CNY");
        assert_eq!(balance.lines[0], "CNY total: \u{a5}110.00");
        assert!(balance.lines.contains(&"USD total: $5.25".to_owned()));

        let empty = br#"{"is_available":false,"balance_infos":[{"currency":"CNY","total_balance":"0.00"}]}"#;
        let balance = parse_balance(UsageSource::DeepSeek, empty).unwrap();
        assert!(!balance.detail.is_empty());
        assert_eq!(balance.short, "\u{a5}0.00");

        let other =
            br#"{"is_available":true,"balance_infos":[{"currency":"EUR","total_balance":"3.00"}]}"#;
        assert_eq!(
            parse_balance(UsageSource::DeepSeek, other).unwrap().short,
            "\u{20ac}3.00"
        );
        let unknown =
            br#"{"is_available":true,"balance_infos":[{"currency":"JPY","total_balance":"300"}]}"#;
        assert_eq!(
            parse_balance(UsageSource::DeepSeek, unknown).unwrap().short,
            "JPY 300"
        );

        for malformed in [
            &br#"{}"#[..],
            br#"not json"#,
            br#"{"balance_infos":[]}"#,
            br#"{"balance_infos":[{"currency":"USD","total_balance":"12,50"}]}"#,
            br#"{"balance_infos":[{"currency":"USD","total_balance":"1e9"}]}"#,
            br#"{"balance_infos":[{"currency":"USD","total_balance":12.5}]}"#,
            br#"{"balance_infos":[{"currency":"USD","total_balance":""}]}"#,
            br#"{"balance_infos":[{"currency":"USD","total_balance":"1","granted_balance":"abc"}]}"#,
            br#"{"balance_infos":[{"currency":"US D","total_balance":"1"}]}"#,
            br#"{"balance_infos":[{"total_balance":"1"}]}"#,
        ] {
            assert!(
                parse_balance(UsageSource::DeepSeek, malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn openrouter_credits_and_keys_are_read_or_refused() {
        let credits = br#"{"data":{"total_credits":25.5,"total_usage":3.25}}"#;
        let balance = parse_balance(UsageSource::OpenRouter, credits).unwrap();
        assert_eq!(balance.remaining, "22.25 USD");
        assert_eq!(balance.detail, "3.25 of 25.50 USD in credits used");
        assert_eq!(balance.short, "$22.25");
        assert_eq!(
            balance.lines,
            ["Credits: $25.50", "Used: $3.25", "Remaining: $22.25"]
        );
        let free = br#"{"data":{"total_credits":0,"total_usage":0}}"#;
        let balance = parse_balance(UsageSource::OpenRouter, free).unwrap();
        assert_eq!(balance.short, "$0.00");
        assert!(balance.lines.last().unwrap().contains("Free tier"));
        let over = br#"{"data":{"total_credits":1,"total_usage":1.5}}"#;
        assert_eq!(
            parse_balance(UsageSource::OpenRouter, over).unwrap().short,
            "-$0.50"
        );
        for malformed in [
            &br#"{}"#[..],
            br#"{"data":{"total_credits":"5","total_usage":1}}"#,
            br#"{"data":{"total_credits":5}}"#,
            br#"{"data":{"total_credits":1e300,"total_usage":1}}"#,
        ] {
            assert!(parse_balance(UsageSource::OpenRouter, malformed).is_err());
        }

        let limited = br#"{"data":{"label":"k","limit":20,"limit_remaining":12.4,"usage":7.6,"is_free_tier":false}}"#;
        let balance = parse_fallback_balance(UsageSource::OpenRouter, limited).unwrap();
        assert_eq!(balance.short, "$12.40");
        assert_eq!(balance.lines[0], "Key limit remaining: $12.40 of $20.00");
        let free_key =
            br#"{"data":{"limit":null,"limit_remaining":null,"usage":0.5,"is_free_tier":true}}"#;
        let balance = parse_fallback_balance(UsageSource::OpenRouter, free_key).unwrap();
        assert_eq!(balance.short, "$0.50 used");
        assert!(balance
            .lines
            .iter()
            .any(|line| line.starts_with("Free tier key")));
        assert!(parse_fallback_balance(UsageSource::OpenRouter, b"{}").is_err());
        assert!(parse_fallback_balance(UsageSource::DeepSeek, limited).is_err());
    }
}
