// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the agent asks, above the message box: one question after the other. A number or
//! one's own words answer it.

use argentum_domain::{
    questions::{in_chat, AskedQuestion},
    RunId, SessionId,
};
use argentum_view::question::{left_out, Next, Question};

use super::{
    screen::wrap,
    style::{cells, Row, Tone},
    TimelineEntry, TimelineKind, TuiAction, TuiState,
};

#[derive(Default)]
pub(super) struct Asked {
    now: Option<(Option<SessionId>, Question)>,
    /// The run whose questions were closed without an answer.
    closed: Option<RunId>,
}

/// The first line of the card, with how far the questions are.
fn top(title: &str, columns: usize) -> Row {
    let mut row = Row::default();
    let line = columns.saturating_sub(cells(title) + 5);
    row.push("\u{256d}\u{2500} ", Tone::Faint);
    row.push(title, Tone::Muted);
    row.push(
        &format!(" {}\u{256e}", "\u{2500}".repeat(line)),
        Tone::Faint,
    );
    row
}

fn inside(parts: &[(&str, Tone)], columns: usize) -> Row {
    let mut row = Row::default();
    row.push("\u{2502} ", Tone::Faint);
    for (text, tone) in parts {
        row.push(text, *tone);
    }
    let rest = columns.saturating_sub(cells(&row.text) + 2);
    row.push(&" ".repeat(rest), Tone::Plain);
    row.push(" \u{2502}", Tone::Faint);
    row
}

impl TuiState {
    /// What waits for an answer in this session, while nothing works in it.
    pub(super) fn question(&self) -> Option<&Question> {
        let (session, question) = self.asked.now.as_ref()?;
        (*session == self.active_session_id && self.active_run_id.is_none()).then_some(question)
    }

    fn question_mut(&mut self) -> Option<&mut Question> {
        self.question()?;
        self.asked.now.as_mut().map(|(_, question)| question)
    }

    pub(super) fn has_question(&self, run: RunId) -> bool {
        let asked = self.asked.now.as_ref();
        asked.is_some_and(|(_, question)| question.run == run)
    }

    pub(super) fn questions_come(&mut self, run: RunId, asked: &[AskedQuestion]) {
        if let Some(question) = Question::new(run, asked.to_vec()) {
            self.asked.now = Some((self.active_session_id, question));
            self.hold_question();
        }
    }

    /// Asks again what was asked before the terminal was started. `last` is the run that
    /// ended the session.
    pub(super) fn questions_stored(&mut self, last: Option<RunId>, asked: &[AskedQuestion]) {
        let last = last.filter(|run| self.asked.closed != Some(*run) && !self.has_question(*run));
        if let Some(run) = last {
            self.questions_come(run, asked);
        }
    }

    /// Another run works in the session, so nothing waits any more.
    pub(super) fn question_over(&mut self, unless: Option<RunId>) {
        let over = |question: &Question| Some(question.run) != unless;
        if self.asked.now.as_ref().is_some_and(|(_, one)| over(one)) {
            self.asked.now = None;
        }
    }

    /// The card shows what the end of the reply says, so it is not there twice.
    pub(super) fn hold_question(&mut self) {
        let Some((_, question)) = &self.asked.now else {
            return;
        };
        let text = in_chat(question.all());
        let run = question.run;
        let reply = |entry: &TimelineEntry| {
            entry.kind == TimelineKind::Assistant && entry.run_id == Some(run)
        };
        let Some(at) = self.timeline.iter().rposition(reply) else {
            return;
        };
        let entry = &mut self.timeline[at];
        if let Some(rest) = entry.text.strip_suffix(text.as_str()) {
            entry.text = rest.trim_end().to_owned();
            if entry.text.is_empty() && entry.detail.is_empty() {
                self.timeline.remove(at);
            }
        }
    }

    /// Takes the card away. The question stays in the session, and any message answers it.
    pub(super) fn close_question(&mut self) -> bool {
        if self.question().is_none() {
            return false;
        }
        if let Some((_, question)) = self.asked.now.take() {
            self.asked.closed = Some(question.run);
            self.append_system(&in_chat(question.all()));
        }
        true
    }

    /// Shows the question before or after this one, where nothing is typed.
    pub(super) fn turn_question(&mut self, by: isize) -> bool {
        if !self.composer.is_empty() {
            return false;
        }
        let Some(question) = self.question_mut() else {
            return false;
        };
        question.turn(by);
        true
    }

