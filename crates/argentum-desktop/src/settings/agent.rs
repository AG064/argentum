// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Agent: what it is told, what it remembers and how it checks its work.

use std::path::{Path, PathBuf};

use argentum_view::{
    domain::{AppCommand, learning::WorkflowRevision, memory::MemoryNote},
    settings::Place,
};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, relative};

use super::{Key, Settings, allow::Question, form::Form};
use crate::{
    icons::icon_at,
    kit::{input, live_dot, name, row},
    theme::theme,
};

/// The file and its folder, from what the runtime calls it: `#1 crates/store/AGENTS.md`.
fn instruction_file(label: &str) -> (String, String) {
    let path = label
        .split_once(' ')
        .filter(|(number, _)| number.starts_with('#'))
        .map_or(label, |(_, path)| path);
    match path.rsplit_once(['/', '\\']) {
        Some((folder, file)) => (file.to_owned(), folder.to_owned()),
        None => (path.to_owned(), String::new()),
    }
}

impl Settings {
    pub(super) fn agent(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let count = |number: usize| (number > 0).then(|| SharedString::from(number.to_string()));
        let known = &self.known;
        let mut rows = vec![
            self.go(
                None,
                "Instructions",
                count(known.instructions.len()),
                Place::Instructions,
                cx,
            ),
            self.go(None, "Memory", count(known.memory.len()), Place::Memory, cx),
        ];
        if self.book.has_place(Place::Corrections) {
            rows.push(self.go(
                None,
                "Corrections",
                count(self.corrected().count()),
                Place::Corrections,
                cx,
            ));
        }
        rows.push(self.go(
            None,
            "Checks",
            count(known.checks().len()),
            Place::Checks,
            cx,
        ));
        if self.book.has_place(Place::Hooks) {
            rows.push(self.go(None, "Hooks", count(known.hooks.len()), Place::Hooks, cx));
        }
        if self.book.has_place(Place::Voice) {
            let voice = self.book.get("voice.name").word().to_owned();
            rows.push(self.go(
                None,
                "Voice",
                (!voice.is_empty()).then(|| voice.into()),
                Place::Voice,
                cx,
            ));
        }
        let mut sections = vec![self.section("", rows, cx)];
        sections.extend(self.group(Place::Agent, "Web", Vec::new(), cx));
        sections
    }

    /// The folder of the open project.
    pub fn here(&self) -> Option<PathBuf> {
        let here = self.known.projects.iter().find(|project| project.current);
        here.map(|project| PathBuf::from(&project.workspace_root))
    }

