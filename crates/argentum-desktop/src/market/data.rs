// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is here until the window is connected to the runtime. The items themselves are
//! the real list.

use argentum_view::market::{
    Area, By, ENGINE, EXTENSIONS, Entry, Fits, Item, Release, Shelf, Sign, Text, Variant, catalog,
};

/// What the open project shows about itself.
pub const SIGNS: [Sign; 2] = [Sign::GitHub, Sign::Browser];

pub fn shelf() -> Shelf {
    let mut shelf = Shelf::new(catalog());
    let here = |shelf: &mut Shelf, id: &str, variant: &str, on: bool| {
        let got = shelf.get(id, variant, By::Owner);
        debug_assert_eq!(got, Ok(()), "{id}");
        shelf.arrived(id, u64::MAX);
        if on && let Some(review) = shelf.review(id, variant) {
            let on = shelf.turn_on(&review, true, By::Owner);
            debug_assert_eq!(on, Ok(()), "{id}");
        }
    };
    for (id, variant, on) in [
        ("module.web-search", "searxng", true),
        ("module.web-fetch", "built-in", true),
        ("module.voice-input", "built-in", true),
        ("module.read-aloud", "built-in", true),
        ("module.images", "built-in", true),
        (ENGINE, "vulkan-x64", true),
        (EXTENSIONS, "built-in", true),
        ("server.context7", "remote", true),
        ("server.postgres", "pypi", false),
        ("skill.frontend-design", "folder", true),
        ("skill.webapp-testing", "folder", true),
        ("model.qwen3-coder-next", "UD-Q2_K_XL", false),
        ("model.gemma-4-12b", "Q4_K_M", false),
        ("theme.nord", "colors", false),
    ] {
        here(&mut shelf, id, variant, on);
    }
    // Two newer versions. The second one can do more than the one that is here.
    let newer = |shelf: &Shelf, id: &str, version: &'static str| {
        let item = shelf.find(id)?;
        let variant = shelf.chosen(item);
        Some(Release {
            version: version.into(),
            bytes: variant.bytes,
            access: variant.access.clone(),
        })
    };
    if let Some(release) = newer(&shelf, "skill.frontend-design", "8d1c0e2") {
        shelf.offer("skill.frontend-design", release);
    }
    if let Some(mut release) = newer(&shelf, "skill.webapp-testing", "8d1c0e2") {
        release.access.push(Entry {
            area: Area::Sites,
            what: "localhost, on any port".into(),
            asks: true,
        });
        shelf.offer("skill.webapp-testing", release);
    }
    shelf
}

/// Two files of Hugging Face, as a search there lists them.
pub fn found() -> Vec<Item> {
    let model = |id: &'static str,
                 mark: &'static str,
                 name: &'static str,
                 publisher: &'static str,
                 license: &'static str,
                 source: &'static str,
                 files: &[(&'static str, u64, &'static str, Fits)]| {
        let text = Text::Borrowed;
        Item {
            id: text(id),
            kind: argentum_view::market::Kind::Model,
            name: text(name),
            line: text(publisher.split(' ').next().unwrap_or_default()),
            about: text(""),
            mark: text(mark),
            publisher: text(publisher),
            license: text(license),
            source: Some(text(source)),
            words: text("openai mistral gguf code"),
            choice: text("Size"),
            variants: files
                .iter()
                .map(|(name, bytes, sum, fits)| Variant {
                    id: text(name),
                    name: text(name),
                    bytes: Some(*bytes),
                    sha256: Some(text(sum)),
                    fits: Some(*fits),
                    ..Variant::default()
                })
                .collect(),
            parent: Some(text(ENGINE)),
            suits: None,
            colors: None,
            own: false,
            found: true,
        }
    };
    vec![
        model(
            "found.gpt-oss-20b",
            "Go",
            "gpt-oss-20b",
            "unsloth on Hugging Face",
            "Apache-2.0",
            "https://huggingface.co/unsloth/gpt-oss-20b-GGUF",
            &[
                (
                    "Q3_K_M",
                    11_506_103_488,
                    "bc02b57e05cfef36b1f6f4a952666a76b26838f8cf431412cb0cd19f41cf8040",
                    Fits::Split,
                ),
                (
                    "Q4_K_M",
                    11_624_759_488,
                    "c27536640e410032865dc68781d80a08b98f8db5e93575919af8ccc0568aeb4f",
                    Fits::Split,
                ),
                (
                    "Q8_0",
                    12_109_567_168,
                    "bcd455d4034ec02f71a875b46cb17df44a97911d7258291973be4d21f98329f3",
                    Fits::Split,
                ),
            ],
        ),
        model(
            "found.devstral-small-2-24b",
            "De",
            "Devstral Small 2 24B",
            "unsloth on Hugging Face",
            "Other, see the page",
            "https://huggingface.co/unsloth/Devstral-Small-2-24B-Instruct-2512-GGUF",
            &[
                (
                    "Q3_K_M",
                    11_474_619_552,
                    "53466aa3e486e6f0068c2593d12aeb15fb079c1dfe443ab922c468c39761bd16",
                    Fits::Split,
                ),
                (
                    "Q4_K_M",
                    14_334_446_752,
                    "d14ba9edee1bb4c4996a726deb81e49ae81800a3216f0774634238c380aee496",
                    Fits::Split,
                ),
            ],
        ),
    ]
}
