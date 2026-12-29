// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Worktrees of the sample project.

use argentum_view::{
    desk::News,
    domain::{
        AppCommand, AppEvent, SessionId,
        worktrees::{BroughtChanges, ChatWorktree, MadeWorktree},
    },
};

use super::{Script, Stage, at_once};

/// One that was made for a chat.
fn made(name: &str) -> MadeWorktree {
    MadeWorktree {
        folder: format!("A:\\projects\\argentum.worktrees\\{name}").into(),
        branch: format!("argentum/{name}"),
        away: false,
        can_take_back: false,
    }
}

impl Stage {
    /// The first chat that has one.
    pub(super) fn give_worktree(&mut self, chat: usize) {
        self.trees.available = true;
        self.trees.chats.push(ChatWorktree {
            session_id: self.chats[chat].id,
            title: self.chats[chat].title.clone(),
            made: Some(made("calm-otter")),
            making: false,
        });
    }

    fn worktrees(&self) -> AppEvent {
        AppEvent::WorktreesChanged(self.trees.clone())
    }

    /// The branch a chat works on.
    pub(super) fn branch_of(&self, chat: Option<SessionId>) -> String {
        let made = chat.and_then(|chat| self.trees.of(chat)?.made.as_ref());
        made.map_or("main", |made| &made.branch).to_owned()
    }

    /// The first message of a new chat makes its worktree. That takes a moment.
    pub(super) fn begin_there(&mut self, on: Option<bool>, script: &mut Script) {
        let (Some(true), Some(session_id)) = (on, self.selected) else {
            return;
        };
        let title = self
            .place(session_id)
            .map(|ix| self.chats[ix].title.clone());
        self.trees.chats.push(ChatWorktree {
            session_id,
            title: title.unwrap_or_default(),
            made: None,
            making: true,
        });
        let making = at_once(self.worktrees());
        if let Some(chat) = self.trees.chats.last_mut() {
            (chat.making, chat.made) = (false, Some(made("quick-heron")));
        }
        let ready = News::Event(Box::new(self.worktrees()));
        let began = script
            .iter()
            .position(|(_, news)| matches!(news, News::Sending { .. }));
        let at = began.map_or(0, |at| at + 1);
        script.splice(at..at, [making, (900, ready)]);
    }

    /// Reads files or the state of Git, for one chat only.
    pub(super) fn look(&mut self, chat: Option<SessionId>, what: &AppCommand) -> Script {
        let known = chat.and_then(|chat| self.trees.of(chat)?.made.as_ref());
        if known.is_some_and(|made| made.away) {
            let why = "The folder of this chat was removed".to_owned();
            let seen = Err((Box::new(what.clone()), why));
            return vec![(0, News::Seen { chat, seen })];
        }
        let seen = match what {
            AppCommand::RefreshGitStatus => {
                let branch = self.branch_of(chat);
                Some(super::git(self.git_paths(), &branch))
            }
            what => self.side_command(what).and_then(|mut all| all.pop()),
        };
        let seen = seen.map(|event| News::Seen {
            chat,
            seen: Ok(Box::new(event)),
        });
        seen.into_iter().map(|news| (0, news)).collect()
    }

    pub(super) fn worktree_command(&mut self, command: &AppCommand) -> Option<Vec<AppEvent>> {
        let brought = |session_id, files: &[&str], taken_back| {
            AppEvent::WorktreeBrought(BroughtChanges {
                session_id,
                files: files.iter().map(|&file| file.to_owned()).collect(),
                taken_back,
            })
        };
        let mut said = None;
        match *command {
            AppCommand::ListWorktrees => {}
            AppCommand::SetWorktreesAlways { on } => self.trees.always = on,
            AppCommand::SetChatWorktree { session_id, on } => {
                self.trees
                    .chats
                    .retain(|chat| chat.session_id != session_id);
                if on {
                    self.trees.chats.push(ChatWorktree {
                        session_id,
                        title: String::new(),
                        made: None,
                        making: false,
                    });
                }
            }
            AppCommand::BringWorktree { session_id }
            | AppCommand::TakeBackWorktree { session_id }
            | AppCommand::RemoveWorktree { session_id } => {
                let chats = &mut self.trees.chats;
                let chat = chats
                    .iter_mut()
                    .find(|chat| chat.session_id == session_id)?;
                let made = chat.made.as_mut()?;
                let files = ["src/check.rs", "src/retry.rs", "tests/retry.rs"];
                match command {
                    AppCommand::BringWorktree { .. } => {
                        // What was brought is not new any more.
                        let files = if made.can_take_back {
                            &files[..0]
                        } else {
                            &files
                        };
                        made.can_take_back = true;
                        said = Some(brought(session_id, files, false));
                    }
                    AppCommand::TakeBackWorktree { .. } => {
                        made.can_take_back = false;
                        said = Some(brought(session_id, &files, true));
                    }
                    _ => made.away = true,
                }
            }
            _ => return None,
        }
        Some(said.into_iter().chain([self.worktrees()]).collect())
    }
}
