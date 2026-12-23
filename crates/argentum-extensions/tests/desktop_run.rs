// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Runs against a real window of another process. The window opens behind all
//! others and never takes the focus.
#![cfg(all(windows, feature = "desktop-control"))]

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use argentum_domain::desktop::{DesktopStep, DesktopStepKind as K};
use argentum_extensions::{desktop, desktop_run, desktop_sign};
use tokio_util::sync::CancellationToken;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{
    SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

const CHILD: &str = "ARGENTUM_DESKTOP_RUN_CHILD";

struct Fixture {
    child: Child,
    hwnd: String,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn fixture() -> Fixture {
    window("controls")
}

fn window(kind: &str) -> Fixture {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "the_window_the_tests_use",
            "--nocapture",
        ])
        .env(CHILD, kind)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let hwnd = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.split("hwnd=").nth(1).map(str::to_owned))
        .expect("window");
    Fixture { child, hwnd }
}

fn step(kind: K, on: &str, text: Option<&str>) -> DesktopStep {
    DesktopStep {
        kind,
        on: (!on.is_empty()).then(|| on.into()),
        text: text.map(Into::into),
    }
}

#[test]
fn a_whole_dialog_is_one_run() {
    let fixture = fixture();
    let cancel = CancellationToken::new();
    let look = desktop_run::run("test", &fixture.hwnd, &[], &cancel).unwrap();
    println!("{}", look.text);
    assert!(look.text.contains("edit \"Name\""));
    assert!(look.text.contains("checkbox \"Remember\" off"));
    assert!(look.text.contains("button \"Filler\" #2"));
    assert!(look.text.contains("password, not usable"));
    assert!(!look.text.contains("hunter2"));

    // The dialog opens a moment after Save, and OK is only in the dialog.
    let steps = [
        step(K::Set, "Name", Some("Ada")),
        step(K::Check, "Remember", Some("on")),
        step(K::Press, "Save", None),
        // The wrong kind, and only one control has this name.
        step(K::Press, "menuitem \"OK\"", None),
        step(K::Wait, "Saved Ada", None),
    ];
    let run = desktop_run::run("test", &fixture.hwnd, &steps, &cancel).unwrap();
    println!("{}", run.text);
    assert_eq!((run.done, &run.stopped), (5, &None));
    assert!(run.text.contains("+ edit \"Name\" = \"Ada\""));
    assert!(run.text.contains("+ checkbox \"Remember\" on"));
    assert!(run.text.contains("+ text \"Saved Ada\""));
    assert!(!run.text.contains("Filler"), "only changes are sent");
}

fn signs() -> Vec<HWND> {
    unsafe extern "system" fn add(hwnd: HWND, list: LPARAM) -> windows::core::BOOL {
        let mut class = [0; 64];
        let length = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
        if class[..length] == *unsafe { desktop_sign::CLASS.as_wide() }
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
        {
            unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(hwnd);
        }
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) }.unwrap();
    list
}

