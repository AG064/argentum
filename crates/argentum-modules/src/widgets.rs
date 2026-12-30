// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The tool the agent writes widgets with. The runtime keeps and reads them, so this
//! only says what a call may look like and what the owner is asked.

use std::collections::BTreeMap;

use argentum_browser::agent::{fetch_for_agent, AgentFetchOutcome};
use argentum_domain::modules::{ModuleManifest, ModuleToolSpec, WEB_FETCH, WIDGETS};
use argentum_domain::widgets::{WidgetAction, WidgetCall, WidgetPlace, WidgetSource};
use argentum_tools::{ModuleSettings, ToolContext, ToolError, ToolResult};
use async_trait::async_trait;
use serde_json::{json, Value};

use crate::ModuleTool;

pub(crate) struct Widgets;

#[async_trait]
impl ModuleTool for Widgets {
    fn module(&self) -> &'static ModuleManifest {
        &WIDGETS
    }

    fn spec(&self) -> &'static ModuleToolSpec {
        &WIDGETS.tools[0]
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "show", "write", "remove"] },
                "id": { "type": "string", "description": "For show and remove." },
                "widget": {
                    "type": "object",
                    "description": "For write. Replaces the widget with the same id.",
                    "properties": {
                        "id": { "type": "string", "description": "a-z, 0-9 and dashes." },
                        "title": { "type": "string", "maxLength": 40, "description": "Names what it shows: Pull requests, not To review." },
                        "place": {
                            "type": "string",
                            "enum": WidgetPlace::ALL.map(WidgetPlace::id),
                            "description": "The user can move it. status-bar has room for one or two short values."
                        },
                        "source": {
                            "description": "Where values come from: {\"file\": \"path in the project\"}, {\"command\": [\"program\", \"argument\"]}, {\"page\": \"https://...\"}, or \"argentum\". JSON is read as it is. Other text is {{text}} and {{lines}}, and a command has {{exit}}. A command or page waits until the user allows it. argentum has project, chat {title, provider, model, mode, working}, chats [{title, files, pinned}], today and days [{day, tokens, requests, input, output}], changes [{file, added, removed}], goal {aim, state, tokens}."
                        },
                        "every": { "type": "integer", "description": "Seconds between readings: from 2 for a file or argentum, 10 for a command, 60 for a page." },
                        "after_reply": { "type": "boolean", "description": "Read again after each reply." },
                        "parts": {
                            "type": "array",
                            "description": "What it shows, from top to bottom. Any text can hold {{path.to.value}} from the source. list, checklist, table and chart can take each: \"path.to.list\" with exactly one item, row or point, used for every element, where {{.name}} is a value of the element and {{.}} the element. Leave parts out to show what the source gives: its text, or parts in its JSON.",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "kind": { "type": "string", "enum": ["text", "value", "progress", "list", "checklist", "table", "chart", "button"] },
                                    "text": { "type": "string" },
                                    "tone": { "type": "string", "enum": ["plain", "strong", "quiet"] },
                                    "label": { "type": "string", "description": "value and progress: what is counted. With a small first letter it is read after the number: 2 waiting for review." },
                                    "value": { "type": ["string", "number"] },
                                    "of": { "type": ["string", "number"], "description": "progress: the whole. 100 if left out." },
                                    "note": { "type": "string", "description": "value: a few words beside it." },
                                    "items": { "type": "array", "description": "list: texts. checklist: {text, done}." },
                                    "columns": { "type": "array", "items": { "type": "string" } },
                                    "rows": { "type": "array", "items": { "type": "array" } },
                                    "shape": { "type": "string", "enum": ["bars", "line"] },
                                    "points": { "type": "array", "items": { "type": "object" }, "description": "chart: {label, value}." },
                                    "unit": { "type": "string" },
                                    "each": { "type": "string" },
                                    "say": { "type": "string", "description": "button: text put into the message box. The user sends it." },
                                    "open": { "type": "string", "description": "button: a file of the project or an address." }
                                },
                                "required": ["kind"]
                            }
                        }
                    },
                    "required": ["id", "title"]
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn parse(&self, arguments: &Value) -> Result<Value, String> {
        let call = WidgetCall::read(arguments)?;
        serde_json::to_value(call).map_err(|error| error.to_string())
    }

    fn approval_target(&self, arguments: &Value, _settings: &BTreeMap<String, String>) -> String {
        match WidgetCall::read(arguments) {
            Ok(WidgetCall {
                widget: Some(widget),
                ..
            }) => widget.title,
            Ok(WidgetCall { id: Some(id), .. }) => id,
            _ => "widgets".into(),
        }
    }

    fn describe(&self, arguments: &Value) -> String {
        let Ok(call) = WidgetCall::read(arguments) else {
            return String::new();
        };
        match (call.action, call.id, call.widget) {
            (WidgetAction::Write, _, Some(widget)) => {
                let title = &widget.title;
                let place = match widget.place {
                    WidgetPlace::Sidebar => "in the sidebar",
                    WidgetPlace::AboveMessage => "above the message box",
                    WidgetPlace::SidePanel => "in the side panel",
                    WidgetPlace::StatusBar => "in the status bar",
                    WidgetPlace::NewChat => "on the new chat page",
                    WidgetPlace::Floating => "over the window",
                };
                let what = match &widget.source {
                    Some(source @ WidgetSource::File(_)) => {
                        format!(" It reads {}.", source.words())
                    }
                    Some(source @ WidgetSource::Command(_)) => {
                        format!(
                            " It wants to run this, which asks you by itself: {}",
                            source.words()
                        )
                    }
                    Some(source @ WidgetSource::Page(_)) => {
                        format!(
                            " It wants to read this, which asks you by itself: {}",
                            source.words()
                        )
                    }
                    Some(WidgetSource::Argentum) | None => String::new(),
                };
                format!("Show the widget {title} {place}.{what}")
            }
            (WidgetAction::Remove, Some(id), _) => format!("Remove the widget {id}."),
            _ => "Look at the widgets.".into(),
        }
    }

    async fn run(
        &self,
        _arguments: &Value,
        _settings: &BTreeMap<String, String>,
        _context: &ToolContext,
    ) -> Result<ToolResult, ToolError> {
        Err(ToolError::Execution(
            "widgets are changed by the runtime".into(),
        ))
    }
}

