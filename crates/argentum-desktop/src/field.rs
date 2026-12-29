// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A text field: several lines, selection with mouse and keyboard, undo, and the
//! system's input methods.

use std::{borrow::Cow, ops::Range, rc::Rc, time::Duration};

use argentum_view::say::listed;

use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    GlobalElementId, InspectorElementId, IntoElement, KeyBinding, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Render, Role,
    ScrollEvent, SharedString, Style, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    Window, WrappedLine, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::{theme, trust};

actions!(
    field,
    [
        Backspace,
        Delete,
        DeleteWord,
        Left,
        Right,
        Up,
        Down,
        WordLeft,
        WordRight,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectWordLeft,
        SelectWordRight,
        SelectAll,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Top,
        Bottom,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        NewLine,
        Submit,
    ]
);

pub fn bind(cx: &mut App) {
    let here = Some("Field");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, here),
        KeyBinding::new("shift-backspace", Backspace, here),
        KeyBinding::new("delete", Delete, here),
        KeyBinding::new("ctrl-backspace", DeleteWord, here),
        KeyBinding::new("left", Left, here),
        KeyBinding::new("right", Right, here),
        KeyBinding::new("up", Up, here),
        KeyBinding::new("down", Down, here),
        KeyBinding::new("ctrl-left", WordLeft, here),
        KeyBinding::new("ctrl-right", WordRight, here),
        KeyBinding::new("shift-left", SelectLeft, here),
        KeyBinding::new("shift-right", SelectRight, here),
        KeyBinding::new("shift-up", SelectUp, here),
        KeyBinding::new("shift-down", SelectDown, here),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, here),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, here),
        KeyBinding::new("ctrl-a", SelectAll, here),
        KeyBinding::new("home", Home, here),
        KeyBinding::new("end", End, here),
        KeyBinding::new("shift-home", SelectHome, here),
        KeyBinding::new("shift-end", SelectEnd, here),
        KeyBinding::new("ctrl-home", Top, here),
        KeyBinding::new("ctrl-end", Bottom, here),
        KeyBinding::new("ctrl-v", Paste, here),
        KeyBinding::new("shift-insert", Paste, here),
        KeyBinding::new("ctrl-c", Copy, here),
        KeyBinding::new("ctrl-insert", Copy, here),
        KeyBinding::new("ctrl-x", Cut, here),
        KeyBinding::new("ctrl-z", Undo, here),
        KeyBinding::new("ctrl-y", Redo, here),
        KeyBinding::new("ctrl-shift-z", Redo, here),
        KeyBinding::new("shift-enter", NewLine, here),
        KeyBinding::new("enter", Submit, here),
    ]);
}

const DOT: &str = "\u{2022}";

pub enum FieldEvent {
    Changed,
    Submitted,
}

/// Files or a picture were pasted, which no text field can take itself.
pub struct Pasted(pub ClipboardItem);

#[derive(Clone)]
struct Before {
    text: String,
    selected: Range<usize>,
    /// Typing one letter after another is one step back, not many.
    typing: bool,
}

/// What a field is called. It stays while the language of the window changes, so a text
/// of Argentum is kept in English, as [`said!`] marks it, and translated when it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phrase {
    Ours(Cow<'static, str>),
    /// What somebody else wrote, or a text that is put together.
    Other(SharedString),
}

impl Phrase {
    fn now(&self) -> SharedString {
        match self {
            Self::Ours(text) => listed(text).into_owned().into(),
            Self::Other(text) => text.clone(),
        }
    }
}

impl From<&'static str> for Phrase {
    fn from(text: &'static str) -> Self {
        Self::Ours(text.into())
    }
}

impl From<Cow<'static, str>> for Phrase {
    fn from(text: Cow<'static, str>) -> Self {
        Self::Ours(text)
    }
}

impl From<String> for Phrase {
    fn from(text: String) -> Self {
        Self::Other(text.into())
    }
}

impl From<SharedString> for Phrase {
    fn from(text: SharedString) -> Self {
        Self::Other(text)
    }
}

pub struct Field {
    focus: FocusHandle,
    label: Phrase,
    placeholder: Phrase,
    text: String,
    selected: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    max_lines: usize,
    /// Never drawn, copied or read out.
    secret: bool,
    /// Stands in a question, which has its own fixed colours.
    asking: bool,
    /// Pasted files go to whoever listens.
    takes_files: bool,
    lines: Rc<Vec<WrappedLine>>,
    bounds: Bounds<Pixels>,
    line_height: Pixels,
    scroll: Pixels,
    /// How far a single line is moved to the left.
    slide: Pixels,
    follow: bool,
    dragging: bool,
    goal_x: Option<Pixels>,
    undo: Vec<Before>,
    redo: Vec<Before>,
    lit: bool,
    blink: Option<Task<()>>,
}

