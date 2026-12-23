// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The sign on the screen while the agent uses a window: an outline around the
//! window, a label beside it, and a ring around the control in use.
//!
//! It never gets in the way. Clicks and the wheel pass through it, it cannot
//! take the focus, and it lies directly above its window, so windows in front of
//! that window cover the sign too. The outline and the label stay outside the
//! window. Only a window that fills the screen has the outline on its own edge,
//! and then no label.
//!
//! The sign lives on a thread of its own, so no run ever waits for it.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUNDSMALL, DWM_WINDOW_CORNER_PREFERENCE,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW, GdiFlush,
    GetMonitorInfoW, MonitorFromRect, SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA,
    AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_SINGLELINE,
    DT_VCENTER, HBITMAP, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS,
    TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindow, GetWindowLongW,
    IsIconic, IsWindow, IsWindowVisible, IsZoomed, PeekMessageW, RegisterClassW, SetWindowPos,
    ShowWindow, UpdateLayeredWindow, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOP, HWND_TOPMOST, MSG,
    PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use crate::desktop::window_is_cloaked;

/// The class of every window of the sign.
pub const CLASS: PCWSTR = w!("ArgentumComputerUseSign");
const LABEL: &str = "Argentum is using this window";
/// How long the sign outlasts the last call when nobody says that it is over.
/// Longer than a model usually thinks between two calls.
const LINGER: Duration = Duration::from_secs(30);
/// How long a ring stays on a control, so an eye can catch it.
const RING: Duration = Duration::from_millis(900);
/// How often the sign follows its window.
const FOLLOW: Duration = Duration::from_millis(33);
/// A ring as large as an 8K screen.
const MAX_RING_PIXELS: i64 = 7_680 * 4_320;
/// The Argentum red, as red, green and blue.
const RED: (u32, u32, u32) = (0xD2, 0x20, 0x2E);

/// Sizes at 100 percent scale.
const LINE: f32 = 3.0;
const GLOW: f32 = 9.0;
const LABEL_HEIGHT: f32 = 24.0;
const LABEL_GAP: f32 = 6.0;

/// One window in use.
struct Use {
    viewer: String,
    until: Instant,
    /// The window a control is in, where the control is, and until when to show it.
    control: Option<(isize, [i32; 4], Instant)>,
}

static USED: Mutex<Option<HashMap<isize, Use>>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

/// `viewer` uses this window now.
pub(crate) fn using(viewer: &str, window: HWND) {
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    if used.is_none() {
        let started = std::thread::Builder::new()
            .name("desktop-sign".into())
            .spawn(follow);
        if started.is_err() {
            return;
        }
    }
    let entry = used
        .get_or_insert_default()
        .entry(window.0 as isize)
        .or_insert_with(|| Use {
            viewer: String::new(),
            until: Instant::now(),
            control: None,
        });
    viewer.clone_into(&mut entry.viewer);
    entry.until = Instant::now() + LINGER;
    CHANGED.notify_one();
}

/// A control of `window` is about to be used. `top` is the window it is in,
/// which can be a dialog.
pub(crate) fn touching(window: HWND, top: HWND, place: RECT) {
    if place.right <= place.left || place.bottom <= place.top {
        return;
    }
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = used
        .as_mut()
        .and_then(|used| used.get_mut(&(window.0 as isize)))
    {
        entry.control = Some((
            top.0 as isize,
            [place.left, place.top, place.right, place.bottom],
            Instant::now() + RING,
        ));
        CHANGED.notify_one();
    }
}

/// `viewer` is done, so its signs go at once.
pub fn finished(viewer: &str) {
    if let Some(used) = USED.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        used.retain(|_, entry| entry.viewer != viewer);
        CHANGED.notify_one();
    }
}

