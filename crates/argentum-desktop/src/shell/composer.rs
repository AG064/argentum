// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The message box, with the model, the thinking level, the permissions and how full
//! the context is.

use argentum_view::{desk::Choice, domain::ThinkingMode, panel::Tab};
use gpui::{MouseButton, Stateful, uniform_list};

use super::*;
use crate::{
    field,
    kit::{OnPane, Segments, chip, input, ring, segments, tip},
    settings::mode_warning,
};

/// Longer lists get a field to find a model in.
const LONG: usize = 10;

/// One line of the list of models. All are as high as each other, so a long list
/// draws only what is seen.
enum Entry {
    /// The provider, and why it gave no list.
    Provider(SharedString, Option<SharedString>),
    Model(String, bool, Choice),
}

/// "128k", "1M": how much a model holds, at a glance.
fn short(tokens: u64) -> String {
    match tokens {
        0..=999 => tokens.to_string(),
        1_000..=999_999 => format!("{}k", tokens / 1_000),
        _ => {
            let tenths = tokens / 100_000;
            match tenths % 10 {
                0 => format!("{}M", tenths / 10),
                rest => format!("{}.{rest}M", tenths / 10),
            }
        }
    }
}

impl Shell {
    pub(super) fn composer(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let live = self.live();
        let small = narrow(window);
        let compose = &self.desk.compose;
        let written = !compose.text().trim().is_empty() || !compose.files().is_empty();
        let ready = compose.is_ready() && self.blind(cx).is_none();
        let providers = self.desk.providers();
        let local = providers.iter().any(|one| one.selected && one.local);
        let model = self.desk.model_name();
        let level = (!self.desk.levels().is_empty())
            .then(|| self.desk.thinking())
            .filter(|level| *level != ThinkingMode::Off && !small);
        let dictation = self.dictation(cx);
        let writes = dictation.is_none();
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
                    .child(
                        div()
                            .relative()
                            .min_w_0()
                            .child(
                                chip(
                                    "model",
                                    (model.is_some() && !small).then_some(if local {
                                        "cpu"
                                    } else {
                                        "server"
                                    }),
                                    model.unwrap_or_else(|| "Choose a model".to_owned()),
                                    level.map(ThinkingMode::label),
                                    true,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| this.toggle(Open::Models, window, cx),
                                )),
                            )
                            .when(self.open == Some(Open::Models), |slot| {
                                slot.child(self.over(self.models(cx)))
                            }),
                    )
                    .children(self.desk.mode().map(|mode| {
                        div()
                            .relative()
                            .flex_none()
                            .child(
                                chip("mode", Some("shield-check"), mode.label(), None, true, cx)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle(Open::Modes, window, cx)
                                    })),
                            )
                            .when(self.open == Some(Open::Modes), |slot| {
                                slot.child(match self.wanted {
                                    Some(mode) => {
                                        self.over(self.wants_mode(mode, cx)).into_any_element()
                                    }
                                    None => self.over(self.modes(mode, cx)).into_any_element(),
                                })
                            })
                    }))
                    .child(div().flex_1())
                    .children(self.meter(cx))
                    .children(self.speak_buttons(cx))
                    .child(div().w(px(4.)))
                    .when(live, |row| row.child(self.stop_button(cx)))
                    .when(live && (written || !writes), |row| {
                        row.child(div().w(px(4.)))
                    })
                    .children(dictation)
                    .when(writes && (!live || written), |row| {
                        row.child(self.send_button(live, ready, cx))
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
        self.round("stop", "Stop", cx)
            .bg(look.accent)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .child(div().size(px(11.)).rounded(px(3.)).bg(look.accent_text))
            .tooltip(tip("Stop (Esc)"))
            .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
    }

    fn send_button(&self, live: bool, ready: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let label = if live { "Add to this run" } else { "Send" };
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
                button.tooltip(tip(
                    "Add to this run (Enter), or send after it (Ctrl Enter)",
                ))
            })
            .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
    }

    /// How much of the model's context the last request filled.
    fn meter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        let (used, window) = self.desk.meter()?;
        if !self.is_shown("shown.context-meter", cx) {
            return None;
        }
        let words = match window {
            Some(window) => format!("{} of {} tokens", short(used), short(window)),
            None => format!("{} tokens", short(used)),
        };
        let part = used as f32 / window? as f32;
        let opens = self.tabs(cx).contains(&Tab::Context);
        let (hover, focus) = (look.hover, look.accent_ink);
        Some(
            div()
                .id("context")
                .role(if opens { Role::Button } else { Role::Meter })
                .named("Context used")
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
            // The one in use comes first.
            models.sort_by_key(|model| !model.picked);
            let trouble = provider.trouble.map(SharedString::from);
            if !models.is_empty() || (trouble.is_some() && whole) {
                entries.push(Entry::Provider(provider.name.into(), trouble));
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
        self.desk.choose_model(provider, model);
        self.open = None;
        self.settle(cx);
        window.focus(&self.field.focus_handle(cx), cx);
        cx.notify();
    }

    fn models(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let entries = self.entries(cx);
        let (count, line) = (entries.len(), look.space(34.));
        let finds = self.finds_models();
        let height = (line * count as f32).min(px(374.));
        let list = uniform_list(
            "model list",
            count,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let entries = this.entries(cx);
                range
                    .filter_map(|ix| Some(this.model_line(ix, entries.get(ix)?, cx)))
                    .collect::<Vec<_>>()
            }),
        );
        let levels = self.desk.levels();
        let now = self.desk.thinking();
        let labels: Vec<_> = levels.iter().map(|level| level.label()).collect();
        let level = levels.iter().position(|level| *level == now);
        let body = div()
            .id("models")
            .role(Role::Menu)
            .w(px(360.))
            .p(px(6.))
            .text_size(look.size(13.5))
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
                        "Nothing found"
                    } else {
                        "No models yet"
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
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(div().flex_1().text_color(look.text_2).child("Thinking"))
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

    fn model_line(&self, ix: usize, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let line = look.space(34.);
        let (provider, local, model) = match entry {
            Entry::Provider(name, trouble) => {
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
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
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
        let (id, name) = (model.id.clone(), SharedString::from(model.name.clone()));
        let note = if model.free {
            Some("Free".to_owned())
        } else {
            model.window.map(short)
        };
        div()
            .id(("model", ix))
            .role(Role::MenuItemRadio)
            .named(name.clone())
            .aria_selected(model.picked)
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
            .child(icon(if local { "cpu" } else { "server" }, look.text_2))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(note.map(|note| {
                div()
                    .flex_none()
                    .text_size(look.size(12.))
                    .text_color(look.text_3)
                    .child(note)
            }))
            .when(model.picked, |row| row.child(icon("check", look.text)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose_model(&provider, &id, window, cx);
            }))
            .into_any_element()
    }

    // Permissions

    fn modes(&self, now: Mode, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let line = |mode: Mode, cx: &mut Context<Self>| {
            let (hover, focus, chosen) = (look.hover, look.accent_ink, mode == now);
            div()
                .id(mode.id())
                .role(Role::MenuItemRadio)
                .named(mode.label())
                .aria_description(mode.line())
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
                        .child(mode.label())
                        .child(
                            div()
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(mode.line()),
                        ),
                )
                .when(chosen, |row| row.child(icon("check", look.text)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if chosen {
                        this.dismiss(cx);
                    } else if mode_warning(mode).is_empty() {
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
            .on_mouse_down_out(cx.listener(|this, _, _, cx| this.dismiss(cx)));
        floating("modes-open", body, cx)
    }

    pub(super) fn choose_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.open = None;
        self.wanted = None;
        self.desk.choose_mode(mode);
        self.settle(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn tokens_are_short() {
        let all = [
            0, 999, 31_000, 65_536, 999_999, 1_000_000, 1_048_576, 2_500_000,
        ];
        let shown = all.map(short);
        assert_eq!(
            shown,
            ["0", "999", "31k", "65k", "999k", "1M", "1M", "2.5M"]
        );
    }
}
