// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The conversation, a page at a time. The window builds items only for a
//! bounded run of rows: pages are added at one end as the reader scrolls and
//! dropped at the other, so a long session costs what is near the view rather
//! than all of it. A row's view, with its Markdown, is made when the row is
//! shown and forgotten when it is dropped.

use std::any::Any;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::VecDeque;

use slint::{Model, ModelNotify, ModelTracker};

use crate::ConversationMessageView;

/// Rows in one page.
pub(crate) const PAGE_ROWS: usize = 30;

/// The most rows shown at once. Frame time and memory grow with the rows
/// built, so rows beyond this are dropped at the far end.
pub(crate) const WINDOW_ROWS: usize = 200;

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

/// The most opened parts of rows that are remembered.
const OPEN_ROWS: usize = 1000;

/// What the reader opened in rows, oldest first, so a row built again looks as
/// it was left. Closed is how rows start, so only opened parts are held.
#[derive(Default)]
pub(crate) struct OpenRows(VecDeque<String>);

impl OpenRows {
    pub(crate) fn is_open(&self, key: &str) -> bool {
        self.0.iter().any(|held| held == key)
    }

    pub(crate) fn set(&mut self, key: &str, open: bool) {
        self.0.retain(|held| held != key);
        if open {
            if self.0.len() == OPEN_ROWS {
                self.0.pop_front();
            }
            self.0.push_back(key.to_owned());
        }
    }
}

pub(crate) struct PagedMessages {
    rows: RefCell<Vec<LazyRow>>,
    /// The first row that is shown.
    start: Cell<usize>,
    /// One past the last row that is shown.
    end: Cell<usize>,
    notify: ModelNotify,
}

impl PagedMessages {
    /// Shows the newest page, or the newest `at_least` rows when the reader
    /// had already loaded more.
    pub(crate) fn new(rows: Vec<LazyRow>, at_least: usize) -> Self {
        let end = rows.len();
        let start = end.saturating_sub(at_least.clamp(PAGE_ROWS, WINDOW_ROWS));
        Self::between(rows, start, end)
    }

    /// Shows `count` rows from the row with `key`, or the newest page when no
    /// row has it.
    pub(crate) fn from_key(rows: Vec<LazyRow>, key: &str, count: usize) -> Self {
        match rows.iter().position(|row| row.key == key) {
            Some(start) => {
                let end = rows.len().min(start + count.min(WINDOW_ROWS));
                Self::between(rows, start, end)
            }
            None => Self::new(rows, 0),
        }
    }

    fn between(rows: Vec<LazyRow>, start: usize, end: usize) -> Self {
        Self {
            rows: RefCell::new(rows),
            start: Cell::new(start),
            end: Cell::new(end),
            notify: ModelNotify::default(),
        }
    }

    pub(crate) fn total(&self) -> usize {
        self.rows.borrow().len()
    }

    pub(crate) fn first_key(&self) -> Option<String> {
        let rows = self.rows.borrow();
        rows.get(self.start.get()).map(|row| row.key.clone())
    }

    pub(crate) fn has_earlier(&self) -> bool {
        self.start.get() > 0
    }