/// Keeps every sign on its window until nothing is in use.
fn follow() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(plain),
            lpszClassName: CLASS,
            ..Default::default()
        });
    }
    let mut outlines: HashMap<isize, Layer> = HashMap::new();
    let mut rings: HashMap<isize, Layer> = HashMap::new();
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let now = Instant::now();
        let mut shown = Vec::new();
        if let Some(used) = used.as_mut() {
            used.retain(|window, entry| {
                entry.until > now
                    && unsafe { IsWindow(Some(HWND(*window as *mut c_void))) }.as_bool()
            });
            for (window, entry) in used.iter_mut() {
                entry.control = entry.control.filter(|control| control.2 > now);
                shown.push((*window, entry.control));
            }
        }
        // Whoever uses a window never waits for the drawing.
        drop(used);
        outlines.retain(|window, _| shown.iter().any(|(used, _)| used == window));
        rings.retain(|window, _| {
            shown
                .iter()
                .any(|(used, control)| used == window && control.is_some())
        });
        for (window, control) in &shown {
            let target = HWND(*window as *mut c_void);
            if let Some(layer) = layer(&mut outlines, *window) {
                layer.show(target, outline(target));
            }
            if let Some((top, place, _)) = control {
                if let Some(layer) = layer(&mut rings, *window) {
                    let top = HWND(*top as *mut c_void);
                    layer.show(top, ring(top, *place));
                }
            }
        }
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&message) };
        }
        used = USED.lock().unwrap_or_else(PoisonError::into_inner);
        used = if shown.is_empty() {
            CHANGED
                .wait_while(used, |used| used.as_ref().is_none_or(HashMap::is_empty))
                .unwrap_or_else(PoisonError::into_inner)
        } else {
            CHANGED
                .wait_timeout(used, FOLLOW)
                .unwrap_or_else(PoisonError::into_inner)
                .0
        };
    }
}

unsafe extern "system" fn plain(
    window: HWND,
    message: u32,
    w: windows::Win32::Foundation::WPARAM,
    l: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn layer(layers: &mut HashMap<isize, Layer>, window: isize) -> Option<&mut Layer> {
    if let std::collections::hash_map::Entry::Vacant(empty) = layers.entry(window) {
        empty.insert(Layer::new()?);
    }
    layers.get_mut(&window)
}

/// What to draw and where. Two equal shapes at two places need one drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    width: i32,
    height: i32,
    /// The rounded rectangle the line runs along, inside the drawing.
    edge: [i32; 4],
    radius: f32,
    line: f32,
    /// How far the glow reaches. None when the line is on the window itself.
    glow: f32,
    /// Whether the line lies inside the edge.
    inside: bool,
    label: Option<[i32; 4]>,
    scale: f32,
}

type Placed = (POINT, Shape);

pub(crate) fn scale_of(window: HWND) -> f32 {
    match unsafe { GetDpiForWindow(window) } {
        0 => 1.0,
        dpi => dpi as f32 / 96.0,
    }
}

/// The window as it looks, without the invisible border Windows gives it.
pub(crate) fn frame(window: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()?;
    (frame.right > frame.left && frame.bottom > frame.top).then_some(frame)
}

/// Windows 11 rounds the corners of windows. Older ones do not know the question.
fn corner(window: HWND) -> f32 {
    let mut corner = DWM_WINDOW_CORNER_PREFERENCE::default();
    let known = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw mut corner).cast(),
            size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        )
    };
    match corner {
        _ if known.is_err() => 0.0,
        DWMWCP_DONOTROUND => 0.0,
        DWMWCP_ROUNDSMALL => 4.0,
        _ => 8.0,
    }
}

