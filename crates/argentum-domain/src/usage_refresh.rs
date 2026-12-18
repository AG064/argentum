// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! When to read a provider's limit windows again, and what to say about how
//! old the reading is.
//!
//! The rules are pure and take the time as an argument, so the app and the
//! terminal chat share them and tests can use a fake clock. A read happens on a
//! schedule the owner sets and after each run, never two at once. A failed read
//! keeps the last values and says so.

/// The refresh choices in minutes. 0 is Off.
pub const REFRESH_CHOICES: [u32; 4] = [0, 5, 15, 60];
/// The default refresh in minutes.
pub const DEFAULT_REFRESH_MINUTES: u32 = 15;
/// A read that has not answered after this long no longer blocks the next one.
pub const STALE_READ_SECONDS: u64 = 120;

/// A provider that reports usage, by its official endpoint. Each reports
/// allowance windows, an account balance, or both, in one `UsageReport`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageSource {
    /// OpenCode Go: 5-hour, weekly and monthly windows.
    OpenCodeGo,
    /// DeepSeek: an account balance.
    DeepSeek,
    /// OpenRouter: an account balance.
    OpenRouter,
    /// Moonshot (Kimi API): an account balance in USD.
    Moonshot,
    /// SiliconFlow: an account balance.
    SiliconFlow,
    /// Novita: an account balance in USD.
    Novita,
    /// Vercel AI Gateway: a credit balance, and a token pass window.
    VercelGateway,
    /// MiniMax coding plan: 5-hour and weekly windows.
    MiniMax,
}

impl UsageSource {
    /// True when the provider is read even if the owner has another provider
    /// selected, as long as the owner has a profile for it. Every other
    /// provider is read only while it is the selected one.
    pub fn read_when_unselected(self) -> bool {
        self == Self::OpenCodeGo
    }

    /// True when the provider reports an account balance.
    pub fn reports_balance(self) -> bool {
        !matches!(self, Self::OpenCodeGo | Self::MiniMax)
    }

    /// The provider's name, for messages.
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenCodeGo => "OpenCode Go",
            Self::DeepSeek => "DeepSeek",
            Self::OpenRouter => "OpenRouter",
            Self::Moonshot => "Moonshot",
            Self::SiliconFlow => "SiliconFlow",
            Self::Novita => "Novita",
            Self::VercelGateway => "Vercel AI Gateway",
            Self::MiniMax => "MiniMax",
        }
    }
}

/// What the provider at `endpoint` reports, judged by its official host only.
/// A custom endpoint, another port, embedded credentials or plain HTTP report
/// nothing, so no key is ever sent to them. The provider code checks again
/// before it sends anything.
pub fn usage_source(endpoint: &str) -> Option<UsageSource> {
    let rest = endpoint.strip_prefix("https://")?;
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    if authority.contains(['@', ':', '\\']) {
        return None;
    }
    let path = path.split(['?', '#']).next().unwrap_or("");
    match authority.to_ascii_lowercase().as_str() {
        "api.deepseek.com" => Some(UsageSource::DeepSeek),
        "openrouter.ai" => Some(UsageSource::OpenRouter),
        "api.moonshot.ai" => Some(UsageSource::Moonshot),
        "api.siliconflow.com" => Some(UsageSource::SiliconFlow),
        "api.novita.ai" => Some(UsageSource::Novita),
        "ai-gateway.vercel.sh" => Some(UsageSource::VercelGateway),
        "api.minimax.io" => Some(UsageSource::MiniMax),
        "opencode.ai" if path.trim_end_matches('/') == "inference/go/openai/v1" => {
            Some(UsageSource::OpenCodeGo)
        }
        _ => None,
    }
}

/// "Off" or "Every 15 minutes".
pub fn refresh_choice_label(minutes: u32) -> String {
    match minutes {
        0 => "Off".to_owned(),
        60 => "Every hour".to_owned(),
        minutes => format!("Every {minutes} minutes"),
    }
}

