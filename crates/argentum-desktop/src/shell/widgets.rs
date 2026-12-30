// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets: the agent says what is in them, the window draws it in its own look. They can
//! stand in six places and are moved by hand between them.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
};

use argentum_view::say;
use argentum_view::{
    desk::{WIDGETS, in_short, in_short_named},
    domain::widgets::{
        DrawnPart, KeptWidget, WidgetAct, WidgetPlace, WidgetShape, WidgetSource, WidgetState,
        WidgetTone, figure_text, goes_on,
    },
    known::host,
    panel::Tab,
};
use gpui::{Bounds, ElementId, Hsla, PathBuilder, Point, Stateful, canvas};

use super::{ask::press, *};
use crate::{
    icons::icon_at,
    kit::{OnPane, bar, button_for, quiet, tip},
    theme::{Theme, trust},
};

/// How wide one is that floats over the window.
const FLOATS: f32 = 280.;

/// Where the cards stand, by the name of the widget. The place they float in has none.
type Spots = Rc<RefCell<HashMap<String, Bounds<Pixels>>>>;

/// The widget that is carried, and where in its title it was taken.
#[derive(Clone)]
struct Held {
    id: String,
    title: SharedString,
    at: Point<Pixels>,
}

struct Carried(SharedString);

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx);
        div()
            .w(px(FLOATS))
            .px(px(14.))
            .py(px(9.))
            .stands_on(look.float(), look.round(12.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.floating())
            .opacity(0.92)
            .font_family(look.ui.clone())
            .text_size(look.size(12.5))
            .text_color(look.text_2)
            .child(self.0.clone())
    }
}

/// How to take back the last change.
enum Back {
    Save(Box<KeptWidget>),
    Remove(String),
}

#[derive(Default)]
pub(super) struct Widgets {
    /// Cards that show only their title.
    folded: HashSet<String>,
    /// Rows above the message box that show everything.
    opened: HashSet<String>,
    /// The menu shows the places to move to.
    moves: bool,
    held: Option<Held>,
    #[cfg(feature = "pictures")]
    posed: bool,
    seen: Vec<String>,
    spots: Spots,
    /// Since when a question can be read, and what it was about.
    asks: HashMap<String, (WidgetSource, Instant)>,
    back: Option<Back>,
    ticks: Option<Task<()>>,
}

fn key(id: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    id.hash(&mut hasher);
    hasher.finish()
}

fn named(kind: &str, id: &str) -> ElementId {
    ElementId::from(SharedString::from(format!("{kind} {id}")))
}

