// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The conversation, a page at a time. The window builds items only for the
//! newest rows; earlier pages are added at the start as the reader scrolls up,
//! so a long session costs what is shown of it rather than all of it.

use std::any::Any;
use std::cell::Cell;

use slint::{Model, ModelNotify, ModelTracker};

use crate::ConversationMessageView;

/// Rows in one page.
pub(crate) const PAGE_ROWS: usize = 30;

pub(crate) struct PagedMessages {
    rows: Vec<ConversationMessageView>,
    /// The first row that is shown.
    start: Cell<usize>,
    notify: ModelNotify,
}

impl PagedMessages {
    /// Shows the newest page, or the newest `at_least` rows when the reader
    /// had already loaded more.
    pub(crate) fn new(rows: Vec<ConversationMessageView>, at_least: usize) -> Self {
        let start = rows.len().saturating_sub(at_least.max(PAGE_ROWS));
        Self {
            rows,
            start: Cell::new(start),
            notify: ModelNotify::default(),
        }
    }

    pub(crate) fn total(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn has_earlier(&self) -> bool {
        self.start.get() > 0
    }

    /// Adds the page before the first shown row.
    pub(crate) fn show_earlier(&self) {
        let start = self.start.get();
        let added = start.min(PAGE_ROWS);
        if added > 0 {
            self.start.set(start - added);
            self.notify.row_added(0, added);
        }
    }
}

impl Model for PagedMessages {
    type Data = ConversationMessageView;

    fn row_count(&self) -> usize {
        self.rows.len() - self.start.get()
    }

    fn row_data(&self, row: usize) -> Option<ConversationMessageView> {
        self.rows.get(self.start.get().checked_add(row)?).cloned()
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(count: usize) -> Vec<ConversationMessageView> {
        (0..count)
            .map(|row| ConversationMessageView {
                text: row.to_string().into(),
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn shows_the_newest_page_and_adds_earlier_ones() {
        let model = PagedMessages::new(rows(PAGE_ROWS * 2 + 5), 0);
        assert_eq!(model.row_count(), PAGE_ROWS);
        assert_eq!(model.row_data(PAGE_ROWS - 1).expect("last").text, "64");
        model.show_earlier();
        assert_eq!(model.row_count(), PAGE_ROWS * 2);
        model.show_earlier();
        model.show_earlier();
        assert_eq!(model.row_count(), model.total());
        assert!(!model.has_earlier());
        assert_eq!(model.row_data(0).expect("first").text, "0");
    }

    #[test]
    fn keeps_what_was_loaded_and_never_hides_a_short_session() {
        assert_eq!(PagedMessages::new(rows(100), 72).row_count(), 72);
        assert_eq!(PagedMessages::new(rows(3), 0).row_count(), 3);
        assert!(!PagedMessages::new(rows(0), 0).has_earlier());
    }
}