impl EventEmitter<FieldEvent> for Field {}
impl EventEmitter<Pasted> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Field {
    pub fn new(
        label: impl Into<Phrase>,
        placeholder: impl Into<Phrase>,
        max_lines: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            label: label.into(),
            placeholder: placeholder.into(),
            text: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            max_lines,
            secret: false,
            asking: false,
            takes_files: false,
            lines: Rc::default(),
            bounds: Bounds::default(),
            line_height: px(20.),
            scroll: px(0.),
            slide: px(0.),
            follow: true,
            dragging: false,
            goal_x: None,
            undo: Vec::new(),
            redo: Vec::new(),
            lit: true,
            blink: None,
        }
    }

    /// For keys. The letters show as dots and cannot be copied out.
    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// Uses the colours of a question instead of the theme's.
    pub fn asking(mut self) -> Self {
        self.asking = true;
        self
    }

    /// Hands pasted files and pictures on.
    pub fn takes_files(mut self) -> Self {
        self.takes_files = true;
        self
    }

    fn paste(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        // A table that was copied is there as a picture too. Its text is what is meant.
        let says = |entry: &ClipboardEntry| match entry {
            ClipboardEntry::String(text) => !text.text().trim().is_empty(),
            _ => false,
        };
        let only_text = |entry: &ClipboardEntry| matches!(entry, ClipboardEntry::String(_));
        if self.takes_files
            && !item.entries().iter().any(says)
            && !item.entries().iter().all(only_text)
        {
            cx.emit(Pasted(item));
        } else if let Some(text) = item.text() {
            let text = text.replace("\r\n", "\n");
            self.replace(self.selected.clone(), &text, window, cx);
        }
    }

    pub fn label(&self) -> SharedString {
        self.label.now()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces everything and selects it, so typing starts over.
    pub fn fill(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        self.undo.clear();
        self.redo.clear();
        self.text = text.to_owned();
        self.selected = 0..self.text.len();
        self.reversed = false;
        self.marked = None;
        self.moved(window, cx);
    }

    /// Replaces everything and puts the caret at its end.
    pub fn put(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        self.fill(text, window, cx);
        self.selected = text.len()..text.len();
        self.changed(window, cx);
    }

    /// What is drawn: the text, or a dot for each letter of a secret.
    fn shown(&self) -> SharedString {
        if self.secret {
            DOT.repeat(self.text.chars().count()).into()
        } else {
            self.text.clone().into()
        }
    }

    fn to_shown(&self, offset: usize) -> usize {
        if self.secret {
            self.text[..offset].chars().count() * DOT.len()
        } else {
            offset
        }
    }

    fn behind(&self, offset: usize) -> usize {
        if self.secret {
            self.text
                .char_indices()
                .nth(offset / DOT.len())
                .map_or(self.text.len(), |(ix, _)| ix)
        } else {
            offset.min(self.text.len())
        }
    }

    pub fn set_placeholder(&mut self, text: impl Into<Phrase>, cx: &mut Context<Self>) {
        let text = text.into();
        if self.placeholder != text {
            self.placeholder = text;
            cx.notify();
        }
    }

    /// Writes at the caret, as if typed.
    #[cfg(any(test, feature = "pictures"))]
    pub fn write(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        self.replace(self.selected.clone(), text, window, cx);
    }

    /// Takes what was written and leaves the field empty.
    pub fn take(&mut self, window: &Window, cx: &mut Context<Self>) -> String {
        self.undo.clear();
        self.redo.clear();
        self.selected = 0..0;
        self.marked = None;
        self.scroll = px(0.);
        let text = std::mem::take(&mut self.text);
        self.changed(window, cx);
        text
    }

    fn head(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    /// The caret stays lit while something happens and blinks when it rests.
    fn wake(&mut self, cx: &mut Context<Self>) {
        self.lit = true;
        self.blink = Some(cx.spawn(async move |this, cx| {
            // After a while without typing it rests lit, so an idle window draws
            // nothing.
            for _ in 0..40 {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let next = this.update(cx, |this, cx| {
                    this.lit = !this.lit;
                    cx.notify();
                });
                if next.is_err() {
                    return;
                }
            }
        }));
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        self.moved(window, cx);
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.moved(window, cx);
    }

    fn moved(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.follow = true;
        self.goal_x = None;
        if let Some(last) = self.undo.last_mut() {
            last.typing = false;
        }
        self.wake(cx);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.follow = true;
        self.goal_x = None;
        self.wake(cx);
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn before(&self, offset: usize) -> usize {
        self.text[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(ix, _)| ix)
    }

    fn after(&self, offset: usize) -> usize {
        self.text[offset..]
            .graphemes(true)
            .next()
            .map_or(self.text.len(), |next| offset + next.len())
    }

    fn word_before(&self, offset: usize) -> usize {
        if self.secret {
            return 0;
        }
        self.text[..offset]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(ix, _)| ix)
    }

    fn word_after(&self, offset: usize) -> usize {
        if self.secret {
            return self.text.len();
        }
        self.text[offset..]
            .unicode_word_indices()
            .next()
            .map_or(self.text.len(), |(ix, word)| offset + ix + word.len())
    }

    /// Where a byte of the text stands, from the top left of the whole text.
    fn place(&self, offset: usize) -> Point<Pixels> {
        let offset = self.to_shown(offset);
        let (mut y, mut start) = (px(0.), 0);
        for line in self.lines.iter() {
            let end = start + line.len();
            if offset <= end {
                let place = line
                    .position_for_index(offset - start, self.line_height)
                    .unwrap_or_default();
                return point(place.x, place.y + y);
            }
            y += line.size(self.line_height).height;
            start = end + 1;
        }
        point(px(0.), px(0.))
    }

    fn at(&self, place: Point<Pixels>) -> usize {
        let (mut y, mut start) = (px(0.), 0);
        if place.y < px(0.) {
            return 0;
        }
        for line in self.lines.iter() {
            let height = line.size(self.line_height).height;
            if place.y < y + height {
                let inside = point(place.x.max(px(0.)), place.y - y);
                let (Ok(ix) | Err(ix)) = line.closest_index_for_position(inside, self.line_height);
                return self.behind(start + ix);
            }
            y += height;
            start += line.len() + 1;
        }
        self.text.len()
    }

    fn under(&self, position: Point<Pixels>) -> usize {
        if self.text.is_empty() {
            return 0;
        }
        self.at(position - self.bounds.origin + point(self.slide, self.scroll))
    }

    fn height(&self) -> Pixels {
        self.lines
            .iter()
            .map(|line| line.size(self.line_height).height)
            .fold(px(0.), |sum, height| sum + height)
            .max(self.line_height)
    }

    /// A line up or down. At the first and last line it goes to the start and end.
    fn vertical(&self, lines: f32) -> (usize, Pixels) {
        let place = self.place(self.head());
        let x = self.goal_x.unwrap_or(place.x);
        let y = place.y + self.line_height * lines;
        let offset = if y < px(0.) {
            0
        } else if y >= self.height() {
            self.text.len()
        } else {
            self.at(point(x, y + self.line_height / 2.))
        };
        (offset, x)
    }

    fn line_edge(&self, end: bool) -> usize {
        let place = self.place(self.head());
        let x = if end { px(100_000.) } else { px(0.) };
        self.at(point(x, place.y + self.line_height / 2.))
    }

    fn keep(&mut self, typing: bool) {
        self.redo.clear();
        if typing && self.undo.last().is_some_and(|last| last.typing) {
            return;
        }
        self.undo.push(Before {
            text: self.text.clone(),
            selected: self.selected.clone(),
            typing,
        });
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
    }

    fn replace(&mut self, range: Range<usize>, new: &str, window: &Window, cx: &mut Context<Self>) {
        let one_line = (self.max_lines == 1 && new.contains(['\n', '\r']))
            .then(|| new.split_whitespace().collect::<Vec<_>>().join(" "));
        let new = one_line.as_deref().unwrap_or(new);
        let typing = new.graphemes(true).count() == 1 && !new.contains(char::is_whitespace);
        // What an input method composed is one step back together with its result.
        if self.marked.is_none() {
            self.keep(typing && range.is_empty());
        }
        self.text.replace_range(range.clone(), new);
        let end = range.start + new.len();
        self.selected = end..end;
        self.reversed = false;
        self.marked = None;
        self.changed(window, cx);
    }

    fn restore(&mut self, back: bool, window: &Window, cx: &mut Context<Self>) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(step) = from.pop() else { return };
        to.push(Before {
            text: std::mem::replace(&mut self.text, step.text),
            selected: std::mem::replace(&mut self.selected, step.selected),
            typing: false,
        });
        self.reversed = false;
        self.marked = None;
        self.changed(window, cx);
    }

    fn chosen(&self) -> Option<String> {
        (!self.selected.is_empty() && !self.secret)
            .then(|| self.text[self.selected.clone()].to_owned())
    }

    fn utf8(&self, offset: usize) -> usize {
        let mut units = 0;
        for (ix, c) in self.text.char_indices() {
            if units >= offset {
                return ix;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    fn utf16(&self, offset: usize) -> usize {
        self.text[..offset].encode_utf16().count()
    }

    fn bytes_of(&self, range: &Range<usize>) -> Range<usize> {
        self.utf8(range.start)..self.utf8(range.end)
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16(range.start)..self.utf16(range.end)
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let offset = self.under(event.position);
        self.dragging = event.click_count == 1;
        match event.click_count {
            1 if event.modifiers.shift => self.select_to(offset, window, cx),
            1 => self.move_to(offset, window, cx),
            2 => {
                let word = self
                    .text
                    .split_word_bound_indices()
                    .filter(|_| !self.secret)
                    .map(|(start, word)| start..start + word.len())
                    .find(|range| offset < range.end);
                if let Some(word) = word {
                    self.move_to(word.start, window, cx);
                    self.select_to(word.end, window, cx);
                }
            }
            _ => {
                self.move_to(0, window, cx);
                self.select_to(self.text.len(), window, cx);
            }
        }
        cx.stop_propagation();
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.dragging && event.pressed_button == Some(MouseButton::Left) {
            self.select_to(self.under(event.position), window, cx);
        }
    }

    fn wheel(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let most = (self.height() - self.bounds.size.height).max(px(0.));
        if most <= px(0.) {
            return;
        }
        let by = event.delta.pixel_delta(self.line_height).y;
        self.scroll = (self.scroll - by).clamp(px(0.), most);
        self.follow = false;
        cx.stop_propagation();
        cx.notify();
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.secret {
            return None;
        }
        let range = self.bytes_of(&range);
        *actual = Some(self.to_utf16(&range));
        self.text.get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.bytes_of(&range);
        self.reversed = false;
        self.moved(window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.utf16(self.text.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes_of(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        self.replace(range, new, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.bytes_of(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        if self.marked.is_none() {
            self.keep(false);
        }
        self.text.replace_range(range.clone(), new);
        self.marked = (!new.is_empty()).then(|| range.start..range.start + new.len());
        let base = self.utf16(range.start);
        self.selected = match selected {
            Some(inside) => self.bytes_of(&(base + inside.start..base + inside.end)),
            None => range.start + new.len()..range.start + new.len(),
        };
        self.reversed = false;
        self.changed(window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.bytes_of(&range);
        let from = self.place(range.start);
        let origin = bounds.origin + point(from.x - self.slide, from.y - self.scroll);
        Some(Bounds::new(origin, size(px(1.), self.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        place: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.utf16(self.under(place)))
    }
}

struct FieldText(Entity<Field>);

struct Prepared {
    lines: Rc<Vec<WrappedLine>>,
    back: Vec<PaintQuad>,
    caret: Option<PaintQuad>,
}

fn runs(field: &Field, window: &Window, cx: &App) -> (SharedString, Vec<TextRun>) {
    let style = window.text_style();
    if field.text.is_empty() {
        let text = field.placeholder.now();
        let mut run = style.to_run(text.len());
        run.color = if field.asking {
            trust::colors().text_2.opacity(0.75)
        } else {
            theme(cx).text_3
        };
        return (text, vec![run]);
    }
    let marked = field.marked.clone().unwrap_or(0..0);
    let marked = field.to_shown(marked.start)..field.to_shown(marked.end);
    let parts = [
        0..marked.start,
        marked.clone(),
        marked.end..field.to_shown(field.text.len()),
    ];
    let runs = parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut run = style.to_run(part.len());
            if part == marked {
                run.underline = Some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(run.color),
                    wavy: false,
                });
            }
            run
        })
        .collect();
    (field.shown(), runs)
}

impl Element for FieldText {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let field = self.0.read(cx);
        let max_lines = field.max_lines;
        let wraps = max_lines > 1;
        let (text, runs) = runs(field, window, cx);
        let style = Style {
            size: size(relative(1.).into(), gpui::auto()),
            ..Style::default()
        };
        // Read here: while it is measured, the text style around it is not known.
        let line = window.line_height();
        let font = window.text_style().font_size.to_pixels(window.rem_size());
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.or(match available.width {
                gpui::AvailableSpace::Definite(width) => Some(width),
                _ => None,
            });
            let lines = window
                .text_system()
                .shape_text(text.clone(), font, &runs, width.filter(|_| wraps), None)
                .unwrap_or_default();
            let height = lines
                .iter()
                .map(|one| one.size(line).height)
                .fold(px(0.), |sum, height| sum + height);
            size(
                width.unwrap_or(px(200.)),
                height.clamp(line, line * max_lines as f32),
            )
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let line_height = window.line_height();
        let font = window.text_style().font_size.to_pixels(window.rem_size());
        let (text, runs) = runs(self.0.read(cx), window, cx);
        let wrap = (self.0.read(cx).max_lines > 1).then_some(bounds.size.width);
        let lines: Vec<WrappedLine> = window
            .text_system()
            .shape_text(text, font, &runs, wrap, None)
            .map(|lines| lines.into_vec())
            .unwrap_or_default();
        let lines = Rc::new(lines);
        let (selected, caret_color) = if self.0.read(cx).asking {
            let trust = trust::colors();
            (trust.text.opacity(0.24), trust.text)
        } else {
            (theme(cx).selected(), theme(cx).accent_ink)
        };
        let focused = self.0.read(cx).focus.is_focused(window);
        self.0.update(cx, |field, _| {
            let empty = field.text.is_empty();
            field.bounds = bounds;
            field.line_height = line_height;
            field.lines = if empty { Rc::default() } else { lines.clone() };
            let caret = field.place(field.head());
            let most = (field.height() - bounds.size.height).max(px(0.));
            if field.follow {
                field.scroll = field
                    .scroll
                    .min(caret.y)
                    .max(caret.y + line_height - bounds.size.height);
            }
            field.scroll = field.scroll.clamp(px(0.), most);
            if wrap.is_none() {
                let long = field
                    .lines
                    .iter()
                    .map(|line| line.width())
                    .fold(px(0.), Pixels::max);
                let most = (long + px(2.) - bounds.size.width).max(px(0.));
                if field.follow {
                    field.slide = field
                        .slide
                        .min(caret.x)
                        .max(caret.x + px(2.) - bounds.size.width);
                }
                field.slide = field.slide.clamp(px(0.), most);
            }
            let origin = bounds.origin - point(field.slide, field.scroll);
            let mut back = Vec::new();
            if focused && !field.selected.is_empty() {
                let (from, to) = (
                    field.place(field.selected.start),
                    field.place(field.selected.end),
                );
                let mut y = from.y;
                while y <= to.y {
                    let left = if y == from.y { from.x } else { px(0.) };
                    let right = if y == to.y { to.x } else { bounds.size.width };
                    back.push(fill(
                        Bounds::from_corners(
                            origin + point(left, y),
                            origin + point(right.max(left), y + line_height),
                        ),
                        selected,
                    ));
                    y += line_height;
                }
            }
            let caret = (focused && field.lit && field.selected.is_empty()).then(|| {
                fill(
                    Bounds::new(
                        origin + caret + point(px(-1.), px(2.)),
                        size(px(1.5), line_height - px(4.)),
                    ),
                    caret_color,
                )
            });
            Prepared { lines, back, caret }
        })
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        ready: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, scrolled) = {
            let field = self.0.read(cx);
            (field.focus.clone(), point(field.slide, field.scroll))
        };
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        let line_height = window.line_height();
        // Letters may reach a little over their line, so only the height is cut.
        let mask = gpui::ContentMask {
            bounds: Bounds::new(
                bounds.origin - point(px(2.), px(0.)),
                bounds.size + size(px(4.), px(0.)),
            ),
        };
        window.with_content_mask(Some(mask), |window| {
            for quad in ready.back.drain(..) {
                window.paint_quad(quad);
            }
            let mut origin = bounds.origin - scrolled;
            for line in ready.lines.iter() {
                line.paint(origin, line_height, TextAlign::Left, None, window, cx)
                    .ok();
                origin.y += line.size(line_height).height;
            }
            if let Some(caret) = ready.caret.take() {
                window.paint_quad(caret);
            }
        });
    }
}

macro_rules! on {
    ($element:expr, $cx:expr, $($action:ty => |$this:ident, $window:ident, $inner:ident| $body:expr),* $(,)?) => {
        $element$(.on_action($cx.listener(
            |$this: &mut Field, _: &$action, $window: &mut Window, $inner: &mut Context<Field>| { $body; }
        )))*
    };
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .id("field")
            .key_context("Field")
            .track_focus(&self.focus)
            .role(match (self.secret, self.max_lines) {
                (true, _) => Role::PasswordInput,
                (_, 1) => Role::TextInput,
                _ => Role::MultilineTextInput,
            })
            .aria_label(self.label())
            .aria_value(self.shown())
            .aria_placeholder(self.placeholder.now())
            .w_full()
            .cursor(CursorStyle::IBeam);
        on!(base, cx,
            Left => |this, window, cx| {
                let to = if this.selected.is_empty() { this.before(this.head()) } else { this.selected.start };
                this.move_to(to, window, cx)
            },
            Right => |this, window, cx| {
                let to = if this.selected.is_empty() { this.after(this.head()) } else { this.selected.end };
                this.move_to(to, window, cx)
            },
            Up => |this, window, cx| { let (to, x) = this.vertical(-1.); this.move_to(to, window, cx); this.goal_x = Some(x) },
            Down => |this, window, cx| { let (to, x) = this.vertical(1.); this.move_to(to, window, cx); this.goal_x = Some(x) },
            SelectUp => |this, window, cx| { let (to, x) = this.vertical(-1.); this.select_to(to, window, cx); this.goal_x = Some(x) },
            SelectDown => |this, window, cx| { let (to, x) = this.vertical(1.); this.select_to(to, window, cx); this.goal_x = Some(x) },
            WordLeft => |this, window, cx| this.move_to(this.word_before(this.head()), window, cx),
            WordRight => |this, window, cx| this.move_to(this.word_after(this.head()), window, cx),
            SelectLeft => |this, window, cx| this.select_to(this.before(this.head()), window, cx),
            SelectRight => |this, window, cx| this.select_to(this.after(this.head()), window, cx),
            SelectWordLeft => |this, window, cx| this.select_to(this.word_before(this.head()), window, cx),
            SelectWordRight => |this, window, cx| this.select_to(this.word_after(this.head()), window, cx),
            SelectAll => |this, window, cx| { this.move_to(0, window, cx); this.select_to(this.text.len(), window, cx) },
            Home => |this, window, cx| this.move_to(this.line_edge(false), window, cx),
            End => |this, window, cx| this.move_to(this.line_edge(true), window, cx),
            SelectHome => |this, window, cx| this.select_to(this.line_edge(false), window, cx),
            SelectEnd => |this, window, cx| this.select_to(this.line_edge(true), window, cx),
            Top => |this, window, cx| this.move_to(0, window, cx),
            Bottom => |this, window, cx| this.move_to(this.text.len(), window, cx),
            Backspace => |this, window, cx| {
                let range = if this.selected.is_empty() { this.before(this.head())..this.head() } else { this.selected.clone() };
                if !range.is_empty() { this.replace(range, "", window, cx) }
            },
            Delete => |this, window, cx| {
                let range = if this.selected.is_empty() { this.head()..this.after(this.head()) } else { this.selected.clone() };
                if !range.is_empty() { this.replace(range, "", window, cx) }
            },
            DeleteWord => |this, window, cx| {
                let range = if this.selected.is_empty() { this.word_before(this.head())..this.head() } else { this.selected.clone() };
                if !range.is_empty() { this.replace(range, "", window, cx) }
            },
            Paste => |this, window, cx| this.paste(window, cx),
            Copy => |this, _window, cx| {
                if let Some(text) = this.chosen() { cx.write_to_clipboard(ClipboardItem::new_string(text)) } else { cx.propagate() }
            },
            Cut => |this, window, cx| if let Some(text) = this.chosen() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.replace(this.selected.clone(), "", window, cx)
            },
            Undo => |this, window, cx| this.restore(true, window, cx),
            Redo => |this, window, cx| this.restore(false, window, cx),
            NewLine => |this, window, cx| this.replace(this.selected.clone(), "\n", window, cx),
            Submit => |_this, _window, cx| cx.emit(FieldEvent::Submitted),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
        .on_mouse_move(cx.listener(Self::drag))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _: &MouseUpEvent, _, _| this.dragging = false),
        )
        .on_scroll(cx.listener(Self::wheel))
        .child(FieldText(cx.entity()))
    }
}
