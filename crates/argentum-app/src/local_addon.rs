// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Settings > Providers > Local models, and the first-run offer. The Windows
//! release does not include llama.cpp or any model. The runtime and each model
//! quantization are separate downloads. The owner sees this computer's fit
//! estimate for each one, reviews exactly what would be downloaded, confirms it,
//! watches its percentage, can cancel it, and can remove everything again.
//!
//! Like updates, this belongs to the desktop program rather than the command
//! host: no tool, model, or protocol client can reach it. Each download starts
//! only from the "Download and install" button, after the owner has seen the
//! files, sizes, sources, and checks. Nothing here starts a process. The local
//! runtime still asks for its own launch approval. `argentum local ...` does the
//! same from the command line, through `argentum_cli::local_setup`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use argentum_cli::local_setup::{self, ModelRow};
use argentum_cli::voice_setup::{self, OWN_VOICE};
use argentum_cli::LocalCommandHandle;
use argentum_platform::{AppPaths, HardwareInfo};
use argentum_providers::MemoryFacts;
use argentum_ui::{AddonModelView, App, MainWindow, UiHandle};
use argentum_update::addon::{self, Layout, ModelPin, Step};
use argentum_update::{voice, UpdateError};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel, Weak};
use tokio_util::sync::CancellationToken;

pub(crate) struct Context {
    pub(crate) local: LocalCommandHandle,
    pub(crate) runtime: tokio::runtime::Handle,
}

/// The add-on's paths, which are the ones the local runtime already reads.
pub(crate) fn layout(data_dir: &Path) -> Option<Layout> {
    local_setup::layout(data_dir)
}

/// The id Argentum's own voice has in the download flow it shares with the models.
const OWN_VOICE_ID: &str = "own-voice";

