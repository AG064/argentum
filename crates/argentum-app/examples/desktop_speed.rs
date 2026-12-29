// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Speed of the desktop app with a long session open. It runs the app's own
//! start (`run_native_host`: command host, event relay and the Slint window)
//! on a platform that draws with the software renderer into memory. No window
//! of the operating system is created, so nothing is shown and focus is never
//! taken. The session is made up here and stored beside the executable, never
//! in the user's app data.
//!
//! ```text
//! cargo run --release -p argentum-app --example desktop_speed -- [TURNS]
//! ```
//!
//! A turn is one prompt and one reply; the default 500 turns are 1000 messages.
//! GPU drawing and presenting a frame to a screen are not measured.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use argentum_app::{run_native_host, NativeHostOptions};
use argentum_cli::{CommandHost, HostConfig};
use argentum_domain::{
    AppCommand, AppEvent, ConversationMessage, ConversationMessageStatus, ConversationRole,
    ProviderKind, ProviderProfile, ToolResultState, ToolTrace,
};
use argentum_store::{EventScope, Store};
use argentum_ui::WeakUiHandle;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, Model, PhysicalSize};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every call is passed to the system allocator unchanged; only the
// byte count is kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        // SAFETY: the caller's contract is the system allocator's contract.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `pointer` came from `alloc` with this layout.
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;
const SCROLL_STEP: f32 = 300.0;

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: Mutex<VecDeque<Job>>,
    quit: AtomicBool,
}

struct Proxy(Arc<Queue>);

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn invoke_from_event_loop(&self, job: Job) -> Result<(), slint::EventLoopError> {
        self.0
            .jobs
            .lock()
            .map_err(|_| slint::EventLoopError::EventLoopTerminated)?
            .push_back(job);
        Ok(())
    }
}

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    queue: Arc<Queue>,
    pixels: RefCell<Vec<PremultipliedRgbaColor>>,
}

impl Screen {
    /// One turn of the event loop: posted work, timers, then a frame if
    /// anything changed. Returns whether a frame was drawn.
    fn pump(&self) -> bool {
        loop {
            let job = self.queue.jobs.lock().expect("queue").pop_front();
            match job {
                Some(job) => job(),
                None => break,
            }
        }
        slint::platform::update_timers_and_animations();
        self.window.draw_if_needed(|renderer| {
            renderer.render(&mut self.pixels.borrow_mut(), WIDTH as usize);
        })
    }

    /// Runs the loop for `time`, sleeping like a windowing loop does when
    /// nothing moves. Returns the number of frames drawn.
    fn run_for(&self, time: Duration) -> u32 {
        let end = Instant::now() + time;
        let mut frames = 0;
        while Instant::now() < end {
            frames += u32::from(self.pump());
            let wait = if self.window.has_active_animations() {
                Duration::from_millis(16)
            } else {
                slint::platform::duration_until_next_timer_update()
                    .unwrap_or(Duration::from_millis(50))
                    .min(Duration::from_millis(50))
            };
            std::thread::sleep(wait.min(end.saturating_duration_since(Instant::now())));
        }
        frames
    }

    fn scroll(&self, delta_y: f32) {
        self.window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: LogicalPosition::new(WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0),
                delta_x: 0.0,
                delta_y,
            });
    }
}

type Script = Box<dyn FnOnce(&Screen)>;

struct Headless {
    screen: Rc<Screen>,
    script: RefCell<Option<Script>>,
}

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.screen.window.clone())
    }
    /// The app calls this once its window is wired and shown. The measurements
    /// run here, and returning ends the app as closing its window would.
    fn run_event_loop(&self) -> Result<(), slint::PlatformError> {
        if let Some(script) = self.script.borrow_mut().take() {
            script(&self.screen);
        }
        Ok(())
    }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy(self.screen.queue.clone())))
    }
}

