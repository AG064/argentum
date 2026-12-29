// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A row opened by the reader is still open after it is dropped from the
//! conversation and built again. Runs on a platform that draws into memory.

use std::rc::Rc;
use std::time::Duration;

use argentum_domain::{
    AppEvent, ConversationMessage, ConversationMessageStatus, ConversationRole,
    ConversationSnapshot, MessageId, ProjectId, RunId, SessionId,
};
use argentum_ui::{App, Mods, UiHandle};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};

const WIDTH: u32 = 1200;
const HEIGHT: u32 = 900;

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn draw(window: &MinimalSoftwareWindow) {
    let mut pixels = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
    for _ in 0..3 {
        slint::platform::update_timers_and_animations();
        window.request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut pixels, WIDTH as usize);
        });
    }
}

/// The conversation above the composer once it has come to rest, with the
/// pointer away so that nothing is drawn as hovered.
fn picture(window: &MinimalSoftwareWindow) -> Vec<[u8; 3]> {
    window.dispatch_event(WindowEvent::PointerExited);
    for _ in 0..8 {
        std::thread::sleep(Duration::from_millis(100));
        draw(window);
    }
    let mut pixels = vec![PremultipliedRgbaColor::default(); (WIDTH * HEIGHT) as usize];
    window.request_redraw();
    window.draw_if_needed(|renderer| {
        renderer.render(&mut pixels, WIDTH as usize);
    });
    pixels
        .chunks(WIDTH as usize)
        .take(HEIGHT as usize - 120)
        .skip(60)
        .flat_map(|row| row[..WIDTH as usize - 20].to_vec())
        .map(|pixel| [pixel.red, pixel.green, pixel.blue])
        .collect()
}

fn click(window: &MinimalSoftwareWindow, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    draw(window);
}

#[test]
fn an_opened_row_stays_open_after_being_dropped_and_rebuilt() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("platform");
    let ui = UiHandle::new().expect("window");
    ui.window().show().expect("show");
    window.set_size(PhysicalSize::new(WIDTH, HEIGHT));

    let project_id = ProjectId::new_v4();
    let session_id = SessionId::new_v4();
    let messages = (0..300)
        .map(|index| ConversationMessage {
            id: MessageId::new_v4(),
            project_id,
            session_id,
            run_id: RunId::new_v4(),
            role: if index == 299 {
                ConversationRole::Assistant
            } else {
                ConversationRole::User
            },
            text: format!("message {index}"),
            reasoning: if index == 299 {
                "thinking it over".into()
            } else {
                String::new()
            },
            usage: None,
            profile_id: String::new(),
            model: String::new(),
            status: ConversationMessageStatus::Complete,
            created_at: time::OffsetDateTime::UNIX_EPOCH,
        })
        .collect::<Vec<_>>();
    // The optional part that shows a reply's thinking.
    ui.window().global::<Mods>().set_reasoning(true);
    let id = messages[299].id.to_string();
    let run = messages[299].run_id;
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    ui.apply_event(&AppEvent::ConversationSnapshotLoaded(
        ConversationSnapshot {
            left_out: Vec::new(),
            plan: None,
            taken_back: None,
            recap: None,
            undos: Vec::new(),
            continues: None,
            compactions: Vec::new(),
            project_id,
            session_id,
            has_older: false,
            messages,
            tool_traces: Vec::new(),
            steering: Vec::new(),
            attachments: Vec::new(),
            usage_totals: Vec::new(),
        },
    ));
    draw(&window);

    let closed = picture(&window);

    let app = ui.window().global::<App>();
    let keys = [format!("{run}/work")];
    let opened = || {
        keys.iter()
            .find(|key| app.invoke_row_open(key.as_str().into()))
    };
    // Click down the left edge of the column until the disclosure of the last
    // reply opens. From above, so no click lands on the reply's text first and
    // leaves a selection, which a rebuilt row does not keep.
    (HEIGHT / 3..HEIGHT - 120)
        .step_by(8)
        .map(|y| LogicalPosition::new(240.0, y as f32))
        .find(|spot| {
            click(&window, *spot);
            opened().is_some()
        })
        .expect("a disclosure to open");
    let key = opened().expect("opened").clone();
    let open = picture(&window);
    assert!(open != closed, "opening shows the work evidence");

    let held = || {
        let rows = ui.window().get_conversation_messages();
        (0..rows.row_count()).any(|row| rows.row_data(row).is_some_and(|row| row.id == id.as_str()))
    };
    for _ in 0..10 {
        app.invoke_load_earlier_messages();
        app.invoke_drop_newest_messages();
    }
    assert!(!held(), "the row was dropped");
    picture(&window);
    app.invoke_show_latest_messages();
    assert!(held(), "the row is back");
    assert!(app.invoke_row_open(key.as_str().into()));
    let back = picture(&window);
    assert!(back == open, "the row came back as it was left");

    // The second delta is still queued when another task is accepted. Even
    // after the old redraw timer fires it must not repopulate the new turn.
    ui.apply_event(&AppEvent::AssistantReasoningDelta {
        run_id: run,
        text: "previous evidence".into(),
    });
    ui.apply_event(&AppEvent::AssistantReasoningDelta {
        run_id: run,
        text: " queued tail".into(),
    });
    ui.apply_event(&AppEvent::TaskAccepted(argentum_domain::Task {
        id: argentum_domain::TaskId::new_v4(),
        session_id,
        prompt: "Next turn".into(),
        lifecycle: argentum_domain::TaskLifecycle::Queued,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
    }));
    std::thread::sleep(Duration::from_millis(150));
    slint::platform::update_timers_and_animations();
    assert_eq!(ui.window().get_user_prompt(), "Next turn");
    assert_eq!(ui.window().get_current_reasoning(), "");
    assert_eq!(app.get_live_segments().row_count(), 0);
    assert_eq!(app.get_live_changes().row_count(), 0);
    assert_eq!(app.get_live_final().row_count(), 0);
}
