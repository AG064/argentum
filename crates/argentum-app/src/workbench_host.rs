// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The workbench actions that belong to the desktop program rather than a command:
//! installing an update and reopening in another workspace. They act on the
//! installed program, so no tool, model, or protocol client can reach them.

use std::env;
use std::path::{Path, PathBuf};

use argentum_platform::AppPaths;
use argentum_ui::{App, UiHandle};
use slint::{ComponentHandle, SharedString};

pub(crate) fn connect(
    ui: &UiHandle,
    app_paths: &AppPaths,
    runtime: &tokio::runtime::Handle,
    workspace_switch: argentum_app::WorkspaceSwitch,
) {
    connect_updates(ui, app_paths, runtime);
    ui.window().global::<App>().on_report_problem(|| {
        // A fixed github.com address; explorer hands it to the default browser.
        let url = argentum_app::issue_report_url(std::env::consts::OS);
        if let Err(error) = std::process::Command::new("explorer.exe").arg(&url).spawn() {
            tracing::warn!(%error, "could not open the issue page");
        }
    });

    connect_folder_picker(ui);
    connect_file_attach(ui);

    // Settings > Workspace and the first-start project step open a folder the
    // same way.
    let open = {
        let paths = app_paths.clone();
        let reopen_ui = ui.weak_window();
        std::rc::Rc::new(move |path: &Path| {
            let Some(window) = reopen_ui.upgrade() else {
                return;
            };
            // A run belongs to the workspace it started in, so it finishes first.
            if window.global::<App>().get_running() {
                window.set_workspace_notice(
                    "Wait for the current run to finish, then open the folder.".into(),
                );
                return;
            }
            // The app stays open: the current workspace closes cleanly and the
            // chosen one opens in the same window.
            let opened = paths.save_workspace(path).ok().and_then(|root| {
                argentum_cli::HostConfig::discover(&root)
                    .ok()
                    .map(|config| (config, argentum_ui::display_workspace_label(&root)))
            });
            match opened {
                Some((config, label)) => {
                    window.set_workspace_notice(SharedString::default());
                    window
                        .global::<App>()
                        .set_workspace_draft(SharedString::default());
                    workspace_switch.request(config, label);
                }
                None => {
                    window.set_workspace_notice("That folder cannot be opened.".into());
                }
            }
        })
    };
    {
        let open = open.clone();
        ui.window()
            .global::<App>()
            .on_open_workspace(move |path| open(Path::new(path.trim())));
    }
    let app = ui.window().global::<App>();
    app.set_default_workspace_path(
        argentum_platform::default_project_folder_path()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    let weak = ui.weak_window();
    app.on_open_default_workspace(move || match argentum_platform::default_project_folder() {
        Some(folder) => open(&folder),
        None => {
            if let Some(window) = weak.upgrade() {
                window.set_workspace_notice(
                    "That folder could not be created. Choose another folder.".into(),
                );
            }
        }
    });
}

/// Settings > Workspace > Choose folder. The picker only fills in the path
/// after the same check a typed path gets; Open and restart still saves it.
#[cfg(windows)]
fn connect_folder_picker(ui: &UiHandle) {
    use argentum_app::windows_dialogs::{pick_folder, DialogError};
    use argentum_app::workspace_choice::{
        check_picked_folder, display_path, WorkspaceChoice, PICKER_FAILED,
    };

    let app = ui.window().global::<App>();
    app.set_workspace_picker_available(true);
    let weak = ui.weak_window();
    app.on_choose_workspace_folder(move || {
        let Some(window) = weak.upgrade() else {
            return;
        };
        let app = window.global::<App>();
        let picked = match pick_folder("Choose a workspace folder") {
            Ok(path) => Some(path),
            Err(DialogError::Cancelled) => None,
            Err(DialogError::Failed) => {
                app.set_workspace_notice(PICKER_FAILED.into());
                return;
            }
        };
        match check_picked_folder(picked.as_deref()) {
            WorkspaceChoice::Cancelled => {}
            WorkspaceChoice::Ready(path) => {
                app.set_workspace_draft(display_path(&path).into());
                app.set_workspace_notice(SharedString::default());
            }
            WorkspaceChoice::Refused(reason) => app.set_workspace_notice(reason.into()),
        }
    });
}

#[cfg(not(windows))]
fn connect_folder_picker(_ui: &UiHandle) {}

/// Files reach the composer three ways: the Attach button, a drop on the
/// window, and a paste. Each is the owner's own action. The files are read and
/// pictures are prepared (turned upright, shrunk, re-encoded) here, off the UI
/// thread because that can take a moment, bounded, and checked again by the
/// runtime.
fn connect_file_attach(ui: &UiHandle) {
    connect_file_drop(ui);
    #[cfg(windows)]
    connect_file_picker(ui);
    #[cfg(not(target_os = "android"))]
    connect_paste(ui);
}

/// Puts a card for each path on the composer at once, in a "Preparing" state,
/// then reads the files in the background and swaps each card for the real
/// one, or shows why the file was left out on its card. Call on the UI thread.
fn attach_paths(weak: slint::Weak<argentum_ui::MainWindow>, paths: Vec<PathBuf>) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let jobs: Vec<(u64, PathBuf)> = paths
        .into_iter()
        .take(2 * argentum_domain::attachments::MAX_ATTACHMENTS)
        .map(|path| {
            let name = path
                .file_name()
                .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
            (argentum_ui::begin_preparing(&window, &name), path)
        })
        .collect();
    std::thread::spawn(move || {
        for (job, path) in jobs {
            let result = argentum_cli::attach_input::read_attachment_file(&path);
            let _ = weak.upgrade_in_event_loop(move |window| {
                argentum_ui::finish_preparing(&window, job, result);
            });
        }
    });
}

