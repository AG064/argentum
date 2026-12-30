// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The panel beside the chat: its frame, the work of a run and what fills the context.
//! It is closed until somebody asks for it.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use argentum_view::say;
use argentum_view::{
    desk::{Back, Earlier},
    domain::widgets::WidgetPlace,
    panel::{Bar, Filled, Pace, Part, Piece, Sort, Tab, bars, pace, short, time, total},
    settings::Width,
    turn::{Outcome, Problem},
};
use gpui::{Hsla, KeyDownEvent, MouseButton};

use super::{
    side::{APART, apart},
    viewer::Page,
    *,
};
use crate::{
    kit::{counted, quiet, ring, tip},
    theme::Theme,
};

/// A chat keeps at least this much beside the panel. With less, the panel covers it.
const CHAT_NEEDS: f32 = 380.;

/// Steps of a long run that are shown at once.
const STEPS: usize = 60;

/// What the panel has open, beyond what the desk knows.
#[derive(Default)]
pub(super) struct Beside {
    /// Changed files whose lines are seen, by their path.
    pub lines: HashSet<String>,
    /// The same for the files that Git lists.
    pub git: HashSet<String>,
    /// The opened differences, as lines.
    pub diffs: HashMap<String, Page>,
    /// Every step of a long run.
    pub all_steps: bool,
    /// Every message of the chat, by its size.
    pub all_messages: bool,
    /// The request that is looked at. Nothing means the newest.
    pub request: Option<usize>,
    /// The file that is looked at, as lines.
    pub page: Option<(String, Page)>,
    pub scroll: ScrollHandle,
    /// The side whose edge is dragged, where that began, and how wide it was.
    pub drag: Option<(Width, Pixels, Pixels)>,
    /// What undoes the last time files were put back.
    pub back: Vec<Earlier>,
}

const fn color_of(sort: Sort, look: &Theme) -> Hsla {
    match sort {
        Sort::Model => look.silver,
        Sort::Reading => look.parts[0],
        Sort::Editing => look.parts[1],
        Sort::Commands => look.parts[2],
        Sort::Other => look.text_3,
        Sort::Waiting => look.parts[3],
    }
}

const fn color_in(part: Part, look: &Theme) -> Hsla {
    match part {
        Part::Summary => look.silver,
        Part::Chat => look.parts[0],
        Part::Tools => look.parts[2],
        Part::Instructions => look.parts[3],
    }
}

