// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace: what can be added to Argentum, what of it is here, and one page
//! for each item. It opens beside the chats.

mod data;
mod pages;
mod sheet;

use std::{collections::HashMap, time::Duration};

use argentum_view::{
    market::{By, ENGINE, Item, Kind, Need, Review, Shelf, Text, Variant},
    settings::Place,
};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyBinding, Pixels, Point, Render, ScrollHandle, SharedString, Subscription, Task, Window,
    actions, div, point, prelude::*, px,
};

use crate::field::{Field, FieldEvent};

pub use data::shelf;

actions!(market, [Find]);

pub fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-f", Find, Some("Market"))]);
}

/// A place in the Marketplace, to be opened from elsewhere.
#[derive(Clone, Debug)]
pub enum At {
    Home,
    Kind(Kind),
    Item(Text),
    Search(String),
}

pub enum MarketEvent {
    Close,
    Said(SharedString),
    /// It can be taken back.
    Removed(SharedString),
    /// Puts on an added theme, by name.
    Wear(SharedString),
    Settings(Place),
    /// A new chat with a model of this computer.
    Chat(SharedString),
    /// The address of the owner's search server.
    SearchAddress(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Discover,
    Installed,
}

/// Something that is asked or typed over the page.
enum Sheet {
    TurnOn(Review),
    Update(Review),
    /// Another key or address for a variant.
    Key(Text, Text, Need),
    /// An own MCP server, or an own skill.
    Add {
        skill: bool,
    },
}

/// What was looked for on Hugging Face. Nothing yet while it is looked for.
struct Hub {
    text: String,
    found: Option<Vec<Text>>,
    _wait: Task<()>,
}

pub struct Market {
    focus: FocusHandle,
    shelf: Entity<Shelf>,
    find: Entity<Field>,
    tab: Tab,
    kind: Option<Kind>,
    item: Option<Text>,
    /// The variant that is looked at on the open page.
    looked: Option<Text>,
    sheet: Option<Sheet>,
    sheet_focus: FocusHandle,
    fields: Vec<Entity<Field>>,
    field_watch: Vec<Subscription>,
    cancel: FocusHandle,
    /// The model to chat with once what runs it is on.
    then_chat: Option<SharedString>,
    /// Focus from before the sheet opened.
    from: Option<FocusHandle>,
    refused: Option<SharedString>,
    /// The switch that was just pressed, so that only this one moves.
    moved: Option<Text>,
    /// Modules that were turned off here and keep their row until the list is left.
    kept: Vec<Text>,
    loads: HashMap<Text, Task<()>>,
    hub: Option<Hub>,
    /// The name of the theme that is on.
    worn: SharedString,
    scroll: ScrollHandle,
    offset: Option<Point<Pixels>>,
    _watch: [Subscription; 2],
}

impl EventEmitter<MarketEvent> for Market {}

impl Focusable for Market {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The page of the settings that belongs to an item.
fn settings_of(item: &str) -> Option<Place> {
    match item {
        "module.web-search" | "module.web-fetch" => Some(Place::Agent),
        "module.read-aloud" => Some(Place::Voice),
        "module.learn-corrections" => Some(Place::Corrections),
        ENGINE => Some(Place::LocalModels),
        _ => None,
    }
}

impl Market {
    pub fn new(shelf: Entity<Shelf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| Field::new("Search the Marketplace", "Search", 1, cx));
        let watch = [
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                FieldEvent::Changed => {
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    let text = this.find.read(cx).text().trim();
                    if this.hub.as_ref().is_some_and(|hub| hub.text != text) {
                        this.hub = None;
                    }
                    cx.notify();
                }
                FieldEvent::Submitted => window.focus_next(cx),
            }),
            cx.observe(&shelf, |_, _, cx| cx.notify()),
        ];
        Self {
            focus: cx.focus_handle(),
            shelf,
            find,
            tab: Tab::Discover,
            kind: None,
            item: None,
            looked: None,
            sheet: None,
            sheet_focus: cx.focus_handle(),
            fields: Vec::new(),
            field_watch: Vec::new(),
            cancel: cx.focus_handle().tab_stop(true),
            then_chat: None,
            from: None,
            refused: None,
            moved: None,
            kept: Vec::new(),
            loads: HashMap::new(),
            hub: None,
            worn: "".into(),
            scroll: ScrollHandle::new(),
            offset: None,
            _watch: watch,
        }
    }

    /// Says which theme is on. The settings know.
    pub fn set_worn(&mut self, name: String, cx: &mut Context<Self>) {
        if self.worn != name {
            self.worn = name.into();
            cx.notify();
        }
    }

    pub fn open(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.close_sheet(window, cx);
        self.clear(window, cx);
        self.kept.clear();
        self.tab = Tab::Discover;
        self.kind = None;
        self.item = None;
        self.offset = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.focus, cx);
        match at {
            At::Home => {}
            At::Kind(kind) => self.kind = Some(kind),
            At::Item(id) => self.show_item(id, window, cx),
            At::Search(text) => self
                .find
                .update(cx, |field, cx| field.fill(&text, window, cx)),
        }
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hub = None;
        self.find.update(cx, |field, cx| {
            if !field.text().is_empty() {
                field.take(window, cx);
            }
        });
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.kept.clear();
        self.moved = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn show_kind(&mut self, kind: Option<Kind>, cx: &mut Context<Self>) {
        self.kind = kind;
        self.moved = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn show_item(&mut self, id: Text, window: &mut Window, cx: &mut Context<Self>) {
        if self.item.is_none() {
            self.offset = Some(self.scroll.offset());
        }
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.item = Some(id);
        self.looked = None;
        self.moved = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn leave_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.item = None;
        self.moved = None;
        if let Some(offset) = self.offset.take() {
            self.scroll.set_offset(offset);
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Goes back one step, and out of the Marketplace after the last one.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sheet.is_some() {
            self.close_sheet(window, cx);
        } else if self.item.is_some() {
            self.leave_item(window, cx);
        } else if !self.find.read(cx).text().is_empty() {
            self.clear(window, cx);
        } else if self.kind.is_some() {
            self.show_kind(None, cx);
        } else {
            cx.emit(MarketEvent::Close);
        }
        cx.notify();
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        cx.emit(MarketEvent::Said(text.into()));
    }

    /// Changes the shelf and tells everyone who reads it.
    fn change<R>(&self, cx: &mut Context<Self>, act: impl FnOnce(&mut Shelf) -> R) -> R {
        self.shelf.update(cx, |shelf, cx| {
            cx.notify();
            act(shelf)
        })
    }

    // What the buttons do

    fn get(&mut self, item: &Item, variant: &Variant, cx: &mut Context<Self>) {
        // A model needs what runs it.
        let engine = item.parent.clone().filter(|parent| {
            let shelf = self.shelf.read(cx);
            parent == ENGINE && shelf.have(parent).is_none() && shelf.loading(parent).is_none()
        });
        let engine = engine.and_then(|id| self.shelf.read(cx).find(&id).cloned());
        for (item, variant) in [(item.clone(), variant.clone())]
            .into_iter()
            .chain(engine.map(|engine| {
                let best = engine.best().clone();
                (engine, best)
            }))
        {
            let got = self.change(cx, |shelf| shelf.get(&item.id, &variant.id, By::Owner));
            if got.is_ok() && variant.bytes.is_some() {
                self.load(item.id, cx);
            }
        }
    }

    /// Follows a download. Until the window is connected to the runtime, a clock plays
    /// its part and nothing is fetched.
    fn load(&mut self, id: Text, cx: &mut Context<Self>) {
        let which = id.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(70))
                    .await;
                let more = this.update(cx, |this, cx| this.loaded(&which, 45, cx));
                if !more.unwrap_or(false) {
                    return;
                }
            }
        });
        self.loads.insert(id, task);
    }

    /// Another part of a download is here. Returns whether more is to come.
    fn loaded(&mut self, id: &Text, parts: u64, cx: &mut Context<Self>) -> bool {
        let Some(loading) = self.shelf.read(cx).loading(id) else {
            return false;
        };
        let (total, newer) = (loading.total, loading.release.is_some());
        let done = self.change(cx, |shelf| shelf.arrived(id, total / parts + 1));
        if done {
            let name = self.called(id, cx);
            let is = if newer { "updated" } else { "is ready" };
            self.say(format!("{name} {is}"), cx);
        }
        !done
    }

    fn called(&self, id: &str, cx: &App) -> Text {
        let item = self.shelf.read(cx).find(id);
        item.map(|item| item.name.clone()).unwrap_or_default()
    }

    /// An update was let in. Some come at once, others are downloaded first.
    fn after_update(&mut self, id: &Text, cx: &mut Context<Self>) {
        if self.shelf.read(cx).loading(id).is_some() {
            self.load(id.clone(), cx);
        } else {
            self.say(format!("{} updated", self.called(id, cx)), cx);
        }
    }

    #[cfg(test)]
    pub fn finish_loading(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<Text> = self.loads.keys().cloned().collect();
        for id in ids {
            self.loaded(&id, 1, cx);
        }
    }

    fn cancel(&mut self, id: &str, cx: &mut Context<Self>) {
        self.loads.remove(id);
        self.change(cx, |shelf| shelf.cancel(id));
    }

    /// Turns an item on. What was not agreed to before is asked first.
    pub fn turn_on(
        &mut self,
        id: &str,
        variant: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shelf = self.shelf.read(cx);
        let same = shelf.have(id).is_some_and(|have| have.variant == variant);
        let Some(review) = shelf.review(id, variant) else {
            return;
        };
        if same && shelf.is_agreed(id) {
            self.moved = Some(review.item.clone());
            let done = self.change(cx, |shelf| shelf.turn_on(&review, false, By::Owner));
            debug_assert_eq!(done, Ok(()));
        } else {
            self.open_sheet(Sheet::TurnOn(review), window, cx);
        }
    }

    fn turn_off(&mut self, id: &Text, cx: &mut Context<Self>) {
        self.moved = Some(id.clone());
        self.kept.push(id.clone());
        let others = self.change(cx, |shelf| shelf.turn_off(id));
        if others > 0 {
            let others = if others == 1 {
                "1 other".to_owned()
            } else {
                format!("{others} others")
            };
            let text = format!("{} turned off, with {others}", self.called(id, cx));
            cx.emit(MarketEvent::Removed(text.into()));
        }
    }

    pub fn update(&mut self, id: &Text, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        if shelf.is_plain_update(id) {
            let got = self.change(cx, |shelf| shelf.update(id, None, By::Owner));
            if got.is_ok() {
                self.after_update(id, cx);
            }
        } else if let Some(review) = shelf.update_review(id) {
            self.open_sheet(Sheet::Update(review), window, cx);
        }
    }

    /// Updates that can do no more than what is here. The others are asked one by one.
    fn plain_updates(&self, cx: &App) -> Vec<Text> {
        let shelf = self.shelf.read(cx);
        shelf
            .updates()
            .into_iter()
            .filter(|item| shelf.is_plain_update(&item.id) && shelf.loading(&item.id).is_none())
            .map(|item| item.id.clone())
            .collect()
    }

    fn remove(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.loads.remove(&item.id);
        if self
            .change(cx, |shelf| shelf.remove(&item.id, By::Owner))
            .is_ok()
        {
            if item.own {
                self.leave_item(window, cx);
            }
            cx.emit(MarketEvent::Removed(
                format!("{} removed", item.name).into(),
            ));
        }
    }

    /// Uses a theme. It is added with that.
    fn wear(&mut self, item: &Item, cx: &mut Context<Self>) {
        if self.shelf.read(cx).have(&item.id).is_none() {
            let _ = self.change(cx, |shelf| shelf.get(&item.id, &item.best().id, By::Owner));
        }
        cx.emit(MarketEvent::Wear(item.name.clone().into()));
    }

    /// Starts a chat with a model, once what runs it is on.
    fn chat(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let model = SharedString::from(item.name.clone());
        let Some(have) = self.shelf.read(cx).have(ENGINE) else {
            return self.show_item(ENGINE.into(), window, cx);
        };
        if !have.on {
            let variant = have.variant.clone();
            self.turn_on(ENGINE, &variant, window, cx);
        }
        if self.shelf.read(cx).is_on(ENGINE) {
            cx.emit(MarketEvent::Chat(model));
        } else {
            self.then_chat = Some(model);
        }
    }

    /// Asks Hugging Face. Only this button does.
    fn ask_hub(&mut self, cx: &mut Context<Self>) {
        let text = self.find.read(cx).text().trim().to_owned();
        let wait = cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            this.update(cx, |this, cx| this.hub_answers(cx)).ok();
        });
        self.hub = Some(Hub {
            text,
            found: None,
            _wait: wait,
        });
        cx.notify();
    }

    fn hub_answers(&mut self, cx: &mut Context<Self>) {
        let Some(hub) = &self.hub else { return };
        let mut there = Shelf::new(data::found());
        // As a site of its own, it lists all it has.
        let found: Vec<Text> = {
            let mut items = there.items().to_vec();
            items.iter_mut().for_each(|item| item.found = false);
            there = Shelf::new(items);
            let found = there.search(&hub.text, None);
            found.into_iter().map(|item| item.id.clone()).collect()
        };
        self.change(cx, |shelf| shelf.list(data::found()));
        if let Some(hub) = &mut self.hub {
            hub.found = Some(found);
        }
        cx.notify();
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn search_hub(&mut self, cx: &mut Context<Self>) {
        self.ask_hub(cx);
        self.hub_answers(cx);
    }

    /// Whether something is asked and has the keyboard.
    #[cfg(test)]
    pub fn asks_with_the_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.sheet.is_some() && self.sheet_focus.contains_focused(window, cx)
    }

    #[cfg(test)]
    pub fn chat_with(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let item = self.shelf.read(cx).find(id).cloned();
        self.chat(&item.expect("a model"), window, cx);
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn show_installed(&mut self, cx: &mut Context<Self>) {
        self.show_tab(Tab::Installed, cx);
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn add_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_sheet(Sheet::Add { skill: false }, window, cx);
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn start(&mut self, id: &str, cx: &mut Context<Self>) {
        let item = self.shelf.read(cx).find(id).cloned();
        if let Some(item) = item {
            let best = item.best().clone();
            self.get(&item, &best, cx);
        }
    }

    /// Part of a download is here.
    #[cfg(any(test, feature = "pictures"))]
    pub fn load_some(&mut self, id: &str, cx: &mut Context<Self>) {
        self.loads.remove(id);
        self.loaded(&id.to_owned().into(), 3, cx);
    }
}

impl Render for Market {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page(window, cx);
        div()
            .id("market")
            .key_context("Market")
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                if this.item.is_some() {
                    this.leave_item(window, cx);
                }
                window.focus(&this.find.focus_handle(cx), cx);
            }))
            .child(page)
            .children(self.sheet(window, cx))
    }
}
