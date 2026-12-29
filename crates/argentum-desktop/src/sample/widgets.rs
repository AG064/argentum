// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets of the sample: they are kept, moved and read as by the runtime, from values
//! that stand here.

use std::collections::HashSet;

use argentum_view::domain::{
    AppCommand, AppEvent,
    widgets::{KeptWidget, WidgetPlace, WidgetReading, WidgetSource, WidgetState},
};
use serde_json::{Value, json};

use super::Stage;

#[derive(Default)]
pub struct Shown {
    list: Vec<KeptWidget>,
    allowed: HashSet<String>,
    pub on: bool,
}

/// One for every place and every part.
#[cfg(any(test, feature = "pictures"))]
pub fn examples() -> Vec<KeptWidget> {
    let widget = |widget: Value| {
        let kept = json!({ "widget": widget });
        serde_json::from_value(kept).expect("a sample widget is a widget")
    };
    vec![
        widget(json!({
            "id": "tests", "title": "Tests", "source": {"file": "target/tests.json"},
            "parts": [
                {"kind": "progress", "label": "Passed", "value": "{{passed}}", "of": "{{all}}"},
                {"kind": "list", "each": "failed", "items": ["{{.}}"]},
                {"kind": "button", "label": "Fix them", "say": "Fix the {{failed}} failing tests."},
            ],
        })),
        widget(json!({
            "id": "release", "title": "Before 0.2.0",
            "parts": [{"kind": "checklist", "items": [
                {"text": "Import in one transaction", "done": true},
                {"text": "Progress in the status bar", "done": true},
                {"text": "Try it with 10,000 sessions"},
            ]}],
        })),
        widget(json!({
            "id": "import", "title": "Import time", "place": "side-panel",
            "source": {"file": "target/import.json"}, "after_reply": true,
            "parts": [
                {"kind": "value", "label": "for 4,000 sessions", "value": "{{now}} s", "note": "4.8 s a week ago"},
                {"kind": "chart", "shape": "line", "each": "runs", "unit": " s",
                 "points": [{"label": "{{.name}}", "value": "{{.time}}"}]},
            ],
        })),
        widget(json!({
            "id": "size", "title": "Largest files", "place": "side-panel",
            "source": {"file": "target/size.json"},
            "parts": [
                {"kind": "table", "columns": ["File", "Lines"], "each": "files",
                 "rows": [["{{.name}}", "{{.lines}}"]]},
                {"kind": "button", "label": "Open the largest", "open": "crates/argentum-store/src/import.rs"},
                {"kind": "button", "label": "Guide", "open": "https://example.com/files"},
            ],
        })),
        widget(json!({
            "id": "review", "title": "To review", "place": "above-message",
            "source": {"file": "target/review.json"},
            "parts": [
                {"kind": "value", "label": "Open", "value": "{{count}}"},
                {"kind": "list", "each": "requests", "items": ["{{.}}"]},
            ],
        })),
        widget(json!({
            "id": "branch", "title": "Branch", "place": "status-bar",
            "source": {"command": ["git", "branch", "--show-current"]}, "every": 30,
            "parts": [{"kind": "text", "text": "{{text}}"}],
        })),
        widget(json!({
            "id": "week", "title": "Tokens this week", "place": "new-chat", "source": "argentum",
            "parts": [
                {"kind": "chart", "each": "days", "unit": "k",
                 "points": [{"label": "{{.day}}", "value": "{{.tokens}}"}]},
            ],
        })),
        widget(json!({
            "id": "issues", "title": "Open issues", "place": "new-chat",
            "source": {"page": "https://example.com/issues.json"}, "every": 300,
            "parts": [
                {"kind": "table", "each": "issues", "rows": [["{{.title}}", "{{.age}}"]]},
            ],
        })),
        widget(json!({
            "id": "build", "title": "Build", "place": "floating",
            "source": {"file": "target/build.json"}, "every": 2,
            "parts": [
                {"kind": "progress", "label": "{{step}}", "value": "{{done}}", "of": "{{all}}"},
                {"kind": "text", "text": "{{left}}", "tone": "quiet"},
            ],
        })),
    ]
}