/// A copied picture gets its card at once, then is prepared in the background.
/// The clipboard was read on the UI thread; the decoding, shrinking and
/// encoding are not.
#[cfg(not(target_os = "android"))]
fn attach_picture(
    weak: slint::Weak<argentum_ui::MainWindow>,
    picture: argentum_cli::clipboard::Picture,
) {
    let Some(window) = weak.upgrade() else {
        return;
    };
    let job = argentum_ui::begin_preparing(&window, "pasted-image.png");
    std::thread::spawn(move || {
        let result = picture
            .prepare("pasted-image.png")
            .map(argentum_cli::attach_input::picture_attachment);
        let _ = weak.upgrade_in_event_loop(move |window| {
            argentum_ui::finish_preparing(&window, job, result);
        });
    });
}

/// Files dropped on the window join the next message. The drop events of one
/// gesture arrive one file at a time, so they are gathered for a moment.
#[cfg(not(target_os = "android"))]
fn connect_file_drop(ui: &UiHandle) {
    use slint::winit_030::{winit::event::WindowEvent, EventResult, WinitWindowAccessor};
    let dropped = std::rc::Rc::new(std::cell::RefCell::new(Vec::<PathBuf>::new()));
    let weak = ui.weak_window();
    ui.window().window().on_winit_window_event(move |_, event| {
        if let WindowEvent::DroppedFile(path) = event {
            let first = {
                let mut held = dropped.borrow_mut();
                held.push(path.clone());
                held.len() == 1
            };
            if first {
                let (dropped, weak) = (dropped.clone(), weak.clone());
                slint::Timer::single_shot(std::time::Duration::from_millis(80), move || {
                    let paths = std::mem::take(&mut *dropped.borrow_mut());
                    attach_paths(weak.clone(), paths);
                });
            }
        }
        EventResult::Propagate
    });
}

#[cfg(target_os = "android")]
fn connect_file_drop(_ui: &UiHandle) {}

