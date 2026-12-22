// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Settings > Providers > Local models: use a downloaded model. "Use" selects
//! it, checks the runtime and the model file, and shows the exact launch.
//! "Start model" is the owner's approval of that launch and nothing else: a
//! change of model, file or context size needs a new one. No tool, model or
//! protocol client can reach any of this.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use argentum_cli::local_use::{local_model_files, start_with, LocalModelFile, SuggestedStart};
use argentum_cli::{local_setup, LocalCommandHandle};
use argentum_domain::{AppCommand, ProviderKind};
use argentum_platform::AppPaths;
use argentum_providers::{LocalRuntimeLaunchPlan, MemoryFacts, PreparedLocalRuntime};
use argentum_ui::{App, LocalRunView, MainWindow, UiHandle};
use slint::{ComponentHandle, ModelRc, VecModel, Weak};
use tokio_util::sync::CancellationToken;

pub(crate) struct Context {
    pub(crate) local: LocalCommandHandle,
    pub(crate) runtime: tokio::runtime::Handle,
}

struct Shared {
    local: LocalCommandHandle,
    models_dir: PathBuf,
    memory: MemoryFacts,
    state: Mutex<State>,
}

impl Shared {
    fn start(&self, model: &LocalModelFile) -> SuggestedStart {
        let chosen = self.local.chosen_local_context(&model.name);
        start_with(model, &self.memory, chosen)
    }

    /// Remembers what was selected before the review, unless a review that
    /// was not started remembers it already.
    fn remember_selection(&self) {
        let selected = self
            .local
            .provider_profiles()
            .unwrap_or_default()
            .into_iter()
            .find(|profile| profile.selected)
            .map(|profile| (profile.id, profile.model));
        if let Ok(mut state) = self.state.lock() {
            if state.before.is_none() {
                state.before = selected;
            }
        }
    }

    /// Goes back to the model that was selected before a start that was
    /// cancelled or failed.
    async fn restore_selection(&self) {
        let before = self.state.lock().ok().and_then(|mut s| s.before.take());
        let Some((provider_id, model)) = before else {
            return;
        };
        let local = provider_id == argentum_cli::DEFAULT_PROVIDER_ID;
        let _ = self
            .local
            .dispatch(AppCommand::SelectProviderProfile {
                provider_id: provider_id.clone(),
            })
            .await;
        if local && !model.is_empty() {
            let _ = self
                .local
                .dispatch(AppCommand::SelectProviderModel { provider_id, model })
                .await;
        }
    }
}

#[derive(Default)]
struct State {
    /// The reviewed launch, waiting for "Start model".
    prepared: Option<PreparedLocalRuntime>,
    /// The provider and model selected before that review.
    before: Option<(String, String)>,
    busy: Option<CancellationToken>,
}

