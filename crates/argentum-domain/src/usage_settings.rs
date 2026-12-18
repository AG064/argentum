// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The owner's usage settings: prices for an estimated cost, and what the
//! status bar shows.
//!
//! Prices are typed by the owner and kept on this computer. Argentum never
//! fetches them, and a cost made from them is an estimate: providers bill by
//! their own rules. Prompt text, model output and JSONL clients cannot change
//! these settings. They grant nothing.

use serde::{Deserialize, Serialize};

/// Prices are kept as millionths of a currency unit per million tokens, so a
/// price of 0.27 is 270000 and the settings compare exactly.
pub const PRICE_SCALE: u64 = 1_000_000;
/// The highest price: one million currency units per million tokens.
pub const MAX_PRICE: u64 = 1_000_000 * PRICE_SCALE;
pub const MAX_PRICES: usize = 64;
pub const MAX_MODEL_ID_CHARS: usize = 200;
pub const MAX_CURRENCY_CHARS: usize = 4;
/// The most custom usage sources the owner can add. Each has a fixed slot id,
/// `usage-1` to `usage-8`, which names its saved key in the secure store.
pub const MAX_USAGE_SOURCES: usize = 8;
pub const MAX_SOURCE_LABEL_CHARS: usize = 40;
pub const MAX_SOURCE_URL_CHARS: usize = 300;

/// What one model costs per million tokens, in the owner's currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPrice {
    /// The model ID requests use, such as `deepseek-v4-pro`.
    pub model: String,
    pub input: u64,
    /// Input read from the provider's prompt cache. `None` counts cached
    /// input at the full input price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input: Option<u64>,
    pub output: u64,
}

/// One thing the status bar can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusBarItem {
    Model,
    Thinking,
    ContextLeft,
    Cost,
    Limits,
    CacheHits,
}

impl StatusBarItem {
    pub const ALL: [Self; 6] = [
        Self::Model,
        Self::Thinking,
        Self::ContextLeft,
        Self::Cost,
        Self::Limits,
        Self::CacheHits,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Thinking => "thinking",
            Self::ContextLeft => "context_left",
            Self::Cost => "cost",
            Self::Limits => "limits",
            Self::CacheHits => "cache_hits",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|item| item.id() == id)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Model => "Model",
            Self::Thinking => "Thinking level",
            Self::ContextLeft => "Context left",
            Self::Cost => "Session cost",
            Self::Limits => "Provider limits",
            Self::CacheHits => "Cache hits",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UsageSettings {
    /// Shown before a cost, such as `$` or `EUR`. It converts nothing.
    pub currency: String,
    pub prices: Vec<ModelPrice>,
    /// What the status bar shows, in this order.
    pub status_bar: Vec<StatusBarItem>,
    /// How often the limit windows of the selected provider are read again, in
    /// minutes: 0 (Off), 5, 15 or 60. They are also read after each run.
    pub refresh_minutes: u32,
    /// Custom usage sources the owner added. The key of a source is never
    /// kept here: it is saved in the secure store under the source's id.
    pub sources: Vec<UsageSourceConfig>,
}

/// A custom usage source: an address the owner chose, read with a GET and an
/// optional saved key. Adding one is the owner's own act and counts as
/// approved network use for that one address. Prompt text, model output and
/// JSONL clients cannot add one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageSourceConfig {
    /// `usage-1` to `usage-8`: the slot, and the name of the saved key.
    pub id: String,
    /// What the owner calls it, such as "Team gateway".
    pub label: String,
    /// The address that is read, such as `https://usage.example.com/me`.
    pub url: String,
}

/// What one read of a custom usage source gave, or why it failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSourceReading {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<crate::UsageReport>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// The eight source slot ids, whose saved keys are loaded when the app starts.
pub const USAGE_SOURCE_IDS: [&str; MAX_USAGE_SOURCES] = [
    "usage-1", "usage-2", "usage-3", "usage-4", "usage-5", "usage-6", "usage-7", "usage-8",
];