/// Waits a moment for what the sign's own thread does.
fn soon(done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed().as_secs() < 5 {
        if done() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    false
}

#[test]
fn a_window_in_use_is_marked_and_the_mark_is_never_in_the_way() {
    // Real pixels, or a screen at 125% rounds the places this test compares.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let fixture = fixture();
    let target = HWND(isize::from_str_radix(&fixture.hwnd[2..], 16).unwrap() as *mut _);
    let on_target = || {
        let all = signs();
        all.clone()
            .into_iter()
            .filter(|sign| {
                // Other tests of this file use windows at the same time.
                let mut below = *sign;
                for _ in 0..4 {
                    below = unsafe { GetWindow(below, GW_HWNDNEXT) }.unwrap_or_default();
                    if below == target {
                        return true;
                    }
                    if !all.contains(&below) {
                        return false;
                    }
                }
                false
            })
            .collect::<Vec<_>>()
    };
    let cancel = CancellationToken::new();
    let steps = [step(K::Check, "Remember", Some("on"))];
    let run = desktop_run::run("sign", &fixture.hwnd, &steps, &cancel).unwrap();
    assert_eq!(run.done, 1, "{}", run.text);
    // The outline, the ring on the check box, and the cursor.
    assert!(soon(|| on_target().len() == 3), "{:?}", on_target());
    for sign in on_target() {
        let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(sign, GWL_EXSTYLE) } as u32);
        assert!(style.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE));
        assert!(!style.contains(WS_EX_TOPMOST));
        assert_ne!(unsafe { GetForegroundWindow() }, sign);
    }
    // The ring goes by itself. The outline and the cursor follow the window.
    assert!(soon(|| on_target().len() == 2));
    let place = |window: HWND| {
        let mut place = RECT::default();
        unsafe { GetWindowRect(window, &mut place) }.unwrap();
        place
    };
    let left = || {
        let mut left = on_target()
            .into_iter()
            .map(|sign| place(sign).left)
            .collect::<Vec<_>>();
        left.sort_unstable();
        left
    };
    let after = left().iter().map(|left| left + 50).collect::<Vec<_>>();
    let start = place(target);
    unsafe {
        SetWindowPos(
            target,
            None,
            start.left + 50,
            start.top + 25,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    }
    .unwrap();
    assert!(soon(|| left() == after));
    // The sign is not one of the windows an agent can use.
    assert!(!desktop_run::windows(&cancel)
        .unwrap()
        .contains("ArgentumComputerUseSign"));
    desktop_sign::finished("someone else");
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert_eq!(on_target().len(), 2);
    desktop_sign::finished("sign");
    assert!(soon(|| on_target().is_empty()));
}

/// The window behind this test has no controls. It paints its words itself.
#[test]
fn drawn_text_is_read_and_clicked_behind_other_windows() {
    let fixture = window("canvas");
    let cancel = CancellationToken::new();
    let clock = Instant::now();
    let look = desktop_run::run("test", &fixture.hwnd, &[], &cancel).unwrap();
    println!("{:?}\n{}", clock.elapsed(), look.text);
    let line = look
        .text
        .lines()
        .find(|line| line.starts_with("drawn \"New game\" at "))
        .expect("drawn text");
    let point = line.rsplit(' ').next().unwrap().to_owned();

    let steps = [
        step(K::Press, "New game", None),
        step(K::Wait, "Level one", None),
    ];
    let run = desktop_run::run("test", &fixture.hwnd, &steps, &cancel).unwrap();
    println!("{}", run.text);
    assert_eq!((run.done, &run.stopped), (2, &None));
    assert!(run.text.contains("+ drawn \"Level one\""));

    // The same place again, by its point.
    let steps = [
        step(K::Click, &point, None),
        step(K::Wait, "New game", None),
    ];
    let run = desktop_run::run("test", &fixture.hwnd, &steps, &cancel).unwrap();
    assert_eq!((run.done, &run.stopped), (2, &None), "{}", run.text);
    let outside = [step(K::Click, "9999,5", None)];
    let run = desktop_run::run("test", &fixture.hwnd, &outside, &cancel).unwrap();
    assert!(run.stopped.unwrap().contains("outside"));
    let set = [step(K::Set, "New game", Some("x"))];
    let run = desktop_run::run("test", &fixture.hwnd, &set, &cancel).unwrap();
    assert!(run.stopped.unwrap().contains("drawn text"));
}

#[test]
fn a_run_stops_at_the_first_step_that_cannot_be_done() {
    let fixture = fixture();
    let cancel = CancellationToken::new();
    for (bad, reason) in [
        (step(K::Press, "Missing", None), "no such control"),
        (step(K::Press, "Filler", None), "more than one"),
        (step(K::Set, "Secret", Some("x")), "password"),
        // The window is behind the others, and is never brought forward.
        (step(K::Keys, "", Some("Ctrl+S")), "foreground"),
    ] {
        // Each case starts with a view of its own.
        desktop_run::run("test", &fixture.hwnd, &[], &cancel).unwrap();
        let steps = [bad, step(K::Set, "Name", Some("never"))];
        let run = desktop_run::run("test", &fixture.hwnd, &steps, &cancel).unwrap();
        assert_eq!(run.done, 0, "{}", run.text);
        assert!(run.stopped.unwrap().contains(reason), "{}", run.text);
        assert!(!run.text.contains("never"));
    }
    cancel.cancel();
    assert!(desktop_run::run("test", &fixture.hwnd, &[], &cancel).is_err());
}

