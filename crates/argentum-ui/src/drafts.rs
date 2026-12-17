// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Composer drafts: each session keeps its unsent text when you switch away,
//! and text you clear without sending stays in a short list you can bring
//! back. The runtime saves them for this project and drops any draft that
//! holds a key-shaped string before it is written.

use std::cell::RefCell;

use argentum_domain::drafts::{draft_preview, ComposerDrafts};
use argentum_domain::{AppCommand, SessionId};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use crate::{App, ChoiceView, MainWindow};

/// Cleared text shorter than this is not worth keeping.
const MIN_KEPT_CHARS: usize = 8;
/// How long typing must pause before the drafts are saved.
const SAVE_DELAY: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(Default)]
struct DraftState {
    drafts: ComposerDrafts,
    /// The composer text after the owner's last edit.
    last_text: String,
    /// The session whose composer is on screen.
    shown_for: Option<SessionId>,
    save_timer: Option<slint::Timer>,
}

thread_local! {
    static STATE: RefCell<DraftState> = RefCell::new(DraftState::default());
}

fn active_session(window: &MainWindow) -> Option<SessionId> {
    window.get_active_session_id().as_str().parse().ok()
}

fn worth_keeping(text: &str) -> bool {
    text.trim().chars().count() >= MIN_KEPT_CHARS
}

/// The drafts to save: the kept ones and the composer's own unsent text.
fn snapshot(window: &MainWindow, state: &DraftState) -> ComposerDrafts {
    let mut drafts = state.drafts.clone();
    if let Some(session_id) = active_session(window) {
        let text = window.get_draft();
        if worth_keeping(&text) {
            drafts.keep_for_session(session_id, &text);
        }
    }
    drafts
}

fn save_now(window: &MainWindow) {
    let drafts = STATE.with(|state| snapshot(window, &state.borrow()));
    crate::dispatch_now(AppCommand::SaveDrafts { drafts });
}

/// Saves once typing pauses.
fn save_soon(window: &MainWindow) {
    let weak = window.as_weak();
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        let timer = state.save_timer.get_or_insert_with(slint::Timer::default);
        timer.start(slint::TimerMode::SingleShot, SAVE_DELAY, move || {
            if let Some(window) = weak.upgrade() {
                save_now(&window);
            }
        });
    });
}

fn show_recent(window: &MainWindow) {
    let (rows, texts) = STATE.with(|state| {
        let state = state.borrow();
        let rows = state
            .drafts
            .recent
            .iter()
            .enumerate()
            .map(|(index, text)| ChoiceView {
                id: index.to_string().into(),
                label: draft_preview(text).into(),
            })
            .collect::<Vec<_>>();
        let texts = state
            .drafts
            .recent
            .iter()
            .map(|text| SharedString::from(text.as_str()))
            .collect::<Vec<_>>();
        (rows, texts)
    });
    let app = window.global::<App>();
    app.set_recent_draft_texts(ModelRc::new(VecModel::from(texts)));
    if rows.is_empty() {
        app.set_drafts_open(false);
    }
    app.set_recent_drafts(ModelRc::new(VecModel::from(rows)));
}

/// Puts text in the composer as if the owner had typed it.
fn set_composer(window: &MainWindow, text: &str) {
    window.set_draft(text.into());
    STATE.with(|state| text.clone_into(&mut state.borrow_mut().last_text));
}

/// The saved drafts arrived. The open session gets its unsent text back when
/// the composer is empty.
pub(crate) fn loaded(window: &MainWindow, loaded: &ComposerDrafts) {
    let active = active_session(window);
    let restored = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.drafts = loaded.clone();
        state.shown_for = active;
        active.and_then(|session_id| state.drafts.take_for_session(session_id))
    });
    if let Some(text) = restored {
        if window.get_draft().is_empty() {
            set_composer(window, &text);
        }
    }
    show_recent(window);
}

