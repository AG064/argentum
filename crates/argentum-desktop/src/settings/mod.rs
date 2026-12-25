// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The settings: seven pages, the pages inside them, and one search over all.
//!
//! Rows are drawn from `argentum_view::settings`, so a new setting needs a line in
//! that list and nothing here.

mod agent;
mod allow;
mod data;
mod general;
mod look;
mod models;
mod rows;
mod usage;

use std::collections::HashMap;

use argentum_view::{
    access::{Access, Mode, TOOLS, Tool},
    approvals::Filter,
    domain::UiPreferences,
    market::{ENGINE, Shelf, Text},
    palette,
    settings::{Book, By, Hit, Place, Value, search},
};
use gpui::{
    AnimationExt, AnyElement, App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, MouseButton, MouseMoveEvent, Pixels, Point, Render, Role,
    ScrollHandle, SharedString, Subscription, Window, WindowControlArea, actions, div, point,
    prelude::*, px, relative,
};

use crate::{
    field::{Field, FieldEvent},
    icons::{icon, icon_at},
    kit::{Named, Places, icon_button, input},
    market::At,
    shell::{narrow, window_buttons},
    theme::{Theme, arrive, theme},
};
use data::{Data, Kept};
pub use look::small_window;

actions!(settings, [Find]);

/// What a mode lets happen without asking. Empty for the careful ones.
pub const fn mode_warning(mode: Mode) -> &'static str {
    match mode {
        Mode::Developer => {
            "Commands, network and other apps run without asking. Files stay in the project."
        }
        Mode::FullAccess => {
            "Commands, network and other apps run without asking, on the whole computer."
        }
        _ => "",
    }
}

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-f", Find, Some("Settings")),
        KeyBinding::new("ctrl-k", Find, Some("Settings")),
    ]);
}

pub enum SettingsEvent {
    Close,
    /// The look was changed here.
    Look,
    /// Something happened. The second part says whether it can be taken back.
    Said(SharedString, bool),
    /// A model was removed from the shelf.
    Removed(SharedString),
    /// Something that is added, turned on or removed in the Marketplace.
    Market(At),
}

const SEARCH_ADDRESS: &str = "web.search-address";

/// What a list, a picker or a field belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Setting(&'static str),
    /// One of the three colours a theme is made of.
    Three(usize),
    Token(&'static str),
    Provider(usize),
    MonthLimit(usize),
    /// A provider that is being added.
    NewProvider(usize),
    HuggingFace,
    NewMemory,
    Memory(usize),
    NewCorrection,
    NewSource,
    Price(usize, usize),
}

impl Key {
    fn id(self) -> SharedString {
        format!("{self:?}").into()
    }
}

struct Typing {
    key: Key,
    field: Entity<Field>,
    _watch: [Subscription; 2],
}

/// Something that waits for a clear yes, in the fixed colours of a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Mode(Mode),
    Check(usize),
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
    /// The model of this computer that is loaded.
    running: Option<Text>,
    data: Kept,
    place: Place,
    /// Which provider its page shows.
    provider: usize,
    /// In a small window: the list of pages, before one is chosen.
    list: bool,
    find: Entity<Field>,
    /// Narrows a long list or the approvals.
    narrow: Entity<Field>,
    filter: Filter,
    unfolded: Vec<SharedString>,
    open: Option<Key>,
    typing: Option<Typing>,
    refused: Option<(Key, SharedString)>,
    asked: Option<Asked>,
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
    checked: bool,
    pairing: bool,
    tested: bool,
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

