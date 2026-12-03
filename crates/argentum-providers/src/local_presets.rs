// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Hardware presets and sampler defaults for the local llama.cpp runtime.
//!
//! A preset chooses the context size, the KV cache type and flash attention
//! that suit a class of computer. Sampler defaults come from the model card of
//! the model family. The owner can override any value in the persisted local
//! model settings. Everything here is computed on this machine, and nothing is
//! sent anywhere.

use std::collections::BTreeMap;

use crate::local_fit::MemoryFacts;

const GIB: u64 = 1024 * 1024 * 1024;

/// A class of computer that the local runtime is tuned for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalPreset {
    CpuOnly,
    Gpu8Gb,
    Gpu12To16Gb,
    Gpu24GbOrMore,
    AppleSilicon,
}

/// The data type of the K or V cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KvCacheType {
    F16,
    Q8,
}

impl KvCacheType {
    /// The value llama-server takes for `--cache-type-k` and `--cache-type-v`.
    pub const fn as_arg(self) -> &'static str {
        match self {
            Self::F16 => "f16",
            Self::Q8 => "q8_0",
        }
    }
}

/// The `--flash-attn` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlashAttention {
    On,
    /// llama.cpp's own default: it decides for each backend.
    Auto,
    Off,
}

impl FlashAttention {
    pub const fn as_arg(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Auto => "auto",
            Self::Off => "off",
        }
    }
}

/// One row of the preset table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PresetSpec {
    pub preset: LocalPreset,
    pub id: &'static str,
    pub label: &'static str,
    pub context_tokens: u32,
    pub kv_cache: KvCacheType,
    pub flash_attention: FlashAttention,
}

/// Every preset, in the order of [`LocalPreset`] variants. A test checks that
/// the order holds, because [`LocalPreset::spec`] indexes this table.
pub const LOCAL_PRESETS: [PresetSpec; 5] = [
    PresetSpec {
        preset: LocalPreset::CpuOnly,
        id: "cpu-only",
        label: "CPU only",
        context_tokens: 8_192,
        kv_cache: KvCacheType::F16,
        flash_attention: FlashAttention::Auto,
    },
    PresetSpec {
        preset: LocalPreset::Gpu8Gb,
        id: "gpu-8gb",
        label: "GPU with 8 GB",
        context_tokens: 16_384,
        kv_cache: KvCacheType::Q8,
        flash_attention: FlashAttention::On,
    },
    PresetSpec {
        preset: LocalPreset::Gpu12To16Gb,
        id: "gpu-12-16gb",
        label: "GPU with 12 to 16 GB",
        context_tokens: 32_768,
        kv_cache: KvCacheType::Q8,
        flash_attention: FlashAttention::On,
    },
    PresetSpec {
        preset: LocalPreset::Gpu24GbOrMore,
        id: "gpu-24gb-plus",
        label: "GPU with 24 GB or more",
        context_tokens: 65_536,
        kv_cache: KvCacheType::Q8,
        flash_attention: FlashAttention::On,
    },
    PresetSpec {
        preset: LocalPreset::AppleSilicon,
        id: "apple-silicon",
        label: "Apple silicon",
        context_tokens: 32_768,
        kv_cache: KvCacheType::Q8,
        flash_attention: FlashAttention::On,
    },
];

impl LocalPreset {
    pub fn spec(self) -> &'static PresetSpec {
        &LOCAL_PRESETS[self as usize]
    }

    pub fn id(self) -> &'static str {
        self.spec().id
    }

    pub fn from_id(id: &str) -> Option<Self> {
        LOCAL_PRESETS
            .iter()
            .find(|spec| spec.id == id)
            .map(|spec| spec.preset)
    }
}

/// The preset this computer suits, judged from the memory the model browser
/// reads. Apple silicon is recognized by its build target. A GPU with at least
/// 20 GB of dedicated memory gets the largest tier. Smaller GPUs get the tier
/// below their memory. Without a usable GPU the preset is CPU only.
pub fn default_preset_for_memory(memory: &MemoryFacts) -> LocalPreset {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        return LocalPreset::AppleSilicon;
    }
    match memory.gpu_memory_bytes {
        Some(bytes) if bytes >= 20 * GIB => LocalPreset::Gpu24GbOrMore,
        Some(bytes) if bytes >= 10 * GIB => LocalPreset::Gpu12To16Gb,
        Some(bytes) if bytes >= 4 * GIB => LocalPreset::Gpu8Gb,
        _ => LocalPreset::CpuOnly,
    }
}

