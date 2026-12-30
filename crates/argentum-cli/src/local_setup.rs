// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Installing the llama.cpp runtime and downloading local models, shared by
//! `argentum local ...` and the Marketplace in the desktop app.
//!
//! Everything here is an owner action. Nothing starts on its own: the runtime
//! and each model are separate downloads, each shown with its source, size,
//! checks and destination first, and each needs a confirmation (`--yes` or a
//! typed yes on the command line, a button in the app). The files, pins and
//! checks are the add-on's (`argentum_update::addon`): pinned size and SHA-256,
//! the publisher's signed attestation for the runtime, a temporary file that is
//! renamed only after verification, and a rollback on failure or cancel. No
//! installer runs, and no system path, PATH or registry entry is touched.

use std::future::Future;
use std::io::{BufRead, Write};
use std::path::Path;

use argentum_platform::HardwareInfo;
use argentum_providers::{
    launcher_context_tokens, local_model_fit, local_runtime_bundle_path, local_runtime_offers,
    runtime_bundle_is_valid, LocalModelFit, MemoryFacts,
};
use argentum_update::addon::{self, Layout, ModelPin, Source, Step};
use argentum_update::runtime_choice::{choose_runtime, RuntimeChoice};
use argentum_update::UpdateError;

/// The add-on's paths, which are the ones the local runtime already reads.
pub fn layout(data_dir: &Path) -> Option<Layout> {
    let offer = local_runtime_offers().first()?;
    let runtimes = data_dir.join("runtimes");
    Some(Layout {
        runtime_bundle: local_runtime_bundle_path(&runtimes, offer).ok()?,
        runtime_dir: runtimes.join("llama-cpp"),
        models_dir: data_dir.join("models"),
        work_dir: data_dir.join("addons"),
    })
}

pub fn memory_facts(hardware: &HardwareInfo) -> MemoryFacts {
    MemoryFacts {
        system_memory_bytes: hardware.system_memory_bytes,
        gpu_memory_bytes: hardware.main_gpu().map(|gpu| gpu.dedicated_memory_bytes),
    }
}

/// The rule behind every fit mark, for a tooltip or the docs.
pub const FIT_RULE: &str = "Fit estimate: the model file plus an estimated KV cache for an 8,192-token context. Fits on the GPU when that is within GPU memory minus a 1 GiB margin (2 GiB with a vision projector). Needs offload when part must stay in system memory, which keeps 4 GiB free for Windows. CPU only when no GPU was found. Too large when it fits in neither. llama.cpp measures free memory again at every launch.";

/// The same rule in one line, for a list header. The review shows the full one.
pub const FIT_RULE_SHORT: &str = "Fit estimate: the model file plus an estimated 8,192-token cache, compared with this computer's GPU and system memory. The review shows the full rule.";

/// The pinned llama.cpp build for this computer, with the reason.
pub fn runtime_choice(hardware: &HardwareInfo) -> RuntimeChoice {
    let names = hardware
        .gpus
        .iter()
        .map(|gpu| gpu.name.as_str())
        .collect::<Vec<_>>();
    choose_runtime(std::env::consts::OS, std::env::consts::ARCH, &names)
}

pub fn runtime_installed(layout: &Layout) -> bool {
    addon::status(layout).runtime_installed
}

/// The local runtime's own archive checks, which it repeats before every launch.
pub fn check_runtime_archive(staged: &Path) -> Result<(), UpdateError> {
    let valid = local_runtime_offers()
        .first()
        .is_some_and(|offer| runtime_bundle_is_valid(staged, offer));
    if valid {
        Ok(())
    } else {
        Err(UpdateError(
            "The runtime archive is not the expected llama.cpp build, so it was discarded.".into(),
        ))
    }
}

pub fn model_fit(pin: &ModelPin, memory: &MemoryFacts) -> LocalModelFit {
    let has_projector = pin
        .artifacts()
        .any(|artifact| artifact.file_name.starts_with("mmproj"));
    local_model_fit(
        pin.total_size_bytes(),
        has_projector,
        launcher_context_tokens(),
        memory,
    )
    .fit
}

/// One listed model file with how it would run here and whether it is installed.
#[derive(Debug, Clone, Copy)]
pub struct ModelRow {
    pub pin: &'static ModelPin,
    pub fit: LocalModelFit,
    pub installed: bool,
}

pub fn model_rows(layout: &Layout, memory: &MemoryFacts) -> Vec<ModelRow> {
    let status = addon::status(layout);
    addon::MODELS
        .iter()
        .map(|pin| ModelRow {
            pin,
            fit: model_fit(pin, memory),
            installed: status.models.iter().any(|installed| installed.id == pin.id),
        })
        .collect()
}

