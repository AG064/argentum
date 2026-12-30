// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Going back in a chat of the sample, and going on in a new one.

use argentum_view::{
    desk::{Earlier, News, Returned, Rewind},
    domain::{
        AppCommand, AppEvent, ConversationMessage, ConversationRole, RunId, SessionForkCutoff,
        SessionForkSnapshot, SessionForkSource, SessionId,
        recap::Recap,
        session_work::{Continues, TakenBack},
    },
    jobs::Report,
};
use time::Duration;
use uuid::Uuid;

use super::{Chat, Script, Stage, at_once};

const RECAP: &str = "The slow import of old sessions is fixed: all rows go in with one commit, and 40,000 of them take about two seconds instead of a minute and a half. The import also shows its progress, with a test that the number never goes back. All tests pass, and the work is committed to Git.";

/// What stood at the end of a chat before it went back.
pub(super) struct Gone {
    messages: Vec<ConversationMessage>,
    /// What stands there now.
    at: Option<RunId>,
}

impl Gone {
    pub(super) fn told(&self) -> TakenBack {
        let asked = |message: &&ConversationMessage| message.role == ConversationRole::User;
        TakenBack {
            messages: self.messages.iter().filter(asked).count() as u32,
            at: self.at,
        }
    }
}

fn place(messages: &[ConversationMessage], run: Option<RunId>) -> usize {
    let here = messages
        .iter()
        .position(|message| Some(message.run_id) == run);
    here.unwrap_or(messages.len())
}

impl Stage {
    /// Takes a chat back to before a run, for the run that is sent instead.
    pub(super) fn go_back(&mut self, chat: SessionId, back: &Rewind, run: RunId) -> Script {
        let files = self.files_go(&back.files);
        if let Some(ix) = self.place(chat) {
            let chat = &mut self.chats[ix];
            let from = place(&chat.messages, Some(back.run));
            chat.gone = Some(Gone {
                messages: chat.messages.split_off(from),
                at: Some(run),
            });
        }
        self.went(chat, files)
    }

    pub(super) fn bring_back(&mut self, chat: SessionId, files: &[Earlier]) -> Script {
        let Some(ix) = self.place(chat) else {
            return Script::new();
        };
        let Some(gone) = self.chats[ix].gone.take() else {
            return Script::new();
        };
        let files = self.files_go(files);
        let one = &mut self.chats[ix];
        let from = place(&one.messages, gone.at);
        let now = one.messages.split_off(from);
        let first = gone.messages.first().map(|message| message.run_id);
        one.messages.extend(gone.messages);
        one.gone = (!now.is_empty()).then_some(Gone {
            messages: now,
            at: first,
        });
        let mut script = vec![at_once(self.conversation(ix))];
        script.extend(self.went(chat, files));
        script
    }

    /// A chat whose last message was taken back, or took the place of two others.
    pub fn change_the_past(&mut self, chat: usize, is_sent: bool) {
        let chat = &mut self.chats[chat];
        let last = chat.messages.last().map(|message| message.run_id);
        chat.gone = Some(if is_sent {
            Gone {
                messages: chat.messages.clone(),
                at: last,
            }
        } else {
            let from = place(&chat.messages, last);
            Gone {
                messages: chat.messages.split_off(from),
                at: None,
            }
        });
    }

    pub fn leave_first_out(&mut self, chat: usize) {
        let chat = &mut self.chats[chat];
        let first = chat.messages.first().map(|message| message.run_id);
        chat.left_out.extend(first);
    }

    /// Makes a chat that goes on from another and has a message of its own.
    /// A chat with a plan that waits to be carried out, made by another model.
    pub fn plan_a_chat(&mut self) -> SessionId {
        self.chats
            .push(super::Chat::new("Show progress", Duration::ZERO, false));
        let new = self.chats.len() - 1;
        let asked =
            "Show progress while the import runs, and test that the number never goes backwards.";
        self.store(new, asked, super::PLAN_RUN, 24);
        if let Some(plan) = self.chats[new].messages.last_mut() {
            plan.profile_id = "anthropic".into();
            plan.model = "claude-sonnet-5-6".into();
        }
        let ready = self.chats[new]
            .messages
            .last()
            .map(|message| message.run_id);
        self.chats[new].plan = Some(super::ChatPlan { ready });
        self.chats[new].id
    }

    pub fn make_later_chat(&mut self, chat: usize) -> SessionId {
        let (source_session_id, last) = {
            let chat = &self.chats[chat];
            (chat.id, chat.messages.first().map(|message| message.run_id))
        };
        self.chat_command(&AppCommand::ForkSession {
            source_session_id,
            title: "Slow session import 2".into(),
            expected_last_message_id: None,
            through_run_id: last,
        });
        let new = self.chats.len() - 1;
        self.store(new, super::ASKED_SECOND, super::SECOND_RUN, 72);
        self.chats[new].id
    }

