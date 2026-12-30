// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a model takes in: text, pictures, sound, video and files.

use serde::{Deserialize, Serialize};

/// One kind of thing a model reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelInput {
    Text,
    Image,
    Audio,
    Video,
    File,
}

impl ModelInput {
    /// The kind a word of a provider's list means. Lists use plain words (`image`) or
    /// media types (`image/png`).
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        let word = word.trim().to_ascii_lowercase();
        Some(match word.split('/').next()? {
            "text" => Self::Text,
            "image" | "images" | "vision" => Self::Image,
            "audio" => Self::Audio,
            "video" => Self::Video,
            "pdf" | "file" | "files" | "document" => Self::File,
            "application" if word == "application/pdf" => Self::File,
            _ => return None,
        })
    }
}

/// The kinds in order, each once.
#[must_use]
pub fn sorted(kinds: impl IntoIterator<Item = ModelInput>) -> Vec<ModelInput> {
    let mut kinds: Vec<_> = kinds.into_iter().collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

const TEXT: &[ModelInput] = &[ModelInput::Text];
const PICTURES: &[ModelInput] = &[ModelInput::Text, ModelInput::Image];
const NO_FILES: &[ModelInput] = &[
    ModelInput::Text,
    ModelInput::Image,
    ModelInput::Audio,
    ModelInput::Video,
];
const EVERYTHING: &[ModelInput] = &[
    ModelInput::Text,
    ModelInput::Image,
    ModelInput::Audio,
    ModelInput::Video,
    ModelInput::File,
];
const SOUND: &[ModelInput] = &[ModelInput::Text, ModelInput::Image, ModelInput::Audio];
const FILMS: &[ModelInput] = &[ModelInput::Text, ModelInput::Image, ModelInput::Video];

/// What a model takes in by its provider's own documentation, for the providers whose
/// model lists do not say. A list that says it wins over this table, and a model that is
/// in neither is not known: nothing is guessed from a name.
///
/// OpenAI: "Input modalities" on each model's page
/// (<https://developers.openai.com/api/docs/models>). Google: "Supported data types" on
/// each model's page (<https://ai.google.dev/gemini-api/docs/models>). MiniMax:
/// <https://platform.minimax.io/docs/api-reference/text-openai-api>. DeepSeek: "Vision" on
/// <https://api-docs.deepseek.com/quick_start/pricing>. SambaNova: "Supported modalities"
/// on <https://docs.sambanova.ai/docs/en/models/sambacloud-models>. Groq:
/// <https://console.groq.com/docs/vision>. Read on 2026-12-30.
#[must_use]
pub fn documented_inputs(endpoint: &str, model: &str) -> Option<&'static [ModelInput]> {
    let rest = endpoint.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(match host {
        "api.openai.com" => match undated(model) {
            "gpt-6.3-astra" => SOUND,
            "chat-latest" | "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-sol" | "gpt-6.1-terra"
            | "gpt-6-astra" | "gpt-6-sol" | "gpt-6-luna" | "gpt-6-cyber" | "gpt-5.6"
            | "gpt-5.6-sol" | "gpt-5.6-terra" | "gpt-5.6-luna" | "gpt-5.6-cyber" | "gpt-5.5"
            | "gpt-5.5-pro" | "gpt-5.4" | "gpt-5.4-pro" | "gpt-5.4-mini" | "gpt-5.4-nano"
            | "gpt-5.3-codex" | "gpt-5.2" | "gpt-5.2-pro" | "gpt-5.1" | "gpt-5" | "gpt-5-mini"
            | "gpt-5-nano" | "gpt-5-chat-latest" | "gpt-4.1" | "gpt-4.1-mini" | "gpt-4.1-nano"
            | "gpt-4o" | "gpt-4o-mini" | "gpt-4-turbo" | "o1" | "o3" | "o4-mini" => PICTURES,
            "gpt-6.2-cyber" | "gpt-4" | "gpt-3.5-turbo" | "o1-mini" | "o3-mini" => TEXT,
            _ => return None,
        },
        "generativelanguage.googleapis.com" => {
            match model.strip_prefix("models/").unwrap_or(model) {
                "gemini-4-carbon"
                | "gemini-4-neon"
                | "gemini-4-hydrogen"
                | "gemini-3.8-flash"
                | "gemini-3.6-flash"
                | "gemini-3.5-flash"
                | "gemini-3.5-flash-lite"
                | "gemini-3.1-flash-lite"
                | "gemini-3.1-pro-preview"
                | "gemini-2.5-pro"
                | "gemini-2.5-flash-lite" => EVERYTHING,
                "gemini-2.5-flash" => NO_FILES,
                _ => return None,
            }
        }
        "api.deepseek.com" => match model {
            "deepseek-flash" | "deepseek-v4-flash" | "deepseek-v4-flash-vision-exp" => PICTURES,
            "deepseek-v4-pro" => TEXT,
            _ => return None,
        },
        "api.sambanova.ai" => match model {
            "MiniMax-M3.1-Flash" => FILMS,
            "gemma-4-31B-it" => PICTURES,
            "gpt-oss-120b" | "GLM-5.3" => TEXT,
            _ => return None,
        },
        "api.groq.com" => match model {
            "qwen/qwen3.8-27b" | "meta-models/muse-spark-open" => PICTURES,
            _ => return None,
        },
        "api.minimax.io" | "api.minimaxi.com" => match model {
            "MiniMax-M4" | "MiniMax-M3" | "MiniMax-M3.1-Flash" => FILMS,
            "MiniMax-M2.7"
            | "MiniMax-M2.7-highspeed"
            | "MiniMax-M2.5"
            | "MiniMax-M2.5-highspeed"
            | "MiniMax-M2.1"
            | "MiniMax-M2.1-highspeed"
            | "MiniMax-M2" => TEXT,
            _ => return None,
        },
        _ => return None,
    })
}