#[cfg(windows)]
fn connect_file_picker(ui: &UiHandle) {
    use argentum_app::windows_dialogs::pick_files;
    let app = ui.window().global::<App>();
    app.set_file_picker_available(true);
    let weak = ui.weak_window();
    app.on_attach_files(move || {
        let Ok(paths) = pick_files("Attach files") else {
            return;
        };
        attach_paths(weak.clone(), paths);
    });
}

/// Ctrl+V (Cmd+V on a Mac) attaches copied files and pictures on Windows,
/// macOS and Linux. Only the clipboard read happens here, without starting
/// another program; text on the clipboard pastes as usual.
#[cfg(not(target_os = "android"))]
fn connect_paste(ui: &UiHandle) {
    use argentum_cli::clipboard::{read_quick, Clipboard};
    let app = ui.window().global::<App>();
    app.set_paste_available(true);
    let weak = ui.weak_window();
    app.on_paste_attachments(move || match read_quick() {
        Clipboard::Nothing => false,
        Clipboard::Files(paths) => {
            attach_paths(weak.clone(), paths);
            true
        }
        Clipboard::Picture(picture) => {
            attach_picture(weak.clone(), picture);
            true
        }
    });
}

/// The Windows Save dialog for an in-app session export. The file is written
/// only after the owner chooses where.
#[cfg(windows)]
pub(crate) fn session_export_sink() -> Option<argentum_app::session_export::SessionExportSink> {
    use argentum_app::session_export::ExportDelivery;
    use argentum_app::windows_dialogs::{save_json_file, DialogError};

    Some(Box::new(|export| {
        match save_json_file("Export session", &export.file_name) {
            Ok(path) => std::fs::write(&path, &export.json)
                .map(|()| ExportDelivery::Saved(path.display().to_string()))
                .map_err(|_| {
                    "Argentum could not write that file. Choose another place.".to_owned()
                }),
            Err(DialogError::Cancelled) => Ok(ExportDelivery::Cancelled),
            Err(DialogError::Failed) => Err("The Save dialog could not open.".to_owned()),
        }
    }))
}

#[cfg(not(windows))]
pub(crate) fn session_export_sink() -> Option<argentum_app::session_export::SessionExportSink> {
    None
}

