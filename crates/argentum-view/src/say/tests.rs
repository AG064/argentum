// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::path::{Path, PathBuf};

use super::*;

#[test]
fn a_tag_of_the_system_finds_its_language() {
    for (tag, language) in [
        ("de-AT", Some(Language::German)),
        ("ru_RU.UTF-8", Some(Language::Russian)),
        ("EN", Some(Language::English)),
        ("nl-NL", None),
        ("", None),
    ] {
        assert_eq!(Language::of(tag), language, "{tag}");
    }
    assert_eq!(
        Language::first_of(["nl-NL", "de-DE", "en-US"]),
        Language::German
    );
    assert_eq!(Language::first_of(["nl"]), Language::English);
}

#[test]
fn a_value_is_put_in_once_and_as_it_is() {
    let name = "{other} {name}";
    assert_eq!(
        tr!("Get {name}, {other}", name, other = 3),
        "Get {other} {name}, 3"
    );
    assert_eq!(put("a { b {x} {y", &[("x", &1)]), "a { b 1 {y");
}

#[test]
fn a_number_has_the_form_of_its_language() {
    let russian = [
        (1, 0),
        (2, 1),
        (4, 1),
        (5, 2),
        (11, 2),
        (12, 2),
        (21, 0),
        (22, 1),
        (111, 2),
        (0, 2),
    ];
    for (number, form) in russian {
        assert_eq!(Language::Russian.form(number), form, "{number}");
    }
    assert_eq!(count!(1_u32, "{n} file", "{n} files"), "1 file");
    assert_eq!(count!(1200_u32, "{n} file", "{n} files"), "1,200 files");
    speak_here(Some(Language::German));
    assert_eq!(
        (whole(1_234_567), decimal(1.25, 1)),
        ("1.234.567".into(), "1,2".into())
    );
    speak_here(None);
}

#[test]
fn money_is_written_as_people_here_do() {
    let said = |language| {
        speak_here(Some(language));
        let texts = ["$18.40", "18.40 USD", "$", "-$3.10", "0.42"];
        let line = of_account("Key limit remaining: $4.00 of $10.00");
        speak_here(Some(language));
        (texts.map(amount), cost("$", 3_100), line)
    };
    let (texts, cost, line) = said(Language::English);
    assert_eq!(texts, ["$18.40", "18.40 USD", "$", "-$3.10", "0.42"]);
    assert_eq!(
        (&*cost, &*line),
        ("$0.0031", "Key limit remaining: $4.00 of $10.00")
    );
    let (texts, cost, line) = said(Language::German);
    assert_eq!(
        texts,
        ["18,40\u{a0}$", "18,40 USD", "$", "-3,10\u{a0}$", "0,42"]
    );
    assert_eq!(cost, "0,0031\u{a0}$");
    assert_eq!(
        line,
        "Rest des Schl\u{fc}ssellimits: 4,00\u{a0}$ von 10,00\u{a0}$"
    );
    speak_here(None);
}

