// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

// Fixed-size chunking reads clearer here than the array-chunk helpers.
#![allow(clippy::chunks_exact_to_as_chunks)]

//! Files and pictures on the system clipboard, for pasting into a message.
//! The clipboard is read only when the owner presses a paste key, and nothing
//! is ever written to it.
//!
//! * Windows: the file list, then the registered "PNG" format (browsers and
//!   the Snipping Tool, which keeps transparency), then a bitmap.
//! * macOS and Linux: the file list, then a picture, through `arboard`. With no
//!   display this finds nothing.
//! * WSL, when `arboard` finds nothing: Windows PowerShell writes the clipboard
//!   picture as base64 PNG. The command is fixed text, never built from input.

use std::path::PathBuf;

use crate::attach_input::{prepare_decoded, prepare_image, Prepared};

/// A picture as it came from the clipboard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picture {
    /// A file format such as PNG, as the clipboard held it.
    Encoded(Vec<u8>),
    /// Raw 8-bit RGBA pixels, row by row.
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    },
}

impl Picture {
    /// Checks and shrinks the picture so it can be attached. This can take a
    /// moment for a large picture: call it off the interface thread.
    pub fn prepare(self, name: &str) -> Result<Prepared, String> {
        match self {
            Self::Encoded(bytes) => prepare_image(&bytes, name),
            Self::Rgba {
                width,
                height,
                pixels,
            } => {
                let picture = image::RgbaImage::from_raw(width, height, pixels)
                    .ok_or_else(|| "The clipboard picture is damaged.".to_owned())?;
                prepare_decoded(image::DynamicImage::ImageRgba8(picture), name)
            }
        }
    }
}

/// What the clipboard holds that can be attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clipboard {
    Nothing,
    /// Files copied in a file manager.
    Files(Vec<PathBuf>),
    /// A copied picture.
    Picture(Picture),
}

/// Where a paste reads from. The system clipboard is the only real source;
/// tests give their own so they never touch it.
pub trait ClipboardSource: Send + Sync {
    /// Files, then a picture. Nothing when the clipboard holds neither.
    fn read(&self) -> Clipboard;
    /// The clipboard's text, for a paste that found no file or picture.
    fn read_text(&self) -> Result<String, String> {
        Err("Clipboard text is unavailable.".to_owned())
    }
}

/// The system clipboard, including the WSL fallback that starts PowerShell.
pub struct SystemClipboard;

impl ClipboardSource for SystemClipboard {
    fn read(&self) -> Clipboard {
        read_system()
    }
}

/// Reads the system clipboard. On WSL this can start PowerShell and take a
/// moment: call it off the interface thread.
pub fn read_system() -> Clipboard {
    match read_quick() {
        Clipboard::Nothing => read_wsl(),
        found => found,
    }
}

/// Reads the system clipboard without starting another program. Safe to call
/// on an interface thread.
pub fn read_quick() -> Clipboard {
    #[cfg(windows)]
    {
        windows_clipboard::read()
    }
    #[cfg(any(target_os = "macos", all(unix, not(target_os = "android"))))]
    {
        read_arboard()
    }
    #[cfg(not(any(windows, target_os = "macos", all(unix, not(target_os = "android")))))]
    {
        Clipboard::Nothing
    }
}

#[cfg(any(target_os = "macos", all(unix, not(target_os = "android"))))]
fn read_arboard() -> Clipboard {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return Clipboard::Nothing;
    };
    if let Ok(files) = clipboard.get().file_list() {
        let files: Vec<PathBuf> = files.into_iter().take(16).collect();
        if !files.is_empty() {
            return Clipboard::Files(files);
        }
    }
    match clipboard.get_image() {
        Ok(image) if image.width > 0 && image.height > 0 => Clipboard::Picture(Picture::Rgba {
            width: image.width as u32,
            height: image.height as u32,
            pixels: image.bytes.into_owned(),
        }),
        _ => Clipboard::Nothing,
    }
}

