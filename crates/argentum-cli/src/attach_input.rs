// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

// Fixed-size chunking reads clearer here than the array-chunk helpers.
#![allow(clippy::chunks_exact_to_as_chunks)]

//! Everything that turns a file or a picture the owner chose into an
//! attachment: for the terminal, the desktop app, Android and `argentum run`.
//!
//! The owner names each file. It is read once, here, with a size bound that is
//! checked before the bytes are read. Pictures are checked from their bytes,
//! never their names, turned upright, shrunk to at most 2000 px on the long edge
//! and re-encoded so they fit the picture limit of every provider. The domain
//! and the runtime check the kind and every limit again; nothing here grants
//! authority.

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use argentum_domain::attachments::{
    classify, describe, is_text, size_label, AttachmentContent, AttachmentKind, FileAttachment,
    MAX_ATTACHMENTS, MAX_ATTACHMENT_BYTES,
};
use argentum_view::compose::{Loaded, Seen};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{
    DynamicImage, ExtendedColorType, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, Limits,
};

/// The longest side a picture keeps. Larger pictures are scaled down.
pub const MAX_PICTURE_EDGE: u32 = 2000;
/// The largest encoded picture. Base64 makes it a third larger, so this keeps
/// the request under 5 MiB, the limit of the strictest provider.
pub const MAX_PICTURE_BYTES: usize = 3 * 1024 * 1024 + 768 * 1024;
/// The largest picture file read from disk, before it is shrunk.
pub const MAX_PICTURE_DISK_BYTES: u64 = 40 * 1024 * 1024;
/// A picture of more pixels than this is refused without being decoded.
pub const MAX_PICTURE_PIXELS: u64 = 100_000_000;
/// Memory a decoder may use for one picture.
const MAX_DECODE_BYTES: u64 = 768 * 1024 * 1024;
/// Bytes read first to tell a picture from other files.
const SNIFF_BYTES: usize = 32;
/// A picture of at most this many pixels is kept lossless.
const SMALL_PICTURE_PIXELS: u64 = 1_000_000;
/// Pictures are never scaled below this long edge to fit the byte limit.
const MIN_FIT_EDGE: u32 = 320;

/// A picture ready to attach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The picture formats seen from the first bytes of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sniffed {
    Png,
    Jpeg,
    Gif,
    WebP,
    Bmp,
    /// A picture format Argentum does not read yet, with the reason to show.
    Unsupported(&'static str),
}

/// What kind of picture the first bytes describe, or nothing when they are not
/// a picture. The file name never decides.
pub fn sniff_picture(head: &[u8]) -> Option<Sniffed> {
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(Sniffed::Png);
    }
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Sniffed::Jpeg);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Some(Sniffed::Gif);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        return Some(Sniffed::WebP);
    }
    if head.len() >= 18
        && head.starts_with(b"BM")
        && matches!(
            u32::from_le_bytes([head[14], head[15], head[16], head[17]]),
            12 | 40 | 52 | 56 | 64 | 108 | 124
        )
    {
        return Some(Sniffed::Bmp);
    }
    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        return match &head[8..12] {
            b"heic" | b"heix" | b"hevc" | b"hevx" | b"heim" | b"heis" | b"hevm" | b"hevs"
            | b"mif1" | b"msf1" => Some(Sniffed::Unsupported(
                "HEIC pictures are not supported yet. Save it as JPEG or PNG.",
            )),
            b"avif" | b"avis" => Some(Sniffed::Unsupported(
                "AVIF pictures are not supported yet. Save it as JPEG or PNG.",
            )),
            _ => None,
        };
    }
    if head.starts_with(b"II*\0") || head.starts_with(b"MM\0*") {
        return Some(Sniffed::Unsupported(
            "TIFF pictures are not supported yet. Save it as JPEG or PNG.",
        ));
    }
    None
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(65_535);
    limits.max_image_height = Some(65_535);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    limits
}

fn extension_of(name: &str) -> Option<&str> {
    name.rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| !extension.is_empty() && extension.len() <= 5)
}

/// The name with an extension that matches the format of the bytes, so
/// `screenshot.bmp` becomes `screenshot.png`.
fn renamed(name: &str, extension: &str) -> String {
    let name = if name.trim().is_empty() {
        "image"
    } else {
        name
    };
    let accepted = |have: &str| match extension {
        "jpg" => have.eq_ignore_ascii_case("jpg") || have.eq_ignore_ascii_case("jpeg"),
        other => have.eq_ignore_ascii_case(other),
    };
    match extension_of(name) {
        Some(have) if accepted(have) => name.to_owned(),
        Some(have) => format!("{}.{extension}", &name[..name.len() - have.len() - 1]),
        None => format!("{name}.{extension}"),
    }
}

