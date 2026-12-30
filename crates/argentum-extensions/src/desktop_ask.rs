// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The question beside an application: may the agent carry out these steps?
//!
//! Answering in Argentum takes the application out of the front, which closes
//! its menus and stops steps that need the keyboard. This panel never takes the
//! focus, so the application stays as it was. It shows every step. When they do
//! not fit it only offers to refuse, and the owner answers in Argentum.
//!
//! Only a real mouse or touch counts. A click another program made, also one
//! the agent caused, is not an answer.

use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, DeleteObject, DrawTextW, EndPaint, GetMonitorInfoW, InvalidateRect,
    MonitorFromRect, SelectObject, SetBkMode, SetTextColor, DRAW_TEXT_FORMAT, DT_CALCRECT,
    DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetForegroundWindow,
    IsIconic, IsWindow, IsWindowVisible, LoadCursorW, PeekMessageW, RegisterClassW,
    SetForegroundWindow, ShowWindow, IDC_ARROW, MA_NOACTIVATE, MSG, PM_REMOVE, SW_SHOWNOACTIVATE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_PAINT, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::desktop::window_process;
use crate::desktop_run::find_window;
use crate::desktop_sign::{font, frame, scale_of, Picture};
use crate::sign::{plain, say, Text};

/// The class of the panel.
pub const CLASS: PCWSTR = w!("ArgentumComputerUseQuestion");
/// A click this soon was meant for what was there before.
const SETTLE: Duration = Duration::from_millis(500);
const TICK: Duration = Duration::from_millis(30);

const BACK: u32 = 0x001E_1E22;
const LINE: u32 = 0x003A_3A41;
const RED: u32 = 0x00D2_202E;
const RED_OVER: u32 = 0x00E2_3441;
const KEY: u32 = 0x002C_2C32;
const KEY_OVER: u32 = 0x003A_3A42;
const BRIGHT: COLORREF = COLORREF(0x00F0_EDED);
const QUIET: COLORREF = COLORREF(0x00B0_A6A6);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Allow,
    AllowRun,
    Refuse,
}

/// What the panel shows.
#[derive(Debug, Clone)]
pub struct Question {
    /// The window as the agent named it.
    pub window: String,
    /// The steps, one on each line.
    pub steps: String,
}

/// The panel. It closes when this is dropped.
pub struct Panel(Arc<AtomicBool>);

impl Drop for Panel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Shows the question. None when no usable window has that name.
pub fn ask(question: Question, answer: impl FnOnce(Answer) + Send + 'static) -> Option<Panel> {
    let window = find_window(&question.window).ok()?.0 as isize;
    let label = crate::desktop_run::window_label(&question.window)?;
    let closed = Arc::new(AtomicBool::new(false));
    let close = closed.clone();
    std::thread::Builder::new()
        .name("desktop-question".into())
        .spawn(move || {
            if let Some(chosen) = show(window, &label, &question.steps, &close) {
                answer(chosen);
            }
        })
        .ok()?;
    Some(Panel(closed))
}

/// The window in front now, when it belongs to the application of `window`.
pub fn in_front(window: &str) -> Option<isize> {
    let process = window_process(find_window(window).ok()?);
    let front = unsafe { GetForegroundWindow() };
    (process != 0 && process != std::process::id() && window_process(front) == process)
        .then_some(front.0 as isize)
}

/// Gives the front back after an answer in Argentum's own window. Does nothing
/// when another application is in front already.
pub fn return_to(window: isize) {
    let window = HWND(window as *mut c_void);
    let front = unsafe { GetForegroundWindow() };
    if window_process(front) == std::process::id()
        && unsafe { IsWindow(Some(window)) }.as_bool()
        && unsafe { IsWindowVisible(window) }.as_bool()
        && !unsafe { IsIconic(window) }.as_bool()
    {
        let _ = unsafe { SetForegroundWindow(window) };
    }
}

/// One question at a time. The next one waits for its turn.
static TURN: Mutex<()> = Mutex::new(());