/// What the source of a widget says.
fn data(id: &str) -> Value {
    match id {
        "tests" => json!({
            "passed": 218, "all": 221,
            "failed": ["import_tests::empty_file", "import_tests::uneven_batches", "store::reopen"],
        }),
        "import" => json!({"now": "1.6", "runs": [
            {"name": "Dec 18", "time": 4.8}, {"name": "Dec 19", "time": 4.7},
            {"name": "Dec 20", "time": 4.9}, {"name": "Dec 21", "time": 3.4},
            {"name": "Dec 22", "time": 3.5}, {"name": "Dec 23", "time": 2.1},
            {"name": "Dec 24", "time": 1.9}, {"name": "Dec 25", "time": 1.6},
        ]}),
        "size" => json!({"files": [
            {"name": "import.rs", "lines": "1,204"}, {"name": "schema.rs", "lines": "870"},
            {"name": "drafts.rs", "lines": "412"},
        ]}),
        "review" => json!({"count": 2, "requests": [
            "Import in one transaction, by Mira", "Shorter names in the log, by Tom",
        ]}),
        "branch" => json!({"text": "faster-import"}),
        "week" => json!({"days": [
            {"day": "Sat", "tokens": 120}, {"day": "Sun", "tokens": 36},
            {"day": "Mon", "tokens": 310}, {"day": "Tue", "tokens": 284},
            {"day": "Wed", "tokens": 402}, {"day": "Thu", "tokens": 190},
            {"day": "Fri", "tokens": 233},
        ]}),
        "issues" => json!({"issues": [
            {"title": "Import stops at an empty line", "age": "2 d"},
            {"title": "Search is slow on a full disk", "age": "5 d"},
            {"title": "Wrong time after midnight", "age": "9 d"},
        ]}),
        "build" => {
            json!({"step": "argentum-store", "done": 34, "all": 52, "left": "About 40 seconds left"})
        }
        _ => Value::Null,
    }
}

impl Stage {
    fn loaded(&self) -> AppEvent {
        AppEvent::WidgetsLoaded {
            widgets: if self.widgets.on {
                self.widgets.list.clone()
            } else {
                Vec::new()
            },
            change: None,
        }
    }

    fn widget_read(&self, id: &str) -> Option<AppEvent> {
        let kept = self.widgets.list.iter().find(|kept| kept.widget.id == id)?;
        let asks = matches!(
            kept.widget.source,
            Some(WidgetSource::Command(_) | WidgetSource::Page(_))
        ) && !self.widgets.allowed.contains(id);
        let (parts, missing) = if asks {
            Default::default()
        } else {
            kept.widget.draw(&data(id))
        };
        Some(AppEvent::WidgetRead(Box::new(WidgetReading {
            id: id.to_owned(),
            state: if asks {
                WidgetState::Asks
            } else {
                WidgetState::Ready
            },
            parts,
            missing,
        })))
    }

    /// What a command for a widget comes to. The commands of others are left alone.
    pub(super) fn widget_command(&mut self, command: &AppCommand) -> Option<Vec<AppEvent>> {
        let list = &mut self.widgets.list;
        match command {
            AppCommand::ListWidgets => {}
            AppCommand::RefreshWidget { id } => {
                return Some(self.widget_read(id).into_iter().collect());
            }
            AppCommand::AllowWidget { id, .. } => {
                self.widgets.allowed.insert(id.clone());
                return Some(self.widget_read(id).into_iter().collect());
            }
            AppCommand::SaveWidget { kept } => {
                let mut kept = (**kept).clone();
                kept.chat = kept.chat.or(self.chats.get(1).map(|chat| chat.id));
                kept.project = kept.project.or(Some(self.project.id));
                match list
                    .iter_mut()
                    .find(|known| known.widget.id == kept.widget.id)
                {
                    Some(known) => *known = kept,
                    None => list.push(kept),
                }
            }
            AppCommand::MoveWidget {
                id,
                place,
                before,
                at,
            } => {
                let ix = list.iter().position(|kept| kept.widget.id == *id)?;
                let mut kept = list.remove(ix);
                kept.widget.place = *place;
                kept.at = at.or(kept.at);
                let next = before
                    .as_ref()
                    .and_then(|id| list.iter().position(|kept| kept.widget.id == *id));
                let floats = *place == WidgetPlace::Floating && before.is_none();
                let ix = next.unwrap_or(if floats { ix } else { list.len() });
                list.insert(ix, kept);
            }
            AppCommand::ShowWidgetEverywhere { id, on } => {
                let project = (!on).then_some(self.project.id);
                let kept = list.iter_mut().find(|kept| kept.widget.id == *id)?;
                kept.project = project;
            }
            AppCommand::RemoveWidget { id } => list.retain(|kept| kept.widget.id != *id),
            _ => return None,
        }
        Some(vec![self.loaded()])
    }
}
