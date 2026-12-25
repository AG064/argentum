// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window: sidebar, conversation or start page, message box and questions.

use std::time::{Duration, Instant};

use argentum_view::{
    domain::UiPreferences,
    market::Shelf,
    settings::{Place, Unit},
    turn::{Change, Outcome, Turn},
};
use gpui::{
    Anchor, AnimationExt, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable,
    FontWeight, IntoElement, KeyBinding, MouseButton, Render, Role, SharedString, Stateful,
    Subscription, Task, Window, WindowControlArea, actions, anchored, deferred, div, point,
    prelude::*, px, relative, rems,
};

use crate::{
    chat::{Chat, ChatEvent},
    field::{Field, FieldEvent},
    icons::{icon, icon_alone, icon_at, logo},
    kit::{Named, Segments, bar, chip, dot, floating, icon_button, live_dot, ring, segments, tip},
    market::{self, At, Market, MarketEvent},
    sample,
    settings::{Settings, SettingsEvent},
    theme::{arrive, theme, trust},
};

actions!(
    window,
    [
        NewChat,
        ToggleSidebar,
        StopRun,
        NextControl,
        PreviousControl,
        OpenSettings
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("escape", StopRun, None),
        KeyBinding::new("tab", NextControl, None),
        KeyBinding::new("shift-tab", PreviousControl, None),
    ]);
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Quiet,
    Live,
    NeedsYou,
}

pub struct Session {
    pub title: &'static str,
    pub group: &'static str,
    pub when: &'static str,
    pub state: State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Open {
    Models,
    Always,
}

pub struct Question {
    pub command: SharedString,
    pub folder: SharedString,
    pub network: bool,
}

const LEVELS: [&str; 5] = ["Off", "Low", "Medium", "High", "Max"];
/// The stored words for the levels, in the same order.
const LEVEL_IDS: [&str; 5] = ["off", "low", "medium", "high", "max"];

/// What the button of a message takes back.
#[derive(Clone, Copy)]
enum Undo {
    Settings,
    Shelf,
    /// A change of the look, by its place among the changes.
    Look(usize),
}

struct Toast {
    text: SharedString,
    undo: Option<Undo>,
}

pub struct Shell {
    focus: FocusHandle,
    chat: Entity<Chat>,
    field: Entity<Field>,
    sessions: Vec<Session>,
    active: Option<usize>,
    project: SharedString,
    sidebar: bool,
    /// In a small window the sidebar opens over the conversation.
    drawer: bool,
    pub open: Option<Open>,
    settings: Entity<Settings>,
    /// The settings fill the window instead of the chat.
    in_settings: bool,
    shelf: Entity<Shelf>,
    market: Entity<Market>,
    /// The Marketplace stands where the chat does.
    in_market: bool,
    /// What "Always allow" covers, and where.
    any: bool,
    place: usize,
    question: Option<Question>,
    playing: Option<Task<()>>,
    started: Option<Instant>,
    toast: Option<Toast>,
    toast_ends: Option<Task<()>>,
    _watch: [Subscription; 6],
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(look: UiPreferences, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let chat = cx.new(Chat::new);
        let shelf = cx.new(|_| market::shelf());
        let settings = cx.new(|cx| Settings::new(look, shelf.clone(), window, cx));
        let market = cx.new(|cx| Market::new(shelf.clone(), window, cx));
        let field = cx.new(|cx| Field::new("Message", "Message Argentum", 9, cx));
        let watch = [
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                FieldEvent::Submitted => this.send(window, cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&chat, |this, _, event, cx| match event {
                ChatEvent::Said(text) => this.say(text.clone(), None, cx),
            }),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event, window, cx| match event {
                    SettingsEvent::Close => this.leave_settings(window, cx),
                    SettingsEvent::Said(text, undo) => {
                        this.say(text.clone(), undo.then_some(Undo::Settings), cx)
                    }
                    SettingsEvent::Removed(text) => this.say(text.clone(), Some(Undo::Shelf), cx),
                    SettingsEvent::Market(at) => this.show_market(at.clone(), window, cx),
                },
            ),
            cx.subscribe_in(&market, window, |this, _, event, window, cx| {
                this.market_says(event, window, cx)
            }),
            cx.observe(&settings, |this, _, cx| this.follow(cx)),
            // A button that is gone after it was pressed takes the keyboard with it.
            cx.on_focus_lost(window, |this, window, cx| {
                let handle = this.place_focus(cx);
                window.focus(&handle, cx);
            }),
        ];
        window.focus(&field.focus_handle(cx), cx);
        let session = |title, group, when, state| Session {
            title,
            group,
            when,
            state,
        };
        let mut shell = Self {
            focus: cx.focus_handle(),
            chat,
            field,
            sessions: vec![
                session("Release checklist", "Pinned", "2 h", State::Quiet),
                session("Slow session import", "Today", "Now", State::Quiet),
                session(
                    "Retry for the provider check",
                    "Today",
                    "12 min",
                    State::NeedsYou,
                ),
                session("Release notes for 0.1.10", "Today", "3 h", State::Quiet),
                session(
                    "Why does clippy flag this",
                    "Yesterday",
                    "1 d",
                    State::Quiet,
                ),
                session("Voice chunk timing", "Last week", "5 d", State::Quiet),
                session("Phone pairing over Wi-Fi", "Last week", "6 d", State::Quiet),
            ],
            active: None,
            project: "argentum".into(),
            sidebar: true,
            drawer: false,
            open: None,
            settings,
            in_settings: false,
            shelf,
            market,
            in_market: false,
            any: false,
            place: 2,
            question: None,
            playing: None,
            started: None,
            toast: None,
            toast_ends: None,
            _watch: watch,
        };
        shell.follow(cx);
        shell
    }