pub(crate) fn connect(ui: &UiHandle, context: Context) {
    let window = ui.window();
    let Some(models_dir) = cfg!(windows)
        .then(AppPaths::discover)
        .and_then(Result::ok)
        .and_then(|paths| local_setup::layout(&paths.data_dir))
        .map(|layout| layout.models_dir)
    else {
        return;
    };
    let shared = Arc::new(Shared {
        local: context.local,
        models_dir,
        memory: local_setup::memory_facts(&argentum_platform::detect_hardware()),
        state: Mutex::new(State::default()),
    });
    let app = window.global::<App>();
    refresh(&context.runtime, &shared, ui.weak_window());
    {
        let (weak, shared, runtime) = (ui.weak_window(), shared.clone(), context.runtime.clone());
        app.on_local_run_refresh(move || refresh(&runtime, &shared, weak.clone()));
    }
    {
        let (weak, shared, runtime) = (ui.weak_window(), shared.clone(), context.runtime.clone());
        app.on_local_run_choose(move |name| {
            let Some(cancel) = begin(&shared) else { return };
            if let Some(window) = weak.upgrade() {
                show(
                    &window,
                    &name,
                    "checking",
                    "Checking the runtime and the model file. A large file takes a while.",
                );
            }
            let (weak, shared) = (weak.clone(), shared.clone());
            runtime.spawn(async move {
                shared.remember_selection();
                let review = tokio::select! {
                    review = review(&shared, &name) => review,
                    () = cancel.cancelled() => Err(String::new()),
                };
                let (state, text) = match review {
                    Ok((prepared, text)) => {
                        if let Ok(mut state) = shared.state.lock() {
                            state.prepared = Some(prepared);
                        }
                        ("confirm", text)
                    }
                    Err(text) => {
                        shared.restore_selection().await;
                        ("idle", text)
                    }
                };
                finish(&shared);
                deliver(&shared, weak, name.to_string(), state, text).await;
            });
        });
    }
    {
        let (weak, shared, runtime) = (ui.weak_window(), shared.clone(), context.runtime.clone());
        app.on_local_run_start(move || {
            let Some(prepared) = shared.state.lock().ok().and_then(|mut s| s.prepared.take())
            else {
                return;
            };
            let Some(cancel) = begin(&shared) else { return };
            let name = prepared.plan().model.clone();
            if let Some(window) = weak.upgrade() {
                show(
                    &window,
                    &name,
                    "starting",
                    "Loading the model. The first start can take a minute.",
                );
            }
            let (weak, shared) = (weak.clone(), shared.clone());
            runtime.spawn(async move {
                let result = shared
                    .local
                    .activate_local_model(prepared, cancel.clone())
                    .await;
                if result.is_err() {
                    shared.restore_selection().await;
                } else if let Ok(mut state) = shared.state.lock() {
                    state.before = None;
                }
                finish(&shared);
                let text = match result {
                    Ok(()) => "Running. Type a task: this model answers it.".to_owned(),
                    Err(_) if cancel.is_cancelled() => String::new(),
                    Err(error) => format!("The model did not start: {error}"),
                };
                deliver(&shared, weak, name, "idle", text).await;
            });
        });
    }
    {
        let (weak, shared, runtime) = (ui.weak_window(), shared.clone(), context.runtime.clone());
        app.on_local_run_cancel(move || {
            let Ok(mut state) = shared.state.lock() else {
                return;
            };
            state.prepared = None;
            if let Some(cancel) = &state.busy {
                cancel.cancel();
                return;
            }
            drop(state);
            if let Some(window) = weak.upgrade() {
                show(&window, "", "idle", "");
            }
            let shared = shared.clone();
            runtime.spawn(async move { shared.restore_selection().await });
        });
    }
    {
        let (weak, runtime) = (ui.weak_window(), context.runtime);
        app.on_local_run_stop(move || {
            if begin(&shared).is_none() {
                return;
            }
            if let Some(window) = weak.upgrade() {
                show(&window, "", "stopping", "");
            }
            let (weak, shared) = (weak.clone(), shared.clone());
            runtime.spawn(async move {
                let result = shared.local.unload_local_model().await;
                finish(&shared);
                let text = match result {
                    Ok(()) => String::new(),
                    Err(error) => format!("The model could not be stopped: {error}"),
                };
                deliver(&shared, weak, String::new(), "idle", text).await;
            });
        });
    }
}

/// Selects the model with a context that suits this computer, checks its file
/// and the runtime, and describes the launch. An empty error means cancelled.
async fn review(shared: &Shared, name: &str) -> Result<(PreparedLocalRuntime, String), String> {
    let folder = shared.models_dir.clone();
    let wanted = name.to_owned();
    let model = tokio::task::spawn_blocking(move || {
        local_model_files(&folder)
            .into_iter()
            .find(|model| model.name == wanted)
    })
    .await
    .ok()
    .flatten()
    .ok_or("That model file is no longer in the folder.")?;
    let start = shared.start(&model);
    shared
        .local
        .select_local_model(name, start.context_tokens)
        .await
        .map_err(|error| format!("The model could not be selected: {error}"))?;
    let prepared = shared
        .local
        .prepare_local_model(name.to_owned())
        .await
        .map_err(|error| format!("The model cannot start: {error}"))?;
    let text = review_text(prepared.plan(), &model, start);
    Ok((prepared, text))
}

/// What the owner approves with "Start model".
fn review_text(
    plan: &LocalRuntimeLaunchPlan,
    model: &LocalModelFile,
    start: SuggestedStart,
) -> String {
    format!(
        "Start {} ({}) with {} of context. {}.\nProgram: llama.cpp {} at {}\nIt answers only to Argentum, on {}:{}, and stops when Argentum closes. It may use up to {} of memory.\nModel SHA-256: {}",
        plan.model,
        local_setup::size_text(model.size_bytes),
        context_text(plan.context_tokens),
        start.fit.label(),
        plan.runtime_version,
        plan.program.display(),
        plan.host,
        plan.port,
        local_setup::size_text(plan.managed_job_memory_bytes),
        plan.model_sha256,
    )
}

