// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A whole theme from three colours. The owner picks a background, a text colour and
//! an accent. The rest is worked out, and moved until text on it can be read.

use std::collections::BTreeMap;

use argentum_domain::UiColor;

/// What WCAG 2.1 AA asks of normal text.
const READABLE: f64 = 4.5;
/// What it asks of marks and borders of controls.
const VISIBLE: f64 = 3.0;
/// The least contrast of quiet text where fields of light lie over each other.
const VISIBLE_IN_LIGHT: f64 = 3.6;

const BLACK: UiColor = opaque(0, 0, 0);
const WHITE: UiColor = opaque(255, 255, 255);

const fn opaque(r: u8, g: u8, b: u8) -> UiColor {
    UiColor { r, g, b, a: 255 }
}

pub fn hex(color: UiColor) -> String {
    let UiColor { r, g, b, a } = color;
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Hue, saturation and brightness, each from 0 to 1.
pub fn from_hsv(hue: f32, saturation: f32, value: f32) -> UiColor {
    let part = |n: f32| {
        let k = (n + hue.rem_euclid(1.) * 6.) % 6.;
        let low = (k.min(4. - k)).clamp(0., 1.);
        ((value - value * saturation * low) * 255.).round() as u8
    };
    opaque(part(5.), part(3.), part(1.))
}

pub fn to_hsv(color: UiColor) -> (f32, f32, f32) {
    let [r, g, b] = [color.r, color.g, color.b].map(|part| f32::from(part) / 255.);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let range = max - min;
    let hue = if range == 0. {
        0.
    } else if max == r {
        ((g - b) / range).rem_euclid(6.)
    } else if max == g {
        (b - r) / range + 2.
    } else {
        (r - g) / range + 4.
    };
    let saturation = if max == 0. { 0. } else { range / max };
    (hue / 6., saturation, max)
}

/// Hue, saturation, lightness and opacity, each from 0 to 1.
pub type Light = [f32; 4];

pub fn to_hsl(color: UiColor) -> (f32, f32, f32) {
    let (hue, saturation, value) = to_hsv(color);
    let light = value * (1. - saturation / 2.);
    let room = light.min(1. - light);
    let strong = if room == 0. {
        0.
    } else {
        (value - light) / room
    };
    (hue, strong, light)
}

fn from_hsl(hue: f32, saturation: f32, light: f32) -> UiColor {
    let value = light + saturation * light.min(1. - light);
    let strong = if value == 0. {
        0.
    } else {
        2. * (1. - light / value)
    };
    from_hsv(hue, strong, value)
}

/// Four fields of light, as strong as text on them allows. A gray theme gets gray light
/// with a touch of its accent, every other theme gets colors around its accent.
pub fn fields(canvas: UiColor, accent: UiColor, quiet: UiColor) -> [Light; 4] {
    let (_, colored, lightness) = to_hsl(canvas);
    let light = lightness > 0.5;
    let field = |[h, s, l]: [f32; 3], most: f32| {
        let color = from_hsl(h, s, l);
        // Two of them lie over each other in places.
        let twice = |a: f32| 1. - (1. - a) * (1. - a);
        let fits =
            |a: &f32| quiet.contrast(mix(canvas, color, f64::from(twice(*a)))) >= VISIBLE_IN_LIGHT;
        let mut steps = (0..=24_u8).map(|step| most * (1. - f32::from(step) / 24.));
        [h, s, l, steps.find(fits).unwrap_or(0.)]
    };
    let (hue, strong, _) = to_hsl(accent);
    if colored < 0.1 {
        let lamp = if light {
            [0., 0., 1.]
        } else {
            [0.62, 0.06, 0.6]
        };
        let shade = if light { [0.62, 0.1, 0.72] } else { lamp };
        let touch = [hue, strong, if light { 0.72 } else { 0.4 }];
        return [
            field(lamp, if light { 0.9 } else { 0.16 }),
            field(shade, if light { 0.34 } else { 0.1 }),
            field(shade, if light { 0.3 } else { 0.08 }),
            field(touch, if light { 0.16 } else { 0.2 }),
        ];
    }
    let hue = if strong < 0.12 { 0.62 } else { hue };
    let (s, l) = if light { (0.9, 0.72) } else { (0.78, 0.5) };
    [0., 0.13, -0.1, 0.07].map(|turn| {
        let color = [(hue + turn).rem_euclid(1.), s, l];
        field(color, if light { 0.75 } else { 0.62 })
    })
}

/// A field of light as a color.
pub fn lit(field: Light) -> UiColor {
    let [h, s, l, a] = field;
    UiColor {
        a: (a * 255.).round() as u8,
        ..from_hsl(h, s, l)
    }
}

fn mix(from: UiColor, to: UiColor, part: f64) -> UiColor {
    let one = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * part).round() as u8;
    opaque(one(from.r, to.r), one(from.g, to.g), one(from.b, to.b))
}

