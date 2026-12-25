// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Pictures of the window without showing it. Only in builds with the `pictures`
//! feature: `argentum-desktop --pictures FOLDER [NAME]`.
//!
//! The window is real, so the pictures come from the same drawing code people see.
//! It is never shown, never takes the keyboard and never touches the clipboard.

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use argentum_view::{domain::UiPreferences, turn::Turn};
use gpui::{
    AppContext, AsyncApp, Bounds, Context, Pixels, Size, Window, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};

use crate::{
    icons, prepare, sample,
    shell::{Open, Shell},
    theme::Theme,
};

type Set = fn(&mut Shell, &mut Window, &mut Context<Shell>);

struct Scene {
    name: &'static str,
    preset: &'static str,
    scale: f32,
    size: (f32, f32),
    set: Set,
}

const fn scene(
    name: &'static str,
    preset: &'static str,
    scale: f32,
    size: (f32, f32),
    set: Set,
) -> Scene {
    Scene {
        name,
        preset,
        scale,
        size,
        set,
    }
}

const WIDE: (f32, f32) = (1280., 840.);

fn home(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
}

fn chat(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
}

fn first(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, _| {
        chat.list().scroll_to(gpui::ListOffset::default());
    });
}

fn question(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_question(cx);
}

fn scope(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_question(cx);
    shell.open = Some(Open::Always);
}

fn models(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.open = Some(Open::Models);
}

fn live(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_live(cx);
}

fn selected(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    first(shell, window, cx);
    shell.chat().update(cx, |chat, cx| chat.select_all(cx));
}

fn opened(shell: &mut Shell, _: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(0, cx);
    shell.chat().update(cx, |chat, cx| {
        chat.open_all(0, cx);
        chat.list().scroll_to(gpui::ListOffset::default());
    });
}

fn drawer(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_session(1, cx);
    shell.show_sidebar(true, window);
}

fn typed(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.show_home(cx);
    shell.field().update(cx, |field, cx| {
        field.write(
            "Проверь импорт и покажи ход работы.\nTäna õhtul on vaja uus versioon välja anda.\n\nKeep the old format readable, and tell me if a row is skipped.",
            window,
            cx,
        )
    });
}

const SCENES: &[Scene] = &[
    scene("home-dark", "argentum", 1., WIDE, home),
    scene("home-light", "silver", 1., WIDE, home),
    scene("chat-dark", "argentum", 1., WIDE, chat),
    scene("chat-light", "silver", 1., WIDE, chat),
    scene("answer-dark", "argentum", 1., WIDE, first),
    scene("answer-light", "silver", 1., WIDE, first),
    scene("opened-dark", "argentum", 1., (1280., 1000.), opened),
    scene("live-dark", "argentum", 1., WIDE, live),
    scene("live-light", "silver", 1., WIDE, live),
    scene("question-dark", "argentum", 1., WIDE, question),
    scene("question-light", "silver", 1., WIDE, question),
    scene("scope-dark", "argentum", 1., WIDE, scope),
    scene("models-dark", "argentum", 1., WIDE, models),
    scene("models-light", "silver", 1., WIDE, models),
    scene("typed-dark", "argentum", 1., WIDE, typed),
    scene("selected-dark", "argentum", 1., WIDE, selected),
    scene("narrow-dark", "argentum", 1., (520., 760.), chat),
    scene("drawer-dark", "argentum", 1., (520., 760.), drawer),
    scene("narrow-light", "silver", 1., (520., 760.), question),
    scene("home-125", "argentum", 1.25, (1100., 760.), home),
    scene("answer-150", "argentum", 1.5, (1100., 660.), first),
    scene("question-150", "silver", 1.5, (1100., 660.), question),
    scene("answer-200", "argentum", 2., (940., 500.), first),
    scene("live-200", "argentum", 2., (940., 500.), live),
];

pub fn asked() -> bool {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--pictures") {
        return false;
    }
    let folder = PathBuf::from(args.next().expect("a folder for the pictures"));
    let only = args.next();
    std::fs::create_dir_all(&folder).expect("the folder for the pictures");
    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            prepare(cx, &UiPreferences::default());
            cx.spawn(async move |cx| {
                if let Err(error) = take(&folder, only.as_deref(), cx).await {
                    eprintln!("{error:#}");
                }
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    true
}

fn title() -> String {
    format!("Argentum pictures {}", std::process::id())
}

fn hidden(size: Size<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            point(px(0.), px(0.)),
            size,
        ))),
        titlebar: Some(gpui::TitlebarOptions {
            title: Some(title().into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        show: false,
        focus: false,
        ..WindowOptions::default()
    }
}

async fn take(folder: &std::path::Path, only: Option<&str>, cx: &mut AsyncApp) -> gpui::Result<()> {
    let start = Instant::now();
    let window: WindowHandle<Shell> = cx
        .update(|cx| {
            cx.open_window(hidden(size(px(1280.), px(840.))), |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
            })
        })
        .await?;
    frame(window, cx)?;
    println!("first frame after {:?}", start.elapsed());
    for scene in SCENES {
        if only.is_some_and(|only| !scene.name.contains(only)) {
            continue;
        }
        cx.update(|cx| {
            let preferences = UiPreferences {
                preset: scene.preset.into(),
                ..UiPreferences::default()
            };
            cx.set_global(Theme::new(&preferences));
        });
        // Outside of an update: the window answers this message at once.
        win::scale(&title(), scene.scale, scene.size);
        window.update(cx, |shell, window, cx| {
            shell
                .field()
                .clone()
                .update(cx, |field, cx| field.take(window, cx));
            (scene.set)(shell, window, cx)
        })?;
        for pause in [30, 30, 450] {
            frame(window, cx)?;
            cx.background_executor()
                .timer(Duration::from_millis(pause))
                .await;
        }
        frame(window, cx)?;
        let picture = window.update(cx, |_, window, _| window.render_to_image())??;
        picture.save(folder.join(format!("{}.png", scene.name)))?;
        println!("{} {}x{}", scene.name, picture.width(), picture.height());
    }
    if only.is_none_or(|only| only == "speed") {
        speed(window, cx)?;
    }
    if only.is_none_or(|only| only == "tree") {
        win::ask_for_tree(&title());
        window.update(cx, question)?;
        frame(window, cx)?;
        frame(window, cx)?;
        let tree = window
            .update(cx, |_, window, _| window.debug_a11y_tree_json())?
            .unwrap_or_default();
        std::fs::write(folder.join("tree.json"), &tree)?;
        // What a screen reader must find: messages, steps, controls and the question.
        for name in [
            "Good. Show progress while it runs",
            "The insert loop is the only place",
            "Thought for 4s",
            "Changed crates/argentum-store/src/import.rs",
            "Run this command?",
            "cargo test -p argentum-store import",
            "projects",
            "No network",
            "Always allow",
            "Deny",
            "Stop",
            "Message",
            "Settings",
        ] {
            let found = if tree.contains(name) {
                "found"
            } else {
                "MISSING"
            };
            println!("screen reader: {found} {name}");
        }
    }
    println!("window shown: {}", win::shown(&title()));
    Ok(())
}

