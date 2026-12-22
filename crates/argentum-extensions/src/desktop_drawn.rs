// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Applications that draw their own contents and tell Windows about no controls:
//! games, canvases, some older and some custom toolkits.
//!
//! Their text is read from a picture of the window with the recognizer that is
//! part of Windows, so a model that cannot see pictures can use them too. The
//! picture stays on this computer and is dropped once it is read. The window may
//! be behind others.
//!
//! A click is sent to the window as messages and leaves the pointer alone. Only
//! when the window is already in front is it a real click, because some programs
//! take nothing else. The pointer then goes back to where it was.

use std::time::Duration;

use windows::core::BOOL;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::HiDpi::{
    GetWindowDpiAwarenessContext, PhysicalToLogicalPointForPerMonitorDPI,
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ChildWindowFromPointEx, GetAncestor, GetCursorPos, GetWindowRect, PostMessageW, SetCursorPos,
    WindowFromPoint, CWP_SKIPDISABLED, CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT, GA_ROOT,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

use argentum_domain::desktop::MAX_DESKTOP_CAPTURE_PIXELS;

use crate::desktop::{is_foreground, print_window, send_events, DesktopError};

/// Most pieces of text taken from one picture.
const MAX_TEXTS: usize = 300;
/// Smaller pictures are enlarged first. Small text is read much better so.
const ENLARGE_BELOW: u32 = 1_500_000;
const MK_LBUTTON: usize = 1;

/// A piece of text and the middle of it, counted from the window's corner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Drawn {
    pub text: String,
    pub at: (i32, i32),
}

pub(crate) struct Reader(OcrEngine);

impl Reader {
    /// `None` when Windows has no recognizer for the owner's languages.
    pub(crate) fn new() -> Option<Self> {
        OcrEngine::TryCreateFromUserProfileLanguages()
            .ok()
            .map(Self)
    }

    pub(crate) fn read(&self, hwnd: HWND) -> Result<Vec<Drawn>, DesktopError> {
        let on_screen = size(hwnd)?.0;
        // Windows gives the picture in the window's own units, not enlarged.
        let _units = Units::of(hwnd);
        let (width, height) = size(hwnd)?;
        if u64::from(width) * u64::from(height) > MAX_DESKTOP_CAPTURE_PIXELS {
            return Err(DesktopError::CaptureTooLarge);
        }
        let (rgba, width, height) = print_window(hwnd, width, height)?;
        let gray = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                ((u32::from(p[0]) * 77 + u32::from(p[1]) * 150 + u32::from(p[2]) * 29) >> 8) as u8
            })
            .collect::<Vec<_>>();
        drop(rgba);
        let enlarged = f64::from(on_screen) / f64::from(width);
        let longest = width.max(height);
        let limit = OcrEngine::MaxImageDimension().unwrap_or(2_600);
        let scale = if longest > limit {
            f64::from(limit) / f64::from(longest)
        } else if width * height < ENLARGE_BELOW && longest * 2 <= limit {
            2.0
        } else {
            1.0
        };
        let (gray, wide, high) = resize(gray, width, height, scale);
        self.recognize(&gray, wide, high, scale / enlarged)
            .map_err(|_| DesktopError::CaptureFailed)
    }

    fn recognize(
        &self,
        gray: &[u8],
        width: u32,
        height: u32,
        scale: f64,
    ) -> windows::core::Result<Vec<Drawn>> {
        let writer = DataWriter::new()?;
        writer.WriteBytes(gray)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Gray8,
            width as i32,
            height as i32,
        )?;
        let result = self.0.RecognizeAsync(&bitmap)?.join()?;
        let mut texts = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                words.push(Word {
                    text: word.Text()?.to_string_lossy(),
                    left: r.X,
                    top: r.Y,
                    right: r.X + r.Width,
                    bottom: r.Y + r.Height,
                });
            }
            texts.extend(pieces(&words, scale));
            if texts.len() >= MAX_TEXTS {
                break;
            }
        }
        texts.truncate(MAX_TEXTS);
        Ok(texts)
    }
}