/// Checks, rights and shrinks a picture so it can be attached. See the module
/// notes. A picture that is already PNG or JPEG, upright, at most 2000 px and
/// small enough is returned untouched.
pub fn prepare_image(bytes: &[u8], name: &str) -> Result<Prepared, String> {
    let format = match sniff_picture(bytes) {
        Some(Sniffed::Png) => ImageFormat::Png,
        Some(Sniffed::Jpeg) => ImageFormat::Jpeg,
        Some(Sniffed::Gif) => ImageFormat::Gif,
        Some(Sniffed::WebP) => ImageFormat::WebP,
        Some(Sniffed::Bmp) => ImageFormat::Bmp,
        Some(Sniffed::Unsupported(reason)) => return Err(reason.to_owned()),
        None => {
            return Err(
                "This is not a picture Argentum can read. PNG, JPEG, GIF, WebP and BMP work."
                    .to_owned(),
            )
        }
    };
    let unreadable = |_| "The picture could not be read. It may be damaged.".to_owned();
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .map_err(unreadable)?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return Err("The picture is empty.".to_owned());
    }
    if u64::from(width) * u64::from(height) > MAX_PICTURE_PIXELS {
        return Err(format!(
            "The picture is {width} by {height} pixels, over the {} million pixel limit.",
            MAX_PICTURE_PIXELS / 1_000_000
        ));
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    if matches!(format, ImageFormat::Png | ImageFormat::Jpeg)
        && width.max(height) <= MAX_PICTURE_EDGE
        && orientation == Orientation::NoTransforms
        && bytes.len() <= MAX_PICTURE_BYTES
    {
        let extension = if format == ImageFormat::Png {
            "png"
        } else {
            "jpg"
        };
        return Ok(Prepared {
            name: renamed(name, extension),
            bytes: bytes.to_vec(),
        });
    }
    decoder.set_limits(limits()).map_err(|error| match error {
        image::ImageError::Limits(_) => "The picture is too large to open safely.".to_owned(),
        _ => "The picture could not be read. It may be damaged.".to_owned(),
    })?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| match error {
        image::ImageError::Limits(_) => "The picture is too large to open safely.".to_owned(),
        _ => "The picture could not be read. It may be damaged.".to_owned(),
    })?;
    picture.apply_orientation(orientation);
    fit_picture(picture, name)
}

/// Fits a decoded picture into the picture limits: scale, then encode.
pub fn prepare_decoded(picture: DynamicImage, name: &str) -> Result<Prepared, String> {
    if u64::from(picture.width()) * u64::from(picture.height()) > MAX_PICTURE_PIXELS
        || picture.width() == 0
        || picture.height() == 0
    {
        return Err("The picture is empty or too large.".to_owned());
    }
    fit_picture(picture, name)
}

/// Whether any pixel is not fully opaque.
fn has_transparency(picture: &DynamicImage) -> bool {
    picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255)
}

/// Screenshots and drawings repeat colors; photos do not. A sample of pixels
/// tells which this is, so a screenshot stays lossless when it fits.
fn looks_flat(rgb: &image::RgbImage) -> bool {
    let pixels = rgb.as_raw();
    let count = pixels.len() / 3;
    if count == 0 {
        return false;
    }
    let step = (count / 8192).max(1);
    let mut seen = std::collections::HashSet::new();
    let mut taken = 0usize;
    for index in (0..count).step_by(step) {
        let at = index * 3;
        seen.insert([pixels[at], pixels[at + 1], pixels[at + 2]]);
        taken += 1;
    }
    seen.len() * 100 < taken * 35
}

fn encode_png(
    width: u32,
    height: u32,
    raw: &[u8],
    color: ExtendedColorType,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    PngEncoder::new_with_quality(&mut out, CompressionType::Fast, PngFilter::Adaptive)
        .write_image(raw, width, height, color)
        .map_err(|_| "The picture could not be saved as PNG.".to_owned())?;
    Ok(out)
}

fn encode_jpeg(rgb: &image::RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            ExtendedColorType::Rgb8,
        )
        .map_err(|_| "The picture could not be saved as JPEG.".to_owned())?;
    Ok(out)
}