    pub(crate) fn has_later(&self) -> bool {
        self.end.get() < self.total()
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

    /// Adds the page after the last shown row.
    pub(crate) fn show_later(&self) {
        let (count, end) = (self.row_count(), self.end.get());
        let added = (self.total() - end).min(PAGE_ROWS);
        if added > 0 {
            self.end.set(end + added);
            self.notify.row_added(count, added);
        }
    }

    /// Drops rows from the newest end until at most `keep` are shown.
    pub(crate) fn drop_newest(&self, keep: usize) {
        let removed = self.row_count().saturating_sub(keep);
        if removed > 0 {
            let end = self.end.get();
            self.forget(end - removed, end);
            self.end.set(end - removed);
            self.notify.row_removed(keep, removed);
        }
    }

    /// Drops rows from the oldest end until at most `keep` are shown.
    pub(crate) fn drop_oldest(&self, keep: usize) {
        let removed = self.row_count().saturating_sub(keep);
        if removed > 0 {
            let start = self.start.get();
            self.forget(start, start + removed);
            self.start.set(start + removed);
            self.notify.row_removed(0, removed);
        }
    }

    /// Goes back to the newest page.
    pub(crate) fn show_latest(&self) {
        let total = self.total();
        let start = total.saturating_sub(PAGE_ROWS);
        self.forget(self.start.get(), self.end.get().min(start));
        self.start.set(start);
        self.end.set(total);
        self.notify.reset();
    }

    /// Lets go of the views made for rows no longer shown.
    fn forget(&self, from: usize, to: usize) {
        let mut rows = self.rows.borrow_mut();
        if let Some(dropped) = rows.get_mut(from..to) {
            for row in dropped {
                row.view = OnceCell::new();
            }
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
            } else if (self.start.get()..self.end.get()).contains(&index) {
                changed.push(index - self.start.get());
            }
        }
        drop(held);
        self.start.set(self.start.get() + added);
        self.end.set(self.end.get() + added);
        for row in changed {
            self.notify.row_changed(row);
        }
    }
}

impl Model for PagedMessages {
    type Data = ConversationMessageView;

    fn row_count(&self) -> usize {
        self.end.get() - self.start.get()
    }

    fn row_data(&self, row: usize) -> Option<ConversationMessageView> {
        if row >= self.row_count() {
            return None;
        }
        self.rows
            .borrow()
            .get(self.start.get() + row)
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
        assert_eq!(PagedMessages::new(rows(900), 700).row_count(), WINDOW_ROWS);
        assert_eq!(PagedMessages::new(rows(3), 0).row_count(), 3);
        assert!(!PagedMessages::new(rows(0), 0).has_earlier());
    }

    #[test]
    fn the_window_stays_bounded_and_pages_both_ways() {
        let made = Rc::default();
        let model = PagedMessages::new(numbered(0..500, &made), 0);
        let first = || model.row_data(0).expect("first").text.to_string();
        let last = || {
            let row = model.row_count() - 1;
            model.row_data(row).expect("last").text.to_string()
        };
        while model.has_earlier() {
            model.show_earlier();
            model.drop_newest(WINDOW_ROWS);
            assert!(model.row_count() <= WINDOW_ROWS);
        }
        assert_eq!((first(), last()), ("0".into(), "199".into()));
        assert!(model.has_later());
        assert!(model.row_data(WINDOW_ROWS).is_none());
        while model.has_later() {
            model.show_later();
            model.drop_oldest(WINDOW_ROWS);
            assert!(model.row_count() <= WINDOW_ROWS);
        }
        assert_eq!((first(), last()), ("300".into(), "499".into()));
        // A dropped row's view was let go, and is made again when shown.
        let before = made.get();
        model.drop_newest(WINDOW_ROWS - PAGE_ROWS);
        model.show_later();
        assert_eq!(last(), "499");
        assert_eq!(made.get(), before + 1);
    }

    #[test]
    fn jumps_to_the_latest_and_keeps_its_place_across_a_refresh() {
        let model = PagedMessages::new(rows(500), 0);
        for _ in 0..20 {
            model.show_earlier();
            model.drop_newest(WINDOW_ROWS);
        }
        let key = model.first_key().expect("key");
        let refreshed = PagedMessages::from_key(rows(502), &key, model.row_count());
        assert_eq!(refreshed.first_key(), Some(key));
        assert_eq!(refreshed.row_count(), model.row_count());
        assert!(refreshed.has_later());
        refreshed.show_latest();
        assert!(!refreshed.has_later());
        assert_eq!(refreshed.row_count(), PAGE_ROWS);
        assert_eq!(refreshed.row_data(PAGE_ROWS - 1).expect("last").text, "501");
    }

    #[test]
    fn only_a_bounded_number_of_opened_parts_is_held() {
        let mut open = OpenRows::default();
        for part in 0..=OPEN_ROWS {
            open.set(&part.to_string(), true);
        }
        assert!(!open.is_open("0"));
        assert!(open.is_open("1"));
        open.set("1", false);
        assert!(!open.is_open("1"));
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
