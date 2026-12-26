// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Session export from inside the app. The platform asks the owner where the file goes:
//! a Save dialog on Windows, the share sheet on Android.

use argentum_platform::SecretStore;

pub use argentum_cli::session_export::*;

/// What the platform did with an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportDelivery {
    /// Written where the owner chose. The text says where.
    Saved(String),
    /// Handed to the system share sheet, where the owner picks a destination.
    Shared,
    /// The owner closed the dialog. Nothing was written.
    Cancelled,
}

/// The platform step that asks the owner where an export goes. It runs on the
/// UI thread. An error is shown to the owner as is.
pub type SessionExportSink = Box<dyn Fn(&SessionExport) -> Result<ExportDelivery, String>>;

/// Connects the Export actions in the interface to `sink`.
pub fn connect(
    ui: &argentum_ui::UiHandle,
    database: Option<std::path::PathBuf>,
    secrets: std::sync::Arc<dyn SecretStore>,
    sink: SessionExportSink,
) {
    use slint::ComponentHandle;

    let app = ui.window().global::<argentum_ui::App>();
    app.set_session_export_available(true);
    let weak = ui.weak_window();
    let sink = std::rc::Rc::new(sink);
    app.on_export_session(move |session_id| {
        let Some(window) = weak.upgrade() else {
            return;
        };
        // Reading a long session and removing keys from it happens off the
        // interface thread. The destination is then chosen on it.
        let (done, read) = tokio::sync::oneshot::channel();
        let (database, secrets) = (database.clone(), secrets.clone());
        std::thread::spawn(move || {
            let _ = done.send(export_session(
                database.as_deref(),
                secrets.as_ref(),
                &session_id,
            ));
        });
        let (weak, sink) = (window.as_weak(), sink.clone());
        let started = slint::spawn_local(async move {
            let result = match read.await {
                Ok(result) => result,
                Err(_) => Err(SessionExportError::Read),
            };
            if let Some(window) = weak.upgrade() {
                finish_export(&window, sink.as_ref(), result);
            }
        });
        if started.is_err() {
            finish_export(
                &window,
                &|_| Ok(ExportDelivery::Cancelled),
                Err(SessionExportError::Read),
            );
        }
    });
}

fn finish_export(
    window: &argentum_ui::MainWindow,
    sink: &dyn Fn(&SessionExport) -> Result<ExportDelivery, String>,
    result: Result<SessionExport, SessionExportError>,
) {
    use slint::ComponentHandle;

    let app = window.global::<argentum_ui::App>();
    let result = result
        .map_err(|error| error.to_string())
        .and_then(|export| sink(&export));
    let (notice, failed) = match result {
        Ok(ExportDelivery::Saved(location)) => (format!("Saved to {location}."), false),
        Ok(ExportDelivery::Shared) => (
            "Choose where to send the export. It stays on this device until you do.".to_owned(),
            false,
        ),
        Ok(ExportDelivery::Cancelled) => (String::new(), false),
        Err(message) => (message, true),
    };
    app.set_session_export_failed(failed);
    app.set_session_export_notice(notice.into());
}
