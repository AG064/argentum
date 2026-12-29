// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The marketplace's opt-in speed report.
//!
//! "Measure speed" times one fixed prompt on the local model that is already
//! running, on this computer. Argentum then shows the exact report it would
//! share: repository, quantization, GPU model, RAM size and tokens per second,
//! nothing else. "Open report on GitHub" opens a prefilled issue in the
//! owner's browser, where they submit it or close it. Argentum never sends the
//! report itself, and nothing is measured or shown without a button press.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use argentum_cli::{speed::report_for, LocalCommandHandle};
use argentum_platform::HardwareInfo;
use argentum_providers::LocalSpeedMeasurement;
use argentum_ui::{App, UiHandle};
use argentum_update::speeds::{SpeedReport, REPORT_ISSUE_URL};
use slint::ComponentHandle;
use tokio_util::sync::CancellationToken;

pub(crate) struct Context {
    pub(crate) local: LocalCommandHandle,
    pub(crate) runtime: tokio::runtime::Handle,
    pub(crate) models_dir: Arc<PathBuf>,
    pub(crate) hardware: HardwareInfo,
}

/// The text shown before anything can be shared: the exact data, and that
/// nothing has been sent.
pub(crate) fn report_text(
    measurement: &LocalSpeedMeasurement,
    report: &Result<SpeedReport, String>,
) -> String {
    let measured = format!(
        "Measured on this computer: {:.1} tokens per second ({} tokens in {:.1} s) for {} at a {}-token context. Nothing has been sent.",
        measurement.tokens_per_second,
        measurement.output_tokens,
        measurement.generation_seconds,
        measurement.model,
        measurement.context_tokens
    );
    match report {
        Ok(report) => format!(
            "{measured}\n\nIf you choose to share it, this is the whole report:\n\n{}\n\n\"Open report on GitHub\" opens a prefilled issue in your browser. You submit it there, or close it. Argentum does not send it.",
            report.entry_json()
        ),
        Err(reason) => format!("{measured}\n\n{reason}"),
    }
}

#[derive(Default)]
struct Shared {
    report: Option<SpeedReport>,
    busy: Option<CancellationToken>,
}

pub(crate) fn connect(ui: &UiHandle, context: Context) {
    let app = ui.window().global::<App>();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let context = Arc::new(context);
    {
        let weak = ui.weak_window();
        let shared = shared.clone();
        let context = context.clone();
        app.on_market_measure(move || {
            let Some(window) = weak.upgrade() else { return };
            let Ok(mut state) = shared.lock() else { return };
            if let Some(cancel) = state.busy.take() {
                cancel.cancel();
                window.global::<App>().set_market_report_state("".into());
                return;
            }
            let cancel = CancellationToken::new();
            state.busy = Some(cancel.clone());
            state.report = None;
            drop(state);
            let app = window.global::<App>();
            app.set_market_report_state("measuring".into());
            app.set_market_report_text(
                "Measuring the running local model with one fixed prompt. This runs only on this computer.".into(),
            );
            let weak = weak.clone();
            let shared = shared.clone();
            let context = context.clone();
            context.runtime.clone().spawn(async move {
                let result = context.local.measure_local_speed(cancel.clone()).await;
                let cancelled = cancel.is_cancelled();
                let (text, report) = match result {
                    Ok(measurement) => {
                        let report = report_for(&measurement, &context.models_dir, &context.hardware);
                        (report_text(&measurement, &report), report.ok())
                    }
                    Err(_) => (
                        "No local model is running. Choose llama.cpp in Providers, start a model and approve it, then measure again.".to_owned(),
                        None,
                    ),
                };
                let ready = report.is_some();
                if let Ok(mut state) = shared.lock() {
                    state.busy = None;
                    state.report = report;
                }
                if cancelled {
                    return;
                }
                let _ = weak.upgrade_in_event_loop(move |window| {
                    let app = window.global::<App>();
                    app.set_market_report_state(if ready { "ready" } else { "shown" }.into());
                    app.set_market_report_text(text.into());
                });
            });
        });
    }
    {
        let weak = ui.weak_window();
        let shared = shared.clone();
        app.on_market_open_report(move || {
            let Some(window) = weak.upgrade() else { return };
            let Some(report) = shared.lock().ok().and_then(|state| state.report.clone()) else {
                return;
            };
            let app = window.global::<App>();
            if open_in_browser(&report.issue_url()) {
                app.set_market_report_text(
                    "The prefilled issue is open in your browser. Submit it there if you want to share it. Argentum sent nothing."
                        .into(),
                );
                app.set_market_report_state("shown".into());
            } else {
                app.set_market_report_text(
                    format!(
                        "The browser could not be opened. To share the report, open {REPORT_ISSUE_URL} and paste:\n\n{}",
                        report.entry_json()
                    )
                    .into(),
                );
            }
        });
    }
    {
        let weak = ui.weak_window();
        app.on_market_close_report(move || {
            let Some(window) = weak.upgrade() else { return };
            if let Ok(mut state) = shared.lock() {
                state.report = None;
            }
            let app = window.global::<App>();
            app.set_market_report_state("".into());
            app.set_market_report_text("".into());
        });
    }
}

/// Open the project's own new-issue page in the default browser. Any other
/// address is refused.
fn open_in_browser(url: &str) -> bool {
    if !url.starts_with(&format!("{REPORT_ISSUE_URL}?")) {
        return false;
    }
    #[cfg(windows)]
    {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let operation = HSTRING::from("open");
        let target = HSTRING::from(url);
        // SAFETY: both strings are NUL-terminated and live across the call.
        // ShellExecuteW opens the https address with the default browser.
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(target.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        result.0 as isize > 32
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measurement(model: &str) -> LocalSpeedMeasurement {
        LocalSpeedMeasurement {
            model: model.into(),
            context_tokens: 16384,
            prompt_tokens: 20,
            output_tokens: 128,
            generation_seconds: 3.2,
            tokens_per_second: 40.0,
        }
    }

    fn hardware() -> HardwareInfo {
        HardwareInfo {
            system_memory_bytes: 34_276_524_032,
            gpus: vec![argentum_platform::GpuInfo {
                name: "Test GPU 8GB".into(),
                dedicated_memory_bytes: 8_589_934_592,
            }],
        }
    }

    #[test]
    fn the_shown_text_holds_the_exact_report_and_says_nothing_was_sent() {
        let measured = measurement("Qwen3.5-4B-Q4_K_M.gguf");
        let models = std::env::temp_dir().join("argentum-speed-none");
        let report = report_for(&measured, &models, &hardware());
        let text = report_text(&measured, &report);
        let entry = report.expect("report").entry_json();
        assert!(text.contains(&entry), "{text}");
        assert!(text.contains("Nothing has been sent"), "{text}");
        assert!(text.contains("Argentum does not send it"), "{text}");
        assert!(!models.exists());
    }

    #[test]
    fn only_the_project_issue_page_can_be_opened() {
        assert!(!open_in_browser("https://example.com/?x"));
        assert!(!open_in_browser(
            "https://github.com/AG064/argentum/issues/newx?a"
        ));
    }
}
