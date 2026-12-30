// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Presses everything there is. A button that does nothing is a mistake.

use super::*;

/// One press: where, on what, and how. The samples give new names to things each time,
/// so a way is a list of places and not of names.
struct Step {
    on: &'static str,
    id: String,
    input: Value,
}

/// What can be pressed on a page or a list.
fn presses(on: &'static str, page: &Value) -> Vec<Step> {
    let step = |id: &Value, input: Value| Step {
        on,
        id: id.as_str().unwrap_or_default().to_owned(),
        input,
    };
    let mut all = Vec::new();
    for row in rows(page) {
        let id = &row["id"];
        let kind = row["kind"].as_str().expect("a kind");
        // The screen draws a button at the end of these rows only.
        let ends = [
            "switch", "choice", "slider", "text", "open", "fact", "words",
        ];
        assert!(
            row["more"].is_null() || ends.contains(&kind),
            "nobody sees the button: {row}"
        );
        match kind {
            "switch" => all.push(step(id, json!({ "on": !row["on"].as_bool().unwrap() }))),
            "choice" => {
                let count = row["options"].as_array().map_or(0, Vec::len);
                let now = row["chosen"].as_u64().unwrap_or(0) as usize;
                if count > 1 {
                    all.push(step(id, json!({ "number": (now + 1) % count })));
                }
            }
            "slider" => {
                let place = |name: &str| row[name].as_i64().unwrap();
                let (min, now) = (place("min"), place("now"));
                let to = if now == min { min + place("step") } else { min };
                all.push(step(id, json!({ "number": to })));
            }
            "stepper" => all.push(step(id, json!({ "number": 1 }))),
            // What is chosen already may stay as it is.
            "open" if row["chosen"] == true => {}
            "open" => all.push(step(id, json!("press"))),
            // One theme alone is a picture of it.
            "themes" if row["all"].as_array().map_or(0, Vec::len) < 2 => {}
            "themes" => {
                let now = row["chosen"].as_u64().unwrap_or(0) as usize;
                all.push(step(id, json!({ "number": usize::from(now == 0) })));
            }
            "color" => all.push(step(id, json!({ "is": "#123456" }))),
            // A key is never shown, so nobody sees that it was typed.
            "text" if row["secret"] == true => {}
            "text" => all.push(step(id, json!({ "is": "7" }))),
            _ => {}
        }
        let own = row["all"].as_array().into_iter().flatten();
        for press in own.chain(row.get("more")) {
            if press["id"].is_string() {
                all.push(step(&press["id"], json!("press")));
            }
        }
    }
    for press in page["foot"].as_array().into_iter().flatten() {
        all.push(step(&press["id"], json!("press")));
    }
    all
}

/// What is on top, and whether it is a page or a list from below.
fn top(rig: &Rig) -> (&'static str, Value) {
    match rig.part("sheet") {
        Value::Null => ("page", rig.page()),
        sheet => ("sheet", sheet),
    }
}

/// Goes a way again, and says what was pressed.
fn walk(from: impl Fn() -> Rig, path: &[usize]) -> (Rig, String) {
    let mut rig = from();
    let mut names = Vec::new();
    for at in path {
        let (on, open) = top(&rig);
        let all = presses(on, &open);
        let step = &all[*at];
        rig.press(step.on, &step.id, &step.input);
        names.push(step.id.clone());
    }
    (rig, names.join(" > "))
}