/// What one download or install is for.
#[derive(Clone, Copy)]
enum Target {
    Runtime,
    Model(&'static ModelPin),
    OwnVoice,
}

#[derive(Default)]
struct Shared {
    chosen: Option<Target>,
    /// Set while an install or removal runs. Cancelling an install drops it,
    /// which rolls back whatever it had added.
    busy: Option<CancellationToken>,
}

/// What the lists need to be drawn again after any change.
struct View {
    layout: Layout,
    /// Where Argentum's own voice goes, if this computer can speak with it.
    voice: Option<PathBuf>,
    hardware: HardwareInfo,
    memory: MemoryFacts,
}

pub(crate) fn connect(ui: &UiHandle, context: Context) {
    let window = ui.window();
    let Some(layout) = cfg!(windows)
        .then(AppPaths::discover)
        .and_then(Result::ok)
        .and_then(|paths| layout(&paths.data_dir))
    else {
        window.global::<App>().set_addon_supported(false);
        return;
    };
    let app = window.global::<App>();
    app.set_addon_supported(true);
    // Read once, locally, and never sent anywhere.
    let hardware = argentum_platform::detect_hardware();
    let memory = local_setup::memory_facts(&hardware);
    app.set_addon_hardware(local_setup::hardware_line(&hardware).into());
    app.set_addon_fit_rule(local_setup::FIT_RULE_SHORT.into());
    // An install the app was closed or killed during is rolled back here.
    let recovered = addon::recover(&layout);
    let own_voice = voice_setup::find();
    if let Some(folder) = &own_voice {
        let _ = voice::recover(folder);
        app.set_own_voice(OWN_VOICE.into());
        app.set_own_voice_size(local_setup::size_text(voice::total_size_bytes()).into());
    }
    let view = Arc::new(View {
        layout,
        voice: own_voice,
        hardware,
        memory,
    });
    show_status(window, &view);
    if let Err(error_value) = recovered {
        show_error(window, &error_value);
    }

    let shared = Arc::new(Mutex::new(Shared::default()));
    connect_own_voice(ui, view.clone(), shared.clone());

    {
        let weak = ui.weak_window();
        let view = view.clone();
        let shared = shared.clone();
        app.on_addon_choose(move |id| {
            let Some(window) = weak.upgrade() else { return };
            let target = if id.as_str() == "runtime" {
                Target::Runtime
            } else if id.as_str() == OWN_VOICE_ID && view.voice.is_some() {
                Target::OwnVoice
            } else if let Some(model) = addon::model(&id) {
                Target::Model(model)
            } else {
                return;
            };
            let Ok(mut state) = shared.lock() else { return };
            if state.busy.is_some() {
                return;
            }
            state.chosen = Some(target);
            let app = window.global::<App>();
            app.set_addon_error(false);
            app.set_addon_confirm_text(confirm_text(&view, target).into());
            app.set_addon_active_id(id);
            app.set_addon_state("confirm".into());
        });
    }
    {
        let weak = ui.weak_window();
        let view = view.clone();
        let shared = shared.clone();
        app.on_addon_cancel(move || {
            let Some(window) = weak.upgrade() else { return };
            let Ok(mut state) = shared.lock() else { return };
            match &state.busy {
                // The install thread reports the cancellation once it has
                // rolled back.
                Some(token) => token.cancel(),
                None => {
                    state.chosen = None;
                    show_status(&window, &view);
                }
            }
        });
    }
    {
        let weak = ui.weak_window();
        let view = view.clone();
        let shared = shared.clone();
        app.on_addon_install(move || {
            let Some(window) = weak.upgrade() else { return };
            let Ok(mut state) = shared.lock() else { return };
            let Some(target) = state.chosen else { return };
            if state.busy.is_some() {
                return;
            }
            let token = CancellationToken::new();
            state.busy = Some(token.clone());
            drop(state);
            let app = window.global::<App>();
            app.set_addon_error(false);
            app.set_addon_percent(-1);
            app.set_addon_state("installing".into());
            app.set_addon_detail(
                match target {
                    Target::Runtime => "Checking the publisher's signature.",
                    Target::Model(_) | Target::OwnVoice => "Starting the download.",
                }
                .into(),
            );
            let weak = weak.clone();
            let view = view.clone();
            let thread_shared = shared.clone();
            // Hashing a multi-gigabyte model blocks, so the install gets its own
            // thread rather than a worker of the shared host runtime.
            let spawned = std::thread::Builder::new()
                .name("local-addon-install".into())
                .spawn(move || {
                    let result = run_install(&view, target, &token, &weak);
                    if let Ok(mut state) = thread_shared.lock() {
                        state.busy = None;
                        state.chosen = None;
                    }
                    let _ = weak.upgrade_in_event_loop(move |window| {
                        show_status(&window, &view);
                        if let Target::OwnVoice = target {
                            // Its page shows its own news, not that of the models.
                            let app = window.global::<App>();
                            app.invoke_voice_list();
                            app.set_voice_notice(match result {
                                Ok(()) => {
                                    app.invoke_voice_set("voice".into(), OWN_VOICE.into());
                                    format!("{OWN_VOICE} is installed and chosen.").into()
                                }
                                Err(error_value) => error_value.to_string().into(),
                            });
                            return;
                        }
                        match result {
                            Ok(()) => {
                                let app = window.global::<App>();
                                app.set_addon_detail(installed_text(target).into());
                                app.invoke_local_run_refresh();
                                if let Target::Model(model) = target {
                                    if app.get_addon_runtime_installed() {
                                        app.invoke_local_run_choose(model.id.into());
                                    }
                                }
                            }
                            Err(error_value) => show_error(&window, &error_value),
                        }
                    });
                });
            if spawned.is_err() {
                if let Ok(mut state) = shared.lock() {
                    state.busy = None;
                }
                show_error(
                    &window,
                    &UpdateError("The download could not start.".into()),
                );
            }
        });
    }
    {
        let weak = ui.weak_window();
        let view = view.clone();
        let shared = shared.clone();
        let local = context.local.clone();
        let runtime = context.runtime.clone();
        app.on_addon_remove(move || {
            let Some(window) = weak.upgrade() else { return };
            let Ok(mut state) = shared.lock() else { return };
            if state.busy.is_some() {
                return;
            }
            state.busy = Some(CancellationToken::new());
            drop(state);
            window.global::<App>().set_addon_error(false);
            window.global::<App>().set_addon_state("removing".into());
            window
                .global::<App>()
                .set_addon_detail("Stopping the local model and removing the add-on.".into());
            let weak = weak.clone();
            let view = view.clone();
            let shared = shared.clone();
            let local = local.clone();
            runtime.spawn(async move {
                // A running llama-server keeps its files open, so stop it first.
                let stopped = local.unload_local_model().await;
                let layout_for_removal = view.layout.clone();
                let removed = tokio::task::spawn_blocking(move || addon::remove(&layout_for_removal))
                    .await
                    .unwrap_or_else(|_| Err(UpdateError("The removal stopped early.".into())));
                if let Ok(mut state) = shared.lock() {
                    state.busy = None;
                }
                let _ = weak.upgrade_in_event_loop(move |window| {
                    show_status(&window, &view);
                    window.global::<App>().invoke_local_run_refresh();
                    match (stopped, removed) {
                        (_, Ok(())) => window
                            .global::<App>()
                            .set_addon_detail(
                                "The add-on is removed. Your other model files were kept.".into(),
                            ),
                        (Err(_), Err(_)) => show_error(
                            &window,
                            &UpdateError(
                                "The local model could not be stopped, so its files are still in use. Restart Argentum and remove the add-on again."
                                    .into(),
                            ),
                        ),
                        (Ok(()), Err(error_value)) => show_error(&window, &error_value),
                    }
                });
            });
        });
    }
}

/// Removes Argentum's own voice, and goes back to the Windows voice if it was chosen.
fn connect_own_voice(ui: &UiHandle, view: Arc<View>, shared: Arc<Mutex<Shared>>) {
    let weak = ui.weak_window();
    ui.window().global::<App>().on_own_voice_remove(move || {
        let Some(folder) = view.voice.clone() else {
            return;
        };
        let Ok(mut state) = shared.lock() else { return };
        if state.busy.is_some() {
            return;
        }
        state.busy = Some(CancellationToken::new());
        drop(state);
        let (weak, view, shared) = (weak.clone(), view.clone(), shared.clone());
        std::thread::spawn(move || {
            // Waits for a sentence that is being made, so not on the window's thread.
            let removed = voice_setup::remove(&folder);
            if let Ok(mut state) = shared.lock() {
                state.busy = None;
            }
            let _ = weak.upgrade_in_event_loop(move |window| {
                show_status(&window, &view);
                let app = window.global::<App>();
                if removed.is_ok() && app.get_voice_name() == OWN_VOICE {
                    app.invoke_voice_set("voice".into(), "".into());
                }
                app.invoke_voice_list();
                app.set_voice_notice(match removed {
                    Ok(()) => format!("{OWN_VOICE} is removed.").into(),
                    Err(error_value) => error_value.to_string().into(),
                });
            });
        });
    });
}

fn installed_text(target: Target) -> String {
    match target {
        Target::OwnVoice => format!("{OWN_VOICE} is installed."),
        Target::Runtime => "llama.cpp is installed. Pick a model below to download.".to_owned(),
        Target::Model(model) => format!(
            "Installed {}. Press Use next to it to start it.",
            model.label
        ),
    }
}

fn run_install(
    view: &View,
    target: Target,
    token: &CancellationToken,
    weak: &Weak<MainWindow>,
) -> Result<(), UpdateError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| UpdateError("The download could not start.".into()))?;
    runtime.block_on(async {
        let source = addon::Network::new()?;
        let mut last = (None::<&'static str>, u8::MAX);
        let mut progress = |step: Step, received: u64, total: Option<u64>| {
            let (text, percent) = match step {
                Step::CheckingSignature => ("Checking the publisher's signature.".to_owned(), None),
                Step::Downloading(label) => {
                    let percent = local_setup::percent(received, total);
                    if last == (Some(label), percent.unwrap_or(u8::MAX)) {
                        return;
                    }
                    last = (Some(label), percent.unwrap_or(u8::MAX));
                    (
                        match percent {
                            Some(percent) => format!("Downloading {label}, {percent}%."),
                            None => format!("Downloading {label}."),
                        },
                        percent,
                    )
                }
                Step::Placing => (
                    "Checks passed. Putting the files in place.".to_owned(),
                    Some(100),
                ),
            };
            let _ = weak.upgrade_in_event_loop(move |window| {
                let app = window.global::<App>();
                app.set_addon_detail(text.into());
                app.set_addon_percent(percent.map_or(-1, i32::from));
            });
        };
        let install = async {
            match target {
                Target::Runtime => {
                    addon::install_runtime(
                        &view.layout,
                        &source,
                        local_setup::check_runtime_archive,
                        &mut progress,
                    )
                    .await
                }
                Target::Model(model) => {
                    addon::install_model(&view.layout, model, &source, &mut progress).await
                }
                Target::OwnVoice => match &view.voice {
                    Some(folder) => voice::install(folder, &source, &mut progress).await,
                    None => Err(UpdateError("This computer cannot use that voice.".into())),
                },
            }
        };
        tokio::select! {
            result = install => result,
            () = token.cancelled() => Err(UpdateError(
                "The download was cancelled. Nothing was installed.".into(),
            )),
        }
    })
}

