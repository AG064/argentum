// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Learn from corrections section of Settings.

use std::rc::Rc;

use argentum_domain::learning::{Comparison, LearningCost, LearningState};
use argentum_domain::modules::LEARNING_CAPABILITY;
use argentum_domain::{AppCommand, HarnessSnapshot, RunId};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::{App, LearningCaseView, MainWindow, WorkflowVersionView};

pub(crate) struct Update<'a> {
    pub state: &'a LearningState,
    pub most_requests: u64,
    pub notice: Option<&'a str>,
    pub refused: bool,
    pub operation: Option<RunId>,
}

pub(crate) fn apply_module(window: &MainWindow, snapshot: &HarnessSnapshot) {
    window.global::<App>().set_learning_on(
        snapshot
            .capabilities
            .iter()
            .any(|item| item.id == LEARNING_CAPABILITY && item.enabled),
    );
}

fn id(id: i64) -> i32 {
    i32::try_from(id).unwrap_or(0)
}

fn results(comparison: &Comparison) -> String {
    let word = |passed| if passed { "right" } else { "wrong" };
    comparison
        .results
        .iter()
        .map(|result| {
            format!(
                "{}{}: {} before, {} now. {}",
                result.repository,
                if result.unseen { " (new to it)" } else { "" },
                word(result.before),
                word(result.after),
                result.correction
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn cost(comparison: &Comparison) -> String {
    let line = |cost: LearningCost| {
        format!(
            "{} requests, {} tokens in, {} out",
            cost.requests, cost.input_tokens, cost.output_tokens
        )
    };
    format!(
        "Model: {}. Cost before: {}. Cost now: {}.",
        comparison.model,
        line(comparison.before_cost),
        line(comparison.after_cost)
    )
}

pub(crate) fn apply(window: &MainWindow, update: Update<'_>) {
    let app = window.global::<App>();
    let state = update.state;
    app.set_learning_notice(update.notice.unwrap_or_default().into());
    app.set_learning_refused(update.refused);
    app.set_learning_busy(update.operation.is_some());
    app.set_learning_operation(
        update
            .operation
            .map(|run| run.to_string())
            .unwrap_or_default()
            .into(),
    );
    app.set_learning_most_requests(update.most_requests as i32);
    app.set_learning_built_in(state.current.is_none());
    app.set_learning_can_roll_back(!state.history.is_empty());
    app.set_learning_cases(ModelRc::new(VecModel::from(
        state
            .cases
            .iter()
            .map(|case| LearningCaseView {
                id: id(case.id),
                correction: case.correction.clone().into(),
                detail: format!("{}: {}", case.repository, case.expected.join("; ")).into(),
            })
            .collect::<Vec<_>>(),
    )));
    app.set_learning_versions(ModelRc::new(VecModel::from(
        state
            .revisions
            .iter()
            .rev()
            .map(|revision| {
                let comparison = revision.comparison.as_ref();
                WorkflowVersionView {
                    id: id(revision.id),
                    text: revision.text.clone().into(),
                    in_use: state.current == Some(revision.id),
                    compared: comparison.is_some(),
                    current: comparison.is_some_and(|c| c.baseline == state.current),
                    regressed: comparison.is_some_and(|c| c.regressed() > 0),
                    summary: comparison
                        .map(|c| format!("{} improved, {} got worse", c.improved(), c.regressed()))
                        .unwrap_or_default()
                        .into(),
                    cost: comparison.map(cost).unwrap_or_default().into(),
                    results: comparison.map(results).unwrap_or_default().into(),
                }
            })
            .collect::<Vec<_>>(),
    )));
}

pub(crate) fn connect(window: &MainWindow, dispatch: Rc<impl Fn(AppCommand) + 'static>) {
    let app = window.global::<App>();
    let send = dispatch.clone();
    app.on_learning_refresh(move || send(AppCommand::LoadLearning));
    let send = dispatch.clone();
    app.on_learning_add(move |correction, expected| {
        send(AppCommand::AddCorrection {
            correction: correction.into(),
            expected: expected.lines().map(str::to_owned).collect(),
        });
    });
    let send = dispatch.clone();
    app.on_learning_remove(move |id| send(AppCommand::RemoveCorrection { case_id: id.into() }));
    let send = dispatch.clone();
    app.on_learning_draft(move |text| {
        send(AppCommand::DraftWorkflow {
            text: (!text.trim().is_empty()).then(|| text.into()),
        });
    });
    let send = dispatch.clone();
    app.on_learning_compare(move |id| {
        send(AppCommand::CompareWorkflow {
            revision_id: id.into(),
        });
    });
    let send = dispatch.clone();
    app.on_learning_approve(move |id, accept_regressions| {
        send(AppCommand::ApproveWorkflow {
            revision_id: id.into(),
            accept_regressions,
        });
    });
    let send = dispatch.clone();
    app.on_learning_roll_back(move || send(AppCommand::RollBackWorkflow));
    app.on_learning_stop(move |run| {
        if let Ok(run_id) = run.parse() {
            dispatch(AppCommand::CancelRun { run_id });
        }
    });
}
