// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `/compact`: one summary in place of messages, when it is made by itself, and taking
//! one back.

use argentum_domain::{
    run_budget::{MAX_COMPACT_PERCENT, MIN_COMPACT_PERCENT},
    session_work::CompactionMark,
    summary_ask::{SummaryAsk, SummaryPart},
    RunId,
};

use super::{TuiAction, TuiState};
use crate::HostError;

const USAGE: &str = "Usage: /compact [NOTE] | to N [NOTE] | from N [NOTE] | undo | \
     at PERCENT | model PERCENT | model off | deactivate\n\
     N counts your messages from the end: 1 is the last one.";

impl TuiState {
    /// The words after `/compact` that are not one of its own are what to keep in detail.
    pub(super) fn compact_command(&mut self, line: &str) -> TuiAction {
        let rest = line.trim_start().strip_prefix("/compact").unwrap_or("");
        let (word, after) = split(rest);
        let one = |text: &str| text.split_whitespace().count() == 1;
        match word {
            "at" | "model" if one(after) => return self.compact_point(word, after),
            "at" | "model" => return self.compact_usage(),
            "undo" | "deactivate" if !after.is_empty() => return self.compact_usage(),
            _ => {}
        }
        let busy = self.active_run_id.is_some()
            || self.manual_compaction.is_some()
            || self.pending_approval.is_some()
            || self
                .submission_target()
                .as_ref()
                .is_some_and(|target| self.followups.has_in_flight(target));
        if busy {
            self.append_system("Session is busy; nothing was summarized.");
            return TuiAction::Redraw;
        }
        let Some(session) = self.active_session_id else {
            return TuiAction::Redraw;
        };
        let ask = match word {
            "undo" => return TuiAction::TakeBackSummary(session),
            "deactivate" => None,
            "to" | "from" => {
                let (number, note) = split(after);
                let Ok(number) = number.parse::<usize>() else {
                    return self.compact_usage();
                };
                let run = self.sent_message(number).and_then(|entry| entry.run_id);
                let Some(run) = run else {
                    self.append_system("There is no such message here.");
                    return TuiAction::Redraw;
                };
                let part = if word == "to" {
                    SummaryPart::Before(run)
                } else {
                    SummaryPart::From(run)
                };
                Some(SummaryAsk::new(note, part))
            }
            _ => Some(SummaryAsk::new(rest, SummaryPart::Older)),
        };
        if let Some(Err(why)) = ask.as_ref().map(SummaryAsk::check) {
            self.append_system(&format!("Nothing was summarized: {why}."));
            return TuiAction::Redraw;
        }
        let operation = RunId::new_v4();
        self.manual_compaction = Some(operation);
        self.manual_cancellation = Some(tokio_util::sync::CancellationToken::new());
        if ask.is_some() {
            self.append_system(
                "Summarizing. The model does it, so it can cost money. The session keeps all \
                 messages. /stop ends it.",
            );
        }
        TuiAction::CompactContext {
            session,
            operation,
            ask,
        }
    }

    fn compact_usage(&mut self) -> TuiAction {
        self.append_system(USAGE);
        TuiAction::Redraw
    }

    /// `at` is for the project, `model` for the model this session uses.
    fn compact_point(&mut self, word: &str, value: &str) -> TuiAction {
        let percent = value.trim_end_matches('%').parse::<u8>().ok();
        let percent = percent.filter(|at| (MIN_COMPACT_PERCENT..=MAX_COMPACT_PERCENT).contains(at));
        match (word, percent, self.active_session_id) {
            ("at", Some(percent), _) => TuiAction::SetCompactPercent(percent),
            ("model", Some(_), Some(session)) => TuiAction::SetCompactAtHere(session, percent),
            ("model", None, Some(session)) if value == "off" => {
                TuiAction::SetCompactAtHere(session, None)
            }
            _ => {
                self.append_system(&format!(
                    "The percentage is from {MIN_COMPACT_PERCENT} to {MAX_COMPACT_PERCENT}."
                ));
                TuiAction::Redraw
            }
        }
    }