/// Draw the runtime card and the model list from what is on disk now.
fn show_status(window: &MainWindow, view: &View) {
    let status = addon::status(&view.layout);
    let choice = local_setup::runtime_choice(&view.hardware);
    let app = window.global::<App>();
    app.set_addon_runtime_installed(status.runtime_installed);
    app.set_own_voice_installed(view.voice.as_deref().is_some_and(voice::installed));
    app.set_addon_any_installed(status.runtime_installed || !status.models.is_empty());
    app.set_addon_runtime_available(choice.artifact.is_some());
    app.set_addon_runtime_offer(runtime_offer_text(&choice, status.runtime_installed).into());
    app.set_addon_runtime_size(
        choice
            .artifact
            .map_or_else(String::new, |artifact| {
                local_setup::size_text(artifact.size_bytes)
            })
            .into(),
    );
    let rows = local_setup::model_rows(&view.layout, &view.memory);
    app.set_addon_models(ModelRc::new(VecModel::from(model_views(&rows))));
    app.set_addon_state("idle".into());
    app.set_addon_error(false);
    app.set_addon_active_id(SharedString::default());
    app.set_addon_percent(-1);
    app.set_addon_detail(SharedString::from(idle_text(
        &status,
        choice.artifact.is_some(),
    )));
}