fn report(name: &str, value: f64, unit: &str) {
    println!("{name:<52} {value:>10.2} {unit}");
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn spread(name: &str, mut samples: Vec<Duration>) {
    samples.sort();
    if samples.is_empty() {
        return;
    }
    let at = |share: f64| ms(samples[((samples.len() - 1) as f64 * share).round() as usize]);
    report(&format!("{name}: median"), at(0.5), "ms");
    report(&format!("{name}: p95"), at(0.95), "ms");
    report(&format!("{name}: max"), at(1.0), "ms");
}

#[cfg(windows)]
mod process {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quota: [usize; 4],
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetProcessTimes(
            process: *mut c_void,
            created: *mut u64,
            exited: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: *mut c_void, counters: *mut Counters, size: u32)
            -> i32;
    }

    /// Processor time of every thread of this process, in seconds.
    pub fn cpu_seconds() -> Option<f64> {
        let (mut created, mut exited, mut kernel, mut user) = (0, 0, 0, 0);
        // SAFETY: the pseudo handle is always valid and each pointer is to a
        // local of the size the call writes.
        let done = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        };
        (done != 0).then(|| (kernel + user) as f64 / 1e7)
    }

    /// Working set and private bytes, in MiB.
    pub fn memory_mib() -> Option<(f64, f64)> {
        let mut counters = Counters::default();
        let size = std::mem::size_of::<Counters>() as u32;
        counters.size = size;
        // SAFETY: `counters` has the layout and size of
        // PROCESS_MEMORY_COUNTERS_EX.
        let done = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
        let mib = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
        (done != 0).then(|| (mib(counters.working_set), mib(counters.private)))
    }
}

#[cfg(not(windows))]
mod process {
    pub fn cpu_seconds() -> Option<f64> {
        None
    }
    pub fn memory_mib() -> Option<(f64, f64)> {
        None
    }
}

fn memory(when: &str) {
    report(
        &format!("memory {when}: heap"),
        LIVE.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0),
        "MiB",
    );
    match process::memory_mib() {
        Some((working, private)) => {
            report(&format!("memory {when}: working set"), working, "MiB");
            report(&format!("memory {when}: private bytes"), private, "MiB");
        }
        None => println!("memory {when}: process figures are measured on Windows only"),
    }
}

fn code_block(lines: usize) -> String {
    let mut code = String::from("```rust\n");
    for line in 0..lines {
        code.push_str(&format!(
            "    let row_{line} = insert_session(&transaction, rows.get({line}))?;\n"
        ));
    }
    code.push_str("```\n\n");
    code
}

fn reply(turn: usize) -> String {
    // Every fifth reply carries a long listing.
    let listing = code_block(if turn % 5 == 4 { 150 } else { 6 });
    format!(
        "Turn {turn}: I read the module and found where the time goes. The loop opens a \
         transaction per row, so a large import holds the write lock for **minutes**.\n\n\
         ## What I changed\n\n1. Batched the inserts.\n2. Added a `busy_timeout`.\n\n{listing}\
         | Step | Before | After |\n| --- | --- | --- |\n| Import | 94 s | 2.1 s |\n\n\
         The existing tests pass."
    )
}

fn seed(database: &Path, turns: usize, project: uuid::Uuid, session: uuid::Uuid, key: &str) {
    let store = Store::open(database).expect("store");
    let mut at = time::OffsetDateTime::now_utc() - time::Duration::days(2);
    for turn in 0..turns {
        let run = uuid::Uuid::new_v4();
        let mut message = ConversationMessage {
            id: uuid::Uuid::new_v4(),
            project_id: project,
            session_id: session,
            run_id: run,
            role: ConversationRole::User,
            status: ConversationMessageStatus::Complete,
            created_at: at,
            text: format!("Turn {turn}: why is the import slow, and can you fix it?"),
            reasoning: String::new(),
            usage: None,
            profile_id: String::new(),
            model: String::new(),
        };
        store.append_conversation_message(&message).expect("user");
        let scope = EventScope {
            workspace_key: key.to_owned(),
            project_id: project,
            session_id: Some(session),
            run_id: Some(run),
        };
        store
            .append_event_scoped(
                &scope,
                &AppEvent::ToolFinished(ToolTrace {
                    id: uuid::Uuid::new_v4(),
                    run_id: run,
                    tool_id: "read_file".into(),
                    summary: "src/store.rs: insert_session(&connection, row)?;\n".repeat(30),
                    result: ToolResultState::Succeeded,
                    duration_ms: Some(12),
                    within: None,
                }),
            )
            .expect("tool event");
        at += time::Duration::seconds(40);
        message.id = uuid::Uuid::new_v4();
        message.role = ConversationRole::Assistant;
        message.created_at = at;
        message.text = reply(turn);
        message.reasoning = "The trace shows one fsync per row. ".repeat(10);
        message.profile_id = "bench".into();
        message.model = "bench-model".into();
        store.append_conversation_message(&message).expect("reply");
        at += time::Duration::seconds(20);
    }
}