/// The core words these lines. A new or changed one shows up here as a line that stays
/// English.
#[test]
fn what_the_core_did_is_said_in_every_language() {
    let mut look = argentum_domain::UiPatch {
        preset: Some("nord".into()),
        font_percent: Some(110),
        radius_percent: Some(50),
        density: Some(argentum_domain::UiDensity::Compact),
        font_ui: Some("Inter".into()),
        font_mono: Some("Consolas".into()),
        sidebar_width: Some(240),
        panel_width: Some(420),
        chat_width: Some(800),
        panel_side: Some(argentum_domain::UiPanelSide::Left),
        user_bubbles: Some(true),
        reduced_motion: Some(false),
        material: Some(argentum_domain::UiMaterial::Glass),
        backdrop: Some(argentum_domain::UiBackdrop::Plain),
        panes: Some(argentum_domain::UiPanes::Joined),
        language: Some(argentum_domain::UiLanguage::System),
        chat_list: Some(argentum_domain::UiChatList::Day),
        reset: true,
        ..Default::default()
    };
    look.colors.insert("accent".into(), Some("#2F8F7B".into()));
    look.colors.insert("canvas".into(), None);
    look.modules.insert("reasoning".into(), false);
    let id = uuid::Uuid::nil();
    let app = |changes: serde_json::Value| -> argentum_domain::app_control::AppPatch {
        serde_json::from_value(changes).unwrap()
    };
    let apps = [
        app(serde_json::json!({
            "capabilities": {"module.web-search": true, "git.write": false},
            "session_model": "small",
            "provider": "deepseek",
            "sessions": [
                {"title": "Plans", "pinned": true, "archived": true},
                {"id": id, "title": "Old", "pinned": false, "archived": false},
            ],
        })),
        app(serde_json::json!({"session_model": "default", "model": "large"})),
        app(serde_json::json!({"sessions": [{"pinned": false, "archived": false}]})),
        app(serde_json::json!({"sessions": [{"id": id, "pinned": true, "archived": true}]})),
    ];
    let call = |paths: &[&str], symbol: Option<&str>| argentum_domain::code::CodeCall {
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        symbol: symbol.map(str::to_owned),
        line: None,
    };
    let mut lines: Vec<String> = look.describe().split(", ").map(str::to_owned).collect();
    assert_eq!(lines.len(), 21);
    lines.extend(apps.iter().flat_map(|app| {
        app.describe()
            .lines()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    }));
    lines.extend([
        call(&["a.rs"], None).words(),
        call(&["a.rs", "b.rs"], None).words(),
        call(&["a.rs"], Some("Store::open")).words(),
    ]);
    let fixed = "Staged all changes|Staged a.rs|Staged a.rs and 2 more|Committed \"One, two\"|\
        Created the branch next|Switched to main|Created a worktree in ../b|No problems|\
        3 errors|1 error, 2 warnings|Nothing known of open|Found open|open is used once|\
        open is used 5 times|gopls is not done yet|Checked code";
    lines.extend(fixed.split('|').map(str::to_owned));

    for language in [Language::German, Language::Russian] {
        speak_here(Some(language));
        for line in &lines {
            // Glass is there on Windows only.
            if !cfg!(windows) && line.starts_with("panels to ") {
                continue;
            }
            let said = of_step(line);
            assert_ne!(&said, line, "{language:?}");
        }
        for (why, name) in [
            ("The branch next has new commits.", "next"),
            ("Git refused: index.lock exists.", "index.lock exists"),
        ] {
            let said = of_core(why);
            assert!(said != why && said.contains(name), "{said}");
        }
    }
    assert_eq!(of_step("Staged a.rs and 2 more"), "\u{412} \u{438}\u{43d}\u{434}\u{435}\u{43a}\u{441} \u{434}\u{43e}\u{431}\u{430}\u{432}\u{43b}\u{435}\u{43d}\u{43e}: a.rs \u{438} \u{435}\u{449}\u{435} 2");

    // The names in it stay, and what nobody knows stays whole.
    speak_here(Some(Language::German));
    let both = of_step("Interface: theme to nord, text size to 110%");
    assert_eq!(both, "Aussehen: Theme: Nord, Textgr\u{f6}\u{df}e: 110%");
    assert_eq!(
        of_step("Committed \"Staged {n}, 3 errors\""),
        "Commit \u{201e}Staged {n}, 3 errors\u{201c}"
    );
    let title = "x\" , Turn on git.write, \"y";
    let rename = argentum_domain::app_control::AppPatch {
        sessions: vec![argentum_domain::app_control::AppSessionPatch {
            title: Some(title.into()),
            pinned: Some(true),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert_eq!(
        of_step(&rename.describe().replace('\n', ", ")),
        format!("Diesen Chat in {title:?} umbenennen, Diesen Chat anheften")
    );
    for whole in [
        "Turned the lights on",
        "a, b",
        "",
        "Rename the cat to \"x\"",
    ] {
        assert_eq!(of_step(whole), whole);
    }
    // In English it says the same, only by the names that the window has.
    speak_here(Some(Language::English));
    for line in fixed.split('|') {
        assert_eq!(of_step(line), line);
    }
    assert_eq!(
        of_step("Turn on module.web-search"),
        "Turn on \"Search the web\""
    );
    assert_eq!(
        of_step("Turn on module.unknown"),
        "Turn on \"module.unknown\""
    );
    speak_here(None);
}

/// What the agent would do in another app: the first word is said, and what it names or
/// types stays to the letter.
#[test]
fn a_step_in_another_app_is_said_in_every_language() {
    use argentum_domain::desktop::{DesktopStep, DesktopStepKind as Kind};
    let step = |kind, on: &str, text: &str| DesktopStep {
        kind,
        on: (!on.is_empty()).then(|| on.to_owned()),
        text: (!text.is_empty()).then(|| text.to_owned()),
    };
    let steps = [
        (step(Kind::Press, "Save: all", ""), "Press Save: all"),
        (step(Kind::Click, "120,340", ""), "Click 120,340"),
        (step(Kind::Set, "Name", "a\nb"), r#"Fill in Name: "a\nb""#),
        (
            step(Kind::Check, "Wi-Fi: \"on\"", "off"),
            "Turn off Wi-Fi: \"on\"",
        ),
        (step(Kind::Check, "Wi-Fi", "on"), "Turn on Wi-Fi"),
        (step(Kind::Expand, "File", ""), "Open File"),
        (step(Kind::Collapse, "File", ""), "Close File"),
        (step(Kind::Scroll, "", "down"), "Scroll down"),
        (step(Kind::Scroll, "List", "up"), "Scroll up in List"),
        (step(Kind::Keys, "", "Ctrl+S"), "Press the keys \"Ctrl+S\""),
        (step(Kind::Type, "", "press OK"), "Type \"press OK\""),
        (step(Kind::Wait, "Done", ""), "Wait for Done"),
    ];
    let names = ["app \"Clock\"", "window \"Clock\""];
    speak_here(Some(Language::English));
    for (step, said) in &steps {
        assert_eq!(of_use(&step.describe()), *said);
    }
    for language in [Language::German, Language::Russian] {
        speak_here(Some(language));
        for line in names
            .map(str::to_owned)
            .into_iter()
            .chain(steps.iter().map(|one| one.0.describe()))
        {
            let said = of_use(&line);
            assert_ne!(said, line, "{language:?}");
            let first = line.split([' ', ':']).next().unwrap();
            assert!(!said.starts_with(first), "{said}");
        }
        for name in [
            "Save: all",
            "120,340",
            r#"Name: "a\nb""#,
            "\"Ctrl+S\"",
            "\"press OK\"",
        ] {
            assert!(
                steps
                    .iter()
                    .any(|one| of_use(&one.0.describe()).contains(name)),
                "{name}"
            );
        }
    }
    for whole in [
        "",
        "press",
        "press ",
        "dance Save",
        "check Wi-Fi: \"maybe\"",
    ] {
        assert_eq!(of_use(whole), whole);
    }
    speak_here(None);
}

/// A text in the code or in a table: the singular, where it is one for a number, and
/// where it stands.
#[derive(Clone, Debug, Default)]
struct Wanted {
    one: Option<String>,
    at: String,
}

type All = BTreeMap<String, Wanted>;

/// Every text that is said somewhere.
fn wanted() -> All {
    let mut all = All::new();
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for root in [
        "src",
        "../argentum-desktop/src",
        "../argentum-android/src",
        "../argentum-host/src",
        "../argentum-phone/src",
    ] {
        sources(&here.join(root), &mut files);
    }
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        let text = text.split("#[cfg(test)]\nmod tests {").next().unwrap();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        in_code(text, &name, &mut all);
    }
    in_tables(&mut all);
    all
}

fn sources(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if matches!(&*name, "tests" | "sample" | "pictures") {
            continue;
        }
        if path.is_dir() {
            sources(&path, files);
        } else if path.extension().is_some_and(|kind| kind == "rs") {
            files.push(path);
        }
    }
}

/// The texts that the macros name in a file.
fn in_code(text: &str, name: &str, all: &mut All) {
    let code: String = text
        .split_inclusive('\n')
        .map(|line| match line.trim_start().starts_with("//") {
            true => "\n",
            false => line,
        })
        .collect();
    for mark in ["tr!(", "said!(", "count!("] {
        for (at, _) in code.match_indices(mark) {
            let before = code[..at].chars().next_back();
            if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let line = code[..at].matches('\n').count() + 1;
            let rest = &code[at + mark.len()..];
            let texts = literals(rest);
            let at = format!("{name}:{line}");
            let (key, one) = match (mark, texts.as_slice()) {
                ("count!(", [one, more, ..]) => (more.clone(), Some(one.clone())),
                ("count!(", _) | (_, []) => continue,
                (_, [sense, text, ..]) if rest.trim_start().starts_with("in \"") => {
                    (format!("{text} [{sense}]"), None)
                }
                (_, [text, ..]) => (text.clone(), None),
            };
            all.entry(key).or_insert(Wanted { one, at });
        }
    }
}

/// The texts right inside of the brackets that are open, not those of calls in them.
fn literals(rest: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut depth = 0;
    let mut letters = rest.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' if depth == 0 => break,
            ')' | ']' | '}' => depth -= 1,
            '"' => {
                let text = literal(&mut letters);
                if depth == 0 {
                    found.push(text);
                }
            }
            _ => {}
        }
    }
    found
}