fn outline(window: HWND) -> Option<Placed> {
    if !unsafe { IsWindowVisible(window) }.as_bool()
        || unsafe { IsIconic(window) }.as_bool()
        || window_is_cloaked(window)
    {
        return None;
    }
    let frame = frame(window)?;
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe {
        GetMonitorInfoW(
            MonitorFromRect(&frame, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    };
    let full = unsafe { IsZoomed(window) }.as_bool();
    let scale = scale_of(window);
    let width = (label_width(scale) as f32 + 24.0 * scale) as i32;
    Some(place_outline(
        frame,
        monitor.rcWork,
        full,
        corner(window),
        scale,
        width,
    ))
}

/// Where the outline and its label go for a window at `frame`.
fn place_outline(
    frame: RECT,
    work: RECT,
    full: bool,
    corner: f32,
    scale: f32,
    label_width: i32,
) -> Placed {
    let (wide, high) = (frame.right - frame.left, frame.bottom - frame.top);
    let fills = full
        || (frame.left <= work.left
            && frame.top <= work.top
            && frame.right >= work.right
            && frame.bottom >= work.bottom);
    if fills {
        return (
            POINT {
                x: frame.left,
                y: frame.top,
            },
            Shape {
                width: wide,
                height: high,
                edge: [0, 0, wide, high],
                radius: 0.0,
                line: LINE * scale,
                glow: 0.0,
                inside: true,
                label: None,
                scale,
            },
        );
    }
    let margin = ((LINE + GLOW) * scale).ceil() as i32;
    let label = (LABEL_HEIGHT * scale).round() as i32;
    let gap = ((LINE + LABEL_GAP) * scale).round() as i32;
    let needed = label + gap;
    // Outside the window, so nothing of it is covered.
    let fits = label_width <= wide;
    let above = fits && frame.top - needed >= work.top;
    let below = fits && !above && frame.bottom + needed <= work.bottom;
    let top = if above { needed.max(margin) } else { margin };
    let bottom = if below { needed.max(margin) } else { margin };
    let left = margin + (wide - label_width) / 2;
    (
        POINT {
            x: frame.left - margin,
            y: frame.top - top,
        },
        Shape {
            width: wide + 2 * margin,
            height: high + top + bottom,
            edge: [margin, top, margin + wide, top + high],
            radius: corner * scale,
            line: LINE * scale,
            glow: GLOW * scale,
            inside: false,
            label: if above {
                Some([left, top - needed, left + label_width, top - gap])
            } else {
                below.then(|| {
                    let start = top + high + gap;
                    [left, start, left + label_width, start + label]
                })
            },
            scale,
        },
    )
}

/// A thin ring just outside a control.
fn ring(window: HWND, place: [i32; 4]) -> Option<Placed> {
    let scale = scale_of(window);
    let gap = (2.0 * scale).round() as i32;
    let margin = (4.0 * scale).ceil() as i32 + gap;
    let (wide, high) = (place[2] - place[0], place[3] - place[1]);
    // The application says how large its control is, so it cannot ask for any size.
    if wide > 20_000 || high > 20_000 || i64::from(wide) * i64::from(high) > MAX_RING_PIXELS {
        return None;
    }
    Some((
        POINT {
            x: place[0] - margin,
            y: place[1] - margin,
        },
        Shape {
            width: wide + 2 * margin,
            height: high + 2 * margin,
            edge: [
                margin - gap,
                margin - gap,
                margin + wide + gap,
                margin + high + gap,
            ],
            radius: 5.0 * scale,
            line: 2.0 * scale,
            glow: 0.0,
            inside: false,
            label: None,
            scale,
        },
    ))
}

/// How far a point is outside a rounded rectangle. Negative inside it.
pub(crate) fn distance(x: f32, y: f32, edge: [i32; 4], radius: f32) -> f32 {
    let [left, top, right, bottom] = edge.map(|value| value as f32);
    let across = (left - x).max(x - right) + radius;
    let down = (top - y).max(y - bottom) + radius;
    across.max(0.0).hypot(down.max(0.0)) + across.max(down).min(0.0) - radius
}

/// How much of a pixel the outline covers, from 0 to 1.
fn coverage(shape: &Shape, x: i32, y: i32) -> f32 {
    let from_edge = distance(x as f32 + 0.5, y as f32 + 0.5, shape.edge, shape.radius);
    let out = if shape.inside { -from_edge } else { from_edge };
    // Half a pixel on each side makes smooth curves.
    let line = (out + 0.5).clamp(0.0, 1.0) * (shape.line - out + 0.5).clamp(0.0, 1.0);
    let glow = if shape.glow > 0.0 && out > shape.line - 0.5 {
        let left = 1.0 - (out - shape.line) / shape.glow;
        0.4 * left.clamp(0.0, 1.0).powi(2)
    } else {
        0.0
    };
    line.max(glow)
}

/// One pixel of a color the way Windows wants it for blending.
fn blend((r, g, b): (u32, u32, u32), alpha: f32) -> u32 {
    let part = |value: u32| (value as f32 * alpha + 0.5) as u32;
    part(255) << 24 | part(r) << 16 | part(g) << 8 | part(b)
}

/// Draws the outline. The inside of the window is skipped, so even a large
/// window takes a moment only.
fn draw(shape: &Shape, pixels: &mut [u32]) {
    let reach = (shape
        .radius
        .max(if shape.inside { shape.line } else { 0.0 }))
    .ceil() as i32
        + 1;
    let [left, top, right, bottom] = shape.edge;
    for y in 0..shape.height {
        let row = &mut pixels[(y * shape.width) as usize..][..shape.width as usize];
        let middle = y >= top + reach && y < bottom - reach;
        let mut x = 0;
        while x < shape.width {
            if middle && x == left + reach && right - reach > x {
                x = right - reach;
            }
            row[x as usize] = blend(RED, coverage(shape, x, y));
            x += 1;
        }
    }
}

/// A drawing Windows can put on the screen.
pub(crate) struct Picture {
    pub(crate) dc: HDC,
    bitmap: HBITMAP,
    pixels: *mut u32,
    length: usize,
}

impl Picture {
    pub(crate) fn new(width: i32, height: i32) -> Option<Self> {
        let length = usize::try_from(width).ok()? * usize::try_from(height).ok()?;
        if length == 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // Negative: the first row is the top one.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let Ok(bitmap) = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            else {
                let _ = DeleteDC(dc);
                return None;
            };
            SelectObject(dc, bitmap.into());
            Some(Self {
                dc,
                bitmap,
                pixels: bits.cast(),
                length,
            })
        }
    }

    pub(crate) fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: Windows made the section with this many 32-bit pixels, and it
        // lives as long as `self`.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.pixels, self.length)
        }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

