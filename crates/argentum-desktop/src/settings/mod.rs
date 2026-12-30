// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The settings: seven pages, the pages inside them, and one search over all.
//!
//! Rows are drawn from `argentum_view::settings`, so a new setting needs a line in
//! that list and nothing here.

mod agent;
mod allow;
mod first;
mod form;
mod general;
mod glimpse;
mod hooks;
mod look;
mod models;
mod rows;
mod usage;
mod voice;

#[cfg(test)]
pub use rows::DRAWN;
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    time::Duration,
};

use argentum_view::{
    access::{Mode, TOOLS, Tool},
    approvals::Filter,
    desk::{News, Order, Provider, problem},
    domain::{AppCommand, AppEvent, SessionId, UiPreferences},
    first::First,
    forms::Form,
    jobs::{Job, Report, SignIn, Start},
    known::Known,
    market::Shelf,
    say,
    settings::{Book, By, Hit, Place, Value, Width, search},
};
use gpui::{
    AnimationExt, AnyElement, App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, IntoElement, KeyBinding, MouseButton, MouseMoveEvent, Pixels, Point,
    Render, Role, ScrollHandle, SharedString, Subscription, Task, Window, actions, div, point,
    prelude::*, px, relative,
};

use crate::{
    field::{Field, FieldEvent},
    frame::{Bar, room, window_buttons},
    icons::{icon, icon_at},
    kit::{Named, Places, icon_button, input},
    market::At,
    shell::{HEAD, chosen_row, column, narrow, placed, sheet},
    theme::{Theme, arrive, theme},
};
use form::Filling;
pub use look::small_window;

actions!(settings, [Find]);

pub fn bind(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("ctrl-f", Find, Some("Settings"))]);
}

pub enum SettingsEvent {
    /// Every provider can be chosen for a task, so all have to say what they offer.
    Models,
    Close,
    /// What the runtime is asked for.
    Order(Vec<Order>),
    /// Something happened. The second part says whether it can be taken back.
    Said(SharedString, bool),
    /// Something that is added, turned on or removed in the Marketplace.
    Market(At),
    /// The chosen voice is to be heard, or no longer.
    TryVoice,
    /// A chat to open.
    Chat(SessionId),
    /// A project to open. Without one, the owner is asked for a folder.
    Project(Option<PathBuf>),
    /// A folder of its own for somebody who has no project yet.
    NewFolder,
    /// The first start is to be shown in place of everything else.
    First,
    /// The window speaks another language now.
    Language,
    /// The beginning of a message, for the owner to finish.
    Ask(&'static str),
}

#[cfg(test)]
const SEARCH_ADDRESS: &str = "web.search-address";

/// How long the settings stay still before they are stored.
const REST: Duration = Duration::from_millis(250);

/// What a list, a picker or a field belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Setting(&'static str),
    /// One of the three colours a theme is made of.
    Three(usize),
    Token(&'static str),
    /// The key of a provider.
    Secret(SharedString),
    MonthLimit(SharedString),
    /// How much a model can hold.
    Room(SharedString),
    HuggingFace,
    /// When chats with one model are summarized.
    CompactAt(SharedString),
    /// The model that gets a percentage of its own.
    CompactWith,
    Memory(i64),
    /// Where a widget stands.
    Widget(SharedString),
    /// When a command of the owner runs, and for which tool, while it is added.
    HookPoint,
    HookTool,
    /// A model and one of its three prices.
    Price(SharedString, usize),
    /// The steps the agent follows.
    Steps,
}

impl Key {
    fn id(&self) -> SharedString {
        format!("{self:?}").into()
    }