/// Remembers where its parent stands.
fn measured(id: &str, spots: &Spots) -> impl IntoElement + use<> {
    let (id, spots) = (id.to_owned(), spots.clone());
    canvas(
        move |bounds, _, _| {
            spots.borrow_mut().insert(id, bounds);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Takes a share of the room that is left over.
fn room(part: f32) -> Div {
    let mut room = div();
    let style = room.style();
    style.flex_grow = Some(part);
    style.flex_basis = Some(px(0.).into());
    room
}

fn number(text: &str) -> f32 {
    text.parse().unwrap_or(0.)
}

/// "Every 30 seconds": how often something runs that is asked about.
fn often(kept: &KeptWidget) -> SharedString {
    let every = kept.widget.reads_every().map(|seconds| match seconds {
        seconds if seconds % 3600 == 0 => count!(seconds / 3600, "every hour", "every {n} hours"),
        seconds if seconds % 60 == 0 => count!(seconds / 60, "every minute", "every {n} minutes"),
        seconds => count!(seconds, "every second", "every {n} seconds"),
    });
    let words = match (kept.widget.after_reply, every) {
        (true, Some(every)) => tr!("When it opens, after each reply and {every}", every),
        (true, None) => tr!("When it opens and after each reply").to_owned(),
        (false, Some(every)) => tr!("When it opens and {every}", every),
        (false, None) => tr!("When it opens").to_owned(),
    };
    words.into()
}

impl Shell {
    pub(super) fn has_widgets(&self, cx: &App) -> bool {
        self.settings.read(cx).book().has_module(WIDGETS)
    }

    /// The widgets that stand somewhere, while the module is on.
    fn at(&self, place: WidgetPlace, cx: &App) -> Vec<KeptWidget> {
        if !self.has_widgets(cx) {
            return Vec::new();
        }
        self.desk.widgets_at(place).cloned().collect()
    }

    pub(super) fn has_widgets_at(&self, place: WidgetPlace, cx: &App) -> bool {
        self.has_widgets(cx) && self.desk.widgets_at(place).next().is_some()
    }

    /// The ones that can be seen now. Only these are read.
    fn seen_widgets(&self, cx: &App) -> Vec<String> {
        if self.in_settings || self.is_closed() || !self.desk.ready() || !self.has_widgets(cx) {
            return Vec::new();
        }
        let talks = !self.in_market;
        let seen = self.desk.widgets().iter().filter(|kept| {
            let folded = self.widgets.folded.contains(&kept.widget.id);
            match kept.widget.place {
                WidgetPlace::Sidebar => (self.sidebar || self.drawer) && !folded,
                WidgetPlace::AboveMessage | WidgetPlace::StatusBar => talks,
                WidgetPlace::SidePanel => self.tab(cx) == Some(Tab::Widgets) && !folded,
                WidgetPlace::NewChat => talks && self.desk.is_home() && !folded,
                WidgetPlace::Floating => talks && !folded,
            }
        });
        seen.map(|kept| kept.widget.id.clone()).collect()
    }

    /// Another page or another sidebar shows other widgets, and these are read too.
    pub(super) fn watch_widgets(&mut self, window: &Window, cx: &mut Context<Self>) {
        let seen = self.seen_widgets(cx);
        if self.widgets.seen != seen {
            self.widgets.seen = seen;
            cx.defer_in(window, |this, _, cx| this.settle(cx));
        }
    }

    /// Reads what is due, and tells what the agent changed. Says whether to look again.
    pub(super) fn follow_widgets(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(change) = self.desk.take_widget_change() {
            let name = &change.title;
            let words = match (&change.before, change.gone) {
                (_, true) => tr!("{name} removed", name),
                (Some(_), _) => tr!("{name} changed", name),
                (None, _) => tr!("{name} added", name),
            };
            self.widgets.back = Some(match change.before {
                Some(before) => Back::Save(before),
                None => Back::Remove(change.id),
            });
            self.say(words.into(), Some(Undo::Widget), cx);
        }
        let seen = self.seen_widgets(cx);
        for id in &seen {
            let asks = self
                .desk
                .widget_shows(id)
                .is_some_and(|reading| reading.state == WidgetState::Asks);
            let source = self
                .desk
                .widget(id)
                .and_then(|kept| kept.widget.source.clone())
                .filter(|_| asks);
            match source {
                Some(source) => {
                    let known = self.widgets.asks.get(id);
                    if known.is_none_or(|(known, _)| *known != source) {
                        let asked = (source, Instant::now());
                        self.widgets.asks.insert(id.clone(), asked);
                    }
                }
                None => drop(self.widgets.asks.remove(id)),
            }
        }
        let again = self.desk.read_widgets(&seen, now_ms());
        if again && self.widgets.ticks.is_none() {
            self.widgets.ticks = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let goes = this.update(cx, |this, cx| {
                        let again = this.follow_widgets(cx);
                        if !this.desk.out.is_empty() {
                            this.settle(cx);
                        }
                        if !again {
                            this.widgets.ticks = None;
                        }
                        again
                    });
                    if !goes.unwrap_or(false) {
                        return;
                    }
                }
            }));
        }
        again
    }

    pub(super) fn can_undo_widget(&self) -> bool {
        self.widgets.back.is_some()
    }

    pub(super) fn undo_widget(&mut self, cx: &mut Context<Self>) {
        match self.widgets.back.take() {
            Some(Back::Save(kept)) => self.desk.save_widget(*kept),
            Some(Back::Remove(id)) => drop(self.desk.remove_widget(&id)),
            None => {}
        }
        self.settle(cx);
        cx.notify();
    }

    /// Puts words into the message box, after what already stands there.
    fn put_words(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_market {
            self.leave_place();
        }
        self.field.update(cx, |field, cx| {
            let before = field.text().trim_end();
            let gap = if before.is_empty() { "" } else { "\n\n" };
            let text = format!("{before}{gap}{text}");
            field.put(&text, window, cx);
        });
        window.focus(&self.field.focus_handle(cx), cx);
    }

    /// Back in the conversation with the beginning of a message.
    pub(super) fn ask_for_more(
        &mut self,
        text: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_settings(window, cx);
        self.put_words(text, window, cx);
        self.settle(cx);
        cx.notify();
    }

    fn press_widget(&mut self, act: &WidgetAct, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            WidgetAct::Say(text) => self.put_words(text, window, cx),
            WidgetAct::File(path) => {
                if self.in_market {
                    self.leave_place();
                }
                if !self.tabs(cx).contains(&Tab::Files) {
                    self.settings
                        .update(cx, |settings, cx| settings.turn_on("shown.files", cx));
                    self.store_settings(cx);
                }
                self.desk.look_into(Some(&path.replace('\\', "/")));
                self.show_panel(Some(Tab::Files), cx);
            }
            WidgetAct::Page(address) => self.open_link(address, cx),
        }
        self.settle(cx);
        cx.notify();
    }

    // Moving

    pub(super) fn carries(&self, cx: &App) -> bool {
        self.held(cx).is_some()
    }

    /// The widget that is being carried now.
    fn held(&self, cx: &App) -> Option<&Held> {
        let held = self.widgets.held.as_ref();
        #[cfg(feature = "pictures")]
        if self.widgets.posed {
            return held;
        }
        held.filter(|_| cx.has_active_drag())
    }

    fn move_widget(
        &mut self,
        id: &str,
        place: WidgetPlace,
        before: Option<&str>,
        at: Option<(u16, u16)>,
        cx: &mut Context<Self>,
    ) {
        self.widgets.held = None;
        self.open = None;
        self.desk.move_widget(id, place, before, at);
        self.settle(cx);
        cx.notify();
    }

    /// Sets it down over the conversation, where the pointer let go of it.
    fn float(&mut self, held: &Held, window: &Window, cx: &mut Context<Self>) {
        let (area, size) = {
            let spots = self.widgets.spots.borrow();
            let floats = self.desk.widget(&held.id);
            let floats = floats.is_some_and(|kept| kept.widget.place == WidgetPlace::Floating);
            let size = spots.get(&held.id).filter(|_| floats).map(|spot| spot.size);
            let usual = gpui::size(px(FLOATS), px(150.));
            (spots.get("").copied(), size.unwrap_or(usual))
        };
        let Some(area) = area else {
            return;
        };
        let corner = window.mouse_position() - held.at - area.origin;
        let share = |at: Pixels, room: Pixels| {
            if room <= px(0.) {
                return 0;
            }
            ((at / room).clamp(0., 1.) * 1000.).round() as u16
        };
        let at = (
            share(corner.x, area.size.width - size.width),
            share(corner.y, area.size.height - size.height),
        );
        self.move_widget(&held.id, WidgetPlace::Floating, None, Some(at), cx);
    }

    /// Where a carried widget can be put down, while one is carried.
    fn zone(&self, place: WidgetPlace, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        self.held(cx)?;
        let look = theme(cx);
        let (hover, edge) = (look.hover, look.silver);
        Some(
            div()
                .id(named("zone", place.id()))
                .named(tr!("Move to: {label}", label = say::widget_place(place)))
                .min_h(look.space(40.))
                .px(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(look.round(9.))
                .border_1()
                .border_dashed()
                .border_color(look.line_strong)
                .text_size(look.size(12.5))
                .text_color(look.text_3)
                .drag_over::<Held>(move |style, _, _, _| style.bg(hover).border_color(edge))
                .on_drop(cx.listener(move |this, held: &Held, _, cx| {
                    this.move_widget(&held.id.clone(), place, None, None, cx);
                }))
                .child(say::widget_place(place)),
        )
    }

    /// Takes a carried widget in front of this one.
    fn takes_before(
        &self,
        slot: Stateful<Div>,
        kept: &KeptWidget,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(held) = self.held(cx) else {
            return slot;
        };
        if held.id == kept.widget.id {
            return slot.opacity(0.4);
        }
        let (edge, id, place) = (theme(cx).silver, kept.widget.id.clone(), kept.widget.place);
        slot.drag_over::<Held>(move |style, _, _, _| style.border_t_2().border_color(edge))
            .on_drop(cx.listener(move |this, held: &Held, _, cx| {
                this.move_widget(&held.id.clone(), place, Some(&id), None, cx);
            }))
    }

    fn carried(
        &self,
        head: Stateful<Div>,
        kept: &KeptWidget,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let held = Held {
            id: kept.widget.id.clone(),
            title: kept.widget.title.clone().into(),
            at: Point::default(),
        };
        let shell = cx.entity().downgrade();
        head.on_drag(held, move |held, at, _, cx| {
            let held = Held { at, ..held.clone() };
            let title = held.title.clone();
            shell
                .update(cx, |this, cx| {
                    this.widgets.held = Some(held);
                    this.open = None;
                    cx.notify();
                })
                .ok();
            cx.new(|_| Carried(title))
        })
    }

    // The menu

    fn widget_button(&self, kept: &KeptWidget, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let id = kept.widget.id.clone();
        let open = Open::Widget(key(&id));
        let label = tr!("{name}: more", name = kept.widget.title);
        let menu = (self.open == Some(open)).then(|| {
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(self.widget_menu(kept, cx)),
            )
            .with_priority(2)
        });
        div()
            .flex_none()
            .child(
                icon_button(named("widget more", &id), "ellipsis", label, cx)
                    .size(theme(cx).space(24.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.widgets.moves = false;
                        this.toggle(open, window, cx);
                    })),
            )
            .child(div().flex().justify_end().children(menu))
    }

    fn widget_menu(&self, kept: &KeptWidget, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let widget = &kept.widget;
        let id = widget.id.clone();
        let body = div()
            .id("widget menu")
            .role(Role::Menu)
            .w(px(232.))
            .p(px(5.))
            .text_size(look.size(13.5))
            .text_color(look.text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        if self.widgets.moves {
            let places = WidgetPlace::ALL.into_iter().map(|place| {
                let id = id.clone();
                let here = place == widget.place;
                self.choice(
                    place.id(),
                    if here { "check" } else { "" },
                    say::widget_place(place),
                    cx,
                )
                .aria_selected(here)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if here {
                        this.dismiss(cx);
                    } else {
                        this.move_widget(&id, place, None, None, cx);
                    }
                }))
            });
            return floating("widget places", body.children(places), cx).into_any_element();
        }
        let before = self
            .desk
            .widgets_at(widget.place)
            .take_while(|other| other.widget.id != id)
            .last()
            .map(|other| other.widget.id.clone());
        let place = widget.place;
        let everywhere = kept.project.is_none();
        let (moved, read, spread, gone) = (id.clone(), id.clone(), id.clone(), id);
        let body = body
            .child(
                self.choice("widget move", "arrow-right-left", tr!("Move to"), cx)
                    .child(div().flex_1())
                    .child(icon_at("chevron-right", px(14.), look.text_3))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.widgets.moves = true;
                        cx.notify();
                    })),
            )
            .children(before.map(|before| {
                self.choice("widget up", "arrow-up", tr!("Move up"), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.move_widget(&moved, place, Some(&before), None, cx);
                    }))
            }))
            .when(widget.source.is_some(), |menu| {
                menu.child(
                    self.choice("widget read", "refresh", tr!("Refresh"), cx)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.desk.read_widget(&read, now_ms());
                            this.settle(cx);
                            cx.notify();
                        })),
                )
            })
            .child(
                self.choice("widget spread", "folder", tr!("Show in every project"), cx)
                    .aria_selected(everywhere)
                    .when(everywhere, |row| {
                        row.child(div().flex_1())
                            .child(icon_at("check", px(14.), look.text_2))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = None;
                        this.desk.show_widget_everywhere(&spread, !everywhere);
                        this.settle(cx);
                        cx.notify();
                    })),
            )
            .child(
                self.choice("widget remove", "trash", tr!("Remove"), cx)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open = None;
                        this.take_away(&gone, cx);
                    })),
            )
            .children(self.made_in(kept, &look, cx));
        floating("widget menu", body, cx).into_any_element()
    }

    /// The chat it was made in, which it opens.
    fn made_in(
        &self,
        kept: &KeptWidget,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let chat = kept.chat?;
        let name = self.desk.row(chat)?.name().to_owned();
        let (hover, focus) = (look.hover, look.accent_ink);
        Some(
            div()
                .mt(px(5.))
                .pt(px(5.))
                .border_t_1()
                .border_color(look.line)
                .child(
                    div()
                        .id("widget chat")
                        .role(Role::MenuItem)
                        .named(tr!("Made in {name}", name))
                        .tab_index(0)
                        .h(look.space(31.))
                        .px(px(9.))
                        .flex()
                        .items_center()
                        .rounded(look.round(8.))
                        .text_size(look.size(12.5))
                        .text_color(look.text_3)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .focus_visible(move |style| style.border_1().border_color(focus))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(tr!("Made in {name}", name)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open = None;
                            this.leave_place();
                            this.show_chat(chat, cx);
                        })),
                ),
        )
    }

    pub(super) fn take_away(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(kept) = self.desk.remove_widget(id) {
            let words = tr!("{name} removed", name = kept.widget.title);
            self.widgets.back = Some(Back::Save(Box::new(kept)));
            self.say(words.into(), Some(Undo::Widget), cx);
        }
        self.settle(cx);
        cx.notify();
    }

    // The cards

    /// The title of a card. It folds the card, and it is what a card is carried by.
    fn widget_head(&self, kept: &KeptWidget, cx: &mut Context<Self>) -> Stateful<Div> {
        let look = theme(cx).clone();
        let id = kept.widget.id.clone();
        let folded = self.widgets.folded.contains(&id);
        let group = SharedString::from(format!("widget {id}"));
        let focus = look.accent_ink;
        let shown = self.open == Some(Open::Widget(key(&id)));
        let title = div()
            .id(named("widget title", &id))
            .role(Role::Button)
            .named(kept.widget.title.clone())
            .aria_expanded(!folded)
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .h(look.space(26.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(look.round(6.))
            .cursor_pointer()
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(kept.widget.title.clone()),
            )
            .when(folded, |title| {
                title.child(icon_at("chevron-right", px(12.), look.text_3))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.widgets.folded.remove(&id) {
                    this.widgets.folded.insert(id.clone());
                }
                this.settle(cx);
                cx.notify();
            }));
        div()
            .id(named("widget head", &kept.widget.id))
            .flex()
            .items_center()
            .child(self.carried(title, kept, cx))
            .child(
                // Its dots end where the content ends.
                div()
                    .mr(px(-4.))
                    .when(!shown, |slot| {
                        slot.opacity(0.)
                            .group_hover(group, |style| style.opacity(1.))
                            .hover(|style| style.opacity(1.))
                    })
                    .child(self.widget_button(kept, cx)),
            )
    }

    /// Title and content. `most` is how high the content grows before it scrolls.
    fn widget_card(
        &self,
        kept: &KeptWidget,
        most: Option<f32>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = theme(cx).clone();
        let id = &kept.widget.id;
        let folded = self.widgets.folded.contains(id);
        let card = div()
            .id(named("widget", id))
            .role(Role::Group)
            .aria_label(kept.widget.title.clone())
            .group(SharedString::from(format!("widget {id}")))
            .relative()
            .text_size(look.size(13.))
            .child(measured(id, &self.widgets.spots))
            .child(self.widget_head(kept, cx))
            .when(!folded, |card| {
                card.child(
                    div()
                        .id(named("widget body", id))
                        .pt(look.space(4.))
                        .map(|body| match most {
                            Some(most) => body.max_h(px(most)).overflow_y_scroll(),
                            None => body,
                        })
                        .child(self.widget_body(kept, cx)),
                )
            });
        self.takes_before(card, kept, cx)
    }

    fn widget_body(&self, kept: &KeptWidget, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let id = kept.widget.id.clone();
        let words = |text: String| {
            div()
                .text_size(look.size(12.5))
                .text_color(look.text_3)
                .child(text)
        };
        let Some(reading) = self.desk.widget_shows(&id) else {
            return div().h(look.space(20.)).into_any_element();
        };
        match &reading.state {
            WidgetState::Asks => self.widget_asks(kept, cx).into_any_element(),
            WidgetState::Off(why) => words(why.clone()).into_any_element(),
            WidgetState::Failed(why) => {
                let name = tr!("{name}: try again", name = kept.widget.title);
                let button = quiet(named("widget again", &id), tr!("Try again"), cx)
                    .aria_label(name)
                    .ml(px(-9.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.desk.read_widget(&id, now_ms());
                        this.settle(cx);
                        cx.notify();
                    }));
                words(why.clone())
                    .child(div().flex().pt(px(4.)).child(button))
                    .into_any_element()
            }
            WidgetState::Ready => {
                let missing = reading.missing.join(", ");
                div()
                    .flex()
                    .flex_col()
                    .gap(look.space(9.))
                    .children(self.widget_parts(kept, &reading.parts, &look, cx))
                    .when(reading.parts.is_empty(), |body| {
                        body.child(words(tr!("Nothing to show").to_owned()))
                    })
                    .when(!missing.is_empty(), |body| {
                        body.child(words(tr!("Not found: {missing}", missing)))
                    })
                    .into_any_element()
            }
        }
    }

    /// What it wants to run or read, in the fixed colors of a question.
    fn widget_asks(&self, kept: &KeptWidget, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let trust = trust::colors();
        let look = theme(cx);
        let id = kept.widget.id.clone();
        let (what, code) = match &kept.widget.source {
            Some(source @ WidgetSource::Command(_)) => (tr!("Runs a command"), source.words()),
            Some(source) => (tr!("Reads a page"), source.words()),
            None => ("", String::new()),
        };
        // A yes for a page counts for its whole host, as everywhere else. The address
        // alone does not say that.
        let site = match &kept.widget.source {
            Some(WidgetSource::Page(address)) => {
                let host = host(address).unwrap_or(address.as_str());
                Some(tr!("Allows every page of {host} in this project", host))
            }
            _ => None,
        };
        let covers: SharedString = match &site {
            Some(site) => site.clone().into(),
            None => tr!("Exactly this command in this project").into(),
        };
        let name = tr!("{name}: always allow", name = kept.widget.title);
        div()
            .rounded(px(10.))
            .bg(trust.surface)
            .border_1()
            .border_color(trust.line)
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(12.5))
            .text_color(trust.text)
            .child(what)
            .child(
                div()
                    .id(named("widget source", &id))
                    .max_h(px(96.))
                    .overflow_y_scroll()
                    .p(px(8.))
                    .rounded(px(7.))
                    .bg(trust.code)
                    .font_family(look.mono.clone())
                    .text_size(px(12.))
                    .child(code),
            )
            .child(
                div()
                    .text_color(trust.text_2)
                    .child(often(kept))
                    .children(site.map(|site| div().child(site))),
            )
            .child(
                press(named("widget allow", &id), &name, true, &trust)
                    .h(px(30.))
                    .rounded(px(8.))
                    .child(tr!("Always allow"))
                    .aria_description(covers.clone())
                    .tooltip(tip(covers))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let asked = this.widgets.asks.get(&id);
                        if asked.is_some_and(|(_, since)| since.elapsed() >= SETTLES) {
                            this.desk.allow_widget(&id);
                            this.settle(cx);
                            cx.notify();
                        }
                    })),
            )
    }

    // The parts

    fn widget_parts(
        &self,
        kept: &KeptWidget,
        parts: &[DrawnPart],
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let figures = parts
            .iter()
            .filter(|part| matches!(part, DrawnPart::Value { .. }));
        // One figure alone is what the widget is for. A row above the message box stays low.
        let alone = figures.count() == 1
            && matches!(parts[0], DrawnPart::Value { .. })
            && kept.widget.place != WidgetPlace::AboveMessage;
        let id = kept.widget.id.as_str();
        let mut drawn: Vec<AnyElement> = Vec::new();
        let mut buttons: Vec<AnyElement> = Vec::new();
        for (ix, part) in parts.iter().enumerate() {
            if let DrawnPart::Button { label, act } = part {
                buttons.push(self.widget_press(id, ix, label, act, look, cx));
                continue;
            }
            if !buttons.is_empty() {
                drawn.push(together(std::mem::take(&mut buttons)));
            }
            drawn.push(match part {
                DrawnPart::Text { text, tone } => said(text, *tone, look),
                DrawnPart::Value { label, value, note } if alone => {
                    figure(label, value, note, look)
                }
                DrawnPart::Value { label, value, note } if note.is_empty() && goes_on(label) => {
                    said(&figure_text(label, value), WidgetTone::Plain, look)
                }
                DrawnPart::Value { label, value, note } => pair(label, value, note, look),
                DrawnPart::Progress {
                    label,
                    value,
                    share,
                } => progress(label, value, *share, look),
                DrawnPart::List { items } => list_of(items, look),
                DrawnPart::Checklist { items } => checklist(items, look),
                DrawnPart::Table { columns, rows } => table(columns, rows, look),
                DrawnPart::Chart {
                    shape,
                    label,
                    points,
                    unit,
                } => chart(&format!("{id} {ix}"), *shape, label, points, unit, look),
                DrawnPart::Button { .. } => continue,
            });
        }
        if !buttons.is_empty() {
            drawn.push(together(buttons));
        }
        drawn
    }

    fn widget_press(
        &self,
        id: &str,
        ix: usize,
        label: &str,
        act: &WidgetAct,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (WidgetAct::Say(target) | WidgetAct::File(target) | WidgetAct::Page(target)) = act;
        let short: String = target.chars().take(200).collect();
        let label = SharedString::from(label.to_owned());
        let does = act.clone();
        button_for(
            named("widget act", &format!("{id} {ix}")),
            label.clone(),
            label,
            cx,
        )
        .h(look.space(28.))
        .px(px(10.))
        .text_size(look.size(12.5))
        .when(matches!(act, WidgetAct::Page(_)), |button| {
            button.child(icon_at("external-link", px(12.), look.text_3))
        })
        // Where it leads is seen before it is pressed.
        .tooltip(tip(short))
        .on_click(cx.listener(move |this, _, window, cx| this.press_widget(&does, window, cx)))
        .into_any_element()
    }

    // The places

    pub(super) fn sidebar_widgets(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let zone = self.zone(WidgetPlace::Sidebar, cx);
        let kept = self.at(WidgetPlace::Sidebar, cx);
        if kept.is_empty() && zone.is_none() {
            return None;
        }
        let cards = div()
            .id("sidebar widgets")
            .min_h_0()
            .overflow_y_scroll()
            .children(kept.iter().map(|kept| {
                self.widget_card(kept, Some(240.), cx)
                    .border_t_1()
                    .border_color(look.line)
                    .px(px(17.))
                    .pt(look.space(7.))
                    .pb(look.space(11.))
            }));
        Some(
            div()
                .flex_none()
                .max_h(relative(0.5))
                .flex()
                .flex_col()
                .child(cards)
                .children(zone.map(|zone| zone.flex_none().mx(px(12.)).my(px(8.)))),
        )
    }

    pub(super) fn widgets_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let zone = self.zone(WidgetPlace::SidePanel, cx);
        let kept = self.at(WidgetPlace::SidePanel, cx);
        div()
            .children(kept.iter().enumerate().map(|(ix, kept)| {
                self.widget_card(kept, None, cx)
                    .pt(look.space(9.))
                    .pb(look.space(13.))
                    .when(ix > 0, |card| card.border_t_1().border_color(look.line))
            }))
            .children(zone)
            .into_any_element()
    }

    /// Where the panel would open. It lies over the conversation, so that nothing moves.
    pub(super) fn panel_zone(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.tab(cx) == Some(Tab::Widgets) {
            return None;
        }
        let zone = self.zone(WidgetPlace::SidePanel, cx)?;
        let look = theme(cx).clone();
        Some(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .map(|zone| {
                    if look.panel_left {
                        zone.left_0()
                    } else {
                        zone.right_0()
                    }
                })
                .w(px(148.))
                .p(px(8.))
                .flex()
                .child(
                    zone.flex_1()
                        .stands_on(look.float(), look.round(12.))
                        .border_1()
                        .border_color(look.rim())
                        .shadow(look.floating()),
                ),
        )
    }

    /// A line each above the message box, which opens to everything.
    pub(super) fn widget_rows(&self, look: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let kept = self.at(WidgetPlace::AboveMessage, cx);
        let rows = kept.iter().map(|kept| {
            let id = kept.widget.id.clone();
            let reading = self.desk.widget_shows(&id);
            let asks = reading.is_some_and(|reading| reading.state == WidgetState::Asks);
            let open = asks || self.widgets.opened.contains(&id);
            let short = match reading.map(|reading| (&reading.state, &reading.parts)) {
                Some((WidgetState::Ready, parts)) => in_short(parts),
                Some((WidgetState::Off(why) | WidgetState::Failed(why), _)) => why.clone(),
                _ => String::new(),
            };
            let (hover, focus) = (look.hover, look.accent_ink);
            let toggled = id.clone();
            let line = div()
                .id(named("widget title", &id))
                .role(Role::Button)
                .named(kept.widget.title.clone())
                .aria_value(short.clone())
                .aria_expanded(open)
                .tab_index(0)
                .flex_1()
                .min_w_0()
                .h_full()
                .min_h(look.space(28.))
                .flex()
                .items_center()
                .gap(px(10.))
                .cursor_pointer()
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(icon("layout-dashboard", look.text_3))
                .child(div().flex_none().child(kept.widget.title.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text_3)
                        .when(!open, |slot| slot.child(short)),
                )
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
                    if !this.widgets.opened.remove(&toggled) {
                        this.widgets.opened.insert(toggled.clone());
                    }
                    cx.notify();
                }));
            let row = div()
                .id(named("widget row", &id))
                .w_full()
                .child(
                    self.bar(look)
                        .rounded(look.round(11.))
                        .hover(move |style| style.bg(hover))
                        .child(self.carried(line, kept, cx))
                        .child(self.widget_button(kept, cx)),
                )
                .when(open, |row| {
                    row.child(
                        div()
                            .id(named("widget body", &id))
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .px(px(13.))
                            .pb(look.space(11.))
                            .child(self.widget_body(kept, cx)),
                    )
                });
            self.takes_before(row, kept, cx).into_any_element()
        });
        let mut rows: Vec<AnyElement> = rows.collect();
        if let Some(zone) = self.zone(WidgetPlace::AboveMessage, cx) {
            rows.push(zone.m(px(6.)).into_any_element());
        }
        rows
    }

    /// One figure each in the status bar. The rest opens above it.
    pub(super) fn widget_numbers(&self, look: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let kept = self.at(WidgetPlace::StatusBar, cx);
        let items = kept.iter().map(|kept| {
            let id = &kept.widget.id;
            let open = Open::Peek(key(id));
            let title = kept.widget.title.clone();
            let words = match self.desk.widget_shows(id) {
                Some(reading) if reading.state == WidgetState::Ready => {
                    let short = in_short_named(&title, &reading.parts);
                    let short: String = short.chars().take(40).collect();
                    if short.is_empty() {
                        title.clone()
                    } else {
                        short
                    }
                }
                _ => title.clone(),
            };
            // Its menu opens from the card, so the card stays with it.
            let shown = [open, Open::Widget(key(id))];
            let card = self.open.filter(|open| shown.contains(open)).map(|_| {
                let body = div()
                    .id("widget peek")
                    .w(px(FLOATS))
                    .px(px(14.))
                    .py(look.space(9.))
                    .text_color(look.text)
                    .on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                        if this.open == Some(open) {
                            this.dismiss(cx);
                        }
                    }))
                    .child(self.widget_card(kept, Some(320.), cx));
                self.over(floating("widget peek", body, cx))
                    .into_any_element()
            });
            let number = self
                .number(named("bar widget", id), words, title, cx)
                .aria_expanded(card.is_some())
                .on_click(cx.listener(move |this, _, window, cx| this.toggle(open, window, cx)));
            let number = self.carried(number, kept, cx);
            div()
                .relative()
                .child(self.takes_before(number, kept, cx))
                .children(card)
                .into_any_element()
        });
        let mut items: Vec<AnyElement> = items.collect();
        if let Some(zone) = self.zone(WidgetPlace::StatusBar, cx) {
            items.push(zone.min_h(look.space(24.)).into_any_element());
        }
        items
    }

    pub(super) fn home_widgets(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let zone = self.zone(WidgetPlace::NewChat, cx);
        let kept = self.at(WidgetPlace::NewChat, cx);
        if kept.is_empty() && zone.is_none() {
            return None;
        }
        Some(
            div()
                .w_full()
                .max_w(look.chat_width)
                .pt(look.space(18.))
                .flex()
                .flex_wrap()
                .gap(px(10.))
                .children(kept.iter().map(|kept| {
                    self.widget_card(kept, Some(260.), cx)
                        .flex_1()
                        .min_w(px(210.))
                        .px(px(14.))
                        .pt(look.space(7.))
                        .pb(look.space(13.))
                        .rounded(look.round(12.))
                        .bg(look.metal(look.surface))
                        .border_1()
                        .border_color(look.line)
                        .shadow(look.resting())
                }))
                .children(zone.map(|zone| zone.w_full())),
        )
    }

    /// The ones over the conversation, and the place to put more.
    pub(super) fn floating_widgets(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut layers: Vec<AnyElement> = Vec::new();
        if self.has_widgets(cx) {
            layers.push(measured("", &self.widgets.spots).into_any_element());
        }
        for kept in self.at(WidgetPlace::Floating, cx) {
            let (x, y) = kept.at.unwrap_or((960, 40));
            let (x, y) = (f32::from(x) / 1000., f32::from(y) / 1000.);
            let card = div()
                .occlude()
                .w(px(FLOATS))
                .stands_on(look.float(), look.round(12.))
                .child(
                    self.widget_card(&kept, Some(320.), cx)
                        .px(px(14.))
                        .pt(look.space(7.))
                        .pb(look.space(12.)),
                )
                .border_1()
                .border_color(look.rim())
                .shadow(look.floating());
            layers.push(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .child(room(y))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .child(room(x))
                            .child(div().flex_none().child(card))
                            .child(room(1. - x)),
                    )
                    .child(room(1. - y))
                    .into_any_element(),
            );
        }
        layers
    }

    /// While a widget is carried, the conversation takes it where it is let go.
    pub(super) fn takes_floating(
        &self,
        area: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.carries(cx) || self.in_market {
            return area;
        }
        area.on_drop(cx.listener(|this, held: &Held, window, cx| {
            // Only this one knows where in its title it was taken.
            let held = this.widgets.held.clone().unwrap_or_else(|| held.clone());
            this.float(&held, window, cx);
        }))
    }

    #[cfg(feature = "pictures")]
    pub fn show_widget_menu(&mut self, id: &str, moves: bool, cx: &mut Context<Self>) {
        self.widgets.moves = moves;
        self.open = Some(Open::Widget(key(id)));
        cx.notify();
    }

    /// The questions came just now, or long enough ago to have been read.
    #[cfg(test)]
    pub fn widgets_ask_now(&mut self) {
        for (_, since) in self.widgets.asks.values_mut() {
            *since = Instant::now();
        }
    }

    #[cfg(test)]
    pub fn widgets_wait_to_answer(&mut self) {
        for (_, since) in self.widgets.asks.values_mut() {
            *since = Instant::now().checked_sub(SETTLES).expect("a moment ago");
        }
    }

    /// As while the pointer carries it.
    #[cfg(feature = "pictures")]
    pub fn carry_for_picture(&mut self, id: Option<&str>, cx: &mut Context<Self>) {
        self.widgets.held = id.map(|id| Held {
            id: id.to_owned(),
            title: SharedString::default(),
            at: Point::default(),
        });
        self.widgets.posed = id.is_some();
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn peek_at(&mut self, id: &str, cx: &mut Context<Self>) {
        self.open = Some(Open::Peek(key(id)));
        cx.notify();
    }

    #[cfg(feature = "pictures")]
    pub fn open_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.widgets.opened.insert(id.to_owned());
        cx.notify();
    }
}