struct Word {
    text: String,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

/// The recognizer joins everything at one height into a line. A wide gap means
/// two things, such as two buttons beside each other.
fn pieces(words: &[Word], scale: f64) -> Vec<Drawn> {
    let mut pieces: Vec<Vec<&Word>> = Vec::new();
    for word in words {
        let joins = pieces
            .last()
            .and_then(|piece| piece.last())
            .is_some_and(|last| {
                word.left - last.right < (word.bottom - word.top).max(last.bottom - last.top) * 1.2
            });
        match pieces.last_mut() {
            Some(piece) if joins => piece.push(word),
            _ => pieces.push(vec![word]),
        }
    }
    pieces
        .into_iter()
        .map(|piece| {
            let edge = |pick: fn(&Word) -> f32, best: fn(f32, f32) -> f32| {
                piece
                    .iter()
                    .map(|word| pick(word))
                    .reduce(best)
                    .unwrap_or(0.0)
            };
            let middle = |low: f32, high: f32| (f64::from(low + high) / 2.0 / scale) as i32;
            Drawn {
                text: piece
                    .iter()
                    .map(|word| word.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
                at: (
                    middle(edge(|w| w.left, f32::min), edge(|w| w.right, f32::max)),
                    middle(edge(|w| w.top, f32::min), edge(|w| w.bottom, f32::max)),
                ),
            }
        })
        .collect()
}

fn resize(gray: Vec<u8>, width: u32, height: u32, scale: f64) -> (Vec<u8>, u32, u32) {
    if scale == 1.0 {
        return (gray, width, height);
    }
    let wide = ((f64::from(width) * scale) as u32).max(1);
    let high = ((f64::from(height) * scale) as u32).max(1);
    let place = |index: u32, count: u32| {
        let at = ((f64::from(index) + 0.5) / scale - 0.5).clamp(0.0, f64::from(count - 1));
        let low = at as usize;
        (
            low,
            (low + 1).min(count as usize - 1),
            ((at - low as f64) * 256.0) as u32,
        )
    };
    let columns = (0..wide).map(|x| place(x, width)).collect::<Vec<_>>();
    let mut out = Vec::with_capacity(wide as usize * high as usize);
    for y in 0..high {
        let (top, bottom, down) = place(y, height);
        let (top, bottom) = (top * width as usize, bottom * width as usize);
        for &(left, right, across) in &columns {
            let mix = |row: usize| {
                u32::from(gray[row + left]) * (256 - across) + u32::from(gray[row + right]) * across
            };
            out.push(((mix(top) * (256 - down) + mix(bottom) * down) >> 16) as u8);
        }
    }
    (out, wide, high)
}

/// Counts places as a window does, until dropped. A window that ignores display
/// scaling counts in other units than the screen.
struct Units(DPI_AWARENESS_CONTEXT);

impl Units {
    fn of(hwnd: HWND) -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd)) })
    }
}

impl Drop for Units {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

fn rect(hwnd: HWND) -> Result<RECT, DesktopError> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) }.map_err(|_| DesktopError::TargetUnavailable)?;
    Ok(rect)
}

fn size(hwnd: HWND) -> Result<(u32, u32), DesktopError> {
    let rect = rect(hwnd)?;
    let side = |low: i32, high: i32| u32::try_from(high - low).ok().filter(|side| *side > 0);
    side(rect.left, rect.right)
        .zip(side(rect.top, rect.bottom))
        .ok_or(DesktopError::CaptureFailed)
}

