// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the panel beside a chat asks for: the record of its runs, what fills the
//! context, whole differences, and putting files back.

use std::sync::Arc;

use argentum_view::{
    desk::{Earlier, Found, News, Returned, Rewind, problem},
    domain::{AppCommand, SessionId, context_summary::CompactionStatus, session_work::PutBack},
    jobs::{Job, Report},
    panel::Filled,
};
use uuid::Uuid;

use super::Desk;
use super::jobs::{apart, plain};

impl Desk {
    pub(super) async fn beside_chat(self: &Arc<Self>, job: Job) -> Result<(), String> {
        let local = self.local.clone();
        let report = match job {
            Job::LoadWork { chat } => {
                let work = apart(move || local.session_work(chat).map(Box::new).map_err(plain));
                Report::Work {
                    chat,
                    work: work.await,
                }
            }
            Job::LoadContext { chat } => {
                let read = apart(move || {
                    let used = local.session_usage(chat).unwrap_or_default();
                    Ok((filled(&local, chat), used))
                });
                let (filled, used) = read.await?;
                Report::Context { chat, filled, used }
            }
            Job::LoadChange { first, last } => {
                let lines = apart(move || {
                    let lines = local.change_span_diff(first, last).map_err(plain)?;
                    match lines.available {
                        true => Ok(lines.text),
                        false => Err(lines.unavailable_reason),
                    }
                });
                Report::Change {
                    first,
                    last,
                    lines: lines.await.map_err(|why| problem(&why).text),
                }
            }
            Job::PutBack { files } => {
                let put = apart(move || Ok(put_back(&local, files)));
                Report::Returned(put.await?)
            }
            Job::FindFiles { text } => {
                let found = apart(move || {
                    let (files, more) = local.find_files(&text).map_err(plain)?;
                    Ok(Found { text, files, more })
                });
                Report::FoundFiles(found.await?)
            }
            Job::SumUp { chat } => {
                let closing = self.tools.closing.clone();
                let done = local
                    .compact_context_with_cancellation(chat, Uuid::new_v4(), false, closing)
                    .await;
                let why = match done {
                    Ok(result) => match result.status {
                        CompactionStatus::Success | CompactionStatus::Deactivated => None,
                        CompactionStatus::NoOp => Some("There is nothing to summarize yet.".into()),
                        CompactionStatus::Failed => {
                            Some("The older messages could not be summarized.".into())
                        }
                    },
                    Err(error) => Some(problem(&error.to_string()).text),
                };
                Report::SummedUp { chat, why }
            }
            _ => return Ok(()),
        };
        self.report(report);
        Ok(())
    }

    /// Takes a chat back to before a run, and its files first. Either all of it goes
    /// back or nothing does.
    pub(super) async fn go_back(&self, chat: SessionId, back: Rewind) -> Result<Returned, String> {
        let local = self.local.clone();
        let done = apart(move || {
            let files = put_back(&local, back.files);
            let why = match files.left.first() {
                Some((path, why)) => format!("Nothing was sent. {path}: {why}"),
                None => match local.go_back(chat, back.run) {
                    Ok(_) => return Ok(Ok(files)),
                    Err(error) => error.to_string(),
                },
            };
            put_back(&local, files.done);
            Ok(Err(why))
        });
        done.await?
    }

    /// Undoes that, because the message that should have come instead did not.
    pub(super) async fn go_forth(&self, chat: SessionId, went: Returned) {
        let local = self.local.clone();
        let done = apart(move || {
            put_back(&local, went.done);
            local.bring_back(chat).map(|_| ()).map_err(plain)
        });
        // The chat is read again anyway, and shows what is there.
        let _ = done.await;
    }

    pub(super) fn went(&self, chat: SessionId, files: Returned) {
        self.report(Report::WentBack { chat, files });
    }

    /// Returns what was taken back. A file that was changed since stays, and the
    /// messages return all the same.
    pub(super) async fn bring_back(&self, chat: SessionId, files: Vec<Earlier>) {
        let local = self.local.clone();
        let done = apart(move || {
            let back = local.bring_back(chat);
            back.map_err(|error| error.to_string())?;
            Ok(put_back(&local, files))
        });
        match done.await {
            Ok(files) => self.went(chat, files),
            Err(error) => self.say(News::Failed {
                order: Box::new(AppCommand::BringBack { session_id: chat }),
                error,
            }),
        }
    }
}

fn filled(local: &argentum_cli::LocalCommandHandle, chat: SessionId) -> Result<Filled, String> {
    let next = local.context_preview(chat).map_err(plain)?;
    let runs: Vec<_> = next
        .runs
        .iter()
        .map(|share| (share.run_id, share.bytes as u64))
        .collect();
    match &next.accounting {
        Some(request) => Ok(Filled::new(
            request,
            next.summary_bytes as u64,
            next.unsummarized_sources,
            &runs,
        )),
        None => Err(next.accounting_error.unwrap_or_default()),
    }
}

/// One after the other. A file that cannot go back stays, and the rest goes on.
fn put_back(local: &argentum_cli::LocalCommandHandle, files: Vec<Earlier>) -> Returned {
    let mut returned = Returned::default();
    for file in files {
        match local.put_back(file.what) {
            Ok(change) => returned.done.push(Earlier {
                what: PutBack::Change(change.id),
                removes: change.before.is_none(),
                later: false,
                path: file.path,
            }),
            Err(error) => {
                let why = problem(&error.to_string()).text;
                returned.left.push((file.path, why));
            }
        }
    }
    returned
}
