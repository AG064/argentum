// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The Marketplace: what can be added to Argentum, what of it is here, and one page
//! for each item. It opens beside the chats.
//!
//! A button asks the shelf, and the shelf says what the runtime has to do for it.

mod pages;
mod sheet;

use argentum_view::{
    desk::{Order, widgets::WIDGETS},
    domain::{code::CODE_CAPABILITY, helpers::HELPERS_CAPABILITY},
    hooks::HOOKS,
    market::{By, ENGINE, Item, Kind, Need, Refused, Review, Shelf, Text, Variant},
    settings::Place,
};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyBinding, Pixels, Point, Render, ScrollHandle, SharedString, Subscription, Window, actions,
    div, point, prelude::*, px,
};

use crate::field::{Field, FieldEvent};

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
    /// What the runtime has to do.
    Orders(Vec<Order>),
    Said(SharedString),
    /// A module went off with what needs it. It can be taken back.
    Off(SharedString),
    /// Puts on a theme, by name.
    /// A theme, and its name.
    Wear(&'static str, SharedString),
    Settings(Place),
    /// Asks how a model of this computer would start, by its file.
    Start(String),
    /// A new chat with the model that runs, by its file.
    Chat(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Discover,
    Installed,
}

/// Something that is asked or typed over the page.
#[derive(Clone)]
enum Sheet {
    TurnOn(Review),
    Update(Review),
    /// Another key for a variant.
    Key(Text, Text, Need),
    /// An own MCP server, or an own skill.
    Add {
        skill: bool,
    },
    /// An item and the variant that goes.
    Remove(Text, Text),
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
    /// Focus from before the sheet opened.
    from: Option<FocusHandle>,
    refused: Option<SharedString>,
    /// The switch that was just pressed, so that only this one moves.
    moved: Option<Text>,
    /// Modules that were turned off here and keep their row until the list is left.
    kept: Vec<Text>,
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
        WIDGETS => Some(Place::Widgets),
        HELPERS_CAPABILITY => Some(Place::Models),
        HOOKS => Some(Place::Hooks),
        ENGINE => Some(Place::LocalModels),
        _ => None,
    }
}

