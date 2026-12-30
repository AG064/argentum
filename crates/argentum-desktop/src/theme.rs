// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Colours, sizes and motion. The values come from the same preferences the owner
//! and the agent already change, with the same limits and contrast check.

use std::time::Duration;

use argentum_view::{
    domain::{UiBackdrop, UiColor, UiMaterial, UiPanelSide, UiPanes, UiPreferences, UiStyle},
    palette,
};
use gpui::{
    Animation, App, Background, Bounds, BoxShadow, Div, FontWeight, Global, Hsla, Pixels, Rgba,
    SharedString, Window, div, ease_out_quint, fill, hsla, linear_color_stop, linear_gradient,
    point, prelude::*, px, relative, rgb,
};

/// Whether the renderer can blur what is behind a panel. Only ours for Windows can.
pub const BLURS: bool = cfg!(windows);

/// The kinds of glass our renderer draws, told by turns of a gradient's angle. Another
/// renderer draws the same gradient without blur.
#[derive(Clone, Copy)]
pub enum Pane {
    /// Blurs what is behind it.
    Frost = 1,
    /// A thick pane whose edge bends what is behind it.
    Glass = 2,
    /// A small clear drop.
    Drop = 3,
    /// Blur that sets in from one side to the other.
    Melt = 4,
}

fn pane(kind: Pane, first: f32, top: Hsla, bottom: Hsla, last: f32) -> Background {
    linear_gradient(
        kind as u8 as f32 * 7200. + 180.,
        linear_color_stop(top, first),
        linear_color_stop(bottom, last),
    )
}

/// What a panel is made of.
#[derive(Clone, Copy)]
pub enum Paper {
    Flat(Background),
    Glass(Pane, Hsla, Hsla),
}

impl Paper {
    /// Draws the panel as one piece. GPUI cuts a round quad into five, and glass that
    /// looks at what is behind it would see its own other pieces. So a pane is drawn
    /// without corners, and the last stop tells our renderer how round it is.
    pub fn draw(self, bounds: Bounds<Pixels>, round: Pixels, window: &mut Window) {
        let round = round.min(bounds.size.width.min(bounds.size.height) / 2.);
        let paper = fill(bounds, self.fill(f32::from(round) * window.scale_factor()));
        window.paint_quad(match self {
            Self::Flat(_) => paper.corner_radii(round),
            Self::Glass(..) => paper,
        });
    }

    fn fill(self, round: f32) -> Background {
        match self {
            Self::Flat(color) => color,
            // The first stop says how strong the tint is, so a panel that fades in is
            // told from a thin one.
            Self::Glass(kind, top, bottom) => {
                pane(kind, top.a / 100., top, bottom, 1. + round / 1000.)
            }
        }
    }
}

/// Glass with a tint that is a little stronger at its lower end.
fn tinted(kind: Pane, color: Hsla, top: f32, bottom: f32) -> Paper {
    Paper::Glass(kind, color.opacity(top), color.opacity(bottom))
}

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
    pub style: UiStyle,
    /// Soft fields of color behind everything.
    fields: Option<[Hsla; 4]>,
}

impl Global for Theme {}

/// The name people know. Windows knows only its cuts for text and for display.
const VARIABLE: &str = "Segoe UI Variable";

