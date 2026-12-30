// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The sign on the screen while the agent uses a window: an outline around the
//! window, a label beside it, a ring around the control in use, and a cursor of its
//! own that goes from control to control and says what the agent does. The mouse
//! of the person never moves for it.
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
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_NOPREFIX,
    DT_SINGLELINE, DT_VCENTER, HBITMAP, HDC, HFONT, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindow, GetWindowLongW,
    GetWindowRect, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PeekMessageW, RegisterClassW,
    SetWindowPos, ShowWindow, UpdateLayeredWindow, GWL_EXSTYLE, GW_HWNDPREV, HWND_TOP,
    HWND_TOPMOST, MSG, PM_REMOVE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER,
    SWP_NOSENDCHANGING, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, ULW_ALPHA, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

use argentum_domain::UiColor;

use crate::desktop::{window_class, window_is_cloaked};
use crate::sign::{say, Colors, Text};

/// The class of every window of the sign.
pub const CLASS: PCWSTR = w!("ArgentumComputerUseSign");
/// How long the cursor takes to the next control. No step waits for it.
const GLIDE: Duration = Duration::from_millis(110);
const GLIDE_FRAME: Duration = Duration::from_millis(8);
/// How long the sign outlasts the last call when nobody says that it is over.
/// Longer than a model usually thinks between two calls.
const LINGER: Duration = Duration::from_secs(30);
/// How long a ring stays on a control, so an eye can catch it.
const RING: Duration = Duration::from_millis(900);
/// How often the sign follows its window.
const FOLLOW: Duration = Duration::from_millis(33);
/// A ring as large as an 8K screen.
const MAX_RING_PIXELS: i64 = 7_680 * 4_320;

/// Sizes at 100 percent scale.
const LINE: f32 = 3.0;
const RIM: f32 = 1.0;
const GLOW: f32 = 9.0;
const LABEL_HEIGHT: f32 = 24.0;
const LABEL_GAP: f32 = 6.0;
/// A control taller than this is pointed at near its edge, so that the words fit
/// beside it and not on it.
const TALL: f32 = 120.0;

/// One window in use.
struct Use {
    viewer: String,
    until: Instant,
    /// The window a control is in, where the control is, and until when to show it.
    control: Option<(isize, [i32; 4], Instant)>,
    cursor: Cursor,
}

/// Where the cursor of the agent is, and what it says.
#[derive(Debug, Clone)]
struct Cursor {
    /// The window it is over, and its place counted from the corner of that window,
    /// so it moves with it.
    top: isize,
    at: (i32, i32),
    /// How far what it points at reaches above and below its tip.
    clear: (i32, i32),
    /// Where on the screen it started from, and when.
    from: (i32, i32),
    since: Instant,
    words: String,
}

impl Cursor {
    fn new(window: HWND) -> Self {
        let at = frame(window).map_or((0, 0), |frame| {
            let corner = corner_of(window);
            (
                (frame.left + frame.right) / 2 - corner.0,
                (frame.top + frame.bottom) / 2 - corner.1,
            )
        });
        let corner = corner_of(window);
        Self {
            top: window.0 as isize,
            at,
            clear: (0, 0),
            from: (corner.0 + at.0, corner.1 + at.1),
            since: Instant::now(),
            words: String::new(),
        }
    }

    fn goal(&self) -> (i32, i32) {
        let corner = corner_of(HWND(self.top as *mut c_void));
        (corner.0 + self.at.0, corner.1 + self.at.1)
    }

    fn moving(&self, now: Instant) -> bool {
        now.duration_since(self.since) < GLIDE
    }

    /// Where it is now, on the screen.
    fn place(&self, now: Instant) -> (i32, i32) {
        between(self.from, self.goal(), now.duration_since(self.since))
    }

    fn go(&mut self, top: HWND, to: (i32, i32), clear: (i32, i32)) {
        let now = Instant::now();
        self.from = self.place(now);
        self.since = now;
        let corner = corner_of(top);
        self.top = top.0 as isize;
        self.at = (to.0 - corner.0, to.1 - corner.1);
        self.clear = clear;
    }
}

