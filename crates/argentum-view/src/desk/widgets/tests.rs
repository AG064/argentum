// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    widgets::{Widget, WidgetAuthor, WidgetTone},
    ApprovalGrantRecord, GrantIssuer, GrantScope, GrantSubject,
};
use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::desk::{
    tests::{at, Stage, NOW},
    News,
};

fn kept(id: &str, place: WidgetPlace, extra: serde_json::Value) -> KeptWidget {
    let mut widget = json!({
        "id": id, "title": id, "place": place.id(),
        "parts": [{"kind": "value", "label": "Passed", "value": "{{passed}}"}],
    });
    let all = widget.as_object_mut().expect("an object");
    all.extend(extra.as_object().expect("an object").clone());
    KeptWidget {
        widget: serde_json::from_value::<Widget>(widget).expect("a widget"),
        by: WidgetAuthor::Agent,
        chat: None,
        project: None,
        at: None,
    }
}

fn reading(id: &str, state: WidgetState) -> AppEvent {
    AppEvent::WidgetRead(Box::new(WidgetReading {
        id: id.into(),
        state,
        parts: vec![DrawnPart::Value {
            label: "Passed".into(),
            value: "41".into(),
            note: String::new(),
        }],
        missing: Vec::new(),
    }))
}

fn loaded(widgets: &[KeptWidget]) -> AppEvent {
    AppEvent::WidgetsLoaded {
        widgets: widgets.to_vec(),
        change: None,
    }
}

/// The widgets that were asked for since the last look.
fn asked(stage: &mut Stage) -> Vec<String> {
    let orders = std::mem::take(&mut stage.desk.out).into_iter();
    let reads = orders.filter_map(|order| match order {
        Order::App(AppCommand::RefreshWidget { id }) => Some(id),
        _ => None,
    });
    reads.collect()
}

fn look(stage: &mut Stage, ids: &[&str]) -> (bool, Vec<String>) {
    let ids: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    let now = stage.now;
    let again = stage.desk.read_widgets(&ids, now);
    (again, asked(stage))
}

#[test]
fn only_what_is_seen_is_read_and_only_when_it_is_due() {
    let mut stage = Stage::new();
    let file = json!({"source": {"file": "tests.json"}, "every": 10});
    stage.event(loaded(&[
        kept("a", WidgetPlace::Sidebar, file.clone()),
        kept("b", WidgetPlace::SidePanel, file),
        kept("c", WidgetPlace::Sidebar, json!({})),
    ]));
    assert!(stage.desk.take_dirty().head);
    assert_eq!(look(&mut stage, &["a", "c"]).1, ["a", "c"]);
    assert!(stage.desk.widget_is_read("a") && !stage.desk.widget_is_read("b"));
    // One answer is waited for at a time.
    assert_eq!(look(&mut stage, &["a", "c"]), (true, vec![]));
    stage.event(reading("a", WidgetState::Ready));
    stage.event(reading("c", WidgetState::Ready));
    assert!(stage.desk.widget_shows("a").is_some());
    stage.now += 9_000;
    assert_eq!(look(&mut stage, &["a", "c"]), (true, vec![]));
    stage.now += 1_000;
    assert_eq!(look(&mut stage, &["a", "c"]), (true, vec!["a".to_owned()]));
    // What has no source never changes, so there is nothing to wait for.
    assert_eq!(look(&mut stage, &["c"]), (false, vec![]));
    // An answer that never came is asked for again.
    stage.now += LONGEST + 1;
    assert_eq!(look(&mut stage, &["a"]).1, ["a"]);
}

#[test]
fn what_waits_for_a_yes_rests_until_something_is_allowed() {
    let mut stage = Stage::new();
    let command = json!({"source": {"command": ["git", "status"]}, "every": 30});
    let widget = kept("a", WidgetPlace::Sidebar, command);
    stage.event(loaded(std::slice::from_ref(&widget)));
    look(&mut stage, &["a"]);
    stage.event(reading("a", WidgetState::Asks));
    stage.now += 3_600_000;
    assert_eq!(look(&mut stage, &["a"]).1, Vec::<String>::new());

    stage.desk.allow_widget("a");
    let Some(Order::App(AppCommand::AllowWidget { id, source })) = stage.desk.out.pop() else {
        panic!("no order");
    };
    assert_eq!(
        (id.as_str(), Some(&source)),
        ("a", widget.widget.source.as_ref())
    );
    assert!(stage.desk.widget_is_read("a"));
    stage.event(reading("a", WidgetState::Asks));

    // Something was allowed somewhere else, or taken back.
    stage.event(AppEvent::ApprovalGrantIssued(ApprovalGrantRecord {
        id: Uuid::new_v4(),
        audit_id: Uuid::new_v4(),
        capability: argentum_domain::Capability::ExecuteCommands,
        scope: GrantScope::Session,
        subject: GrantSubject::Session {
            session_id: stage.chat(),
        },
        created_at: at(NOW),
        expires_at: None,
        issuer: GrantIssuer::User,
        reason: "test".into(),
        revoked_at: None,
    }));
    assert_eq!(look(&mut stage, &["a"]).1, ["a"]);
}