fn context_text(tokens: u32) -> String {
    format!("{}K tokens", tokens / 1024)
}

fn model_detail(model: &LocalModelFile, start: SuggestedStart) -> String {
    format!(
        "{}, starts with {} of context. {}.",
        local_setup::size_text(model.size_bytes),
        context_text(start.context_tokens),
        start.fit.label()
    )
}

fn begin(shared: &Shared) -> Option<CancellationToken> {
    let mut state = shared.state.lock().ok()?;
    if state.busy.is_some() {
        return None;
    }
    state.prepared = None;
    let cancel = CancellationToken::new();
    state.busy = Some(cancel.clone());
    Some(cancel)
}

fn finish(shared: &Shared) {
    if let Ok(mut state) = shared.state.lock() {
        state.busy = None;
    }
}

fn show(window: &MainWindow, name: &str, state: &str, text: &str) {
    let app = window.global::<App>();
    app.set_local_run_active(name.into());
    app.set_local_run_state(state.into());
    app.set_local_run_text(text.into());
    app.set_local_run_error(false);
}

/// Draws the list from what is on disk and running now, then the result.
async fn deliver(
    shared: &Shared,
    weak: Weak<MainWindow>,
    name: String,
    state: &'static str,
    text: String,
) {
    let rows = rows(shared).await;
    let failed = state == "idle" && !text.is_empty() && !text.starts_with("Running.");
    let _ = weak.upgrade_in_event_loop(move |window| {
        set_rows(&window, rows);
        show(&window, &name, state, &text);
        window.global::<App>().set_local_run_error(failed);
    });
}

fn refresh(runtime: &tokio::runtime::Handle, shared: &Arc<Shared>, weak: Weak<MainWindow>) {
    let shared = shared.clone();
    runtime.spawn(async move {
        let rows = rows(&shared).await;
        let _ = weak.upgrade_in_event_loop(move |window| set_rows(&window, rows));
    });
}

struct Row {
    name: String,
    detail: String,
    start: SuggestedStart,
    running: bool,
}

async fn rows(shared: &Shared) -> Vec<Row> {
    let folder = shared.models_dir.clone();
    let models = tokio::task::spawn_blocking(move || local_model_files(&folder))
        .await
        .unwrap_or_default();
    let selected = shared
        .local
        .provider_profiles()
        .unwrap_or_default()
        .into_iter()
        .find(|profile| profile.selected && profile.kind == ProviderKind::LocalLlamaCpp)
        .map(|profile| profile.model);
    let running = match selected {
        Some(model) if shared.local.local_model_ready(&model).await => Some(model),
        _ => None,
    };
    models
        .into_iter()
        .map(|model| {
            let start = shared.start(&model);
            Row {
                detail: model_detail(&model, start),
                running: running.as_deref() == Some(model.name.as_str()),
                name: model.name,
                start,
            }
        })
        .collect()
}

