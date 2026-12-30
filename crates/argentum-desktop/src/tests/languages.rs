// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Nothing of Argentum stays English in another language. Every scene of the pictures
//! is drawn in both, and what is the same in both must be a name or a sample. A window
//! that changes its language while it is open shows what one that started in it shows.

use std::{borrow::Cow, collections::BTreeSet, sync::Mutex};

use argentum_view::{
    desk::News,
    domain::AppEvent,
    say::{self, Language},
};
use gpui::{
    DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, LineLayout, RenderGlyphParams, Size,
    TextRenderingMode,
};

use super::*;
use crate::{language::pretend, pictures};

/// The writing of the system, and what was written with it.
struct Written {
    system: Arc<dyn PlatformTextSystem>,
    lines: Mutex<BTreeSet<String>>,
}

impl PlatformTextSystem for Written {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        self.system.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.system.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> gpui::Result<FontId> {
        self.system.font_id(descriptor)
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.system.font_metrics(font_id)
    }

    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        self.system.typographic_bounds(font, glyph)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> gpui::Result<Size<f32>> {
        self.system.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.system.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> gpui::Result<Bounds<DevicePixels>> {
        self.system.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.system.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        self.lines.lock().unwrap().insert(text.to_owned());
        self.system.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.system.recommended_rendering_mode(font_id, font_size)
    }
}

/// What a scene writes: every text and every name of a control.
type Scene = (&'static str, BTreeSet<String>);

/// The scenes drawn in a language, or drawn in English and then turned into it. Those
/// also know what was written in English before, for what stays is not written again.
fn written(language: Language, turned: bool, part: usize, of: usize) -> Vec<Scene> {
    let text = Arc::new(Written {
        system: gpui_platform::current_platform(true).text_system(),
        lines: Mutex::default(),
    });
    let start = if turned { Language::English } else { language };
    pretend(start);
    let mut desk = Desk::writing(Source::Sample, text.clone());
    let mut before = BTreeSet::new();
    let mut scenes = Vec::new();
    for ix in (part..pictures::COUNT).step_by(of) {
        pretend(start);
        let take = || std::mem::take(&mut *text.lines.lock().unwrap());
        before.append(&mut take());
        let scene = desk.shell(|shell, window, cx| pictures::show(ix, shell, window, cx));
        if turned {
            before.append(&mut take());
            pretend(language);
            desk.shell(|shell, _, cx| {
                let settings = shell.settings().clone();
                settings.update(cx, |settings, cx| settings.draw_look(cx));
            });
        }
        let mut lines = take();
        SPOTS.with_borrow(|spots| lines.extend(spots.iter().map(|(name, _)| name.to_string())));
        if turned {
            lines.extend(before.iter().cloned());
        }
        scenes.push((scene, lines));
    }
    scenes
}

/// The sample's own words and the names of things, which no language changes.
struct Names {
    /// Every text in the source of the sample and the pictures, a line each.
    lines: BTreeSet<String>,
    /// All of it in one, for a part of a longer text.
    whole: String,
}

impl Names {
    fn gather() -> Self {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![here.join("pictures.rs")];
        let more = std::fs::read_dir(here.join("../../argentum-sample/src")).unwrap();
        files.extend(more.map(|file| file.unwrap().path()));
        let mut names = Self {
            lines: BTreeSet::new(),
            whole: String::new(),
        };
        for file in files {
            let source = std::fs::read_to_string(file).unwrap();
            names.whole.push_str(&plain(&source));
            names.whole.push('\n');
            for text in source.split('"').skip(1) {
                // A line, a cell of a table, a folder of a path.
                let parts = text.split(['\n', '|', '/', ',', '`']);
                names
                    .lines
                    .extend(parts.chain(text.split("\\n")).map(plain));
            }
        }
        let mut add = |name: &str| {
            names.lines.insert(plain(name));
        };
        for item in argentum_view::market::catalog() {
            for name in [&item.name, &item.publisher, &item.license] {
                add(name);
            }
            for variant in &item.variants {
                add(&variant.name);
                variant.access.iter().for_each(|access| add(&access.what));
            }
        }
        for language in argentum_view::domain::code::LANGUAGES {
            add(language.label);
            add(language.server);
        }
        for preset in argentum_view::domain::UI_PRESETS {
            add(preset.label);
        }
        for provider in argentum_providers::PROVIDER_CATALOG {
            add(provider.label);
        }
        for language in Language::ALL {
            add(language.own_name());
        }
        for font in gpui_platform::current_platform(true)
            .text_system()
            .all_font_names()
        {
            add(&font);
        }
        // The font of the window, the owner of the code, and what reads the same in
        // German: "In {folder}" and the plural of a module.
        for name in [
            "Segoe UI Variable",
            "\u{a9} 2026 AG064",
            "CSV",
            "In tools",
            "Module",
            // Samples that are put together from parts.
            "garden",
            "Tickets",
            "cargo clippy",
            "cargo test",
            "connection",
            "2 waiting for review",
        ] {
            add(name);
        }
        names
    }

    /// Whether a text may be the same in every language.
    fn know(&self, text: &str) -> bool {
        let start = text.strip_suffix('\u{2026}').map(plain);
        let text = plain(text.trim_start_matches(['+', '-']));
        let words = text.split_whitespace().count();
        let sign = |c: char| c.is_ascii_digit() || "/\\._#:$%{}=;".contains(c);
        // The letters in the place of a picture.
        text.chars().count() <= 2
            // A path, a number with its unit, a key: nothing that is read as a sentence.
            || words <= 2 && text.contains(sign)
            || text.split(" of ").all(|part| part.parse::<u32>().is_ok())
            || text.contains(" --")
            || text.starts_with("copy-item ")
            || self.lines.contains(&text)
            || words >= 3 && self.whole.contains(&text)
            || start.is_some_and(|start| {
                start.chars().count() <= 1 || self.lines.iter().any(|line| line.starts_with(&start))
            })
            || text.contains(", ") && text.split(", ").all(|part| self.know(part))
            || text.contains(": ") && text.split(": ").all(|part| self.know(part))
    }
}

/// A text without its marks and the addresses of its links, in one line.
fn plain(text: &str) -> String {
    let parts = text.split("](").enumerate();
    let text: String = parts
        .map(|(ix, part)| match part.split_once(')') {
            Some((_, after)) if ix > 0 => after,
            _ => part,
        })
        .collect();
    let text = text
        .replace("\\\"", "\"")
        .replace("\\\\", "\\")
        .replace("\\\n", " ");
    let text = text.replace(['*', '`', '[', ']', '|'], "");
    let words: Vec<_> = text.split_whitespace().collect();
    words.join(" ").to_lowercase()
}

fn stayed(part: usize, of: usize) {
    let names = Names::gather();
    let english: BTreeSet<String> = written(Language::English, false, part, of)
        .into_iter()
        .flat_map(|(_, lines)| lines)
        .collect();
    let mut wrong = Vec::new();
    for language in [Language::German, Language::Russian] {
        let tag = language.tag();
        let started = written(language, false, part, of);
        for (scene, lines) in &started {
            for text in lines.intersection(&english) {
                // Some words are the same in German.
                if text.contains(char::is_alphabetic) && !say::same(text) && !names.know(text) {
                    wrong.push(format!("{tag}\t{scene} stays English\t{text:?}"));
                }
            }
        }
        for text in say::missed() {
            if !names.know(text) {
                wrong.push(format!("{tag}\thas no translation\t{text:?}"));
            }
        }
        let turned = written(language, true, part, of);
        for ((scene, lines), (_, turned)) in started.iter().zip(&turned) {
            // The words of a message that was sent stay as they were sent.
            let sent = say::look(argentum_view::desk::EXPLAIN);
            for text in lines.difference(turned).filter(|text| *text != sent) {
                wrong.push(format!("{tag}\t{scene} does not turn into\t{text:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} texts:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn part_one() {
    stayed(0, 4);
}

#[test]
fn part_two() {
    stayed(1, 4);
}

#[test]
fn part_three() {
    stayed(2, 4);
}

#[test]
fn part_four() {
    stayed(3, 4);
}

#[test]
fn the_window_speaks_what_is_chosen() {
    let mut desk = Desk::new();
    desk.types("draft");
    desk.page(Place::General);
    desk.click("\u{420}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}");
    assert_eq!(say::language(), Language::Russian);
    assert!(desk.spot("Recent changes").is_none());
    // Back at once, also from a language nobody here reads: every language names itself.
    desk.click("English");
    assert_eq!(say::language(), Language::English);
    desk.spot("Recent changes").expect("the page in English");

    // The agent changes it as well, and the owner can take that back.
    let preferences = argentum_view::domain::UiPreferences {
        language: Some(argentum_view::domain::UiLanguage::German),
        ..Default::default()
    };
    desk.shell(|shell, _, cx| {
        let event = AppEvent::UiPreferencesLoaded {
            preferences: Box::new(preferences),
            source: argentum_view::domain::UiChangeSource::Agent,
            summary: String::new(),
            undo: None,
        };
        shell.hear_one(News::Event(Box::new(event)), cx);
    });
    assert_eq!(say::language(), Language::German);
    desk.spot(say::look("Recent changes"))
        .expect("the page in German");
    assert_eq!(desk.written(), "draft");
}
