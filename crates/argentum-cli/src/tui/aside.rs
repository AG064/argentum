// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `/btw`: questions about the session that do not become a part of it.

use std::future::Future;

use argentum_domain::SessionId;
use argentum_runtime::{AsideAnswer, AsideTurn};
use tokio_util::sync::CancellationToken;

use super::{TuiAction, TuiState};
use crate::HostError;

/// The question that is being answered.
struct Asked {
    question: String,
    stop: CancellationToken,
}

/// The talk beside the open session. It is in memory only.
#[derive(Default)]
pub(super) struct Asides {
    session: Option<SessionId>,
    turns: Vec<AsideTurn>,
    asked: Option<Asked>,
}

impl Asides {
    /// Notes a question, and gives what was asked before it and the way to stop it.
    pub(super) fn next(
        &mut self,
        session: SessionId,
        question: &str,
    ) -> (Vec<AsideTurn>, CancellationToken) {
        if self.session != Some(session) {
            self.turns.clear();
            self.session = Some(session);
        }
        let stop = CancellationToken::new();
        self.asked = Some(Asked {
            question: question.to_owned(),
            stop: stop.clone(),
        });
        (self.turns.clone(), stop)
    }

    /// Stops the answer. Says whether one was coming.
    pub(super) fn stop(&self) -> bool {
        let Some(asked) = &self.asked else {
            return false;
        };
        asked.stop.cancel();
        true
    }
}

impl TuiState {
    pub(super) fn aside_command(&mut self, prompt: &str) -> TuiAction {
        let question = prompt
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest.trim());
        let refused = match question {
            "" => Some("Usage: /btw QUESTION. The answer comes from this conversation and does not become a part of it. /btw stop ends an answer."),
            "stop" if self.asides.stop() => None,
            "stop" => Some("There is no answer to stop."),
            _ if self.asides.asked.is_some() => {
                Some("Wait for the answer, or end it with /btw stop.")
            }
            _ if self.active_session_id.is_none() => {
                Some("There is no conversation to ask about yet.")
            }
            _ => None,
        };
        if let Some(why) = refused {
            self.append_system(why);
            return TuiAction::Redraw;
        }
        let Some(session) = self.active_session_id.filter(|_| question != "stop") else {
            return TuiAction::Redraw;
        };
        self.append_system(&format!("On the side: {question}"));
        self.status = "Waiting for the answer on the side".into();
        TuiAction::AskAside {
            session,
            question: question.to_owned(),
        }
    }

    pub(super) fn aside_answered(&mut self, answer: &str) {
        if let Some(asked) = &self.asides.asked {
            self.asides.turns.push(AsideTurn {
                question: asked.question.clone(),
                answer: answer.to_owned(),
            });
        }
        // Another session may have been opened meanwhile.
        if self.active_session_id == self.asides.session {
            self.append_system(answer);
        } else {
            self.append_system(&format!("Answer from the earlier session:\n{answer}"));
        }
    }

    pub(super) fn aside_ended(&mut self) {
        let asked = self.asides.asked.take();
        self.status = if asked.is_some_and(|asked| asked.stop.is_cancelled()) {
            "Stopped the answer on the side".into()
        } else {
            "Answered on the side".into()
        };
    }
}

/// Waits for the answer, and gives it or why there is none. A question that was stopped
/// has neither.
pub(super) async fn heard(
    answer: impl Future<Output = Result<AsideAnswer, HostError>>,
    stop: &CancellationToken,
) -> (Option<String>, Result<(), String>) {
    match answer.await {
        Ok(answer) => (Some(answer.text), Ok(())),
        Err(_) if stop.is_cancelled() => (None, Ok(())),
        Err(error) => (None, Err(error.to_string())),
    }
}