#[test]
fn a_widget_is_moved_and_removed_at_once() {
    let mut stage = Stage::new();
    let of = |id| kept(id, WidgetPlace::Sidebar, json!({}));
    stage.event(loaded(&[of("a"), of("b"), of("c")]));
    let order = |stage: &Stage| {
        let list = stage.desk.widgets().iter();
        list.map(|kept| kept.widget.id.clone()).collect::<String>()
    };
    let desk = &mut stage.desk;
    desk.move_widget("c", WidgetPlace::Sidebar, Some("a"), None);
    assert_eq!(order(&stage), "cab");
    let desk = &mut stage.desk;
    desk.move_widget("c", WidgetPlace::Sidebar, Some("c"), None);
    desk.move_widget("a", WidgetPlace::Floating, None, Some((10, 20)));
    assert_eq!(order(&stage), "cab");
    assert_eq!(stage.desk.widget("a").unwrap().at, Some((10, 20)));
    assert_eq!(stage.desk.widgets_at(WidgetPlace::Sidebar).count(), 2);
    let gone = stage.desk.remove_widget("b").expect("the widget");
    assert_eq!(order(&stage), "ca");
    stage.desk.save_widget(gone.clone());
    assert_eq!(
        stage.desk.out.last(),
        Some(&Order::App(AppCommand::SaveWidget {
            kept: Box::new(gone)
        }))
    );
    assert!(stage.desk.remove_widget("b").is_none());
}

#[test]
fn a_changed_widget_and_a_finished_run_are_read_anew() {
    let mut stage = Stage::new();
    let file = |path: &str| json!({"source": {"file": path}, "after_reply": true});
    let still = json!({"source": {"file": "other.json"}});
    let list = |path: &str| {
        [
            kept("a", WidgetPlace::Sidebar, file(path)),
            kept("b", WidgetPlace::Sidebar, still.clone()),
        ]
    };
    stage.event(loaded(&list("one.json")));
    look(&mut stage, &["a", "b"]);
    for id in ["a", "b"] {
        stage.event(reading(id, WidgetState::Ready));
    }
    // The same widget in another place keeps what it shows.
    let mut moved = list("one.json");
    moved[1].widget.place = WidgetPlace::StatusBar;
    stage.event(loaded(&moved));
    assert!(stage.desk.widget_shows("b").is_some());
    assert_eq!(look(&mut stage, &["a", "b"]).1, Vec::<String>::new());
    stage.event(loaded(&list("two.json")));
    assert!(stage.desk.widget_shows("a").is_none());
    assert_eq!(look(&mut stage, &["a", "b"]).1, ["a"]);
    stage.event(reading("a", WidgetState::Ready));

    let run = stage.send("go on");
    stage.state(run, argentum_domain::TaskLifecycle::Complete);
    assert_eq!(look(&mut stage, &["a", "b"]).1, ["a"]);
}

#[test]
fn a_failed_order_is_said_where_the_widget_stands() {
    let mut stage = Stage::new();
    stage.event(loaded(&[kept("a", WidgetPlace::Sidebar, json!({}))]));
    look(&mut stage, &["a"]);
    stage.desk.take_dirty();
    let failed = |id: &str| News::Failed {
        order: Box::new(AppCommand::RefreshWidget { id: id.into() }),
        error: "database is locked".into(),
    };
    stage.desk.news(failed("a"), NOW);
    let shown = stage.desk.widget_shows("a").expect("a reading");
    assert!(matches!(shown.state, WidgetState::Failed(_)));
    assert!(!stage.desk.widget_is_read("a"));
    assert!(stage.desk.notice().is_none(), "it is said in the widget");
    // One that is gone says nothing.
    stage.desk.news(failed("z"), NOW);
    assert!(stage.desk.notice().is_none());
}

#[test]
fn one_line_says_the_figure_first() {
    let text = DrawnPart::Text {
        text: "Two are left\nsecond".into(),
        tone: WidgetTone::default(),
    };
    let AppEvent::WidgetRead(reading) = reading("a", WidgetState::Ready) else {
        unreachable!();
    };
    assert_eq!(
        in_short(&[text.clone(), reading.parts[0].clone()]),
        "Passed: 41"
    );
    assert_eq!(in_short(std::slice::from_ref(&text)), "Two are left");
    let figure = |label: &str, value: &str| DrawnPart::Value {
        label: label.into(),
        value: value.into(),
        note: String::new(),
    };
    let waits = figure("waiting for review", "2");
    assert_eq!(in_short(&[waits]), "2 waiting for review");
    assert_eq!(in_short(&[figure("", "2")]), "2");
    // Alone in the status bar a figure without a name takes the title.
    let alone = |part: DrawnPart| in_short_named("Last commit", &[part]);
    assert_eq!(alone(figure("", "2 days ago")), "Last commit: 2 days ago");
    assert_eq!(alone(figure("Failed", "2")), "Failed: 2");
    assert_eq!(alone(text.clone()), "Last commit: Two are left");
    assert_eq!(in_short_named("Last commit", &[]), "");
    assert_eq!(in_short(&[figure("Failed", "")]), "Failed");
    let list = DrawnPart::Checklist {
        items: vec![("one".into(), true), ("two".into(), false)],
    };
    assert_eq!(in_short(&[list]), "1 of 2 done");
    assert_eq!(in_short(&[]), "");
}
