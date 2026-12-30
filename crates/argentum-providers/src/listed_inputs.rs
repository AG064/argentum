// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the entry of a model list says the model takes in, and whether it answers in text.
//!
//! Every provider words this its own way. What is read here is what each one published on
//! 2026-12-30. A field that is missing or malformed says nothing, and a list that says
//! nothing leaves the model not known: names and tags of missing features are not read
//! as a no.

use argentum_domain::model_inputs::{sorted, ModelInput};
use serde_json::{Map, Value};

/// The most words of one list that are looked at.
const MAX_WORDS: usize = 64;

/// The fields of one entry.
pub(super) type Entry = Map<String, Value>;

fn at<'a>(entry: &'a Entry, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = entry.get(*first)?;
    for key in rest {
        value = value.get(*key)?;
    }
    Some(value)
}

fn words<'a>(entry: &'a Entry, path: &[&str]) -> Option<Vec<&'a str>> {
    let words = at(entry, path)?.as_array()?.iter().take(MAX_WORDS);
    let words: Vec<_> = words.filter_map(Value::as_str).collect();
    (!words.is_empty()).then_some(words)
}

fn kinds<'a>(words: impl IntoIterator<Item = &'a str>) -> Option<Vec<ModelInput>> {
    let kinds = sorted(words.into_iter().filter_map(ModelInput::from_word));
    (!kinds.is_empty()).then_some(kinds)
}

/// What the model takes in, or `None` when the entry does not say.
pub(super) fn inputs(entry: &Entry) -> Option<Vec<ModelInput>> {
    // Lists of kinds: OpenCode and Vercel; DeepSeek, Chutes, Novita and xAI; OpenRouter,
    // the Hugging Face router and llama-server.
    let lists: [&[&str]; 3] = [
        &["modalities", "input"],
        &["input_modalities"],
        &["architecture", "input_modalities"],
    ];
    let listed = lists.iter().filter_map(|path| words(entry, path));
    if let Some(kinds) = listed.filter_map(kinds).next() {
        return Some(kinds);
    }
    // Nebius: `text+image->text`.
    if let Some(shape) = at(entry, &["architecture", "modality"]).and_then(Value::as_str) {
        let taken = shape.split("->").next().unwrap_or_default();
        if let Some(kinds) = kinds(taken.split('+').take(MAX_WORDS)) {
            return Some(kinds);
        }
    }
    // One switch for each kind. Without the one for pictures the rest says too little.
    let says = |paths: &[&[&str]]| {
        let mut found = paths.iter().filter_map(|path| at(entry, path)?.as_bool());
        found.next()
    };
    let pictures = says(&[
        // Anthropic
        &["capabilities", "image_input", "supported"],
        // Mistral and LM Studio
        &["capabilities", "vision"],
        // Venice
        &["model_spec", "capabilities", "supportsVision"],
        // Requesty
        &["supports_vision"],
        // Moonshot
        &["supports_image_in"],
        // Fireworks and Hyperbolic
        &["supports_image_input"],
        &["supportsImageInput"],
        // Featherless
        &["features", "image_input"],
    ])
    // DeepInfra marks the models that see. Without the mark it does not say no.
    .or_else(|| {
        let tags = words(entry, &["metadata", "tags"])?;
        let sees = tags.iter().any(|tag| matches!(*tag, "vlm" | "vision"));
        sees.then_some(true)
    })?;
    let audio = says(&[
        &["model_spec", "capabilities", "supportsAudioInput"],
        &["supports_audio"],
    ]);
    let video = says(&[
        &["model_spec", "capabilities", "supportsVideoInput"],
        &["supports_video_in"],
    ]);
    let files = says(&[&["capabilities", "pdf_input", "supported"]]);
    let kinds = [
        (ModelInput::Text, true),
        (ModelInput::Image, pictures),
        (ModelInput::Audio, audio == Some(true)),
        (ModelInput::Video, video == Some(true)),
        (ModelInput::File, files == Some(true)),
    ];
    Some(
        kinds
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(kind, _)| kind)
            .collect(),
    )
}

/// Whether an entry is the one of this model, by its name or another name it has.
pub(super) fn is_named(entry: &Entry, id: &str) -> bool {
    let own = entry.get("id").and_then(Value::as_str) == Some(id);
    own || words(entry, &["aliases"]).is_some_and(|names| names.contains(&id))
}

/// What a model of Ollama takes in, by its own page there: `capabilities` holds
/// `completion`, `vision`, `audio` and others.
pub(super) fn ollama_inputs(entry: &Entry) -> Option<Vec<ModelInput>> {
    let can = words(entry, &["capabilities"])?;
    let more = can.into_iter().filter_map(ModelInput::from_word);
    Some(sorted(more.chain([ModelInput::Text])))
}

/// Whether a model of Ollama writes answers. One that says nothing is kept.
pub(super) fn ollama_writes_text(entry: &Entry) -> bool {
    words(entry, &["capabilities"]).is_none_or(|can| can.contains(&"completion"))
}