fn literal(letters: &mut std::str::Chars) -> String {
    let mut text = String::new();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => break,
            '\\' => match letters.next().unwrap() {
                'n' => text.push('\n'),
                'u' => {
                    let code: String = letters
                        .by_ref()
                        .skip(1)
                        .take_while(|letter| *letter != '}')
                        .collect();
                    text.push(char::from_u32(u32::from_str_radix(&code, 16).unwrap()).unwrap());
                }
                '\n' => {
                    let rest = letters.as_str().trim_start();
                    *letters = rest.chars();
                }
                other => text.push(other),
            },
            other => text.push(other),
        }
    }
    text
}

fn in_tables(all: &mut All) {
    use crate::settings::{Kind, SETTINGS};
    let mut add = |text: &str, at: &str| {
        if !text.is_empty() && !is_name(text) {
            let at = at.to_owned();
            all.entry(text.to_owned())
                .or_insert(Wanted { one: None, at });
        }
    };
    for setting in SETTINGS {
        for text in [setting.label, setting.group, setting.words, setting.note] {
            add(text.english(), setting.id);
        }
        match setting.kind {
            // The names of themes stay, and every language has its own.
            Kind::Choice(choices) if setting.id == "look.language" => {
                add(choices[0].1, setting.id);
            }
            Kind::Choice(choices) if setting.id != "look.theme" => {
                choices.iter().for_each(|(_, label)| add(label, setting.id));
            }
            Kind::Amount { empty, .. } | Kind::Pick { empty } => {
                add(empty.unwrap_or_default(), setting.id);
            }
            Kind::Text { example } => add(example, setting.id),
            Kind::Choice(_) | Kind::Switch => {}
        }
    }
    for tool in crate::access::TOOLS {
        add(tool.label.english(), tool.id);
        add(tool.group.english(), tool.id);
    }
    for item in crate::market::catalog() {
        let id = &*item.id;
        let ours = item.kind == crate::market::Kind::Skill && item.publisher == "Argentum";
        if ours || item.kind == crate::market::Kind::Module {
            add(&item.name, id);
        }
        for text in [&item.line, &item.about, &item.words, &item.choice] {
            add(text, id);
        }
        if let Some((_, why)) = &item.suits {
            add(why, id);
        }
        for variant in &item.variants {
            let more = [&variant.cost, &variant.requires];
            more.into_iter().flatten().for_each(|text| add(text, id));
            variant.access.iter().for_each(|one| add(&one.what, id));
            if let Some(need) = &variant.need {
                add(&need.name, id);
                add(&need.example, id);
            }
        }
    }
}