/// `cargo test --features desktop-control --test desktop_run -- --ignored --nocapture compare`
#[test]
#[ignore = "prints timings"]
fn compare_with_one_call_for_each_control() {
    let fixture = fixture();
    let cancel = CancellationToken::new();
    let median = |mut work: Box<dyn FnMut()>| {
        let mut times = (0..15)
            .map(|_| {
                let clock = Instant::now();
                work();
                clock.elapsed().as_secs_f64() * 1000.0
            })
            .collect::<Vec<_>>();
        times.sort_by(f64::total_cmp);
        times[7]
    };
    let window = desktop::window_by_hwnd(&fixture.hwnd, &cancel)
        .unwrap()
        .identity;
    let tree = desktop::inspect(&window, 8, 256, &cancel).unwrap();
    let view = desktop_run::run("test", &fixture.hwnd, &[], &cancel).unwrap();
    println!(
        "{} controls; result {} bytes before, {} now",
        tree.elements.len(),
        serde_json::to_string(&tree).unwrap().len(),
        view.text.len()
    );
    let save = tree
        .elements
        .iter()
        .find(|e| e.identity.name == "Filler")
        .unwrap()
        .identity
        .clone();
    let (w, c) = (window.clone(), cancel.clone());
    println!(
        "look before: {:.1} ms",
        median(Box::new(move || drop(
            desktop::inspect(&w, 8, 256, &c).unwrap()
        )))
    );
    let (h, c) = (fixture.hwnd.clone(), cancel.clone());
    println!(
        "look now: {:.1} ms",
        median(Box::new(move || drop(
            desktop_run::run("test", &h, &[], &c).unwrap()
        )))
    );
    let (w, c) = (window.clone(), cancel.clone());
    println!(
        "press and look before: {:.1} ms",
        median(Box::new(move || {
            desktop::invoke(&w, &save, &c).unwrap();
            desktop::inspect(&w, 8, 256, &c).unwrap();
        }))
    );
    let (h, c) = (fixture.hwnd.clone(), cancel.clone());
    println!(
        "press and look now: {:.1} ms",
        median(Box::new(move || {
            let run = desktop_run::run(
                "test",
                &h,
                &[step(K::Press, "button \"Filler\" #1", None)],
                &c,
            )
            .unwrap();
            assert_eq!(run.done, 1, "{}", run.text);
        }))
    );
}