fn frame(window: WindowHandle<Shell>, cx: &mut AsyncApp) -> gpui::Result<()> {
    cx.update_window(window.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
}

/// Ten thousand messages: the time to open them, to scroll, and to add to the last.
fn speed(window: WindowHandle<Shell>, cx: &mut AsyncApp) -> gpui::Result<()> {
    let before = win::memory();
    let start = Instant::now();
    window.update(cx, |shell, _, cx| {
        shell.show_session(1, cx);
        let turns: Vec<Turn> = (0..5000).map(|_| sample::first()).collect();
        shell
            .chat()
            .update(cx, |chat, cx| chat.show(turns, "DeepSeek V4.1 Flash", cx));
    })?;
    frame(window, cx)?;
    println!("10,000 messages open in {:?}", start.elapsed());
    let mut times = Vec::new();
    for step in 0..120 {
        window.update(cx, |shell, _, cx| {
            shell.chat().update(cx, |chat, _| {
                let to = if step % 3 == 0 { px(-9000.) } else { px(-120.) };
                chat.list().scroll_by(to);
            });
        })?;
        let start = Instant::now();
        frame(window, cx)?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!(
        "a frame while scrolling: middle {:?}, slowest {:?}",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    println!(
        "memory: {} MB before, {} MB with 10,000 messages",
        before / 1_048_576,
        win::memory() / 1_048_576
    );
    Ok(())
}

/// The few system calls a hidden window needs: finding itself by its title, being
/// told another display scale, and being asked for its screen reader tree.
#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use std::{ffi::c_void, iter::once, ptr::null};

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        rest: [usize; 9],
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> *mut c_void;
        fn SendMessageW(window: *mut c_void, message: u32, w: usize, l: isize) -> isize;
        fn IsWindowVisible(window: *mut c_void) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn K32GetProcessMemoryInfo(process: *mut c_void, memory: *mut Memory, size: u32) -> i32;
    }

    fn find(title: &str) -> *mut c_void {
        let title: Vec<u16> = title.encode_utf16().chain(once(0)).collect();
        // SAFETY: the title ends with a zero and lives through the call.
        let window = unsafe { FindWindowW(null(), title.as_ptr()) };
        assert!(!window.is_null(), "the hidden window");
        window
    }

    pub fn scale(title: &str, scale: f32, (width, height): (f32, f32)) {
        const WM_DPICHANGED: u32 = 0x02E0;
        // The invisible frame around a window is part of its rectangle.
        let dpi = (96. * scale) as usize;
        let rect = Rect {
            left: 0,
            top: 0,
            right: (width * scale) as i32 + 18,
            bottom: (height * scale) as i32 + 9,
        };
        // SAFETY: our own window on this thread, with a rectangle that outlives the
        // call, as the message asks.
        unsafe {
            SendMessageW(
                find(title),
                WM_DPICHANGED,
                dpi | dpi << 16,
                &raw const rect as isize,
            );
        }
    }

    pub fn ask_for_tree(title: &str) {
        const WM_GETOBJECT: u32 = 0x003D;
        const UIA_ROOT: isize = -25;
        // SAFETY: the question a screen reader asks, to our own window.
        unsafe { SendMessageW(find(title), WM_GETOBJECT, 0, UIA_ROOT) };
    }

    pub fn shown(title: &str) -> bool {
        // SAFETY: only reads whether our own window is visible.
        unsafe { IsWindowVisible(find(title)) != 0 }
    }

    /// Private memory of this process, in bytes.
    pub fn memory() -> usize {
        let mut memory = Memory::default();
        let size = size_of::<Memory>() as u32;
        memory.size = size;
        // SAFETY: the structure has the size it names.
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut memory, size) };
        // Page file usage, the seventh of the sizes.
        memory.rest[6]
    }
}

#[cfg(not(windows))]
mod win {
    pub fn scale(_: &str, _: f32, _: (f32, f32)) {}
    pub fn ask_for_tree(_: &str) {}
    pub fn shown(_: &str) -> bool {
        false
    }
    pub fn memory() -> usize {
        0
    }
}
