// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The page "Every setting" of the documentation is written from the list of settings, so
//! it cannot fall behind. When this fails, write the page again:
//! `ARGENTUM_WRITE_DOCS=1 cargo test -p argentum-view --test settings_page`.

use std::{fmt::Write, fs, path::Path};

use argentum_view::{
    domain::UI_PRESETS,
    market::catalog,
    settings::{find, Kind, Place, Setting, Value, GIT, SETTINGS},
};

const START: &str = "# Every setting

<!-- Written by crates/argentum-view/tests/settings_page.rs. Do not edit it by hand. -->

`Ctrl ,` opens the settings, and the search there finds each of these by its name. Most
can also be changed by the agent when you ask for it. Every change is listed with **Undo**
in **Settings > General > Recent changes**.

Lists that you fill yourself are described in the guides: [providers](providers.md),
[local models](local-models.md), [permissions](policy-and-approvals.md),
[paired devices](pairing.md) and [widgets](widgets.md).
";

/// The way to a page, such as "Appearance > What is shown".
fn way(place: Place) -> String {
    match place.parent() {
        Some(parent) => format!("{} > {}", parent.label(), place.label()),
        None => place.label().to_owned(),
    }
}

/// What can be chosen.
fn choices(setting: &Setting) -> String {
    match setting.kind {
        Kind::Switch => "On, Off".into(),
        Kind::Choice(_) if setting.id == "look.theme" => {
            format!("One of {} [themes](themes.md)", UI_PRESETS.len())
        }
        Kind::Choice(all) => {
            let names: Vec<_> = all.iter().map(|(_, name)| *name).collect();
            names.join(", ")
        }
        Kind::Amount { min, max, .. } => {
            let show = |amount| setting.show(&Value::Amount(Some(amount)));
            format!("{} to {}", show(min), show(max))
        }
        Kind::Pick { .. } if setting.is_font() => "A font on your computer".into(),
        Kind::Pick { .. } if setting.is_model() => "One of your models".into(),
        Kind::Pick { .. } => "One of the voices of this computer".into(),
        Kind::Text { .. } => match setting.id {
            "usage.currency" => "A sign, such as $",
            "models.images" => "Names of models",
            "web.search-address" => "An address",
            id if id.starts_with("local.") => "A number",
            id => panic!("say what is written into {id}"),
        }
        .into(),
    }
}

/// What has to be there before the setting shows.
fn needs(setting: &Setting) -> Option<String> {
    let needs = setting.needs?;
    if needs == GIT {
        return Some("In a Git repository".into());
    }
    if let Some(switch) = find(needs) {
        return Some(format!("While {} is on", switch.label.now()));
    }
    let id = needs.split('/').next()?;
    let item = catalog().into_iter().find(|item| item.id == id);
    let item = item.unwrap_or_else(|| panic!("{} needs {needs}", setting.id));
    Some(format!("With {} from the Marketplace", item.name))
}

fn page() -> String {
    let mut page = START.to_owned();
    let places = Place::PAGES.into_iter().flat_map(|page| {
        let inside = Place::INSIDE.into_iter();
        std::iter::once(page).chain(inside.filter(move |place| place.parent() == Some(page)))
    });
    for place in places {
        let here: Vec<_> = SETTINGS.iter().filter(|one| one.place == place).collect();
        if here.is_empty() {
            continue;
        }
        write!(page, "\n## {}\n\n", way(place)).unwrap();
        page.push_str("| Setting | What you can choose | At first |\n| --- | --- | --- |\n");
        for setting in here {
            let (group, label) = (setting.group.now(), setting.label.now());
            let name = if group.is_empty() || group == label {
                label.to_owned()
            } else {
                format!("{group}: {label}")
            };
            let more = [Some(setting.note.now().to_owned()), needs(setting)];
            let more: String = more
                .into_iter()
                .flatten()
                .filter(|text| !text.is_empty())
                .map(|text| format!(". {text}"))
                .collect();
            let first = match setting.id {
                "voice.name" => "The voice of the system".into(),
                _ => setting.show(&setting.default()),
            };
            writeln!(page, "| {name} | {}{more} | {first} |", choices(setting)).unwrap();
        }
    }
    page
}

#[test]
fn the_page_has_every_setting_as_it_is() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let file = root.join("docs/site/src/settings.md");
    let page = page();
    if std::env::var_os("ARGENTUM_WRITE_DOCS").is_some() {
        fs::write(&file, &page).expect("written");
    }
    let there = fs::read_to_string(&file).unwrap_or_default();
    assert!(
        there.replace("\r\n", "\n") == page,
        "docs/site/src/settings.md is not up to date. The first lines of this file say how to write it again."
    );
}