    fn is_secret(&self) -> bool {
        matches!(self, Self::Secret(_) | Self::HuggingFace)
    }
}

struct Typing {
    key: Key,
    field: Entity<Field>,
    _watch: [Subscription; 2],
}

/// Something that waits for a clear yes, in the fixed colours of a question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Mode(Mode),
    /// A tool that would end the questions of this mode.
    Tool(&'static str),
    RemoveProvider(SharedString),
    /// A model file of this computer.
    RemoveModel(SharedString),
    /// The folder of a chat's worktree.
    RemoveWorktree(SessionId),
    /// The speed of the model that runs.
    ShareSpeed,
    /// Argentum's own voice.
    GetVoice,
    RemoveVoice,
}

#[derive(Clone, Copy)]
enum Drag {
    Slider(&'static str, Bounds<Pixels>),
    Shade(Bounds<Pixels>),
    Hue(Bounds<Pixels>),
}

pub struct Settings {
    focus: FocusHandle,
    book: Book,
    /// What was added to Argentum, and what of it is on.
    shelf: Entity<Shelf>,
    known: Known,
    /// The chat that is open, for what is allowed in it.
    chat: Option<SessionId>,
    /// Stores the settings once they stay still.
    rest: Option<Task<()>>,
    /// What brings back the last thing that was removed.
    back: Vec<Order>,
    /// Something that did not work, on top of the page it belongs to.
    failed: Option<SharedString>,
    place: Place,
    /// Which provider its page shows.
    provider: SharedString,
    /// The provider whose connection is being tried.
    testing: Option<SharedString>,
    /// In a small window: the list of pages, before one is chosen.
    list: bool,
    /// How wide the window is.
    across: Pixels,
    find: Entity<Field>,
    /// Narrows a long list or the approvals.
    narrow: Entity<Field>,
    filter: Filter,
    unfolded: Vec<SharedString>,
    open: Option<Key>,
    typing: Option<Typing>,
    form: Option<Filling>,
    /// The last form that was sent, until it is known whether it was taken.
    sent: Option<Filling>,
    refused: Option<(Key, SharedString)>,
    asked: Option<Asked>,
    /// The sample of the voice is read right now.
    tries: bool,
    /// The switch that was just pressed, so that only this one moves.
    moved: Option<SharedString>,
    drag: Option<Drag>,
    /// Hue, saturation and brightness of the open colour picker.
    hsv: (f32, f32, f32),
    places: Places,
    scroll: ScrollHandle,
    offsets: HashMap<Place, Point<Pixels>>,
    /// Focus from before a list opened.
    from: Option<FocusHandle>,
    fonts: Vec<SharedString>,
    /// What is not to be brought in from another app.
    left_out: BTreeSet<String>,
    /// The first start, while it is shown, and whether it is known if it is needed.
    first: Option<First>,
    first_known: bool,
    /// Where a new folder would be.
    new_folder: Option<SharedString>,
    week: bool,
    /// The day under the pointer.
    day: Option<usize>,
    _watch: [Subscription; 3],
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub const fn page_icon(place: Place) -> &'static str {
    match place {
        Place::General => "sliders-horizontal",
        Place::Appearance => "palette",
        Place::Models => "cpu",
        Place::Agent => "workflow",
        Place::Permissions => "shield-check",
        Place::Usage => "gauge",
        Place::Devices => "phone",
        _ => "settings",
    }
}

impl Settings {
    pub fn new(
        look: UiPreferences,
        shelf: Entity<Shelf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find = cx.new(|cx| Field::new(said!("Find a setting"), said!("Find a setting"), 1, cx));
        let narrow = cx.new(|cx| Field::new(said!("Search"), said!("Search"), 1, cx));
        let watch = [
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                FieldEvent::Changed => {
                    this.close_open(window, cx);
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
                FieldEvent::Submitted => window.focus_next(cx),
            }),
            cx.subscribe(&narrow, |_, _, _: &FieldEvent, cx| cx.notify()),
            cx.observe(&shelf, |this, _, cx| this.read_shelf(cx)),
        ];
        let mut settings = Self {
            focus: cx.focus_handle(),
            book: Book::new(look),
            shelf,
            known: Known::default(),
            chat: None,
            rest: None,
            back: Vec::new(),
            failed: None,
            place: Place::General,
            provider: "".into(),
            testing: None,
            list: true,
            find,
            narrow,
            across: px(0.),
            filter: Filter::All,
            unfolded: Vec::new(),
            open: None,
            typing: None,
            form: None,
            sent: None,
            refused: None,
            asked: None,
            tries: false,
            moved: None,
            drag: None,
            hsv: (0., 0., 0.),
            places: Places::default(),
            scroll: ScrollHandle::new(),
            offsets: HashMap::new(),
            from: None,
            fonts: Vec::new(),
            left_out: BTreeSet::new(),
            first: None,
            first_known: false,
            new_folder: argentum_platform::default_project_folder_path()
                .map(|path| path.display().to_string().into()),
            week: false,
            day: None,
            _watch: watch,
        };
        settings.read_shelf(cx);
        settings
    }

    fn read_shelf(&mut self, cx: &mut Context<Self>) {
        self.read_modules();
        cx.notify();
    }

    /// What belongs to a module is there while the module is on.
    fn read_modules(&mut self) {
        self.book.set_modules(self.known.places_there());
        if !self.book.has_place(self.place) {
            self.place = self.place.parent().unwrap_or(Place::General);
        }
    }

    // The runtime

    fn order(&self, order: Order, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Order(vec![order]));
    }

    fn command(&self, command: AppCommand, cx: &mut Context<Self>) {
        self.order(Order::App(command), cx);
    }

    fn job(&self, job: Job, cx: &mut Context<Self>) {
        self.order(Order::Job(job), cx);
    }

