// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where the session stands, asked for with `/recap` and on coming back to it.

use argentum_domain::{
    recap::{Recap, RecapAfter},
    AppCommand, SessionId,
};

use super::{TuiAction, TuiState};

/// Nothing shorter can be chosen for a recap that comes by itself, in seconds.
const AWAY: i64 = 60 * 60;

#[derive(Default)]
pub(super) struct Recaps {
    pub(super) after: RecapAfter,
    /// The last one that was printed.
    printed: Option<Recap>,
    /// The session on screen, and when something was last said in it.
    here: Option<(SessionId, i64)>,
    /// The session was just opened.
    opened: bool,
    /// When the last key was pressed.
    typed: Option<i64>,
}

/// When recaps come by themselves, and how to change it.
pub(super) fn when(after: RecapAfter) -> String {
    match after.get() {
        0 => "only with /recap (/recap 4 writes one after 4 hours away)".to_owned(),
        1 => "after 1 hour away (/recap off to stop)".to_owned(),
        hours => format!("after {hours} hours away (/recap off to stop)"),
    }
}

impl TuiState {
    /// `/recap [off | 1 | 4 | 24]`.
    pub(super) fn recap_command(&mut self, what: Option<&str>) -> TuiAction {
        let Some(what) = what else {
            let Some(session_id) = self.active_session_id else {
                self.append_system("There is no session yet.");
                return TuiAction::Redraw;
            };
            self.recaps.printed = None;
            self.status = "Writing a recap".into();
            return TuiAction::Dispatch(AppCommand::MakeRecap {
                session_id,
                asked: true,
            });
        };
        let hours = if what == "off" {
            Some(0)
        } else {
            what.parse().ok().filter(|hours| *hours != 0)
        };
        match hours.and_then(RecapAfter::hours) {
            Some(after) => TuiAction::Dispatch(AppCommand::SetRecapAfter { after }),
            None => {
                self.append_system("Usage: /recap [off | 1 | 4 | 24]");
                TuiAction::Redraw
            }
        }
    }

    pub(super) fn recap_changed(
        &mut self,
        session: SessionId,
        recap: Option<Recap>,
        problem: Option<String>,
    ) {
        if self.active_session_id != Some(session) {
            return;
        }
        if let Some(problem) = problem {
            self.status = "No recap".into();
            self.append_system(&format!("No recap: {problem}"));
        }
        self.print_recap(recap);
    }

    fn print_recap(&mut self, recap: Option<Recap>) {
        let Some(recap) = recap.filter(|recap| self.recaps.printed.as_ref() != Some(recap)) else {
            return;
        };
        self.append_system(&format!("Where this session stands:\n{}", recap.text));
        self.status = "Ready".into();
        self.recaps.printed = Some(recap);
    }

    /// What is stored about the session on screen. `last` is when something was said.
    pub(super) fn recap_stored(
        &mut self,
        session: SessionId,
        recap: Option<Recap>,
        last: Option<i64>,
    ) {
        self.recaps.opened |= self.recaps.here.is_none_or(|(here, _)| here != session);
        self.recaps.here = last.map(|last| (session, last));
        self.print_recap(recap);
    }

    /// Asks for one when a session was opened that nothing was said in for a while. How
    /// long that has to be is for the runtime to say.
    pub(super) fn take_recap_command(&mut self, now: i64) -> Option<AppCommand> {
        if !std::mem::take(&mut self.recaps.opened) || self.active_run_id.is_some() {
            return None;
        }
        let (session_id, last) = self.recaps.here?;
        let away = self.active_session_id == Some(session_id) && now - last >= AWAY;
        away.then_some(AppCommand::MakeRecap {
            session_id,
            asked: false,
        })
    }

    /// A key was pressed. The first one after a long time counts as coming back.
    pub(super) fn typed(&mut self, now: i64) -> Option<AppCommand> {
        let before = self.recaps.typed.replace(now)?;
        if now - before < AWAY {
            return None;
        }
        self.recaps.opened = true;
        self.take_recap_command(now)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argentum_domain::RunId;
    use time::OffsetDateTime;

    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn state() -> (TuiState, SessionId) {
        let mut state = TuiState::new(PathBuf::from("workspace"), false);
        let session = SessionId::new_v4();
        state.active_session_id = Some(session);
        (state, session)
    }

    fn recap(text: &str) -> Recap {
        Recap {
            after: RunId::new_v4(),
            text: text.into(),
            model: "small".into(),
            made_at: OffsetDateTime::from_unix_timestamp(NOW).unwrap(),
        }
    }

    fn told(state: &TuiState, text: &str) -> usize {
        let told = state
            .timeline
            .iter()
            .filter(|entry| entry.text.contains(text));
        told.count()
    }

    #[test]
    fn a_recap_is_asked_for_and_printed_once() {
        let (mut state, session) = state();
        assert!(matches!(
            state.recap_command(None),
            TuiAction::Dispatch(AppCommand::MakeRecap { session_id, asked: true })
                if session_id == session
        ));
        let one = recap("The parser is done.");
        state.recap_changed(session, Some(one.clone()), None);
        state.recap_stored(session, Some(one), Some(NOW));
        assert_eq!(told(&state, "The parser is done."), 1);
        state.recap_changed(session, None, Some("the model wrote no recap".into()));
        assert_eq!(told(&state, "No recap: the model wrote no recap"), 1);
        // Another session has its own.
        state.recap_changed(SessionId::new_v4(), Some(recap("Elsewhere")), None);
        assert_eq!(told(&state, "Elsewhere"), 0);
    }

    #[test]
    fn coming_back_asks_once() {
        let (mut state, session) = state();
        state.recap_stored(session, None, Some(NOW));
        assert_eq!(state.take_recap_command(NOW + 60), None);
        // Opened already, so the next report of it is no reason.
        state.recap_stored(session, None, Some(NOW));
        assert_eq!(state.take_recap_command(NOW + 5 * AWAY), None);

        assert_eq!(state.typed(NOW), None);
        assert_eq!(state.typed(NOW + 60), None);
        let back = AppCommand::MakeRecap {
            session_id: session,
            asked: false,
        };
        assert_eq!(state.typed(NOW + 5 * AWAY), Some(back));
        assert_eq!(state.typed(NOW + 5 * AWAY + 1), None);

        let other = SessionId::new_v4();
        state.active_session_id = Some(other);
        state.recap_stored(other, None, Some(NOW));
        assert!(state.take_recap_command(NOW + 2 * AWAY).is_some());
    }

    #[test]
    fn the_time_is_one_of_those_offered() {
        let (mut state, _) = state();
        for (text, hours) in [("off", 0), ("1", 1), ("4", 4), ("24", 24)] {
            assert!(matches!(
                state.recap_command(Some(text)),
                TuiAction::Dispatch(AppCommand::SetRecapAfter { after }) if after.get() == hours
            ));
        }
        for wrong in ["0", "5", "soon"] {
            assert!(matches!(
                state.recap_command(Some(wrong)),
                TuiAction::Redraw
            ));
        }
    }
}