/// The preset for this computer, read from the hardware the model browser reads.
pub fn hardware_default_preset() -> LocalPreset {
    let hardware = argentum_platform::detect_hardware();
    default_preset_for_memory(&MemoryFacts {
        system_memory_bytes: hardware.system_memory_bytes,
        gpu_memory_bytes: hardware.main_gpu().map(|gpu| gpu.dedicated_memory_bytes),
    })
}

/// Sampler values that a model family's card recommends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SamplerValues {
    pub temperature: f32,
    pub top_p: f32,
    pub top_k: u32,
    pub repeat_penalty: f32,
}

/// The model family whose sampler defaults apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplerFamily {
    Qwen3Coder,
    Neutral,
}

/// Qwen3-Coder model card: temperature 0.7, top_p 0.8, top_k 20, repetition
/// penalty 1.05.
pub const QWEN3_CODER_SAMPLER: SamplerValues = SamplerValues {
    temperature: 0.7,
    top_p: 0.8,
    top_k: 20,
    repeat_penalty: 1.05,
};

/// For every other model: llama.cpp's own defaults, with no repetition penalty.
pub const NEUTRAL_SAMPLER: SamplerValues = SamplerValues {
    temperature: 0.8,
    top_p: 0.95,
    top_k: 40,
    repeat_penalty: 1.0,
};

/// Match a model name to its family. Case, spaces and underscores are ignored.
pub fn sampler_family_for_model(model: &str) -> SamplerFamily {
    let name = model.to_ascii_lowercase().replace(['_', ' '], "-");
    if name.contains("qwen3-coder") || name.contains("qwen3coder") {
        SamplerFamily::Qwen3Coder
    } else {
        SamplerFamily::Neutral
    }
}

pub fn sampler_defaults_for_model(model: &str) -> (SamplerFamily, SamplerValues) {
    match sampler_family_for_model(model) {
        SamplerFamily::Qwen3Coder => (SamplerFamily::Qwen3Coder, QWEN3_CODER_SAMPLER),
        SamplerFamily::Neutral => (SamplerFamily::Neutral, NEUTRAL_SAMPLER),
    }
}

/// The keys of the persisted local model settings.
pub const LOCAL_MODEL_SETTING_KEYS: [&str; 7] = [
    "preset",
    "kv-cache",
    "flash-attention",
    "temperature",
    "top-p",
    "top-k",
    "repeat-penalty",
];

/// Owner choices for the local runtime. Each `None` means "use the preset or
/// the model family default".
#[derive(Debug, Clone, PartialEq)]
pub struct LocalModelSettings {
    /// The preset for this computer, used when the owner has not chosen one.
    pub hardware_preset: LocalPreset,
    pub preset: Option<LocalPreset>,
    pub kv_cache: Option<KvCacheType>,
    pub flash_attention: Option<FlashAttention>,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub top_k: Option<u32>,
    pub repeat_penalty: Option<f32>,
}

impl Default for LocalModelSettings {
    fn default() -> Self {
        Self {
            hardware_preset: LocalPreset::CpuOnly,
            preset: None,
            kv_cache: None,
            flash_attention: None,
            temperature: None,
            top_p: None,
            top_k: None,
            repeat_penalty: None,
        }
    }
}

