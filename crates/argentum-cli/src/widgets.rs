// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets as text, for the command line and the terminal shell.

use argentum_domain::widgets::{widget_text, KeptWidget, WidgetReading, WidgetSource, WidgetState};

/// One line for each widget: its name for the commands, its title, its place and what
/// it reads.
pub fn list(widgets: &[KeptWidget]) -> String {
    if widgets.is_empty() {
        return "No widgets yet. Ask for one in a chat.\n".to_owned();
    }
    let wide = |of: fn(&KeptWidget) -> &str| {
        let widths = widgets.iter().map(|kept| of(kept).chars().count());
        widths.max().unwrap_or_default()
    };
    let (ids, titles) = (
        wide(|kept| &kept.widget.id),
        wide(|kept| &kept.widget.title),
    );
    let places = wide(|kept| kept.widget.place.label());
    let rows = widgets.iter().map(|kept| {
        let widget = &kept.widget;
        let source = widget.source.as_ref().map(WidgetSource::words);
        let row = format!(
            "{:<ids$}  {:<titles$}  {:<places$}  {}",
            widget.id,
            widget.title,
            widget.place.label(),
            source.unwrap_or_default()
        );
        format!("{}\n", row.trim_end())
    });
    rows.collect()
}

/// What a yes covers beyond what is shown: for a page it counts for its whole host, as
/// everywhere else.
pub fn covers(source: &WidgetSource) -> Option<String> {
    let WidgetSource::Page(address) = source else {
        return None;
    };
    let host = argentum_view::known::host(address).unwrap_or(address);
    Some(format!(
        "A yes allows every page of {host} in this project."
    ))
}

/// What a widget shows now, or why it shows nothing.
pub fn shown(kept: &KeptWidget, reading: &WidgetReading) -> String {
    let mut text = format!("{}\n", kept.widget.title);
    match &reading.state {
        WidgetState::Ready => {
            text.push_str(&widget_text(&reading.parts));
            text.push('\n');
        }
        WidgetState::Asks => {
            let source = kept.widget.source.as_ref();
            let what = match source {
                Some(WidgetSource::Command(_)) => "It wants to run this",
                _ => "It wants to read this",
            };
            let words = source.map(WidgetSource::words).unwrap_or_default();
            text.push_str(&format!("{what}: {words}\n"));
            if let Some(covers) = source.and_then(covers) {
                text.push_str(&format!("{covers}\n"));
            }
        }
        WidgetState::Off(why) | WidgetState::Failed(why) => {
            text.push_str(why);
            text.push('\n');
        }
    }
    if !reading.missing.is_empty() {
        text.push_str(&format!("Not found: {}\n", reading.missing.join(", ")));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::widgets::Widget;

    fn kept(widget: serde_json::Value) -> KeptWidget {
        KeptWidget {
            widget: serde_json::from_value::<Widget>(widget).expect("a widget"),
            by: Default::default(),
            chat: None,
            project: None,
            at: None,
        }
    }

    #[test]
    fn widgets_read_well_as_text() {
        let tests = kept(serde_json::json!({
            "id": "tests", "title": "Tests", "source": {"command": ["cargo", "test"]},
            "parts": [{"kind": "progress", "label": "Passed", "value": "{{passed}}", "of": 50}],
        }));
        let note = kept(serde_json::json!({
            "id": "release", "title": "Release notes", "place": "status-bar",
            "parts": [{"kind": "text", "text": "Friday"}],
        }));
        assert_eq!(
            list(&[tests.clone(), note]),
            "tests    Tests          Sidebar     cargo test\n\
             release  Release notes  Status bar\n"
        );
        assert!(list(&[]).starts_with("No widgets yet."));
        let (parts, missing) = tests.widget.draw(&serde_json::json!({"passed": 25}));
        let mut reading = WidgetReading {
            id: "tests".into(),
            state: WidgetState::Ready,
            parts,
            missing,
        };
        assert_eq!(
            shown(&tests, &reading),
            "Tests\nPassed [##########----------] 25 of 50\n"
        );
        let news = kept(serde_json::json!({
            "id": "news", "title": "News", "source": {"page": "https://news.example/today"},
            "parts": [{"kind": "text", "text": "{{lines.0}}"}],
        }));
        reading.state = WidgetState::Asks;
        assert_eq!(
            shown(&news, &reading),
            "News\nIt wants to read this: https://news.example/today\n\
             A yes allows every page of news.example in this project.\n"
        );
        assert_eq!(
            shown(&tests, &reading),
            "Tests\nIt wants to run this: cargo test\n"
        );
    }
}