    /// Takes what the runtime says.
    pub fn hear(&mut self, news: &News, cx: &mut Context<Self>) {
        let look = self.book.look().clone();
        let gained = self.known.gains_provider(news);
        let took = self.known.hear(news, &mut self.book);
        if gained && self.place == Place::AddProvider && self.first.is_none() {
            // The page with the new provider on it.
            self.place = Place::Models;
            self.scroll.set_offset(point(px(0.), px(0.)));
            self.say(tr!("Provider added"), false, cx);
        }
        match news {
            News::Ready => cx.emit(SettingsEvent::Order(Known::first())),
            News::Report(Report::Done(job)) => {
                self.sent = None;
                if let Some(text) = job.done() {
                    self.say(text, false, cx);
                }
                if let Some(order) = Known::look_again(job) {
                    self.order(order, cx);
                }
            }
            News::Report(
                Report::Start(Start::Failed(why)) | Report::SignIn(SignIn::Failed(why)),
            ) => {
                self.failed = Some(problem(why).text.into());
                cx.notify();
            }
            News::Report(Report::Failed { job, .. }) if job.of_item() => {}
            News::Report(Report::Failed { job, why }) => {
                let why = SharedString::from(problem(why).text);
                let key = match job {
                    Job::SaveKey { provider, .. } => Some(Key::Secret(provider.clone().into())),
                    Job::SaveToken { .. } => Some(Key::HuggingFace),
                    _ => None,
                };
                match key {
                    Some(key) => self.refused = Some((key, why)),
                    None => self.not_taken(why, |form| form.sends_job(job)),
                }
                if let Some(order) = Known::look_again(job) {
                    self.order(order, cx);
                }
                cx.notify();
            }
            News::Event(event) => match &**event {
                AppEvent::ProviderStatus(status) => {
                    self.testing.take_if(|id| **id == status.profile_id);
                }
                // What was typed is in the list now, or the page says why not.
                AppEvent::MemorySnapshot { .. }
                | AppEvent::LearningSnapshot { .. }
                | AppEvent::AgentHooksSnapshot { .. }
                | AppEvent::ProviderBudgetSnapshot { .. } => self.sent = None,
                _ => {}
            },
            _ => {}
        }
        self.look_at_first(news, cx);
        if took.shown || took.values.is_some() {
            self.read_modules();
            if self.book.look() != &look {
                self.draw_look(cx);
            }
            cx.notify();
        }
    }

    /// Whether this order was one of the settings. Then the page says why it failed,
    /// and shows again what is stored.
    pub fn not_done(&mut self, order: &AppCommand, why: &str, cx: &mut Context<Self>) -> bool {
        if matches!(order, AppCommand::ProbeProvider { .. }) {
            self.testing = None;
        }
        let Some(again) = Known::read_again(order) else {
            return false;
        };
        self.not_taken(problem(why).text.into(), |form| form.sends(order));
        self.known.forget(&again);
        self.order(again, cx);
        cx.notify();
        true
    }

    /// A form comes back with what was typed. Anything else is said on top of the page.
    fn not_taken(&mut self, why: SharedString, of: impl Fn(&Form) -> bool) {
        match self.sent.take().filter(|sent| of(&sent.form)) {
            Some(mut form) if self.form.is_none() => {
                form.refused = Some((0, why));
                self.form = Some(form);
            }
            _ => self.failed = Some(why),
        }
    }

    pub fn set_providers(&mut self, providers: Vec<Provider>, cx: &mut Context<Self>) {
        self.known.providers = providers;
        cx.notify();
    }

    pub fn known(&self) -> &Known {
        &self.known
    }

    /// What to ask for, to know what is left on the account in use.
    pub fn read_left(&mut self, after_run: bool, now: u64) -> Vec<Order> {
        self.known.read_left(after_run, now)
    }