    /// Tells the other parts what the settings say.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let book = self.settings.read(cx).book();
        let (worn, speaks) = (book.theme_name(), book.has_module("module.read-aloud"));
        self.market
            .update(cx, |market, cx| market.set_worn(worn, cx));
        self.chat.update(cx, |chat, cx| chat.set_speaks(speaks, cx));
        cx.notify();
    }

    pub fn show_market(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.in_settings = false;
        self.in_market = true;
        self.open = None;
        self.drawer = false;
        self.market
            .update(cx, |market, cx| market.open(at, window, cx));
        cx.notify();
    }

    fn market_says(&mut self, event: &MarketEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            MarketEvent::Close => {
                self.in_market = false;
                window.focus(&self.field.focus_handle(cx), cx);
                cx.notify();
            }
            MarketEvent::Said(text) => self.say(text.clone(), None, cx),
            MarketEvent::Removed(text) => self.say(text.clone(), Some(Undo::Shelf), cx),
            MarketEvent::Wear(name) => {
                let worn = self
                    .settings
                    .update(cx, |settings, cx| settings.wear(name, cx));
                match worn {
                    Some(ix) => {
                        self.say(format!("{name} is in use").into(), Some(Undo::Look(ix)), cx)
                    }
                    None => self.say(format!("{name} cannot be used").into(), None, cx),
                }
            }
            MarketEvent::Settings(place) => self.show_settings(Some(*place), window, cx),
            MarketEvent::Chat(model) => {
                self.choose("models.chat", model, cx);
                self.show_home(cx);
                window.focus(&self.field.focus_handle(cx), cx);
            }
            MarketEvent::SearchAddress(address) => self.settings.update(cx, |settings, cx| {
                settings.set_search_address(address.clone(), cx)
            }),
        }
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn market(&self) -> &Entity<Market> {
        &self.market
    }

    #[cfg(test)]
    pub fn shelf(&self) -> &Entity<Shelf> {
        &self.shelf
    }

    /// What is here is as it was when the window opened.
    #[cfg(feature = "pictures")]
    pub fn start_over(&mut self, cx: &mut Context<Self>) {
        self.shelf.update(cx, |shelf, cx| {
            *shelf = market::shelf();
            cx.notify();
        });
        self.toast = None;
    }

    #[cfg(test)]
    pub fn is_in_market(&self) -> bool {
        self.in_market && !self.in_settings
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn chat(&self) -> &Entity<Chat> {
        &self.chat
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn field(&self) -> &Entity<Field> {
        &self.field
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn settings(&self) -> &Entity<Settings> {
        &self.settings
    }

    #[cfg(test)]
    pub fn is_in_settings(&self) -> bool {
        self.in_settings
    }

    /// Opens the settings, at a page or as they were left.
    pub fn show_settings(
        &mut self,
        place: Option<Place>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.in_settings = true;
        self.open = None;
        self.drawer = false;
        self.settings.update(cx, |settings, cx| match place {
            Some(place) => settings.show(place, window, cx),
            None => {
                settings.show_list(cx);
                window.focus(&settings.focus_handle(cx), cx);
            }
        });
        cx.notify();
    }

    pub fn leave_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_settings = false;
        let handle = self.place_focus(cx);
        window.focus(&handle, cx);
        cx.notify();
    }

    /// What has the keyboard when nothing else does.
    fn place_focus(&self, cx: &App) -> FocusHandle {
        if self.in_settings {
            self.settings.focus_handle(cx)
        } else if self.in_market {
            self.market.focus_handle(cx)
        } else {
            self.field.focus_handle(cx)
        }
    }

    fn model(&self, cx: &App) -> SharedString {
        let chosen = self.settings.read(cx).book().get("models.chat");
        chosen.word().to_owned().into()
    }

    fn level(&self, cx: &App) -> usize {
        let chosen = self.settings.read(cx).book().get("models.thinking");
        LEVEL_IDS
            .iter()
            .position(|level| *level == chosen.word())
            .unwrap_or(0)
    }

    fn is_shown(&self, part: &str, cx: &App) -> bool {
        self.settings.read(cx).book().get(part).on()
    }

    fn choose(&mut self, id: &'static str, word: &str, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |settings, cx| settings.choose_word(id, word, cx));
    }

    pub fn show_session(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.in_market = false;
        self.active = Some(ix);
        self.drawer = false;
        self.playing = None;
        self.question = None;
        self.open = None;
        let turns = if ix == 1 {
            let (mut turn, changes) = sample::second();
            changes.into_iter().for_each(|change| turn.apply(change));
            vec![sample::first(), turn]
        } else {
            vec![sample::first()]
        };
        let model = self.model(cx);
        self.chat
            .update(cx, |chat, cx| chat.show(turns, &model, cx));
        cx.notify();
    }

    pub fn show_home(&mut self, cx: &mut Context<Self>) {
        self.in_market = false;
        self.active = None;
        self.drawer = false;
        self.playing = None;
        self.question = None;
        self.open = None;
        cx.notify();
    }

    /// Stops the sample at a question about a command.
    #[cfg(any(test, feature = "pictures"))]
    pub fn show_question(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        self.drawer = false;
        self.active = Some(1);
        self.sessions[1].state = State::NeedsYou;
        let (mut turn, changes) = sample::second();
        for change in changes.into_iter().take(sample::AT_QUESTION) {
            turn.apply(change);
        }
        turn.apply(Change::Waiting(true));
        let model = self.model(cx);
        self.chat.update(cx, |chat, cx| {
            chat.show(vec![sample::first(), turn], &model, cx)
        });
        self.ask(cx);
    }

    /// Stops the sample while its command runs.
    #[cfg(any(test, feature = "pictures"))]
    pub fn show_live(&mut self, cx: &mut Context<Self>) {
        self.show_question(cx);
        self.question = None;
        self.sessions[1].state = State::Live;
        self.chat.update(cx, |chat, cx| {
            chat.apply(Change::Waiting(false), cx);
            let changes = sample::second().1;
            let from = sample::AT_QUESTION;
            for change in changes.into_iter().skip(from).take(4) {
                chat.apply(change, cx);
            }
        });
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        self.question = Some(Question {
            command: "cargo test -p argentum-store import".into(),
            folder: "A:\\projects\\argentum".into(),
            network: false,
        });
        cx.notify();
    }

    #[cfg(test)]
    pub fn asks(&self) -> bool {
        self.question.is_some()
    }

    pub fn answer(&mut self, allowed: bool, cx: &mut Context<Self>) {
        self.question = None;
        self.open = None;
        if let Some(ix) = self.active {
            self.sessions[ix].state = State::Live;
        }
        self.chat.update(cx, |chat, cx| {
            chat.apply(Change::Waiting(false), cx);
        });
        if allowed {
            self.play(sample::AT_QUESTION, cx);
        } else {
            self.stop(cx);
        }
        cx.notify();
    }

    fn say(&mut self, text: SharedString, undo: Option<Undo>, cx: &mut Context<Self>) {
        self.toast = Some(Toast { text, undo });
        // Long enough to read it and reach the button.
        let shown = Duration::from_millis(if undo.is_some() { 7000 } else { 2200 });
        self.toast_ends = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(shown).await;
            this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    pub fn live(&self, cx: &App) -> bool {
        self.active.is_some() && self.chat.read(cx).turns().last().is_some_and(Turn::is_live)
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.field.read(cx).text().trim().is_empty() || self.live(cx) {
            return;
        }
        let known = self.settings.read(cx).usable(cx);
        if !known.iter().any(|one| one.name == self.model(cx)) {
            // Never another model than the one that was chosen.
            self.open = Some(Open::Models);
            return cx.notify();
        }
        let text = self.field.update(cx, |field, cx| field.take(window, cx));
        let model = self.model(cx);
        if self.active.is_none() {
            self.active = Some(1);
            self.chat
                .update(cx, |chat, cx| chat.show(vec![], &model, cx));
        }
        self.chat.update(cx, |chat, cx| {
            chat.begin(Turn::new(text.trim().to_owned()), &model, cx)
        });
        if let Some(ix) = self.active {
            self.sessions[ix].state = State::Live;
        }
        self.started = Some(Instant::now());
        self.play(0, cx);
        cx.notify();
    }

    /// Plays the sample from one event on, with the pauses a model has.
    fn play(&mut self, from: usize, cx: &mut Context<Self>) {
        let changes = sample::second().1;
        self.playing = Some(cx.spawn(async move |this, cx| {
            for (ix, change) in changes.into_iter().enumerate().skip(from) {
                let pause = match &change {
                    Change::Think(..) | Change::CallOutput(..) => 650,
                    Change::Say(..) => 260,
                    Change::CallEnded { .. } => 480,
                    _ => 90,
                };
                cx.background_executor()
                    .timer(Duration::from_millis(pause))
                    .await;
                let asks = ix == sample::AT_QUESTION && from != sample::AT_QUESTION;
                let ends = matches!(change, Change::Ended(..));
                let next = this.update(cx, |this, cx| {
                    if asks {
                        this.chat
                            .update(cx, |chat, cx| chat.apply(Change::Waiting(true), cx));
                        if let Some(active) = this.active {
                            this.sessions[active].state = State::NeedsYou;
                        }
                        this.ask(cx);
                        return;
                    }
                    this.chat.update(cx, |chat, cx| chat.apply(change, cx));
                    if ends && let Some(active) = this.active {
                        this.sessions[active].state = State::Quiet;
                        cx.notify();
                    }
                });
                if asks || next.is_err() {
                    return;
                }
            }
        }));
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.playing = None;
        self.question = None;
        let seconds = self
            .started
            .map_or(38, |started| started.elapsed().as_secs() as u32);
        self.chat.update(cx, |chat, cx| {
            chat.apply(Change::Ended(Outcome::Stopped, seconds), cx)
        });
        if let Some(ix) = self.active {
            self.sessions[ix].state = State::Quiet;
        }
        cx.notify();
    }

    pub fn show_sidebar(&mut self, shown: bool, window: &Window) {
        if narrow(window) {
            self.drawer = shown;
        } else {
            self.sidebar = shown;
        }
    }

    fn toggle(&mut self, open: Open, cx: &mut Context<Self>) {
        self.open = (self.open != Some(open)).then_some(open);
        cx.notify();
    }

    // Sidebar

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let mut list = div()
            .id("sessions")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(8.))
            .pb(px(12.));
        let mut group = "";
        let shown = self.is_shown("shown.sessions", cx);
        for (ix, session) in self.sessions.iter().enumerate().filter(|_| shown) {
            if session.group != group {
                group = session.group;
                list = list.child(
                    div()
                        .pt(look.space(18.))
                        .pb(look.space(5.))
                        .px(px(9.))
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .child(group),
                );
            }
            list = list.child(self.session(ix, session, cx));
        }
        div()
            .flex_none()
            .w(look.sidebar_width)
            .h_full()
            .flex()
            .flex_col()
            .bg(look.sidebar)
            .border_r_1()
            .border_color(look.line)
            .child(
                div()
                    .h(px(48.))
                    .pl(px(16.))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(logo(px(22.)))
                    .child(
                        div()
                            .flex_1()
                            .text_size(look.size(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Argentum"),
                    )
                    .child(
                        icon_button("hide", "panel-left", "Hide sidebar", cx).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.show_sidebar(false, window);
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(self.project(cx))
            .child(
                div()
                    .px(px(8.))
                    .pt(look.space(8.))
                    .flex()
                    .flex_col()
                    .child(
                        self.entry("new", "square-pen", "New chat", Some("Ctrl N"), cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_home(cx);
                                window.focus(&this.field.focus_handle(cx), cx);
                            })),
                    )
                    .when(self.is_shown("shown.command-palette", cx), |list| {
                        list.child(self.entry("search", "search", "Search", Some("Ctrl K"), cx))
                    })
                    .child(
                        self.entry("market", "boxes", "Marketplace", None, cx)
                            .aria_selected(self.in_market)
                            .when(self.in_market, |entry| entry.bg(look.pressed))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_market(At::Home, window, cx);
                            })),
                    ),
            )
            .child(list)
            .child(
                div()
                    .px(px(8.))
                    .py(look.space(8.))
                    .border_t_1()
                    .border_color(look.line)
                    .child(self.budget(cx))
                    .child(
                        self.entry("settings", "settings", "Settings", Some("Ctrl ,"), cx)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.show_settings(None, window, cx);
                            })),
                    ),
            )
    }

    fn project(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx);
        let hover = look.raised;
        div().px(px(10.)).pt(px(4.)).child(
            div()
                .id("project")
                .role(Role::Button)
                .named(format!("Project {}", self.project))
                .tab_index(0)
                .flex()
                .items_center()
                .gap(px(11.))
                .px(px(11.))
                .py(look.space(8.))
                .rounded(look.round(10.))
                .bg(look.surface)
                .border_1()
                .border_color(look.line)
                .shadow(vec![look.edge()])
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(icon("folder", look.silver))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(look.size(13.5))
                                .line_height(relative(1.3))
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.project.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .text_size(look.size(12.))
                                .line_height(relative(1.4))
                                .text_color(look.text_3)
                                .child(icon_at("git-branch", px(12.), look.text_3))
                                .child("main, 3 changed"),
                        ),
                )
                .child(icon_at("chevron-down", px(14.), look.text_3)),
        )
    }

    fn entry(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        keys: Option<&'static str>,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, pressed) = (look.hover, look.pressed);
        div()
            .id(id)
            .group("entry")
            .role(Role::Button)
            .named(label)
            .tab_index(0)
            .h(look.space(34.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(11.))
            .rounded(look.round(8.))
            .text_size(look.size(13.5))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(pressed))
            .child(icon(name, look.text_2))
            .child(div().flex_1().child(label))
            .children(keys.map(|keys| {
                div()
                    .invisible()
                    .group_hover("entry", |style| style.visible())
                    .text_size(look.size(11.5))
                    .text_color(look.text_3)
                    .child(keys)
            }))
    }

    fn session(&self, ix: usize, session: &Session, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx);
        let active = self.active == Some(ix) && !self.in_market;
        let hover = look.hover;
        div()
            .id(("session", ix))
            .role(Role::Button)
            .named(session.title)
            .aria_selected(active)
            .tab_index(0)
            .h(look.space(33.))
            .pl(px(9.))
            .pr(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(look.round(8.))
            .text_size(look.size(13.5))
            .text_color(if active { look.text } else { look.text_2 })
            .cursor_pointer()
            .when(active, |row| row.bg(look.pressed))
            .when(!active, |row| row.hover(move |style| style.bg(hover)))
            .child(div().flex_1().min_w_0().truncate().child(session.title))
            .child(match session.state {
                State::Live => live_dot(("dot", ix), cx).into_any_element(),
                State::NeedsYou => dot(look.warn).into_any_element(),
                State::Quiet => div()
                    .pr(px(3.))
                    .text_size(look.size(11.5))
                    .text_color(look.text_3)
                    .child(session.when)
                    .into_any_element(),
            })
            .on_click(cx.listener(move |this, _, _, cx| this.show_session(ix, cx)))
    }

    /// What this month used, next to its limit.
    fn budget(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx);
        let hover = look.hover;
        let (used, limit) = self.settings.read(cx).this_month();
        let short = |tokens: i64| {
            let shown = Unit::Tokens.show(tokens);
            shown.replace(" million", "M")
        };
        let of = limit.map(|limit| format!("of {}", short(limit)));
        div()
            .id("budget")
            .role(Role::Button)
            .named(format!(
                "December, {} tokens {}",
                short(used),
                of.clone().unwrap_or_default()
            ))
            .tab_index(0)
            .px(px(9.))
            .py(look.space(8.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(
                div()
                    .pb(px(7.))
                    .flex()
                    .justify_between()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child("December")
                    .child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .child(div().text_color(look.text_2).child(short(used)))
                            .children(of),
                    ),
            )
            .children(
                limit.map(|limit| bar(used as f32 / limit as f32, look.silver, look.line_strong)),
            )
            .on_click(cx.listener(|this, _, window, cx| {
                this.show_settings(Some(Place::Usage), window, cx);
            }))
    }

    // Main

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let active = self.active.filter(|_| !self.in_market);
        let title = active.map(|ix| self.sessions[ix].title);
        div()
            .flex_none()
            .h(px(48.))
            .pl(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .window_control_area(WindowControlArea::Drag)
            .when(!self.sidebar || narrow(window), |row| {
                row.child(
                    icon_button("show", "panel-left", "Show sidebar", cx).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.show_sidebar(true, window);
                            cx.notify();
                        },
                    )),
                )
            })
            .children(title.map(|title| {
                div()
                    .pl(px(6.))
                    .min_w_0()
                    .truncate()
                    .text_size(look.size(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(title)
            }))
            .child(div().flex_1())
            .when(active.is_some(), |row| {
                row.child(icon_button("more", "ellipsis", "More", cx))
                    .child(icon_button("panel", "panel-right", "Show side panel", cx))
            })
            .child(window_buttons(window, cx))
    }

    fn home(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let waiting: Vec<_> = self
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, session)| session.state == State::NeedsYou || session.group == "Today")
            .take(3)
            .collect();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(px(24.))
            .pb(px(56.))
            .child(logo(px(92.)))
            .child(
                div()
                    .pt(look.space(20.))
                    .pb(look.space(26.))
                    .font_family(look.display.clone())
                    .text_size(look.size(30.))
                    .line_height(relative(1.2))
                    .font_weight(FontWeight(350.))
                    .text_color(look.text)
                    .child(format!("What should we do in {}?", self.project)),
            )
            .child(self.composer(cx))
            .child(
                div()
                    .w_full()
                    .max_w(look.chat_width)
                    .pt(look.space(18.))
                    .flex()
                    .flex_col()
                    .children(waiting.into_iter().map(|(ix, session)| {
                        let hover = look.hover;
                        let needs = session.state == State::NeedsYou;
                        div()
                            .id(("recent", ix))
                            .role(Role::Button)
                            .named(session.title)
                            .tab_index(0)
                            .h(look.space(38.))
                            .px(px(12.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .rounded(look.round(9.))
                            .text_size(look.size(13.5))
                            .text_color(look.text_2)
                            .cursor_pointer()
                            .hover(move |style| style.bg(hover))
                            .child(if needs {
                                dot(look.warn).into_any_element()
                            } else {
                                icon("message-circle", look.text_3).into_any_element()
                            })
                            .child(div().flex_1().min_w_0().truncate().child(session.title))
                            .child(
                                div()
                                    .text_size(look.size(12.5))
                                    .text_color(if needs { look.warn } else { look.text_3 })
                                    .child(if needs { "Needs you" } else { session.when }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| this.show_session(ix, cx)))
                    })),
            )
    }

    fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let live = self.live(cx);
        let ready = !self.field.read(cx).text().trim().is_empty();
        let send = div()
            .id("send")
            .role(Role::Button)
            .named(if live { "Stop" } else { "Send" })
            .tab_index(0)
            .flex_none()
            .size(look.space(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(look.round(10.));
        let send = if live {
            let hover = look.accent_hover;
            send.bg(look.accent)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(div().size(px(11.)).rounded(px(3.)).bg(look.accent_text))
                .tooltip(tip("Stop"))
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else if ready {
            send.bg(look.text)
                .cursor_pointer()
                .hover(|style| style.opacity(0.88))
                .child(icon_alone("send", px(18.), look.canvas))
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        } else {
            send.bg(look.pressed)
                .child(icon_alone("send", px(18.), look.text_3))
        };
        let chosen = self.model(cx);
        let usable = self.settings.read(cx).usable(cx);
        let mark = usable.iter().find(|one| one.name == chosen);
        let mark = mark.map(|one| one.mark);
        let model = if mark.is_some() {
            chosen
        } else {
            "Choose a model".into()
        };
        let listens = self
            .settings
            .read(cx)
            .book()
            .has_module("module.voice-input");
        let level = self.level(cx);
        let mode = self.settings.read(cx).mode().label();
        let ring_shown = self.active.is_some() && self.is_shown("shown.context-meter", cx);
        div()
            .w_full()
            .max_w(look.chat_width)
            .rounded(look.round(16.))
            .bg(look.metal(look.surface))
            .border_1()
            .border_color(look.line_strong)
            .shadow(look.floating())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.field.focus_handle(cx), cx);
                }),
            )
            .child(
                div()
                    .px(px(17.))
                    .pt(look.space(14.))
                    .pb(look.space(8.))
                    .text_size(look.size(14.5))
                    .line_height(relative(1.55))
                    .child(self.field.clone()),
            )
            .child(
                div()
                    .px(px(8.))
                    .pb(look.space(8.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(icon_button("add", "plus", "Add files or context", cx))
                    .child(
                        div()
                            .relative()
                            .child(
                                chip(
                                    "model",
                                    mark,
                                    model,
                                    (level > 0).then_some(LEVELS[level]),
                                    true,
                                    cx,
                                )
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.toggle(Open::Models, cx)),
                                ),
                            )
                            .when(self.open == Some(Open::Models), |slot| {
                                slot.child(self.above(self.models(cx)))
                            }),
                    )
                    .child(
                        chip("mode", Some("shield-check"), mode, None, false, cx).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.show_settings(Some(Place::Permissions), window, cx);
                            }),
                        ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("context")
                            .role(Role::Meter)
                            .named("Context")
                            .aria_numeric_value(31.)
                            .size(look.space(30.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .tooltip(tip("31k of 128k tokens"))
                            .when(ring_shown, |slot| slot.child(ring(0.24, px(17.), cx))),
                    )
                    .when(listens, |row| {
                        row.child(icon_button("speak", "mic", "Speak", cx))
                    })
                    .child(div().w(px(4.)))
                    .child(send),
            )
    }

    /// Something that opens above its button.
    fn above(&self, panel: impl IntoElement) -> impl IntoElement {
        deferred(
            div().absolute().bottom(relative(1.)).left_0().child(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .offset(point(px(0.), px(-8.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel),
            ),
        )
        .with_priority(2)
    }

    fn models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let mut body = div()
            .id("models")
            .w(px(340.))
            .p(px(6.))
            .text_size(look.size(13.5));
        let (now, level) = (self.model(cx), self.level(cx));
        let mut place = SharedString::default();
        for (ix, one) in self.settings.read(cx).usable(cx).into_iter().enumerate() {
            if one.place != place {
                place = one.place;
                body = body.child(
                    div()
                        .px(px(9.))
                        .pt(look.space(if ix == 0 { 6. } else { 12. }))
                        .pb(look.space(4.))
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .child(place.clone()),
                );
            }
            let hover = look.hover;
            let chosen = one.name == now;
            let model = one.name.clone();
            body = body.child(
                div()
                    .id(("model", ix))
                    .role(Role::MenuItemRadio)
                    .named(one.name.clone())
                    .aria_selected(chosen)
                    .tab_index(0)
                    .h(look.space(36.))
                    .px(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(look.round(8.))
                    .cursor_pointer()
                    .when(chosen, |row| row.bg(look.hover))
                    .hover(move |style| style.bg(hover))
                    .child(icon(one.mark, look.text_2))
                    .child(div().flex_1().child(one.name))
                    .child(if chosen {
                        icon("check", look.text).into_any_element()
                    } else {
                        div()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(one.note)
                            .into_any_element()
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose("models.chat", &model, cx);
                        this.open = None;
                        cx.notify();
                    })),
            );
        }
        let levels = div()
            .mt(look.space(8.))
            .pt(look.space(9.))
            .pb(look.space(3.))
            .px(px(9.))
            .border_t_1()
            .border_color(look.line)
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().flex_1().text_color(look.text_2).child("Thinking"))
            .child(segments(
                "level",
                &LEVELS,
                level,
                &Segments::of(&look),
                cx.listener(|this, ix: &usize, _, cx| {
                    this.choose("models.thinking", LEVEL_IDS[*ix], cx);
                }),
            ));
        let body = div()
            .child(body.child(levels))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.open = None;
                cx.notify();
            }));
        floating("models-open", body, cx)
    }

    // Question

    fn question(&self, question: &Question, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let trust = trust::colors();
        let (hover, line) = (trust.other_hover, trust.line);
        let network = if question.network {
            "Network"
        } else {
            "No network"
        };
        let plain = |id: &'static str, label: &'static str| {
            let yes = id == "once";
            div()
                .id(id)
                .role(Role::Button)
                .named(label)
                .tab_index(0)
                .h(px(34.))
                .px(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .bg(if yes { trust.yes } else { trust.other })
                .text_color(if yes { trust.yes_text } else { trust.text })
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |style| {
                    if yes {
                        style.opacity(0.9)
                    } else {
                        style.bg(hover)
                    }
                })
        };
        div()
            .id("question")
            .role(Role::AlertDialog)
            .named("Run this command?")
            .w_full()
            .max_w(look.chat_width)
            .p(px(16.))
            .rounded(px(14.))
            .bg(trust.surface)
            .border_1()
            .border_color(line)
            .shadow(look.floating())
            .text_size(px(13.5))
            .text_color(trust.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_at("shield-check", px(18.), trust.mark))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Run this command?"),
                    ),
            )
            .child(
                div()
                    .id("command")
                    .role(Role::Label)
                    .aria_value(question.command.clone())
                    .mt(px(12.))
                    .px(px(13.))
                    .py(px(11.))
                    .rounded(px(9.))
                    .bg(trust.code)
                    .font_family(look.mono.clone())
                    .font_weight(look.mono_weight)
                    .text_size(px(13.))
                    .child(question.command.clone()),
            )
            .child(
                div()
                    .pt(px(11.))
                    .flex()
                    .flex_wrap()
                    .gap(px(16.))
                    .text_color(trust.text_2)
                    .child(
                        div()
                            .id("folder")
                            .role(Role::Label)
                            .aria_value(format!("In {}", question.folder))
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon_at("folder", px(15.), trust.text_2))
                            .child(question.folder.clone()),
                    )
                    .child(
                        div()
                            .id("network")
                            .role(Role::Label)
                            .aria_value(network)
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(icon_at("globe", px(15.), trust.text_2))
                            .child(network),
                    ),
            )
            .child(
                div()
                    .pt(px(14.))
                    .flex()
                    .gap(px(8.))
                    .child(
                        plain("once", "Allow once")
                            .rounded(px(8.))
                            .child("Allow once")
                            .on_click(cx.listener(|this, _, _, cx| this.answer(true, cx))),
                    )
                    .child(
                        div()
                            .relative()
                            .flex()
                            .gap(px(1.))
                            .child(
                                plain("always", "Always allow")
                                    .rounded_l(px(8.))
                                    .child("Always allow")
                                    .on_click(cx.listener(|this, _, _, cx| this.always(cx))),
                            )
                            .child(
                                plain("scope", "Choose what is always allowed")
                                    .rounded_r(px(8.))
                                    .px(px(9.))
                                    .child(icon_alone("chevron-down", px(14.), trust.text_2))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.toggle(Open::Always, cx)),
                                    ),
                            )
                            .when(self.open == Some(Open::Always), |slot| {
                                slot.child(self.above(self.scope(question, cx)))
                            }),
                    )
                    .child(
                        plain("deny", "Deny")
                            .rounded(px(8.))
                            .child("Deny")
                            .on_click(cx.listener(|this, _, _, cx| this.answer(false, cx))),
                    ),
            )
            .with_animation("asks", arrive(), |card, time| {
                card.opacity(time).mt(px(10. * (1. - time)))
            })
    }

    fn always(&mut self, cx: &mut Context<Self>) {
        let what = if self.any {
            "cargo test"
        } else {
            "This command"
        };
        let place = ["for this run", "in this chat", "in argentum", "everywhere"][self.place];
        self.say(format!("{what} is allowed {place}").into(), None, cx);
        self.answer(true, cx);
    }

    fn scope(&self, question: &Question, cx: &mut Context<Self>) -> impl IntoElement {
        let trust = trust::colors();
        let asks = Segments::asking();
        let (mono, weight) = (theme(cx).mono.clone(), theme(cx).mono_weight);
        let covers: SharedString = if self.any {
            "cargo test \u{2026}".into()
        } else {
            question.command.clone()
        };
        let body = div()
            .w(px(372.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_size(px(13.))
            .child(
                div()
                    .id("covers")
                    .role(Role::Label)
                    .aria_value(covers.clone())
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(8.))
                    .bg(trust.code)
                    .font_family(mono)
                    .font_weight(weight)
                    .child(covers),
            )
            .child(
                segments(
                    "what",
                    &["This command", "Any cargo test"],
                    usize::from(self.any),
                    &asks,
                    cx.listener(|this, ix: &usize, _, cx| {
                        this.any = *ix == 1;
                        cx.notify();
                    }),
                )
                .w_full(),
            )
            .child(
                segments(
                    "where",
                    &["Run", "Chat", "Project", "Everywhere"],
                    self.place,
                    &asks,
                    cx.listener(|this, ix: &usize, _, cx| {
                        this.place = *ix;
                        cx.notify();
                    }),
                )
                .w_full(),
            )
            .child(
                div()
                    .id("allow-scope")
                    .role(Role::Button)
                    .named("Always allow")
                    .tab_index(0)
                    .h(px(34.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(trust.yes)
                    .text_color(trust.yes_text)
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .child(if self.place == 0 {
                        "Allow for this run"
                    } else {
                        "Always allow"
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.always(cx))),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.open = None;
                cx.notify();
            }));
        // The question's own colours, not the theme's.
        div()
            .rounded(px(12.))
            .bg(trust.surface)
            .border_1()
            .border_color(trust.line)
            .shadow(theme(cx).floating())
            .occlude()
            .child(body)
    }

    fn take_back(&mut self, undo: Undo, cx: &mut Context<Self>) {
        match undo {
            Undo::Settings => self
                .settings
                .update(cx, |settings, cx| settings.take_back(cx)),
            Undo::Look(ix) => self
                .settings
                .update(cx, |settings, cx| settings.undo_change(ix, cx)),
            Undo::Shelf => self.shelf.update(cx, |shelf, cx| {
                shelf.take_back();
                cx.notify();
            }),
        }
    }

    fn toast(&self, small: bool, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        let toast = self.toast.as_ref()?;
        // Nothing to undo once the owner changed the same thing again.
        let undo = toast.undo.filter(|undo| match undo {
            Undo::Settings => self.settings.read(cx).can_take_back(),
            Undo::Shelf => self.shelf.read(cx).can_take_back(),
            Undo::Look(ix) => self.settings.read(cx).is_last_change(*ix),
        });
        let body = div()
            .id("toast")
            .role(Role::Status)
            .named(toast.text.clone())
            .pl(px(15.))
            .pr(px(if undo.is_some() { 6. } else { 15. }))
            .h(look.space(38.))
            .flex()
            .items_center()
            .gap(px(12.))
            .text_size(look.size(13.))
            .child(toast.text.clone())
            .when_some(undo, |body, undo| {
                let hover = look.pressed;
                body.child(
                    div()
                        .id("undo")
                        .role(Role::Button)
                        .named("Undo")
                        .tab_index(0)
                        .h(look.space(27.))
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .rounded(look.round(7.))
                        .bg(look.hover)
                        .font_weight(FontWeight::MEDIUM)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .child("Undo")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toast = None;
                            this.take_back(undo, cx);
                            cx.notify();
                        })),
                )
            });
        Some(
            div()
                .absolute()
                .bottom(px(28.))
                // In the middle of the page, not of the window.
                .left(if small || !(self.in_settings || self.sidebar) {
                    px(0.)
                } else {
                    look.sidebar_width
                })
                .right_0()
                .flex()
                .justify_center()
                .child(floating(
                    SharedString::from(format!("toast{}", toast.text)),
                    div().child(body),
                    cx,
                )),
        )
    }

    fn dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_none()
            .w_full()
            .px(px(24.))
            .pb(px(18.))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.))
            .children(
                self.question
                    .as_ref()
                    .map(|question| self.question(question, cx)),
            )
            .child(self.composer(cx))
    }
}