fn together(buttons: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .children(buttons)
        .into_any_element()
}

fn said(text: &str, tone: WidgetTone, look: &Theme) -> AnyElement {
    div()
        .line_height(relative(1.45))
        .map(|said| match tone {
            WidgetTone::Strong => said.text_color(look.text).font_weight(FontWeight::MEDIUM),
            WidgetTone::Plain => said.text_color(look.text_2),
            WidgetTone::Quiet => said.text_color(look.text_3).text_size(look.size(12.)),
        })
        .child(text.to_owned())
        .into_any_element()
}

fn figure(label: &str, value: &str, note: &str, look: &Theme) -> AnyElement {
    let about = [label, note].into_iter().filter(|text| !text.is_empty());
    let about = about.collect::<Vec<_>>().join(", ");
    div()
        .child(
            div()
                .font_family(look.display.clone())
                .font_weight(FontWeight(350.))
                .text_size(look.size(24.))
                .line_height(relative(1.25))
                .text_color(look.text)
                .child(value.to_owned()),
        )
        .when(!about.is_empty(), |figure| {
            figure.child(
                div()
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(about),
            )
        })
        .into_any_element()
}

fn pair(label: &str, value: &str, note: &str, look: &Theme) -> AnyElement {
    div()
        .child(
            div()
                .flex()
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text_3)
                        .child(label.to_owned()),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text)
                        .child(value.to_owned()),
                ),
        )
        .when(!note.is_empty(), |pair| {
            pair.child(
                div()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(note.to_owned()),
            )
        })
        .into_any_element()
}