#[cfg(target_os = "linux")]
fn read_wsl() -> Clipboard {
    if !wsl::is_wsl() {
        return Clipboard::Nothing;
    }
    match wsl::read_image() {
        Some(png) => Clipboard::Picture(Picture::Encoded(png)),
        None => Clipboard::Nothing,
    }
}

#[cfg(not(target_os = "linux"))]
fn read_wsl() -> Clipboard {
    Clipboard::Nothing
}

/// Windows PowerShell from inside WSL. Compiled everywhere so its parts are
/// tested everywhere; only Linux calls it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod wsl {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// Fixed text. Nothing from the owner or the clipboard is put into it.
    const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms; \
Add-Type -AssemblyName System.Drawing; \
$image = [System.Windows.Forms.Clipboard]::GetImage(); \
if ($image -ne $null) { \
$stream = New-Object System.IO.MemoryStream; \
$image.Save($stream, [System.Drawing.Imaging.ImageFormat]::Png); \
[Console]::Out.Write([Convert]::ToBase64String($stream.ToArray())) }";
    const TIMEOUT: Duration = Duration::from_secs(6);
    /// Most output read: a large screenshot as base64.
    const MAX_OUTPUT: usize = 48 * 1024 * 1024;

    pub fn is_wsl() -> bool {
        std::fs::read_to_string("/proc/version")
            .is_ok_and(|version| version.to_ascii_lowercase().contains("microsoft"))
    }

    pub fn read_image() -> Option<Vec<u8>> {
        let mut command = Command::new("powershell.exe");
        command.args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT]);
        decode(&run_bounded(command, TIMEOUT, MAX_OUTPUT)?)
    }

    /// The program's output, or nothing when it fails, runs past `timeout` or
    /// writes more than `cap` bytes. The program is stopped in the last two cases.
    pub fn run_bounded(mut command: Command, timeout: Duration, cap: usize) -> Option<Vec<u8>> {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdout = child.stdout.take()?;
        let reader = std::thread::spawn(move || {
            let mut output = Vec::new();
            let mut chunk = [0_u8; 64 * 1024];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) | Err(_) => return Some(output),
                    Ok(count) => {
                        output.extend_from_slice(&chunk[..count]);
                        if output.len() > cap {
                            return None;
                        }
                    }
                }
            }
        });
        let started = Instant::now();
        let finished = loop {
            if reader.is_finished() {
                break true;
            }
            if started.elapsed() > timeout {
                break false;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if !finished {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            return None;
        }
        let output = reader.join().ok()?;
        if output.is_none() {
            let _ = child.kill();
        }
        let status = child.wait().ok()?;
        status.success().then_some(output).flatten()
    }

    /// The PNG that the script wrote as base64, or nothing when it wrote none.
    pub fn decode(output: &[u8]) -> Option<Vec<u8>> {
        use base64::Engine;
        let text = std::str::from_utf8(output).ok()?.trim();
        if text.is_empty() {
            return None;
        }
        let png = base64::engine::general_purpose::STANDARD
            .decode(text)
            .ok()?;
        png.starts_with(&[0x89, b'P', b'N', b'G']).then_some(png)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use base64::Engine;

        #[test]
        fn only_base64_png_output_is_a_picture() {
            let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
            let text = base64::engine::general_purpose::STANDARD.encode(png);
            assert_eq!(decode(text.as_bytes()), Some(png.to_vec()));
            assert_eq!(decode(b""), None);
            assert_eq!(decode(b"  \r\n"), None);
            assert_eq!(decode(b"not base64 !!"), None);
            let other = base64::engine::general_purpose::STANDARD.encode(b"plain text");
            assert_eq!(decode(other.as_bytes()), None);
        }

        #[test]
        fn the_script_is_fixed_text() {
            assert!(SCRIPT.contains("GetImage"));
            assert!(!SCRIPT.contains("{0}") && !SCRIPT.contains("%s"));
        }
    }
}

#[cfg(windows)]
mod windows_clipboard {
    use std::path::PathBuf;

    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    use super::{Clipboard, Picture};

