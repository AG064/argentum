// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A setting of the phone's looks that changes nothing has no place there.

use argentum_view::{
    domain::{AppCommand, AppEvent, PlanStep},
    goal::Aim,
    settings::{SETTINGS, Setting, Value},
};

use super::*;

/// A chat with everything around it: its goal, its panel and the drawer.
fn full() -> Rig {
    let mut rig = Rig::new();
    let chat = rig.stage.chat(1);
    let aim = Aim {
        text: "Nothing fails".to_owned(),
        ..Aim::default()
    };
    rig.stage.give_goal(chat, &aim, 12);
    rig.act(json!({ "do": "show", "what": "new" }));
    rig.act(json!({ "do": "chat", "id": chat }));
    let run_id = rig.phone.desk.entries()[0].run;
    let step = PlanStep {
        id: "stage-0".to_owned(),
        title: "Find the slow part".to_owned(),
        detail: String::new(),
        complete: false,
        blocked: false,
    };
    let steps = vec![step];
    let plan = AppEvent::PlanUpdated { run_id, steps };
    rig.phone.hear(vec![News::Event(Box::new(plan))]);
    rig.settle();
    assert!(!rig.phone.desk.plan().is_empty());
    rig
}

/// Everything the phone shows in this chat, each tab of the panel after the other.
fn everything(rig: &mut Rig) -> String {
    let mut all = rig.all();
    rig.act(json!({ "do": "show", "what": "panel" }));
    for tab in 0..rig.phone.tabs().len() {
        rig.press("page", "tab", &json!({ "number": tab }));
        all.push_str(&rig.page().to_string());
    }
    all
}

fn changes(id: &'static str, value: Value) -> bool {
    let mut rig = full();
    if id.starts_with("bar.") {
        rig.phone.set("shown.status-bar", Value::On(true)).unwrap();
    }
    rig.phone.settle();
    rig.settle();
    let before = everything(&mut rig);
    rig.act(json!({ "do": "back" }));
    rig.phone.set(id, value).expect(id);
    rig.phone.settle();
    rig.settle();
    everything(&mut rig) != before
}

#[test]
fn every_part_that_can_be_hidden_is_hidden() {
    let here = |one: &&Setting| {
        (one.id.starts_with("shown.") || one.id.starts_with("bar."))
            && !settings::LEFT_OUT.contains(&one.id)
            // The runtime keeps the record, and the samples have none to stop.
            && one.id != "shown.trajectory"
    };
    let mut dead = Vec::new();
    for one in SETTINGS.iter().filter(here) {
        let on = Rig::new().phone.book.get(one.id) == Value::On(true);
        if !changes(one.id, Value::On(!on)) {
            dead.push(one.id);
        }
    }
    assert!(dead.is_empty(), "{dead:?}");
}

#[test]
fn what_is_left_out_is_a_setting() {
    for id in settings::LEFT_OUT {
        // Only the window for Windows has this one.
        let known = argentum_view::settings::find(id).is_some();
        assert!(known || (!cfg!(windows) && id == "look.panels"), "{id}");
    }
}

#[test]
fn every_look_reaches_the_screen() {
    let looks = [
        ("look.theme", Value::is("silver")),
        ("look.background", Value::is("plain")),
        ("look.text-size", Value::Amount(Some(120))),
        ("look.density", Value::is("compact")),
        ("look.corners", Value::Amount(Some(50))),
        ("look.bubbles", Value::On(false)),
        ("look.calm", Value::On(true)),
    ];
    for (id, value) in looks {
        assert!(changes(id, value), "{id}");
    }
}

/// A phone has no status bar and no window for a widget to stand over.
#[test]
fn the_list_says_where_a_widget_stands_on_a_phone() {
    let mut rig = Rig::new();
    let kept = argentum_sample::widgets::examples();
    assert!(
        kept.iter()
            .any(|kept| kept.widget.place.id() == "status-bar")
    );
    for kept in kept {
        let kept = Box::new(kept);
        rig.phone.command(AppCommand::SaveWidget { kept });
    }
    rig.settle();
    rig.go(Place::Widgets);
    let page = rig.page().to_string();
    assert!(page.contains("Side panel"), "{page}");
    for word in ["Status bar", "Over the window"] {
        assert!(!page.contains(word), "{word}");
    }
}

/// A value is handed over when its page is left. One that does not fit keeps the page,
/// so nobody believes in a limit that is not there.
#[test]
fn a_page_that_is_left_takes_what_was_typed_last() {
    let mut rig = Rig::new();
    let back = |rig: &mut Rig, typed: bool| rig.act(json!({ "do": "back", "typed": typed }));
    let limits = |rig: &Rig| {
        let sent = rig.sent.iter().filter_map(|order| match order {
            Order::App(AppCommand::SetProviderSpendLimit { monthly_tokens, .. }) => *monthly_tokens,
            _ => None,
        });
        sent.collect::<Vec<_>>()
    };
    let refused = |rig: &Rig| {
        let row = rows(&rig.page())
            .into_iter()
            .find(|row| row["id"] == "limit");
        row.expect("the limit")["refused"].clone()
    };
    rig.go(Place::Models);
    rig.press("page", "provider:deepseek", &json!("press"));
    let page = rig.page()["name"].clone();

    rig.press("page", "limit", &json!({ "is": "5" }));
    back(&mut rig, true);
    assert_eq!(rig.page()["name"], page);
    assert_eq!(refused(&rig), "At least 1,000 tokens");
    assert!(limits(&rig).is_empty());
    // Who goes back once more has seen it.
    back(&mut rig, false);
    assert_ne!(rig.page()["name"], page);

    rig.press("page", "provider:deepseek", &json!("press"));
    rig.press("page", "limit", &json!({ "is": "2000000" }));
    back(&mut rig, true);
    assert_ne!(rig.page()["name"], page);
    assert_eq!(limits(&rig), [2_000_000]);
}
