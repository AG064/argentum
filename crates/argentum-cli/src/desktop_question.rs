// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Lets the owner answer a request to use an application beside that
//! application, in the app and in the terminal chat. The answer goes the same
//! way as one given in Argentum.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use argentum_domain::{AppCommand, AppEvent, ApprovalId, ApprovalScope};
use argentum_extensions::desktop_ask::{self, Answer, Panel, Question};
use tokio::sync::broadcast::error::RecvError;

use crate::{CommandHost, LocalCommandHandle};

/// The window that was in use when a question came up.
static USED: Mutex<Option<(ApprovalId, isize)>> = Mutex::new(None);

/// Asks for as long as it is kept.
pub(crate) struct Questions(tokio::task::JoinHandle<()>);

impl Drop for Questions {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Puts the application back in front, when the owner had to leave it to
/// approve in Argentum.
pub(crate) fn before_dispatch(command: &AppCommand) {
    let (AppCommand::ApproveTool { approval_id, .. } | AppCommand::RejectTool { approval_id }) =
        command
    else {
        return;
    };
    let used = USED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take_if(|(id, _)| id == approval_id);
    if let (AppCommand::ApproveTool { .. }, Some((_, window))) = (command, used) {
        desktop_ask::return_to(window);
    }
}

pub(crate) fn start(host: &CommandHost, tokio: &tokio::runtime::Handle) -> Questions {
    let mut events = host.subscribe();
    let local = host.local_handle();
    let handle = tokio.clone();
    Questions(tokio.spawn(async move {
        let mut open: HashMap<ApprovalId, Panel> = HashMap::new();
        loop {
            let event = match events.recv().await {
                Ok(event) => Some(event),
                Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            };
            open.retain(|id, _| local.runtime.desktop_question(*id).is_some());
            if let Some(AppEvent::ApprovalRequested(approval)) = event {
                if let Some(panel) = ask(&local, &handle, approval.id) {
                    open.insert(approval.id, panel);
                }
            }
        }
    }))
}

fn ask(
    local: &LocalCommandHandle,
    tokio: &tokio::runtime::Handle,
    approval_id: ApprovalId,
) -> Option<Panel> {
    let question = local.runtime.desktop_question(approval_id)?;
    *USED.lock().unwrap_or_else(PoisonError::into_inner) =
        desktop_ask::in_front(&question.window).map(|window| (approval_id, window));
    let (local, tokio) = (local.clone(), tokio.clone());
    desktop_ask::ask(
        Question {
            window: question.window,
            steps: question.steps?,
        },
        move |answer| {
            let command = match answer {
                Answer::Allow => AppCommand::ApproveTool {
                    approval_id,
                    scope: ApprovalScope::Once,
                },
                Answer::AllowRun => AppCommand::ApproveTool {
                    approval_id,
                    scope: ApprovalScope::Run,
                },
                Answer::Refuse => AppCommand::RejectTool { approval_id },
            };
            tokio.spawn(async move {
                if let Err(error) = local.dispatch(command).await {
                    tracing::warn!(%error, "the answer beside an application was not taken");
                }
            });
        },
    )
}
