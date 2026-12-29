// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent did beyond files, listed and taken back with `/undo`.

use argentum_domain::{
    undo::{shown_actions, ActionUndo},
    AppCommand, SessionId,
};

use super::{TuiAction, TuiState};

impl TuiState {
    /// `/undo [N]`. The newest action is number 1.
    pub(super) fn undo_command(&mut self, which: Option<&str>) -> TuiAction {
        let open: Vec<_> = shown_actions(&self.undos)
            .rev()
            .filter(|undo| !undo.undone)
            .collect();
        if open.is_empty() {
            self.append_system(
                "Nothing in this session can be undone here. Files are restored from /changes.",
            );
            return TuiAction::Redraw;
        }
        let Some(which) = which else {
            let lines = open.iter().zip(1..);
            let lines: Vec<_> = lines
                .map(|(undo, number)| format!("{number}  {}", undo.what))
                .collect();
            self.append_system(&format!(
                "The newest first. /undo N takes one back:\n{}",
                lines.join("\n")
            ));
            return TuiAction::Redraw;
        };
        let number = which.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let call = number.and_then(|at| open.get(at)).map(|undo| undo.call_id);
        match (call, self.active_session_id) {
            (Some(call_id), Some(session_id)) => {
                self.status = "Undoing".into();
                TuiAction::Dispatch(AppCommand::UndoAction {
                    session_id,
                    call_id,
                })
            }
            _ => {
                self.append_system("Usage: /undo [N], with a number from the list of /undo");
                TuiAction::Redraw
            }
        }
    }

    pub(super) fn undo_changed(&mut self, session: SessionId, undo: ActionUndo) {
        if self.active_session_id != Some(session) {
            return;
        }
        if undo.undone {
            self.append_system(&format!("Undone: {}", undo.what));
            self.status = "Ready".into();
        }
        let known = self.undos.iter_mut();
        match known.into_iter().find(|one| one.call_id == undo.call_id) {
            Some(one) => *one = undo,
            None => self.undos.push(undo),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argentum_domain::{undo::ActionKind, AppEvent, RunId, ToolCallId};

    use super::*;

    #[test]
    fn actions_are_listed_and_taken_back_by_number() {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        let session = SessionId::new_v4();
        state.active_session_id = Some(session);
        assert!(matches!(state.undo_command(None), TuiAction::Redraw));
        let told = |state: &TuiState| state.timeline.iter().last().unwrap().text.clone();
        assert!(told(&state).contains("Nothing in this session"));
        let action = |kind, what: &str| ActionUndo {
            call_id: ToolCallId::new_v4(),
            run_id: RunId::new_v4(),
            kind,
            what: what.into(),
            undone: false,
        };
        let branch = action(ActionKind::Branch, "Created the branch notes");
        let commit = action(ActionKind::Commit, "Committed \"Notes\"");
        for undo in [&branch, &commit] {
            state.apply_event(AppEvent::ActionUndoChanged {
                session_id: session,
                undo: undo.clone(),
            });
        }
        state.undo_command(None);
        let text = told(&state);
        assert!(text.contains("1  Committed \"Notes\"\n"), "{text}");
        assert!(text.contains("2  Created the branch notes"), "{text}");
        for wrong in ["0", "3", "last"] {
            assert!(matches!(state.undo_command(Some(wrong)), TuiAction::Redraw));
        }
        let TuiAction::Dispatch(AppCommand::UndoAction { call_id, .. }) =
            state.undo_command(Some("2"))
        else {
            panic!("it is taken back");
        };
        assert_eq!(call_id, branch.call_id);
        let undone = ActionUndo {
            undone: true,
            ..branch
        };
        state.apply_event(AppEvent::ActionUndoChanged {
            session_id: session,
            undo: undone,
        });
        assert_eq!(told(&state), "Undone: Created the branch notes");
        assert!(matches!(state.undo_command(Some("2")), TuiAction::Redraw));
    }
}
