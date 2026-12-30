// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The conversation: messages, the work of each run, and answers.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    path::Path,
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use argentum_view::{
    code,
    compose::{Attached, Place},
    desk::quotes,
    domain::{
        MessageId, ToolCallId,
        attachments::AttachmentKind,
        undo::{ActionKind, ActionUndo},
    },
    markdown::{Align, Block, Rich, blocks},
    panel::only_lines,
    say,
    turn::{
        Act, Key, Look as Looking, Looked, Outcome, Phase, Step, Turn, With, looked_line, took,
    },
};
use gpui::{
    Anchor, AnimationExt, AnyElement, Bounds, ClipboardItem, Context, Div, EventEmitter,
    FocusHandle, Focusable, FollowMode, FontWeight, Hsla, IntoElement, KeyBinding, ListAlignment,
    ListOffset, ListState, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, Role, ScrollHandle, SharedString, Stateful, Task, Window, actions, anchored,
    deferred, div, list, point, prelude::*, px, relative,
};
use uuid::Uuid;

use crate::{
    files::{photo, tile},
    icons::{icon, icon_alone, icon_at},
    kit::{
        Named, OnPane, below, button, chip, counts, dot, floating, icon_button, live_dot,
        menu_line, quiet, quiet_for, tip,
    },
    theme::{Theme, arrive, theme},
    words::{At, Look, Shared, Spot, Words, range_in},
};

actions!(chat, [CopySelected, SelectEverything, ClearSelected]);

pub fn bind(cx: &mut gpui::App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-c", CopySelected, Some("Chat")),
        KeyBinding::new("ctrl-insert", CopySelected, Some("Chat")),
        KeyBinding::new("ctrl-a", SelectEverything, Some("Chat")),
        KeyBinding::new("escape", ClearSelected, Some("Chat")),
    ]);
}

pub enum ChatEvent {
    Said(SharedString),
    /// A button of one run was pressed.
    Act(usize, Act),
    /// The lines of a change are to be seen, or what a command wrote.
    Lines(String),
    Output(String),
    /// The first message is close, so what stood before it is wanted.
    Older,
    /// An answer is to be read aloud, or no longer.
    Read(usize),
    /// A file of a message is to be opened.
    File(Attached),
    /// What a picture of a message looks like is wanted.
    Look(Attached),
    /// The files a run changed are to be seen, or put back.
    Review(usize),
    Restore(usize),
    /// Something else that the agent did is to be taken back.
    Undo(ToolCallId),
    /// A sent message is to be written anew.
    Rewrite(usize),
    /// What was there before a message was sent anew is to return.
    BringBack,
    /// The model is to read a message again, or no longer.
    Include(usize),
    LeaveOut(usize),
    /// All before a message is to become one summary, or it with all after it.
    SumTo(usize),
    SumFrom(usize),
    /// The model is to read the messages of a summary again.
    TakeBack(Uuid),
    /// A new chat is to go on after this message.
    GoOn(usize),
    /// The chat this one goes on from is to be seen.
    Source,
    /// Something is to be done with the selected text.
    Picked(Pick, String),
    /// A web page is to be opened. Only http and https links get here.
    Follow(SharedString),
}

const fn action_icon(kind: ActionKind) -> &'static str {
    match kind {
        ActionKind::Staging | ActionKind::Commit | ActionKind::Branch | ActionKind::Worktree => {
            "git-branch"
        }
        ActionKind::Interface => "palette",
        ActionKind::Argentum => "settings",
    }
}

/// What a selected part of the chat can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The next message quotes it.
    Quote,
    /// It is asked about on the side.
    Aside,
    /// A new chat starts with it.
    New,
}

pub fn code_color(kind: code::Kind, look: &Theme) -> Hsla {
    match kind {
        code::Kind::Word => look.accent_ink,
        code::Kind::Text | code::Kind::Add => look.add,
        code::Kind::Number => look.warn,
        code::Kind::Note => look.text_3,
        code::Kind::Name => look.text,
        code::Kind::Type => look.silver,
        code::Kind::Remove => look.remove,
    }
}

/// Address of the prompt. Steps follow it.
const PROMPT: u32 = 0;

/// The number of a step in its run. There is room behind it for the steps of a helper,
/// so numbers stay in reading order.
pub const fn top(step: usize) -> usize {
    step * ROOM
}

/// The number of a step of the helper that has this number itself.
const fn within(helper: usize, step: usize) -> usize {
    helper + if step + 1 < ROOM { step + 1 } else { ROOM - 1 }
}

/// More than the steps of a helper, which can only make so many calls.
const ROOM: usize = 1024;

/// The step with this number.
fn numbered(turn: &Turn, number: usize) -> Option<&(Key, Step)> {
    let step = turn.steps().get(number / ROOM)?;
    match (&step.1, number % ROOM) {
        (_, 0) => Some(step),
        (Step::Helped(helper), inner) => helper.steps().get(inner - 1),
        _ => None,
    }
}

/// The height of a line, and the size of the text in a card.
const LINE: f32 = 1.62;
const CARD_TEXT: f32 = 13.5;
/// Address of the first run of a chat. Older ones come before it, so an address stays
/// the same when they arrive.
pub const FIRST: u32 = 1 << 30;

type Parsed = (usize, Rc<Vec<Block>>);

/// A small picture that was asked for, and what came. Nothing comes for a file that is gone.
type Asked = Option<Option<Arc<Vec<u8>>>>;

/// A place where the model got a summary instead of the messages before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: Uuid,
    /// The run it stands before. The number of runs means after the last one.
    pub row: usize,
    pub line: SharedString,
    /// The model can read the messages again.
    pub undoes: bool,
    /// What the summary says, under a few headings.
    pub parts: Vec<(&'static str, Vec<SharedString>)>,
}

/// What can be done with a message now, and what was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stand {
    pub rewrite: bool,
    pub goes_on: bool,
    /// The model does not read it, and whether it can again.
    pub left_out: bool,
    pub include: bool,
    /// All before it can become one summary, and it with all after it.
    pub sums: (bool, bool),
    /// What stood here before, if that can return.
    pub before: Option<SharedString>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stands {
    pub rows: Vec<Stand>,
    /// This message is in the message box now. Those after it go when it is sent.
    pub edited: Option<usize>,
    /// The last message that is from another chat, and the name of that chat.
    pub from: Option<(usize, SharedString)>,
}

/// The model that wrote a reply. The full name shows when the short one is pointed at.
#[derive(Clone, PartialEq)]
pub struct ModelName {
    pub short: SharedString,
    pub full: SharedString,
}

impl From<&str> for ModelName {
    fn from(name: &str) -> Self {
        let full = SharedString::from(name.to_owned());
        Self {
            short: full.clone(),
            full,
        }
    }
}

pub struct Chat {
    /// Answers can be read aloud.
    speaks: bool,
    /// The run whose answer is read aloud now.
    reading: Option<usize>,
    turns: Vec<Arc<Turn>>,
    /// Who answered, shown with the time.
    models: Vec<ModelName>,
    /// The address of the first one.
    first: usize,
    list: ListState,
    focus: FocusHandle,
    pub selection: Shared,
    /// Steps opened by hand, as message and step.
    open: HashSet<(usize, usize)>,
    /// Commands whose output was asked for.
    asked: HashSet<(usize, usize)>,
    /// Work opened or folded by hand. Otherwise it is open while the run works.
    folded: HashMap<usize, bool>,
    parsed: HashMap<(usize, usize), Parsed>,
    copied: Option<SharedString>,
    /// Where the pointer holds the scrollbar, from the top of its handle.
    grab: Option<Pixels>,
    /// Scrolls on while a selection is dragged past the edge.
    pull: Option<Task<()>>,
    drawn: HashSet<(usize, usize)>,
    /// Small copies of the pictures that are stored with messages. Nothing while one is
    /// asked for, and nothing in it where it is gone.
    small: HashMap<(MessageId, u32), Asked>,
    marks: Vec<Mark>,
    /// The message whose menu is open, and the one whose menu the last press closed.
    more: Option<usize>,
    more_closed: Option<usize>,
    /// The marks whose summary is seen.
    read: HashSet<Uuid>,
    /// Older messages are being summed up now.
    sums: bool,
    /// Files can be put back now.
    restores: bool,
    /// An answer tells how it was reached.
    steps: bool,
    stands: Stands,
    /// A picture shows what the pointer would.
    #[cfg(feature = "pictures")]
    pub shows_beside: bool,
    /// Other messages stand here than before, and they may not fill the window.
    fresh: bool,
    /// The chat is a short one in a card. All of it is drawn, and it takes no more room
    /// than it needs.
    card: Option<ScrollHandle>,
    /// It is no chat but a text to read, from its top.
    page: bool,
    /// Where the pointer ended a selection, and whether it moved down for it.
    picks: Option<(Point<Pixels>, bool)>,
    /// Questions on the side can be asked.
    asks: bool,
    /// How much of the list lies under the title above and the message box below.
    under: (Pixels, Pixels),
}

impl EventEmitter<ChatEvent> for Chat {}

