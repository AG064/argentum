// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Exact token counts for the providers whose tokenizer is available offline.
//!
//! OpenAI's tokenizers are embedded in the `tiktoken-rs` crate, so counting
//! needs no network access and no download at runtime. Only OpenAI's own
//! endpoint and its known model families use them. Every other provider keeps
//! the byte-based estimate in the domain's `RequestAccounting`, which states
//! that it is an estimate.
//!
//! The count is of the whole serialized request body, JSON syntax included.
//! That over-counts the text the model sees, so it does not understate it.

use std::sync::OnceLock;

use tiktoken_rs::CoreBPE;
use url::Url;

/// A tokenizer this module can count with offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OfflineTokenizer {
    /// `o200k_base`: GPT-4o, GPT-4.1, GPT-5 and the o-series models.
    O200kBase,
    /// `cl100k_base`: GPT-4 and GPT-3.5 Turbo.
    Cl100kBase,
}

impl OfflineTokenizer {
    /// The label stored with the accounting. Only text is counted exactly.
    pub(crate) fn method(self, pictures: bool) -> &'static str {
        match (self, pictures) {
            (Self::O200kBase, false) => "exact_openai_o200k_base_wire_body_v1",
            (Self::Cl100kBase, false) => "exact_openai_cl100k_base_wire_body_v1",
            (Self::O200kBase, true) => "openai_o200k_base_text_with_estimated_pictures_v1",
            (Self::Cl100kBase, true) => "openai_cl100k_base_text_with_estimated_pictures_v1",
        }
    }

    fn bpe(self) -> Option<&'static CoreBPE> {
        static O200K: OnceLock<Option<CoreBPE>> = OnceLock::new();
        static CL100K: OnceLock<Option<CoreBPE>> = OnceLock::new();
        match self {
            Self::O200kBase => O200K
                .get_or_init(|| tiktoken_rs::o200k_base().ok())
                .as_ref(),
            Self::Cl100kBase => CL100K
                .get_or_init(|| tiktoken_rs::cl100k_base().ok())
                .as_ref(),
        }
    }
}

/// The offline tokenizer for a model on an endpoint, or `None` when there is
/// none. Only OpenAI's own host is matched, and only model names whose family
/// is known.
pub(crate) fn tokenizer_for(endpoint: &str, model: &str) -> Option<OfflineTokenizer> {
    let endpoint = Url::parse(endpoint).ok()?;
    if endpoint.scheme() != "https" || endpoint.host_str()? != "api.openai.com" {
        return None;
    }
    let model = model.trim().to_ascii_lowercase();
    let family = model.rsplit('/').next().unwrap_or(&model);
    let o200k = ["gpt-4o", "gpt-4.1", "gpt-5", "o1", "o3", "o4"]
        .iter()
        .any(|prefix| family.starts_with(prefix));
    if o200k {
        return Some(OfflineTokenizer::O200kBase);
    }
    if family.starts_with("gpt-4") || family.starts_with("gpt-3.5") {
        return Some(OfflineTokenizer::Cl100kBase);
    }
    None
}

/// The number of tokens in a serialized request body, or `None` when the
/// body is not UTF-8 or the tokenizer could not load.
pub(crate) fn count_body_tokens(tokenizer: OfflineTokenizer, body: &[u8]) -> Option<u64> {
    let text = std::str::from_utf8(body).ok()?;
    let bpe = tokenizer.bpe()?;
    u64::try_from(bpe.encode_ordinary(text).len()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_openai_host_and_known_families_get_an_offline_tokenizer() {
        let api = "https://api.openai.com/v1/";
        assert_eq!(
            tokenizer_for(api, "gpt-4o-mini"),
            Some(OfflineTokenizer::O200kBase)
        );
        assert_eq!(
            tokenizer_for(api, "gpt-4.1"),
            Some(OfflineTokenizer::O200kBase)
        );
        assert_eq!(
            tokenizer_for(api, "o3-mini"),
            Some(OfflineTokenizer::O200kBase)
        );
        assert_eq!(
            tokenizer_for(api, "gpt-4-turbo"),
            Some(OfflineTokenizer::Cl100kBase)
        );
        assert_eq!(
            tokenizer_for(api, "gpt-3.5-turbo"),
            Some(OfflineTokenizer::Cl100kBase)
        );
        // An unknown family keeps the estimate.
        assert_eq!(tokenizer_for(api, "some-other-model"), None);
        // Other hosts keep the estimate even with an OpenAI model name.
        assert_eq!(
            tokenizer_for("https://api.deepseek.com/v1/", "gpt-4o"),
            None
        );
        assert_eq!(tokenizer_for("http://api.openai.com/v1/", "gpt-4o"), None);
    }

    #[test]
    fn counts_match_the_published_tokenization_of_known_text() {
        // "hello world" is two tokens in both encodings.
        assert_eq!(
            count_body_tokens(OfflineTokenizer::O200kBase, b"hello world"),
            Some(2)
        );
        assert_eq!(
            count_body_tokens(OfflineTokenizer::Cl100kBase, b"hello world"),
            Some(2)
        );
        // Invalid UTF-8 is not counted, so the estimate is used instead.
        assert_eq!(
            count_body_tokens(OfflineTokenizer::O200kBase, &[0xff, 0xfe]),
            None
        );
    }

    #[test]
    fn the_method_label_names_the_tokenizer() {
        assert!(OfflineTokenizer::O200kBase
            .method(false)
            .contains("o200k_base"));
        assert!(OfflineTokenizer::Cl100kBase
            .method(false)
            .contains("cl100k_base"));
        // With pictures the count is not exact, and the label says so.
        let label = OfflineTokenizer::O200kBase.method(true);
        assert!(label.contains("estimated_pictures") && !label.contains("exact"));
    }
}