/// Moves a colour toward another in small steps until it can be told from all of
/// these backgrounds.
fn clear_of(color: UiColor, toward: UiColor, on: &[UiColor], needed: f64) -> UiColor {
    (0..=50)
        .map(|step| mix(color, toward, f64::from(step) / 50.))
        .find(|color| on.iter().all(|back| color.contrast(*back) >= needed))
        .unwrap_or(toward)
}

/// Black or white, whichever reads better on this.
fn on(color: UiColor) -> UiColor {
    if WHITE.contrast(color) >= READABLE || WHITE.contrast(color) >= BLACK.contrast(color) {
        WHITE
    } else {
        BLACK
    }
}

pub fn is_light(background: UiColor) -> bool {
    BLACK.contrast(background) > WHITE.contrast(background)
}

/// Every colour of the interface, from three.
pub fn theme(background: UiColor, text: UiColor, accent: UiColor) -> BTreeMap<String, String> {
    let light = is_light(background);
    let (far, near) = if light {
        (BLACK, WHITE)
    } else {
        (WHITE, BLACK)
    };
    // A middle grey leaves no room for quiet text, so it moves to its nearer end.
    let canvas = clear_of(background, near, &[far], 12.);
    let surfaces = if light {
        [
            ("sidebar", mix(canvas, BLACK, 0.04)),
            ("surface", mix(canvas, WHITE, 0.75)),
            ("raised", mix(canvas, BLACK, 0.06)),
            ("overlay", mix(canvas, WHITE, 0.85)),
            ("code-bg", mix(canvas, BLACK, 0.025)),
        ]
    } else {
        [
            ("sidebar", mix(canvas, BLACK, 0.35)),
            ("surface", mix(canvas, WHITE, 0.035)),
            ("raised", mix(canvas, WHITE, 0.065)),
            ("overlay", mix(canvas, WHITE, 0.08)),
            ("code-bg", mix(canvas, WHITE, 0.012)),
        ]
    };
    let mut on_all = vec![canvas];
    on_all.extend(surfaces.iter().map(|(_, color)| *color));
    let text = clear_of(text, far, &on_all, 7.);
    let text_2 = clear_of(mix(text, canvas, 0.32), text, &on_all, READABLE + 1.);
    let text_3 = clear_of(mix(text, canvas, 0.48), text, &on_all, READABLE);
    let accent = clear_of(accent, far, &[canvas], VISIBLE);
    let written = |color: UiColor| clear_of(color, far, &on_all, READABLE);
    let (ok, warn, danger) = if light {
        (0x2F7D3D, 0x8A6312, 0xB01824)
    } else {
        (0x8FB996, 0xD9B36A, 0xF0646E)
    };
    let known = |value: u32| {
        let [_, r, g, b] = value.to_be_bytes();
        written(opaque(r, g, b))
    };
    let (ok, warn, danger) = (known(ok), known(warn), known(danger));
    let see = |color: UiColor, a: u8| UiColor { a, ..color };
    let accent_text = on(accent);
    let hover = {
        let moved = mix(
            accent,
            if accent_text == WHITE { BLACK } else { WHITE },
            0.12,
        );
        let lifted = mix(accent, WHITE, 0.1);
        if accent_text == WHITE && accent_text.contrast(lifted) >= READABLE {
            lifted
        } else {
            moved
        }
    };
    let mut all: BTreeMap<String, String> = BTreeMap::new();
    let mut put = |name: &str, color: UiColor| {
        all.insert(name.to_owned(), hex(color));
    };
    put("canvas", canvas);
    for (name, color) in surfaces {
        put(name, color);
    }
    let wash: [u8; 4] = if light {
        [0x0D, 0x17, 0x17, 0x30]
    } else {
        [0x0F, 0x1A, 0x14, 0x2B]
    };
    put("hover", see(far, wash[0]));
    put("pressed", see(far, wash[1]));
    put("border", see(far, wash[2]));
    put("border-strong", see(far, wash[3]));
    put("text", text);
    put("text-2", text_2);
    put("text-3", text_3);
    put(
        "silver",
        clear_of(mix(text, canvas, 0.14), text, &on_all, READABLE),
    );
    put("accent", accent);
    put("accent-hover", hover);
    put("accent-text", accent_text);
    put("accent-ink", written(accent));
    put("ok", ok);
    put("warn", warn);
    put("danger", danger);
    put("diff-add-text", ok);
    put("diff-add-bg", see(ok, 0x1C));
    put("diff-del-text", danger);
    put("diff-del-bg", see(danger, 0x1F));
    all
}

/// What people call each colour.
pub fn token_label(token: &str) -> &'static str {
    match token {
        "canvas" => tr!("Background"),
        "sidebar" => tr!("Sidebar"),
        "surface" => tr!("Panels"),
        "raised" => tr!("Raised panels"),
        "overlay" => tr!("Menus"),
        "code-bg" => tr!("Code background"),
        "hover" => tr!("Under the pointer"),
        "pressed" => tr!("Chosen"),
        "border" => tr!("Lines"),
        "border-strong" => tr!("Strong lines"),
        "text" => tr!("Text"),
        "text-2" => tr!("Second text"),
        "text-3" => tr!("Quiet text"),
        "silver" => tr!("Silver"),
        "accent" => tr!("Accent"),
        "accent-hover" => tr!("Accent under the pointer"),
        "accent-text" => tr!("Text on accent"),
        "accent-ink" => tr!("Links"),
        "ok" => tr!("Good"),
        "warn" => tr!("Needs you"),
        "danger" => tr!("Problem"),
        "diff-add-text" => tr!("Added text"),
        "diff-add-bg" => tr!("Added lines"),
        "diff-del-text" => tr!("Removed text"),
        "diff-del-bg" => tr!("Removed lines"),
        _ => tr!("Other"),
    }
}