/// Clicks a point counted from the corner of `top`. `allowed` is asked about the
/// window that would take the click, which another process may own.
pub(crate) fn click(
    top: HWND,
    at: (i32, i32),
    allowed: impl Fn(HWND) -> bool,
) -> Result<(), DesktopError> {
    let frame = rect(top)?;
    let point = POINT {
        x: frame.left.saturating_add(at.0),
        y: frame.top.saturating_add(at.1),
    };
    if at.0 < 0 || at.1 < 0 || point.x >= frame.right || point.y >= frame.bottom {
        return Err(DesktopError::InvalidInput(
            "the point is outside the window",
        ));
    }
    if is_foreground(top) {
        let under = unsafe { WindowFromPoint(point) };
        if unsafe { GetAncestor(under, GA_ROOT) } == top {
            if !allowed(under) {
                return Err(DesktopError::ProgramRefused);
            }
            return real_click(top, under, point);
        }
        // Something lies on top of this spot. Only the window itself may get it.
    }
    let taker = window_at(top, point);
    if !allowed(taker) {
        return Err(DesktopError::ProgramRefused);
    }
    let place = client_place(taker, point)?;
    // Windows converts the place again when the sender counts in other units.
    let _units = Units::of(taker);
    let lparam = LPARAM(((place.y as u16 as isize) << 16) | place.x as u16 as isize);
    for (message, keys) in [
        (WM_MOUSEMOVE, 0),
        (WM_LBUTTONDOWN, MK_LBUTTON),
        (WM_LBUTTONUP, 0),
    ] {
        unsafe { PostMessageW(Some(taker), message, WPARAM(keys), lparam) }
            .map_err(|_| DesktopError::InputRejected)?;
    }
    Ok(())
}

/// The innermost window at a point, looking only inside `top`.
fn window_at(top: HWND, point: POINT) -> HWND {
    let mut current = top;
    for _ in 0..32 {
        let mut place = point;
        if !unsafe { ScreenToClient(current, &mut place) }.as_bool() {
            break;
        }
        let child = unsafe {
            ChildWindowFromPointEx(
                current,
                place,
                CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
            )
        };
        if child.is_invalid() || child == current {
            break;
        }
        current = child;
    }
    current
}

/// A place on the screen as the window itself counts it.
fn client_place(hwnd: HWND, point: POINT) -> Result<POINT, DesktopError> {
    let mut place = point;
    let done: BOOL = unsafe {
        let _ = PhysicalToLogicalPointForPerMonitorDPI(Some(hwnd), &mut place);
        let _units = Units::of(hwnd);
        ScreenToClient(hwnd, &mut place)
    };
    if done.as_bool() {
        Ok(place)
    } else {
        Err(DesktopError::TargetUnavailable)
    }
}

fn real_click(top: HWND, under: HWND, point: POINT) -> Result<(), DesktopError> {
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let mut before = POINT::default();
    let known = unsafe { GetCursorPos(&mut before) }.is_ok();
    unsafe { SetCursorPos(point.x, point.y) }.map_err(|_| DesktopError::InputRejected)?;
    // A window can open over the spot after it was checked.
    let result = if is_foreground(top) && unsafe { WindowFromPoint(point) } == under {
        send_events(&[button(MOUSEEVENTF_LEFTDOWN), button(MOUSEEVENTF_LEFTUP)]).map(|_| ())
    } else {
        Err(DesktopError::TargetNotForeground)
    };
    if known {
        // Some programs ask where the pointer is only when they get the click.
        std::thread::sleep(Duration::from_millis(30));
        let mut now = POINT::default();
        // A hand on the mouse wins.
        if unsafe { GetCursorPos(&mut now) }.is_ok() && now == point {
            let _ = unsafe { SetCursorPos(before.x, before.y) };
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, left: f32, right: f32) -> Word {
        Word {
            text: text.into(),
            left,
            top: 10.0,
            right,
            bottom: 30.0,
        }
    }

    #[test]
    fn a_wide_gap_separates_two_buttons() {
        let line = [
            word("New", 0.0, 40.0),
            word("game", 50.0, 100.0),
            word("Quit", 300.0, 340.0),
        ];
        assert_eq!(
            pieces(&line, 2.0),
            [
                Drawn {
                    text: "New game".into(),
                    at: (25, 10)
                },
                Drawn {
                    text: "Quit".into(),
                    at: (160, 10)
                }
            ]
        );
    }

    #[test]
    fn a_resized_picture_keeps_its_shades() {
        let (out, wide, high) = resize(vec![0, 200, 0, 200], 2, 2, 2.0);
        assert_eq!((wide, high, out.len()), (4, 4, 16));
        assert_eq!((out[0], out[3]), (0, 200));
        assert_eq!(resize(vec![7; 100], 10, 10, 0.5).0, vec![7; 25]);
    }
}
