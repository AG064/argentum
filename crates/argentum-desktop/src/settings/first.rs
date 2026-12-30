// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The first start: one question at a time, and beside it the window that the answers
//! make. Each answer is an ordinary setting, stored at once.

use argentum_view::{
    access::Mode,
    desk::News,
    domain::model_names::model_maker,
    first::{First, Folder, Step, for_this_computer},
    jobs::{Job, Start},
    known::Known,
    market::{By, size},
    say,
    settings::Place,
};
use gpui::{
    AnimationExt, AnyElement, Context, FontWeight, IntoElement, Role, SharedString, Window, div,
    point, prelude::*, px, relative,
};

use super::{Asked, Settings, SettingsEvent, glimpse::Glimpse, models::PLAN, rows::notice};
use crate::{
    frame::{Bar, room, window_buttons},
    icons::{brand, icon, icon_at, logo, provider_icon},
    kit::{Named, bar, button, live_dot, main_button, name, row},
    theme::{arrive, theme},
};

/// From here on there is room for the picture of the window.
const WIDE: f32 = 980.;
/// The other ways to connect a model, once one is connected.
const OTHERS: &str = "connect another";
const PROVIDERS: &str = "every provider";

impl Settings {
    pub fn is_first(&self) -> bool {
        self.first.is_some()
    }

    #[cfg(test)]
    pub fn first_step(&self) -> Option<Step> {
        self.first.as_ref().map(First::step)
    }

    /// Opens the first start where it is needed. That is decided once.
    pub(super) fn look_at_first(&mut self, news: &News, cx: &mut Context<Self>) {
        if matches!(news, News::NoProject) && self.first.is_none() {
            self.begin_first(First::from_the_start(), cx);
        }
        if let Some(first) = &mut self.first {
            first.see(&self.known);
        }
        if self.first_known {
            return;
        }
        let Some(done) = self.known.is_set_up() else {
            return;
        };
        self.first_known = true;
        if done {
            // Only the folder was missing.
            if self.first.take().is_some() {
                cx.emit(SettingsEvent::Close);
            }
            return;
        }
        if self.first.is_none() {
            self.begin_first(First::in_project(), cx);
        }
        self.ask_for_first(cx);
    }

    fn begin_first(&mut self, first: First, cx: &mut Context<Self>) {
        self.first = Some(first);
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.emit(SettingsEvent::First);
        cx.notify();
    }

    /// Goes through it again, from the settings.
    pub fn set_up_again(&mut self, cx: &mut Context<Self>) {
        self.begin_first(First::in_project(), cx);
        self.ask_for_first(cx);
    }

    fn ask_for_first(&mut self, cx: &mut Context<Self>) {
        let places = [Place::AddProvider, Place::LocalModels, Place::BringIn];
        let orders = places.into_iter().flat_map(Known::wanted).collect();
        cx.emit(SettingsEvent::Models);
        cx.emit(SettingsEvent::Order(orders));
    }

    /// Takes how the choice of the folder stands.
    pub fn first_folder(&mut self, folder: Folder, cx: &mut Context<Self>) {
        if self.first.as_mut().is_some_and(|one| one.stands(folder)) {
            cx.notify();
        }
    }