    // Standard clipboard formats from WinUser.h.
    const CF_DIB: u32 = 8;
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
    /// Most bytes copied out of the clipboard for one picture.
    const MAX_BYTES: usize = 256 * 1024 * 1024;

    struct Open;

    impl Open {
        fn new() -> Option<Self> {
            // The clipboard may be held by another program for a moment.
            for attempt in 0..5 {
                // SAFETY: opens the clipboard for this thread, closed in Drop.
                if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                    return Some(Self);
                }
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
            None
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: balances the successful OpenClipboard in new.
            unsafe { CloseClipboard() };
        }
    }

    /// A copy of the clipboard's bytes for `format`, while the clipboard is
    /// open. The clipboard owns the original: it is only read.
    fn bytes_of(format: u32) -> Option<Vec<u8>> {
        // SAFETY: the clipboard is open (the caller holds `Open`).
        if unsafe { IsClipboardFormatAvailable(format) } == 0 {
            return None;
        }
        // SAFETY: as above. The handle belongs to the clipboard.
        let handle = unsafe { GetClipboardData(format) };
        if handle.is_null() {
            return None;
        }
        // SAFETY: `handle` is a global memory handle from the clipboard.
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > MAX_BYTES {
            return None;
        }
        // SAFETY: as above; locked until GlobalUnlock below.
        let pointer = unsafe { GlobalLock(handle) }.cast::<u8>();
        if pointer.is_null() {
            return None;
        }
        // SAFETY: GlobalLock gave `size` readable bytes until GlobalUnlock.
        let bytes = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
        // SAFETY: balances the GlobalLock above.
        unsafe { GlobalUnlock(handle) };
        Some(bytes)
    }

    fn registered_png_format() -> u32 {
        let name: Vec<u16> = "PNG\0".encode_utf16().collect();
        // SAFETY: `name` is a NUL-terminated UTF-16 string.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    pub fn read() -> Clipboard {
        let Some(_open) = Open::new() else {
            return Clipboard::Nothing;
        };
        if let Some(files) = bytes_of(CF_HDROP).map(|bytes| drop_paths(&bytes)) {
            if !files.is_empty() {
                return Clipboard::Files(files);
            }
        }
        let png = registered_png_format();
        if png != 0 {
            if let Some(bytes) = bytes_of(png).and_then(|bytes| trim_png(&bytes)) {
                return Clipboard::Picture(Picture::Encoded(bytes));
            }
        }
        for format in [CF_DIBV5, CF_DIB] {
            if let Some(picture) = bytes_of(format).and_then(|bytes| decode_dib(&bytes)) {
                return Clipboard::Picture(picture);
            }
        }
        Clipboard::Nothing
    }

    /// The paths of a CF_HDROP block: a DROPFILES header, then a list of
    /// NUL-terminated names that ends with an empty name.
    pub(super) fn drop_paths(block: &[u8]) -> Vec<PathBuf> {
        let Some(offset) = block
            .get(..4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        else {
            return Vec::new();
        };
        let wide = block
            .get(16..20)
            .is_some_and(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) != 0);
        let Some(list) = block.get(offset..).filter(|_| offset >= 20) else {
            return Vec::new();
        };
        let mut paths = Vec::new();
        if wide {
            let units: Vec<u16> = list
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            for name in units.split(|unit| *unit == 0) {
                if name.is_empty() || paths.len() >= 16 {
                    break;
                }
                #[cfg(windows)]
                paths.push(PathBuf::from(
                    <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(name),
                ));
                #[cfg(not(windows))]
                paths.push(PathBuf::from(String::from_utf16_lossy(name)));
            }
        } else {
            for name in list.split(|byte| *byte == 0) {
                if name.is_empty() || paths.len() >= 16 {
                    break;
                }
                paths.push(PathBuf::from(String::from_utf8_lossy(name).into_owned()));
            }
        }
        paths
    }