/// True for `usage-1` to `usage-8`.
pub fn is_usage_source_id(id: &str) -> bool {
    id.strip_prefix("usage-")
        .is_some_and(|slot| matches!(slot, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8"))
}

/// Checks a custom source address. It must be HTTPS, or plain HTTP only when
/// the host is this computer (`localhost`, `127.0.0.1` or `[::1]`). It may not
/// carry a user name, a password, a query or a fragment, so nothing secret
/// can be saved in it.
pub fn validate_source_url(url: &str) -> Result<(), &'static str> {
    if url.is_empty()
        || url.chars().count() > MAX_SOURCE_URL_CHARS
        || url.chars().any(|c| c.is_control() || c.is_whitespace())
        || url.contains('\\')
    {
        return Err("the address must be a short address without spaces");
    }
    let lower = url.to_ascii_lowercase();
    let (secure, rest) = if let Some(rest) = lower.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = lower.strip_prefix("http://") {
        (false, rest)
    } else {
        return Err("the address must start with https://");
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.is_empty() || authority.contains('@') {
        return Err("the address may not hold a user name or password");
    }
    if path.contains(['?', '#']) || authority.contains(['?', '#']) {
        return Err("the address may not hold a query or a fragment");
    }
    let (host, port) = match authority.strip_prefix('[') {
        Some(inner) => {
            let (host, after) = inner
                .split_once(']')
                .ok_or("the address host is not valid")?;
            (
                format!("[{host}]"),
                after.strip_prefix(':').map(str::to_owned),
            )
        }
        None => match authority.split_once(':') {
            Some((host, port)) => (host.to_owned(), Some(port.to_owned())),
            None => (authority.to_owned(), None),
        },
    };
    if let Some(port) = &port {
        if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) || port.len() > 5 {
            return Err("the address port is not valid");
        }
    }
    let loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
    let host_ok = host == "[::1]"
        || (!host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
            && !host.starts_with(['.', '-'])
            && !host.ends_with(['.', '-']));
    if !host_ok {
        return Err("the address host is not valid");
    }
    if !secure && !loopback {
        return Err("only https:// addresses are allowed, except on this computer");
    }
    Ok(())
}

/// A label such as "Team gateway": 1 to 40 printable characters.
pub fn validate_source_label(label: &str) -> Result<(), &'static str> {
    if label.trim().is_empty()
        || label != label.trim()
        || label.chars().count() > MAX_SOURCE_LABEL_CHARS
        || label.chars().any(char::is_control)
    {
        return Err("a usage source needs a name of 1 to 40 printable characters");
    }
    Ok(())
}

impl UsageSourceConfig {
    pub fn validate(&self) -> Result<(), &'static str> {
        if !is_usage_source_id(&self.id) {
            return Err("a usage source id is usage-1 to usage-8");
        }
        validate_source_label(&self.label)?;
        validate_source_url(&self.url)
    }
}

impl Default for UsageSettings {
    fn default() -> Self {
        Self {
            currency: "$".into(),
            prices: Vec::new(),
            status_bar: vec![
                StatusBarItem::Model,
                StatusBarItem::Thinking,
                StatusBarItem::ContextLeft,
            ],
            refresh_minutes: crate::usage_refresh::DEFAULT_REFRESH_MINUTES,
            sources: Vec::new(),
        }
    }
}

impl UsageSettings {
    /// Checks the bounds. The message says what is wrong.
    pub fn validate(&self) -> Result<(), &'static str> {
        let currency = self.currency.chars().count();
        if currency == 0
            || currency > MAX_CURRENCY_CHARS
            || self.currency.chars().any(char::is_control)
        {
            return Err("the currency must be 1 to 4 printable characters");
        }
        if self.prices.len() > MAX_PRICES {
            return Err("at most 64 model prices can be saved");
        }
        for (index, price) in self.prices.iter().enumerate() {
            let model = price.model.trim();
            if model.is_empty()
                || model != price.model
                || price.model.chars().count() > MAX_MODEL_ID_CHARS
                || price.model.chars().any(char::is_control)
            {
                return Err("a price needs a model ID of at most 200 printable characters");
            }
            if [price.input, price.output, price.cached_input.unwrap_or(0)]
                .into_iter()
                .any(|value| value > MAX_PRICE)
            {
                return Err("a price is too high");
            }
            if self.prices[..index]
                .iter()
                .any(|other| other.model == price.model)
            {
                return Err("each model can have one price");
            }
        }
        if !crate::usage_refresh::REFRESH_CHOICES.contains(&self.refresh_minutes) {
            return Err("the refresh time must be Off, 5, 15 or 60 minutes");
        }
        if self.sources.len() > MAX_USAGE_SOURCES {
            return Err("at most 8 usage sources can be saved");
        }
        for (index, source) in self.sources.iter().enumerate() {
            source.validate()?;
            if self.sources[..index]
                .iter()
                .any(|other| other.id == source.id || other.label == source.label)
            {
                return Err("each usage source needs its own name");
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        if !self.status_bar.iter().all(|item| seen.insert(*item)) {
            return Err("each status bar item can be shown once");
        }
        Ok(())
    }

    /// The first free source slot, `usage-1` to `usage-8`, or `None` when all
    /// eight are used.
    pub fn free_source_id(&self) -> Option<String> {
        (1..=MAX_USAGE_SOURCES)
            .map(|slot| format!("usage-{slot}"))
            .find(|id| self.sources.iter().all(|source| &source.id != id))
    }

    pub fn price_for(&self, model: &str) -> Option<&ModelPrice> {
        self.prices.iter().find(|price| price.model == model)
    }

    /// Replaces or adds a model's price, or removes it when `price` is `None`.
    pub fn set_price(&mut self, model: &str, price: Option<ModelPrice>) {
        self.prices.retain(|existing| existing.model != model);
        if let Some(price) = price {
            self.prices.push(price);
            self.prices
                .sort_by(|left, right| left.model.cmp(&right.model));
        }
    }
}

/// Tokens a model used, as its provider reported them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenCounts {
    pub input: u64,
    /// The part of `input` read from the prompt cache.
    pub cached_input: u64,
    pub output: u64,
}

