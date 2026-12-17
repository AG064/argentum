// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Files on messages as the interface shows them: the cards in the composer
//! before sending, the cards on a sent message, and the larger preview a click
//! opens. The bytes come from the owner's chosen files or the store; nothing
//! here reads a file on its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;

use argentum_domain::attachments::{
    self as att, AttachmentContent, AttachmentKind, AttachmentMeta, FileAttachment,
    MessageAttachment,
};
use argentum_domain::{MessageId, SessionId};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};

use crate::{App, AttachmentView, MainWindow};

/// Reads one stored file of a message of the shown session.
pub type AttachmentLoader =
    Arc<dyn Fn(SessionId, MessageId, u32) -> Option<AttachmentContent> + Send + Sync>;

/// Pixels of a card thumbnail: twice its size, so it stays sharp on dense screens.
const THUMB_PIXELS: u32 = 80;
/// Longest side of the picture in the larger preview.
const PREVIEW_PIXELS: u32 = 1600;
/// Most text the larger preview shows.
const PREVIEW_TEXT_BYTES: usize = 48 * 1024;
/// A picture is decoded only when it fits this much memory.
const DECODE_BYTES: u64 = 96 * 1024 * 1024;

/// A file attached in the composer, with the bytes read when it was chosen.
struct Pending {
    file: FileAttachment,
    bytes: Vec<u8>,
    meta: AttachmentMeta,
    thumb: Option<Image>,
}

thread_local! {
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
    /// The files of the message just sent, for its bubble until the stored
    /// message replaces it.
    static LIVE: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
    static THUMBS: RefCell<HashMap<(MessageId, u32), Option<Image>>> = RefCell::new(HashMap::new());
}

/// The stored files of the shown messages, and how to read one.
#[derive(Clone, Default)]
pub(crate) struct AttachmentSource {
    pub by_message: Arc<HashMap<MessageId, Vec<MessageAttachment>>>,
    pub loader: Option<AttachmentLoader>,
    pub session: Option<SessionId>,
}

impl AttachmentSource {
    pub(crate) fn new(
        attachments: &[MessageAttachment],
        loader: Option<AttachmentLoader>,
        session: Option<SessionId>,
    ) -> Self {
        let mut by_message = HashMap::<MessageId, Vec<MessageAttachment>>::new();
        for attachment in attachments {
            by_message
                .entry(attachment.message_id)
                .or_default()
                .push(attachment.clone());
        }
        Self {
            by_message: Arc::new(by_message),
            loader,
            session,
        }
    }

    /// The cards of one message, or none.
    pub(crate) fn views(&self, message: MessageId) -> Vec<AttachmentView> {
        self.by_message
            .get(&message)
            .map(|files| {
                files
                    .iter()
                    .map(|file| {
                        let thumb = (file.meta.kind == AttachmentKind::Image)
                            .then(|| self.thumb(message, file.ordinal))
                            .flatten();
                        view_of(&file.meta, thumb, file.ordinal as i32, String::new())
                    })
                    .collect::<Vec<_>>()
            })
            .map(even_heights)
            .unwrap_or_default()
    }

    pub(crate) fn has(&self, message: MessageId) -> bool {
        self.by_message.contains_key(&message)
    }

    fn thumb(&self, message: MessageId, ordinal: u32) -> Option<Image> {
        if let Some(cached) =
            THUMBS.with(|thumbs| thumbs.borrow().get(&(message, ordinal)).cloned())
        {
            return cached;
        }
        let made = self
            .loader
            .as_ref()
            .zip(self.session)
            .and_then(|(loader, session)| loader(session, message, ordinal))
            .and_then(|content| thumbnail(&content.bytes));
        THUMBS.with(|thumbs| {
            let mut thumbs = thumbs.borrow_mut();
            if thumbs.len() > 256 {
                thumbs.clear();
            }
            thumbs.insert((message, ordinal), made.clone());
        });
        made
    }

