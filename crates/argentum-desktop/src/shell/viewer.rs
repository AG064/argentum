// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One attached file over the window: the picture, or what the file says.

use std::sync::Arc;

use argentum_view::{
    code,
    compose::{Attached, Seen, about},
};
use gpui::{ClipboardItem, HighlightStyle, Image, ObjectFit, StyledText, img, list};

use super::*;
use crate::{
    chat::code_color,
    files::{large, mark},
};

/// A line of a file, with its colours.
struct Written {
    text: SharedString,
    kinds: Vec<(std::ops::Range<usize>, code::Kind)>,
}

enum Shows {
    Nothing,
    Picture(Arc<Image>),
    Text(Vec<Written>, Arc<str>),
}

pub(super) struct Viewed {
    file: Attached,
    /// Nothing while it is read.
    shows: Option<Shows>,
    lines: ListState,
}

/// Cuts the text into lines and gives each its part of the colours.
fn written(name: &str, text: &str) -> Vec<Written> {
    let lang = name.rsplit_once('.').map_or("", |(_, end)| end);
    let mut kinds = code::parts(lang, text).into_iter().peekable();
    let mut lines = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let end = start + line.len();
        let shown = line.trim_end_matches(['\n', '\r']);
        let mut here = Vec::new();
        while let Some((range, kind)) = kinds.peek().cloned() {
            if range.start >= end {
                break;
            }
            let from = range.start.max(start) - start;
            let to = (range.end.min(end) - start).min(shown.len());
            if from < to {
                here.push((from..to, kind));
            }
            // A comment can go on in the next line.
            if range.end > end {
                break;
            }
            kinds.next();
        }
        lines.push(Written {
            text: shown.to_owned().into(),
            kinds: here,
        });
        start = end;
    }
    lines
}

fn shows(file: &Attached, seen: Option<&Seen>) -> Shows {
    let Some(seen) = seen else {
        return Shows::Nothing;
    };
    if let Some(picture) = &seen.picture {
        return Shows::Picture(large(picture));
    }
    match &seen.text {
        Some(text) => Shows::Text(written(&file.meta.name, text), text.clone()),
        None => Shows::Nothing,
    }
}

impl Shell {
    pub(super) fn view_file(
        &mut self,
        file: &Attached,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_file(cx);
        self.open = None;
        self.viewed = Some(Viewed {
            file: file.clone(),
            shows: None,
            lines: ListState::new(0, ListAlignment::Top, px(300.)),
        });
        self.desk.want_file(file);
        self.fill_viewed();
        window.focus(&self.focus, cx);
        self.settle(cx);
        cx.notify();
    }

    /// Takes what the file looks like, as soon as it is known.
    pub(super) fn fill_viewed(&mut self) {
        let Some(viewed) = self.viewed.as_mut().filter(|one| one.shows.is_none()) else {
            return;
        };
        if let Some(seen) = self.desk.seen(&viewed.file) {
            let shows = shows(&viewed.file, seen);
            if let Shows::Text(lines, _) = &shows {
                viewed.lines.reset(lines.len());
            }
            viewed.shows = Some(shows);
        }
    }

    /// Says whether a file was open.
    pub(super) fn close_file(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(viewed) = self.viewed.take() else {
            return false;
        };
        // A large picture is not kept.
        if let Some(Shows::Picture(picture)) = viewed.shows {
            picture.remove_asset(cx);
        }
        cx.notify();
        true
    }

    fn viewed_line(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let look = theme(cx);
        let Some(Shows::Text(lines, _)) = self.viewed.as_ref().and_then(|one| one.shows.as_ref())
        else {
            return div().into_any_element();
        };
        let Some(line) = lines.get(ix) else {
            return div().into_any_element();
        };
        let looks = line.kinds.iter().map(|(range, kind)| {
            let style = HighlightStyle {
                color: Some(code_color(*kind, look)),
                ..HighlightStyle::default()
            };
            (range.clone(), style)
        });
        let last = ix + 1 == lines.len();
        div()
            .w_full()
            .px(px(20.))
            .when(ix == 0, |line| line.pt(look.space(14.)))
            .when(last, |line| line.pb(look.space(18.)))
            .min_h(look.size(12.5) * 1.6)
            .child(StyledText::new(line.text.clone()).with_highlights(looks))
            .into_any_element()
    }