/// A transparent picture laid on white, for JPEG, which has no transparency.
fn flatten_on_white(rgba: &image::RgbaImage) -> image::RgbImage {
    let mut out = image::RgbImage::new(rgba.width(), rgba.height());
    for (source, target) in rgba.pixels().zip(out.pixels_mut()) {
        let alpha = u32::from(source.0[3]);
        for channel in 0..3 {
            let value = u32::from(source.0[channel]);
            target.0[channel] = ((value * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
        }
    }
    out
}

fn fit_picture(picture: DynamicImage, name: &str) -> Result<Prepared, String> {
    let transparent = has_transparency(&picture);
    let mut picture = if picture.width().max(picture.height()) > MAX_PICTURE_EDGE {
        picture.resize(MAX_PICTURE_EDGE, MAX_PICTURE_EDGE, FilterType::Triangle)
    } else {
        picture
    };
    let pixels = u64::from(picture.width()) * u64::from(picture.height());
    let mut rgba = transparent.then(|| picture.to_rgba8());
    let mut rgb = if transparent {
        flatten_on_white(rgba.as_ref().expect("transparent pictures have rgba"))
    } else {
        picture.to_rgb8()
    };
    let lossless_first = transparent || pixels <= SMALL_PICTURE_PIXELS || looks_flat(&rgb);
    // Each round is a smaller picture; the first round also tries lossless.
    for round in 0..7 {
        if round > 0 {
            let edge = picture.width().max(picture.height());
            let next = (edge as f32 * 0.75) as u32;
            if next < MIN_FIT_EDGE {
                break;
            }
            picture = picture.resize(next, next, FilterType::Triangle);
            rgba = transparent.then(|| picture.to_rgba8());
            rgb = if transparent {
                flatten_on_white(rgba.as_ref().expect("transparent pictures have rgba"))
            } else {
                picture.to_rgb8()
            };
        }
        if round == 0 && lossless_first {
            let png = match &rgba {
                Some(rgba) => encode_png(
                    rgba.width(),
                    rgba.height(),
                    rgba.as_raw(),
                    ExtendedColorType::Rgba8,
                )?,
                None => encode_png(
                    rgb.width(),
                    rgb.height(),
                    rgb.as_raw(),
                    ExtendedColorType::Rgb8,
                )?,
            };
            if png.len() <= MAX_PICTURE_BYTES && png.len() <= MAX_ATTACHMENT_BYTES {
                return Ok(Prepared {
                    name: renamed(name, "png"),
                    bytes: png,
                });
            }
        }
        let qualities: &[u8] = if round == 0 {
            &[85, 75, 65, 50]
        } else {
            &[75, 60]
        };
        for quality in qualities {
            let jpeg = encode_jpeg(&rgb, *quality)?;
            if jpeg.len() <= MAX_PICTURE_BYTES && jpeg.len() <= MAX_ATTACHMENT_BYTES {
                return Ok(Prepared {
                    name: renamed(name, "jpg"),
                    bytes: jpeg,
                });
            }
        }
    }
    Err(format!(
        "The picture could not be made smaller than {}.",
        size_label(MAX_PICTURE_BYTES as u64)
    ))
}

/// UTF-8 text from bytes that may be UTF-16 with a byte order mark, which
/// Windows editors write, or UTF-8 with a mark. Anything else is returned as it
/// is. The result is used only when it is text.
pub fn normalize_text(bytes: Vec<u8>) -> Vec<u8> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return rest.to_vec();
    }
    let little = bytes.starts_with(&[0xFF, 0xFE]);
    let big = bytes.starts_with(&[0xFE, 0xFF]);
    // FF FE 00 00 starts UTF-32, which is left alone.
    if !(little || big) || bytes.starts_with(&[0xFF, 0xFE, 0x00, 0x00]) {
        return bytes;
    }
    let body = &bytes[2..];
    if !body.len().is_multiple_of(2) {
        return bytes;
    }
    let units = body.chunks_exact(2).map(|pair| {
        if little {
            u16::from_le_bytes([pair[0], pair[1]])
        } else {
            u16::from_be_bytes([pair[0], pair[1]])
        }
    });
    let mut text = String::with_capacity(body.len());
    for decoded in char::decode_utf16(units) {
        match decoded {
            Ok(character) => text.push(character),
            Err(_) => return bytes,
        }
    }
    if is_text(text.as_bytes()) {
        text.into_bytes()
    } else {
        bytes
    }
}

/// What was read, and why anything was left out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileRead {
    pub files: Vec<FileAttachment>,
    /// Empty when every file was read.
    pub notice: String,
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into())
}

/// Reads the head of a file and tells whether it is a picture, so the larger
/// picture size bound applies before the rest is read.
fn read_bounded(path: &Path, name: &str) -> Result<(Vec<u8>, bool), String> {
    let unreadable = || format!("{name} could not be read.");
    let metadata = std::fs::metadata(path).map_err(|_| unreadable())?;
    if !metadata.is_file() {
        return Err(format!("{name} is a folder, not a file."));
    }
    let mut file = std::fs::File::open(path).map_err(|_| unreadable())?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(SNIFF_BYTES as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    let picture = sniff_picture(&bytes).is_some();
    let limit = if picture {
        MAX_PICTURE_DISK_BYTES
    } else {
        MAX_ATTACHMENT_BYTES as u64
    };
    if metadata.len() > limit {
        return Err(format!(
            "{name} is {}, over the {} limit for {}.",
            size_label(metadata.len()),
            size_label(limit),
            if picture { "a picture" } else { "one file" }
        ));
    }
    (&mut file)
        .take(limit + 1 - bytes.len() as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() as u64 > limit {
        return Err(format!("{name} grew while it was read."));
    }
    Ok((bytes, picture))
}

fn encode(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A picture prepared from a file, or the reason it cannot be attached.
pub fn read_picture_file(path: &Path) -> Result<Prepared, String> {
    let name = file_name(path);
    let (bytes, picture) = read_bounded(path, &name)?;
    if !picture {
        return Err(format!(
            "{name} is not a picture Argentum can read. PNG, JPEG, GIF, WebP and BMP work."
        ));
    }
    prepare_image(&bytes, &name).map_err(|reason| format!("{name}: {reason}"))
}

/// Reads one chosen file as an attachment. A picture is checked and shrunk,
/// UTF-16 text becomes UTF-8, and a PDF's text is read by the isolated PDF
/// reader where it is installed. The error says why the file was left out.
pub fn read_attachment_file(path: &Path) -> Result<FileAttachment, String> {
    let name = file_name(path);
    let (bytes, picture) = read_bounded(path, &name)?;
    if picture {
        let prepared =
            prepare_image(&bytes, &name).map_err(|reason| format!("{name}: {reason}"))?;
        return Ok(FileAttachment {
            name: prepared.name,
            data_base64: encode(&prepared.bytes),
            pdf_text: None,
            pdf_pages: None,
        });
    }
    let bytes = normalize_text(bytes);
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "{name} is {}, over the {} limit for one file.",
            size_label(bytes.len() as u64),
            size_label(MAX_ATTACHMENT_BYTES as u64)
        ));
    }
    let (pdf_text, pdf_pages) = if classify(&bytes) == AttachmentKind::Pdf {
        crate::read_pdf_text(&bytes)
    } else {
        (None, None)
    };
    Ok(FileAttachment {
        name,
        data_base64: encode(&bytes),
        pdf_text,
        pdf_pages,
    })
}