/// Whether the model writes answers. Some lists also hold models that only draw, speak,
/// sort or measure; choosing one of those could only fail.
pub(super) fn writes_text(entry: &Entry) -> bool {
    let kind = entry.get("type").and_then(Value::as_str);
    if kind.is_some_and(|kind| {
        matches!(
            kind,
            "decision"
                | "embedding"
                | "embeddings"
                | "evaluation"
                | "extraction"
                | "image"
                | "moderation"
                | "realtime"
                | "rerank"
                | "reranking"
                | "speech"
                | "transcription"
                | "video"
        )
    }) {
        return false;
    }
    let lists: [&[&str]; 3] = [
        &["modalities", "output"],
        &["output_modalities"],
        &["architecture", "output_modalities"],
    ];
    let mut listed = lists.iter().filter_map(|path| words(entry, path));
    listed.next().is_none_or(|kinds| {
        kinds
            .iter()
            .any(|kind| ModelInput::from_word(kind) == Some(ModelInput::Text))
    })
}

#[cfg(test)]
mod tests {
    use super::ModelInput::{Audio, File, Image, Text, Video};
    use super::*;

    fn entry(json: &str) -> Entry {
        serde_json::from_str(json).expect("an entry")
    }

    #[test]
    fn each_provider_is_read_the_way_it_says_it() {
        for (provider, json, wanted) in [
            (
                "OpenCode",
                r#"{"type":"chat","modalities":{"input":["text","image/png","application/pdf","video/mp4","audio/mp3"],"output":["text"]}}"#,
                Some(vec![Text, Image, Audio, Video, File]),
            ),
            (
                "Vercel",
                r#"{"type":"language","modalities":{"input":["text","image","pdf"],"output":["text"]}}"#,
                Some(vec![Text, Image, File]),
            ),
            (
                "Novita",
                r#"{"input_modalities":["text"],"output_modalities":["text"]}"#,
                Some(vec![Text]),
            ),
            (
                "OpenRouter",
                r#"{"architecture":{"modality":"text+image->text","input_modalities":["file","image","text"],"output_modalities":["text"]}}"#,
                Some(vec![Text, Image, File]),
            ),
            (
                "Nebius",
                r#"{"architecture":{"modality":"text+image->text"}}"#,
                Some(vec![Text, Image]),
            ),
            (
                "Anthropic",
                r#"{"capabilities":{"image_input":{"supported":true},"pdf_input":{"supported":true}}}"#,
                Some(vec![Text, Image, File]),
            ),
            (
                "Mistral",
                r#"{"capabilities":{"completion_chat":true,"vision":false}}"#,
                Some(vec![Text]),
            ),
            (
                "Venice",
                r#"{"model_spec":{"capabilities":{"supportsVision":true,"supportsAudioInput":true,"supportsVideoInput":false}}}"#,
                Some(vec![Text, Image, Audio]),
            ),
            (
                "Requesty",
                r#"{"supports_vision":true,"supports_audio":false}"#,
                Some(vec![Text, Image]),
            ),
            (
                "Moonshot",
                r#"{"supports_image_in":true,"supports_video_in":true}"#,
                Some(vec![Text, Image, Video]),
            ),
            (
                "Fireworks",
                r#"{"supports_image_input":false}"#,
                Some(vec![Text]),
            ),
            (
                "Featherless with it",
                r#"{"features":{"image_input":true}}"#,
                Some(vec![Text, Image]),
            ),
            (
                "Featherless without",
                r#"{"features":{"tool_use":true}}"#,
                None,
            ),
            (
                "DeepInfra with it",
                r#"{"metadata":{"tags":["chat","vlm","vision"]}}"#,
                Some(vec![Text, Image]),
            ),
            (
                "DeepInfra without",
                r#"{"metadata":{"tags":["chat"]}}"#,
                None,
            ),
            (
                "a list that says nothing",
                r#"{"id":"model","owned_by":"x"}"#,
                None,
            ),
            (
                "a malformed one",
                r#"{"input_modalities":"image","modalities":[],"architecture":{"input_modalities":[1,2]},"supports_vision":"yes","capabilities":["vision"]}"#,
                None,
            ),
        ] {
            assert_eq!(inputs(&entry(json)), wanted, "{provider}");
        }
    }

    #[test]
    fn only_models_that_write_are_offered() {
        for (json, writes) in [
            (r#"{"type":"chat"}"#, true),
            (
                r#"{"type":"language","modalities":{"output":["text"]}}"#,
                true,
            ),
            (r#"{"type":"model"}"#, true),
            (r#"{"type":"embedding"}"#, false),
            (
                r#"{"type":"transcription","modalities":{"output":["text"]}}"#,
                false,
            ),
            (r#"{"modalities":{"output":["decision"]}}"#, false),
            (
                r#"{"architecture":{"output_modalities":["image","text"]}}"#,
                true,
            ),
            (r#"{"architecture":{"output_modalities":["image"]}}"#, false),
            (r#"{"id":"silent"}"#, true),
        ] {
            assert_eq!(writes_text(&entry(json)), writes, "{json}");
        }
    }
}
