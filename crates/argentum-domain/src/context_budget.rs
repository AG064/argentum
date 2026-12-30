// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Trusted-owner declarations, never permissions or provider-verified capacity.
use serde::{Deserialize, Serialize};

use crate::{ProviderKind, ProviderProfile};

/// All values apply to one exact saved configuration. Replacing a declaration
/// creates a new revision even when its numerical limits happen to be unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelBudget {
    pub revision: uuid::Uuid,
    pub profile_id: String,
    pub provider_kind: ProviderKind,
    pub endpoint: String,
    pub model: String,
    pub usable_context_tokens: u64,
    pub input_limit_tokens: Option<u64>,
    pub maximum_output_tokens: u32,
    pub requested_output_tokens: u32,
    pub uncertainty_tokens: u64,
}

impl ModelBudget {
    pub const SOURCE: &'static str = "trusted_owner_supplied_not_provider_verified";

    pub fn validate(&self, profile: &ProviderProfile) -> Result<(), &'static str> {
        if self.revision.is_nil()
            || self.profile_id != profile.id
            || self.provider_kind != profile.kind
            || self.endpoint != profile.endpoint
            || self.model != profile.model
        {
            return Err(
                "budget binding is stale; declare a budget for the current profile configuration",
            );
        }
        let chatgpt_uncapped = profile.id == "chatgpt"
            && profile.kind == ProviderKind::OpenAiCompatible
            && profile.endpoint == "https://api.openai.com/v1/";
        // Resource bounds are client configuration limits, not model capacities.
        if self.usable_context_tokens == 0
            || self.usable_context_tokens > 100_000_000
            || self.maximum_output_tokens == 0
            || (self.requested_output_tokens == 0
                && !chatgpt_uncapped
                && (profile.kind != ProviderKind::LocalLlamaCpp
                    || u64::from(self.maximum_output_tokens) + 1 != self.usable_context_tokens))
            || (chatgpt_uncapped && self.requested_output_tokens != 0)
            || (chatgpt_uncapped
                && u64::from(self.maximum_output_tokens)
                    .checked_add(self.uncertainty_tokens)
                    .is_none_or(|reserved| reserved >= self.usable_context_tokens))
            || self.requested_output_tokens > self.maximum_output_tokens
            || u64::from(self.maximum_output_tokens) >= self.usable_context_tokens
            || self.uncertainty_tokens < 128
            || self
                .input_limit_tokens
                .is_some_and(|limit| limit == 0 || limit > self.usable_context_tokens)
            || u64::from(self.requested_output_tokens)
                .checked_add(self.uncertainty_tokens)
                .is_none_or(|reserved| reserved >= self.usable_context_tokens)
        {
            return Err(
                "invalid context/input/output/uncertainty relationship; no allowance was reduced",
            );
        }
        Ok(())
    }
}

/// Estimated accounting, not observed usage or a universal tokenizer bound.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestAccounting {
    pub method: String,
    pub capacity_source: String,
    pub budget_revision: uuid::Uuid,
    pub profile_id: String,
    pub model: String,
    pub provider_endpoint: String,
    pub provider_kind: ProviderKind,
    pub accounted_input: u64,
    pub serialized_message_bytes: u64,
    pub message_components: std::collections::BTreeMap<String, u64>,
    pub serialized_catalog_bytes: u64,
    pub serialized_envelope_bytes: u64,
    pub output_reserve: u32,
    pub uncertainty_allowance: u64,
    pub usable_context: u64,
    pub separate_input_limit: Option<u64>,
    pub maximum_output: u32,
    pub bundled_model_context_limit: Option<u64>,
    pub profile_catalog_context_limit: Option<u64>,
    pub profile_catalog_source: Option<crate::ProviderCatalogSource>,
    pub fits: bool,
}

/// Serialized UTF-8 bytes counted as one estimated token.
///
/// Measured requests run near 3.6 bytes per token for code, JSON and English
/// text, so 2.5 keeps a margin of about 1.5 times. Text that tokenizes more
/// densely, such as some CJK scripts, can still exceed the estimate; the owner
/// uncertainty allowance and the provider's own limit cover that case.
pub const WIRE_BYTES_PER_ESTIMATED_TOKEN_TIMES_TWO: u64 = 5;