    pub(super) fn viewer(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let look = theme(cx).clone();
        let viewed = self.viewed.as_ref()?;
        let name = SharedString::from(viewed.file.meta.name.clone());
        let kind = viewed.file.meta.kind;
        let copy = match &viewed.shows {
            Some(Shows::Text(_, text)) => Some(text.clone()),
            _ => None,
        };
        let middle = |child: AnyElement| {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(child)
                .into_any_element()
        };
        let body = match &viewed.shows {
            None => middle(live_dot("reads file", cx).into_any_element()),
            Some(Shows::Nothing) => middle(
                div()
                    .text_color(look.text_2)
                    .child("This file is not here any more")
                    .into_any_element(),
            ),
            Some(Shows::Picture(picture)) => div()
                .size_full()
                .p(px(12.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    // The picture brings its own shape, which must not reach past the panel.
                    img(picture.clone())
                        .size_full()
                        .max_h_full()
                        .object_fit(ObjectFit::ScaleDown),
                )
                .into_any_element(),
            Some(Shows::Text(..)) => div()
                .size_full()
                .font_family(look.mono.clone())
                .font_weight(look.mono_weight)
                .text_size(look.size(12.5))
                .line_height(relative(1.6))
                .text_color(look.text_2)
                .child(
                    list(
                        viewed.lines.clone(),
                        cx.processor(|this, ix: usize, _, cx| this.viewed_line(ix, cx)),
                    )
                    .size_full(),
                )
                .into_any_element(),
        };
        let edge = if narrow(window) { px(10.) } else { px(40.) };
        let size = window.viewport_size();
        let width = match &viewed.shows {
            Some(Shows::Picture(_)) => px(1400.),
            _ => px(880.),
        };
        let panel = div()
            .id("file")
            .role(Role::Dialog)
            .named(name.clone())
            .w((size.width - edge * 2.).min(width))
            .h(size.height - edge * 2.)
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .h(look.space(48.))
                    .pl(px(18.))
                    .pr(px(9.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(look.line)
                    .child(icon(mark(kind), look.text_3))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(look.size(12.5))
                            .text_color(look.text_3)
                            .child(about(&viewed.file.meta)),
                    )
                    .child(div().flex_1())
                    .children(copy.map(|text| {
                        icon_button("copy file", "copy", "Copy text", cx).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                                this.say("Copied".into(), None, cx);
                            },
                        ))
                    }))
                    .child(icon_button("close file", "x", "Close (Esc)", cx).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.close_file(cx);
                            window.focus(&this.field.focus_handle(cx), cx);
                        }),
                    )),
            )
            .child(div().flex_1().min_h_0().child(body));
        Some(
            div()
                .id("file back")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::black().opacity(0.55))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_file(cx);
                    window.focus(&this.field.focus_handle(cx), cx);
                }))
                .child(floating("file opens", div().child(panel), cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_gets_its_own_part_of_the_colours() {
        let text = "/* one\r\ntwo */ let a = 1;\n\nlet b = \"x\";";
        let lines = written("a.rs", text);
        let parts: Vec<Vec<_>> = lines
            .iter()
            .map(|line| {
                let part = |(range, kind): &(std::ops::Range<usize>, _)| {
                    (line.text[range.clone()].to_owned(), *kind)
                };
                line.kinds.iter().map(part).collect()
            })
            .collect();
        assert_eq!(lines[0].text.as_ref(), "/* one");
        assert_eq!(parts[0], [("/* one".to_owned(), code::Kind::Note)]);
        assert_eq!(parts[1][0], ("two */".to_owned(), code::Kind::Note));
        assert!(parts[1].contains(&("let".to_owned(), code::Kind::Word)));
        assert!(parts[2].is_empty());
        assert!(parts[3].contains(&("\"x\"".to_owned(), code::Kind::Text)));
        assert_eq!(written("notes.txt", "").len(), 0);
    }
}