impl Focusable for Chat {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Chat {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(600.));
        list.set_follow_mode(FollowMode::Tail);
        Self::with(list, cx)
    }

    fn with(list: ListState, cx: &mut Context<Self>) -> Self {
        // Text of another size takes other room.
        cx.observe_global::<Theme>(|this, cx| {
            this.list.remeasure();
            cx.notify();
        })
        .detach();
        let view = cx.weak_entity();
        list.set_scroll_handler(move |event, _, cx| {
            let top = event.visible_range.start < 4;
            view.update(cx, |this, cx| {
                if top {
                    cx.emit(ChatEvent::Older);
                }
                this.picks = None;
                cx.notify();
            })
            .ok();
        });
        Self {
            speaks: false,
            reading: None,
            turns: Vec::new(),
            models: Vec::new(),
            first: FIRST as usize,
            list,
            focus: cx.focus_handle(),
            selection: Shared::default(),
            open: HashSet::new(),
            asked: HashSet::new(),
            folded: HashMap::new(),
            parsed: HashMap::new(),
            copied: None,
            grab: None,
            pull: None,
            drawn: HashSet::new(),
            small: HashMap::new(),
            marks: Vec::new(),
            more: None,
            more_closed: None,
            read: HashSet::new(),
            sums: false,
            restores: false,
            steps: true,
            stands: Stands::default(),
            #[cfg(feature = "pictures")]
            shows_beside: false,
            fresh: false,
            card: None,
            page: false,
            picks: None,
            asks: false,
            under: (px(0.), px(0.)),
        }
    }

    pub fn set_under(&mut self, top: Pixels, bottom: Pixels, cx: &mut Context<Self>) {
        if self.under != (top, bottom) {
            self.under = (top, bottom);
            cx.notify();
        }
    }

    /// The part of the list that nothing lies over.
    fn clear(&self) -> Bounds<Pixels> {
        let (top, bottom) = self.under;
        let mut view = self.list.viewport_bounds();
        view.origin.y += top;
        view.size.height = (view.size.height - top - bottom).max(px(0.));
        view
    }

    /// A long text in the panel, such as a web page.
    pub fn of_page(cx: &mut Context<Self>) -> Self {
        Self {
            page: true,
            ..Self::with(ListState::new(0, ListAlignment::Top, px(600.)), cx)
        }
    }

    /// The short talk of a card.
    pub fn in_card(cx: &mut Context<Self>) -> Self {
        Self {
            card: Some(ScrollHandle::new()),
            asks: true,
            ..Self::new(cx)
        }
    }

    pub fn set_asks(&mut self, asks: bool, cx: &mut Context<Self>) {
        if self.asks != asks {
            self.asks = asks;
            cx.notify();
        }
    }

    /// Where older messages were summed up, and whether that goes on now.
    pub fn set_marks(&mut self, marks: Vec<Mark>, sums: bool, cx: &mut Context<Self>) {
        if self.marks == marks && self.sums == sums {
            return;
        }
        let last = self.turns.len().saturating_sub(1);
        let rows = self.marks.iter().chain(&marks).map(|mark| mark.row);
        let mut rows: Vec<_> = rows.chain([last]).map(|row| row.min(last)).collect();
        rows.dedup();
        self.marks = marks;
        self.sums = sums;
        for row in rows {
            if row < self.turns.len() {
                self.list.remeasure_items(row..row + 1);
            }
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn has_read_marks(&self) -> bool {
        !self.read.is_empty()
    }

    #[cfg(feature = "pictures")]
    pub fn read_marks(&mut self, cx: &mut Context<Self>) {
        self.read = self.marks.iter().map(|mark| mark.id).collect();
        self.list.remeasure();
        cx.notify();
    }

    /// Whether an answer tells how it was reached.
    pub fn set_steps(&mut self, steps: bool, cx: &mut Context<Self>) {
        if self.steps != steps {
            self.steps = steps;
            self.list.remeasure();
            cx.notify();
        }
    }

    pub fn set_restores(&mut self, restores: bool, cx: &mut Context<Self>) {
        if self.restores != restores {
            self.restores = restores;
            cx.notify();
        }
    }

    pub fn set_stands(&mut self, stands: Stands, cx: &mut Context<Self>) {
        if self.stands == stands {
            return;
        }
        let old = std::mem::replace(&mut self.stands, stands);
        // These take more or less room than before.
        let left_out = |stands: &Stands, row: usize| {
            let stand = stands.rows.get(row);
            stand.is_some_and(|stand| stand.left_out)
        };
        let from = |stands: &Stands| stands.from.as_ref().map(|(row, _)| *row);
        let (was, is) = (from(&old), from(&self.stands));
        for row in 0..self.turns.len() {
            let moved = left_out(&old, row) != left_out(&self.stands, row);
            if moved || (was != is && (was == Some(row) || is == Some(row))) {
                self.list.remeasure_items(row..row + 1);
            }
        }
        cx.notify();
    }

    /// Shows a message at the top.
    pub fn go_to(&mut self, row: usize, cx: &mut Context<Self>) {
        self.list.pause_following_tail();
        self.list.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    pub fn set_speaks(&mut self, speaks: bool, cx: &mut Context<Self>) {
        if self.speaks != speaks {
            self.speaks = speaks;
            cx.notify();
        }
    }

    pub fn set_reading(&mut self, row: Option<usize>, cx: &mut Context<Self>) {
        if self.reading != row {
            self.reading = row;
            cx.notify();
        }
    }

    /// Shows another chat, from its end.
    pub fn show(&mut self, turns: Vec<(Arc<Turn>, ModelName)>, cx: &mut Context<Self>) {
        self.first = FIRST as usize;
        (self.turns, self.models) = turns.into_iter().unzip();
        self.drawn.clear();
        self.settled(0..self.turns.len());
        self.open.clear();
        self.asked.clear();
        self.folded.clear();
        self.parsed.clear();
        self.selection.borrow_mut().clear();
        self.picks = None;
        self.list.reset(self.turns.len());
        if self.page {
            self.list.scroll_to(ListOffset::default());
            cx.notify();
        } else {
            self.go_to_end(cx);
            self.fresh = true;
        }
    }

    /// Another chat has other pictures.
    pub fn forget_pictures(&mut self) {
        self.small.clear();
    }

    /// Takes a small copy of a picture that was asked for.
    pub fn saw(&mut self, message: MessageId, ordinal: u32, small: Option<Arc<Vec<u8>>>) {
        self.small.insert((message, ordinal), Some(small));
    }

    pub fn len(&self) -> usize {
        self.turns.len()
    }

    /// The same runs again, some of them changed. The place in the chat stays.
    pub fn replace(&mut self, turns: Vec<(Arc<Turn>, ModelName)>, cx: &mut Context<Self>) {
        for (ix, (turn, model)) in turns.into_iter().enumerate() {
            if !Arc::ptr_eq(&self.turns[ix], &turn) || self.models[ix] != model {
                self.set(ix, turn, model, cx);
            }
        }
    }

    /// These steps were there before, so they do not arrive.
    fn settled(&mut self, rows: std::ops::Range<usize>) {
        for row in rows {
            let steps = self.turns[row].steps().len();
            let address = self.first + row;
            self.drawn
                .extend((0..steps).map(|step| (address, top(step))));
        }
    }

    /// Puts older runs in front. What is read stays where it is.
    pub fn older(&mut self, turns: Vec<(Arc<Turn>, ModelName)>, cx: &mut Context<Self>) {
        let count = turns.len();
        self.first -= count;
        let (turns, models): (Vec<_>, Vec<_>) = turns.into_iter().unzip();
        self.turns.splice(0..0, turns);
        self.models.splice(0..0, models);
        self.settled(0..count);
        self.list.splice(0..0, count);
        self.fresh = count > 0;
        cx.notify();
    }

    /// Changes one run in place, or adds it at the end without moving the reader.
    pub fn set(&mut self, ix: usize, turn: Arc<Turn>, model: ModelName, cx: &mut Context<Self>) {
        if ix < self.turns.len() {
            if self.turns[ix].is_live() && !turn.is_live() {
                self.settled(ix..ix + 1);
            }
            self.turns[ix] = turn;
            self.models[ix] = model;
            self.list.remeasure_items(ix..ix + 1);
        } else {
            self.turns.push(turn);
            self.models.push(model);
            self.list.splice(ix..ix, 1);
        }
        if let Some(card) = &self.card
            && card.max_offset().y + card.offset().y < px(4.)
        {
            card.scroll_to_bottom();
        }
        cx.notify();
    }

    pub fn go_to_end(&mut self, cx: &mut Context<Self>) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
        if let Some(card) = &self.card {
            card.scroll_to_bottom();
        }
        cx.notify();
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn turns(&self) -> &[Arc<Turn>] {
        &self.turns
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let mut last = None;
        self.texts(|at, text, _| {
            last = Some(Spot {
                at,
                offset: text.len(),
            })
        });
        if let Some(last) = last {
            self.selection.borrow_mut().select_all(last);
            cx.notify();
        }
    }

    /// Opens the work of one message, with its steps as they are.
    #[cfg(any(test, feature = "pictures"))]
    pub fn open_work(&mut self, row: usize, cx: &mut Context<Self>) {
        self.folded.insert(self.first + row, true);
        self.list.remeasure_items(row..row + 1);
        cx.notify();
    }

    /// Opens the work of one message with every step in it.
    #[cfg(any(test, feature = "pictures"))]
    pub fn open_all(&mut self, row: usize, cx: &mut Context<Self>) {
        let ix = self.first + row;
        self.folded.insert(ix, true);
        let mut all = Vec::new();
        for (step, (_, what)) in self.turns[row].steps().iter().enumerate() {
            all.push(top(step));
            if let Step::Helped(helper) = what {
                all.extend((0..helper.steps().len()).map(|inner| within(top(step), inner)));
            }
        }
        for step in all {
            if !self.open.contains(&(ix, step)) {
                self.toggle(ix, step, cx);
            }
        }
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn list(&self) -> &ListState {
        &self.list
    }

    fn blocks(&mut self, turn: usize, step: usize, text: &str) -> Rc<Vec<Block>> {
        // Text only grows, so its length says whether it changed.
        if let Some((len, blocks)) = self.parsed.get(&(turn, step))
            && *len == text.len()
        {
            return blocks.clone();
        }
        let blocks = Rc::new(blocks(text));
        self.parsed
            .insert((turn, step), (text.len(), blocks.clone()));
        blocks
    }

    fn work_open(&self, ix: usize) -> bool {
        let by_hand = self.folded.get(&ix).copied();
        self.steps && by_hand.unwrap_or_else(|| self.turns[ix - self.first].is_live())
    }

    /// Every text of the conversation with its address, in reading order. The screen
    /// uses the same addresses, so copying gives what is selected.
    fn texts(&self, mut each: impl FnMut(At, &str, usize)) {
        for (row, turn) in self.turns.iter().enumerate() {
            let ix = self.first + row;
            if turn.is_asked() {
                for (part, (_, text)) in quotes(&turn.prompt).iter().enumerate() {
                    each([ix as u32, PROMPT, part as u32, 0], text, 1);
                }
            }
            let answer = turn.answer();
            let open = self.work_open(ix);
            for (number, (_, step)) in turn.steps().iter().enumerate() {
                if open || answer == Some(number) {
                    self.texts_of((ix, top(number)), turn, step, &mut each);
                }
            }
        }
    }

    fn texts_of(
        &self,
        (ix, number): (usize, usize),
        turn: &Turn,
        step: &Step,
        each: &mut dyn FnMut(At, &str, usize),
    ) {
        let at = |block: u32, cell: u32| [ix as u32, number as u32 + 1, block, cell];
        let expanded = self.open.contains(&(ix, number));
        match step {
            Step::Said { text, .. } => {
                for (block, one) in blocks(turn.read(text)).iter().enumerate() {
                    for (cell, text) in one.texts().into_iter().enumerate() {
                        each(at(block as u32, cell as u32), text, one.columns());
                    }
                }
            }
            Step::Thought { text, .. } if expanded => each(at(0, 0), text, 1),
            Step::Ran {
                command, output, ..
            } => {
                each(at(0, 0), command, 1);
                if expanded {
                    each(at(1, 0), output.trim_end(), 1);
                }
            }
            Step::Edited { diff, .. } if expanded => each(at(1, 0), diff, 1),
            Step::Told(text) => each(at(0, 0), text, 1),
            Step::Helped(helper) if expanded => {
                for (inner, (_, step)) in helper.steps().iter().enumerate() {
                    self.texts_of((ix, within(number, inner)), helper, step, each);
                }
            }
            _ => {}
        }
    }

    /// Every text on screen.
    #[cfg(test)]
    pub fn everything(&self) -> String {
        let mut all = String::new();
        self.texts(|_, text, _| {
            all.push_str(text);
            all.push('\n');
        });
        all
    }

    pub fn selected_text(&self) -> Option<String> {
        let (from, to) = self.selection.borrow().ends()?;
        let mut out = String::new();
        let mut last: Option<At> = None;
        self.texts(|at, text, columns| {
            let inside = range_in(from, to, at, text.len());
            // An empty cell inside the selection still keeps its column.
            if inside.is_none() && !(columns > 1 && at > from.at && at < to.at) {
                return;
            }
            if let Some(last) = last {
                out.push_str(if last[..3] == at[..3] {
                    if (at[3] as usize).is_multiple_of(columns) {
                        "\n"
                    } else {
                        "\t"
                    }
                } else {
                    "\n\n"
                });
            }
            out.push_str(inside.map_or("", |range| &text[range]));
            last = Some(at);
        });
        (!out.is_empty()).then_some(out)
    }

    fn copy(&mut self, id: impl Into<SharedString>, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.copied = Some(id.into());
        cx.emit(ChatEvent::Said(tr!("Copied").into()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1400))
                .await;
            this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn copy_button(&self, id: String, text: String, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = SharedString::from(id);
        let done = self.copied.as_ref() == Some(&id);
        let name = if done { "check" } else { "copy" };
        icon_button(id.clone(), name, tr!("Copy"), cx).on_click(cx.listener(
            move |this, _, _, cx| {
                this.copy(id.clone(), text.clone(), cx);
            },
        ))
    }

    fn toggle(&mut self, turn: usize, step: usize, cx: &mut Context<Self>) {
        if !self.open.remove(&(turn, step)) {
            self.open.insert((turn, step));
            self.want(turn, step, cx);
        }
        self.list.pause_following_tail();
        self.remeasure(turn);
        cx.notify();
    }

    fn remeasure(&self, turn: usize) {
        let row = turn - self.first;
        self.list.remeasure_items(row..row + 1);
    }

    /// Asks for what an opened step shows, when it is not here yet.
    fn want(&mut self, turn: usize, step: usize, cx: &mut Context<Self>) {
        match numbered(&self.turns[turn - self.first], step) {
            Some((_, Step::Edited { diff, record, .. }))
                if diff.is_empty() && !record.is_empty() =>
            {
                cx.emit(ChatEvent::Lines(record.clone()));
            }
            Some((
                key,
                Step::Ran {
                    output, outcome, ..
                },
            )) if output.is_empty()
                && !matches!(outcome, Outcome::Running | Outcome::Skipped)
                && self.asked.insert((turn, step)) =>
            {
                cx.emit(ChatEvent::Output(key.0.clone()));
            }
            _ => {}
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.selection
            .borrow_mut()
            .press(event.position, event.click_count, event.modifiers.shift);
        self.picks = None;
        cx.notify();
    }

    fn drag(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            return;
        }
        if let Some(grab) = self.grab {
            self.scroll_handle_to(event.position.y - grab);
            cx.notify();
            return;
        }
        if self.selection.borrow_mut().drag(event.position) {
            cx.notify();
        }
        if self.card.is_some() {
            return;
        }
        let view = self.clear();
        let past = (event.position.y - view.bottom()).max(px(0.))
            - (view.top() - event.position.y).max(px(0.));
        self.pull = (self.selection.borrow().dragging && past != px(0.)).then(|| {
            let position = event.position;
            cx.spawn(async move |this, cx| {
                let next = |this: &mut Self, cx: &mut Context<Self>| {
                    this.list.scroll_by(past * 0.25);
                    this.selection.borrow_mut().drag(position);
                    cx.notify();
                };
                while this.update(cx, next).is_ok() {
                    cx.background_executor()
                        .timer(Duration::from_millis(16))
                        .await;
                }
            })
        });
    }

    fn release(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        self.pull = None;
        if self.grab.take().is_some() {
            self.list.scrollbar_drag_ended();
            cx.notify();
            return;
        }
        let link = self.selection.borrow_mut().release(event.position);
        if let Some(link) = link {
            cx.emit(ChatEvent::Follow(link));
        } else if self
            .selected_text()
            .is_some_and(|text| !text.trim().is_empty())
        {
            let down = self.selection.borrow().goes_down();
            self.picks = Some((event.position, down));
            cx.notify();
        }
    }

    /// Selects a part of the first answer once it is drawn.
    #[cfg(feature = "pictures")]
    pub fn pick_for_picture(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let wait = Duration::from_millis(40);
            cx.background_executor().timer(wait).await;
            this.update_in(cx, |this, window, cx| {
                let step = top(this.turns[0].answer().expect("an answer")) as u32 + 1;
                let at = [this.first as u32, step, 0, 0];
                let place = |offset| this.selection.borrow().place(at, offset);
                let (from, to) = (place(6), place(96));
                this.selection.borrow_mut().press(from, 1, false);
                this.selection.borrow_mut().drag(to);
                let up = MouseUpEvent {
                    button: MouseButton::Left,
                    position: to,
                    ..MouseUpEvent::default()
                };
                this.release(&up, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn pick(&mut self, pick: Pick, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.emit(ChatEvent::Picked(pick, text));
        }
        self.selection.borrow_mut().clear();
        self.picks = None;
        cx.notify();
    }

    /// What can be done with the selected text, where the pointer is. It stands on the
    /// side the selection does not go to, so it covers none of it.
    fn picks(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (at, down) = self.picks?;
        let starts = |id: &'static str, name, label: &'static str, pick, cx: &mut Context<Self>| {
            chip(id, Some(name), label, None, false, cx)
                .flex_none()
                .on_click(cx.listener(move |this, _, _, cx| this.pick(pick, cx)))
        };
        let quote = starts("pick quote", "text-quote", tr!("Quote"), Pick::Quote, cx);
        let aside = self.asks.then(|| {
            let icon = "message-circle-question";
            starts("pick aside", icon, tr!("Ask on the side"), Pick::Aside, cx)
        });
        let new = icon_button("pick new", "square-pen", tr!("Quote in a new chat"), cx)
            .on_click(cx.listener(|this, _, _, cx| this.pick(Pick::New, cx)));
        let copy = icon_button("pick copy", "copy", tr!("Copy selected text"), cx).on_click(
            cx.listener(|this, _, _, cx| {
                if let Some(text) = this.selected_text() {
                    this.copy("selection", text, cx);
                }
                this.picks = None;
                cx.notify();
            }),
        );
        let body = div()
            .id("picks")
            .role(Role::Toolbar)
            .named(tr!("Selected text"))
            .p(px(4.))
            .flex()
            .items_center()
            .gap(px(2.))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.picks = None;
                cx.notify();
            }))
            .child(quote)
            .children(aside)
            .child(new)
            .child(copy);
        let (anchor, away) = if down {
            (Anchor::TopCenter, 16.)
        } else {
            (Anchor::BottomCenter, -14.)
        };
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(anchor)
                    .offset(point(px(0.), px(away)))
                    .snap_to_window_with_margin(px(8.))
                    .child(floating("picks come", body, cx)),
            )
            .with_priority(3),
        )
    }

    /// The top and height of the scrollbar's handle, when there is more than fits.
    fn handle(&self) -> Option<(Pixels, Pixels)> {
        let view = self.clear().size.height;
        let more = self.list.max_offset_for_scrollbar().y;
        if more <= px(1.) || view <= px(0.) {
            return None;
        }
        let height = (view * (view / (view + more))).max(px(36.));
        let part = (-self.list.scroll_px_offset_for_scrollbar().y / more).clamp(0., 1.);
        Some(((view - height) * part, height))
    }

    fn scroll_handle_to(&self, top: Pixels) {
        let Some((_, height)) = self.handle() else {
            return;
        };
        let view = self.clear();
        let room = view.size.height - height;
        let part = ((top - view.top()) / room).clamp(0., 1.);
        let more = self.list.max_offset_for_scrollbar().y;
        self.list
            .set_offset_from_scrollbar(point(px(0.), -more * part));
    }

    fn scrollbar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (top, height) = self.handle()?;
        let color = theme(cx).text_3;
        let held = self.grab.is_some();
        Some(
            div()
                .absolute()
                .top(self.under.0 + top)
                .right(px(2.))
                .w(px(12.))
                .h(height)
                .id("scrollbar")
                .group("handle")
                .py(px(2.))
                .flex()
                .justify_center()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        let view = this.clear();
                        this.grab = Some(event.position.y - view.top() - top);
                        this.list.scrollbar_drag_started();
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .h_full()
                        .w(px(5.))
                        .rounded_full()
                        .bg(color.opacity(if held { 0.8 } else { 0.35 }))
                        .group_hover("handle", move |style| style.bg(color.opacity(0.7))),
                ),
        )
    }

    /// Back to the newest message, shown only when it is out of sight.
    fn latest(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.list.is_following_tail() || self.list.is_scrolled_to_end() != Some(false) {
            return None;
        }
        let look = theme(cx);
        Some(
            div()
                .absolute()
                .bottom(self.under.1 + px(10.))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .stands_on(look.drop_of(), px(17.))
                        .border_1()
                        .border_color(look.rim())
                        .shadow(look.floating())
                        .occlude()
                        .child(
                            icon_button(
                                "latest",
                                "arrow-down",
                                tr!("Go to the latest message"),
                                cx,
                            )
                            .size(px(32.))
                            .rounded_full()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.list.set_follow_mode(FollowMode::Tail);
                                this.list.scroll_to_end();
                                cx.notify();
                            })),
                        ),
                ),
        )
    }

    fn turn(&mut self, row: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let turn = self.turns[row].clone();
        let ix = self.first + row;
        if self.page {
            return self.part_of_page(row, &turn, cx);
        }
        let in_card = self.card.is_some();
        let (space, side) = if in_card { (14., 14.) } else { (26., 24.) };
        let space = theme(cx).space(space);
        let width = theme(cx).chat_width;
        let answer = turn.answer();
        let gap = theme(cx).space(if in_card { 9. } else { 14. });
        let left_out = self.stands.rows.get(row).filter(|stand| stand.left_out);
        let include = left_out.map(|stand| stand.include);
        let goes = self.stands.edited.is_some_and(|edited| row > edited);
        let whole = || div().w_full().flex().flex_col().gap(gap);
        let marks = self.marks_at(row, cx);
        let mut column = whole().child(self.prompt(ix, &turn, cx));
        let has_work = turn
            .steps()
            .iter()
            .enumerate()
            .any(|(number, _)| Some(number) != answer);
        // Without its steps an answer only says that it is on its way, or how it went wrong.
        let smooth = turn.phase == Phase::Ended(Outcome::Done);
        if (has_work && (self.steps || !smooth)) || turn.is_live() {
            column = column.child(self.work(ix, &turn, answer, cx));
        }
        let text = answer.and_then(|number| match &turn.steps()[number].1 {
            Step::Said { text, .. } => Some((number, turn.read(text))),
            _ => None,
        });
        let text = text.filter(|(_, text)| !text.is_empty());
        if let Some((number, text)) = text {
            column = column.child(self.prose(ix, top(number), text, cx));
        }
        if !turn.is_live() {
            let last = row + 1 == self.turns.len();
            column = column
                .children(self.changed(row, &turn, cx))
                .children(self.problem(row, &turn, cx))
                .when(!turn.is_asking(), |column| {
                    column.child(self.footer(row, &turn, text.map(|(_, text)| text), last, cx))
                });
        }
        let mut column = whole()
            .max_w(width)
            .children(marks)
            .children(include.map(|include| self.not_read(row, include, cx)))
            .child(column.when(goes || include.is_some(), |column| column.opacity(0.45)))
            .children(self.source(row, cx));
        if row + 1 == self.turns.len() {
            column = column.children(self.marks_at(row + 1, cx));
            if self.sums {
                let look = theme(cx).clone();
                let works = div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(live_dot("sums up here", cx))
                    .child(tr!("Summarizing earlier messages"));
                column = column.child(between(works, &look));
            }
        }
        div()
            .w_full()
            .flex()
            .justify_center()
            .px(px(side))
            .pb(space)
            .child(column)
            .into_any_element()
    }

    fn part_of_page(&mut self, row: usize, turn: &Turn, cx: &mut Context<Self>) -> AnyElement {
        let ix = self.first + row;
        let text = turn
            .steps()
            .iter()
            .enumerate()
            .find_map(|(number, (_, step))| match step {
                Step::Said { text, .. } => Some((number, turn.read(text))),
                _ => None,
            });
        let last = row + 1 == self.turns.len();
        let look = theme(cx);
        let (gap, end) = (look.space(13.), look.space(if last { 28. } else { 0. }));
        div()
            .w_full()
            .px(px(16.))
            .pt(gap)
            .pb(end)
            .children(text.map(|(number, text)| self.prose(ix, top(number), text, cx)))
            .into_any_element()
    }

    /// Says that the model does not read a message.
    fn not_read(&self, row: usize, include: bool, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .min_h(look.space(28.))
            .text_size(look.size(12.5))
            .text_color(look.text_2)
            .child(icon_at("eye-off", px(14.), look.text_2))
            .child(tr!("The model does not read this"))
            .when(include, |line| {
                line.child(
                    quiet(("include", self.first + row), tr!("Include"), cx)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Include(row)))),
                )
            })
    }

    /// The line after the last message that is from another chat.
    fn source(&self, row: usize, cx: &mut Context<Self>) -> Option<Div> {
        let (_, name) = self.stands.from.as_ref().filter(|(at, _)| *at == row)?;
        let look = theme(cx).clone();
        let words = quiet("source chat", tr!("Continued from {name}", name), cx)
            .min_w_0()
            .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::Source)));
        Some(between(words, &look))
    }

    /// Buttons beside a sent message. They show where the pointer or the keyboard is,
    /// except the one that returns to what stood there before.
    fn beside_own(&self, ix: usize, turn: &Turn, cx: &mut Context<Self>) -> Option<Div> {
        let row = ix - self.first;
        if self.stands.edited == Some(row) || turn.own.is_some() || self.card.is_some() {
            return None;
        }
        let look = theme(cx).clone();
        let stand = self.stands.rows.get(row).cloned().unwrap_or_default();
        let (group, focus) = (own_group(ix), look.accent_ink);
        #[cfg(feature = "pictures")]
        let shows = self.shows_beside;
        #[cfg(not(feature = "pictures"))]
        let shows = false;
        let hides = |button: Stateful<Div>| {
            if shows {
                return button;
            }
            button
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
                .focus_visible(move |style| style.opacity(1.).border_1().border_color(focus))
        };
        let copies = turn.is_asked().then(|| {
            let id = format!("copyown{ix}");
            hides(self.copy_button(id, turn.prompt.clone(), cx))
        });
        let before = stand.before.clone().map(|words| {
            icon_button(("before", ix), "undo", words, cx)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ChatEvent::BringBack)))
        });
        let more = self.more(ix, &stand, hides, cx);
        let rewrites = stand.rewrite.then(|| {
            hides(icon_button(
                ("rewrite", ix),
                "pencil",
                tr!("Edit and send again"),
                cx,
            ))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Rewrite(row))))
        });
        Some(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(2.))
                // The middle of a message of one line.
                .pb(look.space(6.))
                .children(before)
                .children(copies)
                .children(rewrites)
                .children(more),
        )
    }

    /// What else can be done with a sent message: what the model reads of it.
    fn more(
        &self,
        ix: usize,
        stand: &Stand,
        hides: impl Fn(Stateful<Div>) -> Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let row = ix - self.first;
        let leaves = stand.include && !stand.left_out;
        let (to, from) = stand.sums;
        if !(leaves || to || from) {
            return None;
        }
        let open = self.more == Some(ix);
        let button = icon_button(("more", ix), "ellipsis", tr!("More for this message"), cx);
        let button = if open { button } else { hides(button) };
        let line = |id, icon, label, event: fn(usize) -> ChatEvent, cx: &mut Context<Self>| {
            menu_line(id, icon, label, cx).on_click(cx.listener(move |this, _, _, cx| {
                this.more = None;
                cx.emit(event(row));
                cx.notify();
            }))
        };
        let menu = open.then(|| {
            let (title, up) = ("fold-vertical", tr!("Summarize up to here"));
            div()
                .id("message menu")
                .role(Role::Menu)
                .p(px(5.))
                .w(px(250.))
                .text_size(theme(cx).size(13.5))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.more_closed = this.more.take();
                    cx.notify();
                }))
                .when(to, |menu| {
                    menu.child(line("sum to", title, up, ChatEvent::SumTo, cx))
                })
                .when(from, |menu| {
                    let label = tr!("Summarize from here on");
                    menu.child(line("sum from", title, label, ChatEvent::SumFrom, cx))
                })
                .when(leaves, |menu| {
                    let label = tr!("Hide from the model");
                    menu.child(line("leave out", "eye-off", label, ChatEvent::LeaveOut, cx))
                })
        });
        Some(
            div()
                .relative()
                .child(
                    button
                        .aria_expanded(open)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // The press that closed the menu does not open it again.
                            let closed = this.more_closed.take() == Some(ix);
                            this.more = (!open && !closed).then_some(ix);
                            cx.notify();
                        })),
                )
                .children(menu.map(|menu| below(floating("message-menu", menu, cx)))),
        )
    }

    #[cfg(feature = "pictures")]
    pub fn open_more(&mut self, row: usize, cx: &mut Context<Self>) {
        self.shows_beside = true;
        self.more = Some(self.first + row);
        cx.notify();
    }

    /// Closes the menu of a message. Says whether one was open.
    pub fn close_more(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.more.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    fn prompt(&mut self, ix: usize, turn: &Turn, cx: &mut Context<Self>) -> Div {
        let gap = theme(cx).space(8.);
        let with = self.attached(ix, turn, cx);
        div()
            .group(own_group(ix))
            .w_full()
            .flex()
            .flex_col()
            .gap(gap)
            .children(with)
            .children(turn.own.map(|own| {
                let look = theme(cx);
                div()
                    .id(("own", ix))
                    .role(Role::Status)
                    .named(own.label())
                    .w_full()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap(px(7.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(icon_at("target", px(14.), look.text_3))
                    .child(own.label())
            }))
            .when(turn.is_asked(), |column| {
                column.child(self.asked_text(ix, turn, cx))
            })
    }

    /// The files and the skill that went with a message.
    fn attached(&mut self, ix: usize, turn: &Turn, cx: &mut Context<Self>) -> Option<Div> {
        if turn.files.is_empty() && turn.skill.is_none() {
            return None;
        }
        let look = theme(cx).clone();
        let alone = !turn.is_asked();
        let mut row = div()
            .w_full()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap(px(8.))
            .children(alone.then(|| self.beside_own(ix, turn, cx)).flatten());
        for (number, file) in turn.files.iter().enumerate() {
            let id = SharedString::from(format!("file {ix}/{number}"));
            let opens = file.clone();
            let picture = file.meta.kind == AttachmentKind::Image;
            let small = match &file.place {
                Place::Here(loaded) => loaded.seen.small.clone(),
                Place::Stored(message, ordinal) if picture => {
                    match self.small.entry((*message, *ordinal)) {
                        Entry::Occupied(known) => known.get().clone().flatten(),
                        Entry::Vacant(place) => {
                            place.insert(None);
                            cx.emit(ChatEvent::Look(file.clone()));
                            None
                        }
                    }
                }
                Place::Stored(..) => None,
            };
            let tile = if picture {
                photo(id, file, small.as_ref(), cx)
            } else {
                let hover = look.line_strong;
                tile(id, &file.meta.name, Some(file), None, cx)
                    .role(Role::Button)
                    .cursor_pointer()
                    .hover(move |style| style.border_color(hover))
            };
            row =
                row.child(tile.tab_index(0).on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::File(opens.clone()))),
                ));
        }
        let skill = turn.skill.clone().map(|name| {
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .text_size(look.size(12.5))
                .text_color(look.text_3)
                .child(icon_at("book-open", px(14.), look.text_3))
                .child(name)
        });
        Some(row.children(skill))
    }

    fn asked_text(&self, ix: usize, turn: &Turn, cx: &mut Context<Self>) -> Div {
        let beside = self.beside_own(ix, turn, cx);
        let edited = self.stands.edited == Some(ix - self.first);
        let theme = theme(cx);
        let parts = quotes(&turn.prompt).into_iter().enumerate();
        let parts = parts.map(|(part, (quote, text))| {
            let words = Words::new([ix as u32, PROMPT, part as u32, 0], text, &self.selection);
            if !quote {
                return div().child(words);
            }
            div()
                .pl(px(12.))
                // A later quote belongs to what is said under it.
                .when(part > 0, |quote| quote.mt(theme.space(7.)))
                .border_l_2()
                .border_color(theme.line_strong)
                .text_color(theme.text_2)
                // The card has room for the start of a long one.
                .when(self.card.is_some(), |quote| {
                    let line = (theme.size(CARD_TEXT) * LINE).round();
                    quote.max_h(line * 3.).overflow_hidden()
                })
                .child(words)
        });
        let row = div().w_full().flex().justify_end().items_end().gap(px(6.));
        row.children(beside).child(
            div()
                .min_w_0()
                .max_w(relative(0.82))
                .px(px(15.))
                .py(theme.space(10.))
                .rounded(theme.round(16.))
                .rounded_br(theme.round(5.))
                .map(|bubble| {
                    let bubble = if theme.bubbles && self.card.is_some() {
                        bubble.bg(theme.pressed)
                    } else if theme.bubbles {
                        bubble.bg(theme.metal(theme.raised)).shadow(theme.resting())
                    } else {
                        bubble
                    };
                    match (edited, theme.bubbles) {
                        (true, _) => bubble.border_1().border_color(theme.silver),
                        (false, true) => bubble.border_1().border_color(gpui::transparent_black()),
                        (false, false) => bubble.border_1().border_color(theme.line_strong),
                    }
                })
                .flex()
                .flex_col()
                .gap(theme.space(7.))
                .children(parts),
        )
    }

    fn work(
        &mut self,
        ix: usize,
        turn: &Turn,
        answer: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let open = self.work_open(ix);
        let (added, removed) = turn.changed();
        let look = theme(cx).clone();
        let title = turn.title();
        let mark = match turn.phase {
            Phase::Working => live_dot(("live", ix), cx).into_any_element(),
            Phase::Waiting => dot(look.warn).into_any_element(),
            Phase::Ended(Outcome::Failed) => icon("triangle-alert", look.danger).into_any_element(),
            _ => icon("workflow", look.text_3).into_any_element(),
        };
        let head = div()
            .id(("work", ix))
            .named(title.clone())
            .flex()
            .items_center()
            .gap(px(9.))
            .h(look.space(30.))
            .ml(px(-6.))
            .px(px(6.))
            .rounded(look.round(8.))
            .child(mark)
            .child(
                div()
                    .text_size(look.size(13.5))
                    .text_color(look.text_2)
                    .child(title),
            )
            .child(counts(added, removed, cx));
        let head = match self.steps {
            false => head.role(Role::Status),
            true => head
                .role(Role::DisclosureTriangle)
                .aria_expanded(open)
                .tab_index(0)
                .cursor_pointer()
                .hover(|style| style.bg(look.hover))
                .child(icon_at(
                    if open {
                        "chevron-down"
                    } else {
                        "chevron-right"
                    },
                    px(14.),
                    look.text_3,
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let open = this.work_open(ix);
                    this.folded.insert(ix, !open);
                    this.list.pause_following_tail();
                    this.remeasure(ix);
                    cx.notify();
                })),
        };
        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .child(div().flex().child(head));
        if open {
            let last = turn.steps().len().saturating_sub(1);
            for (number, (key, step)) in turn.steps().iter().enumerate() {
                let is_report = matches!(step, Step::Said { text, .. } if turn.is_report(text));
                if Some(number) == answer || is_report {
                    continue;
                }
                let at_end = number == last && !turn.is_live();
                let number = top(number);
                let row = self.step(ix, number, step, at_end, cx);
                // A step arrives once. Drawing it again must not play it again.
                let new = turn.is_live() && !self.drawn.contains(&(ix, number));
                body = body.child(if new {
                    let id = SharedString::from(format!("new{ix}/{}", key.0));
                    row.with_animation(id, arrive(), |row, time| {
                        row.opacity(time).pt(px(8. * (1. - time)))
                    })
                    .into_any_element()
                } else {
                    row.into_any_element()
                });
            }
        }
        body
    }

    /// One step: its icon on a line that runs through the whole work, then what it did.
    fn step(
        &mut self,
        ix: usize,
        number: usize,
        step: &Step,
        last: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        let name = match step {
            Step::Thought { .. } | Step::Said { .. } => "dot",
            Step::Told(_) => "message-circle",
            Step::Looked(all)
                if all
                    .iter()
                    .any(|one| matches!(one.look, Looking::Web | Looking::WebSearch)) =>
            {
                "globe"
            }
            Step::Looked(all) if all.iter().any(|one| one.look != Looking::Search) => "file",
            Step::Looked(_) => "search",
            Step::Ran { .. } => "terminal",
            Step::Edited { .. } => "file-diff",
            Step::Helped(_) => "users",
            Step::Used { with, .. } => match with {
                With::Code => "code",
                With::Apps => "mouse-pointer",
                With::Other => "boxes",
            },
        };
        let failed = step.has_failed();
        // One line runs from the mark of the run through every step.
        let line = || div().w(px(1.)).bg(look.line_strong);
        let rail = div()
            .flex_none()
            .w(px(16.))
            .flex()
            .flex_col()
            .items_center()
            .child(line().h((look.space(28.) - px(20.)) / 2. + px(1.)))
            .child(
                div()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon_alone(
                        name,
                        px(15.),
                        if failed { look.danger } else { look.text_3 },
                    )),
            )
            .when(!last, |rail| rail.child(line().flex_1()));
        let body = match step {
            Step::Said { text, .. } => div()
                .py(look.space(3.))
                .child(self.prose(ix, number, text, cx)),
            Step::Thought { text, seconds } => self.thought(ix, number, text, *seconds, cx),
            Step::Looked(all) => self.looked(ix, number, all, cx),
            Step::Ran {
                command,
                output,
                outcome,
                seconds,
            } => self.ran(ix, number, command, output, (*outcome, *seconds), cx),
            Step::Edited {
                path,
                added,
                removed,
                diff,
                outcome,
                ..
            } => self.edited(ix, number, path, (*added, *removed), (diff, *outcome), cx),
            Step::Helped(helper) => self.helped(ix, number, helper, cx),
            Step::Told(text) => div()
                .py(look.space(3.))
                .text_color(look.text)
                .child(Words::new(
                    [ix as u32, number as u32 + 1, 0, 0],
                    text.clone(),
                    &self.selection,
                )),
            Step::Used {
                name,
                detail,
                outcome,
                with,
            } => {
                let code = *with == With::Code;
                let failed = *outcome == Outcome::Failed;
                let detail = (!detail.is_empty()).then(|| {
                    div()
                        .min_w_0()
                        .text_size(look.size(13.5))
                        .text_color(look.text_3)
                        .child(match code {
                            true => say::of_step(detail),
                            false => detail.clone(),
                        })
                });
                let (beside, below) = if failed {
                    (None, detail)
                } else {
                    (detail, None)
                };
                div()
                    .child(
                        div()
                            .h(look.space(28.))
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(look.size(13.5))
                            .text_color(look.text_2)
                            .child(div().min_w_0().truncate().child(match code {
                                true => say::of_step(name),
                                false => name.clone(),
                            }))
                            .children(beside.map(|detail| detail.truncate()))
                            .children(ending(*outcome, &look)),
                    )
                    // Why it failed can take a sentence, and is there to be read.
                    .children(below)
            }
        };
        div()
            .w_full()
            .flex()
            .gap(px(11.))
            .child(rail)
            .child(body.flex_1().min_w_0().pb(look.space(4.)))
    }

    /// The first line of a step that opens.
    fn opener(
        &self,
        ix: usize,
        number: usize,
        label: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let hover = look.hover;
        div()
            .id(SharedString::from(format!("step{ix}.{number}")))
            .role(Role::DisclosureTriangle)
            .named(label)
            .aria_expanded(self.open.contains(&(ix, number)))
            .tab_index(0)
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(look.space(28.))
            .ml(px(-6.))
            .px(px(6.))
            .rounded(look.round(7.))
            .text_size(look.size(13.5))
            .text_color(look.text_2)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(ix, number, cx)))
    }

    fn arrow(&self, ix: usize, number: usize, look: &Theme) -> impl IntoElement + use<> {
        let open = self.open.contains(&(ix, number));
        icon_at(
            if open {
                "chevron-down"
            } else {
                "chevron-right"
            },
            px(13.),
            look.text_3,
        )
    }

    /// A helper of the agent. Closed it says what it is about, and opened it holds its
    /// own steps and what it answered.
    fn helped(&mut self, ix: usize, number: usize, helper: &Turn, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let open = self.open.contains(&(ix, number));
        let (outcome, seconds) = match helper.phase {
            Phase::Ended(outcome) => (outcome, helper.seconds),
            _ => (Outcome::Running, 0),
        };
        let time = (seconds > 0 && outcome == Outcome::Done)
            .then(|| end_word(took(seconds), look.text_3, &look));
        let steps = helper.steps();
        let now = (outcome == Outcome::Running && !open)
            .then(|| steps.last().map(|(_, step)| step.at_work()))
            .flatten()
            .filter(|now| !now.is_empty());
        let title = helper.prompt.clone();
        let mut body = div()
            .child(
                div().flex().child(
                    self.opener(ix, number, tr!("Helper: {title}", title), cx)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(look.text)
                                .child(title),
                        )
                        .children(ending(outcome, &look))
                        .children(time)
                        .child(self.arrow(ix, number, &look)),
                ),
            )
            .children(now.map(|now| {
                div()
                    .pb(look.space(4.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .truncate()
                    .child(now)
            }));
        if open {
            let last = steps.len().saturating_sub(1);
            for (inner, (_, step)) in steps.iter().enumerate() {
                let at_end = inner == last && outcome != Outcome::Running;
                body = body.child(self.step(ix, within(number, inner), step, at_end, cx));
            }
        }
        body
    }

    fn thought(
        &self,
        ix: usize,
        number: usize,
        text: &str,
        seconds: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        let label = Step::thought_line(seconds);
        // While it thinks, the thought itself shows. Then it folds into one line.
        let open = seconds.is_none() || self.open.contains(&(ix, number));
        div()
            .child(
                div().flex().child(
                    self.opener(ix, number, label.clone(), cx)
                        .text_color(look.text_3)
                        .child(label)
                        .child(self.arrow(ix, number, &look)),
                ),
            )
            .when(open, |body| {
                body.child(
                    div()
                        .pb(look.space(6.))
                        .text_size(look.size(13.))
                        .line_height(relative(1.55))
                        .text_color(look.text_2)
                        .child(Words::new(
                            [ix as u32, number as u32 + 1, 0, 0],
                            text.to_owned(),
                            &self.selection,
                        )),
                )
            })
    }

    fn looked(&self, ix: usize, number: usize, all: &[Looked], cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let label = looked_line(all);
        let open = self.open.contains(&(ix, number));
        div()
            .child(
                div().flex().child(
                    self.opener(ix, number, label.clone(), cx)
                        .child(label)
                        .child(self.arrow(ix, number, &look)),
                ),
            )
            .when(open, |body| {
                body.children(all.iter().map(|one| {
                    div()
                        .h(look.space(24.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .font_family(look.mono.clone())
                        .font_weight(look.mono_weight)
                        .text_size(look.size(12.5))
                        .text_color(if one.outcome == Outcome::Failed {
                            look.danger
                        } else {
                            look.text_3
                        })
                        .child(icon_at(
                            match one.look {
                                Looking::Read => "file",
                                Looking::List => "folder",
                                Looking::Search => "search",
                                Looking::Web | Looking::WebSearch => "globe",
                            },
                            px(13.),
                            look.text_3,
                        ))
                        .child(div().truncate().child(one.what.clone()))
                }))
            })
    }

    fn ran(
        &self,
        ix: usize,
        number: usize,
        command: &str,
        output: &str,
        (outcome, seconds): (Outcome, Option<u32>),
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        let at = |block| [ix as u32, number as u32 + 1, block, 0];
        let running = outcome == Outcome::Running;
        let open = self.open.contains(&(ix, number));
        let output = output.trim_end();
        // A command that works shows its last lines, so it is clear what it does.
        let tail = {
            let skip = output.lines().count().saturating_sub(3);
            output.lines().skip(skip).collect::<Vec<_>>().join("\n")
        };
        let time = seconds
            .filter(|seconds| *seconds > 0 && outcome == Outcome::Done)
            .map(|seconds| end_word(took(seconds), look.text_3, &look));
        let shell = |body: Div| {
            body.mt(look.space(2.))
                .mb(look.space(6.))
                .px(px(13.))
                .py(look.space(9.))
                .rounded(look.round(9.))
                .bg(look.code_bg)
                .border_1()
                .border_color(look.line)
                .font_family(look.mono.clone())
                .font_weight(look.mono_weight)
                .text_size(look.size(12.5))
                .line_height(relative(1.6))
                .text_color(look.text_2)
        };
        div()
            .child(
                div().flex().child(
                    self.opener(ix, number, tr!("Ran {command}", command), cx)
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(look.mono.clone())
                                .font_weight(look.mono_weight)
                                .text_size(look.size(12.5))
                                .text_color(look.text)
                                .child(command.to_owned()),
                        )
                        .children(ending(outcome, &look))
                        .children(time)
                        .child(self.arrow(ix, number, &look)),
                ),
            )
            .when(running && !open && !tail.is_empty(), |body| {
                body.child(shell(div()).text_color(look.text_3).child(tail))
            })
            .when(open, |body| {
                body.child(
                    shell(div())
                        .child(
                            div()
                                .flex()
                                .gap(px(8.))
                                .text_color(look.text)
                                .child(div().text_color(look.accent_ink).child(">"))
                                .child(Words::new(at(0), command.to_owned(), &self.selection)),
                        )
                        .when(!output.is_empty(), |body| {
                            body.child(Words::new(at(1), output.to_owned(), &self.selection))
                        })
                        .when(
                            output.is_empty() && self.asked.contains(&(ix, number)),
                            |body| {
                                body.child(
                                    div().text_color(look.text_3).child(tr!("No output kept")),
                                )
                            },
                        ),
                )
            })
    }

    fn edited(
        &self,
        ix: usize,
        number: usize,
        path: &str,
        (added, removed): (u32, u32),
        (diff, outcome): (&str, Outcome),
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        let open = self.open.contains(&(ix, number));
        div()
            .child(
                div().flex().child(
                    self.opener(ix, number, tr!("Changed {path}", path), cx)
                        .child(file_name(path, &look))
                        .child(counts(added, removed, cx))
                        .children(ending(outcome, &look))
                        .child(self.arrow(ix, number, &look)),
                ),
            )
            .when(open && !diff.is_empty(), |body| {
                body.child(div().mt(look.space(2.)).mb(look.space(6.)).child(self.code(
                    [ix as u32, number as u32 + 1, 1, 0],
                    code::CHANGES,
                    &only_lines(diff),
                    cx,
                )))
            })
    }

    fn prose(&mut self, ix: usize, number: usize, text: &str, cx: &mut Context<Self>) -> Div {
        let blocks = self.blocks(ix, number, text);
        let look = theme(cx).clone();
        let mut body = div().w_full().min_w_0().flex().flex_col();
        for (place, block) in blocks.iter().enumerate() {
            let at = [ix as u32, number as u32 + 1, place as u32, 0];
            let list = matches!(block, Block::Item { .. });
            let after_list = place > 0 && matches!(blocks[place - 1], Block::Item { .. });
            let gap = match block {
                _ if place == 0 => 0.,
                Block::Item { .. } if after_list => 5.,
                Block::Heading(..) => 20.,
                _ if list => 9.,
                _ => 13.,
            };
            body = body.child(
                div()
                    .w_full()
                    .min_w_0()
                    .pt(look.space(gap))
                    .child(self.block(at, block, cx)),
            );
        }
        body
    }

    fn block(&self, at: At, block: &Block, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let words = |rich: &Rich, cx: &gpui::App| Words::rich(at, rich, &self.selection, cx);
        match block {
            Block::Text(text) => words(text, cx).into_any_element(),
            Block::Heading(level, text) => div()
                .id(SharedString::from(format!("h{at:?}")))
                .role(Role::Heading)
                .aria_level(usize::from(*level))
                .text_size(look.size(match level {
                    1 => 20.,
                    2 => 17.,
                    _ => 15.,
                }))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(relative(1.35))
                .child(words(text, cx))
                .into_any_element(),
            Block::Item {
                depth,
                marker,
                task,
                text,
            } => {
                let mark = match task {
                    Some(true) => icon_at("check", px(15.), look.ok).into_any_element(),
                    Some(false) => div()
                        .size(px(13.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(look.line_strong)
                        .into_any_element(),
                    None if marker.is_empty() => div()
                        .size(px(5.))
                        .rounded_full()
                        .bg(look.text_3)
                        .into_any_element(),
                    None => div()
                        .text_color(look.text_3)
                        .child(marker.clone())
                        .into_any_element(),
                };
                div()
                    .w_full()
                    .flex()
                    .pl(px(f32::from(*depth) * 22.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(24.))
                            .h(look.size(14.) * 1.62)
                            .flex()
                            .items_center()
                            .child(mark),
                    )
                    .child(div().flex_1().min_w_0().child(words(text, cx)))
                    .into_any_element()
            }
            Block::Quote(text) => div()
                .pl(px(14.))
                .border_l_2()
                .border_color(look.line_strong)
                .text_color(look.text_2)
                .child(words(text, cx))
                .into_any_element(),
            Block::Code { lang, text } => self.code(at, lang, text, cx).into_any_element(),
            Block::Table { align, head, rows } => {
                self.table(at, align, head, rows, cx).into_any_element()
            }
            Block::Rule => div().h(px(1.)).w_full().bg(look.line).into_any_element(),
        }
    }

    /// Code in its frame: the language, a copy button, and colours.
    fn code(&self, at: At, lang: &str, text: &str, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let diff = code::is_change(lang);
        let looks = code::parts(lang, text)
            .into_iter()
            .map(|(range, kind)| {
                let part = Look {
                    color: Some(code_color(kind, &look)),
                    italic: kind == code::Kind::Note && !diff,
                    line: match kind {
                        code::Kind::Add => Some(look.add_bg),
                        code::Kind::Remove => Some(look.remove_bg),
                        _ => None,
                    },
                    ..Look::default()
                };
                (range, part)
            })
            .collect();
        let id = format!("code{at:?}");
        let base = if diff { look.text_3 } else { look.text_2 };
        self.frame(
            id.clone(),
            icon_at(
                if diff { "file-diff" } else { "terminal" },
                px(14.),
                look.text_3,
            ),
            if diff {
                tr!("Changes").into()
            } else {
                code::label(lang)
            },
            text.to_owned(),
            cx,
        )
        .child(
            div()
                .id(SharedString::from(format!("scroll{id}")))
                .overflow_x_scroll()
                .px(px(14.))
                .py(look.space(11.))
                .font_family(look.mono.clone())
                .font_weight(look.mono_weight)
                .text_size(look.size(12.5))
                .line_height(relative(1.65))
                .text_color(base)
                .child(
                    div()
                        .whitespace_nowrap()
                        .child(Words::new(at, text.to_owned(), &self.selection).looks(looks)),
                ),
        )
    }

    fn frame(
        &self,
        id: String,
        mark: impl IntoElement,
        label: String,
        copy: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        div()
            .w_full()
            .min_w_0()
            .rounded(look.round(11.))
            .bg(look.code_bg)
            .border_1()
            .border_color(look.line)
            .shadow(look.resting())
            .overflow_hidden()
            .child(
                div()
                    .h(look.space(34.))
                    .pl(px(13.))
                    .pr(px(4.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .bg(look.hover)
                    .rounded_t(look.round(11.) - px(1.))
                    .border_b_1()
                    .border_color(look.line)
                    .text_size(look.size(12.))
                    .text_color(look.text_2)
                    .child(mark)
                    .child(div().flex_1().child(label))
                    .child(
                        self.copy_button(format!("copy{id}"), copy, cx)
                            .size(px(26.)),
                    ),
            )
    }

    fn table(
        &self,
        at: At,
        align: &[Align],
        head: &[Rich],
        rows: &[Vec<Rich>],
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        // A column is as wide as its longest cell asks, within reason.
        let weights: Vec<f32> = (0..head.len())
            .map(|column| {
                std::iter::once(&head[column])
                    .chain(rows.iter().filter_map(|row| row.get(column)))
                    .map(|cell| cell.text.chars().count())
                    .max()
                    .unwrap_or(1)
                    .clamp(6, 48) as f32
            })
            .collect();
        let row = |number: usize, cells: &[Rich], cx: &gpui::App| {
            div()
                .w_full()
                // Room for the copy button, which covers no word.
                .pr(px(20.))
                .flex()
                .children(cells.iter().enumerate().map(|(column, cell)| {
                    let place = [at[0], at[1], at[2], (number * head.len() + column) as u32];
                    div()
                        .flex_grow(weights[column])
                        .flex_basis(px(weights[column] * 7.))
                        .min_w_0()
                        .px(px(14.))
                        .py(look.space(8.))
                        .flex()
                        .map(|cell| match align.get(column) {
                            Some(Align::End) => cell.justify_end(),
                            Some(Align::Center) => cell.justify_center(),
                            _ => cell,
                        })
                        .child(Words::rich(place, cell, &self.selection, cx))
                }))
        };
        let copy = std::iter::once(head)
            .chain(rows.iter().map(Vec::as_slice))
            .map(|row| {
                row.iter()
                    .map(|cell| cell.text.as_str())
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n");
        let id = SharedString::from(format!("copytable{at:?}"));
        let body = div()
            .group("table")
            .relative()
            .w_full()
            .rounded(look.round(11.))
            .bg(look.code_bg)
            .border_1()
            .border_color(look.line)
            .shadow(look.resting())
            .overflow_hidden()
            .text_size(look.size(13.5))
            .child(
                row(0, head, cx)
                    .bg(look.hover)
                    .rounded_t(look.round(11.) - px(1.))
                    .border_b_1()
                    .border_color(look.line)
                    .text_size(look.size(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.text_2),
            )
            .children(rows.iter().enumerate().map(|(number, cells)| {
                row(number + 1, cells, cx)
                    .when(number > 0, |row| row.border_t_1().border_color(look.line))
            }));
        body.child(
            div()
                .absolute()
                .top(px(3.))
                .right(px(3.))
                .rounded(look.round(8.))
                .bg(look.raised)
                .invisible()
                .group_hover("table", |style| style.visible())
                .child(self.copy_button(id.to_string(), copy, cx).size(px(26.))),
        )
    }

    /// The lines that say that older messages were summed up before this run.
    fn marks_at(&self, row: usize, cx: &mut Context<Self>) -> Vec<Div> {
        let look = theme(cx).clone();
        let here = self.marks.iter().filter(|mark| mark.row == row);
        here.map(|mark| {
            let id = mark.id;
            let open = self.read.contains(&id);
            let opens = !mark.parts.is_empty();
            let (hover, focus) = (look.hover, look.accent_ink);
            let words = div()
                .id(SharedString::from(format!("mark {id}")))
                .role(if opens { Role::Button } else { Role::Status })
                .named(mark.line.clone())
                .h(look.space(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(look.round(8.))
                .child(mark.line.clone())
                .when(opens, |words| {
                    words
                        .tab_index(0)
                        .aria_expanded(open)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .focus_visible(move |style| style.border_1().border_color(focus))
                        .child(icon_at(
                            if open {
                                "chevron-down"
                            } else {
                                "chevron-right"
                            },
                            px(13.),
                            look.text_3,
                        ))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.read.remove(&id) {
                                this.read.insert(id);
                            }
                            let last = this.turns.len().saturating_sub(1);
                            this.list.pause_following_tail();
                            this.list.remeasure_items(row.min(last)..row.min(last) + 1);
                            cx.notify();
                        }))
                });
            let undo = mark.undoes.then(|| {
                quiet(
                    SharedString::from(format!("mark undo {id}")),
                    tr!("Undo"),
                    cx,
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::TakeBack(id))))
            });
            let words = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(words)
                .children(undo);
            div()
                .w_full()
                .child(between(words, &look))
                .when(open, |slot| slot.child(summary(mark, &look)))
        })
        .collect()
    }

    /// What a run changed, after its answer: the files, and what else can be undone.
    fn changed(&self, row: usize, turn: &Turn, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let files = turn.files_changed();
        if files.is_empty() && turn.undos.is_empty() {
            return None;
        }
        let any = !files.is_empty();
        let (added, removed) = files.iter().fold((0u32, 0u32), |(added, removed), file| {
            (added.saturating_add(file.1), removed.saturating_add(file.2))
        });
        let known = turn.left.is_some();
        let can = self.restores;
        let title = count!(files.len(), "{n} file changed", "{n} files changed");
        Some(
            div()
                .w_full()
                .rounded(look.round(12.))
                .bg(look.metal(look.surface))
                .border_1()
                .border_color(look.line)
                .shadow(look.resting())
                .overflow_hidden()
                .children(any.then(|| {
                    div()
                        .h(look.space(44.))
                        .pl(px(14.))
                        .pr(px(7.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(icon("file-diff", look.text_2))
                        .child(div().font_weight(FontWeight::MEDIUM).child(title))
                        .child(counts(added, removed, cx))
                        .child(div().flex_1())
                        .when(known, |head| {
                            head.child(
                                quiet(("restore run", row), tr!("Restore"), cx)
                                    .when(!can, |button| button.opacity(0.45).cursor_default())
                                    .when(can, |button| {
                                        button.on_click(cx.listener(move |_, _, _, cx| {
                                            cx.emit(ChatEvent::Restore(row));
                                        }))
                                    }),
                            )
                            .child(
                                button(("review run", row), tr!("Review"), cx).on_click(
                                    cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Review(row))),
                                ),
                            )
                        })
                }))
                .children(files.into_iter().map(|(path, added, removed)| {
                    div()
                        .h(look.space(34.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .border_t_1()
                        .border_color(look.line)
                        .text_size(look.size(13.))
                        .child(div().flex_1().min_w_0().child(file_name(path, &look)))
                        .child(counts(added, removed, cx))
                }))
                .children(turn.undos.iter().enumerate().map(|(ix, undo)| {
                    self.action(undo, cx).when(any || ix > 0, |row| {
                        row.border_t_1().border_color(look.line)
                    })
                })),
        )
    }

    /// One action beyond files, with the button that takes it back.
    fn action(&self, undo: &ActionUndo, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let (can, call) = (self.restores, undo.call_id);
        let ink = if undo.undone {
            look.text_3
        } else {
            look.text_2
        };
        let button = || {
            quiet_for(
                SharedString::from(format!("undo {call}")),
                tr!("Undo"),
                tr!("Undo: {what}", what = say::of_step(&undo.what)),
                cx,
            )
            .when(!can, |button| button.opacity(0.45).cursor_default())
            .when(can, |button| {
                button.on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Undo(call))))
            })
        };
        div()
            .min_h(look.space(44.))
            .pl(px(14.))
            .pr(px(7.))
            .py(look.space(7.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon(action_icon(undo.kind), ink))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.45))
                    .when(undo.undone, |words| words.text_color(look.text_3))
                    .child(say::of_step(&undo.what)),
            )
            .child(if undo.undone {
                div()
                    .flex_none()
                    .px(px(9.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(tr!("Undone"))
                    .into_any_element()
            } else {
                button().into_any_element()
            })
    }

    /// Why there is no answer, and the button that helps.
    fn problem(&self, row: usize, turn: &Turn, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let problem = turn.problem.as_ref()?;
        let act = problem.act;
        Some(
            div()
                .w_full()
                .min_h(look.space(44.))
                .pl(px(14.))
                .pr(px(7.))
                .py(look.space(7.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(look.round(12.))
                .bg(look.metal(look.surface))
                .border_1()
                .border_color(look.line)
                .shadow(look.resting())
                .child(icon("triangle-alert", look.danger))
                .child(
                    div()
                        .id(("problem", row))
                        .role(Role::Status)
                        .aria_value(problem.text.clone())
                        .flex_1()
                        .min_w_0()
                        .line_height(relative(1.45))
                        .child(problem.text.clone()),
                )
                .children(act.map(|act| {
                    button(("act", row), act.label(), cx)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Act(row, act))))
                })),
        )
    }

    fn footer(
        &self,
        row: usize,
        turn: &Turn,
        text: Option<&str>,
        last: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let look = theme(cx).clone();
        // The button beside the problem already does it.
        let again = last
            && turn
                .problem
                .as_ref()
                .is_none_or(|problem| problem.act != Some(Act::TryAgain));
        let (row_ix, ix) = (row, self.first + row);
        let in_card = self.card.is_some();
        let goes_on = self.stands.rows.get(row).is_some_and(|stand| stand.goes_on);
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .ml(px(-7.))
            .children(
                text.map(|text| self.copy_button(format!("copyturn{ix}"), text.to_owned(), cx)),
            )
            .when(self.speaks && text.is_some(), |row| {
                let (icon, label) = if self.reading == Some(row_ix) {
                    ("square", tr!("Stop reading"))
                } else {
                    ("volume", tr!("Read aloud"))
                };
                row.child(
                    icon_button(("speak", ix), icon, label, cx)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Read(row_ix)))),
                )
            })
            .when(again, |line| {
                line.child(
                    icon_button(("again", ix), "refresh", tr!("Try again"), cx).on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::Act(row, Act::TryAgain))),
                    ),
                )
            })
            .when(goes_on, |line| {
                line.child(
                    icon_button(
                        ("goes on", ix),
                        "git-fork",
                        tr!("Continue in a new chat"),
                        cx,
                    )
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ChatEvent::GoOn(row)))),
                )
            })
            .when(!in_card, |line| {
                let ModelName { short, full } = self.models[row].clone();
                let words = turn.foot(&short);
                if words.is_empty() {
                    return line;
                }
                line.child(
                    div()
                        .id(("model", ix))
                        .pl(px(8.))
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .when(full != short, |line| line.tooltip(tip(full)))
                        .child(words),
                )
            })
    }
}