fn progress(label: &str, value: &str, share: Option<u16>, look: &Theme) -> AnyElement {
    div()
        .child(pair(label, value, "", look))
        .children(share.map(|share| {
            div()
                .pt(px(6.))
                .child(bar(f32::from(share) / 1000., look.silver, look.line_strong))
        }))
        .into_any_element()
}

fn list_of(items: &[String], look: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(look.space(5.))
        .text_color(look.text_2)
        .line_height(relative(1.4))
        .children(items.iter().map(|item| div().child(item.clone())))
        .into_any_element()
}

fn checklist(items: &[(String, bool)], look: &Theme) -> AnyElement {
    let rows = items.iter().map(|(text, done)| {
        div()
            .flex()
            .gap(px(8.))
            .line_height(relative(1.4))
            .text_color(if *done { look.text_3 } else { look.text_2 })
            .child(
                div()
                    .flex_none()
                    .h(look.size(13. * 1.4))
                    .w(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(if *done {
                        icon_at("check", px(14.), look.text_3).into_any_element()
                    } else {
                        div()
                            .size(px(12.))
                            .rounded(px(3.5))
                            .border_1()
                            .border_color(look.text_3)
                            .into_any_element()
                    }),
            )
            .child(div().flex_1().min_w_0().child(text.clone()))
    });
    div()
        .flex()
        .flex_col()
        .gap(look.space(5.))
        .children(rows)
        .into_any_element()
}

fn table(columns: &[String], rows: &[Vec<String>], look: &Theme) -> AnyElement {
    let count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let count = count.max(columns.len());
    // Figures are compared from the right.
    let figures: Vec<bool> = (0..count)
        .map(|ix| {
            let mut cells = rows
                .iter()
                .filter_map(|row| row.get(ix))
                .filter(|cell| !cell.is_empty())
                .peekable();
            let is_figure = |cell: &String| {
                let start = cell.trim_start_matches(['-', '+', '$', '\u{20ac}']);
                start.starts_with(|letter: char| letter.is_ascii_digit())
            };
            cells.peek().is_some() && cells.all(is_figure)
        })
        .collect();
    let line = |cells: &[String], color: Hsla| {
        let cells: Vec<Div> = (0..count)
            .map(|ix| {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(ix > 0 && figures[ix], |cell| cell.text_right())
                    .child(cells.get(ix).cloned().unwrap_or_default())
            })
            .collect();
        div()
            .flex()
            .gap(px(10.))
            .py(look.space(5.))
            .text_size(look.size(12.5))
            .text_color(color)
            .children(cells)
    };
    div()
        .children((!columns.is_empty()).then(|| line(columns, look.text_3)))
        .children(rows.iter().enumerate().map(|(ix, row)| {
            let first = ix == 0 && columns.is_empty();
            line(row, look.text_2).when(!first, |row| row.border_t_1().border_color(look.line))
        }))
        .into_any_element()
}

/// Bars from zero, or one line. A point says what it is when the pointer is on it.
fn chart(
    id: &str,
    shape: WidgetShape,
    label: &str,
    points: &[(String, String)],
    unit: &str,
    look: &Theme,
) -> AnyElement {
    const HEIGHT: f32 = 64.;
    let values: Vec<f32> = points.iter().map(|(_, value)| number(value)).collect();
    let high = values.iter().copied().fold(f32::MIN, f32::max);
    let low = values.iter().copied().fold(f32::MAX, f32::min);
    let (high, low) = match shape {
        WidgetShape::Bars => (high.max(0.), low.min(0.)),
        WidgetShape::Line => (high, low),
    };
    let span = high - low;
    // From the top, in parts of the height.
    let height = move |value: f32| {
        if span > 0. {
            (high - value) / span
        } else {
            0.5
        }
    };
    // Every bar has its name and its number while there is room for them.
    let longest = points.iter().map(|(name, value)| {
        let value = value.chars().count() + unit.chars().count();
        value.max(name.chars().count())
    });
    let few = points.len() * longest.max().unwrap_or(0) <= 36;
    let numbered = few && shape == WidgetShape::Bars;
    let color = look.silver;
    let says = |(name, value): &(String, String)| {
        if name.is_empty() {
            format!("{value}{unit}")
        } else {
            format!("{name}: {value}{unit}")
        }
    };
    let gap = match points.len() {
        _ if few => 8.,
        ..=40 => 3.,
        _ => 1.,
    };
    let columns = points.iter().enumerate().map(|(ix, point)| {
        let group = SharedString::from(format!("{id} {ix}"));
        let at = height(values[ix]);
        let mark = match shape {
            WidgetShape::Bars => {
                let zero = height(0.);
                let (top, long) = (at.min(zero), (at - zero).abs());
                let bar = div()
                    .w_full()
                    .max_w(px(26.))
                    .h_full()
                    .map(|bar| {
                        if values[ix] < 0. {
                            bar.rounded_b(px(3.))
                        } else {
                            bar.rounded_t(px(3.))
                        }
                    })
                    .bg(color.opacity(0.72))
                    .group_hover(group.clone(), move |style| style.bg(color));
                div()
                    .absolute()
                    .top(relative(top))
                    .left(px(gap / 2.))
                    .right(px(gap / 2.))
                    .h(relative(long))
                    .when(values[ix] != 0., |slot| slot.min_h(px(2.)))
                    .flex()
                    .justify_center()
                    .child(bar)
            }
            WidgetShape::Line => div()
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .top(relative(at))
                        .mt(px(-3.5))
                        .size(px(7.))
                        .rounded_full()
                        .bg(look.text),
                )
                // The last point is where it stands now.
                .opacity(if ix + 1 == points.len() { 1. } else { 0. })
                .group_hover(group.clone(), |style| style.opacity(1.)),
        };
        div()
            .id(named("point", &format!("{id} {ix}")))
            .role(Role::Image)
            .aria_label(says(point))
            .group(group)
            .relative()
            .flex_1()
            .h_full()
            .tooltip(tip(says(point)))
            .child(mark)
    });
    let path = (shape == WidgetShape::Line && points.len() > 1).then(|| {
        let count = values.len() as f32;
        let places: Vec<(f32, f32)> = values
            .iter()
            .enumerate()
            .map(|(ix, value)| ((ix as f32 + 0.5) / count, height(*value)))
            .collect();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let mut path = PathBuilder::stroke(px(2.));
                for (ix, (x, y)) in places.iter().enumerate() {
                    let spot = point(
                        bounds.left() + bounds.size.width * *x,
                        bounds.top() + bounds.size.height * *y,
                    );
                    if ix == 0 {
                        path.move_to(spot);
                    } else {
                        path.line_to(spot);
                    }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .absolute()
        .inset_0()
    });
    let names: Vec<String> = if few {
        points.iter().map(|(name, _)| name.clone()).collect()
    } else {
        let ends = [points.first(), points.last()];
        ends.into_iter()
            .flatten()
            .map(|(name, _)| name.clone())
            .collect()
    };
    let small = |text: String| {
        div()
            .text_size(look.size(11.5))
            .text_color(look.text_3)
            .child(text)
    };
    div()
        .when(!label.is_empty(), |chart| {
            chart.child(
                div()
                    .pb(look.space(6.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_3)
                    .child(label.to_owned()),
            )
        })
        .when(numbered, |chart| {
            chart.child(div().flex().children(points.iter().map(|(_, value)| {
                small(format!("{value}{unit}"))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_center()
                    .text_color(look.text_2)
            })))
        })
        .child(
            div()
                .my(px(4.))
                .flex()
                .gap(px(8.))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .h(px(HEIGHT))
                        .flex()
                        .when(shape == WidgetShape::Bars && low >= 0., |plot| {
                            plot.border_b_1().border_color(look.line_strong)
                        })
                        .children(path)
                        .children(columns),
                )
                .children((!numbered).then(|| {
                    let end = |edge: f32| {
                        let at = values.iter().position(|value| *value == edge);
                        let value = at.map_or("0", |ix| points[ix].1.as_str());
                        small(format!("{value}{unit}")).line_height(relative(1.))
                    };
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .justify_between()
                        .text_right()
                        .child(end(high))
                        .when(low < high, |scale| scale.child(end(low)))
                })),
        )
        .when(names.iter().any(|name| !name.is_empty()), |chart| {
            chart.child(
                div()
                    .flex()
                    .when(!few, |axis| axis.justify_between())
                    .children(names.into_iter().map(|name| {
                        small(name)
                            .min_w_0()
                            .truncate()
                            .when(few, |name| name.flex_1().text_center())
                    })),
            )
        })
        .into_any_element()
}