impl Market {
    pub fn new(shelf: Entity<Shelf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let find = cx.new(|cx| Field::new(said!("Search the Marketplace"), said!("Search"), 1, cx));
        let watch = [
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                FieldEvent::Changed => {
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    let text = this.find.read(cx).text().trim().to_owned();
                    let hub = this.shelf.read(cx).hub();
                    if hub.is_some_and(|hub| hub.text != text) {
                        this.change(cx, Shelf::leave_hub);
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
            from: None,
            refused: None,
            moved: None,
            kept: Vec::new(),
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
        self.change(cx, Shelf::leave_hub);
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
        // The sizes of a model that was found are read when it is opened.
        let orders = self.change(cx, |shelf| shelf.look_at(&id));
        self.send(orders, cx);
        self.item = Some(id);
        self.looked = None;
        self.moved = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The owner is back in the window, and may have installed what a page misses.
    pub fn came_back(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.item.clone().filter(|id| id == CODE_CAPABILITY) {
            let orders = self.change(cx, |shelf| shelf.look_at(&id));
            self.send(orders, cx);
        }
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

    fn send(&self, orders: Vec<Order>, cx: &mut Context<Self>) {
        if !orders.is_empty() {
            cx.emit(MarketEvent::Orders(orders));
        }
    }

    /// Changes the shelf and has the runtime do its part. Says whether it was let.
    fn act(
        &self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Shelf) -> Result<Vec<Order>, Refused>,
    ) -> Result<(), Refused> {
        let orders = self.change(cx, act)?;
        self.send(orders, cx);
        Ok(())
    }

    // What the buttons do

    fn get(&self, id: &str, variant: &str, cx: &mut Context<Self>) {
        let _ = self.act(cx, |shelf| shelf.get(id, variant, By::Owner));
    }

    fn called(&self, id: &str, cx: &App) -> Text {
        let item = self.shelf.read(cx).find(id);
        item.map(Item::title).unwrap_or_default()
    }

    fn cancel(&self, id: &str, cx: &mut Context<Self>) {
        let orders = self.change(cx, |shelf| shelf.cancel(id));
        self.send(orders, cx);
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
            let done = self.act(cx, |shelf| shelf.turn_on(&review, None, By::Owner));
            debug_assert_eq!(done, Ok(()));
        } else {
            self.open_sheet(Sheet::TurnOn(review), window, cx);
        }
    }

    fn turn_off(&mut self, id: &Text, cx: &mut Context<Self>) {
        self.moved = Some(id.clone());
        self.kept.push(id.clone());
        if self.act(cx, |shelf| shelf.turn_off(id, By::Owner)).is_err() {
            return;
        }
        let others = self.shelf.read(cx).took();
        if others == 0 {
            return;
        }
        let text = count!(
            others,
            "{name} turned off, with {n} other",
            "{name} turned off, with {n} others",
            name = self.called(id, cx)
        );
        cx.emit(MarketEvent::Off(text.into()));
    }

    pub fn update(&mut self, id: &Text, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        if shelf.is_plain_update(id) {
            let _ = self.act(cx, |shelf| shelf.update(id, None, By::Owner));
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

    /// Removes an item. What cannot be brought back with one press is asked first.
    fn remove(
        &mut self,
        item: &Item,
        variant: &Variant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sheet = Sheet::Remove(item.id.clone(), variant.id.clone());
        if self.shelf.read(cx).have(&item.id).is_some() {
            self.open_sheet(sheet, window, cx);
        } else {
            // It never came, so there is nothing to lose.
            let _ = self.act(cx, |shelf| shelf.remove(&item.id, &variant.id, By::Owner));
        }
    }

    fn set_tool(&mut self, id: &str, tool: &str, on: bool, cx: &mut Context<Self>) {
        self.moved = Some(tool.to_owned().into());
        let _ = self.act(cx, |shelf| shelf.set_tool(id, tool, on, By::Owner));
    }

    fn wear(&self, item: &Item, cx: &mut Context<Self>) {
        if let Some(theme) = item.preset {
            cx.emit(MarketEvent::Wear(theme, item.name.clone().into()));
        }
    }

    /// Starts a model, or a chat with it once it runs. Without what runs it, that is
    /// shown first.
    fn use_model(&mut self, variant: &Variant, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let Some(file) = variant.file().map(str::to_owned) else {
            return;
        };
        if shelf.is_running(&file) {
            cx.emit(MarketEvent::Chat(file));
        } else if shelf.have(ENGINE).is_some() {
            cx.emit(MarketEvent::Start(file));
        } else {
            self.show_item(ENGINE.into(), window, cx);
        }
    }

    /// Asks Hugging Face. Only this button does.
    pub fn ask_hub(&mut self, cx: &mut Context<Self>) {
        let text = self.find.read(cx).text().trim().to_owned();
        let orders = self.change(cx, |shelf| shelf.ask_hub(&text));
        self.send(orders, cx);
        cx.notify();
    }

    /// Whether something is asked and has the keyboard.
    #[cfg(test)]
    pub fn asks_with_the_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.sheet.is_some() && self.sheet_focus.contains_focused(window, cx)
    }

    #[cfg(test)]
    pub fn asks_for(&self, name: &str, cx: &App) -> bool {
        let mut fields = self.fields.iter().enumerate();
        fields.any(|(ix, field)| field.read(cx).label() == name && self.is_asked(ix, cx))
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn show_installed(&mut self, cx: &mut Context<Self>) {
        self.show_tab(Tab::Installed, cx);
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn add_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_sheet(Sheet::Add { skill: false }, window, cx);
    }

    #[cfg(feature = "pictures")]
    pub fn add_own_program(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_own(window, cx);
        let program = if cfg!(windows) {
            r"C:\Tools\tickets.exe"
        } else {
            "/usr/bin/tickets"
        };
        let typed = ["Tickets", program, "a key", "TICKETS_KEY"];
        for (field, text) in self.fields.clone().iter().zip(typed) {
            field.update(cx, |field, cx| field.write(text, window, cx));
        }
    }

    #[cfg(feature = "pictures")]
    pub fn ask_removal(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let item = shelf.find(id).cloned();
        if let Some(item) = item {
            let variant = item.best().clone();
            self.remove(&item, &variant, window, cx);
        }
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
