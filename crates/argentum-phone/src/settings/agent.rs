// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent goes by: instructions, memory, corrections, checks, its own commands
//! and its voice.

use argentum_view::{
    domain::{
        AppCommand,
        hooks::{DEFAULT_HOOK_TIMEOUT_MS, HookPoint},
        learning::{LearningCase, WorkflowRevision},
    },
    forms::Form,
    hooks::{follows, time, tool, when},
    say,
    settings::Place,
    voice::{Reading, SAMPLE},
};

use crate::{
    Layer, Phone,
    page::{Paper, Row, Tone},
};

/// The file of a line such as "#2 app/AGENTS.md", with its folder.
fn instruction_file(label: &str) -> (&str, &str) {
    let path = label
        .split_once(' ')
        .filter(|(number, _)| number.starts_with('#'))
        .map_or(label, |(_, path)| path);
    path.rsplit_once(['/', '\\'])
        .map_or((path, ""), |(folder, file)| (file, folder))
}

impl Phone {
    pub(super) fn agent(&self, paper: &mut Paper) {
        let known = &self.known;
        let count = say::holds;
        self.way(
            paper,
            Place::Instructions,
            count(Place::Instructions, known.instructions.len()),
        );
        self.way(
            paper,
            Place::Memory,
            count(Place::Memory, known.memory.len()),
        );
        self.way(
            paper,
            Place::Corrections,
            count(Place::Corrections, self.corrected().count()),
        );
        let checks = known.checks().len();
        if checks > 0 {
            self.way(paper, Place::Checks, count(Place::Checks, checks));
        }
        self.way(paper, Place::Hooks, count(Place::Hooks, known.hooks.len()));
        let voice = self.book.get("voice.name");
        self.way(paper, Place::Voice, voice.word());
        self.group(paper, Place::Agent, "Web");
    }

    pub(super) fn instructions(&self, paper: &mut Paper) {
        if self.known.instructions.is_empty() {
            paper.words(tr!("No AGENTS.md in this project"));
        }
        for (ix, line) in self.known.instructions.iter().enumerate() {
            let (file, folder) = instruction_file(&line.label);
            let path = if folder.is_empty() {
                file.to_owned()
            } else {
                format!("{folder}/{file}")
            };
            paper
                .open(format!("file:{ix}"), file, "", move |phone| {
                    phone.view_file(&path);
                })
                .note(folder)
                .icon("file");
        }
    }

    pub(super) fn memory(&self, paper: &mut Paper) {
        paper
            .open("add", tr!("Add a memory"), "", |phone| {
                phone.open_form(Form::Memory);
            })
            .at_once()
            .icon("plus");
        for note in &self.known.memory {
            let (edited, gone, text) = (note.clone(), note.clone(), &note.text);
            paper
                .open(format!("memory:{}", note.id), text, "", move |phone| {
                    let id = edited.id;
                    phone.write_text(tr!("Memory"), &edited.text, 3, move |phone, text| {
                        if !text.is_empty() {
                            let text = text.to_owned();
                            phone.command(AppCommand::UpdateMemoryNote { id, text });
                        }
                    });
                })
                .press(
                    format!("forget:{}", note.id),
                    tr!("Forget: {text}", text),
                    Tone::Quiet,
                    move |phone| {
                        phone.take_away(
                            tr!("Forgotten"),
                            AppCommand::DeleteMemoryNote { id: gone.id },
                            AppCommand::AddMemoryNote {
                                text: gone.text.clone(),
                            },
                        );
                    },
                )
                .with_icon("trash");
        }
    }

    // Corrections

    /// The corrections of the owner. The rest are Argentum's own.
    fn corrected(&self) -> impl Iterator<Item = &LearningCase> {
        let learning = self.known.learning.iter();
        learning
            .flat_map(|learning| &learning.state.cases)
            .filter(|case| case.id > 0)
    }

    fn steps(&self) -> String {
        let learning = self.known.learning.as_ref();
        learning
            .and_then(|learning| learning.state.current_text())
            .unwrap_or_default()
            .to_owned()
    }