/// The owner edited the composer. Clearing it keeps what was there.
pub(crate) fn edited(window: &MainWindow, text: &str) {
    let cleared = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if state.shown_for.is_none() {
            state.shown_for = active_session(window);
        }
        let previous = std::mem::replace(&mut state.last_text, text.to_owned());
        let cleared = text.trim().is_empty() && worth_keeping(&previous);
        if cleared {
            state.drafts.remember_cleared(&previous);
        }
        cleared
    });
    if cleared {
        show_recent(window);
        save_now(window);
    } else {
        save_soon(window);
    }
}

/// Text the owner wrote but that will not be sent, such as a cleared follow-up or a
/// steering note the run never took, goes to the cleared drafts so it can be
/// brought back or copied. Short text is not worth keeping.
pub(crate) fn keep_unsent(window: &MainWindow, text: &str) {
    if !worth_keeping(text) {
        return;
    }
    STATE.with(|state| state.borrow_mut().drafts.remember_cleared(text));
    show_recent(window);
    save_now(window);
}

/// A turn was accepted: what the composer held was sent, not abandoned.
pub(crate) fn sent(window: &MainWindow) {
    let active = active_session(window);
    STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.last_text.clear();
        if let Some(session_id) = active {
            state.drafts.take_for_session(session_id);
        }
    });
    save_soon(window);
}

/// Another session is about to be shown: the current one keeps its unsent
/// text, and the next one gets its own back.
pub(crate) fn session_changing(window: &MainWindow) {
    let text = window.get_draft().to_string();
    let next = active_session(window);
    let restored = STATE.with(|state| {
        let mut state = state.borrow_mut();
        let previous = state.shown_for;
        if previous != next && worth_keeping(&text) {
            match previous {
                Some(session_id) => state.drafts.keep_for_session(session_id, &text),
                None => state.drafts.remember_cleared(&text),
            }
        }
        state.shown_for = next;
        state.last_text.clear();
        next.and_then(|session_id| state.drafts.take_for_session(session_id))
    });
    window.set_draft(SharedString::default());
    if let Some(text) = restored {
        set_composer(window, &text);
    }
    show_recent(window);
    save_now(window);
}

/// Brings a cleared draft back. Text already in the composer is kept in the
/// list instead of being lost.
pub(crate) fn restore(window: &MainWindow, index: usize) {
    let current = window.get_draft().to_string();
    let text = STATE.with(|state| {
        let mut state = state.borrow_mut();
        if index >= state.drafts.recent.len() {
            return None;
        }
        let text = state.drafts.recent.remove(index);
        if worth_keeping(&current) && current != text {
            state.drafts.remember_cleared(&current);
        }
        Some(text)
    });
    if let Some(text) = text {
        set_composer(window, &text);
        window.global::<App>().set_drafts_open(false);
        let app = window.global::<App>();
        app.set_composer_focus_tick(app.get_composer_focus_tick() + 1);
        show_recent(window);
        save_now(window);
    }
}

/// The composer text with `text` added: it replaces an empty composer, and
/// otherwise goes on a new line after what was typed, so nothing is lost and
/// the owner is not asked anything.
pub(crate) fn composer_with(current: &str, text: &str) -> String {
    if current.trim().is_empty() {
        text.to_owned()
    } else {
        format!(
            "{}
{text}",
            current.trim_end()
        )
    }
}

/// Puts a follow-up or a sent message's text in the composer to edit and send.
pub(crate) fn put_in_composer(window: &MainWindow, text: &str) {
    let joined = composer_with(window.get_draft().as_str(), text);
    set_composer(window, &joined);
    let app = window.global::<App>();
    app.set_composer_focus_tick(app.get_composer_focus_tick() + 1);
    save_soon(window);
}

/// Forgets every cleared draft. The composer's own text stays.
pub(crate) fn forget_recent(window: &MainWindow) {
    STATE.with(|state| state.borrow_mut().drafts.recent.clear());
    show_recent(window);
    save_now(window);
}

#[cfg(test)]
pub(crate) fn reset_for_test() {
    STATE.with(|state| *state.borrow_mut() = DraftState::default());
}