/// A short badge for a fit, for lists where the long label does not fit.
pub fn fit_badge(fit: LocalModelFit) -> &'static str {
    match fit {
        LocalModelFit::FullGpu => "Fits on GPU",
        LocalModelFit::Offload => "Needs offload",
        LocalModelFit::CpuOnly => "CPU only",
        LocalModelFit::TooLarge => "Too large",
    }
}

pub fn fit_tone(fit: LocalModelFit) -> &'static str {
    match fit {
        LocalModelFit::FullGpu => "ok",
        LocalModelFit::Offload | LocalModelFit::CpuOnly => "secondary",
        LocalModelFit::TooLarge => "danger",
    }
}

pub fn size_text(bytes: u64) -> String {
    const MB: f64 = 1_000_000.0;
    let megabytes = bytes as f64 / MB;
    if megabytes >= 1000.0 {
        format!("{:.2} GB", megabytes / 1000.0)
    } else {
        format!("{megabytes:.1} MB")
    }
}

pub fn host_of(url: &str) -> &str {
    url.trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or_default()
}

/// Whole percent, 0 to 100, or `None` when the size is not known.
pub fn percent(received: u64, total: Option<u64>) -> Option<u8> {
    total.filter(|total| *total > 0).map(|total| {
        u8::try_from((u128::from(received) * 100 / u128::from(total)).min(100)).unwrap_or(100)
    })
}

/// What the owner approves for the runtime: the build and why, its size, what
/// it needs, where it comes from, how it is checked, and where it goes.
pub fn runtime_review_text(layout: &Layout, choice: &RuntimeChoice) -> String {
    let runtime = addon::LLAMA_CPP_RUNTIME;
    let Some(artifact) = choice.artifact else {
        return format!("{}\n{}", choice.reason, choice.needs);
    };
    format!(
        "Install the llama.cpp runtime, the engine that runs local models.\n\nBuild: {} ({} download, {} license).\nWhy this build: {}\nNeeds: {}\nSource: {}\nChecks: its SHA-256 ({}) is pinned in Argentum, and it must also be listed in llama.cpp's signed build attestation. A file that does not match is deleted.\nDestination: {}\n\nOnly this one file is downloaded, over HTTPS. If a check fails or the download stops, the partial file is removed. Nothing runs until you start a local model, which asks for approval. No installer runs and no system settings change.",
        runtime.label,
        size_text(artifact.size_bytes),
        runtime.license,
        choice.reason,
        choice.needs,
        artifact.url,
        artifact.sha256,
        layout.runtime_dir.display(),
    )
}

/// What the owner approves for one model file set.
pub fn model_review_text(layout: &Layout, pin: &ModelPin, fit: LocalModelFit) -> String {
    let mut lines = Vec::new();
    for artifact in pin.artifacts() {
        lines.push(format!(
            "{}: {}, from {}\n  {}\n  SHA-256 {}",
            artifact.file_name,
            size_text(artifact.size_bytes),
            host_of(artifact.url),
            artifact.url,
            artifact.sha256,
        ));
    }
    format!(
        "Download {} ({} license, {}).\nThis computer: {}. {}\n\n{}\n\nEach file's SHA-256 is pinned in Argentum, and a file that does not match is deleted. Model files have no publisher signature to check. The files go to {} and are written to a temporary file first. If a check fails or you cancel, the partial file is removed, and only a verified file is ever counted as installed.",
        pin.label,
        pin.license,
        pin.source,
        fit.label(),
        FIT_RULE,
        lines.join("\n"),
        layout.models_dir.display(),
    )
}