    /// Puts files back, and gives what the runtime reports of it.
    fn files_go(&mut self, files: &[Earlier]) -> (Script, Returned) {
        let mut script = self.put_back(files);
        let Some((_, News::Report(Report::Returned(files)))) = script.pop() else {
            return (script, Returned::default());
        };
        (script, files)
    }

    fn went(&self, chat: SessionId, (mut script, files): (Script, Returned)) -> Script {
        script.push((0, News::Report(Report::WentBack { chat, files })));
        script
    }

    /// Commands that change what a chat consists of. Nothing where a command is not
    /// one of them.
    pub(super) fn chat_command(&mut self, command: &AppCommand) -> Option<Vec<AppEvent>> {
        match command {
            AppCommand::KeepFromModel {
                session_id,
                run_id,
                left_out,
            } => {
                let ix = self.place(*session_id)?;
                let chat = &mut self.chats[ix];
                chat.left_out.retain(|run| run != run_id);
                if *left_out {
                    chat.left_out.push(*run_id);
                }
                Some(vec![self.conversation(ix)])
            }
            AppCommand::TakeBackSummary {
                session_id,
                summary_id,
            } => {
                let ix = self.place(*session_id)?;
                self.chats[ix].marks.retain(|mark| mark.id != *summary_id);
                Some(vec![self.conversation(ix)])
            }
            AppCommand::SetPlanFirst { session_id, on } => {
                let ix = self.place(*session_id)?;
                let plan = &mut self.chats[ix].plan;
                match on {
                    true => _ = plan.get_or_insert_default(),
                    false => *plan = None,
                }
                Some(vec![self.conversation(ix)])
            }
            AppCommand::MakeRecap { session_id, asked } => {
                let ix = self.place(*session_id)?;
                let last = self.chats[ix].messages.last().filter(|_| *asked);
                let Some(after) = last.map(|message| message.run_id) else {
                    return Some(Vec::new());
                };
                let recap = Recap {
                    after,
                    text: RECAP.to_owned(),
                    model: "deepseek-v4.1-flash".to_owned(),
                    made_at: self.now,
                };
                self.chats[ix].recap = Some(recap.clone());
                Some(vec![AppEvent::RecapChanged {
                    session_id: *session_id,
                    recap: Some(recap),
                    problem: None,
                }])
            }
            AppCommand::UndoAction {
                session_id,
                call_id,
            } => {
                let ix = self.place(*session_id)?;
                let mut undos = self.chats[ix].undos.iter_mut();
                let undo = undos.find(|undo| undo.call_id == *call_id)?;
                undo.undone = true;
                Some(vec![AppEvent::ActionUndoChanged {
                    session_id: *session_id,
                    undo: undo.clone(),
                }])
            }
            AppCommand::CloseRecap { session_id } => {
                let ix = self.place(*session_id)?;
                self.chats[ix].recap = None;
                Some(Vec::new())
            }
            AppCommand::ForkSession {
                source_session_id,
                title,
                through_run_id,
                ..
            } => {
                let from = &self.chats[self.place(*source_session_id)?];
                let end = match through_run_id {
                    Some(run) => {
                        let last = from.messages.iter().rposition(|one| one.run_id == *run);
                        last.map_or(from.messages.len(), |last| last + 1)
                    }
                    None => from.messages.len(),
                };
                let messages = from.messages[..end].to_vec();
                let last = messages.last()?.id;
                let fork = SessionForkSnapshot {
                    version: 1,
                    project_id: self.project.id,
                    child_session_id: Uuid::new_v4(),
                    source_session_id: from.id,
                    source_title_at_fork: from.title.clone(),
                    destination_title: title.clone(),
                    cutoff: SessionForkCutoff {
                        last_message_id: last,
                        last_source: SessionForkSource::LegacyMessage {
                            message_id: last,
                            session_id: None,
                        },
                        source_count: messages.len(),
                        message_count: messages.len(),
                    },
                    sources: Vec::new(),
                    source_message_ids: Vec::new(),
                    omitted_older_sources: 0,
                    created_at: self.now,
                };
                let chat = Chat {
                    continues: Some(Continues {
                        session_id: from.id,
                        title: from.title.clone(),
                    }),
                    traces: from.traces.clone(),
                    messages,
                    ..Chat::new(title, Duration::ZERO, false)
                };
                self.chats.push(Chat {
                    id: fork.child_session_id,
                    ..chat
                });
                let selected = self.selected;
                Some(vec![
                    AppEvent::SessionForked(fork),
                    self.workspace(selected),
                ])
            }
            _ => None,
        }
    }
}