/// Estimated input tokens for a serialized request of `bytes` UTF-8 bytes,
/// when only the length is known.
pub fn estimated_tokens_for_wire_bytes(bytes: u64) -> u64 {
    bytes
        .saturating_mul(2)
        .div_ceil(WIRE_BYTES_PER_ESTIMATED_TOKEN_TIMES_TWO)
}

/// A run of letters, digits and `+/=_-` at least this long, with at least one
/// digit per ten characters, is treated as dense data such as hex or base64.
const DENSE_RUN_MINIMUM: usize = 32;

/// Estimated input tokens for a serialized request body.
///
/// Ordinary text counts at 2.5 bytes per token. Tokenizers split some content
/// much more finely, so those parts count higher: dense runs such as hex and
/// base64 count one token per byte, and non-ASCII text such as emoji or CJK
/// counts one token per two bytes. Measured ratios: prose 4 to 5 bytes per
/// token, code 3.5 to 4.5, JSON 2.7, base64 1.35, hex 1.14, emoji 2.0.
pub fn estimated_tokens_for_wire(body: &[u8]) -> u64 {
    let is_dense_byte =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'_' | b'-');
    let mut ordinary_twice: u64 = 0; // ordinary ASCII bytes, counted in halves below
    let mut dense: u64 = 0;
    let mut non_ascii: u64 = 0;
    let mut index = 0;
    while index < body.len() {
        let byte = body[index];
        if !byte.is_ascii() {
            non_ascii += 1;
            index += 1;
            continue;
        }
        if is_dense_byte(byte) {
            let start = index;
            let mut digits = 0usize;
            while index < body.len() && body[index].is_ascii() && is_dense_byte(body[index]) {
                digits += usize::from(body[index].is_ascii_digit());
                index += 1;
            }
            let run = index - start;
            if run >= DENSE_RUN_MINIMUM && digits.saturating_mul(10) >= run {
                dense += run as u64;
            } else {
                ordinary_twice += 2 * run as u64;
            }
            continue;
        }
        ordinary_twice += 2;
        index += 1;
    }
    ordinary_twice
        .div_ceil(WIRE_BYTES_PER_ESTIMATED_TOKEN_TIMES_TWO)
        .saturating_add(dense)
        .saturating_add(non_ascii.div_ceil(2))
}

/// The pictures inside a serialized request. Their encoded data is not text:
/// a model looks at a picture in patches, however large its file is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PictureData {
    /// Bytes of encoded picture data in the request body.
    pub bytes: u64,
    /// Estimated tokens the model needs to look at them.
    pub tokens: u64,
}

/// Pixels along one side of the patches a picture is counted in.
const PICTURE_PATCH: u32 = 28;
/// The least and the most one picture counts for.
const PICTURE_TOKENS: std::ops::RangeInclusive<u64> = 85..=16_384;

/// Estimated tokens for one picture of this size.
///
/// Claude counts one token for each patch of 28 by 28 pixels and shrinks a
/// picture before it needs more than 4,784. Other models use larger patches or
/// tiles, or shrink later. A picture is therefore counted in full, up to a
/// limit well above what those models need.
#[must_use]
pub fn picture_tokens(width: u32, height: u32) -> u64 {
    let patches =
        u64::from(width.div_ceil(PICTURE_PATCH)) * u64::from(height.div_ceil(PICTURE_PATCH));
    patches.clamp(*PICTURE_TOKENS.start(), *PICTURE_TOKENS.end())
}

const PICTURE_BYTES: &str = "encoded_picture_bytes";
const PICTURE_COUNT: &str = "estimated_picture_tokens";

impl RequestAccounting {
    /// Counts the pictures of a request whose text was counted without them.
    /// `tokens` are the tokens of that text.
    fn with_pictures(mut self, pictures: PictureData) -> Self {
        if pictures.bytes > 0 {
            self.message_components
                .insert(PICTURE_BYTES.into(), pictures.bytes);
            self.message_components
                .insert(PICTURE_COUNT.into(), pictures.tokens);
        }
        self
    }

    /// The pictures this request carries.
    #[must_use]
    pub fn pictures(&self) -> PictureData {
        let named = |name| self.message_components.get(name).copied().unwrap_or(0);
        PictureData {
            bytes: named(PICTURE_BYTES),
            tokens: named(PICTURE_COUNT),
        }
    }

