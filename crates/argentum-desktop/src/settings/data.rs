// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the pages show until the window is connected to the runtime.

use std::collections::BTreeSet;

use argentum_view::{
    access::Mode,
    approvals::{Allowed, Kind, Where},
};

#[derive(Clone)]
pub struct Provider {
    pub name: &'static str,
    pub address: &'static str,
    pub key: bool,
    /// Name and size of the context.
    pub models: Vec<(&'static str, &'static str)>,
    /// Tokens of this month, and how many are allowed.
    pub used: i64,
    pub limit: Option<i64>,
}

#[derive(Clone)]
pub struct Import {
    pub app: &'static str,
    pub what: &'static str,
    pub on: bool,
}

#[derive(Clone)]
pub struct Check {
    pub command: &'static str,
    pub approved: bool,
}

/// The data, and what it was before the last removal. Any other change is made through
/// [`Kept::edit`], which lets go of that: an undo must not take a later change along.
pub struct Kept {
    now: Data,
    before: Option<Data>,
}

impl Kept {
    pub const fn new(now: Data) -> Self {
        Self { now, before: None }
    }

    pub fn edit(&mut self) -> &mut Data {
        self.before = None;
        &mut self.now
    }

    pub fn remove(&mut self, act: impl FnOnce(&mut Data)) {
        self.before = Some(self.now.clone());
        act(&mut self.now);
    }

    pub const fn can_take_back(&self) -> bool {
        self.before.is_some()
    }

    pub fn take_back(&mut self) {
        if let Some(before) = self.before.take() {
            self.now = before;
        }
    }
}

impl std::ops::Deref for Kept {
    type Target = Data;

    fn deref(&self) -> &Data {
        &self.now
    }
}