    /// One stored file, for the larger preview.
    pub(crate) fn load(&self, message: MessageId, ordinal: u32) -> Option<AttachmentContent> {
        let (loader, session) = self.loader.as_ref().zip(self.session)?;
        loader(session, message, ordinal)
    }
}

/// "Rust  ·  4.2 KB", "PDF  ·  3 pages  ·  120.0 KB", "812 B".
pub(crate) fn detail_of(meta: &AttachmentMeta) -> String {
    let size = att::size_label(meta.size);
    match meta.kind {
        AttachmentKind::Text => format!("{}  ·  {size}", meta.language),
        AttachmentKind::Pdf if meta.pages == 1 => format!("PDF  ·  1 page  ·  {size}"),
        AttachmentKind::Pdf if meta.pages > 1 => format!("PDF  ·  {} pages  ·  {size}", meta.pages),
        AttachmentKind::Pdf => format!("PDF  ·  {size}"),
        AttachmentKind::Image => format!("Picture  ·  {size}"),
        AttachmentKind::Other => size,
    }
}

pub(crate) fn view_of(
    meta: &AttachmentMeta,
    thumb: Option<Image>,
    ordinal: i32,
    warning: String,
) -> AttachmentView {
    AttachmentView {
        name: meta.name.clone().into(),
        kind: meta.kind.id().into(),
        detail: detail_of(meta).into(),
        preview: meta.preview.clone().into(),
        has_thumb: thumb.is_some(),
        thumb: thumb.unwrap_or_default(),
        ordinal,
        warning: warning.into(),
        card_h: 0.0,
    }
}

/// Gives every card of one list the same height: the tallest kind present.
pub(crate) fn even_heights(mut views: Vec<AttachmentView>) -> Vec<AttachmentView> {
    let height = views
        .iter()
        .map(|view| {
            52.0 + if view.preview.is_empty() { 0.0 } else { 78.0 }
                + if view.warning.is_empty() { 0.0 } else { 66.0 }
        })
        .fold(52.0_f32, f32::max);
    for view in &mut views {
        view.card_h = height;
    }
    views
}

/// A small square picture of a PNG or JPEG, or nothing when it cannot be read
/// within the decoding limits.
pub(crate) fn thumbnail(bytes: &[u8]) -> Option<Image> {
    let decoded = decode_within_limits(bytes)?;
    let small = decoded.resize_to_fill(
        THUMB_PIXELS,
        THUMB_PIXELS,
        image::imageops::FilterType::Triangle,
    );
    Some(to_slint(&small))
}

fn decode_within_limits(bytes: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(DECODE_BYTES);
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    reader.limits(limits);
    reader.decode().ok()
}

fn to_slint(picture: &image::DynamicImage) -> Image {
    let rgba = picture.to_rgba8();
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    );
    Image::from_rgba8(buffer)
}

fn publish_pending(window: &MainWindow) {
    let views = PENDING.with(|pending| {
        pending
            .borrow()
            .iter()
            .enumerate()
            .map(|(index, file)| {
                view_of(
                    &file.meta,
                    file.thumb.clone(),
                    index as i32,
                    att::refusal_for(&file.meta).unwrap_or_default(),
                )
            })
            .collect::<Vec<_>>()
    });
    window
        .global::<App>()
        .set_pending_attachments(slint::ModelRc::new(VecModel::from(even_heights(views))));
}

