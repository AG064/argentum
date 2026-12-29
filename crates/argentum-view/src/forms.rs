// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What can be filled in on a page of the settings, and what it asks for then.

use argentum_domain::{
    hooks::{AgentHook, HookPoint},
    usage_settings::validate_source_url,
    AppCommand,
};

use crate::{
    desk::Order,
    hooks::time_limit,
    jobs::{Job, Secret},
    known::{own_server, room, Known},
    settings::Unit,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// The key of a provider that is being added, by its preset.
    Provider(String),
    Server,
    Memory,
    Correction,
    /// A command that runs around the agent's work.
    Hook,
    Source,
    Pair,
}

/// One thing to fill in: its name, an example, and whether it is typed hidden.
pub struct Blank(pub &'static str, pub &'static str, pub bool);

impl Form {
    pub fn blanks(&self) -> &'static [Blank] {
        match self {
            Self::Provider(_) => &[Blank(said!("API key"), said!("Paste the key"), true)],
            Self::Server => &[
                Blank(said!("Address"), "http://127.0.0.1:8000/v1", false),
                Blank(said!("Model"), "qwen3-coder-30b", false),
                Blank(said!("Context size"), said!("32,768 tokens"), false),
            ],
            Self::Memory => &[Blank(
                said!("Memory"),
                said!("Use tabs in this project"),
                false,
            )],
            Self::Correction => &[
                Blank(
                    said!("What should it have done?"),
                    said!("Run only the changed tests"),
                    false,
                ),
                Blank(said!("The right command"), "cargo test -p store", false),
            ],
            Self::Hook => &[
                Blank(said!("Command"), "cargo fmt", false),
                Blank(said!("Time limit"), said!("30 seconds"), false),
            ],
            Self::Source => &[
                Blank(said!("Address"), "https://limits.example.com/you", false),
                Blank(said!("Key, if it needs one"), said!("Paste the key"), true),
            ],
            Self::Pair => &[Blank(
                said!("Address of the other device"),
                "192.168.1.20",
                false,
            )],
        }
    }

    pub fn act(&self) -> &'static str {
        match self {
            Self::Pair => tr!("Connect"),
            _ => tr!("Add"),
        }
    }

    pub fn sends(&self, order: &AppCommand) -> bool {
        matches!(
            (self, order),
            (Self::Memory, AppCommand::AddMemoryNote { .. })
                | (Self::Correction, AppCommand::AddCorrection { .. })
                | (Self::Hook, AppCommand::AddAgentHook { .. })
                | (Self::Server, AppCommand::SaveProviderProfile { .. })
                | (Self::Server, AppCommand::SaveProviderBudget { .. })
        )
    }

    pub fn sends_job(&self, job: &Job) -> bool {
        matches!(
            (self, job),
            (Self::Provider(_), Job::AddProvider { .. })
                | (Self::Source, Job::AddSource { .. })
                | (Self::Pair, Job::FindDevice { .. })
        )
    }

    /// What a filled in form asks for, or which field does not fit.
    pub fn orders(
        &self,
        texts: &[String],
        hook: (HookPoint, Option<&str>),
        known: &Known,
    ) -> Result<Vec<Order>, (usize, &'static str)> {
        let needed = |ix: usize, why| match texts.get(ix) {
            Some(text) if !text.is_empty() => Ok(text.clone()),
            _ => Err((ix, why)),
        };
        let secret = |ix: usize| {
            let text = texts.get(ix).filter(|text| !text.is_empty());
            text.map(|text| Secret::new(text.clone()))
        };
        Ok(match self {
            Self::Provider(preset) => {
                needed(0, tr!("Paste a key first"))?;
                vec![Order::Job(Job::AddProvider {
                    preset: preset.clone(),
                    key: secret(0),
                })]
            }
            Self::Server => {
                let address = needed(0, tr!("Type an address first"))?;
                let model = needed(1, tr!("Type the model's name first"))?;
                let size = needed(2, tr!("How much can the model hold?"))?;
                let size = tokens(&size).ok_or((2, tr!("From 1,024 to 100 million tokens")))?;
                let taken = |id: &str| known.profile(id).is_some();
                let profile = own_server(&address, &model, taken, !known.can_answer())
                    .ok_or((0, tr!("Starts with http:// or https://")))?;
                let profile_id = profile.id.clone();
                vec![
                    Order::App(AppCommand::SaveProviderProfile { profile }),
                    Order::App(AppCommand::SaveProviderBudget {
                        profile_id,
                        limits: room(size),
                    }),
                ]
            }
            Self::Memory => vec![Order::App(AppCommand::AddMemoryNote {
                text: needed(0, tr!("Type something first"))?,
            })],
            Self::Correction => vec![Order::App(AppCommand::AddCorrection {
                correction: needed(0, tr!("Type something first"))?,
                expected: vec![needed(1, tr!("Type the command first"))?],
            })],
            Self::Hook => {
                let line = needed(0, tr!("Type a command first"))?;
                let time = time_limit(texts.get(1).map_or("", String::as_str))
                    .ok_or((1, tr!("From 1 second to 5 minutes")))?;
                let (point, tool) = hook;
                let taken = |id: &str| known.hooks.iter().any(|hook| hook.id == id);
                let hook = AgentHook::typed(&line, point, tool, time, taken)
                    .map_err(|_| (0, tr!("This is too long, or there are too many already")))?;
                vec![Order::App(AppCommand::AddAgentHook { hook })]
            }
            Self::Source => {
                let address = needed(0, tr!("Type an address first"))?;
                validate_source_url(&address).map_err(|_| (0, tr!("Starts with https://")))?;
                vec![Order::Job(Job::AddSource {
                    address,
                    key: secret(1),
                })]
            }
            Self::Pair => vec![Order::Job(Job::FindDevice {
                address: needed(0, tr!("Type an address first"))?,
            })],
        })
    }
}

/// A number of tokens as it is typed, for example "32k" or "32,768 tokens".
pub fn tokens(typed: &str) -> Option<u64> {
    let amount = Unit::Tokens.read(typed.trim_end_matches("tokens").trim())?;
    u64::try_from(amount)
        .ok()
        .filter(|amount| (1024..=100_000_000).contains(amount))
}

pub fn shown_tokens(amount: u64) -> String {
    Unit::Tokens.show(i64::try_from(amount).unwrap_or(i64::MAX))
}