#[test]
#[ignore = "the window, started by the tests"]
fn the_window_the_tests_use() {
    let Some(kind) = std::env::var_os(CHILD) else {
        return;
    };
    let canvas = kind == "canvas";
    unsafe {
        let class = w!("ArgentumDesktopRunFixture");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(if canvas { painted } else { procedure }),
            lpszClassName: class,
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class,
            w!("Desktop run fixture"),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            700,
            620,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        if !canvas {
            control(window, w!("STATIC"), w!("Name"), 0, 10, 10, 100);
            control(window, w!("EDIT"), w!(""), 1, 120, 10, 200);
            control(window, w!("STATIC"), w!("Secret"), 0, 10, 40, 100);
            control(window, w!("EDIT"), w!("hunter2"), 2, 120, 40, 200);
            control(window, w!("BUTTON"), w!("Remember"), 3, 10, 70, 200);
            control(window, w!("BUTTON"), w!("&Save..."), 4, 10, 100, 100);
            control(window, w!("STATIC"), w!("Not saved"), 5, 10, 130, 300);
            for index in 0..100 {
                control(
                    window,
                    w!("BUTTON"),
                    w!("Filler"),
                    100,
                    10 + index % 8 * 80,
                    160 + index / 8 * 30,
                    75,
                );
            }
        }
        let _ = SetWindowPos(
            window,
            Some(HWND_BOTTOM),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
        println!("\nhwnd=0x{:x}", window.0 as isize);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

unsafe fn control(
    parent: HWND,
    class: PCWSTR,
    text: PCWSTR,
    id: isize,
    x: i32,
    y: i32,
    width: i32,
) {
    let style = match id {
        1 => WS_BORDER.0,
        2 => WS_BORDER.0 | ES_PASSWORD as u32,
        3 => BS_AUTOCHECKBOX as u32,
        _ => 0,
    };
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            text,
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
            x,
            y,
            width,
            24,
            Some(parent),
            Some(HMENU(id as *mut _)),
            None,
            None,
        )
        .unwrap();
    }
}

/// Words that change with every click on them.
unsafe extern "system" fn painted(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PLAYING: AtomicBool = AtomicBool::new(false);
    let mut words = RECT {
        left: 200,
        top: 150,
        right: 420,
        bottom: 200,
    };
    unsafe {
        match message {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let screen = BeginPaint(window, &mut paint);
                let mut all = RECT::default();
                let _ = GetClientRect(window, &mut all);
                FillRect(screen, &all, HBRUSH(GetStockObject(WHITE_BRUSH).0));
                let font = CreateFontW(
                    32,
                    0,
                    0,
                    0,
                    400,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Segoe UI"),
                );
                let before = SelectObject(screen, HGDIOBJ(font.0));
                let text = if PLAYING.load(Ordering::Relaxed) {
                    "Level one"
                } else {
                    "New game"
                };
                let mut text = text.encode_utf16().collect::<Vec<_>>();
                DrawTextW(screen, &mut text, &mut words, DT_CENTER);
                SelectObject(screen, before);
                let _ = DeleteObject(HGDIOBJ(font.0));
                let _ = EndPaint(window, &paint);
            }
            WM_LBUTTONDOWN => {
                let (x, y) = ((l.0 & 0xffff) as i32, ((l.0 >> 16) & 0xffff) as i32);
                if x > words.left && x < words.right && y > words.top && y < words.bottom {
                    PLAYING.fetch_xor(true, Ordering::Relaxed);
                    let _ = InvalidateRect(Some(window), None, true);
                }
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let id = w.0 & 0xffff;
        match message {
            WM_COMMAND if id == 4 => {
                SetTimer(Some(window), 1, 120, None);
            }
            WM_TIMER => {
                let _ = KillTimer(Some(window), 1);
                let dialog = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("ArgentumDesktopRunFixture"),
                    w!("Save as"),
                    WS_POPUP | WS_CAPTION,
                    80,
                    80,
                    300,
                    120,
                    Some(window),
                    None,
                    None,
                    None,
                )
                .unwrap();
                control(dialog, w!("BUTTON"), w!("OK"), 6, 10, 10, 80);
                let _ = EnableWindow(window, false);
                let _ = ShowWindow(dialog, SW_SHOWNOACTIVATE);
            }
            WM_COMMAND if id == 6 => {
                let owner = GetWindow(window, GW_OWNER).unwrap();
                let _ = EnableWindow(owner, true);
                let mut name = [0u16; 64];
                let edit = GetDlgItem(Some(owner), 1).unwrap();
                let length = SendMessageW(
                    edit,
                    WM_GETTEXT,
                    Some(WPARAM(64)),
                    Some(LPARAM(name.as_mut_ptr() as isize)),
                )
                .0;
                let text = format!(
                    "Saved {}\0",
                    String::from_utf16_lossy(&name[..length as usize])
                );
                let text = text.encode_utf16().collect::<Vec<_>>();
                let _ = SetDlgItemTextW(owner, 5, PCWSTR(text.as_ptr()));
                let _ = DestroyWindow(window);
            }
            WM_DESTROY if GetWindow(window, GW_OWNER).is_err() => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}