fn model_views(rows: &[ModelRow]) -> Vec<AddonModelView> {
    let mut previous = "";
    rows.iter()
        .map(|row| {
            let first_of_family = row.pin.family != previous;
            previous = row.pin.family;
            AddonModelView {
                id: row.pin.id.into(),
                label: row.pin.label.into(),
                family: row.pin.family.into(),
                quant: row.pin.quant.into(),
                show_family: first_of_family,
                detail: model_detail_text(row.pin).into(),
                size: local_setup::size_text(row.pin.total_size_bytes()).into(),
                fit: local_setup::fit_badge(row.fit).into(),
                fit_detail: row.fit.label().into(),
                fit_tone: local_setup::fit_tone(row.fit).into(),
                installed: row.installed,
            }
        })
        .collect()
}

/// The runtime offer, with its size and what it needs.
fn runtime_offer_text(
    choice: &argentum_update::runtime_choice::RuntimeChoice,
    installed: bool,
) -> String {
    if installed {
        return "llama.cpp is installed.".to_owned();
    }
    match choice.artifact {
        Some(artifact) => format!(
            "llama.cpp runs models on this computer. It is optional, and Argentum works without it. {} download from github.com/ggml-org/llama.cpp. {} Needs: {}",
            local_setup::size_text(artifact.size_bytes),
            choice.reason,
            choice.needs
        ),
        None => choice.reason.clone(),
    }
}

fn idle_text(status: &addon::Status, offered: bool) -> &'static str {
    match (status.runtime_installed, offered) {
        (true, _) if status.models.is_empty() => {
            "The llama.cpp runtime is installed, but no model from the list is. Pick one below."
        }
        (true, _) => "llama.cpp and your listed models are installed.",
        (false, true) => "llama.cpp is not installed. Local models are optional. Install it to run one on this computer.",
        (false, false) => "Argentum cannot install llama.cpp on this computer. You can still add a custom endpoint.",
    }
}

fn show_error(window: &MainWindow, error_value: &UpdateError) {
    let app = window.global::<App>();
    app.set_addon_state("idle".into());
    app.set_addon_error(true);
    app.set_addon_active_id(SharedString::default());
    app.set_addon_percent(-1);
    app.set_addon_detail(error_value.to_string().into());
}

fn model_detail_text(model: &ModelPin) -> String {
    format!(
        "{} model file{}, {}, {}",
        model.artifacts().count(),
        if model.artifacts().count() == 1 {
            ""
        } else {
            "s"
        },
        model.license,
        model.source
    )
}