    pub(super) fn compact_point_saved(
        &mut self,
        percent: Option<u8>,
        saved: Result<String, HostError>,
    ) {
        self.append_system(&match (saved, percent) {
            (Ok(model), Some(percent)) => {
                format!("Sessions with {model} are summarized at {percent}% of its context window.")
            }
            (Ok(model), None) => {
                format!("Sessions with {model} are summarized at the percentage of the project.")
            }
            (Err(error), _) => format!("Not saved: {error}"),
        });
    }

    pub(super) fn summary_taken_back(&mut self, done: Result<CompactionMark, HostError>) {
        self.append_system(&match done {
            Ok(_) => "The model reads the messages of the last summary again.".to_owned(),
            Err(error) => format!("Nothing changed: {error}"),
        });
    }
}

/// The first word and what follows it.
fn split(text: &str) -> (&str, &str) {
    let text = text.trim();
    match text.split_once(char::is_whitespace) {
        Some((word, rest)) => (word, rest.trim()),
        None => (text, ""),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argentum_domain::{MessageId, SessionId};

    use super::{
        super::{TimelineEntry, TimelineKind},
        *,
    };

    fn told(state: &TuiState) -> &str {
        &state.timeline.last().unwrap().text
    }

    /// What `/compact` asks for. The state is free again after it.
    fn asked(state: &mut TuiState, line: &str) -> Option<SummaryAsk> {
        let action = state.handle_slash_command(line);
        state.manual_compaction = None;
        match action {
            TuiAction::CompactContext { ask, .. } => ask,
            _ => panic!("{line} makes no summary: {}", told(state)),
        }
    }

    #[test]
    fn a_summary_takes_a_note_and_a_message() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.active_session_id = Some(SessionId::new_v4());
        let runs = [RunId::new_v4(), RunId::new_v4()];
        for run in runs {
            state.timeline.push(TimelineEntry {
                view_id: MessageId::new_v4(),
                message_id: Some(MessageId::new_v4()),
                kind: TimelineKind::User,
                run_id: Some(run),
                tool_call_id: None,
                text: "Go".into(),
                detail: String::new(),
                state: "complete".into(),
            });
        }
        let older = |note| Some(SummaryAsk::new(note, SummaryPart::Older));
        assert_eq!(asked(&mut state, "/compact"), older(""));
        let note = "/compact keep  the names";
        assert_eq!(asked(&mut state, note), older("keep  the names"));
        assert_eq!(asked(&mut state, "/compact deactivate"), None);
        let before = SummaryAsk::new("", SummaryPart::Before(runs[1]));
        assert_eq!(asked(&mut state, "/compact to 1"), Some(before));
        let from = SummaryAsk::new("the API", SummaryPart::From(runs[0]));
        assert_eq!(asked(&mut state, "/compact from 2 the API"), Some(from));

        let long = format!("/compact {}", "x".repeat(2_001));
        for (line, says) in [
            ("/compact to", "Usage"),
            ("/compact from here", "Usage"),
            ("/compact undo 2", "Usage"),
            ("/compact to 0", "no such message"),
            ("/compact from 3", "no such message"),
            (long.as_str(), "longer than 2000 bytes"),
        ] {
            assert!(matches!(
                state.handle_slash_command(line),
                TuiAction::Redraw
            ));
            assert!(told(&state).contains(says), "{line}: {}", told(&state));
        }
        assert!(matches!(
            state.handle_slash_command("/compact undo"),
            TuiAction::TakeBackSummary(_)
        ));
        state.active_run_id = Some(RunId::new_v4());
        state.handle_slash_command("/compact undo");
        assert!(told(&state).contains("busy"));
    }

    #[test]
    fn a_model_has_a_point_of_its_own() {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        let here = SessionId::new_v4();
        state.active_session_id = Some(here);
        for (line, percent) in [
            ("/compact model 40", Some(40)),
            ("/compact model 40%", Some(40)),
            ("/compact model off", None),
        ] {
            let action = state.handle_slash_command(line);
            assert!(
                matches!(action, TuiAction::SetCompactAtHere(session, at)
                    if session == here && at == percent),
                "{line}"
            );
        }
        for line in ["/compact model", "/compact model 5", "/compact model on"] {
            assert!(
                matches!(state.handle_slash_command(line), TuiAction::Redraw),
                "{line}"
            );
        }
        state.compact_point_saved(Some(40), Ok("one".into()));
        assert_eq!(
            told(&state),
            "Sessions with one are summarized at 40% of its context window."
        );
    }
}