fn shown(color: UiColor) -> Hsla {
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

/// The page is the lighter of the two colors, and the window around it the darker one,
/// far enough from each other to tell them apart. A page that is meant to be black stays
/// black.
fn sheet_and_ground(canvas: Hsla, sidebar: Hsla) -> (Hsla, Hsla) {
    const APART: f32 = 0.046;
    if canvas.l < 0.012 {
        let l = sidebar.l.max(APART + 0.01);
        return (canvas, Hsla { l, ..sidebar });
    }
    let (sheet, ground) = if canvas.l < sidebar.l {
        (sidebar, canvas)
    } else {
        (canvas, sidebar)
    };
    // What is missing is taken from both, so neither goes far from its own color.
    let missing = (APART - (sheet.l - ground.l)).max(0.);
    let lift = (missing * 0.6).min(1. - sheet.l);
    let of = |color: Hsla, l: f32| Hsla {
        l: l.clamp(0., 1.),
        ..color
    };
    (
        of(sheet, sheet.l + lift),
        of(ground, ground.l - missing + lift),
    )
}

impl Theme {
    pub fn new(preferences: &UiPreferences) -> Self {
        let colors = preferences.resolved_colors();
        let get = |name: &str| colors.get(name).copied().map_or(gpui::white(), shown);
        let (canvas, sidebar) = match preferences.style().panes {
            UiPanes::Joined => sheet_and_ground(get("canvas"), get("sidebar")),
            UiPanes::Separate => (get("canvas"), get("sidebar")),
        };
        Self {
            canvas,
            sidebar,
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
            parts: palette::parts(canvas.l > 0.5).map(|color| rgb(color).into()),
            style: preferences.style(),
            fields: (preferences.style().backdrop == UiBackdrop::Colors).then(|| {
                palette::fields(colors["canvas"], colors["accent"], colors["text-3"])
                    .map(|[h, s, l, a]| hsla(h, s, l, a))
            }),
        }
    }

    fn blurs(&self) -> bool {
        BLURS && self.style.material != UiMaterial::Solid
    }

    pub fn is_glass(&self) -> bool {
        self.style.material == UiMaterial::Glass
    }

    /// Whether panels stand apart from each other.
    pub fn apart(&self) -> bool {
        self.style.panes == UiPanes::Separate
    }

    pub fn shows_desktop(&self) -> bool {
        self.style.backdrop == UiBackdrop::Desktop && crate::behind::shows()
    }

    /// The color of the window itself. The desktop shines through it only where Windows
    /// has already mixed it with dark or light.
    pub fn base(&self) -> Hsla {
        let color = if self.apart() {
            self.canvas
        } else {
            self.sidebar
        };
        if self.shows_desktop() {
            color.opacity(if self.light { 0.62 } else { 0.66 })
        } else {
            color
        }
    }

    /// The page, where the list of chats lies on the window itself. What is behind the
    /// window shines through it a little.
    pub fn sheet(&self) -> Hsla {
        if self.apart() {
            return gpui::transparent_black();
        }
        self.canvas.opacity(match self.style.material {
            UiMaterial::Glass => 0.62,
            _ if self.style.backdrop == UiBackdrop::Plain => 1.,
            _ => 0.9,
        })
    }

    /// Whether something else than one color is behind the panels.
    fn sees_through(&self) -> bool {
        self.is_glass() || self.style.backdrop != UiBackdrop::Plain
    }

    /// The sidebar and the side panel.
    pub fn pane(&self) -> Paper {
        match self.style.material {
            UiMaterial::Glass => tinted(Pane::Glass, self.sidebar, 0.4, 0.5),
            UiMaterial::Frosted if self.sees_through() => {
                tinted(Pane::Frost, self.sidebar, 0.55, 0.62)
            }
            _ if self.apart() => Paper::Flat(self.lit(self.sidebar)),
            _ => Paper::Flat(self.sidebar.into()),
        }
    }

    /// The same in a small picture of the window, without blur.
    pub fn small_pane(&self) -> Hsla {
        if self.sees_through() {
            self.sidebar.opacity(0.55)
        } else {
            self.sidebar
        }
    }

    /// Menus, dialogs and whatever else lies over the page for a moment.
    pub fn float(&self) -> Paper {
        match self.style.material {
            _ if !self.blurs() => Paper::Flat(self.overlay.into()),
            UiMaterial::Glass => tinted(Pane::Glass, self.overlay, 0.6, 0.68),
            _ => tinted(Pane::Frost, self.overlay, 0.8, 0.86),
        }
    }

    /// The message box and what stands above it.
    pub fn writing(&self) -> Paper {
        match self.style.material {
            _ if !self.blurs() => Paper::Flat(self.lit(self.surface)),
            UiMaterial::Glass => tinted(Pane::Glass, self.surface, 0.42, 0.52),
            _ => tinted(Pane::Frost, self.surface, 0.72, 0.8),
        }
    }

    /// A small button over the chat.
    pub fn drop_of(&self) -> Paper {
        match self.style.material {
            UiMaterial::Glass if BLURS => tinted(Pane::Drop, self.overlay, 0.35, 0.45),
            _ => self.float(),
        }
    }

    /// Around what floats. Glass has an edge of its own.
    pub fn rim(&self) -> Hsla {
        if self.is_glass() && BLURS {
            self.line_strong.opacity(self.line_strong.a * 0.2)
        } else {
            self.line_strong
        }
    }

    /// Where the chat runs out of sight, stronger toward the edge of the window.
    pub fn melt(&self, top: bool) -> Background {
        let (from, to) = if top { (1., 0.) } else { (0., 1.) };
        let (from, to) = (self.canvas.opacity(from), self.canvas.opacity(to));
        if self.blurs() {
            // The first stop says how much of the canvas is mixed in. At the top nothing
            // stands over the text, so it only goes out there.
            let bright = self.is_glass() || self.style.backdrop == UiBackdrop::Desktop;
            let canvas = match (self.sees_through(), top) {
                (true, true) if bright => 0.6,
                // Cards that stand apart leave the lights between them bare.
                (true, true) if self.apart() => 0.75,
                (true, true) => 0.92,
                (true, false) => 0.12,
                (false, true) => 0.96,
                (false, false) => 0.7,
            };
            pane(Pane::Melt, canvas, from, to, 1.)
        } else {
            linear_gradient(
                180.,
                linear_color_stop(from, if top { 0.6 } else { 0. }),
                linear_color_stop(to, if top { 1. } else { 0.4 }),
            )
        }
    }

    /// The edges of a long text in the side panel, where it can fade into one color.
    pub fn page_fades(&self) -> Vec<Div> {
        if self.sees_through() {
            return Vec::new();
        }
        let edge = || div().absolute().left_0().right_0().h(px(22.));
        let fade = |angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(self.sidebar, 0.),
                linear_color_stop(self.sidebar.opacity(0.), 1.),
            )
        };
        vec![
            edge().top_0().bg(fade(180.)),
            edge().bottom_0().bg(fade(0.)),
        ]
    }

    /// What lies behind everything, drawn at a scale.
    pub fn backdrop(&self, scale: f32) -> Option<Div> {
        let colors = self.fields?;
        // Where each of them is, and how large.
        let places = [
            (-0.06, -0.1, 0.36, 0.46),
            (0.62, -0.18, 0.4, 0.42),
            (-0.08, 0.66, 0.36, 0.42),
            (0.6, 0.68, 0.46, 0.44),
        ];
        let field = |((x, y, w, h), color): ((f32, f32, f32, f32), Hsla)| {
            div()
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w))
                .h(relative(h))
                .rounded_full()
                .shadow(vec![BoxShadow {
                    color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(150. * scale),
                    spread_radius: px(0.),
                    inset: false,
                }])
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .children(places.into_iter().zip(colors).map(field)),
        )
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

    /// A surface that lies on the page. What is behind the page shows through it.
    pub fn metal(&self, color: Hsla) -> Background {
        if self.sees_through() {
            self.lit(color.opacity(if self.light { 0.62 } else { 0.55 }))
        } else {
            self.lit(color)
        }
    }

    /// Lit from above.
    fn lit(&self, color: Hsla) -> Background {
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
        if self.sees_through() {
            // A shadow would show through.
            return vec![self.edge()];
        }
        vec![self.drop(1., 3., 0.35, 0.06), self.edge()]
    }

    /// For the sidebar and the side panel, when they stand apart.
    pub fn standing(&self) -> Vec<BoxShadow> {
        if self.is_glass() {
            return vec![self.drop(6., 24., 0.22, 0.08)];
        }
        if self.sees_through() {
            return vec![self.edge()];
        }
        vec![self.drop(2., 10., 0.3, 0.05), self.edge()]
    }

    /// For what floats over the conversation.
    pub fn floating(&self) -> Vec<BoxShadow> {
        if self.is_glass() {
            // Glass shows the shadow under it, and has a lit edge of its own.
            return vec![
                self.drop(10., 30., 0.3, 0.12),
                self.drop(2., 6., 0.16, 0.05),
            ];
        }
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
        pub added: Hsla,
        pub removed: Hsla,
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
            added: c(0x93D5A8),
            removed: c(0xF0A3A0),
        }
    }
}

