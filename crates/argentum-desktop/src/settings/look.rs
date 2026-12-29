// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Appearance: themes, a theme of one's own, and what is shown.

use std::collections::BTreeMap;

use argentum_view::say;
use argentum_view::{
    domain::{AppCommand, UI_COLOR_TOKENS, UiColor, UiPreferences, widgets::WidgetPlace},
    palette::{from_hsv, hex, readings, theme as made_of, to_hsv},
    settings::{By, Place, SETTINGS, Value, themes},
};
use gpui::{
    AnyElement, Context, ElementId, FontWeight, Hsla, IntoElement, MouseButton, MouseDownEvent,
    Pixels, Rgba, Role, SharedString, div, linear_color_stop, linear_gradient, prelude::*, px,
    relative,
};

use super::{Drag, Key, Settings, SettingsEvent, rows::Choice};
use crate::{
    icons::{icon, icon_alone, icon_at},
    kit::{Named, Segments, below, floating, input, name, panel, quiet, remember, row, segments},
    theme::{Theme, theme},
};

/// The three colours a theme is made of, and choices for each that go together.
const THREE: [(&str, &str, [u32; 6]); 3] = [
    (
        "canvas",
        said!("Background"),
        [0x0B0B0D, 0x000000, 0x11151C, 0x15110E, 0xF6F6F7, 0xFBF6EE],
    ),
    (
        "text",
        said!("Text"),
        [0xEDEDEF, 0xDCE4EC, 0xF1E6D6, 0xC9D3C5, 0x17171A, 0x2B2622],
    ),
    (
        "accent",
        said!("Accent"),
        [0xD2202E, 0xC8C8CE, 0x2F8F7B, 0xC4762B, 0x4A78DB, 0x8B66CC],
    ),
];

/// What people call each colour.
fn token_label(token: &str) -> &'static str {
    match token {
        "canvas" => tr!("Background"),
        "sidebar" => tr!("Sidebar"),
        "surface" => tr!("Panels"),
        "raised" => tr!("Raised panels"),
        "overlay" => tr!("Menus"),
        "code-bg" => tr!("Code background"),
        "hover" => tr!("Under the pointer"),
        "pressed" => tr!("Chosen"),
        "border" => tr!("Lines"),
        "border-strong" => tr!("Strong lines"),
        "text" => tr!("Text"),
        "text-2" => tr!("Second text"),
        "text-3" => tr!("Quiet text"),
        "silver" => tr!("Silver"),
        "accent" => tr!("Accent"),
        "accent-hover" => tr!("Accent under the pointer"),
        "accent-text" => tr!("Text on accent"),
        "accent-ink" => tr!("Links"),
        "ok" => tr!("Good"),
        "warn" => tr!("Needs you"),
        "danger" => tr!("Problem"),
        "diff-add-text" => tr!("Added text"),
        "diff-add-bg" => tr!("Added lines"),
        "diff-del-text" => tr!("Removed text"),
        "diff-del-bg" => tr!("Removed lines"),
        _ => tr!("Other"),
    }
}

const SETS: [(&str, &[&str]); 3] = [
    (said!("Minimal"), &["reasoning"]),
    (
        said!("Standard"),
        &["sessions", "context-meter", "reasoning", "command-palette"],
    ),
    (said!("Everything"), &["*"]),
];

fn paint(color: UiColor) -> Hsla {
    Rgba {
        r: f32::from(color.r) / 255.,
        g: f32::from(color.g) / 255.,
        b: f32::from(color.b) / 255.,
        a: f32::from(color.a) / 255.,
    }
    .into()
}

fn of(value: u32) -> UiColor {
    let [_, r, g, b] = value.to_be_bytes();
    UiColor { r, g, b, a: 255 }
}