    /// What the page needs that depends on what is here.
    fn read_accounts(&mut self, place: Place) -> Vec<Order> {
        match place {
            Place::Usage | Place::Sources => self.known.read_accounts(usage::now()),
            Place::Provider => {
                let id = self.provider.clone();
                self.known
                    .read_account(&id, usage::now())
                    .into_iter()
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Everything is as it is before the window was ever used.
    #[cfg(any(test, feature = "pictures"))]
    pub fn never_used(&mut self) {
        self.first = None;
        self.first_known = false;
        self.new_folder = Some("C:\\Users\\Sam\\Documents\\Argentum".into());
    }

    pub fn set_chat(&mut self, chat: Option<SessionId>) {
        self.chat = chat;
    }

    /// Another project is open. Nothing that was read before holds for it.
    pub fn forget_all(&mut self, cx: &mut Context<Self>) {
        self.known = Known::default();
        self.rest = None;
        self.back.clear();
        self.failed = None;
        self.form = None;
        self.sent = None;
        self.asked = None;
        self.read_modules();
        cx.notify();
    }

    /// What was changed is stored once it stays still.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let _ = this.update(cx, |this, cx| this.store(cx));
        }));
    }

    fn store(&mut self, cx: &mut Context<Self>) {
        let orders = self.unsaved();
        if !orders.is_empty() {
            cx.emit(SettingsEvent::Order(orders));
        }
    }

    /// What stores the changes that are not stored yet.
    pub fn unsaved(&mut self) -> Vec<Order> {
        self.rest = None;
        self.known.store(&self.book)
    }

    /// Puts a theme on. Returns the place of the change, to take it back.
    pub fn wear(&mut self, theme: &str, cx: &mut Context<Self>) -> Option<usize> {
        let theme = Value::is(theme);
        let worn = self.book.set("look.theme", theme, By::Owner).is_ok();
        self.apply(cx);
        cx.notify();
        worn.then(|| self.book.changes().len() - 1)
    }

    /// Turns a setting on that something else needs.
    pub fn turn_on(&mut self, id: &'static str, cx: &mut Context<Self>) {
        self.set(id, Value::On(true), cx);
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn choose_word(&mut self, id: &'static str, word: &str, cx: &mut Context<Self>) {
        self.set(id, Value::is(word), cx);
    }

    #[cfg(feature = "pictures")]
    pub fn choose_amount(&mut self, id: &'static str, amount: i64, cx: &mut Context<Self>) {
        self.set(id, Value::Amount(Some(amount)), cx);
    }

    #[cfg(test)]
    pub fn turn(&mut self, id: &'static str, on: bool, cx: &mut Context<Self>) {
        self.set(id, Value::On(on), cx);
    }

    /// Another model makes the plans from the next message on, or the chat's own again.
    pub fn plan_with(&mut self, model: Option<(&str, &str)>, cx: &mut Context<Self>) {
        let model = model.map(|(provider, model)| argentum_view::known::choice(provider, model));
        self.set("models.plans", Value::is(&model.unwrap_or_default()), cx);
        self.store(cx);
    }

    /// A side of the window is dragged to another width.
    pub fn set_width(&mut self, side: Width, width: i64, cx: &mut Context<Self>) {
        self.book.set_width(side, width);
        self.apply(cx);
    }

    pub fn undo_change(&mut self, ix: usize, cx: &mut Context<Self>) {
        let _ = self.book.undo(ix);
        self.apply(cx);
        cx.notify();
    }

    /// Whether this change is still the last one.
    pub fn is_last_change(&self, ix: usize) -> bool {
        self.book.changes().len() == ix + 1
    }

    /// The address of the owner's search server, typed in the Marketplace.
    #[cfg(test)]
    pub fn set_search_address(&mut self, address: String, cx: &mut Context<Self>) {
        self.set(SEARCH_ADDRESS, Value::Is(address), cx);
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        self.known.mode().unwrap_or(Mode::Guided)
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn find_field(&self) -> &Entity<Field> {
        &self.find
    }

    /// Puts every value and list back, with one of the themes.
    #[cfg(feature = "pictures")]
    pub fn start_over(&mut self, preset: &str, window: &mut Window, cx: &mut Context<Self>) {
        let look = UiPreferences {
            preset: preset.to_owned(),
            ..UiPreferences::default()
        };
        self.show(Place::General, window, cx);
        let known = std::mem::take(&mut self.known);
        *self = Self::new(look, self.shelf.clone(), window, cx);
        self.known = known;
        for (id, value) in self.known.read() {
            if !id.starts_with("look.") {
                let _ = self.book.load(id, value);
            }
        }
        self.read_modules();
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn open_for_picture(
        &mut self,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle(Key::Setting(id), window, cx);
    }

    #[cfg(feature = "pictures")]
    pub fn pick_for_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle(Key::Three(2), window, cx);
        self.hsv = (0.47, 0.72, 0.62);
        self.wear_picked(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn forget_for_picture(&mut self, cx: &mut Context<Self>) {
        if let Some(note) = self.known.memory.get(1).cloned() {
            self.forget(note, cx);
        }
    }

    /// Gives a model a percentage of its own and goes to the end of the page.
    #[cfg(feature = "pictures")]
    pub fn compact_for_picture(&mut self, cx: &mut Context<Self>) {
        let model = self.known.without_compact_point().next();
        let model = model.map(|one| one.value);
        if let Some(command) = model.and_then(|model| self.known.start_compact_point(&model)) {
            self.command(command, cx);
        }
        self.scroll.set_offset(point(px(0.), px(-4000.)));
    }

    #[cfg(feature = "pictures")]
    pub fn unfold_for_picture(&mut self, name: &'static str, cx: &mut Context<Self>) {
        self.fold(name, cx);
    }

    #[cfg(feature = "pictures")]
    pub fn ask_for_picture(&mut self, cx: &mut Context<Self>) {
        self.asked = Some(Asked::Mode(Mode::FullAccess));
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn speed_for_picture(&mut self, cx: &mut Context<Self>) {
        self.known.speed = argentum_view::jobs::Speed::Is {
            tenths: 114,
            report: Some(argentum_view::jobs::SpeedReport {
                facts: vec![
                    (tr!("Model"), "unsloth/Qwen3-Coder-Next-GGUF".into()),
                    (tr!("Size"), "UD-Q2_K_XL".into()),
                    (tr!("Graphics card"), "NVIDIA GeForce RTX 2070".into()),
                    (tr!("Memory"), "48 GB".into()),
                    (tr!("Speed"), "11.4 tokens/s".into()),
                ],
                address: String::new(),
            }),
        };
        self.asked = Some(Asked::ShareSpeed);
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn type_for_picture(
        &mut self,
        id: &'static str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.begin(Key::Setting(id), window, cx);
        if let Some(typing) = &self.typing {
            typing
                .field
                .clone()
                .update(cx, |field, cx| field.write(text, window, cx));
        }
        // After the field has said that it changed.
        cx.defer_in(window, |this, window, cx| this.commit(true, window, cx));
    }

    pub fn show(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.close_open(window, cx);
        self.find.update(cx, |field, cx| {
            if !field.text().is_empty() {
                field.take(window, cx);
            }
        });
        self.narrow.update(cx, |field, cx| {
            if !field.text().is_empty() {
                field.take(window, cx);
            }
        });
        let deeper = place.parent() == Some(self.place);
        if deeper {
            self.offsets.insert(self.place, self.scroll.offset());
        }
        let back = (self.place.parent() == Some(place)).then(|| self.offsets.remove(&place));
        self.scroll
            .set_offset(back.flatten().unwrap_or(point(px(0.), px(0.))));
        self.place = place;
        self.list = false;
        self.filter = Filter::All;
        self.moved = None;
        self.refused = None;
        self.asked = None;
        self.form = None;
        self.failed = None;
        if !matches!(self.known.start, Start::Starting(_)) {
            self.known.start = Start::Idle;
        }
        window.focus(&self.focus, cx);
        if place == Place::Models {
            cx.emit(SettingsEvent::Models);
        }
        let mut orders = Known::wanted(place);
        orders.extend(self.read_accounts(place));
        cx.emit(SettingsEvent::Order(orders));
        cx.notify();
    }

    /// Shows what fits a text, as if it was typed in the search.
    pub fn look_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.find
            .update(cx, |field, cx| field.put(text, window, cx));
        cx.notify();
    }

    /// The seven pages, in a small window.
    pub fn show_list(&mut self, cx: &mut Context<Self>) {
        self.list = true;
        cx.notify();
    }

    /// One step back: a list, a field, the search, a page inside, then the settings.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked.take().is_some() || self.typing.take().is_some() || self.close_form(cx) {
            self.refused = None;
            window.focus(&self.focus, cx);
        } else if self.open.is_some() {
            self.close_open(window, cx);
        } else if self.first.is_some() {
            self.first_back(window, cx);
        } else if !self.find.read(cx).text().is_empty() {
            self.find.update(cx, |field, cx| {
                field.take(window, cx);
            });
        } else if let Some(parent) = self.place.parent() {
            self.show(parent, window, cx);
        } else if narrow(window) && !self.list {
            self.list = true;
        } else {
            cx.emit(SettingsEvent::Close);
        }
        cx.notify();
    }

    fn say(&self, text: impl Into<SharedString>, undo: bool, cx: &mut Context<Self>) {
        cx.emit(SettingsEvent::Said(text.into(), undo));
    }

    /// Removes something, and offers it back.
    fn remove(
        &mut self,
        text: impl Into<SharedString>,
        order: AppCommand,
        back: AppCommand,
        cx: &mut Context<Self>,
    ) {
        self.back = vec![Order::App(back)];
        self.command(order, cx);
        self.say(text, true, cx);
        cx.notify();
    }

    pub fn take_back(&mut self, cx: &mut Context<Self>) {
        let back = std::mem::take(&mut self.back);
        if !back.is_empty() {
            cx.emit(SettingsEvent::Order(back));
        }
    }

    pub fn can_take_back(&self) -> bool {
        !self.back.is_empty()
    }

    // Changes

    fn set(&mut self, id: &'static str, value: Value, cx: &mut Context<Self>) {
        let key = Key::Setting(id);
        match self.book.set(id, value, By::Owner) {
            Ok(()) => {
                self.refused = None;
                self.changed(cx);
            }
            Err(refused) => self.refused = Some((key, refused.why(id).into())),
        }
        if id.starts_with("look.") {
            self.draw_look(cx);
        }
        cx.notify();
    }

    /// The look that is set now is to be shown and stored.
    fn apply(&mut self, cx: &mut Context<Self>) {
        self.draw_look(cx);
        self.changed(cx);
    }

    /// Shows the look in every window at once.
    pub(super) fn draw_look(&self, cx: &mut Context<Self>) {
        if crate::language::choose(self.book.look().language) {
            cx.emit(SettingsEvent::Language);
        }
        cx.set_global(Theme::new(self.book.look()));
        cx.set_reduce_motion(self.book.look().reduced_motion);
        cx.refresh_windows();
    }

    fn tools_count(&self) -> String {
        let on = self
            .tools_here()
            .filter(|tool| self.known.is_on(tool.id))
            .count();
        tr!("{on} of {all} on", on, all = self.tools_here().count())
    }

    /// The tools there are. Those of a module come with it.
    fn tools_here(&self) -> impl Iterator<Item = &'static Tool> {
        TOOLS.iter().filter(|tool| {
            self.known.has_tool(tool.id) && (!tool.module || self.known.is_on(tool.id))
        })
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.asked = None;
        let profile_id = mode.id().to_owned();
        self.command(AppCommand::SelectExecutionProfile { profile_id }, cx);
        cx.notify();
    }

    fn switch_tool(&mut self, id: &str, enabled: bool, cx: &mut Context<Self>) {
        self.asked = None;
        let capability_id = id.to_owned();
        self.command(
            AppCommand::SetHarnessCapabilityEnabled {
                capability_id,
                enabled,
            },
            cx,
        );
        cx.notify();
    }

    // Lists

    fn toggle(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref() == Some(&key) {
            self.close_open(window, cx);
            return;
        }
        self.typing = None;
        self.refused = None;
        self.from = window.focused(cx);
        self.open = Some(key.clone());
        let long = match key {
            Key::Setting(id) => self.is_long(id, window),
            Key::HookTool => true,
            _ => false,
        };
        if long {
            // Typing finds an entry at once.
            window.focus(&self.narrow.focus_handle(cx), cx);
        }
        cx.notify();
    }

    fn close_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.take().is_some() {
            self.drag = None;
            self.typing = None;
            self.narrow.update(cx, |field, cx| {
                if !field.text().is_empty() {
                    field.take(window, cx);
                }
            });
            if let Some(from) = self.from.take() {
                window.focus(&from, cx);
            }
            cx.notify();
        }
    }

    // Typed values

    /// Turns a value into a field with that value selected.
    fn begin(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let (label, example, text) = self.typed(&key);
        let secret = key.is_secret();
        let field = cx.new(|cx| {
            let field = Field::new(label, example, 1, cx);
            if secret { field.secret() } else { field }
        });
        field.update(cx, |field, cx| field.fill(&text, window, cx));
        let handle = field.focus_handle(cx);
        let watch = [
            cx.subscribe_in(
                &field,
                window,
                move |this, _, event, window, cx| match event {
                    FieldEvent::Submitted => this.commit(true, window, cx),
                    FieldEvent::Changed => {
                        this.refused = None;
                        cx.notify();
                    }
                },
            ),
            cx.on_blur(&handle, window, |this, window, cx| {
                this.commit(false, window, cx)
            }),
        ];
        window.focus(&handle, cx);
        self.refused = None;
        self.typing = Some(Typing {
            key,
            field,
            _watch: watch,
        });
        cx.notify();
    }

    fn is_typing(&self, key: &Key) -> Option<&Entity<Field>> {
        self.typing
            .as_ref()
            .filter(|typing| typing.key == *key)
            .map(|typing| &typing.field)
    }

    /// Takes what was typed. When it does not fit and Enter was pressed, the field
    /// stays and says why.
    fn commit(&mut self, entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = &self.typing else { return };
        let key = typing.key.clone();
        let text = typing.field.read(cx).text().trim().to_owned();
        // A key is only taken when it is confirmed.
        let taken = if key.is_secret() && !entered {
            Ok(())
        } else {
            self.accept(&key, &text, cx)
        };
        match taken {
            Err(why) if entered => self.refused = Some((key, why)),
            _ => {
                self.typing = None;
                self.refused = None;
                if entered {
                    window.focus(&self.focus, cx);
                }
            }
        }
        cx.notify();
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        self.dragged(drag, event.position, cx);
    }

    fn dragged(&mut self, drag: Drag, at: Point<Pixels>, cx: &mut Context<Self>) {
        match drag {
            Drag::Slider(id, track) => self.slide(id, crate::kit::part_at(at.x, track), cx),
            Drag::Shade(area) => {
                let part =
                    |at: Pixels, from: Pixels, size: Pixels| ((at - from) / size).clamp(0., 1.);
                self.hsv.1 = part(at.x, area.left(), area.size.width);
                self.hsv.2 = 1. - part(at.y, area.top(), area.size.height);
                self.wear_picked(cx);
            }
            Drag::Hue(area) => {
                self.hsv.0 = ((at.x - area.left()) / area.size.width).clamp(0., 0.999);
                self.wear_picked(cx);
            }
        }
    }

    // Drawing

    fn sidebar(&self, full: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let finding = !self.find.read(cx).text().is_empty();
        let flows = !full && !look.apart();
        let list = if full {
            div()
                .id("column")
                .flex_none()
                .size_full()
                .flex()
                .flex_col()
                .child(self.bar(window, cx))
        } else {
            column(look.sidebar_width, false, &look)
        };
        list.child(
            // Lines up with the pages below it.
            div()
                .pl(px(8.))
                .pr(px(10.))
                .pt(px(10.))
                .pb(look.space(10.))
                .child(
                    input(&look)
                        .px(px(8.))
                        .gap(px(11.))
                        .child(icon("search", look.text_3))
                        .child(div().flex_1().min_w_0().child(self.find.clone()))
                        .when(finding, |row| {
                            row.child(
                                icon_button("clear-find", "x", tr!("Clear"), cx)
                                    .size(px(22.))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.find.update(cx, |field, cx| {
                                            field.take(window, cx);
                                        });
                                        window.focus(&this.find.focus_handle(cx), cx);
                                    })),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                window.focus(&this.find.focus_handle(cx), cx);
                            }),
                        ),
                ),
        )
        .child(
            div()
                .id("pages")
                .role(Role::TabList)
                .named(tr!("Settings"))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(1.))
                .children(
                    Place::PAGES
                        .into_iter()
                        .filter(|page| self.book.has_place(*page))
                        .map(|page| {
                            let chosen = !finding && !full && self.place.page() == page;
                            let hover = look.hover;
                            let focus = look.accent_ink;
                            let row = div()
                                .id(page.label())
                                .role(Role::Tab)
                                .named(page.label())
                                .aria_selected(chosen)
                                .tab_index(0)
                                .flex_none()
                                .h(look.space(35.))
                                .px(px(9.))
                                .flex()
                                .items_center()
                                .gap(px(11.))
                                .rounded(look.round(8.))
                                .text_size(look.size(13.5))
                                .cursor_pointer()
                                .when(chosen, |row| chosen_row(row, flows, &look))
                                .when(!chosen, |row| row.hover(move |style| style.bg(hover)))
                                .focus_visible(move |style| style.border_1().border_color(focus))
                                .child(icon(
                                    page_icon(page),
                                    if chosen { look.text } else { look.text_2 },
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .text_color(if chosen { look.text } else { look.text_2 })
                                        .child(page.label()),
                                )
                                .when(full, |row| {
                                    row.child(icon_at("chevron-right", px(14.), look.text_3))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.show(page, window, cx)
                                }));
                            placed(chosen, flows, &look).flex_none().child(row)
                        }),
                ),
        )
    }

    /// The bar at the top of the window. It leads back to the chat.
    fn bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        div()
            .flex_none()
            .w_full()
            .h(px(HEAD))
            .pl(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .moves_window()
            .child(
                icon_button("leave", "arrow-left", tr!("Back to the chat"), cx)
                    .stands_in_bar()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(look.size(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("Settings")),
            )
            .child(window_buttons(window, cx))
    }

    fn title(&self) -> SharedString {
        match self.place {
            Place::Provider => self
                .known
                .profile(&self.provider)
                .map_or_else(|| tr!("Provider").into(), |one| say::provider(one).into()),
            place => place.label().into(),
        }
    }

    fn body(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.place {
            Place::General => self.general(cx),
            Place::Projects => self.projects(cx),
            Place::BringIn => self.bring_in(cx),
            Place::Changes => self.changes(cx),
            Place::Diagnostics => self.diagnostics(cx),
            Place::About => self.about(cx),
            Place::Appearance => self.appearance(narrow(window), cx),
            Place::YourTheme => self.your_theme(cx),
            Place::Shown => self.shown(cx),
            Place::Widgets => self.widgets(cx),
            Place::Models => self.models(cx),
            Place::Provider => self.provider(cx),
            Place::AddProvider => self.add_provider(cx),
            Place::LocalModels => self.local_models(cx),
            Place::Agent => self.agent(cx),
            Place::Instructions => self.instructions(cx),
            Place::Memory => self.memory(cx),
            Place::Corrections => self.corrections(cx),
            Place::Checks => self.checks(cx),
            Place::Hooks => self.hooks(cx),
            Place::Voice => self.voice(cx),
            Place::ToolLimits => self.groups(self.place, cx),
            Place::Permissions => self.permissions(window, cx),
            Place::Tools => self.tools(cx),
            Place::Approvals => self.approvals(cx),
            Place::Usage => self.usage(cx),
            Place::Sources => self.sources(cx),
            Place::Prices => self.prices(cx),
            Place::Devices => self.devices(cx),
        }
    }

    fn found(&self, text: &str, cx: &mut Context<Self>) -> (SharedString, Vec<AnyElement>) {
        let mut pages = Vec::new();
        for profile in &self.known.profiles {
            let name = say::provider(profile).to_lowercase();
            if name.starts_with(&text.trim().to_lowercase()) {
                pages.push(self.provider_row(profile, cx));
            }
        }
        // The settings stand under the page they are on.
        let mut places: Vec<(Place, Vec<AnyElement>)> = Vec::new();
        let mut count = pages.len();
        for hit in search(text, &self.book) {
            count += 1;
            match hit {
                Hit::Place(place) => pages.push(self.go(
                    Some(page_icon(place.page())),
                    place.label(),
                    place.parent().map(|parent| parent.label().into()),
                    place,
                    cx,
                )),
                Hit::Setting(setting) => {
                    let row = self.one(setting, cx);
                    match places.iter_mut().find(|(place, _)| *place == setting.place) {
                        Some((_, rows)) => rows.push(row),
                        None => places.push((setting.place, vec![row])),
                    }
                }
            }
        }
        let text = text.trim().to_owned();
        let more = self.opens(
            Some("boxes"),
            tr!("Search the Marketplace").into(),
            None,
            cx,
            move |_, _, cx| cx.emit(SettingsEvent::Market(At::Search(text.clone()))),
        );
        let title = match count {
            0 => tr!("Nothing found").into(),
            many => count!(many, "{n} result", "{n} results").into(),
        };
        let mut body = Vec::new();
        if !pages.is_empty() {
            body.push(self.section("", pages, cx));
        }
        for (place, rows) in places {
            let open = self.quiet(
                format!("to {}", place.label()),
                tr!("Open page"),
                cx,
                move |this, window, cx| this.show(place, window, cx),
            );
            body.push(self.section_with(place.label(), Some(open), rows, cx));
        }
        body.push(self.section("", vec![more], cx));
        (title, body)
    }

    fn main(&self, small: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let look = theme(cx).clone();
        let text = self.find.read(cx).text().trim().to_owned();
        let finding = !text.is_empty();
        let (title, body) = if finding {
            self.found(&text, cx)
        } else {
            (self.title(), self.body(window, cx))
        };
        let parent = self.place.parent().filter(|_| !finding);
        let changed = parent.is_none() && !finding && self.book.is_changed(self.place);
        // The bar of a small window leads back, so the page does not.
        let (leads, parent) = if small {
            (parent.map_or(tr!("Settings"), Place::label), None)
        } else {
            ("", parent)
        };
        let key = if finding {
            SharedString::from("found")
        } else {
            format!("{:?}{}", self.place, self.provider).into()
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(small && !finding, |page| {
                page.child(
                    div()
                        .flex_none()
                        .h(px(HEAD))
                        .pl(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .moves_window()
                        .child(
                            icon_button(
                                "to-list",
                                "arrow-left",
                                tr!("Back to {name}", name = leads),
                                cx,
                            )
                            .stands_in_bar()
                            .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                        )
                        .child(
                            div()
                                .text_size(look.size(13.5))
                                .text_color(look.text_2)
                                .child(leads),
                        )
                        .child(div().flex_1())
                        .child(window_buttons(window, cx)),
                )
            })
            .child(
                div()
                    .id("page")
                    .role(Role::TabPanel)
                    .named(title.clone())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .max_w(px(760.))
                            .mx_auto()
                            .px(px(24.))
                            .pt(look.space(14.))
                            .pb(px(72.))
                            .flex()
                            .flex_col()
                            .children(parent.map(|parent| {
                                let text = look.text;
                                div().flex().child(
                                    div()
                                        .id("to-parent")
                                        .role(Role::Button)
                                        .named(tr!("Back to {label}", label = parent.label()))
                                        .tab_index(0)
                                        .ml(px(-4.))
                                        .mb(look.space(6.))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.))
                                        .rounded(look.round(6.))
                                        .text_size(look.size(13.))
                                        .text_color(look.text_3)
                                        .cursor_pointer()
                                        .hover(move |style| style.text_color(text))
                                        .child(icon_at("chevron-left", px(14.), look.text_3))
                                        .child(parent.label())
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.show(parent, window, cx)
                                        })),
                                )
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .id("title")
                                            .role(Role::Heading)
                                            .named(title.clone())
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(look.display.clone())
                                            .font_weight(FontWeight(350.))
                                            .text_size(look.size(28.))
                                            .line_height(relative(1.3))
                                            .child(title),
                                    )
                                    .when(changed, |row| {
                                        let place = self.place;
                                        row.child(self.quiet(
                                            "reset",
                                            tr!("Use defaults"),
                                            cx,
                                            move |this, _, cx| {
                                                this.book.reset(place);
                                                this.apply(cx);
                                                this.moved = None;
                                                cx.notify();
                                            },
                                        ))
                                    }),
                            )
                            .children(self.trouble(cx))
                            .children(body)
                            .with_animation(key, arrive(), |page, time| {
                                page.opacity(0.4 + 0.6 * time)
                            }),
                    ),
            )
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.across = room(window).width;
        let small = narrow(window);
        let finding = !self.find.read(cx).text().is_empty();
        let full = small && self.list && !finding;
        div()
            .id("settings")
            .key_context(if self.first.is_some() {
                "First"
            } else {
                "Settings"
            })
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .on_action(cx.listener(|this, _: &Find, window, cx| {
                this.list = true;
                window.focus(&this.find.focus_handle(cx), cx);
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, event, _, cx| this.drag_to(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag = None),
            )
            .map(|row| {
                if let Some(first) = &self.first {
                    row.child(self.first_start(first, window, cx))
                } else if full {
                    row.child(self.sidebar(true, window, cx))
                } else if small && finding {
                    // The search stays above what it finds.
                    row.flex_col()
                        .child(
                            div()
                                .flex_none()
                                .h(px(100.))
                                .overflow_hidden()
                                .child(self.sidebar(true, window, cx)),
                        )
                        .child(self.main(true, window, cx))
                } else {
                    let main = self.main(small, window, cx);
                    if small {
                        return row.child(main);
                    }
                    row.flex_col().child(self.bar(window, cx)).child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .child(self.sidebar(false, window, cx))
                            .child(sheet(main, (true, false), theme(cx))),
                    )
                }
            })
    }
}