/// The estimated cost in millionths of a currency unit. Cached input counts
/// at the cached price when one is set, else at the input price.
pub fn estimated_cost(price: &ModelPrice, tokens: TokenCounts) -> u64 {
    let cached = tokens.cached_input.min(tokens.input);
    let fresh = tokens.input - cached;
    let parts = [
        u128::from(fresh) * u128::from(price.input),
        u128::from(cached) * u128::from(price.cached_input.unwrap_or(price.input)),
        u128::from(tokens.output) * u128::from(price.output),
    ];
    let total = parts.iter().sum::<u128>() / 1_000_000;
    u64::try_from(total).unwrap_or(u64::MAX)
}

/// A typed price such as `0.27` or `3`, as millionths. Empty is `None`.
pub fn parse_price(text: &str) -> Result<Option<u64>, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let invalid = "a price is a number such as 0.27";
    let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
    if whole.is_empty() && fraction.is_empty()
        || !whole.chars().all(|c| c.is_ascii_digit())
        || !fraction.chars().all(|c| c.is_ascii_digit())
        || fraction.len() > 6
        || whole.len() > 7
    {
        return Err(invalid);
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<u64>().map_err(|_| invalid)?
    };
    let fraction = format!("{fraction:0<6}")
        .parse::<u64>()
        .map_err(|_| invalid)?;
    let value = whole * PRICE_SCALE + fraction;
    if value > MAX_PRICE {
        return Err("a price is too high");
    }
    Ok(Some(value))
}

/// A price as the owner typed it: `0.27`, `3`, never an exponent.
pub fn price_text(value: u64) -> String {
    let whole = value / PRICE_SCALE;
    let fraction = value % PRICE_SCALE;
    if fraction == 0 {
        return whole.to_string();
    }
    let fraction = format!("{fraction:06}");
    format!("{whole}.{}", fraction.trim_end_matches('0'))
}