fn set_rows(window: &MainWindow, rows: Vec<Row>) {
    let views = rows
        .into_iter()
        .map(|row| LocalRunView {
            name: row.name.into(),
            detail: row.detail.into(),
            fit: local_setup::fit_badge(row.start.fit).into(),
            fit_tone: local_setup::fit_tone(row.start.fit).into(),
            running: row.running,
        })
        .collect::<Vec<_>>();
    window
        .global::<App>()
        .set_local_run_models(ModelRc::new(VecModel::from(views)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_providers::LocalModelFit;

    #[test]
    fn a_row_says_how_the_model_will_run() {
        let model = LocalModelFile {
            name: "Qwen3.5-0.8B-Q8_0.gguf".into(),
            size_bytes: 834_000_000,
            trained_context: Some(262_144),
        };
        let start = SuggestedStart {
            context_tokens: 65_536,
            fit: LocalModelFit::FullGpu,
        };
        let text = model_detail(&model, start);
        assert!(text.contains("834.0 MB"), "{text}");
        assert!(text.contains("64K tokens of context"), "{text}");
    }

    /// The whole path with a real model: needs the runtime and one downloaded
    /// model in the folder ARGENTUM_DATA_DIR names. Uses the GPU.
    #[test]
    fn a_cancelled_start_goes_back_to_the_model_selected_before() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let folder = tempfile::tempdir().unwrap();
            let mut host = argentum_cli::CommandHost::start_composed(
                argentum_cli::HostConfig::in_memory(folder.path()),
            )
            .await
            .unwrap();
            let shared = Shared {
                local: host.local_handle(),
                models_dir: folder.path().into(),
                memory: MemoryFacts::default(),
                state: Mutex::new(State::default()),
            };
            let selected = || {
                let profiles = shared.local.provider_profiles().unwrap();
                profiles.into_iter().find(|p| p.selected).unwrap().model
            };
            let choose = |model| shared.local.select_local_model(model, 32_768);
            choose("before.gguf").await.unwrap();
            shared.remember_selection();
            choose("first.gguf").await.unwrap();
            // A second choice before any start still remembers the first state.
            shared.remember_selection();
            choose("second.gguf").await.unwrap();
            assert_eq!(selected(), "second.gguf");
            shared.restore_selection().await;
            assert_eq!(selected(), "before.gguf");
            shared.restore_selection().await;
            assert_eq!(selected(), "before.gguf");
            host.shutdown().await.unwrap();
        });
    }

    #[test]
    #[ignore = "needs a downloaded runtime and model in ARGENTUM_DATA_DIR"]
    fn a_downloaded_model_starts_reads_a_file_and_stops() {
        use argentum_domain::{AppCommand, AppEvent};
        assert!(std::env::var_os("ARGENTUM_DATA_DIR").is_some());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let folder = tempfile::tempdir().unwrap();
            std::fs::write(
                folder.path().join("notes.txt"),
                "The launch code word is PELICAN.\n",
            )
            .unwrap();
            let paths = AppPaths::discover().unwrap();
            let config = argentum_cli::HostConfig::discover_local_only(folder.path()).unwrap();
            let mut host = argentum_cli::CommandHost::start_composed(config)
                .await
                .unwrap();
            let shared = Shared {
                local: host.local_handle(),
                models_dir: local_setup::layout(&paths.data_dir).unwrap().models_dir,
                memory: local_setup::memory_facts(&argentum_platform::detect_hardware()),
                state: Mutex::new(State::default()),
            };
            let listed = rows(&shared).await;
            assert!(!listed[0].running);
            let name = listed[0].name.clone();
            let clock = std::time::Instant::now();
            let (prepared, text) = review(&shared, &name).await.unwrap();
            println!("reviewed in {:?}\n{text}", clock.elapsed());
            let clock = std::time::Instant::now();
            shared
                .local
                .activate_local_model(prepared, CancellationToken::new())
                .await
                .unwrap();
            println!("started in {:?}", clock.elapsed());
            assert!(rows(&shared).await[0].running);
            let mut stream = host.client().subscribe();
            let mut replies = Vec::new();
            for prompt in [
                "Read the file notes.txt with your tool, then tell me the code word.",
                "Call read_text with path set to \"notes.txt\". Then answer with the code word.",
                "Say hello in one word.",
            ] {
                let clock = std::time::Instant::now();
                let sent = shared
                    .local
                    .dispatch(AppCommand::SubmitTask {
                        prompt: prompt.into(),
                    })
                    .await;
                println!("{prompt}\n  {:?}, {sent:?}", clock.elapsed());
                sent.unwrap();
                while let Ok(event) = stream.try_recv() {
                    match event {
                        AppEvent::ToolFinished(call) => {
                            println!(
                                "  tool {} {:?}: {}",
                                call.tool_id, call.result, call.summary
                            );
                        }
                        AppEvent::ModelUsageUpdated { usage, .. } => println!(
                            "  {} tokens in, {} out, cached {:?}",
                            usage.input_tokens, usage.output_tokens, usage.cached_input_tokens
                        ),
                        AppEvent::ConversationSnapshotLoaded(chat) => {
                            replies.push(chat.messages.last().unwrap().text.clone());
                        }
                        _ => {}
                    }
                }
                println!("  answer: {:?}", replies.last());
            }
            shared.local.unload_local_model().await.unwrap();
            assert!(!rows(&shared).await[0].running);
            host.shutdown().await.unwrap();
            assert!(replies[0].contains("PELICAN"), "{replies:?}");
        });
    }
}
