// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Two tools that let the agent tell the owner where it stands.
//!
//! `update_plan` replaces the stages of the current task with the agent's own
//! list, shown in the app's Plan module and in `argentum chat`. `ask_user`
//! puts questions to the owner and ends the run: the reply is the questions,
//! and the owner's answers arrive as their next message. Neither tool reads or
//! changes anything in the workspace, and neither grants authority.

use argentum_domain::{
    questions::{in_chat, AskedChoice, AskedQuestion, MAX_CHOICES, MAX_QUESTIONS},
    AppEvent, PlanStep, RunId,
};
use argentum_providers::{ModelToolCall, ModelToolDefinition, ModelToolResult};
use serde::Deserialize;
use serde_json::json;

use super::{RuntimeError, RuntimeService};

pub(super) const PLAN_TOOL_ID: &str = "update_plan";
pub(super) const ASK_TOOL_ID: &str = "ask_user";

pub(super) const MAX_PLAN_STEPS: usize = 12;
pub(super) const MAX_STEP_TITLE_BYTES: usize = 160;
pub(super) const MAX_STEP_DETAIL_BYTES: usize = 400;
// The model counts letters, and a letter has up to four bytes.
const MAX_QUESTION_CHARS: usize = 600;
const MAX_CHOICE_CHARS: usize = 160;

pub(super) fn plan_tool_definition() -> ModelToolDefinition {
    ModelToolDefinition {
        name: PLAN_TOOL_ID.into(),
        description: "Show the owner the stages of this task. Send the whole list each time, in order, and mark each stage pending, in_progress, done or blocked. Use it for work with three or more stages; update it as stages finish.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_PLAN_STEPS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "minLength": 1, "maxLength": MAX_STEP_TITLE_BYTES },
                            "status": { "type": "string", "enum": ["pending", "in_progress", "done", "blocked"] },
                            "detail": { "type": "string", "maxLength": MAX_STEP_DETAIL_BYTES }
                        },
                        "required": ["title", "status"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["steps"],
            "additionalProperties": false
        }),
    }
}

