// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `/worktree`: where this conversation works, and its changes.

use argentum_domain::{
    worktrees::{BroughtChanges, Worktrees},
    AppCommand,
};

use super::{TuiAction, TuiState};
use crate::worktrees::{brought, of_session, place, REMOVES};

const USAGE: &str = "Usage: /worktree [on | off | bring | take-back | remove | always | never]";

#[derive(Default)]
pub(super) struct Trees {
    known: Option<Worktrees>,
    /// It was asked for.
    telling: bool,
}

impl TuiState {
    pub(super) fn worktree_command(&mut self, prompt: &str) -> TuiAction {
        let Some(session_id) = self.active_session_id else {
            self.append_system("There is no session yet.");
            return TuiAction::Redraw;
        };
        let words: Vec<&str> = prompt.split_whitespace().skip(1).collect();
        let command = match words[..] {
            [] => AppCommand::ListWorktrees,
            [on @ ("on" | "off")] => AppCommand::SetChatWorktree {
                session_id,
                on: on == "on",
            },
            [always @ ("always" | "never")] => AppCommand::SetWorktreesAlways {
                on: always == "always",
            },
            ["bring"] => AppCommand::BringWorktree { session_id },
            ["take-back"] => AppCommand::TakeBackWorktree { session_id },
            ["remove"] => {
                self.append_system(&format!(
                    "{REMOVES} To remove the folder: /worktree remove yes"
                ));
                return TuiAction::Redraw;
            }
            ["remove", "yes"] => AppCommand::RemoveWorktree { session_id },
            _ => {
                self.append_system(USAGE);
                return TuiAction::Redraw;
            }
        };
        // What was brought says so itself.
        self.trees.telling = !matches!(
            command,
            AppCommand::BringWorktree { .. } | AppCommand::TakeBackWorktree { .. }
        );
        TuiAction::Dispatch(command)
    }

    pub(super) fn worktrees_changed(&mut self, worktrees: Worktrees) {
        let telling = std::mem::take(&mut self.trees.telling);
        let before = self.trees.known.replace(worktrees);
        let (Some(now), Some(session)) = (&self.trees.known, self.active_session_id) else {
            return;
        };
        let chat = now.of(session);
        let had = before.as_ref().and_then(|before| before.of(session));
        // One that was just made is worth a line: from here on files change there.
        let is_new = had.is_some_and(|had| had.made.is_none())
            && chat.is_some_and(|chat| chat.made.is_some());
        let text = if telling {
            let new = match (now.available, now.always) {
                (false, _) => " Worktrees need a Git repository, and this project has none.",
                (true, true) => " New sessions get a worktree.",
                (true, false) => " New sessions work in the folder of the project.",
            };
            Some(format!("{}{new}", of_session(now, session)))
        } else {
            chat.filter(|_| is_new).map(place)
        };
        if chat.is_some_and(|chat| chat.making) {
            self.status = "Making a worktree".into();
        }
        if let Some(text) = text {
            self.append_system(&text);
        }
    }

    pub(super) fn changes_brought(&mut self, changes: &BroughtChanges) {
        if self.active_session_id == Some(changes.session_id) {
            self.append_system(&brought(changes));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argentum_domain::{
        worktrees::{ChatWorktree, MadeWorktree},
        AppEvent, SessionId,
    };

    use super::*;

    #[test]
    fn a_worktree_is_chosen_made_brought_and_removed() {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        let told = |state: &TuiState| state.timeline.iter().last().unwrap().text.clone();
        assert!(matches!(
            state.worktree_command("/worktree on"),
            TuiAction::Redraw
        ));
        let session = SessionId::new_v4();
        state.active_session_id = Some(session);
        assert!(matches!(
            state.worktree_command("/worktree on"),
            TuiAction::Dispatch(AppCommand::SetChatWorktree { on: true, .. })
        ));
        let mut worktrees = Worktrees {
            available: true,
            always: false,
            chats: vec![ChatWorktree {
                session_id: session,
                title: "Import".into(),
                made: None,
                making: false,
            }],
        };
        state.apply_event(AppEvent::WorktreesChanged(worktrees.clone()));
        assert!(told(&state).contains("next message makes a worktree"));

        // Making it is told by the status, and where it is by one line.
        let lines = state.timeline.len();
        worktrees.chats[0].making = true;
        state.apply_event(AppEvent::WorktreesChanged(worktrees.clone()));
        assert_eq!(state.status, "Making a worktree");
        assert_eq!(state.timeline.len(), lines);
        worktrees.chats[0].making = false;
        worktrees.chats[0].made = Some(MadeWorktree {
            folder: "A:/work.worktrees/calm-otter".into(),
            branch: "argentum/calm-otter".into(),
            away: false,
            can_take_back: false,
        });
        state.apply_event(AppEvent::WorktreesChanged(worktrees.clone()));
        assert!(told(&state).starts_with("Works on argentum/calm-otter in "));
        let lines = state.timeline.len();
        state.apply_event(AppEvent::WorktreesChanged(worktrees));
        assert_eq!(state.timeline.len(), lines, "it is told once");

        assert!(matches!(
            state.worktree_command("/worktree bring"),
            TuiAction::Dispatch(AppCommand::BringWorktree { .. })
        ));
        let mut changes = BroughtChanges {
            session_id: session,
            files: vec!["a.txt".into()],
            taken_back: false,
        };
        state.apply_event(AppEvent::WorktreeBrought(changes.clone()));
        assert!(told(&state).contains("a.txt"));
        changes.session_id = SessionId::new_v4();
        changes.files = vec!["other.txt".into()];
        state.apply_event(AppEvent::WorktreeBrought(changes));
        assert!(!told(&state).contains("other.txt"));

        // The folder goes only after a clear yes.
        assert!(matches!(
            state.worktree_command("/worktree remove"),
            TuiAction::Redraw
        ));
        assert!(told(&state).contains("are deleted"));
        assert!(matches!(
            state.worktree_command("/worktree remove yes"),
            TuiAction::Dispatch(AppCommand::RemoveWorktree { .. })
        ));
        for wrong in ["/worktree maybe", "/worktree bring yes"] {
            assert!(matches!(state.worktree_command(wrong), TuiAction::Redraw));
            assert!(told(&state).starts_with("Usage"));
        }
    }
}
