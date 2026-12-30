// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Icons and pictures built into the program.

use std::borrow::Cow;

use argentum_view::domain::{ProviderKind, model_names::provider_mark};
use gpui::{AssetSource, Hsla, IntoElement, Pixels, Result, SharedString, Styled, Svg, px, svg};

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn icon_bytes(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)*
                _ => None,
            }
        }

        const NAMES: &[&str] = &[$($name),*];
    };
}

/// The marks of companies and model families, most from Lobe Icons.
macro_rules! brands {
    ($($name:literal),* $(,)?) => {
        fn brand_bytes(name: &str) -> Option<&'static [u8]> {
            match name {
                $(concat!("brand-", $name) => {
                    Some(include_bytes!(concat!("../assets/brands/", $name, ".svg")))
                })*
                _ => None,
            }
        }

        const BRANDS: &[&str] = &[$(concat!("brand-", $name)),*];
    };
}

icons![
    "align-left",
    "archive",
    "arrow-down",
    "arrow-left",
    "arrow-right-left",
    "arrow-up",
    "audio-lines",
    "book-open",
    "boxes",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "chevron-up",
    "circle-question-mark",
    "clock",
    "code",
    "copy",
    "cpu",
    "dot",
    "download",
    "ellipsis",
    "external-link",
    "eye",
    "eye-off",
    "file",
    "file-diff",
    "fold-vertical",
    "folder",
    "gauge",
    "git-branch",
    "git-fork",
    "git-merge",
    "globe",
    "graduation-cap",
    "image",
    "key",
    "layout-dashboard",
    "list-checks",
    "maximize",
    "memory-stick",
    "message-circle",
    "message-circle-question",
    "mic",
    "minus",
    "mouse-pointer",
    "palette",
    "panel-left",
    "panel-right",
    "paperclip",
    "pause",
    "pencil",
    "phone",
    "pin",
    "play",
    "plug",
    "plus",
    "refresh",
    "restore",
    "search",
    "send",
    "server",
    "settings",
    "shield-check",
    "sliders-horizontal",
    "square",
    "square-pen",
    "target",
    "terminal",
    "text-quote",
    "trash",
    "triangle-alert",
    "type",
    "undo",
    "users",
    "video",
    "volume",
    "webhook",
    "workflow",
    "x",
];

brands![
    "anthropic",
    "azure",
    "cerebras",
    "chutes",
    "claude",
    "cloudflare",
    "cohere",
    "deepinfra",
    "deepseek",
    "devin",
    "featherless",
    "fireworks",
    "gemini",
    "github",
    "google",
    "grok",
    "groq",
    "huggingface",
    "hunyuan",
    "hyperbolic",
    "ibm",
    "kimi",
    "lmstudio",
    "meta",
    "microsoft",
    "minimax",
    "mistral",
    "moonshot",
    "nebius",
    "novita",
    "nvidia",
    "ollama",
    "openai",
    "opencode",
    "openrouter",
    "perplexity",
    "qwen",
    "sambanova",
    "siliconcloud",
    "stepfun",
    "together",
    "venice",
    "vercel",
    "xai",
    "xiaomi",
    "zai",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "logo.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/logo.png"))));
        }
        Ok(path
            .strip_prefix("icons/")
            .and_then(|name| icon_bytes(name).or_else(|| brand_bytes(name)))
            .map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// The icon of a name that comes from a list.
pub fn known(name: &str) -> Option<&'static str> {
    NAMES.iter().find(|known| **known == name).copied()
}

/// The mark of a company or a model family, if it is built in.
pub fn brand(mark: &str) -> Option<&'static str> {
    BRANDS
        .iter()
        .find(|name| name.strip_prefix("brand-") == Some(mark))
        .copied()
}

/// What stands beside a provider: its own mark, or that it is a server.
pub fn provider_icon(endpoint: &str, kind: ProviderKind) -> &'static str {
    let local = matches!(kind, ProviderKind::LocalLlamaCpp);
    provider_mark(endpoint, kind)
        .and_then(brand)
        .unwrap_or(if local { "cpu" } else { "server" })
}

/// An icon at the size used beside text.
pub fn icon(name: &'static str, color: Hsla) -> Svg {
    icon_at(name, px(16.), color)
}

/// Letters sit a little below the middle of their line, so an icon beside them does
/// too.
pub fn icon_at(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    icon_alone(name, size, color).relative().top(px(1.))
}

/// An icon with nothing beside it, exactly in the middle.
pub fn icon_alone(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}")))
        .flex_none()
        .size(size)
        .text_color(color)
}

pub fn logo(size: Pixels) -> impl IntoElement {
    gpui::img("logo.png").flex_none().size(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_picture() {
        for name in NAMES.iter().chain(BRANDS) {
            let bytes = icon_bytes(name).or_else(|| brand_bytes(name));
            let text = std::str::from_utf8(bytes.expect(name)).expect(name);
            assert!(
                text.contains("<svg") && text.contains("currentColor"),
                "{name}"
            );
        }
    }

    #[test]
    fn every_known_maker_and_provider_has_its_mark() {
        use argentum_view::domain::model_names::{Maker, PROVIDERS};
        let makers = Maker::ALL.map(Maker::mark).into_iter();
        let local = ["lmstudio", "ollama", "azure"];
        for mark in makers.chain(PROVIDERS.map(|(_, mark)| mark)).chain(local) {
            assert!(brand(mark).is_some(), "{mark}");
        }
    }
}