    /// Takes what was typed as the answer. Nothing where no question waits.
    pub(super) fn answer_question(&mut self, typed: &str) -> Option<TuiAction> {
        if !self.pending_files.is_empty() {
            return None;
        }
        let question = self.question_mut()?;
        if let Some(all) = question.numbered(typed) {
            question.take(&all);
        } else if !typed.trim().is_empty() {
            question.write(typed.trim());
        }
        let next = question.go_on(left_out());
        (next != Next::Stays).then(|| self.after_question(next))
    }

    /// `/skip`: the agent decides.
    pub(super) fn skip_question(&mut self) -> TuiAction {
        let next = self
            .question_mut()
            .map(|question| question.skip(left_out()));
        match next {
            Some(next) => self.after_question(next),
            None => {
                self.append_system("The agent asks nothing.");
                TuiAction::Redraw
            }
        }
    }

    fn after_question(&mut self, next: Next) -> TuiAction {
        let Next::Done(text) = next else {
            self.clear_composer();
            return TuiAction::Redraw;
        };
        let before = self.followups.totals();
        let action = self.submit_prompt(text);
        // What was refused can be sent again.
        if self.followups.totals() != before {
            self.asked.now = None;
        }
        action
    }

    /// What the message box says while it is empty.
    pub(super) fn question_hint(&self) -> Option<&'static str> {
        let shown = self.question()?.shown();
        Some(if shown.choices.is_empty() {
            "Type your answer, then Enter"
        } else if shown.several {
            "Type numbers like 1, 3, or your own answer, then Enter"
        } else {
            "Type a number or your own answer, then Enter"
        })
    }

    fn question_title(question: &Question) -> String {
        match question.count() {
            1 => "Question".into(),
            count => format!("Question {} of {count}", question.at() + 1),
        }
    }

    /// The card. Its last line is the message box below it.
    pub(super) fn question_rows(&self, columns: usize, limit: usize) -> Vec<Row> {
        let Some(question) = self.question().filter(|_| limit >= 3) else {
            return Vec::new();
        };
        let shown = question.shown();
        let room = columns.saturating_sub(4);
        let mut rows = vec![top(&Self::question_title(question), columns)];
        for line in wrap(&shown.text, room) {
            rows.push(inside(&[(&line, Tone::Strong)], columns));
        }
        if shown.several {
            rows.push(inside(&[("Choose one or more", Tone::Muted)], columns));
        }
        for (ix, choice) in shown.choices.iter().enumerate() {
            let on = question.is_chosen(ix);
            let (number, tone) = if on {
                ("\u{25cf} ".to_owned(), Tone::Strong)
            } else {
                (format!("{} ", ix + 1), Tone::Plain)
            };
            let lines = wrap(&choice.text, room.saturating_sub(2).max(1));
            let last = lines.len() - 1;
            for (at, line) in lines.iter().enumerate() {
                let lead = if at == 0 { number.as_str() } else { "  " };
                let mark = if choice.recommended && at == last {
                    "  recommended"
                } else {
                    ""
                };
                let fits = cells(line) + cells(mark) + 2 <= room;
                let mut parts = vec![(lead, Tone::Muted), (line.as_str(), tone)];
                parts.extend(fits.then_some((mark, Tone::Faint)));
                rows.push(inside(&parts, columns));
            }
        }
        if question.takes_own() {
            for line in wrap(question.own().trim(), room.saturating_sub(2).max(1)) {
                let parts = [("\u{25cf} ", Tone::Muted), (line.as_str(), Tone::Strong)];
                rows.push(inside(&parts, columns));
            }
        }
        if rows.len() > limit {
            let left = rows.len() + 1 - limit;
            rows.truncate(limit - 1);
            let more = format!("{left} more lines. Make the window larger to read them.");
            rows.push(inside(
                &[(&wrap(&more, room).remove(0), Tone::Muted)],
                columns,
            ));
        }
        rows
    }

    /// The same for a terminal that only prints lines.
    pub(super) fn question_lines(&self) -> Vec<String> {
        let Some(question) = self.question() else {
            return Vec::new();
        };
        let shown = question.shown();
        let mut lines = vec![format!(
            "{}: {}",
            Self::question_title(question),
            shown.text
        )];
        for (ix, choice) in shown.choices.iter().enumerate() {
            let mark = if choice.recommended {
                " (recommended)"
            } else {
                ""
            };
            lines.push(format!("  {}. {}{mark}", ix + 1, choice.text));
        }
        lines.extend(self.question_hint().map(str::to_owned));
        lines.push("/skip leaves it to the agent".into());
        lines
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argentum_domain::questions::AskedChoice;
    use uuid::Uuid;

    use super::*;
    use crate::tui::{screen, InputEvent};

    fn asked(text: &str, choices: &[&str], several: bool) -> AskedQuestion {
        AskedQuestion {
            text: text.into(),
            choices: choices
                .iter()
                .map(|choice| AskedChoice::read(choice))
                .collect(),
            several,
        }
    }

    fn all() -> Vec<AskedQuestion> {
        vec![
            asked("Which store?", &["(Recommended) SQLite", "Files"], false),
            asked("Which systems?", &["Windows", "Linux", "Android"], true),
            asked("What is it called?", &[], false),
        ]
    }

    fn waits(run: RunId) -> TuiState {
        let mut state = TuiState::new(PathBuf::from("fixture"), true);
        state.active_session_id = Some(Uuid::new_v4());
        state.timeline.push(TimelineEntry {
            view_id: Uuid::new_v4(),
            message_id: None,
            kind: TimelineKind::Assistant,
            run_id: Some(run),
            tool_call_id: None,
            text: format!("Two things first.\n\n{}", in_chat(&all())),
            detail: String::new(),
            state: String::new(),
        });
        state.questions_come(run, &all());
        state
    }

    fn write(state: &mut TuiState, text: &str) -> TuiAction {
        if !text.is_empty() {
            state.apply_input(InputEvent::Text(text.into()));
        }
        state.apply_input(InputEvent::Enter)
    }

    fn at(state: &TuiState) -> Option<usize> {
        state.question().map(Question::at)
    }

    #[test]
    fn questions_come_one_after_the_other_and_the_last_answer_sends_them() {
        let run = Uuid::new_v4();
        let mut state = waits(run);
        // The card shows them, so the reply does not say them as well.
        assert_eq!(state.timeline[0].text, "Two things first.");
        assert!(state.question_hint().unwrap().starts_with("Type a number"));

        // Enter alone answers nothing, and turning only looks.
        write(&mut state, "");
        assert_eq!(at(&state), Some(0));
        state.apply_input(InputEvent::Right);
        assert_eq!(at(&state), Some(1));
        state.apply_input(InputEvent::Left);
        write(&mut state, "2");
        assert_eq!((at(&state), state.composer.as_str()), (Some(1), ""));
        write(&mut state, "1, 3");
        assert_eq!(at(&state), Some(2));
        assert_eq!(state.question_hint(), Some("Type your answer, then Enter"));
        // No session takes a message here, so the answers wait and nothing is lost.
        write(&mut state, "Argentum");
        let (_, question) = state.asked.now.as_ref().expect("still there");
        assert!(question.is_answered());
        assert_eq!(state.composer, "Argentum");
    }

    #[test]
    fn a_closed_question_stays_in_the_session_and_does_not_come_back() {
        let run = Uuid::new_v4();
        let mut state = waits(run);
        state.apply_input(InputEvent::Escape);
        assert!(state.question().is_none());
        assert_eq!(state.timeline.last().unwrap().text, in_chat(&all()));
        state.questions_stored(Some(run), &all());
        assert!(state.question().is_none(), "it was closed");
        state.questions_stored(Some(Uuid::new_v4()), &all());
        assert!(state.question().is_some(), "another run asks");
        state.question_over(None);
        assert!(state.question().is_none());
        write(&mut state, "/skip");
        assert_eq!(
            state.timeline.last().unwrap().text,
            "The agent asks nothing."
        );
    }

    #[test]
    fn the_card_fits_every_terminal_and_joins_the_message_box() {
        let mut state = waits(Uuid::new_v4());
        write(&mut state, "2");
        state.apply_input(InputEvent::Left);
        for width in 20..130 {
            for height in [8, 12, 24, 50] {
                let frame = screen::frame(&state, width, height);
                assert!(frame.rows.len() <= usize::from(height));
                for row in &frame.rows {
                    assert!(cells(row) < usize::from(width), "{width}x{height}: {row}");
                }
            }
        }
        let rows = screen::frame(&state, 60, 24).rows;
        let find = |text: &str| rows.iter().position(|row| row.contains(text)).expect(text);
        let top = find("Question 1 of 3");
        assert!(rows[top].starts_with('\u{256d}') && rows[top].ends_with('\u{256e}'));
        assert_eq!(find("Which store?"), top + 1);
        assert!(rows[top + 2].contains("1 SQLite  recommended"));
        assert!(rows[top + 3].contains("\u{25cf} Files"));
        assert!(rows[top + 4].starts_with('\u{251c}') && rows[top + 4].ends_with('\u{2524}'));
    }
}