/// What stands around a sent message, for the buttons beside it.
fn own_group(ix: usize) -> SharedString {
    format!("own {ix}").into()
}

/// Words in the middle of a line that goes across the chat.
fn between(words: impl IntoElement, look: &Theme) -> Div {
    let line = || div().flex_1().h(px(1.)).bg(look.line);
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(look.size(12.5))
        .text_color(look.text_2)
        .child(line())
        .child(words)
        .child(line())
}

/// What a summary says.
fn summary(mark: &Mark, look: &Theme) -> Div {
    div()
        .w_full()
        .mt(look.space(6.))
        .px(px(18.))
        .pt(look.space(4.))
        .pb(look.space(16.))
        .rounded(look.round(12.))
        .bg(look.metal(look.surface))
        .border_1()
        .border_color(look.line)
        .shadow(look.resting())
        .text_size(look.size(13.5))
        .line_height(relative(1.5))
        .children(mark.parts.iter().map(|(heading, lines)| {
            div()
                .pt(look.space(12.))
                .child(
                    div()
                        .pb(look.space(3.))
                        .text_size(look.size(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(look.text_2)
                        .child(*heading),
                )
                .children(lines.iter().map(|line| {
                    div()
                        .flex()
                        .gap(px(10.))
                        .when(lines.len() > 1, |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .mt(look.size(13.5) * 0.75 - px(2.5))
                                    .size(px(4.))
                                    .rounded_full()
                                    .bg(look.text_3),
                            )
                        })
                        .child(div().flex_1().min_w_0().child(line.clone()))
                }))
        }))
}