struct State {
    layout: Layout,
    picture: Picture,
    over: Option<Answer>,
    down: Option<Answer>,
    since: Instant,
    chosen: Option<Answer>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn show(target: isize, label: &str, steps: &str, close: &AtomicBool) -> Option<Answer> {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let target = HWND(target as *mut c_void);
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if close.load(Ordering::Acquire) {
        return None;
    }
    let beside = frame(target)?;
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe {
        GetMonitorInfoW(
            MonitorFromRect(&beside, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    }
    .as_bool()
    {
        return None;
    }
    let work = monitor.rcWork;
    let layout = Layout::new(label, steps, scale_of(target), work.bottom - work.top)?;
    let (x, y) = place(beside, work, layout.width, layout.height, layout.scale);
    let (width, height) = (layout.width, layout.height);
    let picture = layout.draw(None)?;
    STATE.set(Some(State {
        layout,
        picture,
        over: None,
        down: None,
        since: Instant::now(),
        chosen: None,
    }));
    let window = create(x, y, width, height)?;
    let round = DWMWCP_ROUND;
    unsafe {
        // Windows 10 does not know this, and shows square corners.
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        );
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
    }
    let chosen = loop {
        pump();
        let chosen = STATE.with_borrow(|state| state.as_ref().and_then(|state| state.chosen));
        if chosen.is_some() || close.load(Ordering::Acquire) {
            break chosen;
        }
        std::thread::sleep(TICK);
    };
    let _ = unsafe { DestroyWindow(window) };
    STATE.set(None);
    chosen
}

fn pump() {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&message) };
    }
}

fn create(x: i32, y: i32, width: i32, height: i32) -> Option<HWND> {
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        });
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            CLASS,
            w!("Argentum asks"),
            WS_POPUP,
            x,
            y,
            width,
            height,
            None,
            None,
            None,
            None,
        )
    }
    .ok()
}