/// A part of the panel under its heading.
pub(super) fn part(
    title: &'static str,
    right: Option<AnyElement>,
    body: impl IntoElement,
    look: &Theme,
) -> Div {
    div()
        .w_full()
        .pt(look.space(18.))
        .child(
            div()
                .min_h(look.space(28.))
                .pb(look.space(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .text_size(look.size(12.5))
                .text_color(look.text_2)
                .child(
                    div()
                        .id(title)
                        .role(Role::Heading)
                        .named(title)
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .children(right),
        )
        .child(body)
}

/// What the numbers of a part count, at the right end of its title.
pub(super) fn unit(words: &'static str, look: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(look.size(12.))
        .text_color(look.text_3)
        .child(words)
}

/// Words with their values, in two columns. A colour stands beside the word, so the
/// text itself stays easy to read.
fn legend(rows: Vec<(SharedString, SharedString, Option<Hsla>)>, look: &Theme) -> Div {
    div()
        .w_full()
        .pt(look.space(10.))
        .grid()
        .grid_cols(2)
        .gap_x(px(22.))
        .gap_y(look.space(6.))
        .text_size(look.size(12.5))
        .children(rows.into_iter().map(|(word, value, color)| {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(
                    color.map(|color| div().flex_none().size(px(8.)).rounded(px(2.)).bg(color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text_2)
                        .child(word),
                )
                .child(div().flex_none().child(value))
        }))
}

/// Parts of a whole beside each other, with a gap that separates them.
fn strip(parts: Vec<(SharedString, u64, Hsla)>, rest: u64, look: &Theme) -> Div {
    let whole = parts.iter().map(|(_, part, _)| part).sum::<u64>() + rest;
    // Together over one, because less would leave a part of the strip empty.
    let share = |part: u64| part as f32 * 1_000. / whole.max(1) as f32;
    div()
        .w_full()
        .h(px(8.))
        .flex()
        .gap(px(2.))
        .children(
            parts
                .into_iter()
                .enumerate()
                .map(|(ix, (words, part, color))| {
                    div()
                        .id(("part", ix))
                        .min_w(px(3.))
                        .flex_basis(px(0.))
                        .flex_grow(share(part))
                        .h_full()
                        .rounded(px(2.))
                        .bg(color)
                        .tooltip(tip(words))
                }),
        )
        .when(rest > 0, |strip| {
            strip.child(
                div()
                    .flex_basis(px(0.))
                    .flex_grow(share(rest))
                    .h_full()
                    .rounded(px(2.))
                    .bg(look.hover),
            )
        })
}

/// A few quiet words where there is nothing to show.
pub(super) fn nothing(words: impl Into<SharedString>, look: &Theme) -> Div {
    div()
        .w_full()
        .pt(look.space(40.))
        .px(px(12.))
        .text_center()
        .text_color(look.text_2)
        .line_height(relative(1.5))
        .child(words.into())
}

pub(super) fn waits(id: &'static str, cx: &App) -> Div {
    div()
        .w_full()
        .pt(px(44.))
        .flex()
        .justify_center()
        .child(live_dot(id, cx))
}

impl Shell {
    /// The tabs there are here, by the settings that show them.
    pub(super) fn tabs(&self, cx: &App) -> Vec<Tab> {
        if self.is_closed() || !self.desk.ready() || self.in_market {
            return Vec::new();
        }
        let home = self.desk.is_home();
        let of_chat = |tab: &Tab| matches!(tab, Tab::Work | Tab::Context);
        Tab::ALL
            .into_iter()
            .filter(|tab| !(home && of_chat(tab)))
            .filter(|tab| match tab {
                Tab::Reader => self.has_reader(cx),
                Tab::Widgets => self.has_widgets_at(WidgetPlace::SidePanel, cx),
                _ => tab.shown_by().iter().any(|part| self.is_shown(part, cx)),
            })
            .collect()
    }

    /// The tab on screen.
    pub(super) fn tab(&self, cx: &App) -> Option<Tab> {
        let tab = self.desk.side().tab()?;
        self.tabs(cx).contains(&tab).then_some(tab)
    }

    pub fn show_panel(&mut self, tab: Option<Tab>, cx: &mut Context<Self>) {
        self.open = None;
        self.beside.scroll = ScrollHandle::new();
        self.desk.show_side(tab);
        self.settle(cx);
        cx.notify();
    }

    pub(super) fn turn_panel(&mut self, cx: &mut Context<Self>) {
        let tab = if self.tab(cx).is_some() {
            None
        } else {
            let tabs = self.tabs(cx);
            let last = self.desk.last_tab();
            if tabs.contains(&last) {
                Some(last)
            } else {
                tabs.first().copied()
            }
        };
        self.show_panel(tab, cx);
    }

    /// Whether the panel stands where the chat does, because both do not fit.
    pub(super) fn covers(&self, window: &Window, cx: &App) -> bool {
        let look = theme(cx);
        let mut width = room(window).width;
        if self.sidebar && !narrow(window) {
            width -= look.sidebar_width;
        }
        narrow(window) || width - look.panel_width < px(CHAT_NEEDS)
    }

    /// Takes what came for the panel.
    pub(super) fn fill_panel(&mut self, cx: &mut Context<Self>) {
        let read = self.desk.side().file().and_then(|file| {
            let text = file.text.as_ref()?.as_ref().ok()?;
            Some((file.path.clone(), text.clone()))
        });
        let kept = self.beside.page.as_ref();
        let same = match (&read, kept) {
            (Some((path, text)), Some((known, page))) => {
                path == known && Arc::ptr_eq(text, &page.text)
            }
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.beside.page = read.map(|(path, text)| {
                let page = Page::new(&path, text);
                (path, page)
            });
        }
        if let Some(returned) = self.desk.take_returned() {
            let count = returned.done.len();
            if count > 0 {
                let words = match returned.done.as_slice() {
                    [file] => tr!("{name} restored", name = name_of(&file.path)),
                    _ => count!(count, "{n} file restored", "{n} files restored"),
                };
                self.beside.back = returned.done;
                self.say(words.into(), Some(Undo::Back), cx);
            }
        }
    }

    pub(super) fn panel(&self, covers: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.tab(cx)?;
        let look = theme(cx).clone();
        let changed = self.desk.changed_files().len();
        let tabs = self.tabs(cx).into_iter().map(|one| {
            let on = one == tab;
            let (hover, focus) = (look.hover, look.accent_ink);
            let count = (one == Tab::Changes && changed > 0).then(|| changed.to_string());
            div()
                .id(one.label())
                .role(Role::Tab)
                .named(match &count {
                    Some(count) => format!("{}, {count}", one.label()),
                    None => one.label().to_owned(),
                })
                .aria_selected(on)
                .tab_index(0)
                .h(look.space(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(look.round(8.))
                .cursor_pointer()
                .text_color(if on { look.text } else { look.text_2 })
                .when(on, |tab| tab.bg(look.pressed))
                .hover(move |style| style.bg(hover))
                .focus_visible(move |style| style.border_1().border_color(focus))
                .child(one.label())
                .children(count.map(|count| {
                    div()
                        .text_size(look.size(12.))
                        .text_color(look.text_3)
                        .child(count)
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_panel(Some(one), cx);
                    if one == Tab::Reader {
                        this.wants_address(window, cx);
                    }
                }))
        });
        let head = div()
            .flex_none()
            .h(px(46.))
            .pl(px(8.))
            .pr(px(8.))
            .flex()
            .items_center()
            .gap(px(2.))
            .border_b_1()
            .border_color(look.line)
            .text_size(look.size(13.))
            .child(
                div()
                    .id("panel tabs")
                    .role(Role::TabList)
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .gap(px(2.))
                    .children(tabs),
            )
            .child(
                icon_button("close panel", "x", tr!("Close panel (Ctrl .)"), cx).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.show_panel(None, cx);
                        window.focus(&this.field.focus_handle(cx), cx);
                    }),
                ),
            );
        let body = match tab {
            Tab::Work => self.work_tab(&look, cx),
            Tab::Changes => self.changes_tab(&look, cx),
            Tab::Files => self.files_tab(&look, cx),
            Tab::Context => self.context_tab(&look, cx),
            Tab::Reader => self.reader_tab(&look, cx),
            Tab::Widgets => self.widgets_tab(&look, cx),
        };
        // These bring a list of their own.
        let body = if matches!(tab, Tab::Files | Tab::Reader) {
            div().flex_1().min_h_0().child(body)
        } else {
            div().flex_1().min_h_0().child(
                div()
                    .id("panel body")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.beside.scroll)
                    .px(px(16.))
                    .pb(look.space(28.))
                    .child(body),
            )
        };
        let under = covers.then(|| self.under_panel(&look, cx)).flatten();
        let width = look.panel_width;
        Some(
            div()
                .id("panel")
                .role(Role::Complementary)
                .named(tr!("Side panel"))
                .relative()
                .flex_none()
                .flex()
                .flex_col()
                .text_size(look.size(13.))
                .map(|panel| match (covers, look.panel_left) {
                    // It lies over the chat, so nothing may show through.
                    (true, _) => panel.absolute().inset_0().occlude().bg(look.sidebar),
                    _ if look.apart() => apart(panel, &look).w(width).mb(px(APART)).map(|panel| {
                        match look.panel_left {
                            true => panel.ml(px(APART)),
                            false => panel.mr(px(APART)),
                        }
                    }),
                    (false, true) => panel
                        .h_full()
                        .bg(look.pane().square())
                        .w(width)
                        .border_r_1()
                        .border_color(look.line),
                    (false, false) => panel
                        .h_full()
                        .bg(look.pane().square())
                        .w(width)
                        .border_l_1()
                        .border_color(look.line),
                })
                .child(head)
                .child(body)
                .children(under)
                .when(!covers, |panel| {
                    panel.child(self.edge(Width::Panel, look.panel_left, cx))
                })
                .into_any_element(),
        )
    }

    /// While the panel covers the chat, what waits for an answer is still seen.
    fn under_panel(&self, look: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let body = if matches!(self.desk.side().back(), Some(Back::Asks(_))) {
            self.asks_to_restore(look, cx)?.into_any_element()
        } else {
            self.desk.ask()?;
            div()
                .w_full()
                .min_h(look.space(40.))
                .flex()
                .items_center()
                .gap(px(10.))
                .child(dot(look.warn))
                .child(div().flex_1().child(tr!("Argentum needs you")))
                .child(
                    button("to question", tr!("Open"), cx)
                        .on_click(cx.listener(|this, _, _, cx| this.show_panel(None, cx))),
                )
                .into_any_element()
        };
        Some(
            div()
                .flex_none()
                .w_full()
                .px(px(16.))
                .py(px(8.))
                .border_t_1()
                .border_color(look.line)
                .child(body),
        )
    }

    /// The edge of a side, to drag it to another width.
    pub(super) fn edge(
        &self,
        side: Width,
        at_right: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let look = theme(cx);
        let held = self.beside.drag.is_some_and(|(held, ..)| held == side);
        let color = look.line_strong;
        div()
            .id(match side {
                Width::Sidebar => "sidebar edge",
                Width::Panel => "panel edge",
            })
            .group("edge")
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(9.))
            .map(|edge| {
                if at_right {
                    edge.right(px(-5.))
                } else {
                    edge.left(px(-5.))
                }
            })
            .flex()
            .justify_center()
            .occlude()
            .cursor_col_resize()
            .child(
                div()
                    .h_full()
                    .w(px(2.))
                    .when(held, |line| line.bg(color))
                    .group_hover("edge", move |line| line.bg(color)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                    let look = theme(cx);
                    let width = match side {
                        Width::Sidebar => look.sidebar_width,
                        Width::Panel => look.panel_width,
                    };
                    this.beside.drag = Some((side, event.position.x, width));
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// Follows the pointer while an edge is held.
    pub(super) fn drag_edge(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some((side, from, width)) = self.beside.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.beside.drag = None;
            return cx.notify();
        }
        let moved = event.position.x - from;
        let grows = side == Width::Sidebar || theme(cx).panel_left;
        let mut wanted = if grows { width + moved } else { width - moved };
        if side == Width::Panel {
            let mut room = room(window).width - px(CHAT_NEEDS);
            if self.sidebar {
                room -= theme(cx).sidebar_width;
            }
            wanted = wanted.min(room);
        }
        let wanted = f32::from(wanted).round() as i64;
        self.settings
            .update(cx, |settings, cx| settings.set_width(side, wanted, cx));
    }

    /// Why something is not shown, with the button that helps.
    pub(super) fn trouble(
        &self,
        problem: &Problem,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let act = problem.act;
        nothing(problem.text.clone(), look)
            .children(act.map(|act| {
                div().pt(look.space(14.)).flex().justify_center().child(
                    button("panel act", act.label(), cx).on_click(
                        cx.listener(move |this, _, window, cx| this.act(act, None, window, cx)),
                    ),
                )
            }))
            .into_any_element()
    }

    // Work

    fn work_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let plan = (self.is_shown("shown.plan", cx) && !self.desk.plan().is_empty()).then(|| {
            let steps = div()
                .id("plan steps")
                .role(Role::List)
                .children(self.plan_steps(look));
            part(tr!("Plan"), None, steps, look)
        });
        let work = match self.desk.side().work() {
            None => waits("reads work", cx).into_any_element(),
            Some(Err(problem)) => self.trouble(problem, look, cx),
            Some(Ok(work)) => match pace(work, self.desk.side().run()) {
                Some(pace) => {
                    let near = |at: usize| work.runs.get(at).map(|run| run.run_id);
                    let before = pace.place.checked_sub(2).and_then(near);
                    let after = near(pace.place);
                    self.pace(&pace, before, after, look, cx)
                }
                None if plan.is_some() => div().into_any_element(),
                None => nothing(tr!("No work in this chat yet"), look).into_any_element(),
            },
        };
        div().children(plan).child(work).into_any_element()
    }

    fn pace(
        &self,
        pace: &Pace,
        before: Option<RunId>,
        after: Option<RunId>,
        look: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let step = |id, icon, label, run: Option<RunId>, cx: &mut Context<Self>| {
            icon_button(id, icon, label, cx)
                .size(look.space(26.))
                .when(run.is_none(), |button| {
                    button.opacity(0.35).cursor_default()
                })
                .when_some(run, |button, run| {
                    button.on_click(cx.listener(move |this, _, _, cx| {
                        this.beside.all_steps = false;
                        this.desk.look_at_run(Some(run));
                        this.settle(cx);
                        cx.notify();
                    }))
                })
        };
        let place = (pace.of > 1).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .child(step(
                    "run before",
                    "chevron-left",
                    tr!("Earlier run"),
                    before,
                    cx,
                ))
                .child(
                    div()
                        .id("run place")
                        .role(Role::Status)
                        .aria_value(tr!("Run {place} of {of}", place = pace.place, of = pace.of))
                        .px(px(2.))
                        .child(tr!("Run {place} of {of}", place = pace.place, of = pace.of)),
                )
                .child(step(
                    "run after",
                    "chevron-right",
                    tr!("Later run"),
                    after,
                    cx,
                ))
                .into_any_element()
        });
        let shares: Vec<_> = pace
            .shares
            .iter()
            .map(|(sort, ms)| (sort.label(), *ms, color_of(*sort, look)))
            .collect();
        let known: u64 = shares.iter().map(|(_, ms, _)| ms).sum();
        let whole = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .pb(look.space(9.))
            .child(
                div()
                    .text_size(look.size(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(time(pace.ms)),
            )
            .when(pace.live, |row| row.child(live_dot("run works", cx)));
        let chart = strip(
            shares
                .iter()
                .map(|(word, ms, color)| (format!("{word}, {}", time(*ms)).into(), *ms, *color))
                .collect(),
            pace.ms.saturating_sub(known),
            look,
        );
        let words = legend(
            shares
                .into_iter()
                .map(|(word, ms, color)| (word.into(), time(ms).into(), Some(color)))
                .collect(),
            look,
        );
        let hidden = if self.beside.all_steps {
            0
        } else {
            pace.pieces.len().saturating_sub(STEPS)
        };
        let steps = div()
            .id("run steps")
            .role(Role::List)
            .when(hidden > 0, |list| {
                list.child(div().pb(look.space(4.)).child(
                    quiet("all steps", tr!("Show {hidden} earlier", hidden), cx).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.beside.all_steps = true;
                            cx.notify();
                        }),
                    ),
                ))
            })
            .children(
                pace.pieces
                    .iter()
                    .enumerate()
                    .skip(hidden)
                    .map(|(ix, piece)| self.piece(ix, piece, look, cx)),
            );
        div()
            .child(part(
                tr!("Time"),
                place,
                div().child(whole).child(chart).child(words),
                look,
            ))
            .when(!pace.pieces.is_empty(), |tab| {
                tab.child(part(tr!("Steps"), None, steps, look))
            })
            .into_any_element()
    }

    fn piece(&self, ix: usize, piece: &Piece, look: &Theme, cx: &App) -> impl IntoElement + use<> {
        let runs = piece.outcome == Outcome::Running;
        let failed = piece.outcome == Outcome::Failed;
        let said = match piece.outcome {
            Outcome::Running => tr!("Working").to_owned(),
            Outcome::Failed => tr!("Failed, {time}", time = time(piece.ms)),
            _ => time(piece.ms),
        };
        let hover = look.hover;
        div()
            .id(("piece", ix))
            .role(Role::ListItem)
            .aria_value(format!("{}, {said}", piece.whole))
            .h(look.space(28.))
            .mx(px(-8.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(7.))
            .hover(move |row| row.bg(hover))
            .tooltip(tip(piece.whole.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(match piece.sort {
                        _ if failed => look.danger,
                        Sort::Model => look.text_2,
                        _ => look.text,
                    })
                    .child(piece.name.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .relative()
                    .w(relative(0.34))
                    .h(px(6.))
                    .rounded(px(2.))
                    .bg(look.hover)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(relative(piece.from.min(0.985)))
                            .w(relative(piece.width.min(1. - piece.from)))
                            .min_w(px(3.))
                            .rounded(px(2.))
                            .bg(color_of(piece.sort, look)),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(58.))
                    .flex()
                    .justify_end()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .map(|slot| {
                        if runs {
                            slot.child(live_dot(("piece works", ix), cx))
                        } else {
                            slot.child(time(piece.ms))
                        }
                    }),
            )
    }

    // Context

    fn context_tab(&self, look: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let filled = match self.desk.filled() {
            None => waits("reads context", cx).into_any_element(),
            Some(Err(problem)) => self.trouble(problem, look, cx),
            Some(Ok(filled)) => self.filled(&filled, look, cx).into_any_element(),
        };
        let requests = self
            .desk
            .side()
            .work()
            .and_then(|work| work.as_ref().ok())
            .filter(|_| self.is_shown("shown.requests", cx))
            .map(|work| bars(&work.requests))
            .filter(|bars| !bars.is_empty())
            .map(|bars| self.requests(&bars, look, cx));
        let used = self
            .is_shown("shown.usage", cx)
            .then(|| self.used(look, cx))
            .flatten();
        div()
            .child(filled)
            .children(self.message_list(look, cx))
            .children(requests)
            .children(used)
            .into_any_element()
    }

    fn filled(&self, filled: &Filled, look: &Theme, cx: &mut Context<Self>) -> Div {
        let percent = filled.percent();
        let part_of = filled.used as f32 / filled.window.max(1) as f32;
        let words = tr!(
            "{used} of {most} tokens",
            used = short(filled.used),
            most = short(filled.window)
        );
        let sums = self.desk.is_summing();
        let can = !sums && !self.live();
        let parts = || {
            filled
                .parts
                .iter()
                .map(|(part, tokens)| (part.label(), *tokens, color_in(*part, look)))
                .collect::<Vec<_>>()
        };
        let left_out = match filled.left_out {
            0 => None,
            count => Some(count!(
                count,
                "{n} older message no longer fits",
                "{n} older messages no longer fit"
            )),
        };
        div()
            .pt(look.space(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(18.))
                    .child(
                        div()
                            .id("context ring")
                            .role(Role::Meter)
                            .named(tr!("Context"))
                            .aria_numeric_value(percent as f64)
                            .aria_description(words.clone())
                            .relative()
                            .flex_none()
                            .size(px(84.))
                            .child(ring(part_of, px(84.), cx))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(look.size(17.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format!("{percent}%")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .items_start()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(tr!("Context used")),
                            )
                            .child(
                                div()
                                    .pb(look.space(10.))
                                    .text_color(look.text_2)
                                    .child(words),
                            )
                            .child(if sums {
                                div()
                                    .h(look.space(30.))
                                    .flex()
                                    .items_center()
                                    .gap(px(9.))
                                    .text_color(look.text_2)
                                    .child(live_dot("sums up", cx))
                                    .child(tr!("Summarizing"))
                                    .into_any_element()
                            } else {
                                button("summarize", tr!("Summarize now"), cx)
                                    .when(!can, |button| button.opacity(0.45).cursor_default())
                                    .when(can, |button| {
                                        button.on_click(cx.listener(|this, _, _, cx| {
                                            this.desk.sum_up();
                                            this.settle(cx);
                                            cx.notify();
                                        }))
                                    })
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                div().pt(look.space(20.)).child(strip(
                    parts()
                        .into_iter()
                        .map(|(word, tokens, color)| {
                            (format!("{word}, {}", short(tokens)).into(), tokens, color)
                        })
                        .collect(),
                    filled.window.saturating_sub(filled.used),
                    look,
                )),
            )
            .child(legend(
                parts()
                    .into_iter()
                    .map(|(word, tokens, color)| (word.into(), short(tokens).into(), Some(color)))
                    .collect(),
                look,
            ))
            .children(left_out.map(|words| {
                div()
                    .pt(look.space(10.))
                    .flex()
                    .gap(px(8.))
                    .text_size(look.size(12.5))
                    .text_color(look.text_2)
                    .child(icon("triangle-alert", look.warn))
                    .child(words)
            }))
    }

    fn requests(&self, bars: &[Bar], look: &Theme, cx: &mut Context<Self>) -> Div {
        let last = bars.len() - 1;
        let at = self.beside.request.map_or(last, |at| at.min(last));
        let one = &bars[at];
        let (new, cached) = (look.parts[0], look.text_3);
        let mut rows = vec![
            (tr!(in "tokens", "New"), short(one.new), Some(new)),
            (tr!("From cache"), short(one.cached), Some(cached)),
            (tr!(in "tokens", "Written"), short(one.written), None),
        ];
        rows.extend(one.ms.map(|ms| (tr!("Time"), time(ms), None)));
        rows.extend(
            one.speed()
                .map(|speed| (tr!("Speed"), tr!("{speed} tokens/s", speed), None)),
        );
        let said = tr!(
            "Request {at} of {count}, {new} new, {cached} from cache",
            at = at + 1,
            count = bars.len(),
            new = short(one.new),
            cached = short(one.cached)
        );
        let who = if let Some(purpose) = one.purpose() {
            purpose.to_owned()
        } else {
            let profile = self.desk.profile().map(|profile| profile.id.clone());
            let profile = profile.unwrap_or_default();
            self.desk.short_name(&profile, &one.model, false)
        };
        let most = bars.iter().map(|one| one.new.saturating_add(one.cached));
        let focus = look.accent_ink;
        let chart = div()
            .id("requests")
            .role(Role::Slider)
            .named(tr!("Requests"))
            .aria_numeric_value((at + 1) as f64)
            .aria_value(said)
            .tab_index(0)
            .w_full()
            .h(px(96.))
            .flex()
            .items_end()
            .gap(px(2.))
            .border_t_1()
            .border_color(look.line)
            .focus_visible(move |style| style.border_1().border_color(focus))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let to = match event.keystroke.key.as_str() {
                    "left" => at.saturating_sub(1),
                    "right" => (at + 1).min(last),
                    "home" => 0,
                    "end" => last,
                    _ => return,
                };
                this.beside.request = Some(to);
                cx.stop_propagation();
                cx.notify();
            }))
            .children(bars.iter().enumerate().map(|(ix, bar)| {
                let part = |height: f32, color: Hsla| {
                    div()
                        .w_full()
                        .h(relative(height))
                        .when(height > 0., |part| part.min_h(px(2.)))
                        .bg(color)
                };
                div()
                    .id(("request", ix))
                    .flex_1()
                    .min_w(px(2.))
                    .max_w(px(24.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_end()
                    .when(ix != at, |bar| bar.opacity(0.5))
                    .child(part(bar.new_height, new).rounded_t(px(3.)))
                    .child(
                        part(bar.cached_height, cached)
                            .when(bar.new == 0, |part| part.rounded_t(px(3.))),
                    )
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.beside.request = Some(ix);
                            cx.notify();
                        }
                    }))
            }));
        // How much the highest one is, where its top is.
        let top = div()
            .flex()
            .justify_end()
            .pb(px(2.))
            .text_size(look.size(11.5))
            .text_color(look.text_3)
            .child(short(most.max().unwrap_or(0)));
        let which = div().pt(look.space(10.)).truncate().child(tr!(
            "Request {at} of {count}, {who}",
            at = at + 1,
            count = bars.len(),
            who
        ));
        part(
            tr!("Requests"),
            Some(unit(tr!("Tokens sent with each"), look).into_any_element()),
            div().child(top).child(chart).child(which).child(legend(
                rows.into_iter()
                    .map(|(word, value, color)| (word.into(), value.into(), color))
                    .collect(),
                look,
            )),
            look,
        )
    }

    fn used(&self, look: &Theme, cx: &App) -> Option<Div> {
        let used = self.desk.side().used();
        let settings = self.settings.read(cx).known().usage_settings();
        let all = total(used, settings);
        if all.tokens == 0 {
            return None;
        }
        let currency = settings.map_or("$", |settings| settings.currency.as_str());
        let mut counts = vec![(tr!("Tokens"), short(all.tokens), tr!("read and written"))];
        counts.extend(all.cost.map(|cost| {
            let about = if all.partly {
                tr!("or more")
            } else {
                tr!("so far")
            };
            (tr!("Cost"), say::cost(currency, cost), about)
        }));
        let cached = format!("{}%", all.cached);
        counts.push((tr!("From cache"), cached, tr!("of what was read")));
        let mut rows = Vec::new();
        if used.len() > 1 {
            let profile = self.desk.profile().map(|profile| profile.id.clone());
            let profile = profile.unwrap_or_default();
            rows.extend(used.iter().filter(|one| one.total_tokens > 0).map(|one| {
                (
                    self.desk.short_name(&profile, &one.model, false),
                    tr!("{amount} tokens", amount = short(one.total_tokens)),
                )
            }));
        }
        let rows = rows.into_iter().map(|(word, value)| {
            div()
                .min_h(look.space(32.))
                .flex()
                .items_center()
                .gap(px(12.))
                .border_t_1()
                .border_color(look.line)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(look.text_2)
                        .child(word),
                )
                .child(value)
        });
        let body = div()
            .child(div().pb(look.space(12.)).child(counted(counts, 20., look)))
            .children(rows);
        Some(part(tr!("This chat"), None, body, look))
    }
}

/// The last part of a path.
pub(super) fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