fn corner_of(window: HWND) -> (i32, i32) {
    let mut place = RECT::default();
    let _ = unsafe { GetWindowRect(window, &mut place) };
    (place.left, place.top)
}

/// Fast at first and soft at the end.
fn between(from: (i32, i32), to: (i32, i32), after: Duration) -> (i32, i32) {
    let part = (after.as_secs_f32() / GLIDE.as_secs_f32()).clamp(0.0, 1.0);
    let part = 1.0 - (1.0 - part).powi(3);
    let step = |from: i32, to: i32| from + ((to - from) as f32 * part).round() as i32;
    (step(from.0, to.0), step(from.1, to.1))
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
            cursor: Cursor::new(window),
        });
    viewer.clone_into(&mut entry.viewer);
    entry.cursor.words = say(Text::LookingAtWindow);
    entry.until = Instant::now() + LINGER;
    CHANGED.notify_one();
}

/// What the agent does in `window` now, beside its cursor.
pub(crate) fn saying(window: HWND, words: String) {
    let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(entry) = used
        .as_mut()
        .and_then(|used| used.get_mut(&(window.0 as isize)))
    {
        entry.cursor.words = words;
        CHANGED.notify_one();
    }
}

/// A control of `window` is about to be used. `top` is the window it is in,
/// which can be a dialog. The cursor goes there.
pub(crate) fn touching(window: HWND, top: HWND, place: RECT, words: String) {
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
        let (tip, clear) = aim(place, screen_of(&place), scale_of(top));
        entry.cursor.go(top, tip, clear);
        entry.cursor.words = words;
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
    let mut cursors: HashMap<isize, Layer<Pointer>> = HashMap::new();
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
                let top = HWND(entry.cursor.top as *mut c_void);
                if !unsafe { IsWindow(Some(top)) }.as_bool() {
                    // The dialog it was over is gone.
                    entry.cursor = Cursor {
                        words: std::mem::take(&mut entry.cursor.words),
                        ..Cursor::new(HWND(*window as *mut c_void))
                    };
                }
                shown.push((*window, entry.control, entry.cursor.clone()));
            }
        }
        // Whoever uses a window never waits for the drawing.
        drop(used);
        outlines.retain(|window, _| shown.iter().any(|(used, ..)| used == window));
        cursors.retain(|window, _| shown.iter().any(|(used, ..)| used == window));
        rings.retain(|window, _| {
            shown
                .iter()
                .any(|(used, control, _)| used == window && control.is_some())
        });
        for (window, control, cursor) in &shown {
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
            if let Some(layer) = layer(&mut cursors, *window) {
                let top = HWND(cursor.top as *mut c_void);
                layer.show(top, pointer(top, cursor, now));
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
                .wait_timeout(
                    used,
                    if shown.iter().any(|(.., cursor)| cursor.moving(now)) {
                        GLIDE_FRAME
                    } else {
                        FOLLOW
                    },
                )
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

fn layer<D: Drawing>(
    layers: &mut HashMap<isize, Layer<D>>,
    window: isize,
) -> Option<&mut Layer<D>> {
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
    colors: Colors,
}

type Placed<D = Shape> = (POINT, D);

/// Something a layer shows. Equal drawings are drawn once.
trait Drawing: PartialEq {
    fn size(&self) -> (i32, i32);
    fn paint(&self, pixels: &mut [u32]);
}

impl Drawing for Shape {
    fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    fn paint(&self, pixels: &mut [u32]) {
        draw(self, pixels);
        if let Some(label) = self.label {
            let words = say(Text::UsingWindow);
            draw_label(&words, label, self.width, self.scale, self.colors, pixels);
        }
    }
}

/// The cursor of the agent, with its words on one side.
#[derive(Debug, Clone, PartialEq)]
struct Pointer {
    width: i32,
    height: i32,
    /// Where the tip is, inside the drawing.
    tip: (i32, i32),
    label: Option<[i32; 4]>,
    words: String,
    scale: f32,
    colors: Colors,
}

/// The arrow at 100 percent scale, counted from its tip.
const ARROW: [(f32, f32); 7] = [
    (0.0, 0.0),
    (0.0, 20.0),
    (4.9, 15.6),
    (8.4, 23.0),
    (11.8, 21.4),
    (8.4, 14.2),
    (14.8, 14.2),
];
const ARROW_EDGE: f32 = 1.6;

/// How far a point is outside the arrow. Negative inside it.
fn from_arrow(x: f32, y: f32) -> f32 {
    let mut nearest = f32::MAX;
    let mut inside = false;
    for (index, (ax, ay)) in ARROW.iter().enumerate() {
        let (bx, by) = ARROW[(index + 1) % ARROW.len()];
        let (dx, dy) = (bx - ax, by - ay);
        let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        nearest = nearest.min((x - ax - along * dx).hypot(y - ay - along * dy));
        if (*ay > y) != (by > y) && x < ax + (y - ay) * dx / dy {
            inside = !inside;
        }
    }
    if inside {
        -nearest
    } else {
        nearest
    }
}

impl Drawing for Pointer {
    fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }

    /// An arrow in the color of the theme. Its edge is light on a dark color and dark
    /// on a light one, so it shows everywhere.
    fn paint(&self, pixels: &mut [u32]) {
        pixels.fill(0);
        if let Some(label) = self.label {
            let colors = self.colors;
            draw_label(&self.words, label, self.width, self.scale, colors, pixels);
        }
        let reach = |value: f32| (value * self.scale).ceil() as i32;
        for y in (self.tip.1 - reach(3.0)).max(0)..(self.tip.1 + reach(26.0)).min(self.height) {
            for x in (self.tip.0 - reach(3.0)).max(0)..(self.tip.0 + reach(18.0)).min(self.width) {
                let out = from_arrow(
                    ((x - self.tip.0) as f32 + 0.5) / self.scale,
                    ((y - self.tip.1) as f32 + 0.5) / self.scale,
                ) * self.scale;
                let all = (ARROW_EDGE * self.scale - out + 0.5).clamp(0.0, 1.0);
                if all > 0.0 {
                    let filled = (0.5 - out).clamp(0.0, 1.0);
                    let color = mix(self.colors.ink, self.colors.line, filled);
                    pixels[(y * self.width + x) as usize] = blend(color, all);
                }
            }
        }
    }
}

/// Where the cursor and its words are drawn. The words change side before they
/// would leave the screen.
fn pointer(top: HWND, cursor: &Cursor, now: Instant) -> Option<Placed<Pointer>> {
    if !unsafe { IsWindowVisible(top) }.as_bool()
        || unsafe { IsIconic(top) }.as_bool()
        || window_is_cloaked(top)
    {
        return None;
    }
    let place = cursor.place(now);
    let goal = cursor.goal();
    let work = screen_of(&RECT {
        left: goal.0,
        top: goal.1,
        right: goal.0 + 1,
        bottom: goal.1 + 1,
    });
    let scale = scale_of(top);
    let words = if cursor.words.is_empty() {
        0
    } else {
        (text_width(&cursor.words, scale) as f32 + 20.0 * scale) as i32
    };
    // The side is chosen for the goal, so it does not change on the way.
    let (corner, pointer) = place_pointer(goal, cursor.clear, work, words, scale, &cursor.words);
    Some((
        POINT {
            x: corner.x + place.0 - goal.0,
            y: corner.y + place.1 - goal.1,
        },
        pointer,
    ))
}

/// The part of a screen that windows can use, for the screen `place` is on.
fn screen_of(place: &RECT) -> RECT {
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe {
        GetMonitorInfoW(
            MonitorFromRect(place, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    };
    monitor.rcWork
}

/// Where to point at a control, and how far it reaches above and below that
/// point. The words then lie under the control, or over it at the end of the
/// screen, and never on it.
fn aim(place: RECT, work: RECT, scale: f32) -> ((i32, i32), (i32, i32)) {
    let px = |value: f32| (value * scale).round() as i32;
    let across = place.left + (place.right - place.left) / 2;
    let middle = place.top + (place.bottom - place.top) / 2;
    let words = px(LABEL_GAP) + px(LABEL_HEIGHT);
    let under = place.bottom + words <= work.bottom;
    let down = if place.bottom - place.top <= px(TALL) {
        middle
    } else if under {
        place.bottom - px(28.0)
    } else if place.top - words >= work.top {
        place.top + px(8.0)
    } else {
        // It fills the screen, so there is no place beside it.
        return ((across, middle), (0, 0));
    };
    ((across, down), (down - place.top, place.bottom - down))
}

fn place_pointer(
    tip: (i32, i32),
    (over, under): (i32, i32),
    work: RECT,
    label_width: i32,
    scale: f32,
    words: &str,
) -> Placed<Pointer> {
    let px = |value: f32| (value * scale).round() as i32;
    let label_height = px(LABEL_HEIGHT);
    // Counted from the tip.
    let mut label = [px(14.0), px(24.0).max(under + px(LABEL_GAP)), 0, 0];
    if tip.0 + label[0] + label_width > work.right {
        label[0] = -label_width - px(4.0);
    }
    if tip.1 + label[1] + label_height > work.bottom {
        label[1] = -label_height - px(LABEL_GAP) - over;
    }
    (label[2], label[3]) = (label[0] + label_width, label[1] + label_height);
    let shown = label_width > 0;
    let around = [-px(3.0), -px(3.0), px(18.0), px(26.0)];
    let whole = if shown {
        [
            around[0].min(label[0]),
            around[1].min(label[1]),
            around[2].max(label[2]),
            around[3].max(label[3]),
        ]
    } else {
        around
    };
    (
        POINT {
            x: tip.0 + whole[0],
            y: tip.1 + whole[1],
        },
        Pointer {
            width: whole[2] - whole[0],
            height: whole[3] - whole[1],
            tip: (-whole[0], -whole[1]),
            label: shown.then(|| {
                [
                    label[0] - whole[0],
                    label[1] - whole[1],
                    label[2] - whole[0],
                    label[3] - whole[1],
                ]
            }),
            words: words.to_owned(),
            scale,
            colors: Colors::now(),
        },
    )
}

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
    let full = unsafe { IsZoomed(window) }.as_bool();
    let scale = scale_of(window);
    let width = (text_width(&say(Text::UsingWindow), scale) as f32 + 24.0 * scale) as i32;
    Some(place_outline(
        frame,
        screen_of(&frame),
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
                colors: Colors::now(),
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
            colors: Colors::now(),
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
            colors: Colors::now(),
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

/// One pixel of the outline.
fn colored(shape: &Shape, x: i32, y: i32) -> u32 {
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
    // A thin rim of the other color, where the line alone could get lost.
    let past = out - shape.line;
    let rim = shape.colors.rim.map_or(0.0, |_| {
        (past + 0.5).clamp(0.0, 1.0) * (RIM * shape.scale - past + 0.5).clamp(0.0, 1.0)
    });
    if rim > 0.0 {
        blend(
            mix(shape.colors.ink, shape.colors.line, line),
            rim.max(line),
        )
    } else {
        blend(shape.colors.line, line.max(glow))
    }
}

/// `part` of the second color over the first.
fn mix(under: UiColor, over: UiColor, part: f32) -> UiColor {
    let mix = |under: u8, over: u8| {
        let (under, over) = (f32::from(under), f32::from(over));
        (under + (over - under) * part + 0.5) as u8
    };
    UiColor {
        r: mix(under.r, over.r),
        g: mix(under.g, over.g),
        b: mix(under.b, over.b),
        a: 255,
    }
}

/// One pixel of a color the way Windows wants it for blending.
fn blend(color: UiColor, alpha: f32) -> u32 {
    let part = |value: u8| (f32::from(value) * alpha + 0.5) as u32;
    part(255) << 24 | part(color.r) << 16 | part(color.g) << 8 | part(color.b)
}

/// Draws the outline. The inside of the window is skipped, so even a large
/// window takes a moment only.
fn draw(shape: &Shape, pixels: &mut [u32]) {
    let reach = (shape.radius.max(if shape.inside {
        shape.line + RIM * shape.scale
    } else {
        0.0
    }))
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
            row[x as usize] = colored(shape, x, y);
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

fn text_width(text: &str, scale: f32) -> i32 {
    let Some(picture) = Picture::new(1, 1) else {
        return i32::MAX / 4;
    };
    let mut place = RECT::default();
    unsafe {
        let font = font(scale, 12, 600);
        SelectObject(picture.dc, font.into());
        DrawTextW(
            picture.dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut place,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        drop(picture);
        let _ = DeleteObject(font.into());
    }
    place.right - place.left
}

/// Words on the color of the outline.
fn draw_label(
    text: &str,
    label: [i32; 4],
    width: i32,
    scale: f32,
    colors: Colors,
    pixels: &mut [u32],
) {
    let (wide, high) = (label[2] - label[0], label[3] - label[1]);
    let Some(mut words) = Picture::new(wide, high) else {
        return;
    };
    words.pixels().fill(0);
    unsafe {
        let font = font(scale, 12, 600);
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
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut place,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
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
                let word = (words[(y * wide + x) as usize] & 0xFF) as f32 / 255.0;
                let rim = colors
                    .rim
                    .map_or(0.0, |_| (out + RIM * scale + 0.5).clamp(0.0, 1.0));
                pixels[((label[1] + y) * width + label[0] + x) as usize] =
                    blend(mix(colors.line, colors.ink, word.max(rim)), alpha);
            }
        }
    }
}

/// One window of the sign.
struct Layer<D: Drawing = Shape> {
    window: HWND,
    shown: Option<Placed<D>>,
}

/// Whether nothing but the sign lies between a window and `sign` above it.
fn directly_above(target: HWND, sign: HWND) -> bool {
    let mut above = target;
    for _ in 0..8 {
        above = match unsafe { GetWindow(above, GW_HWNDPREV) } {
            Ok(above) if above == sign => return true,
            Ok(above)
                if window_class(above).is_ok_and(|class| {
                    class
                        .encode_utf16()
                        .eq(unsafe { CLASS.as_wide() }.iter().copied())
                }) =>
            {
                above
            }
            _ => return false,
        };
    }
    false
}

impl<D: Drawing> Layer<D> {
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
    fn show(&mut self, target: HWND, placed: Option<Placed<D>>) {
        let Some((at, shape)) = &placed else {
            if self.shown.take().is_some() {
                let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
            }
            return;
        };
        if self.shown != placed {
            let same = self.shown.as_ref().is_some_and(|(_, shown)| shown == shape);
            let done = if same {
                self.put(*at)
            } else {
                self.draw(*at, shape)
            };
            if !done {
                return;
            }
        }
        let new = self.shown.is_none();
        self.shown = placed;
        if new || !directly_above(target, self.window) {
            let above = unsafe { GetWindow(target, GW_HWNDPREV) }.unwrap_or_default();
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

    fn draw(&self, at: POINT, shape: &D) -> bool {
        let (width, height) = shape.size();
        let Some(mut picture) = Picture::new(width, height) else {
            return false;
        };
        let pixels = picture.pixels();
        shape.paint(pixels);
        let size = SIZE {
            cx: width,
            cy: height,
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

impl<D: Drawing> Drop for Layer<D> {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sign::RED;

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
        shape.paint(&mut pixels);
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
    fn the_cursor_points_at_its_place_and_keeps_its_words_on_the_screen() {
        for scale in [1.0, 1.25, 2.0] {
            for tip in [(400, 300), (1915, 300), (400, 1035), (1919, 1039), (0, 0)] {
                let (at, pointer) = place_pointer(tip, (0, 0), WORK, 180, scale, "Pressing Save");
                assert_eq!((at.x + pointer.tip.0, at.y + pointer.tip.1), tip);
                let label = pointer.label.unwrap();
                assert!(at.x + label[0] >= WORK.left && at.x + label[2] <= WORK.right);
                assert!(at.y + label[1] >= WORK.top && at.y + label[3] <= WORK.bottom);
                let mut pixels = vec![0; (pointer.width * pointer.height) as usize];
                pointer.paint(&mut pixels);
                let red = |x: f32, y: f32| {
                    let x = pointer.tip.0 + (x * scale) as i32;
                    let y = pointer.tip.1 + (y * scale) as i32;
                    pixels[(y * pointer.width + x) as usize]
                };
                assert_eq!(red(3.0, 10.0), blend(RED, 1.0), "{tip:?} {scale}");
                assert_eq!(red(16.5, 4.0) >> 24, 0, "beside the arrow");
            }
        }
    }

    #[test]
    fn the_words_never_lie_on_what_the_cursor_points_at() {
        for scale in [1.0, 1.25, 2.0] {
            for (place, beside) in [
                (at(400, 300, 500, 330), true),
                (at(400, 1000, 500, 1030), true),
                (at(400, 300, 1200, 380), true),
                // A long list, with room only under it, only over it, and nowhere.
                (at(400, 0, 1200, 900), true),
                (at(400, 200, 1200, 1040), true),
                (at(0, 0, 1920, 1040), false),
            ] {
                let (tip, clear) = aim(place, WORK, scale);
                assert!(tip.0 > place.left && tip.0 < place.right);
                assert!(tip.1 > place.top && tip.1 < place.bottom);
                let (corner, pointer) = place_pointer(tip, clear, WORK, 180, scale, "Pressing");
                let label = pointer.label.unwrap();
                let (top, bottom) = (corner.y + label[1], corner.y + label[3]);
                assert!(top >= WORK.top && bottom <= WORK.bottom, "{place:?}");
                assert_eq!(
                    top >= place.bottom || bottom <= place.top,
                    beside,
                    "{place:?}"
                );
                let far = (top - tip.1).abs().min((bottom - tip.1).abs());
                assert!(far as f32 <= 70.0 * scale, "{place:?} {far}");
            }
        }
    }

    #[test]
    fn a_light_theme_color_gets_a_dark_rim() {
        let (_, mut shape) = place_outline(at(300, 200, 1100, 800), WORK, false, 0.0, 1.0, 220);
        let light = UiColor::parse("#F2E9C8").unwrap();
        shape.colors = Colors::of(light);
        let pixels = drawing(&shape);
        let middle = (shape.edge[1] + shape.edge[3]) / 2 * shape.width;
        let from_edge = |out: i32| pixels[(middle + shape.edge[0] - out) as usize];
        assert_eq!(from_edge(0), 0, "inside the window");
        for out in 1..=3 {
            assert_eq!(from_edge(out), blend(light, 1.0));
        }
        assert_eq!(from_edge(4), blend(shape.colors.ink, 1.0));
        assert_eq!(from_edge(12) >> 24, 0);
    }

    #[test]
    fn the_cursor_reaches_the_next_control_in_a_moment() {
        let (from, to) = ((10, 900), (1500, 40));
        assert_eq!(between(from, to, Duration::ZERO), from);
        assert_eq!(between(from, to, GLIDE), to);
        assert_eq!(between(from, to, Duration::from_secs(9)), to);
        let half = between(from, to, GLIDE / 2);
        assert!(half.0 > 1_200 && half.1 < 200, "{half:?}");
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
                colors: Colors::of(RED),
            };
            let quick = drawing(&shape);
            for y in 0..shape.height {
                for x in 0..shape.width {
                    assert_eq!(
                        quick[(y * shape.width + x) as usize],
                        colored(&shape, x, y),
                        "{x},{y}"
                    );
                }
            }
        }
    }
}
