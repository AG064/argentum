// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Colours, sizes and motion. The values come from the same preferences the owner
//! and the agent already change, with the same limits and contrast check.

use std::time::Duration;

use argentum_view::domain::{UiColor, UiPanelSide, UiPreferences};
use gpui::{
    Animation, App, Background, BoxShadow, FontWeight, Global, Hsla, Pixels, Rgba, SharedString,
    ease_out_quint, linear_color_stop, linear_gradient, point, px, rgb,
};

#[derive(Clone)]
pub struct Theme {
    pub canvas: Hsla,
    pub sidebar: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub overlay: Hsla,
    pub code_bg: Hsla,
    pub hover: Hsla,
    pub pressed: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub text: Hsla,
    pub text_2: Hsla,
    pub text_3: Hsla,
    pub silver: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_text: Hsla,
    pub accent_ink: Hsla,
    pub ok: Hsla,
    pub warn: Hsla,
    pub danger: Hsla,
    pub add: Hsla,
    pub remove: Hsla,
    pub add_bg: Hsla,
    pub remove_bg: Hsla,
    pub light: bool,
    pub ui: SharedString,
    /// For the largest text.
    pub display: SharedString,
    pub mono: SharedString,
    pub mono_weight: FontWeight,
    font: f32,
    radius: f32,
    density: f32,
    pub chat_width: Pixels,
    /// The owner's messages stand on a filled shape.
    pub bubbles: bool,
    pub sidebar_width: Pixels,
    pub panel_width: Pixels,
    /// The panel stands between the sidebar and the chat.
    pub panel_left: bool,
    /// Four colours for parts of a whole that can be told apart, also without red and
    /// green. They stay the same in every theme, so a colour always means the same.
    pub parts: [Hsla; 4],
}

impl Global for Theme {}

/// The name people know. Windows knows only its cuts for text and for display.
const VARIABLE: &str = "Segoe UI Variable";

fn hsla(color: UiColor) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.,
        g: f32::from(color.g) / 255.,
        b: f32::from(color.b) / 255.,
        a: f32::from(color.a) / 255.,
    }
    .into()
}

/// The name the system knows a font by.
pub fn family(font: &str) -> SharedString {
    match font {
        VARIABLE => "Segoe UI Variable Text".into(),
        name => name.to_owned().into(),
    }
}

impl Theme {
    pub fn new(preferences: &UiPreferences) -> Self {
        let colors = preferences.resolved_colors();
        let get = |name: &str| colors.get(name).copied().map_or(gpui::white(), hsla);
        let canvas = get("canvas");
        Self {
            canvas,
            sidebar: get("sidebar"),
            surface: get("surface"),
            raised: get("raised"),
            overlay: get("overlay"),
            code_bg: get("code-bg"),
            hover: get("hover"),
            pressed: get("pressed"),
            line: get("border"),
            line_strong: get("border-strong"),
            text: get("text"),
            text_2: get("text-2"),
            text_3: get("text-3"),
            silver: get("silver"),
            accent: get("accent"),
            accent_hover: get("accent-hover"),
            accent_text: get("accent-text"),
            accent_ink: get("accent-ink"),
            ok: get("ok"),
            warn: get("warn"),
            danger: get("danger"),
            add: get("diff-add-text"),
            remove: get("diff-del-text"),
            add_bg: get("diff-add-bg"),
            remove_bg: get("diff-del-bg"),
            light: canvas.l > 0.5,
            ui: family(&preferences.font_ui),
            display: match preferences.font_ui.as_str() {
                VARIABLE => "Segoe UI Variable Display".into(),
                name => name.to_owned().into(),
            },
            // Windows answers a request for Cascadia's normal weight with its bold
            // one. The next lighter cut is the one that reads as normal.
            mono_weight: if cfg!(windows) && preferences.font_mono.starts_with("Cascadia") {
                FontWeight(350.)
            } else {
                FontWeight::NORMAL
            },
            mono: preferences.font_mono.clone().into(),
            font: f32::from(preferences.font_percent) / 100.,
            radius: f32::from(preferences.radius_percent) / 100.,
            density: preferences.density.scale(),
            chat_width: px(f32::from(preferences.chat_width)),
            bubbles: preferences.user_bubbles,
            sidebar_width: px(f32::from(preferences.sidebar_width)),
            panel_width: px(f32::from(preferences.panel_width)),
            panel_left: preferences.panel_side == UiPanelSide::Left,
            parts: if canvas.l > 0.5 {
                [0x3B6FA8, 0x3E8556, 0x8455A8, 0xA8701A]
            } else {
                [0x4F86C6, 0x4E9A66, 0xA06CC4, 0xBD882B]
            }
            .map(|color| rgb(color).into()),
        }
    }