    pub(super) fn corrections(&self, paper: &mut Paper, layer: &Layer) {
        paper
            .open("add", tr!("Add a correction"), "", |phone| {
                phone.open_form(Form::Correction);
            })
            .at_once()
            .icon("plus");
        for case in self.corrected() {
            let gone = case.clone();
            let row = Row::Buttons { all: Vec::new() };
            paper
                .row(format!("case:{}", case.id), &case.correction, row)
                .note(case.expected.join(", "))
                .press(
                    format!("gone:{}", case.id),
                    tr!("Remove: {correction}", correction = case.correction),
                    Tone::Quiet,
                    move |phone| {
                        phone.take_away(
                            tr!("Correction removed"),
                            AppCommand::RemoveCorrection { case_id: gone.id },
                            AppCommand::AddCorrection {
                                correction: gone.correction.clone(),
                                expected: gone.expected.clone(),
                            },
                        );
                    },
                )
                .with_icon("trash");
        }
        let Some(learning) = &self.known.learning else {
            return;
        };
        paper.section(tr!("Steps"));
        if let Some(notice) = learning.notice.as_ref().filter(|_| learning.refused) {
            paper.trouble(notice);
        }
        let model = self.known.selected().map_or_else(String::new, |profile| {
            self.known.model_name(&profile.id, &profile.model)
        });
        let busy = learning.operation.is_some();
        if let Some(run) = learning.operation {
            paper.button(
                "stop",
                tr!("{model} is working", model),
                tr!("Stop"),
                Tone::Plain,
                move |phone| phone.command(AppCommand::CancelRun { run_id: run }),
            );
        } else if self.corrected().next().is_some() {
            paper
                .button(
                    "write",
                    tr!("Write better steps from these"),
                    tr!("Write"),
                    Tone::Plain,
                    |phone| phone.command(AppCommand::DraftWorkflow { text: None }),
                )
                .note(model);
        }
        let state = &learning.state;
        for revision in state.revisions.iter().rev() {
            if state.current != Some(revision.id) {
                self.revision(paper, revision, busy, layer);
            }
        }
        let label = match state.current {
            Some(id) => tr!("Steps, version {id}", id),
            None => tr!("Argentum's own steps").to_owned(),
        };
        let own = Row::Buttons { all: Vec::new() };
        let mut row = paper.row("steps", label, own).note(tr!("In use"));
        if state.current.is_some() {
            row = row.press("edit", tr!("Edit the steps"), Tone::Quiet, |phone| {
                let now = phone.steps();
                let before = now.clone();
                phone.write_text(tr!("Steps"), &now, 8, move |phone, text| {
                    if !text.is_empty() && text != before {
                        let text = Some(text.to_owned());
                        phone.command(AppCommand::DraftWorkflow { text });
                    }
                });
            });
            row = row.with_icon("pencil");
        }
        if !state.history.is_empty() && !busy {
            row.press("older", tr!("Go back"), Tone::Plain, |phone| {
                phone.command(AppCommand::RollBackWorkflow);
            });
        }
    }

    fn revision(&self, paper: &mut Paper, revision: &WorkflowRevision, busy: bool, layer: &Layer) {
        let Some(learning) = &self.known.learning else {
            return;
        };
        let id = revision.id;
        let compared = revision
            .comparison
            .as_ref()
            .filter(|comparison| comparison.baseline == learning.state.current);
        let note = match compared {
            Some(comparison) => tr!(
                "{better} better, {worse} worse",
                better = comparison.improved(),
                worse = comparison.regressed()
            ),
            None => count!(
                learning.most_requests,
                "Comparing takes up to {n} request",
                "Comparing takes up to {n} requests"
            ),
        };
        let name = format!("version:{id}");
        let group = name.clone();
        let open = layer.is_open(&name);
        let row = paper
            .open(name, tr!("Version {id}", id), "", move |phone| {
                phone.unfold(&group);
            })
            .folds(open)
            .note(note);
        match compared {
            _ if busy => {}
            Some(comparison) => {
                // A version that is worse somewhere is only used when that is said.
                let worse = comparison.regressed() > 0;
                let label = if worse { tr!("Use anyway") } else { tr!("Use") };
                row.press(format!("use:{id}"), label, Tone::Plain, move |phone| {
                    phone.command(AppCommand::ApproveWorkflow {
                        revision_id: id,
                        accept_regressions: worse,
                    });
                });
            }
            None => {
                row.press(
                    format!("compare:{id}"),
                    tr!("Compare"),
                    Tone::Plain,
                    move |phone| phone.command(AppCommand::CompareWorkflow { revision_id: id }),
                );
            }
        }
        if open {
            paper.words(&revision.text);
        }
    }