    pub(super) fn instructions(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if self.known.instructions.is_empty() {
            return vec![self.nothing("No AGENTS.md in this project", cx)];
        }
        let here = self.here();
        let rows = self
            .known
            .instructions
            .iter()
            .enumerate()
            .map(|(ix, line)| {
                let (file, folder) = instruction_file(&line.label);
                let path = Path::new(&folder).join(&file);
                let path = here.as_ref().map_or(path.clone(), |here| here.join(&path));
                let folder = (!folder.is_empty()).then(|| folder.into());
                row(
                    name(file, folder, cx),
                    self.press(format!("open {ix}"), "Open", cx, move |_, _, cx| {
                        cx.open_with_system(&path);
                    }),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        vec![self.section("", rows, cx)]
    }

    pub(super) fn memory(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = self.adding(Form::Memory, "Add a memory", cx);
        for note in &self.known.memory {
            let key = Key::Memory(note.id);
            if let Some(field) = self.is_typing(&key) {
                rows.push(
                    div()
                        .min_h(look.space(50.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .child(
                            input(&look)
                                .flex_1()
                                .min_w_0()
                                .border_color(look.silver)
                                .child(field.clone()),
                        )
                        .into_any_element(),
                );
                continue;
            }
            let text = &note.text;
            rows.push(
                self.line(text.clone().into(), cx)
                    .child(self.pen(key, format!("Edit: {text}"), cx))
                    .child(self.bin(
                        format!("memory {}", note.id),
                        format!("Forget: {text}"),
                        cx,
                        {
                            let note = note.clone();
                            move |this, _, cx| this.forget(note.clone(), cx)
                        },
                    ))
                    .into_any_element(),
            );
        }
        vec![self.section("", rows, cx)]
    }

    pub fn forget(&mut self, note: MemoryNote, cx: &mut Context<Self>) {
        self.remove(
            "Forgotten",
            AppCommand::DeleteMemoryNote { id: note.id },
            AppCommand::AddMemoryNote { text: note.text },
            cx,
        );
    }

    /// A sentence with buttons after it.
    pub fn line(&self, text: SharedString, cx: &Context<Self>) -> gpui::Div {
        let look = theme(cx);
        div()
            .w_full()
            .min_h(look.space(50.))
            .pl(px(16.))
            .pr(px(10.))
            .py(look.space(9.))
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pr(px(10.))
                    .text_size(look.size(13.5))
                    .line_height(relative(1.45))
                    .child(text),
            )
    }

    // Corrections

    /// The corrections of the owner, without the examples that come along.
    fn corrected(&self) -> impl Iterator<Item = &argentum_view::domain::learning::LearningCase> {
        let learning = self.known.learning.iter();
        learning
            .flat_map(|learning| &learning.state.cases)
            .filter(|case| case.id > 0)
    }

    /// The steps the agent follows now. Empty while it uses its own.
    pub fn steps(&self) -> String {
        let learning = self.known.learning.as_ref();
        learning
            .and_then(|learning| learning.state.current_text())
            .unwrap_or_default()
            .to_owned()
    }

    pub(super) fn corrections(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = self.adding(Form::Correction, "Add a correction", cx);
        for case in self.corrected() {
            let (id, correction, expected) =
                (case.id, case.correction.clone(), case.expected.clone());
            let text = name(correction.clone(), Some(expected.join(", ").into()), cx);
            rows.push(
                row(
                    text,
                    self.bin(
                        format!("correction {id}"),
                        format!("Remove: {correction}"),
                        cx,
                        move |this, _, cx| {
                            this.remove(
                                "Correction removed",
                                AppCommand::RemoveCorrection { case_id: id },
                                AppCommand::AddCorrection {
                                    correction: correction.clone(),
                                    expected: expected.clone(),
                                },
                                cx,
                            );
                        },
                    ),
                    cx,
                )
                .into_any_element(),
            );
        }
        let mut sections = vec![self.section("", rows, cx)];
        let Some(learning) = &self.known.learning else {
            return sections;
        };
        if let Some(notice) = learning.notice.as_ref().filter(|_| learning.refused) {
            sections.push(
                div()
                    .pt(look.space(12.))
                    .text_size(look.size(13.))
                    .text_color(look.danger)
                    .child(notice.clone())
                    .into_any_element(),
            );
        }
        let state = &learning.state;
        let model = self.known.selected().map_or_else(String::new, |profile| {
            self.known.model_name(&profile.id, &profile.model)
        });
        let mut learned = Vec::new();
        if let Some(run) = learning.operation {
            learned.push(
                row(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(live_dot("learning", cx))
                        .child(name(format!("{model} is working"), None, cx))
                        .into_any_element(),
                    self.press("stop-learning", "Stop", cx, move |this, _, cx| {
                        this.command(AppCommand::CancelRun { run_id: run }, cx);
                    }),
                    cx,
                )
                .into_any_element(),
            );
        } else {
            let can = self.corrected().next().is_some();
            if can {
                learned.push(
                    row(
                        name("Write better steps from these", Some(model.into()), cx),
                        self.press("write", "Write", cx, |this, _, cx| {
                            this.command(AppCommand::DraftWorkflow { text: None }, cx);
                        }),
                        cx,
                    )
                    .into_any_element(),
                );
            }
        }
        let busy = learning.operation.is_some();
        for revision in state.revisions.iter().rev() {
            learned.extend(self.revision(revision, busy, cx));
        }
        if self.is_typing(&Key::Steps).is_none() {
            let own = state.current.is_none();
            let label = match state.current {
                Some(id) => format!("Steps, version {id}"),
                None => "Argentum's own steps".to_owned(),
            };
            let mut end = div().flex().items_center().gap(px(6.));
            if !own {
                end = end.child(self.pen(Key::Steps, "Edit the steps", cx));
            }
            if !state.history.is_empty() && !busy {
                end = end.child(self.press("older", "Go back", cx, |this, _, cx| {
                    this.command(AppCommand::RollBackWorkflow, cx);
                }));
            }
            learned.push(row(name(label, Some("In use".into()), cx), end, cx).into_any_element());
        }
        if let Some(field) = self.is_typing(&Key::Steps) {
            learned.push(
                div()
                    .p(px(10.))
                    .child(
                        input(&look)
                            .w_full()
                            .h_auto()
                            .py(px(8.))
                            .border_color(look.silver)
                            .child(field.clone()),
                    )
                    .into_any_element(),
            );
        }
        sections.push(self.section("Steps", learned, cx));
        sections
    }

    /// One written version: what it says, how it did, and what can be done with it.
    fn revision(
        &self,
        revision: &WorkflowRevision,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let Some(learning) = &self.known.learning else {
            return Vec::new();
        };
        let (id, current) = (revision.id, learning.state.current);
        if current == Some(id) {
            return Vec::new();
        }
        // A comparison with steps that are no longer in use says nothing about today.
        let compared = revision
            .comparison
            .as_ref()
            .filter(|comparison| comparison.baseline == current);
        let detail = match compared {
            Some(comparison) => format!(
                "{} better, {} worse",
                comparison.improved(),
                comparison.regressed()
            ),
            None => format!("Comparing takes up to {} requests", learning.most_requests),
        };
        let mark = SharedString::from(format!("steps {id}"));
        let open = self.unfolded.contains(&mark);
        let end = if busy {
            div().into_any_element()
        } else if let Some(comparison) = compared {
            let worse = comparison.regressed() > 0;
            let label = if worse { "Use anyway" } else { "Use" };
            self.press(format!("use {id}"), label, cx, move |this, _, cx| {
                this.command(
                    AppCommand::ApproveWorkflow {
                        revision_id: id,
                        accept_regressions: worse,
                    },
                    cx,
                );
            })
        } else {
            self.press(
                format!("compare {id}"),
                "Compare",
                cx,
                move |this, _, cx| {
                    this.command(AppCommand::CompareWorkflow { revision_id: id }, cx);
                },
            )
        };
        let label = format!("Version {id}");
        let mut rows = vec![
            div()
                .flex()
                .items_center()
                .pr(px(10.))
                .child(
                    self.pressable(label.clone().into(), cx, move |this, _, cx| {
                        this.fold(mark.clone(), cx)
                    })
                    .aria_expanded(open)
                    .flex_1()
                    .child(icon_at(
                        if open {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        },
                        px(14.),
                        look.text_3,
                    ))
                    .child(name(label, Some(detail.into()), cx)),
                )
                .child(end)
                .into_any_element(),
        ];
        if open {
            rows.push(
                self.line(revision.text.clone().into(), cx)
                    .into_any_element(),
            );
        }
        rows
    }

    // Checks

    pub(super) fn checks(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut sections = Vec::new();
        let checks = self.known.checks();
        if checks.is_empty() {
            return vec![self.nothing("No checks in this project", cx)];
        }
        let rows = checks
            .into_iter()
            .map(|check| {
                let id = check.name.clone();
                let label = div()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .child(icon_at("terminal", px(15.), look.text_3))
                    .child(name(id.clone(), check.missing.clone().map(Into::into), cx))
                    .into_any_element();
                let control = if !check.approved.is_empty() {
                    let approved = check.approved.clone();
                    let gone = format!("{id} asks again");
                    self.bin(
                        format!("check {id}"),
                        format!("Remove {id}"),
                        cx,
                        move |this, _, cx| this.revoke(&approved, gone.clone(), cx),
                    )
                } else if check.missing.is_some() {
                    div().into_any_element()
                } else {
                    let runner = check.runner.clone();
                    self.press(format!("approve {id}"), "Review", cx, move |this, _, cx| {
                        let runner = runner.clone();
                        this.command(AppCommand::ReviewProjectVerification { runner }, cx);
                    })
                };
                row(label, control, cx).into_any_element()
            })
            .collect();
        sections.push(self.section("", rows, cx));
        if let Some(review) = self.known.review.clone() {
            let command = std::iter::once(review.program.clone())
                .chain(review.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            sections.push(self.asks(
                Question {
                    title: "Use this check?".into(),
                    command: Some(command.into()),
                    facts: Vec::new(),
                    text: format!("Runs in {} without asking again", review.cwd).into(),
                    yes: "Use it",
                },
                cx,
                move |this, cx| {
                    this.known.review = None;
                    this.command(
                        AppCommand::ApproveProjectVerification {
                            runner: review.runner.clone(),
                            expected_binding: Some(review.binding.clone()),
                        },
                        cx,
                    );
                    cx.notify();
                },
            ));
        }
        sections
    }
}

#[cfg(test)]
mod tests {
    use super::instruction_file;

    #[test]
    fn an_instruction_file_is_named_with_its_folder() {
        let file = |label: &str| instruction_file(label);
        assert_eq!(file("#1 AGENTS.md"), ("AGENTS.md".into(), String::new()));
        assert_eq!(
            file("#2 crates/a b/AGENTS.md"),
            ("AGENTS.md".into(), "crates/a b".into())
        );
    }
}