    /// The estimate from the stored sizes alone, whatever count replaced it.
    #[must_use]
    pub fn estimate_from_sizes(&self) -> Option<u64> {
        let pictures = self.pictures();
        let text = self.wire_bytes()?.checked_sub(pictures.bytes)?;
        Some(estimated_tokens_for_wire_bytes(text).saturating_add(pictures.tokens))
    }

    /// Estimated tokens from the serialized UTF-8 wire bytes when only their
    /// length is known, at 2.5 bytes per token, plus an owner allowance for
    /// unknown tokenization and protocol overhead. Prefer `from_wire_body`,
    /// which also counts dense content correctly.
    pub fn from_wire_bytes(
        budget: &ModelBudget,
        message_bytes: u64,
        catalog_bytes: u64,
        envelope_bytes: u64,
    ) -> Result<Self, &'static str> {
        let wire_bytes = message_bytes
            .checked_add(catalog_bytes)
            .and_then(|n| n.checked_add(envelope_bytes))
            .ok_or("context accounting overflow")?;
        Self::build(
            budget,
            estimated_tokens_for_wire_bytes(wire_bytes),
            [message_bytes, catalog_bytes, envelope_bytes],
            "estimated_utf8_wire_bytes_v2_2_5_bytes_per_token_not_tokenizer_upper_bound",
        )
    }

    /// Estimated tokens from the exact serialized request body, counting
    /// ordinary text, dense data and non-ASCII text separately (see
    /// `estimated_tokens_for_wire`), plus the owner allowance. Conservative for
    /// common content, but NOT a proof of an upper bound for every tokenizer.
    pub fn from_wire_body(
        budget: &ModelBudget,
        body: &[u8],
        message_bytes: u64,
        catalog_bytes: u64,
        envelope_bytes: u64,
    ) -> Result<Self, &'static str> {
        Self::from_wire_text(
            budget,
            body,
            PictureData::default(),
            [message_bytes, catalog_bytes, envelope_bytes],
        )
    }

    /// The same for a body that carries pictures. `text` is the body without
    /// their encoded data; the byte sizes are those of the whole body.
    pub fn from_wire_text(
        budget: &ModelBudget,
        text: &[u8],
        pictures: PictureData,
        sizes: [u64; 3],
    ) -> Result<Self, &'static str> {
        let accounting = Self::build(
            budget,
            estimated_tokens_for_wire(text)
                .checked_add(pictures.tokens)
                .ok_or("context accounting overflow")?,
            sizes,
            "estimated_utf8_wire_content_v3_dense_aware_not_tokenizer_upper_bound",
        )?;
        accounting.checked_against(text, pictures)
    }

    fn checked_against(self, text: &[u8], pictures: PictureData) -> Result<Self, &'static str> {
        let body = pictures
            .bytes
            .checked_add(text.len() as u64)
            .ok_or("context accounting overflow")?;
        if self.wire_bytes().ok_or("context accounting overflow")? != body {
            return Err("wire byte components do not match the request body");
        }
        Ok(self.with_pictures(pictures))
    }

    /// Accounting from a tokenizer's count of the serialized request body
    /// without its pictures, which are estimated and added.
    /// `method` names the tokenizer and the body it counted, so the count is
    /// labelled wherever the accounting is shown. The owner's uncertainty
    /// allowance still applies on top of the count.
    pub fn from_counted_wire_text(
        budget: &ModelBudget,
        text: &[u8],
        counted_tokens: u64,
        pictures: PictureData,
        sizes: [u64; 3],
        method: &str,
    ) -> Result<Self, &'static str> {
        let accounting = Self::build(
            budget,
            counted_tokens
                .checked_add(pictures.tokens)
                .ok_or("context accounting overflow")?,
            sizes,
            method,
        )?;
        accounting.checked_against(text, pictures)
    }

    /// Accounting from token counts a provider path already estimated, such
    /// as the on-device engine. The serialized fields then hold those token
    /// estimates.
    pub fn from_estimated_tokens(
        budget: &ModelBudget,
        message_tokens: u64,
        catalog_tokens: u64,
    ) -> Result<Self, &'static str> {
        let input = message_tokens
            .checked_add(catalog_tokens)
            .ok_or("context accounting overflow")?;
        Self::build(
            budget,
            input,
            [message_tokens, catalog_tokens, 0],
            "estimated_native_engine_tokens_not_tokenizer_upper_bound",
        )
    }

    fn build(
        budget: &ModelBudget,
        input: u64,
        [message_bytes, catalog_bytes, envelope_bytes]: [u64; 3],
        method: &str,
    ) -> Result<Self, &'static str> {
        let uncertain_input = input
            .checked_add(budget.uncertainty_tokens)
            .ok_or("context accounting overflow")?;
        // Uncapped plan output still reserves the declared maximum for admission.
        let output_reserve =
            if budget.profile_id == "chatgpt" && budget.requested_output_tokens == 0 {
                budget.maximum_output_tokens
            } else {
                budget.requested_output_tokens
            };
        let total = uncertain_input
            .checked_add(u64::from(output_reserve))
            .ok_or("context accounting overflow")?;
        Ok(Self {
            method: method.into(),
            capacity_source: ModelBudget::SOURCE.into(),
            budget_revision: budget.revision,
            profile_id: budget.profile_id.clone(),
            model: budget.model.clone(),
            provider_endpoint: budget.endpoint.clone(),
            provider_kind: budget.provider_kind,
            accounted_input: input,
            serialized_message_bytes: message_bytes,
            message_components: std::collections::BTreeMap::new(),
            serialized_catalog_bytes: catalog_bytes,
            serialized_envelope_bytes: envelope_bytes,
            output_reserve,
            uncertainty_allowance: budget.uncertainty_tokens,
            usable_context: budget.usable_context_tokens,
            separate_input_limit: budget.input_limit_tokens,
            maximum_output: budget.maximum_output_tokens,
            bundled_model_context_limit: None,
            profile_catalog_context_limit: None,
            profile_catalog_source: None,
            fits: total <= budget.usable_context_tokens
                && budget
                    .input_limit_tokens
                    .is_none_or(|limit| uncertain_input <= limit),
        })
    }

    /// Replaces the input count, and with it whether the request fits. The
    /// output reserve and the owner's uncertainty allowance still apply.
    pub fn recount(&mut self, input: u64, method: &str) {
        let uncertain = input.saturating_add(self.uncertainty_allowance);
        self.accounted_input = input;
        self.method = method.into();
        self.fits = uncertain.saturating_add(u64::from(self.output_reserve)) <= self.usable_context
            && self
                .separate_input_limit
                .is_none_or(|limit| uncertain <= limit);
    }

    /// The tokens a request may fill. Some models accept less input than their
    /// whole window.
    #[must_use]
    pub fn input_window(&self) -> u64 {
        self.separate_input_limit
            .map_or(self.usable_context, |limit| limit.min(self.usable_context))
    }

    /// Percent of the context window the input fills. An estimate from bytes
    /// alone is meant to be too high, so it counts at 0.7, the measured ratio.
    #[must_use]
    pub fn window_percent(&self) -> u64 {
        let input = if self.method.starts_with("estimated_utf8_") {
            self.accounted_input.saturating_mul(7) / 10
        } else {
            self.accounted_input
        };
        input
            .saturating_mul(100)
            .checked_div(self.input_window())
            .unwrap_or(0)
    }

    /// Total serialized wire bytes the estimate was computed from. Request
    /// bodies are checked against this, never against the token estimate.
    pub fn wire_bytes(&self) -> Option<u64> {
        self.serialized_message_bytes
            .checked_add(self.serialized_catalog_bytes)?
            .checked_add(self.serialized_envelope_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (ProviderProfile, ModelBudget) {
        let profile = ProviderProfile {
            id: "fixture".into(),
            label: "Synthetic fixture".into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: "http://127.0.0.1:12345/v1/".into(),
            model: "synthetic".into(),
            selected: true,
        };
        let budget = ModelBudget {
            revision: uuid::Uuid::new_v4(),
            profile_id: profile.id.clone(),
            provider_kind: profile.kind,
            endpoint: profile.endpoint.clone(),
            model: profile.model.clone(),
            usable_context_tokens: 1000,
            input_limit_tokens: Some(900),
            maximum_output_tokens: 200,
            requested_output_tokens: 100,
            uncertainty_tokens: 128,
        };
        (profile, budget)
    }

    #[test]
    fn chatgpt_uncapped_output_is_exact_route_bound_and_reserves_maximum() {
        let (mut profile, mut budget) = fixture();
        profile.id = "chatgpt".into();
        profile.endpoint = "https://api.openai.com/v1/".into();
        budget.profile_id = profile.id.clone();
        budget.endpoint = profile.endpoint.clone();
        budget.requested_output_tokens = 0;
        assert!(budget.validate(&profile).is_ok());
        // 1681 bytes estimate 673 tokens, one past the 672 that fit beside the
        // reserved maximum output (200) and the uncertainty allowance (128).
        let accounting = RequestAccounting::from_wire_bytes(&budget, 1681, 0, 0).unwrap();
        assert_eq!(accounting.output_reserve, 200);
        assert!(!accounting.fits);
        budget.requested_output_tokens = 100;
        assert!(budget.validate(&profile).is_err());
        budget.requested_output_tokens = 0;
        profile.id = "deepseek".into();
        budget.profile_id = profile.id.clone();
        assert!(budget.validate(&profile).is_err());
        profile.id = "chatgpt".into();
        budget.profile_id = profile.id.clone();
        profile.endpoint = "https://other.invalid/v1/".into();
        budget.endpoint = profile.endpoint.clone();
        assert!(budget.validate(&profile).is_err());
    }

    #[test]
    fn exact_boundary_and_one_byte_overflow_keep_requested_output() {
        let (profile, budget) = fixture();
        budget.validate(&profile).unwrap();
        // 1930 wire bytes estimate exactly 772 tokens: 772 + 128 + 100 = 1000.
        let exact = RequestAccounting::from_wire_bytes(&budget, 1858, 60, 12).unwrap();
        assert_eq!(exact.accounted_input, 772);
        assert_eq!(exact.wire_bytes(), Some(1930));
        assert!(exact.fits);
        assert_eq!(exact.output_reserve, 100);
        let mut counted = exact.clone();
        counted.recount(450, "reported");
        assert_eq!(counted.window_percent(), 50);
        counted.separate_input_limit = Some(500);
        assert_eq!(counted.window_percent(), 90);
        assert!(
            !RequestAccounting::from_wire_bytes(&budget, 1859, 60, 12)
                .unwrap()
                .fits
        );
        assert!(RequestAccounting::from_wire_bytes(&budget, u64::MAX, 1, 0).is_err());
    }

    #[test]
    fn dense_and_non_ascii_content_never_count_below_their_measured_ratio() {
        // Measured on a real tokenizer: hex 1.14 bytes per token, base64 1.35,
        // emoji 2.0, CJK and prose well above 2.5.
        let hex = "0123456789abcdef".repeat(64);
        assert!(estimated_tokens_for_wire(hex.as_bytes()) as f64 >= hex.len() as f64 / 1.14);
        let base64 = "QmFzZTY0IGRhdGEgd2l0aCBkaWdpdHMgMTIzNDU2Nzg5MA==".repeat(32);
        assert!(estimated_tokens_for_wire(base64.as_bytes()) as f64 >= base64.len() as f64 / 1.35);
        let emoji = "\u{1F600}\u{1F389}\u{1F680}".repeat(100);
        assert!(estimated_tokens_for_wire(emoji.as_bytes()) as f64 >= emoji.len() as f64 / 2.0);
        // Ordinary prose, code and identifiers keep the 2.5 bytes per token rate.
        let prose = "The quick brown fox jumps over the lazy dog. ".repeat(50);
        assert_eq!(
            estimated_tokens_for_wire(prose.as_bytes()),
            estimated_tokens_for_wire_bytes(prose.len() as u64)
        );
        let identifier = "fn estimated_tokens_for_wire_body_without_digits_anywhere() {}";
        assert_eq!(
            estimated_tokens_for_wire(identifier.as_bytes()),
            estimated_tokens_for_wire_bytes(identifier.len() as u64)
        );
        assert_eq!(estimated_tokens_for_wire(b""), 0);
    }

    #[test]
    fn wire_body_accounting_rejects_components_that_do_not_match_the_body() {
        let (_, budget) = fixture();
        let body = br#"{"messages":[]}"#;
        assert!(RequestAccounting::from_wire_body(&budget, body, 10, 0, 0).is_err());
        let accounting =
            RequestAccounting::from_wire_body(&budget, body, body.len() as u64, 0, 0).unwrap();
        assert_eq!(accounting.wire_bytes(), Some(body.len() as u64));
        assert_eq!(accounting.accounted_input, estimated_tokens_for_wire(body));
    }

    #[test]
    fn native_token_estimates_are_taken_as_tokens() {
        let (_, budget) = fixture();
        let accounting = RequestAccounting::from_estimated_tokens(&budget, 300, 200).unwrap();
        assert_eq!(accounting.accounted_input, 500);
    }

    #[test]
    fn wire_bytes_estimate_two_and_a_half_bytes_per_token_rounded_up() {
        assert_eq!(estimated_tokens_for_wire_bytes(0), 0);
        assert_eq!(estimated_tokens_for_wire_bytes(1), 1);
        assert_eq!(estimated_tokens_for_wire_bytes(5), 2);
        assert_eq!(estimated_tokens_for_wire_bytes(6), 3);
        // The measured 25,627-byte request (about 7,000 real tokens) now fits a
        // 16K window instead of being refused before it is sent.
        assert_eq!(estimated_tokens_for_wire_bytes(25_627), 10_251);
        assert_eq!(
            estimated_tokens_for_wire_bytes(u64::MAX),
            u64::MAX.div_ceil(5)
        );
    }

    #[test]
    fn invalid_and_stale_declarations_fail_without_adjustment() {
        let (mut profile, mut budget) = fixture();
        profile.model = "other".into();
        assert!(budget.validate(&profile).is_err());
        profile.model = budget.model.clone();
        budget.requested_output_tokens = 201;
        assert!(budget.validate(&profile).is_err());
        assert_eq!(budget.requested_output_tokens, 201);
        budget.requested_output_tokens = 100;
        budget.input_limit_tokens = Some(0);
        assert!(budget.validate(&profile).is_err());
        budget.input_limit_tokens = None;
        budget.uncertainty_tokens = u64::MAX;
        assert!(budget.validate(&profile).is_err());
    }

    #[test]
    fn a_counted_body_uses_the_count_and_keeps_its_method_label() {
        let (_profile, budget) = fixture();
        let body = br#"{"model":"x"}"#;
        let none = PictureData::default();
        let accounting = RequestAccounting::from_counted_wire_text(
            &budget,
            body,
            9,
            none,
            [4, 0, 9],
            "exact_openai_o200k_base_wire_body_v1",
        )
        .expect("counted accounting");
        assert_eq!(accounting.accounted_input, 9);
        assert_eq!(accounting.method, "exact_openai_o200k_base_wire_body_v1");
        // The owner's uncertainty allowance still applies on top of the count.
        assert_eq!(accounting.uncertainty_allowance, budget.uncertainty_tokens);
        assert_eq!(accounting.wire_bytes(), Some(13));
        // Components that do not match the body are refused.
        assert!(
            RequestAccounting::from_counted_wire_text(&budget, body, 9, none, [4, 0, 10], "x")
                .is_err()
        );
    }

    #[test]
    fn a_picture_counts_by_its_size_and_not_by_its_file() {
        assert_eq!(picture_tokens(1, 1), 85);
        assert_eq!(picture_tokens(1000, 1000), 1_296);
        // A phone's whole screen, and the largest picture that can be attached.
        assert_eq!(picture_tokens(1220, 2712), 4_268);
        assert_eq!(picture_tokens(8192, 8192), 16_384);

        let (_profile, budget) = fixture();
        let text = br#"{"messages":[{"image":""}]}"#;
        let pictures = PictureData {
            bytes: 512_000,
            tokens: picture_tokens(280, 280),
        };
        let whole = text.len() as u64 + pictures.bytes;
        let accounting =
            RequestAccounting::from_wire_text(&budget, text, pictures, [whole, 0, 0]).unwrap();
        let plain =
            RequestAccounting::from_wire_body(&budget, text, text.len() as u64, 0, 0).unwrap();
        assert_eq!(accounting.accounted_input, plain.accounted_input + 100);
        // The bytes stay exact, because they are checked against the body.
        assert_eq!(accounting.wire_bytes(), Some(whole));
        assert_eq!(accounting.pictures(), pictures);
        assert_eq!(accounting.estimate_from_sizes(), Some(111));
        assert_eq!(plain.pictures(), PictureData::default());
        assert!(plain.message_components.is_empty());
        // Picture data that is not in the sizes is refused.
        assert!(RequestAccounting::from_wire_text(
            &budget,
            text,
            pictures,
            [text.len() as u64, 0, 0]
        )
        .is_err());
    }
}