pub(crate) fn font(scale: f32, size: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -((size as f32 * scale).round() as i32),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        )
    }
}

fn label_width(scale: f32) -> i32 {
    let Some(picture) = Picture::new(1, 1) else {
        return i32::MAX / 4;
    };
    let mut place = RECT::default();
    unsafe {
        let font = font(scale, 12, 600);
        SelectObject(picture.dc, font.into());
        DrawTextW(
            picture.dc,
            &mut LABEL.encode_utf16().collect::<Vec<_>>(),
            &mut place,
            DT_CALCRECT | DT_SINGLELINE,
        );
        drop(picture);
        let _ = DeleteObject(font.into());
    }
    place.right - place.left
}

/// White words on the red of the outline.
fn draw_label(label: [i32; 4], shape: &Shape, pixels: &mut [u32]) {
    let (wide, high) = (label[2] - label[0], label[3] - label[1]);
    let Some(mut words) = Picture::new(wide, high) else {
        return;
    };
    words.pixels().fill(0);
    unsafe {
        let font = font(shape.scale, 12, 600);
        let before = SelectObject(words.dc, font.into());
        SetBkMode(words.dc, TRANSPARENT);
        SetTextColor(words.dc, COLORREF(0x00FF_FFFF));
        let mut place = RECT {
            left: 0,
            top: 0,
            right: wide,
            bottom: high,
        };
        DrawTextW(
            words.dc,
            &mut LABEL.encode_utf16().collect::<Vec<_>>(),
            &mut place,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(words.dc, before);
        let _ = DeleteObject(font.into());
    }
    let words = words.pixels();
    for y in 0..high {
        for x in 0..wide {
            let out = distance(
                x as f32 + 0.5,
                y as f32 + 0.5,
                [0, 0, wide, high],
                high as f32 / 2.0,
            );
            let alpha = (0.5 - out).clamp(0.0, 1.0);
            if alpha > 0.0 {
                let white = words[(y * wide + x) as usize] & 0xFF;
                let mix = |red: u32| red + (255 - red) * white / 255;
                pixels[((label[1] + y) * shape.width + label[0] + x) as usize] =
                    blend((mix(RED.0), mix(RED.1), mix(RED.2)), alpha);
            }
        }
    }
}

/// One window of the sign.
struct Layer {
    window: HWND,
    shown: Option<Placed>,
}

impl Layer {
    fn new() -> Option<Self> {
        let window = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLASS,
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        Some(Self {
            window,
            shown: None,
        })
    }

    /// Puts the sign at its place, directly above `target`.
    fn show(&mut self, target: HWND, placed: Option<Placed>) {
        let Some((at, shape)) = placed else {
            if self.shown.take().is_some() {
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            return;
        };
        if self.shown != placed {
            let same = self.shown.is_some_and(|(_, shown)| shown == shape);
            let done = if same {
                self.put(at)
            } else {
                self.draw(at, &shape)
            };
            if !done {
                return;
            }
        }
        let new = self.shown.is_none();
        self.shown = placed;
        let above = unsafe { GetWindow(target, GW_HWNDPREV) }.unwrap_or_default();
        if new || above != self.window {
            let topmost = |window: HWND| {
                let style = unsafe { GetWindowLongW(window, GWL_EXSTYLE) };
                style as u32 & WS_EX_TOPMOST.0 != 0
            };
            // A window placed after one that is always on top would be on top too.
            let after = match (above.is_invalid(), topmost(target)) {
                (true, true) => HWND_TOPMOST,
                (true, false) => HWND_TOP,
                (false, false) if topmost(above) => HWND_TOP,
                _ => above,
            };
            let _ = unsafe {
                SetWindowPos(
                    self.window,
                    Some(after),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE
                        | SWP_NOMOVE
                        | SWP_NOSIZE
                        | SWP_NOOWNERZORDER
                        | SWP_NOSENDCHANGING
                        | SWP_SHOWWINDOW,
                )
            };
        }
    }

    fn put(&self, at: POINT) -> bool {
        unsafe {
            SetWindowPos(
                self.window,
                None,
                at.x,
                at.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
            )
        }
        .is_ok()
    }

    fn draw(&self, at: POINT, shape: &Shape) -> bool {
        let Some(mut picture) = Picture::new(shape.width, shape.height) else {
            return false;
        };
        let pixels = picture.pixels();
        draw(shape, pixels);
        if let Some(label) = shape.label {
            draw_label(label, shape, pixels);
        }
        let size = SIZE {
            cx: shape.width,
            cy: shape.height,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                self.window,
                None,
                Some(&at),
                Some(&size),
                Some(picture.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
        }
        .is_ok()
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: RECT = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };

    fn at(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn drawing(shape: &Shape) -> Vec<u32> {
        let mut pixels = vec![0; (shape.width * shape.height) as usize];
        draw(shape, &mut pixels);
        if let Some(label) = shape.label {
            draw_label(label, shape, &mut pixels);
        }
        pixels
    }

    #[test]
    fn the_sign_covers_nothing_of_a_window_with_room_around_it() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for (frame, label) in [
                (at(300, 200, 1100, 800), true),
                (at(300, 4, 1100, 800), true),
                (at(300, 4, 1100, 1036), false),
                (at(300, 200, 420, 800), false),
            ] {
                let (_, shape) = place_outline(frame, WORK, false, 8.0, scale, 220);
                assert_eq!(shape.label.is_some(), label, "{frame:?} {scale}");
                let pixels = drawing(&shape);
                let mut seen = 0;
                for y in 0..shape.height {
                    for x in 0..shape.width {
                        let covered = pixels[(y * shape.width + x) as usize] >> 24;
                        let [left, top, right, bottom] = shape.edge;
                        let corner = (8.0 * scale) as i32;
                        let inside = (x >= left + corner && x < right - corner
                            || y >= top + corner && y < bottom - corner)
                            && x >= left
                            && x < right
                            && y >= top
                            && y < bottom;
                        assert!(!inside || covered == 0, "{x},{y} in {shape:?}");
                        seen += u32::from(covered == 255);
                    }
                }
                assert!(seen > 1_000);
            }
        }
    }

    #[test]
    fn a_window_that_fills_the_screen_gets_only_a_line_on_its_edge() {
        for (frame, full) in [(WORK, false), (at(-8, -8, 1928, 1048), true)] {
            let (place, shape) = place_outline(frame, WORK, full, 8.0, 1.0, 220);
            assert_eq!((place.x, place.y), (frame.left, frame.top));
            assert!(shape.label.is_none());
            let pixels = drawing(&shape);
            let covered = pixels.iter().filter(|pixel| **pixel != 0).count() as i32;
            assert_eq!(covered, 2 * 3 * (shape.width + shape.height) - 4 * 9);
        }
    }

    #[test]
    fn skipping_the_inside_changes_no_pixel() {
        for inside in [false, true] {
            let shape = Shape {
                width: 90,
                height: 70,
                edge: [12, 14, 78, 56],
                radius: 8.0,
                line: 3.0,
                glow: if inside { 0.0 } else { 9.0 },
                inside,
                label: None,
                scale: 1.0,
            };
            let quick = drawing(&shape);
            for y in 0..shape.height {
                for x in 0..shape.width {
                    assert_eq!(
                        quick[(y * shape.width + x) as usize],
                        blend(RED, coverage(&shape, x, y)),
                        "{x},{y}"
                    );
                }
            }
        }
    }
}