    /// A PNG without the padding global memory adds after its last chunk.
    pub(super) fn trim_png(bytes: &[u8]) -> Option<Vec<u8>> {
        if !bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
            return None;
        }
        let mut at = 8usize;
        while let Some(header) = bytes.get(at..at + 8) {
            let length = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
            at = at.checked_add(12)?.checked_add(length)?;
            if &header[4..8] == b"IEND" {
                return bytes.get(..at).map(<[u8]>::to_vec);
            }
        }
        // No end chunk: keep it as it is, the decoder will say if it is cut.
        Some(bytes.to_vec())
    }

    /// An uncompressed 24 or 32 bit bitmap (a BITMAPINFOHEADER, V4 or V5
    /// header and the pixels) as RGBA. Transparency is used only when a V4 or
    /// V5 header says the fourth byte is alpha and some pixel has any.
    /// Anything else is left unread.
    pub(super) fn decode_dib(dib: &[u8]) -> Option<Picture> {
        let word = |at: usize| {
            dib.get(at..at + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let header = word(0)? as usize;
        let width = i32::from_le_bytes(dib.get(4..8)?.try_into().ok()?);
        let height = i32::from_le_bytes(dib.get(8..12)?.try_into().ok()?);
        let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?) as usize;
        let compression = word(16)?;
        let used = word(32).unwrap_or(0) as usize;
        if header < 40 || width <= 0 || height == 0 || !matches!(bits, 24 | 32) {
            return None;
        }
        if !matches!(compression, 0 | 3) || width > 16_384 || height.unsigned_abs() > 16_384 {
            return None;
        }
        let (columns, rows) = (width as usize, height.unsigned_abs() as usize);
        if columns * rows > 100_000_000 {
            return None;
        }
        let mut alpha_mask = 0;
        if compression == 3 {
            // Only the usual BGR layout is read.
            let (red, green, blue) = if header >= 56 {
                (word(40)?, word(44)?, word(48)?)
            } else {
                (word(header)?, word(header + 4)?, word(header + 8)?)
            };
            if (red, green, blue) != (0x00FF_0000, 0x0000_FF00, 0x0000_00FF) {
                return None;
            }
            if header >= 56 {
                alpha_mask = word(52)?;
            }
        }
        let masks = if compression == 3 && header == 40 {
            12
        } else {
            0
        };
        let start = header + masks + used * 4;
        let stride = (columns * bits).div_ceil(32) * 4;
        let data = dib.get(start..start.checked_add(stride.checked_mul(rows)?)?)?;
        let step = bits / 8;
        let mut pixels = vec![255_u8; columns * rows * 4];
        let mut any_alpha = false;
        for row in 0..rows {
            let source = if height > 0 { rows - 1 - row } else { row };
            let line = &data[source * stride..source * stride + columns * step];
            let target = &mut pixels[row * columns * 4..(row + 1) * columns * 4];
            for (pixel, out) in line.chunks_exact(step).zip(target.chunks_exact_mut(4)) {
                out[0] = pixel[2];
                out[1] = pixel[1];
                out[2] = pixel[0];
                if step == 4 && alpha_mask == 0xFF00_0000 {
                    out[3] = pixel[3];
                    any_alpha |= pixel[3] != 0;
                }
            }
        }
        if !any_alpha {
            for pixel in pixels.chunks_exact_mut(4) {
                pixel[3] = 255;
            }
        }
        Some(Picture::Rgba {
            width: columns as u32,
            height: rows as u32,
            pixels,
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn dib(width: i32, height: i32, bits: u16, pixels: &[u8]) -> Vec<u8> {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(&40_u32.to_le_bytes());
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(&1_u16.to_le_bytes());
            bytes.extend_from_slice(&bits.to_le_bytes());
            bytes.extend_from_slice(&[0; 24]);
            bytes.extend_from_slice(pixels);
            bytes
        }

        #[test]
        fn a_bottom_up_dib_is_flipped_into_rgba() {
            // Two rows of one pixel: the bottom row (blue) comes first in the DIB.
            let Some(Picture::Rgba { pixels, .. }) =
                decode_dib(&dib(1, 2, 32, &[255, 0, 0, 0, 0, 0, 255, 0]))
            else {
                panic!("a picture");
            };
            assert_eq!(pixels, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        }

        #[test]
        fn a_top_down_24_bit_dib_keeps_its_rows() {
            let Some(Picture::Rgba { pixels, .. }) =
                decode_dib(&dib(1, -2, 24, &[0, 0, 255, 0, 255, 0, 0, 0]))
            else {
                panic!("a picture");
            };
            assert_eq!(pixels, vec![255, 0, 0, 255, 0, 0, 255, 255]);
        }

        #[test]
        fn a_v5_dib_with_an_alpha_mask_keeps_transparency() {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(&124_u32.to_le_bytes());
            bytes.extend_from_slice(&1_i32.to_le_bytes());
            bytes.extend_from_slice(&1_i32.to_le_bytes());
            bytes.extend_from_slice(&1_u16.to_le_bytes());
            bytes.extend_from_slice(&32_u16.to_le_bytes());
            bytes.extend_from_slice(&3_u32.to_le_bytes());
            bytes.extend_from_slice(&[0; 20]);
            for mask in [0x00FF_0000_u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
                bytes.extend_from_slice(&mask.to_le_bytes());
            }
            bytes.resize(124, 0);
            bytes.extend_from_slice(&[10, 20, 30, 128]);
            let Some(Picture::Rgba { pixels, .. }) = decode_dib(&bytes) else {
                panic!("a picture");
            };
            assert_eq!(pixels, vec![30, 20, 10, 128]);
        }

        #[test]
        fn unsupported_or_cut_pictures_are_left_unread() {
            assert!(decode_dib(&dib(1, 1, 16, &[0, 0])).is_none());
            assert!(decode_dib(&dib(2, 2, 32, &[0; 4])).is_none());
            assert!(decode_dib(&dib(100_000, 1, 32, &[0; 4])).is_none());
            assert!(decode_dib(&[1, 2, 3]).is_none());
        }

        #[test]
        fn a_drop_list_gives_its_paths() {
            let mut block = Vec::new();
            block.extend_from_slice(&20_u32.to_le_bytes());
            block.extend_from_slice(&[0; 12]);
            block.extend_from_slice(&1_u32.to_le_bytes());
            for name in ["C:\\a b\\one.txt", "C:\\two.png"] {
                for unit in name.encode_utf16().chain([0]) {
                    block.extend_from_slice(&unit.to_le_bytes());
                }
            }
            block.extend_from_slice(&[0, 0]);
            assert_eq!(
                drop_paths(&block),
                vec![
                    PathBuf::from("C:\\a b\\one.txt"),
                    PathBuf::from("C:\\two.png")
                ]
            );
            assert!(drop_paths(&[1, 2]).is_empty());
        }

        #[test]
        fn padding_after_a_png_is_trimmed() {
            let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
            png.extend_from_slice(&0_u32.to_be_bytes());
            png.extend_from_slice(b"IEND");
            png.extend_from_slice(&[0xAE, 0x42, 0x60, 0x82]);
            let mut padded = png.clone();
            padded.extend_from_slice(&[0; 9]);
            assert_eq!(trim_png(&padded), Some(png));
            assert_eq!(trim_png(b"nope"), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raw_clipboard_picture_is_prepared_as_png() {
        let picture = Picture::Rgba {
            width: 3,
            height: 2,
            pixels: vec![200; 3 * 2 * 4],
        };
        let prepared = picture.prepare("pasted-image.png").expect("prepared");
        assert_eq!(prepared.name, "pasted-image.png");
        assert!(prepared.bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn a_damaged_raw_picture_is_refused() {
        let picture = Picture::Rgba {
            width: 10,
            height: 10,
            pixels: vec![0; 7],
        };
        assert!(picture.prepare("x.png").is_err());
    }
}