/// The text of a page for a widget. The runtime has checked before that the host may be
/// read. The rules are those of the Web fetch module, as the owner set them.
pub async fn page(arguments: &Value, settings: &ModuleSettings) -> Result<String, String> {
    let empty = BTreeMap::new();
    let url = arguments
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let options = crate::web::options(settings.get(WEB_FETCH.id).unwrap_or(&empty));
    match fetch_for_agent(url, options).await {
        Ok(AgentFetchOutcome::Page(page)) => Ok(page.text),
        Ok(AgentFetchOutcome::RedirectedOffHost { to, .. }) => {
            Err(format!("The page moved to {to}."))
        }
        Err(error) => Err(error.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_checked_and_its_question_names_what_it_would_run() {
        let write = json!({
            "action": "write",
            "widget": {
                "id": "tests", "title": "Tests", "source": {"command": ["cargo", "test"]}, "every": 600,
                "parts": [{"kind": "text", "text": "{{lines.0}}"}],
            },
        });
        let parsed = Widgets.parse(&write).expect("a call");
        assert_eq!(parsed["keep_place"], true);
        // What was approved is read again when it is carried out.
        assert_eq!(Widgets.parse(&parsed), Ok(parsed.clone()));
        assert_eq!(
            Widgets.describe(&parsed),
            "Show the widget Tests in the sidebar. It wants to run this, which asks you by itself: cargo test"
        );
        assert_eq!(Widgets.approval_target(&parsed, &BTreeMap::new()), "Tests");
        for (call, why) in [
            (json!({"action": "write"}), "write needs widget"),
            (json!({"action": "remove"}), "need id"),
            (json!({"action": "list", "color": "red"}), "unknown field"),
            (
                json!({"action": "write", "widget": {"id": "a", "title": "A", "script": "x"}}),
                "unknown field",
            ),
        ] {
            assert!(Widgets.parse(&call).unwrap_err().contains(why), "{call}");
        }
    }

    /// Each request carries it, so it has to stay small.
    #[test]
    fn what_the_model_is_told_stays_short() {
        let size = Widgets.parameters().to_string().len();
        assert!(size < 4_500, "{size}");
    }
}