const fn page_icon(place: Place) -> &'static str {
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
        let find = cx.new(|cx| Field::new("Find a setting", "Find a setting", 1, cx));
        let narrow = cx.new(|cx| Field::new("Search", "Search", 1, cx));
        let watch = [
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                FieldEvent::Changed => {
                    this.close_open(window, cx);
                    this.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
                FieldEvent::Submitted => window.focus_next(cx),
            }),
            cx.subscribe(&narrow, |_, _, _, cx| cx.notify()),
            cx.observe(&shelf, |this, _, cx| this.read_shelf(cx)),
        ];
        let data = Kept::new(Data::default());
        let mut book = Book::new(look);
        for (id, value) in [
            ("models.chat", Value::is("DeepSeek V4.1 Flash")),
            ("models.planning", Value::is("DeepSeek V4.1 Pro")),
            ("models.name-chats", Value::On(true)),
            ("voice.name", Value::is("Warden Titan")),
            ("devices.remote", Value::On(true)),
        ] {
            let loaded = book.load(id, value);
            debug_assert_eq!(loaded, Ok(()), "{id}");
        }
        let _ = book.set("models.compact", Value::Amount(Some(75)), By::Agent);
        let _ = book.set("usage.refresh", Value::is("60"), By::Owner);
        let mut settings = Self {
            focus: cx.focus_handle(),
            book,
            shelf,
            running: Some("model.qwen3-coder-next".into()),
            data,
            place: Place::General,
            provider: 0,
            list: true,
            find,
            narrow,
            filter: Filter::All,
            unfolded: Vec::new(),
            open: None,
            typing: None,
            refused: None,
            asked: None,
            moved: None,
            drag: None,
            hsv: (0., 0., 0.),
            places: Places::default(),
            scroll: ScrollHandle::new(),
            offsets: HashMap::new(),
            from: None,
            fonts: Vec::new(),
            checked: false,
            pairing: false,
            tested: false,
            week: false,
            day: None,
            _watch: watch,
        };
        settings.read_shelf(cx);
        settings
    }

    /// What belongs to a module is there while the module is on.
    fn read_shelf(&mut self, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let modules = shelf.modules().flat_map(|id| {
            let variant = shelf.have(id).map(|have| format!("{id}/{}", have.variant));
            [Some(id.to_owned()), variant].into_iter().flatten()
        });
        self.book.set_modules(modules.collect());
        let themes = shelf.here(argentum_view::market::Kind::Theme);
        let themes = themes.into_iter().filter_map(|theme| {
            let [background, text, accent] = theme.colors?;
            let colors = palette::theme(background, text, accent);
            Some((theme.name.to_string(), colors))
        });
        self.book.set_themes(themes.collect());
        if let Some(running) = &self.running
            && (shelf.have(running).is_none() || !shelf.is_on(ENGINE))
        {
            self.running = None;
        }
        if !self.book.has_place(self.place) {
            self.place = self.place.parent().unwrap_or(Place::General);
        }
        cx.notify();
    }

    /// Puts an added theme on. Returns the place of the change, to take it back.
    pub fn wear(&mut self, name: &str, cx: &mut Context<Self>) -> Option<usize> {
        let colors = self.book.theme_colors(name).cloned()?;
        let worn = self.book.set_colors(colors, By::Owner).is_ok();
        self.apply(cx);
        cx.notify();
        worn.then(|| self.book.changes().len() - 1)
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
    pub fn set_search_address(&mut self, address: String, cx: &mut Context<Self>) {
        self.set(SEARCH_ADDRESS, Value::Is(address), cx);
    }

    pub fn book(&self) -> &Book {
        &self.book
    }

    /// Only these pages are there.
    pub fn set_places(&mut self, places: &[Place], cx: &mut Context<Self>) {
        self.book.set_places(places);
        if let Some(first) = places.first() {
            self.place = *first;
        }
        cx.notify();
    }

    /// The look as it is stored.
    pub fn wear_stored(&mut self, look: UiPreferences, cx: &mut Context<Self>) {
        if self.book.look() != &look {
            self.book.set_look(look);
            self.draw_look(cx);
            cx.notify();
        }
    }

    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        if self.is_custom() {
            Mode::Custom
        } else {
            self.data.mode
        }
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
        *self = Self::new(look, self.shelf.clone(), window, cx);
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
        self.pick(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn forget_for_picture(&mut self, cx: &mut Context<Self>) {
        self.remove("Forgotten", cx, |data| {
            data.memory.remove(1);
        });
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
        self.pairing = false;
        self.tested = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The seven pages, in a small window.
    pub fn show_list(&mut self, cx: &mut Context<Self>) {
        self.list = true;
        cx.notify();
    }

    /// One step back: a list, a field, the search, a page inside, then the settings.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked.take().is_some()
            || self.typing.take().is_some()
            || std::mem::take(&mut self.pairing)
        {
            self.refused = None;
            window.focus(&self.focus, cx);
        } else if self.open.is_some() {
            self.close_open(window, cx);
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
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut Data),
    ) {
        self.data.remove(act);
        self.say(text, true, cx);
        cx.notify();
    }

    pub fn take_back(&mut self, cx: &mut Context<Self>) {
        self.data.take_back();
        cx.notify();
    }

    pub fn can_take_back(&self) -> bool {
        self.data.can_take_back()
    }

    // Changes

    fn set(&mut self, id: &'static str, value: Value, cx: &mut Context<Self>) {
        let key = Key::Setting(id);
        match self.book.set(id, value, By::Owner) {
            Ok(()) => self.refused = None,
            Err(refused) => self.refused = Some((key, rows::why(id, refused).into())),
        }
        if id.starts_with("look.") {
            self.apply(cx);
        }
        if id == SEARCH_ADDRESS && self.refused.is_none() {
            // The search has nothing to ask without it.
            let there = !self.book.get(id).word().is_empty();
            self.shelf.update(cx, |shelf, cx| {
                shelf.answer("module.web-search", "searxng", there);
                cx.notify();
            });
        }
        cx.notify();
    }

    #[cfg(test)]
    pub fn allowed_count(&self) -> usize {
        self.data.allowed.len()
    }

    /// The look that is set now is to be shown and stored.
    fn apply(&self, cx: &mut Context<Self>) {
        self.draw_look(cx);
        cx.emit(SettingsEvent::Look);
    }

    /// Shows the look in every window at once.
    fn draw_look(&self, cx: &mut Context<Self>) {
        cx.set_global(Theme::new(self.book.look()));
        cx.set_reduce_motion(self.book.look().reduced_motion);
        cx.refresh_windows();
    }

    fn is_on(&self, tool: &Tool) -> bool {
        let usual = if tool.module {
            self.book.has_module(tool.id) && self.data.mode != Mode::Conversation
        } else {
            self.data.mode.access(tool.area) != Access::Off
                || (self.data.mode == Mode::Verification && tool.id == "verification.runner")
        };
        usual != self.data.switched.contains(tool.id)
    }

    /// Full access and Developer say how things run, not which tools there are, so a
    /// switched tool does not end them.
    fn is_custom(&self) -> bool {
        !self.data.switched.is_empty()
            && !matches!(self.data.mode, Mode::FullAccess | Mode::Developer)
    }

    fn tools_count(&self) -> String {
        let on = self.tools_here().filter(|tool| self.is_on(tool)).count();
        format!("{on} of {} on", self.tools_here().count())
    }

    /// The tools there are. Those of a module come with it.
    fn tools_here(&self) -> impl Iterator<Item = &'static Tool> {
        TOOLS
            .iter()
            .filter(|tool| !tool.module || self.book.has_module(tool.id))
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let data = self.data.edit();
        data.mode = mode;
        data.switched.clear();
        self.asked = None;
        cx.notify();
    }

    // Lists

    fn toggle(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == Some(key) {
            self.close_open(window, cx);
            return;
        }
        self.typing = None;
        self.refused = None;
        self.from = window.focused(cx);
        self.open = Some(key);
        if let Key::Setting(id) = key
            && self.is_long(id, window, cx)
        {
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
        let (label, example, text) = self.typed(key);
        let secret = matches!(
            key,
            Key::Provider(_) | Key::NewProvider(_) | Key::HuggingFace
        );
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

    fn is_typing(&self, key: Key) -> Option<&Entity<Field>> {
        self.typing
            .as_ref()
            .filter(|typing| typing.key == key)
            .map(|typing| &typing.field)
    }

    /// Takes what was typed. When it does not fit and Enter was pressed, the field
    /// stays and says why.
    fn commit(&mut self, entered: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typing) = &self.typing else { return };
        let key = typing.key;
        let text = typing.field.read(cx).text().trim().to_owned();
        // A key is only taken when it is confirmed.
        let secret = matches!(
            key,
            Key::Provider(_) | Key::NewProvider(_) | Key::HuggingFace
        );
        let taken = if secret && !entered {
            Ok(())
        } else {
            self.accept(key, &text, cx)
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
                self.pick(cx);
            }
            Drag::Hue(area) => {
                self.hsv.0 = ((at.x - area.left()) / area.size.width).clamp(0., 0.999);
                self.pick(cx);
            }
        }
    }

    // Drawing

    fn sidebar(&self, full: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let finding = !self.find.read(cx).text().is_empty();
        div()
            .flex_none()
            .when(full, |list| list.w_full())
            .when(!full, |list| {
                list.w(look.sidebar_width)
                    .border_r_1()
                    .border_color(look.line)
            })
            .h_full()
            .flex()
            .flex_col()
            .bg(look.sidebar)
            .child(
                div()
                    .h(px(48.))
                    .pl(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        icon_button("leave", "arrow-left", "Back to the chat", cx)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Close))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(look.size(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .when(full, |bar| bar.child(window_buttons(window, cx))),
            )
            .child(
                // Lines up with the pages below it.
                div().px(px(8.)).pt(px(4.)).pb(look.space(10.)).child(
                    input(&look)
                        .px(px(8.))
                        .gap(px(11.))
                        .child(icon("search", look.text_3))
                        .child(div().flex_1().min_w_0().child(self.find.clone()))
                        .when(finding, |row| {
                            row.child(
                                icon_button("clear-find", "x", "Clear", cx)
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
                    .named("Settings")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .children(
                        Place::PAGES
                            .into_iter()
                            .filter(|page| self.book.has_place(*page))
                            .map(|page| {
                                let chosen = !finding && !full && self.place.page() == page;
                                let (hover, pressed) = (look.hover, look.pressed);
                                let focus = look.accent_ink;
                                div()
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
                                    .when(chosen, |row| row.bg(pressed))
                                    .when(!chosen, |row| row.hover(move |style| style.bg(hover)))
                                    .focus_visible(move |style| {
                                        style.border_1().border_color(focus)
                                    })
                                    .child(icon(
                                        page_icon(page),
                                        if chosen { look.text } else { look.text_2 },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_color(if chosen {
                                                look.text
                                            } else {
                                                look.text_2
                                            })
                                            .child(page.label()),
                                    )
                                    .when(full, |row| {
                                        row.child(icon_at("chevron-right", px(14.), look.text_3))
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.show(page, window, cx)
                                    }))
                            }),
                    ),
            )
    }

    fn title(&self) -> SharedString {
        match self.place {
            Place::Provider => self
                .data
                .providers
                .get(self.provider)
                .map_or("Provider", |provider| provider.name)
                .into(),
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
            Place::Models => self.models(cx),
            Place::Provider => self.provider(cx),
            Place::AddProvider => self.add_provider(cx),
            Place::LocalModels => self.local_models(cx),
            Place::Agent => self.agent(cx),
            Place::Instructions => self.instructions(cx),
            Place::Memory => self.memory(cx),
            Place::Corrections => self.corrections(cx),
            Place::Checks => self.checks(cx),
            Place::Voice | Place::ToolLimits => self.groups(self.place, cx),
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
        for (ix, provider) in self.data.providers.iter().enumerate() {
            let name = provider.name.to_lowercase();
            if name.starts_with(&text.trim().to_lowercase()) {
                pages.push(self.provider_row(ix, provider, cx));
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
            "Search the Marketplace".into(),
            None,
            cx,
            move |_, _, cx| cx.emit(SettingsEvent::Market(At::Search(text.clone()))),
        );
        let title = match count {
            0 => "Nothing found".into(),
            1 => "1 result".into(),
            many => format!("{many} results").into(),
        };
        let mut body = Vec::new();
        if !pages.is_empty() {
            body.push(self.section("", pages, cx));
        }
        for (place, rows) in places {
            let open = self.quiet(
                format!("to {}", place.label()),
                "Open page",
                cx,
                move |this, window, cx| this.show(place, window, cx),
            );
            body.push(self.section_with(place.label(), Some(open), rows, cx));
        }
        body.push(self.section("", vec![more], cx));
        (title, body)
    }

    fn main(&self, small: bool, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            (parent.map_or("Settings", Place::label), None)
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
            .when(!small || !finding, |page| {
                page.child(
                    div()
                        .flex_none()
                        .h(px(48.))
                        .pl(px(9.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .window_control_area(WindowControlArea::Drag)
                        .when(small, |row| {
                            row.child(
                                icon_button(
                                    "to-list",
                                    "arrow-left",
                                    format!("Back to {leads}"),
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx))),
                            )
                            .child(
                                div()
                                    .text_size(look.size(13.5))
                                    .text_color(look.text_2)
                                    .child(leads),
                            )
                        })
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
                                        .named(format!("Back to {}", parent.label()))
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
                                            "Use defaults",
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
        let small = narrow(window);
        let finding = !self.find.read(cx).text().is_empty();
        let full = small && self.list && !finding;
        div()
            .id("settings")
            .key_context("Settings")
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
                if full {
                    row.child(self.sidebar(true, window, cx))
                } else if small && finding {
                    // The search stays above what it finds.
                    row.flex_col()
                        .child(
                            div()
                                .flex_none()
                                .h(px(104.))
                                .overflow_hidden()
                                .child(self.sidebar(true, window, cx)),
                        )
                        .child(self.main(true, window, cx))
                } else {
                    row.when(!small, |row| row.child(self.sidebar(false, window, cx)))
                        .child(self.main(small, window, cx))
                }
            })
    }
}