impl LocalModelSettings {
    /// Build the settings from stored pairs. Each pair is checked as
    /// [`Self::apply`] checks it, and the result is checked as a whole.
    pub fn from_pairs(
        hardware_preset: LocalPreset,
        pairs: &BTreeMap<String, String>,
    ) -> Result<Self, &'static str> {
        let mut settings = Self {
            hardware_preset,
            ..Self::default()
        };
        for (key, value) in pairs {
            settings.apply(key, value)?;
        }
        settings.validate()?;
        Ok(settings)
    }

    /// Set one value. An empty value clears it, so the preset or family
    /// default applies again.
    pub fn apply(&mut self, key: &str, value: &str) -> Result<(), &'static str> {
        let value = value.trim();
        let clear = value.is_empty();
        match key {
            "preset" => {
                self.preset = if clear {
                    None
                } else {
                    Some(LocalPreset::from_id(value).ok_or("unknown local preset")?)
                };
            }
            "kv-cache" => {
                self.kv_cache = match value {
                    "" => None,
                    "f16" => Some(KvCacheType::F16),
                    "q8_0" => Some(KvCacheType::Q8),
                    _ => return Err("kv-cache is f16 or q8_0"),
                };
            }
            "flash-attention" => {
                self.flash_attention = match value {
                    "" => None,
                    "on" => Some(FlashAttention::On),
                    "auto" => Some(FlashAttention::Auto),
                    "off" => Some(FlashAttention::Off),
                    _ => return Err("flash-attention is on, off or auto"),
                };
            }
            "temperature" => {
                self.temperature = parse_float(value, clear, 0.0..=2.0, "temperature is 0 to 2")?;
            }
            "top-p" => {
                self.top_p =
                    parse_float(value, clear, 0.01..=1.0, "top-p is above 0 and at most 1")?;
            }
            "top-k" => {
                self.top_k = if clear {
                    None
                } else {
                    let parsed = value
                        .parse::<u32>()
                        .map_err(|_| "top-k is a whole number from 0 to 1000")?;
                    if parsed > 1000 {
                        return Err("top-k is a whole number from 0 to 1000");
                    }
                    Some(parsed)
                };
            }
            "repeat-penalty" => {
                self.repeat_penalty =
                    parse_float(value, clear, 1.0..=2.0, "repeat-penalty is 1 to 2")?;
            }
            _ => return Err("unknown local model setting"),
        }
        Ok(())
    }

    /// Check the combination of values. A q8_0 cache needs flash attention.
    pub fn validate(&self) -> Result<(), &'static str> {
        let preset = self.effective_preset();
        if self.effective_kv_cache(preset) == KvCacheType::Q8
            && self.effective_flash_attention(preset) == FlashAttention::Off
        {
            return Err("a q8_0 KV cache needs flash-attention on or auto");
        }
        Ok(())
    }

    pub fn effective_preset(&self) -> LocalPreset {
        self.preset.unwrap_or(self.hardware_preset)
    }

    fn effective_kv_cache(&self, preset: LocalPreset) -> KvCacheType {
        self.kv_cache.unwrap_or(preset.spec().kv_cache)
    }

    fn effective_flash_attention(&self, preset: LocalPreset) -> FlashAttention {
        self.flash_attention
            .unwrap_or(preset.spec().flash_attention)
    }
}

fn parse_float(
    value: &str,
    clear: bool,
    range: std::ops::RangeInclusive<f32>,
    message: &'static str,
) -> Result<Option<f32>, &'static str> {
    if clear {
        return Ok(None);
    }
    let parsed = value.parse::<f32>().map_err(|_| message)?;
    if range.contains(&parsed) {
        Ok(Some(parsed))
    } else {
        Err(message)
    }
}

/// Everything the launcher passes to llama-server for one model and context.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalRuntimeTuning {
    pub preset: LocalPreset,
    pub context_tokens: u32,
    pub kv_cache: KvCacheType,
    pub flash_attention: FlashAttention,
    pub sampler_family: SamplerFamily,
    pub sampler: SamplerValues,
}

