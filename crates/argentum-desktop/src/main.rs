// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Argentum desktop window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod chat;
mod field;
mod files;
mod host;
mod icons;
mod kit;
mod market;
#[cfg(feature = "pictures")]
mod pictures;
mod sample;
mod settings;
mod shell;
#[cfg(all(test, feature = "pictures"))]
mod tests;
mod theme;
mod words;

use argentum_view::domain::UiPreferences;
use gpui::{App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};

pub fn prepare(cx: &mut App, preferences: &UiPreferences) {
    cx.set_global(theme::Theme::new(preferences));
    // The last one wins, so the keys of a part come after those of the window.
    shell::bind(cx);
    field::bind(cx);
    chat::bind(cx);
    settings::bind(cx);
    market::bind(cx);
}

pub fn options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(1280.), px(840.)),
            cx,
        ))),
        window_min_size: Some(size(px(420.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Argentum".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        app_id: Some("eu.ag064.argentum".into()),
        ..WindowOptions::default()
    }
}

fn main() {
    #[cfg(feature = "pictures")]
    if pictures::asked() {
        return;
    }
    if let Ok(program) = std::env::current_exe() {
        argentum_update::clean_after_update(&program);
    }
    // Samples need no data, no provider and no network.
    let sample = std::env::args().any(|arg| arg == "--sample");
    let (host, source) = if sample {
        (None, shell::Source::Sample)
    } else {
        let (host, news) = host::Host::start(host::Source::Own);
        let source = shell::Source::Host(host.orders(), news);
        (Some(host), source)
    };
    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            prepare(cx, &UiPreferences::default());
            let options = options(cx);
            let opened = cx.open_window(options, |window, cx| {
                cx.new(|cx| shell::Shell::new(source, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("The window cannot open: {error:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            cx.activate(true);
        });
    // The window is gone. Runs end and are written down before the program does.
    if host.is_some_and(host::Host::close) {
        start_newer();
    }
}

/// Starts the version that was just put in place. If it cannot start, this one comes back.
fn start_newer() {
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let start = || std::process::Command::new(&program).spawn();
    if start().is_err() && argentum_update::restore_previous(&program).is_ok() {
        let _ = start();
    }
}
