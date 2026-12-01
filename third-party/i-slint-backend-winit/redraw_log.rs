// Copyright (C) 2026 AG064
// SPDX-License-Identifier: GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0

//! Added by Argentum for issue #42 (Windows UI goes transparent). Opt-in local log.
//!
//! Off by default. When the environment variable `SLINT_SW_REDRAW_LOG` names a file,
//! every redraw request and every software-rendered frame is appended to that file.
//! Nothing is sent anywhere, and nothing is written when the variable is not set.

use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

static REDRAW_REQUESTS: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
static PRESENTED_FRAMES: AtomicU64 = AtomicU64::new(0);
static FORCED_FULL_REPAINTS: AtomicU64 = AtomicU64::new(0);

fn sink() -> Option<&'static Mutex<std::fs::File>> {
    static SINK: OnceLock<Option<Mutex<std::fs::File>>> = OnceLock::new();
    SINK.get_or_init(|| {
        let path = std::env::var_os("SLINT_SW_REDRAW_LOG")?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .ok()
            .map(Mutex::new)
    })
    .as_ref()
}

fn write_line(line: std::fmt::Arguments<'_>) {
    if let Some(sink) = sink() {
        if let Ok(mut file) = sink.lock() {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// A `RedrawRequested` event reached the window adapter.
pub fn redraw_requested() {
    if sink().is_none() {
        return;
    }
    let total = REDRAW_REQUESTS.fetch_add(1, Ordering::Relaxed) + 1;
    write_line(format_args!("redraw_requested total={total}"));
}

/// One software frame was rendered.
///
/// `forced_full` is true when the frame was repainted in full because nothing was dirty.
/// `presented` is true when pixels were sent to the window.
pub fn frame(dirty_rects: usize, forced_full: bool, presented: bool) {
    if sink().is_none() {
        return;
    }
    let total = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
    if presented {
        PRESENTED_FRAMES.fetch_add(1, Ordering::Relaxed);
    }
    if forced_full {
        FORCED_FULL_REPAINTS.fetch_add(1, Ordering::Relaxed);
    }
    write_line(format_args!(
        "frame total={total} dirty_rects={dirty_rects} forced_full={forced_full} \
         presented={presented} presented_total={} forced_full_total={}",
        PRESENTED_FRAMES.load(Ordering::Relaxed),
        FORCED_FULL_REPAINTS.load(Ordering::Relaxed),
    ));
}