/// How well the three colours read once the theme is worked out.
pub struct Reading {
    pub label: &'static str,
    pub contrast: f64,
}

pub fn readings(colors: &BTreeMap<&'static str, UiColor>) -> Vec<Reading> {
    let get = |name: &str| colors.get(name).copied().unwrap_or(BLACK);
    [
        (tr!("Text"), "text", "canvas"),
        (tr!("Quiet text"), "text-3", "canvas"),
        (tr!("Links"), "accent-ink", "canvas"),
        (tr!("Buttons"), "accent-text", "accent"),
    ]
    .into_iter()
    .map(|(label, over, under)| Reading {
        label,
        contrast: get(over).contrast(get(under)),
    })
    .collect()
}

/// The three colors a theme is made of, and choices for each that go together.
pub const THREE: [(&str, &str, [u32; 6]); 3] = [
    (
        "canvas",
        said!("Background"),
        [0x0B0B0D, 0x000000, 0x11151C, 0x15110E, 0xF6F6F7, 0xFBF6EE],
    ),
    (
        "text",
        said!("Text"),
        [0xEDEDEF, 0xDCE4EC, 0xF1E6D6, 0xC9D3C5, 0x17171A, 0x2B2622],
    ),
    (
        "accent",
        said!("Accent"),
        [0xD2202E, 0xC8C8CE, 0x2F8F7B, 0xC4762B, 0x4A78DB, 0x8B66CC],
    ),
];

pub fn of(value: u32) -> UiColor {
    let [_, r, g, b] = value.to_be_bytes();
    UiColor { r, g, b, a: 255 }
}

/// Four colours for parts of a whole that can be told apart, also without red and green.
pub const fn parts(light: bool) -> [u32; 4] {
    if light {
        [0x3B6FA8, 0x3E8556, 0x8455A8, 0xA8701A]
    } else {
        [0x4F86C6, 0x4E9A66, 0xA06CC4, 0xBD882B]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::{UiPatch, UiPreferences, UI_COLOR_TOKENS, UI_PRESETS};

    #[test]
    fn any_three_colours_make_a_theme_people_can_read() {
        let mut colors: Vec<UiColor> = (0..=16)
            .map(|n| mix(BLACK, WHITE, f64::from(n) / 16.))
            .collect();
        for hue in 0..12 {
            for (saturation, value) in [(1., 1.), (1., 0.5), (0.5, 0.9), (0.3, 0.2)] {
                colors.push(from_hsv(hue as f32 / 12., saturation, value));
            }
        }
        for background in &colors {
            for (text, accent) in [
                (WHITE, colors[20]),
                (BLACK, *background),
                (*background, WHITE),
            ]
            .into_iter()
            .chain(colors.iter().map(|accent| (WHITE, *accent)))
            {
                let made = theme(*background, text, accent);
                assert_eq!(made.len(), UI_COLOR_TOKENS.len());
                let patch = UiPatch {
                    colors: made.into_iter().map(|(k, v)| (k, Some(v))).collect(),
                    ..UiPatch::default()
                };
                let look = UiPreferences::default()
                    .with_patch(&patch)
                    .unwrap_or_else(|error| panic!("{background:?} {accent:?}: {error}"));
                for reading in readings(&look.resolved_colors()) {
                    assert!(
                        reading.contrast >= READABLE,
                        "{} on {background:?} with {accent:?}: {:.2}",
                        reading.label,
                        reading.contrast
                    );
                }
            }
        }
    }

    #[test]
    fn a_good_choice_is_kept() {
        for preset in UI_PRESETS {
            let get = |name: &str| {
                let value = preset.colors.iter().find(|(token, _)| *token == name);
                UiColor::parse(value.unwrap().1).unwrap()
            };
            let (canvas, text, accent) = (get("canvas"), get("text"), get("accent"));
            let made = theme(canvas, text, accent);
            assert_eq!(made["canvas"], hex(canvas), "{}", preset.id);
            assert_eq!(made["text"], hex(text), "{}", preset.id);
            assert_eq!(made["accent"], hex(accent), "{}", preset.id);
        }
    }

    #[test]
    fn colours_turn_into_hue_and_back() {
        for color in [
            WHITE,
            BLACK,
            opaque(210, 32, 46),
            opaque(1, 200, 90),
            opaque(12, 14, 230),
        ] {
            let (h, s, v) = to_hsv(color);
            assert_eq!(from_hsv(h, s, v), color);
        }
    }
}