/// Adds files the owner chose to the next message. A file that breaks a limit,
/// or a picture while Images in messages is off, is left out with the reason
/// shown under the cards.
pub fn add_pending_files(window: &MainWindow, files: Vec<FileAttachment>) {
    use base64::Engine;
    let app = window.global::<App>();
    let images_on = app.get_images_module_on();
    let mut notice = String::new();
    for file in files {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(&file.data_base64) else {
            notice = format!("{} could not be read.", att::sanitize_name(&file.name));
            continue;
        };
        let meta = att::describe(&file.name, &bytes, file.pdf_text.as_deref(), file.pdf_pages);
        if meta.kind == AttachmentKind::Image && !images_on {
            notice = "Pictures need Images in messages. Turn it on in Settings > Capabilities."
                .to_owned();
            continue;
        }
        let mut sizes = PENDING.with(|pending| {
            pending
                .borrow()
                .iter()
                .map(|file| file.meta.size)
                .collect::<Vec<_>>()
        });
        sizes.push(meta.size);
        if let Err(reason) = att::check_limits(&sizes) {
            notice = reason;
            continue;
        }
        let thumb = (meta.kind == AttachmentKind::Image)
            .then(|| thumbnail(&bytes))
            .flatten();
        PENDING.with(|pending| {
            pending.borrow_mut().push(Pending {
                file,
                bytes,
                meta,
                thumb,
            });
        });
    }
    app.set_attachment_notice(notice.into());
    publish_pending(window);
}

/// Files on the next message are replaced by `files`.
pub fn set_pending_files(window: &MainWindow, files: Vec<FileAttachment>) {
    PENDING.with(|pending| pending.borrow_mut().clear());
    add_pending_files(window, files);
}

pub(crate) fn remove_pending(window: &MainWindow, index: usize) {
    PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        if index < pending.len() {
            pending.remove(index);
        }
    });
    window
        .global::<App>()
        .set_attachment_notice(SharedString::default());
    publish_pending(window);
}

/// Drops the pictures among the pending files, when Images in messages is
/// turned off.
pub(crate) fn drop_pending_images(window: &MainWindow) {
    let had = PENDING.with(|pending| {
        let mut pending = pending.borrow_mut();
        let before = pending.len();
        pending.retain(|file| file.meta.kind != AttachmentKind::Image);
        before != pending.len()
    });
    if had {
        publish_pending(window);
    }
}

/// The files on the next message, which leave the composer. Their cards stay
/// on the message's bubble until the stored message replaces it.
pub(crate) fn take_pending_files(window: &MainWindow) -> Vec<FileAttachment> {
    let taken = PENDING.with(|pending| std::mem::take(&mut *pending.borrow_mut()));
    let app = window.global::<App>();
    app.set_attachment_notice(SharedString::default());
    app.set_pending_attachments(slint::ModelRc::default());
    let files = taken.iter().map(|file| file.file.clone()).collect();
    let views = taken
        .iter()
        .enumerate()
        .map(|(index, file)| view_of(&file.meta, file.thumb.clone(), index as i32, String::new()))
        .collect::<Vec<_>>();
    app.set_live_attachments(slint::ModelRc::new(VecModel::from(even_heights(views))));
    LIVE.with(|live| *live.borrow_mut() = taken);
    files
}

/// Forgets the cards of the message just sent.
pub(crate) fn clear_live_files(app: &App) {
    LIVE.with(|live| live.borrow_mut().clear());
    app.set_live_attachments(slint::ModelRc::default());
}

/// How many files wait in the composer.
pub fn pending_count() -> usize {
    PENDING.with(|pending| pending.borrow().len())
}

fn content_of(file: &Pending) -> AttachmentContent {
    AttachmentContent {
        meta: file.meta.clone(),
        bytes: file.bytes.clone(),
        text: file.file.pdf_text.clone(),
    }
}

/// A pending or just-sent file, for the larger preview.
pub(crate) fn local_content(live: bool, index: usize) -> Option<AttachmentContent> {
    let source = if live { &LIVE } else { &PENDING };
    source.with(|files| files.borrow().get(index).map(content_of))
}

/// The text the larger preview shows, cut at a line, and whether it was cut.
fn bounded_preview_text(text: &str) -> (String, bool) {
    if text.len() <= PREVIEW_TEXT_BYTES {
        return (text.to_owned(), false);
    }
    let mut end = PREVIEW_TEXT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = text[..end].rfind('\n').unwrap_or(end);
    (text[..cut].to_owned(), true)
}