/// The name without the date of a snapshot, such as `-2026-04-14`.
fn undated(model: &str) -> &str {
    let Some((at, _)) = model.char_indices().rev().nth(10) else {
        return model;
    };
    let (name, date) = model.split_at(at);
    let is_date = date.char_indices().all(|(at, c)| match at {
        0 | 5 | 8 => c == '-',
        _ => c.is_ascii_digit(),
    });
    if is_date && !name.is_empty() {
        name
    } else {
        model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_media_types_mean_the_same_kinds() {
        for (word, kind) in [
            ("text", ModelInput::Text),
            ("image", ModelInput::Image),
            ("image/png", ModelInput::Image),
            ("Audio", ModelInput::Audio),
            ("audio/mp3", ModelInput::Audio),
            ("video/quicktime", ModelInput::Video),
            ("pdf", ModelInput::File),
            ("file", ModelInput::File),
            ("application/pdf", ModelInput::File),
        ] {
            assert_eq!(ModelInput::from_word(word), Some(kind), "{word}");
        }
        for word in ["", "3d", "application/zip", "embedding"] {
            assert_eq!(ModelInput::from_word(word), None, "{word}");
        }
    }

    #[test]
    fn documentation_covers_named_models_only() {
        let openai = "https://api.openai.com/v1/";
        assert_eq!(documented_inputs(openai, "gpt-5.6-sol"), Some(PICTURES));
        assert_eq!(
            documented_inputs(openai, "gpt-5.4-2026-03-05"),
            Some(PICTURES)
        );
        assert_eq!(documented_inputs(openai, "o3-mini-2025-01-31"), Some(TEXT));
        assert_eq!(documented_inputs(openai, "gpt-9"), None);
        assert_eq!(documented_inputs(openai, "-2026-03-05"), None);
        assert_eq!(documented_inputs(openai, "модель-2026-03"), None);
        let google = "https://generativelanguage.googleapis.com/v1beta/openai/";
        assert_eq!(
            documented_inputs(google, "models/gemini-3.8-flash"),
            Some(EVERYTHING)
        );
        assert_eq!(
            documented_inputs("https://api.minimax.io/v1/", "MiniMax-M2.7"),
            Some(TEXT)
        );
        let deepseek = "https://api.deepseek.com/";
        assert_eq!(
            documented_inputs(deepseek, "deepseek-flash"),
            Some(PICTURES)
        );
        assert_eq!(documented_inputs(deepseek, "deepseek-v4-pro"), Some(TEXT));
        // The same name somewhere else says nothing.
        for elsewhere in [
            "https://example.com/v1/",
            "http://api.openai.com/v1/",
            "https://api.openai.com.example.com/v1/",
            "",
        ] {
            assert_eq!(documented_inputs(elsewhere, "gpt-5.6"), None);
        }
    }
}
