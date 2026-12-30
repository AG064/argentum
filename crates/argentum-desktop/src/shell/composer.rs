// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The message box: what the next message needs, and one button that talks, sends or stops.

use std::time::Duration;

use argentum_view::say;
use argentum_view::{
    desk::{Choice, Order},
    domain::{DEFAULT_PROVIDER_ID, ThinkingMode, model_tiers::ChosenModel},
    jobs::{InMemory, Job},
    market::size,
    panel::{Tab, holds, short},
    takes::Takes,
};
use gpui::{MouseButton, Stateful, uniform_list};

use super::*;
use crate::{
    field,
    icons::{brand, icon_at},
    kit::{OnPane, Segments, button, chip, input, models_width, ring, segments, takes, tip},
};

/// Longer lists get a field to find a model in.
const LONG: usize = 10;

/// So long the main button stands still before it opens the microphone or stops a run. A
/// press that was meant for what stood there before does neither.
pub(super) const STILL: Duration = Duration::from_millis(500);

/// What the main button of the message box does.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Main {
    Talk,
    Send,
    Stop,
}

/// One line of the list of models. All are as high as each other, so a long list
/// draws only what is seen.
enum Entry {
    /// The provider, and why it gave no list.
    Provider(SharedString, Option<&'static str>, Option<SharedString>),
    Model(String, bool, Choice),
}

impl Shell {
    pub(super) fn composer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let live = self.live();
        let compose = &self.desk.compose;
        let written = !compose.text().trim().is_empty() || !compose.files().is_empty();
        let ready = compose.is_ready() && !self.blind(cx);
        let dictation = self.dictation(cx);
        let writes = dictation.is_none();
        let main = if live {
            Main::Stop
        } else if written || !self.could_listen() {
            Main::Send
        } else {
            Main::Talk
        };
        if self.main.get().0 != main {
            self.main.set((main, cx.background_executor().now()));
        }
        div()
            .relative()
            .w_full()
            .max_w(look.chat_width)
            .stands_on(look.writing(), look.round(16.))
            .border_1()
            .border_color(look.rim())
            .shadow(look.floating())
            .block_mouse_except_scroll()
            // The window does not see a press on what blocks the mouse.
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.closed = None))
            .capture_action(cx.listener(|this, _: &field::Up, _, cx| {
                if this.slash_move(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &field::Down, _, cx| {
                if this.slash_move(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &field::Submit, window, cx| {
                if this.slash_take(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &NextControl, window, cx| {
                let writes = this.field.focus_handle(cx).is_focused(window);
                if writes && this.slash_take(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.field.focus_handle(cx), cx);
                }),
            )
            .children(self.slash_menu(cx))
            .children(self.attached(cx))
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
                    .child(self.add_button(cx))
                    .child(div().flex_1())
                    .children(self.memory_chip(cx))
                    .child(self.model_chip(cx))
                    .children(self.dictate_button(cx))
                    .child(div().w(px(4.)))
                    .when(live, |row| row.child(self.stop_button(cx)))
                    .when(live && (written || !writes), |row| {
                        row.child(div().w(px(4.)))
                    })
                    .children(dictation)
                    .when(writes && main == Main::Talk, |row| {
                        row.child(self.talk_button(cx))
                    })
                    .when(writes && (main == Main::Send || written), |row| {
                        row.child(self.send_button(live, ready, cx))
                    }),
            )
    }

    /// Whether the main button is long enough what it is to take a press.
    fn is_still(&self, cx: &App) -> bool {
        let since = self.main.get().1;
        cx.background_executor().now().duration_since(since) >= self.rests
    }

    /// The model the next message goes to: the one for plans while it only plans.
    fn next_model(&self, cx: &App) -> Option<(String, String)> {
        if let Some(planner) = self.planner(cx) {
            return Some((planner.profile_id.clone(), planner.model.clone()));
        }
        let (profile, model) = self.desk.profile().zip(self.desk.model())?;
        Some((profile.id.clone(), model.to_owned()))
    }

    /// Another model than the chat's makes the plan that is asked for next.
    pub(super) fn planner<'a>(&self, cx: &'a App) -> Option<&'a ChosenModel> {
        let planner = self.settings.read(cx).known().planner();
        planner.filter(|_| self.desk.plans_first())
    }

    fn model_chip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let next = self.next_model(cx);
        let mark = next
            .as_ref()
            .and_then(|(profile, model)| self.desk.maker(profile, model))
            .and_then(|maker| brand(maker.mark()));
        let names = next.as_ref().map(|(profile, model)| {
            let short = self.desk.short_name(profile, model, mark.is_some());
            (short, self.desk.name(profile, model))
        });
        let level = next
            .filter(|(profile, model)| !self.desk.levels_of(profile, model).is_empty())
            .map(|(profile, model)| self.desk.thinking_of(&profile, &model))
            .filter(|level| *level != ThinkingMode::Off);
        let (short, full) = match names {
            Some((short, full)) => (short, Some(full)),
            None => (tr!("Choose a model").to_owned(), None),
        };
        let open = self.open == Some(Open::Models);
        div()
            .relative()
            .min_w_0()
            .child(
                chip("model", mark, short, level.map(say::thinking), true, cx)
                    .text_color(look.text_2)
                    .when_some(full, |chip, full| {
                        chip.named(full.clone())
                            .when(!open, |chip| chip.tooltip(tip(full)))
                    })
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle(Open::Models, window, cx)),
                    ),
            )
            .when(open, |slot| slot.child(self.over_end(self.models(cx))))
    }

    /// Stands beside the model while a local one takes memory, whichever the chat uses.
    fn memory_chip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let look = theme(cx).clone();
        let (now, words) = self.in_memory(cx)?;
        let open = self.open == Some(Open::Memory);
        let (hover, pressed, focus) = (look.hover, look.pressed, look.accent_ink);
        let color = if now.loading { look.text_3 } else { look.ok };
        Some(
            div()
                .relative()
                .flex_none()
                .child(
                    div()
                        .id("memory")
                        .role(Role::Button)
                        .named(words.clone())
                        .tab_index(0)
                        .size(look.space(30.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(look.round(8.))
                        .cursor_pointer()
                        .when(open, |chip| chip.bg(hover))
                        .hover(move |style| style.bg(hover))
                        .active(move |style| style.bg(pressed))
                        .focus_visible(move |style| style.border_1().border_color(focus))
                        .child(icon_at("memory-stick", px(16.), color))
                        .when(!open, |chip| chip.tooltip(tip(words)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle(Open::Memory, window, cx);
                        })),
                )
                .when(open, |slot| {
                    slot.child(self.over_end(self.memory_card(&now, cx)))
                }),
        )
    }

    /// The local model that takes memory, and what is said about it.
    pub(super) fn in_memory(&self, cx: &App) -> Option<(InMemory, String)> {
        let known = self.settings.read(cx).known();
        let now = known.in_memory.clone()?;
        let words = say::in_memory(&known.model_name(DEFAULT_PROVIDER_ID, &now.model), &now);
        Some((now, words))
    }

    /// Which model it is, how much it takes, and the way to get the memory back.
    fn memory_card(&self, now: &InMemory, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let known = self.settings.read(cx).known();
        let name = known.model_name(DEFAULT_PROVIDER_ID, &now.model);
        let state = match now.bytes {
            _ if now.loading => tr!("Loading into RAM").to_owned(),
            Some(bytes) => tr!("Loaded, uses {amount} of RAM", amount = size(bytes)),
            None => tr!("Loaded in RAM").to_owned(),
        };
        let (act, job) = if now.loading {
            (tr!("Stop"), Job::LeaveModel)
        } else {
            (tr!("Unload"), Job::StopModel)
        };
        let body = div()
            .id("memory card")
            .w(px(300.))
            .pl(px(14.))
            .pr(px(10.))
            .py(look.space(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.4))
                    .child(
                        div()
                            .truncate()
                            .text_size(look.size(13.5))
                            .text_color(look.text)
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(state),
                    ),
            )
            .child(
                button("unload", act, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.dismiss(cx);
                    this.pass(Order::Job(job.clone()), cx);
                    this.settle(cx);
                })),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("memory-open", body, cx)
    }

    /// What the agent may do, which holds for every message.
    pub(super) fn mode_chip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let mode = self.desk.mode()?;
        Some(
            div()
                .relative()
                .flex_none()
                .child(
                    chip("mode", Some("shield-check"), mode.label(), None, true, cx).on_click(
                        cx.listener(|this, _, window, cx| this.toggle(Open::Modes, window, cx)),
                    ),
                )
                .when(self.open == Some(Open::Modes), |slot| {
                    slot.child(match self.wanted {
                        Some(mode) => self.over_end(self.wants_mode(mode, cx)).into_any_element(),
                        None => self.over_end(self.modes(mode, cx)).into_any_element(),
                    })
                }),
        )
    }

    pub(super) fn round(&self, id: &'static str, label: &'static str, cx: &App) -> Stateful<Div> {
        let look = theme(cx);
        let focus = look.accent_ink;
        div()
            .id(id)
            .role(Role::Button)
            .named(label)
            .tab_index(0)
            .flex_none()
            .size(look.space(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(look.round(10.))
            .focus_visible(move |style| style.border_1().border_color(focus))
    }

    fn stop_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let hover = look.accent_hover;
        self.round("stop", tr!("Stop"), cx)
            .bg(look.accent)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(div().size(px(11.)).rounded(px(3.)).bg(look.accent_text))
            .tooltip(tip(tr!("Stop (Esc)")))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.is_still(cx) {
                    this.stop(cx);
                }
            }))
    }

    /// Stands where the button that sends is, while there is nothing to send.
    fn talk_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        self.round("talk", tr!("Talk"), cx)
            .bg(look.text)
            .cursor_pointer()
            .hover(|style| style.opacity(0.88))
            .child(icon_alone("audio-lines", px(18.), look.canvas))
            .tooltip(tip(tr!("Talk")))
            .on_click(cx.listener(|this, _, _, cx| {
                if this.is_still(cx) {
                    this.talk(cx);
                }
            }))
    }

    fn send_button(&self, live: bool, ready: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let label = if live {
            tr!("Add to this run")
        } else {
            tr!("Send")
        };
        let button = self.round("send", label, cx);
        if !ready {
            return button
                .bg(look.pressed)
                .child(icon_alone("send", px(18.), look.text_3));
        }
        button
            .bg(look.text)
            .cursor_pointer()
            .hover(|style| style.opacity(0.88))
            .child(icon_alone("send", px(18.), look.canvas))
            .when(live, |button| {
                button.tooltip(tip(tr!(
                    "Add to this run (Enter), or send after it (Ctrl Enter)"
                )))
            })
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
    }

    /// The next message only plans.
    pub(super) fn plans_chip(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.desk.plans_first() {
            return None;
        }
        let look = theme(cx).clone();
        Some(
            chip(
                "plan-first",
                Some("list-checks"),
                tr!("Plan first"),
                None,
                false,
                cx,
            )
            .flex_none()
            .aria_description(tr!("On. Press to turn it off."))
            .text_color(look.text)
            .child(icon_at("x", px(13.), look.text_3))
            .tooltip(tip(tr!("Turn off Plan first")))
            .on_click(cx.listener(|this, _, _, cx| this.turn_plan_first(cx))),
        )
    }

    pub fn turn_plan_first(&mut self, cx: &mut Context<Self>) {
        self.desk.plan_first(!self.desk.plans_first());
        self.settle(cx);
        cx.notify();
    }

    /// Another model makes the plans.
    #[cfg(feature = "pictures")]
    pub fn plan_with_for_picture(&mut self, cx: &mut Context<Self>) {
        let model = argentum_view::domain::model_tiers::ChosenModel {
            profile_id: "anthropic".into(),
            model: "claude-sonnet-5-6".into(),
        };
        let command = argentum_view::domain::AppCommand::SetPlanModel { model: Some(model) };
        self.pass(argentum_view::desk::Order::App(command), cx);
    }

    /// How much of the model's context the last request filled.
    pub(super) fn meter(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let look = theme(cx).clone();
        let (used, window) = self.desk.meter()?;
        if !self.is_shown("shown.context-meter", cx) {
            return None;
        }
        let words = match window {
            Some(window) => tr!(
                "{used} of {most} tokens",
                used = short(used),
                most = short(window)
            ),
            None => tr!("{amount} tokens", amount = short(used)),
        };
        let part = used as f32 / window? as f32;
        let opens = self.tabs(cx).contains(&Tab::Context);
        let (hover, focus) = (look.hover, look.accent_ink);
        Some(
            div()
                .id("context")
                .role(if opens { Role::Button } else { Role::Meter })
                .named(tr!("Context used"))
                .aria_numeric_value(f64::from((part * 100.).round()))
                .aria_description(words.clone())
                .rounded(look.round(8.))
                .when(opens, |ring| {
                    ring.tab_index(0)
                        .cursor_pointer()
                        .hover(move |style| style.bg(hover))
                        .focus_visible(move |style| style.border_1().border_color(focus))
                        .on_click(cx.listener(|this, _, _, cx| {
                            let on = this.tab(cx) == Some(Tab::Context);
                            this.show_panel((!on).then_some(Tab::Context), cx);
                        }))
                })
                .size(look.space(30.))
                .flex()
                .items_center()
                .justify_center()
                .tooltip(tip(words))
                .child(ring(part, px(17.), cx)),
        )
    }

    // Models

    /// The models to choose from, narrowed to what is looked for.
    fn entries(&self, cx: &App) -> Vec<Entry> {
        let wanted = self.find.read(cx).text().trim().to_lowercase();
        let planner = self.planner(cx);
        let mut entries = Vec::new();
        for provider in self.desk.providers() {
            let whole = provider.name.to_lowercase().contains(&wanted);
            let mut models: Vec<_> = provider
                .models
                .into_iter()
                .filter(|model| {
                    whole
                        || model.name.to_lowercase().contains(&wanted)
                        || model.id.to_lowercase().contains(&wanted)
                })
                .collect();
            if let Some(planner) = planner {
                for model in &mut models {
                    model.picked = planner.profile_id == provider.id && planner.model == model.id;
                }
            }
            // The one in use comes first.
            models.sort_by_key(|model| !model.picked);
            let trouble = provider.trouble.map(SharedString::from);
            if !models.is_empty() || (trouble.is_some() && whole) {
                let here = provider.local.then_some("cpu");
                let mark = provider.mark.and_then(brand).or(here);
                entries.push(Entry::Provider(provider.name.into(), mark, trouble));
                let local = provider.local;
                let id = &provider.id;
                entries.extend(
                    models
                        .into_iter()
                        .map(|model| Entry::Model(id.clone(), local, model)),
                );
            }
        }
        entries
    }

    pub(super) fn finds_models(&self) -> bool {
        let providers = self.desk.providers();
        providers.iter().map(|one| one.models.len()).sum::<usize>() > LONG
    }

    /// Enter takes the first model that fits.
    pub(super) fn choose_first(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.entries(cx).into_iter().find_map(|entry| match entry {
            Entry::Model(provider, _, model) => Some((provider, model.id)),
            Entry::Provider(..) => None,
        });
        if let Some((provider, model)) = first {
            self.choose_model(&provider, &model, window, cx);
        }
    }

    fn choose_model(
        &mut self,
        provider: &str,
        model: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.planner(cx).is_some() {
            // The chat's own model needs no choice of its own.
            let own = self.desk.profile().is_some_and(|own| own.id == provider)
                && self.desk.model() == Some(model);
            self.settings.update(cx, |settings, cx| {
                settings.plan_with((!own).then_some((provider, model)), cx);
            });
        } else {
            self.desk.choose_model(provider, model);
        }
        self.open = None;
        self.settle(cx);
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    fn models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let entries = self.entries(cx);
        let (count, line) = (entries.len(), look.space(34.));
        let book = self.settings.read(cx).book();
        let places = |entry: &Entry| match entry {
            Entry::Model(_, _, model) => {
                Takes::by(book, &model.id, model.inputs.as_deref()).places()
            }
            Entry::Provider(..) => 0,
        };
        let places = entries.iter().map(places).max().unwrap_or_default();
        let finds = self.finds_models();
        let height = (line * count as f32).min(px(374.));
        let list = uniform_list(
            "model list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let entries = this.entries(cx);
                range
                    .filter_map(|ix| Some(this.model_line(ix, entries.get(ix)?, places, cx)))
                    .collect::<Vec<_>>()
            }),
        );
        let (levels, now) = self
            .next_model(cx)
            .map(|(profile, model)| {
                let levels = self.desk.levels_of(&profile, &model);
                (levels, self.desk.thinking_of(&profile, &model))
            })
            .unwrap_or_default();
        let plans = self.planner(cx).is_some();
        let labels: Vec<_> = levels.iter().map(|level| say::thinking(*level)).collect();
        let level = levels.iter().position(|level| *level == now);
        let body = div()
            .id("models")
            .role(Role::Menu)
            .w(models_width(&look, self.across))
            .p(px(6.))
            .text_size(look.size(13.5))
            .when(plans, |body| {
                body.child(
                    div()
                        .px(px(9.))
                        .pt(look.space(4.))
                        .pb(look.space(6.))
                        .text_color(look.text_2)
                        .child(tr!("Model for plans")),
                )
            })
            .when(finds, |body| {
                body.child(
                    input(&look)
                        .mb(px(4.))
                        .child(icon("search", look.text_3))
                        .child(div().flex_1().min_w_0().child(self.find.clone())),
                )
            })
            .child(if count == 0 {
                div()
                    .px(px(9.))
                    .h(look.space(40.))
                    .flex()
                    .items_center()
                    .text_color(look.text_3)
                    .child(if finds {
                        tr!("Nothing found")
                    } else {
                        tr!("No models yet")
                    })
                    .into_any_element()
            } else {
                list.h(height).w_full().into_any_element()
            })
            .when(!levels.is_empty(), |body| {
                body.child(
                    div()
                        .mt(look.space(8.))
                        .pt(look.space(9.))
                        .pb(look.space(3.))
                        .px(px(9.))
                        .border_t_1()
                        .border_color(look.line)
                        // Long words of another language go under the name.
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x(px(10.))
                        .gap_y(look.space(6.))
                        .child(div().text_color(look.text_2).child(tr!("Thinking")))
                        .child(segments(
                            "level",
                            &labels,
                            // Nothing is chosen when the stored level is not among them.
                            level.unwrap_or(usize::MAX),
                            &Segments::of(&look),
                            cx.listener(move |this, ix: &usize, _, cx| {
                                this.desk.choose_thinking(levels[*ix]);
                                this.settle(cx);
                            }),
                        )),
                )
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("models-open", body, cx)
    }

    fn model_line(
        &self,
        ix: usize,
        entry: &Entry,
        places: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let line = look.space(34.);
        let (provider, local, model) = match entry {
            Entry::Provider(name, mark, trouble) => {
                return div()
                    .w_full()
                    .h(line)
                    .px(px(9.))
                    .pb(look.space(5.))
                    .flex()
                    .items_end()
                    .gap(px(16.))
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .children(mark.map(|mark| icon_at(mark, px(13.), look.text_3)))
                            .child(div().min_w_0().truncate().child(name.clone())),
                    )
                    .children(trouble.clone().map(|why| {
                        div()
                            .id(("trouble", ix))
                            .role(Role::Status)
                            .aria_value(why.clone())
                            .text_color(look.warn)
                            .child(why)
                    }))
                    .into_any_element();
            }
            Entry::Model(provider, local, model) => (provider.clone(), *local, model),
        };
        let (hover, focus) = (look.hover, look.accent_ink);
        let name = self.desk.short_name(&provider, &model.id, false);
        let full = (name != model.name).then(|| model.name.clone());
        let (id, name) = (model.id.clone(), SharedString::from(name));
        let mark = self.desk.maker(&provider, &id);
        let mark = mark.and_then(|maker| brand(maker.mark()));
        let mark = mark.unwrap_or(if local { "cpu" } else { "server" });
        let free = model.free.then(|| tr!("Free").to_owned());
        let facts: Vec<_> = free.into_iter().chain(model.window.map(holds)).collect();
        let note = (!facts.is_empty()).then(|| facts.join(", "));
        let book = self.settings.read(cx).book();
        let reads = Takes::by(book, &model.id, model.inputs.as_deref());
        div()
            .id(("model", ix))
            .role(Role::MenuItemRadio)
            .named(name.clone())
            .aria_selected(model.picked)
            .when_some(full, |row, full| row.tooltip(tip(full)))
            .tab_index(0)
            .w_full()
            .h(line)
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .when(model.picked, |row| row.bg(look.hover))
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(icon(mark, look.text_2))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(takes(("takes", ix), reads, places, cx))
            .children(note.map(|note| {
                div()
                    .flex_none()
                    .min_w(look.size(76.))
                    .text_right()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(note)
            }))
            .child(if model.picked {
                icon("check", look.text).into_any_element()
            } else {
                div().flex_none().w(px(16.)).into_any_element()
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_model(&provider, &id, window, cx);
            }))
            .into_any_element()
    }

    // Permissions

    fn modes(&self, now: Mode, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let line = |mode: Mode, cx: &mut Context<Self>| {
            let chosen = mode == now;
            self.radio(mode.id(), mode.label(), mode.line(), chosen, cx)
                .on_click(cx.listener(move |this, _, _, cx| {
                    if chosen {
                        this.dismiss(cx);
                    } else if mode.warning().is_empty() {
                        this.choose_mode(mode, cx);
                    } else {
                        this.wanted = Some(mode);
                        cx.notify();
                    }
                }))
        };
        let mut first: Vec<_> = Mode::SCALE.into_iter().map(|mode| line(mode, cx)).collect();
        if now == Mode::Custom {
            first.push(line(now, cx));
        }
        let more: Vec<_> = Mode::MORE.into_iter().map(|mode| line(mode, cx)).collect();
        let body = div()
            .id("modes")
            .role(Role::Menu)
            .w(px(300.))
            .max_h(px(440.))
            .overflow_y_scroll()
            .p(px(5.))
            .text_size(look.size(13.5))
            .children(first)
            .child(div().my(px(5.)).h(px(1.)).bg(look.line))
            .children(more)
            .child(div().my(px(5.)).h(px(1.)).bg(look.line))
            .child(self.plan_line(cx))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("modes-open", body, cx)
    }

    /// One of several in a menu, with what choosing it means.
    pub(super) fn radio(
        &self,
        id: &'static str,
        label: &'static str,
        line: &'static str,
        chosen: bool,
        cx: &App,
    ) -> Stateful<Div> {
        let look = theme(cx);
        let (hover, focus) = (look.hover, look.accent_ink);
        div()
            .id(id)
            .role(Role::MenuItemRadio)
            .named(label)
            .aria_description(line)
            .aria_selected(chosen)
            .tab_index(0)
            .min_h(look.space(46.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .when(chosen, |row| row.bg(look.hover))
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.35))
                    .child(label)
                    .child(
                        div()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(line),
                    ),
            )
            .when(chosen, |row| row.child(icon("check", look.text)))
    }

    /// A plan before the work, whatever is allowed.
    fn plan_line(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let (hover, focus, on) = (look.hover, look.accent_ink, self.desk.plans_first());
        let line = tr!("Changes nothing until you start the work");
        div()
            .id("plan line")
            .role(Role::MenuItemCheckBox)
            .named(tr!("Plan first"))
            .aria_description(line)
            .aria_toggled(on.into())
            .tab_index(0)
            .min_h(look.space(46.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(look.round(8.))
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_1().border_color(focus))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .line_height(relative(1.35))
                    .child(tr!("Plan first"))
                    .child(
                        div()
                            .text_size(look.size(12.))
                            .text_color(look.text_3)
                            .child(line),
                    ),
            )
            .when(on, |row| row.child(icon("check", look.text)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open = None;
                this.turn_plan_first(cx);
                window.focus(&this.field.focus_handle(cx), cx);
            }))
    }

    pub(super) fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.open = None;
        self.wanted = None;
        self.desk.choose_mode(mode);
        self.settle(cx);
        cx.notify();
    }
}