/// What the owner approves: every file, its size, where it comes from, how it
/// is checked, where it goes, and for a model how it would run here.
fn confirm_text(view: &View, target: Target) -> String {
    match target {
        Target::OwnVoice => view
            .voice
            .as_deref()
            .map_or_else(String::new, voice_setup::review_text),
        Target::Runtime => {
            let choice = local_setup::runtime_choice(&view.hardware);
            local_setup::runtime_review_text(&view.layout, &choice)
        }
        Target::Model(model) => {
            let fit = local_setup::model_fit(model, &view.memory);
            local_setup::model_review_text(&view.layout, model, fit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_platform::GpuInfo;
    use argentum_providers::{local_model_offers, local_runtime_bundle_path, local_runtime_offers};

    fn view(name: &str) -> (View, std::path::PathBuf) {
        let data =
            std::env::temp_dir().join(format!("argentum-addon-{name}-{}", std::process::id()));
        let hardware = HardwareInfo {
            system_memory_bytes: 32_000_000_000,
            gpus: vec![GpuInfo {
                name: "NVIDIA GeForce RTX 4060".into(),
                dedicated_memory_bytes: 8_000_000_000,
            }],
        };
        let memory = local_setup::memory_facts(&hardware);
        (
            View {
                layout: layout(&data).expect("layout"),
                voice: Some(voice::folder(&data)),
                hardware,
                memory,
            },
            data,
        )
    }

    #[test]
    fn the_add_on_uses_the_paths_and_pins_the_local_runtime_reads() {
        let data = std::env::temp_dir().join("argentum-addon-layout");
        let layout = layout(&data).expect("layout");
        let offer = local_runtime_offers()[0];
        assert_eq!(
            layout.runtime_bundle,
            local_runtime_bundle_path(&data.join("runtimes"), &offer).expect("bundle path")
        );
        assert!(layout.runtime_bundle.starts_with(&layout.runtime_dir));
        assert_eq!(layout.models_dir, data.join("models"));

        let pin = addon::LLAMA_CPP_RUNTIME.artifact;
        assert_eq!(pin.url, offer.download_url);
        assert_eq!(pin.file_name, offer.filename);
        assert_eq!(pin.size_bytes, offer.size_bytes);
        assert_eq!(pin.sha256, offer.sha256);

        // The model the command line offers is on the add-on list with the same pin.
        for offer in local_model_offers() {
            let model = addon::model(offer.id).expect("listed");
            assert_eq!(model.artifact.url, offer.download_url);
            assert_eq!(model.artifact.size_bytes, offer.size_bytes);
            assert_eq!(model.artifact.sha256, offer.sha256);
        }

        let inkling = addon::model("Inkling-2-Mini-AD-Q4_K.gguf").expect("Inkling pin");
        // The adapter list the add-on writes is one the local runtime accepts,
        // and names only files downloaded with the model.
        let models =
            std::env::temp_dir().join(format!("argentum-addon-adapters-{}", std::process::id()));
        std::fs::create_dir_all(&models).expect("models folder");
        std::fs::write(
            argentum_providers::local_model_adapters_path(&models, inkling.id),
            inkling.adapter_list.expect("Inkling adapter list"),
        )
        .expect("write list");
        let adapters =
            argentum_providers::local_model_adapters(&models, inkling.id).expect("valid list");
        let _ = std::fs::remove_dir_all(&models);
        assert_eq!(adapters.len(), inkling.additional_artifacts.len());
        for adapter in adapters {
            assert!(inkling
                .additional_artifacts
                .iter()
                .any(|artifact| artifact.file_name == adapter.filename));
        }
    }

    #[test]
    fn a_model_review_is_only_that_model_and_never_the_runtime() {
        let (view, data) = view("text");
        let model = addon::model("Qwen3.5-2B-Q4_K_M.gguf").expect("model");
        let text = confirm_text(&view, Target::Model(model));
        assert!(text.contains(model.label), "{text}");
        assert!(text.contains("huggingface.co"), "{text}");
        assert!(text.contains("no publisher signature"), "{text}");
        assert!(text.contains("Fits fully on GPU"), "{text}");
        assert!(text.contains("partial file is removed"), "{text}");
        assert!(!text.contains("llama-b12650"), "{text}");
        assert!(
            !data.exists(),
            "describing a download must not create files"
        );
    }

    #[test]
    fn the_runtime_review_shows_size_source_checks_and_destination() {
        let (view, data) = view("runtime-text");
        let text = confirm_text(&view, Target::Runtime);
        if !(cfg!(windows) && cfg!(target_arch = "x86_64")) {
            // Only the Windows x64 build is pinned; elsewhere the review says so.
            assert!(text.contains("only on Windows x64"), "{text}");
            assert!(text.contains("custom endpoint"), "{text}");
            assert!(
                !data.exists(),
                "describing a download must not create files"
            );
            return;
        }
        assert!(text.contains("github.com/ggml-org/llama.cpp"), "{text}");
        assert!(text.contains("signed build attestation"), "{text}");
        assert!(text.contains("38.9 MB"), "{text}");
        assert!(text.contains("Needs:"), "{text}");
        assert!(
            text.contains(&view.layout.runtime_dir.display().to_string()),
            "{text}"
        );
        assert!(
            !data.exists(),
            "describing a download must not create files"
        );
    }

    #[test]
    fn the_inkling_approval_lists_the_complete_model_set_and_gpu_mode() {
        let (view, data) = view("inkling-confirm");
        let model = addon::model("Inkling-2-Mini-AD-Q4_K.gguf").expect("Inkling model");
        let text = confirm_text(&view, Target::Model(model));
        assert!(model_detail_text(model).contains("3 model files"));
        assert!(text.contains("Inkling-2-Mini-AD-Q4_K.gguf"), "{text}");
        assert!(
            text.contains("Inkling-2-Mini-Uncensored-LoRA.gguf"),
            "{text}"
        );
        assert!(text.contains("mmproj-Inkling-2-Mini-F16.gguf"), "{text}");
        assert!(text.contains("Hugging Face, AtomicChat/Inkling-2-Mini-GGUF"));
        assert!(text.contains("SHA-256 is pinned in Argentum"));
        assert_eq!(model.artifacts().count(), 3);
        assert_eq!(model.total_size_bytes(), 17_208_713_408);
        assert!(
            !data.exists(),
            "describing a download must not create files"
        );
    }

    #[test]
    fn every_listed_quantization_is_a_row_with_a_fit_and_the_first_of_a_family_is_marked() {
        let (view, data) = view("rows");
        let rows = local_setup::model_rows(&view.layout, &view.memory);
        let views = model_views(&rows);
        assert_eq!(views.len(), addon::MODELS.len());
        assert!(views
            .iter()
            .all(|row| !row.fit.is_empty() && !row.installed));
        let families = views.iter().filter(|row| row.show_family).count();
        let distinct = addon::MODELS
            .iter()
            .map(|model| model.family)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        assert_eq!(families, distinct, "one header per family, in list order");
        let small = views
            .iter()
            .find(|row| row.id == "Qwen3.5-0.8B-Q8_0.gguf")
            .expect("row");
        assert_eq!(small.fit, "Fits on GPU");
        let big = views
            .iter()
            .find(|row| row.id == "Inkling-2-Mini-AD-Q4_K.gguf")
            .expect("row");
        assert_eq!(big.fit, "Needs offload");
        assert!(!data.exists());
    }

    #[test]
    fn the_idle_text_says_when_the_runtime_is_missing() {
        let none = addon::Status {
            runtime_installed: false,
            models: Vec::new(),
        };
        assert!(idle_text(&none, true).contains("not installed"));
        assert!(idle_text(&none, true).contains("optional"));
        assert!(idle_text(&none, false).contains("cannot install"));
        let runtime_only = addon::Status {
            runtime_installed: true,
            models: Vec::new(),
        };
        assert!(idle_text(&runtime_only, true).contains("no model"));
    }

    #[test]
    fn the_runtime_offer_names_size_source_and_needs() {
        let choice = local_setup::runtime_choice(&view("offer").0.hardware);
        if choice.artifact.is_some() {
            let text = runtime_offer_text(&choice, false);
            assert!(text.contains("38.9 MB") && text.contains("github.com/ggml-org/llama.cpp"));
            assert!(text.contains("Needs:"), "{text}");
            assert_eq!(runtime_offer_text(&choice, true), "llama.cpp is installed.");
        }
    }
}
