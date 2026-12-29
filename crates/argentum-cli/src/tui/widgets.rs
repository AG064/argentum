// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `/widgets`: what stands in the window, as text.

use argentum_domain::widgets::{
    KeptWidget, WidgetAuthor, WidgetChange, WidgetReading, WidgetSource, WidgetState,
};
use argentum_domain::AppCommand;

use super::{TuiAction, TuiState};

#[derive(Default)]
pub(super) struct Widgets {
    list: Vec<KeptWidget>,
    /// The list was asked for.
    listing: bool,
    /// The one that was asked for.
    showing: Option<String>,
    /// What stood on the screen as a question. Only that can be allowed.
    asks: Option<(String, WidgetSource)>,
}

impl TuiState {
    /// `/widgets [ID | allow ID | remove ID]`.
    pub(super) fn widgets_command(&mut self, prompt: &str) -> TuiAction {
        let words: Vec<&str> = prompt.split_whitespace().skip(1).collect();
        match words[..] {
            [] => {
                self.widgets.listing = true;
                TuiAction::Dispatch(AppCommand::ListWidgets)
            }
            ["remove", id] => {
                self.widgets.listing = true;
                TuiAction::Dispatch(AppCommand::RemoveWidget { id: id.into() })
            }
            ["allow", id] => match self.widgets.asks.take() {
                Some((asked, source)) if asked == id => {
                    self.widgets.showing = Some(asked.clone());
                    TuiAction::Dispatch(AppCommand::AllowWidget { id: asked, source })
                }
                _ => {
                    self.append_system(&format!("Look at it first: /widgets {id}"));
                    TuiAction::Redraw
                }
            },
            [id] => {
                self.widgets.showing = Some(id.to_owned());
                TuiAction::Dispatch(AppCommand::RefreshWidget { id: id.into() })
            }
            _ => {
                self.append_system("Usage: /widgets [ID | allow ID | remove ID]");
                TuiAction::Redraw
            }
        }
    }

    pub(super) fn widgets_loaded(&mut self, list: Vec<KeptWidget>, change: Option<WidgetChange>) {
        self.widgets.list = list;
        if let Some(change) = change.filter(|change| change.by == WidgetAuthor::Agent) {
            let text = match (change.gone, change.before) {
                (true, _) => format!("Widget removed: {}", change.title),
                (_, Some(_)) => format!("Widget changed: {}. /widgets {}", change.title, change.id),
                _ => format!("Widget added: {}. /widgets {}", change.title, change.id),
            };
            self.append_system(&text);
        }
        if std::mem::take(&mut self.widgets.listing) {
            let text = crate::widgets::list(&self.widgets.list);
            self.append_system(text.trim_end());
        }
    }

    pub(super) fn widget_read(&mut self, reading: &WidgetReading) {
        if self.widgets.showing.as_ref() != Some(&reading.id) {
            return;
        }
        self.widgets.showing = None;
        let kept = self.widgets.list.iter();
        let Some(kept) = kept.clone().find(|kept| kept.widget.id == reading.id) else {
            self.append_system("Look at the list first: /widgets");
            return;
        };
        let mut text = crate::widgets::shown(kept, reading);
        self.widgets.asks = None;
        if reading.state == WidgetState::Asks {
            if let Some(source) = kept.widget.source.clone() {
                text.push_str(&format!("To allow it: /widgets allow {}", reading.id));
                self.widgets.asks = Some((reading.id.clone(), source));
            }
        }
        self.append_system(text.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::{widgets::DrawnPart, AppEvent};
    use serde_json::json;

    fn branch(program: &str) -> KeptWidget {
        serde_json::from_value(json!({"widget": {
            "id": "branch", "title": "Branch",
            "source": {"command": [program, "branch", "--show-current"]},
            "parts": [{"kind": "value", "label": "Now on", "value": "{{.}}"}],
        }}))
        .expect("a widget")
    }

    fn reading(state: WidgetState, parts: Vec<DrawnPart>) -> WidgetReading {
        WidgetReading {
            id: "branch".into(),
            parts,
            state,
            missing: Vec::new(),
        }
    }

    /// Another window that asks for the list writes nothing here.
    #[test]
    fn the_language_servers_show_where_they_were_asked_for() {
        let mut state = TuiState::new(std::path::PathBuf::from("."), true);
        let servers = vec![argentum_domain::code::CodeServer {
            language: "Rust".into(),
            server: "rust-analyzer".into(),
            home: "https://rust-analyzer.github.io/".into(),
            found: true,
            running: false,
        }];
        let loaded = || AppEvent::CodeServersLoaded {
            servers: servers.clone(),
        };
        state.apply_event(loaded());
        assert!(!state.render(100).contains("rust-analyzer"));
        assert!(matches!(
            state.handle_slash_command("/code"),
            TuiAction::Dispatch(AppCommand::ListCodeServers)
        ));
        state.apply_event(loaded());
        assert!(state
            .render(100)
            .contains("rust-analyzer  on this computer"));
    }

    #[test]
    fn only_a_command_that_stood_on_the_screen_can_be_allowed() {
        let mut state = TuiState::new(std::path::PathBuf::from("."), true);
        let kept = branch("git");
        let source = kept.widget.source.clone().expect("a source");
        state.widgets_loaded(vec![kept.clone()], None);
        assert!(!state.render(100).contains("Branch"));

        assert!(matches!(
            state.widgets_command("/widgets"),
            TuiAction::Dispatch(AppCommand::ListWidgets)
        ));
        state.widgets_loaded(vec![kept], None);
        assert!(state.render(100).contains("Branch"));

        // A yes before it was looked at does nothing.
        assert!(matches!(
            state.widgets_command("/widgets allow branch"),
            TuiAction::Redraw
        ));
        assert!(matches!(
            state.widgets_command("/widgets branch"),
            TuiAction::Dispatch(AppCommand::RefreshWidget { id }) if id == "branch"
        ));
        state.widget_read(&reading(WidgetState::Asks, Vec::new()));
        let screen = state.render(100);
        assert!(screen.contains("git branch --show-current"), "{screen}");

        // What it reads now is not what was read there, so the old one is what is sent.
        state.widgets_loaded(vec![branch("curl")], None);
        match state.widgets_command("/widgets allow branch") {
            TuiAction::Dispatch(AppCommand::AllowWidget { id, source: sent }) => {
                assert_eq!((id.as_str(), sent), ("branch", source));
            }
            _ => panic!("a yes"),
        }
        state.widget_read(&reading(
            WidgetState::Ready,
            vec![DrawnPart::Value {
                label: "Now on".into(),
                value: "main".into(),
                note: String::new(),
            }],
        ));
        assert!(state.render(100).contains("main"));
        // The yes was for once.
        assert!(matches!(
            state.widgets_command("/widgets allow branch"),
            TuiAction::Redraw
        ));
    }
}