// ---------------------------------------------------------------- command line

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalCommand {
    Status {
        json: bool,
    },
    InstallRuntime {
        yes: bool,
    },
    Models {
        json: bool,
    },
    Download {
        id: String,
        yes: bool,
    },
    /// Hugging Face, on the owner's command.
    Hub(crate::local_hub::HubCommand),
    /// Select a downloaded model, or list them.
    Use(UseCommand),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UseCommand {
    pub model: Option<String>,
    pub context_tokens: Option<u32>,
    pub workspace: Option<std::path::PathBuf>,
    pub database: Option<std::path::PathBuf>,
}

pub const LOCAL_USAGE: &str = "Usage: argentum local status [--json]\n       argentum local install-runtime [--yes]\n       argentum local models [--json]\n       argentum local download MODEL_ID [--yes]\n       argentum local search WORDS\n       argentum local download OWNER/NAME [FILE_OR_QUANTIZATION] [--text-only] [--yes]\n       argentum local use [MODEL_FILE] [--context 8K|16K|32K|64K|128K|256K] [--workspace PATH] [--database PATH]";

/// Parse the words after `argentum local`.
pub fn parse_local_args(words: &[String]) -> Result<LocalCommand, String> {
    if words.first().is_some_and(|word| word == "use") {
        return parse_use_args(&words[1..]).map(LocalCommand::Use);
    }
    let mut json = false;
    let mut yes = false;
    let mut text_only = false;
    let mut positional = Vec::new();
    for word in words {
        match word.as_str() {
            "--json" => json = true,
            "--yes" | "-y" => yes = true,
            "--text-only" => text_only = true,
            other if other.starts_with('-') => {
                return Err(format!("Unknown option {other}.\n{LOCAL_USAGE}"));
            }
            other => positional.push(other),
        }
    }
    let reject = |flag: &str, allowed: bool| {
        if allowed {
            Ok(())
        } else {
            Err(format!(
                "{flag} does not apply to this command.\n{LOCAL_USAGE}"
            ))
        }
    };
    let is_hub = matches!(positional.as_slice(), ["download", repo, ..] if repo.contains('/'));
    reject("--text-only", !text_only || is_hub)?;
    match positional.as_slice() {
        ["status"] => {
            reject("--yes", !yes)?;
            Ok(LocalCommand::Status { json })
        }
        ["models"] | ["list"] => {
            reject("--yes", !yes)?;
            Ok(LocalCommand::Models { json })
        }
        ["install-runtime"] => {
            reject("--json", !json)?;
            Ok(LocalCommand::InstallRuntime { yes })
        }
        ["search", query @ ..] if !query.is_empty() => {
            reject("--yes", !yes)?;
            reject("--json", !json)?;
            Ok(LocalCommand::Hub(crate::local_hub::HubCommand::Search {
                query: query.join(" "),
            }))
        }
        ["download", repo, file @ ..] if repo.contains('/') && file.len() <= 1 => {
            reject("--json", !json)?;
            Ok(LocalCommand::Hub(crate::local_hub::HubCommand::Download {
                repo: (*repo).to_owned(),
                file: file.first().map(|file| (*file).to_owned()),
                text_only,
                yes,
            }))
        }
        ["download", id] => {
            reject("--json", !json)?;
            Ok(LocalCommand::Download {
                id: (*id).to_owned(),
                yes,
            })
        }
        _ => Err(LOCAL_USAGE.to_owned()),
    }
}

fn parse_use_args(words: &[String]) -> Result<UseCommand, String> {
    let mut command = UseCommand::default();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let mut value = || {
            words
                .next()
                .cloned()
                .ok_or_else(|| format!("{word} needs a value.\n{LOCAL_USAGE}"))
        };
        match word.as_str() {
            "--context" => {
                command.context_tokens = Some(
                    argentum_providers::parse_sidecar_context(&value()?)
                        .map_err(|_| format!("Choose a listed context size.\n{LOCAL_USAGE}"))?,
                );
            }
            "--workspace" => command.workspace = Some(value()?.into()),
            "--database" => command.database = Some(value()?.into()),
            other if other.starts_with('-') || command.model.is_some() => {
                return Err(format!("Unknown option {other}.\n{LOCAL_USAGE}"));
            }
            other => command.model = Some(other.to_owned()),
        }
    }
    Ok(command)
}

/// Exit codes of `argentum local`.
pub const EXIT_OK: i32 = 0;
pub const EXIT_FAILED: i32 = 1;
pub const EXIT_NOT_CONFIRMED: i32 = 2;
pub const EXIT_CANCELLED: i32 = 130;

/// Writes one progress line per whole percent, rewriting the line on a terminal.
pub(crate) struct ProgressLine {
    terminal: bool,
    last: Option<(&'static str, u8)>,
    open: bool,
}

impl ProgressLine {
    pub(crate) fn new(terminal: bool) -> Self {
        Self {
            terminal,
            last: None,
            open: false,
        }
    }

    pub(crate) fn update(
        &mut self,
        out: &mut dyn Write,
        label: &'static str,
        received: u64,
        total: Option<u64>,
    ) {
        let Some(percent) = percent(received, total) else {
            return;
        };
        // Off a terminal, a line every 10 percent keeps logs short.
        let due = match self.last {
            Some((last_label, last)) if last_label == label => {
                if self.terminal {
                    percent != last
                } else {
                    percent / 10 != last / 10 || percent == 100 && last != 100
                }
            }
            _ => true,
        };
        if !due {
            return;
        }
        self.last = Some((label, percent));
        let size = total.map_or(String::new(), |total| {
            format!(" ({} of {})", size_text(received), size_text(total))
        });
        if self.terminal {
            let _ = write!(out, "\r{label}: {percent}%{size}      ");
            self.open = true;
        } else {
            let _ = writeln!(out, "{label}: {percent}%{size}");
        }
        let _ = out.flush();
    }

