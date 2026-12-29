// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The desktop behind the window. Windows blurs it, so nothing of it is read here.

use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{Window, WindowBackgroundAppearance};

use crate::theme::Theme;

/// Pictures and tests have no desktop behind them.
static THERE: AtomicBool = AtomicBool::new(false);

/// From now on windows are on a desktop.
pub fn is_there() {
    THERE.store(cfg!(windows), Ordering::Relaxed);
}

pub fn shows() -> bool {
    THERE.load(Ordering::Relaxed)
}

/// Makes the window let the desktop through, or not.
pub fn draw(window: &Window, look: &Theme) {
    if !shows() {
        return;
    }
    let through = look.shows_desktop();
    window.set_background_appearance(match through {
        false => WindowBackgroundAppearance::Opaque,
        true if system::has_mica() => WindowBackgroundAppearance::MicaAltBackdrop,
        true => WindowBackgroundAppearance::Blurred,
    });
    system::tint(window, look.light, through);
}

#[cfg(windows)]
mod system {
    use std::{ffi::c_void, sync::OnceLock};

    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const DARK: u32 = 20;
    const BACKDROP: u32 = 38;
    const NO_BACKDROP: u32 = 1;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            window: *mut c_void,
            attribute: u32,
            value: *const u32,
            size: u32,
        ) -> i32;
    }

    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }

    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }

    /// Windows 11 from its second year on.
    pub fn has_mica() -> bool {
        static BUILD: OnceLock<u32> = OnceLock::new();
        let build = BUILD.get_or_init(|| {
            let mut version = Version {
                size: size_of::<Version>() as u32,
                major: 0,
                minor: 0,
                build: 0,
                platform: 0,
                service_pack: [0; 128],
            };
            // SAFETY: the structure has the size it says, and only the call writes to it.
            unsafe { RtlGetVersion(&mut version) };
            version.build
        });
        *build >= 22_621
    }

    /// Windows mixes the desktop with dark or light, which has to be that of the theme
    /// and not that of the system.
    pub fn tint(window: &Window, light: bool, through: bool) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let set = |attribute: u32, value: u32| {
            // SAFETY: the window lives as long as `handle`, and the value is read before
            // the call returns. Versions that do not know an attribute only say so.
            unsafe {
                DwmSetWindowAttribute(
                    handle.hwnd.get() as *mut c_void,
                    attribute,
                    &value,
                    size_of::<u32>() as u32,
                )
            };
        };
        set(DARK, u32::from(!light));
        if !through {
            set(BACKDROP, NO_BACKDROP);
        }
    }
}

#[cfg(not(windows))]
mod system {
    pub fn has_mica() -> bool {
        false
    }

    pub fn tint(_window: &gpui::Window, _light: bool, _through: bool) {}
}