/// Whether the message now handled came from a mouse, pen or touch screen.
fn from_a_person() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok() && source.originId == IMO_HARDWARE
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let screen = unsafe { BeginPaint(window, &mut paint) };
            STATE.with_borrow(|state| {
                if let Some(state) = state {
                    let _ = unsafe {
                        BitBlt(
                            screen,
                            0,
                            0,
                            state.layout.width,
                            state.layout.height,
                            Some(state.picture.dc),
                            0,
                            0,
                            SRCCOPY,
                        )
                    };
                }
            });
            let _ = unsafe { EndPaint(window, &paint) };
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            let real = from_a_person();
            let at = POINT {
                x: i32::from(l.0 as u16 as i16),
                y: i32::from((l.0 >> 16) as u16 as i16),
            };
            let changed = STATE.with_borrow_mut(|state| {
                state
                    .as_mut()
                    .is_some_and(|state| state.mouse(message, at, real))
            });
            if changed {
                let _ = unsafe { InvalidateRect(Some(window), None, false) };
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

impl State {
    /// True when the panel looks different now.
    fn mouse(&mut self, message: u32, at: POINT, real: bool) -> bool {
        let on = self.layout.button_at(at);
        match message {
            WM_LBUTTONDOWN => {
                self.down = on.filter(|_| real && self.since.elapsed() >= SETTLE);
            }
            WM_LBUTTONUP => {
                if real && on.is_some() && self.down == on {
                    self.chosen = on;
                }
                self.down = None;
            }
            _ => {}
        }
        if on == self.over {
            return false;
        }
        self.over = on;
        if let Some(picture) = self.layout.draw(on) {
            self.picture = picture;
        }
        true
    }
}

/// Beside the window where there is room, or in the corner of its screen.
fn place(beside: RECT, work: RECT, width: i32, height: i32, scale: f32) -> (i32, i32) {
    let gap = (16.0 * scale).round() as i32;
    let y = beside.top.clamp(
        work.top + gap,
        (work.bottom - height - gap).max(work.top + gap),
    );
    if beside.right + gap + width + gap <= work.right {
        (beside.right + gap, y)
    } else if beside.left - gap - width - gap >= work.left {
        (beside.left - gap - width, y)
    } else {
        (work.right - width - gap, work.bottom - height - gap)
    }
}

/// Where everything is on the panel, in pixels.
struct Layout {
    width: i32,
    height: i32,
    scale: f32,
    texts: Vec<(String, RECT, bool, i32, i32)>,
    buttons: Vec<(Answer, String, RECT)>,
}

impl Layout {
    fn new(label: &str, steps: &str, scale: f32, room: i32) -> Option<Self> {
        // A hidden end of a line is gone before the lines are taken apart.
        let steps = plain(steps);
        let steps: Vec<_> = steps.lines().map(|line| say(Text::Line(line))).collect();
        let (label, steps) = (&plain(label), &steps.join("\n"));
        let px = |value: f32| (value * scale).round() as i32;
        let (width, side) = (px(380.0), px(16.0));
        let inside = width - 2 * side;
        let mut texts = Vec::new();
        let mut y = side;
        let mut add = |text: &str, quiet: bool, size: i32, weight: i32, gap: i32| -> Option<i32> {
            let height = text_height(text, inside, scale, size, weight)?;
            texts.push((
                text.to_owned(),
                RECT {
                    left: side,
                    top: y,
                    right: side + inside,
                    bottom: y + height,
                },
                quiet,
                size,
                weight,
            ));
            y += height + px(gap as f32);
            Some(y)
        };
        add(&say(Text::MayUse), false, 15, 600, 4)?;
        add(label, true, 12, 400, 12)?;
        let fits = add_fits(steps, inside, scale, room / 2)?;
        let bottom = if fits {
            add(steps, false, 13, 400, 12)?;
            add(&say(Text::WholeRun), true, 12, 400, 12)?
        } else {
            add(
                &say(Text::TooLong(steps.lines().count())),
                false,
                13,
                400,
                12,
            )?
        };
        let names = [Text::Allow, Text::AllowRun, Text::Refuse].map(say);
        let (buttons, end) = buttons(names, fits, (side, bottom), inside, scale);
        let height = end + side;
        (height <= room).then_some(Self {
            width,
            height,
            scale,
            texts,
            buttons,
        })
    }

    fn button_at(&self, at: POINT) -> Option<Answer> {
        self.buttons
            .iter()
            .find(|(_, _, place)| {
                at.x >= place.left && at.x < place.right && at.y >= place.top && at.y < place.bottom
            })
            .map(|(answer, _, _)| *answer)
    }

    fn draw(&self, over: Option<Answer>) -> Option<Picture> {
        let mut picture = Picture::new(self.width, self.height)?;
        let width = self.width as usize;
        let line = (self.scale.round() as usize).max(1);
        let height = self.height as usize;
        for (index, pixel) in picture.pixels().iter_mut().enumerate() {
            let (x, y) = (index % width, index / width);
            let edge = x < line || y < line || x >= width - line || y >= height - line;
            *pixel = if edge { LINE } else { BACK };
        }
        for (answer, _, place) in &self.buttons {
            let color = match (answer, over == Some(*answer)) {
                (Answer::Allow, false) => RED,
                (Answer::Allow, true) => RED_OVER,
                (_, false) => KEY,
                (_, true) => KEY_OVER,
            };
            let radius = 6.0 * self.scale;
            let edge = [place.left, place.top, place.right, place.bottom];
            let pixels = picture.pixels();
            for y in place.top..place.bottom {
                for x in place.left..place.right {
                    let out =
                        crate::desktop_sign::distance(x as f32 + 0.5, y as f32 + 0.5, edge, radius);
                    let part = (0.5 - out).clamp(0.0, 1.0);
                    pixels[y as usize * width + x as usize] = mix(BACK, color, part);
                }
            }
        }
        for (text, place, quiet, size, weight) in &self.texts {
            let color = if *quiet { QUIET } else { BRIGHT };
            words(
                &picture,
                text,
                *place,
                (self.scale, *size, *weight),
                color,
                WRAPPED,
            );
        }
        for (_, name, place) in &self.buttons {
            words(
                &picture,
                name,
                *place,
                (self.scale, 13, 600),
                BRIGHT,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
        Some(picture)
    }
}

const WRAPPED: DRAW_TEXT_FORMAT =
    DRAW_TEXT_FORMAT(DT_WORDBREAK.0 | DT_EDITCONTROL.0 | DT_NOPREFIX.0);

fn mix(back: u32, front: u32, part: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |all, shift| {
        let (from, to) = (
            (back >> shift & 0xFF) as f32,
            (front >> shift & 0xFF) as f32,
        );
        all | (((to - from).mul_add(part, from) + 0.5) as u32) << shift
    })
}

fn add_fits(steps: &str, width: i32, scale: f32, room: i32) -> Option<bool> {
    // DrawText takes less text than this at once, so nothing is cut unseen.
    Some(steps.chars().count() <= 4_000 && text_height(steps, width, scale, 13, 400)? <= room)
}

/// The buttons under the steps, and where they end. A name that is too long for
/// half of the panel gets all of it, so no answer is ever cut.
fn buttons(
    [once, run, refuse]: [String; 3],
    fits: bool,
    (left, mut top): (i32, i32),
    inside: i32,
    scale: f32,
) -> (Vec<(Answer, String, RECT)>, i32) {
    let px = |value: f32| (value * scale).round() as i32;
    let (high, gap) = (px(34.0), px(8.0));
    let mut buttons = Vec::new();
    let mut place = |answer, name, left: i32, wide: i32, top: i32| {
        buttons.push((
            answer,
            name,
            RECT {
                left,
                top,
                right: left + wide,
                bottom: top + high,
            },
        ));
    };
    if fits {
        let half = (inside - gap) / 2;
        let short = |name: &String| {
            name_width(name, scale).is_some_and(|width| width + 2 * px(10.0) <= half)
        };
        if short(&once) && short(&run) {
            let right = left + half + gap;
            place(Answer::Allow, once, left, half, top);
            place(Answer::AllowRun, run, right, inside - half - gap, top);
        } else {
            place(Answer::Allow, once, left, inside, top);
            top += high + gap;
            place(Answer::AllowRun, run, left, inside, top);
        }
        top += high + gap;
    }
    place(Answer::Refuse, refuse, left, inside, top);
    (buttons, top + high)
}

/// How wide the name of a button is.
fn name_width(name: &str, scale: f32) -> Option<i32> {
    let picture = Picture::new(1, 1)?;
    let mut place = RECT::default();
    let flags = DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX;
    draw_words(&picture, name, &mut place, (scale, 13, 600), BRIGHT, flags);
    Some(place.right)
}

fn text_height(text: &str, width: i32, scale: f32, size: i32, weight: i32) -> Option<i32> {
    let picture = Picture::new(1, 1)?;
    let mut place = RECT {
        right: width,
        ..Default::default()
    };
    let flags = WRAPPED | DT_CALCRECT;
    draw_words(
        &picture,
        text,
        &mut place,
        (scale, size, weight),
        BRIGHT,
        flags,
    );
    Some(place.bottom)
}

fn words(
    picture: &Picture,
    text: &str,
    mut place: RECT,
    letters: (f32, i32, i32),
    color: COLORREF,
    flags: DRAW_TEXT_FORMAT,
) {
    draw_words(picture, text, &mut place, letters, color, flags);
}

fn draw_words(
    picture: &Picture,
    text: &str,
    place: &mut RECT,
    (scale, size, weight): (f32, i32, i32),
    color: COLORREF,
    flags: DRAW_TEXT_FORMAT,
) {
    unsafe {
        let font = font(scale, size, weight);
        let before = SelectObject(picture.dc, font.into());
        SetBkMode(picture.dc, TRANSPARENT);
        SetTextColor(picture.dc, color);
        DrawTextW(
            picture.dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            place,
            flags,
        );
        SelectObject(picture.dc, before);
        let _ = DeleteObject(font.into());
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SendMessageW};

    use super::*;

    const STEPS: &str = "set Name: \"Ada Lovelace\"\ncheck Remember: \"on\"\npress Save";

    fn state(steps: &str) -> State {
        let layout = Layout::new("\"Notes\" (notepad.exe)", steps, 1.0, 1_000).unwrap();
        let picture = layout.draw(None).unwrap();
        State {
            layout,
            picture,
            over: None,
            down: None,
            since: Instant::now().checked_sub(SETTLE).unwrap(),
            chosen: None,
        }
    }

    fn middle(state: &State, answer: Answer) -> POINT {
        let place = state
            .layout
            .buttons
            .iter()
            .find(|button| button.0 == answer)
            .unwrap()
            .2;
        POINT {
            x: (place.left + place.right) / 2,
            y: (place.top + place.bottom) / 2,
        }
    }

    #[test]
    fn only_a_whole_click_of_a_person_is_an_answer() {
        for answer in [Answer::Allow, Answer::AllowRun, Answer::Refuse] {
            let mut state = state(STEPS);
            let at = middle(&state, answer);
            state.mouse(WM_LBUTTONDOWN, at, false);
            state.mouse(WM_LBUTTONUP, at, false);
            assert_eq!(state.chosen, None, "made by a program");
            state.mouse(WM_LBUTTONUP, at, true);
            assert_eq!(state.chosen, None, "pressed somewhere else");
            state.mouse(WM_LBUTTONDOWN, at, true);
            state.mouse(WM_LBUTTONUP, POINT { x: 1, y: 1 }, true);
            assert_eq!(state.chosen, None, "let go somewhere else");
            state.mouse(WM_LBUTTONDOWN, at, true);
            state.mouse(WM_LBUTTONUP, at, true);
            assert_eq!(state.chosen, Some(answer));
        }
        let mut early = state(STEPS);
        early.since = Instant::now();
        let at = middle(&early, Answer::Allow);
        early.mouse(WM_LBUTTONDOWN, at, true);
        early.mouse(WM_LBUTTONUP, at, true);
        assert_eq!(early.chosen, None, "meant for what was there before");
    }

    /// The window is not shown here.
    #[test]
    fn clicks_a_program_sends_to_the_panel_are_not_an_answer() {
        let state = state(STEPS);
        let at = middle(&state, Answer::Allow);
        let window = create(0, 0, state.layout.width, state.layout.height).unwrap();
        STATE.set(Some(state));
        let point = LPARAM((at.y << 16 | at.x) as isize);
        unsafe {
            assert_eq!(
                SendMessageW(window, WM_MOUSEACTIVATE, None, None).0,
                MA_NOACTIVATE as isize
            );
            for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                SendMessageW(window, message, None, Some(point));
            }
            for message in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                PostMessageW(Some(window), message, WPARAM(0), point).unwrap();
            }
        }
        pump();
        STATE.with_borrow(|state| {
            let state = state.as_ref().unwrap();
            assert_eq!(state.over, Some(Answer::Allow), "the messages arrived");
            assert_eq!((state.down, state.chosen), (None, None));
        });
        let _ = unsafe { DestroyWindow(window) };
        STATE.set(None);
    }

    #[test]
    fn steps_that_do_not_fit_cannot_be_allowed_here() {
        let long = "press A control with a long name in a long list\n".repeat(32);
        let layout = Layout::new("\"Notes\"", &long, 1.0, 700).unwrap();
        assert!(layout
            .buttons
            .iter()
            .all(|button| button.0 == Answer::Refuse));
        assert!(layout
            .texts
            .iter()
            .any(|text| text.0.starts_with("32 steps")));
    }

    #[test]
    fn long_names_of_answers_are_not_cut() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let inside = (348.0 * scale) as i32;
            for (names, rows) in [
                (["Allow once", "Allow in this run", "Deny"], 2),
                (
                    [
                        "Разрешить один раз",
                        "Разрешить в этом запуске",
                        "Запретить",
                    ],
                    3,
                ),
            ] {
                let names = names.map(str::to_owned);
                let (buttons, end) = buttons(names, true, (16, 100), inside, scale);
                let mut tops = buttons.iter().map(|one| one.2.top).collect::<Vec<_>>();
                tops.dedup();
                assert_eq!(tops.len(), rows, "{buttons:?}");
                for (_, name, place) in &buttons {
                    assert!(name_width(name, scale).unwrap() < place.right - place.left);
                    assert!(place.left >= 16 && place.right <= 16 + inside);
                    assert!(place.bottom <= end);
                }
            }
        }
    }

    #[test]
    fn text_cannot_turn_the_words_around_it() {
        let layout = Layout::new("\"Notes\"", "press \u{202E}eteleD", 1.0, 1_000).unwrap();
        assert!(layout
            .texts
            .iter()
            .any(|text| text.0 == "press \u{FFFD}eteleD"));
    }

    #[test]
    fn the_panel_goes_beside_the_window_and_stays_on_its_screen() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let at = |left, right| RECT {
            left,
            top: 200,
            right,
            bottom: 900,
        };
        assert_eq!(place(at(100, 900), work, 380, 300, 1.0), (916, 200));
        assert_eq!(place(at(900, 1900), work, 380, 300, 1.0), (504, 200));
        assert_eq!(place(at(0, 1920), work, 380, 300, 1.0), (1524, 724));
    }

    /// Writes the panel as pictures for a person to look at.
    #[test]
    #[ignore = "writes files to ARGENTUM_PANEL_PICTURES"]
    fn pictures() {
        let folder = std::env::var("ARGENTUM_PANEL_PICTURES").unwrap();
        for scale in [1.0, 1.5] {
            let layout = Layout::new("\"Notes\" (notepad.exe)", STEPS, scale, 1_000).unwrap();
            let mut picture = layout.draw(Some(Answer::AllowRun)).unwrap();
            let bytes = picture
                .pixels()
                .iter()
                .flat_map(|pixel| [(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8])
                .collect::<Vec<_>>();
            let file = std::fs::File::create(format!("{folder}/panel-{scale}.png")).unwrap();
            let mut png = png::Encoder::new(file, layout.width as u32, layout.height as u32);
            png.set_color(png::ColorType::Rgb);
            png.write_header()
                .unwrap()
                .write_image_data(&bytes)
                .unwrap();
        }
    }
}