#[cfg(test)]
mod tests {
    use argentum_view::{
        domain::{UI_PRESETS, UiColor, UiMaterial, UiPanes, UiPreferences},
        settings::themes,
    };
    use gpui::Hsla;

    use super::{Paper, Rgba, Theme};

    fn known(color: Hsla) -> UiColor {
        let color = Rgba::from(color);
        let part = |value: f32| (value * 255.).round() as u8;
        UiColor {
            r: part(color.r),
            g: part(color.g),
            b: part(color.b),
            a: 255,
        }
    }

    /// How well a text reads.
    fn contrast(text: Hsla, under: Hsla) -> f64 {
        known(text).contrast(known(under))
    }

    /// What our renderer makes of a pane over one color, as `glass_fragment` does it.
    fn seen(paper: Paper, behind: Rgba) -> Hsla {
        let Paper::Glass(_, top, _) = paper else {
            panic!("this pane is not glass")
        };
        let tint = Rgba::from(top);
        let grey = |color: Rgba| 0.299 * color.r + 0.587 * color.g + 0.114 * color.b;
        let (dark, light) = (grey(tint) < 0.5, grey(behind));
        let vivid =
            |behind: f32| (light + (behind - light) * if dark { 1.55 } else { 1.4 }).max(0.);
        let all = [vivid(behind.r), vivid(behind.g), vivid(behind.b)];
        let far = if dark {
            all.into_iter().fold(0., f32::max)
        } else {
            all.into_iter().fold(1., f32::min)
        };
        let far = light + (far - light) * 0.6;
        let one = |behind: f32, tint: f32| {
            let calm = if dark {
                vivid(behind) / (1. + 1.6 * far)
            } else {
                1. - (1. - vivid(behind)) / (1. + 1.6 * (1. - far))
            };
            (calm + (tint - calm) * top.a).clamp(0., 1.)
        };
        Rgba {
            r: one(behind.r, tint.r),
            g: one(behind.g, tint.g),
            b: one(behind.b, tint.b),
            a: 1.,
        }
        .into()
    }

