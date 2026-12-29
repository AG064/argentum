// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Icons and pictures built into the program.

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, IntoElement, Pixels, Result, SharedString, Styled, Svg, px, svg};

pub struct Assets;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn icon_bytes(name: &str) -> Option<&'static [u8]> {
            match name {
                $($name => Some(include_bytes!(concat!("../assets/icons/", $name, ".svg"))),)*
                _ => None,
            }
        }

        const NAMES: &[&str] = &[$($name),*];
    };
}

icons![
    "align-left",
    "archive",
    "arrow-down",
    "arrow-left",
    "arrow-right-left",
    "arrow-up",
    "audio-lines",
    "book-open",
    "boxes",
    "check",
    "chevron-down",
    "chevron-left",
    "chevron-right",
    "clock",
    "copy",
    "cpu",
    "database",
    "dot",
    "download",
    "effort",
    "ellipsis",
    "external-link",
    "eye",
    "eye-off",
    "file",
    "file-diff",
    "folder",
    "gauge",
    "git-branch",
    "git-fork",
    "globe",
    "graduation-cap",
    "image",
    "key",
    "layout-dashboard",
    "list-checks",
    "maximize",
    "message-circle",
    "message-circle-question",
    "mic",
    "minus",
    "monitor",
    "moon",
    "mouse-pointer",
    "node",
    "palette",
    "panel-left",
    "panel-right",
    "paperclip",
    "pause",
    "pencil",
    "phone",
    "pin",
    "play",
    "plug",
    "plus",
    "refresh",
    "restore",
    "search",
    "send",
    "server",
    "settings",
    "shield-check",
    "sliders-horizontal",
    "square",
    "square-pen",
    "sun",
    "target",
    "terminal",
    "text-quote",
    "trash",
    "triangle-alert",
    "undo",
    "volume",
    "webhook",
    "workflow",
    "x",
];

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == "logo.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!("../assets/logo.png"))));
        }
        Ok(path
            .strip_prefix("icons/")
            .and_then(icon_bytes)
            .map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// The icon of a name that comes from a list.
pub fn known(name: &str) -> Option<&'static str> {
    NAMES.iter().find(|known| **known == name).copied()
}

/// The mark of a company or a model family, if it is built in.
pub fn brand(mark: &str) -> Option<&'static str> {
    NAMES
        .iter()
        .find(|name| name.strip_prefix("brand-") == Some(mark))
        .copied()
}

/// An icon at the size used beside text.
pub fn icon(name: &'static str, color: Hsla) -> Svg {
    icon_at(name, px(16.), color)
}

/// Letters sit a little below the middle of their line, so an icon beside them does
/// too.
pub fn icon_at(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    icon_alone(name, size, color).relative().top(px(1.))
}

/// An icon with nothing beside it, exactly in the middle.
pub fn icon_alone(name: &'static str, size: Pixels, color: Hsla) -> Svg {
    svg()
        .path(SharedString::from(format!("icons/{name}")))
        .flex_none()
        .size(size)
        .text_color(color)
}

pub fn logo(size: Pixels) -> impl IntoElement {
    gpui::img("logo.png").flex_none().size(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_picture() {
        for name in NAMES {
            let bytes = icon_bytes(name).expect(name);
            let text = std::str::from_utf8(bytes).expect(name);
            assert!(
                text.contains("<svg") && text.contains("currentColor"),
                "{name}"
            );
        }
    }
}