/// Too small to show the sidebar beside the conversation.
pub fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(760.)
}

/// Minimize, maximize and close, drawn by us and handled by Windows, so window
/// snapping keeps working.
pub fn window_buttons(window: &Window, cx: &App) -> Div {
    if !cfg!(windows) {
        return div().w(px(12.));
    }
    let look = theme(cx);
    let one =
        |id: &'static str, name: &'static str, label: &'static str, area, hover: gpui::Hsla| {
            div()
                .id(id)
                .role(Role::Button)
                .named(label)
                .w(px(46.))
                .h(px(48.))
                .flex()
                .items_center()
                .justify_center()
                .window_control_area(area)
                .hover(move |style| style.bg(hover))
                .child(icon_alone(name, px(15.), look.text_2))
        };
    div()
        .flex()
        .pl(px(8.))
        .child(one(
            "min",
            "minus",
            "Minimize",
            WindowControlArea::Min,
            look.hover,
        ))
        .child(if window.is_maximized() {
            one(
                "max",
                "restore",
                "Restore",
                WindowControlArea::Max,
                look.hover,
            )
        } else {
            one(
                "max",
                "maximize",
                "Maximize",
                WindowControlArea::Max,
                look.hover,
            )
        })
        .child(one(
            "close",
            "x",
            "Close",
            WindowControlArea::Close,
            look.accent,
        ))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let live = self.live(cx);
        let hint = match (self.active.is_some(), live) {
            (_, true) => "Add to this run",
            _ => "Message Argentum",
        };
        self.field
            .update(cx, |field, cx| field.set_placeholder(hint, cx));
        let small = narrow(window);
        let main: AnyElement = if self.in_settings {
            div().into_any_element()
        } else if self.in_market {
            self.market.clone().into_any_element()
        } else if self.active.is_none() {
            self.home(cx).into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().child(self.chat.clone()))
                .child(self.dock(cx))
                .into_any_element()
        };
        div()
            .id("argentum")
            .role(Role::Application)
            .named("Argentum")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .bg(look.canvas)
            .text_color(look.text)
            .font_family(look.ui.clone())
            .text_size(look.size(14.))
            .line_height(rems(1.4))
            .on_action(cx.listener(|this, _: &NewChat, window, cx| {
                this.in_settings = false;
                this.show_home(cx);
                window.focus(&this.field.focus_handle(cx), cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                let shown = if narrow(window) {
                    this.drawer
                } else {
                    this.sidebar
                };
                this.show_sidebar(!shown, window);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                if !this.in_settings {
                    this.show_settings(None, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &StopRun, window, cx| {
                if this.in_settings {
                    this.settings
                        .update(cx, |settings, cx| settings.back(window, cx));
                } else if this.open.take().is_some() || std::mem::take(&mut this.drawer) {
                    cx.notify();
                } else if this.in_market {
                    this.market.update(cx, |market, cx| market.back(window, cx));
                } else if this.live(cx) {
                    this.stop(cx);
                }
            }))
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .map(|row| {
                if self.in_settings {
                    return row.child(self.settings.clone());
                }
                row.when(self.sidebar && !small, |row| row.child(self.sidebar(cx)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(self.header(window, cx))
                            .child(main),
                    )
            })
            .children(self.toast(small, cx))
            .when(self.drawer && small, |row| {
                row.child(
                    div()
                        .id("drawer")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui::black().opacity(0.45))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.drawer = false;
                            cx.notify();
                        }))
                        .child(
                            div()
                                .id("drawer-body")
                                .h_full()
                                .w(look.sidebar_width)
                                .occlude()
                                .shadow(look.floating())
                                .child(self.sidebar(cx))
                                .with_animation("drawer-opens", arrive(), |body, time| {
                                    body.ml(px(-28. * (1. - time))).opacity(time)
                                }),
                        ),
                )
            })
    }
}
