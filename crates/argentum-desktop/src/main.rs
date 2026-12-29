// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Argentum desktop window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// The texts of the window: `tr!` and `count!`.
#[macro_use]
extern crate argentum_view;

mod behind;
mod chat;
mod field;
mod files;
mod frame;
mod icons;
mod kit;
mod language;
mod market;
#[cfg(feature = "pictures")]
mod pictures;
mod settings;
mod shell;
#[cfg(all(test, feature = "pictures"))]
mod tests;
mod theme;
mod words;

use argentum_host::Host;
use argentum_view::domain::UiPreferences;
use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowDecorations, WindowOptions, px,
    size,
};

pub fn prepare(cx: &mut App, preferences: &UiPreferences) {
    language::choose(preferences.language);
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
        // The same bar at the top everywhere, with our own buttons in it.
        window_decorations: Some(WindowDecorations::Client),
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
        let (host, news) = Host::start(argentum_host::Source::Own);
        let source = shell::Source::Host(host.orders(), news);
        (Some(host), source)
    };
    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            behind::is_there();
            prepare(cx, &UiPreferences::default());
            let options = options(cx);
            let opened = cx.open_window(options, |window, cx| {
                cx.new(|cx| shell::Shell::new(source, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("The window cannot open: {error:#}");
                    say_without_a_window(
                        tr!("Argentum cannot open its window. Update the driver of your graphics card and restart the computer."),
                    );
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
    if host.is_some_and(Host::close) {
        start_newer();
    }
}

/// Says why there is no window, in a box of the system.
#[cfg(windows)]
fn say_without_a_window(text: &str) {
    const MB_ICONERROR: u32 = 0x10;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(
            window: *mut core::ffi::c_void,
            text: *const u16,
            title: *const u16,
            kind: u32,
        ) -> i32;
    }

    let wide = |text: &str| text.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide("Argentum"));
    // SAFETY: both texts end with a zero and live until the box is closed.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_ICONERROR,
        );
    }
}

/// A program on other systems is started from a terminal or leaves its words in a log.
#[cfg(not(windows))]
fn say_without_a_window(_text: &str) {}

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
