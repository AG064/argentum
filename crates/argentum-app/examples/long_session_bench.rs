// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Times a long synthetic session: startup, history loading, request building,
//! drawing and layout, streaming and memory. It renders with the software
//! renderer into a buffer, so no window is ever created. All data is made up
//! here and written to a temporary folder next to the build output.
//!
//! This is an internal check for regressions, not a public harness benchmark.
//!
//! ```text
//! cargo run --release -p argentum-app --example long_session_bench -- [TURNS]
//! ```

use std::alloc::{GlobalAlloc, Layout, System};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use argentum_cli::{CommandHost, HostConfig};
use argentum_domain::{
    AppCommand, AppEvent, ConversationMessage, ConversationMessageStatus, ConversationRole,
    ProviderKind, ProviderProfile, ToolResultState, ToolTrace,
};
use argentum_store::{EventScope, Store};
use argentum_ui::UiHandle;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};

/// Heap bytes in use, counted by the allocator, so the figure does not depend
/// on how the system reports process memory.
struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static ALLOCATED: AtomicU64 = AtomicU64::new(0);

// SAFETY: every call is passed to the system allocator unchanged; only the
// byte counts are kept beside it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.fetch_add(layout.size(), Ordering::Relaxed);
        ALLOCATED.fetch_add(layout.size() as u64, Ordering::Relaxed);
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

static CLOCK_MS: AtomicU64 = AtomicU64::new(0);

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
    fn duration_since_start(&self) -> Duration {
        Duration::from_millis(CLOCK_MS.load(Ordering::Relaxed))
    }
}

fn advance(milliseconds: u64) {
    CLOCK_MS.fetch_add(milliseconds, Ordering::Relaxed);
    slint::platform::update_timers_and_animations();
}

const WIDTH: u32 = 1440;
const HEIGHT: u32 = 900;

struct Screen {
    window: Rc<MinimalSoftwareWindow>,
    pixels: Vec<PremultipliedRgbaColor>,
}

impl Screen {
    /// Draws a frame if anything changed, and returns how long it took.
    fn draw(&mut self) -> Duration {
        slint::platform::update_timers_and_animations();
        let started = Instant::now();
        let pixels = &mut self.pixels;
        self.window.draw_if_needed(|renderer| {
            renderer.render(pixels, WIDTH as usize);
        });
        started.elapsed()
    }

    fn redraw(&mut self) -> Duration {
        self.window.request_redraw();
        self.draw()
    }
}

fn reply(turn: usize) -> String {
    format!(
        "Turn {turn}: I read the module and found where the time goes. The loop opens a \
         transaction per row, so a large import holds the write lock for **minutes**.\n\n\
         ## What I changed\n\n1. Batched the inserts.\n2. Added a `busy_timeout`.\n3. Kept the \
         public API the same.\n\n```rust\nlet tx = connection.transaction()?;\nfor row in rows {{\n    \
         insert_session(&tx, &row)?;\n}}\ntx.commit()?;\n```\n\n| Step | Before | After |\n\
         | --- | --- | --- |\n| Import | 94 s | 2.1 s |\n| Lookup | 3 ms | 3 ms |\n\n\
         The existing tests pass. {}",
        "A few more sentences of ordinary prose follow, as models usually write them. ".repeat(6)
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
        for call in 0..3 {
            let output = format!("src/store.rs:{call}: insert_session(&connection, row)?;\n");
            store
                .append_event_scoped(
                    &scope,
                    &AppEvent::ToolFinished(ToolTrace {
                        id: uuid::Uuid::new_v4(),
                        run_id: run,
                        tool_id: "read_file".into(),
                        summary: output.repeat(30),
                        result: ToolResultState::Succeeded,
                        duration_ms: Some(12),
                        within: None,
                    }),
                )
                .expect("tool event");
        }
        at += time::Duration::seconds(40);
        message.id = uuid::Uuid::new_v4();
        message.role = ConversationRole::Assistant;
        message.created_at = at;
        message.text = reply(turn);
        message.reasoning = "The trace shows one fsync per row. ".repeat(20);
        message.profile_id = "bench".into();
        message.model = "bench-model".into();
        store.append_conversation_message(&message).expect("reply");
        at += time::Duration::seconds(20);
    }
}