/// Everything a page can add or remove.
#[derive(Clone)]
pub struct Data {
    pub mode: Mode,
    /// Tools that differ from what the mode turns on.
    pub switched: BTreeSet<&'static str>,
    pub allowed: Vec<Allowed>,
    pub providers: Vec<Provider>,
    pub token: bool,
    pub memory: Vec<String>,
    pub corrections: Vec<String>,
    pub version: u32,
    pub checks: Vec<Check>,
    pub projects: Vec<(&'static str, &'static str)>,
    pub imports: Vec<Import>,
    pub devices: Vec<(&'static str, &'static str)>,
    pub sources: Vec<String>,
    /// Model, and what a million tokens cost: read, read again from the cache, written.
    pub prices: Vec<(&'static str, [String; 3])>,
}

pub const VOICES: [(&str, &str); 4] = [
    ("Warden Titan", "English"),
    ("Supertonic M2", "English"),
    ("Supertonic F1", "English"),
    ("Pokka", "Russian"),
];

/// Tested with Argentum first, then by name.
pub const HOSTED: [&str; 24] = [
    "DeepSeek",
    "OpenCode Go",
    "OpenRouter",
    "Anthropic",
    "Cerebras",
    "ChatGPT plan",
    "Cohere",
    "Fireworks AI",
    "GitHub Models",
    "Google Gemini",
    "Groq",
    "MiniMax",
    "Mistral",
    "Moonshot AI",
    "OpenAI API",
    "Perplexity",
    "Qwen (DashScope)",
    "Together AI",
    "xAI",
    "Z.AI (GLM)",
    "llama.cpp",
    "LM Studio",
    "Ollama",
    "Your own server",
];
pub const TESTED: usize = 3;

/// Thousands of tokens on each of the last thirty days, oldest first.
pub const DAYS: [u32; 30] = [
    420, 1_310, 2_240, 1_870, 640, 0, 0, 1_120, 2_960, 3_410, 1_540, 2_080, 380, 0, 1_760, 2_630,
    1_190, 3_050, 2_410, 910, 260, 1_980, 2_720, 3_880, 1_430, 2_190, 1_060, 540, 2_350, 1_280,
];

/// Model, its part of all tokens, and dollars for a million of them.
pub const SHARES: [(&str, f64, f64); 4] = [
    ("DeepSeek V4.1 Flash", 0.58, 0.09),
    ("Qwen3 Coder Next", 0.24, 0.),
    ("DeepSeek V4.1 Pro", 0.14, 0.31),
    ("Claude Opus 5.6", 0.04, 2.8),
];

impl Default for Data {
    fn default() -> Self {
        let mut id = 0;
        let mut allow = |place: &Where, kind, program: &str, what: &str, days, uses| {
            id += 1;
            Allowed {
                id,
                place: place.clone(),
                kind,
                program: program.into(),
                what: what.into(),
                days_since_use: days,
                uses,
            }
        };
        let here = Where::Project("argentum".into());
        let site = Where::Project("website".into());
        let all = Where::Everywhere;
        let (command, website, files) = (Kind::Command, Kind::Website, Kind::Files);
        Self {
            mode: Mode::Automatic,
            switched: BTreeSet::new(),
            allowed: vec![
                allow(&Where::Chat, command, "git", "git diff --stat", 0, 6),
                allow(&here, command, "cargo", "cargo test \u{2026}", 0, 42),
                allow(&here, command, "cargo", "cargo clippy --all-targets", 0, 17),
                allow(&here, command, "cargo", "cargo fmt --check", 1, 31),
                allow(&here, command, "cargo", "cargo build --release", 41, 3),
                allow(&here, command, "git", "git fetch", 0, 12),
                allow(&here, command, "git", "git log \u{2026}", 1, 55),
                allow(&here, command, "gh", "gh pr view \u{2026}", 4, 9),
                allow(&here, website, "", "docs.rs", 0, 28),
                allow(&here, website, "", "api.search.brave.com", 1, 14),
                allow(&here, files, "", "Delete in target", 4, 2),
                allow(&all, command, "rg", "rg \u{2026}", 0, 210),
                allow(&all, website, "", "crates.io", 3, 19),
                allow(&site, command, "npm", "npm run build", 13, 22),
                allow(&site, command, "npm", "npm test", 13, 40),
                allow(&site, command, "npx", "npx playwright test", 53, 4),
                allow(&site, website, "", "registry.npmjs.org", 56, 6),
            ],
            providers: vec![
                Provider {
                    name: "DeepSeek",
                    address: "api.deepseek.com",
                    key: true,
                    models: vec![
                        ("DeepSeek V4.1 Flash", "1M context"),
                        ("DeepSeek V4.1 Pro", "1M context"),
                    ],
                    used: 18_400_000,
                    limit: Some(50_000_000),
                },
                Provider {
                    name: "Anthropic",
                    address: "api.anthropic.com",
                    key: true,
                    models: vec![("Claude Opus 5.6", "1M context")],
                    used: 1_200_000,
                    limit: None,
                },
            ],
            token: false,
            memory: [
                "Imports must stay in one transaction",
                "Use rebase for pull requests",
                "Tests run with cargo test, not nextest",
                "The phone build needs NDK 29",
            ]
            .map(str::to_owned)
            .to_vec(),
            corrections: [
                "Run clippy before a pull request",
                "Keep public names when files are renamed",
            ]
            .map(str::to_owned)
            .to_vec(),
            version: 3,
            checks: vec![
                Check {
                    command: "cargo test --workspace",
                    approved: true,
                },
                Check {
                    command: "cargo clippy --all-targets",
                    approved: true,
                },
                Check {
                    command: "cargo fmt --check",
                    approved: false,
                },
            ],
            projects: vec![
                ("argentum", "A:\\projects\\argentum"),
                ("website", "A:\\projects\\website"),
                ("notes", "A:\\projects\\notes"),
            ],
            imports: [
                ("Claude Code", "2 MCP servers"),
                ("Claude Code", "3 skills"),
                ("Claude Code", "4 commands"),
                ("Codex", "1 MCP server"),
                ("OpenCode", "1 skill"),
            ]
            .map(|(app, what)| Import {
                app,
                what,
                on: true,
            })
            .to_vec(),
            devices: vec![("Pixel 9", "Seen today")],
            sources: vec!["https://limits.example.com/team".into()],
            prices: vec![
                (
                    "DeepSeek V4.1 Flash",
                    ["0.07", "0.01", "0.28"].map(str::to_owned),
                ),
                (
                    "DeepSeek V4.1 Pro",
                    ["0.27", "0.03", "1.10"].map(str::to_owned),
                ),
                (
                    "Claude Opus 5.6",
                    ["5.00", "0.50", "25.00"].map(str::to_owned),
                ),
            ],
        }
    }
}