/// Fills the larger preview from one file and opens it.
pub(crate) fn show_preview(window: &MainWindow, content: &AttachmentContent) {
    let app = window.global::<App>();
    let meta = &content.meta;
    let mut text = String::new();
    let mut note = String::new();
    let mut picture = None;
    match meta.kind {
        AttachmentKind::Image => {
            picture = decode_within_limits(&content.bytes).map(|decoded| {
                let longest = decoded.width().max(decoded.height());
                if longest > PREVIEW_PIXELS {
                    to_slint(&decoded.resize(
                        PREVIEW_PIXELS,
                        PREVIEW_PIXELS,
                        image::imageops::FilterType::Triangle,
                    ))
                } else {
                    to_slint(&decoded)
                }
            });
            if picture.is_none() {
                note = "This picture could not be shown here.".to_owned();
            }
        }
        AttachmentKind::Text => {
            let body = String::from_utf8_lossy(&content.bytes);
            let (shown, cut) = bounded_preview_text(&body);
            text = shown;
            if cut {
                note = format!(
                    "Showing the start of this {} file. The model receives the whole file.",
                    att::size_label(meta.size)
                );
            }
        }
        AttachmentKind::Pdf => match content.text.as_deref() {
            Some(extracted) if !extracted.trim().is_empty() => {
                let (shown, cut) = bounded_preview_text(extracted);
                text = shown;
                note = if cut {
                    "Showing the start of the text read from this PDF.".to_owned()
                } else {
                    "The text read from this PDF. The model receives this text, not the pages."
                        .to_owned()
                };
            }
            _ => {
                note = "No text could be read from this PDF, so it cannot be sent to a model."
                    .to_owned();
            }
        },
        AttachmentKind::Other => {
            note = "This file is not text, a picture or a PDF, so no model can read it.".to_owned();
        }
    }
    app.set_attachment_preview_name(meta.name.clone().into());
    app.set_attachment_preview_detail(detail_of(meta).into());
    app.set_attachment_preview_text(text.into());
    app.set_attachment_preview_note(note.into());
    app.set_attachment_preview_has_image(picture.is_some());
    app.set_attachment_preview_image(picture.unwrap_or_default());
    app.set_attachment_preview_open(true);
}

pub(crate) fn close_preview(window: &MainWindow) {
    let app = window.global::<App>();
    app.set_attachment_preview_open(false);
    app.set_attachment_preview_image(Image::default());
    app.set_attachment_preview_has_image(false);
    app.set_attachment_preview_text(SharedString::default());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let picture = image::RgbaImage::from_pixel(width, height, image::Rgba([200, 30, 40, 255]));
        picture
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .expect("png");
        bytes
    }

    #[test]
    fn details_name_language_pages_and_size() {
        let text = att::describe("a.rs", b"fn main() {}", None, None);
        assert_eq!(detail_of(&text), "Rust  ·  12 B");
        let pdf = att::describe("a.pdf", b"%PDF-1.4", Some("x"), Some(3));
        assert_eq!(detail_of(&pdf), "PDF  ·  3 pages  ·  8 B");
        let one = att::describe("a.pdf", b"%PDF-1.4", Some("x"), Some(1));
        assert_eq!(detail_of(&one), "PDF  ·  1 page  ·  8 B");
        let other = att::describe("a.bin", &[0, 1, 2], None, None);
        assert_eq!(detail_of(&other), "3 B");
    }

    #[test]
    fn thumbnails_are_square_and_bounded() {
        let thumb = thumbnail(&png(300, 100)).expect("thumbnail");
        let size = thumb.size();
        assert_eq!((size.width, size.height), (THUMB_PIXELS, THUMB_PIXELS));
        assert!(thumbnail(b"not a picture").is_none());
    }

    #[test]
    fn the_preview_text_is_cut_at_a_line() {
        let line = "x".repeat(99);
        let text = (0..1000)
            .map(|_| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let (shown, cut) = bounded_preview_text(&text);
        assert!(cut);
        assert!(shown.len() <= PREVIEW_TEXT_BYTES);
        assert!(shown.ends_with(&line));
        assert_eq!(bounded_preview_text("short"), ("short".to_owned(), false));
    }
}
