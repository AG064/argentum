// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window: sidebar, conversation or start page, message box and questions.

use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use argentum_sample::Stage;
use argentum_view::{
    access::Mode,
    desk::{Desk, EXPLAIN, Order, Told},
    domain::{
        AppCommand, ApprovalId, ApprovalScope, RunId, SessionId, UiPreferences,
        summary_ask::SummaryPart,
    },
    goal::Aim,
    jobs::Job,
    market::{Shelf, catalog, offered},
    settings::Place,
    turn::{Act, Turn},
    voice::{Ear, Voice},
};
use gpui::{
    Anchor, AnimationExt, AnyElement, AnyWindowHandle, App, Context, Div, Entity, FocusHandle,
    Focusable, FontWeight, IntoElement, KeyBinding, ListAlignment, ListState, MouseButton,
    PathPromptOptions, Pixels, Render, Role, ScrollHandle, SharedString, Subscription, Task,
    Window, actions, anchored, canvas, deferred, div, point, prelude::*, px, relative, rems,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

use crate::{
    chat::{Chat, ChatEvent},
    field::{Field, FieldEvent, Pasted},
    frame::{Bar, around, room, window_buttons},
    icons::{icon, icon_alone, logo},
    kit::{Named, button, dot, floating, icon_button, live_dot, main_button},
    market::{At, Market, MarketEvent},
    settings::{Settings, SettingsEvent},
    theme::{Theme, arrive, theme},
};

mod above;
mod aside;
mod ask;
mod attach;
mod changes;
mod composer;
mod goal;
mod link;
mod panel;
mod place;
mod question;
mod reader;
mod rewind;
mod search;
mod side;
mod status;
mod sum;
mod tree;
mod viewer;
mod voice;
mod widgets;

pub use attach::Adding;
use attach::Slash;
use composer::{Main, STILL};
use goal::Aiming;
use link::Link;
pub use link::now_ms;
use panel::Beside;
use question::Answering;
use side::{Line, Renaming};
pub use side::{column, head};
use sum::Summing;
use viewer::Viewed;
use widgets::Widgets;

actions!(
    window,
    [
        NewChat,
        ToggleSidebar,
        TogglePanel,
        StopRun,
        SendAfter,
        NextControl,
        PreviousControl,
        OpenSettings,
        Dictate,
        AskAside,
        Search,
        CloseWindow
    ]
);

pub fn bind(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-n", NewChat, None),
        KeyBinding::new("ctrl-k", Search, None),
        KeyBinding::new("ctrl-b", ToggleSidebar, None),
        KeyBinding::new("ctrl-.", TogglePanel, None),
        KeyBinding::new("ctrl-,", OpenSettings, None),
        KeyBinding::new("ctrl-enter", SendAfter, None),
        KeyBinding::new("ctrl-shift-d", Dictate, None),
        KeyBinding::new("ctrl-;", AskAside, None),
        KeyBinding::new("escape", StopRun, None),
        KeyBinding::new("tab", NextControl, None),
        KeyBinding::new("shift-tab", PreviousControl, None),
    ]);
}

/// Where the reports come from.
pub enum Source {
    Host(
        UnboundedSender<Order>,
        UnboundedReceiver<argentum_view::desk::News>,
    ),
    Sample,
}

/// The one thing that is open over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// What can go with a message.
    Add,
    Models,
    Modes,
    /// Where the chat works.
    Place,
    /// The wider answers to a question.
    Wider,
    Projects,
    /// The menu of a chat in the list, or of the open one in its title.
    Chat(SessionId),
    Title(SessionId),
    /// The menu of a widget, and one that is looked at from the status bar.
    Widget(u64),
    Peek(u64),
}

/// A question cannot be answered in its first moment, so a click that was meant for
/// what stood there before does not answer it.
const SETTLES: Duration = Duration::from_millis(350);

/// What the button of a message does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Undo {
    Settings,
    Shelf,
    /// A change of the look, by its place among the changes.
    Look(usize),
    /// Brings a chat back to the list.
    Archive(SessionId),
    /// Takes back that files were put back.
    Back,
    /// Closes the window although a run works.
    Close,
    /// Shows the file a chat was written into.
    Exported,
    Widget,
    /// Takes what a chat brought into the project out of it again.
    Brought(SessionId),
    /// Gives a chat the goal back that it had.
    Goal(SessionId),
}

impl Undo {
    fn word(self) -> &'static str {
        match self {
            Self::Close => tr!("Close"),
            Self::Exported => tr!("Show in folder"),
            _ => tr!("Undo"),
        }
    }
}

struct Toast {
    text: SharedString,
    undo: Option<Undo>,
}

