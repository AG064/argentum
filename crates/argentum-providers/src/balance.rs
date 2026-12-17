// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The account balance of providers that report one: DeepSeek and
//! OpenRouter.
//!
//! The balance is read for the selected provider only, from the provider's
//! own read-only endpoint on the provider's own host, with the key the owner
//! configured for that provider. The key goes only into the request's
//! authorization header; it is never logged, stored or returned.

use argentum_domain::AccountBalance;
use url::Url;

use super::ProviderError;

/// Where a provider reports its balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BalanceRoute {
    /// `GET https://api.deepseek.com/user/balance`.
    DeepSeek,
    /// `GET https://openrouter.ai/api/v1/credits`, and for a key that cannot
    /// read it `GET https://openrouter.ai/api/v1/key`.
    OpenRouter,
}

impl BalanceRoute {
    /// The route for a provider endpoint, by its host. Other providers report
    /// no balance, and a custom endpoint never receives the key: the endpoint
    /// must be HTTPS on the provider's official host, on the default port and
    /// without embedded credentials.
    pub(crate) fn for_endpoint(endpoint: &Url) -> Option<Self> {
        if endpoint.scheme() != "https"
            || endpoint.port().is_some()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
        {
            return None;
        }
        match endpoint.host_str()? {
            "api.deepseek.com" => Some(Self::DeepSeek),
            "openrouter.ai" => Some(Self::OpenRouter),
            _ => None,
        }
    }

    /// The balance URL on the same host as the endpoint.
    pub(crate) fn url(self, endpoint: &Url) -> Result<Url, ProviderError> {
        Ok(match self {
            Self::DeepSeek => endpoint.join("/user/balance")?,
            Self::OpenRouter => endpoint.join("/api/v1/credits")?,
        })
    }

    /// The second place to ask when the first refuses the key. Only OpenRouter
    /// has one: the key''s own spending limit and use.
    pub(crate) fn fallback_url(self, endpoint: &Url) -> Result<Option<Url>, ProviderError> {
        Ok(match self {
            Self::DeepSeek => None,
            Self::OpenRouter => Some(endpoint.join("/api/v1/key")?),
        })
    }

    /// The balance from the provider''s JSON reply.
    pub(crate) fn parse(self, body: &[u8]) -> Result<AccountBalance, ProviderError> {
        let value = json(body)?;
        match self {
            Self::DeepSeek => parse_deepseek(&value),
            Self::OpenRouter => parse_credits(&value),
        }
    }

