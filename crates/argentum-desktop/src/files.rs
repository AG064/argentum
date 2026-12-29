// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Attached files as they are drawn, in the message box and in the chat.

use std::{collections::VecDeque, sync::Arc};

use argentum_view::{
    compose::{Attached, about},
    domain::attachments::AttachmentKind,
};
use gpui::{
    AnyElement, App, Div, ElementId, Global, Image, ImageFormat, ObjectFit, Role, SharedString,
    Stateful, div, img, prelude::*, px, relative,
};

use crate::{icons::icon_alone, kit::Named, theme::theme};

/// Decoded pictures that are kept. The oldest one makes room.
const MOST: usize = 48;

#[derive(Default)]
struct Pictures(VecDeque<(Arc<Vec<u8>>, Arc<Image>)>);

impl Global for Pictures {}

fn image(bytes: &[u8]) -> Arc<Image> {
    let format = if bytes.starts_with(&[0xff, 0xd8]) {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Png
    };
    Arc::new(Image::from_bytes(format, bytes.to_vec()))
}

/// The same bytes are the same picture, so it is decoded once.
fn picture(bytes: &Arc<Vec<u8>>, cx: &mut App) -> Arc<Image> {
    let known = &mut cx.default_global::<Pictures>().0;
    if let Some((_, image)) = known.iter().find(|(one, _)| Arc::ptr_eq(one, bytes)) {
        return image.clone();
    }
    let image = image(bytes);
    known.push_back((bytes.clone(), image.clone()));
    let old = (known.len() > MOST).then(|| known.pop_front()).flatten();
    if let Some((_, old)) = old {
        old.remove_asset(cx);
    }
    image
}

/// A large picture that is kept only while it is looked at.
pub fn large(bytes: &[u8]) -> Arc<Image> {
    image(bytes)
}

pub const fn mark(kind: AttachmentKind) -> &'static str {
    match kind {
        AttachmentKind::Image => "image",
        _ => "file",
    }
}

fn thumb(small: Option<&Arc<Vec<u8>>>, kind: AttachmentKind, cx: &mut App) -> AnyElement {
    match small {
        Some(small) => img(picture(small, cx))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => icon_alone(mark(kind), px(16.), theme(cx).text_2).into_any_element(),
    }
}

/// A file in a row of files: its picture or its mark, its name and what it is.
pub fn tile(
    id: impl Into<ElementId>,
    name: &str,
    file: Option<&Attached>,
    small: Option<&Arc<Vec<u8>>>,
    cx: &mut App,
) -> Stateful<Div> {
    let kind = file.map_or(AttachmentKind::Text, |file| file.meta.kind);
    let line = file.map_or(tr!("Reading").into(), |file| about(&file.meta).into());
    let mark = match file {
        Some(_) => thumb(small, kind, cx),
        None => {
            crate::kit::live_dot(SharedString::from(format!("reads {name}")), cx).into_any_element()
        }
    };
    tile_with(id, mark, name.to_owned().into(), line, cx)
}

/// Anything that goes with a message, with its mark, its name and what it is.
pub fn tile_with(
    id: impl Into<ElementId>,
    mark: AnyElement,
    name: SharedString,
    line: SharedString,
    cx: &App,
) -> Stateful<Div> {
    let look = theme(cx);
    div()
        .id(id)
        .named(name.clone())
        .aria_description(line.clone())
        .flex_none()
        .h(look.space(46.))
        .pl(px(6.))
        .pr(px(12.))
        .flex()
        .items_center()
        .gap(px(9.))
        .rounded(look.round(10.))
        .bg(look.raised)
        .border_1()
        .border_color(look.line)
        .child(
            div()
                .flex_none()
                .size(look.space(33.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(look.round(6.))
                .overflow_hidden()
                .bg(look.pressed)
                .child(mark),
        )
        .child(
            div()
                .min_w_0()
                .max_w(px(190.))
                .line_height(relative(1.35))
                .child(div().truncate().text_size(look.size(13.)).child(name))
                .child(
                    div()
                        .truncate()
                        .text_size(look.size(11.5))
                        .text_color(look.text_3)
                        .child(line),
                ),
        )
}

/// A picture in the chat. Its place has one size, so nothing moves when it comes.
pub fn photo(
    id: impl Into<ElementId>,
    file: &Attached,
    small: Option<&Arc<Vec<u8>>>,
    cx: &mut App,
) -> Stateful<Div> {
    let look = theme(cx).clone();
    let (hover, focus) = (look.line_strong, look.accent_ink);
    div()
        .id(id)
        .role(Role::Button)
        .named(file.meta.name.clone())
        .flex_none()
        .w(px(168.))
        .h(px(112.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(look.round(11.))
        .overflow_hidden()
        .bg(look.raised)
        .border_1()
        .border_color(look.line)
        .cursor_pointer()
        .hover(move |style| style.border_color(hover))
        .focus_visible(move |style| style.border_color(focus))
        .child(thumb(small, file.meta.kind, cx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_picture_is_decoded_once_and_old_ones_make_room(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            let bytes: Vec<_> = (0..=MOST).map(|n| Arc::new(vec![n as u8; 8])).collect();
            let first = picture(&bytes[0], cx);
            assert!(Arc::ptr_eq(&first, &picture(&bytes[0], cx)));
            for one in &bytes {
                picture(one, cx);
            }
            assert_eq!(cx.global::<Pictures>().0.len(), MOST);
            assert!(!Arc::ptr_eq(&first, &picture(&bytes[0], cx)));
        });
    }
}
