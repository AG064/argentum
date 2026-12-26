// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Text that can be selected across paragraphs, lists, tables and code.
//!
//! Every text on screen has an address: the message, the step in it, the block and
//! the cell. A selection is two addresses with an offset. It stays right when the
//! list draws other messages, and copying reads the conversation, not the screen.

use std::{cell::RefCell, ops::Range, rc::Rc};

use argentum_view::markdown::Rich;
use gpui::{
    App, Bounds, CursorStyle, Element, ElementId, FontStyle, FontWeight, GlobalElementId, Hitbox,
    HitboxBehavior, Hsla, InspectorElementId, LayoutId, PaintQuad, Pixels, Point, SharedString,
    StrikethroughStyle, StyledText, TextLayout, TextRun, UnderlineStyle, Window, fill, point, px,
    size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::theme;

/// Message, step, block, cell.
pub type At = [u32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub at: At,
    pub offset: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Unit {
    #[default]
    Letter,
    Word,
    Block,
}

struct Shown {
    at: At,
    layout: TextLayout,
    links: Rc<Vec<(Range<usize>, SharedString)>>,
}

#[derive(Default)]
pub struct Selection {
    anchor: Option<Range2>,
    head: Option<Range2>,
    unit: Unit,
    pub dragging: bool,
    moved: bool,
    shown: Vec<Shown>,
}

/// The first and last spot of one unit, such as the word under the pointer.
type Range2 = (Spot, Spot);

pub type Shared = Rc<RefCell<Selection>>;

impl Selection {
    /// Called before the conversation draws, so only what is on screen can be hit.
    pub fn start_frame(&mut self) {
        self.shown.clear();
    }

    /// Whether anything was selected. A click alone selects nothing.
    pub fn clear(&mut self) -> bool {
        let selected = self.ends().is_some();
        self.dragging = false;
        self.head = None;
        self.anchor = None;
        selected
    }

    /// From and to, in reading order.
    pub fn ends(&self) -> Option<(Spot, Spot)> {
        let (anchor, head) = (self.anchor?, self.head?);
        let (from, to) = (anchor.0.min(head.0), anchor.1.max(head.1));
        (from != to).then_some((from, to))
    }

    pub fn select_all(&mut self, last: Spot) {
        let first = Spot {
            at: [0; 4],
            offset: 0,
        };
        self.anchor = Some((first, first));
        self.head = Some((last, last));
    }

    /// Where a letter stands on screen.
    #[cfg(any(test, feature = "pictures"))]
    pub fn place(&self, at: At, offset: usize) -> Point<Pixels> {
        let shown = self.shown.iter().find(|shown| shown.at == at);
        let layout = &shown.expect("on screen").layout;
        let place = layout.position_for_index(offset).expect("a letter");
        point(place.x, place.y + layout.line_height() / 2.)
    }

    fn range(&self, at: At, len: usize) -> Option<Range<usize>> {
        let (from, to) = self.ends()?;
        range_in(from, to, at, len)
    }

    fn hit(&self, position: Point<Pixels>) -> Option<(&Shown, usize, bool)> {
        let away = |shown: &&Shown| {
            let bounds = shown.layout.bounds();
            let gap = |value: Pixels, low: Pixels, high: Pixels| {
                (low - value).max(value - high).max(px(0.))
            };
            let y = gap(position.y, bounds.top(), bounds.bottom());
            let x = gap(position.x, bounds.left(), bounds.right());
            // The line counts first: beside a short line, not the line above.
            (f32::from(y) * 1000. + f32::from(x)) as u64
        };
        let shown = self.shown.iter().min_by_key(away)?;
        let inside = shown.layout.bounds().contains(&position);
        Some((shown, edge(&shown.layout, position), inside))
    }

    fn unit_at(&self, position: Point<Pixels>) -> Option<Range2> {
        let (shown, offset, _) = self.hit(position)?;
        let spot = |offset| Spot {
            at: shown.at,
            offset,
        };
        Some(match self.unit {
            Unit::Letter => (spot(offset), spot(offset)),
            Unit::Word => {
                let under = shown.layout.index_for_position(position).unwrap_or(offset);
                let word = word_at(&shown.layout.text(), under);
                (spot(word.start), spot(word.end))
            }
            Unit::Block => (spot(0), spot(shown.layout.len())),
        })
    }

    pub fn press(&mut self, position: Point<Pixels>, clicks: usize, extend: bool) {
        self.unit = match clicks {
            0 | 1 => Unit::Letter,
            2 => Unit::Word,
            _ => Unit::Block,
        };
        let unit = self.unit_at(position);
        if !extend || self.anchor.is_none() {
            self.anchor = unit;
        }
        self.head = unit;
        self.dragging = unit.is_some();
        self.moved = false;
    }

    /// Whether it was made from its start to its end.
    pub fn goes_down(&self) -> bool {
        let start = |end: Option<Range2>| end.map(|(from, _)| from);
        start(self.anchor) <= start(self.head)
    }

    /// Whether the selection changed.
    pub fn drag(&mut self, position: Point<Pixels>) -> bool {
        if !self.dragging {
            return false;
        }
        let unit = self.unit_at(position);
        let changed = unit.is_some() && unit != self.head;
        if changed {
            self.head = unit;
            self.moved = true;
        }
        changed
    }

    /// Ends a drag. A click that selected nothing gives the link under it.
    pub fn release(&mut self, position: Point<Pixels>) -> Option<SharedString> {
        let clicked = self.dragging && !self.moved && self.ends().is_none();
        self.dragging = false;
        if !clicked {
            return None;
        }
        self.link_at(position)
    }

    fn link_at(&self, position: Point<Pixels>) -> Option<SharedString> {
        let (shown, _, inside) = self.hit(position)?;
        // The letter under the pointer, not the nearest edge.
        let index = shown.layout.index_for_position(position).ok()?;
        shown
            .links
            .iter()
            .find(|(range, _)| inside && range.contains(&index))
            .map(|(_, link)| link.clone())
    }
}

/// The edge between two letters that is nearest to a place.
fn edge(layout: &TextLayout, position: Point<Pixels>) -> usize {
    let (bounds, height) = (layout.bounds(), layout.line_height());
    if position.y < bounds.top() {
        return 0;
    }
    let (mut top, mut start) = (bounds.top(), 0);
    for line in layout.line_layouts() {
        let bottom = top + line.size(height).height;
        if position.y < bottom {
            let place = point((position.x - bounds.left()).max(px(0.)), position.y - top);
            let (Ok(index) | Err(index)) = line.closest_index_for_position(place, height);
            return (start + index).min(layout.len());
        }
        top = bottom;
        start += line.len() + 1;
    }
    layout.len()
}

/// The part of one text that lies between two spots.
pub fn range_in(from: Spot, to: Spot, at: At, len: usize) -> Option<Range<usize>> {
    if at < from.at || at > to.at {
        return None;
    }
    let start = if at == from.at {
        from.offset.min(len)
    } else {
        0
    };
    let end = if at == to.at { to.offset.min(len) } else { len };
    (start < end).then_some(start..end)
}

fn word_at(text: &str, offset: usize) -> Range<usize> {
    text.split_word_bound_indices()
        .map(|(start, word)| start..start + word.len())
        .find(|range| offset < range.end)
        .unwrap_or(text.len()..text.len())
}

/// A look for part of a text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub color: Option<Hsla>,
    pub back: Option<Hsla>,
    /// Behind the whole line, as in a diff.
    pub line: Option<Hsla>,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
    pub mono: bool,
}

pub struct Words {
    at: At,
    text: SharedString,
    looks: Vec<(Range<usize>, Look)>,
    links: Rc<Vec<(Range<usize>, SharedString)>>,
    selection: Shared,
    styled: Option<StyledText>,
}

impl Words {
    pub fn new(at: At, text: impl Into<SharedString>, selection: &Shared) -> Self {
        Self {
            at,
            text: text.into(),
            looks: Vec::new(),
            links: Rc::default(),
            selection: selection.clone(),
            styled: None,
        }
    }

    pub fn looks(mut self, looks: Vec<(Range<usize>, Look)>) -> Self {
        self.looks = looks;
        self
    }

    pub fn rich(at: At, rich: &Rich, selection: &Shared, cx: &App) -> Self {
        let theme = theme(cx);
        let mut links = Vec::new();
        let looks = rich
            .spans
            .iter()
            .map(|span| {
                if let Some(link) = &span.link {
                    links.push((span.range.clone(), SharedString::from(link.clone())));
                }
                let look = Look {
                    color: span
                        .link
                        .as_ref()
                        .map(|_| theme.accent_ink)
                        .or(span.marks.code.then_some(theme.silver)),
                    back: span.marks.code.then_some(theme.raised),
                    line: None,
                    bold: span.marks.bold,
                    italic: span.marks.italic,
                    strike: span.marks.strike,
                    underline: span.link.is_some(),
                    mono: span.marks.code,
                };
                (span.range.clone(), look)
            })
            .collect();
        let mut words = Self::new(at, rich.text.clone(), selection);
        words.looks = looks;
        words.links = Rc::new(links);
        words
    }

    /// A small rounded surface behind code inside a sentence.
    fn chips(&self, cx: &App) -> Vec<PaintQuad> {
        let Some(styled) = &self.styled else {
            return Vec::new();
        };
        let layout = styled.layout();
        let (bounds, line) = (layout.bounds(), layout.line_height());
        let mut chips = Vec::new();
        for (range, look) in &self.looks {
            if let Some(color) = look.line
                && let Some(from) = layout.position_for_index(range.start)
            {
                // Wider than any line. The frame around the code cuts it.
                chips.push(fill(
                    Bounds::new(
                        point(bounds.left() - px(20.), from.y),
                        size(px(20_000.), line),
                    ),
                    color,
                ));
            }
            let next = range.start
                + self.text[range.start..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            let (Some(color), Some(mut from), Some(after), Some(to)) = (
                look.back,
                layout.position_for_index(range.start),
                layout.position_for_index(next),
                layout.position_for_index(range.end),
            ) else {
                continue;
            };
            // At a line break the place before a word is the end of the line above.
            if after.y > from.y {
                from = point(bounds.left(), after.y);
            }
            let mut y = from.y;
            while y <= to.y {
                let left = if y == from.y { from.x } else { bounds.left() };
                let right = if y == to.y { to.x } else { bounds.right() };
                let inset = line * 0.1;
                chips.push(
                    fill(
                        Bounds::from_corners(
                            point(left - px(2.5), y + inset),
                            point(right + px(2.5), y + line - inset),
                        ),
                        color,
                    )
                    .corner_radii(theme(cx).round(5.)),
                );
                y += line;
            }
        }
        chips
    }

    fn runs(&self, window: &Window, cx: &App) -> Vec<TextRun> {
        let theme = theme(cx);
        let base = window.text_style();
        let chosen = self.selection.borrow().range(self.at, self.text.len());
        let mut cuts = vec![0, self.text.len()];
        for (range, _) in &self.looks {
            cuts.extend([range.start, range.end]);
        }
        if let Some(range) = &chosen {
            cuts.extend([range.start, range.end]);
        }
        cuts.retain(|cut| self.text.is_char_boundary(*cut));
        cuts.sort_unstable();
        cuts.dedup();
        cuts.windows(2)
            .map(|cut| {
                let mut run = base.to_run(cut[1] - cut[0]);
                if let Some((_, look)) =
                    self.looks.iter().find(|(range, _)| range.contains(&cut[0]))
                {
                    if let Some(color) = look.color {
                        run.color = color;
                    }
                    if look.bold {
                        run.font.weight = FontWeight::SEMIBOLD;
                    }
                    if look.italic {
                        run.font.style = FontStyle::Italic;
                    }
                    if look.mono {
                        run.font.family = theme.mono.clone();
                        run.font.weight = theme.mono_weight;
                    }
                    if look.underline {
                        run.underline = Some(UnderlineStyle {
                            thickness: px(1.),
                            color: Some(run.color.opacity(0.5)),
                            wavy: false,
                        });
                    }
                    if look.strike {
                        run.strikethrough = Some(StrikethroughStyle {
                            thickness: px(1.),
                            color: Some(run.color),
                        });
                    }
                }
                if chosen.as_ref().is_some_and(|range| range.contains(&cut[0])) {
                    run.background_color = Some(theme.selected());
                }
                run
            })
            .collect()
    }
}

impl Element for Words {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Vec<PaintQuad>);

    fn id(&self) -> Option<ElementId> {
        let [a, b, c, d] = self.at;
        Some(ElementId::Name(format!("w{a}.{b}.{c}.{d}").into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        (!self.text.trim().is_empty()).then_some(gpui::Role::Label)
    }

    fn write_a11y_info(&self, node: &mut accesskit::Node) {
        node.set_value(self.text.to_string());
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let runs = self.runs(window, cx);
        // An empty text still holds its line.
        let text = if self.text.is_empty() {
            SharedString::new_static(" ")
        } else {
            self.text.clone()
        };
        let mut styled = StyledText::new(text);
        if !self.text.is_empty() {
            styled = styled.with_runs(runs);
        }
        let layout = styled.request_layout(id, inspector, window, cx).0;
        self.styled = Some(styled);
        (layout, ())
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let styled = self.styled.as_mut().expect("laid out");
        styled.prepaint(id, inspector, bounds, &mut (), window, cx);
        self.selection.borrow_mut().shown.push(Shown {
            at: self.at,
            layout: styled.layout().clone(),
            links: self.links.clone(),
        });
        let chips = self.chips(cx);
        (window.insert_hitbox(bounds, HitboxBehavior::Normal), chips)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, chips): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let over_link = !self.links.is_empty()
            && hitbox.is_hovered(window)
            && self
                .selection
                .borrow()
                .link_at(window.mouse_position())
                .is_some();
        window.set_cursor_style(
            if over_link {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            },
            hitbox,
        );
        for chip in chips.drain(..) {
            window.paint_quad(chip);
        }
        let styled = self.styled.as_mut().expect("laid out");
        styled.paint(id, inspector, bounds, &mut (), &mut (), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot(at: At, offset: usize) -> Spot {
        Spot { at, offset }
    }

    #[test]
    fn a_selection_covers_what_lies_between_its_ends() {
        let (from, to) = (spot([0, 1, 0, 0], 3), spot([0, 1, 2, 1], 2));
        assert_eq!(range_in(from, to, [0, 1, 0, 0], 9), Some(3..9));
        assert_eq!(range_in(from, to, [0, 1, 1, 7], 5), Some(0..5));
        assert_eq!(range_in(from, to, [0, 1, 2, 1], 9), Some(0..2));
        assert_eq!(range_in(from, to, [0, 1, 2, 2], 9), None);
        assert_eq!(range_in(from, to, [0, 0, 9, 9], 9), None);
    }

    #[test]
    fn a_double_click_takes_the_word() {
        let text = "Tere, õhtust ja привет";
        for word in ["Tere", "õhtust", "привет"] {
            let start = text.find(word).unwrap();
            let end = start + word.len();
            assert_eq!(word_at(text, start), start..end);
            assert_eq!(word_at(text, end - 2), start..end);
        }
    }
}
