// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What stands between the phone's core and the app in Kotlin.
//!
//! The app starts the core once for its process and draws what it is told. Work goes on
//! while no screen is there.

// The texts: `tr!`.
#[macro_use]
extern crate argentum_view;

pub mod folders;

#[cfg(target_os = "android")]
mod bridge;
#[cfg(target_os = "android")]
mod core;
#[cfg(all(target_os = "android", not(feature = "sample")))]
mod host;
#[cfg(target_os = "android")]
mod log;
#[cfg(all(target_os = "android", feature = "sample"))]
mod sample;

#[cfg(all(target_os = "android", feature = "android-inference-test-hook"))]
mod inference_test_hook;