/// The window, small, in a theme's own colours.
pub fn small_window(look: &Theme, round: Pixels, height: Pixels) -> impl IntoElement {
    let line = |width: f32, color: Hsla| {
        div()
            .h(px(3.))
            .w(relative(width))
            .rounded(px(1.5))
            .bg(color)
    };
    div()
        .h(height)
        .w_full()
        .flex()
        .relative()
        .overflow_hidden()
        .rounded(round)
        .bg(look.canvas)
        .children(look.backdrop(0.12))
        .child(
            div()
                .w(relative(0.27))
                .map(|side| {
                    if look.apart() {
                        side.my(px(4.))
                            .ml(px(4.))
                            .rounded(look.round(5.))
                            .border_1()
                    } else {
                        side.h_full().border_r_1().rounded_l(round)
                    }
                })
                .bg(look.small_pane())
                .border_color(look.line)
                .p(px(7.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(line(0.8, look.text_2))
                .child(line(1., look.text_3.opacity(0.6)))
                .child(line(0.7, look.text_3.opacity(0.6))),
        )
        .child(
            div()
                .flex_1()
                .p(px(8.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div().flex().justify_end().child(
                        div()
                            .w(relative(0.5))
                            .h(px(9.))
                            .rounded(look.round(4.))
                            .bg(look.raised),
                    ),
                )
                .child(line(0.9, look.text))
                .child(line(0.6, look.text_2))
                .child(div().flex_1())
                .child(
                    div()
                        .h(px(15.))
                        .px(px(3.))
                        .flex()
                        .items_center()
                        .justify_end()
                        .rounded(look.round(5.))
                        .bg(look.surface)
                        .border_1()
                        .border_color(look.line_strong)
                        .child(div().size(px(8.)).rounded(look.round(3.)).bg(look.accent)),
                ),
        )
}

impl Settings {
    pub(super) fn appearance(&self, small: bool, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections = vec![self.themes(small, cx)];
        sections.extend(self.group(Place::Appearance, said!("Style"), Vec::new(), cx));
        sections.extend(self.group(Place::Appearance, said!("Text and space"), Vec::new(), cx));
        sections.extend(self.group(Place::Appearance, said!("Fonts"), Vec::new(), cx));
        let shown = self.book.has_place(Place::Shown).then(|| {
            self.go(
                None,
                tr!("What is shown"),
                self.set_shown().map(|set| say::text(set).into()),
                Place::Shown,
                cx,
            )
        });
        let widgets = self.book.has_place(Place::Widgets).then(|| {
            let count = self.known.widgets.len();
            self.go(
                None,
                tr!("Widgets"),
                (count > 0).then(|| count.to_string().into()),
                Place::Widgets,
                cx,
            )
        });
        let shown = shown.into_iter().chain(widgets).collect();
        sections.extend(self.group(Place::Appearance, said!("Layout"), shown, cx));
        sections
    }

    fn themes(&self, small: bool, cx: &mut Context<Self>) -> AnyElement {
        let rows = vec![
            self.tiles(if small { 3 } else { 6 }, 82., cx),
            self.go(None, tr!("Your theme"), None, Place::YourTheme, cx),
        ];
        self.section(tr!("Theme"), rows, cx)
    }

    /// Every theme as a small window.
    pub(super) fn tiles(&self, most: u16, height: f32, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx).clone();
        let colored = !self.book.look().colors.is_empty();
        let chosen = (!colored).then(|| self.book.look().preset.clone());
        let mut tiles: Vec<AnyElement> = Vec::new();
        let mut shown: Vec<_> = themes().collect();
        // Two rows at first. The chosen theme is always one of them.
        let room = usize::from(most) * 2;
        let all = shown.len();
        let folds = all > room && !self.unfolded.iter().any(|open| open == "themes");
        if folds {
            let worn = shown
                .iter()
                .position(|one| chosen.as_deref() == Some(one.id));
            if let Some(ix) = worn.filter(|ix| *ix >= room) {
                shown.swap(room - 1, ix);
            }
            shown.truncate(room);
        }
        for preset in shown {
            let id = preset.id;
            let theirs = Theme::new(&UiPreferences {
                preset: id.to_owned(),
                colors: BTreeMap::new(),
                material: None,
                backdrop: None,
                panes: None,
                ..self.book.look().clone()
            });
            tiles.push(
                self.tile(
                    id,
                    preset.label,
                    chosen.as_deref() == Some(id),
                    &theirs,
                    height,
                    cx,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set("look.theme", Value::is(id), cx);
                }))
                .into_any_element(),
            );
        }
        if colored {
            tiles.push(
                self.tile("own", tr!("Yours"), true, &look, height, cx)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show(Place::YourTheme, window, cx);
                    }))
                    .into_any_element(),
            );
        }
        let columns = tiles.len().min(usize::from(most)) as u16;
        div()
            .p(px(12.))
            .child(
                div()
                    .id("themes")
                    .role(Role::RadioGroup)
                    .named(tr!("Theme"))
                    .grid()
                    .grid_cols(columns)
                    .gap(px(if most == 3 { 10. } else { 8. }))
                    .children(tiles),
            )
            .when(folds, |themes| {
                themes.child(div().pt(px(8.)).flex().justify_center().child(
                    quiet("all themes", tr!("Show all {all}", all), cx).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.unfolded.push("themes".into());
                            cx.notify();
                        },
                    )),
                ))
            })
            .into_any_element()
    }

    fn tile(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        chosen: bool,
        theirs: &Theme,
        height: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let look = theme(cx);
        let label = label.into();
        let (edge, hover, focus) = (look.line, look.text_3, look.accent_ink);
        let round = look.round(9.);
        div()
            .id(id)
            .role(Role::RadioButton)
            .named(label.clone())
            .aria_toggled(chosen.into())
            .tab_index(0)
            .min_w_0()
            .cursor_pointer()
            .child(
                // The ring stands off the picture, so it reads in every theme.
                div()
                    .p(px(2.))
                    .rounded(round + px(3.))
                    .border_2()
                    .border_color(if chosen {
                        look.text
                    } else {
                        gpui::transparent_black()
                    })
                    .child(
                        div()
                            .rounded(round)
                            .border_1()
                            .border_color(edge)
                            .when(!chosen, |frame| {
                                frame.hover(move |style| style.border_color(hover))
                            })
                            .child(small_window(theirs, round, px(height))),
                    ),
            )
            .focus_visible(move |style| style.rounded(round).bg(focus.opacity(0.25)))
            .child(
                div()
                    .pt(px(5.))
                    .text_center()
                    .truncate()
                    .text_size(look.size(12.5))
                    .text_color(if chosen { look.text } else { look.text_2 })
                    .when(chosen, |label| label.font_weight(FontWeight::MEDIUM))
                    .child(label),
            )
    }

    // Your theme

    fn color(&self, token: &str) -> UiColor {
        self.book
            .look()
            .resolved_colors()
            .get(token)
            .copied()
            .unwrap_or(of(0))
    }

    /// The colour the open picker shows.
    pub(super) fn picked(&self) -> UiColor {
        from_hsv(self.hsv.0, self.hsv.1, self.hsv.2)
    }

    pub(super) fn wear_picked(&mut self, cx: &mut Context<Self>) {
        let color = self.picked();
        match self.open {
            Some(Key::Three(ix)) => self.set_three(ix, color, cx),
            Some(Key::Token(token)) => self.set_token(token, color, cx),
            _ => {}
        }
    }

    fn set_three(&mut self, ix: usize, color: UiColor, cx: &mut Context<Self>) {
        let mut three = THREE.map(|(token, ..)| self.color(token));
        three[ix] = color;
        // Colours changed one by one start over: the three decide all others.
        let colors = made_of(three[0], three[1], three[2]);
        let _ = self.book.set_colors(colors, By::Owner);
        self.apply(cx);
        cx.notify();
    }

    fn set_token(&mut self, token: &'static str, color: UiColor, cx: &mut Context<Self>) {
        let color = UiColor {
            a: self.color(token).a,
            ..color
        };
        let one = BTreeMap::from([(token.to_owned(), hex(color))]);
        self.refused = match self.book.set_colors(one, By::Owner) {
            Ok(()) => None,
            Err(_) => Some((Key::Token(token), tr!("Text would be hard to read").into())),
        };
        self.apply(cx);
        cx.notify();
    }

    pub(super) fn accept_color(
        &mut self,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let text = text.trim_start_matches('#');
        let color =
            UiColor::parse(&format!("#{text}")).ok_or(tr!("Six digits, such as #D2202E"))?;
        self.hsv = to_hsv(color);
        self.wear_picked(cx);
        Ok(())
    }

    pub(super) fn your_theme(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let own = !self.book.look().colors.is_empty();
        let rows = THREE
            .iter()
            .enumerate()
            .map(|(ix, (token, label, choices))| {
                let label = say::look(label);
                let now = self.color(token);
                let known = choices.iter().any(|choice| of(*choice) == now);
                let mut dots: Vec<AnyElement> = choices
                    .iter()
                    .map(|choice| {
                        let color = of(*choice);
                        self.dot(
                            format!("{label} {}", hex(color)).into(),
                            color,
                            color == now,
                            cx,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.set_three(ix, color, cx)))
                        .into_any_element()
                    })
                    .collect();
                dots.push(self.any_color(
                    Key::Three(ix),
                    tr!("{label}: any color", label).into(),
                    now,
                    !known,
                    cx,
                ));
                row(
                    name(label, None, cx),
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        // The ring around a dot stands outside the row's edge.
                        .mr(px(-4.))
                        .children(dots),
                    cx,
                )
                .into_any_element()
            })
            .collect();
        let right = own.then(|| {
            self.quiet("plain", tr!("Reset colors"), cx, |this, _, cx| {
                let preset = this.book.look().preset.clone();
                this.set("look.theme", Value::Is(preset), cx);
            })
        });
        let mut sections = vec![self.section_with(tr!("Colors"), right, rows, cx)];
        let shape: Vec<AnyElement> = [
            "look.font",
            "look.code-font",
            "look.corners",
            "look.density",
        ]
        .into_iter()
        .filter_map(|id| SETTINGS.iter().find(|setting| setting.id == id))
        .map(|setting| self.one(setting, cx))
        .collect();
        sections.push(self.section(tr!("Type and shape"), shape, cx));
        let read = readings(&self.book.look().resolved_colors())
            .into_iter()
            .map(|one| {
                self.fact(
                    one.label,
                    tr!(
                        "{number} to 1",
                        number = say::decimal(one.contrast.into(), 1)
                    ),
                    cx,
                )
            })
            .collect();
        sections.push(self.section(tr!("Contrast"), read, cx));
        let unfolded = self.unfolded.iter().any(|name| name == "colors");
        let mut every = vec![
            self.pressable(tr!("Every color").into(), cx, |this, _, cx| {
                this.fold("colors", cx)
            })
            .aria_expanded(unfolded)
            .child(div().flex_1().child(tr!("Every color")))
            .child(icon_at(
                if unfolded {
                    "chevron-down"
                } else {
                    "chevron-right"
                },
                px(14.),
                look.text_3,
            ))
            .into_any_element(),
        ];
        if unfolded {
            for token in UI_COLOR_TOKENS.iter().map(|token| token.id) {
                let color = self.color(token);
                let key = Key::Token(token);
                let line = row(
                    name(token_label(token), None, cx),
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .mr(px(-4.))
                        .child(
                            div()
                                .font_family(look.mono.clone())
                                .font_weight(look.mono_weight)
                                .text_size(look.size(12.))
                                .text_color(look.text_3)
                                .child(hex(color)),
                        )
                        .child(self.any_color(
                            key.clone(),
                            token_label(token).into(),
                            color,
                            true,
                            cx,
                        )),
                    cx,
                );
                every.push(self.with_refusal(&key, line, cx));
            }
        }
        sections.push(self.section("", every, cx));
        sections
    }

    pub(super) fn fold(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>) {
        let name = name.into();
        if let Some(ix) = self.unfolded.iter().position(|known| *known == name) {
            self.unfolded.remove(ix);
        } else {
            self.unfolded.push(name);
        }
        cx.notify();
    }

    fn dot(
        &self,
        label: SharedString,
        color: UiColor,
        chosen: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let look = theme(cx);
        let focus = look.accent_ink;
        div()
            .id(label.clone())
            .role(Role::RadioButton)
            .named(label)
            .aria_toggled(chosen.into())
            .tab_index(0)
            .flex_none()
            .size(px(26.))
            .p(px(2.))
            .rounded_full()
            .border_2()
            .border_color(if chosen {
                look.text
            } else {
                gpui::transparent_black()
            })
            .cursor_pointer()
            .focus_visible(move |style| style.border_color(focus))
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(paint(color))
                    .border_1()
                    .border_color(look.line_strong),
            )
    }

    /// A dot that opens the picker. It holds a colour of its own, or a plus.
    fn any_color(
        &self,
        key: Key,
        label: SharedString,
        color: UiColor,
        filled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = theme(cx).clone();
        let open = self.open.as_ref() == Some(&key);
        let opened = key.clone();
        let button = if filled {
            self.dot(label, color, matches!(key, Key::Three(_)) || open, cx)
        } else {
            let hover = look.pressed;
            self.dot(label, color, open, cx).child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(look.overlay)
                    .border_1()
                    .border_color(look.line_strong)
                    .hover(move |style| style.bg(hover))
                    .child(icon_alone("plus", px(12.), look.text_2)),
            )
        };
        div()
            .relative()
            .child(
                button
                    .relative()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.hsv = to_hsv(color);
                        this.toggle(opened.clone(), window, cx);
                    })),
            )
            .when(open, |slot| slot.child(below(self.color_picker(key, cx))))
            .into_any_element()
    }

    fn color_picker(&self, key: Key, cx: &mut Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let (hue, saturation, value) = self.hsv;
        let color = self.picked();
        let pure = paint(from_hsv(hue, 1., 1.));
        let ring = |size: f32| {
            div()
                .absolute()
                .size(px(size))
                .ml(px(-size / 2.))
                .mt(px(-size / 2.))
                .rounded_full()
                .border_2()
                .border_color(gpui::white())
                .shadow(look.resting())
        };
        let round = look.round(8.);
        let across = |from: Hsla, to: Hsla, angle: f32| {
            linear_gradient(
                angle,
                linear_color_stop(from, 0.),
                linear_color_stop(to, 1.),
            )
        };
        let clear = gpui::white().opacity(0.);
        let shade =
            div()
                .id("shade")
                .role(Role::Slider)
                .named(tr!("Strength and brightness"))
                .aria_value(hex(color))
                .relative()
                .w_full()
                .h(px(148.))
                .rounded(round)
                .bg(pure)
                .cursor_pointer()
                .child(div().absolute().inset_0().rounded(round).bg(across(
                    gpui::white(),
                    clear,
                    90.,
                )))
                .child(div().absolute().inset_0().rounded(round).bg(across(
                    gpui::black().opacity(0.),
                    gpui::black(),
                    180.,
                )))
                .child(remember("shade", &self.places))
                .child(
                    ring(16.)
                        .left(relative(saturation))
                        .top(relative(1. - value))
                        .bg(paint(color)),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, _, cx| {
                        let area = this.places.borrow().get("shade").copied();
                        if let Some(area) = area {
                            let drag = Drag::Shade(area);
                            this.drag = Some(drag);
                            this.dragged(drag, event.position, cx);
                        }
                    }),
                );
        let rainbow = div()
            .id("hue")
            .role(Role::Slider)
            .named(tr!("Color"))
            .aria_numeric_value(f64::from(hue) * 360.)
            .relative()
            .w_full()
            .h(px(14.))
            .flex()
            .cursor_pointer()
            .children((0..6).map(|part| {
                let at = |n: i32| paint(from_hsv(n as f32 / 6., 1., 1.));
                div()
                    .flex_1()
                    .h_full()
                    .when(part == 0, |part| part.rounded_l(px(7.)))
                    .when(part == 5, |part| part.rounded_r(px(7.)))
                    .bg(across(at(part), at(part + 1), 90.))
            }))
            .child(remember("hue", &self.places))
            .child(ring(18.).left(relative(hue)).top(px(7.)).bg(pure))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let area = this.places.borrow().get("hue").copied();
                    if let Some(area) = area {
                        let drag = Drag::Hue(area);
                        this.drag = Some(drag);
                        this.dragged(drag, event.position, cx);
                    }
                }),
            );
        let typed = key.clone();
        let code = match self.is_typing(&key) {
            Some(field) => input(&look)
                .w_full()
                .border_color(look.silver)
                .font_family(look.mono.clone())
                .child(field.clone())
                .into_any_element(),
            None => input(&look)
                .id("code")
                .role(Role::Button)
                .named(tr!("Color code {hex}", hex = hex(color)))
                .tab_index(0)
                .w_full()
                .font_family(look.mono.clone())
                .font_weight(look.mono_weight)
                .child(hex(color))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.begin(typed.clone(), window, cx);
                }))
                .into_any_element(),
        };
        let refused = self.refused.as_ref().filter(|(at, _)| *at == key);
        let body = div()
            .w(px(248.))
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(shade)
            .child(rainbow)
            .child(code)
            .children(refused.map(|(_, why)| {
                div()
                    .text_size(look.size(12.))
                    .text_color(look.danger)
                    .child(why.clone())
            }))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_open(window, cx)));
        floating(key.id(), body, cx)
    }

    // What is shown

    fn parts() -> impl Iterator<Item = &'static str> {
        SETTINGS
            .iter()
            .filter_map(|setting| setting.id.strip_prefix("shown."))
    }

    fn set_shown(&self) -> Option<&'static str> {
        SETS.iter()
            .find(|(_, set)| {
                Self::parts().all(|part| {
                    let wanted = set.contains(&part) || set == &["*"];
                    self.book.get(&format!("shown.{part}")).on() == wanted
                })
            })
            .map(|(label, _)| *label)
    }

    /// Three sets of what is shown.
    pub(super) fn sets(&self, cx: &mut Context<Self>) -> gpui::Div {
        let chosen = self
            .set_shown()
            .and_then(|set| SETS.iter().position(|(label, _)| *label == set))
            .unwrap_or(usize::MAX);
        let labels = SETS.map(|(label, _)| say::text(label));
        segments(
            "set",
            &labels,
            chosen,
            &Segments::of(theme(cx)),
            cx.listener(|this, ix: &usize, _, cx| {
                let set = SETS[*ix].1;
                for setting in SETTINGS {
                    if let Some(part) = setting.id.strip_prefix("shown.") {
                        let on = set.contains(&part) || set == ["*"];
                        this.set(setting.id, Value::On(on), cx);
                    }
                }
                this.moved = None;
            }),
        )
    }

    /// Every widget of the open project, also where nothing of it can be seen now.
    pub(super) fn widgets(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let mut rows = vec![
            self.pressable(tr!("Ask for a widget").into(), cx, |_, _, cx| {
                cx.emit(SettingsEvent::Ask(tr!("Make a widget that shows ")));
            })
            .text_color(look.text_2)
            .child(icon("plus", look.text_2))
            .child(tr!("Ask for a widget"))
            .into_any_element(),
        ];
        let places = || WidgetPlace::ALL.into_iter();
        rows.extend(self.known.widgets.iter().map(|kept| {
            let (title, here) = (&kept.widget.title, kept.widget.place);
            let list = places().map(|place| Choice {
                label: say::widget_place(place).into(),
                ..Choice::new(place.id(), "")
            });
            let moved = kept.widget.id.clone();
            let gone = kept.clone();
            let place = self.pick(
                Key::Widget(kept.widget.id.clone().into()),
                tr!("Place of {title}", title),
                say::widget_place(here),
                (false, here.id().into()),
                list.collect(),
                cx,
                move |this, place, cx| {
                    let place = WidgetPlace::ALL.into_iter().find(|one| one.id() == place);
                    if let Some(place) = place.filter(|place| *place != here) {
                        this.command(
                            AppCommand::MoveWidget {
                                id: moved.clone(),
                                place,
                                before: None,
                                at: None,
                            },
                            cx,
                        );
                    }
                },
            );
            self.line(title.clone().into(), cx)
                .when(kept.project.is_none(), |row| {
                    row.child(
                        div()
                            .flex_none()
                            .pr(px(10.))
                            .text_size(look.size(12.5))
                            .text_color(look.text_3)
                            .child(tr!("Every project")),
                    )
                })
                .child(div().pr(px(4.)).child(place))
                .child(self.bin(
                    format!("widget {}", kept.widget.id),
                    tr!("Remove {title}", title),
                    cx,
                    move |this, _, cx| {
                        this.remove(
                            tr!("{name} removed", name = gone.widget.title),
                            AppCommand::RemoveWidget {
                                id: gone.widget.id.clone(),
                            },
                            AppCommand::SaveWidget {
                                kept: Box::new(gone.clone()),
                            },
                            cx,
                        );
                    },
                ))
                .into_any_element()
        }));
        vec![self.section("", rows, cx)]
    }

    pub(super) fn shown(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let look = theme(cx).clone();
        let top = div()
            .pt(look.space(18.))
            .flex()
            .flex_col()
            .gap(look.space(16.))
            .child(div().flex().child(self.sets(cx)))
            .child(panel(vec![self.outline(cx).into_any_element()], cx))
            .into_any_element();
        let mut sections = vec![top];
        sections.extend(self.groups(Place::Shown, cx));
        sections
    }

    /// The window as an outline. Each part appears and goes with its switch.
    fn outline(&self, cx: &Context<Self>) -> impl IntoElement {
        let look = theme(cx).clone();
        let on = |part: &str| self.book.get(&format!("shown.{part}")).on();
        let line = |width: f32, strong: bool| {
            div()
                .h(px(4.))
                .w(relative(width))
                .rounded(px(2.))
                .bg(if strong {
                    look.text_3
                } else {
                    look.line_strong
                })
        };
        let tabs: Vec<&str> = [
            "plan",
            "activity",
            "changes",
            "git",
            "files",
            "usage",
            "requests",
            "trajectory",
        ]
        .into_iter()
        .filter(|part| on(part))
        .collect();
        let right = self.book.get("look.side-panel").word() != "left";
        let side =
            (!tabs.is_empty()).then(|| {
                div()
                    .w(relative(0.27))
                    .h_full()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .bg(look.canvas.opacity(0.5))
                    .when(right, |side| side.border_l_1())
                    .when(!right, |side| side.border_r_1())
                    .border_color(look.line)
                    .child(div().flex().gap(px(4.)).pb(px(3.)).children(
                        tabs.iter().enumerate().map(|(ix, _)| {
                            div().h(px(6.)).flex_1().rounded(px(2.)).bg(if ix == 0 {
                                look.text_3
                            } else {
                                look.line_strong
                            })
                        }),
                    ))
                    .child(line(0.9, false))
                    .child(line(0.6, false))
                    .child(line(0.75, false))
            });
        let bar = on("status-bar").then(|| {
            div()
                .h(px(5.))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(10.))
                .children(
                    ["context_left", "cost", "limits", "cache_hits"]
                        .into_iter()
                        .filter(|item| self.book.get(&format!("bar.{item}")).on())
                        .map(|_| {
                            div()
                                .h(px(4.))
                                .w(px(28.))
                                .rounded(px(2.))
                                .bg(look.line_strong)
                        }),
                )
        });
        let chat = div()
            .flex_1()
            .h_full()
            .px(px(26.))
            .py(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(on("goal").then(|| {
                div()
                    .h(px(13.))
                    .rounded(look.round(4.))
                    .border_1()
                    .border_color(look.line_strong)
            }))
            .child(
                div().flex().justify_end().child(
                    div()
                        .w(relative(0.45))
                        .h(px(16.))
                        .rounded(look.round(6.))
                        .bg(look.pressed),
                ),
            )
            .children(on("reasoning").then(|| line(0.3, false)))
            .child(line(0.95, true))
            .child(line(0.7, true))
            .child(div().flex_1())
            .child(
                div()
                    .h(px(25.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(6.))
                    .rounded(look.round(7.))
                    .border_1()
                    .border_color(look.line_strong)
                    .children(on("context-meter").then(|| {
                        div()
                            .size(px(11.))
                            .rounded_full()
                            .border_2()
                            .border_color(look.text_3)
                    }))
                    .child(div().size(px(13.)).rounded(look.round(4.)).bg(look.text_2)),
            )
            .children(bar);
        let frame = div()
            .h(px(190.))
            .w_full()
            .max_w(px(470.))
            .rounded(look.round(10.))
            .bg(look.canvas)
            .border_1()
            .border_color(look.line_strong)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .w(relative(0.23))
                            .h_full()
                            .p(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(7.))
                            .border_r_1()
                            .border_color(look.line)
                            .child(line(0.6, true))
                            .children(on("command-palette").then(|| {
                                div()
                                    .h(px(11.))
                                    .rounded(look.round(4.))
                                    .border_1()
                                    .border_color(look.line_strong)
                            }))
                            .children(on("sessions").then(|| {
                                div()
                                    .pt(px(4.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.))
                                    .child(line(0.9, false))
                                    .child(line(0.7, false))
                                    .child(line(0.85, false))
                                    .child(line(0.6, false))
                            })),
                    )
                    .map(|row| match (side, right) {
                        (Some(side), true) => row.child(chat).child(side),
                        (Some(side), false) => row.child(side).child(chat),
                        (None, _) => row.child(chat),
                    }),
            );
        div()
            .id("outline")
            .role(Role::Image)
            .named(tr!("The window with the parts that are on"))
            .p(px(18.))
            .flex()
            .justify_center()
            .child(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_colour_has_a_name_of_its_own() {
        let names: Vec<_> = UI_COLOR_TOKENS
            .iter()
            .map(|token| token_label(token.id))
            .collect();
        for (ix, name) in names.iter().enumerate() {
            assert!(*name != "Other" && !names[..ix].contains(name), "{name}");
        }
    }
}