fn median(mut samples: Vec<Duration>) -> f64 {
    samples.sort();
    samples[samples.len() / 2].as_secs_f64() * 1000.0
}

fn timed<T>(times: usize, mut work: impl FnMut() -> T) -> f64 {
    median(
        (0..times)
            .map(|_| {
                let started = Instant::now();
                std::hint::black_box(work());
                started.elapsed()
            })
            .collect(),
    )
}

fn report(name: &str, value: f64, unit: &str) {
    println!("{name:<44} {value:>10.2} {unit}");
}

fn heap_mib() -> f64 {
    LIVE.load(Ordering::Relaxed) as f64 / (1024.0 * 1024.0)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let turns: usize = std::env::args()
        .nth(1)
        .map(|value| value.parse())
        .transpose()?
        .unwrap_or(300);
    // Beside the executable, which is inside the build folder.
    let root = std::env::current_exe()?
        .parent()
        .ok_or("no parent folder")?
        .join("long-session-bench");
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace)?;
    let database = root.join("argentum.db");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let mut config = HostConfig::in_memory(&workspace);
    config.database = Some(database.clone());

    // Create the project, its session and a provider, then fill the session.
    let (project, session) = {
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
        host.local_handle()
            .declare_model_budget("bench", [1_000_000, 900_000, 100_000, 8_000, 1_024])?;
        let snapshot = host.local_handle().workspace_snapshot()?;
        let session = snapshot.active_session_id.ok_or("no session")?;
        host.request_shutdown()?;
        runtime.block_on(host.shutdown())?;
        (snapshot.project.id, session)
    };
    let workspace_key = std::fs::canonicalize(&workspace)?
        .to_string_lossy()
        .into_owned();
    seed(&database, turns, project, session, &workspace_key);

    let window = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone())))
        .map_err(|error| format!("platform: {error}"))?;
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    let mut screen = Screen {
        window: window.clone(),
        pixels: vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize],
    };

    println!("long session benchmark: {turns} turns, {WIDTH}x{HEIGHT}, software renderer");

    report(
        "startup: open store (schema check)",
        timed(5, || Store::open(&database).expect("store")),
        "ms",
    );

    // Startup, in the order the app does it.
    let heap_before = heap_mib();
    let started = Instant::now();
    let ui = UiHandle::new()?;
    report("startup: build the window", ms(started), "ms");
    ui.show()?;
    let step = Instant::now();
    screen.draw();
    report("startup: first frame, empty", ms(step), "ms");
    let step = Instant::now();
    let mut host = runtime.block_on(CommandHost::start_composed(config.clone()))?;
    report("startup: start command host", ms(step), "ms");
    let mut events = host.subscribe();
    let observer = host.lifecycle_observer();
    let step = Instant::now();
    observer.publish_ui_state()?;
    report("startup: publish interface state", ms(step), "ms");
    let mut conversation = None;
    let step = Instant::now();
    while let Ok(event) = events.try_recv() {
        ui.apply_event(&event);
        if let AppEvent::ConversationSnapshotLoaded(snapshot) = event {
            conversation = Some(snapshot);
        }
    }
    report("startup: apply state to the interface", ms(step), "ms");
    let step = Instant::now();
    screen.redraw();
    report("startup: first frame with the session", ms(step), "ms");
    report("startup: total to the session on screen", ms(started), "ms");
    let conversation = conversation.ok_or("no conversation snapshot")?;
    let rows = ui.window().get_conversation_messages().row_count();
    report(
        "history: rows in the conversation model",
        rows as f64,
        "rows",
    );
    report(
        "memory: heap with the session shown",
        heap_mib() - heap_before,
        "MiB",
    );

    // History loading.
    let store = Store::open(&database)?;
    report(
        "history: load the conversation from disk",
        timed(15, || {
            store
                .conversation_snapshot(project, session)
                .expect("snapshot")
        }),
        "ms",
    );
    report(
        "history: apply it to the interface",
        timed(5, || {
            ui.apply_event(&AppEvent::ConversationSnapshotLoaded(conversation.clone()));
        }),
        "ms",
    );

    // Request building.
    let local = host.local_handle();
    let preview = local.context_preview(session)?;
    if let Some(error) = &preview.accounting_error {
        println!("request accounting not available: {error}");
    }
    report(
        "request: build and count the next request",
        timed(7, || local.context_preview(session).expect("preview")),
        "ms",
    );

    // Drawing and layout.
    for _ in 0..20 {
        advance(50);
        screen.draw();
    }
    report(
        "draw: full frame, nothing changed",
        median((0..15).map(|_| screen.redraw()).collect()),
        "ms",
    );
    let at = LogicalPosition::new(WIDTH as f32 / 2.0, HEIGHT as f32 / 2.0);
    let scrolls = (0..30)
        .map(|index| {
            let delta = if index < 15 { 120.0 } else { -120.0 };
            let started = Instant::now();
            window.dispatch_event(WindowEvent::PointerScrolled {
                position: at,
                delta_x: 0.0,
                delta_y: delta,
            });
            advance(16);
            screen.draw();
            started.elapsed()
        })
        .collect();
    report("draw: one scroll step", median(scrolls), "ms");
    let resizes = (0..8)
        .map(|index| {
            let width = if index % 2 == 0 { WIDTH - 200 } else { WIDTH };
            let started = Instant::now();
            window.set_size(PhysicalSize::new(width, HEIGHT));
            screen.draw();
            started.elapsed()
        })
        .collect();
    report("layout: frame after a width change", median(resizes), "ms");

    // Idle: nothing should be left running once the session is on screen.
    for _ in 0..40 {
        advance(100);
        screen.draw();
    }
    report(
        "idle: animations still running (1 = yes)",
        f64::from(u8::from(window.window().has_active_animations())),
        "",
    );

    // Scrolling up through the loaded messages adds earlier pages. The view must
    // move by what was scrolled and no more when a page arrives.
    let before_scroll = ui.window().get_conversation_messages().row_count();
    let mut worst_jump = 0i64;
    let mut pages = 0u32;
    let mut slowest = Duration::ZERO;
    for _ in 0..3000 {
        let frame = screen.pixels.clone();
        let rows = ui.window().get_conversation_messages().row_count();
        let started = Instant::now();
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: at,
            delta_x: 0.0,
            delta_y: 100.0,
        });
        for _ in 0..3 {
            advance(100);
            screen.draw();
        }
        let took = started.elapsed();
        if ui.window().get_conversation_messages().row_count() != rows {
            pages += 1;
            slowest = slowest.max(took);
            worst_jump = worst_jump.max((shift(&frame, &screen.pixels) - 100).abs());
        }
        let all_shown = !ui
            .window()
            .global::<argentum_ui::App>()
            .get_has_earlier_messages();
        if all_shown && ui.window().get_conversation_messages().row_count() == rows {
            break;
        }
    }
    report("paging: rows shown at first", before_scroll as f64, "rows");
    report(
        "paging: rows after scrolling up",
        ui.window().get_conversation_messages().row_count() as f64,
        "rows",
    );
    report("paging: pages added", f64::from(pages), "");
    report(
        "paging: slowest scroll step adding a page",
        slowest.as_secs_f64() * 1000.0,
        "ms",
    );
    report("paging: largest unexpected jump", worst_jump as f64, "px");
    let before_disk = ui.window().get_conversation_messages().row_count();
    // The same snapshot again, which keeps the rows shown, for the streaming
    // figures.
    ui.apply_event(&AppEvent::ConversationSnapshotLoaded(conversation.clone()));

    // Streaming a long reply: chunks arrive, and the screen redraws every 50 ms.
    let run_id = conversation.messages.last().ok_or("no messages")?.run_id;
    let chunk = "The reply keeps coming in short pieces. ";
    let paragraph = format!("{chunk}{chunk}{chunk}\n\n");
    let mut apply = Vec::new();
    let mut redraw = Vec::new();
    let mut allocated = 0u64;
    for index in 0..1600 {
        let text = if index % 8 == 7 {
            paragraph.clone()
        } else {
            chunk.to_owned()
        };
        let before = ALLOCATED.load(Ordering::Relaxed);
        let started = Instant::now();
        ui.apply_event(&AppEvent::AssistantDelta { run_id, text });
        apply.push(started.elapsed());
        allocated += ALLOCATED.load(Ordering::Relaxed) - before;
        if index % 8 == 7 {
            let started = Instant::now();
            advance(60);
            screen.draw();
            redraw.push(started.elapsed());
        }
    }
    let total: Duration = apply.iter().sum();
    report(
        "stream: add 1600 chunks, total",
        total.as_secs_f64() * 1000.0,
        "ms",
    );
    report(
        "stream: heap allocated per chunk",
        allocated as f64 / 1600.0 / 1024.0,
        "KiB",
    );
    let late = redraw.split_off(redraw.len() - 20);
    report(
        "stream: redraw near the end of the reply",
        median(late),
        "ms",
    );
    report(
        "memory: heap after streaming",
        heap_mib() - heap_before,
        "MiB",
    );

    // Pages older than the newest 200 messages are read from disk. The view
    // must hold still across those too.
    let history = host.local_handle();
    ui.set_history_loader(move |session, before| {
        history.conversation_page_before(session, before).ok()
    });
    ui.apply_event(&AppEvent::ConversationSnapshotLoaded(conversation.clone()));
    for _ in 0..20 {
        advance(50);
        screen.draw();
    }
    let mut worst_jump = 0i64;
    for _ in 0..12000 {
        let frame = screen.pixels.clone();
        let rows = ui.window().get_conversation_messages().row_count();
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: at,
            delta_x: 0.0,
            delta_y: 100.0,
        });
        for _ in 0..3 {
            advance(100);
            screen.draw();
        }
        let grew = ui.window().get_conversation_messages().row_count() != rows;
        if grew && rows >= before_disk {
            worst_jump = worst_jump.max((shift(&frame, &screen.pixels) - 100).abs());
        }
        let more = ui
            .window()
            .global::<argentum_ui::App>()
            .get_has_earlier_messages();
        if !more && !grew {
            break;
        }
    }
    report(
        "disk paging: rows after scrolling to the start",
        ui.window().get_conversation_messages().row_count() as f64,
        "rows",
    );
    report(
        "disk paging: largest unexpected jump",
        worst_jump as f64,
        "px",
    );

    // Back down again: newer pages return and older ones are dropped.
    let app = ui.window().global::<argentum_ui::App>();
    let mut worst_jump = 0i64;
    for _ in 0..12000 {
        let frame = screen.pixels.clone();
        let page_before = app.get_has_later_messages();
        window.dispatch_event(WindowEvent::PointerScrolled {
            position: at,
            delta_x: 0.0,
            delta_y: -100.0,
        });
        for _ in 0..3 {
            advance(100);
            screen.draw();
        }
        if !page_before {
            break;
        }
        worst_jump = worst_jump.max((shift(&frame, &screen.pixels) + 100).abs());
    }
    report(
        "disk paging: rows after scrolling back down",
        ui.window().get_conversation_messages().row_count() as f64,
        "rows",
    );
    report(
        "disk paging: largest unexpected jump going down",
        worst_jump as f64,
        "px",
    );

    host.request_shutdown()?;
    runtime.block_on(host.shutdown())?;
    drop(ui);
    let _ = std::fs::remove_dir_all(&root);
    Ok(())
}

/// How far down the middle of the picture moved between two frames, in pixels.
fn shift(before: &[PremultipliedRgbaColor], after: &[PremultipliedRgbaColor]) -> i64 {
    let width = WIDTH as usize;
    let columns = width / 3..width * 2 / 3;
    let band = 200..HEIGHT as i64 - 350;
    let difference = |offset: i64| -> u64 {
        band.clone()
            .map(|row| {
                let from = row as usize * width;
                let to = (row + offset) as usize * width;
                columns
                    .clone()
                    .map(|x| u64::from(before[from + x].green.abs_diff(after[to + x].green)))
                    .sum::<u64>()
            })
            .sum()
    };
    (-180..=300)
        .min_by_key(|offset| difference(*offset))
        .unwrap_or(0)
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}