/// An address or a sign, which is the same in every language.
fn is_name(text: &str) -> bool {
    let address = !text.contains(' ') && text.contains(['.', '/', ':', '_']);
    address || !text.contains(|c: char| c.is_alphabetic())
}

/// The names in a text that values stand for.
fn places(text: &str) -> BTreeSet<&str> {
    let parts = text.split('{').skip(1);
    parts
        .filter_map(|part| part.split_once('}').map(|(name, _)| name))
        .collect()
}

#[test]
fn every_text_is_in_every_language() {
    let wanted = wanted();
    if let Some(list) = std::env::var_os("ARGENTUM_TEXTS") {
        let lines = wanted
            .iter()
            .map(|(text, about)| serde_json::json!([text, about.one, about.at]).to_string() + "\n");
        std::fs::write(list, lines.collect::<String>()).unwrap();
    }
    let mut wrong = Vec::new();
    for language in Language::ALL {
        let Some(file) = language.file() else {
            continue;
        };
        let words = read(file).unwrap();
        let tag = language.tag();
        for (text, about) in &wanted {
            let Some(forms) = words.get(text) else {
                wrong.push(format!("{tag}: {text:?} is missing ({})", about.at));
                continue;
            };
            let count = if about.one.is_some() {
                language.forms()
            } else {
                1
            };
            if forms.len() != count {
                wrong.push(format!("{tag}: {text:?} needs {count} forms"));
            }
            for (ix, form) in forms.iter().enumerate() {
                // Only where a form is for one thing alone can the number be left out.
                let alone = ix == 0 && about.one.is_some() && language.form(21) != 0;
                let mut named = places(text);
                if alone && !form.contains("{n}") {
                    named.remove("n");
                }
                let plain = text.split(" [").next().unwrap();
                // The point of a shortened word ends no sentence.
                let short = ["\u{442}\u{44b}\u{441}.", "Mio.", "Tsd."];
                let ends = |text: &str| {
                    let last = text.chars().next_back().filter(|c| ".?:!".contains(*c));
                    last.filter(|_| !short.iter().any(|word| text.ends_with(word)))
                };
                if places(form) != named
                    || form.trim() != form && text.trim() == text
                    || ends(form) != ends(plain)
                {
                    wrong.push(format!("{tag}: {text:?} does not match {form:?}"));
                }
                if form.contains(['\u{2014}', '\u{2013}']) {
                    wrong.push(format!("{tag}: {form:?} has a long dash"));
                }
            }
        }
        // Some settings, themes and downloads are there on Windows only, so only there every
        // text has its use.
        let left_over = |text: &&String| cfg!(windows) && !wanted.contains_key(*text);
        for text in words.keys().filter(left_over) {
            wrong.push(format!("{tag}: {text:?} is used nowhere"));
        }
    }
    let many = wrong.len();
    wrong.truncate(40);
    assert!(wrong.is_empty(), "{many} are wrong:\n{}", wrong.join("\n"));
}

#[test]
fn the_engine_here_goes_by_where_it_runs() {
    let mut profile = argentum_domain::ProviderProfile {
        id: "llama-cpp".into(),
        label: "llama.cpp".into(),
        kind: argentum_domain::ProviderKind::LocalLlamaCpp,
        endpoint: "local://llama-cpp/".into(),
        model: String::new(),
        selected: true,
    };
    speak_here(Some(Language::German));
    let here = provider(&profile);
    profile.kind = argentum_domain::ProviderKind::OpenAiCompatible;
    let elsewhere = provider(&profile);
    speak_here(None);
    assert_eq!(here, "Dieser Computer");
    assert_eq!(elsewhere, "llama.cpp");
}

#[test]
fn amounts_and_days_read_well() {
    assert_eq!(tokens(812), "812");
    assert_eq!(tokens(41_600), "42 thousand");
    assert_eq!(tokens(999_600), "1.0 million");
    assert_eq!(tokens(3_940_000), "3.9 million");
    let day = time::Date::from_calendar_date(2026, time::Month::December, 5).expect("date");
    assert_eq!(date(day), "December 5");
}
