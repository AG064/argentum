// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The conversation, a page at a time. The window builds items only for the
//! newest rows; earlier pages are added at the start as the reader scrolls up,
//! so a long session costs what is shown of it rather than all of it. A row's
//! view, with its Markdown, is made only when the row is first shown.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};

use slint::{Model, ModelNotify, ModelTracker};

use crate::ConversationMessageView;

/// Rows in one page.
pub(crate) const PAGE_ROWS: usize = 30;

/// A row not shown yet: how to make its view, and the view once made.
pub(crate) struct LazyRow {
    /// Two rows with one key look the same, so a view made for one serves
    /// the other.
    key: String,
    make: Box<dyn Fn() -> ConversationMessageView>,
    view: OnceCell<ConversationMessageView>,
}

impl LazyRow {
    pub(crate) fn new(key: String, make: impl Fn() -> ConversationMessageView + 'static) -> Self {
        Self {
            key,
            make: Box::new(make),
            view: OnceCell::new(),
        }
    }

    pub(crate) fn view(&self) -> ConversationMessageView {
        self.view.get_or_init(|| (self.make)()).clone()
    }
}

pub(crate) struct PagedMessages {
    rows: RefCell<Vec<LazyRow>>,
    /// The first row that is shown.
    start: Cell<usize>,
    notify: ModelNotify,
}

impl PagedMessages {
    /// Shows the newest page, or the newest `at_least` rows when the reader
    /// had already loaded more.
    pub(crate) fn new(rows: Vec<LazyRow>, at_least: usize) -> Self {
        let start = rows.len().saturating_sub(at_least.max(PAGE_ROWS));
        Self {
            rows: RefCell::new(rows),
            start: Cell::new(start),
            notify: ModelNotify::default(),
        }
    }

    pub(crate) fn total(&self) -> usize {
        self.rows.borrow().len()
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

    /// Takes the same conversation with older rows before the ones held.
    /// The older ones stay hidden until `show_earlier`.
    pub(crate) fn extend_back(&self, rows: Vec<LazyRow>) {
        let mut held = self.rows.borrow_mut();
        let Some(added) = rows.len().checked_sub(held.len()) else {
            return;
        };
        let old = std::mem::replace(&mut *held, rows);
        let mut changed = Vec::new();
        for (index, old) in old.into_iter().enumerate() {
            let row = &mut held[added + index];
            if row.key == old.key {
                row.view = old.view;
            } else if index >= self.start.get() {
                changed.push(index - self.start.get());
            }
        }
        drop(held);
        self.start.set(self.start.get() + added);
        for row in changed {
            self.notify.row_changed(row);
        }
    }
}

impl Model for PagedMessages {
    type Data = ConversationMessageView;

    fn row_count(&self) -> usize {
        self.total() - self.start.get()
    }

    fn row_data(&self, row: usize) -> Option<ConversationMessageView> {
        self.rows
            .borrow()
            .get(self.start.get().checked_add(row)?)
            .map(LazyRow::view)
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
    use std::rc::Rc;

    use super::*;

    fn numbered(range: std::ops::Range<usize>, made: &Rc<Cell<usize>>) -> Vec<LazyRow> {
        range
            .map(|row| {
                let made = made.clone();
                LazyRow::new(row.to_string(), move || {
                    made.set(made.get() + 1);
                    ConversationMessageView {
                        text: row.to_string().into(),
                        ..Default::default()
                    }
                })
            })
            .collect()
    }

    fn rows(count: usize) -> Vec<LazyRow> {
        numbered(0..count, &Rc::default())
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

    #[test]
    fn older_rows_join_in_front_and_made_views_are_kept() {
        let made = Rc::default();
        let model = PagedMessages::new(numbered(40..50, &made), 0);
        assert_eq!(made.get(), 0, "nothing is made before it is shown");
        assert_eq!(model.row_data(0).expect("first").text, "40");
        model.extend_back(numbered(0..50, &made));
        assert_eq!(model.row_count(), 10);
        assert!(model.has_earlier());
        assert_eq!(model.row_data(0).expect("same").text, "40");
        assert_eq!(made.get(), 1, "the row made before is not made again");
        model.show_earlier();
        assert_eq!(model.row_count(), 10 + PAGE_ROWS);
        assert_eq!(model.row_data(0).expect("older").text, "10");
    }
}
