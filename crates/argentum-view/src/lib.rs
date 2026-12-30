// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What Argentum shows, without any interface toolkit in it. The desktop window,
//! Android and the CLI draw from the same types, so they cannot drift apart.

#[macro_use]
pub mod say;

pub mod access;
pub mod approvals;
pub mod code;
pub mod compose;
pub mod desk;
pub mod find;
pub mod first;
pub mod follow;
pub mod forms;
pub mod goal;
pub mod hooks;
pub mod jobs;
pub mod known;
pub mod markdown;
pub mod market;
pub mod palette;
pub mod panel;
pub mod question;
pub mod settings;
pub mod takes;
pub mod turn;
pub mod voice;
pub mod words;

pub use argentum_domain as domain;