/// A cost for the screen: `$0.42`, `$0.0031` for small sums, `$12.50`.
pub fn cost_text(currency: &str, millionths: u64) -> String {
    let whole = millionths / PRICE_SCALE;
    let fraction = millionths % PRICE_SCALE;
    if whole == 0 && fraction > 0 && fraction < 10_000 {
        // Under one cent: two significant digits, so a cheap session is not 0.00.
        let digits = format!("{fraction:06}");
        let first = digits.find(|c| c != '0').unwrap_or(5);
        let end = (first + 2).min(6);
        return format!("{currency}0.{}", &digits[..end]);
    }
    let cents = (millionths + 5_000) / 10_000;
    format!("{currency}{}.{:02}", cents / 100, cents % 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_parse_and_print_without_rounding() {
        assert_eq!(parse_price("0.27"), Ok(Some(270_000)));
        assert_eq!(parse_price("3"), Ok(Some(3_000_000)));
        assert_eq!(parse_price(".5"), Ok(Some(500_000)));
        assert_eq!(parse_price(""), Ok(None));
        assert!(parse_price("1e3").is_err());
        assert!(parse_price("-1").is_err());
        assert!(parse_price("0.1234567").is_err());
        assert!(parse_price(".").is_err());
        assert_eq!(price_text(270_000), "0.27");
        assert_eq!(price_text(3_000_000), "3");
        assert_eq!(price_text(1_250_000), "1.25");
    }

    #[test]
    fn cost_counts_cached_input_at_its_own_price() {
        let price = ModelPrice {
            model: "m".into(),
            input: parse_price("2").unwrap().unwrap(),
            cached_input: parse_price("0.5").unwrap(),
            output: parse_price("8").unwrap().unwrap(),
        };
        let tokens = TokenCounts {
            input: 1_000_000,
            cached_input: 400_000,
            output: 100_000,
        };
        // 600k fresh at 2, 400k cached at 0.5, 100k out at 8: 1.2 + 0.2 + 0.8.
        assert_eq!(estimated_cost(&price, tokens), 2_200_000);
        assert_eq!(cost_text("$", 2_200_000), "$2.20");
        let without_cache_price = ModelPrice {
            cached_input: None,
            ..price
        };
        assert_eq!(estimated_cost(&without_cache_price, tokens), 2_800_000);
    }

    #[test]
    fn small_costs_keep_two_significant_digits() {
        assert_eq!(cost_text("$", 0), "$0.00");
        assert_eq!(cost_text("$", 3_140), "$0.0031");
        assert_eq!(cost_text("EUR ", 12_345_000), "EUR 12.35");
    }

    #[test]
    fn settings_are_bounded() {
        let mut settings = UsageSettings::default();
        assert!(settings.validate().is_ok());
        assert_eq!(settings.refresh_minutes, 15);
        for minutes in [0, 5, 15, 60] {
            settings.refresh_minutes = minutes;
            assert!(settings.validate().is_ok());
        }
        settings.refresh_minutes = 7;
        assert!(
            settings.validate().is_err(),
            "only the listed refresh times"
        );
        settings.refresh_minutes = 15;
        // Settings saved before the refresh time existed read as the default.
        let old: UsageSettings = serde_json::from_str(r#"{"currency":"$"}"#).unwrap();
        assert_eq!(old.refresh_minutes, 15);
        settings.set_price(
            "m",
            Some(ModelPrice {
                model: "m".into(),
                input: 1,
                cached_input: None,
                output: 1,
            }),
        );
        assert!(settings.validate().is_ok());
        settings.prices.push(settings.prices[0].clone());
        assert!(settings.validate().is_err(), "one price per model");
        settings.set_price("m", None);
        assert!(settings.prices.is_empty());
        settings.currency = "dollars".into();
        assert!(settings.validate().is_err());
        settings.currency = "$".into();
        settings.status_bar = vec![StatusBarItem::Cost, StatusBarItem::Cost];
        assert!(settings.validate().is_err());
        for item in StatusBarItem::ALL {
            assert_eq!(StatusBarItem::from_id(item.id()), Some(item));
        }
    }

    #[test]
    fn a_custom_source_address_is_https_or_this_computer() {
        for good in [
            "https://usage.example.com/me",
            "https://usage.example.com:8443/v1/usage",
            "HTTPS://Usage.Example.com",
            "http://localhost:8080/usage",
            "http://127.0.0.1:9/u",
            "http://[::1]:9000/u",
            "https://127.0.0.1/u",
        ] {
            assert_eq!(validate_source_url(good), Ok(()), "{good}");
        }
        for bad in [
            "",
            "http://usage.example.com/me",
            "http://localhost.evil.example/me",
            "ftp://usage.example.com/",
            "https://user:pass@usage.example.com/",
            "https://usage.example.com/?key=abc",
            "https://usage.example.com/me#x",
            "https://usage.example.com:/me",
            "https://usage.example.com:99999999/me",
            "https:// usage.example.com/",
            "https://usage.example.com\\evil/",
            "https:///path",
            "https://-bad.example.com/",
            "usage.example.com/me",
        ] {
            assert!(validate_source_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn custom_sources_are_bounded_and_get_a_free_slot() {
        let mut settings = UsageSettings::default();
        assert_eq!(settings.free_source_id().as_deref(), Some("usage-1"));
        let source = |slot: usize, label: &str| UsageSourceConfig {
            id: format!("usage-{slot}"),
            label: label.into(),
            url: "https://usage.example.com/me".into(),
        };
        settings.sources.push(source(1, "One"));
        settings.sources.push(source(3, "Three"));
        assert!(settings.validate().is_ok());
        assert_eq!(settings.free_source_id().as_deref(), Some("usage-2"));
        let mut duplicate_label = settings.clone();
        duplicate_label.sources.push(source(2, "One"));
        assert!(duplicate_label.validate().is_err());
        let mut duplicate_id = settings.clone();
        duplicate_id.sources.push(source(1, "Other"));
        assert!(duplicate_id.validate().is_err());
        let mut odd_id = settings.clone();
        odd_id.sources[0].id = "usage-9".into();
        assert!(odd_id.validate().is_err());
        odd_id.sources[0].id = "../secret".into();
        assert!(odd_id.validate().is_err());
        let mut long = settings.clone();
        long.sources[0].label = "x".repeat(41);
        assert!(long.validate().is_err());
        let mut full = UsageSettings::default();
        for slot in 1..=8 {
            full.sources.push(source(slot, &format!("S{slot}")));
        }
        assert!(full.validate().is_ok());
        assert_eq!(full.free_source_id(), None);
        // Settings saved before sources existed still read.
        let old: UsageSettings = serde_json::from_str(
            r#"{"currency":"$","prices":[],"status_bar":[],"refresh_minutes":15}"#,
        )
        .unwrap();
        assert!(old.sources.is_empty());
        assert!(is_usage_source_id("usage-8"));
        assert!(!is_usage_source_id("usage-0"));
        assert!(!is_usage_source_id("deepseek"));
    }
}