impl LocalRuntimeTuning {
    /// Combine the preset, the owner's overrides and the sampler defaults for
    /// `model`. The context size is the budget the owner configured.
    pub fn resolve(model: &str, settings: &LocalModelSettings, context_tokens: u32) -> Self {
        let preset = settings.effective_preset();
        let (sampler_family, mut sampler) = sampler_defaults_for_model(model);
        if let Some(value) = settings.temperature {
            sampler.temperature = value;
        }
        if let Some(value) = settings.top_p {
            sampler.top_p = value;
        }
        if let Some(value) = settings.top_k {
            sampler.top_k = value;
        }
        if let Some(value) = settings.repeat_penalty {
            sampler.repeat_penalty = value;
        }
        Self {
            preset,
            context_tokens,
            kv_cache: settings.effective_kv_cache(preset),
            flash_attention: settings.effective_flash_attention(preset),
            sampler_family,
            sampler,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB_BYTES: u64 = 1024 * 1024 * 1024;

    #[test]
    fn preset_table_is_in_variant_order_and_ids_round_trip() {
        for (index, spec) in LOCAL_PRESETS.iter().enumerate() {
            assert_eq!(spec.preset as usize, index);
            assert_eq!(LocalPreset::from_id(spec.id), Some(spec.preset));
            assert!(crate::SIDECAR_CONTEXT_VARIANTS.contains(&spec.context_tokens));
        }
        assert_eq!(LocalPreset::from_id("gpu-9gb"), None);
    }

    #[test]
    fn hardware_picks_the_tier_from_gpu_memory() {
        let facts = |gpu: Option<u64>| MemoryFacts {
            system_memory_bytes: 32 * GIB_BYTES,
            gpu_memory_bytes: gpu,
        };
        if !cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            assert_eq!(
                default_preset_for_memory(&facts(None)),
                LocalPreset::CpuOnly
            );
            assert_eq!(
                default_preset_for_memory(&facts(Some(GIB_BYTES))),
                LocalPreset::CpuOnly
            );
            assert_eq!(
                default_preset_for_memory(&facts(Some(8 * GIB_BYTES))),
                LocalPreset::Gpu8Gb
            );
            assert_eq!(
                default_preset_for_memory(&facts(Some(16 * GIB_BYTES))),
                LocalPreset::Gpu12To16Gb
            );
            assert_eq!(
                default_preset_for_memory(&facts(Some(24 * GIB_BYTES))),
                LocalPreset::Gpu24GbOrMore
            );
        }
    }

    #[test]
    fn qwen3_coder_gets_its_card_sampler_and_others_get_the_neutral_one() {
        for name in [
            "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf",
            "qwen3_coder_next.gguf",
            "QWEN3 CODER.gguf",
        ] {
            assert_eq!(sampler_family_for_model(name), SamplerFamily::Qwen3Coder);
            assert_eq!(
                sampler_defaults_for_model(name).1,
                SamplerValues {
                    temperature: 0.7,
                    top_p: 0.8,
                    top_k: 20,
                    repeat_penalty: 1.05,
                }
            );
        }
        for name in ["Qwen3.5-4B-Q4_K_M.gguf", "inkling-2-mini.gguf", ""] {
            assert_eq!(sampler_family_for_model(name), SamplerFamily::Neutral);
            assert_eq!(sampler_defaults_for_model(name).1, NEUTRAL_SAMPLER);
        }
    }

    #[test]
    fn owner_overrides_win_over_the_family_sampler_one_value_at_a_time() {
        let mut settings = LocalModelSettings::default();
        settings.apply("temperature", "0.3").unwrap();
        settings.apply("repeat-penalty", "1.2").unwrap();
        let tuning = LocalRuntimeTuning::resolve("qwen3-coder.gguf", &settings, 8_192);
        assert_eq!(tuning.sampler.temperature, 0.3);
        assert_eq!(tuning.sampler.top_p, 0.8);
        assert_eq!(tuning.sampler.top_k, 20);
        assert_eq!(tuning.sampler.repeat_penalty, 1.2);
        settings.apply("temperature", "").unwrap();
        let tuning = LocalRuntimeTuning::resolve("qwen3-coder.gguf", &settings, 8_192);
        assert_eq!(tuning.sampler.temperature, 0.7);
    }

    #[test]
    fn sampler_settings_are_range_checked() {
        let mut settings = LocalModelSettings::default();
        assert!(settings.apply("temperature", "2.5").is_err());
        assert!(settings.apply("temperature", "NaN").is_err());
        assert!(settings.apply("top-p", "0").is_err());
        assert!(settings.apply("top-k", "1001").is_err());
        assert!(settings.apply("top-k", "-1").is_err());
        assert!(settings.apply("repeat-penalty", "0.9").is_err());
        assert!(settings.apply("unknown", "1").is_err());
        assert!(settings.apply("top-k", "0").is_ok());
    }

    #[test]
    fn q8_cache_is_refused_with_flash_attention_off() {
        let mut settings = LocalModelSettings::default();
        settings.apply("preset", "gpu-8gb").unwrap();
        settings.apply("flash-attention", "off").unwrap();
        assert!(settings.validate().is_err());
        settings.apply("kv-cache", "f16").unwrap();
        assert!(settings.validate().is_ok());
    }

    #[test]
    fn pairs_load_the_same_settings_as_applying_them() {
        let pairs = BTreeMap::from([
            ("preset".to_owned(), "gpu-12-16gb".to_owned()),
            ("kv-cache".to_owned(), "f16".to_owned()),
        ]);
        let settings = LocalModelSettings::from_pairs(LocalPreset::CpuOnly, &pairs).unwrap();
        assert_eq!(settings.effective_preset(), LocalPreset::Gpu12To16Gb);
        let tuning = LocalRuntimeTuning::resolve("model.gguf", &settings, 32_768);
        assert_eq!(tuning.kv_cache, KvCacheType::F16);
        assert_eq!(tuning.flash_attention, FlashAttention::On);
        let bad = BTreeMap::from([("kv-cache".to_owned(), "q4_0".to_owned())]);
        assert!(LocalModelSettings::from_pairs(LocalPreset::CpuOnly, &bad).is_err());
    }
}
