// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The composer's Attach button on Android. The system document picker lets the
//! owner choose files; `ArgentumFilePicker` copies each into a private cache
//! folder, and this module reads them once through the same bounded reader the
//! desktop uses, then deletes the copies.

use std::path::PathBuf;
use std::rc::Rc;

use android_activity::AndroidApp;
use argentum_ui::{App, UiHandle};
use slint::ComponentHandle;

use crate::shared_storage::with_activity;

fn request_files(app: &AndroidApp) -> bool {
    with_activity(app, |env, activity| {
        env.call_method(
            activity,
            jni::jni_str!("argentumRequestFiles"),
            jni::jni_sig!("()Z"),
            &[],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// The picker's result: `None` while nothing is waiting, `Some(vec![])` for a
/// cancelled pick, otherwise the copied files.
fn take_picked_files(app: &AndroidApp) -> Option<Vec<PathBuf>> {
    let text = with_activity(app, |env, activity| {
        let object = env
            .call_method(
                activity,
                jni::jni_str!("argentumTakePickedFiles"),
                jni::jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        if object.is_null() {
            return Ok(None);
        }
        let string = env.cast_local::<jni::objects::JString>(object)?;
        Ok(Some(string.try_to_string(env)?))
    })
    .flatten()?;
    Some(argentum_app::parse_picked_files(&text))
}

/// Shows the Attach button and attaches what the owner picks.
pub(crate) fn connect(ui: &UiHandle, app: AndroidApp) {
    let state = ui.window().global::<App>();
    state.set_file_picker_available(true);
    let weak = ui.weak_window();
    // The result arrives after the picker closes, so it is looked for on a
    // short timer that runs only while a pick is open.
    let timer = Rc::new(slint::Timer::default());
    state.on_attach_files(move || {
        if !request_files(&app) {
            if let Some(window) = weak.upgrade() {
                window
                    .global::<App>()
                    .set_attachment_notice("The file picker could not open.".into());
            }
            return;
        }
        let (app, weak, held) = (app.clone(), weak.clone(), timer.clone());
        timer.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(250),
            move || {
                let Some(paths) = take_picked_files(&app) else {
                    return;
                };
                held.stop();
                let weak = weak.clone();
                // The copies are read and removed off the UI thread.
                std::thread::spawn(move || {
                    let read = argentum_app::read_file_attachments(&paths);
                    remove_copies(&paths);
                    let _ = weak.upgrade_in_event_loop(move |window| {
                        argentum_ui::add_pending_files(&window, read.files);
                        if !read.notice.is_empty() {
                            let state = window.global::<App>();
                            if state.get_attachment_notice().is_empty() {
                                state.set_attachment_notice(read.notice.into());
                            }
                        }
                    });
                });
            },
        );
    });
}

/// Deletes the picker's copies and the numbered folders that held them.
fn remove_copies(paths: &[PathBuf]) {
    for path in paths {
        let _ = std::fs::remove_file(path);
        if let Some(folder) = path
            .parent()
            .filter(|folder| argentum_app::is_picker_copy_slot(folder))
        {
            let _ = std::fs::remove_dir(folder);
        }
    }
}