/// A new project with one provider and a long session, beside the executable.
fn prepare(turns: usize) -> Result<HostConfig, Box<dyn std::error::Error>> {
    let root = std::env::current_exe()?
        .parent()
        .ok_or("no parent folder")?
        .join("desktop-speed");
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace)?;
    let database = root.join("argentum.db");
    let mut config = HostConfig::in_memory(&workspace);
    config.database = Some(database.clone());

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut host = runtime.block_on(CommandHost::start_composed(config.clone()))?;
    runtime.block_on(host.client().dispatch(AppCommand::SaveProviderProfile {
        profile: ProviderProfile {
            id: "bench".into(),
            label: "Bench".into(),
            kind: ProviderKind::OpenAiCompatible,
            endpoint: "http://127.0.0.1:9/v1".into(),
            model: "bench-model".into(),
            selected: true,
        },
    }))?;
    let snapshot = host.local_handle().workspace_snapshot()?;
    let session = snapshot.active_session_id.ok_or("no session")?;
    host.request_shutdown()?;
    runtime.block_on(host.shutdown())?;
    let key = std::fs::canonicalize(&workspace)?
        .to_string_lossy()
        .into_owned();
    seed(&database, turns, snapshot.project.id, session, &key);
    Ok(config)
}

/// Scrolls one way until the conversation stops moving, and returns the time
/// of each step that moved it. The composer below is left out of the
/// comparison: its cursor blinks.
fn scroll_to_end(screen: &Screen, delta: f32) -> Vec<Duration> {
    let part = || -> Vec<u8> {
        let width = WIDTH as usize;
        let pixels = screen.pixels.borrow();
        (60..HEIGHT as usize - 260)
            .step_by(3)
            .flat_map(|row| {
                (width / 3..width * 2 / 3)
                    .step_by(3)
                    .map(move |x| row * width + x)
            })
            .map(|index| pixels[index].green)
            .collect()
    };
    let mut samples = Vec::new();
    let mut still = 0;
    let mut previous = part();
    let limit = Instant::now() + Duration::from_secs(600);
    while still < 12 {
        if Instant::now() > limit {
            println!("scrolling stopped at the 10 minute limit before reaching the end");
            break;
        }
        let step = Instant::now();
        screen.scroll(delta);
        screen.pump();
        samples.push(step.elapsed());
        // The rest of a 60 Hz frame, so timers run as they would.
        std::thread::sleep(Duration::from_millis(16).saturating_sub(step.elapsed()));
        screen.pump();
        let frame = part();
        still = if frame == previous { still + 1 } else { 0 };
        previous = frame;
    }
    samples.truncate(samples.len().saturating_sub(still));
    samples
}