    /// The balance from the reply of the fallback URL.
    pub(crate) fn parse_fallback(self, body: &[u8]) -> Result<AccountBalance, ProviderError> {
        let value = json(body)?;
        match self {
            Self::DeepSeek => Err(invalid()),
            Self::OpenRouter => parse_key(&value),
        }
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

    #[test]
    fn only_the_official_hosts_over_https_have_a_balance() {
        assert_eq!(
            BalanceRoute::for_endpoint(&url("https://api.deepseek.com/")),
            Some(BalanceRoute::DeepSeek)
        );
        assert_eq!(
            BalanceRoute::for_endpoint(&url("https://openrouter.ai/api/v1/")),
            Some(BalanceRoute::OpenRouter)
        );
        for refused in [
            "http://api.deepseek.com/",
            "https://api.openai.com/v1/",
            "https://api.deepseek.com.evil.example/",
            "https://evil.example/api.deepseek.com/",
            "https://api.deepseek.com:8443/",
            "https://user:pass@openrouter.ai/api/v1/",
            "https://proxy.example/openrouter.ai/",
            "https://127.0.0.1:1234/v1/",
        ] {
            assert_eq!(BalanceRoute::for_endpoint(&url(refused)), None, "{refused}");
        }
        assert_eq!(
            BalanceRoute::DeepSeek
                .url(&url("https://api.deepseek.com/v1/"))
                .unwrap()
                .as_str(),
            "https://api.deepseek.com/user/balance"
        );
        let router = url("https://openrouter.ai/api/v1/");
        assert_eq!(
            BalanceRoute::OpenRouter.url(&router).unwrap().as_str(),
            "https://openrouter.ai/api/v1/credits"
        );
        assert_eq!(
            BalanceRoute::OpenRouter
                .fallback_url(&router)
                .unwrap()
                .unwrap()
                .as_str(),
            "https://openrouter.ai/api/v1/key"
        );
        assert!(BalanceRoute::DeepSeek
            .fallback_url(&url("https://api.deepseek.com/"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn deepseek_replies_keep_every_currency_and_refuse_malformed_amounts() {
        let one = br#"{"is_available":true,"balance_infos":[{"currency":"USD","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"}]}"#;
        let balance = BalanceRoute::DeepSeek.parse(one).unwrap();
        assert_eq!(balance.remaining, "110.00 USD");
        assert_eq!(balance.short, "$110.00");
        assert_eq!(
            balance.lines,
            ["Total: $110.00", "Granted: $10.00", "Topped up: $100.00"]
        );
        assert!(balance.detail.is_empty());

        let two = br#"{"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"110.00","granted_balance":"10.00","topped_up_balance":"100.00"},{"currency":"USD","total_balance":"5.25"}]}"#;
        let balance = BalanceRoute::DeepSeek.parse(two).unwrap();
        assert_eq!(balance.short, "\u{a5}110.00 \u{b7} $5.25");
        assert_eq!(balance.remaining, "110.00 CNY");
        assert_eq!(balance.lines[0], "CNY total: \u{a5}110.00");
        assert!(balance.lines.contains(&"USD total: $5.25".to_owned()));

        let empty = br#"{"is_available":false,"balance_infos":[{"currency":"CNY","total_balance":"0.00"}]}"#;
        let balance = BalanceRoute::DeepSeek.parse(empty).unwrap();
        assert!(!balance.detail.is_empty());
        assert_eq!(balance.short, "\u{a5}0.00");

        let other =
            br#"{"is_available":true,"balance_infos":[{"currency":"EUR","total_balance":"3.00"}]}"#;
        assert_eq!(
            BalanceRoute::DeepSeek.parse(other).unwrap().short,
            "\u{20ac}3.00"
        );
        let unknown =
            br#"{"is_available":true,"balance_infos":[{"currency":"JPY","total_balance":"300"}]}"#;
        assert_eq!(
            BalanceRoute::DeepSeek.parse(unknown).unwrap().short,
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
                BalanceRoute::DeepSeek.parse(malformed).is_err(),
                "{}",
                String::from_utf8_lossy(malformed)
            );
        }
    }

    #[test]
    fn openrouter_credits_and_keys_are_read_or_refused() {
        let credits = br#"{"data":{"total_credits":25.5,"total_usage":3.25}}"#;
        let balance = BalanceRoute::OpenRouter.parse(credits).unwrap();
        assert_eq!(balance.remaining, "22.25 USD");
        assert_eq!(balance.detail, "3.25 of 25.50 USD in credits used");
        assert_eq!(balance.short, "$22.25");
        assert_eq!(
            balance.lines,
            ["Credits: $25.50", "Used: $3.25", "Remaining: $22.25"]
        );
        let free = br#"{"data":{"total_credits":0,"total_usage":0}}"#;
        let balance = BalanceRoute::OpenRouter.parse(free).unwrap();
        assert_eq!(balance.short, "$0.00");
        assert!(balance.lines.last().unwrap().contains("Free tier"));
        let over = br#"{"data":{"total_credits":1,"total_usage":1.5}}"#;
        assert_eq!(
            BalanceRoute::OpenRouter.parse(over).unwrap().short,
            "-$0.50"
        );
        for malformed in [
            &br#"{}"#[..],
            br#"{"data":{"total_credits":"5","total_usage":1}}"#,
            br#"{"data":{"total_credits":5}}"#,
            br#"{"data":{"total_credits":1e300,"total_usage":1}}"#,
        ] {
            assert!(BalanceRoute::OpenRouter.parse(malformed).is_err());
        }

        let limited = br#"{"data":{"label":"k","limit":20,"limit_remaining":12.4,"usage":7.6,"is_free_tier":false}}"#;
        let balance = BalanceRoute::OpenRouter.parse_fallback(limited).unwrap();
        assert_eq!(balance.short, "$12.40");
        assert_eq!(balance.lines[0], "Key limit remaining: $12.40 of $20.00");
        let free_key =
            br#"{"data":{"limit":null,"limit_remaining":null,"usage":0.5,"is_free_tier":true}}"#;
        let balance = BalanceRoute::OpenRouter.parse_fallback(free_key).unwrap();
        assert_eq!(balance.short, "$0.50 used");
        assert!(balance
            .lines
            .iter()
            .any(|line| line.starts_with("Free tier key")));
        assert!(BalanceRoute::OpenRouter.parse_fallback(b"{}").is_err());
        assert!(BalanceRoute::DeepSeek.parse_fallback(limited).is_err());
    }
}