pub struct Shell {
    window: AnyWindowHandle,
    focus: FocusHandle,
    desk: Desk,
    link: Link,
    /// Everything that was handed to the runtime.
    #[cfg(test)]
    pub sent: Vec<Order>,
    hears: Option<Task<()>>,
    /// Sample runs that go on.
    playing: Vec<(RunId, Task<()>)>,
    /// Samples run without pauses.
    rush: bool,
    chat: Entity<Chat>,
    /// How high what stands under the chat is.
    dock: Rc<Cell<Pixels>>,
    /// What the main button of the message box does, and since when.
    main: Cell<(Main, Instant)>,
    /// How long it stands still before it takes a press that starts or stops something.
    pub rests: Duration,
    /// The chat on screen.
    shown: Option<SessionId>,
    /// Names of models came.
    renamed: bool,
    field: Entity<Field>,
    lines: Vec<Line>,
    list: ListState,
    archived: bool,
    renaming: Option<Renaming>,
    sidebar: bool,
    /// In a small window the sidebar opens over the conversation.
    drawer: bool,
    pub open: Option<Open>,
    /// What the last press outside closed. The same press must not open it again.
    closed: Option<Open>,
    /// Finds a model in a long list.
    find: Entity<Field>,
    /// The page of the menu that adds to a message.
    adding: Adding,
    slash: Slash,
    skill_scroll: ScrollHandle,
    /// Stores what is written, once it stays still.
    saves: Option<Task<()>>,
    /// The search over the window, and the row that is marked in it.
    seek: Entity<Field>,
    searching: Option<usize>,
    seek_scroll: ScrollHandle,
    /// The attached file that is looked at.
    viewed: Option<Viewed>,
    beside: Beside,
    widgets: Widgets,
    /// Finds a file of the project.
    seek_files: Entity<Field>,
    /// The questions on the side of the open chat, and where the next one is written.
    aside: Entity<Chat>,
    aside_field: Entity<Field>,
    /// A web page, and the address above it.
    sheet: Entity<Chat>,
    address: Entity<Field>,
    /// A mode that waits for a clear yes.
    wanted: Option<Mode>,
    /// The same for removing the folder of a worktree.
    pub removes: bool,
    /// The plan shows all its steps.
    unfolded: bool,
    /// The goal shows what it used, and its checks.
    goal_open: bool,
    /// The seconds of a goal that works.
    goal_ticks: Option<Task<()>>,
    /// The goal that was taken away last.
    goal_gone: Option<Aim>,
    answering: Answering,
    /// The goal that is being written down.
    aiming: Option<Aiming>,
    /// The summary that is being asked for.
    summing: Option<Summing>,
    /// The question on screen, and since when.
    asked: Option<(ApprovalId, Instant)>,
    asked_scroll: ScrollHandle,
    settings: Entity<Settings>,
    /// The settings fill the window instead of the chat.
    in_settings: bool,
    shelf: Entity<Shelf>,
    market: Entity<Market>,
    /// The Marketplace stands where the chat does.
    in_market: bool,
    voice: Voice,
    /// Counts the seconds of a dictation.
    ticks: Option<Task<()>>,
    toast: Option<Toast>,
    /// The file the last chat was written into.
    exported: Option<PathBuf>,
    toast_ends: Option<Task<()>>,
    leaves: bool,
    _minutes: Task<()>,
    _watch: [Subscription; 17],
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Shell {
    pub fn new(source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let sample = matches!(source, Source::Sample);
        let chat = cx.new(Chat::new);
        let shelf = cx.new(|_| Shelf::new(if sample { catalog() } else { offered() }));
        let settings =
            cx.new(|cx| Settings::new(UiPreferences::default(), shelf.clone(), window, cx));
        let market = cx.new(|cx| Market::new(shelf.clone(), window, cx));
        let field = cx
            .new(|cx| Field::new(said!("Message"), said!("Message Argentum"), 9, cx).takes_files());
        let seek = cx.new(|cx| Field::new(said!("Search"), said!("Search"), 1, cx));
        let find = cx.new(|cx| Field::new(said!("Find a model"), said!("Find a model"), 1, cx));
        let seek_files = cx.new(|cx| Field::new(said!("Find a file"), said!("Find a file"), 1, cx));
        let aside = cx.new(Chat::in_card);
        let aside_field = cx.new(|cx| Field::new(said!("Side question"), EXPLAIN, 6, cx));
        let sheet = cx.new(Chat::of_page);
        let address = cx.new(|cx| Field::new(said!("Web address"), said!("Web address"), 1, cx));
        let watch = [
            // What is behind the window belongs to the theme.
            cx.observe_global_in::<Theme>(window, |_, window, cx| {
                crate::behind::draw(window, theme(cx));
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                crate::behind::draw(window, theme(cx));
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.desk.came_back(now_ms());
                    if this.in_market {
                        this.market.update(cx, Market::came_back);
                    }
                    this.settle(cx);
                }
            }),
            cx.subscribe_in(&sheet, window, |this, _, event, window, cx| {
                this.page_says(event, window, cx);
            }),
            cx.subscribe_in(&address, window, |this, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    this.open_address(window, cx);
                }
            }),
            cx.subscribe_in(&aside, window, |this, _, event, window, cx| {
                this.aside_says(event, window, cx);
            }),
            cx.subscribe_in(
                &aside_field,
                window,
                |this, _, event, window, cx| match event {
                    FieldEvent::Submitted => this.ask_aside(window, cx),
                    FieldEvent::Changed => cx.notify(),
                },
            ),
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                FieldEvent::Submitted => this.send(window, cx),
                FieldEvent::Changed => this.written(cx),
            }),
            cx.subscribe(&field, |this, _, Pasted(item), cx| this.pasted(item, cx)),
            cx.subscribe_in(&seek, window, |this, _, event, window, cx| match event {
                FieldEvent::Submitted => this.seek_take(window, cx),
                FieldEvent::Changed => this.sought(cx),
            }),
            cx.subscribe_in(&find, window, |this, _, event, window, cx| match event {
                FieldEvent::Submitted => this.choose_first(window, cx),
                FieldEvent::Changed => cx.notify(),
            }),
            cx.subscribe(&seek_files, |this, field, event, cx| {
                if matches!(event, FieldEvent::Changed) {
                    let text = field.read(cx).text().to_owned();
                    this.desk.find_files(&text);
                    this.settle(cx);
                    cx.notify();
                }
            }),
            cx.subscribe_in(&chat, window, |this, _, event, window, cx| {
                this.chat_says(event, window, cx)
            }),
            cx.subscribe_in(
                &settings,
                window,
                |this, _, event, window, cx| match event {
                    SettingsEvent::Close => this.leave_settings(window, cx),
                    SettingsEvent::Models => {
                        this.desk.want_models();
                        this.settle(cx);
                    }
                    SettingsEvent::Order(orders) => {
                        for order in orders.clone() {
                            this.pass(order, cx);
                        }
                        this.settle(cx);
                    }
                    SettingsEvent::Said(text, undo) => {
                        this.say(text.clone(), undo.then_some(Undo::Settings), cx)
                    }
                    SettingsEvent::Chat(chat) => {
                        this.leave_settings(window, cx);
                        this.show_chat(*chat, cx);
                    }
                    SettingsEvent::Project(Some(folder)) => {
                        this.leave_settings(window, cx);
                        this.show_project(folder.clone(), cx);
                    }
                    SettingsEvent::Project(None) => this.choose_folder(cx),
                    SettingsEvent::NewFolder => this.make_folder(cx),
                    SettingsEvent::First => {
                        this.leave_voice(cx);
                        this.leave_place();
                        this.in_settings = true;
                        let handle = this.settings.focus_handle(cx);
                        window.focus(&handle, cx);
                        this.settle(cx);
                        cx.notify();
                    }
                    SettingsEvent::Market(at) => this.show_market(at.clone(), window, cx),
                    SettingsEvent::Language => {
                        this.desk.say_anew();
                        this.settle(cx);
                        cx.notify();
                    }
                    SettingsEvent::TryVoice => this.try_voice(cx),
                    SettingsEvent::Ask(text) => this.ask_for_more(text, window, cx),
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
        // Times such as "5m" go on while nothing happens.
        let minutes = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let goes = this.update(cx, |this, cx| {
                    this.settle(cx);
                    cx.notify();
                });
                if goes.is_err() {
                    return;
                }
            }
        });
        let this = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_, cx| {
            this.update(cx, |this, cx| this.may_close(cx))
                .unwrap_or(true)
        });
        let (link, news) = match source {
            Source::Host(orders, news) => (Link::Host(orders), Some(news)),
            Source::Sample => (
                Link::Stage(Box::new(Stage::new(UiPreferences::default()))),
                None,
            ),
        };
        let mut shell = Self {
            window: window.window_handle(),
            focus: cx.focus_handle(),
            desk: Desk::default(),
            link,
            #[cfg(test)]
            sent: Vec::new(),
            hears: None,
            playing: Vec::new(),
            rush: false,
            chat,
            dock: Rc::default(),
            main: Cell::new((Main::Send, cx.background_executor().now())),
            rests: if cfg!(test) { Duration::ZERO } else { STILL },
            shown: None,
            renamed: false,
            field,
            lines: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(300.)),
            archived: false,
            renaming: None,
            sidebar: true,
            drawer: false,
            open: None,
            closed: None,
            find,
            adding: Adding::Start,
            slash: Slash::default(),
            skill_scroll: ScrollHandle::new(),
            saves: None,
            seek,
            searching: None,
            seek_scroll: ScrollHandle::new(),
            viewed: None,
            beside: Beside::default(),
            widgets: Widgets::default(),
            seek_files,
            aside,
            aside_field,
            sheet,
            address,
            wanted: None,
            removes: false,
            unfolded: false,
            goal_open: false,
            goal_ticks: None,
            goal_gone: None,
            answering: Answering::new(window, cx),
            aiming: None,
            summing: None,
            asked: None,
            asked_scroll: ScrollHandle::new(),
            settings,
            in_settings: false,
            shelf,
            market,
            in_market: false,
            voice: Voice::default(),
            ticks: None,
            toast: None,
            exported: None,
            toast_ends: None,
            leaves: false,
            _minutes: minutes,
            _watch: watch,
        };
        match news {
            Some(news) => {
                shell.listen(news, cx);
            }
            None => shell.begin_sample(cx),
        }
        shell.follow(cx);
        shell
    }

    fn begin_sample(&mut self, cx: &mut Context<Self>) {
        if let Link::Stage(stage) = &self.link {
            let script = stage.start();
            self.play(None, script, cx);
        }
        self.settle(cx);
        // The window starts with an empty chat.
        self.show_home(cx);
    }

    /// Tells the other parts what the settings say.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let book = self.settings.read(cx).book();
        let (worn, speaks) = (book.theme_name(), book.has_module("module.read-aloud"));
        self.market
            .update(cx, |market, cx| market.set_worn(worn, cx));
        let steps = self.is_shown("shown.reasoning", cx);
        self.chat.update(cx, |chat, cx| {
            chat.set_speaks(speaks, cx);
            chat.set_steps(steps, cx);
        });
        let (listens, choice) = {
            let settings = self.settings.read(cx);
            let listens = settings.book().has_module("module.voice-input");
            (listens, settings.known().voice())
        };
        self.voice.allow(listens, speaks);
        self.voice.choose(choice);
        for order in std::mem::take(&mut self.voice.out) {
            self.pass(order, cx);
        }
        cx.notify();
    }

    pub fn show_market(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_voice(cx);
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
            MarketEvent::Off(text) => self.say(text.clone(), Some(Undo::Shelf), cx),
            MarketEvent::Orders(orders) => {
                for order in orders.clone() {
                    self.pass(order, cx);
                }
                self.settle(cx);
            }
            MarketEvent::Wear(theme, name) => {
                let worn = self
                    .settings
                    .update(cx, |settings, cx| settings.wear(theme, cx));
                match worn {
                    Some(ix) => self.say(
                        tr!("{name} is in use", name).into(),
                        Some(Undo::Look(ix)),
                        cx,
                    ),
                    None => self.say(tr!("{name} cannot be used", name).into(), None, cx),
                }
            }
            MarketEvent::Settings(place) => self.show_settings(Some(*place), window, cx),
            MarketEvent::Start(file) => {
                // The settings show what would run and ask.
                self.show_settings(Some(Place::LocalModels), window, cx);
                let name = file.clone();
                self.pass(Order::Job(Job::CheckModel { name }), cx);
                self.settle(cx);
            }
            MarketEvent::Chat(file) => {
                if let Some(here) = self.desk.providers().into_iter().find(|one| one.local) {
                    self.desk.go_home();
                    self.desk.choose_model(&here.id, file);
                }
                self.new_chat(window, cx);
            }
        }
    }

    #[cfg(test)]
    pub fn voice(&self) -> &Voice {
        &self.voice
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn market(&self) -> &Entity<Market> {
        &self.market
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn shelf(&self) -> &Entity<Shelf> {
        &self.shelf
    }

    #[cfg(any(test, feature = "pictures"))]
    pub fn desk(&mut self) -> &mut Desk {
        &mut self.desk
    }

    /// What is here is as it was when the window opened.
    #[cfg(feature = "pictures")]
    pub fn start_over(&mut self, look: UiPreferences, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |settings, cx| settings.forget_all(cx));
        self.shelf.update(cx, |shelf, cx| {
            *shelf = Shelf::new(catalog());
            cx.notify();
        });
        self.voice = Voice::default();
        self.toast = None;
        self.playing.clear();
        self.desk = Desk::default();
        self.close_all(cx);
        self.link = Link::Stage(Box::new(Stage::new(look)));
        self.begin_sample(cx);
    }

    /// Nothing of the last picture lies over the next one.
    #[cfg(any(test, feature = "pictures"))]
    fn close_all(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        self.adding = attach::Adding::default();
        self.slash = attach::Slash::default();
        self.searching = None;
        self.aiming = None;
        self.summing = None;
        self.viewed = None;
        self.beside = Beside::default();
        self.desk.show_side(None);
        self.chat.update(cx, |chat, _| chat.forget_pictures());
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

    /// Starts over with text that was kept.
    #[cfg(test)]
    pub fn reopen(
        &mut self,
        drafts: argentum_view::domain::drafts::ComposerDrafts,
        cx: &mut Context<Self>,
    ) {
        if let Link::Stage(stage) = &mut self.link {
            stage.set_drafts(drafts);
        }
        self.desk = Desk::default();
        self.desk.compose.turn();
        self.begin_sample(cx);
    }

    #[cfg(test)]
    pub fn is_searching(&self) -> bool {
        self.searching.is_some()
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
        self.leave_voice(cx);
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
        self.leave_voice(cx);
        self.in_settings = false;
        self.store_settings(cx);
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
        } else if let Some(aiming) = &self.aiming {
            aiming.focus(cx)
        } else if let Some(summing) = &self.summing {
            summing.focus(cx)
        } else {
            self.field.focus_handle(cx)
        }
    }

    fn is_shown(&self, part: &str, cx: &App) -> bool {
        self.settings.read(cx).book().get(part).on()
    }

    // Chats

    pub fn show_chat(&mut self, chat: SessionId, cx: &mut Context<Self>) {
        self.leave_place();
        self.desk.open_chat(chat);
        self.settle(cx);
        cx.notify();
    }

    pub fn show_home(&mut self, cx: &mut Context<Self>) {
        self.leave_place();
        self.desk.go_home();
        self.settle(cx);
        cx.notify();
    }

    fn leave_place(&mut self) {
        self.in_market = false;
        self.drawer = false;
        self.open = None;
        self.searching = None;
        self.unfolded = false;
        self.goal_open = false;
        self.aiming = None;
        self.summing = None;
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.read(cx).is_first() {
            return;
        }
        self.in_settings = false;
        self.show_home(cx);
        window.focus(&self.field.focus_handle(cx), cx);
    }

    /// Works in another folder. The window starts over with what is there.
    fn show_project(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.leave_place();
        self.close_file(cx);
        self.store_drafts(cx);
        self.desk = Desk::default();
        self.desk.compose.turn();
        self.desk.out.push(Order::Project(folder));
        self.start_again(cx);
    }

    fn start_again(&mut self, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |settings, cx| settings.forget_all(cx));
        self.chat.update(cx, |chat, cx| chat.show(Vec::new(), cx));
        self.shown = None;
        self.voice.start_over();
        self.sort_chats();
        self.settle(cx);
        cx.notify();
    }

    /// Works in a folder of its own among the documents.
    fn make_folder(&mut self, cx: &mut Context<Self>) {
        let made = match self.link {
            Link::Host(_) => argentum_platform::default_project_folder(),
            // A sample leaves the disk alone.
            Link::Stage(_) => argentum_platform::default_project_folder_path(),
        };
        match made {
            Some(folder) => self.show_project(folder, cx),
            None => self.say(tr!("The folder could not be made").into(), None, cx),
        }
    }

    /// Lets the person choose where a chat is written to.
    fn export(&mut self, chat: SessionId, cx: &mut Context<Self>) {
        let folder = std::env::home_dir().unwrap_or_default();
        let documents = folder.join(tr!("Documents"));
        let folder = if documents.is_dir() {
            documents
        } else {
            folder
        };
        let name = self.desk.file_name(chat);
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            this.update(cx, |this, cx| this.export_to(chat, path, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn export_to(&mut self, chat: SessionId, mut path: PathBuf, cx: &mut Context<Self>) {
        if path.extension().is_none() {
            path.set_extension("json");
        }
        self.pass(Order::Job(Job::Export { chat, path }), cx);
        self.settle(cx);
    }

    /// Lets the person choose a folder with the system's own window.
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        self.open = None;
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("Open").into()),
        });
        cx.spawn(async move |this, cx| {
            let folder = match chosen.await {
                Ok(Ok(Some(folders))) => folders.into_iter().next(),
                _ => None,
            };
            if let Some(folder) = folder {
                this.update(cx, |this, cx| this.show_project(folder, cx))
                    .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn chat_says(&mut self, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::Said(text) => self.say(text.clone(), None, cx),
            ChatEvent::Act(row, act) => self.act(*act, Some(*row), window, cx),
            ChatEvent::Lines(change) => self.desk.want_lines(change),
            ChatEvent::Output(call) => self.desk.want_output(call),
            ChatEvent::Older => self.desk.want_older(),
            ChatEvent::File(file) => self.view_file(file, window, cx),
            ChatEvent::Look(file) => self.desk.want_file(file),
            ChatEvent::Review(row) => self.review(*row, cx),
            ChatEvent::Restore(row) => self.restore_run(*row, cx),
            ChatEvent::Undo(call) => self.desk.undo(*call),
            ChatEvent::Rewrite(row) => self.rewrite(*row, window, cx),
            ChatEvent::BringBack => self.bring_back(cx),
            ChatEvent::Include(row) => self.desk.leave_out(*row, false),
            ChatEvent::LeaveOut(row) => self.desk.leave_out(*row, true),
            ChatEvent::SumTo(row) => self.ask_to_sum_at(*row, true, window, cx),
            ChatEvent::SumFrom(row) => self.ask_to_sum_at(*row, false, window, cx),
            ChatEvent::TakeBack(mark) => self.take_back_summary(*mark, cx),
            ChatEvent::GoOn(row) => self.desk.continue_from(*row),
            ChatEvent::Source => {
                let from = self.desk.continues();
                if let Some(chat) = from.map(|(from, _)| from.session_id) {
                    self.show_chat(chat, cx);
                }
            }
            ChatEvent::Picked(pick, text) => self.picked(*pick, text, window, cx),
            ChatEvent::Follow(link) => self.open_link(link, cx),
            ChatEvent::Read(row) => {
                self.read_aloud(*row);
                cx.notify();
            }
        }
        self.settle(cx);
    }

    fn act(&mut self, act: Act, row: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        match (act, row) {
            (Act::TryAgain, None) => self.desk.retry(),
            (Act::Everywhere, _) => self.desk.use_everywhere(),
            _ => self.desk.close_notice(),
        }
        match act {
            Act::TryAgain => {
                if let Some(row) = row {
                    self.desk.again(row, now_ms());
                    self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
                }
            }
            Act::Everywhere => {}
            Act::ChooseModel => self.show_open(Open::Models, window, cx),
            Act::NewChat => self.new_chat(window, cx),
            Act::AddProvider => self.show_settings(Some(Place::Models), window, cx),
            Act::Usage => self.show_settings(Some(Place::Usage), window, cx),
            Act::Record => {
                self.settings.update(cx, |settings, cx| {
                    settings.turn_on("shown.trajectory", cx);
                });
                self.store_settings(cx);
                self.desk.show_side(self.desk.side().tab());
            }
        }
        self.settle(cx);
        cx.notify();
    }

    pub fn live(&self) -> bool {
        self.desk.working().is_some()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What is being said belongs to the message too.
        match self.voice.ear() {
            Ear::Dictating(_) => self.dictate(cx),
            Ear::Writing => {}
            Ear::Closed | Ear::Live => self.submit(false, window, cx),
        }
    }

    /// The field says something else now.
    fn written(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).text().to_owned();
        self.desk.compose.write(&text);
        self.slash_written();
        self.draft_written(cx);
        self.settle(cx);
        cx.notify();
    }

    /// Sends what is written: now, into the run that works, or after it.
    fn submit(&mut self, after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let draft = &self.desk.compose;
        if draft.text().trim().is_empty() && draft.files().is_empty() && !self.live() {
            // Nothing is written, so it is about the answer that was chosen.
            return self.answer_question(window, cx);
        }
        if !self.desk.compose.is_ready() || !self.desk.ready() || self.blind(cx).is_some() {
            return;
        }
        let live = self.live();
        if !live && self.desk.model().is_none() {
            // Never another model than the one that was chosen.
            return self.show_open(Open::Models, window, cx);
        }
        if !self.desk.has_room() {
            if self.desk.open().is_some() {
                self.say(
                    tr!("No more messages can wait for this run").into(),
                    None,
                    cx,
                );
            }
            return;
        }
        let Some(message) = self.desk.compose.take() else {
            return;
        };
        self.field.update(cx, |field, cx| {
            field.take(window, cx);
        });
        match self.desk.heed(message, now_ms()) {
            Told::Message(message) if after && self.desk.rewriting().is_none() => {
                self.desk.send_after(message, now_ms());
            }
            Told::Message(message) => {
                self.desk.send(message, now_ms());
            }
            Told::Goal => self.show_goal(window, cx),
            Told::Done => {}
        }
        if !live {
            self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
        }
        self.settle(cx);
        self.store_drafts(cx);
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.desk.stop();
        self.settle(cx);
    }

    fn answer(&mut self, scope: Option<ApprovalScope>, cx: &mut Context<Self>) {
        let Some(ask) = self.desk.ask().map(|ask| ask.id) else {
            return;
        };
        let since = self.asked.filter(|(id, _)| *id == ask);
        if since.is_none_or(|(_, since)| since.elapsed() < SETTLES) {
            return;
        }
        self.open = None;
        self.desk.answer(ask, scope);
        self.settle(cx);
        cx.notify();
    }

    // For tests and pictures

    #[cfg(any(test, feature = "pictures"))]
    pub fn show_session(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Link::Stage(stage) = &self.link {
            let chat = stage.chat(ix);
            self.show_chat(chat, cx);
        }
    }

    /// Hears a report as if the runtime sent it.
    #[cfg(feature = "pictures")]
    pub fn hear_one(&mut self, news: argentum_view::desk::News, cx: &mut Context<Self>) {
        self.hear(vec![news], cx);
        cx.notify();
    }

    /// The window as it starts with the runtime, before any report.
    #[cfg(feature = "pictures")]
    pub fn show_start(&mut self, cx: &mut Context<Self>) {
        self.playing.clear();
        self.link = Link::Host(tokio::sync::mpsc::unbounded_channel().0);
        self.desk = Desk::default();
        self.start_again(cx);
    }

    /// Shows a window that was never used, with samples behind it.
    #[cfg(any(test, feature = "pictures"))]
    pub fn never_used(&mut self, look: UiPreferences, cx: &mut Context<Self>) {
        self.playing.clear();
        self.link = Link::Stage(Box::new(Stage::never_used(look)));
        self.desk = Desk::default();
        self.close_all(cx);
        self.settings
            .update(cx, |settings, _| settings.never_used());
        self.shelf
            .update(cx, |shelf, _| *shelf = Shelf::new(catalog()));
        self.start_again(cx);
        self.hear(vec![argentum_view::desk::News::NoProject], cx);
    }

    #[cfg(feature = "pictures")]
    pub fn show_project_for_picture(&mut self, folder: &str, cx: &mut Context<Self>) {
        self.rush = true;
        self.show_project(folder.into(), cx);
        self.rush = false;
    }

    #[cfg(feature = "pictures")]
    pub fn sample(&mut self) -> &mut Stage {
        match &mut self.link {
            Link::Stage(stage) => stage,
            Link::Host(_) => panic!("pictures are of the sample"),
        }
    }

    #[cfg(feature = "pictures")]
    pub fn pass_for_picture(&mut self, order: Order, cx: &mut Context<Self>) {
        self.pass(order, cx);
        self.settle(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn unfold_for_picture(&mut self, folders: &[&str], cx: &mut Context<Self>) {
        for folder in folders {
            self.desk.unfold(folder, true);
        }
        self.settle(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn look_for_picture(&mut self, path: &str, cx: &mut Context<Self>) {
        self.desk.look_into(Some(path));
        self.settle(cx);
    }

    #[cfg(test)]
    pub fn sum_up_for_test(&mut self, cx: &mut Context<Self>) {
        self.desk.sum_up(SummaryPart::Older, "");
        self.settle(cx);
    }

    #[cfg(feature = "pictures")]
    pub fn sum_up_for_picture(&mut self, cx: &mut Context<Self>) {
        self.show_session(1, cx);
        self.rush = true;
        self.desk.sum_up(SummaryPart::Older, "");
        self.settle(cx);
        self.rush = false;
    }

    #[cfg(feature = "pictures")]
    pub fn undo_for_picture(&mut self, cx: &mut Context<Self>) {
        self.show_session(1, cx);
        self.rush = true;
        let last = self.desk.entries().len().saturating_sub(1);
        let turn = self.desk.turn(last);
        if let Some(undo) = turn.and_then(|turn| turn.undos.last().cloned()) {
            self.desk.undo(undo.call_id);
        }
        self.settle(cx);
        self.rush = false;
    }

    #[cfg(feature = "pictures")]
    pub fn recap_for_picture(&mut self, cx: &mut Context<Self>) {
        self.show_session(1, cx);
        self.rush = true;
        self.desk.ask_recap();
        self.settle(cx);
        self.rush = false;
    }

    #[cfg(feature = "pictures")]
    pub fn show_plan(&mut self) {
        self.unfolded = true;
    }

    #[cfg(feature = "pictures")]
    pub fn show_wanted(&mut self, mode: Mode) {
        self.open = Some(Open::Modes);
        self.wanted = Some(mode);
    }

    #[cfg(feature = "pictures")]
    pub fn show_rename(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Link::Stage(stage) = &self.link {
            let chat = stage.chat(ix);
            self.open = Some(Open::Chat(chat));
            self.begin_rename(chat, window, cx);
        }
    }

    /// Runs a sample up to its question about a command.
    #[cfg(any(test, feature = "pictures"))]
    pub fn show_question(&mut self, cx: &mut Context<Self>) {
        if let Link::Stage(stage) = &mut self.link {
            stage.rewind();
        }
        self.desk.go_home();
        self.show_session(1, cx);
        self.rush = true;
        self.desk.send(argentum_sample::ASKED_SECOND, now_ms());
        self.settle(cx);
        self.rush = false;
        self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
        self.wait_to_answer();
        cx.notify();
    }

    #[cfg(all(feature = "pictures", windows))]
    pub fn has_sidebar(&self) -> bool {
        self.sidebar
    }

    /// Runs a sample up to where its command works.
    #[cfg(any(test, feature = "pictures"))]
    pub fn show_live(&mut self, cx: &mut Context<Self>) {
        self.show_question(cx);
        if let Link::Stage(stage) = &mut self.link {
            stage.hold_command();
        }
        self.rush = true;
        self.answer(Some(ApprovalScope::Once), cx);
        self.rush = false;
    }

    /// Runs a sample up to where three helpers work.
    #[cfg(any(test, feature = "pictures"))]
    pub fn show_helpers(&mut self, cx: &mut Context<Self>) {
        self.show_session(4, cx);
        if let Link::Stage(stage) = &mut self.link {
            stage.hold_helpers();
        }
        self.rush = true;
        self.desk.send(argentum_sample::ASKED_FOR_HELPERS, now_ms());
        self.settle(cx);
        self.rush = false;
        self.chat.update(cx, |chat, cx| chat.go_to_end(cx));
        cx.notify();
    }

    /// As if the question had been there for a while.
    #[cfg(any(test, feature = "pictures"))]
    pub fn wait_to_answer(&mut self) {
        self.asked = self
            .desk
            .ask()
            .and_then(|ask| Some((ask.id, Instant::now().checked_sub(SETTLES)?)));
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

    /// Closing ends what works, so the first try only says so.
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.leaves || !self.desk.is_working() {
            self.store_settings(cx);
            self.store_drafts(cx);
            return true;
        }
        let asked = matches!(&self.toast, Some(toast) if toast.undo == Some(Undo::Close));
        if !asked {
            self.say(tr!("Closing stops the work").into(), Some(Undo::Close), cx);
        }
        asked
    }

    pub fn show_sidebar(&mut self, shown: bool, window: &Window) {
        if narrow(window) {
            self.drawer = shown && !self.is_closed();
        } else {
            self.sidebar = shown;
        }
    }

    fn turn_sidebar(&mut self, window: &Window) {
        let shown = if narrow(window) {
            self.drawer
        } else {
            self.sidebar
        };
        self.show_sidebar(!shown, window);
    }

    // What opens over the window

    fn toggle(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        if self.closed.take() == Some(open) {
            return cx.notify();
        }
        if self.open == Some(open) {
            self.dismiss(cx);
        } else {
            self.show_open(open, window, cx);
        }
    }

    pub fn show_open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(open);
        self.renaming = None;
        self.wanted = None;
        self.removes = false;
        if open == Open::Models {
            self.desk.want_models();
            self.settle(cx);
            self.find.update(cx, |field, cx| {
                if !field.text().is_empty() {
                    field.take(window, cx);
                }
            });
            if self.finds_models() {
                window.focus(&self.find.focus_handle(cx), cx);
            }
        }
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        self.closed = self.open.take();
        self.renaming = None;
        self.wanted = None;
        cx.notify();
    }

    /// Something that opens above its button.
    fn over(&self, panel: impl IntoElement) -> impl IntoElement {
        self.opens(Anchor::BottomLeft, panel)
    }

    /// The same for a button at the right, so both end there.
    fn over_end(&self, panel: impl IntoElement) -> impl IntoElement {
        self.opens(Anchor::BottomRight, panel)
    }

    fn opens(&self, from: Anchor, panel: impl IntoElement) -> impl IntoElement {
        let place = div().absolute().bottom(relative(1.));
        let place = if from == Anchor::BottomRight {
            place.right_0()
        } else {
            place.left_0()
        };
        deferred(
            place.child(
                anchored()
                    .anchor(from)
                    .offset(point(px(0.), px(-8.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel),
            ),
        )
        .with_priority(2)
    }

    // Main

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let open = self.desk.open().filter(|_| !self.in_market);
        let closed = self.is_closed();
        let title = (open.is_some() && !self.desk.is_home())
            .then(|| SharedString::from(self.desk.title().to_owned()));
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(HEAD))
            .pl(px(12.))
            .flex()
            .items_center()
            .gap(px(6.))
            .moves_window()
            .when((!self.sidebar || narrow(window)) && !closed, |row| {
                row.child(
                    icon_button("show", "panel-left", tr!("Show sidebar"), cx)
                        .stands_in_bar()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_sidebar(true, window);
                            cx.notify();
                        })),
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
            .children(open.filter(|_| !self.desk.is_home()).map(|chat| {
                let opens = Open::Title(chat);
                div()
                    .relative()
                    .child(
                        icon_button("more", "ellipsis", tr!("More"), cx)
                            .stands_in_bar()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle(opens, window, cx)
                            })),
                    )
                    .when(self.open == Some(opens), |slot| {
                        slot.child(side::under(self.chat_menu(chat, cx)))
                    })
            }))
            .child(div().flex_1())
            .when(!self.tabs(cx).is_empty(), |row| {
                let open = self.tab(cx).is_some();
                row.child(
                    icon_button("side panel", "panel-right", tr!("Side panel (Ctrl .)"), cx)
                        .stands_in_bar()
                        .aria_expanded(open)
                        .when(open, |button| button.bg(look.hover))
                        .on_click(cx.listener(|this, _, _, cx| this.turn_panel(cx))),
                )
            })
            .child(window_buttons(window, cx))
    }

    /// Whether there is no project to work in. The sidebar would have nothing in it.
    fn is_closed(&self) -> bool {
        self.desk.needs_project() || self.desk.not_started().is_some()
    }

    /// While there is no project to work in: why, and what helps.
    fn closed_project(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let why = self.desk.not_started().map(|why| why.to_owned());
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
            .map(|column| match why {
                None => column.child(
                    div()
                        .pt(look.space(24.))
                        .h(look.space(40.))
                        .child(live_dot("starting", cx)),
                ),
                Some(why) => column
                    .child(
                        div()
                            .id("state")
                            .role(Role::Status)
                            .aria_value(why.clone())
                            .max_w(px(460.))
                            .pt(look.space(22.))
                            .text_center()
                            .text_size(look.size(15.))
                            .line_height(relative(1.45))
                            .child(why),
                    )
                    .child(
                        div()
                            .pt(look.space(20.))
                            .flex()
                            .gap(px(8.))
                            .child(main_button("again", tr!("Try again"), cx).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.desk = Desk::default();
                                    this.desk.out.push(Order::Again);
                                    this.start_again(cx);
                                }),
                            ))
                            .child(
                                button("choose", tr!("Choose another folder"), cx)
                                    .h(look.space(34.))
                                    .px(px(16.))
                                    .text_size(look.size(13.5))
                                    .on_click(cx.listener(|this, _, _, cx| this.choose_folder(cx))),
                            ),
                    ),
            })
    }

    fn home(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let name = self.desk.project().map(|project| project.name.clone());
        let page = div()
            .w_full()
            .min_h_full()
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
                    .max_w(look.chat_width)
                    .font_family(look.display.clone())
                    .text_size(look.size(30.))
                    .line_height(relative(1.2))
                    .text_center()
                    .font_weight(FontWeight(350.))
                    .text_color(look.text)
                    .child(match name {
                        Some(name) => tr!("What should we do in {name}?", name),
                        None => tr!("What should we do?").to_owned(),
                    }),
            )
            .children(self.above(cx))
            .child(self.composer(cx))
            .children(self.beneath(cx))
            // The sidebar has them already.
            .when(!self.sidebar || narrow(window), |page| {
                page.child(self.recent(cx))
            })
            .children(self.home_widgets(cx));
        div()
            .id("home")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(page)
    }

    /// The chats that need an answer, then the last ones.
    fn recent(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use argentum_view::desk::State;
        let look = theme(cx).clone();
        let now = now_ms();
        let mut rows = self.desk.rows();
        rows.sort_by_key(|row| {
            let needs = self.desk.state(row.id) == State::NeedsYou;
            (!needs, std::cmp::Reverse(row.updated))
        });
        let rows = rows.into_iter().take(3).map(|row| {
            let (id, hover) = (row.id, look.hover);
            let name = SharedString::from(row.name().to_owned());
            let state = self.desk.state(id);
            div()
                .id(side::key("recent", id))
                .role(Role::Button)
                .named(name.clone())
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
                .child(match state {
                    State::NeedsYou => dot(look.warn).into_any_element(),
                    State::Live => live_dot(side::key("recent live", id), cx).into_any_element(),
                    State::Quiet => icon("message-circle", look.text_3).into_any_element(),
                })
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    div()
                        .text_size(look.size(12.5))
                        .text_color(if state == State::NeedsYou {
                            look.warn
                        } else {
                            look.text_3
                        })
                        .child(match state {
                            State::NeedsYou => tr!("Needs you").to_owned(),
                            State::Live => tr!("Working").to_owned(),
                            State::Quiet => argentum_view::desk::ago(row.updated, now, offset()),
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show_chat(id, cx)))
        });
        div()
            .w_full()
            .max_w(look.chat_width)
            .pt(look.space(18.))
            .flex()
            .flex_col()
            .children(rows)
    }

    fn take_back(&mut self, undo: Undo, window: &mut Window, cx: &mut Context<Self>) {
        match undo {
            Undo::Settings => self
                .settings
                .update(cx, |settings, cx| settings.take_back(cx)),
            Undo::Look(ix) => self
                .settings
                .update(cx, |settings, cx| settings.undo_change(ix, cx)),
            Undo::Shelf => {
                let orders = self.shelf.update(cx, |shelf, cx| {
                    cx.notify();
                    shelf.take_back()
                });
                for order in orders {
                    self.pass(order, cx);
                }
                self.settle(cx);
            }
            Undo::Archive(chat) => {
                self.desk.archive(chat, false);
                self.settle(cx);
            }
            Undo::Back => {
                self.desk.undo_back(std::mem::take(&mut self.beside.back));
                self.settle(cx);
            }
            Undo::Close => {
                self.leaves = true;
                self.store_drafts(cx);
                window.remove_window();
            }
            Undo::Widget => self.undo_widget(cx),
            Undo::Brought(chat) => {
                self.desk.take_changes_back(chat);
                self.settle(cx);
            }
            Undo::Goal(_) => self.return_goal(cx),
            Undo::Exported => {
                if let Some(path) = &self.exported {
                    cx.reveal_path(path);
                }
            }
        }
    }

    fn toast(&self, small: bool, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        // The first start shows each answer where it was given.
        let first = self.settings.read(cx).is_first();
        let toast = self
            .toast
            .as_ref()
            .filter(|toast| !first || toast.undo == Some(Undo::Close))?;
        // Nothing to undo once the owner changed the same thing again.
        let undo = toast.undo.filter(|undo| match undo {
            Undo::Settings => self.settings.read(cx).can_take_back(),
            Undo::Shelf => self.shelf.read(cx).took() > 0,
            Undo::Look(ix) => self.settings.read(cx).is_last_change(*ix),
            Undo::Archive(chat) => self.desk.row(*chat).is_some_and(|row| row.archived),
            Undo::Back => !self.beside.back.is_empty() && self.desk.can_put_back(),
            Undo::Close => true,
            Undo::Exported => self.exported.is_some(),
            Undo::Widget => self.can_undo_widget(),
            Undo::Brought(_) => true,
            Undo::Goal(chat) => self.can_return_goal(*chat),
        });
        let word = undo.map_or("", Undo::word);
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
                        .named(word)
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
                        .child(word)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toast = None;
                            this.take_back(undo, window, cx);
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
                    body,
                    cx,
                )),
        )
    }

    fn dock(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let beneath = self.beneath(cx);
        let (dock, chat) = (self.dock.clone(), self.chat.downgrade());
        let measure = canvas(
            move |bounds, window, cx| {
                let height = bounds.size.height;
                if dock.replace(height) != height {
                    window.defer(cx, move |_, cx| {
                        let _ = chat.update(cx, |chat, cx| chat.set_under(px(HEAD), height, cx));
                    });
                }
            },
            |_, (), _, _| {},
        );
        div()
            .relative()
            .flex_none()
            .w_full()
            .child(measure.absolute().inset_0())
            .px(px(24.))
            .pb(px(if beneath.is_some() { 8. } else { 18. }))
            .flex()
            .flex_col()
            .items_center()
            .children(self.above(cx))
            .child(self.composer(cx))
            .children(beneath)
    }
}