/// Presses everything that can be reached from here and says what does nothing.
fn crawl(from: impl Fn() -> Rig, seen: &mut BTreeSet<String>) -> Vec<String> {
    let mut dead = Vec::new();
    let mut waits = VecDeque::from([Vec::<usize>::new()]);
    while let Some(path) = waits.pop_front() {
        let (rig, way) = walk(&from, &path);
        let (on, open) = top(&rig);
        if open.is_null() {
            continue;
        }
        let name = format!("{on} {}", open["name"].as_str().expect("a name"));
        if !seen.insert(name.clone()) {
            continue;
        }
        let ids: Vec<_> = rows(&open)
            .iter()
            .map(|row| row["id"].as_str().unwrap_or_default().to_owned())
            .collect();
        let once: BTreeSet<_> = ids.iter().collect();
        if once.len() != ids.len() {
            dead.push(format!("{name}: two rows have one name in {ids:?}"));
        }
        for at in 0..presses(on, &open).len() {
            let (mut rig, _) = walk(&from, &path);
            let (on, open) = top(&rig);
            let step = &presses(on, &open)[at];
            let (before, sent) = (rig.all(), rig.sent.len());
            rig.press(step.on, &step.id, &step.input);
            if rig.all() == before && rig.sent.len() == sent {
                dead.push(format!("{name}: {} does nothing ({way})", step.id));
            }
            if path.len() < 4 {
                let mut next = path.clone();
                next.push(at);
                waits.push_back(next);
            }
        }
    }
    dead
}

fn is_whole(dead: Vec<String>) {
    assert!(dead.is_empty(), "{}", dead.join("\n"));
}

#[test]
fn every_row_of_the_settings_does_something() {
    let mut seen = BTreeSet::new();
    let mut dead = Vec::new();
    // The samples take the voice modules from the machine the tests run on.
    let here = |place: &Place| cfg!(windows) || *place != Place::Voice;
    for place in settings::PLACES.into_iter().filter(here) {
        let from = || {
            let mut rig = Rig::new();
            rig.go(place);
            rig
        };
        let page = from().page();
        assert!(page["title"].is_string(), "{place:?} has no page");
        dead.extend(crawl(from, &mut seen));
    }
    eprintln!("{} pages and lists", seen.len());
    is_whole(dead);
}

/// Opens something as the drawer or the message box does.
fn show(what: &'static str) -> impl Fn() -> Rig {
    move || {
        let mut rig = Rig::new();
        rig.act(json!({ "do": "show", "what": what }));
        rig
    }
}

#[test]
fn everything_beside_the_chat_does_something() {
    let mut seen = BTreeSet::new();
    let mut dead = Vec::new();
    for what in [
        "settings", "search", "add", "models", "modes", "panel", "menu",
    ] {
        assert!(!top(&show(what)()).1.is_null(), "{what} opens nothing");
        dead.extend(crawl(show(what), &mut seen));
    }
    is_whole(dead);
}

#[test]
fn everything_in_the_marketplace_does_something() {
    let mut seen = BTreeSet::new();
    is_whole(crawl(show("market"), &mut seen));
    // Every kind of item was looked at, not only the list.
    assert!(seen.len() > 20, "{seen:?}");
}

#[test]
fn every_tab_of_the_panel_does_something() {
    let mut dead = Vec::new();
    let tabs = show("panel")().phone.tabs().len();
    assert!(tabs >= 4);
    for tab in 0..tabs {
        let from = || {
            let mut rig = show("panel")();
            rig.press("page", "tab", &json!({ "number": tab }));
            rig
        };
        dead.extend(crawl(from, &mut BTreeSet::new()));
    }
    is_whole(dead);
}

#[test]
fn a_first_start_can_be_gone_through() {
    let mut rig = Rig::with(Stage::never_used(UiPreferences::default()));
    let mut names = Vec::new();
    for _ in 0..12 {
        let page = rig.page();
        if page.is_null() || !page["name"].as_str().unwrap().starts_with("first") {
            break;
        }
        names.push(page["name"].as_str().unwrap().to_owned());
        let foot = page["foot"].as_array().cloned().unwrap_or_default();
        let on = foot.iter().find(|press| press["tone"] == "main");
        let on = on
            .or(foot.last())
            .unwrap_or_else(|| panic!("no way on: {page:#}"));
        rig.press("page", on["id"].as_str().unwrap(), &json!("press"));
    }
    eprintln!("{names:?}");
    assert!(names.len() >= 3, "{names:?}");
    assert!(rig.page().is_null(), "{:#}", rig.page());
}