    #[test]
    fn text_on_glass_can_be_read_whatever_is_behind_it() {
        let mut poor = Vec::new();
        for preset in UI_PRESETS.iter() {
            for material in [UiMaterial::Glass, UiMaterial::Frosted] {
                let look = Theme::new(&UiPreferences {
                    preset: preset.id.into(),
                    material: Some(material),
                    ..UiPreferences::default()
                });
                let panes = [
                    ("floating", look.float()),
                    ("writing", look.writing()),
                    ("drop", look.drop_of()),
                    ("sidebar", look.pane()),
                ];
                for (name, paper) in panes {
                    if !matches!(paper, Paper::Glass(..)) {
                        continue;
                    }
                    // White paper, black, and the strongest colors a picture can have.
                    for behind in [0xFFFFFF, 0x000000, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00] {
                        let under = seen(paper, gpui::rgb(behind));
                        for (text, color, needed) in
                            [("text", look.text, 4.5), ("quiet", look.text_2, 3.)]
                        {
                            let has = contrast(color, under);
                            if has < needed {
                                poor.push(format!(
                                    "{} {} {name} {text} over {behind:06X}: {has:.2}",
                                    preset.id,
                                    material.id()
                                ));
                            }
                        }
                    }
                }
            }
        }
        assert!(
            poor.is_empty(),
            "{} are poor\n{}",
            poor.len(),
            poor.join(", ")
        );
    }

    #[test]
    fn every_theme_can_be_worn() {
        for preset in themes() {
            let look = Theme::new(&UiPreferences {
                preset: preset.id.into(),
                ..UiPreferences::default()
            });
            assert!(contrast(look.text, look.canvas) >= 7., "{}", preset.id);
        }
    }

    #[test]
    fn the_page_and_the_list_can_be_told_apart_in_every_theme() {
        for preset in themes() {
            let look = Theme::new(&UiPreferences {
                preset: preset.id.into(),
                panes: Some(UiPanes::Joined),
                ..UiPreferences::default()
            });
            let apart = (look.canvas.l - look.sidebar.l).abs();
            assert!(apart >= 0.04, "{}: {apart}", preset.id);
            for under in [look.canvas, look.sidebar] {
                let reads = contrast(look.text_3, under);
                assert!(reads >= 3., "{}: {reads:.2}", preset.id);
            }
        }
    }
}