    pub(crate) fn end(&mut self, out: &mut dyn Write) {
        if self.open {
            let _ = writeln!(out);
            self.open = false;
        }
    }
}

pub(crate) fn confirmed(
    yes: bool,
    interactive: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> bool {
    if yes {
        return true;
    }
    if !interactive {
        let _ = writeln!(
            out,
            "\nNothing was downloaded. This is not a terminal, so run the command again with --yes to confirm."
        );
        return false;
    }
    let _ = write!(out, "\nStart this download now? [y/N]: ");
    let _ = out.flush();
    let mut answer = String::new();
    input.read_line(&mut answer).is_ok()
        && matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Where the command reads its confirmation and writes its output.
pub struct Console<'a> {
    pub input: &'a mut dyn BufRead,
    pub out: &'a mut dyn Write,
    /// A terminal: ask for confirmation, and rewrite the progress line.
    pub interactive: bool,
}

/// Run one `argentum local` command. `cancel` resolves when the owner presses
/// Ctrl+C. Dropping the install at that point rolls it back, so a cancelled or
/// failed download leaves no file that counts as installed.
pub async fn run(
    command: LocalCommand,
    layout: &Layout,
    hardware: &HardwareInfo,
    source: &impl Source,
    console: Console<'_>,
    cancel: impl Future<Output = ()>,
) -> i32 {
    let Console {
        input,
        out,
        interactive,
    } = console;
    let memory = memory_facts(hardware);
    match command {
        // The caller runs these: they need Hugging Face or a workspace.
        LocalCommand::Hub(_) | LocalCommand::Use(_) => {
            let _ = writeln!(out, "{LOCAL_USAGE}");
            EXIT_FAILED
        }
        LocalCommand::Status { json } => {
            let choice = runtime_choice(hardware);
            let installed = runtime_installed(layout);
            let rows = model_rows(layout, &memory);
            if json {
                let value = serde_json::json!({
                    "runtime": {
                        "installed": installed,
                        "available": choice.artifact.is_some(),
                        "build": addon::LLAMA_CPP_RUNTIME.label,
                        "size_bytes": choice.artifact.map(|artifact| artifact.size_bytes),
                        "reason": choice.reason,
                        "install_command": "argentum local install-runtime",
                    },
                    "installed_models": rows.iter().filter(|row| row.installed).map(|row| row.pin.id).collect::<Vec<_>>(),
                });
                let _ = writeln!(out, "{value}");
            } else if installed {
                let _ = writeln!(
                    out,
                    "Local runtime: installed ({}).",
                    addon::LLAMA_CPP_RUNTIME.label
                );
                let count = rows.iter().filter(|row| row.installed).count();
                let _ = writeln!(
                    out,
                    "Models installed from the list: {count}. See them with: argentum local models"
                );
            } else if let Some(artifact) = choice.artifact {
                let _ = writeln!(
                    out,
                    "Local runtime: not installed (optional). It is {} to download.\nInstall it with: argentum local install-runtime",
                    size_text(artifact.size_bytes)
                );
            } else {
                let _ = writeln!(out, "Local runtime: not available here. {}", choice.reason);
            }
            EXIT_OK
        }
        LocalCommand::Models { json } => {
            let rows = model_rows(layout, &memory);
            if json {
                let models = rows
                    .iter()
                    .map(|row| {
                        serde_json::json!({
                            "id": row.pin.id,
                            "family": row.pin.family,
                            "quantization": row.pin.quant,
                            "size_bytes": row.pin.total_size_bytes(),
                            "fit": fit_badge(row.fit),
                            "fit_detail": row.fit.label(),
                            "installed": row.installed,
                            "source": row.pin.source,
                            "license": row.pin.license,
                        })
                    })
                    .collect::<Vec<_>>();
                let _ = writeln!(
                    out,
                    "{}",
                    serde_json::json!({ "fit_rule": FIT_RULE, "models": models })
                );
                return EXIT_OK;
            }
            let _ = writeln!(out, "{}", hardware_line(hardware));
            let _ = writeln!(
                out,
                "{:<48} {:<9} {:>9}  {:<14} STATE",
                "ID", "QUANT", "SIZE", "FIT"
            );
            for row in &rows {
                let _ = writeln!(
                    out,
                    "{:<48} {:<9} {:>9}  {:<14} {}",
                    row.pin.id,
                    row.pin.quant,
                    size_text(row.pin.total_size_bytes()),
                    fit_badge(row.fit),
                    if row.installed {
                        "installed"
                    } else {
                        "not installed"
                    }
                );
            }
            let _ = writeln!(
                out,
                "\n{FIT_RULE}\nDownload one with: argentum local download MODEL_ID"
            );
            EXIT_OK
        }
        LocalCommand::InstallRuntime { yes } => {
            let choice = runtime_choice(hardware);
            if choice.artifact.is_none() {
                let _ = writeln!(out, "{}", runtime_review_text(layout, &choice));
                return EXIT_FAILED;
            }
            if runtime_installed(layout) {
                let _ = writeln!(out, "The llama.cpp runtime is already installed.");
                return EXIT_OK;
            }
            let _ = writeln!(out, "{}", runtime_review_text(layout, &choice));
            if !confirmed(yes, interactive, input, out) {
                return EXIT_NOT_CONFIRMED;
            }
            let mut line = ProgressLine::new(interactive);
            let result = {
                let install = addon::install_runtime(
                    layout,
                    source,
                    check_runtime_archive,
                    |step, received, total| match step {
                        Step::CheckingSignature => {
                            let _ = writeln!(out, "Checking the publisher's signature.");
                        }
                        Step::Downloading(label) => line.update(out, label, received, total),
                        Step::Placing => {
                            line.end(out);
                            let _ = writeln!(out, "Checks passed. Putting the file in place.");
                        }
                    },
                );
                finish(install, cancel).await
            };
            line.end(out);
            report(result, out, "The llama.cpp runtime is installed. Starting a local model still asks for your approval.")
        }
        LocalCommand::Download { id, yes } => {
            let Some(pin) = addon::model(&id) else {
                let _ = writeln!(
                    out,
                    "{id} is not on the list. See the choices with: argentum local models"
                );
                return EXIT_FAILED;
            };
            let fit = model_fit(pin, &memory);
            if addon::status(layout).models.contains(&pin) {
                let _ = writeln!(out, "{} is already installed.", pin.label);
                return EXIT_OK;
            }
            let _ = writeln!(out, "{}", model_review_text(layout, pin, fit));
            if fit == LocalModelFit::TooLarge {
                let _ = writeln!(
                    out,
                    "\nThis model is too large for this computer. Pick a smaller quantization (see: argentum local models). Nothing was downloaded."
                );
                return EXIT_FAILED;
            }
            if !confirmed(yes, interactive, input, out) {
                return EXIT_NOT_CONFIRMED;
            }
            let mut line = ProgressLine::new(interactive);
            let result = {
                let install = addon::install_model(layout, pin, source, |step, received, total| {
                    if let Step::Downloading(label) = step {
                        line.update(out, label, received, total);
                    }
                });
                finish(install, cancel).await
            };
            line.end(out);
            report(
                result,
                out,
                &format!(
                    "Installed {}. Use it with: argentum local use {}",
                    pin.label, pin.id
                ),
            )
        }
    }
}

pub(crate) enum Outcome {
    Done,
    Failed(UpdateError),
    Cancelled,
}

pub(crate) async fn finish(
    install: impl Future<Output = Result<(), UpdateError>>,
    cancel: impl Future<Output = ()>,
) -> Outcome {
    tokio::pin!(install);
    tokio::pin!(cancel);
    tokio::select! {
        result = &mut install => match result {
            Ok(()) => Outcome::Done,
            Err(error) => Outcome::Failed(error),
        },
        () = &mut cancel => Outcome::Cancelled,
    }
}

pub(crate) fn report(outcome: Outcome, out: &mut dyn Write, success: &str) -> i32 {
    match outcome {
        Outcome::Done => {
            let _ = writeln!(out, "{success}");
            EXIT_OK
        }
        Outcome::Failed(error) => {
            let _ = writeln!(
                out,
                "The download did not finish: {error} Nothing was installed."
            );
            EXIT_FAILED
        }
        Outcome::Cancelled => {
            let _ = writeln!(
                out,
                "Cancelled. The partial download was removed and nothing was installed."
            );
            EXIT_CANCELLED
        }
    }
}

/// One line on this computer's memory and GPU, read locally and never sent.
pub fn hardware_line(hardware: &HardwareInfo) -> String {
    const GB: f64 = 1_000_000_000.0;
    let ram = if hardware.system_memory_bytes == 0 {
        "system memory could not be read".to_owned()
    } else {
        format!(
            "{:.0} GB of system memory",
            hardware.system_memory_bytes as f64 / GB
        )
    };
    let gpu = hardware.main_gpu().map_or_else(
        || "no GPU found".to_owned(),
        |gpu| {
            format!(
                "{} with {:.1} GB of GPU memory",
                gpu.name,
                gpu.dedicated_memory_bytes as f64 / GB
            )
        },
    );
    format!("This computer: {ram}, {gpu}. Read locally and never sent.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use argentum_platform::GpuInfo;
    use argentum_update::addon::Artifact;
    use std::path::PathBuf;

    const GB: u64 = 1_000_000_000;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn hub_and_use_commands_parse() {
        use crate::local_hub::HubCommand;
        let parse = |text: &str| parse_local_args(&words(text));
        assert_eq!(
            parse("search qwen coder"),
            Ok(LocalCommand::Hub(HubCommand::Search {
                query: "qwen coder".into()
            }))
        );
        assert_eq!(
            parse("download owner/name Q4_K_M --yes"),
            Ok(LocalCommand::Hub(HubCommand::Download {
                repo: "owner/name".into(),
                file: Some("Q4_K_M".into()),
                text_only: false,
                yes: true,
            }))
        );
        assert!(matches!(
            parse("download owner/name Q4_K_M --text-only"),
            Ok(LocalCommand::Hub(HubCommand::Download {
                text_only: true,
                ..
            }))
        ));
        assert!(parse("download qwen --text-only").is_err());
        assert_eq!(
            parse("use model.gguf --context 32K"),
            Ok(LocalCommand::Use(UseCommand {
                model: Some("model.gguf".into()),
                context_tokens: Some(32_768),
                ..UseCommand::default()
            }))
        );
        assert_eq!(parse("use"), Ok(LocalCommand::Use(UseCommand::default())));
        for text in [
            "search",
            "use a.gguf b.gguf",
            "use --context 7K",
            "use --context",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    fn machine(gpu_gb: Option<u64>, ram_gb: u64) -> HardwareInfo {
        HardwareInfo {
            system_memory_bytes: ram_gb * GB,
            gpus: gpu_gb
                .map(|gb| {
                    vec![GpuInfo {
                        name: "NVIDIA GeForce RTX 4060".into(),
                        dedicated_memory_bytes: gb * GB,
                    }]
                })
                .unwrap_or_default(),
        }
    }

    fn scratch(name: &str) -> (Layout, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "argentum-local-setup-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("scratch");
        (layout(&root).expect("layout"), root)
    }

    fn files(root: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![root.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    found.push(path);
                }
            }
        }
        found
    }

    /// A source that reports half the file, then either finishes or stalls.
    struct Stub {
        stall: bool,
    }

    impl Source for Stub {
        async fn fetch(
            &self,
            artifact: &Artifact,
            destination: &Path,
            progress: &mut impl FnMut(u64, Option<u64>),
        ) -> Result<(), UpdateError> {
            std::fs::create_dir_all(destination.parent().expect("parent")).expect("staging");
            progress(artifact.size_bytes / 2, Some(artifact.size_bytes));
            if self.stall {
                std::future::pending::<()>().await;
            }
            progress(artifact.size_bytes, Some(artifact.size_bytes));
            std::fs::write(destination, b"stub").expect("write");
            Ok(())
        }
    }

    fn run_command(
        command: LocalCommand,
        layout: &Layout,
        hardware: &HardwareInfo,
        stub: &Stub,
        input: &str,
        interactive: bool,
        cancel_after_ms: Option<u64>,
    ) -> (i32, String) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let mut output = Vec::new();
        let mut reader = std::io::Cursor::new(input.as_bytes().to_vec());
        let code = runtime.block_on(run(
            command,
            layout,
            hardware,
            stub,
            Console {
                input: &mut reader,
                out: &mut output,
                interactive,
            },
            async move {
                match cancel_after_ms {
                    Some(ms) => tokio::time::sleep(std::time::Duration::from_millis(ms)).await,
                    None => std::future::pending().await,
                }
            },
        ));
        (code, String::from_utf8(output).expect("utf8"))
    }

    #[test]
    fn arguments_parse_to_the_four_commands() {
        assert_eq!(
            parse_local_args(&words("status")),
            Ok(LocalCommand::Status { json: false })
        );
        assert_eq!(
            parse_local_args(&words("status --json")),
            Ok(LocalCommand::Status { json: true })
        );
        assert_eq!(
            parse_local_args(&words("models")),
            Ok(LocalCommand::Models { json: false })
        );
        assert_eq!(
            parse_local_args(&words("install-runtime --yes")),
            Ok(LocalCommand::InstallRuntime { yes: true })
        );
        assert_eq!(
            parse_local_args(&words("download Qwen3.5-4B-Q4_K_M.gguf")),
            Ok(LocalCommand::Download {
                id: "Qwen3.5-4B-Q4_K_M.gguf".into(),
                yes: false
            })
        );
        for bad in [
            "",
            "download",
            "download a b",
            "install-runtime --json",
            "status --yes",
            "models --nope",
            "wipe",
        ] {
            let error = parse_local_args(&words(bad)).expect_err(bad);
            assert!(
                error.contains("Usage") || error.contains("Unknown"),
                "{bad}: {error}"
            );
        }
    }

    #[test]
    fn sizes_read_plainly() {
        assert_eq!(size_text(34_403_304), "34.4 MB");
        assert_eq!(size_text(2_740_937_888), "2.74 GB");
        assert_eq!(
            host_of("https://huggingface.co/a/b/resolve/c/d.gguf"),
            "huggingface.co"
        );
    }

    #[test]
    fn percent_is_whole_and_capped() {
        assert_eq!(percent(0, Some(200)), Some(0));
        assert_eq!(percent(84, Some(200)), Some(42));
        assert_eq!(percent(999, Some(200)), Some(100));
        assert_eq!(percent(5, None), None);
        assert_eq!(percent(5, Some(0)), None);
    }

    #[test]
    fn fit_follows_gpu_memory_ram_and_size() {
        let find = |id: &str| addon::model(id).expect("listed");
        // 8 GB GPU, 32 GB RAM: small models fit on the GPU, Inkling needs offload.
        let memory = memory_facts(&machine(Some(8), 32));
        assert_eq!(
            model_fit(find("Qwen3.5-0.8B-Q8_0.gguf"), &memory),
            LocalModelFit::FullGpu
        );
        assert_eq!(
            model_fit(find("Qwen3.5-4B-Q4_K_M.gguf"), &memory),
            LocalModelFit::FullGpu
        );
        assert_eq!(
            model_fit(find("Inkling-2-Mini-AD-Q4_K.gguf"), &memory),
            LocalModelFit::Offload
        );
        // No GPU: everything that fits in memory runs on the CPU.
        let memory = memory_facts(&machine(None, 16));
        assert_eq!(
            model_fit(find("Qwen3.5-4B-Q4_K_M.gguf"), &memory),
            LocalModelFit::CpuOnly
        );
        // 8 GB of RAM leaves 4 GB after the reserve: Inkling cannot run.
        let memory = memory_facts(&machine(None, 8));
        assert_eq!(
            model_fit(find("Inkling-2-Mini-AD-Q4_K.gguf"), &memory),
            LocalModelFit::TooLarge
        );
        // A tiny GPU still offloads a small model when RAM allows.
        let memory = memory_facts(&machine(Some(2), 32));
        assert_eq!(
            model_fit(find("Qwen3.5-4B-Q8_0.gguf"), &memory),
            LocalModelFit::Offload
        );
        // A bigger quantization of the same model is never a better fit.
        let rank = |fit: LocalModelFit| match fit {
            LocalModelFit::FullGpu => 0,
            LocalModelFit::Offload => 1,
            LocalModelFit::CpuOnly => 1,
            LocalModelFit::TooLarge => 2,
        };
        let memory = memory_facts(&machine(Some(3), 16));
        let q3 = rank(model_fit(find("Qwen3.5-4B-Q3_K_M.gguf"), &memory));
        let q8 = rank(model_fit(find("Qwen3.5-4B-Q8_0.gguf"), &memory));
        assert!(q3 <= q8);
    }

    #[test]
    fn every_fit_has_a_badge_and_the_rule_is_documented() {
        for fit in [
            LocalModelFit::FullGpu,
            LocalModelFit::Offload,
            LocalModelFit::CpuOnly,
            LocalModelFit::TooLarge,
        ] {
            assert!(!fit_badge(fit).is_empty());
            assert!(!fit_tone(fit).is_empty());
        }
        assert!(FIT_RULE.contains("KV cache") && FIT_RULE.contains("offload"));
    }

    #[test]
    fn reviews_show_source_size_checks_and_destination_without_creating_files() {
        let (layout, root) = scratch("review");
        let hardware = machine(Some(8), 32);
        let pin = addon::model("Qwen3.5-4B-Q4_K_M.gguf").expect("model");
        let text = model_review_text(&layout, pin, model_fit(pin, &memory_facts(&hardware)));
        assert!(text.contains("huggingface.co"), "{text}");
        assert!(text.contains("2.74 GB"), "{text}");
        assert!(text.contains(pin.artifact.sha256), "{text}");
        assert!(text.contains("Fits fully on GPU"), "{text}");
        assert!(
            text.contains(&layout.models_dir.display().to_string()),
            "{text}"
        );
        assert!(text.contains("no publisher signature"), "{text}");
        if cfg!(all(windows, target_arch = "x86_64")) {
            let choice = runtime_choice(&hardware);
            let text = runtime_review_text(&layout, &choice);
            assert!(text.contains("github.com/ggml-org/llama.cpp"), "{text}");
            assert!(text.contains("39 MB") || text.contains("38.9 MB"), "{text}");
            assert!(text.contains("signed build attestation"), "{text}");
            assert!(text.contains("Vulkan"), "{text}");
            assert!(text.contains("no system settings change"), "{text}");
        }
        assert!(files(&root).is_empty(), "reviewing must not write files");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_list_shows_every_quantization_with_a_fit() {
        let (layout, root) = scratch("list");
        let hardware = machine(Some(8), 32);
        let (code, text) = run_command(
            LocalCommand::Models { json: false },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            true,
            None,
        );
        assert_eq!(code, EXIT_OK);
        for pin in addon::MODELS.iter() {
            assert!(text.contains(pin.id), "{text}");
        }
        assert!(
            text.contains("Fits on GPU") && text.contains("Needs offload"),
            "{text}"
        );
        let (_, json) = run_command(
            LocalCommand::Models { json: true },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            false,
            None,
        );
        let value: serde_json::Value = serde_json::from_str(json.trim()).expect("json");
        assert_eq!(
            value["models"].as_array().expect("models").len(),
            addon::MODELS.len()
        );
        assert_eq!(value["models"][0]["installed"], false);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_download_needs_confirmation_and_does_nothing_without_it() {
        let (layout, root) = scratch("confirm");
        let hardware = machine(Some(8), 32);
        let stub = Stub { stall: false };
        let command = || LocalCommand::Download {
            id: "Qwen3.5-0.8B-Q8_0.gguf".into(),
            yes: false,
        };
        // Not a terminal and no --yes.
        let (code, text) = run_command(command(), &layout, &hardware, &stub, "", false, None);
        assert_eq!(code, EXIT_NOT_CONFIRMED, "{text}");
        assert!(text.contains("--yes"), "{text}");
        // A terminal, answered no or with nothing.
        for answer in ["n\n", "\n", ""] {
            let (code, _) = run_command(command(), &layout, &hardware, &stub, answer, true, None);
            assert_eq!(code, EXIT_NOT_CONFIRMED, "{answer:?}");
        }
        assert!(files(&root).is_empty());
        // A typed yes starts it and shows a percentage.
        let (code, text) = run_command(command(), &layout, &hardware, &stub, "y\n", false, None);
        assert_eq!(
            code, EXIT_NOT_CONFIRMED,
            "a yes is only read on a terminal: {text}"
        );
        let (code, text) = run_command(command(), &layout, &hardware, &stub, "yes\n", true, None);
        assert_eq!(code, EXIT_OK, "{text}");
        assert!(text.contains("50%") && text.contains("100%"), "{text}");
        assert!(layout.models_dir.join("Qwen3.5-0.8B-Q8_0.gguf").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_yes_flag_skips_the_question_but_still_shows_the_review() {
        let (layout, root) = scratch("yes");
        let (code, text) = run_command(
            LocalCommand::Download {
                id: "Qwen3.5-0.8B-Q8_0.gguf".into(),
                yes: true,
            },
            &layout,
            &machine(Some(8), 32),
            &Stub { stall: false },
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_OK, "{text}");
        assert!(
            text.contains("huggingface.co") && text.contains("SHA-256"),
            "{text}"
        );
        assert!(!text.contains("[y/N]"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn ctrl_c_stops_the_transfer_and_leaves_no_file() {
        let (layout, root) = scratch("cancel");
        let (code, text) = run_command(
            LocalCommand::Download {
                id: "Qwen3.5-0.8B-Q8_0.gguf".into(),
                yes: true,
            },
            &layout,
            &machine(Some(8), 32),
            &Stub { stall: true },
            "",
            false,
            Some(150),
        );
        assert_eq!(code, EXIT_CANCELLED, "{text}");
        assert!(text.contains("50%"), "it was under way: {text}");
        assert!(text.contains("Cancelled"), "{text}");
        assert!(files(&root).is_empty(), "{:?}", files(&root));
        assert!(addon::status(&layout).models.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unknown_and_too_large_models_start_no_download() {
        let (layout, root) = scratch("refuse");
        let stub = Stub { stall: false };
        let (code, text) = run_command(
            LocalCommand::Download {
                id: "nope.gguf".into(),
                yes: true,
            },
            &layout,
            &machine(Some(8), 32),
            &stub,
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_FAILED, "{text}");
        let (code, text) = run_command(
            LocalCommand::Download {
                id: "Inkling-2-Mini-AD-Q4_K.gguf".into(),
                yes: true,
            },
            &layout,
            &machine(None, 8),
            &stub,
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_FAILED, "{text}");
        assert!(text.contains("too large"), "{text}");
        assert!(files(&root).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_runtime_that_is_not_llama_cpp_is_rejected_and_not_installed() {
        if !cfg!(all(windows, target_arch = "x86_64")) {
            return;
        }
        let (layout, root) = scratch("runtime-bad");
        let hardware = machine(Some(8), 32);
        let (code, _) = run_command(
            LocalCommand::InstallRuntime { yes: false },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_NOT_CONFIRMED);
        let (code, text) = run_command(
            LocalCommand::InstallRuntime { yes: true },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_FAILED, "{text}");
        assert!(text.contains("Nothing was installed"), "{text}");
        assert!(!runtime_installed(&layout));
        assert!(files(&root).is_empty(), "{:?}", files(&root));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn status_says_how_to_install_when_no_runtime_is_present() {
        let (layout, root) = scratch("status");
        let hardware = machine(Some(8), 32);
        let (code, text) = run_command(
            LocalCommand::Status { json: false },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            false,
            None,
        );
        assert_eq!(code, EXIT_OK);
        if cfg!(all(windows, target_arch = "x86_64")) {
            assert!(text.contains("argentum local install-runtime"), "{text}");
        }
        let (_, json) = run_command(
            LocalCommand::Status { json: true },
            &layout,
            &hardware,
            &Stub { stall: false },
            "",
            false,
            None,
        );
        let value: serde_json::Value = serde_json::from_str(json.trim()).expect("json");
        assert_eq!(value["runtime"]["installed"], false);
        let _ = std::fs::remove_dir_all(root);
    }
}