/// Updates belong to this connector rather than the command host: they act on the
/// installed program, not a workspace, so no tool, model, or protocol client can
/// reach them. Each step starts only from a click in Settings.
fn connect_updates(ui: &UiHandle, app_paths: &AppPaths, runtime: &tokio::runtime::Handle) {
    let window = ui.window();
    let app = window.global::<App>();
    let executable = env::current_exe().ok();
    if let Some(executable) = &executable {
        argentum_update::clean_after_update(executable);
    }
    window.set_update_current(argentum_update::CURRENT_VERSION.into());
    window.set_update_install_blocker(
        executable
            .as_deref()
            .and_then(argentum_update::install_blocker)
            .unwrap_or_default()
            .into(),
    );
    let release = std::sync::Arc::new(std::sync::Mutex::new(None::<argentum_update::Release>));
    let verified = std::sync::Arc::new(std::sync::Mutex::new(None::<PathBuf>));

    {
        let weak = ui.weak_window();
        let handle = runtime.clone();
        let release = release.clone();
        app.on_update_check(move || {
            let weak = weak.clone();
            let release = release.clone();
            if let Some(window) = weak.upgrade() {
                window.set_update_state("checking".into());
                window.set_update_message(SharedString::default());
            }
            handle.spawn(async move {
                let result = argentum_update::check_latest().await;
                let _ = weak.upgrade_in_event_loop(move |window| match result {
                    Ok(found) => {
                        let has_package = found.checksum_url.is_some()
                            && env::current_exe()
                                .ok()
                                .is_some_and(|running| found.executable_for(&running).is_some());
                        if argentum_update::is_newer(&found.version, argentum_update::CURRENT_VERSION) {
                            window.set_update_state(
                                if has_package {
                                    "available"
                                } else {
                                    "error"
                                }
                                .into(),
                            );
                            window.set_update_version(found.version.clone().into());
                            window.set_update_page(found.page.clone().into());
                            window.set_update_message(
                                if has_package {
                                    SharedString::default()
                                } else {
                                    format!(
                                        "Version {} has no Windows update package. You can get it from {}.",
                                        found.version, found.page
                                    )
                                    .into()
                                },
                            );
                            argentum_ui::workbench::set_update_notes(&window, &found.notes);
                            if let Ok(mut slot) = release.lock() {
                                *slot = Some(found);
                            }
                        } else {
                            window.set_update_state("current".into());
                            window.set_update_message(
                                format!(
                                    "You have version {}. The latest published release is {}.",
                                    argentum_update::CURRENT_VERSION,
                                    found.version
                                )
                                .into(),
                            );
                        }
                    }
                    Err(error_value) => {
                        window.set_update_state("error".into());
                        window.set_update_message(error_value.to_string().into());
                    }
                });
            });
        });
    }
    {
        let weak = ui.weak_window();
        let handle = runtime.clone();
        let release = release.clone();
        let verified = verified.clone();
        let directory = app_paths.data_dir.join("updates");
        app.on_update_download(move || {
            let Some(found) = release.lock().ok().and_then(|slot| slot.clone()) else {
                return;
            };
            let Ok(running) = env::current_exe() else {
                return;
            };
            let weak = weak.clone();
            let verified = verified.clone();
            let directory = directory.clone();
            if let Some(window) = weak.upgrade() {
                window.set_update_state("downloading".into());
                window.set_update_progress(0.0);
                window.set_update_message("Downloading.".into());
            }
            handle.spawn(async move {
                let progress_ui = weak.clone();
                let mut last_percent = 0u64;
                let result = argentum_update::download_verified(
                    &found,
                    &running,
                    &directory,
                    |received, total| {
                        let Some(total) = total.filter(|total| *total > 0) else {
                            return;
                        };
                        let percent = received.saturating_mul(100) / total;
                        if percent != last_percent {
                            last_percent = percent;
                            let _ = progress_ui.upgrade_in_event_loop(move |window| {
                                window.set_update_progress(percent as f32 / 100.0);
                                window
                                    .set_update_message(format!("Downloading, {percent}%.").into());
                            });
                        }
                    },
                )
                .await;
                let _ = weak.upgrade_in_event_loop(move |window| match result {
                    Ok(path) => {
                        if let Ok(mut slot) = verified.lock() {
                            *slot = Some(path);
                        }
                        window.set_update_state("ready".into());
                        window.set_update_message("Downloaded, and the checksum matches.".into());
                    }
                    Err(error_value) => {
                        window.set_update_state("error".into());
                        window.set_update_message(error_value.to_string().into());
                    }
                });
            });
        });
    }
    {
        let weak = ui.weak_window();
        let verified = verified.clone();
        app.on_update_install(move || {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let fail = |message: String| {
                window.set_update_state("error".into());
                window.set_update_message(message.into());
            };
            let Ok(executable) = env::current_exe() else {
                return fail("Argentum could not find its own program file.".to_owned());
            };
            if let Some(reason) = argentum_update::install_blocker(&executable) {
                return fail(reason.to_owned());
            }
            let Some(path) = verified.lock().ok().and_then(|slot| slot.clone()) else {
                return fail("Download the update first.".to_owned());
            };
            window.set_update_state("installing".into());
            if let Err(error_value) = argentum_update::swap_executable(&executable, &path) {
                return fail(error_value.to_string());
            }
            match std::process::Command::new(&executable).spawn() {
                Ok(_) => {
                    let _ = slint::quit_event_loop();
                }
                Err(_) => {
                    let message = match argentum_update::restore_previous(&executable) {
                        Ok(()) => {
                            "The new version would not start, so the previous one was restored."
                                .to_owned()
                        }
                        Err(error_value) => error_value.to_string(),
                    };
                    fail(message);
                }
            }
        });
    }
}