fn measure(screen: &Screen, ui: &WeakUiHandle, started: Instant, turns: usize) {
    let ui = ui.upgrade().expect("window");
    let rows = || ui.window().get_conversation_messages().row_count();

    screen.window.request_redraw();
    screen.pump();
    report("start: first frame", ms(started.elapsed()), "ms");
    while rows() == 0 && started.elapsed() < Duration::from_secs(60) {
        std::thread::sleep(Duration::from_millis(1));
        screen.pump();
    }
    screen.pump();
    // Usable: the session is drawn and a scroll is answered with a frame.
    screen.scroll(SCROLL_STEP);
    screen.pump();
    report(
        "start: session on screen and scrolling",
        ms(started.elapsed()),
        "ms",
    );
    screen.scroll(-SCROLL_STEP * 4.0);
    screen.run_for(Duration::from_secs(3));
    report("start: rows built", rows() as f64, "rows");
    memory("with the session open");

    let (cpu, wall) = (process::cpu_seconds(), Instant::now());
    let frames = screen.run_for(Duration::from_secs(20));
    match (cpu, process::cpu_seconds()) {
        (Some(before), Some(after)) => report(
            "idle: processor use (percent of one core)",
            (after - before) / wall.elapsed().as_secs_f64() * 100.0,
            "%",
        ),
        _ => println!("idle: processor use is measured on Windows only"),
    }
    report("idle: frames drawn in 20 s", f64::from(frames), "");

    // Up through the whole history, one wheel step per frame.
    let samples = scroll_to_end(screen, SCROLL_STEP);
    report("scroll up: steps of 300 px", samples.len() as f64, "");
    spread("scroll up: frame", samples);
    let model = ui.window().get_conversation_messages();
    let oldest = model
        .row_data(0)
        .map(|row| row.text.to_string())
        .unwrap_or_default();
    report(
        "scroll up: rows in the model at the top",
        rows() as f64,
        "rows",
    );
    println!(
        "scroll up: oldest row reached is \"{}\" (of {turns} turns)",
        oldest.chars().take(24).collect::<String>()
    );
    memory("after scrolling to the top");

    // Back down over what is loaded.
    let samples = scroll_to_end(screen, -SCROLL_STEP);
    report("scroll down: steps of 300 px", samples.len() as f64, "");
    spread("scroll down: frame", samples);
    screen.run_for(Duration::from_secs(1));
    report(
        "scroll down: rows in the model at the end",
        rows() as f64,
        "rows",
    );
    memory("after scrolling back down");

    // A long reply with code, streamed: each frame is the redraw that follows
    // the chunks of the last 50 ms.
    let run_id = uuid::Uuid::new_v4();
    let mut frames = Vec::new();
    let mut streamed = 0;
    for part in 0..60 {
        let text = if part % 6 == 5 {
            code_block(40)
        } else {
            "The reply keeps coming in ordinary sentences, as models write. ".repeat(4) + "\n\n"
        };
        streamed += text.len();
        for line in text.split_inclusive('\n') {
            ui.apply_event(&AppEvent::AssistantDelta {
                run_id,
                text: line.to_owned(),
            });
        }
        // The redraw may come with the first turn of the loop or when the
        // redraw timer runs out, so both are timed and the drawn ones kept.
        for wait in [0, 55] {
            std::thread::sleep(Duration::from_millis(wait));
            let step = Instant::now();
            if screen.pump() {
                frames.push(step.elapsed());
            }
        }
    }
    report("stream: frames drawn", frames.len() as f64, "");
    report("stream: reply length", streamed as f64 / 1024.0, "KiB");
    spread("stream: frame", frames.clone());
    spread(
        "stream: frame, last third",
        frames.split_off(frames.len() * 2 / 3),
    );
    memory("after streaming");
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let turns: usize = std::env::args()
        .nth(1)
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(500);
    let config = prepare(turns)?;

    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    let screen = Rc::new(Screen {
        window,
        queue: Arc::default(),
        pixels: RefCell::new(vec![
            PremultipliedRgbaColor::default();
            (WIDTH * HEIGHT) as usize
        ]),
    });
    let handle: Rc<RefCell<Option<WeakUiHandle>>> = Rc::default();
    let started: Rc<RefCell<Instant>> = Rc::new(RefCell::new(Instant::now()));
    let (script_handle, script_started) = (handle.clone(), started.clone());
    slint::platform::set_platform(Box::new(Headless {
        screen,
        script: RefCell::new(Some(Box::new(move |screen: &Screen| {
            let ui = script_handle.borrow().clone().expect("configured window");
            measure(screen, &ui, *script_started.borrow(), turns);
        }))),
    }))
    .map_err(|error| format!("platform: {error}"))?;

    println!(
        "desktop speed: {} messages, {WIDTH}x{HEIGHT}, software renderer, no OS window",
        turns * 2
    );
    *started.borrow_mut() = Instant::now();
    run_native_host(
        Some(config),
        NativeHostOptions {
            workspace_label: "bench".into(),
            seed_profiles: Vec::new(),
            inference_foreground: None,
            session_export: None,
            workspace_switch: None,
        },
        |ui| *handle.borrow_mut() = Some(ui.weak_handle()),
    )?;
    Ok(())
}