pub(super) fn ask_tool_definition() -> ModelToolDefinition {
    ModelToolDefinition {
        name: ASK_TOOL_ID.into(),
        description: "Ask the owner what you cannot go on without: a choice between approaches, or a missing fact. Ask all of it in one call. The run stops here and the answers come as the owner's next message.".into(),
        parameters: json!({
            "type": "object",
            "properties": {
                "questions": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_QUESTIONS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "question": { "type": "string", "minLength": 1, "maxLength": MAX_QUESTION_CHARS },
                            "choices": {
                                "type": "array",
                                "maxItems": MAX_CHOICES,
                                "items": { "type": "string", "minLength": 1, "maxLength": MAX_CHOICE_CHARS },
                                "description": "Answers to choose from, the one you would take first and starting with (Recommended). The owner can always write another one."
                            },
                            "several": { "type": "boolean", "description": "More than one choice can be right." }
                        },
                        "required": ["question"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["questions"],
            "additionalProperties": false
        }),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanInput {
    steps: Vec<StepInput>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepInput {
    title: String,
    status: StepStatus,
    #[serde(default)]
    detail: String,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum StepStatus {
    Pending,
    InProgress,
    Done,
    Blocked,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionInput {
    question: String,
    #[serde(default)]
    choices: Vec<String>,
    #[serde(default)]
    several: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct QuestionsInput {
    questions: Vec<QuestionInput>,
}

/// What the agent asks the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Questions(Vec<AskedQuestion>);

impl Questions {
    /// The reply the owner sees: each question, then its choices.
    pub(super) fn reply_text(&self) -> String {
        in_chat(&self.0)
    }
}

fn result(call_id: String, disposition: &'static str, detail: &str) -> ModelToolResult {
    ModelToolResult {
        images: Default::default(),
        call_id,
        content: json!({ "version": 1, "disposition": disposition, "detail": detail }).to_string(),
    }
}

/// Trimmed, bounded, single-paragraph text, or why it is not acceptable.
fn clean(text: &str, limit: usize, allow_newlines: bool) -> Result<String, &'static str> {
    let text = text.trim();
    if text.is_empty() {
        return Err("text must not be empty");
    }
    if text.len() > limit {
        return Err("text is too long");
    }
    if text
        .chars()
        .any(|c| c.is_control() && !(allow_newlines && matches!(c, '\n' | '\t')))
    {
        return Err("text contains unsupported control characters");
    }
    Ok(text.to_owned())
}

pub(super) fn parse_plan(arguments: &str) -> Result<Vec<PlanStep>, &'static str> {
    let input: PlanInput = serde_json::from_str(arguments).map_err(|_| {
        "arguments must be {\"steps\": [{\"title\": string, \"status\": \"pending\" | \"in_progress\" | \"done\" | \"blocked\", \"detail\"?: string}]}"
    })?;
    if input.steps.is_empty() {
        return Err("a plan needs at least one stage");
    }
    if input.steps.len() > MAX_PLAN_STEPS {
        return Err("a plan has at most 12 stages");
    }
    input
        .steps
        .into_iter()
        .enumerate()
        .map(|(index, step)| {
            let detail = if step.detail.trim().is_empty() {
                String::new()
            } else {
                clean(&step.detail, MAX_STEP_DETAIL_BYTES, false)?
            };
            Ok(PlanStep {
                id: format!("stage-{}", index + 1),
                title: clean(&step.title, MAX_STEP_TITLE_BYTES, false)?,
                detail: match step.status {
                    StepStatus::InProgress if detail.is_empty() => "In progress".into(),
                    _ => detail,
                },
                complete: step.status == StepStatus::Done,
                blocked: step.status == StepStatus::Blocked,
            })
        })
        .collect()
}

pub(super) fn parse_questions(arguments: &str) -> Result<Questions, &'static str> {
    let input = serde_json::from_str::<QuestionsInput>(arguments)
        .map(|input| input.questions)
        // One question without the list around it says the same.
        .or_else(|_| serde_json::from_str::<QuestionInput>(arguments).map(|one| vec![one]))
        .map_err(|_| {
            "arguments must be {\"questions\": [{\"question\": string, \"choices\"?: [string], \"several\"?: boolean}]}"
        })?;
    if input.is_empty() {
        return Err("ask at least one question");
    }
    if input.len() > MAX_QUESTIONS {
        return Err("ask at most four questions at once");
    }
    let read = |one: QuestionInput| {
        if one.choices.len() > MAX_CHOICES {
            return Err("give at most six choices");
        }
        let choice = |text: &String| {
            clean(text, MAX_CHOICE_CHARS * 4, false).map(|text| AskedChoice::read(&text))
        };
        Ok(AskedQuestion {
            text: clean(&one.question, MAX_QUESTION_CHARS * 4, true)?,
            several: one.several && one.choices.len() > 1,
            choices: one.choices.iter().map(choice).collect::<Result<_, _>>()?,
        })
    };
    Ok(Questions(
        input.into_iter().map(read).collect::<Result<_, _>>()?,
    ))
}

impl RuntimeService {
    /// Shows the agent's stages for the run. A refusal goes back to the model.
    pub(super) fn record_agent_plan(
        &self,
        run: RunId,
        call: &ModelToolCall,
    ) -> Result<ModelToolResult, RuntimeError> {
        let steps = match parse_plan(&call.arguments) {
            Ok(steps) => steps,
            Err(reason) => return Ok(result(call.id.clone(), "rejected", reason)),
        };
        self.emit_for_run(AppEvent::PlanUpdated { run_id: run, steps }, run)?;
        Ok(result(
            call.id.clone(),
            "recorded",
            "The owner sees these stages. Send the whole list again when a stage changes.",
        ))
    }

    /// Records the questions. The caller ends the run after this round.
    pub(super) fn record_agent_question(
        &self,
        run: RunId,
        call: &ModelToolCall,
    ) -> Result<(ModelToolResult, Option<Questions>), RuntimeError> {
        let asked = match parse_questions(&call.arguments) {
            Ok(asked) => asked,
            Err(reason) => return Ok((result(call.id.clone(), "rejected", reason), None)),
        };
        let first = &asked.0[0];
        self.emit_for_run(
            AppEvent::QuestionAsked {
                run_id: run,
                question: first.text.clone(),
                choices: first.choices.iter().map(|one| one.text.clone()).collect(),
                questions: asked.0.clone(),
            },
            run,
        )?;
        Ok((
            result(
                call.id.clone(),
                "asked",
                "The owner sees this now, and the run ends here. The answers arrive as their next message.",
            ),
            Some(asked),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plan_keeps_its_order_and_maps_each_status() {
        let steps = parse_plan(
            r#"{"steps":[{"title":"Read the code","status":"done"},{"title":"Fix it","status":"in_progress"},{"title":"Ship","status":"blocked","detail":"Needs CI"}]}"#,
        )
        .unwrap();
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].id, "stage-1");
        assert!(steps[0].complete && !steps[0].blocked);
        assert!(!steps[1].complete && steps[1].detail == "In progress");
        assert!(steps[2].blocked && steps[2].detail == "Needs CI");
    }

    #[test]
    fn a_bad_plan_is_refused_with_a_reason() {
        assert!(parse_plan(r#"{"steps":[]}"#).is_err());
        assert!(parse_plan(r#"{"steps":[{"title":"  ","status":"done"}]}"#).is_err());
        assert!(parse_plan(r#"{"steps":[{"title":"x","status":"later"}]}"#).is_err());
        assert!(parse_plan(r#"{"steps":[{"title":"x","status":"done","owner":"me"}]}"#).is_err());
        let thirteen = (0..13)
            .map(|i| format!(r#"{{"title":"s{i}","status":"pending"}}"#))
            .collect::<Vec<_>>()
            .join(",");
        assert!(parse_plan(&format!(r#"{{"steps":[{thirteen}]}}"#)).is_err());
        assert!(parse_plan(r#"{"steps":[{"title":"a\u0007b","status":"done"}]}"#).is_err());
    }

    #[test]
    fn a_question_shows_its_choices_under_it() {
        let words = |arguments: &str| parse_questions(arguments).map(|asked| asked.reply_text());
        assert_eq!(
            words(r#"{"questions":[{"question":"Which database?","choices":["(Recommended) SQLite","Postgres"]}]}"#).unwrap(),
            "Which database?\n\n- SQLite\n- Postgres"
        );
        assert_eq!(
            words(r#"{"questions":[{"question":"Which database?"},{"question":"Which days?","choices":["Monday","Friday"],"several":true}]}"#).unwrap(),
            "1. Which database?\n2. Which days?\n   - Monday\n   - Friday"
        );
        // One question can stand without the list.
        assert_eq!(words(r#"{"question":"Go on?"}"#).unwrap(), "Go on?");
        let long = "\u{44f}".repeat(MAX_CHOICE_CHARS);
        let letters = format!(r#"{{"question":"Which?","choices":["{long}"]}}"#);
        assert!(parse_questions(&letters).is_ok());
        for refused in [
            r#"{"question":""}"#,
            r#"{"questions":[]}"#,
            r#"{"questions":[{"question":"q","choices":["a",""]}]}"#,
            r#"{"question":"q","choices":["a","b","c","d","e","f","g"]}"#,
            r#"{"questions":[{"question":"q"},{"question":"q"},{"question":"q"},{"question":"q"},{"question":"q"}]}"#,
        ] {
            assert!(parse_questions(refused).is_err(), "{refused}");
        }
    }

    #[test]
    fn both_tools_have_small_closed_schemas() {
        for definition in [plan_tool_definition(), ask_tool_definition()] {
            assert_eq!(definition.parameters["additionalProperties"], false);
            assert!(definition.description.len() < 320);
        }
    }
}
