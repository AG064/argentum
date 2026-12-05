// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Follows the events of one `argentum run` without losing its answer.
//!
//! The event channel is bounded. A model that streams many reasoning events can
//! outrun the terminal, and the channel then drops its oldest events. The reply
//! is stored before the run ends, so after a lag it is read back from the store.

use std::future::Future;

use argentum_domain::{AppEvent, RunId};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::sync::broadcast::Receiver;

/// What has been seen of a run, for reading its answer back after a lag.
#[derive(Debug, Default)]
pub(crate) struct RunTail {
    pub(crate) run_id: Option<RunId>,
    pub(crate) lagged: u64,
}

impl RunTail {
    /// The newest events are the ones the channel keeps, so the final status
    /// of the run names it even when everything before it was dropped.
    pub(crate) fn observe(&mut self, event: &AppEvent) {
        if let AppEvent::RunStatusChanged { run_id, .. } = event {
            self.run_id = Some(*run_id);
        }
    }

    /// The run whose answer must be read from the store, if events were lost.
    pub(crate) fn run_to_recover(&self) -> Option<RunId> {
        self.run_id.filter(|_| self.lagged > 0)
    }
}

/// What the human view of a run is asked to print.
pub(crate) enum RunOutput {
    Event(Box<AppEvent>),
    /// A line about the stream itself, for standard error.
    Notice(String),
}

/// Runs `command`, passing its events to `show`. Once events have been lost the
/// streamed reply has holes, so the rest of it is held back and the whole stored
/// answer is shown when the command ends, before the final status.
pub(crate) async fn follow_run<T>(
    events: &mut Receiver<AppEvent>,
    command: impl Future<Output = T>,
    answer: impl FnOnce(RunId) -> Option<String>,
    mut show: impl FnMut(RunOutput),
) -> T {
    let mut tail = RunTail::default();
    let mut held_text = String::new();
    let mut held_status = None;
    let mut handle = |event: Result<AppEvent, u64>,
                      tail: &mut RunTail,
                      show: &mut dyn FnMut(RunOutput)| match event {
        Err(skipped) => tail.lagged += skipped,
        Ok(event) => {
            tail.observe(&event);
            if tail.lagged > 0 {
                match &event {
                    AppEvent::AssistantDelta { text, .. } => {
                        held_text.push_str(text);
                        return;
                    }
                    AppEvent::RunStatusChanged { lifecycle, .. } if lifecycle.is_terminal() => {
                        held_status = Some(event);
                        return;
                    }
                    _ => {}
                }
            }
            show(RunOutput::Event(Box::new(event)));
        }
    };

    tokio::pin!(command);
    let mut open = true;
    let result = loop {
        tokio::select! {
            result = &mut command => break result,
            event = events.recv(), if open => match event {
                Ok(event) => handle(Ok(event), &mut tail, &mut show),
                Err(RecvError::Lagged(skipped)) => handle(Err(skipped), &mut tail, &mut show),
                Err(RecvError::Closed) => open = false,
            },
        }
    };
    loop {
        match events.try_recv() {
            Ok(event) => handle(Ok(event), &mut tail, &mut show),
            Err(TryRecvError::Lagged(skipped)) => handle(Err(skipped), &mut tail, &mut show),
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }

    if tail.lagged > 0 {
        let stored = tail
            .run_to_recover()
            .and_then(|run_id| Some((run_id, answer(run_id)?)));
        match stored {
            Some((run_id, text)) => {
                show(RunOutput::Notice(format!(
                    "argentum: skipped {} events; the whole answer follows",
                    tail.lagged
                )));
                show(RunOutput::Event(Box::new(AppEvent::AssistantDelta {
                    run_id,
                    text: format!("\n{text}"),
                })));
            }
            None => {
                show(RunOutput::Notice(format!(
                    "argentum: skipped {} events and no stored answer was found",
                    tail.lagged
                )));
                if let Some(run_id) = tail.run_id.filter(|_| !held_text.is_empty()) {
                    show(RunOutput::Event(Box::new(AppEvent::AssistantDelta {
                        run_id,
                        text: held_text,
                    })));
                }
            }
        }
        if let Some(event) = held_status {
            show(RunOutput::Event(Box::new(event)));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_domain::TaskLifecycle;
    use tokio::sync::broadcast;

    /// A run that publishes more than the channel holds before the reader gets
    /// a turn, as a long reasoning stream does.
    async fn lagging_run(stored: Option<&str>) -> (String, Vec<String>) {
        let (sender, mut events) = broadcast::channel(4);
        let run_id = RunId::from_u128(1);
        let command = async move {
            for index in 0..64 {
                let _ = sender.send(AppEvent::AssistantReasoningDelta {
                    run_id,
                    text: format!("thought {index}"),
                });
            }
            let _ = sender.send(AppEvent::AssistantDelta {
                run_id,
                text: "tail".into(),
            });
            let _ = sender.send(AppEvent::RunStatusChanged {
                run_id,
                lifecycle: TaskLifecycle::Complete,
            });
        };
        let mut out = String::new();
        let mut notices = Vec::new();
        follow_run(
            &mut events,
            command,
            |asked| {
                assert_eq!(asked, run_id);
                stored.map(str::to_owned)
            },
            |output| match output {
                RunOutput::Notice(notice) => notices.push(notice),
                RunOutput::Event(event) => match *event {
                    AppEvent::AssistantDelta { text, .. } => out.push_str(&text),
                    AppEvent::RunStatusChanged { .. } => out.push_str("|done"),
                    _ => {}
                },
            },
        )
        .await;
        (out, notices)
    }

    #[tokio::test]
    async fn a_lagged_run_still_delivers_the_final_answer() {
        let (out, notices) = lagging_run(Some("the final answer")).await;
        assert_eq!(out, "\nthe final answer|done");
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("skipped"));
    }

    #[tokio::test]
    async fn without_a_stored_answer_the_received_text_is_kept() {
        let (out, notices) = lagging_run(None).await;
        assert_eq!(out, "tail|done");
        assert!(notices[0].contains("no stored answer"));
    }
}