    // Checks

    pub(super) fn checks(&self, paper: &mut Paper) {
        let checks = self.known.checks();
        if checks.is_empty() {
            paper.words(tr!("No checks in this project"));
        }
        for check in checks {
            let name = check.name.clone();
            let row = Row::Buttons { all: Vec::new() };
            let row = paper
                .row(format!("check:{name}"), &name, row)
                .note(check.missing.clone().unwrap_or_default());
            if !check.approved.is_empty() {
                let (approved, gone) = (check.approved.clone(), name.clone());
                row.press(
                    format!("gone:{name}"),
                    tr!("Remove {id}", id = name),
                    Tone::Quiet,
                    move |phone| {
                        phone.revoke(&approved, tr!("{name} asks again", name = gone));
                    },
                )
                .with_icon("trash");
            } else if check.missing.is_none() {
                let runner = check.runner.clone();
                row.press(
                    format!("review:{name}"),
                    tr!("Review"),
                    Tone::Plain,
                    move |phone| {
                        let runner = runner.clone();
                        phone.command(AppCommand::ReviewProjectVerification { runner });
                    },
                );
            }
        }
    }

    /// Asks about a command that would run as a check without asking again.
    pub(crate) fn ask_about_check(&mut self) {
        let Some(review) = self.known.review.clone() else {
            return;
        };
        let command = std::iter::once(&review.program)
            .chain(&review.args)
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        self.ask(
            tr!("Use this check?"),
            tr!("Runs in {cwd} without asking again", cwd = review.cwd),
            tr!("Use it"),
            move |phone| {
                phone.known.review = None;
                phone.command(AppCommand::ApproveProjectVerification {
                    runner: review.runner.clone(),
                    expected_binding: Some(review.binding.clone()),
                });
            },
        );
        self.with_facts(vec![(tr!("Command").to_owned(), command)]);
        self.leave_with(|phone| phone.known.review = None);
    }

    // Commands around its work

    pub(super) fn hooks(&self, paper: &mut Paper) {
        paper
            .open("add", tr!("Add a command"), "", |phone| {
                phone.open_form(Form::Hook);
            })
            .at_once()
            .icon("plus");
        for point in HookPoint::ALL {
            paper.section(when(point));
            for hook in self.known.hooks.iter().filter(|hook| hook.point == point) {
                let limit = (hook.timeout_ms != DEFAULT_HOOK_TIMEOUT_MS)
                    .then(|| tr!("At most {time}", time = time(hook.timeout_ms)));
                let about = hook.tool.as_deref().map(|id| tool(id).to_owned());
                let after = Some(follows(point).to_owned()).filter(|text| !text.is_empty());
                let about = [about, limit, after].into_iter().flatten();
                let gone = hook.clone();
                paper
                    .exact(hook.line())
                    .note(about.collect::<Vec<_>>().join(", "))
                    .press(
                        format!("gone:{}", hook.id),
                        tr!("Remove {line}", line = hook.line()),
                        Tone::Quiet,
                        move |phone| {
                            phone.take_away(
                                tr!("Command removed"),
                                AppCommand::RemoveAgentHook {
                                    hook_id: gone.id.clone(),
                                },
                                AppCommand::AddAgentHook { hook: gone.clone() },
                            );
                        },
                    )
                    .with_icon("trash");
            }
        }
    }

    // Its voice

    pub(super) fn voice_page(&self, paper: &mut Paper) {
        self.group(paper, Place::Voice, "Speaking");
        if !self.voice.speaks() {
            return;
        }
        let trying = self.voice.reading() == Some(Reading::Sample);
        let label = if trying { tr!("Stop") } else { tr!("Play") };
        paper.button("sample", tr!("Sample"), label, Tone::Plain, move |phone| {
            if trying {
                phone.voice.stop_reading();
            } else {
                phone.voice.read(Reading::Sample, SAMPLE);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::instruction_file;

    #[test]
    fn an_instruction_file_is_named_with_its_folder() {
        assert_eq!(instruction_file("#1 AGENTS.md"), ("AGENTS.md", ""));
        assert_eq!(
            instruction_file("#2 crates/a b/AGENTS.md"),
            ("AGENTS.md", "crates/a b")
        );
    }
}
