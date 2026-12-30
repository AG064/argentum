// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, VecDeque},
    rc::Rc,
};

use argentum_sample::Stage;
use argentum_view::{desk::Order, domain::UiPreferences, settings::Place};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::*;

mod added;
mod crawl;
mod look;
mod talk;

/// The screen, as Kotlin has it: the last state of each part.
#[derive(Default)]
struct Seen {
    parts: HashMap<&'static str, Value>,
    chat: Vec<Value>,
    wants: Vec<Value>,
}

#[derive(Clone, Default)]
struct Glass(Rc<RefCell<Seen>>);

impl Screen for Glass {
    fn show(&self, part: &'static str, json: &str) {
        let value: Value = serde_json::from_str(json).expect(part);
        icons_are_there(&value);
        let mut seen = self.0.borrow_mut();
        match part {
            "chat" => {
                let place = |name: &str| value[name].as_u64().expect(name) as usize;
                let (at, cut) = (place("at"), place("cut"));
                if value["fresh"] == true {
                    seen.chat.clear();
                }
                let put = value["put"].as_array().expect("lines").clone();
                seen.chat.splice(at..at + cut, put);
            }
            "want" => seen.wants.push(value),
            _ => drop(seen.parts.insert(part, value)),
        }
    }
}

/// The screen draws the icons of the window, so what is named here has to be there.
fn icons_are_there(value: &Value) {
    let assets =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../argentum-desktop/assets");
    let there = |name: &str| match name.strip_prefix("brand-") {
        Some(brand) => assets.join(format!("brands/{brand}.svg")).exists(),
        None => assets.join(format!("icons/{name}.svg")).exists(),
    };
    match value {
        Value::Object(fields) => {
            for (field, value) in fields {
                if let (true, Some(name)) = (field == "icon", value.as_str()) {
                    // Two letters stand for what has no icon.
                    let letters = name.chars().count() < 3;
                    // The logo is a picture, and the step at work a dot with a color.
                    let drawn = ["", "logo", "dot-here"].contains(&name);
                    let fine = drawn || letters || there(name);
                    assert!(fine, "no icon {name} for {value}");
                }
                icons_are_there(value);
            }
        }
        Value::Array(all) => all.iter().for_each(icons_are_there),
        _ => {}
    }
}

/// A phone with samples behind it, which answers at once.
struct Rig {
    phone: Phone,
    stage: Stage,
    orders: UnboundedReceiver<Order>,
    glass: Glass,
    /// What was asked of the host.
    sent: Vec<Order>,
}

impl Rig {
    fn new() -> Self {
        Self::with(Stage::new(UiPreferences::default()))
    }

    fn with(stage: Stage) -> Self {
        let (orders, hears) = unbounded_channel();
        let glass = Glass::default();
        let phone = Phone::new(Box::new(glass.clone()), orders, Pictures::default());
        let mut rig = Self {
            phone,
            stage,
            orders: hears,
            glass,
            sent: Vec::new(),
        };
        rig.act(
            json!({ "do": "system", "languages": ["en-US"], "speech": true, "control": false }),
        );
        let start = rig.stage.start();
        rig.phone
            .hear(start.into_iter().map(|(_, news)| news).collect());
        rig.settle();
        rig.sent.clear();
        rig
    }

    /// Answers everything that was asked, and draws.
    fn settle(&mut self) {
        for _ in 0..200 {
            let mut quiet = true;
            while let Ok(order) = self.orders.try_recv() {
                quiet = false;
                self.sent.push(order.clone());
                let script = self.stage.order(order);
                self.phone
                    .hear(script.into_iter().map(|(_, news)| news).collect());
            }
            if self.phone.draw_at.is_some() {
                quiet = false;
                self.phone.draw();
            }
            if quiet {
                return;
            }
        }
        panic!("the phone never comes to rest");
    }

    fn act(&mut self, act: Value) {
        self.phone
            .act(serde_json::from_value(act).expect("something the phone can do"));
        self.settle();
    }

    fn press(&mut self, on: &str, id: &str, input: &Value) {
        self.act(json!({ "do": "row", "on": on, "id": id, "input": input }));
    }

    fn go(&mut self, place: Place) {
        self.phone.go(place);
        self.phone.settle();
        self.settle();
    }

    fn part(&self, name: &str) -> Value {
        self.glass
            .0
            .borrow()
            .parts
            .get(name)
            .cloned()
            .unwrap_or_default()
    }

    fn page(&self) -> Value {
        self.part("page")["page"].clone()
    }

    fn wants(&self) -> Vec<Value> {
        self.glass.0.borrow().wants.clone()
    }

    fn chat(&self) -> Vec<Value> {
        self.glass.0.borrow().chat.clone()
    }

    /// Everything on screen as one text.
    fn all(&self) -> String {
        let seen = self.glass.0.borrow();
        let parts: std::collections::BTreeMap<_, _> = seen.parts.iter().collect();
        json!([parts, seen.chat, seen.wants]).to_string()
    }
}

/// The rows of a page or a list from below, with those of its widgets.
fn rows(page: &Value) -> Vec<Value> {
    let sections = page["sections"].as_array().into_iter().flatten();
    let cards = page["cards"].as_array().into_iter().flatten();
    sections
        .chain(cards)
        .flat_map(|section| section["rows"].as_array().cloned().unwrap_or_default())
        .collect()
}