/// "just now", "3 min ago", "2 h ago" or "4 d ago".
pub fn ago_text(seconds: u64) -> String {
    match seconds {
        0..=44 => "just now".to_owned(),
        45..=3_599 => format!("{} min ago", (seconds / 60).max(1)),
        3_600..=86_399 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// The state of the reads of one provider's limit windows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageRefresh {
    in_flight_since: Option<u64>,
    last_attempt: Option<u64>,
    last_read: Option<u64>,
    last_failed: bool,
}

impl UsageRefresh {
    pub const fn new() -> Self {
        Self {
            in_flight_since: None,
            last_attempt: None,
            last_read: None,
            last_failed: false,
        }
    }

    /// Starts a read now. False when one is already waiting for its answer, and
    /// then nothing should be sent.
    pub fn begin(&mut self, now: u64) -> bool {
        if self.in_flight(now) {
            return false;
        }
        self.in_flight_since = Some(now);
        self.last_attempt = Some(now);
        true
    }

    /// Records the answer of a read: `ok` false keeps the last reading and marks
    /// it as stale.
    pub fn finish(&mut self, now: u64, ok: bool) {
        self.in_flight_since = None;
        self.last_attempt.get_or_insert(now);
        self.last_failed = !ok;
        if ok {
            self.last_read = Some(now);
        }
    }

    /// True when the schedule asks for a read at `now`. `interval_minutes` 0
    /// (Off) never does.
    pub fn due(&self, now: u64, interval_minutes: u32) -> bool {
        if interval_minutes == 0 || self.in_flight(now) {
            return false;
        }
        self.last_attempt
            .is_none_or(|at| now.saturating_sub(at) >= u64::from(interval_minutes) * 60)
    }

    /// Forgets everything, for another provider.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// True when a reading exists.
    pub fn has_reading(&self) -> bool {
        self.last_read.is_some()
    }

    /// What to tell the owner: "Read 3 min ago", or "Last read 20 min ago. The
    /// latest read failed." Empty before the first read.
    pub fn note(&self, now: u64) -> String {
        match (self.last_read, self.last_failed) {
            (Some(at), false) => format!("Read {}", ago_text(now.saturating_sub(at))),
            (Some(at), true) => format!(
                "Last read {}. The latest read failed.",
                ago_text(now.saturating_sub(at))
            ),
            (None, true) => "The latest read failed.".to_owned(),
            (None, false) => String::new(),
        }
    }

    fn in_flight(&self, now: u64) -> bool {
        self.in_flight_since
            .is_some_and(|since| now.saturating_sub(since) < STALE_READ_SECONDS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schedule_follows_the_interval_with_a_fake_clock() {
        let mut refresh = UsageRefresh::default();
        // Never read: due at once, unless Off.
        assert!(refresh.due(1_000, 15));
        assert!(!refresh.due(1_000, 0));
        assert!(refresh.begin(1_000));
        refresh.finish(1_005, true);
        assert!(!refresh.due(1_000 + 14 * 60, 15));
        assert!(refresh.due(1_000 + 15 * 60, 15));
        assert!(refresh.due(1_000 + 5 * 60, 5));
        assert!(!refresh.due(1_000 + 5 * 60 - 1, 5));
        assert!(!refresh.due(1_000 + 10 * 3_600, 0));
        assert!(refresh.due(1_000 + 3_600, 60));
        assert!(!refresh.due(1_000 + 3_599, 60));
    }

    #[test]
    fn two_reads_never_overlap_and_a_lost_answer_does_not_block_forever() {
        let mut refresh = UsageRefresh::default();
        assert!(refresh.begin(100));
        assert!(!refresh.begin(101));
        // Still waiting: not due, even long after the interval would pass.
        assert!(!refresh.due(100 + 60, 5));
        // No answer after the stale limit: the next read may start.
        assert!(refresh.begin(100 + STALE_READ_SECONDS));
        refresh.finish(100 + STALE_READ_SECONDS + 1, true);
        assert!(refresh.begin(100 + STALE_READ_SECONDS + 2));
    }

    #[test]
    fn a_failed_read_keeps_the_last_reading_and_says_so() {
        let mut refresh = UsageRefresh::default();
        assert_eq!(refresh.note(0), "");
        assert!(refresh.begin(1_000));
        refresh.finish(1_000, true);
        assert_eq!(refresh.note(1_000 + 180), "Read 3 min ago");
        assert!(refresh.begin(1_000 + 1_200));
        refresh.finish(1_000 + 1_200, false);
        assert!(refresh.has_reading());
        assert_eq!(
            refresh.note(1_000 + 1_200),
            "Last read 20 min ago. The latest read failed."
        );
        // A failure is retried on the schedule, not at once.
        assert!(!refresh.due(1_000 + 1_200 + 60, 15));
        assert!(refresh.due(1_000 + 1_200 + 15 * 60, 15));
        refresh.begin(1_000 + 3_000);
        refresh.finish(1_000 + 3_000, true);
        assert_eq!(refresh.note(1_000 + 3_000), "Read just now");

        let mut never = UsageRefresh::default();
        never.begin(5);
        never.finish(5, false);
        assert_eq!(never.note(6), "The latest read failed.");
        never.reset();
        assert_eq!(never.note(6), "");
    }

    #[test]
    fn only_official_hosts_have_a_usage_source() {
        let source = usage_source;
        assert_eq!(
            source("https://api.deepseek.com/"),
            Some(UsageSource::DeepSeek)
        );
        assert_eq!(
            source("https://openrouter.ai/api/v1/"),
            Some(UsageSource::OpenRouter)
        );
        assert_eq!(
            source("https://opencode.ai/inference/go/openai/v1/"),
            Some(UsageSource::OpenCodeGo)
        );
        assert_eq!(
            source("https://api.moonshot.ai/v1/"),
            Some(UsageSource::Moonshot)
        );
        assert_eq!(
            source("https://api.siliconflow.com/v1/"),
            Some(UsageSource::SiliconFlow)
        );
        assert_eq!(
            source("https://api.novita.ai/openai/v1/"),
            Some(UsageSource::Novita)
        );
        assert_eq!(
            source("https://ai-gateway.vercel.sh/v1/"),
            Some(UsageSource::VercelGateway)
        );
        assert_eq!(
            source("https://api.minimax.io/v1/"),
            Some(UsageSource::MiniMax)
        );
        assert!(UsageSource::OpenCodeGo.read_when_unselected());
        assert!(!UsageSource::Moonshot.read_when_unselected());
        assert!(UsageSource::Moonshot.reports_balance());
        assert!(UsageSource::VercelGateway.reports_balance());
        assert!(!UsageSource::MiniMax.reports_balance());
        assert!(!UsageSource::OpenCodeGo.reports_balance());
        for refused in [
            "http://api.deepseek.com/",
            "https://opencode.ai/zen/v1/",
            "https://api.deepseek.com.evil.example/",
            "https://api.deepseek.com:8443/",
            "https://user@openrouter.ai/",
            "https://evil.example/openrouter.ai/",
            "http://127.0.0.1:1234/v1/",
            "https://api.moonshot.cn/v1/",
            "https://api.siliconflow.cn/v1/",
            "https://api.moonshot.ai.evil.example/v1/",
            "https://api.minimax.io:444/v1/",
            "http://ai-gateway.vercel.sh/v1/",
            "",
        ] {
            assert_eq!(source(refused), None, "{refused}");
        }
    }

    #[test]
    fn ages_read_plainly() {
        assert_eq!(ago_text(10), "just now");
        assert_eq!(ago_text(60), "1 min ago");
        assert_eq!(ago_text(3 * 3_600 + 5), "3 h ago");
        assert_eq!(ago_text(2 * 86_400), "2 d ago");
        assert_eq!(refresh_choice_label(0), "Off");
        assert_eq!(refresh_choice_label(15), "Every 15 minutes");
        assert_eq!(refresh_choice_label(60), "Every hour");
    }
}
