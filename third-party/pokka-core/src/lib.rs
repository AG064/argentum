pub mod chunking;
pub mod config;
pub mod flow;
pub mod frontend;
pub mod language;
pub mod model;
pub mod normalizer;
pub mod ops;
mod pool;
pub mod pos_tagger;
mod readings;
pub mod safetensors;
mod sampling;
pub mod transformer;
pub mod vocos;
#[cfg(feature = "wgpu-gpu")]
pub mod wgpu_backend;

pub use config::BundleConfig;
pub use frontend::{apply_edge_fade, trim_chunk_silence, PokkaFrontend, StreamSilenceTrimmer};
pub use model::{GenParams, GenStats, PokkaModel};
#[cfg(feature = "wgpu-gpu")]
pub use wgpu_backend::WgpuEngine;

// Argentum change: the CUDA and Metal backends and the Mimi voice encoder are left out.
