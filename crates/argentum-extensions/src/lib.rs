// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Optional, explicitly reviewed extension components. Construction is inert.
//! Installation is not execution approval. External code is never host policy.
pub mod configuration;
pub mod connection;
#[cfg(all(windows, feature = "desktop-control"))]
pub mod desktop;
#[cfg(all(windows, feature = "desktop-control"))]
pub mod desktop_ask;
#[cfg(all(windows, feature = "desktop-control"))]
mod desktop_drawn;
#[cfg(all(windows, feature = "desktop-control"))]
pub mod desktop_run;
#[cfg(all(windows, feature = "desktop-control"))]
pub mod desktop_sign;
pub mod http;
pub mod lifecycle;
pub mod package;
#[cfg(feature = "desktop-control")]
pub mod phone;
#[cfg(feature = "desktop-control")]
mod screen_view;
#[cfg(feature = "desktop-control")]
pub mod sign;
pub mod wire;

/// The first-party desktop path exists only when the optional Windows feature
/// compiled the real implementation. Callers must not infer authority from the
/// feature flag alone.
pub const fn desktop_control_available() -> bool {
    cfg!(all(windows, feature = "desktop-control"))
}

pub const SDK_VERSION: &str = "rmcp/3.9.0";
pub const MODERN_PROTOCOL: &str = "2026-07-28";
pub const LEGACY_PROTOCOL: &str = "2025-11-25";
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;
pub const MAX_RESULT_BYTES: usize = 64 * 1024;
pub const MAX_CATALOG_ENTRIES: usize = 128;
pub fn open_image_lease(
    path: &std::path::Path,
) -> Result<argentum_execution::VerifiedFileLease, std::io::Error> {
    argentum_execution::VerifiedFileLease::open(path, 128 * 1024)
}

pub fn default_process_limits(
) -> Result<argentum_execution::ManagedProcessLimits, argentum_execution::ProcessError> {
    // Chromium is an explicitly reviewed multi-process optional component.
    argentum_execution::ManagedProcessLimits::new(
        16,
        95,
        1024 * 1024,
        2 * 1024 * 1024 * 1024,
        4 * 1024 * 1024 * 1024,
    )
}