/// The longest side of the small copy of a picture that stands in a row of files.
const SMALL_EDGE: u32 = 480;

/// A small copy of a picture. The picture was checked before.
fn small_picture(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    reader.limits(limits());
    let picture = reader.decode().ok()?;
    if picture.width().max(picture.height()) <= SMALL_EDGE {
        return Some(bytes.to_vec());
    }
    let small = picture.thumbnail(SMALL_EDGE, SMALL_EDGE).to_rgba8();
    let (width, height) = small.dimensions();
    encode_png(width, height, small.as_raw(), ExtendedColorType::Rgba8).ok()
}

/// What a surface shows of a file: its picture, or what it says.
fn seen(kind: AttachmentKind, bytes: Vec<u8>, pdf_text: Option<String>) -> Seen {
    match kind {
        AttachmentKind::Image => Seen {
            small: small_picture(&bytes).map(Arc::new),
            picture: Some(Arc::new(bytes)),
            text: None,
        },
        AttachmentKind::Text => Seen {
            text: String::from_utf8(bytes).ok().map(Into::into),
            ..Seen::default()
        },
        AttachmentKind::Pdf => Seen {
            text: pdf_text.map(Into::into),
            ..Seen::default()
        },
        AttachmentKind::Other => Seen::default(),
    }
}

/// A file with everything a surface needs to show it and to send it.
fn loaded(file: FileAttachment) -> Result<Loaded, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&file.data_base64)
        .map_err(|_| format!("{} could not be read.", file.name))?;
    let meta = describe(&file.name, &bytes, file.pdf_text.as_deref(), file.pdf_pages);
    Ok(Loaded {
        seen: seen(meta.kind, bytes, file.pdf_text.clone()),
        meta,
        file,
    })
}

/// Reads one chosen file, to show it and to send it.
pub fn load_file(path: &Path) -> Result<Loaded, String> {
    loaded(read_attachment_file(path)?)
}

/// Takes a picture that was copied somewhere, to show it and to send it.
pub fn load_picture(bytes: &[u8], name: &str) -> Result<Loaded, String> {
    let picture = prepare_image(bytes, name)?;
    loaded(FileAttachment {
        name: picture.name,
        data_base64: encode(&picture.bytes),
        pdf_text: None,
        pdf_pages: None,
    })
}

/// What a surface shows of a file that is stored with a message.
pub fn stored_seen(content: AttachmentContent) -> Seen {
    seen(content.meta.kind, content.bytes, content.text)
}

/// A file that is stored with a message, to send it once more.
pub fn stored_file(content: AttachmentContent) -> FileAttachment {
    let pdf = content.meta.kind == AttachmentKind::Pdf;
    FileAttachment {
        name: content.meta.name,
        data_base64: encode(&content.bytes),
        pdf_text: content.text.filter(|_| pdf),
        pdf_pages: pdf.then_some(content.meta.pages),
    }
}

/// Reads the chosen files. A folder, a file that cannot be read, a picture that
/// cannot be used and a file over its size limit are left out, and the notice
/// says which.
pub fn read_attachments(paths: &[PathBuf]) -> FileRead {
    let mut read = FileRead::default();
    let mut notices = Vec::new();
    for path in paths {
        if read.files.len() >= MAX_ATTACHMENTS {
            notices.push(format!(
                "Attach at most {MAX_ATTACHMENTS} files to one message."
            ));
            break;
        }
        match read_attachment_file(path) {
            Ok(file) => read.files.push(file),
            Err(reason) => notices.push(reason),
        }
    }
    notices.dedup();
    read.notice = notices.join(" ");
    read
}

/// A picture from the clipboard, ready to attach.
pub fn picture_attachment(prepared: Prepared) -> FileAttachment {
    FileAttachment {
        name: prepared.name,
        data_base64: encode(&prepared.bytes),
        pdf_text: None,
        pdf_pages: None,
    }
}

const MAX_PASTED_TEXT: usize = 16 * 1024;
const MAX_PASTED_PATHS: usize = 32;
/// Characters a shell puts a backslash before when a path is dragged into a
/// terminal.
const ESCAPED: &str = " ()[]{}'\"&;!#$*?<>|~`,=\\";

/// Splits pasted text into path words. Quotes keep spaces together, as
/// Windows "Copy as path" writes them, and a backslash before a space or another
/// shell character is dropped, as macOS and Linux terminals write a dragged file.
/// Words are separated by spaces or line breaks.
pub fn split_path_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let characters: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        match quote {
            Some(open) if character == open => {
                quote = None;
            }
            Some(_) => word.push(character),
            None if character == '"' || character == '\'' => {
                quote = Some(character);
                started = true;
            }
            None if character.is_whitespace() => {
                if started || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            None if character == '\\'
                && characters
                    .get(index + 1)
                    .is_some_and(|next| ESCAPED.contains(*next))
                // A Windows path such as C:\(x) keeps its backslash.
                && !looks_like_windows_path(&word) =>
            {
                index += 1;
                word.push(characters[index]);
                started = true;
            }
            None => {
                word.push(character);
                started = true;
            }
        }
        index += 1;
    }
    if started || !word.is_empty() {
        words.push(word);
    }
    words
}

fn looks_like_windows_path(word: &str) -> bool {
    let bytes = word.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || word.starts_with("\\\\")
}

