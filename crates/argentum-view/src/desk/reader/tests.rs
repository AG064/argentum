// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::AppEvent;

use super::*;
use crate::{desk::tests::Stage, turn::Step};

fn block(kind: BrowserBlockKind, text: &str) -> BrowserBlock {
    BrowserBlock {
        kind,
        markdown: text.into(),
        text: text.into(),
    }
}

fn page(asked: &str, blocks: Vec<BrowserBlock>) -> BrowserPage {
    BrowserPage {
        state: BrowserPageState::Ready,
        message: String::new(),
        url: format!("https://{asked}/"),
        asked: asked.into(),
        title: "A page".into(),
        blocks,
        truncated: false,
    }
}

fn text(asked: &str) -> BrowserPage {
    page(asked, vec![block(BrowserBlockKind::Paragraph, asked)])
}

fn open() -> Stage {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.workspace(Some(chat));
    stage.desk.out.clear();
    stage
}

fn asked(desk: &mut Desk) -> Vec<String> {
    let out = std::mem::take(&mut desk.out).into_iter();
    out.filter_map(|order| match order {
        Order::App(AppCommand::BrowserNavigate { url }) => Some(url),
        _ => None,
    })
    .collect()
}

/// The text of a sheet as it is drawn.
fn written(sheet: &Sheet) -> String {
    let parts = sheet.parts().iter();
    let said = parts.map(
        |turn| match &turn.steps()[turn.answer().expect("a part")].1 {
            Step::Said { text, .. } => turn.read(text),
            other => panic!("{other:?}"),
        },
    );
    said.collect::<Vec<_>>().join("\n\n")
}

#[test]
fn pages_are_gone_through_without_asking_again() {
    let mut stage = open();
    stage.desk.read_page("  ");
    assert!(asked(&mut stage.desk).is_empty());
    for name in ["one", "two", "three"] {
        stage.desk.read_page(name);
        assert_eq!(stage.desk.reader().address(), name);
        assert!(stage.desk.reader().loads());
        stage.event(AppEvent::BrowserPageLoaded(text(name)));
        assert!(stage.desk.reader_mut().take_fresh());
    }
    assert_eq!(asked(&mut stage.desk), ["one", "two", "three"]);
    stage.desk.turn_page(true);
    stage.desk.turn_page(true);
    stage.desk.turn_page(true);
    assert_eq!(stage.desk.reader().address(), "https://one/");
    assert!(!stage.desk.reader().can_go(true));
    stage.desk.turn_page(false);
    assert_eq!(stage.desk.reader().address(), "https://two/");
    assert!(asked(&mut stage.desk).is_empty());

    // The same page again keeps the way forward, another one ends it.
    stage.desk.read_page_again();
    assert_eq!(asked(&mut stage.desk), ["https://two/"]);
    let mut again = text("https://two/");
    again.url = "https://two/".into();
    stage.event(AppEvent::BrowserPageLoaded(again));
    assert!(stage.desk.reader().can_go(false));
    stage.desk.read_page("four");
    stage.event(AppEvent::BrowserPageLoaded(text("four")));
    assert!(!stage.desk.reader().can_go(false));
    stage.desk.turn_page(true);
    assert_eq!(stage.desk.reader().address(), "https://two/");
}

#[test]
fn what_nobody_waits_for_is_dropped() {
    let mut stage = open();
    stage.desk.read_page("slow");
    stage.desk.read_page("quick");
    stage.event(AppEvent::BrowserPageLoaded(text("slow")));
    assert!(stage.desk.reader().sheet().is_none() && stage.desk.reader().loads());
    stage.event(AppEvent::BrowserPageLoaded(text("quick")));
    assert_eq!(stage.desk.reader().address(), "https://quick/");

    stage.desk.read_page("later");
    stage.desk.stop_page();
    stage.event(AppEvent::BrowserPageLoaded(text("later")));
    assert_eq!(stage.desk.reader().address(), "https://quick/");
}

#[test]
fn a_page_that_did_not_load_makes_room_for_the_next() {
    let mut stage = open();
    stage.desk.read_page("one");
    stage.event(AppEvent::BrowserPageLoaded(text("one")));
    stage.desk.read_page("gone");
    stage.event(AppEvent::BrowserPageLoaded(BrowserPage {
        state: BrowserPageState::Failed,
        message: "The page could not be reached.".into(),
        blocks: Vec::new(),
        ..text("gone")
    }));
    let sheet = stage.desk.reader().sheet().expect("a sheet").clone();
    assert_eq!(
        sheet.trouble.as_deref(),
        Some("The page could not be reached.")
    );
    assert!(sheet.parts().is_empty());
    stage.desk.read_page("two");
    stage.event(AppEvent::BrowserPageLoaded(text("two")));
    stage.desk.turn_page(true);
    assert_eq!(stage.desk.reader().address(), "https://one/");
}

#[test]
fn only_so_many_pages_stay_at_hand() {
    let mut stage = open();
    for ix in 0..KEPT + 5 {
        let name = format!("page{ix}");
        stage.desk.read_page(&name);
        stage.event(AppEvent::BrowserPageLoaded(text(&name)));
    }
    for _ in 0..KEPT + 5 {
        stage.desk.turn_page(true);
    }
    assert_eq!(stage.desk.reader().address(), "https://page5/");
}

#[test]
fn a_page_reads_as_it_was_written() {
    use crate::markdown::{blocks, Block};
    use BrowserBlockKind::{Code, Heading2, ListItem, Paragraph, Quote, Rule};
    let sheet = Sheet::new(&page(
        "x",
        vec![
            block(Paragraph, "1. no list"),
            block(Paragraph, "- no list either"),
            block(ListItem, "one"),
            block(ListItem, "two"),
            block(Code, "a ``` b\n# c"),
            block(Quote, "said"),
            block(Rule, ""),
            block(Heading2, "End"),
        ],
    ));
    let drawn = blocks(&written(&sheet));
    let kinds: Vec<_> = drawn
        .iter()
        .map(|block| match block {
            Block::Heading(level, text) => format!("h{level} {}", text.text),
            Block::Text(text) => text.text.clone(),
            Block::Item { text, .. } => format!("* {}", text.text),
            Block::Code { text, .. } => format!("code {text}"),
            Block::Quote(text) => format!("> {}", text.text),
            Block::Rule => "rule".into(),
            Block::Table { .. } => "table".into(),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "h1 A page",
            "1. no list",
            "- no list either",
            "* one",
            "* two",
            "code a ``` b\n# c",
            "> said",
            "rule",
            "h2 End",
        ]
    );

    // A long page is drawn in parts, and nothing of it is lost.
    let long = (0..200).map(|ix| block(Paragraph, &format!("Line {ix} of a long page.")));
    let mut long = page("x", long.collect());
    long.truncated = true;
    let sheet = Sheet::new(&long);
    assert!(sheet.parts().len() > 2);
    let text = written(&sheet);
    assert!((0..200).all(|ix| text.contains(&format!("Line {ix} of"))));
    assert!(text.ends_with("read the rest."));

    let empty = Sheet::new(&page("x", Vec::new()));
    assert_eq!(written(&empty), "This page has no text.");
}