fn end_word(word: String, color: gpui::Hsla, look: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(look.size(12.))
        .text_color(color)
        .child(word)
}

/// How a step ended, when it did not simply work.
fn ending(outcome: Outcome, look: &Theme) -> Option<Div> {
    let word = outcome.word()?;
    let color = if outcome == Outcome::Failed {
        look.danger
    } else {
        look.text_3
    };
    Some(end_word(word.to_owned(), color, look))
}

/// The name of a file first, then where it is.
pub fn file_name(path: &str, look: &Theme) -> Div {
    let file = Path::new(path);
    let name = file
        .file_name()
        .map_or(path.to_owned(), |name| name.to_string_lossy().into_owned());
    let folder = file
        .parent()
        .map(|folder| folder.to_string_lossy().into_owned())
        .unwrap_or_default();
    div()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(8.))
        .child(
            div()
                .flex_none()
                .text_size(look.size(13.5))
                .text_color(look.text)
                .child(name),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(look.size(12.))
                .text_color(look.text_3)
                .child(folder),
        )
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.selection.borrow_mut().start_frame();
        let card = self.card.clone();
        let look = theme(cx);
        let small = card.is_some() || self.page;
        let size = look.size(if small { CARD_TEXT } else { 14. });
        let (text, color) = (look.ui.clone(), look.text);
        let space = if self.page { px(0.) } else { look.space(26.) };
        let (above, below) = self.under;
        let edges = if self.page {
            look.page_fades()
        } else {
            // The lower one begins behind the message box, so its edge still bends the
            // text under it.
            let below = (below - px(28.)).max(px(22.));
            // Not over the round corners of the page. Between cards it goes from one to
            // the other, so it has no sides.
            let side = px(if look.apart() { 0. } else { 13. });
            let edge = || div().absolute().left(side).right(side);
            vec![
                edge().top_0().h(above + px(22.)).bg(look.melt(true)),
                edge().bottom_0().h(below).bg(look.melt(false)),
            ]
        };
        if std::mem::take(&mut self.fresh) {
            // Without anything to scroll there is no way to ask for what stood before.
            cx.defer_in(window, |this, _, cx| {
                if this.list.max_offset_for_scrollbar().y <= px(0.) {
                    cx.emit(ChatEvent::Older);
                }
            });
        }
        let name = match card {
            Some(_) => tr!("Answers on the side"),
            None if self.page => tr!("Web page"),
            None => tr!("Conversation"),
        };
        let picks = self.picks(cx);
        div()
            .id("chat")
            .role(if self.page { Role::Document } else { Role::Log })
            .named(name)
            .key_context("Chat")
            .track_focus(&self.focus)
            .font_family(text)
            .text_size(size)
            .line_height(relative(LINE))
            .text_color(color)
            .on_action(
                cx.listener(|this, _: &CopySelected, _, cx| match this.selected_text() {
                    Some(text) => {
                        this.picks = None;
                        this.copy("selection", text, cx);
                    }
                    None => cx.propagate(),
                }),
            )
            .on_action(cx.listener(|this, _: &SelectEverything, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &ClearSelected, _, cx| {
                if this.selection.borrow_mut().clear() {
                    this.picks = None;
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    let drags = this.selection.borrow().dragging;
                    if drags || this.grab.is_some() || this.pull.is_some() {
                        this.release(event, window, cx);
                    }
                }),
            )
            .children(picks)
            .map(|chat| match card {
                Some(card) => {
                    let rows = 0..self.turns.len();
                    let turns: Vec<_> = rows.map(|row| self.turn(row, window, cx)).collect();
                    chat.w_full()
                        .min_h_0()
                        .pt(px(12.))
                        .overflow_y_scroll()
                        .track_scroll(&card)
                        .on_scroll(cx.listener(|this, _, _, cx| {
                            if this.picks.take().is_some() {
                                cx.notify();
                            }
                        }))
                        .children(turns)
                }
                None => chat
                    .size_full()
                    .relative()
                    .child(
                        list(self.list.clone(), cx.processor(Self::turn))
                            .size_full()
                            // Not at the first run, which moves down when older ones
                            // arrive.
                            .pt(self.under.0 + space)
                            .pb(self.under.1),
                    )
                    // Messages fade at the edges instead of being cut.
                    .children(edges)
                    .children(self.scrollbar(cx))
                    .children((!self.page).then(|| self.latest(cx)).flatten()),
            })
    }
}