/// The height of the bar at the top of the window.
pub const HEAD: f32 = 52.;

/// Seconds between the local time and UTC.
fn offset() -> i32 {
    argentum_platform::local_offset_seconds()
}

/// Too small to show the sidebar beside the conversation.
pub fn narrow(window: &Window) -> bool {
    room(window).width < px(760.)
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let live = self.live();
        let hint = if live {
            said!("Add to this run")
        } else if self.waits_for_words() {
            said!("Your answer")
        } else {
            said!("Message Argentum")
        };
        self.field
            .update(cx, |field, cx| field.set_placeholder(hint, cx));
        // From now on this question can be read.
        let ask = self.desk.ask().map(|ask| ask.id);
        if self.asked.map(|(id, _)| id) != ask {
            self.asked = ask.map(|id| (id, Instant::now()));
            self.asked_scroll = ScrollHandle::new();
        }
        self.watch_widgets(window, cx);
        self.watch_goal(cx);
        self.watch_question(window, cx);
        let small = narrow(window);
        let takes = self.desk.ready() && !self.in_market;
        let main: AnyElement = if self.in_settings {
            div().into_any_element()
        } else if self.in_market {
            self.market.clone().into_any_element()
        } else if !self.desk.ready() {
            self.closed_project(cx).into_any_element()
        } else if self.desk.is_home() {
            self.home(window, cx).into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    // It runs under the title and the message box.
                    div()
                        .absolute()
                        .top(px(-HEAD))
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .child(self.chat.clone()),
                )
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .children(self.aside_card(cx)),
                )
                .child(self.dock(cx))
                .into_any_element()
        };
        let whole = div()
            .id("argentum")
            .role(Role::Application)
            .named(tr!("Argentum"))
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .bg(look.base())
            .text_color(look.text)
            .font_family(look.ui.clone())
            .text_size(look.size(14.))
            .line_height(rems(1.4))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.closed = None))
            .on_action(cx.listener(|this, _: &NewChat, window, cx| this.new_chat(window, cx)))
            .on_action(cx.listener(|this, _: &SendAfter, window, cx| {
                if !this.in_settings && !this.in_market {
                    this.submit(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.turn_sidebar(window);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &TogglePanel, _, cx| {
                if !this.in_settings {
                    this.turn_panel(cx);
                }
            }))
            .when(self.beside.drag.is_some(), |page| {
                page.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event, window, cx| {
                        this.drag_edge(event, window, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.beside.drag = None;
                            cx.notify();
                        }),
                    )
            })
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                if !this.in_settings {
                    this.show_settings(None, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Search, window, cx| this.toggle_search(window, cx)))
            .on_action(cx.listener(|this, _: &CloseWindow, window, cx| {
                if this.may_close(cx) {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|this, _: &StopRun, window, cx| {
                if this.close_file(cx) {
                    let handle = this.place_focus(cx);
                    window.focus(&handle, cx);
                } else if this.searching.is_some() {
                    this.close_search(window, cx);
                } else if this.in_settings {
                    this.settings
                        .update(cx, |settings, cx| settings.back(window, cx));
                } else if this.aiming.is_some() {
                    this.close_goal(window, cx);
                } else if this.summing.is_some() {
                    this.close_summing(window, cx);
                } else if this.chat.update(cx, |chat, cx| chat.close_more(cx)) {
                } else if this.open.is_some() {
                    this.dismiss(cx);
                    let handle = this.place_focus(cx);
                    window.focus(&handle, cx);
                } else if std::mem::take(&mut this.drawer) {
                    cx.notify();
                } else if !this.in_market && this.slash_close(cx) {
                } else if this.in_market {
                    this.market.update(cx, |market, cx| market.back(window, cx));
                } else if this.is_in_aside(window, cx) {
                    this.leave_aside(window, cx);
                } else if !this.hush(cx) && !this.stop_rewriting(cx) && this.live() {
                    this.stop(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Dictate, _, cx| {
                if !this.in_settings && !this.in_market && this.desk.ready() {
                    this.dictate(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AskAside, window, cx| {
                if !this.in_settings && !this.in_market {
                    this.turn_aside(window, cx);
                }
            }))
            .on_action(|_: &NextControl, window, cx| window.focus_next(cx))
            .on_action(|_: &PreviousControl, window, cx| window.focus_prev(cx))
            .children(look.backdrop(1.))
            .map(|row| {
                if self.in_settings {
                    return row.child(self.settings.clone());
                }
                let shown = self.sidebar && !small && !self.is_closed();
                row.when(shown, |row| row.child(self.sidebar(cx))).child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .pt(px(HEAD))
                        .child({
                            let covers = self.covers(window, cx);
                            let panel = self.panel(covers, cx);
                            let left = look.panel_left && !covers;
                            let (before, after) = if left { (panel, None) } else { (None, panel) };
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .children(before)
                                .child(
                                    self.takes_floating(div().id("page"), cx)
                                        .relative()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .flex()
                                        .flex_col()
                                        .child(main)
                                        .when(takes, |page| {
                                            page.children(self.floating_widgets(cx))
                                        }),
                                )
                                .when(takes, |row| row.children(self.panel_zone(cx)))
                                .children(after)
                        })
                        // After the page, which runs under it.
                        .child(self.header(window, cx))
                        .when(takes && cx.has_active_drag() && !self.carries(cx), |page| {
                            page.child(self.drop_place(cx))
                        }),
                )
            })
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
            .children(self.viewer(window, cx))
            .children(self.goal_dialog(window, cx).filter(|_| !self.in_settings))
            .children(self.sum_dialog(window, cx).filter(|_| !self.in_settings))
            .children(self.search(window, cx))
            .children(self.toast(small, cx));
        around(whole, window)
    }
}
