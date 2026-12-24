use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BundleConfig {
    pub model_type: Option<String>,
    pub version: Option<String>,
    pub arch: ArchConfig,
    #[serde(default)]
    pub vocos: Option<VocosSection>,
    #[serde(default)]
    pub quantization: Option<QuantConfig>,
    #[serde(default)]
    pub defaults: DefaultsConfig,
    #[serde(default = "default_tokenizer_file")]
    pub tokenizer_file: String,
    #[serde(default = "default_voices_dir")]
    pub voices_dir: String,
    #[serde(default = "default_assets_dir")]
    pub frontend_assets_dir: String,
}

fn default_tokenizer_file() -> String {
    "tokenizer-v5.json".to_string()
}
fn default_voices_dir() -> String {
    "voices".to_string()
}
fn default_assets_dir() -> String {
    "assets".to_string()
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ArchConfig {
    #[serde(default = "default_one")]
    pub frames_per_step: usize,
    pub d_model: usize,
    pub num_layers: usize,
    pub num_heads: usize,
    pub num_kv_heads: usize,
    pub dim_feedforward: usize,
    pub flow_dim: usize,
    pub flow_depth: usize,
    #[serde(default)]
    pub z_dim: Option<usize>,
    pub n_bins: usize,
    #[serde(default = "default_rope_frac")]
    pub rotary_dim_fraction: f32,
    #[serde(default)]
    pub four_norm: bool,
    #[serde(default)]
    pub prefix_lm: bool,
}

fn default_one() -> usize {
    1
}
fn default_rope_frac() -> f32 {
    1.0
}

impl ArchConfig {
    pub fn head_dim(&self) -> usize {
        self.d_model / self.num_heads
    }
    pub fn rope_dims(&self) -> usize {
        if (self.rotary_dim_fraction - 1.0).abs() < 1e-6 {
            self.head_dim()
        } else {
            ((self.head_dim() as f32) * self.rotary_dim_fraction).round() as usize
        }
    }
    pub fn cond_dim(&self) -> usize {
        self.z_dim.unwrap_or(self.d_model)
    }
    pub fn ldim(&self) -> usize {
        32 * self.frames_per_step
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VocosSection {
    pub arch: String,
    pub config: VocosConfig,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default = "default_group_size")]
    pub group_size: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VocosConfig {
    #[serde(default = "default_32")]
    pub in_dim: usize,
    pub dim: usize,
    pub num_layers: usize,
    #[serde(default = "default_3")]
    pub mult: usize,
    #[serde(default = "default_3")]
    pub pre_kernel_size: usize,
    #[serde(default = "default_7")]
    pub kernel_size: usize,
    #[serde(default = "default_8")]
    pub upsample_factor: usize,
    #[serde(default = "default_960")]
    pub n_fft: usize,
    #[serde(default = "default_240")]
    pub hop_length: usize,
    #[serde(default = "default_log_mag_min")]
    pub log_mag_min: f32,
    #[serde(default = "default_log_mag_max")]
    pub log_mag_max: f32,
    #[serde(default = "default_sr")]
    pub sample_rate: usize,
    #[serde(default)]
    pub pre_right_pad: usize,
    #[serde(default)]
    pub block_right_pads: Vec<usize>,
    #[serde(default)]
    pub istft_lookahead_hops: usize,
    #[serde(default)]
    pub lookahead_frames: usize,
}

fn default_32() -> usize {
    32
}
fn default_3() -> usize {
    3
}
fn default_7() -> usize {
    7
}
fn default_8() -> usize {
    8
}
fn default_960() -> usize {
    960
}
fn default_240() -> usize {
    240
}
fn default_sr() -> usize {
    24000
}
fn default_log_mag_min() -> f32 {
    -12.0
}
fn default_log_mag_max() -> f32 {
    6.0
}
fn default_group_size() -> usize {
    64
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct QuantConfig {
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default = "default_4")]
    pub bits: usize,
    #[serde(default = "default_group_size")]
    pub group_size: usize,
}
fn default_4() -> usize {
    4
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DefaultsConfig {
    #[serde(default = "default_cfg")]
    pub cfg_coef: f32,
    #[serde(default = "default_temp")]
    pub temp: f32,
    #[serde(default = "default_eos_thr")]
    pub eos_threshold: f32,
    #[serde(default = "default_2")]
    pub steps_after_eos: usize,
    #[serde(default = "default_6")]
    pub min_steps_before_eos: usize,
    #[serde(default = "default_one")]
    pub lsd_decode_steps: usize,
    #[serde(default = "default_4")]
    pub mimi_chunk_frames: usize,
    #[serde(default = "default_sr")]
    pub sample_rate: usize,
}

fn default_cfg() -> f32 {
    1.0
}
fn default_temp() -> f32 {
    0.3
}
fn default_eos_thr() -> f32 {
    -4.0
}
fn default_2() -> usize {
    2
}
fn default_6() -> usize {
    6
}

impl Default for DefaultsConfig {
    fn default() -> Self {
        Self {
            cfg_coef: 1.0,
            temp: 0.3,
            eos_threshold: -4.0,
            steps_after_eos: 2,
            min_steps_before_eos: 6,
            lsd_decode_steps: 1,
            mimi_chunk_frames: 4,
            sample_rate: 24000,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VoicesRegistry {
    #[serde(default)]
    pub default_by_lang: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub default_by_variety: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub voices: Vec<VoiceEntry>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VoiceEntry {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub variety: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
}
