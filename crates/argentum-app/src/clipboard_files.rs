// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Files and pictures on the Windows clipboard, for pasting into the composer.
//! Only what the owner copied is read, and only when they paste.

use std::path::PathBuf;

use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_HDROP};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};

/// What the clipboard holds that can be attached.
pub enum Clipboard {
    Nothing,
    /// Files copied in a file manager.
    Files(Vec<PathBuf>),
    /// A copied picture, encoded as PNG.
    Picture(Vec<u8>),
}

struct Open;

impl Open {
    fn new() -> Option<Self> {
        // SAFETY: opens the clipboard for this thread; closed in Drop.
        unsafe { OpenClipboard(None) }.ok().map(|()| Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: balances the successful OpenClipboard in new.
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn read() -> Clipboard {
    let Some(_open) = Open::new() else {
        return Clipboard::Nothing;
    };
    // SAFETY: the clipboard is open. The handle belongs to the clipboard and is
    // only read here.
    unsafe {
        if let Ok(handle) = GetClipboardData(u32::from(CF_HDROP.0)) {
            let paths = drop_paths(HDROP(handle.0));
            if !paths.is_empty() {
                return Clipboard::Files(paths);
            }
        }
        if let Ok(handle) = GetClipboardData(u32::from(CF_DIB.0)) {
            if let Some(png) = dib_to_png(handle) {
                return Clipboard::Picture(png);
            }
        }
    }
    Clipboard::Nothing
}

/// # Safety
/// `drop` must be a valid HDROP held by the open clipboard.
unsafe fn drop_paths(drop: HDROP) -> Vec<PathBuf> {
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    (0..count.min(16))
        .filter_map(|index| {
            let length = unsafe { DragQueryFileW(drop, index, None) } as usize;
            let mut buffer = vec![0_u16; length + 1];
            let written = unsafe { DragQueryFileW(drop, index, Some(&mut buffer)) } as usize;
            (written > 0).then(|| {
                PathBuf::from(std::ffi::OsString::from(String::from_utf16_lossy(
                    &buffer[..written],
                )))
            })
        })
        .collect()
}

/// # Safety
/// `handle` must be the clipboard's CF_DIB data.
unsafe fn dib_to_png(handle: HANDLE) -> Option<Vec<u8>> {
    let global = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(global) };
    let pointer = unsafe { GlobalLock(global) }.cast::<u8>();
    if pointer.is_null() {
        return None;
    }
    // SAFETY: GlobalLock gave `size` readable bytes until GlobalUnlock.
    let bytes = unsafe { std::slice::from_raw_parts(pointer, size) }.to_vec();
    let _ = unsafe { GlobalUnlock(global) };
    encode_dib(&bytes)
}

/// A bottom-up 24 or 32 bit uncompressed DIB as an opaque PNG. Anything else
/// is left unread.
pub fn encode_dib(dib: &[u8]) -> Option<Vec<u8>> {
    let word = |at: usize| {
        dib.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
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
    if !matches!(compression, 0 | 3) || width > 8192 || height.unsigned_abs() > 8192 {
        return None;
    }
    let (width, rows) = (width as usize, height.unsigned_abs() as usize);
    let masks = if compression == 3 && header == 40 {
        12
    } else {
        0
    };
    let start = header + masks + used * 4;
    let stride = (width * bits).div_ceil(32) * 4;
    let data = dib.get(start..start.checked_add(stride.checked_mul(rows)?)?)?;
    let bottom_up = height > 0;
    let step = bits / 8;
    let mut rgb = Vec::with_capacity(width * rows * 3);
    for row in 0..rows {
        let source = if bottom_up { rows - 1 - row } else { row };
        let line = &data[source * stride..source * stride + width * step];
        for pixel in line.chunks_exact(step) {
            rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width as u32, rows as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().ok()?.write_image_data(&rgb).ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::encode_dib;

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
    fn a_bottom_up_dib_becomes_a_png_with_its_rows_flipped() {
        // Two rows of one pixel: the bottom row (blue) comes first in the DIB.
        let png = encode_dib(&dib(1, 2, 32, &[255, 0, 0, 0, 0, 0, 255, 0])).expect("png");
        let mut reader = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .expect("info");
        let mut pixels = vec![0; reader.output_buffer_size().expect("size")];
        reader.next_frame(&mut pixels).expect("frame");
        assert_eq!(&pixels[..6], &[255, 0, 0, 0, 0, 255]);
    }

    #[test]
    fn unsupported_or_cut_pictures_are_left_unread() {
        assert!(encode_dib(&dib(1, 1, 16, &[0, 0])).is_none());
        assert!(encode_dib(&dib(2, 2, 32, &[0; 4])).is_none());
        assert!(encode_dib(&dib(100_000, 1, 32, &[0; 4])).is_none());
        assert!(encode_dib(&[1, 2, 3]).is_none());
    }
}