/// The path a pasted word names: a `file://` URL with percent-encoding, an
/// absolute path, or a path relative to `base`.
pub fn word_to_path(word: &str, base: &Path) -> Option<PathBuf> {
    if word.is_empty() || word.contains('\0') {
        return None;
    }
    let lower = word.get(..7).map(str::to_ascii_lowercase);
    if lower.as_deref() == Some("file://") {
        return url::Url::parse(word).ok()?.to_file_path().ok();
    }
    let path = PathBuf::from(word);
    Some(if path.is_absolute() {
        path
    } else {
        base.join(path)
    })
}

/// True when every path starts like a picture (PNG, JPEG, GIF, WebP, BMP, or a
/// format that is refused with a reason). The name never decides.
pub fn all_pictures(paths: &[PathBuf]) -> bool {
    use std::io::Read;
    !paths.is_empty()
        && paths.iter().all(|path| {
            let mut head = [0u8; 32];
            let Ok(mut file) = std::fs::File::open(path) else {
                return false;
            };
            let read = file.read(&mut head).unwrap_or(0);
            sniff_picture(&head[..read]).is_some()
        })
}

/// The paths to attach when the whole pasted text is one or more existing
/// regular files, and nothing otherwise, so ordinary text stays text. Relative
/// paths are taken from `base`.
pub fn pasted_file_paths(text: &str, base: &Path) -> Option<Vec<PathBuf>> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_PASTED_TEXT {
        return None;
    }
    let is_file = |path: &Path| std::fs::metadata(path).is_ok_and(|meta| meta.is_file());
    // One path with spaces and no quotes, as a Windows terminal pastes it.
    if !trimmed.contains('\n') {
        if let Some(path) = word_to_path(trimmed, base).filter(|path| is_file(path)) {
            return Some(vec![path]);
        }
    }
    // One path per line, spaces and all, as file managers paste them.
    if trimmed.contains('\n') {
        let lines: Vec<&str> = trimmed
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if lines.len() <= MAX_PASTED_PATHS {
            let whole: Option<Vec<PathBuf>> = lines
                .iter()
                .map(|line| {
                    let line = line
                        .strip_prefix('"')
                        .and_then(|rest| rest.strip_suffix('"'))
                        .unwrap_or(line);
                    word_to_path(line, base).filter(|path| is_file(path))
                })
                .collect();
            if whole.is_some() {
                return whole;
            }
        }
    }
    let words = split_path_words(trimmed);
    if words.is_empty() || words.len() > MAX_PASTED_PATHS {
        return None;
    }
    let mut paths = Vec::with_capacity(words.len());
    for word in &words {
        let path = word_to_path(word, base).filter(|path| is_file(path))?;
        paths.push(path);
    }
    Some(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    fn png_of(picture: &DynamicImage) -> Vec<u8> {
        let mut out = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
            .expect("png");
        out
    }

    /// A noisy picture, so it does not compress and a large one is large.
    fn noisy(width: u32, height: u32) -> RgbImage {
        let mut state = 0x2545_f491_u32;
        RgbImage::from_fn(width, height, |_, _| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            Rgb([state as u8, (state >> 8) as u8, (state >> 16) as u8])
        })
    }

    fn dimensions_of(bytes: &[u8]) -> (u32, u32) {
        let reader = ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .expect("format");
        reader.into_dimensions().expect("dimensions")
    }

    #[test]
    fn a_loaded_file_is_shown_as_it_is_sent_and_as_it_is_stored() {
        let folder = tempfile::tempdir().expect("a folder");
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).expect("a file");
            path
        };
        let decode = |file: &FileAttachment| {
            base64::engine::general_purpose::STANDARD
                .decode(&file.data_base64)
                .expect("base64")
        };

        let code = load_file(&write("main.rs", b"fn main() {}")).expect("text");
        assert_eq!(code.seen.text.as_deref(), Some("fn main() {}"));
        assert!(code.seen.picture.is_none() && code.seen.small.is_none());
        assert_eq!(code.meta.kind, AttachmentKind::Text);
        assert_eq!(decode(&code.file), b"fn main() {}");

        let large = png_of(&DynamicImage::ImageRgb8(noisy(1200, 600)));
        for picture in [
            load_file(&write("screen.png", &large)).expect("a picture file"),
            load_picture(&large, "picture.png").expect("a copied picture"),
        ] {
            let whole = picture.seen.picture.as_deref().expect("the picture");
            assert_eq!(whole, &decode(&picture.file));
            assert_eq!(dimensions_of(whole), (1200, 600));
            let small = picture.seen.small.as_deref().expect("a small copy");
            assert_eq!(dimensions_of(small), (SMALL_EDGE, SMALL_EDGE / 2));
            assert_eq!(picture.meta.kind, AttachmentKind::Image);
        }
        assert!(load_picture(b"not a picture", "picture.png").is_err());
        assert!(load_file(folder.path()).is_err(), "a folder");
        assert!(load_file(&folder.path().join("gone.txt")).is_err());

        // A stored file is sent again as it was, with what was read from a PDF.
        for (kind, text, pages) in [
            (AttachmentKind::Text, Some("fn main() {}"), 0),
            (AttachmentKind::Pdf, Some("Page one"), 1),
        ] {
            let content = AttachmentContent {
                meta: argentum_domain::attachments::AttachmentMeta {
                    kind,
                    pages,
                    ..code.meta.clone()
                },
                bytes: b"fn main() {}".to_vec(),
                text: text.map(str::to_owned),
            };
            assert_eq!(stored_seen(content.clone()).text.as_deref(), text);
            let again = stored_file(content);
            assert_eq!(decode(&again), b"fn main() {}");
            let pdf = kind == AttachmentKind::Pdf;
            assert_eq!(again.pdf_text.is_some(), pdf);
            assert_eq!(again.pdf_pages, pdf.then_some(1));
        }
    }

    #[test]
    fn a_small_png_passes_byte_identical() {
        let picture = DynamicImage::ImageRgb8(noisy(64, 48));
        let bytes = png_of(&picture);
        let prepared = prepare_image(&bytes, "small.png").expect("prepared");
        assert_eq!(prepared.bytes, bytes);
        assert_eq!(prepared.name, "small.png");
    }

    #[test]
    fn a_large_png_is_scaled_to_2000_pixels_and_fits_the_budget() {
        let picture = DynamicImage::ImageRgb8(noisy(4000, 3000));
        let bytes = png_of(&picture);
        let prepared = prepare_image(&bytes, "big.png").expect("prepared");
        let (width, height) = dimensions_of(&prepared.bytes);
        assert_eq!(width.max(height), 2000);
        assert_eq!(width * 3, height * 4, "the aspect ratio is kept");
        assert!(prepared.bytes.len() <= MAX_PICTURE_BYTES);
        assert!(prepared.bytes.len() <= MAX_ATTACHMENT_BYTES);
        assert_eq!(prepared.name, "big.jpg", "a photo becomes a JPEG");
    }

    #[test]
    fn a_flat_screenshot_stays_lossless() {
        let picture = DynamicImage::ImageRgb8(RgbImage::from_fn(3000, 1800, |x, y| {
            if (x / 40 + y / 40) % 2 == 0 {
                Rgb([250, 250, 250])
            } else {
                Rgb([30, 30, 60])
            }
        }));
        let prepared = prepare_image(&png_of(&picture), "shot.png").expect("prepared");
        assert_eq!(prepared.name, "shot.png");
        assert_eq!(dimensions_of(&prepared.bytes), (2000, 1200));
    }

    #[test]
    fn transparency_keeps_png() {
        let picture = DynamicImage::ImageRgba8(RgbaImage::from_fn(2400, 100, |x, _| {
            Rgba([200, 10, 10, if x < 1200 { 0 } else { 255 }])
        }));
        let prepared = prepare_image(&png_of(&picture), "alpha.png").expect("prepared");
        assert!(prepared.name.ends_with(".png"));
        let decoded = image::load_from_memory(&prepared.bytes).expect("decode");
        assert!(decoded.color().has_alpha());
    }

    #[test]
    fn gif_webp_and_bmp_become_png_or_jpeg() {
        let picture = DynamicImage::ImageRgb8(noisy(40, 30));
        for (format, name) in [
            (ImageFormat::Gif, "a.gif"),
            (ImageFormat::WebP, "a.webp"),
            (ImageFormat::Bmp, "a.bmp"),
        ] {
            let mut bytes = Vec::new();
            let source = if format == ImageFormat::Gif {
                DynamicImage::ImageRgba8(picture.to_rgba8())
            } else {
                picture.clone()
            };
            source
                .write_to(&mut Cursor::new(&mut bytes), format)
                .unwrap_or_else(|error| panic!("{format:?}: {error}"));
            let prepared = prepare_image(&bytes, name).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                prepared.name.ends_with(".png"),
                "{name} became {}",
                prepared.name
            );
            assert!(matches!(
                sniff_picture(&prepared.bytes),
                Some(Sniffed::Png | Sniffed::Jpeg)
            ));
            assert_eq!(dimensions_of(&prepared.bytes), (40, 30));
        }
    }

    #[test]
    fn the_name_follows_the_format() {
        assert_eq!(renamed("screenshot.bmp", "png"), "screenshot.png");
        assert_eq!(renamed("photo.jpeg", "jpg"), "photo.jpeg");
        assert_eq!(renamed("photo", "jpg"), "photo.jpg");
        assert_eq!(renamed("a.tar.gz", "png"), "a.tar.png");
    }

    /// A JPEG with an EXIF orientation of 6: rotate 90 degrees to be upright.
    fn jpeg_with_orientation(width: u32, height: u32, orientation: u16) -> Vec<u8> {
        let mut plain = Vec::new();
        JpegEncoder::new_with_quality(&mut plain, 90)
            .write_image(
                RgbImage::from_pixel(width, height, Rgb([10, 120, 200])).as_raw(),
                width,
                height,
                ExtendedColorType::Rgb8,
            )
            .expect("jpeg");
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        exif.extend_from_slice(&orientation.to_le_bytes());
        exif.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut segment = vec![0xFF, 0xE1];
        segment.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        segment.extend_from_slice(&exif);
        let mut out = plain[..2].to_vec();
        out.extend_from_slice(&segment);
        out.extend_from_slice(&plain[2..]);
        out
    }

    #[test]
    fn an_exif_rotated_jpeg_comes_out_upright() {
        // Stored as 80 wide and 40 high, with orientation 6: shown 40 by 80.
        let bytes = jpeg_with_orientation(80, 40, 6);
        let prepared = prepare_image(&bytes, "phone.jpg").expect("prepared");
        assert_eq!(dimensions_of(&prepared.bytes), (40, 80));
        let upright = jpeg_with_orientation(80, 40, 1);
        let kept = prepare_image(&upright, "phone.jpg").expect("prepared");
        assert_eq!(kept.bytes, upright, "an upright JPEG is not touched");
    }

    #[test]
    fn a_header_over_the_pixel_limit_is_refused_without_decoding() {
        // A valid PNG header that claims 20000 by 20000 pixels and has no data.
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&20_000_u32.to_be_bytes());
        bytes.extend_from_slice(&20_000_u32.to_be_bytes());
        bytes.extend_from_slice(&[8, 2, 0, 0, 0]);
        let mut chunk = b"IHDR".to_vec();
        chunk.extend_from_slice(&20_000_u32.to_be_bytes());
        chunk.extend_from_slice(&20_000_u32.to_be_bytes());
        chunk.extend_from_slice(&[8, 2, 0, 0, 0]);
        let crc = !crc32_update(0xFFFF_FFFF, &chunk);
        bytes.extend_from_slice(&crc.to_be_bytes());
        // An empty first data chunk, so the header is read as a real picture.
        bytes.extend_from_slice(&0_u32.to_be_bytes());
        bytes.extend_from_slice(b"IDAT");
        bytes.extend_from_slice(&(!crc32_update(0xFFFF_FFFF, b"IDAT")).to_be_bytes());
        let reason = prepare_image(&bytes, "bomb.png").expect_err("refused");
        assert!(reason.contains("million pixel limit"), "{reason}");
    }

    fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        crc
    }

    #[test]
    fn heic_and_avif_are_refused_with_a_reason() {
        let mut heic = vec![0, 0, 0, 24];
        heic.extend_from_slice(b"ftypheic");
        heic.extend_from_slice(&[0; 20]);
        assert_eq!(
            prepare_image(&heic, "IMG_1.HEIC").expect_err("refused"),
            "HEIC pictures are not supported yet. Save it as JPEG or PNG."
        );
        let mut avif = vec![0, 0, 0, 24];
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(&[0; 20]);
        assert!(prepare_image(&avif, "a.avif")
            .expect_err("refused")
            .starts_with("AVIF"));
    }

    #[test]
    fn a_damaged_or_foreign_file_is_refused() {
        assert!(prepare_image(b"just text", "a.txt").is_err());
        let mut broken = png_of(&DynamicImage::ImageRgb8(noisy(4000, 10)));
        broken.truncate(60);
        assert!(prepare_image(&broken, "broken.png").is_err());
    }

    #[test]
    fn a_text_file_starting_with_bm_is_not_a_picture() {
        assert_eq!(sniff_picture(b"BMW and other makes of cars"), None);
    }

    #[test]
    fn utf16_with_a_byte_order_mark_becomes_utf8() {
        let text = "fn main() { /* é界 */ }\r\n";
        let mut little = vec![0xFF, 0xFE];
        let mut big = vec![0xFE, 0xFF];
        for unit in text.encode_utf16() {
            little.extend_from_slice(&unit.to_le_bytes());
            big.extend_from_slice(&unit.to_be_bytes());
        }
        assert_eq!(normalize_text(little), text.as_bytes());
        assert_eq!(normalize_text(big), text.as_bytes());
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(b"hello");
        assert_eq!(normalize_text(bom), b"hello");
        assert_eq!(normalize_text(b"plain".to_vec()), b"plain");
        // An odd length or a lone surrogate is not UTF-16 text: left alone.
        let odd = vec![0xFF, 0xFE, 0x41];
        assert_eq!(normalize_text(odd.clone()), odd);
        let lone = vec![0xFF, 0xFE, 0x00, 0xD8];
        assert_eq!(normalize_text(lone.clone()), lone);
    }

    #[test]
    fn a_utf16_file_attaches_as_text() {
        let directory = tempfile::tempdir().expect("dir");
        let path = directory.path().join("notes.txt");
        let mut bytes = vec![0xFF, 0xFE];
        for unit in "hello\n".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        std::fs::write(&path, bytes).expect("write");
        let file = read_attachment_file(&path).expect("file");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(file.data_base64)
            .expect("base64");
        assert_eq!(decoded, b"hello\n");
        assert_eq!(classify(&decoded), AttachmentKind::Text);
    }

    #[test]
    fn a_picture_may_be_larger_on_disk_than_other_files() {
        let directory = tempfile::tempdir().expect("dir");
        // Noise at 6 MiB of PNG: over the file limit, under the picture limit.
        let picture = DynamicImage::ImageRgb8(noisy(1200, 1700));
        let bytes = png_of(&picture);
        assert!(bytes.len() > MAX_ATTACHMENT_BYTES, "{}", bytes.len());
        let path = directory.path().join("big.png");
        std::fs::write(&path, &bytes).expect("write");
        let file = read_attachment_file(&path).expect("file");
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(file.data_base64)
            .expect("base64");
        assert!(decoded.len() <= MAX_PICTURE_BYTES);
        assert_eq!(file.name, "big.jpg");
        // A file that is not a picture keeps the 5 MiB limit.
        let other = directory.path().join("blob.bin");
        std::fs::write(&other, vec![7_u8; MAX_ATTACHMENT_BYTES + 1]).expect("write");
        assert!(read_attachment_file(&other)
            .expect_err("refused")
            .contains("limit for one file"));
    }

    #[test]
    fn pasted_paths_in_every_shape_become_files() {
        let directory = tempfile::tempdir().expect("dir");
        let base = directory.path();
        let plain = base.join("a.txt");
        let spaced = base.join("my notes.txt");
        let odd = base.join("it's (1).txt");
        for path in [&plain, &spaced, &odd] {
            std::fs::write(path, "x").expect("write");
        }
        let text = |path: &Path| path.display().to_string();
        // A bare path, and a relative one.
        assert_eq!(
            pasted_file_paths(&text(&plain), base),
            Some(vec![plain.clone()])
        );
        assert_eq!(pasted_file_paths("a.txt", base), Some(vec![plain.clone()]));
        // Double and single quotes, as "Copy as path" and shells write them.
        assert_eq!(
            pasted_file_paths(&format!("\"{}\"", text(&spaced)), base),
            Some(vec![spaced.clone()])
        );
        assert_eq!(
            pasted_file_paths(&format!("'{}'", text(&spaced)), base),
            Some(vec![spaced.clone()])
        );
        // Backslash-escaped spaces, as a macOS drag writes them.
        assert_eq!(
            pasted_file_paths("my\\ notes.txt", base),
            Some(vec![spaced.clone()])
        );
        assert_eq!(
            pasted_file_paths("it\\'s\\ \\(1\\).txt", base),
            Some(vec![odd.clone()])
        );
        // Several paths, separated by a space or a line break.
        assert_eq!(
            pasted_file_paths(&format!("{} \"{}\"", text(&plain), text(&spaced)), base),
            Some(vec![plain.clone(), spaced.clone()])
        );
        assert_eq!(
            pasted_file_paths(&format!("{}\r\n{}\n", text(&plain), text(&spaced)), base),
            Some(vec![plain.clone(), spaced.clone()])
        );
        // An unquoted path with spaces, as one line.
        assert_eq!(
            pasted_file_paths(&text(&spaced), base),
            Some(vec![spaced.clone()])
        );
    }

    #[test]
    fn a_file_url_with_percent_encoding_is_a_path() {
        let directory = tempfile::tempdir().expect("dir");
        let spaced = directory.path().join("my notes.txt");
        std::fs::write(&spaced, "x").expect("write");
        let url = url::Url::from_file_path(&spaced).expect("url");
        assert!(url.as_str().contains("%20"));
        assert_eq!(
            pasted_file_paths(url.as_str(), directory.path()),
            Some(vec![spaced.clone()])
        );
        assert_eq!(
            pasted_file_paths(&format!("{url}\n{url}"), directory.path()),
            Some(vec![spaced.clone(), spaced])
        );
    }

    #[test]
    fn text_mixed_with_paths_stays_text() {
        let directory = tempfile::tempdir().expect("dir");
        let base = directory.path();
        let plain = base.join("a.txt");
        std::fs::write(&plain, "x").expect("write");
        let text = plain.display().to_string();
        assert_eq!(pasted_file_paths(&format!("look at {text}"), base), None);
        assert_eq!(
            pasted_file_paths(&format!("{text} missing.txt"), base),
            None
        );
        assert_eq!(pasted_file_paths("hello world", base), None);
        assert_eq!(pasted_file_paths("", base), None);
        // A folder is not a file.
        assert_eq!(pasted_file_paths(&base.display().to_string(), base), None);
        assert_eq!(pasted_file_paths("file://", base), None);
    }

    #[test]
    fn path_words_keep_windows_backslashes() {
        assert_eq!(
            split_path_words("C:\\Users\\me\\(x)\\a.txt"),
            vec!["C:\\Users\\me\\(x)\\a.txt"]
        );
        assert_eq!(
            split_path_words("\"a b\" 'c d' e\\ f"),
            vec!["a b", "c d", "e f"]
        );
        assert_eq!(split_path_words("\"\""), vec![""]);
    }

    /// Timings in release mode: `cargo test --release -p argentum-cli
    /// attach_input::tests::picture_timings -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing run for release builds"]
    fn picture_timings() {
        fn timed(label: &str, bytes: &[u8]) {
            let started = std::time::Instant::now();
            let prepared = prepare_image(bytes, "test").expect("prepared");
            println!(
                "{label}: {} KB in, {} KB out ({}) in {} ms",
                bytes.len() / 1024,
                prepared.bytes.len() / 1024,
                prepared.name,
                started.elapsed().as_millis()
            );
        }
        // A screenshot-like picture: flat panels, text-like stripes, a gradient.
        let screenshot = DynamicImage::ImageRgb8(RgbImage::from_fn(3840, 2160, |x, y| {
            if y < 80 {
                Rgb([32, 33, 36])
            } else if x < 480 {
                Rgb([241, 243, 244])
            } else if (x / 3 + y / 7) % 11 == 0 {
                Rgb([60, 64, 67])
            } else {
                Rgb([255, 255, 255 - (y / 20) as u8])
            }
        }));
        timed("3840x2160 screenshot png", &png_of(&screenshot));
        // A photo-like picture: smooth gradients with mild noise.
        let mut state = 7_u32;
        let photo = RgbImage::from_fn(4032, 3024, |x, y| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let grain = (state >> 29) as u8;
            Rgb([
                ((x / 16) as u8).wrapping_add(grain),
                ((y / 12) as u8).wrapping_add(grain),
                (((x + y) / 24) as u8).wrapping_add(grain),
            ])
        });
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 90)
            .write_image(photo.as_raw(), 4032, 3024, ExtendedColorType::Rgb8)
            .expect("jpeg");
        timed("4032x3024 photo jpeg", &jpeg);
    }
}