    /// Leaves everything that is open on this step.
    fn turn_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_open(window, cx);
        self.close_form(cx);
        self.asked = None;
        self.typing = None;
        self.refused = None;
        self.failed = None;
        self.moved = None;
        self.unfolded
            .retain(|name| name != OTHERS && name != PROVIDERS);
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn first_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(first) = &mut self.first else { return };
        if !first.may_go_on() {
            return;
        }
        let more = first.go_on();
        self.turn_page(window, cx);
        if !more {
            self.first = None;
            if let Some(order) = self.known.set_up() {
                self.order(order, cx);
            }
            cx.emit(SettingsEvent::Close);
        }
    }

    pub(super) fn first_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.first.as_mut().is_some_and(First::go_back) {
            self.turn_page(window, cx);
        }
    }

    // Drawing

    pub(super) fn first_start(
        &self,
        first: &First,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let look = theme(cx).clone();
        let wide = room(window).width >= px(WIDE);
        let hero = first.step() == Step::Folder;
        let title = first.step().title();
        let body = match first.step() {
            Step::Folder => self.which_folder(first.folder(), cx),
            Step::Model => self.which_model(cx),
            Step::Freedom => self.how_free(cx),
            Step::BringIn => self.bring_in(cx),
            Step::Look => self.which_look(cx),
        };
        let page = div()
            .w_full()
            .max_w(px(560.))
            .mx_auto()
            .px(px(36.))
            .pt(look.space(if hero { 120. } else { 104. }))
            .pb(px(28.))
            .flex()
            .flex_col()
            .when(hero, |page| {
                page.child(div().pb(look.space(26.)).ml(px(-6.)).child(logo(px(84.))))
            })
            .child(
                div()
                    .id("title")
                    .role(Role::Heading)
                    .named(title)
                    .pb(look.space(8.))
                    .font_family(look.display.clone())
                    .font_weight(FontWeight(350.))
                    .text_size(look.size(30.))
                    .line_height(relative(1.25))
                    .child(title),
            )
            .children(self.trouble(cx))
            .children(body)
            .with_animation(title, arrive(), |page, time| {
                page.opacity(time).mt(px(10. * (1. - time)))
            });
        let left = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("first-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(page),
            )
            .child(self.first_foot(first, cx));
        div()
            .id("first-start")
            .role(Role::Group)
            .named(tr!("Set up Argentum"))
            .relative()
            .size_full()
            .flex()
            .child(left)
            .when(wide, |row| {
                row.child(
                    div()
                        .flex_none()
                        .w(relative(0.52))
                        .h_full()
                        .px(px(44.))
                        .pt(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(look.sidebar)
                        .border_l_1()
                        .border_color(look.line)
                        .child(
                            div()
                                .w_full()
                                .max_w(px(680.))
                                .child(self.glimpse(first, cx).draw(cx)),
                        ),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(crate::shell::HEAD))
                    .pl(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .moves_window()
                    .when(!hero, |bar| {
                        bar.child(logo(px(20.))).child(
                            div()
                                .text_size(look.size(14.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(tr!("Argentum")),
                        )
                    })
                    .child(div().flex_1())
                    .child(window_buttons(window, cx)),
            )
    }

    /// What the answers so far make of the window.
    fn glimpse(&self, first: &First, cx: &Context<Self>) -> Glimpse {
        let shown = |part: &str| self.book.get(part).on();
        let folder = match first.folder() {
            Folder::Here { name, .. } => Some(name.clone().into()),
            _ => None,
        };
        Glimpse {
            look: theme(cx).clone(),
            folder,
            model: self.chosen_model(),
            mode: self.known.mode().filter(|_| first.step() >= Step::Freedom),
            chats: shown("shown.sessions"),
            ring: shown("shown.context-meter"),
        }
    }

    fn chosen_model(&self) -> Option<(&'static str, SharedString)> {
        let profile = self.known.selected().filter(|_| self.known.can_answer())?;
        let model = &profile.model;
        if model.is_empty() {
            return None;
        }
        let name = self.known.model_name(&profile.id, model);
        let maker = model_maker(model).or_else(|| model_maker(&name));
        let mark = maker.and_then(|maker| brand(maker.mark()));
        let mark = mark.unwrap_or(provider_icon(&profile.endpoint, profile.kind));
        let name = self.known.short_model_name(&profile.id, model);
        Some((mark, name.into()))
    }

    fn first_foot(&self, first: &First, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let steps: Vec<Step> = first.steps().collect();
        let at = steps.iter().position(|step| *step == first.step());
        let at = at.unwrap_or_default();
        let on = cx.listener(|this, _, window, cx| this.first_on(window, cx));
        let ready = first.is_answered(&self.known) || self.model_comes(first.step(), cx);
        let act = if first.is_last() {
            main_button("first-on", tr!("Start"), cx).on_click(on)
        } else if ready {
            main_button("first-on", tr!("Continue"), cx).on_click(on)
        } else {
            button("first-on", tr!("Skip"), cx)
                .h(look.space(34.))
                .px(px(16.))
                .on_click(on)
        };
        let count = steps.len();
        div()
            .flex_none()
            .w_full()
            .max_w(px(560.))
            .mx_auto()
            .px(px(36.))
            .h(px(84.))
            .flex()
            .items_center()
            .child(div().flex_1().flex().when(at > 0, |side| {
                side.child(
                    self.quiet("first-back", tr!("Back"), cx, |this, window, cx| {
                        this.first_back(window, cx)
                    }),
                )
            }))
            // How many there are is known once the folder is open.
            .children(first.may_go_on().then(|| {
                div()
                    .id("first-steps")
                    .role(Role::ProgressIndicator)
                    .named(tr!("Steps"))
                    .aria_value(tr!("{at} of {count}", at = at + 1, count))
                    .flex()
                    .gap(px(6.))
                    .children((0..count).map(|ix| {
                        div().w(px(22.)).h(px(3.)).rounded(px(1.5)).bg(if ix <= at {
                            look.silver
                        } else {
                            look.line_strong
                        })
                    }))
            }))
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_end()
                    .when(first.may_go_on(), |side| side.child(act)),
            )
    }

    // The folder

    fn which_folder(&self, folder: &Folder, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = Vec::new();
        match folder {
            Folder::Opening => rows.push(
                row(
                    name(tr!("Opening the folder"), None, cx),
                    live_dot("opening", cx),
                    cx,
                )
                .into_any_element(),
            ),
            Folder::Here { name: called, path } => rows.push(
                row(
                    self.marked("folder", called.clone(), Some(path.clone().into()), cx),
                    self.press("other-folder", tr!("Change"), cx, |_, _, cx| {
                        cx.emit(SettingsEvent::Project(None))
                    }),
                    cx,
                )
                .into_any_element(),
            ),
            Folder::Wanted | Folder::Not(_) => {
                rows.push(self.way(
                    "folder",
                    tr!("Open a project folder"),
                    None,
                    |_, _, cx| cx.emit(SettingsEvent::Project(None)),
                    cx,
                ));
                if let Some(path) = &self.new_folder {
                    rows.push(self.way(
                        "plus",
                        tr!("Start in a new folder"),
                        Some(path.clone()),
                        |_, _, cx| cx.emit(SettingsEvent::NewFolder),
                        cx,
                    ));
                }
            }
        }
        let mut body = vec![self.section("", rows, cx)];
        if let Folder::Not(why) = folder {
            body.insert(
                0,
                div()
                    .pt(look.space(8.))
                    .text_size(look.size(13.5))
                    .text_color(look.danger)
                    .child(why.clone())
                    .into_any_element(),
            );
        }
        body
    }

    /// An icon, a name and a value.
    pub(super) fn marked(
        &self,
        mark: &'static str,
        label: impl Into<SharedString>,
        value: Option<SharedString>,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(icon(mark, theme(cx).text_2))
            .child(div().min_w_0().child(name(label, value, cx)))
            .into_any_element()
    }

    /// A row that is one of the answers.
    fn way(
        &self,
        mark: &'static str,
        label: &'static str,
        value: Option<SharedString>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx);
        self.pressable(label.into(), cx, act)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.marked(mark, label, value, cx)),
            )
            .child(icon_at("chevron-right", px(14.), look.text_3))
            .into_any_element()
    }

    // The model

    fn which_model(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut body = Vec::new();
        let answers = self.known.can_answer();
        if let Some(profile) = self.known.selected().filter(|_| answers) {
            let look = theme(cx).clone();
            let done = div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(look.size(13.))
                .text_color(look.text_2)
                .child(icon("check", look.text_2))
                .child(tr!("Connected"));
            let mark = provider_icon(&profile.endpoint, profile.kind);
            let label = self.marked(mark, say::provider(profile), None, cx);
            let mut rows = vec![row(label, done, cx).into_any_element()];
            rows.extend(self.setting_row("models.chat", cx));
            body.push(self.section("", rows, cx));
            if !self.unfolded.iter().any(|name| name == OTHERS) {
                body.push(
                    div()
                        .pt(px(12.))
                        .flex()
                        .child(
                            self.quiet(OTHERS, tr!("Connect another"), cx, |this, _, cx| {
                                this.fold(OTHERS, cx)
                            }),
                        )
                        .into_any_element(),
                );
                return body;
            }
        }
        if self.unfolded.iter().any(|name| name == PROVIDERS) {
            body.extend(self.add_provider(cx));
            return body;
        }
        let mut rows = Vec::new();
        if self.known.presets.iter().any(|one| one.id == PLAN) && !self.known.has_key(PLAN) {
            let plan = Some(tr!("Uses your Plus or Pro plan").into());
            let label = self.marked(
                brand("openai").unwrap_or("server"),
                tr!("ChatGPT"),
                plan,
                cx,
            );
            rows.push(row(label, self.sign_in(PLAN, false, cx), cx).into_any_element());
        }
        rows.extend(self.here_row(cx));
        if !rows.is_empty() {
            body.push(self.section("", rows, cx));
        }
        body.extend(self.start_asks(cx));
        let tested: Vec<_> = self
            .known
            .presets
            .iter()
            .filter(|one| one.tested && !one.local && one.supported)
            .cloned()
            .collect();
        let mut rows: Vec<AnyElement> = tested
            .iter()
            .flat_map(|preset| self.preset_row(preset, cx))
            .collect();
        rows.push(self.opens(
            None,
            tr!("More providers and your own server").into(),
            None,
            cx,
            |this, _, cx| this.fold(PROVIDERS, cx),
        ));
        body.push(self.section(tr!("With a key"), rows, cx));
        body
    }

    /// Whether the model of this computer is on its way, so that nothing has to wait.
    fn model_comes(&self, step: Step, cx: &Context<Self>) -> bool {
        let shelf = self.shelf.read(cx);
        step == Step::Model
            && for_this_computer(shelf).is_some_and(|(item, _)| {
                shelf.loading(&item.id).is_some() || shelf.have(&item.id).is_some()
            })
    }

    /// A model that runs on this computer.
    fn here_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = theme(cx).clone();
        let shelf = self.shelf.read(cx);
        let (item, variant) = for_this_computer(shelf)?;
        if self.known.engine.running.is_some() {
            return None;
        }
        let (id, variant_id) = (item.id.clone(), variant.id.clone());
        let file = variant.file().map(str::to_owned)?;
        let bytes = size(shelf.size(item, variant).unwrap_or_default());
        let loading = shelf.loading(&item.id).cloned();
        let ready = shelf.is_ready(&item.id, &variant.id);
        let failed = shelf
            .failed(&item.id)
            .map(|why| notice(why.to_owned().into(), cx));
        let part = loading.as_ref().and_then(|one| one.part());
        let detail = match (&loading, part) {
            (Some(one), Some(_)) => {
                tr!(
                    "{name}, {done} of {total}",
                    name = item.title(),
                    done = size(one.done),
                    total = size(one.total)
                )
            }
            (Some(one), None) => format!("{}, {}", item.title(), one.step.label()),
            _ if ready => item.title().into_owned(),
            _ => tr!(
                "{name}, {bytes}. Nothing leaves this computer",
                name = item.title(),
                bytes
            ),
        };
        let control = if loading.is_some() {
            self.press("first-cancel", tr!("Cancel"), cx, move |this, _, cx| {
                let orders = this.shelf.update(cx, |shelf, cx| {
                    cx.notify();
                    shelf.cancel(&id)
                });
                cx.emit(SettingsEvent::Order(orders));
            })
        } else if ready {
            match &self.known.start {
                Start::Checking(_) | Start::Starting(_) => {
                    live_dot("first-starting", cx).into_any_element()
                }
                Start::Asks { .. } => div().into_any_element(),
                _ => self.press("first-run", tr!("Start"), cx, move |this, _, cx| {
                    let name = file.clone();
                    this.job(Job::CheckModel { name }, cx);
                }),
            }
        } else {
            self.press("first-get", tr!("Download"), cx, move |this, _, cx| {
                let orders = this.shelf.update(cx, |shelf, cx| {
                    cx.notify();
                    shelf.get(&id, &variant_id, By::Owner)
                });
                cx.emit(SettingsEvent::Order(orders.unwrap_or_default()));
            })
        };
        let label = self.marked("cpu", tr!("This computer"), Some(detail.into()), cx);
        Some(
            div()
                .child(row(label, control, cx))
                .children(failed)
                .children(part.map(|part| {
                    div().px(px(16.)).pb(look.space(14.)).child(bar(
                        part,
                        look.silver,
                        look.line_strong,
                    ))
                }))
                .into_any_element(),
        )
    }

    // How much it may do

    fn how_free(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let now = self.known.mode();
        let others = now.filter(|mode| !Mode::SCALE.contains(mode));
        let rows = Mode::SCALE.into_iter().chain(others).map(|mode| {
            let chosen = now == Some(mode);
            self.pressable(mode.label().into(), cx, move |this, _, cx| {
                this.choose(mode, cx)
            })
            .role(Role::RadioButton)
            .aria_toggled(chosen.into())
            .child(
                div()
                    .flex_1()
                    .child(name(mode.label(), Some(mode.line().into()), cx)),
            )
            .when(chosen, |row| {
                row.child(icon_at("check", px(16.), look.text))
            })
            .into_any_element()
        });
        let rows = rows.collect();
        let mut body = vec![self.section("", rows, cx)];
        if let Some(Asked::Mode(mode)) = self.asked {
            body.push(self.mode_question(mode, cx));
        }
        body
    }

    // The look

    fn which_look(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = vec![self.tiles(4, 62., cx)];
        rows.extend(self.setting_row("look.text-size", cx));
        rows.push(row(name(tr!("Shown"), None, cx), self.sets(cx), cx).into_any_element());
        vec![
            div().h(look.space(2.)).into_any_element(),
            self.section("", rows, cx),
        ]
    }

    /// One of the settings, as its own page shows it.
    pub(super) fn setting_row(&self, id: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let setting = argentum_view::settings::SETTINGS
            .iter()
            .find(|setting| setting.id == id)?;
        Some(self.one(setting, cx))
    }
}