    /// A text size at the owner's chosen scale.
    pub fn size(&self, size: f32) -> Pixels {
        px(size * self.font)
    }

    pub fn round(&self, radius: f32) -> Pixels {
        px(radius * self.radius)
    }

    pub fn space(&self, space: f32) -> Pixels {
        px(space * self.density)
    }

    /// Light catching the upper edge, like brushed metal under a lamp. It separates
    /// a raised surface from the canvas without a heavier border.
    pub fn edge(&self) -> BoxShadow {
        BoxShadow {
            color: gpui::white().opacity(if self.light { 0.9 } else { 0.07 }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: true,
        }
    }

    fn drop(&self, y: f32, blur: f32, dark: f32, light: f32) -> BoxShadow {
        BoxShadow {
            color: gpui::black().opacity(if self.light { light } else { dark }),
            offset: point(px(0.), px(y)),
            blur_radius: px(blur),
            spread_radius: px(0.),
            inset: false,
        }
    }

    /// Behind selected text. Not red: red means that something runs or was removed.
    pub fn selected(&self) -> Hsla {
        self.silver.opacity(if self.light { 0.24 } else { 0.3 })
    }

    /// A surface lit from above.
    pub fn metal(&self, color: Hsla) -> Background {
        let by = if self.light { 0.012 } else { 0.022 };
        let lit = Hsla {
            l: (color.l + by).min(1.),
            ..color
        };
        linear_gradient(
            180.,
            linear_color_stop(lit, 0.),
            linear_color_stop(color, 1.),
        )
    }

    /// For what lies on the canvas.
    pub fn resting(&self) -> Vec<BoxShadow> {
        vec![self.drop(1., 3., 0.35, 0.06), self.edge()]
    }

    /// For what floats over the conversation.
    pub fn floating(&self) -> Vec<BoxShadow> {
        vec![
            self.drop(12., 32., 0.5, 0.14),
            self.drop(2., 6., 0.35, 0.07),
            self.edge(),
        ]
    }
}

pub fn theme(cx: &App) -> &Theme {
    cx.global::<Theme>()
}

/// Something new arrives. Short, and it never delays input.
pub fn arrive() -> Animation {
    Animation::new(Duration::from_millis(210)).with_easing(ease_out_quint())
}

/// Colours of permission questions. They are fixed, so no theme, preset or agent can
/// make a question unreadable or hide what it asks.
pub mod trust {
    use super::*;

    pub struct Trust {
        pub surface: Hsla,
        pub line: Hsla,
        pub text: Hsla,
        pub text_2: Hsla,
        pub code: Hsla,
        pub yes: Hsla,
        pub yes_text: Hsla,
        pub other: Hsla,
        pub other_hover: Hsla,
        pub mark: Hsla,
    }

    pub fn colors() -> Trust {
        let c = |value: u32| -> Hsla { rgb(value).into() };
        Trust {
            surface: c(0x1C1C21),
            line: gpui::white().opacity(0.2),
            text: c(0xF5F5F6),
            text_2: c(0xC4C4CA),
            code: c(0x0C0C0E),
            yes: c(0xE8E8EA),
            yes_text: c(0x0B0B0D),
            other: c(0x2C2C33),
            other_hover: c(0x393941),
            mark: c(0xD9B36A),
        }
    }
}
