// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::env;
use std::future::Future;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "artifacts")]
mod artifact_cli;
mod command_catalog;
mod doctor_cli;
#[cfg(feature = "extensions")]
mod extension_browser_cli;
#[cfg(feature = "extensions")]
mod extension_cli;
#[cfg(feature = "extensions")]
mod extension_draft;
mod import_cli;
mod json_contract;
mod local_readiness;
#[cfg(feature = "extensions")]
mod market_cli;
mod model_picker;
mod run_follow;

use argentum_cli::onboarding::{
    GuidanceLevel, OnboardingCredentialState, OnboardingSnapshot, OnboardingStep, SetupState,
};
use argentum_cli::protocol::{ResponseEnvelope, ServerPayload, PROTOCOL_VERSION};
use argentum_cli::server::serve_jsonl;
use argentum_cli::tui::prompt_provider_secret;
use argentum_cli::tui::{run_interactive, run_line_session, TuiOptions};
use argentum_cli::{CommandHost, HostConfig};
use argentum_domain::{
    AppCommand, AppEvent, HarnessCapabilityKind, ProviderCatalogSource, ProviderModel,
    SessionArchiveFilter,
};
use argentum_platform::AppPaths;
use argentum_providers::{
    download_local_model, install_local_runtime, local_model_offers, local_runtime_bundle_path,
    local_runtime_offers, runtime_bundle_is_valid, LocalRuntimeClient, LocalRuntimeLaunchApproval,
    LocalRuntimeLaunchPlan, PreparedLocalRuntime,
};
use argentum_security::SecretValue;
use argentum_store::Store;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};

fn main() -> ExitCode {
    const CLI_MAIN_STACK_BYTES: usize = 8 * 1024 * 1024;
    match std::thread::Builder::new()
        .name("argentum-cli-main".into())
        .stack_size(CLI_MAIN_STACK_BYTES)
        .spawn(run_main)
    {
        Ok(worker) => match worker.join() {
            Ok(code) => code,
            Err(_) => {
                eprintln!("argentum: CLI runtime thread terminated unexpectedly");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("argentum: failed to start CLI runtime thread: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The percentage `compact --at` saves, with or without a percent sign.
fn parse_compact_percent(value: &str) -> Result<u8, String> {
    use argentum_domain::run_budget::{MAX_COMPACT_PERCENT, MIN_COMPACT_PERCENT};
    value
        .trim_end_matches('%')
        .parse::<u8>()
        .ok()
        .filter(|percent| (MIN_COMPACT_PERCENT..=MAX_COMPACT_PERCENT).contains(percent))
        .ok_or_else(|| "compact --at takes a percentage from 20 to 95".to_owned())
}

/// Takes `--tool-limit name=value` pairs out of the arguments. The flag applies
/// to every command, so no command has to parse it. A value that does not
/// parse or lies outside its range is an error, not a clamped value.
fn split_tool_limit_flags(
    args: Vec<String>,
) -> Result<
    (
        Vec<String>,
        argentum_domain::tool_limits::ToolLimitOverrides,
    ),
    String,
> {
    let mut rest = Vec::with_capacity(args.len());
    let mut overrides = argentum_domain::tool_limits::ToolLimitOverrides::default();
    let mut values = args.into_iter();
    while let Some(arg) = values.next() {
        let value = if arg == "--tool-limit" {
            values
                .next()
                .ok_or_else(|| "--tool-limit needs name=value".to_owned())?
        } else if let Some(value) = arg.strip_prefix("--tool-limit=") {
            value.to_owned()
        } else {
            rest.push(arg);
            continue;
        };
        let parsed = argentum_domain::tool_limits::ToolLimits::parse_override(&value)
            .map_err(|error| format!("--tool-limit {value}: {error}"))?;
        // Check the range now; the value is refused, not clamped.
        argentum_domain::tool_limits::ToolLimits::for_context_window(None)
            .with_overrides(parsed)
            .map_err(|error| format!("--tool-limit {value}: {error}"))?;
        overrides = overrides.merged_with(parsed);
    }
    Ok((rest, overrides))
}

#[tokio::main]
async fn run_main() -> ExitCode {
    let raw_os_args: Vec<std::ffi::OsString> = env::args_os().skip(1).collect();
    let raw_args: Vec<String> = raw_os_args
        .iter()
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let raw_args = match split_tool_limit_flags(raw_args) {
        Ok((rest, overrides)) => {
            argentum_cli::set_command_line_tool_limits(overrides);
            rest
        }
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let json_requested = raw_args.iter().any(|value| value == "--json");
    let command_path = command_path_from_args(&raw_args);

    #[cfg(feature = "benchmark-unattended")]
    if raw_args.first().map(String::as_str) == Some("benchmark-run") {
        return match run_benchmark_task(raw_args[1..].to_vec()).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => finish_command_error(error, "benchmark-run", json_requested),
        };
    }

    if raw_args.first().map(String::as_str) == Some("artifacts") {
        #[cfg(feature = "artifacts")]
        {
            let arguments = raw_os_args
                .iter()
                .skip(1)
                .cloned()
                .map(|value| {
                    value
                        .into_string()
                        .map_err(|_| "artifact arguments must be UTF-8".to_owned())
                })
                .collect::<Result<Vec<_>, _>>();
            return match arguments {
                Ok(arguments) => match artifact_cli::run(arguments).await {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => finish_command_error(error, &command_path, json_requested),
                },
                Err(message) => finish_message_error(&message, &command_path, json_requested),
            };
        }
        #[cfg(not(feature = "artifacts"))]
        {
            return finish_feature_unavailable(
                "this build omits optional local artifacts",
                &command_path,
                json_requested,
            );
        }
    }
    let family = raw_args.first().map(String::as_str);
    if matches!(family, Some("extensions" | "market")) {
        #[cfg(feature = "extensions")]
        {
            let is_market = family == Some("market");
            let values = raw_os_args
                .iter()
                .skip(1)
                .cloned()
                .map(|value| {
                    value
                        .into_string()
                        .map_err(|_| "extension arguments must be UTF-8".to_owned())
                })
                .collect::<Result<Vec<_>, _>>();
            return match values {
                Ok(values) => {
                    let done = if is_market {
                        market_cli::run(values).await
                    } else {
                        extension_cli::run(values).await
                    };
                    match done {
                        Ok(()) => ExitCode::SUCCESS,
                        Err(error) => finish_command_error(error, &command_path, json_requested),
                    }
                }
                Err(message) => finish_message_error(&message, &command_path, json_requested),
            };
        }
        #[cfg(not(feature = "extensions"))]
        {
            // `extensions browser status` is documented to always print JSON.
            return finish_feature_unavailable(
                "this build omits optional extensions; use an extensions-enabled artifact",
                &command_path,
                json_requested || command_path == "extensions browser status",
            );
        }
    }
    match parse_args(raw_os_args.iter().cloned()) {
        Ok(Arguments::Help(None)) => {
            print_help();
            ExitCode::SUCCESS
        }
        Ok(Arguments::Help(Some(topic))) => match topic_help(&topic) {
            Some(text) => {
                print!("{text}");
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("argentum: unknown command '{topic}'\nRun 'argentum help' for usage.");
                ExitCode::from(2)
            }
        },
        Ok(Arguments::Version) => {
            print_version();
            ExitCode::SUCCESS
        }
        Ok(arguments) => match run(arguments).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(error_value) => finish_command_error(error_value, &command_path, json_requested),
        },
        Err(message) => {
            if json_requested {
                // A parse failure is an argument error unless it names a more specific code.
                let code = match json_contract::classify_error(&message) {
                    "command_failed" => "invalid_argument",
                    other => other,
                };
                let envelope = json_contract::JsonErrorEnvelope::new(&command_path, code, &message);
                json_contract::emit(&envelope);
                ExitCode::from(2)
            } else {
                eprintln!("argentum: {message}");
                eprintln!("Run 'argentum help' for usage.");
                ExitCode::from(2)
            }
        }
    }
}

fn command_path_from_args(args: &[String]) -> String {
    let tokens = args
        .iter()
        .take_while(|value| !value.starts_with('-'))
        .map(String::as_str)
        .collect::<Vec<_>>();
    let mut best: Option<&'static [&'static str]> = None;
    for entry in command_catalog::COMMANDS {
        let matches = entry.path.len() <= tokens.len()
            && entry
                .path
                .iter()
                .zip(tokens.iter())
                .all(|(segment, token)| segment == token);
        if matches && best.is_none_or(|current| entry.path.len() > current.len()) {
            best = Some(entry.path);
        }
    }
    if let Some(path) = best {
        return path.join(" ");
    }
    let fallback = args
        .iter()
        .take(3)
        .filter(|value| !value.starts_with('-'))
        .cloned()
        .collect::<Vec<_>>();
    if fallback.is_empty() {
        "cli".into()
    } else {
        fallback.join(" ")
    }
}

/// Turn the store's "record is not in this project" failures into a plain
/// "not found" message. Any other failure is returned unchanged.
fn missing_record(
    kind: &str,
    id: impl std::fmt::Display,
    error: impl std::fmt::Display,
) -> Box<dyn std::error::Error> {
    let text = error.to_string();
    if text.contains("does not belong to the current project")
        || text.contains("review run unavailable in this scope")
        || text.contains("does not exist in this project")
    {
        format!("{kind} not found: {id}").into()
    } else {
        text.into()
    }
}

fn finish_command_error(error: Box<dyn std::error::Error>, command: &str, json: bool) -> ExitCode {
    if error.downcast_ref::<json_contract::JsonEmitted>().is_some()
        || error
            .to_string()
            .contains("structured JSON failure was already emitted")
    {
        return ExitCode::FAILURE;
    }
    if json {
        json_contract::emit(&json_contract::JsonErrorEnvelope::from_message(
            command,
            &error.to_string(),
        ));
    } else {
        eprintln!("argentum: {error}");
    }
    ExitCode::FAILURE
}

#[cfg(not(all(feature = "extensions", feature = "artifacts")))]
fn finish_feature_unavailable(message: &str, command: &str, json: bool) -> ExitCode {
    if json {
        json_contract::emit(&json_contract::JsonErrorEnvelope::new(
            command,
            "feature_unavailable",
            message,
        ));
    } else {
        eprintln!("argentum: {message}");
    }
    ExitCode::FAILURE
}

#[cfg(any(feature = "extensions", feature = "artifacts"))]
fn finish_message_error(message: &str, command: &str, json: bool) -> ExitCode {
    if json {
        json_contract::emit(&json_contract::JsonErrorEnvelope::from_message(
            command, message,
        ));
    } else {
        eprintln!("argentum: {message}");
    }
    ExitCode::FAILURE
}

async fn start_active_host(config: HostConfig) -> Result<CommandHost, argentum_cli::HostError> {
    CommandHost::start_composed(config).await
}

async fn with_one_shot_host<T, F>(
    config: HostConfig,
    operation: F,
) -> Result<T, Box<dyn std::error::Error>>
where
    F: for<'host> FnOnce(
        &'host CommandHost,
    ) -> Pin<
        Box<dyn Future<Output = Result<T, Box<dyn std::error::Error>>> + 'host>,
    >,
{
    let mut host = start_active_host(config).await?;
    host.disconnect_approval_responder();
    let operation_result = operation(&host).await;
    let shutdown_result = host.shutdown().await;
    finish_host_operation(operation_result, shutdown_result)
}

fn finish_host_operation<T>(
    operation_result: Result<T, Box<dyn std::error::Error>>,
    shutdown_result: Result<(), argentum_cli::HostError>,
) -> Result<T, Box<dyn std::error::Error>> {
    match (operation_result, shutdown_result) {
        (Ok(value), Ok(())) => Ok(value),
        (Err(operation_error), Ok(())) => Err(operation_error),
        (Ok(_), Err(shutdown_error)) => Err(Box::new(shutdown_error)),
        (Err(operation_error), Err(shutdown_error)) => Err(io::Error::other(format!(
            "command failed: {operation_error}; runtime shutdown failed: {shutdown_error}"
        ))
        .into()),
    }
}

/// Whether a command ran with writable host ownership or only read the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HostAccess {
    Writable,
    ReadOnly,
}

impl HostAccess {
    const fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly)
    }
}

const READ_ONLY_NOTICE: &str =
    "Read-only: another Argentum host owns this database. Nothing was saved.";

/// Runs a command that only reads. When another Argentum host owns the database,
/// the command reads it read-only instead of failing. Commands that write must
/// keep using `with_one_shot_host`.
async fn with_host_or_read_only<T, F>(
    config: HostConfig,
    operation: F,
) -> Result<(T, HostAccess), Box<dyn std::error::Error>>
where
    F: for<'host> FnOnce(
        &'host CommandHost,
        HostAccess,
    ) -> Pin<
        Box<dyn Future<Output = Result<T, Box<dyn std::error::Error>>> + 'host>,
    >,
{
    match start_active_host(config.clone()).await {
        Ok(mut host) => {
            host.disconnect_approval_responder();
            let operation_result = operation(&host, HostAccess::Writable).await;
            let shutdown_result = host.shutdown().await;
            finish_host_operation(operation_result, shutdown_result)
                .map(|value| (value, HostAccess::Writable))
        }
        Err(argentum_cli::HostError::Store(argentum_store::StoreError::HostOwnershipLive)) => {
            let host = CommandHost::inspect_existing(config)?;
            let value = operation(&host, HostAccess::ReadOnly).await?;
            Ok((value, HostAccess::ReadOnly))
        }
        Err(error) => Err(error.into()),
    }
}

enum FinalResultOutput {
    Result(Box<argentum_domain::final_result::FinalRunResult>),
    Error { code: &'static str, message: String },
}

fn final_result_output_value(output: &FinalResultOutput) -> serde_json::Value {
    match output {
        FinalResultOutput::Result(result) => {
            serde_json::to_value(result).expect("final result is serializable")
        }
        FinalResultOutput::Error { code, message } => serde_json::json!({
            "schema_version": argentum_domain::final_result::FINAL_RESULT_SCHEMA_VERSION,
            "final": false,
            "error": {
                "code": code,
                "message": message,
            }
        }),
    }
}

async fn write_final_result_value(
    value: &serde_json::Value,
) -> Result<(), Box<dyn std::error::Error>> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > argentum_domain::final_result::FINAL_RESULT_MAX_BYTES {
        return Err("final result exceeds the bounded output size".into());
    }
    let mut stdout = tokio::io::stdout();
    stdout.write_all(&bytes).await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}

fn run_identity(event: &argentum_domain::AppEvent) -> Option<argentum_domain::RunId> {
    match event {
        argentum_domain::AppEvent::RunStatusChanged { run_id, .. }
        | argentum_domain::AppEvent::RunError { run_id, .. } => Some(*run_id),
        _ => None,
    }
}

/// Watches events while `dispatch` runs, so the run identity is captured as
/// soon as the run starts. A long run emits more events than the broadcast
/// channel holds, so reading them only afterwards would lose the first ones.
async fn dispatch_and_capture_run_id<T>(
    mut events: tokio::sync::broadcast::Receiver<argentum_domain::AppEvent>,
    dispatch: impl Future<Output = T>,
) -> (T, Option<argentum_domain::RunId>) {
    use tokio::sync::broadcast::error::{RecvError, TryRecvError};
    let mut run_id = None;
    let mut watching = true;
    tokio::pin!(dispatch);
    let result = loop {
        tokio::select! {
            result = &mut dispatch => break result,
            event = events.recv(), if watching && run_id.is_none() => match event {
                Ok(event) => run_id = run_identity(&event),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => watching = false,
            },
        }
    };
    while run_id.is_none() {
        match events.try_recv() {
            Ok(event) => run_id = run_identity(&event),
            Err(TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    (result, run_id)
}

async fn run_final_result_command(
    options: CommonOptions,
    prompt: String,
    answer_schema: Option<String>,
    expected_sha256: Option<argentum_domain::Sha256Digest>,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    let operation = with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let events = client.subscribe();
            let command = match answer_schema {
                Some(answer_schema) => AppCommand::SubmitTaskWithAnswerSchema {
                    prompt,
                    answer_schema,
                    expected_sha256,
                },
                None => AppCommand::SubmitTask { prompt },
            };
            let (command_result, run_id) =
                dispatch_and_capture_run_id(events, client.dispatch(command)).await;
            let output = match run_id {
                Some(run_id) => match host.final_run_result(run_id)? {
                    Some(result) => FinalResultOutput::Result(Box::new(result)),
                    None => FinalResultOutput::Error {
                        code: "run_result_unavailable",
                        message: "the admitted run has no committed result projection".into(),
                    },
                },
                None if command_result.is_err() => FinalResultOutput::Error {
                    code: "pre_admission_failed",
                    message: command_result
                        .err()
                        .map(|error| error.to_string())
                        .unwrap_or_else(|| "task admission failed".into()),
                },
                None => FinalResultOutput::Error {
                    code: "run_identity_unavailable",
                    message: "the task completed without a committed run identity".into(),
                },
            };
            Ok::<FinalResultOutput, Box<dyn std::error::Error>>(output)
        })
    })
    .await;

    let output = match operation {
        Ok(output) => output,
        Err(error) => FinalResultOutput::Error {
            code: "final_result_unavailable",
            message: error.to_string(),
        },
    };
    let value = final_result_output_value(&output);
    write_final_result_value(&value).await?;
    match output {
        FinalResultOutput::Result(result)
            if result.run_state == argentum_domain::final_result::FinalRunState::Complete =>
        {
            Ok(())
        }
        FinalResultOutput::Result(result) => Err(format!(
            "run settled with {}",
            serde_json::to_string(&result.run_state)?
        )
        .into()),
        FinalResultOutput::Error { message, .. } => Err(message.into()),
    }
}

async fn run_result_lookup_command(
    options: CommonOptions,
    run_id: argentum_domain::RunId,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = options
        .database
        .clone()
        .unwrap_or(AppPaths::discover()?.database);
    let output = match Store::open_existing_read_only(&database) {
        Ok(store) => match store.resolve_existing_workspace(&options.workspace) {
            Ok(resolution) => {
                match store.final_run_result(resolution.snapshot.project.id, run_id)? {
                    Some(result) => FinalResultOutput::Result(Box::new(result)),
                    None => FinalResultOutput::Error {
                        code: "run_not_available_in_project",
                        message: "the run is not available in the requested project".into(),
                    },
                }
            }
            Err(error) => FinalResultOutput::Error {
                code: "workspace_lookup_failed",
                message: error.to_string(),
            },
        },
        Err(error) => FinalResultOutput::Error {
            code: "read_only_lookup_failed",
            message: error.to_string(),
        },
    };
    let value = final_result_output_value(&output);
    write_final_result_value(&value).await?;
    match output {
        FinalResultOutput::Result(result)
            if result.run_state == argentum_domain::final_result::FinalRunState::Complete =>
        {
            Ok(())
        }
        FinalResultOutput::Result(result) => Err(format!(
            "run is not final: {}",
            serde_json::to_string(&result.run_state)?
        )
        .into()),
        FinalResultOutput::Error { message, .. } => Err(message.into()),
    }
}

async fn run_diagnostics_command(
    options: CommonOptions,
    run_id: argentum_domain::RunId,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = options
        .database
        .clone()
        .unwrap_or(AppPaths::discover()?.database);
    let store = Store::open_existing_read_only(&database)?;
    let resolution = store.resolve_existing_workspace(&options.workspace)?;
    let report = store
        .run_diagnostics(resolution.snapshot.project.id, None, run_id)?
        .ok_or("the run is not available in the requested project")?;
    if json {
        let output = serde_json::to_vec(&report)?;
        if output.len() > argentum_store::RUN_DIAGNOSTICS_MAX_JSON_BYTES {
            return Err("run diagnostics output exceeds the JSON size limit".into());
        }
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&output).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    } else {
        println!("{}", argentum_store::format_run_diagnostics_human(&report));
    }
    Ok(())
}

async fn run_instruction_preview_command(
    config: HostConfig,
    directory: String,
) -> Result<(), Box<dyn std::error::Error>> {
    let preview = match start_active_host(config.clone()).await {
        Ok(mut host) => {
            host.disconnect_approval_responder();
            let result = host
                .instruction_preview(&directory)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error>);
            finish_host_operation(result, host.shutdown().await)?
        }
        Err(argentum_cli::HostError::Store(argentum_store::StoreError::HostOwnershipLive)) => {
            CommandHost::inspect_existing_instructions(config, &directory)?
        }
        Err(error) => return Err(error.into()),
    };
    println!("{}", serde_json::to_string_pretty(&preview)?);
    Ok(())
}

async fn run_context_preview_command(config: HostConfig) -> Result<(), Box<dyn std::error::Error>> {
    let preview = match start_active_host(config.clone()).await {
        Ok(mut host) => {
            host.disconnect_approval_responder();
            let result = host
                .context_preview()
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error>);
            finish_host_operation(result, host.shutdown().await)
        }
        Err(argentum_cli::HostError::Store(argentum_store::StoreError::HostOwnershipLive)) => {
            CommandHost::inspect_existing_context(config)
                .map_err(|error| Box::new(error) as Box<dyn std::error::Error>)
        }
        Err(error) => Err(error.into()),
    };
    match preview {
        Ok(preview) => println!("{}", serde_json::to_string_pretty(&preview)?),
        Err(error) => {
            println!(
                "{}",
                serde_json::json!({"kind":"current_preview_error", "status":"failed", "reason":error.to_string()})
            );
            return Err(json_contract::JsonEmitted.into());
        }
    }
    Ok(())
}

async fn run(arguments: Arguments) -> Result<(), Box<dyn std::error::Error>> {
    argentum_cli::voice_setup::find();
    match arguments {
        Arguments::LocalChat { options, text_only } => {
            if options.non_interactive || !io::stdin().is_terminal() || !io::stdout().is_terminal()
            {
                return Err(setup_error("local chat requires an interactive terminal"));
            }
            let mut config = if options.isolated {
                HostConfig::in_memory(options.workspace.clone())
            } else {
                HostConfig::discover_local_only(options.workspace.clone())?
            };
            if let Some(database) = options.database {
                config.database = Some(database);
            }
            config.model = options.model;
            let host = start_active_host(config).await?;
            if text_only {
                run_local_chat_host(host, false).await?;
            } else {
                run_local_coding_host(host, options.no_color).await?;
            }
        }
        Arguments::TerminalDiagnostic { output } => {
            argentum_cli::tui::run_terminal_diagnostic(&output, || async {
                let mut reader = BufReader::new(tokio::io::stdin());
                let mut writer = tokio::io::stdout();
                read_setup_line(
                    &mut reader,
                    &mut writer,
                    "Synthetic setup reader (abc, then Enter): ",
                )
                .await
                .map_err(|error| io::Error::other(error.to_string()))
            })
            .await?;
        }
        Arguments::Unavailable { message } => return Err(message.into()),
        Arguments::Interactive { options } => {
            let no_color = options.no_color;
            let non_interactive = options.non_interactive;
            let tui_options = TuiOptions {
                no_color,
                force_non_interactive: non_interactive,
            };
            if non_interactive || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
                let host = start_active_host(options.clone().host_config()?).await?;
                let mut reader = BufReader::new(tokio::io::stdin());
                let mut writer = tokio::io::stdout();
                let prepared = Box::pin(ensure_onboarding_with_io(
                    host,
                    options,
                    &mut reader,
                    &mut writer,
                    false,
                ))
                .await?;
                if prepared.local_chat {
                    run_local_chat_host(prepared.host, true).await?;
                } else {
                    Box::pin(run_line_session(prepared.host, reader, writer, tui_options)).await?;
                }
            } else {
                let prepared = ensure_onboarding(options.clone()).await?;
                if prepared.local_chat {
                    run_local_chat_host(prepared.host, false).await?;
                } else {
                    let mut reader = BufReader::new(tokio::io::stdin());
                    let mut writer = tokio::io::stdout();
                    maybe_activate_local_runtime(
                        &prepared.host,
                        None,
                        &mut reader,
                        &mut writer,
                        true,
                    )
                    .await?;
                    ensure_local_coding_budget(&prepared.host)?;
                    run_interactive(prepared.host, tui_options).await?;
                }
            }
        }
        Arguments::Setup { options, json } => {
            run_setup_command(options, json).await?;
        }
        Arguments::Serve(options) => {
            let host = start_active_host(options.host_config()?).await?;
            serve_jsonl(
                host,
                BufReader::new(tokio::io::stdin()),
                tokio::io::stdout(),
            )
            .await?;
        }
        Arguments::Run {
            options,
            prompt,
            json,
            goal_id,
            skill,
            images,
            files,
            plan,
            worktree,
            final_result,
            answer_schema,
            answer_schema_sha256,
        } => {
            if skill.is_some() && goal_id.is_some() {
                return Err("--skill cannot be combined with --goal".into());
            }
            if !images.is_empty() && (skill.is_some() || goal_id.is_some() || final_result) {
                return Err(
                    "--image cannot be combined with --skill, --goal or --final-result".into(),
                );
            }
            if !files.is_empty() && (skill.is_some() || goal_id.is_some() || final_result) {
                return Err(
                    "--file cannot be combined with --skill, --goal or --final-result".into(),
                );
            }
            let images = read_image_attachments(&images)?;
            let files = read_file_attachments(&files)?;
            if final_result {
                if json {
                    return Err(
                        "--final-result cannot be combined with --json; it emits one result envelope"
                            .into(),
                    );
                }
                if goal_id.is_some() || skill.is_some() {
                    return Err("--final-result supports ordinary tasks only".into());
                }
                return run_final_result_command(
                    options,
                    prompt,
                    answer_schema,
                    answer_schema_sha256,
                )
                .await;
            }
            let allow_local_runtime = direct_local_user_interaction(
                options.non_interactive,
                json,
                io::stdin().is_terminal(),
                io::stdout().is_terminal(),
            );
            let config = options.host_config()?;
            with_one_shot_host(config, move |host| Box::pin(async move {
                if allow_local_runtime {
                    let mut reader = BufReader::new(tokio::io::stdin());
                    let mut writer = tokio::io::stdout();
                    maybe_activate_local_runtime(
                        host,
                        None,
                        &mut reader,
                        &mut writer,
                        true,
                    )
                    .await?;
                }
                let request_id = "run-1".to_owned();
                let client = host.client();
                let owner = host.local_handle();
                if worktree {
                    owner.dispatch(AppCommand::NewSession).await?;
                    let session_id = host
                        .workspace_snapshot()?
                        .active_session_id
                        .ok_or("This project has no session yet.")?;
                    let command = AppCommand::SetChatWorktree { session_id, on: true };
                    owner.dispatch(command).await?;
                }
                if let Some(plan) = plan {
                    let session = host
                        .workspace_snapshot()?
                        .active_session_id
                        .ok_or("This project has no session yet.")?;
                    match plan {
                        PlanStep::First => owner.plan_first(session, true)?,
                        PlanStep::Start => {
                            if !owner.accept_plan(session)? {
                                return Err("This session has no plan to carry out. Make one with --plan.".into());
                            }
                        }
                    }
                }
                let mut events = client.subscribe();
                if json {
                    let mut stdout = tokio::io::stdout();
                    let sequence = AtomicU64::new(0);
                    write_machine_response(
                        &mut stdout,
                        &sequence,
                        Some(request_id.clone()),
                        ServerPayload::CommandAccepted,
                    )
                    .await?;
                    let command = async { if let Some(goal_id) = goal_id { owner.submit_goal_task(prompt, goal_id).await } else { client.dispatch(task_command_with_files(prompt, skill, images.clone(), files.clone())).await } };
                    tokio::pin!(command);
                    let mut tail = run_follow::RunTail::default();
                    loop {
                        tokio::select! {
                            result = &mut command => {
                                let payload = match &result {
                                    Ok(()) => ServerPayload::CommandCompleted,
                                    Err(error_value) => ServerPayload::host_command_failed(error_value),
                                };
                                loop {
                                    use tokio::sync::broadcast::error::TryRecvError;
                                    match events.try_recv() {
                                        Ok(event) => {
                                            tail.observe(&event);
                                            write_machine_response(
                                                &mut stdout,
                                                &sequence,
                                                None,
                                                ServerPayload::event(event),
                                            ).await?;
                                        }
                                        Err(TryRecvError::Lagged(skipped)) => {
                                            tail.lagged += skipped;
                                            write_machine_response(
                                                &mut stdout,
                                                &sequence,
                                                None,
                                                ServerPayload::error(
                                                    "event_lagged",
                                                    format!("event subscriber lagged by {skipped} events"),
                                                    true,
                                                ),
                                            ).await?;
                                        }
                                        Err(TryRecvError::Empty | TryRecvError::Closed) => break,
                                    }
                                }
                                // The stored result carries the answer the lost
                                // events would have streamed.
                                if let Some(run_id) = tail.run_to_recover() {
                                    if let Some(stored) = host.final_run_result(run_id)? {
                                        write_machine_response(
                                            &mut stdout,
                                            &sequence,
                                            None,
                                            ServerPayload::event(AppEvent::RunResultSnapshot {
                                                run_id,
                                                result: Some(Box::new(stored)),
                                                error: String::new(),
                                            }),
                                        ).await?;
                                    }
                                }
                                write_machine_response(
                                    &mut stdout,
                                    &sequence,
                                    Some(request_id),
                                    payload,
                                ).await?;
                                if result.is_err() {
                                    return Err(json_contract::JsonEmitted.into());
                                }
                                break;
                            }
                            event = events.recv() => {
                                match event {
                                    Ok(event) => {
                                        tail.observe(&event);
                                        write_machine_response(
                                            &mut stdout,
                                            &sequence,
                                            None,
                                            ServerPayload::event(event),
                                        ).await?;
                                    }
                                    Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                                        tail.lagged += skipped;
                                        write_machine_response(
                                            &mut stdout,
                                            &sequence,
                                            None,
                                            ServerPayload::error(
                                                "event_lagged",
                                                format!("event subscriber lagged by {skipped} events"),
                                                true,
                                            ),
                                        ).await?;
                                    }
                                    Err(tokio::sync::broadcast::error::RecvError::Closed) => {}
                                }
                            }
                        }
                    }
                } else {
                    let command = async { if let Some(goal_id) = goal_id { owner.submit_goal_task(prompt, goal_id).await } else { client.dispatch(task_command_with_files(prompt, skill, images.clone(), files.clone())).await } };
                    run_follow::follow_run(
                        &mut events,
                        command,
                        |run_id| {
                            host.final_run_result(run_id)
                                .ok()
                                .flatten()
                                .and_then(|stored| stored.answer.text)
                        },
                        |output| match output {
                            run_follow::RunOutput::Event(event) => print_human_event(*event),
                            run_follow::RunOutput::Notice(notice) => eprintln!("{notice}"),
                        },
                    )
                    .await?;
                }
                Ok::<(), Box<dyn std::error::Error>>(())
            }))
            .await?;
        }
        Arguments::Result { options, run_id } => {
            run_result_lookup_command(options, run_id).await?;
        }
        Arguments::Diagnostics {
            options,
            run_id,
            json,
        } => {
            run_diagnostics_command(options, run_id, json).await?;
        }
        Arguments::Skills {
            options,
            action,
            json,
        } => {
            let workspace = options.workspace.clone();
            let config = HostConfig::in_memory(workspace);
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    match action {
                        SkillAction::List => {
                            let catalog = host.skill_catalog()?;
                            if json {
                                println!(
                                    "{}",
                                    serde_json::to_string(&serde_json::json!({
                                        "protocol_version": PROTOCOL_VERSION,
                                        "workspace": display_workspace(host.workspace_root()),
                                        "complete": catalog.complete,
                                        "skills": catalog.entries.iter().map(skill_summary_json).collect::<Vec<_>>(),
                                    }))?
                                );
                            } else {
                                println!("Workspace: {}", display_workspace(host.workspace_root()));
                                println!("Skills: {}", if catalog.complete { "complete" } else { "incomplete" });
                                if catalog.entries.is_empty() {
                                    println!("none");
                                } else {
                                    for summary in catalog.entries {
                                        print_skill_summary(&summary);
                                    }
                                }
                            }
                        }
                        SkillAction::Inspect { name } => {
                            let inspection = host.inspect_skill(&name).map_err(|error| {
                                let missing = matches!(
                                    &error,
                                    argentum_cli::HostError::Runtime(
                                        argentum_runtime::RuntimeError::Skill(
                                            argentum_workspaces::SkillError::Unavailable(missing)
                                        )
                                    ) if missing == &name
                                );
                                if missing {
                                    Box::<dyn std::error::Error>::from(format!(
                                        "skill not found: {name}"
                                    ))
                                } else {
                                    Box::<dyn std::error::Error>::from(error)
                                }
                            })?;
                            if json {
                                println!(
                                    "{}",
                                    serde_json::to_string(&serde_json::json!({
                                        "protocol_version": PROTOCOL_VERSION,
                                        "workspace": display_workspace(host.workspace_root()),
                                        "skill": skill_summary_json(&inspection.summary),
                                        "body": inspection.body,
                                    }))?
                                );
                            } else {
                                print_skill_summary(&inspection.summary);
                                println!("Instructions:\n{}", inspection.body);
                            }
                        }
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::Doctor {
            options,
            json,
            probe_local,
        } => {
            let database = options.database.clone().or_else(|| {
                AppPaths::discover()
                    .ok()
                    .map(|paths| paths.database.clone())
            });
            let Some(database) = database else {
                return Err("doctor could not resolve the application database path".into());
            };
            let mut report = doctor_cli::build(&options.workspace, Some(database), probe_local);
            if let Ok(paths) = AppPaths::discover() {
                report.local_runtime = doctor_cli::local_runtime_report(&paths.data_dir);
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&report)?);
            } else {
                print!("{}", doctor_cli::format_text(&report));
            }
            if !report.healthy {
                if json {
                    return Err(json_contract::JsonEmitted.into());
                }
                return Err("doctor found required check failures".into());
            }
        }
        Arguments::Commands { json } => {
            print_commands(json)?;
        }
        Arguments::Status { options, json } => {
            let config = options.host_config()?;
            let _ = with_host_or_read_only(config, move |host, access| {
                Box::pin(async move {
                    let statuses = host.provider_statuses();
                    let coding_issue = host.selected_provider_coding_issue()?;
                    let selected = host.provider_profiles()?.into_iter().find(|p| p.selected);
                    let credential_configured = selected.as_ref().filter(|p|
                        argentum_domain::is_supported_hosted_credential_provider_id(&p.id) || p.id=="chatgpt"
                    ).map(|p| host.provider_credential_configured(&p.id));
                    if json {
                        let value = serde_json::json!({
                            "protocol_version": PROTOCOL_VERSION,
                            "read_only": access.is_read_only(),
                            "workspace": display_workspace(host.workspace_root()),
                            "providers": statuses,
                            "coding_readiness": {
                                "local_configuration_ready": coding_issue.is_none(),
                                "issue": coding_issue,
                                "selected_profile": selected,
                                "credential_configured": credential_configured,
                                "provider_contact": false,
                                "inference_dispatched": false,
                            },
                        });
                        let mut stdout = tokio::io::stdout();
                        stdout.write_all(&serde_json::to_vec(&value)?).await?;
                        stdout.write_all(b"\n").await?;
                        stdout.flush().await?;
                    } else {
                        if access.is_read_only() {
                            println!("{READ_ONLY_NOTICE}");
                        }
                        println!("Workspace: {}", display_workspace(host.workspace_root()));
                        if let Some(issue) = coding_issue {
                            println!("Coding setup incomplete: {issue}");
                        } else {
                            println!("{}", coding_ready_message(selected.as_ref()));
                        }
                        if credential_configured == Some(false) {
                            println!("Selected provider credential is missing; use secure credential entry.");
                        }
                        if statuses.is_empty() {
                            println!("Providers: none configured");
                        } else {
                            for status in statuses {
                                println!("{}", format_provider_status_human(&status));
                            }
                        }
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::Recovery {
            database,
            action,
            json,
        } => {
            run_recovery_command(database, action, json).await?;
        }
        Arguments::Device {
            action: DeviceAction::Serve(port),
            ..
        } => run_device_serve(port).await?,
        Arguments::Device {
            action: DeviceAction::Connect(address),
            ..
        } => tokio::task::spawn_blocking(move || run_device_connect(&address))
            .await?
            .map_err(|error| error.to_string())?,
        Arguments::SessionExport {
            session_id,
            database,
            out,
        } => run_session_export(session_id, database, out)?,
        Arguments::Device { action, json } => run_device_command(action, json)?,
        Arguments::Local { command } => {
            let code = run_local_command(command).await?;
            if code != 0 {
                std::process::exit(code);
            }
        }
        Arguments::Accounting {
            options,
            action,
            json,
        } => {
            run_accounting_command(options, action, json).await?;
        }
        Arguments::ProviderProbe {
            options,
            provider_id,
            json,
        } => {
            let allow_local_runtime = direct_local_user_interaction(
                options.non_interactive,
                json,
                io::stdin().is_terminal(),
                io::stdout().is_terminal(),
            );
            let config = options.host_config()?;
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    if allow_local_runtime {
                        let mut reader = BufReader::new(tokio::io::stdin());
                        let mut writer = tokio::io::stdout();
                        maybe_activate_local_runtime(
                            host,
                            Some(&provider_id),
                            &mut reader,
                            &mut writer,
                            true,
                        )
                        .await?;
                    }
                    let request_id = "provider-probe-1".to_owned();
                    let client = host.client();
                    let mut events = client.subscribe();
                    if json {
                        let mut stdout = tokio::io::stdout();
                        let sequence = AtomicU64::new(0);
                        write_machine_response(
                            &mut stdout,
                            &sequence,
                            Some(request_id.clone()),
                            ServerPayload::CommandAccepted,
                        )
                        .await?;
                        let result = client
                            .dispatch(AppCommand::ProbeProvider { provider_id })
                            .await;
                        while let Ok(event) = events.try_recv() {
                            write_machine_response(
                                &mut stdout,
                                &sequence,
                                None,
                                ServerPayload::event(event),
                            )
                            .await?;
                        }
                        let payload = match &result {
                            Ok(()) => ServerPayload::CommandCompleted,
                            Err(error_value) => ServerPayload::command_failed(
                                "command_failed",
                                error_value.to_string(),
                                true,
                            ),
                        };
                        write_machine_response(&mut stdout, &sequence, Some(request_id), payload)
                            .await?;
                        if result.is_err() {
                            return Err(json_contract::JsonEmitted.into());
                        }
                    } else {
                        let result = client
                            .dispatch(AppCommand::ProbeProvider { provider_id })
                            .await;
                        while let Ok(event) = events.try_recv() {
                            print_human_event(event);
                        }
                        result?;
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::ProviderList { options, json } => {
            run_provider_profile_command(options, AppCommand::ListProviderProfiles, json).await?;
        }
        Arguments::ProviderPresets { json } => {
            print_provider_presets(json).await?;
        }
        Arguments::ProviderBudget {
            options,
            profile_id,
            limits,
        } => {
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(async move {
                    let budget = host.declare_model_budget(&profile_id, limits)?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "capacity_source": argentum_domain::context_budget::ModelBudget::SOURCE,
                            "budget": budget,
                        }))?
                    );
                    Ok(())
                })
            })
            .await?;
        }
        Arguments::ProviderPreset {
            options,
            profile_id,
            list,
            changes,
        } => {
            let mut config = if options.isolated {
                HostConfig::in_memory(options.workspace)
            } else {
                HostConfig::discover_local_only(options.workspace)?
            };
            if let Some(database) = options.database {
                config.database = Some(database);
            }
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    let profile = host
                        .provider_profiles()?
                        .into_iter()
                        .find(|p| p.id == profile_id)
                        .ok_or("local profile is unavailable")?;
                    let mut budget = None;
                    if !list {
                        for (key, value) in &changes {
                            host.set_local_model_setting(key, value)?;
                            if key == "preset" {
                                if let Some(preset) =
                                    argentum_providers::LocalPreset::from_id(value)
                                {
                                    budget = Some(host.configure_local_context(
                                        &profile_id,
                                        preset.spec().context_tokens,
                                    )?);
                                }
                            }
                        }
                    }
                    let settings = host.configured_local_model_settings()?;
                    let context = host.configured_local_context_tokens(&profile.model)?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&serde_json::json!({
                            "profile_id": profile_id,
                            "model": profile.model,
                            "changed": !list && (budget.is_some() || !changes.is_empty()),
                            "budget": budget,
                            "presets": argentum_providers::LOCAL_PRESETS
                                .iter()
                                .map(|spec| serde_json::json!({
                                    "id": spec.id,
                                    "label": spec.label,
                                    "context_tokens": spec.context_tokens,
                                    "kv_cache": spec.kv_cache.as_arg(),
                                    "flash_attention": spec.flash_attention.as_arg(),
                                }))
                                .collect::<Vec<_>>(),
                            "hardware_preset": settings.hardware_preset.id(),
                            "effective": local_model_effective_json(&settings, &profile.model, context),
                            "keys": argentum_providers::LOCAL_MODEL_SETTING_KEYS,
                            "runtime_started": false,
                            "note": "Applies on the next explicitly approved local launch. Picking a preset also sets the context size. Values stay on this computer.",
                        }))?
                    );
                    Ok(())
                })
            })
            .await?;
        }
        Arguments::ProviderContext {
            options,
            profile_id,
            context_tokens,
        } => {
            let mut config = if options.isolated {
                HostConfig::in_memory(options.workspace)
            } else {
                HostConfig::discover_local_only(options.workspace)?
            };
            if let Some(database) = options.database {
                config.database = Some(database);
            }
            with_one_shot_host(config,move |host|Box::pin(async move {
                let budget=context_tokens.map(|size|host.configure_local_context(&profile_id,size)).transpose()?;
                let profile=host.provider_profiles()?.into_iter().find(|p|p.id==profile_id).ok_or("local profile is unavailable")?;
                let configured=host.configured_local_context_tokens(&profile.model)?;
                println!("{}",serde_json::to_string_pretty(&serde_json::json!({
                    "profile_id":profile_id,"model":profile.model,"context_tokens":configured,
                    "choices":argentum_providers::SIDECAR_CONTEXT_VARIANTS,
                    "changed":budget.is_some(),"budget":budget,"runtime_started":false,
                    "note":"Applies on the next explicitly approved local launch. Close chat before changing this setting. Memory and speed depend on the model and hardware."
                }))?);
                Ok(())
            })).await?;
        }
        Arguments::ProviderAdd {
            options,
            preset_id,
            json,
        } => {
            run_provider_profile_command(
                options,
                AppCommand::AddProviderPreset { preset_id },
                json,
            )
            .await?;
        }
        Arguments::ProviderSave {
            options,
            profile,
            json,
        } => {
            run_provider_profile_command(
                options,
                AppCommand::SaveProviderProfile { profile },
                json,
            )
            .await?;
        }
        Arguments::ProviderRemove {
            options,
            provider_id,
            json,
        } => {
            run_provider_remove_command(options, provider_id, json).await?;
        }
        Arguments::ProviderSelect {
            options,
            provider_id,
            json,
        } => {
            run_provider_profile_command(
                options,
                AppCommand::SelectProviderProfile { provider_id },
                json,
            )
            .await?;
        }
        Arguments::ProviderModels {
            options,
            provider_id,
            json,
            free_only,
        } => {
            let allow_local_runtime = direct_local_user_interaction(
                options.non_interactive,
                json,
                io::stdin().is_terminal(),
                io::stdout().is_terminal(),
            );
            run_provider_models_command(options, provider_id, json, allow_local_runtime, free_only)
                .await?;
        }
        Arguments::ProviderUsage {
            options,
            provider_id,
            json,
        } => {
            run_provider_usage_command(options, provider_id, json).await?;
        }
        Arguments::UsageSource {
            options,
            action,
            json,
        } => {
            run_usage_source_command(options, action, json).await?;
        }
        Arguments::ProviderModelSelect {
            options,
            provider_id,
            model,
            json,
        } => {
            run_provider_profile_command(
                options,
                AppCommand::SelectProviderModel { provider_id, model },
                json,
            )
            .await?;
        }
        Arguments::ProviderCredential {
            options,
            provider_id,
            action,
            json,
        } => {
            run_provider_credential_command(options, provider_id, action, json).await?;
        }
        Arguments::ChatGptAuth {
            options,
            action,
            account,
        } => {
            if options.isolated {
                return Err(
                    "ChatGPT sign-in requires the normal secure credential store, not --isolated"
                        .into(),
                );
            }
            if matches!(
                action.as_str(),
                "login" | "login-new" | "logout" | "account"
            ) && (options.non_interactive
                || !io::stdin().is_terminal()
                || !io::stdout().is_terminal())
            {
                return Err(
                    "ChatGPT account changes require a direct interactive owner console".into(),
                );
            }
            let config = options.host_config()?;
            with_one_shot_host(config,move|host|Box::pin(async move {
                let auth=host.chatgpt_auth()?;
                match action.as_str() {
                    "login" | "login-new" => {
                        println!("Opening ChatGPT sign-in in your system browser. Approve there; this command submits no model task.");
                        let id=auth.sign_in(action=="login-new").await?;
                        if !host.provider_profiles()?.iter().any(|p|p.id=="chatgpt") {
                            host.client().dispatch(AppCommand::AddProviderPreset{preset_id:"chatgpt".into()}).await?;
                        }
                        println!("ChatGPT account {} signed in. Use 'provider models chatgpt', then select a model and declare its budget before chat.",&id[..12]);
                    },
                    "logout" => {auth.sign_out().await?;println!("Selected ChatGPT session revoked and local tokens removed. Registration retained.");},
                    "account" => {auth.select(account.as_deref().ok_or("provider account requires an account ID")?)?;println!("ChatGPT account selection changed. Refresh its model catalogue before use.");},
                    "accounts" => {println!("{}",serde_json::to_string(&auth.accounts()?)?);},
                    _=>return Err("unsupported ChatGPT account action".into()),
                }
                Ok(())
            })).await?;
        }
        Arguments::Workspace {
            action,
            database,
            json,
        } => {
            run_workspace_command(action, database.as_deref(), json).await?;
        }
        Arguments::Sessions {
            options,
            query,
            filter,
            limit,
            cursor,
            json,
        } => {
            let config = options.host_config()?;
            with_host_or_read_only(config, move |host, access| {
                Box::pin(async move {
                    if access.is_read_only() {
                        eprintln!("{READ_ONLY_NOTICE}");
                    }
                    print_session_list(
                        host.list_sessions(&query, filter, limit, cursor.as_deref())?,
                        json,
                    )
                    .await?;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::SessionSelect {
            options,
            session_id,
            json,
        } => {
            let config = options.host_config()?;
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    host.client()
                        .dispatch(AppCommand::SelectSession { session_id })
                        .await
                        .map_err(|error| missing_record("session", session_id, error))?;
                    print_sessions(host.workspace_snapshot()?, json).await?;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::SessionOrganize {
            options,
            action,
            json,
        } => {
            let config = options.host_config()?;
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    let target = match &action {
                        SessionAction::Inspect { session_id }
                        | SessionAction::Work { session_id }
                        | SessionAction::Title { session_id, .. }
                        | SessionAction::Pin { session_id, .. }
                        | SessionAction::Archive { session_id, .. }
                        | SessionAction::Back { session_id, .. }
                        | SessionAction::BringBack { session_id }
                        | SessionAction::PlanFirst { session_id, .. }
                        | SessionAction::FromModel { session_id, .. } => *session_id,
                    };
                    if let SessionAction::Work { session_id } = action {
                        return print_session_work(host, session_id, json).await;
                    }
                    let outcome: Result<_, Box<dyn std::error::Error>> = async {
                        Ok(match action {
                            SessionAction::Inspect { session_id }
                            | SessionAction::Work { session_id } => {
                                host.inspect_session(session_id)?
                            }
                            SessionAction::Title { session_id, title } => {
                                host.client()
                                    .dispatch(AppCommand::SetSessionTitle { session_id, title })
                                    .await?;
                                host.inspect_session(session_id)?
                            }
                            SessionAction::Pin { session_id, pinned } => {
                                host.client()
                                    .dispatch(AppCommand::SetSessionPinned { session_id, pinned })
                                    .await?;
                                host.inspect_session(session_id)?
                            }
                            SessionAction::Archive {
                                session_id,
                                archived,
                            } => {
                                host.client()
                                    .dispatch(AppCommand::SetSessionArchived {
                                        session_id,
                                        archived,
                                    })
                                    .await?;
                                host.inspect_session(session_id)?
                            }
                            SessionAction::Back { session_id, run_id } => {
                                let count = host.local_handle().go_back(session_id, run_id)?;
                                if !json {
                                    println!(
                                        "Took back {}. Files stay as they are. `argentum session bring-back` returns them.",
                                        messages(count)
                                    );
                                }
                                host.inspect_session(session_id)?
                            }
                            SessionAction::BringBack { session_id } => {
                                let count = host.local_handle().bring_back(session_id)?;
                                if !json {
                                    println!("Brought back {}.", messages(count));
                                }
                                host.inspect_session(session_id)?
                            }
                            SessionAction::PlanFirst { session_id, on } => {
                                host.inspect_session(session_id)?;
                                host.local_handle().plan_first(session_id, on)?;
                                if !json {
                                    println!(
                                        "{}",
                                        if on {
                                            "The next messages of this session only plan."
                                        } else {
                                            "The next messages of this session start the work."
                                        }
                                    );
                                }
                                host.inspect_session(session_id)?
                            }
                            SessionAction::FromModel {
                                session_id,
                                run_id,
                                left_out,
                            } => {
                                host.client()
                                    .dispatch(AppCommand::KeepFromModel {
                                        session_id,
                                        run_id,
                                        left_out,
                                    })
                                    .await?;
                                host.inspect_session(session_id)?
                            }
                        })
                    }
                    .await;
                    let row = outcome.map_err(|error| missing_record("session", target, error))?;
                    print_session_row(row, json).await?;
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::SessionAsk {
            options,
            session_id,
            question,
            json,
        } => {
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(ask_aside(host, session_id, question, json))
            })
            .await?;
        }
        Arguments::SessionUndo {
            options,
            session_id,
            call_id,
            json,
        } => {
            let at_terminal = direct_local_user_interaction(
                options.non_interactive,
                json,
                io::stdin().is_terminal(),
                io::stdout().is_terminal(),
            );
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(async move {
                    match call_id {
                        Some(_) if !at_terminal => Err("undoing something needs a terminal".into()),
                        Some(call_id) => undo_action(host, session_id, call_id).await,
                        None => list_undos(host, session_id, json),
                    }
                })
            })
            .await?;
        }
        Arguments::SessionWorktree {
            options,
            action,
            json,
        } => {
            let at_terminal = direct_local_user_interaction(
                options.non_interactive,
                json,
                io::stdin().is_terminal(),
                io::stdout().is_terminal(),
            );
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(session_worktree(host, action, at_terminal, json))
            })
            .await?;
        }
        Arguments::SessionRecap {
            options,
            session_id,
            json,
        } => {
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(print_recap(host, session_id, json))
            })
            .await?;
        }
        Arguments::SessionFork {
            options,
            source_session_id,
            title,
            through,
            json,
        } => {
            let config = options.host_config()?;
            with_one_shot_host(config, move |host| {
                Box::pin(async move {
                    let preview = host.session_fork_preview(source_session_id, &title, through)?;
                    if !json {
                        println!("Fork conversation preview");
                        println!("source session: {} ({})", preview.source_session_id, preview.source_title);
                        println!("cutoff message: {}", preview.cutoff.last_message_id);
                        println!("destination title: {}", preview.destination_title);
                        println!("workspace: {}", preview.workspace.display());
                        println!("omitted older sources: {}", preview.omitted_older_sources);
                        println!("{}", preview.warning);
                        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
                            return Err("interactive fork confirmation requires a terminal; use --json for an explicit non-interactive command".into());
                        }
                        print!("Create this conversation fork? [y/N]: ");
                        std::io::Write::flush(&mut io::stdout())?;
                        let mut answer = String::new();
                        io::stdin().read_line(&mut answer)?;
                        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                            println!("Fork cancelled. Selection and drafts were not changed.");
                            return Ok::<(), Box<dyn std::error::Error>>(());
                        }
                    }
                    let fork = host.fork_session(
                        source_session_id,
                        &title,
                        Some(preview.cutoff.last_message_id),
                        through,
                    )?;
                    if json {
                        println!("{}", serde_json::to_string(&fork)?);
                    } else {
                        println!("Created conversation fork {}.", fork.child_session_id);
                        println!(
                            "Selection was not changed. Select it with: argentum session select {} --workspace \"{}\"",
                            fork.child_session_id,
                            host.workspace_snapshot()?.project.workspace_root.display()
                        );
                    }
                    Ok::<(), Box<dyn std::error::Error>>(())
                })
            })
            .await?;
        }
        Arguments::Goal {
            options,
            action,
            json,
        } => {
            run_goal_command(options, action, json).await?;
        }
        Arguments::Harness {
            options,
            action,
            json,
        } => {
            run_harness_command(options, action, json).await?;
        }
        Arguments::Tools { options, json } => {
            run_tool_list_command(options, json).await?;
        }
        Arguments::Page {
            options,
            address,
            json,
        } => read_page(options, address, json).await?,
        Arguments::Widgets {
            options,
            action,
            json,
        } => run_widgets_command(options, action, json).await?,
        Arguments::Learn {
            options,
            command,
            json,
        } => run_learn_command(options, command, json).await?,
        Arguments::Voice {
            options,
            action,
            json,
        } => run_voice_command(options, action, json).await?,
        Arguments::Desktop {
            options,
            action,
            json,
        } => {
            run_desktop_command(options, action, json).await?;
        }
        Arguments::Import {
            options,
            select,
            all,
            json,
        } => {
            import_cli::run(import_cli::ImportOptions {
                workspace: options.workspace,
                database: options.database,
                select,
                all,
                json,
                non_interactive: options.non_interactive,
            })?;
        }
        Arguments::Instructions { options, directory } => {
            Box::pin(run_instruction_preview_command(
                options.host_config()?,
                directory,
            ))
            .await?;
        }
        Arguments::Context { options } => {
            Box::pin(run_context_preview_command(options.host_config()?)).await?;
        }
        Arguments::Compact {
            options,
            deactivate,
            goal_id,
            percent,
            model_percent,
            undo,
            ask,
        } => {
            with_one_shot_host(options.host_config()?, move |host| {
                Box::pin(async move {
                    if let Some(percent) = percent {
                        host.set_compact_percent(percent)?;
                        println!("{}", serde_json::json!({"compact_percent": percent}));
                        return Ok(());
                    }
                    let session = host.workspace_snapshot()?.active_session_id.ok_or("no active session")?;
                    if let Some(percent) = model_percent {
                        let model = host.local_handle().set_compact_at_here(session, percent)?;
                        println!("{}", serde_json::json!({"model": model, "compact_percent": percent}));
                        return Ok(());
                    }
                    if undo {
                        let summary = host.local_handle().take_back_last_summary(session)?;
                        println!("{}", serde_json::json!({"taken_back": summary.id}));
                        return Ok(());
                    }
                    if !deactivate { eprintln!("Context compaction uses the selected model and may consume usage; tools remain disabled. Accounting scope: {}.", goal_id.map_or_else(|| "owner-initiated maintenance outside goal quotas".into(), |id| format!("goal {id}"))); }
                    let outcome = if let Some(goal_id) = goal_id {
                        host.local_handle().compact_goal_context(session, argentum_domain::RunId::new_v4(), goal_id).await
                    } else if deactivate {
                        host.compact_context(true).await
                    } else {
                        host.local_handle().summarize(session, argentum_domain::RunId::new_v4(), &ask, tokio_util::sync::CancellationToken::new()).await
                    };
                    match outcome {
                        Ok(result) => {
                            let mut output = serde_json::to_value(&result)?;
                            output["goal_id"] = serde_json::to_value(goal_id)?;
                            output["accounting_scope"] = serde_json::json!(if deactivate { "provider_free" } else if goal_id.is_some() { "explicit_goal" } else { "owner_maintenance_outside_goal_quota" });
                            println!("{}", serde_json::to_string_pretty(&output)?);
                            if result.status == argentum_domain::context_summary::CompactionStatus::Failed {
                                return Err(json_contract::JsonEmitted.into());
                            }
                        }
                        Err(error) => {
                            let failure = serde_json::to_value(ServerPayload::host_command_failed(&error))?;
                            println!("{}", serde_json::json!({"status":"failed", "reason":error.to_string(),
                                "code":failure["code"],
                                "observed_usage":null, "checkpoint_activation":"not_committed"}));
                            return Err(json_contract::JsonEmitted.into());
                        }
                    }
                    Ok(())
                })
            }).await?;
        }
        Arguments::Permissions {
            options,
            action,
            json,
        } => {
            run_permissions_command(options, action, json).await?;
        }
        Arguments::Verification {
            options,
            action,
            json,
        } => {
            run_verification_command(options, action, json).await?;
        }
        Arguments::Changes {
            options,
            action,
            json,
        } => {
            run_changes_command(options, action, json).await?;
        }
        Arguments::Help(_) | Arguments::Version => {
            unreachable!("help and version exit before command execution")
        }
    }
    Ok(())
}

const MAX_ONBOARDING_INPUT_BYTES: usize = 4 * 1024;
const MAX_ONBOARDING_ATTEMPTS: usize = 8;

async fn run_local_chat_host(
    mut host: CommandHost,
    non_interactive: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let result: Result<(), Box<dyn std::error::Error>> = async {
        if non_interactive || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(setup_error("local-text requires a terminal; it is explicitly text-only with no coding tools"));
        }
        let mut reader = BufReader::new(tokio::io::stdin());
        let mut writer = tokio::io::stdout();
        write_setup_text(&mut writer, "Local llama.cpp text chat. No coding tools or task execution. Conversation stays in memory for this session.\n").await?;
        if !maybe_activate_local_runtime(&host, Some("llama-cpp"), &mut reader, &mut writer, true).await? {
            return Err(setup_error("local runtime was not activated; no inference was started"));
        }
        argentum_cli::tui::run_local_text_session(&mut host).await?;
        Ok(())
    }.await;
    finish_host_operation(result, host.shutdown().await)
}

async fn run_local_coding_host(
    mut host: CommandHost,
    no_color: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let prepared: Result<(), Box<dyn std::error::Error>> = async {
        host.local_handle().dispatch(AppCommand::SelectProviderProfile {provider_id:"llama-cpp".into()}).await?;
        if !ensure_local_coding_budget(&host)? {
            return Err(setup_error("local coding backend is not configured; local-text is the explicit no-tools mode"));
        }
        let mut reader=BufReader::new(tokio::io::stdin());
        let mut writer=tokio::io::stdout();
        write_setup_text(&mut writer,"Local coding chat. Tools use your persisted access policy; model/template validation occurs before requests.\n").await?;
        if !maybe_activate_local_runtime(&host,Some("llama-cpp"),&mut reader,&mut writer,true).await? {
            return Err(setup_error("local runtime was not activated; no inference was started"));
        }
        Ok(())
    }.await;
    if let Err(error) = prepared {
        return finish_host_operation(Err(error), host.shutdown().await);
    }
    run_interactive(
        host,
        TuiOptions {
            no_color,
            force_non_interactive: false,
        },
    )
    .await?;
    Ok(())
}

fn can_download_local_model(options: &CommonOptions) -> bool {
    direct_local_user_interaction(
        options.non_interactive,
        false,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    )
}

// Windows is what users download, so a Windows binary can never have this switch.
#[cfg(all(feature = "benchmark-unattended", not(target_os = "linux"), not(test)))]
compile_error!("benchmark-unattended is for disposable Linux benchmark containers only");

/// Set by the benchmark container image, and read only by a benchmark build.
#[cfg(feature = "benchmark-unattended")]
const BENCHMARK_DISPOSABLE_ENV: &str = "ARGENTUM_BENCHMARK_DISPOSABLE";

/// A benchmark build run in a disposable container has no owner to ask. Every other
/// build returns false, whatever the environment says.
#[cfg(feature = "benchmark-unattended")]
fn benchmark_stands_in_for_owner() -> bool {
    disposable_marker_is_set(std::env::var_os(BENCHMARK_DISPOSABLE_ENV).as_deref())
}

#[cfg(feature = "benchmark-unattended")]
fn disposable_marker_is_set(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|value| value == "1")
}

/// One task, start to finish, in one process. A saved database is Windows-only today,
/// and a disposable container has nothing worth saving, so state stays in memory.
#[cfg(feature = "benchmark-unattended")]
async fn run_benchmark_task(args: Vec<String>) -> Result<(), Box<dyn std::error::Error>> {
    if !benchmark_stands_in_for_owner() {
        return Err(format!("benchmark-run needs {BENCHMARK_DISPOSABLE_ENV}=1").into());
    }
    let mut workspace = env::current_dir()?;
    let mut provider_id = "deepseek".to_owned();
    let (mut model, mut endpoint, mut limits, mut prompt) = (None, None, None, None);
    let mut thinking = None;
    let mut values = args.into_iter();
    while let Some(flag) = values.next() {
        let mut value = || values.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--workspace" => workspace = value()?.into(),
            "--provider" => provider_id = value()?,
            "--model" => model = Some(value()?),
            "--endpoint" => endpoint = Some(value()?),
            "--limits" => limits = Some(argentum_cli::parse_model_budget_limits(&value()?)?),
            "--prompt" => prompt = Some(value()?),
            "--thinking" => {
                thinking = Some(match value()?.as_str() {
                    "off" => argentum_domain::ThinkingMode::Off,
                    "low" => argentum_domain::ThinkingMode::Low,
                    "medium" => argentum_domain::ThinkingMode::Medium,
                    "high" => argentum_domain::ThinkingMode::High,
                    "max" => argentum_domain::ThinkingMode::Max,
                    other => return Err(format!("unknown thinking mode: {other}").into()),
                });
            }
            "--json" => {}
            other => return Err(format!("unknown benchmark-run option: {other}").into()),
        }
    }
    let prompt = prompt.ok_or("benchmark-run needs --prompt")?;
    let model = model.ok_or("benchmark-run needs --model")?;
    with_one_shot_host(HostConfig::for_benchmark(workspace)?, move |host| {
        Box::pin(async move {
            let owner = host.local_handle();
            if let Some(endpoint) = endpoint {
                let profile = argentum_providers::normalize_provider_profile(
                    argentum_domain::ProviderProfile {
                        id: provider_id.clone(),
                        label: provider_id.clone(),
                        kind: argentum_domain::ProviderKind::OpenAiCompatible,
                        endpoint,
                        model,
                        selected: false,
                    },
                )?;
                owner
                    .dispatch(AppCommand::SaveProviderProfile { profile })
                    .await?;
            } else {
                owner
                    .dispatch(AppCommand::AddProviderPreset {
                        preset_id: provider_id.clone(),
                    })
                    .await?;
                owner
                    .dispatch(AppCommand::SelectProviderModel {
                        provider_id: provider_id.clone(),
                        model,
                    })
                    .await?;
            }
            owner
                .dispatch(AppCommand::SelectProviderProfile {
                    provider_id: provider_id.clone(),
                })
                .await?;
            if let Some(limits) = limits {
                host.declare_model_budget(&provider_id, limits)?;
            }
            if let Some(mode) = thinking {
                owner.dispatch(AppCommand::SetThinkingMode { mode }).await?;
            }
            owner
                .dispatch(AppCommand::SelectExecutionProfile {
                    profile_id: "full-access".into(),
                })
                .await?;

            let client = host.client();
            let mut events = client.subscribe();
            let mut stdout = tokio::io::stdout();
            let sequence = AtomicU64::new(0);
            let command = client.dispatch(task_command(prompt, None, Vec::new()));
            tokio::pin!(command);
            loop {
                tokio::select! {
                    result = &mut command => {
                        while let Ok(event) = events.try_recv() {
                            write_machine_response(&mut stdout, &sequence, None, ServerPayload::event(event)).await?;
                        }
                        result?;
                        return Ok(());
                    }
                    event = events.recv() => {
                        if let Ok(event) = event {
                            write_machine_response(&mut stdout, &sequence, None, ServerPayload::event(event)).await?;
                        }
                    }
                }
            }
        })
    })
    .await
}

#[cfg(not(feature = "benchmark-unattended"))]
const fn benchmark_stands_in_for_owner() -> bool {
    false
}

fn direct_local_user_interaction(
    non_interactive: bool,
    machine_output: bool,
    stdin_terminal: bool,
    stdout_terminal: bool,
) -> bool {
    !non_interactive && !machine_output && stdin_terminal && stdout_terminal
}

struct SetupResult {
    host: CommandHost,
    snapshot: OnboardingSnapshot,
    local_chat: bool,
}

async fn ensure_onboarding(
    options: CommonOptions,
) -> Result<SetupResult, Box<dyn std::error::Error>> {
    let host = start_active_host(options.clone().host_config()?).await?;
    let mut reader = BufReader::new(tokio::io::stdin());
    let mut writer = tokio::io::stdout();
    ensure_onboarding_with_io(host, options, &mut reader, &mut writer, true).await
}

async fn ensure_onboarding_with_io<R, W>(
    host: CommandHost,
    options: CommonOptions,
    reader: &mut R,
    writer: &mut W,
    local_authority_observed: bool,
) -> Result<SetupResult, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if host.onboarding_snapshot()?.complete {
        let local_chat = selected_profile_needs_local_text(&host)?;
        return Ok(SetupResult {
            snapshot: host.onboarding_snapshot()?,
            host,
            local_chat,
        });
    }
    let allow_local_model_download = can_download_local_model(&options);
    Box::pin(run_setup_flow(
        host,
        options,
        reader,
        writer,
        false,
        allow_local_model_download,
        local_authority_observed,
    ))
    .await
}

async fn run_setup_command(
    options: CommonOptions,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let host = start_active_host(options.clone().host_config()?).await?;
    let mut reader = BufReader::new(tokio::io::stdin());
    let allow_local_model_download = can_download_local_model(&options) && !json;
    let local_authority_observed = direct_local_user_interaction(
        options.non_interactive,
        json,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    );
    if json {
        let mut prompt_writer = tokio::io::stderr();
        let SetupResult {
            mut host, snapshot, ..
        } = Box::pin(run_setup_flow(
            host,
            options,
            &mut reader,
            &mut prompt_writer,
            true,
            allow_local_model_download,
            local_authority_observed,
        ))
        .await?;
        let output_result: Result<(), Box<dyn std::error::Error>> = async {
            let mut output = tokio::io::stdout();
            output
                .write_all(serde_json::to_string(&snapshot)?.as_bytes())
                .await?;
            output.write_all(b"\n").await?;
            output.flush().await?;
            Ok(())
        }
        .await;
        finish_host_operation(output_result, host.shutdown().await)
    } else {
        let mut writer = tokio::io::stdout();
        let SetupResult {
            mut host,
            local_chat,
            ..
        } = Box::pin(run_setup_flow(
            host,
            options,
            &mut reader,
            &mut writer,
            true,
            allow_local_model_download,
            local_authority_observed,
        ))
        .await?;
        if local_chat {
            return run_local_chat_host(host, !local_authority_observed).await;
        }
        let mut text = "Setup complete.\n".to_owned();
        if let Some(offer) = import_cli::first_run_offer(host.workspace_root()) {
            text.push_str(&offer);
            text.push('\n');
        }
        let output_result = write_setup_text(&mut writer, &text)
            .await
            .map_err(|error| Box::new(error) as Box<dyn std::error::Error>);
        finish_host_operation(output_result, host.shutdown().await)
    }
}

async fn run_setup_flow<R, W>(
    mut host: CommandHost,
    options: CommonOptions,
    reader: &mut R,
    writer: &mut W,
    reconfigure_complete: bool,
    allow_local_model_download: bool,
    local_authority_observed: bool,
) -> Result<SetupResult, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let result = run_setup_flow_inner(
        &mut host,
        options,
        reader,
        writer,
        reconfigure_complete,
        allow_local_model_download,
        local_authority_observed,
    )
    .await;
    match result {
        Ok(result) => Ok(SetupResult {
            host: result.replacement.unwrap_or(host),
            snapshot: result.snapshot,
            local_chat: result.local_chat,
        }),
        Err(error) => finish_host_operation(Err(error), host.shutdown().await),
    }
}

struct SetupFlowOutcome {
    snapshot: OnboardingSnapshot,
    replacement: Option<CommandHost>,
    local_chat: bool,
}

async fn run_setup_flow_inner<R, W>(
    host: &mut CommandHost,
    options: CommonOptions,
    reader: &mut R,
    writer: &mut W,
    reconfigure_complete: bool,
    allow_local_model_download: bool,
    local_authority_observed: bool,
) -> Result<SetupFlowOutcome, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut snapshot = host.onboarding_snapshot()?;
    if reconfigure_complete && snapshot.complete {
        snapshot = dispatch_onboarding(host, AppCommand::BeginOnboarding, false).await?;
    }
    let mut state = SetupState::new(snapshot);

    loop {
        let command = match state.step() {
            OnboardingStep::Guidance => prompt_guidance(reader, writer).await?,
            OnboardingStep::Provider => match prompt_provider(
                host,
                &state,
                reader,
                writer,
                local_authority_observed && !options.isolated,
            )
            .await?
            {
                ProviderChoice::Coding(command) => command,
                ProviderChoice::LocalChat => {
                    return Ok(SetupFlowOutcome {
                        snapshot: state.snapshot().clone(),
                        replacement: None,
                        local_chat: true,
                    })
                }
            },
            OnboardingStep::Model => {
                prompt_model(host, &state, reader, writer, allow_local_model_download).await?
            }
            OnboardingStep::Workspace => prompt_workspace(host, &state, reader, writer).await?,
            OnboardingStep::Permission => prompt_permission(host, &state, reader, writer).await?,
            OnboardingStep::Review => {
                ensure_setup_model_budget(host, reader, writer).await?;
                show_review(
                    host,
                    &state,
                    writer,
                    options
                        .isolated
                        .then_some(options.database.as_deref())
                        .flatten(),
                )
                .await?;
                if !prompt_confirmation(reader, writer).await? {
                    return Err(setup_error(
                        "onboarding remains incomplete; run 'argentum setup' to resume",
                    ));
                }
                AppCommand::CompleteOnboarding
            }
            OnboardingStep::Complete => break,
        };
        let observed_permission = local_authority_observed
            && matches!(command, AppCommand::SetOnboardingPermission { .. });
        snapshot = dispatch_onboarding(host, command, observed_permission).await?;
        state = SetupState::new(snapshot);
    }

    let snapshot = state.snapshot().clone();
    let target_workspace = snapshot
        .workspace
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a workspace"))?;
    let provider_id = snapshot
        .provider_id
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a provider"))?;
    let selected_profile = host
        .provider_profiles()?
        .into_iter()
        .find(|profile| profile.id == provider_id)
        .ok_or_else(|| setup_error("onboarding completed without a provider profile"))?;

    let current_workspace = host.workspace_root().to_path_buf();
    if current_workspace != target_workspace {
        let budget = host.selected_model_budget()?;
        let mut target_config = options.clone().host_config()?;
        target_config.workspace = target_workspace.clone();
        // One writable host owns a database at a time, including setup moves.
        host.shutdown().await?;
        let mut target_host = start_active_host(target_config).await?;
        let target_result: Result<OnboardingSnapshot, Box<dyn std::error::Error>> = async {
            dispatch_onboarding(&target_host, AppCommand::BeginOnboarding, false).await?;
            let mut selected_profile = selected_profile;
            selected_profile.selected = true;
            dispatch_onboarding(
                &target_host,
                AppCommand::SaveProviderProfile {
                    profile: selected_profile,
                },
                false,
            )
            .await
            .map(|_| ())?;
            if let Some(budget) = budget {
                target_host.declare_model_budget(
                    &budget.profile_id,
                    [
                        budget.usable_context_tokens,
                        budget
                            .input_limit_tokens
                            .unwrap_or(budget.usable_context_tokens),
                        u64::from(budget.maximum_output_tokens),
                        u64::from(budget.requested_output_tokens),
                        budget.uncertainty_tokens,
                    ],
                )?;
            }
            let target_snapshot =
                apply_completed_setup(&target_host, &snapshot, local_authority_observed).await?;
            if !options.isolated {
                setup_paths(options.database.as_deref())?.save_workspace(&target_workspace)?;
            }
            Ok(target_snapshot)
        }
        .await;
        let target_snapshot = match target_result {
            Ok(target_snapshot) => target_snapshot,
            Err(error) => {
                return finish_host_operation::<SetupFlowOutcome>(
                    Err(error),
                    target_host.shutdown().await,
                );
            }
        };
        if let Err(error) = host.shutdown().await {
            return finish_host_operation::<SetupFlowOutcome>(
                Err(Box::new(error)),
                target_host.shutdown().await,
            );
        }
        return Ok(SetupFlowOutcome {
            snapshot: target_snapshot,
            replacement: Some(target_host),
            local_chat: false,
        });
    }

    if !options.isolated {
        setup_paths(options.database.as_deref())?.save_workspace(&target_workspace)?;
    }
    Ok(SetupFlowOutcome {
        snapshot,
        replacement: None,
        local_chat: false,
    })
}

async fn apply_completed_setup(
    host: &CommandHost,
    snapshot: &OnboardingSnapshot,
    local_authority_observed: bool,
) -> Result<OnboardingSnapshot, Box<dyn std::error::Error>> {
    let guidance = snapshot
        .guidance
        .ok_or_else(|| setup_error("onboarding completed without a guidance level"))?;
    let provider_id = snapshot
        .provider_id
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a provider"))?;
    let model = snapshot
        .model
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a model"))?;
    let workspace = snapshot
        .workspace
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a workspace"))?;
    let permission_profile_id = snapshot
        .permission_profile_id
        .clone()
        .ok_or_else(|| setup_error("onboarding completed without a permission profile"))?;
    let provider = host
        .provider_profiles()?
        .into_iter()
        .find(|profile| profile.id == provider_id)
        .ok_or_else(|| setup_error("onboarding completed without a provider profile"))?;
    let mut capability_profile = provider;
    capability_profile.model = model.clone();
    if let Some(issue) = coding_capability_issue(host, &capability_profile)? {
        return Err(setup_error(&format!(
            "selected provider/model cannot run the coding workflow: {issue}; setup remains incomplete"
        )));
    }

    dispatch_onboarding(host, AppCommand::SetOnboardingGuidance { guidance }, false).await?;
    dispatch_onboarding(
        host,
        AppCommand::SetOnboardingProvider {
            provider_id: provider_id.clone(),
        },
        false,
    )
    .await?;
    dispatch_onboarding(
        host,
        AppCommand::SetOnboardingModel { provider_id, model },
        false,
    )
    .await?;
    dispatch_onboarding(
        host,
        AppCommand::SetOnboardingWorkspace { workspace },
        false,
    )
    .await?;
    dispatch_onboarding(
        host,
        AppCommand::SetOnboardingPermission {
            profile_id: permission_profile_id,
        },
        local_authority_observed,
    )
    .await?;
    dispatch_onboarding(host, AppCommand::CompleteOnboarding, false).await
}

async fn dispatch_onboarding(
    host: &CommandHost,
    command: AppCommand,
    local_authority_observed: bool,
) -> Result<OnboardingSnapshot, Box<dyn std::error::Error>> {
    if local_authority_observed {
        host.local_handle().dispatch(command).await?;
    } else {
        host.client().dispatch(command).await?;
    }
    Ok(host.onboarding_snapshot()?)
}

async fn prompt_guidance<R, W>(
    reader: &mut R,
    writer: &mut W,
) -> Result<AppCommand, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    write_setup_text(
        writer,
        "Would you like guided setup?\n1) Yes, guide me\n2) No, use expert setup\n",
    )
    .await?;
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(reader, writer, "Choice [1/2]: ").await?;
        let guidance = match value.to_ascii_lowercase().as_str() {
            "1" | "yes" | "guided" => GuidanceLevel::Guided,
            "2" | "no" | "expert" => GuidanceLevel::Expert,
            _ => {
                write_setup_text(writer, "Choose 1 for guided setup or 2 for expert setup.\n")
                    .await?;
                continue;
            }
        };
        return Ok(AppCommand::SetOnboardingGuidance { guidance });
    }
    Err(setup_error("too many invalid onboarding choices"))
}

enum ProviderChoice {
    Coding(AppCommand),
    LocalChat,
}

fn selected_profile_needs_local_text(
    host: &CommandHost,
) -> Result<bool, Box<dyn std::error::Error>> {
    let selected = host
        .provider_profiles()?
        .into_iter()
        .find(|profile| profile.selected);
    Ok(match selected {
        Some(profile) if profile.kind == argentum_domain::ProviderKind::LocalLlamaCpp => {
            !host.provider_capabilities(&profile)?.supports_coding()
        }
        _ => false,
    })
}

fn ensure_local_coding_budget(host: &CommandHost) -> Result<bool, Box<dyn std::error::Error>> {
    let Some(profile) = host.provider_profiles()?.into_iter().find(|p| p.selected) else {
        return Ok(false);
    };
    let caps = host.provider_capabilities(&profile)?;
    if caps.identity.local_backend_id != Some("llama.cpp.sidecar") || !caps.supports_coding() {
        return Ok(false);
    }
    if host.selected_model_budget()?.is_none() {
        let context = u64::from(argentum_providers::SIDECAR_CONTEXT_TOKENS);
        host.declare_model_budget(&profile.id, [context, context, context - 1, 0, 128])?;
    }
    Ok(true)
}

fn format_provider_catalog_selection() -> String {
    let mut output = String::from("  Catalog (type any supported id):\n");
    for (group, title) in [
        (argentum_providers::ProviderGroup::Hosted, "hosted"),
        (argentum_providers::ProviderGroup::Aggregator, "aggregators"),
        (argentum_providers::ProviderGroup::Local, "local"),
    ] {
        let ids = argentum_providers::provider_presets()
            .iter()
            .filter(|preset| preset.supported && preset.group == group)
            .map(|preset| preset.id)
            .collect::<Vec<_>>();
        if ids.is_empty() {
            continue;
        }
        output.push_str(&format!("    {title}: {}\n", ids.join(", ")));
    }
    output
}

async fn prompt_provider<R, W>(
    host: &CommandHost,
    state: &SetupState,
    reader: &mut R,
    writer: &mut W,
    allow_credentials: bool,
) -> Result<ProviderChoice, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    prompt_provider_with_credentials(
        host,
        state,
        reader,
        writer,
        allow_credentials,
        &mut prompt_provider_secret,
    )
    .await
}

async fn prompt_provider_with_credentials<R, W, F>(
    host: &CommandHost,
    state: &SetupState,
    reader: &mut R,
    writer: &mut W,
    allow_credentials: bool,
    prompt_secret: &mut F,
) -> Result<ProviderChoice, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnMut(&str) -> io::Result<SecretValue>,
{
    let mut profiles = host.provider_profiles()?;
    if profiles.is_empty() {
        return Err(setup_error("no provider profiles are available"));
    }
    if state.snapshot().guidance == Some(GuidanceLevel::Guided) {
        write_setup_text(
            writer,
            "Choose a provider below. Coding availability is shown for each profile. Type /cancel to leave setup at any prompt.\n",
        )
        .await?;
    }
    for profile in &profiles {
        let capability = if profile.kind == argentum_domain::ProviderKind::LocalLlamaCpp
            && coding_capability_issue(host, profile)?.is_some()
        {
            "local text chat; no coding tools; runtime checked at launch".to_owned()
        } else {
            coding_capability_issue(host, profile)?.map_or_else(
                || "coding supported".to_owned(),
                |issue| format!("coding unavailable: {issue}"),
            )
        };
        write_setup_text(
            writer,
            &format!("  {}  {}  [{capability}]\n", profile.id, profile.label),
        )
        .await?;
    }
    let local_action = if profiles.iter().any(|profile| {
        profile.id == "llama-cpp"
            && host
                .provider_capabilities(profile)
                .is_ok_and(|capabilities| capabilities.supports_coding())
    }) {
        "Use llama.cpp coding (tools enabled; runtime checked at launch)"
    } else {
        "Start llama.cpp text-only chat (no coding tools)"
    };
    write_setup_text(writer, &format!("  minimax   Add or configure MiniMax coding (API key required)\n  deepseek  Add or configure DeepSeek coding (API key required)\n  chatgpt   ChatGPT coding through browser sign-in (no API key)\n  server    Connect an OpenAI-compatible HTTP server\n  local     {local_action}\n  /cancel   Exit setup and keep saved settings\n")).await?;
    write_setup_text(writer, &format_provider_catalog_selection()).await?;
    let default_id = profiles
        .iter()
        .find(|profile| {
            profile.selected
                && (profile.kind == argentum_domain::ProviderKind::LocalLlamaCpp
                    || host
                        .provider_capabilities(profile)
                        .is_ok_and(|c| c.supports_coding()))
        })
        .map(|profile| profile.id.clone())
        .unwrap_or_else(|| "minimax".into());
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(
            reader,
            writer,
            &format!("Provider or action [{default_id}]: "),
        )
        .await?;
        let mut provider_id = if value.is_empty() {
            default_id.clone()
        } else {
            value
        };
        if matches!(provider_id.as_str(), "local" | "llama-cpp") {
            provider_id = "llama-cpp".into();
            let coding = profiles
                .iter()
                .find(|p| p.id == provider_id)
                .is_some_and(|p| {
                    host.provider_capabilities(p)
                        .is_ok_and(|c| c.supports_coding())
                });
            if !coding {
                let answer = read_setup_line(reader, writer, "Start llama.cpp in text-only mode? It cannot use coding tools or claim file changes. [y/N]: ").await?;
                if matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes") {
                    host.client()
                        .dispatch(AppCommand::SelectProviderProfile {
                            provider_id: "llama-cpp".into(),
                        })
                        .await?;
                    return Ok(ProviderChoice::LocalChat);
                }
                write_setup_text(
                    writer,
                    "Local chat not started. Choose minimax, deepseek, server, or /cancel.\n",
                )
                .await?;
                continue;
            }
        }
        if provider_id == "server" {
            provider_id = prompt_compatible_server(host, reader, writer).await?;
            profiles = host.provider_profiles()?;
        } else if let Some(preset) = argentum_providers::provider_preset(&provider_id) {
            if !preset.supported {
                write_setup_text(
                    writer,
                    &format!("{} is not supported: {}\n", preset.label, preset.notes),
                )
                .await?;
                continue;
            }
            if preset.default_endpoint.is_none() {
                write_setup_text(
                    writer,
                    &format!(
                        "{} requires an explicit endpoint. Choose server or use 'argentum provider save'.\n",
                        preset.label
                    ),
                )
                .await?;
                continue;
            }
            if !profiles.iter().any(|p| p.id == provider_id) {
                host.client()
                    .dispatch(AppCommand::AddProviderPreset {
                        preset_id: provider_id.clone(),
                    })
                    .await?;
                profiles = host.provider_profiles()?;
            }
        }
        if let Some(profile) = profiles.iter().find(|profile| profile.id == provider_id) {
            if profile.id == "chatgpt" && !host.provider_credential_configured("chatgpt") {
                write_setup_text(writer,"ChatGPT uses browser sign-in, not an API key. Cancel setup and run 'argentum provider login chatgpt', then return here. No model request was sent.\n").await?;
                continue;
            }
            if let Some(issue) = coding_capability_issue(host, profile)? {
                write_setup_text(
                    writer,
                    &format!(
                        "That profile cannot run the coding workflow: {issue}\nChoose a profile marked coding supported. No inference was started and setup remains incomplete.\n"
                    ),
                )
                .await?;
                continue;
            }
            if argentum_domain::is_supported_hosted_credential_provider_id(&profile.id)
                && !host.provider_credential_configured(&profile.id)
            {
                if allow_credentials {
                    let choice = read_setup_line(
                        reader,
                        writer,
                        "An API key is required. Enter it here with input hidden? [y/N]: ",
                    )
                    .await?;
                    if matches!(choice.to_ascii_lowercase().as_str(), "y" | "yes") {
                        match prompt_secret(&profile.id) {
                            Ok(secret) => match host.set_provider_credential(&profile.id, secret) {
                                Ok(()) => write_setup_text(writer, "Key saved securely. Continuing setup.\n").await?,
                                Err(_) => write_setup_text(writer, "Secure storage could not save the key. Choose another provider or cancel setup.\n").await?,
                            },
                            Err(_) => write_setup_text(writer, "Key entry cancelled or invalid. No key was saved; setup is still open.\n").await?,
                        }
                    }
                }
                if !host.provider_credential_configured(&profile.id) {
                    write_setup_text(writer, &format!("{} is saved, but needs its own API key. Choose local/server, or /cancel and run 'argentum provider credential set {}'. No model request was sent.\n", profile.label, profile.id)).await?;
                    continue;
                }
            }
            return Ok(ProviderChoice::Coding(AppCommand::SetOnboardingProvider {
                provider_id,
            }));
        }
        let saved = profiles
            .iter()
            .map(|profile| profile.id.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        write_setup_text(
            writer,
            &format!(
                "'{provider_id}' is not a saved profile or a supported catalog id. Accepted: a saved profile id ({saved}), a catalog id from the list above, server (connect a new OpenAI-compatible server), local, or /cancel.\n"
            ),
        )
        .await?;
    }
    Err(setup_error("too many invalid provider choices"))
}

async fn prompt_compatible_server<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    host: &CommandHost,
    reader: &mut R,
    writer: &mut W,
) -> Result<String, Box<dyn std::error::Error>> {
    write_setup_text(writer, "Connect an existing HTTP server using the implemented chat-completions tool adapter. Do not enter API keys in URLs or model names.\n").await?;
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let id = read_setup_line(reader, writer, "New profile ID [local-server]: ").await?;
        let id = if id.is_empty() {
            "local-server".to_owned()
        } else {
            id
        };
        if host.provider_profiles()?.iter().any(|p| p.id == id)
            || argentum_providers::provider_preset(&id).is_some()
        {
            write_setup_text(
                writer,
                "That profile ID is already used or reserved; choose a new ID.\n",
            )
            .await?;
            continue;
        }
        let endpoint =
            read_setup_line(reader, writer, "Server API base URL (including /v1): ").await?;
        let model = read_setup_line(reader, writer, "Model ID served by that endpoint: ").await?;
        let profile = argentum_domain::ProviderProfile {
            id: id.clone(),
            label: id.clone(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint,
            model,
            selected: false,
        };
        match argentum_providers::normalize_provider_profile(profile) {
            Ok(profile) => {
                host.client()
                    .dispatch(AppCommand::SaveProviderProfile { profile })
                    .await?;
                return Ok(id);
            }
            Err(error) => {
                write_setup_text(writer, &format!("Profile not saved: {error}\n")).await?
            }
        }
    }
    Err(setup_error("too many invalid server profiles"))
}

async fn ensure_setup_model_budget<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
    host: &CommandHost,
    reader: &mut R,
    writer: &mut W,
) -> Result<(), Box<dyn std::error::Error>> {
    if ensure_local_coding_budget(host)? {
        let profile = host
            .provider_profiles()?
            .into_iter()
            .find(|p| p.selected)
            .ok_or("selected profile unavailable")?;
        let context = host.configured_local_context_tokens(&profile.model)?;
        write_setup_text(writer, &format!("Local coding context: {context} tokens. Sizes: 8K, 16K, 32K, 64K, 128K, 256K. Configure outside chat with: argentum provider context llama-cpp --size 32k. New profiles have no fixed response-token cap (EOS/context/cancellation); existing explicit limits are retained.\n")).await?;
        return Ok(());
    }
    if host.selected_model_budget().ok().flatten().is_some() {
        return Ok(());
    }
    let profile = host
        .provider_profiles()?
        .into_iter()
        .find(|p| p.selected)
        .ok_or_else(|| setup_error("select a provider first"))?;
    write_setup_text(writer, "Set all five model limits before the first request: total context, separate input limit, maximum output, requested output, uncertainty allowance. These are owner declarations, not verified provider capacity. Existing declarations are retained.\n").await?;
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(
            reader,
            writer,
            "Limits TOTAL,INPUT,MAX_OUTPUT,REQUESTED_OUTPUT,UNCERTAINTY: ",
        )
        .await?;
        let limits = match argentum_cli::parse_model_budget_limits(&value) {
            Ok(limits) => limits,
            Err(error) => {
                write_setup_text(writer, &format!("{error}\n")).await?;
                continue;
            }
        };
        match host.declare_model_budget(&profile.id, limits) {
            Ok(_) => return Ok(()),
            Err(error) => write_setup_text(writer, &format!("Limits not saved: {error}\n")).await?,
        }
    }
    Err(setup_error("model limits remain incomplete"))
}

async fn prompt_model<R, W>(
    host: &CommandHost,
    state: &SetupState,
    reader: &mut R,
    writer: &mut W,
    allow_local_model_download: bool,
) -> Result<AppCommand, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let provider_id = state
        .snapshot()
        .provider_id
        .clone()
        .ok_or_else(|| setup_error("onboarding has no selected provider"))?;
    let profile = host
        .provider_profiles()?
        .into_iter()
        .find(|profile| profile.id == provider_id)
        .ok_or_else(|| setup_error("selected provider profile is not available"))?;
    if state.snapshot().guidance == Some(GuidanceLevel::Guided) {
        write_setup_text(
            writer,
            "Guided: choose the model already saved for this provider, or enter another bounded model ID.\n",
        )
        .await?;
    }
    if let Ok(catalog) = request_provider_model_catalog(host, &provider_id).await {
        let models = model_picker::filter_models(&catalog.models, "");
        if !models.is_empty() {
            write_setup_text(
                writer,
                &format!(
                    "Available {} models for {}:\n",
                    provider_catalog_source_label(catalog.source),
                    profile.label
                ),
            )
            .await?;
            for (index, model) in models.iter().enumerate() {
                let context = model
                    .context_window_tokens
                    .map(|tokens| format!("; context {tokens}"))
                    .unwrap_or_else(|| "; context unknown".into());
                let takes = argentum_cli::local_use::takes(model.inputs.as_deref());
                let notes = model_picker::model_notes(model)
                    .into_iter()
                    .map(|note| format!(" [{note}]"))
                    .collect::<String>();
                write_setup_text(
                    writer,
                    &format!(
                        "  {}. {}  {}{}; takes {}{}\n",
                        index + 1,
                        model.id,
                        model.label,
                        context,
                        takes,
                        notes
                    ),
                )
                .await?;
            }
            if models.iter().any(argentum_domain::ProviderModel::is_free) {
                write_setup_text(
                    writer,
                    &format!(
                        "Free models are listed first. {}\n",
                        model_picker::FREE_MODELS_NOTE
                    ),
                )
                .await?;
            }
            let default_model = if models
                .iter()
                .any(|model| model.id == catalog.selected_model)
            {
                catalog.selected_model
            } else {
                models[0].id.clone()
            };
            for _ in 0..MAX_ONBOARDING_ATTEMPTS {
                let value = read_setup_line(
                    reader,
                    writer,
                    &format!("Model number or ID [{default_model}]: "),
                )
                .await?;
                let value = if value.is_empty() {
                    default_model.clone()
                } else {
                    value
                };
                match model_picker::select_model(&models, &value, false) {
                    Ok(model) => {
                        if models
                            .iter()
                            .any(|entry| entry.id == model && entry.lacks_tools())
                        {
                            write_setup_text(
                                writer,
                                "The provider's list says that model cannot call tools, so it cannot run coding tools. Choose another displayed model.\n",
                            )
                            .await?;
                            continue;
                        }
                        let mut candidate = profile.clone();
                        candidate.model = model.clone();
                        if let Some(issue) = coding_capability_issue(host, &candidate)? {
                            write_setup_text(
                                writer,
                                &format!(
                                    "That provider/model cannot run the coding workflow: {issue}\nChoose another displayed model or provider. Your setup remains incomplete.\n"
                                ),
                            )
                            .await?;
                            continue;
                        }
                        return Ok(AppCommand::SetOnboardingModel { provider_id, model });
                    }
                    Err(error) => {
                        write_setup_text(
                            writer,
                            &format!("{error}. Choose a displayed number or exact model ID.\n"),
                        )
                        .await?;
                    }
                }
            }
            return Err(setup_error("too many invalid model choices"));
        }
    }
    if profile.kind == argentum_domain::ProviderKind::LocalLlamaCpp {
        let runtime_root = AppPaths::discover()?.data_dir.join("runtimes");
        prompt_local_runtime_install(reader, writer, allow_local_model_download, &runtime_root)
            .await?;
        for offer in local_model_offers() {
            write_setup_text(
                writer,
                &format!(
                    "Optional local model offer: {} ({}, {}, {} bytes).\nSource revision: {}\nArtifact revision: {}\nSHA-256: {}\nDownload URL: {}\n",
                    offer.label,
                    offer.license,
                    offer.filename,
                    offer.size_bytes,
                    offer.source_revision,
                    offer.artifact_revision,
                    offer.sha256,
                    offer.download_url
                ),
            )
            .await?;
            if allow_local_model_download {
                let choice = read_setup_line(
                    reader,
                    writer,
                    "Download this verified local model now? [y/N]: ",
                )
                .await?;
                if matches!(choice.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    let model_directory = AppPaths::discover()?.data_dir.join("models");
                    write_setup_text(
                        writer,
                        "Downloading the local model; this may take a while.\n",
                    )
                    .await?;
                    writer.flush().await?;
                    match download_local_model(*offer, model_directory).await {
                        Ok(_) => {
                            write_setup_text(
                                writer,
                                "Local model download and integrity check passed.\n",
                            )
                            .await?;
                            let mut candidate = profile.clone();
                            candidate.model = offer.id.to_owned();
                            if let Some(issue) = coding_capability_issue(host, &candidate)? {
                                write_setup_text(
                                    writer,
                                    &format!(
                                        "That provider/model cannot run the coding workflow: {issue}\nChoose a supported provider/model. Setup remains incomplete.\n"
                                    ),
                                )
                                .await?;
                                continue;
                            }
                            return Ok(AppCommand::SetOnboardingModel {
                                provider_id,
                                model: offer.id.to_owned(),
                            });
                        }
                        Err(error) => {
                            write_setup_text(
                                writer,
                                &format!(
                                    "Local model download was not completed: {error}. Enter a model ID manually.\n"
                                ),
                            )
                            .await?;
                        }
                    }
                }
            }
        }
        write_setup_text(
            writer,
            "The runtime and model are optional and are never fetched or started without separate confirmation. You may also add a GGUF file supported by the pinned llama.cpp runtime.\n",
        )
        .await?;
    }
    let default_model = state
        .snapshot()
        .model
        .clone()
        .unwrap_or_else(|| profile.model.clone());
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(reader, writer, &format!("Model [{default_model}]: ")).await?;
        let model = if value.is_empty() {
            default_model.clone()
        } else {
            value
        };
        if !model.trim().is_empty()
            && model.chars().count() <= 256
            && !model.chars().any(char::is_control)
        {
            let mut candidate = profile.clone();
            candidate.model = model.clone();
            if let Some(issue) = coding_capability_issue(host, &candidate)? {
                write_setup_text(
                    writer,
                    &format!(
                        "That provider/model cannot run the coding workflow: {issue}\nChoose another provider/model. Setup remains incomplete.\n"
                    ),
                )
                .await?;
                continue;
            }
            return Ok(AppCommand::SetOnboardingModel { provider_id, model });
        }
        write_setup_text(
            writer,
            "The model must be nonempty, at most 256 characters, and contain no control characters.\n",
        )
        .await?;
    }
    Err(setup_error("too many invalid model choices"))
}

/// `argentum local ...`. Runs on its own thread and runtime so the blocking
/// confirmation prompt never stalls other work, and Ctrl+C cancels a download.
async fn run_local_command(
    command: argentum_cli::local_setup::LocalCommand,
) -> Result<i32, Box<dyn std::error::Error>> {
    use argentum_cli::local_setup::LocalCommand;
    use std::io::IsTerminal;
    if let LocalCommand::Use(command) = command {
        return run_local_use_command(command).await;
    }
    let paths = AppPaths::discover()?;
    let layout = argentum_cli::local_setup::layout(&paths.data_dir)
        .ok_or("this build has no local runtime pin")?;
    let source = argentum_update::addon::Network::new().map_err(|error| error.to_string())?;
    let hardware = argentum_platform::detect_hardware();
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let code = tokio::task::spawn_blocking(move || -> Result<i32, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let stdin = io::stdin();
        let mut input = stdin.lock();
        let stdout = io::stdout();
        let mut output = stdout.lock();
        if let LocalCommand::Hub(command) = command {
            let secrets =
                argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
            return Ok(runtime.block_on(argentum_cli::local_hub::run(
                command,
                &layout,
                &argentum_cli::local_setup::memory_facts(&hardware),
                argentum_cli::local_hub::hub_token(secrets.as_ref()),
                argentum_cli::local_setup::Console {
                    input: &mut input,
                    out: &mut output,
                    interactive,
                },
                async {
                    let _ = tokio::signal::ctrl_c().await;
                },
            )));
        }
        Ok(runtime.block_on(argentum_cli::local_setup::run(
            command,
            &layout,
            &hardware,
            &source,
            argentum_cli::local_setup::Console {
                input: &mut input,
                out: &mut output,
                interactive,
            },
            async {
                let _ = tokio::signal::ctrl_c().await;
            },
        )))
    })
    .await??;
    Ok(code)
}

/// `argentum local use`: lists the downloaded models, or selects one for the
/// workspace with a context size that suits this computer. Starts nothing.
async fn run_local_use_command(
    command: argentum_cli::local_setup::UseCommand,
) -> Result<i32, Box<dyn std::error::Error>> {
    use argentum_cli::{local_setup, local_use};
    let layout = local_setup::layout(&AppPaths::discover()?.data_dir)
        .ok_or("this build has no local runtime pin")?;
    let memory = local_setup::memory_facts(&argentum_platform::detect_hardware());
    let models = local_use::local_model_files(&layout.models_dir);
    let Some(name) = command.model else {
        for model in &models {
            let start = local_use::suggested_start(model, &memory);
            println!(
                "{:<56} {:>9}  {}, {}K context, reads {}",
                model.name,
                local_setup::size_text(model.size_bytes),
                local_setup::fit_badge(start.fit),
                start.context_tokens / 1024,
                if model.reads_pictures() {
                    "text and pictures"
                } else {
                    "text"
                }
            );
        }
        if models.is_empty() {
            println!("No model is downloaded. Find one with: argentum local search WORDS");
        }
        return Ok(local_setup::EXIT_OK);
    };
    let Some(model) = models.iter().find(|model| model.name == name) else {
        println!(
            "{name} is not in {}. See the choices with: argentum local use",
            layout.models_dir.display()
        );
        return Ok(local_setup::EXIT_FAILED);
    };
    let context = command
        .context_tokens
        .unwrap_or_else(|| local_use::suggested_start(model, &memory).context_tokens);
    let options = CommonOptions {
        workspace: command.workspace.unwrap_or_else(default_workspace),
        database: command.database,
        ..CommonOptions::default()
    };
    with_one_shot_host(options.host_config()?, move |host| {
        Box::pin(async move {
            Ok(host
                .local_handle()
                .select_local_model(&name, context)
                .await?)
        })
    })
    .await?;
    println!(
        "Selected {} with {}K tokens of context. 'argentum chat' or 'argentum run' shows the exact launch and asks before it starts.",
        model.name,
        context / 1024
    );
    Ok(local_setup::EXIT_OK)
}

async fn prompt_local_runtime_install<R, W>(
    reader: &mut R,
    writer: &mut W,
    allow_download: bool,
    runtime_root: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    for offer in local_runtime_offers() {
        let bundle_path = local_runtime_bundle_path(runtime_root, offer)?;
        write_setup_text(
            writer,
            &format!(
                "Optional contained runtime: llama.cpp {} {} for {} {} ({} bytes, {}).\nSHA-256: {}\nDownload URL: {}\nInstall path: {}\n",
                offer.version,
                offer.backend,
                offer.platform,
                offer.arch,
                offer.size_bytes,
                offer.license,
                offer.sha256,
                offer.download_url,
                bundle_path.display()
            ),
        )
        .await?;
        if runtime_bundle_is_valid(&bundle_path, offer) {
            write_setup_text(
                writer,
                "The verified runtime bundle is already installed.\n",
            )
            .await?;
            continue;
        }
        if !allow_download {
            write_setup_text(
                writer,
                "The runtime bundle was not downloaded in this mode.\n",
            )
            .await?;
            continue;
        }
        let choice = read_setup_line(
            reader,
            writer,
            "Download this verified runtime bundle now? [y/N]: ",
        )
        .await?;
        if !matches!(choice.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            write_setup_text(writer, "The runtime bundle was not downloaded.\n").await?;
            continue;
        }
        write_setup_text(writer, "Downloading the contained runtime bundle.\n").await?;
        writer.flush().await?;
        match install_local_runtime(*offer, runtime_root).await {
            Ok(_) => {
                write_setup_text(
                    writer,
                    "Runtime download, archive validation, and integrity checks passed.\n",
                )
                .await?;
            }
            Err(error) => {
                write_setup_text(
                    writer,
                    &format!("Runtime download was not completed: {error}.\n"),
                )
                .await?;
            }
        }
    }
    Ok(())
}

async fn maybe_activate_local_runtime<R, W>(
    host: &CommandHost,
    profile_id: Option<&str>,
    reader: &mut R,
    writer: &mut W,
    allow_direct_confirmation: bool,
) -> Result<bool, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let profiles = host.provider_profiles()?;
    let profile = match profile_id {
        Some(profile_id) => profiles
            .into_iter()
            .find(|profile| profile.id == profile_id),
        None => profiles.into_iter().find(|profile| profile.selected),
    };
    let Some(profile) = profile else {
        return Ok(false);
    };
    if profile.kind != argentum_domain::ProviderKind::LocalLlamaCpp {
        return Ok(true);
    }
    if host.local_runtime_active(&profile.model).await {
        return Ok(true);
    }
    if !allow_direct_confirmation || !host.local_runtime_configured() {
        return Ok(false);
    }

    let model = profile.model;
    run_local_runtime_terminal_activation(
        &model,
        reader,
        writer,
        || host.prepare_local_runtime(model.clone()),
        |plan| host.local_handle().approve_local_runtime(plan),
        |prepared, approval| host.activate_local_runtime(prepared, approval),
    )
    .await
}

async fn run_local_runtime_terminal_activation<R, W, P, PFut, PE, I, IE, A, AFut, AE>(
    model: &str,
    reader: &mut R,
    writer: &mut W,
    prepare: P,
    issue_approval: I,
    activate: A,
) -> Result<bool, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    P: FnOnce() -> PFut,
    PFut: Future<Output = Result<PreparedLocalRuntime, PE>>,
    PE: std::fmt::Display,
    I: FnOnce(&LocalRuntimeLaunchPlan) -> Result<LocalRuntimeLaunchApproval, IE>,
    IE: std::error::Error + 'static,
    A: FnOnce(PreparedLocalRuntime, LocalRuntimeLaunchApproval) -> AFut,
    AFut: Future<Output = Result<std::sync::Arc<LocalRuntimeClient>, AE>>,
    AE: std::error::Error + 'static,
{
    let choice = read_setup_line(
        reader,
        writer,
        &format!("Review a contained local runtime launch plan for {model}? [y/N]: "),
    )
    .await?;
    if !matches!(choice.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        write_setup_text(writer, "The optional local runtime was not started.\n").await?;
        return Ok(false);
    }

    let prepared = match prepare().await {
        Ok(prepared) => prepared,
        Err(error) => {
            write_setup_text(
                writer,
                &format!("The optional local runtime remains stopped: {error}.\n"),
            )
            .await?;
            return Ok(false);
        }
    };
    let Some(approval) =
        confirm_local_runtime_launch(reader, writer, prepared.plan(), issue_approval).await?
    else {
        return Ok(false);
    };
    write_setup_text(writer, "Starting the approved contained local runtime.\n").await?;
    writer.flush().await?;
    let client = activate(prepared, approval).await?;
    let lease = client.lease();
    write_setup_text(
        writer,
        &format!(
            "Local runtime active with process {}, runtime generation {}, authority generation {}, and a verified model lease.\n",
            lease.pid(),
            lease.generation(),
            lease.authority_generation_ordinal()
        ),
    )
    .await?;
    Ok(true)
}

async fn confirm_local_runtime_launch<R, W, F, E>(
    reader: &mut R,
    writer: &mut W,
    plan: &LocalRuntimeLaunchPlan,
    issue_approval: F,
) -> Result<Option<LocalRuntimeLaunchApproval>, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnOnce(&LocalRuntimeLaunchPlan) -> Result<LocalRuntimeLaunchApproval, E>,
    E: std::error::Error + 'static,
{
    write_setup_text(writer, &format_local_runtime_launch_plan(plan)).await?;
    let choice = read_setup_line(
        reader,
        writer,
        "Start this contained local runtime now? [y/N]: ",
    )
    .await?;
    if !matches!(choice.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        write_setup_text(writer, "The optional local runtime was not started.\n").await?;
        return Ok(None);
    }
    Ok(Some(issue_approval(plan)?))
}

fn format_local_runtime_launch_plan(plan: &LocalRuntimeLaunchPlan) -> String {
    let mut text = format!(
        "Contained local runtime launch plan:\n  Runtime: {} {}\n  Bundle SHA-256: {}\n  Launcher: {}\n  Launcher SHA-256: {}\n  Model: {}\n  Model path: {}\n  Model bytes: {}\n  Model maximum bytes: {}\n  Managed active process limit: {}\n  Managed CPU rate percent: {}\n  Managed process memory bytes: {}\n  Managed job memory bytes: {}\n  Managed output hash bytes per stream: {}\n  Model SHA-256: {}\n  Adapter files: {}\n{}  Bind: {}:{}\n  API prefix: {}\n  Context tokens: {}\n  GPU placement policy: {}\n  Environment SHA-256: {}\n  Disabled features: {}\n  Exact process arguments:\n",
        plan.runtime_id,
        plan.runtime_version,
        plan.runtime_bundle_sha256,
        plan.program.display(),
        plan.executable_sha256,
        plan.model,
        plan.model_path.display(),
        plan.model_size_bytes,
        plan.max_model_bytes,
        plan.managed_active_process_limit,
        plan.managed_cpu_rate_percent,
        plan.managed_process_memory_bytes,
        plan.managed_job_memory_bytes,
        plan.managed_output_hash_limit,
        plan.model_sha256,
        plan.auxiliary_model_files.len(),
        plan.auxiliary_model_files
            .iter()
            .map(|file| {
                let kind = match file.kind {
                    argentum_providers::LocalModelComponentKind::Lora => "LoRA",
                    argentum_providers::LocalModelComponentKind::Mmproj => "mmproj",
                };
                format!(
                    "    {kind}: {} bytes, SHA-256 {}, {}
",
                    file.size_bytes,
                    file.sha256,
                    file.path.display()
                )
            })
            .collect::<String>(),
        plan.host,
        plan.port,
        plan.api_prefix,
        plan.context_tokens,
        plan.gpu_layer_policy,
        plan.environment_sha256.0,
        plan.disabled_features.join(", ")
    );
    for argument in &plan.arguments {
        text.push_str("    ");
        text.push_str(argument);
        text.push('\n');
    }
    text.push_str("  Launch binding SHA-256: ");
    text.push_str(&plan.digest().0);
    text.push('\n');
    text
}

struct ProviderCatalogChoice {
    models: Vec<ProviderModel>,
    selected_model: String,
    source: ProviderCatalogSource,
}

async fn request_provider_model_catalog(
    host: &CommandHost,
    provider_id: &str,
) -> Result<ProviderCatalogChoice, Box<dyn std::error::Error>> {
    let client = host.client();
    let mut events = client.subscribe();
    client
        .dispatch(AppCommand::ListProviderModels {
            provider_id: provider_id.to_owned(),
        })
        .await?;
    while let Ok(event) = events.try_recv() {
        if let argentum_domain::AppEvent::ProviderModelsSnapshot {
            provider_id: snapshot_provider_id,
            models,
            selected_model,
            source,
        } = event
        {
            if snapshot_provider_id == provider_id {
                return Ok(ProviderCatalogChoice {
                    models,
                    selected_model,
                    source,
                });
            }
        }
    }
    Err("provider command completed without a model catalog".into())
}

fn provider_catalog_source_label(source: ProviderCatalogSource) -> &'static str {
    match source {
        ProviderCatalogSource::Live => "live",
        ProviderCatalogSource::Cached => "cached",
        ProviderCatalogSource::Known => "known",
    }
}

async fn prompt_workspace<R, W>(
    host: &CommandHost,
    state: &SetupState,
    reader: &mut R,
    writer: &mut W,
) -> Result<AppCommand, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    if state.snapshot().guidance == Some(GuidanceLevel::Guided) {
        write_setup_text(
            writer,
            "Guided: choose an accessible directory. Argentum canonicalizes it before persistence.\n",
        )
        .await?;
    }
    let default_workspace = state
        .snapshot()
        .workspace
        .clone()
        .unwrap_or_else(|| host.workspace_root().to_path_buf());
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(
            reader,
            writer,
            &format!("Workspace path [{}]: ", default_workspace.display()),
        )
        .await?;
        let workspace = if value.is_empty() {
            default_workspace.clone()
        } else {
            PathBuf::from(value)
        };
        if std::fs::canonicalize(&workspace)
            .map(|path| path.is_dir())
            .unwrap_or(false)
        {
            return Ok(AppCommand::SetOnboardingWorkspace { workspace });
        }
        write_setup_text(writer, "That workspace is not an accessible directory.\n").await?;
    }
    Err(setup_error("too many invalid workspace choices"))
}

async fn prompt_permission<R, W>(
    host: &CommandHost,
    state: &SetupState,
    reader: &mut R,
    writer: &mut W,
) -> Result<AppCommand, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let harness = host.harness_snapshot()?;
    let profiles = harness
        .execution_profiles
        .iter()
        .filter(|profile| profile.selectable)
        .collect::<Vec<_>>();
    if profiles.is_empty() {
        return Err(setup_error("no permission profiles are available"));
    }
    if state.snapshot().guidance == Some(GuidanceLevel::Guided) {
        write_setup_text(
            writer,
            "Guided uses workspace-write scope and prompts before every mutation or process. Full Access uses unrestricted scope and no Argentum approval prompts, while operating-system permissions and security invariants still apply.\n",
        )
        .await?;
    }
    for profile in &profiles {
        write_setup_text(writer, &format!("  {}  {}\n", profile.id, profile.label)).await?;
    }
    let default_id = profiles
        .iter()
        .find(|profile| profile.selected)
        .map(|profile| profile.id.clone())
        .unwrap_or_else(|| profiles[0].id.clone());
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(
            reader,
            writer,
            &format!("Permission profile ID [{default_id}]: "),
        )
        .await?;
        let profile_id = if value.is_empty() {
            default_id.clone()
        } else {
            value
        };
        if profiles.iter().any(|profile| profile.id == profile_id) {
            return Ok(AppCommand::SetOnboardingPermission { profile_id });
        }
        write_setup_text(writer, "That permission profile is not selectable.\n").await?;
    }
    Err(setup_error("too many invalid permission choices"))
}

async fn show_review<W>(
    host: &CommandHost,
    state: &SetupState,
    writer: &mut W,
    isolated_database: Option<&Path>,
) -> Result<(), Box<dyn std::error::Error>>
where
    W: AsyncWrite + Unpin,
{
    let snapshot = state.snapshot();
    let provider_id = snapshot
        .provider_id
        .as_deref()
        .ok_or_else(|| setup_error("onboarding review has no provider"))?;
    let provider = host
        .provider_profiles()?
        .into_iter()
        .find(|profile| profile.id == provider_id)
        .ok_or_else(|| setup_error("onboarding review provider is unavailable"))?;
    let credential = credential_state_label(snapshot.credential_state);
    let workspace = snapshot.workspace.as_deref().map_or_else(
        || "not selected".to_owned(),
        |path| path.display().to_string(),
    );
    let model = snapshot.model.as_deref().unwrap_or("not selected");
    let mut capability_profile = provider.clone();
    capability_profile.model = model.to_owned();
    let coding_capability = coding_capability_issue(host, &capability_profile)?.map_or_else(
        || "supported".to_owned(),
        |issue| format!("unavailable: {issue}"),
    );
    let permission = snapshot
        .permission_profile_id
        .as_deref()
        .unwrap_or("not selected");
    let harness = host.harness_snapshot()?;
    let enabled_tools = harness
        .capabilities
        .iter()
        .filter(|capability| capability.kind == HarnessCapabilityKind::Tool && capability.enabled)
        .map(|capability| capability.id.as_str())
        .collect::<Vec<_>>();
    let enabled_tools = if enabled_tools.is_empty() {
        "none".to_owned()
    } else {
        enabled_tools.join(", ")
    };
    let data_dir = match isolated_database.and_then(Path::parent) {
        Some(path) => path.to_path_buf(),
        None => AppPaths::discover()?.data_dir,
    };
    write_setup_text(
        writer,
        &format!(
            "Final review\nworkspace: {workspace}\nprovider: {} ({})\nmodel: {model}\ncoding capability: {coding_capability}\ncredential state: {credential}\npermission profile: {permission}\nenabled tools: {enabled_tools}\ninstalled plugins: none in Phase 3\nconfigured MCP servers: none in Phase 3\ndata directory: {}\nnetwork policy: unchanged\nfull access: disabled\nmigration: not selected\nconnection: {}\ncompletion: pending confirmation\n",
            provider.id,
            provider.label,
            data_dir.display(),
            connection_state_label(snapshot.connection_state)
        ),
    )
    .await?;
    Ok(())
}

fn coding_capability_issue(
    host: &CommandHost,
    profile: &argentum_domain::ProviderProfile,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let resolution = host.provider_capabilities(profile)?;
    Ok((!resolution.supports_coding()).then(|| resolution.detail.to_owned()))
}

async fn prompt_confirmation<R, W>(
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    for _ in 0..MAX_ONBOARDING_ATTEMPTS {
        let value = read_setup_line(reader, writer, "Complete setup? [y/N]: ").await?;
        match value.to_ascii_lowercase().as_str() {
            "y" | "yes" => return Ok(true),
            "" | "n" | "no" => return Ok(false),
            _ => {
                write_setup_text(
                    writer,
                    "Answer y to complete setup or n to leave it incomplete.\n",
                )
                .await?
            }
        }
    }
    Err(setup_error("too many invalid review choices"))
}

async fn read_setup_line<R, W>(
    reader: &mut R,
    writer: &mut W,
    prompt: &str,
) -> Result<String, Box<dyn std::error::Error>>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    write_setup_text(writer, prompt).await?;
    let mut bytes = Vec::with_capacity(MAX_ONBOARDING_INPUT_BYTES);
    loop {
        let buffer = reader.fill_buf().await?;
        if buffer.is_empty() {
            if bytes.is_empty() {
                return Err(setup_error("onboarding input ended before completion"));
            }
            break;
        }
        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let requested = newline.map_or(buffer.len(), |index| index + 1);
        let available = MAX_ONBOARDING_INPUT_BYTES + 1 - bytes.len();
        if requested > available {
            reader.consume(available);
            return Err(setup_error("onboarding input exceeds the size limit"));
        }
        bytes.extend_from_slice(&buffer[..requested]);
        reader.consume(requested);
        if newline.is_some() {
            break;
        }
    }
    let line = String::from_utf8(bytes)
        .map_err(|_| setup_error("onboarding input must be valid UTF-8"))?;
    let line = line.trim_end_matches(['\r', '\n']).trim().to_owned();
    if line == "/cancel" {
        return Err(setup_error(
            "setup cancelled; saved settings retained; run 'argentum chat' to resume",
        ));
    }
    Ok(line)
}

async fn write_setup_text<W>(writer: &mut W, text: &str) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
{
    writer.write_all(text.as_bytes()).await?;
    writer.flush().await
}

fn setup_error(message: &str) -> Box<dyn std::error::Error> {
    Box::new(io::Error::new(
        io::ErrorKind::InvalidInput,
        message.to_owned(),
    ))
}

fn credential_state_label(state: OnboardingCredentialState) -> &'static str {
    match state {
        OnboardingCredentialState::NotRequired => "not required",
        OnboardingCredentialState::Missing => "missing",
        OnboardingCredentialState::Configured => "configured",
        OnboardingCredentialState::Unavailable => "unavailable",
    }
}

fn connection_state_label(state: argentum_domain::OnboardingConnectionState) -> &'static str {
    match state {
        argentum_domain::OnboardingConnectionState::NotTested => "not tested",
        argentum_domain::OnboardingConnectionState::Testing => "testing",
        argentum_domain::OnboardingConnectionState::Reachable => "reachable",
        argentum_domain::OnboardingConnectionState::Failed => "failed",
    }
}

fn learn_command(words: &[&str]) -> Result<AppCommand, String> {
    let id = |text: &str| {
        text.parse::<i64>()
            .map_err(|_| "that is not an id from 'learn list'".to_owned())
    };
    Ok(match words {
        [] | ["list"] => AppCommand::LoadLearning,
        ["add", correction, expected @ ..] if !expected.is_empty() => AppCommand::AddCorrection {
            correction: (*correction).into(),
            expected: expected.iter().map(|line| (*line).into()).collect(),
        },
        ["remove", case] => AppCommand::RemoveCorrection { case_id: id(case)? },
        ["propose"] => AppCommand::DraftWorkflow { text: None },
        ["propose", text] => AppCommand::DraftWorkflow {
            text: Some((*text).into()),
        },
        ["compare", version] => AppCommand::CompareWorkflow {
            revision_id: id(version)?,
        },
        ["approve", version] => AppCommand::ApproveWorkflow {
            revision_id: id(version)?,
            accept_regressions: false,
        },
        ["approve", version, "anyway"] => AppCommand::ApproveWorkflow {
            revision_id: id(version)?,
            accept_regressions: true,
        },
        ["rollback"] => AppCommand::RollBackWorkflow,
        _ => {
            return Err("learn requires 'list', 'add CORRECTION COMMAND...', 'remove CASE_ID', 'propose [TEXT]', 'compare VERSION', 'approve VERSION [anyway]' or 'rollback'".into())
        }
    })
}

async fn run_learn_command(
    options: CommonOptions,
    command: AppCommand,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let at_terminal = direct_local_user_interaction(
        options.non_interactive,
        json,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    );
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let mut events = host.client().subscribe();
            if at_terminal {
                host.local_handle().dispatch(command).await?;
            } else {
                host.client().dispatch(command).await?;
            }
            let mut last = None;
            while let Ok(event) = events.try_recv() {
                if let argentum_domain::AppEvent::LearningSnapshot {
                    state,
                    most_requests,
                    notice,
                    refused,
                    ..
                } = event
                {
                    last = Some((state, most_requests, notice, refused));
                }
            }
            let (state, most_requests, notice, refused) =
                last.ok_or("the command ended without a result")?;
            if refused {
                return Err(notice.unwrap_or_default().into());
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({"learning": state, "most_requests": most_requests, "notice": notice})
                );
            } else {
                print_learning(&state, most_requests);
                if let Some(notice) = notice {
                    println!("{notice}");
                }
            }
            Ok(())
        })
    })
    .await
}

fn print_learning(state: &argentum_domain::learning::LearningState, most_requests: u64) {
    println!("Corrections:");
    for case in &state.cases {
        println!(
            "  {} [{}] {} -> {}",
            case.id,
            case.repository,
            case.correction,
            case.expected.join("; ")
        );
    }
    println!("Versions:");
    println!(
        "  built in{}",
        if state.current.is_none() {
            " [in use]"
        } else {
            ""
        }
    );
    for revision in &state.revisions {
        let used = if state.current == Some(revision.id) {
            " [in use]"
        } else {
            ""
        };
        println!(
            "  {}{used} {}",
            revision.id,
            revision.text.replace('\n', "\n    ")
        );
        let Some(comparison) = &revision.comparison else {
            continue;
        };
        println!(
            "    Compared with {}: {} improved, {} got worse",
            comparison.model,
            comparison.improved(),
            comparison.regressed()
        );
        for result in &comparison.results {
            let word = |passed| if passed { "right" } else { "wrong" };
            println!(
                "      [{}{}] {}: was {}, now {}",
                result.repository,
                if result.unseen { ", new to it" } else { "" },
                result.correction,
                word(result.before),
                word(result.after)
            );
        }
        for (name, cost) in [
            ("before", comparison.before_cost),
            ("now", comparison.after_cost),
        ] {
            println!(
                "    Cost {name}: {} requests, {} tokens in, {} out",
                cost.requests, cost.input_tokens, cost.output_tokens
            );
        }
    }
    println!("A comparison takes at most {most_requests} model requests.");
}

/// How the owner wants Argentum to sound.
async fn saved_voice(
    config: HostConfig,
) -> Result<argentum_domain::modules::VoiceChoice, Box<dyn std::error::Error>> {
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let mut events = client.subscribe();
            client.dispatch(AppCommand::LoadModuleSettings).await?;
            let mut choice = argentum_domain::modules::VoiceChoice::default();
            while let Ok(event) = events.try_recv() {
                if let argentum_domain::AppEvent::ModuleSettingsSnapshot { settings } = event {
                    choice = argentum_domain::modules::VoiceChoice::from_settings(&settings);
                }
            }
            Ok(choice)
        })
    })
    .await
}

/// The one installed voice whose name has `wanted` in it. Empty is the Windows voice.
fn installed_voice(voices: &[String], wanted: &str) -> Result<String, String> {
    let wanted = wanted.trim().to_lowercase();
    if wanted.is_empty() {
        return Ok(String::new());
    }
    if let Some(exact) = voices.iter().find(|name| name.to_lowercase() == wanted) {
        return Ok(exact.clone());
    }
    let mut matching = voices
        .iter()
        .filter(|name| name.to_lowercase().contains(&wanted));
    match (matching.next(), matching.next()) {
        (Some(one), None) => Ok(one.clone()),
        (Some(_), Some(_)) => Err("more than one voice has that name. Write more of it".into()),
        _ => Err("no such voice is installed. 'argentum voice list' names them".into()),
    }
}

/// Runs on its own thread, so the question never stalls other work.
async fn install_own_voice(yes: bool) -> Result<i32, Box<dyn std::error::Error>> {
    let folder = argentum_cli::voice_setup::find()
        .ok_or("Argentum's own voice is not available on this system yet")?;
    let source = argentum_update::addon::Network::new().map_err(|error| error.to_string())?;
    let interactive = io::stdin().is_terminal() && io::stdout().is_terminal();
    let code = tokio::task::spawn_blocking(move || -> Result<i32, String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        Ok(runtime.block_on(argentum_cli::voice_setup::install(
            &folder,
            yes,
            &source,
            argentum_cli::local_setup::Console {
                input: &mut io::stdin().lock(),
                out: &mut io::stdout().lock(),
                interactive,
            },
            async {
                let _ = tokio::signal::ctrl_c().await;
            },
        )))
    })
    .await??;
    Ok(code)
}

/// Speech on this computer. Each half needs its module on, and the microphone opens
/// only for a person at this terminal, so a script or the agent cannot listen.
async fn run_voice_command(
    options: CommonOptions,
    action: VoiceAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_domain::modules::{
        READ_ALOUD, READ_ALOUD_CAPABILITY, SETTING_VOICE, VOICE_INPUT_CAPABILITY,
    };
    let at_terminal = direct_local_user_interaction(
        options.non_interactive,
        json,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    );
    let needed = match &action {
        VoiceAction::Say(_) => READ_ALOUD_CAPABILITY,
        VoiceAction::Listen | VoiceAction::File(_) => VOICE_INPUT_CAPABILITY,
        VoiceAction::Set(key, value) => {
            let value = if key == SETTING_VOICE {
                let voices = tokio::task::spawn_blocking(argentum_speech::voices).await??;
                installed_voice(&voices, value)?
            } else {
                value.clone()
            };
            let action = HarnessAction::SetModuleSetting {
                module_id: READ_ALOUD.id.into(),
                key: key.clone(),
                value,
            };
            return run_harness_command(options, action, json).await;
        }
        VoiceAction::Install { yes } => {
            let code = install_own_voice(*yes).await?;
            if code != 0 {
                std::process::exit(code);
            }
            // Only a person at this terminal can change a setting.
            if !at_terminal {
                println!("Choose it with: argentum voice set voice warden");
                return Ok(());
            }
            let action = HarnessAction::SetModuleSetting {
                module_id: READ_ALOUD.id.into(),
                key: SETTING_VOICE.into(),
                value: argentum_speech::OWN_VOICE.into(),
            };
            return run_harness_command(options, action, json).await;
        }
        VoiceAction::Remove => {
            let folder =
                argentum_cli::voice_setup::find().ok_or("there is no such voice on this system")?;
            tokio::task::spawn_blocking(move || argentum_cli::voice_setup::remove(&folder))
                .await?
                .map_err(|error| error.to_string())?;
            println!(
                "{} is removed. If it was the chosen voice, the Windows voice reads instead.",
                argentum_speech::OWN_VOICE
            );
            return Ok(());
        }
        VoiceAction::List => {
            let choice = saved_voice(options.host_config()?).await?;
            let voices = tokio::task::spawn_blocking(argentum_speech::voices).await??;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "voices": voices,
                        "voice": choice.voice,
                        "speed": choice.speed,
                        "pitch": choice.pitch,
                        "every_reply": choice.every_reply,
                    })
                );
                return Ok(());
            }
            println!(
                "{} Windows voice",
                if choice.voice.is_empty() { "*" } else { " " }
            );
            for voice in &voices {
                println!("{} {voice}", if *voice == choice.voice { "*" } else { " " });
            }
            if argentum_speech::own_voice_supported()
                && !voices
                    .iter()
                    .any(|voice| voice == argentum_speech::OWN_VOICE)
            {
                println!(
                    "'argentum voice install' downloads {}, Argentum's own voice",
                    argentum_speech::OWN_VOICE
                );
            }
            println!(
                "Speed {}, pitch {}, read every reply: {}",
                choice.speed,
                choice.pitch,
                if choice.every_reply { "yes" } else { "no" }
            );
            return Ok(());
        }
    };
    let config = options.host_config()?;
    let on = with_one_shot_host(config.clone(), move |host| {
        Box::pin(async move {
            Ok(host
                .harness_snapshot()?
                .capabilities
                .iter()
                .any(|capability| capability.id == needed && capability.enabled))
        })
    })
    .await?;
    if !on {
        return Err(format!(
            "this module is off. 'argentum harness modules' shows what it reaches, and \
             'argentum harness capability {needed} enable' turns it on"
        )
        .into());
    }
    let stop = argentum_speech::Stop::default();
    let words = match action {
        VoiceAction::Say(text) => {
            let choice = saved_voice(config).await?;
            tokio::task::spawn_blocking(move || {
                argentum_speech::speak(&text, &argentum_cli::manner(choice), &stop)
            })
            .await??;
            return Ok(());
        }
        VoiceAction::File(path) => {
            tokio::task::spawn_blocking(move || argentum_speech::transcribe_wave(&path)).await??
        }
        VoiceAction::List
        | VoiceAction::Set(..)
        | VoiceAction::Install { .. }
        | VoiceAction::Remove => return Ok(()),
        VoiceAction::Listen => {
            if !at_terminal {
                return Err("voice listen needs a person at an interactive terminal".into());
            }
            eprintln!("Listening. Press Enter to stop. Nothing is saved or sent.");
            let done = stop.clone();
            // Left behind if the limit ends the recording first. The process ends after this.
            std::thread::spawn(move || {
                let _ = io::stdin().read_line(&mut String::new());
                done.stop();
            });
            tokio::task::spawn_blocking(move || {
                argentum_speech::listen(&stop, argentum_speech::LISTEN_LIMIT)
            })
            .await??
        }
    };
    if json {
        println!("{}", serde_json::json!({ "text": words }));
    } else {
        println!("{words}");
    }
    Ok(())
}

fn print_module_cards(cards: &[argentum_domain::module_cards::ModuleCard]) {
    use argentum_domain::module_cards::ModuleCardKind;
    if cards.is_empty() {
        println!("No module matches.");
    }
    for card in cards {
        let state = if card.recovery_pending {
            "needs recovery"
        } else if !card.available {
            "not available"
        } else if !card.installed {
            "not installed"
        } else if card.enabled {
            "on"
        } else {
            "off"
        };
        println!("{} [{state}]", card.label);
        println!("  {}", card.summary);
        if !card.available && !card.reason.is_empty() {
            println!("  Not available: {}", card.reason);
        }
        println!("  Can reach: {}", card.access);
        if !card.tools.is_empty() {
            println!("  Gives the agent: {}", card.tools.join("; "));
        }
        println!("  Publisher: {}, version {}", card.publisher, card.version);
        if card.available {
            let next = if card.enabled { "disable" } else { "enable" };
            match card.kind {
                ModuleCardKind::Capability => {
                    println!("  argentum harness capability {} {next}", card.id);
                }
                ModuleCardKind::Service if !card.installed => {
                    println!("  argentum harness module {} install", card.id);
                }
                ModuleCardKind::Service => {
                    println!("  argentum harness module {} {next}", card.id);
                }
            }
        }
    }
}

async fn run_harness_command(
    options: CommonOptions,
    action: HarnessAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let local_authority_observed = direct_local_user_interaction(
        options.non_interactive,
        json,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    );
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            match action {
                HarnessAction::Status => {}
                HarnessAction::Modules { query } => {
                    let mut cards =
                        argentum_domain::module_cards::module_cards(&host.harness_snapshot()?);
                    cards.retain(|card| card.matches(&query));
                    if json {
                        println!("{}", serde_json::json!({ "modules": cards }));
                    } else {
                        print_module_cards(&cards);
                    }
                    return Ok(());
                }
                HarnessAction::CodeServers => return print_code_servers(host, json).await,
                HarnessAction::Hook(HookCliAction::List) => print_hooks(host, json).await?,
                HarnessAction::Hook(HookCliAction::Add(hook)) => {
                    let command = AppCommand::AddAgentHook { hook };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                }
                HarnessAction::Hook(HookCliAction::Remove(hook_id)) => {
                    let command = AppCommand::RemoveAgentHook { hook_id };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                }
                HarnessAction::SetBackend { enabled } => {
                    host.client()
                        .dispatch(AppCommand::SetLocalBackendEnabled { enabled })
                        .await?;
                }
                HarnessAction::SetModule { module_id, action } => {
                    host.client()
                        .dispatch(AppCommand::SetHarnessModule { module_id, action })
                        .await?;
                }
                HarnessAction::SelectProfile { profile_id } => {
                    host.client()
                        .dispatch(AppCommand::SelectHarnessProfile { profile_id })
                        .await?;
                }
                HarnessAction::SetSurface { surface, visible } => {
                    host.client()
                        .dispatch(AppCommand::SetSurfaceVisibility { surface, visible })
                        .await?;
                }
                HarnessAction::SelectExecutionProfile { profile_id } => {
                    let command = AppCommand::SelectExecutionProfile { profile_id };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                }
                HarnessAction::SetCapability {
                    capability_id,
                    enabled,
                } => {
                    let command = AppCommand::SetHarnessCapabilityEnabled {
                        capability_id,
                        enabled,
                    };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                }
                HarnessAction::SetModuleSetting {
                    module_id,
                    key,
                    value,
                } => {
                    let command = AppCommand::SetModuleSetting {
                        module_id,
                        key,
                        value,
                    };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                }
                HarnessAction::Trajectory { session_id } => {
                    let client = host.client();
                    let mut events = client.subscribe();
                    client
                        .dispatch(AppCommand::LoadTrajectory { session_id })
                        .await?;
                    let mut trajectory = None;
                    while let Ok(event) = events.try_recv() {
                        if let argentum_domain::AppEvent::TrajectorySnapshotLoaded(snapshot) = event
                        {
                            trajectory = Some(snapshot);
                        }
                    }
                    let trajectory = trajectory
                        .ok_or("trajectory command completed without a trajectory snapshot")?;
                    print_trajectory(trajectory, json);
                    return Ok(());
                }
            }
            print_harness(host.harness_snapshot()?, json);
            Ok(())
        })
    })
    .await
}

/// Prints a web page as text. The page goes to the terminal and to no model.
async fn read_page(
    options: CommonOptions,
    address: String,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let mut events = client.subscribe();
            client
                .dispatch(AppCommand::BrowserNavigate { url: address })
                .await?;
            let mut page = None;
            while let Ok(event) = events.try_recv() {
                if let argentum_domain::AppEvent::BrowserPageLoaded(loaded) = event {
                    page = Some(loaded);
                }
            }
            let page = page.ok_or("the command ended without a page")?;
            if page.state != argentum_domain::BrowserPageState::Ready {
                return Err(page.message.into());
            }
            if json {
                println!("{}", serde_json::json!({ "page": page }));
            } else {
                print!("{}", for_terminal(&page_text(&page)));
            }
            Ok(())
        })
    })
    .await
}

#[derive(Debug, PartialEq, Eq)]
enum WidgetsAction {
    List,
    Show(String),
    Set(PathBuf),
    Move(String, argentum_domain::widgets::WidgetPlace),
    Remove(String),
    Allow(String),
}

fn widgets_action(words: &[&str]) -> Result<WidgetsAction, String> {
    use argentum_domain::widgets::WidgetPlace;
    Ok(match words {
        [] | ["list"] => WidgetsAction::List,
        ["show", id] => WidgetsAction::Show((*id).into()),
        ["set", file] => WidgetsAction::Set(file.into()),
        ["move", id, place] => {
            let places = WidgetPlace::ALL.map(WidgetPlace::id).join(", ");
            let place = WidgetPlace::from_id(place)
                .ok_or_else(|| format!("a widget stands in one of: {places}"))?;
            WidgetsAction::Move((*id).into(), place)
        }
        ["remove", id] => WidgetsAction::Remove((*id).into()),
        ["allow", id] => WidgetsAction::Allow((*id).into()),
        _ => return Err(
            "widgets requires 'list', 'show ID', 'set FILE', 'move ID PLACE', 'remove ID' or 'allow ID'"
                .into(),
        ),
    })
}

async fn run_widgets_command(
    options: CommonOptions,
    action: WidgetsAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_domain::widgets::{KeptWidget, Widget, WidgetState, WIDGETS_CAPABILITY};
    use argentum_domain::AppEvent;
    let at_terminal = direct_local_user_interaction(
        options.non_interactive,
        json,
        io::stdin().is_terminal(),
        io::stdout().is_terminal(),
    );
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let on = host.harness_snapshot()?.capabilities.into_iter();
            if !on
                .filter(|capability| capability.enabled)
                .any(|capability| capability.id == WIDGETS_CAPABILITY)
            {
                return Err(format!(
                    "widgets are off. 'argentum harness capability {WIDGETS_CAPABILITY} enable' turns them on"
                )
                .into());
            }
            let client = host.client();
            let mut events = client.subscribe();
            let mut heard = move || {
                let mut heard = (None, None);
                while let Ok(event) = events.try_recv() {
                    match event {
                        AppEvent::WidgetsLoaded { widgets, .. } => heard.0 = Some(widgets),
                        AppEvent::WidgetRead(reading) => heard.1 = Some(*reading),
                        _ => {}
                    }
                }
                heard
            };
            client.dispatch(AppCommand::ListWidgets).await?;
            let mut widgets: Vec<KeptWidget> = heard().0.unwrap_or_default();
            let find = |id: &str| {
                let found = widgets.iter().find(|kept| kept.widget.id == id).cloned();
                found.ok_or_else(|| format!("there is no widget named {id}"))
            };
            match action {
                WidgetsAction::List => {}
                WidgetsAction::Show(id) | WidgetsAction::Allow(id) if find(&id).is_err() => {
                    return Err(find(&id).unwrap_err().into());
                }
                WidgetsAction::Show(id) => {
                    let kept = find(&id)?;
                    client.dispatch(AppCommand::RefreshWidget { id }).await?;
                    let reading = heard().1.ok_or("the command ended without a result")?;
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({ "widget": kept, "reading": reading })
                        );
                    } else {
                        let text = argentum_cli::widgets::shown(&kept, &reading);
                        print!("{}", for_terminal(&text));
                        if reading.state == WidgetState::Asks {
                            println!("To allow it: argentum widgets allow {}", kept.widget.id);
                        }
                    }
                    return Ok(());
                }
                WidgetsAction::Allow(id) => {
                    let kept = find(&id)?;
                    let source = kept.widget.source.clone();
                    let source = source.ok_or("this widget reads nothing")?;
                    if !at_terminal {
                        return Err("allowing a widget needs a terminal".into());
                    }
                    println!("{}", for_terminal(&source.words()));
                    if let Some(covers) = argentum_cli::widgets::covers(&source) {
                        println!("{}", for_terminal(&covers));
                    }
                    print!("Always allow this in the project? [y/N]: ");
                    std::io::Write::flush(&mut io::stdout())?;
                    let mut answer = String::new();
                    io::stdin().read_line(&mut answer)?;
                    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                        println!("Nothing was allowed.");
                        return Ok(());
                    }
                    let allow = AppCommand::AllowWidget { id, source };
                    host.local_handle().dispatch(allow).await?;
                    let reading = heard().1.ok_or("the command ended without a result")?;
                    let text = argentum_cli::widgets::shown(&kept, &reading);
                    print!("{}", for_terminal(&text));
                    return Ok(());
                }
                WidgetsAction::Set(file) => {
                    let text = std::fs::read_to_string(&file)
                        .map_err(|error| format!("{}: {error}", file.display()))?;
                    let widget: Widget = serde_json::from_str(text.trim_start_matches('\u{feff}'))
                        .map_err(|error| format!("{}: {error}", file.display()))?;
                    let kept = match find(&widget.id) {
                        Ok(before) => KeptWidget { widget, ..before },
                        Err(_) => KeptWidget {
                            widget,
                            by: argentum_domain::widgets::WidgetAuthor::Owner,
                            chat: None,
                            project: Some(host.project_id()),
                            at: None,
                        },
                    };
                    let kept = Box::new(kept);
                    client.dispatch(AppCommand::SaveWidget { kept }).await?;
                }
                WidgetsAction::Move(id, place) => {
                    let command = AppCommand::MoveWidget {
                        id,
                        place,
                        before: None,
                        at: None,
                    };
                    client.dispatch(command).await?;
                }
                WidgetsAction::Remove(id) => {
                    client.dispatch(AppCommand::RemoveWidget { id }).await?;
                }
            }
            widgets = heard().0.unwrap_or(widgets);
            if json {
                println!("{}", serde_json::json!({ "widgets": widgets }));
            } else {
                print!("{}", for_terminal(&argentum_cli::widgets::list(&widgets)));
            }
            Ok(())
        })
    })
    .await
}

fn page_text(page: &argentum_domain::BrowserPage) -> String {
    use argentum_domain::BrowserBlockKind as Kind;
    let mut text = String::new();
    if !page.title.is_empty() {
        text = format!("{}\n", page.title);
    }
    text.push_str(&page.url);
    text.push('\n');
    let mut before = None;
    for block in &page.blocks {
        if (before, block.kind) != (Some(Kind::ListItem), Kind::ListItem) {
            text.push('\n');
        }
        match block.kind {
            Kind::Heading1 => text.push_str("# "),
            Kind::Heading2 => text.push_str("## "),
            Kind::Heading3 => text.push_str("### "),
            Kind::ListItem => text.push_str("- "),
            Kind::Quote => text.push_str("> "),
            Kind::Rule => text.push_str("---"),
            Kind::Paragraph | Kind::Code => {}
        }
        text.push_str(&block.text);
        text.push('\n');
        before = Some(block.kind);
    }
    if page.truncated {
        text.push_str("\nThe page goes on.\n");
    }
    text
}

async fn run_tool_list_command(
    options: CommonOptions,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let harness = host.harness_snapshot()?;
            let tools = host
                .tool_descriptors()
                .into_iter()
                .map(|descriptor| {
                    let capability = harness
                        .capabilities
                        .iter()
                        .find(|capability| capability.id == descriptor.capability_id);
                    serde_json::json!({
                        "id": descriptor.id,
                        "title": descriptor.title,
                        "summary": descriptor.summary,
                        "capability_id": descriptor.capability_id,
                        "capabilities": descriptor.capabilities,
                        "risk": descriptor.risk,
                        "requires_approval": descriptor.requires_approval,
                        "enabled": capability.is_some_and(|capability| capability.enabled),
                        "availability": capability.map(|capability| capability.availability),
                        "readiness": capability.map(|capability| capability.readiness),
                    })
                })
                .collect::<Vec<_>>();
            if json {
                println!("{}", serde_json::json!({ "tools": tools }));
            } else {
                println!("Developer tools: {}", tools.len());
                for tool in tools {
                    let state = if tool["enabled"] == true {
                        "enabled"
                    } else {
                        "disabled"
                    };
                    println!(
                        "  {} [{}]: {}",
                        tool["id"].as_str().unwrap_or("unknown"),
                        state,
                        tool["summary"].as_str().unwrap_or("")
                    );
                }
            }
            Ok(())
        })
    })
    .await
}

async fn run_desktop_command(
    options: CommonOptions,
    action: DesktopAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let name = action.name();
    let dry_run = action.dry_run();
    let result = match action {
        // Same answer as the other desktop commands and `commands --json`.
        DesktopAction::Status if !cfg!(all(windows, feature = "desktop-control")) => {
            Err("desktop control is unavailable: rebuild with --features desktop-control".into())
        }
        DesktopAction::Status => run_desktop_status_command(options, json).await,
        action => run_desktop_control_command(action, json).await,
    };
    if let Err(error) = result {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&desktop_failure(name, dry_run, &error.to_string()))?
            );
            return Err(json_contract::JsonEmitted.into());
        }
        return Err(error);
    }
    Ok(())
}

fn desktop_failure(action: &'static str, dry_run: bool, error: &str) -> serde_json::Value {
    let body = json_contract::JsonErrorBody::new(json_contract::classify_error(error), error);
    serde_json::json!({
        "schema_version": 1,
        "ok": false,
        "command": format!("desktop.{action}"),
        "action": action,
        "dry_run": dry_run,
        "applied": false,
        "built": cfg!(all(windows, feature = "desktop-control")),
        "error": body,
    })
}

fn desktop_success(
    action: &'static str,
    dry_run: bool,
    applied: bool,
    result: impl serde::Serialize,
) -> serde_json::Value {
    serde_json::json!({
        "schema_version": 1,
        "ok": true,
        "command": format!("desktop.{action}"),
        "action": action,
        "dry_run": dry_run,
        "applied": applied,
        "built": cfg!(all(windows, feature = "desktop-control")),
        "result": result,
    })
}

#[cfg(not(all(windows, feature = "desktop-control")))]
async fn run_desktop_control_command(
    action: DesktopAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let _ = (action, json);
    Err("desktop control is unavailable: rebuild with --features desktop-control".into())
}

#[cfg(all(windows, feature = "desktop-control"))]
async fn run_desktop_control_command(
    action: DesktopAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write;

    use argentum_extensions::desktop as desktop_api;
    use tokio_util::sync::CancellationToken;

    let cancel = CancellationToken::new();
    let signal = cancel.clone();
    let listener = tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            signal.cancel();
        }
    });
    let result: Result<(), Box<dyn std::error::Error>> = async {
        match action {
            DesktopAction::Status => Err("desktop status is handled by the host path".into()),
            DesktopAction::List => {
                let list = desktop_api::list_windows(
                    argentum_domain::desktop::MAX_DESKTOP_WINDOWS,
                    &cancel,
                )?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "list", false, false, &list
                        ))?
                    );
                } else {
                    println!(
                        "Windows: {}{}",
                        list.windows.len(),
                        if list.truncated { " (truncated)" } else { "" }
                    );
                    for window in &list.windows {
                        let bounds = window.identity.bounds;
                        println!(
                            "  {}  pid={}  {}x{}+{},{}  visible={} minimized={} cloaked={} responding={}  {}",
                            window.identity.hwnd,
                            window.identity.process_id,
                            bounds.width,
                            bounds.height,
                            bounds.left,
                            bounds.top,
                            window.visible,
                            window.minimized,
                            window.cloaked,
                            window.responding,
                            window.identity.title
                        );
                    }
                }
                Ok(())
            }
            DesktopAction::Inspect { hwnd, depth } => {
                let window = desktop_api::window_by_hwnd(&hwnd, &cancel)?;
                let inspection = desktop_api::inspect(
                    &window.identity,
                    depth,
                    argentum_domain::desktop::MAX_DESKTOP_ELEMENTS,
                    &cancel,
                )?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "inspect",
                            false,
                            false,
                            &inspection
                        ))?
                    );
                } else {
                    println!(
                        "Window: {}  pid={}  {}{}",
                        inspection.window.hwnd,
                        inspection.window.process_id,
                        inspection.window.title,
                        if inspection.truncated {
                            " (truncated)"
                        } else {
                            ""
                        }
                    );
                    println!(
                        "Generation: {}  elements: {}",
                        inspection.generation,
                        inspection.elements.len()
                    );
                    for element in &inspection.elements {
                        let path = element
                            .identity
                            .tree_path
                            .iter()
                            .map(u32::to_string)
                            .collect::<Vec<_>>()
                            .join("/");
                        let bounds = element.identity.bounds;
                        println!(
                            "  path={}  {}  {}x{}+{},{}  enabled={} focused={} offscreen={} password={}  {}",
                            if path.is_empty() { "root" } else { path.as_str() },
                            element.control_type_name,
                            bounds.width,
                            bounds.height,
                            bounds.left,
                            bounds.top,
                            element.enabled,
                            element.focused,
                            element.offscreen,
                            element.password,
                            element.identity.name
                        );
                    }
                }
                Ok(())
            }
            DesktopAction::Look { window } => {
                let text = match window {
                    None => argentum_extensions::desktop_run::windows(&cancel)?,
                    Some(window) => {
                        argentum_extensions::desktop_run::run("cli", &window, &[], &cancel)?.text
                    }
                };
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "look",
                            false,
                            false,
                            serde_json::json!({ "text": text })
                        ))?
                    );
                } else {
                    println!("{}", text.trim_end());
                }
                Ok(())
            }
            DesktopAction::Run {
                window,
                steps,
                dry_run,
            } => {
                let planned = steps
                    .iter()
                    .map(argentum_domain::desktop::DesktopStep::describe)
                    .collect::<Vec<_>>();
                if dry_run {
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&desktop_success(
                                "run",
                                true,
                                false,
                                serde_json::json!({ "window": window, "steps": planned })
                            ))?
                        );
                    } else {
                        println!("Dry run in {window}. Nothing was done.\n{}", planned.join("\n"));
                    }
                    return Ok(());
                }
                let report =
                    argentum_extensions::desktop_run::run("cli", &window, &steps, &cancel)?;
                if json {
                    let mut result = desktop_success(
                        "run",
                        false,
                        report.done > 0,
                        serde_json::json!({
                            "done": report.done,
                            "steps": report.steps,
                            "stopped": report.stopped,
                            "elapsed_ms": report.elapsed.as_millis() as u64,
                            "text": report.text,
                        }),
                    );
                    result["ok"] = report.stopped.is_none().into();
                    println!("{}", serde_json::to_string_pretty(&result)?);
                    if report.stopped.is_some() {
                        return Err(json_contract::JsonEmitted.into());
                    }
                } else {
                    println!("{}", report.text.trim_end());
                    if report.stopped.is_some() {
                        return Err("the run stopped before its last step".into());
                    }
                }
                Ok(())
            }
            DesktopAction::Screenshot { hwnd, output } => {
                let window = desktop_api::window_by_hwnd(&hwnd, &cancel)?;
                let (capture, png) = desktop_api::capture_png(&window.identity, &cancel)?;
                let mut file = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&output)?;
                file.write_all(&png)?;
                file.sync_all()?;
                if json {
                    let result = serde_json::json!({
                        "window": capture.window,
                        "output": output.display().to_string(),
                        "width": capture.width,
                        "height": capture.height,
                        "png_bytes": capture.png_bytes,
                        "png_sha256": capture.png_sha256,
                        "print_window_only": capture.print_window_only,
                        "at_unix_seconds": capture.at_unix_seconds,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "screenshot", false, true, result
                        ))?
                    );
                } else {
                    println!(
                        "Captured {} to {} ({}x{}, {} bytes, sha256 {})",
                        capture.window.hwnd,
                        output.display(),
                        capture.width,
                        capture.height,
                        capture.png_bytes,
                        capture.png_sha256
                    );
                }
                Ok(())
            }
            DesktopAction::Invoke {
                hwnd,
                element,
                confirm,
                depth,
                dry_run,
            } => {
                let window = desktop_api::window_by_hwnd(&hwnd, &cancel)?;
                if !confirm.eq_ignore_ascii_case(&hwnd) {
                    return Err("--confirm must exactly match --hwnd".into());
                }
                let element = resolve_desktop_element(&window.identity, &element, depth, &cancel)?;
                if dry_run {
                    let preview =
                        desktop_api::preview_invoke(&window.identity, &element, &cancel)?;
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&desktop_success(
                                "invoke", true, false, &preview
                            ))?
                        );
                    } else {
                        println!(
                            "Dry run: would invoke {} on {} with {} (no pattern called).",
                            preview.element.automation_id,
                            preview.window.hwnd,
                            preview.pattern
                        );
                    }
                    return Ok(());
                }
                let receipt = desktop_api::invoke(&window.identity, &element, &cancel)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "invoke", false, true, &receipt
                        ))?
                    );
                } else {
                    println!(
                        "Invoked {} on {} with {}; API return only, reobserve the application.",
                        receipt.element.automation_id,
                        receipt.window.hwnd,
                        receipt.pattern
                    );
                }
                Ok(())
            }
            DesktopAction::Type {
                hwnd,
                element,
                text,
                mode,
                confirm,
                depth,
                dry_run,
            } => {
                let window = desktop_api::window_by_hwnd(&hwnd, &cancel)?;
                if !confirm.eq_ignore_ascii_case(&hwnd) {
                    return Err("--confirm must exactly match --hwnd".into());
                }
                let element = resolve_desktop_element(&window.identity, &element, depth, &cancel)?;
                if dry_run {
                    let preview = desktop_api::preview_type_text(
                        &window.identity,
                        &element,
                        &text,
                        mode,
                        &cancel,
                    )?;
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&desktop_success(
                                "type", true, false, &preview
                            ))?
                        );
                    } else {
                        println!(
                            "Dry run: would type {} character(s) with mode {} on {} (no ValuePattern or SendInput).",
                            preview.characters, preview.mode, preview.window.hwnd
                        );
                    }
                    return Ok(());
                }
                let receipt =
                    desktop_api::type_text(&window.identity, &element, &text, mode, &cancel)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "type", false, true, &receipt
                        ))?
                    );
                } else {
                    println!(
                        "Typed {} character(s) with mode {} on {}; API return only, reobserve the application.",
                        receipt.characters, receipt.mode, receipt.window.hwnd
                    );
                }
                Ok(())
            }
            DesktopAction::Keys {
                hwnd,
                element,
                chords,
                confirm,
                depth,
                dry_run,
            } => {
                let window = desktop_api::window_by_hwnd(&hwnd, &cancel)?;
                if !confirm.eq_ignore_ascii_case(&hwnd) {
                    return Err("--confirm must exactly match --hwnd".into());
                }
                let element = resolve_desktop_element(&window.identity, &element, depth, &cancel)?;
                if dry_run {
                    let preview = desktop_api::preview_press_keys(
                        &window.identity,
                        &element,
                        &chords,
                        &cancel,
                    )?;
                    if json {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&desktop_success(
                                "keys", true, false, &preview
                            ))?
                        );
                    } else {
                        println!(
                            "Dry run: would send {} chord(s) on {} (no SendInput).",
                            preview.count, preview.window.hwnd
                        );
                    }
                    return Ok(());
                }
                let receipt = desktop_api::press_keys(&window.identity, &element, &chords, &cancel)?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&desktop_success(
                            "keys", false, true, &receipt
                        ))?
                    );
                } else {
                    println!(
                        "Sent {} chord(s) on {}; API return only, reobserve the application.",
                        receipt.chords, receipt.window.hwnd
                    );
                }
                Ok(())
            }
        }
    }
    .await;
    listener.abort();
    let _ = listener.await;
    result
}

#[cfg(all(windows, feature = "desktop-control"))]
#[derive(serde::Deserialize)]
struct DesktopElementJson {
    tree_path: Vec<u32>,
    automation_id: String,
    control_type: i32,
    class_name: String,
    name: String,
    bounds: argentum_domain::desktop::DesktopRect,
}

#[cfg(all(windows, feature = "desktop-control"))]
#[derive(Debug)]
struct DesktopElementSelector {
    tree_path: Vec<u32>,
    automation_id: Option<String>,
    control_type: Option<i32>,
    control_type_name: Option<String>,
    class_name: Option<String>,
    name: Option<String>,
    bounds: Option<argentum_domain::desktop::DesktopRect>,
}

#[cfg(all(windows, feature = "desktop-control"))]
fn resolve_desktop_element(
    window: &argentum_domain::desktop::DesktopWindowIdentity,
    value: &str,
    depth: u8,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<
    argentum_domain::desktop::DesktopElementIdentity,
    argentum_extensions::desktop::DesktopError,
> {
    use argentum_domain::desktop::DesktopElementIdentity;
    use argentum_extensions::desktop::{inspect, DesktopError};

    let value = value.trim();
    if value.starts_with('{') {
        let parsed: DesktopElementJson = serde_json::from_str(value)
            .map_err(|_| DesktopError::InvalidInput("element JSON is invalid"))?;
        let identity = DesktopElementIdentity {
            tree_path: parsed.tree_path,
            automation_id: parsed.automation_id,
            control_type: parsed.control_type,
            class_name: parsed.class_name,
            name: parsed.name,
            bounds: parsed.bounds,
        };
        if !identity.path_is_bounded() {
            return Err(DesktopError::InvalidInput("element path is not bounded"));
        }
        return Ok(identity);
    }

    let selector = parse_desktop_element_selector(value)?;
    if selector.tree_path.len() > usize::from(depth) {
        return Err(DesktopError::InvalidInput(
            "selector path is deeper than --depth",
        ));
    }
    let inspection = inspect(
        window,
        depth,
        argentum_domain::desktop::MAX_DESKTOP_ELEMENTS,
        cancel,
    )?;
    let found = inspection
        .elements
        .iter()
        .find(|element| selector.matches(&element.identity, element.control_type_name))
        .ok_or(DesktopError::ElementUnavailable)?;
    Ok(found.identity.clone())
}

#[cfg(all(windows, feature = "desktop-control"))]
fn parse_desktop_element_selector(
    value: &str,
) -> Result<DesktopElementSelector, argentum_extensions::desktop::DesktopError> {
    use argentum_domain::desktop::DesktopRect;
    use argentum_extensions::desktop::DesktopError;

    let mut selector = DesktopElementSelector {
        tree_path: Vec::new(),
        automation_id: None,
        control_type: None,
        control_type_name: None,
        class_name: None,
        name: None,
        bounds: None,
    };
    let mut has_path = false;
    for part in value.split(';').filter(|part| !part.trim().is_empty()) {
        let (key, raw) = part.split_once('=').ok_or(DesktopError::InvalidInput(
            "selector entries must use key=value",
        ))?;
        let key = key.trim();
        let raw = raw.trim();
        match key {
            "path" => {
                selector.tree_path = parse_desktop_path(raw)?;
                has_path = true;
            }
            "automation-id" => selector.automation_id = Some(raw.to_owned()),
            "control-type" => {
                if let Ok(numeric) = raw.parse::<i32>() {
                    selector.control_type = Some(numeric);
                } else {
                    selector.control_type_name = Some(
                        raw.strip_prefix("ControlType.")
                            .unwrap_or(raw)
                            .to_ascii_lowercase(),
                    );
                }
            }
            "class" => selector.class_name = Some(raw.to_owned()),
            "name" => selector.name = Some(raw.to_owned()),
            "bounds" => {
                let values = raw
                    .split(',')
                    .map(|value| value.trim().parse::<i32>())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| DesktopError::InvalidInput("bounds must be l,t,w,h"))?;
                if values.len() != 4 {
                    return Err(DesktopError::InvalidInput("bounds must be l,t,w,h"));
                }
                selector.bounds = Some(DesktopRect {
                    left: values[0],
                    top: values[1],
                    width: values[2],
                    height: values[3],
                });
            }
            _ => return Err(DesktopError::InvalidInput("unknown selector key")),
        }
    }
    if !has_path {
        return Err(DesktopError::InvalidInput(
            "selector requires path=0/1/2 or path=root",
        ));
    }
    Ok(selector)
}

#[cfg(all(windows, feature = "desktop-control"))]
fn parse_desktop_path(value: &str) -> Result<Vec<u32>, argentum_extensions::desktop::DesktopError> {
    use argentum_extensions::desktop::DesktopError;

    if value.is_empty() || value.eq_ignore_ascii_case("root") {
        return Ok(Vec::new());
    }
    let path = value
        .split('/')
        .map(|part| {
            part.parse::<u32>()
                .map_err(|_| DesktopError::InvalidInput("path segments must be integers"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if path.len() > usize::from(argentum_domain::desktop::MAX_DESKTOP_DEPTH)
        || path
            .iter()
            .any(|index| *index >= u32::from(argentum_domain::desktop::MAX_DESKTOP_ELEMENTS))
    {
        return Err(DesktopError::InvalidInput("path is not bounded"));
    }
    Ok(path)
}

#[cfg(all(windows, feature = "desktop-control"))]
impl DesktopElementSelector {
    fn matches(
        &self,
        identity: &argentum_domain::desktop::DesktopElementIdentity,
        control_type_name: &'static str,
    ) -> bool {
        identity.tree_path == self.tree_path
            && self
                .automation_id
                .as_ref()
                .is_none_or(|value| value == &identity.automation_id)
            && self
                .control_type
                .is_none_or(|value| value == identity.control_type)
            && self.control_type_name.as_ref().is_none_or(|value| {
                control_type_name
                    .strip_prefix("ControlType.")
                    .unwrap_or(control_type_name)
                    .eq_ignore_ascii_case(value)
            })
            && self
                .class_name
                .as_ref()
                .is_none_or(|value| value == &identity.class_name)
            && self
                .name
                .as_ref()
                .is_none_or(|value| value == &identity.name)
            && self.bounds.is_none_or(|value| value == identity.bounds)
    }
}

async fn run_desktop_status_command(
    options: CommonOptions,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let built = cfg!(all(windows, feature = "desktop-control"));
            let harness = host.harness_snapshot()?;
            let capability = harness
                .capabilities
                .iter()
                .find(|capability| capability.id == "desktop.control");
            let tools = host
                .tool_descriptors()
                .into_iter()
                .filter(|descriptor| descriptor.capability_id == "desktop.control")
                .map(|descriptor| {
                    serde_json::json!({
                        "id": descriptor.id,
                        "title": descriptor.title,
                        "summary": descriptor.summary,
                        "capabilities": descriptor.capabilities,
                        "risk": descriptor.risk,
                        "requires_approval": descriptor.requires_approval,
                    })
                })
                .collect::<Vec<_>>();
            let reason = if built {
                capability
                    .map(|capability| capability.unavailable_reason.clone())
                    .unwrap_or_else(|| "desktop.control is not registered in this harness".into())
            } else {
                "This binary was not built with --features desktop-control.".into()
            };
            let report = serde_json::json!({
                "feature": "desktop-control",
                "built": built,
                "available": built && !tools.is_empty(),
                "capability_id": "desktop.control",
                "capability_enabled": capability.is_some_and(|capability| capability.enabled),
                "capability_availability": capability.map(|capability| capability.availability),
                "reason": reason,
                "tools": tools,
                "note": "Status only. No window was enumerated and no desktop input was sent.",
            });
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&desktop_success(
                        "status", false, false, &report
                    ))?
                );
            } else if built {
                println!(
                    "Desktop control: built; capability {}; {} tool(s)",
                    if report["capability_enabled"] == true {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    report["tools"].as_array().map_or(0, Vec::len)
                );
                for tool in report["tools"].as_array().into_iter().flatten() {
                    println!(
                        "  {}: {}",
                        tool["id"].as_str().unwrap_or("unknown"),
                        tool["summary"].as_str().unwrap_or("")
                    );
                }
                println!("No desktop input was sent.");
            } else {
                println!("Desktop control: not built (--features desktop-control).");
            }
            Ok(())
        })
    })
    .await
}

async fn run_permissions_command(
    options: CommonOptions,
    action: PermissionAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let local_authority_observed = benchmark_stands_in_for_owner()
        || direct_local_user_interaction(
            options.non_interactive,
            json,
            io::stdin().is_terminal(),
            io::stdout().is_terminal(),
        );
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            match action {
                PermissionAction::List => print_permissions(host, json),
                PermissionAction::Select { profile_id } => {
                    let command = AppCommand::SelectExecutionProfile { profile_id };
                    if local_authority_observed {
                        host.local_handle().dispatch(command).await?;
                    } else {
                        host.client().dispatch(command).await?;
                    }
                    print_permissions(host, json)
                }
                PermissionAction::Grants => print_grants(host, None, json).await,
                PermissionAction::Allowed => print_allowed(host, json).await,
                PermissionAction::Revoke { grant_id } => {
                    // An entry of the allowed list is named by its approval, a grant by
                    // itself. Only one of the two can know the ID.
                    host.client()
                        .dispatch(AppCommand::RevokeStandingApproval { audit_id: grant_id })
                        .await?;
                    host.client()
                        .dispatch(AppCommand::RevokeApprovalGrant { grant_id })
                        .await?;
                    print_grants(host, Some(grant_id), json).await
                }
            }
        })
    })
    .await
}

fn print_permissions(host: &CommandHost, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let snapshot = host.harness_snapshot()?;
    let policy = host.execution_policy()?;
    let platform_authority = host.platform_authority_snapshot();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "selected": {
                    "profile_id": policy.profile_id,
                    "sandbox_scope": policy.sandbox_scope,
                    "approval_mode": policy.approval_mode,
                    "capability_enabled": policy.capability_enabled,
                },
                "profiles": snapshot.execution_profiles,
                "platform_authority": platform_authority,
            })
        );
    } else {
        println!("Permission profile: {}", policy.profile_id);
        println!("Sandbox scope: {:?}", policy.sandbox_scope);
        println!("Approval mode: {:?}", policy.approval_mode);
        if let Some(authority) = platform_authority {
            println!("Authority platform: {}", authority.platform());
            println!("Authority requested tier: {:?}", authority.requested_tier());
            println!(
                "Authority active tier: {}",
                authority
                    .active_tier()
                    .map(|tier| format!("{tier:?}"))
                    .unwrap_or_else(|| "none".into())
            );
            println!("Authority state: {:?}", authority.state());
            println!("Authority generation: {}", authority.generation());
            let observed_identity = authority
                .probe()
                .and_then(|probe| probe.observed_identity())
                .unwrap_or("not observed");
            println!("Authority observed identity: {observed_identity}");
            let capabilities = authority
                .probe()
                .map(|probe| probe.capabilities().join(", "))
                .filter(|capabilities| !capabilities.is_empty())
                .unwrap_or_else(|| "none".into());
            println!("Authority capabilities: {capabilities}");
        } else {
            println!("Authority platform: unavailable");
        }
        println!("Profiles:");
        for profile in snapshot.execution_profiles {
            let state = if profile.selected {
                "selected"
            } else if profile.selectable {
                "available"
            } else {
                "derived"
            };
            println!("  {} [{}]: {}", profile.id, state, profile.detail);
        }
    }
    Ok(())
}

async fn print_code_servers(
    host: &CommandHost,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let client = host.client();
    let mut events = client.subscribe();
    client.dispatch(AppCommand::ListCodeServers).await?;
    let servers = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            argentum_domain::AppEvent::CodeServersLoaded { servers } => Some(servers),
            _ => None,
        })
        .ok_or("the list of language servers did not arrive")?;
    if json {
        println!("{}", serde_json::json!({ "code_servers": servers }));
    } else {
        print!("{}", argentum_cli::code_servers::list(&servers));
    }
    Ok(())
}

async fn print_hooks(host: &CommandHost, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let client = host.client();
    let mut events = client.subscribe();
    client.dispatch(AppCommand::ListAgentHooks).await?;
    let hooks = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            argentum_domain::AppEvent::AgentHooksSnapshot { hooks } => Some(hooks),
            _ => None,
        })
        .ok_or("hook list completed without a snapshot")?;
    if json {
        println!("{}", serde_json::json!({ "hooks": hooks }));
    } else if hooks.is_empty() {
        println!("No owner hooks. Add one with argentum harness hook add.");
    } else {
        for hook in &hooks {
            println!(
                "{}  {}  tool={}  timeout={}ms  {}",
                hook.id,
                hook.point.as_str(),
                hook.tool.as_deref().unwrap_or("any"),
                hook.timeout_ms,
                hook.line()
            );
        }
    }
    Ok(())
}

async fn print_allowed(host: &CommandHost, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let client = host.client();
    let mut events = client.subscribe();
    client.dispatch(AppCommand::ListStandingApprovals).await?;
    let approvals = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            argentum_domain::AppEvent::StandingApprovalsLoaded { approvals } => Some(approvals),
            _ => None,
        })
        .ok_or("the list of approvals did not arrive")?;
    if json {
        println!("{}", serde_json::json!({ "allowed": approvals }));
        return Ok(());
    }
    if approvals.is_empty() {
        println!("Nothing is allowed for good. Everything asks as the mode says.");
    }
    for approval in &approvals {
        let place = match &approval.session_title {
            Some(title) => format!("in the chat \"{title}\""),
            None => "in this project".to_owned(),
        };
        let used = match approval.uses {
            0 => "not used yet".to_owned(),
            1 => "used once".to_owned(),
            many => format!("used {many} times"),
        };
        println!(
            "{}  {}  ({place}, {used})",
            approval.audit_id,
            approval.what()
        );
    }
    if !approvals.is_empty() {
        println!("Take one back with 'argentum permissions revoke ID'.");
    }
    Ok(())
}

async fn print_grants(
    host: &CommandHost,
    revoked: Option<argentum_domain::GrantId>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let client = host.client();
    let mut events = client.subscribe();
    client.dispatch(AppCommand::ListApprovalGrants).await?;
    let grants = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            argentum_domain::AppEvent::ApprovalGrantsSnapshot { grants, coverage } => {
                Some((grants, coverage))
            }
            _ => None,
        })
        .ok_or("grant command completed without a grant snapshot")?;
    let (grants, coverage) = grants;
    if json {
        println!(
            "{}",
            serde_json::json!({ "revoked_grant_id": revoked, "grants": grants, "coverage": coverage })
        );
    } else {
        if let Some(grant_id) = revoked {
            println!("Revoked grant: {grant_id}");
        }
        if let Some(coverage) = coverage {
            println!(
                "Grant history page: {} of {} records; complete={}",
                coverage.returned, coverage.total_count, coverage.complete
            );
        }
        println!("Approval grants: {}", grants.len());
        for grant in grants {
            let state = if grant.revoked_at.is_some() {
                "revoked"
            } else {
                "active"
            };
            println!(
                "  {} [{}]: {:?} {:?}",
                grant.id, state, grant.capability, grant.scope
            );
        }
    }
    Ok(())
}

async fn run_verification_command(
    options: CommonOptions,
    action: VerificationAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let mut events = client.subscribe();
            match action {
                VerificationAction::List => {
                    client.dispatch(AppCommand::ListVerificationRunners).await?;
                    let runners = std::iter::from_fn(|| events.try_recv().ok())
                        .find_map(|event| match event {
                            argentum_domain::AppEvent::VerificationRunnersSnapshot { runners } => {
                                Some(runners)
                            }
                            _ => None,
                        })
                        .ok_or("verification command completed without a runner snapshot")?;
                    if json {
                        println!("{}", serde_json::json!({ "runners": runners }));
                    } else {
                        println!("Verification runners: {}", runners.len());
                        for runner in runners {
                            println!("  {}", runner.id());
                        }
                    }
                }
                VerificationAction::Inspect => {
                    client
                        .dispatch(AppCommand::InspectVerificationRunners)
                        .await?;
                    let runners = std::iter::from_fn(|| events.try_recv().ok())
                        .find_map(|event| match event {
                            argentum_domain::AppEvent::VerificationRunnerInspectionSnapshot {
                                runners,
                            } => Some(runners),
                            _ => None,
                        })
                        .ok_or("verification command completed without an inspection snapshot")?;
                    if json {
                        println!("{}", serde_json::json!({ "runners": runners }));
                    } else {
                        println!("Verification runner inspection: {}", runners.len());
                        for runner in runners {
                            println!(
                                "  {} [{}; available={}; approval_required={}] {}",
                                runner.id,
                                runner.origin,
                                runner.available,
                                runner.approval_required,
                                runner.reason.unwrap_or_default()
                            );
                        }
                    }
                }
                VerificationAction::Approve { runner } => {
                    if runner.project_id().is_none() {
                        return Err(format!(
                            "verification approve only accepts project runners (project:ID); {} is a fixed runner and needs no approval",
                            runner.id()
                        )
                        .into());
                    }
                    let review = host.project_verification_review(&runner)?;
                    if review.input_scope.project_inputs.is_some() {
                        if json || !io::stdin().is_terminal() || !io::stdout().is_terminal() {
                            return Err("local authority is required for scoped project verification review".into());
                        }
                        println!("{}", serde_json::to_string_pretty(&review)?);
                        println!("Review actual source, installed dependencies, generated outputs and all resource bounds. The runner executes current-user code, not an OS filesystem/network sandbox. Identities are endpoint observations, not proof against transient changes.");
                        print!("Type APPROVE to authorize this exact reviewed project runner: ");
                        std::io::Write::flush(&mut io::stdout())?;
                        let mut answer = String::new();
                        io::stdin().read_line(&mut answer)?;
                        if answer.trim_end_matches(&['\r', '\n'][..]) != "APPROVE" {
                            return Err("Project verification approval declined; no grant recorded".into());
                        }
                    }
                    host.local_handle()
                        .dispatch(AppCommand::ApproveProjectVerification { runner, expected_binding: Some(review.binding) })
                        .await?;
                    if json {
                        println!("{}", serde_json::json!({ "approved": true }));
                    } else {
                        println!("Project verification approval recorded.");
                    }
                }
                VerificationAction::Status { run_id } => {
                    client
                        .dispatch(AppCommand::LoadVerificationEvidence { run_id })
                        .await?;
                    let evidence = std::iter::from_fn(|| events.try_recv().ok())
                        .find_map(|event| match event {
                            argentum_domain::AppEvent::VerificationEvidenceSnapshot {
                                evidence,
                                ..
                            } => Some(evidence),
                            _ => None,
                        })
                        .ok_or("verification command completed without an evidence snapshot")?;
                    let revision = host.current_verification_revision().ok();
                    let entries = evidence
                        .iter()
                        .map(|item| {
                            serde_json::json!({
                                "evidence": item,
                                "fresh": host.verification_evidence_is_current(item).unwrap_or(false),
                            })
                        })
                        .collect::<Vec<_>>();
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({ "current_revision": revision, "evidence": entries })
                        );
                    } else {
                        println!("Current verification revision: {}", revision.as_ref().map(|value| value.0.as_str()).unwrap_or("unavailable"));
                        println!("Verification evidence: {}", evidence.len());
                        for item in evidence {
                            let freshness = if host.verification_evidence_is_current(&item).unwrap_or(false) {
                                "fresh"
                            } else {
                                "stale"
                            };
                            println!("  {} [{:?}, {freshness}]", item.runner.id(), item.state);
                        }
                    }
                }
            }
            Ok(())
        })
    })
    .await
}

async fn run_changes_command(
    options: CommonOptions,
    action: ChangeAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if let ChangeAction::Page {
        run_id,
        limit,
        cursor,
    } = &action
    {
        let after = cursor.as_deref().map(serde_json::from_str).transpose()?;
        // Do not discover hosted credentials or runtime bundles for journal reads.
        let mut config = HostConfig::in_memory(options.workspace.clone());
        config.database = match &options.database {
            Some(database) => Some(database.clone()),
            None if options.isolated => None,
            None => Some(AppPaths::discover()?.database),
        };
        let page = CommandHost::inspect_existing_change_page(config, *run_id, *limit, after)
            .map_err(|error| missing_record("run", run_id, error))?;
        if json {
            let mut value = serde_json::to_value(&page)?;
            value["next_cursor"] = page
                .next_cursor
                .as_ref()
                .map(serde_json::to_string)
                .transpose()?
                .map(serde_json::Value::String)
                .unwrap_or(serde_json::Value::Null);
            println!("{}", serde_json::json!({"page": value}));
        } else {
            println!(
                "Historical changes for {} ({} items, complete: {}):",
                page.run_id,
                page.items.len(),
                page.complete
            );
            for item in &page.items {
                println!("{}  {}  {}  {}", item.id, item.kind, item.state, item.path);
            }
            if let Some(cursor) = &page.next_cursor {
                println!("Next cursor: {}", serde_json::to_string(cursor)?);
            }
        }

        return Ok(());
    }
    let config = options.host_config()?;
    let listed_run = match &action {
        ChangeAction::List { run_id } => Some(*run_id),
        _ => None,
    };
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let command = match action {
                ChangeAction::Page { .. } => {
                    return Err("page command must use read-only inspection".into());
                }
                ChangeAction::List { run_id } => AppCommand::LoadChangeSet { run_id },
                ChangeAction::Diff { file_change_id } => {
                    AppCommand::LoadUnifiedDiff { file_change_id }
                }
                ChangeAction::Restore { file_change_id } => {
                    AppCommand::RequestRestore { file_change_id }
                }
                ChangeAction::Recovery => AppCommand::LoadChangeRecovery,
                ChangeAction::RetryRecovery { operation_id } => {
                    AppCommand::RetryChangeRecovery { operation_id }
                }
                ChangeAction::RestoreRecovery { operation_id } => {
                    AppCommand::RequestRecoveryRestore { operation_id }
                }
            };
            let client = host.client();
            let mut events = client.subscribe();
            if let Err(error) = client.dispatch(command).await {
                // A change-set lookup misses when the run does not exist, not a file change.
                let missing_run = listed_run.filter(|_| {
                    matches!(
                        error,
                        argentum_cli::HostError::Runtime(
                            argentum_runtime::RuntimeError::ChangeNotFound
                        )
                    )
                });
                if json {
                    let payload = match missing_run {
                        Some(run_id) => ServerPayload::command_failed(
                            "not_found",
                            format!("run not found: {run_id}"),
                            true,
                        ),
                        None => ServerPayload::host_command_failed(&error),
                    };
                    write_machine_response(
                        &mut tokio::io::stdout(),
                        &AtomicU64::new(0),
                        Some("changes-1".into()),
                        payload,
                    )
                    .await?;
                    return Err(json_contract::JsonEmitted.into());
                }
                if let Some(run_id) = missing_run {
                    return Err(format!("run not found: {run_id}").into());
                }
                return Err(error.into());
            }
            let emitted = std::iter::from_fn(|| events.try_recv().ok()).collect::<Vec<_>>();
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&serde_json::json!({ "events": emitted }))?
                );
            } else if emitted.is_empty() {
                println!("No change records were returned.");
            } else {
                for event in emitted {
                    print_human_event(event);
                }
            }
            Ok(())
        })
    })
    .await
}

fn print_trajectory(snapshot: argentum_domain::TrajectorySnapshot, json: bool) {
    if json {
        println!("{}", serde_json::json!({ "trajectory": snapshot }));
        return;
    }

    println!("Session trajectory: {}", snapshot.session_id);
    println!("Durable records: {}", snapshot.entries.len());
    if snapshot.truncated {
        println!("Earlier records are not included in this bounded view.");
    }
    for entry in snapshot.entries {
        println!(
            "  {} [{}/{}] {}",
            entry.occurred_at,
            trajectory_kind_label(entry.kind),
            trajectory_state_label(entry.state),
            entry.title
        );
        if !entry.detail.is_empty() {
            println!("    {}", entry.detail);
        }
    }
}

const fn trajectory_kind_label(kind: argentum_domain::TrajectoryKind) -> &'static str {
    match kind {
        argentum_domain::TrajectoryKind::Task => "task",
        argentum_domain::TrajectoryKind::Plan => "plan",
        argentum_domain::TrajectoryKind::Lifecycle => "lifecycle",
        argentum_domain::TrajectoryKind::Tool => "tool",
        argentum_domain::TrajectoryKind::Approval => "approval",
        argentum_domain::TrajectoryKind::Usage => "usage",
        argentum_domain::TrajectoryKind::Change => "change",
        argentum_domain::TrajectoryKind::Verification => "verification",
        argentum_domain::TrajectoryKind::Error => "error",
    }
}

const fn trajectory_state_label(state: argentum_domain::TrajectoryState) -> &'static str {
    match state {
        argentum_domain::TrajectoryState::Neutral => "neutral",
        argentum_domain::TrajectoryState::Active => "active",
        argentum_domain::TrajectoryState::Attention => "attention",
        argentum_domain::TrajectoryState::Success => "success",
        argentum_domain::TrajectoryState::Error => "error",
        argentum_domain::TrajectoryState::Cancelled => "cancelled",
    }
}

fn print_harness(snapshot: argentum_domain::HarnessSnapshot, json: bool) {
    if json {
        println!("{}", serde_json::json!({ "harness": snapshot }));
        return;
    }

    println!("Harness profile: {}", snapshot.selected_profile_id);
    if let Some(backend) = snapshot.local_backend {
        let state = if backend.changing {
            "changing"
        } else if backend.recovery_pending {
            "cleanup needed"
        } else if backend.enabled {
            "enabled"
        } else {
            "disabled"
        };
        println!(
            "Local backend: {} [{}]: {}",
            backend.id, state, backend.detail
        );
    }
    println!("Modules:");
    for module in snapshot.modules {
        let state = if module.recovery_pending {
            "cleanup needed"
        } else if module.enabled {
            "enabled"
        } else if module.installed {
            "disabled"
        } else {
            "not installed"
        };
        println!("  {} [{}]: {}", module.id, state, module.detail);
    }
    println!("Profiles:");
    for profile in snapshot.profiles {
        let state = if profile.selected {
            "selected"
        } else if profile.selectable {
            "available"
        } else {
            "derived"
        };
        println!("  {} [{}]: {}", profile.label, state, profile.detail);
    }
    println!(
        "Execution profile: {}",
        snapshot.selected_execution_profile_id
    );
    println!("Execution profiles:");
    for profile in snapshot.execution_profiles {
        let state = if profile.selected {
            "selected"
        } else if profile.selectable {
            "available"
        } else {
            "derived"
        };
        println!("  {} [{}]: {}", profile.label, state, profile.detail);
    }
    println!("Surfaces:");
    for surface in snapshot.surfaces {
        let state = match surface.availability {
            argentum_domain::HarnessAvailability::Unavailable => "unavailable",
            argentum_domain::HarnessAvailability::Available if surface.visible => "visible",
            argentum_domain::HarnessAvailability::Available => "hidden",
        };
        let detail = if surface.unavailable_reason.is_empty() {
            surface.detail
        } else {
            surface.unavailable_reason
        };
        println!("  {} [{}]: {}", surface.label, state, detail);
    }
    println!("Capabilities:");
    for capability in snapshot.capabilities {
        // `argentum harness modules` lists the modules that are off.
        if !capability.enabled && argentum_domain::modules::is_module_capability(&capability.id) {
            continue;
        }
        let state = match capability.availability {
            argentum_domain::HarnessAvailability::Unavailable => "unavailable",
            argentum_domain::HarnessAvailability::Available if !capability.enabled => "disabled",
            argentum_domain::HarnessAvailability::Available => match capability.readiness {
                argentum_domain::HarnessReadiness::Ready => "ready",
                argentum_domain::HarnessReadiness::NeedsConfiguration => "needs configuration",
                argentum_domain::HarnessReadiness::NotVerified => "not verified",
                argentum_domain::HarnessReadiness::Blocked => "blocked",
                argentum_domain::HarnessReadiness::Unavailable => "unavailable",
            },
        };
        let detail = if capability.unavailable_reason.is_empty() {
            capability.detail
        } else {
            capability.unavailable_reason
        };
        println!("  {} [{}]: {}", capability.label, state, detail);
    }
}

async fn run_goal_command(
    options: CommonOptions,
    action: GoalAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let native_delivery = matches!(action, GoalAction::Deliver { .. });
            match action {
                GoalAction::Status => {
                    let goal = host.goal()?;
                    let supervision = goal
                        .as_ref()
                        .map(|goal| host.local_handle().inspect_goal_supervision(goal.id))
                        .transpose()?;
                    if json {
                        println!("{}", rfc3339_timestamps(serde_json::json!({"goal":goal,"allowance":goal.as_ref().and_then(|goal| goal.accounting.as_ref().map(|account| account.remaining(goal.token_budget))),"execution":host.inspect_goal_accounting()?,"supervision":supervision})));
                    } else {
                        print_goal(goal, false).await?;
                        if let Some(inspection) = supervision {
                            print_goal_supervision(&inspection);
                        }
                    }
                }
                GoalAction::Limits { goal_id, limits } => { print_goal(Some(match limits { Some(limits) => host.local_handle().configure_goal_limits(goal_id, limits)?, None => host.local_handle().remove_goal_aggregate_limits(goal_id)? }), json).await?; }
                GoalAction::Criteria {
                    goal_id,
                    runners,
                    owner_attestation_required,
                } => {
                    let goal = host.local_handle().configure_goal_acceptance(
                        goal_id,
                        &runners,
                        owner_attestation_required,
                    )?;
                    let supervision = host.local_handle().inspect_goal_supervision(goal_id)?;
                    if json {
                        println!("{}", rfc3339_timestamps(serde_json::json!({"command_status":"accepted","goal":goal,"supervision":supervision})));
                    } else {
                        print_goal(Some(goal), false).await?;
                        print_goal_supervision(&supervision);
                    }
                }
                GoalAction::Attest { goal_id, summary } => {
                    if let Some(current) = host.goal()?.filter(|current| current.id == goal_id) {
                        match current.acceptance.as_ref() {
                            Some(acceptance) if acceptance.owner_attestation_required => {}
                            Some(_) => {
                                return Err("invalid request: this goal does not require owner attestation; run 'goal criteria --owner-attestation-required' to require it".into());
                            }
                            None => {
                                return Err("invalid request: this goal has no acceptance criteria; run 'goal criteria --runners RUNNER --owner-attestation-required' first".into());
                            }
                        }
                    }
                    let goal = host
                        .local_handle()
                        .attest_goal_acceptance(goal_id, &summary)?;
                    let supervision = host.local_handle().inspect_goal_supervision(goal_id)?;
                    if json {
                        println!("{}", rfc3339_timestamps(serde_json::json!({"command_status":"accepted","goal":goal,"supervision":supervision})));
                    } else {
                        print_goal(Some(goal), false).await?;
                        print_goal_supervision(&supervision);
                    }
                }
                GoalAction::Supervise {
                    goal_id,
                    iteration_limit,
                    elapsed_seconds,
                } | GoalAction::Deliver {
                    goal_id,
                    iteration_limit,
                    elapsed_seconds,
                } => {
                    let request = argentum_domain::goal_supervision::SupervisionRequest {
                            goal_id,
                            iteration_limit,
                            elapsed_seconds,
                            pause_on_session_switch: true,
                        };
                    let invocation = if native_delivery {
                        host.local_handle().deliver_goal(request).await?
                    } else {
                        host.local_handle().supervise_goal(request).await?
                    };
                    let goal = host.goal()?;
                    let supervision = host.local_handle().inspect_goal_supervision(goal_id)?;
                    let task_success = invocation.state
                        == argentum_domain::goal_supervision::GoalInvocationState::Verified;
                    if json {
                        println!("{}", rfc3339_timestamps(serde_json::json!({"command_status":"accepted_and_settled","task_success":task_success,"invocation":invocation,"goal":goal,"supervision":supervision})));
                    } else {
                        println!("Invocation: {}", invocation.id);
                        println!("Invocation state: {:?}", invocation.state);
                        println!(
                            "Stop reason: {}",
                            invocation.stop_reason.as_deref().unwrap_or("none")
                        );
                        println!("Attempts: {}", invocation.attempts.len());
                        println!("Task success: {}", task_success);
                        print_goal_supervision(&supervision);
                    }
                }
                action => {
                    let command = match action {
                        GoalAction::Set {
                            objective,
                            token_budget,
                            tool_budget,
                            time_budget_seconds,
                        } => AppCommand::SetGoal {
                            objective,
                            token_budget,
                            tool_budget,
                            time_budget_seconds,
                        },
                        GoalAction::Pause => AppCommand::PauseGoal,
                        GoalAction::Resume => AppCommand::ResumeGoal,
                        GoalAction::Clear => AppCommand::ClearGoal,
                        GoalAction::Status
                        | GoalAction::Limits { .. }
                        | GoalAction::Criteria { .. }
                        | GoalAction::Attest { .. }
                        | GoalAction::Supervise { .. }
                        | GoalAction::Deliver { .. } => unreachable!("handled above"),
                    };
                    client.dispatch(command).await?;
                    print_goal(host.goal()?, json).await?;
                }
            }
            Ok(())
        })
    })
    .await
}

fn print_goal_supervision(
    inspection: &argentum_domain::goal_supervision::GoalSupervisionInspection,
) {
    println!("Completion evidence: {}", inspection.completion_status);
    println!("Completion current: {}", inspection.completion_current);
    println!(
        "Interrupted claim blocks reentry: {}",
        inspection.interrupted_claim_blocks_reentry
    );
    for criterion in &inspection.current_criteria {
        println!(
            "Criterion {} [{}]: {:?}; {}",
            criterion.criterion_id,
            criterion.runner.id(),
            criterion.state,
            criterion.detail
        );
    }
    if let Some(invocation) = &inspection.invocation {
        println!(
            "Latest invocation: {} {:?}; attempts {}; stop {}",
            invocation.id,
            invocation.state,
            invocation.attempts.len(),
            invocation.stop_reason.as_deref().unwrap_or("none")
        );
    }
}

/// The stored format writes a timestamp as the array
/// `[year, ordinal, hour, minute, second, nanosecond, offset_h, offset_m, offset_s]`.
/// CLI JSON output shows the same instant as an RFC 3339 string. Only arrays that
/// have exactly that shape and valid ranges are converted. Stored data is unchanged.
fn rfc3339_timestamps(mut value: serde_json::Value) -> serde_json::Value {
    fn convert(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Array(items) => {
                if let Some(text) = timestamp_array_to_rfc3339(items) {
                    *value = serde_json::Value::String(text);
                } else {
                    items.iter_mut().for_each(convert);
                }
            }
            serde_json::Value::Object(map) => map.values_mut().for_each(convert),
            _ => {}
        }
    }
    convert(&mut value);
    value
}

fn timestamp_array_to_rfc3339(items: &[serde_json::Value]) -> Option<String> {
    if items.len() != 9 {
        return None;
    }
    let numbers = items
        .iter()
        .map(serde_json::Value::as_i64)
        .collect::<Option<Vec<_>>>()?;
    let [year, ordinal, hour, minute, second, nanosecond, offset_h, offset_m, offset_s] =
        numbers[..]
    else {
        return None;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_year = if leap { 366 } else { 365 };
    let offset_signs_agree = (offset_h >= 0 && offset_m >= 0 && offset_s >= 0)
        || (offset_h <= 0 && offset_m <= 0 && offset_s <= 0);
    if !(1..=9999).contains(&year)
        || !(1..=days_in_year).contains(&ordinal)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..60).contains(&second)
        || !(0..1_000_000_000).contains(&nanosecond)
        || !(-25..=25).contains(&offset_h)
        || !(-59..=59).contains(&offset_m)
        || !(-59..=59).contains(&offset_s)
        || !offset_signs_agree
    {
        return None;
    }
    let lengths = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut day = ordinal;
    let mut month = 1;
    for length in lengths {
        if day <= length {
            break;
        }
        day -= length;
        month += 1;
    }
    let mut text = format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}");
    if nanosecond != 0 {
        let fraction = format!("{nanosecond:09}");
        text.push('.');
        text.push_str(fraction.trim_end_matches('0'));
    }
    if offset_h == 0 && offset_m == 0 && offset_s == 0 {
        text.push('Z');
    } else {
        let sign = if offset_h < 0 || offset_m < 0 || offset_s < 0 {
            '-'
        } else {
            '+'
        };
        text.push_str(&format!(
            "{sign}{:02}:{:02}",
            offset_h.abs(),
            offset_m.abs()
        ));
    }
    Some(text)
}

async fn print_goal(
    goal: Option<argentum_domain::Goal>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        println!(
            "{}",
            serde_json::to_string(&rfc3339_timestamps(
                serde_json::json!({ "allowance": goal.as_ref().and_then(|goal| goal.accounting.as_ref().map(|account| account.remaining(goal.token_budget))), "goal": goal }),
            ))?
        );
    } else if let Some(goal) = goal {
        println!("Goal identity: {}", goal.id);
        println!("Goal: {}", goal.objective);
        println!("State: {}", goal.lifecycle.label());
        println!("Iteration: {}", goal.iteration);
        println!("Next action: {}", goal.next_action);
        if let Some(budget) = goal.token_budget {
            println!("Tokens: {} / {}", goal.tokens_used, budget);
        }
        if let Some(budget) = goal.tool_budget {
            println!("Tools: {} / {}", goal.tools_used, budget);
        }
        if let Some(budget) = goal.time_budget_seconds {
            println!("Time budget: {} seconds", budget);
        }
        println!("Verification records: {}", goal.verification_history.len());
        if let Some(accounting) = &goal.accounting {
            println!(
                "Accounting: version {}; started {}; incomplete history: {}",
                accounting.version, accounting.started_at, accounting.incomplete_history
            );
            println!(
                "Observed tokens: {}; outstanding: {}; unresolved: {}; overrun: {}",
                accounting.counters.observed_tokens,
                accounting.counters.outstanding_tokens,
                accounting.counters.unresolved_tokens,
                accounting.counters.overrun_tokens
            );
            println!(
                "Request attempts: {}; tool admissions: {}; admitted runtime: {} ms",
                accounting.counters.request_attempts,
                accounting.counters.tool_admissions,
                accounting.counters.elapsed_milliseconds
            );
            let allowance = accounting.remaining(goal.token_budget);
            println!("Effective client charge: {}; nonrefundable owner-accepted units: {}; provider usage coverage complete: {}",
                allowance.effective_client_charge_tokens,allowance.owner_accepted_nonrefundable_tokens,allowance.provider_usage_coverage_complete);
            println!(
                "Estimated remaining tokens: {:?}; {}",
                allowance.estimated_tokens, allowance.reason
            );
            println!(
                "Stop reason: {}",
                accounting.stop_reason.as_deref().unwrap_or("none")
            );
        } else {
            println!("Accounting unavailable: legacy usage history is incomplete");
        }
        if let Some(acceptance) = &goal.acceptance {
            println!(
                "Acceptance criteria: version {}; {} declared; owner attestation required: {}",
                acceptance.version,
                acceptance.criteria.len(),
                acceptance.owner_attestation_required
            );
        } else {
            println!("Acceptance criteria: not configured");
        }
        println!("Continuation requires an explicit, finite foreground supervisor invocation. Completion applies only to current declared criteria.");
    } else {
        println!("Goal: none");
    }
    Ok(())
}

async fn run_provider_credential_command(
    options: CommonOptions,
    provider_id: String,
    action: ProviderCredentialAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.clone().host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            match action {
                ProviderCredentialAction::Set => {
                    let secret = if !options.non_interactive
                        && io::stdin().is_terminal()
                        && io::stdout().is_terminal()
                    {
                        prompt_provider_secret(&provider_id)?
                    } else {
                        read_secret_from_stdin().await?
                    };
                    host.set_provider_credential(&provider_id, secret)?;
                    print_credential_status(&provider_id, true, json);
                }
                ProviderCredentialAction::Clear { yes } => {
                    if !yes {
                        let interactive = !options.non_interactive
                            && !json
                            && io::stdin().is_terminal()
                            && io::stdout().is_terminal();
                        if !interactive {
                            return Err(format!(
                                "invalid request: provider credential clear needs confirmation; pass --yes to remove the credential for {provider_id} without a prompt"
                            )
                            .into());
                        }
                        print!(
                            "Remove the stored credential for {provider_id}? Type the profile id or y to confirm: "
                        );
                        std::io::Write::flush(&mut io::stdout())?;
                        let mut answer = String::new();
                        io::stdin().read_line(&mut answer)?;
                        let answer = answer.trim();
                        if !(answer.eq_ignore_ascii_case("y") || answer == provider_id) {
                            println!("Not removed. The stored credential for {provider_id} was left as it is.");
                            return Ok(());
                        }
                    }
                    let removed = host.remove_provider_credential(&provider_id)?;
                    print_credential_cleared(&provider_id, removed, json);
                }
            }
            Ok(())
        })
    })
    .await
}

async fn read_secret_from_stdin() -> Result<SecretValue, Box<dyn std::error::Error>> {
    if io::stdin().is_terminal() {
        return Err("Refusing visible terminal key input. Use interactive 'provider credential set' or a redirected input stream.".into());
    }
    const MAX_CREDENTIAL_BYTES: usize = 16 * 1024;
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    tokio::io::stdin()
        .take((MAX_CREDENTIAL_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    if bytes.len() > MAX_CREDENTIAL_BYTES {
        return Err("credential input exceeds the supported limit".into());
    }
    let value = std::str::from_utf8(&bytes)?.trim();
    if value.is_empty() || value.chars().any(char::is_control) {
        return Err("credential input must be a non-empty single line".into());
    }
    Ok(SecretValue::new(value))
}

fn print_credential_status(provider_id: &str, configured: bool, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::json!({
                "provider_id": provider_id,
                "configured": configured,
            })
        );
    } else if configured {
        println!("Credential stored securely for {provider_id}.");
    } else {
        println!("Credential removed for {provider_id}.");
    }
}

fn print_credential_cleared(provider_id: &str, removed: bool, json: bool) {
    if json {
        println!(
            "{}",
            serde_json::json!({
                "provider_id": provider_id,
                "configured": false,
                "removed": removed,
            })
        );
    } else if removed {
        println!("Credential removed for {provider_id}.");
    } else {
        println!("No stored credential existed for {provider_id}. Nothing was removed.");
    }
}

async fn run_workspace_command(
    action: WorkspaceAction,
    database: Option<&Path>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let paths = setup_paths(database)?;
    match action {
        WorkspaceAction::Status => {
            let workspace = paths.load_workspace()?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "configured": workspace.is_some(),
                        "workspace": workspace.as_ref().map(|path| display_workspace(path)),
                    })
                );
            } else if let Some(workspace) = workspace {
                println!("Workspace: {}", display_workspace(&workspace));
            } else {
                println!("Workspace: not configured");
            }
        }
        WorkspaceAction::List => {
            let store = argentum_store::Store::open(
                database.map_or(paths.database.as_path(), |path| path),
            )?;
            // Nothing is open here, so no project is the current one.
            let projects = store.projects_overview(argentum_domain::ProjectId::nil())?;
            if json {
                println!("{}", serde_json::json!({ "projects": projects }));
            } else if projects.is_empty() {
                println!("No projects yet.");
            } else {
                for project in &projects {
                    println!(
                        "{}  {}  ({} chats, {} tokens)",
                        project.name,
                        project.workspace_root,
                        project.sessions,
                        project.input_tokens.saturating_add(project.output_tokens)
                    );
                }
            }
        }
        WorkspaceAction::Listed { path, listed } => {
            let store = argentum_store::Store::open(
                database.map_or(paths.database.as_path(), |path| path),
            )?;
            // A folder that is gone can still be on the list, under the name it had.
            let given = path.display().to_string();
            let known = std::fs::canonicalize(&path)
                .map(|path| path.display().to_string())
                .unwrap_or_else(|_| given.clone());
            let now = argentum_domain::now();
            let found = store.set_project_listed(&known, listed, now)?
                || store.set_project_listed(&given, listed, now)?;
            if !found {
                return Err(format!("there is no project in {given}").into());
            }
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "project": given, "listed": listed })
                );
            } else if listed {
                println!("On the list again: {given}");
            } else {
                println!(
                    "Off the list: {given}. Its chats stay, and opening the folder brings it back."
                );
            }
        }
        WorkspaceAction::Set { path } => {
            let workspace = paths.save_workspace(path)?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "configured": true,
                        "workspace": display_workspace(&workspace),
                    })
                );
            } else {
                println!("Workspace saved: {}", display_workspace(&workspace));
            }
        }
    }
    Ok(())
}

async fn run_provider_models_command(
    options: CommonOptions,
    provider_id: String,
    json: bool,
    allow_local_runtime: bool,
    free_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    let _ = with_host_or_read_only(config, move |host, access| {
        Box::pin(async move {
            if access.is_read_only() {
                // Another host owns the database: ask the provider and show the
                // list, but save nothing.
                let (selected_model, models) =
                    host.list_provider_models_read_only(&provider_id).await?;
                print_provider_model_catalog(
                    &provider_id,
                    &selected_model,
                    ProviderCatalogSource::Live,
                    &models,
                    json,
                    true,
                    free_only,
                )
                .await?;
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            if allow_local_runtime {
                let mut reader = BufReader::new(tokio::io::stdin());
                let mut writer = tokio::io::stdout();
                maybe_activate_local_runtime(
                    host,
                    Some(&provider_id),
                    &mut reader,
                    &mut writer,
                    true,
                )
                .await?;
            }
            let client = host.client();
            let mut events = client.subscribe();
            client
                .dispatch(AppCommand::ListProviderModels { provider_id })
                .await?;
            let mut catalog = None;
            while let Ok(event) = events.try_recv() {
                if let argentum_domain::AppEvent::ProviderModelsSnapshot {
                    provider_id,
                    models,
                    selected_model,
                    source,
                } = event
                {
                    catalog = Some((provider_id, models, selected_model, source));
                }
            }
            let (provider_id, models, selected_model, source) =
                catalog.ok_or("provider command completed without a model catalog")?;
            print_provider_model_catalog(
                &provider_id,
                &selected_model,
                source,
                &models,
                json,
                false,
                free_only,
            )
            .await?;
            Ok(())
        })
    })
    .await?;
    Ok(())
}

/// Prints one usage report as indented lines: each window, then the balance.
fn print_usage_report(report: &argentum_domain::UsageReport, now: u64) {
    for window in &report.windows {
        println!("  {}", window.summary(now));
    }
    if let Some(balance) = &report.balance {
        println!("  Balance: {}", balance.remaining);
        for line in &balance.lines {
            println!("    {line}");
        }
        if !balance.detail.is_empty() {
            println!("    {}", balance.detail);
        }
    }
}

/// `argentum provider usage [PROFILE_ID]`: what a provider reports about usage
/// (allowance windows, an account balance, or both) and what each custom usage
/// source reports, read now from their own addresses with their saved keys.
/// Nothing is saved, so it also works while another host owns the database.
async fn run_provider_usage_command(
    options: CommonOptions,
    provider_id: Option<String>,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    let _ = with_host_or_read_only(config, move |host, _access| {
        Box::pin(async move {
            let report = match &provider_id {
                Some(provider_id) => host.usage(provider_id).await?,
                None => None,
            };
            let readings = host.read_usage_sources().await?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            if json {
                let value = serde_json::json!({
                    "provider_id": provider_id,
                    "available": report.is_some(),
                    "windows": report.as_ref().map_or(&[][..], |report| &report.windows[..]),
                    "balance": report.as_ref().and_then(|report| report.balance.as_ref()),
                    "sources": readings.iter().map(|reading| serde_json::json!({
                        "id": reading.id,
                        "label": reading.label,
                        "windows": reading.report.as_ref().map_or(&[][..], |report| &report.windows[..]),
                        "balance": reading.report.as_ref().and_then(|report| report.balance.as_ref()),
                        "error": (!reading.error.is_empty()).then_some(&reading.error),
                    })).collect::<Vec<_>>(),
                });
                let mut stdout = tokio::io::stdout();
                stdout.write_all(&serde_json::to_vec(&value)?).await?;
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
            match (&provider_id, &report) {
                (Some(provider_id), Some(report)) => {
                    println!("Usage for {provider_id}");
                    print_usage_report(report, now);
                }
                (Some(provider_id), None) => println!(
                    "No limits or balance to show for {provider_id}: this provider reports none, or its key has none."
                ),
                (None, _) => {}
            }
            for reading in &readings {
                println!("{} ({})", reading.label, reading.id);
                match &reading.report {
                    Some(report) => print_usage_report(report, now),
                    None => println!("  Could not be read: {}", reading.error),
                }
            }
            if provider_id.is_none() && readings.is_empty() {
                println!("No usage sources. Add one with 'argentum usage source add LABEL URL'.");
            }
            Ok(())
        })
    })
    .await?;
    Ok(())
}

/// `argentum usage source list|add|remove`: the owner's custom usage sources.
/// Adding one is the owner's own act and counts as approved network use for
/// that one address. The key, when there is one, is read from standard input
/// and saved in the secure store, never in the settings.
async fn run_usage_source_command(
    options: CommonOptions,
    action: UsageSourceAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.clone().host_config()?;
    // The key is read before the host starts, so a refused read changes nothing.
    let key = if matches!(
        action,
        UsageSourceAction::Add {
            key_from_stdin: true,
            ..
        }
    ) {
        Some(read_secret_from_stdin().await?)
    } else {
        None
    };
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            match action {
                UsageSourceAction::List => {
                    let sources = host.usage_sources()?;
                    if json {
                        let value = serde_json::json!({
                            "sources": sources.iter().map(|source| serde_json::json!({
                                "id": source.id,
                                "label": source.label,
                                "url": source.url,
                                "key_saved": host.provider_credential_configured(&source.id),
                            })).collect::<Vec<_>>(),
                        });
                        println!("{value}");
                    } else if sources.is_empty() {
                        println!(
                            "No usage sources. Add one with 'argentum usage source add LABEL URL'."
                        );
                    } else {
                        for source in &sources {
                            println!(
                                "{}  {}  {}  {}",
                                source.id,
                                source.label,
                                source.url,
                                if host.provider_credential_configured(&source.id) {
                                    "key saved"
                                } else {
                                    "no key"
                                }
                            );
                        }
                    }
                }
                UsageSourceAction::Add { label, url, .. } => {
                    let has_key = key.is_some();
                    let source = host.add_usage_source(&label, &url, key)?;
                    if json {
                        println!(
                            "{}",
                            serde_json::json!({
                                "id": source.id,
                                "label": source.label,
                                "url": source.url,
                                "key_saved": has_key,
                            })
                        );
                    } else {
                        println!(
                            "Added usage source {} ({}). Its address is read with a GET{}.",
                            source.label,
                            source.id,
                            if has_key {
                                ", with the saved key as a bearer token"
                            } else {
                                ", without a key"
                            }
                        );
                    }
                }
                UsageSourceAction::Remove { target } => {
                    let removed = host.remove_usage_source(&target)?;
                    if json {
                        println!("{}", serde_json::json!({ "removed": removed }));
                    } else if removed {
                        println!("Removed usage source {target} and its saved key.");
                    } else {
                        return Err(format!("no usage source named {target}").into());
                    }
                }
            }
            Ok(())
        })
    })
    .await?;
    Ok(())
}

/// Prints a provider's model list. `read_only` marks a list that was fetched
/// without saving it, because another host owns the database.
async fn print_provider_model_catalog(
    provider_id: &str,
    selected_model: &str,
    source: ProviderCatalogSource,
    models: &[argentum_domain::ProviderModel],
    json: bool,
    read_only: bool,
    free_only: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    // JSON keeps the provider's order. Text puts free models first.
    let models = &if free_only {
        model_picker::only_free(models)
    } else if json {
        models.to_vec()
    } else {
        model_picker::free_first(models)
    };
    if json {
        let value = serde_json::json!({
            "provider_id": provider_id,
            "selected_model": selected_model,
            "source": provider_catalog_source_label(source),
            "read_only": read_only,
            "models": models,
        });
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(&value)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    } else {
        if read_only {
            println!("{READ_ONLY_NOTICE}");
        }
        println!("source: {}", provider_catalog_source_label(source));
        let free_count = models.iter().filter(|model| model.is_free()).count();
        if free_count > 0 {
            println!(
                "{free_count} free models, listed first. {}",
                model_picker::FREE_MODELS_NOTE
            );
        } else if free_only {
            println!("No free models in this list.");
        }
        for model in models {
            let marker = if model.id == selected_model { "*" } else { " " };
            let notes = model_picker::model_notes(model)
                .into_iter()
                .map(|note| format!("  [{note}]"))
                .collect::<String>();
            let context = model
                .context_window_tokens
                .map(|tokens| format!("  context {tokens}"))
                .unwrap_or_default();
            // The build behind an ID can change while the ID stays, so show it.
            let build = [
                model
                    .release_date
                    .as_deref()
                    .map(|date| format!("  released {date}")),
                model
                    .canonical_id
                    .as_deref()
                    .map(|id| format!("  build {id}")),
            ]
            .into_iter()
            .flatten()
            .collect::<String>();
            let takes = argentum_cli::local_use::takes(model.inputs.as_deref());
            println!(
                "{marker} {}  {}{context}  takes {takes}{build}{notes}",
                model.id, model.label
            );
        }
    }
    Ok(())
}

async fn run_provider_profile_command(
    options: CommonOptions,
    command: AppCommand,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            let client = host.client();
            let mut events = client.subscribe();
            let target = match &command {
                AppCommand::SelectProviderProfile { provider_id }
                | AppCommand::SelectProviderModel { provider_id, .. } => Some(provider_id.clone()),
                _ => None,
            };
            client
                .dispatch(command)
                .await
                .map_err(|error| match &target {
                    Some(provider_id) => missing_record("provider profile", provider_id, error),
                    None => Box::<dyn std::error::Error>::from(error),
                })?;
            let mut profiles = None;
            while let Ok(event) = events.try_recv() {
                if let argentum_domain::AppEvent::ProviderProfilesSnapshot { profiles: snapshot } =
                    event
                {
                    profiles = Some(snapshot);
                }
            }
            let profiles =
                profiles.ok_or("provider command completed without a profile snapshot")?;
            print_provider_profiles(&profiles, json).await?;
            if !json {
                match host.selected_provider_coding_issue()? {
                    Some(issue) => println!("Coding setup incomplete: {issue}"),
                    None => {
                        let selected = profiles.iter().find(|profile| profile.selected);
                        let key_missing = selected
                            .filter(|p| {
                                argentum_domain::is_supported_hosted_credential_provider_id(&p.id)
                            })
                            .is_some_and(|p| !host.provider_credential_configured(&p.id));
                        match selected {
                            Some(profile) if key_missing => println!(
                                "Provider added. It needs an API key before it can answer: add it in the app's settings, or run 'argentum provider credential set {}' with the key on standard input.",
                                profile.id
                            ),
                            _ => println!("{}", coding_ready_message(selected)),
                        }
                    }
                }
            }
            Ok(())
        })
    })
    .await
}

/// Removes a provider from this project. Its saved key is its own thing to remove, and
/// the owner is told when it is still there.
async fn run_provider_remove_command(
    options: CommonOptions,
    provider_id: String,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let config = options.host_config()?;
    with_one_shot_host(config, move |host| {
        Box::pin(async move {
            host.client()
                .dispatch(AppCommand::RemoveProviderProfile {
                    provider_id: provider_id.clone(),
                })
                .await
                .map_err(|error| missing_record("provider profile", &provider_id, error))?;
            let profiles = host.provider_profiles()?;
            print_provider_profiles(&profiles, json).await?;
            if !json && host.provider_credential_configured(&provider_id) {
                println!(
                    "Its API key is still saved. Remove it with 'argentum provider credential clear {provider_id}'."
                );
            }
            Ok(())
        })
    })
    .await
}

/// True when the profile runs on this machine: a local runtime kind or a
/// loopback endpoint.
fn provider_profile_is_local(profile: &argentum_domain::ProviderProfile) -> bool {
    if matches!(
        profile.kind,
        argentum_domain::ProviderKind::LocalLmStudio | argentum_domain::ProviderKind::LocalLlamaCpp
    ) {
        return true;
    }
    let endpoint = profile.endpoint.to_ascii_lowercase();
    let host = endpoint
        .split_once("://")
        .map_or(endpoint.as_str(), |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    host.starts_with("localhost") || host.starts_with("127.0.0.1") || host.starts_with("[::1]")
}

/// Wording for a complete coding setup. Local profiles keep the local wording;
/// hosted profiles are not local, so they say "Provider ready".
fn coding_ready_message(profile: Option<&argentum_domain::ProviderProfile>) -> &'static str {
    match profile {
        Some(profile) if !provider_profile_is_local(profile) => {
            "Provider ready. Connection and task success have not been tested."
        }
        _ => "Local coding configuration ready. Provider connection and task success have not been tested.",
    }
}

async fn print_provider_profiles(
    profiles: &[argentum_domain::ProviderProfile],
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(profiles)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    } else {
        print!("{}", format_provider_profiles_human(profiles));
    }
    Ok(())
}

fn format_provider_profiles_human(profiles: &[argentum_domain::ProviderProfile]) -> String {
    let mut output = String::new();
    for profile in profiles {
        let marker = if profile.selected { "*" } else { " " };
        output.push_str(&format!(
            "{marker} {}  {}  {}  {}  {}\n",
            profile.id,
            profile.label,
            provider_kind_argument(profile.kind),
            profile.model,
            profile.endpoint
        ));
    }
    output
}

async fn print_provider_presets(json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let presets = argentum_providers::provider_presets();
    if json {
        let rows = presets
            .iter()
            .map(|preset| {
                serde_json::json!({
                    "id": preset.id,
                    "label": preset.label,
                    "kind": provider_kind_argument(preset.kind),
                    "endpoint": preset.default_endpoint,
                    "default_model": preset.default_model,
                    "credential_required": preset.credential_profile_id.is_some(),
                    "tested": argentum_providers::provider_tested(preset.id),
                    "api_key_env": preset.api_key_env,
                    "local": preset.local,
                    "supported": preset.supported,
                    "group": preset.group.as_str(),
                    "docs_url": preset.docs_url,
                    "notes": preset.notes,
                })
            })
            .collect::<Vec<_>>();
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(&rows)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    } else {
        print!("{}", format_provider_presets_human(presets));
    }
    Ok(())
}

fn format_provider_presets_human(presets: &[argentum_providers::ProviderPresetInfo]) -> String {
    let mut output = String::new();
    for (group, title) in [
        (argentum_providers::ProviderGroup::Hosted, "Hosted"),
        (argentum_providers::ProviderGroup::Aggregator, "Aggregators"),
        (argentum_providers::ProviderGroup::Local, "Local"),
        (argentum_providers::ProviderGroup::Custom, "Custom"),
        (
            argentum_providers::ProviderGroup::Unsupported,
            "Unsupported",
        ),
    ] {
        let rows = presets
            .iter()
            .filter(|preset| preset.group == group)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            continue;
        }
        output.push_str(&format!("{title}:\n"));
        for preset in rows {
            let credential = match (preset.credential_profile_id, preset.api_key_env) {
                (Some(_), Some(variable)) => format!("key: {variable}"),
                (Some(_), None) => "credential required".to_owned(),
                (None, _) if preset.local => "local".to_owned(),
                (None, _) => "no key".to_owned(),
            };
            output.push_str(&format!(
                "  {:<18} {:<20} {:<18} {}  {}  [{}]\n",
                preset.id,
                preset.label,
                provider_kind_argument(preset.kind),
                preset.default_endpoint.unwrap_or("(explicit endpoint)"),
                preset.default_model,
                credential
            ));
            if !preset.supported {
                output.push_str(&format!("    unsupported: {}\n", preset.notes));
            } else if argentum_providers::provider_tested(preset.id) {
                output.push_str("    tested with Argentum\n");
            }
        }
    }
    output
}

fn provider_kind_argument(kind: argentum_domain::ProviderKind) -> &'static str {
    match kind {
        argentum_domain::ProviderKind::LocalLmStudio => "lm-studio",
        argentum_domain::ProviderKind::LocalLlamaCpp => "llama-cpp",
        argentum_domain::ProviderKind::OpenAiCompatible => "openai-compatible",
        argentum_domain::ProviderKind::Anthropic => "anthropic",
        argentum_domain::ProviderKind::Unknown => "unknown",
    }
}

async fn print_sessions(
    snapshot: argentum_domain::WorkspaceSnapshot,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(&snapshot)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
        return Ok(());
    }
    print!("{}", format_sessions_human(&snapshot));
    Ok(())
}

async fn print_session_list(
    snapshot: argentum_domain::SessionListSnapshot,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(&snapshot)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
        return Ok(());
    }
    for row in snapshot.rows {
        let selected = if row.selected { "*" } else { " " };
        let pinned = if row.pinned { " pinned" } else { "" };
        let archived = if row.archived { " archived" } else { "" };
        println!(
            "{selected} {}  {}  {}{}{}",
            row.id, row.title, row.last_activity_at, pinned, archived
        );
    }
    if snapshot.has_more {
        if let Some(cursor) = snapshot.next_cursor {
            println!("next_cursor: {cursor}");
        }
    }
    Ok(())
}

/// Text of the model without what could move the cursor or change the terminal.
fn for_terminal(text: &str) -> String {
    let harmless = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
    text.chars().filter(harmless).collect()
}

/// Asks one question about a session. A terminal shows the answer as it comes.
async fn ask_aside(
    host: &CommandHost,
    session_id: argentum_domain::SessionId,
    question: String,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_runtime::AsideNews;
    use std::io::Write as _;
    host.inspect_session(session_id)
        .map_err(|error| missing_record("session", session_id, error))?;
    let stop = tokio_util::sync::CancellationToken::new();
    let live = !json && io::stdout().is_terminal();
    let local = host.local_handle();
    let asked = local.ask_aside(session_id, &[], &question, &stop, |news| match news {
        AsideNews::Text(text) if live => {
            print!("{}", for_terminal(text));
            let _ = io::stdout().flush();
        }
        AsideNews::Again if live => eprintln!("\nThe connection broke. The answer starts again."),
        _ => {}
    });
    let answer = asked.await?;
    if json {
        let answer = serde_json::json!({
            "session_id": session_id,
            "question": question,
            "answer": answer.text,
            "model": answer.model,
            "tokens": answer.tokens,
        });
        println!("{answer}");
    } else if live {
        println!();
    } else {
        println!("{}", for_terminal(answer.text.trim_end()));
    }
    Ok(())
}

/// Lists what the agent did beyond files, the newest first.
fn list_undos(
    host: &CommandHost,
    session_id: argentum_domain::SessionId,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    host.inspect_session(session_id)
        .map_err(|error| missing_record("session", session_id, error))?;
    let undos = host.local_handle().action_undos(session_id)?;
    let shown: Vec<_> = argentum_domain::undo::shown_actions(&undos).rev().collect();
    if json {
        println!("{}", serde_json::to_string(&shown)?);
        return Ok(());
    }
    if shown.is_empty() {
        println!("Nothing in this session can be undone here.");
    }
    for undo in shown {
        let undone = if undo.undone { "  (undone)" } else { "" };
        println!("{}  {}{undone}", undo.call_id, for_terminal(&undo.what));
    }
    Ok(())
}

/// Takes one action of the agent back, once the owner said yes to it.
async fn undo_action(
    host: &CommandHost,
    session_id: argentum_domain::SessionId,
    call_id: argentum_domain::ToolCallId,
) -> Result<(), Box<dyn std::error::Error>> {
    host.inspect_session(session_id)
        .map_err(|error| missing_record("session", session_id, error))?;
    let undos = host.local_handle().action_undos(session_id)?;
    let undo = undos
        .iter()
        .find(|undo| undo.call_id == call_id)
        .ok_or("this session has no such action; argentum session undo SESSION_ID lists them")?;
    print!("Undo: {}? [y/N]: ", for_terminal(&undo.what));
    std::io::Write::flush(&mut io::stdout())?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        println!("Nothing was undone.");
        return Ok(());
    }
    let command = AppCommand::UndoAction {
        session_id,
        call_id,
    };
    host.local_handle().dispatch(command).await?;
    println!("Undone: {}", for_terminal(&undo.what));
    Ok(())
}

/// What `argentum session worktree` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TreeAction {
    List,
    /// Where every new session works.
    Always(bool),
    Show(argentum_domain::SessionId),
    /// Whether a session that has not begun gets one.
    Choose(argentum_domain::SessionId, bool),
    Bring(argentum_domain::SessionId),
    TakeBack(argentum_domain::SessionId),
    Remove(argentum_domain::SessionId),
}

impl TreeAction {
    fn parse(words: &[String]) -> Result<Self, String> {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let session = |id: &str| {
            id.parse()
                .map_err(|_| "session worktree requires a valid session ID".to_owned())
        };
        Ok(match words[..] {
            [] => Self::List,
            ["always"] => Self::Always(true),
            ["never"] => Self::Always(false),
            [id] => Self::Show(session(id)?),
            [id, "on"] => Self::Choose(session(id)?, true),
            [id, "off"] => Self::Choose(session(id)?, false),
            [id, "bring"] => Self::Bring(session(id)?),
            [id, "take-back"] => Self::TakeBack(session(id)?),
            [id, "remove"] => Self::Remove(session(id)?),
            _ => {
                return Err(
                    "session worktree takes always or never, or SESSION_ID with on, off, bring, take-back or remove"
                        .into(),
                )
            }
        })
    }

    fn session(self) -> Option<argentum_domain::SessionId> {
        match self {
            Self::List | Self::Always(_) => None,
            Self::Show(id)
            | Self::Choose(id, _)
            | Self::Bring(id)
            | Self::TakeBack(id)
            | Self::Remove(id) => Some(id),
        }
    }
}

/// Where sessions work, and what is done with the changes of a worktree. What writes to
/// the project or deletes a folder needs the owner's yes.
async fn session_worktree(
    host: &CommandHost,
    action: TreeAction,
    at_terminal: bool,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_cli::worktrees;
    let owner = host.local_handle();
    if let Some(session_id) = action.session() {
        host.inspect_session(session_id)
            .map_err(|error| missing_record("session", session_id, error))?;
    }
    let branch = |session_id| -> Result<String, Box<dyn std::error::Error>> {
        let all = owner.worktrees()?;
        let made = all.of(session_id).and_then(|chat| chat.made.as_ref());
        let made = made.ok_or("this session has no worktree")?;
        Ok(for_terminal(&made.branch))
    };
    let (question, command) = match action {
        TreeAction::List | TreeAction::Show(_) => (None, None),
        TreeAction::Always(on) => (None, Some(AppCommand::SetWorktreesAlways { on })),
        TreeAction::Choose(session_id, on) => {
            (None, Some(AppCommand::SetChatWorktree { session_id, on }))
        }
        TreeAction::Bring(session_id) => (
            Some(format!(
                "Bring the changes of {} into {}?",
                branch(session_id)?,
                for_terminal(&display_workspace(host.workspace_root()))
            )),
            Some(AppCommand::BringWorktree { session_id }),
        ),
        TreeAction::TakeBack(session_id) => (
            Some(format!(
                "Take the last changes of {} out of the project?",
                branch(session_id)?
            )),
            Some(AppCommand::TakeBackWorktree { session_id }),
        ),
        TreeAction::Remove(session_id) => (
            Some(format!(
                "{} Remove the folder of {}?",
                worktrees::REMOVES,
                branch(session_id)?
            )),
            Some(AppCommand::RemoveWorktree { session_id }),
        ),
    };
    if let Some(question) = question {
        if !at_terminal {
            return Err(
                "bringing changes, taking them back and removing a folder need a terminal".into(),
            );
        }
        print!("{question} [y/N]: ");
        std::io::Write::flush(&mut io::stdout())?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Nothing was changed.");
            return Ok(());
        }
    }
    let mut events = host.subscribe();
    if let Some(command) = command {
        owner.dispatch(command).await?;
    }
    while let Ok(event) = events.try_recv() {
        if let AppEvent::WorktreeBrought(changes) = event {
            println!("{}", for_terminal(&worktrees::brought(&changes)));
            return Ok(());
        }
    }
    let all = owner.worktrees()?;
    match action.session() {
        Some(session) if json => println!("{}", serde_json::to_string(&all.of(session))?),
        Some(session) => println!("{}", for_terminal(&worktrees::of_session(&all, session))),
        None if json => println!("{}", serde_json::to_string(&all)?),
        None => print!("{}", for_terminal(&worktrees::list(&all))),
    }
    Ok(())
}

/// Prints where a session stands.
async fn print_recap(
    host: &CommandHost,
    session_id: argentum_domain::SessionId,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    host.inspect_session(session_id)
        .map_err(|error| missing_record("session", session_id, error))?;
    let stop = tokio_util::sync::CancellationToken::new();
    let recap = host.local_handle().make_recap(session_id, &stop).await?;
    if json {
        let recap = serde_json::json!({
            "session_id": session_id,
            "recap": recap.text,
            "after_run": recap.after,
            "model": recap.model,
        });
        println!("{recap}");
    } else {
        println!("{}", for_terminal(&recap.text));
    }
    Ok(())
}

/// What the time and the tokens of a session went to, run by run.
async fn print_session_work(
    host: &CommandHost,
    session_id: argentum_domain::SessionId,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let work = host.local_handle().session_work(session_id)?;
    let text = if json {
        serde_json::to_string(&work)?
    } else {
        argentum_view::panel::as_text(&work)
    };
    let mut stdout = tokio::io::stdout();
    stdout.write_all(text.trim_end().as_bytes()).await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}

async fn print_session_row(
    row: argentum_domain::SessionListRow,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    if json {
        let mut stdout = tokio::io::stdout();
        stdout.write_all(&serde_json::to_vec(&row)?).await?;
        stdout.write_all(b"\n").await?;
        stdout.flush().await?;
    } else {
        let selected = if row.selected {
            "selected"
        } else {
            "not-selected"
        };
        println!(
            "{}  {}  {}  {} pinned={} archived={}",
            row.id, row.title, row.last_activity_at, selected, row.pinned, row.archived
        );
    }
    Ok(())
}

fn parse_pair_options(options: &[&str]) -> Result<DeviceAction, String> {
    let mut peer = None;
    let mut name = "Paired device".to_owned();
    let mut index = 0;
    while index < options.len() {
        match options[index] {
            "--listen" => {
                let port = match options.get(index + 1) {
                    Some(value) if !value.starts_with("--") => {
                        index += 1;
                        value
                            .parse()
                            .map_err(|_| "--listen takes a port number".to_owned())?
                    }
                    _ => argentum_cli::pairing::PAIRING_PORT,
                };
                peer = Some(PairPeer::Listen(port));
            }
            "--connect" => {
                let address = options
                    .get(index + 1)
                    .ok_or_else(|| "--connect takes HOST:PORT".to_owned())?;
                index += 1;
                peer = Some(PairPeer::Connect((*address).to_owned()));
            }
            "--name" => {
                name = options
                    .get(index + 1)
                    .ok_or_else(|| "--name takes a name".to_owned())?
                    .to_string();
                index += 1;
            }
            other => return Err(format!("unexpected pairing argument '{other}'")),
        }
        index += 1;
    }
    Ok(DeviceAction::Pair {
        peer: peer.ok_or_else(|| "device pair needs --listen or --connect".to_owned())?,
        name,
    })
}

/// Pairing is an owner action at a console: both devices show a code and the
/// owner confirms it matches. Nothing is saved without that confirmation.
fn run_device_pairing(peer: PairPeer, name: String) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_cli::pairing::{save, Attempt};
    use std::io::{BufRead, Write};

    let secrets = argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
    let identity = argentum_devices::DeviceIdentity::load_or_create(secrets.as_ref())?;
    println!("This device: {}", identity.fingerprint());
    let outcome = match peer {
        PairPeer::Listen(port) => {
            println!("Waiting up to two minutes for the other device to connect on port {port}...");
            Attempt::default().wait(port, &identity)?
        }
        PairPeer::Connect(address) => Attempt::default().find(&address, &identity)?,
    };
    println!("Other device: {}", outcome.peer.fingerprint);
    println!();
    println!("    {}", outcome.comparison_code);
    println!();
    print!("Does the other device show the same six digits? Type y to pair: ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    if !answer.trim().eq_ignore_ascii_case("y") {
        println!("Not paired.");
        return Ok(());
    }
    let store = Store::open(AppPaths::discover()?.database)?;
    save(&store, &outcome, &name)?;
    println!("Paired with {}.", outcome.peer.fingerprint);
    Ok(())
}

/// The paired devices' identity keys, read from this device's store.
fn paired_device_keys() -> Result<Vec<[u8; 32]>, Box<dyn std::error::Error + Send + Sync>> {
    let store = Store::open(AppPaths::discover()?.database)?;
    let keys = argentum_cli::pairing::paired_keys(&store)?;
    if keys.is_empty() {
        return Err("No devices are paired with this one. Run argentum device pair first.".into());
    }
    Ok(keys)
}

/// Waits for one paired device and serves it the command protocol. Commands
/// that need approval are refused here, as with argentum serve.
async fn run_device_serve(port: u16) -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;

    let keys = paired_device_keys().map_err(|error| error.to_string())?;
    let secrets = argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
    let identity = argentum_devices::DeviceIdentity::load_or_create(secrets.as_ref())?;
    eprintln!("This device: {}", identity.fingerprint());
    eprintln!("Waiting for a paired device on port {port}...");
    let listener = std::net::TcpListener::bind(("0.0.0.0", port))?;
    let (stream, writer, channel) = tokio::task::spawn_blocking(
        move || -> Result<_, Box<dyn std::error::Error + Send + Sync>> {
            loop {
                let (stream, address) = listener.accept()?;
                stream.set_read_timeout(Some(Duration::from_secs(15)))?;
                let writer = stream.try_clone()?;
                match argentum_devices::channel::SecureChannel::accept(
                    stream.try_clone()?,
                    &identity,
                    |key| keys.contains(key),
                ) {
                    Ok(channel) => {
                        stream.set_read_timeout(None)?;
                        return Ok((stream, writer, channel));
                    }
                    Err(error) => eprintln!("Refused a connection from {address}: {error}"),
                }
            }
        },
    )
    .await?
    .map_err(|error| error.to_string())?;
    eprintln!(
        "Serving {}. Commands that need approval are refused on this device.",
        argentum_devices::fingerprint(&channel.peer())
    );
    let (sender, receiver) = channel.split(writer);
    receiver.get_ref().set_read_timeout(None)?;
    let host = start_active_host(CommonOptions::default().host_config()?).await?;
    let result = argentum_cli::remote::serve_jsonl_over_channel(host, receiver, sender).await;
    let _ = stream.shutdown(std::net::Shutdown::Both);
    result?;
    eprintln!("The other device disconnected.");
    Ok(())
}

/// Relays this console to a paired device's command protocol: lines typed
/// here are requests, and its responses are printed as they arrive.
fn run_device_connect(address: &str) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::io::{Read, Write};
    use std::time::Duration;

    let keys = paired_device_keys()?;
    let secrets = argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
    let identity = argentum_devices::DeviceIdentity::load_or_create(secrets.as_ref())?;
    let address = std::net::ToSocketAddrs::to_socket_addrs(address)?
        .next()
        .ok_or("That address could not be resolved.")?;
    let stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(15))?;
    stream.set_read_timeout(Some(Duration::from_secs(15)))?;
    let writer = stream.try_clone()?;
    let channel =
        argentum_devices::channel::SecureChannel::connect(stream.try_clone()?, &identity, |key| {
            keys.contains(key)
        })?;
    stream.set_read_timeout(None)?;
    eprintln!(
        "Connected to {}. Type JSONL requests; end input to disconnect.",
        argentum_devices::fingerprint(&channel.peer())
    );
    let (mut sender, mut receiver) = channel.split(writer);
    receiver.get_ref().set_read_timeout(None)?;
    let shutdown = stream.try_clone()?;
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buffer = vec![0_u8; 64 * 1024];
        while let Ok(read) = stdin.read(&mut buffer) {
            if read == 0 || sender.send(&buffer[..read]).is_err() {
                break;
            }
        }
        // The other device finishes what it was asked, then hangs up.
        let _ = shutdown.shutdown(std::net::Shutdown::Write);
    });
    let mut stdout = std::io::stdout().lock();
    loop {
        match receiver.receive() {
            Ok(chunk) => {
                stdout.write_all(&chunk)?;
                stdout.flush()?;
            }
            Err(argentum_devices::channel::ChannelError::Closed) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
}

fn run_device_command(action: DeviceAction, json: bool) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        DeviceAction::Show => {
            // The key is created on first use and stays in the credential store.
            let secrets =
                argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
            let identity = argentum_devices::DeviceIdentity::load_or_create(secrets.as_ref())?;
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "fingerprint": identity.fingerprint() })
                );
            } else {
                println!("This device: {}", identity.fingerprint());
                println!("When pairing, check that the other device shows the same code.");
            }
        }
        DeviceAction::List => {
            let store = Store::open(AppPaths::discover()?.database)?;
            let devices = store.paired_devices()?;
            if json {
                let rows = devices
                    .iter()
                    .map(|device| {
                        serde_json::json!({
                            "fingerprint": device.fingerprint,
                            "name": device.name,
                            "paired_at": device.paired_at,
                        })
                    })
                    .collect::<Vec<_>>();
                println!("{}", serde_json::json!({ "devices": rows }));
            } else if devices.is_empty() {
                println!("No devices are paired with this one.");
            } else {
                for device in devices {
                    println!("{}  {}", device.fingerprint, device.name);
                }
            }
        }
        DeviceAction::Pair { peer, name } => run_device_pairing(peer, name)?,
        DeviceAction::Serve(_) | DeviceAction::Connect(_) => {
            unreachable!("remote sessions run on the async runtime")
        }
        DeviceAction::Forget(fingerprint) => {
            let store = Store::open(AppPaths::discover()?.database)?;
            let forgotten = store.forget_paired_device(&fingerprint)?;
            if json {
                println!("{}", serde_json::json!({ "forgotten": forgotten }));
            } else if forgotten {
                println!("Forgot {fingerprint}. It can no longer reach this device.");
            } else {
                return Err(format!("No paired device has the fingerprint {fingerprint}.").into());
            }
        }
    }
    Ok(())
}

async fn run_recovery_command(
    database: PathBuf,
    action: RecoveryAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        RecoveryAction::Inspect => {
            let inspection = Store::inspect_recovery(&database)?;
            if json {
                write_recovery_json(&inspection).await?;
            } else {
                println!("Database: {}", database.display());
                println!("Ownership: {:?}", inspection.ownership.outcome);
                println!("Reason: {}", inspection.ownership.reason);
                if let Some(generation) = inspection.ownership.generation {
                    println!("Generation: {generation}");
                }
                println!("Runs: {}", inspection.runs.len());
                for run in inspection.runs {
                    println!(
                        "{} {:?} original={} execution={:?} request={:?} effect={:?} known_effects={} unresolved_effects={} accounting={:?} review_required={}",
                        run.run_id,
                        run.kind,
                        run.original_lifecycle,
                        run.execution_state,
                        run.request_state,
                        run.effect_state,
                        run.known_effects.len(),
                        run.unresolved_effects.len(),
                        run.accounting_state,
                        run.admission_blocked,
                    );
                }
                if inspection.runs_truncated {
                    println!("Run output is truncated; reconcile uses bounded batches.");
                }
                println!(
                    "Legacy ambiguities: {}",
                    inspection.legacy_ambiguities.len()
                );
                for ambiguity in inspection.legacy_ambiguities {
                    println!(
                        "{} lifecycle={} reason={}",
                        ambiguity.run_id, ambiguity.last_lifecycle, ambiguity.reason
                    );
                }
                if inspection.legacy_ambiguities_truncated {
                    println!("Legacy ambiguity output is truncated.");
                }
                println!(
                    "Legacy supervision ambiguities: {}",
                    inspection.legacy_work_ambiguities.len()
                );
                for ambiguity in inspection.legacy_work_ambiguities {
                    println!(
                        "{} kind={} state={} goal={} reason={}",
                        ambiguity.id,
                        ambiguity.kind,
                        ambiguity.state,
                        ambiguity.goal_id,
                        ambiguity.reason
                    );
                }
                if inspection.legacy_work_ambiguities_truncated {
                    println!("Legacy supervision ambiguity output is truncated.");
                }
            }
        }
        RecoveryAction::Reconcile => {
            let settlement = Store::reconcile_recovery(&database)?;
            if json {
                write_recovery_json(&settlement).await?;
            } else {
                println!("Database: {}", database.display());
                println!("Ownership: {:?}", settlement.ownership.outcome);
                println!("Reason: {}", settlement.ownership.reason);
                println!("Mutation performed: {}", settlement.mutation_performed);
                if let Some(revision) = settlement.recovery_revision {
                    println!("Recovery revision: {revision}");
                }
                println!("Recovered runs: {}", settlement.recovered_run_ids.len());
                for run_id in settlement.recovered_run_ids {
                    println!("run {run_id}");
                }
                println!(
                    "Recovered invocations: {}",
                    settlement.recovered_invocation_ids.len()
                );
                for invocation_id in settlement.recovered_invocation_ids {
                    println!("invocation {invocation_id}");
                }
                println!("Incomplete bounded batch: {}", settlement.incomplete);
            }
        }
        RecoveryAction::Review { run_id, revision } => {
            let run = Store::review_recovery(&database, run_id, revision)?;
            if json {
                write_recovery_json(&run).await?;
            } else {
                println!("Database: {}", database.display());
                println!("Run: {}", run.run_id);
                println!("Recovery revision: {revision}");
                println!("Session admission hold cleared: {}", !run.admission_blocked);
                println!("Review acknowledges the record; it does not resolve uncertain effects or usage.");
                println!("Execution: {:?}", run.execution_state);
                println!("Accounting: {:?}", run.accounting_state);
                if run.unresolved_effects.is_empty() {
                    println!("Unresolved effects: none");
                } else {
                    println!("Unresolved effects retained:");
                    for reason in run.unresolved_effects {
                        println!("{reason}");
                    }
                }
            }
        }
    }
    Ok(())
}

async fn write_recovery_json<T: serde::Serialize>(
    value: &T,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut stdout = tokio::io::stdout();
    stdout.write_all(&serde_json::to_vec(value)?).await?;
    stdout.write_all(b"\n").await?;
    stdout.flush().await?;
    Ok(())
}

fn format_sessions_human(snapshot: &argentum_domain::WorkspaceSnapshot) -> String {
    let mut output = format!("Project: {}\n", snapshot.project.name);
    for session in &snapshot.sessions {
        let marker = if Some(session.id) == snapshot.active_session_id {
            "*"
        } else {
            " "
        };
        output.push_str(&format!("{marker} {}  {}\n", session.id, session.title));
    }
    output
}

async fn write_machine_response<W: AsyncWrite + Unpin>(
    writer: &mut W,
    sequence: &AtomicU64,
    request_id: Option<String>,
    payload: ServerPayload,
) -> std::io::Result<()> {
    let sequence = sequence.fetch_add(1, Ordering::Relaxed) + 1;
    let response = ResponseEnvelope::new(sequence, request_id, payload);
    let mut bytes = serde_json::to_vec(&response).map_err(std::io::Error::other)?;
    bytes.push(b'\n');
    writer.write_all(&bytes).await?;
    writer.flush().await
}

fn print_human_event(event: argentum_domain::AppEvent) {
    match event {
        argentum_domain::AppEvent::AssistantDelta { text, .. } => print!("{text}"),
        argentum_domain::AppEvent::Error { message, .. } => eprintln!("Error: {message}"),
        argentum_domain::AppEvent::LocalResponseTiming { timing, .. } => {
            eprintln!("{}", timing.summary_line());
        }
        argentum_domain::AppEvent::ApprovalRequested(request) => eprintln!(
            "Approval required: {} {} (id: {})",
            request.action, request.target, request.id
        ),
        argentum_domain::AppEvent::RunStatusChanged { lifecycle, .. }
            if lifecycle.is_terminal() =>
        {
            println!();
            eprintln!("Run {}", lifecycle.label().to_lowercase());
        }
        argentum_domain::AppEvent::ProviderStatus(status) => {
            println!("{}", format_provider_status_human(&status));
        }
        argentum_domain::AppEvent::ChangeSetSnapshotLoaded(snapshot) => {
            println!(
                "Run {} changes, revision {}: {} records, +{}, -{}",
                snapshot.run_id,
                snapshot.revision,
                snapshot.files.len(),
                snapshot.additions,
                snapshot.removals
            );
            for change in snapshot.files {
                println!("{:?}: {}", change.kind, change.relative_path);
            }
        }
        argentum_domain::AppEvent::ApprovalPreview { changes, .. } => {
            for line in argentum_cli::change_preview::lines(&changes) {
                eprintln!("{line}");
            }
        }
        argentum_domain::AppEvent::UnifiedDiffLoaded(diff) => {
            if diff.available {
                print!("{}", diff.text);
                if diff.truncated {
                    println!("\nDiff truncated at {} bytes.", diff.byte_count);
                }
            } else {
                println!("Diff unavailable: {}", diff.unavailable_reason);
            }
        }
        argentum_domain::AppEvent::ChangeRecoverySnapshotLoaded(snapshot) => {
            if snapshot.operations.is_empty() {
                println!("No change recovery is required.");
            } else {
                println!(
                    "Recovery required: {} operation(s)",
                    snapshot.operations.len()
                );
                for operation in snapshot.operations {
                    println!(
                        "{} {:?}: {}",
                        operation.operation_id, operation.state, operation.relative_path
                    );
                }
            }
        }
        argentum_domain::AppEvent::FileChangeRecorded(record) => {
            println!("Recorded {:?}: {}", record.kind, record.relative_path);
        }
        argentum_domain::AppEvent::RestoreCompleted(result) => {
            println!("Restore recorded: {}", result.relative_path);
        }
        _ => {}
    }
}

fn format_provider_status_human(status: &argentum_domain::ProviderStatus) -> String {
    let connection = if status.connected {
        "connected"
    } else {
        "disconnected"
    };
    if status.endpoint.is_empty() {
        format!("{}: {connection}. {}", status.label, status.detail)
    } else {
        format!(
            "{}: {connection}. {} ({})",
            status.label, status.detail, status.endpoint
        )
    }
}

#[derive(Debug)]
enum Arguments {
    /// `argentum local ...`: the optional llama.cpp runtime and local models.
    Local {
        command: argentum_cli::local_setup::LocalCommand,
    },
    Accounting {
        options: CommonOptions,
        action: AccountingAction,
        json: bool,
    },
    LocalChat {
        options: CommonOptions,
        text_only: bool,
    },
    TerminalDiagnostic {
        output: PathBuf,
    },
    Context {
        options: CommonOptions,
    },
    Instructions {
        options: CommonOptions,
        directory: String,
    },
    Interactive {
        options: CommonOptions,
    },
    Unavailable {
        message: String,
    },
    Setup {
        options: CommonOptions,
        json: bool,
    },
    Serve(CommonOptions),
    Run {
        options: CommonOptions,
        prompt: String,
        json: bool,
        goal_id: Option<argentum_domain::GoalId>,
        skill: Option<String>,
        images: Vec<std::path::PathBuf>,
        files: Vec<std::path::PathBuf>,
        /// It only plans, or carries out the plan that is there.
        plan: Option<PlanStep>,
        /// It begins a session with a worktree of its own.
        worktree: bool,
        final_result: bool,
        answer_schema: Option<String>,
        answer_schema_sha256: Option<argentum_domain::Sha256Digest>,
    },
    Result {
        options: CommonOptions,
        run_id: argentum_domain::RunId,
    },
    Diagnostics {
        options: CommonOptions,
        run_id: argentum_domain::RunId,
        json: bool,
    },
    Skills {
        options: CommonOptions,
        action: SkillAction,
        json: bool,
    },
    Import {
        options: CommonOptions,
        select: Vec<String>,
        all: bool,
        json: bool,
    },
    Status {
        options: CommonOptions,
        json: bool,
    },
    Doctor {
        options: CommonOptions,
        json: bool,
        probe_local: bool,
    },
    Commands {
        json: bool,
    },
    ProviderProbe {
        options: CommonOptions,
        provider_id: String,
        json: bool,
    },
    ProviderList {
        options: CommonOptions,
        json: bool,
    },
    ProviderPresets {
        json: bool,
    },
    ProviderSave {
        options: CommonOptions,
        profile: argentum_domain::ProviderProfile,
        json: bool,
    },
    ProviderBudget {
        options: CommonOptions,
        profile_id: String,
        limits: [u64; 5],
    },
    ProviderContext {
        options: CommonOptions,
        profile_id: String,
        context_tokens: Option<u32>,
    },
    ProviderPreset {
        options: CommonOptions,
        profile_id: String,
        list: bool,
        changes: Vec<(String, String)>,
    },
    Compact {
        options: CommonOptions,
        deactivate: bool,
        goal_id: Option<argentum_domain::GoalId>,
        percent: Option<u8>,
        /// The point of the model in use. The inner None takes it away.
        model_percent: Option<Option<u8>>,
        undo: bool,
        ask: argentum_domain::summary_ask::SummaryAsk,
    },
    ProviderAdd {
        options: CommonOptions,
        preset_id: String,
        json: bool,
    },
    ProviderRemove {
        options: CommonOptions,
        provider_id: String,
        json: bool,
    },
    ProviderSelect {
        options: CommonOptions,
        provider_id: String,
        json: bool,
    },
    ProviderModels {
        options: CommonOptions,
        provider_id: String,
        json: bool,
        free_only: bool,
    },
    ProviderUsage {
        options: CommonOptions,
        provider_id: Option<String>,
        json: bool,
    },
    UsageSource {
        options: CommonOptions,
        action: UsageSourceAction,
        json: bool,
    },
    ProviderModelSelect {
        options: CommonOptions,
        provider_id: String,
        model: String,
        json: bool,
    },
    ProviderCredential {
        options: CommonOptions,
        provider_id: String,
        action: ProviderCredentialAction,
        json: bool,
    },
    ChatGptAuth {
        options: CommonOptions,
        action: String,
        account: Option<String>,
    },
    Workspace {
        action: WorkspaceAction,
        database: Option<PathBuf>,
        json: bool,
    },
    Sessions {
        options: CommonOptions,
        query: String,
        filter: SessionArchiveFilter,
        limit: u16,
        cursor: Option<String>,
        json: bool,
    },
    SessionSelect {
        options: CommonOptions,
        session_id: argentum_domain::SessionId,
        json: bool,
    },
    SessionOrganize {
        options: CommonOptions,
        action: SessionAction,
        json: bool,
    },
    SessionAsk {
        options: CommonOptions,
        session_id: argentum_domain::SessionId,
        question: String,
        json: bool,
    },
    SessionUndo {
        options: CommonOptions,
        session_id: argentum_domain::SessionId,
        call_id: Option<argentum_domain::ToolCallId>,
        json: bool,
    },
    SessionWorktree {
        options: CommonOptions,
        action: TreeAction,
        json: bool,
    },
    SessionRecap {
        options: CommonOptions,
        session_id: argentum_domain::SessionId,
        json: bool,
    },
    SessionFork {
        options: CommonOptions,
        source_session_id: argentum_domain::SessionId,
        title: String,
        through: Option<argentum_domain::RunId>,
        json: bool,
    },
    Goal {
        options: CommonOptions,
        action: GoalAction,
        json: bool,
    },
    Harness {
        options: CommonOptions,
        action: HarnessAction,
        json: bool,
    },
    Tools {
        options: CommonOptions,
        json: bool,
    },
    Page {
        options: CommonOptions,
        address: String,
        json: bool,
    },
    Widgets {
        options: CommonOptions,
        action: WidgetsAction,
        json: bool,
    },
    Learn {
        options: CommonOptions,
        command: AppCommand,
        json: bool,
    },
    Voice {
        options: CommonOptions,
        action: VoiceAction,
        json: bool,
    },
    Desktop {
        options: CommonOptions,
        action: DesktopAction,
        json: bool,
    },
    Permissions {
        options: CommonOptions,
        action: PermissionAction,
        json: bool,
    },
    Verification {
        options: CommonOptions,
        action: VerificationAction,
        json: bool,
    },
    Changes {
        options: CommonOptions,
        action: ChangeAction,
        json: bool,
    },
    Recovery {
        database: PathBuf,
        action: RecoveryAction,
        json: bool,
    },
    /// This install's pairing identity and the devices paired with it.
    Device {
        action: DeviceAction,
        json: bool,
    },
    /// One session's messages and events, written as JSON.
    SessionExport {
        session_id: argentum_domain::SessionId,
        database: Option<PathBuf>,
        out: Option<PathBuf>,
    },
    /// The full help, or the help for one command.
    Help(Option<String>),
    Version,
}

/// Arguments for `session export`.
fn parse_session_export(values: &[String]) -> Result<Arguments, String> {
    const USAGE: &str = "Usage: argentum session export SESSION_ID [--database PATH] [--out FILE]";
    let mut session_id = None;
    let mut database = None;
    let mut out = None;
    let mut index = 0;
    while index < values.len() {
        match values[index].as_str() {
            "--database" | "--out" => {
                let value = values.get(index + 1).ok_or(USAGE)?;
                if values[index] == "--database" {
                    database = Some(PathBuf::from(value));
                } else {
                    out = Some(PathBuf::from(value));
                }
                index += 1;
            }
            value if session_id.is_none() && !value.starts_with("--") => {
                session_id = Some(
                    value
                        .parse::<argentum_domain::SessionId>()
                        .map_err(|_| format!("'{value}' is not a session id"))?,
                );
            }
            other => return Err(format!("unexpected argument '{other}'. {USAGE}")),
        }
        index += 1;
    }
    Ok(Arguments::SessionExport {
        session_id: session_id.ok_or(USAGE)?,
        database,
        out,
    })
}

/// Writes one session's messages and events as JSON, without saved keys, reading the
/// store only.
fn run_session_export(
    session_id: argentum_domain::SessionId,
    database: Option<PathBuf>,
    out: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = match database {
        Some(path) => path,
        None => AppPaths::discover()?.database,
    };
    let secrets = argentum_platform::default_secret_store(argentum_platform::SECRET_SERVICE);
    let export = argentum_cli::session_export::export_session(
        Some(&database),
        secrets.as_ref(),
        &session_id.to_string(),
    )?
    .json;
    match out {
        Some(path) => {
            std::fs::write(&path, export)?;
            eprintln!("Wrote the session to {}.", path.display());
        }
        None => println!("{export}"),
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum DeviceAction {
    Show,
    List,
    Forget(String),
    Pair {
        peer: PairPeer,
        name: String,
    },
    /// Serve the command protocol to one paired device.
    Serve(u16),
    /// Drive a paired device's command protocol from this console.
    Connect(String),
}

#[derive(Debug, PartialEq, Eq)]
enum PairPeer {
    /// Wait for one device to connect on this port.
    Listen(u16),
    Connect(String),
}

#[derive(Debug, PartialEq, Eq)]
enum RecoveryAction {
    Inspect,
    Reconcile,
    Review {
        run_id: argentum_domain::RunId,
        revision: argentum_domain::RunId,
    },
}

#[derive(Debug)]
enum AccountingAction {
    Inspect {
        session_id: argentum_domain::SessionId,
        goal_id: argentum_domain::GoalId,
        request_id: argentum_domain::RunId,
    },
    Resolve {
        resolution_file: PathBuf,
        confirm_reservation: Option<u64>,
    },
}

#[derive(Debug)]
enum GoalAction {
    Status,
    Limits {
        goal_id: argentum_domain::GoalId,
        limits: Option<[u64; 9]>,
    },
    Criteria {
        goal_id: argentum_domain::GoalId,
        runners: Vec<argentum_domain::VerificationRunnerId>,
        owner_attestation_required: bool,
    },
    Attest {
        goal_id: argentum_domain::GoalId,
        summary: String,
    },
    Supervise {
        goal_id: argentum_domain::GoalId,
        iteration_limit: u32,
        elapsed_seconds: u64,
    },
    Deliver {
        goal_id: argentum_domain::GoalId,
        iteration_limit: u32,
        elapsed_seconds: u64,
    },
    Set {
        objective: String,
        token_budget: Option<u64>,
        tool_budget: Option<u32>,
        time_budget_seconds: Option<u64>,
    },
    Pause,
    Resume,
    Clear,
}

#[derive(Debug, PartialEq, Eq)]
enum ChangeAction {
    List {
        run_id: argentum_domain::RunId,
    },
    Page {
        run_id: argentum_domain::RunId,
        limit: usize,
        cursor: Option<String>,
    },
    Diff {
        file_change_id: argentum_domain::FileChangeId,
    },
    Restore {
        file_change_id: argentum_domain::FileChangeId,
    },
    Recovery,
    RetryRecovery {
        operation_id: argentum_domain::ChangeOperationId,
    },
    RestoreRecovery {
        operation_id: argentum_domain::ChangeOperationId,
    },
}

/// `argentum harness hook ...`: the owner's hooks before and after tool calls
/// and at run start and stop.
#[derive(Debug)]
enum HookCliAction {
    List,
    Add(argentum_domain::hooks::AgentHook),
    Remove(String),
}

const HOOK_USAGE: &str = "Usage: argentum harness hook list [--json] | remove ID | add ID --point before-tool|after-tool|run-start|run-stop [--tool NAME] [--timeout-ms N] -- PROGRAM [ARG...]";

fn parse_hook_action(words: &[&str]) -> Result<HookCliAction, String> {
    match words {
        ["list"] => Ok(HookCliAction::List),
        ["remove", id] => Ok(HookCliAction::Remove((*id).to_owned())),
        ["add", id, rest @ ..] => {
            let mut point = None;
            let mut tool = None;
            let mut timeout_ms = argentum_domain::hooks::DEFAULT_HOOK_TIMEOUT_MS;
            let mut program_words: &[&str] = &[];
            let mut index = 0;
            while index < rest.len() {
                match rest[index] {
                    "--" => {
                        program_words = &rest[index + 1..];
                        break;
                    }
                    "--point" => point = rest.get(index + 1).copied(),
                    "--tool" => tool = rest.get(index + 1).map(|name| (*name).to_owned()),
                    "--timeout-ms" => {
                        timeout_ms = rest
                            .get(index + 1)
                            .and_then(|value| value.parse::<u64>().ok())
                            .ok_or_else(|| {
                                "--timeout-ms takes a number of milliseconds".to_owned()
                            })?;
                    }
                    _ => return Err(HOOK_USAGE.into()),
                }
                index += 2;
            }
            let (program, args) = program_words.split_first().ok_or(HOOK_USAGE)?;
            let point = point
                .and_then(argentum_domain::hooks::HookPoint::parse)
                .ok_or_else(|| {
                    "--point takes before-tool, after-tool, run-start or run-stop".to_owned()
                })?;
            Ok(HookCliAction::Add(argentum_domain::hooks::AgentHook {
                id: (*id).to_owned(),
                point,
                tool,
                program: (*program).to_owned(),
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                timeout_ms,
            }))
        }
        _ => Err(HOOK_USAGE.into()),
    }
}

#[derive(Debug)]
enum VoiceAction {
    /// The microphone, until Enter or the limit.
    Listen,
    File(PathBuf),
    Say(String),
    /// The installed voices and the choices in use.
    List,
    /// One choice of how Argentum sounds: its key and value.
    Set(String, String),
    /// Downloads Argentum's own voice and selects it.
    Install {
        yes: bool,
    },
    Remove,
}

#[derive(Debug)]
enum HarnessAction {
    Hook(HookCliAction),
    CodeServers,
    SetBackend {
        enabled: bool,
    },
    SetModule {
        module_id: String,
        action: argentum_domain::ModuleAction,
    },
    Status,
    Modules {
        query: String,
    },
    SelectProfile {
        profile_id: String,
    },
    SetSurface {
        surface: argentum_domain::SurfaceId,
        visible: bool,
    },
    SelectExecutionProfile {
        profile_id: String,
    },
    SetCapability {
        capability_id: String,
        enabled: bool,
    },
    SetModuleSetting {
        module_id: String,
        key: String,
        value: String,
    },
    Trajectory {
        session_id: Option<argentum_domain::SessionId>,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum PermissionAction {
    List,
    Select {
        profile_id: String,
    },
    Grants,
    /// What was allowed for longer than one run and still counts.
    Allowed,
    /// One grant, or one entry of the allowed list with all it covers.
    Revoke {
        grant_id: argentum_domain::GrantId,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum DesktopAction {
    Status,
    List,
    Inspect {
        hwnd: String,
        depth: u8,
    },
    Screenshot {
        hwnd: String,
        output: PathBuf,
    },
    Look {
        window: Option<String>,
    },
    Run {
        window: String,
        steps: Vec<argentum_domain::desktop::DesktopStep>,
        dry_run: bool,
    },
    Invoke {
        hwnd: String,
        element: String,
        confirm: String,
        depth: u8,
        dry_run: bool,
    },
    Type {
        hwnd: String,
        element: String,
        text: String,
        mode: argentum_domain::desktop::DesktopTextMode,
        confirm: String,
        depth: u8,
        dry_run: bool,
    },
    Keys {
        hwnd: String,
        element: String,
        chords: Vec<String>,
        confirm: String,
        depth: u8,
        dry_run: bool,
    },
}

impl DesktopAction {
    fn name(&self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::List => "list",
            Self::Inspect { .. } => "inspect",
            Self::Screenshot { .. } => "screenshot",
            Self::Look { .. } => "look",
            Self::Run { .. } => "run",
            Self::Invoke { .. } => "invoke",
            Self::Type { .. } => "type",
            Self::Keys { .. } => "keys",
        }
    }

    fn dry_run(&self) -> bool {
        match self {
            Self::Invoke { dry_run, .. }
            | Self::Type { dry_run, .. }
            | Self::Keys { dry_run, .. }
            | Self::Run { dry_run, .. } => *dry_run,
            _ => false,
        }
    }
}

/// Steps as a JSON list, or the path of a file that holds one.
fn read_desktop_steps(value: &str) -> Result<Vec<argentum_domain::desktop::DesktopStep>, String> {
    let text = if value.trim_start().starts_with('[') {
        value.to_owned()
    } else {
        let size = std::fs::metadata(value)
            .map_err(|error| format!("--steps file could not be read: {error}"))?
            .len();
        if size > 256 * 1024 {
            return Err("--steps file is larger than 256 KiB".into());
        }
        std::fs::read_to_string(value)
            .map_err(|error| format!("--steps file could not be read: {error}"))?
    };
    let steps = serde_json::from_str::<Vec<argentum_domain::desktop::DesktopStep>>(&text)
        .map_err(|error| format!("--steps is not a list of steps: {error}"))?;
    if steps.is_empty() || steps.len() > argentum_domain::desktop::MAX_DESKTOP_STEPS {
        return Err("--steps needs 1 to 32 steps".into());
    }
    for step in &steps {
        step.validate()?;
    }
    Ok(steps)
}

#[derive(Debug, PartialEq, Eq)]
enum VerificationAction {
    List,
    Inspect,
    Approve {
        runner: argentum_domain::VerificationRunnerId,
    },
    Status {
        run_id: Option<argentum_domain::RunId>,
    },
}

/// What `argentum usage source` does.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UsageSourceAction {
    List,
    /// A name and an address. The key, when there is one, is read from
    /// standard input and never from an argument.
    Add {
        label: String,
        url: String,
        key_from_stdin: bool,
    },
    Remove {
        target: String,
    },
}

#[derive(Debug)]
enum ProviderCredentialAction {
    Set,
    Clear { yes: bool },
}

#[derive(Debug)]
enum WorkspaceAction {
    Status,
    Set {
        path: PathBuf,
    },
    /// The projects of the owner's list.
    List,
    /// Puts a project on the list or takes it off. Its chats stay.
    Listed {
        path: PathBuf,
        listed: bool,
    },
}

#[derive(Debug)]
enum SkillAction {
    List,
    Inspect { name: String },
}

/// What a run has to do with a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlanStep {
    First,
    Start,
}

#[derive(Debug)]
enum SessionAction {
    PlanFirst {
        session_id: argentum_domain::SessionId,
        on: bool,
    },
    Inspect {
        session_id: argentum_domain::SessionId,
    },
    Work {
        session_id: argentum_domain::SessionId,
    },
    Title {
        session_id: argentum_domain::SessionId,
        title: String,
    },
    Pin {
        session_id: argentum_domain::SessionId,
        pinned: bool,
    },
    Archive {
        session_id: argentum_domain::SessionId,
        archived: bool,
    },
    Back {
        session_id: argentum_domain::SessionId,
        run_id: argentum_domain::RunId,
    },
    BringBack {
        session_id: argentum_domain::SessionId,
    },
    FromModel {
        session_id: argentum_domain::SessionId,
        run_id: argentum_domain::RunId,
        left_out: bool,
    },
}

/// "1 message" or "3 messages".
fn messages(count: u32) -> String {
    match count {
        1 => "1 message".into(),
        count => format!("{count} messages"),
    }
}

#[derive(Debug, Clone)]
struct CommonOptions {
    workspace: PathBuf,
    database: Option<PathBuf>,
    endpoint: String,
    model: String,
    no_color: bool,
    non_interactive: bool,
    isolated: bool,
}

impl Default for CommonOptions {
    fn default() -> Self {
        Self {
            workspace: default_workspace(),
            database: None,
            endpoint: argentum_cli::DEFAULT_LLAMA_CPP_ENDPOINT.into(),
            model: argentum_cli::DEFAULT_MODEL.into(),
            no_color: false,
            non_interactive: false,
            isolated: false,
        }
    }
}

/// Where the workspace choice is kept: the app's own file, or beside the
/// database named with `--database`.
fn setup_paths(database: Option<&Path>) -> Result<AppPaths, argentum_platform::PlatformError> {
    let paths = AppPaths::discover()?;
    Ok(match database {
        Some(database) => paths.for_database(database),
        None => paths,
    })
}

fn default_workspace() -> PathBuf {
    if let Some(workspace) = AppPaths::discover()
        .ok()
        .and_then(|paths| paths.load_workspace().ok().flatten())
    {
        return workspace;
    }
    env::current_dir()
        .map(avoid_staging_artifact_workspace)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn avoid_staging_artifact_workspace(path: PathBuf) -> PathBuf {
    let is_name = |candidate: Option<&std::ffi::OsStr>, expected: &str| {
        candidate
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case(expected))
    };
    let parent = path.parent();
    let staging_parent = parent.and_then(Path::parent);
    if is_name(parent.and_then(Path::file_name), "windows-cli")
        && is_name(staging_parent.and_then(Path::file_name), "artifacts")
    {
        return staging_parent
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or(path);
    }
    path
}

impl CommonOptions {
    fn isolated() -> Self {
        Self {
            workspace: PathBuf::new(),
            database: None,
            endpoint: argentum_cli::DEFAULT_LLAMA_CPP_ENDPOINT.into(),
            model: argentum_cli::DEFAULT_MODEL.into(),
            no_color: true,
            non_interactive: true,
            isolated: true,
        }
    }

    fn host_config(self) -> Result<HostConfig, Box<dyn std::error::Error>> {
        let mut config = if self.isolated {
            HostConfig::in_memory(self.workspace)
        } else {
            HostConfig::discover(self.workspace)?
        };
        if let Some(database) = self.database {
            config.database = Some(database);
        }
        config.provider_endpoint = self.endpoint;
        config.model = self.model;
        Ok(config)
    }
}

/// Canonical retained cursor upper bound, shared by parsing and page dispatch.
const MAX_CHANGE_PAGE_CURSOR_BYTES: usize = 512;

/// Boolean switches are never accepted as the value of a preceding option.
/// Without this guard a reserved token such as `--json` could silently satisfy a
/// missing value and change the meaning of the command.
const RESERVED_BOOLEAN_FLAGS: &[&str] = &[
    "--json",
    "--isolated",
    "--no-color",
    "--non-interactive",
    "--help",
    "-h",
    "--version",
    "-V",
];

fn parse_args<I, S>(arguments: I) -> Result<Arguments, String>
where
    I: IntoIterator<Item = S>,
    S: Into<std::ffi::OsString>,
{
    let values = arguments
        .into_iter()
        .map(|value| {
            value
                .into()
                .into_string()
                .map_err(|_| "arguments must be valid UTF-8".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(command) = values.first().map(String::as_str) else {
        return Ok(Arguments::Interactive {
            options: CommonOptions::default(),
        });
    };
    if command == "--non-interactive" && values.len() == 1 {
        let options = CommonOptions {
            non_interactive: true,
            ..CommonOptions::default()
        };
        return Ok(Arguments::Interactive { options });
    }
    if command == "--jsonl" && values.len() == 1 {
        return Ok(Arguments::Serve(CommonOptions::default()));
    }
    if matches!(command, "help" | "--help" | "-h") {
        return Ok(Arguments::Help(
            (command == "help")
                .then(|| values.get(1).cloned())
                .flatten(),
        ));
    }
    // `argentum run --help` and the like. Only a trailing flag counts, so a
    // reserved flag in an option's value position is still rejected.
    if !command.starts_with('-')
        && values.len() > 1
        && matches!(values.last().map(String::as_str), Some("--help" | "-h"))
    {
        return Ok(Arguments::Help(Some(command.to_owned())));
    }
    if matches!(command, "version" | "--version" | "-V") {
        return if values.len() == 1 {
            Ok(Arguments::Version)
        } else {
            Err("version does not accept arguments".into())
        };
    }
    if command == "recovery" {
        return parse_recovery_args(&values);
    }
    if command == "session" && values.get(1).map(String::as_str) == Some("export") {
        return parse_session_export(&values[2..]);
    }
    if command == "device" {
        let mut rest = values[1..].iter().map(String::as_str).collect::<Vec<_>>();
        let json = rest.last() == Some(&"--json");
        if json {
            rest.pop();
        }
        let action = match rest.as_slice() {
            ["show"] => DeviceAction::Show,
            ["list"] => DeviceAction::List,
            ["forget", fingerprint] => DeviceAction::Forget((*fingerprint).to_owned()),
            ["pair", options @ ..] if !json => parse_pair_options(options)?,
            ["serve"] if !json => DeviceAction::Serve(argentum_cli::remote_server::SESSION_PORT),
            ["serve", "--port", port] if !json => DeviceAction::Serve(
                port.parse()
                    .map_err(|_| "--port takes a port number".to_owned())?,
            ),
            ["connect", address] if !json => DeviceAction::Connect(if address.contains(':') {
                (*address).to_owned()
            } else {
                format!("{address}:{}", argentum_cli::remote_server::SESSION_PORT)
            }),
            _ => return Err(
                "Usage: argentum device show|list [--json], argentum device forget FINGERPRINT, argentum device pair --listen [PORT]|--connect HOST:PORT [--name NAME], argentum device serve [--port PORT], or argentum device connect HOST[:PORT]"
                    .into(),
            ),
        };
        return Ok(Arguments::Device { action, json });
    }
    if command == "accounting" {
        return parse_accounting_args(&values);
    }
    if command == "local" {
        return argentum_cli::local_setup::parse_local_args(&values[1..])
            .map(|command| Arguments::Local { command });
    }
    // Never discover normal workspace/configuration/credentials for this fixture.
    if command == "terminal-diagnostic" {
        return if values.len() == 4 && values[1] == "--synthetic" && values[2] == "--output" {
            Ok(Arguments::TerminalDiagnostic {
                output: PathBuf::from(&values[3]),
            })
        } else {
            Err("Usage: argentum terminal-diagnostic --synthetic --output ABSOLUTE_NEW_FILE; synthetic text only, F10 stops, 90 second limit, no providers or credentials".into())
        };
    }
    // Isolation is selected before normal workspace or credential discovery.
    let mut options = if values.iter().any(|value| value == "--isolated") {
        let mut isolated = CommonOptions::isolated();
        if matches!(command, "chat" | "setup" | "local-chat" | "local-text") {
            isolated.non_interactive = false;
        }
        isolated
    } else {
        CommonOptions::default()
    };
    if command == "harness" && values.get(1).map(String::as_str) == Some("hook") {
        let wants_json = values.iter().any(|value| value == "--json");
        let words = values[2..]
            .iter()
            .filter(|value| value.as_str() != "--json")
            .map(String::as_str)
            .collect::<Vec<_>>();
        let action = parse_hook_action(&words)?;
        return Ok(Arguments::Harness {
            options,
            action: HarnessAction::Hook(action),
            json: wants_json,
        });
    }
    let mut json = false;
    let mut probe_local = false;
    let mut final_result = false;
    let mut plan = None;
    let mut prompt = None;
    let mut result_run_id = None;
    let mut skill = None;
    let mut images = Vec::new();
    let mut files = Vec::new();
    let mut answer_schema = None;
    let mut answer_schema_sha256 = None;
    let mut skill_action = None;
    let mut session_action = None;
    let mut session_id = None;
    let mut session_target = None;
    let mut session_plan = None;
    let mut session_title = None;
    let mut session_run: Option<argentum_domain::RunId> = None;
    let mut session_call = None;
    let mut session_tree = Vec::new();
    let mut run_worktree = false;
    let mut session_query = String::new();
    let mut session_filter = SessionArchiveFilter::Active;
    let mut session_limit: u16 = 20;
    let mut session_cursor = None;
    let mut provider_action = None;
    let mut chatgpt_account = None;
    let mut provider_subaction = None;
    let mut credential_yes = false;
    let mut usage_words: Vec<String> = Vec::new();
    let mut usage_key_from_stdin = false;
    let mut provider_id = None;
    let mut provider_label = None;
    let mut provider_kind = None;
    let mut provider_endpoint = None;
    let mut provider_model = None;
    let mut provider_budget_limits = None;
    let mut local_context_tokens = None;
    let mut provider_preset_list = false;
    let mut provider_preset_changes: Vec<(String, String)> = Vec::new();
    let mut deactivate_summary = false;
    let mut compact_percent = None;
    let mut compact_model_percent = None;
    let mut compact_undo = false;
    let mut compact_note = String::new();
    let mut compact_part = argentum_domain::summary_ask::SummaryPart::Older;
    let mut select_saved_provider = false;
    let mut provider_free_only = false;
    let mut goal_action = None;
    let mut goal_limits = None;
    let mut goal_remove_aggregate = false;
    let mut goal_limit_id = None;
    let mut goal_runners = None;
    let mut goal_owner_attestation_required = false;
    let mut goal_attestation_summary = None;
    let mut goal_invocation_iterations = None;
    let mut goal_invocation_seconds = None;
    let mut associated_goal = None;
    let mut goal_objective = None;
    let mut goal_token_budget = None;
    let mut goal_tool_budget = None;
    let mut goal_time_budget_seconds = None;
    let mut workspace_action = None;
    let mut workspace_path = None;
    let mut harness_action = None;
    let mut harness_target = None;
    let mut harness_visibility = None;
    let mut desktop_action = None;
    // The words after `voice` or `learn`.
    let mut words = Vec::new();
    let mut desktop_window = None;
    let mut desktop_steps = None::<String>;
    let mut desktop_hwnd = None;
    let mut desktop_depth = None;
    let mut desktop_output: Option<PathBuf> = None;
    let mut desktop_element = None;
    let mut desktop_text = None;
    let mut desktop_text_mode = None;
    let mut desktop_chords: Vec<String> = Vec::new();
    let mut desktop_confirm = None;
    let mut desktop_dry_run = false;
    let mut changes_action = None;
    let mut changes_subaction = None;
    let mut changes_target = None;
    let mut changes_limit = None;
    let mut changes_cursor = None;
    let mut tool_action = None;
    let mut instruction_directory = String::new();
    let mut import_select: Vec<String> = Vec::new();
    let mut import_all = false;
    let mut permission_action = None;
    let mut permission_target = None;
    let mut verification_action = None;
    let mut verification_target = None;
    let mut index = 1;
    while index < values.len() {
        match values[index].as_str() {
            "--goal-id"
                if command == "goal"
                    && matches!(
                        goal_action.as_deref(),
                        Some("limits" | "criteria" | "attest" | "supervise" | "deliver")
                    ) =>
            {
                if goal_limit_id.is_some() {
                    return Err("--goal-id may be supplied once".into());
                }
                index += 1;
                goal_limit_id = Some(
                    required_value(&values, index, "--goal-id")?
                        .parse::<argentum_domain::GoalId>()
                        .map_err(|_| "--goal-id requires an exact UUID".to_owned())?,
                );
            }
            "--limits" if command == "goal" && goal_action.as_deref() == Some("limits") => {
                if goal_limits.is_some() || goal_remove_aggregate {
                    return Err("--limits may be supplied once".into());
                }
                index += 1;
                let limits = required_value(&values, index, "--limits")?
                    .split(',')
                    .map(str::parse::<u64>)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| "--limits requires nine positive integers".to_owned())?;
                goal_limits = Some(<[u64; 9]>::try_from(limits).map_err(|_| "--limits requires GOAL_TOKENS,REQUESTS,ITERATIONS,TOOLS,SECONDS,RUN_TOKENS,RUN_REQUESTS,RUN_TOOLS,RUN_SECONDS".to_owned())?);
            }
            "--remove-aggregate"
                if command == "goal" && goal_action.as_deref() == Some("limits") =>
            {
                if goal_remove_aggregate || goal_limits.is_some() {
                    return Err(
                        "--remove-aggregate is exclusive with --limits and may be supplied once"
                            .into(),
                    );
                }
                goal_remove_aggregate = true;
            }
            "--runners" if command == "goal" && goal_action.as_deref() == Some("criteria") => {
                if goal_runners.is_some() {
                    return Err("--runners may be supplied once".into());
                }
                index += 1;
                let named = required_value(&values, index, "--runners")?;
                goal_runners = Some(if named == "none" {
                    Vec::new()
                } else {
                    named
                        .split(',')
                        .map(parse_verification_runner)
                        .collect::<Result<Vec<_>, _>>()?
                });
            }
            "--owner-attestation-required"
                if command == "goal" && goal_action.as_deref() == Some("criteria") =>
            {
                goal_owner_attestation_required = true;
            }
            "--summary" if command == "goal" && goal_action.as_deref() == Some("attest") => {
                if goal_attestation_summary.is_some() {
                    return Err("--summary may be supplied once".into());
                }
                index += 1;
                goal_attestation_summary =
                    Some(required_value(&values, index, "--summary")?.to_owned());
            }
            "--iterations"
                if command == "goal"
                    && matches!(goal_action.as_deref(), Some("supervise" | "deliver")) =>
            {
                if goal_invocation_iterations.is_some() {
                    return Err("--iterations may be supplied once".into());
                }
                index += 1;
                goal_invocation_iterations = Some(
                    required_value(&values, index, "--iterations")?
                        .parse::<u32>()
                        .map_err(|_| "--iterations requires a positive integer".to_owned())?,
                );
            }
            "--elapsed-seconds"
                if command == "goal"
                    && matches!(goal_action.as_deref(), Some("supervise" | "deliver")) =>
            {
                if goal_invocation_seconds.is_some() {
                    return Err("--elapsed-seconds may be supplied once".into());
                }
                index += 1;
                goal_invocation_seconds = Some(
                    required_value(&values, index, "--elapsed-seconds")?
                        .parse::<u64>()
                        .map_err(|_| "--elapsed-seconds requires a positive integer".to_owned())?,
                );
            }
            "--deactivate" if command == "compact" => deactivate_summary = true,
            "--undo" if command == "compact" => compact_undo = true,
            "--note" if command == "compact" => {
                index += 1;
                required_value(&values, index, "--note")?.clone_into(&mut compact_note);
            }
            option @ ("--before" | "--from") if command == "compact" => {
                use argentum_domain::summary_ask::SummaryPart;
                if !compact_part.is_older() {
                    return Err("compact takes one of --before and --from".into());
                }
                index += 1;
                let run = required_value(&values, index, option)?
                    .parse::<argentum_domain::RunId>()
                    .map_err(|_| format!("{option} requires the run ID of a message"))?;
                compact_part = if option == "--before" {
                    SummaryPart::Before(run)
                } else {
                    SummaryPart::From(run)
                };
            }
            "--model-at" if command == "compact" => {
                index += 1;
                compact_model_percent = Some(match required_value(&values, index, "--model-at")? {
                    "off" => None,
                    value => Some(parse_compact_percent(value)?),
                });
            }
            "--at" if command == "compact" => {
                index += 1;
                compact_percent = Some(parse_compact_percent(required_value(
                    &values, index, "--at",
                )?)?);
            }
            "--through" if command == "session" && session_action.as_deref() == Some("fork") => {
                if session_run.is_some() {
                    return Err("session fork accepts --through only once".into());
                }
                index += 1;
                session_run = Some(
                    required_value(&values, index, "--through")?
                        .parse()
                        .map_err(|_| "--through requires a valid run ID".to_owned())?,
                );
            }
            "--title" if command == "session" && session_action.as_deref() == Some("fork") => {
                if session_title.is_some() {
                    return Err("session fork accepts --title only once".into());
                }
                index += 1;
                session_title = Some(required_value(&values, index, "--title")?.to_owned());
            }
            "--list"
                if command == "provider" && provider_action.as_deref() == Some("local-preset") =>
            {
                provider_preset_list = true;
            }
            "--preset"
                if command == "provider" && provider_action.as_deref() == Some("local-preset") =>
            {
                index += 1;
                provider_preset_changes.push((
                    "preset".to_owned(),
                    required_value(&values, index, "--preset")?.to_owned(),
                ));
            }
            "--setting"
                if command == "provider" && provider_action.as_deref() == Some("local-preset") =>
            {
                index += 1;
                let raw = required_value(&values, index, "--setting")?;
                let (key, value) = raw
                    .split_once('=')
                    .ok_or("provider preset --setting takes KEY=VALUE")?;
                provider_preset_changes.push((key.to_owned(), value.to_owned()));
            }
            "--size" if command == "provider" && provider_action.as_deref() == Some("context") => {
                if local_context_tokens.is_some() {
                    return Err("provider context accepts --size only once".into());
                }
                index += 1;
                local_context_tokens = Some(
                    argentum_providers::parse_sidecar_context(required_value(
                        &values, index, "--size",
                    )?)
                    .map_err(|e| e.to_string())?,
                );
            }
            "--limits" if command == "provider" && provider_action.as_deref() == Some("budget") => {
                if provider_budget_limits.is_some() {
                    return Err("provider budget accepts --limits only once".into());
                }
                index += 1;
                provider_budget_limits = Some(argentum_cli::parse_model_budget_limits(
                    required_value(&values, index, "--limits")?,
                )?);
            }
            "--select" if command == "import" => {
                index += 1;
                import_select.push(required_value(&values, index, "--select")?.to_owned());
            }
            "--all" if command == "import" => import_all = true,
            "--directory" if command == "instructions" => {
                index += 1;
                instruction_directory = required_value(&values, index, "--directory")?.to_owned();
            }
            "--query" if command == "sessions" => {
                index += 1;
                session_query = required_value(&values, index, "--query")?.to_owned();
            }
            "--limit" if command == "sessions" => {
                index += 1;
                session_limit = required_value(&values, index, "--limit")?
                    .parse()
                    .map_err(|_| "sessions --limit requires an integer from 1 to 100".to_owned())?;
            }
            "--cursor" if command == "sessions" => {
                index += 1;
                session_cursor = Some(required_value(&values, index, "--cursor")?.to_owned());
            }
            "--archived" if command == "sessions" => {
                session_filter = SessionArchiveFilter::Archived
            }
            "--all" if command == "sessions" => session_filter = SessionArchiveFilter::All,
            "--run-id" if command == "changes" && changes_action.as_deref() == Some("page") => {
                if changes_target.is_some() {
                    return Err("--run-id may be supplied once".into());
                }
                index += 1;
                changes_target = Some(required_value(&values, index, "--run-id")?.to_owned());
            }
            "--limit" if command == "changes" && changes_action.as_deref() == Some("page") => {
                if changes_limit.is_some() {
                    return Err("--limit may be supplied once".into());
                }
                index += 1;
                let n = required_value(&values, index, "--limit")?
                    .parse::<usize>()
                    .map_err(|_| "--limit must be an integer from 1 through 128".to_owned())?;
                if !(1..=128).contains(&n) {
                    return Err("--limit must be from 1 through 128".into());
                }
                changes_limit = Some(n);
            }
            "--cursor" if command == "changes" && changes_action.as_deref() == Some("page") => {
                if changes_cursor.is_some() {
                    return Err("--cursor may be supplied once".into());
                }
                index += 1;
                let cursor = required_value(&values, index, "--cursor")?;
                if cursor.len() > MAX_CHANGE_PAGE_CURSOR_BYTES {
                    return Err(format!(
                        "--cursor exceeds {MAX_CHANGE_PAGE_CURSOR_BYTES} bytes"
                    ));
                }
                changes_cursor = Some(cursor.to_owned());
            }
            "--workspace" => {
                index += 1;
                options.workspace = PathBuf::from(required_value(&values, index, "--workspace")?);
            }
            "--database" => {
                index += 1;
                let database = PathBuf::from(required_value(&values, index, "--database")?);
                // A database set up on its own remembers its own workspace.
                if !options.isolated && !values.iter().any(|value| value == "--workspace") {
                    if let Some(workspace) = setup_paths(Some(&database))
                        .ok()
                        .and_then(|paths| paths.load_workspace().ok().flatten())
                    {
                        options.workspace = workspace;
                    }
                }
                options.database = Some(database);
            }
            "--endpoint" => {
                index += 1;
                let value = required_value(&values, index, "--endpoint")?.to_owned();
                if command == "provider" && provider_action.as_deref() == Some("save") {
                    provider_endpoint = Some(value);
                } else {
                    options.endpoint = value;
                }
            }
            "--model" => {
                index += 1;
                let value = required_value(&values, index, "--model")?.to_owned();
                if command == "provider"
                    && matches!(provider_action.as_deref(), Some("save" | "model"))
                {
                    provider_model = Some(value);
                } else {
                    options.model = value;
                }
            }
            "--label" if command == "provider" => {
                index += 1;
                provider_label = Some(required_value(&values, index, "--label")?.to_owned());
            }
            "--kind" if command == "provider" => {
                index += 1;
                provider_kind = Some(parse_provider_kind(required_value(
                    &values, index, "--kind",
                )?)?);
            }
            "--select" if command == "provider" => select_saved_provider = true,
            "--free" if command == "provider" => provider_free_only = true,
            "--prompt" => {
                index += 1;
                prompt = Some(required_value(&values, index, "--prompt")?.to_owned());
            }
            "--skill" if command == "run" => {
                if skill.is_some() {
                    return Err("--skill may be provided only once".into());
                }
                index += 1;
                skill = Some(required_value(&values, index, "--skill")?.to_owned());
            }
            "--image" if command == "run" => {
                index += 1;
                images.push(std::path::PathBuf::from(required_value(
                    &values, index, "--image",
                )?));
            }
            "--file" if command == "run" => {
                index += 1;
                files.push(std::path::PathBuf::from(required_value(
                    &values, index, "--file",
                )?));
            }
            step @ ("--plan" | "--start-work") if command == "run" => {
                if plan.is_some() {
                    return Err("--plan and --start-work are one choice".into());
                }
                plan = Some(if step == "--plan" {
                    PlanStep::First
                } else {
                    PlanStep::Start
                });
            }
            "--worktree" if command == "run" => run_worktree = true,
            "--final-result" if command == "run" => {
                if final_result {
                    return Err("--final-result may be supplied only once".into());
                }
                final_result = true;
            }
            "--answer-schema" if command == "run" => {
                if answer_schema.is_some() {
                    return Err("--answer-schema may be supplied only once".into());
                }
                index += 1;
                answer_schema = Some(required_value(&values, index, "--answer-schema")?.to_owned());
            }
            "--answer-schema-sha256" if command == "run" => {
                if answer_schema_sha256.is_some() {
                    return Err("--answer-schema-sha256 may be supplied only once".into());
                }
                index += 1;
                let value = required_value(&values, index, "--answer-schema-sha256")?;
                if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(
                        "--answer-schema-sha256 requires exactly 64 hexadecimal characters".into(),
                    );
                }
                answer_schema_sha256 =
                    Some(argentum_domain::Sha256Digest(value.to_ascii_lowercase()));
            }
            "--goal" if matches!(command, "run" | "compact") => {
                index += 1;
                associated_goal = Some(
                    required_value(&values, index, "--goal")?
                        .parse::<argentum_domain::GoalId>()
                        .map_err(|_| "--goal requires an exact goal UUID".to_owned())?,
                );
            }
            "--objective" if command == "goal" => {
                index += 1;
                goal_objective = Some(required_value(&values, index, "--objective")?.to_owned());
            }
            "--token-budget" if command == "goal" => {
                index += 1;
                goal_token_budget = Some(parse_u64_option(
                    required_value(&values, index, "--token-budget")?,
                    "--token-budget",
                )?);
            }
            "--tool-budget" if command == "goal" => {
                index += 1;
                goal_tool_budget = Some(parse_u32_option(
                    required_value(&values, index, "--tool-budget")?,
                    "--tool-budget",
                )?);
            }
            "--time-budget" if command == "goal" => {
                index += 1;
                goal_time_budget_seconds = Some(parse_u64_option(
                    required_value(&values, index, "--time-budget")?,
                    "--time-budget",
                )?);
            }
            "--probe-local" if command == "doctor" => {
                if probe_local {
                    return Err("--probe-local may be supplied once".into());
                }
                probe_local = true;
            }
            "--yes" if command == "voice" => words.push("--yes".into()),
            "--yes"
                if command == "provider" && provider_action.as_deref() == Some("credential") =>
            {
                if credential_yes {
                    return Err("--yes may be supplied once".into());
                }
                credential_yes = true;
            }
            "--key-stdin" if command == "usage" => {
                if usage_key_from_stdin {
                    return Err("--key-stdin may be supplied once".into());
                }
                usage_key_from_stdin = true;
            }
            "--json" => json = true,
            "--no-color" => options.no_color = true,
            "--non-interactive" => options.non_interactive = true,
            "--isolated" => {}
            "--jsonl" if command == "serve" => {}
            // `voice set speed -3` has a number there, not an option.
            unknown
                if unknown.starts_with('-')
                    && command != "desktop"
                    && !(command == "voice" && unknown.parse::<i32>().is_ok()) =>
            {
                return Err(format!("unknown option '{unknown}'"));
            }
            value if command == "run" && prompt.is_none() => prompt = Some(value.to_owned()),
            value if matches!(command, "result" | "diagnostics") && result_run_id.is_none() => {
                result_run_id = Some(
                    value
                        .parse()
                        .map_err(|_| format!("{command} requires a valid RUN_ID"))?,
                )
            }
            value if command == "skills" && skill_action.is_none() => {
                skill_action = Some(value.to_owned())
            }
            value
                if command == "skills"
                    && skill_action.as_deref() == Some("inspect")
                    && skill.is_none() =>
            {
                skill = Some(value.to_owned())
            }
            value if command == "session" && session_action.is_none() => {
                session_action = Some(value.to_owned())
            }
            value
                if command == "session"
                    && session_action.as_deref() == Some("select")
                    && session_id.is_none() =>
            {
                session_id = Some(
                    value
                        .parse()
                        .map_err(|_| "session select requires a valid session ID".to_owned())?,
                )
            }
            value if command == "session" && session_action.as_deref() == Some("worktree") => {
                session_tree.push(value.to_owned())
            }
            value
                if command == "session"
                    && matches!(
                        session_action.as_deref(),
                        Some(
                            "inspect"
                                | "work"
                                | "title"
                                | "pin"
                                | "unpin"
                                | "archive"
                                | "unarchive"
                                | "fork"
                                | "back"
                                | "bring-back"
                                | "leave-out"
                                | "include"
                                | "plan"
                                | "recap"
                                | "undo"
                                | "ask"
                        )
                    )
                    && session_target.is_none() =>
            {
                session_target = Some(
                    value
                        .parse()
                        .map_err(|_| "session command requires a valid session ID".to_owned())?,
                )
            }
            value
                if command == "session"
                    && matches!(
                        session_action.as_deref(),
                        Some("back" | "leave-out" | "include")
                    )
                    && session_target.is_some()
                    && session_run.is_none() =>
            {
                session_run = Some(value.parse().map_err(|_| {
                    "the message is named by its run ID; argentum session work SESSION_ID lists them"
                        .to_owned()
                })?);
            }
            value
                if command == "session"
                    && session_action.as_deref() == Some("undo")
                    && session_target.is_some()
                    && session_call.is_none() =>
            {
                session_call = Some(value.parse().map_err(|_| {
                    "the action is named by its call ID; argentum session undo SESSION_ID lists them"
                        .to_owned()
                })?);
            }
            value @ ("on" | "off")
                if command == "session"
                    && session_action.as_deref() == Some("plan")
                    && session_target.is_some()
                    && session_plan.is_none() =>
            {
                session_plan = Some(value == "on");
            }
            value
                if command == "session"
                    && session_action.as_deref() == Some("title")
                    && session_target.is_some()
                    && session_title.is_none() =>
            {
                session_title = Some(value.to_owned())
            }
            value
                if command == "session"
                    && session_action.as_deref() == Some("ask")
                    && session_target.is_some() =>
            {
                // The question, with quotes around it or without them.
                let question = session_title.get_or_insert_with(String::new);
                if !question.is_empty() {
                    question.push(' ');
                }
                question.push_str(value);
            }
            value if command == "usage" => usage_words.push(value.to_owned()),
            value if command == "provider" && provider_action.is_none() => {
                provider_action = Some(value.to_owned())
            }
            value
                if command == "provider"
                    && provider_action.as_deref() == Some("credential")
                    && provider_subaction.is_none() =>
            {
                provider_subaction = Some(value.to_owned())
            }
            value if command == "goal" && goal_action.is_none() => {
                goal_action = Some(value.to_owned())
            }
            value if command == "workspace" && workspace_action.is_none() => {
                workspace_action = Some(value.to_owned())
            }
            value if command == "harness" && harness_action.is_none() => {
                harness_action = Some(value.to_owned())
            }
            value if command == "changes" && changes_action.is_none() => {
                changes_action = Some(value.to_owned())
            }
            value if command == "tool" && tool_action.is_none() => {
                tool_action = Some(value.to_owned())
            }
            "--window" if command == "desktop" => {
                if desktop_window.is_some() {
                    return Err("--window may be supplied once".into());
                }
                index += 1;
                desktop_window = Some(required_value(&values, index, "--window")?.to_owned());
            }
            "--steps" if command == "desktop" => {
                if desktop_steps.is_some() {
                    return Err("--steps may be supplied once".into());
                }
                index += 1;
                desktop_steps = Some(required_value(&values, index, "--steps")?.to_owned());
            }
            "--hwnd" if command == "desktop" => {
                if desktop_hwnd.is_some() {
                    return Err("--hwnd may be supplied once".into());
                }
                index += 1;
                desktop_hwnd = Some(required_value(&values, index, "--hwnd")?.to_owned());
            }
            "--depth" if command == "desktop" => {
                if desktop_depth.is_some() {
                    return Err("--depth may be supplied once".into());
                }
                index += 1;
                let depth = required_value(&values, index, "--depth")?
                    .parse::<u8>()
                    .map_err(|_| "--depth requires an integer from 1 through 8".to_owned())?;
                if !(1..=argentum_domain::desktop::MAX_DESKTOP_DEPTH).contains(&depth) {
                    return Err("--depth must be from 1 through 8".into());
                }
                desktop_depth = Some(depth);
            }
            "--output" if command == "desktop" => {
                if desktop_output.is_some() {
                    return Err("--output may be supplied once".into());
                }
                index += 1;
                desktop_output = Some(PathBuf::from(required_value(&values, index, "--output")?));
            }
            "--element" if command == "desktop" => {
                if desktop_element.is_some() {
                    return Err("--element may be supplied once".into());
                }
                index += 1;
                desktop_element = Some(required_value(&values, index, "--element")?.to_owned());
            }
            "--text" if command == "desktop" => {
                if desktop_text.is_some() {
                    return Err("--text may be supplied once".into());
                }
                index += 1;
                desktop_text = Some(required_value(&values, index, "--text")?.to_owned());
            }
            "--mode" if command == "desktop" => {
                if desktop_text_mode.is_some() {
                    return Err("--mode may be supplied once".into());
                }
                index += 1;
                desktop_text_mode = Some(match required_value(&values, index, "--mode")? {
                    "value" => argentum_domain::desktop::DesktopTextMode::Value,
                    "keys" => argentum_domain::desktop::DesktopTextMode::Keys,
                    _ => return Err("--mode must be 'value' or 'keys'".into()),
                });
            }
            "--chord" if command == "desktop" => {
                if desktop_chords.len() >= usize::from(argentum_domain::desktop::MAX_DESKTOP_KEYS) {
                    return Err("--chord may be supplied at most 8 times".into());
                }
                index += 1;
                desktop_chords.push(required_value(&values, index, "--chord")?.to_owned());
            }
            "--confirm" if command == "desktop" => {
                if desktop_confirm.is_some() {
                    return Err("--confirm may be supplied once".into());
                }
                index += 1;
                desktop_confirm = Some(required_value(&values, index, "--confirm")?.to_owned());
            }
            "--dry-run" if command == "desktop" => {
                if desktop_dry_run {
                    return Err("--dry-run may be supplied once".into());
                }
                desktop_dry_run = true;
            }
            unknown if command == "desktop" && unknown.starts_with('-') => {
                return Err(format!("unknown desktop option '{unknown}'"));
            }
            value if matches!(command, "voice" | "learn" | "page" | "widgets") => {
                words.push(value.to_owned())
            }
            value if command == "desktop" && desktop_action.is_none() => {
                desktop_action = Some(value.to_owned())
            }
            value if command == "permissions" && permission_action.is_none() => {
                permission_action = Some(value.to_owned())
            }
            value
                if command == "permissions"
                    && matches!(permission_action.as_deref(), Some("select" | "revoke"))
                    && permission_target.is_none() =>
            {
                permission_target = Some(value.to_owned())
            }
            value if command == "verification" && verification_action.is_none() => {
                verification_action = Some(value.to_owned())
            }
            value
                if command == "verification"
                    && matches!(verification_action.as_deref(), Some("status" | "approve"))
                    && verification_target.is_none() =>
            {
                verification_target = Some(value.to_owned())
            }
            value
                if command == "changes"
                    && changes_action.as_deref() == Some("recovery")
                    && matches!(value, "retry" | "restore")
                    && changes_subaction.is_none() =>
            {
                changes_subaction = Some(value.to_owned())
            }
            value
                if command == "changes"
                    && matches!(changes_action.as_deref(), Some("list" | "diff" | "restore"))
                    && changes_target.is_none() =>
            {
                changes_target = Some(value.to_owned())
            }
            value
                if command == "changes"
                    && changes_action.as_deref() == Some("recovery")
                    && changes_subaction.is_some()
                    && changes_target.is_none() =>
            {
                changes_target = Some(value.to_owned())
            }
            value
                if command == "workspace"
                    && matches!(workspace_action.as_deref(), Some("set" | "hide" | "show"))
                    && workspace_path.is_none() =>
            {
                workspace_path = Some(PathBuf::from(value))
            }
            value
                if command == "harness"
                    && matches!(
                        harness_action.as_deref(),
                        Some(
                            "profile"
                                | "surface"
                                | "execution"
                                | "capability"
                                | "module-setting"
                                | "trajectory"
                                | "module"
                                | "modules"
                                | "backend"
                        )
                    )
                    && harness_target.is_none() =>
            {
                harness_target = Some(value.to_owned())
            }
            value
                if command == "harness"
                    && matches!(
                        harness_action.as_deref(),
                        Some("surface" | "capability" | "module" | "module-setting")
                    )
                    && harness_target.is_some()
                    && harness_visibility.is_none() =>
            {
                harness_visibility = Some(value.to_owned())
            }
            value
                if command == "goal"
                    && goal_action.as_deref() == Some("set")
                    && goal_objective.is_none() =>
            {
                goal_objective = Some(value.to_owned())
            }
            value
                if command == "provider"
                    && matches!(
                        provider_action.as_deref(),
                        Some(
                            "probe"
                                | "add"
                                | "save"
                                | "remove"
                                | "select"
                                | "models"
                                | "usage"
                                | "model"
                                | "budget"
                                | "context"
                                | "local-preset"
                                | "login"
                                | "login-new"
                                | "logout"
                                | "accounts"
                                | "account"
                        )
                    )
                    && provider_id.is_none() =>
            {
                provider_id = Some(value.to_owned())
            }
            value
                if command == "provider"
                    && provider_action.as_deref() == Some("credential")
                    && matches!(provider_subaction.as_deref(), Some("set" | "clear"))
                    && provider_id.is_none() =>
            {
                provider_id = Some(value.to_owned())
            }
            value
                if command == "provider"
                    && provider_action.as_deref() == Some("account")
                    && provider_id.as_deref() == Some("chatgpt")
                    && chatgpt_account.is_none() =>
            {
                chatgpt_account = Some(value.to_owned());
            }
            value => return Err(format!("unexpected argument '{value}'")),
        }
        index += 1;
    }
    if options.isolated
        && (!options.workspace.is_absolute()
            || !options
                .database
                .as_ref()
                .is_some_and(|path| path.is_absolute())
            || !matches!(
                command,
                "status"
                    | "chat"
                    | "setup"
                    | "local-chat"
                    | "local-text"
                    | "sessions"
                    | "session"
                    | "provider"
                    | "usage"
                    | "harness"
                    | "tool"
                    | "desktop"
                    | "voice"
                    | "learn"
                    | "page"
                    | "widgets"
                    | "doctor"
                    | "instructions"
                    | "context"
                    | "compact"
                    | "verification"
                    | "changes"
                    | "permissions"
                    | "goal"
                    | "run"
                    | "result"
                    | "diagnostics"
                    | "skills"
                    | "serve"
            ))
    {
        return Err("--isolated requires absolute --workspace and --database paths; global workspace changes are unavailable".into());
    }
    match command {
        "import" if prompt.is_some() => Err("import does not accept a prompt".into()),
        "import" => Ok(Arguments::Import {
            options,
            select: import_select,
            all: import_all,
            json,
        }),
        "instructions" if prompt.is_some() => Err("instructions does not accept a prompt".into()),
        "instructions" => Ok(Arguments::Instructions { options, directory: instruction_directory }),
        "context" if prompt.is_some() => Err("context does not accept a prompt".into()),
        "context" => Ok(Arguments::Context { options }),
        "compact" if prompt.is_some() => Err("compact does not accept a prompt".into()),
        "compact" if values.iter().any(|value| matches!(value.as_str(), "--model" | "--endpoint")) => Err("compact uses the saved selected profile; configure/select a profile separately".into()),
        "compact" => {
            let ask = argentum_domain::summary_ask::SummaryAsk::new(&compact_note, compact_part);
            ask.check()?;
            // Everything but a summary with a note is a thing of its own.
            let kinds = [
                deactivate_summary,
                compact_undo,
                compact_percent.is_some(),
                compact_model_percent.is_some(),
                associated_goal.is_some(),
                ask != argentum_domain::summary_ask::SummaryAsk::default(),
            ];
            if kinds.iter().filter(|kind| **kind).count() > 1 {
                return Err("compact does one thing at a time: a summary with --note, --before or --from, or one of --goal, --undo, --deactivate, --at, --model-at".into());
            }
            Ok(Arguments::Compact {
                options,
                deactivate: deactivate_summary,
                goal_id: associated_goal,
                percent: compact_percent,
                model_percent: compact_model_percent,
                undo: compact_undo,
                ask,
            })
        }
        "chat" if prompt.is_some() => Err("chat does not accept a prompt; use 'run'".into()),
        "chat" => Ok(Arguments::Interactive { options }),
        "commands" if prompt.is_some() => Err("commands does not accept a prompt".into()),
        "commands" => Ok(Arguments::Commands { json }),
        "local-chat" | "local-text" if prompt.is_none() => Ok(Arguments::LocalChat { options, text_only: command == "local-text" }),
        "model" | "profile" | "module" | "plugin" | "mcp" | "migrate" | "prompt"
        | "self" | "update" => Ok(Arguments::Unavailable {
            message: format!("{command} is not available in this version of Argentum Genesis"),
        }),
        "doctor" if prompt.is_some() => Err("doctor does not accept a prompt".into()),
        "doctor" => Ok(Arguments::Doctor {
            options,
            json,
            probe_local,
        }),
        "setup" if prompt.is_some() => Err("setup does not accept a prompt".into()),
        "setup" => Ok(Arguments::Setup { options, json }),
        "serve" if json => Err("serve always uses JSONL; remove --json".into()),
        "serve" if prompt.is_some() => Err("serve does not accept a prompt".into()),
        "serve" => Ok(Arguments::Serve(options)),
        "run" if final_result && json => {
            Err("--final-result cannot be combined with --json; it emits one result envelope".into())
        }
        "run" if final_result && (associated_goal.is_some() || skill.is_some()) => {
            Err("--final-result supports ordinary tasks only".into())
        }
        "run" if plan.is_some() && (final_result || associated_goal.is_some()) => {
            Err("--plan and --start-work cannot be combined with --final-result or --goal".into())
        }
        "run"
            if run_worktree
                && (final_result || associated_goal.is_some() || plan == Some(PlanStep::Start)) =>
        {
            Err(
                "--worktree begins a new session and cannot be combined with --final-result, --goal or --start-work"
                    .into(),
            )
        }
        "run" if answer_schema.is_some() && !final_result => {
            Err("--answer-schema requires --final-result".into())
        }
        "run" if answer_schema_sha256.is_some() && answer_schema.is_none() => {
            Err("--answer-schema-sha256 requires --answer-schema".into())
        }
        "run" => Ok(Arguments::Run {
            options,
            prompt: prompt
                .or_else(|| {
                    let carry_out = argentum_domain::session_work::CARRY_OUT_PLAN;
                    (plan == Some(PlanStep::Start)).then(|| carry_out.to_owned())
                })
                .ok_or_else(|| "run requires a prompt".to_owned())?,
            json,
            worktree: run_worktree,
            goal_id: associated_goal,
            skill,
            images,
            files,
            plan,
            final_result,
            answer_schema,
            answer_schema_sha256,
        }),
        "result" if prompt.is_some() => Err("result does not accept a prompt".into()),
        "result" if json => Err("result emits one JSON result envelope; remove --json".into()),
        "result" => Ok(Arguments::Result {
            options,
            run_id: result_run_id.ok_or_else(|| "result requires RUN_ID".to_owned())?,
        }),
        "diagnostics" if prompt.is_some() => Err("diagnostics does not accept a prompt".into()),
        "diagnostics" => Ok(Arguments::Diagnostics {
            options,
            run_id: result_run_id.ok_or_else(|| "diagnostics requires RUN_ID".to_owned())?,
            json,
        }),
        "skills" if prompt.is_some() => Err("skills does not accept a prompt".into()),
        "skills" => match skill_action.as_deref() {
            Some("list") if skill.is_none() => Ok(Arguments::Skills {
                options,
                action: SkillAction::List,
                json,
            }),
            Some("inspect") => Ok(Arguments::Skills {
                options,
                action: SkillAction::Inspect {
                    name: skill.ok_or_else(|| "skills inspect requires NAME".to_owned())?,
                },
                json,
            }),
            _ => Err("skills requires 'list' or 'inspect NAME'".into()),
        },
        "status" if prompt.is_some() => Err("status does not accept a prompt".into()),
        "status" => Ok(Arguments::Status { options, json }),
        "tool" if prompt.is_some() => Err("tool does not accept a prompt".into()),
        "tool" if tool_action.as_deref() == Some("list") => {
            Ok(Arguments::Tools { options, json })
        }
        "tool" => Err("tool requires 'list'".into()),
        "page" => match <[String; 1]>::try_from(words) {
            Ok([address]) => Ok(Arguments::Page {
                options,
                address,
                json,
            }),
            Err(_) => Err("page requires one ADDRESS".into()),
        },
        "widgets" => {
            let words = words.iter().map(String::as_str).collect::<Vec<_>>();
            Ok(Arguments::Widgets {
                options,
                action: widgets_action(&words)?,
                json,
            })
        }
        "learn" => {
            let words = words.iter().map(String::as_str).collect::<Vec<_>>();
            Ok(Arguments::Learn {
                options,
                command: learn_command(&words)?,
                json,
            })
        }
        "voice" => {
            let words = words.iter().map(String::as_str).collect::<Vec<_>>();
            let action = match words[..] {
                ["listen"] => VoiceAction::Listen,
                ["file", path] => VoiceAction::File(path.into()),
                ["say", text] => VoiceAction::Say(text.into()),
                ["list"] => VoiceAction::List,
                ["set", key, value] => VoiceAction::Set(key.into(), value.into()),
                ["install"] => VoiceAction::Install { yes: false },
                ["install", "--yes"] => VoiceAction::Install { yes: true },
                ["remove"] => VoiceAction::Remove,
                _ => {
                    return Err(
                        "voice requires 'listen', 'file WAV_FILE', 'say TEXT', 'list', \
                         'set voice|speed|pitch|every-reply VALUE', 'install' or 'remove'"
                            .into(),
                    )
                }
            };
            Ok(Arguments::Voice {
                options,
                action,
                json,
            })
        }
        "desktop" if prompt.is_some() => Err("desktop does not accept a prompt".into()),
        "desktop" => {
            if !matches!(desktop_action.as_deref(), Some("look" | "run")) {
                reject_desktop_flags(&[
                    ("--window", desktop_window.is_some()),
                    ("--steps", desktop_steps.is_some()),
                ])?;
            }
            let action = match desktop_action.as_deref() {
                Some(name @ ("look" | "run")) => {
                    reject_desktop_flags(&[
                        ("--hwnd", desktop_hwnd.is_some()),
                        ("--depth", desktop_depth.is_some()),
                        ("--output", desktop_output.is_some()),
                        ("--element", desktop_element.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                    ])?;
                    if name == "look" {
                        reject_desktop_flags(&[
                            ("--steps", desktop_steps.is_some()),
                            ("--confirm", desktop_confirm.is_some()),
                            ("--dry-run", desktop_dry_run),
                        ])?;
                        DesktopAction::Look {
                            window: desktop_window,
                        }
                    } else {
                        let window = desktop_window.ok_or_else(|| {
                            "desktop run requires --window with a handle or a title".to_owned()
                        })?;
                        let steps = desktop_steps.ok_or_else(|| {
                            "desktop run requires --steps with a JSON file or a JSON list".to_owned()
                        })?;
                        if !desktop_dry_run && desktop_confirm.as_deref() != Some(window.as_str()) {
                            return Err("--confirm must exactly match --window".into());
                        }
                        DesktopAction::Run {
                            window,
                            steps: read_desktop_steps(&steps)?,
                            dry_run: desktop_dry_run,
                        }
                    }
                }
                Some("status") => {
                    reject_desktop_flags(&[
                        ("--hwnd", desktop_hwnd.is_some()),
                        ("--depth", desktop_depth.is_some()),
                        ("--output", desktop_output.is_some()),
                        ("--element", desktop_element.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                        ("--confirm", desktop_confirm.is_some()),
                        ("--dry-run", desktop_dry_run),
                    ])?;
                    DesktopAction::Status
                }
                Some("list") => {
                    reject_desktop_flags(&[
                        ("--hwnd", desktop_hwnd.is_some()),
                        ("--depth", desktop_depth.is_some()),
                        ("--output", desktop_output.is_some()),
                        ("--element", desktop_element.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                        ("--confirm", desktop_confirm.is_some()),
                        ("--dry-run", desktop_dry_run),
                    ])?;
                    DesktopAction::List
                }
                Some("inspect") => {
                    let hwnd = desktop_hwnd
                        .ok_or_else(|| "desktop inspect requires --hwnd <0x...>".to_owned())?;
                    reject_desktop_flags(&[
                        ("--output", desktop_output.is_some()),
                        ("--element", desktop_element.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                        ("--confirm", desktop_confirm.is_some()),
                        ("--dry-run", desktop_dry_run),
                    ])?;
                    DesktopAction::Inspect {
                        hwnd,
                        depth: desktop_depth.unwrap_or(4),
                    }
                }
                Some("screenshot") => {
                    let hwnd = desktop_hwnd.ok_or_else(|| {
                        "desktop screenshot requires --hwnd <0x...>".to_owned()
                    })?;
                    let output = desktop_output
                        .ok_or_else(|| "desktop screenshot requires --output FILE".to_owned())?;
                    if !output.is_absolute() {
                        return Err("--output requires an absolute file path".into());
                    }
                    reject_desktop_flags(&[
                        ("--depth", desktop_depth.is_some()),
                        ("--element", desktop_element.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                        ("--confirm", desktop_confirm.is_some()),
                        ("--dry-run", desktop_dry_run),
                    ])?;
                    DesktopAction::Screenshot { hwnd, output }
                }
                Some("invoke") => {
                    let (hwnd, element, confirm) =
                        desktop_mutation_arguments(&desktop_hwnd, &desktop_element, &desktop_confirm)?;
                    reject_desktop_flags(&[
                        ("--output", desktop_output.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                    ])?;
                    if !confirm.eq_ignore_ascii_case(&hwnd) {
                        return Err("--confirm must exactly match --hwnd".into());
                    }
                    DesktopAction::Invoke {
                        hwnd,
                        element,
                        confirm,
                        depth: desktop_depth.unwrap_or(4),
                        dry_run: desktop_dry_run,
                    }
                }
                Some("type") => {
                    let (hwnd, element, confirm) =
                        desktop_mutation_arguments(&desktop_hwnd, &desktop_element, &desktop_confirm)?;
                    let text = desktop_text
                        .ok_or_else(|| "desktop type requires --text".to_owned())?;
                    if text.is_empty() {
                        return Err("--text must not be empty".into());
                    }
                    reject_desktop_flags(&[
                        ("--output", desktop_output.is_some()),
                        ("--chord", !desktop_chords.is_empty()),
                    ])?;
                    if !confirm.eq_ignore_ascii_case(&hwnd) {
                        return Err("--confirm must exactly match --hwnd".into());
                    }
                    DesktopAction::Type {
                        hwnd,
                        element,
                        text,
                        mode: desktop_text_mode
                            .unwrap_or(argentum_domain::desktop::DesktopTextMode::Value),
                        confirm,
                        depth: desktop_depth.unwrap_or(4),
                        dry_run: desktop_dry_run,
                    }
                }
                Some("keys") => {
                    let (hwnd, element, confirm) =
                        desktop_mutation_arguments(&desktop_hwnd, &desktop_element, &desktop_confirm)?;
                    if desktop_chords.is_empty() {
                        return Err("desktop keys requires at least one --chord".into());
                    }
                    reject_desktop_flags(&[
                        ("--output", desktop_output.is_some()),
                        ("--text", desktop_text.is_some()),
                        ("--mode", desktop_text_mode.is_some()),
                    ])?;
                    if !confirm.eq_ignore_ascii_case(&hwnd) {
                        return Err("--confirm must exactly match --hwnd".into());
                    }
                    DesktopAction::Keys {
                        hwnd,
                        element,
                        chords: desktop_chords,
                        confirm,
                        depth: desktop_depth.unwrap_or(4),
                        dry_run: desktop_dry_run,
                    }
                }
                Some(other) => return Err(format!("unknown desktop action '{other}'")),
                None => {
                    return Err(
                        "desktop requires 'status', 'list', 'inspect', 'screenshot', 'invoke', 'type', 'keys', 'look', or 'run'"
                            .into(),
                    )
                }
            };
            Ok(Arguments::Desktop {
                options,
                action,
                json,
            })
        }
        "permissions" if prompt.is_some() => {
            Err("permissions does not accept a prompt".into())
        }
        "permissions" => {
            let action = match permission_action.as_deref() {
                Some("list") if permission_target.is_none() => PermissionAction::List,
                Some("select") => PermissionAction::Select {
                    profile_id: permission_target
                        .ok_or_else(|| "permissions select requires PROFILE_ID".to_owned())?,
                },
                Some("grants") if permission_target.is_none() => PermissionAction::Grants,
                Some("allowed") if permission_target.is_none() => PermissionAction::Allowed,
                Some("revoke") => PermissionAction::Revoke {
                    grant_id: permission_target
                        .ok_or_else(|| "permissions revoke requires GRANT_ID".to_owned())?
                        .parse()
                        .map_err(|_| "permissions revoke requires a valid GRANT_ID".to_owned())?,
                },
                _ => {
                    return Err(
                        "permissions requires 'list', 'select PROFILE_ID', 'allowed', 'grants', or 'revoke ID'"
                            .into(),
                    )
                }
            };
            Ok(Arguments::Permissions {
                options,
                action,
                json,
            })
        }
        "verification" if prompt.is_some() => {
            Err("verification does not accept a prompt".into())
        }
        "verification" => {
            let action = match verification_action.as_deref() {
                Some("list") if verification_target.is_none() => VerificationAction::List,
                Some("inspect") if verification_target.is_none() => VerificationAction::Inspect,
                Some("approve") => VerificationAction::Approve {
                    runner: parse_verification_runner(
                        verification_target
                            .ok_or_else(|| "verification approve requires RUNNER".to_owned())?
                            .as_str(),
                    )?,
                },
                Some("status") => VerificationAction::Status {
                    run_id: verification_target
                        .map(|value| {
                            value.parse().map_err(|_| {
                                "verification status requires a valid RUN_ID".to_owned()
                            })
                        })
                        .transpose()?,
                },
                _ => return Err("verification requires 'list', 'inspect', 'approve RUNNER', or 'status [RUN_ID]'".into()),
            };
            Ok(Arguments::Verification {
                options,
                action,
                json,
            })
        }
        "usage" if prompt.is_some() => Err("usage does not accept a prompt".into()),
        "usage" => {
            let words = usage_words.iter().map(String::as_str).collect::<Vec<_>>();
            let action = match words.as_slice() {
                ["source", "list"] if !usage_key_from_stdin => UsageSourceAction::List,
                ["source", "add", label, url] => UsageSourceAction::Add {
                    label: (*label).to_owned(),
                    url: (*url).to_owned(),
                    key_from_stdin: usage_key_from_stdin,
                },
                ["source", "remove", target] if !usage_key_from_stdin => {
                    UsageSourceAction::Remove {
                        target: (*target).to_owned(),
                    }
                }
                _ => {
                    return Err("usage requires 'source list', 'source add LABEL URL [--key-stdin]' or 'source remove ID_OR_LABEL'".into())
                }
            };
            Ok(Arguments::UsageSource {
                options,
                action,
                json,
            })
        }
        "provider" if prompt.is_some() => Err("provider does not accept a prompt".into()),
        "provider"
            if provider_free_only && !matches!(provider_action.as_deref(), Some("models" | "refresh")) =>
        {
            Err("--free applies only to provider models".into())
        }
        "provider" => match provider_action.as_deref() {
            Some(action @ ("login" | "login-new" | "logout" | "accounts" | "account")) => {
                if provider_id.as_deref()!=Some("chatgpt") || json || values.iter().any(|value|matches!(value.as_str(),"--endpoint"|"--model"|"--label"|"--kind"|"--select"|"--limits")) || provider_model.is_some() || provider_endpoint.is_some() || provider_kind.is_some() || select_saved_provider {
                    return Err("ChatGPT account commands require chatgpt; no credential or endpoint arguments are accepted".into());
                }
                if action=="account" && chatgpt_account.is_none(){return Err("provider account chatgpt requires a saved account ID from provider accounts chatgpt".into());}
                Ok(Arguments::ChatGptAuth{options,action:action.into(),account:chatgpt_account})
            },
            Some("local-preset") => {
                if provider_id.as_deref() != Some("llama-cpp") {
                    return Err("provider preset requires llama-cpp".into());
                }
                if provider_preset_list && !provider_preset_changes.is_empty() {
                    return Err("provider preset --list cannot be combined with --preset or --setting".into());
                }
                Ok(Arguments::ProviderPreset {
                    options,
                    profile_id: provider_id.unwrap(),
                    list: provider_preset_list,
                    changes: provider_preset_changes,
                })
            }
            Some("context") => {
                if provider_id.as_deref()!=Some("llama-cpp") || values.iter().any(|v|matches!(v.as_str(),"--model"|"--endpoint"|"--label"|"--kind"|"--select")) {
                    return Err("provider context requires llama-cpp and changes only its context setting".into());
                }
                Ok(Arguments::ProviderContext{options,profile_id:provider_id.unwrap(),context_tokens:local_context_tokens})
            }
            Some("budget") if values.iter().any(|value| matches!(value.as_str(), "--model" | "--endpoint" | "--label" | "--kind" | "--select")) => Err("provider budget changes limits only; save or select the profile separately".into()),
            Some("budget") => Ok(Arguments::ProviderBudget {
                options,
                profile_id: provider_id.ok_or("provider budget requires PROFILE_ID")?,
                limits: provider_budget_limits.ok_or("provider budget requires --limits TOTAL,INPUT,MAX_OUTPUT,REQUESTED_OUTPUT,UNCERTAINTY")?,
            }),
            Some("probe") => Ok(Arguments::ProviderProbe {
                options,
                provider_id: provider_id
                    .unwrap_or_else(|| argentum_cli::DEFAULT_PROVIDER_ID.to_owned()),
                json,
            }),
            Some("list") if provider_id.is_none() => Ok(Arguments::ProviderList { options, json }),
            Some("presets") if provider_id.is_none() => {
                if values.iter().any(|value| {
                    matches!(
                        value.as_str(),
                        "--endpoint" | "--model" | "--label" | "--kind" | "--select" | "--limits"
                    )
                }) {
                    return Err("provider presets accepts only --json".into());
                }
                Ok(Arguments::ProviderPresets { json })
            }
            Some("add") => {
                let preset_id = provider_id.ok_or(
                    "provider add requires a preset id; run 'argentum provider presets'",
                )?;
                if values
                    .iter()
                    .any(|value| matches!(value.as_str(), "--endpoint" | "--model"))
                    || provider_label.is_some()
                    || provider_kind.is_some()
                    || provider_endpoint.is_some()
                    || provider_model.is_some()
                    || select_saved_provider
                {
                    return Err("provider add uses the catalog defaults; use provider save for custom configuration".into());
                }
                let Some(preset) = argentum_providers::provider_preset(&preset_id) else {
                    return Err(format!(
                        "unknown provider preset '{preset_id}'; run 'argentum provider presets'"
                    ));
                };
                if !preset.supported {
                    return Err(format!(
                        "provider preset '{preset_id}' is unsupported: {}",
                        preset.notes
                    ));
                }
                if preset.default_endpoint.is_none() {
                    return Err(format!(
                        "provider preset '{preset_id}' requires an explicit endpoint; use provider save"
                    ));
                }
                Ok(Arguments::ProviderAdd { options, preset_id, json })
            }
            Some("save") => Ok(Arguments::ProviderSave {
                options,
                profile: argentum_domain::ProviderProfile {
                    id: provider_id
                        .ok_or_else(|| "provider save requires PROFILE_ID".to_owned())?,
                    label: provider_label
                        .ok_or_else(|| "provider save requires --label".to_owned())?,
                    kind: provider_kind
                        .ok_or_else(|| "provider save requires --kind".to_owned())?,
                    endpoint: provider_endpoint
                        .ok_or_else(|| "provider save requires --endpoint".to_owned())?,
                    model: provider_model
                        .ok_or_else(|| "provider save requires --model".to_owned())?,
                    selected: select_saved_provider,
                },
                json,
            }),
            Some("remove") => Ok(Arguments::ProviderRemove {
                options,
                provider_id: provider_id
                    .ok_or_else(|| "provider remove requires PROFILE_ID".to_owned())?,
                json,
            }),
            Some("select") => Ok(Arguments::ProviderSelect {
                options,
                provider_id: provider_id
                    .ok_or_else(|| "provider select requires PROFILE_ID".to_owned())?,
                json,
            }),
            // `refresh` is the name the app's Refresh button uses. The CLI keeps no
            // model cache, so both forms ask the provider now.
            Some("models" | "refresh") => Ok(Arguments::ProviderModels {
                options,
                provider_id: provider_id
                    .ok_or_else(|| "provider models requires PROFILE_ID".to_owned())?,
                json,
                free_only: provider_free_only,
            }),
            // Without a profile it shows the custom usage sources only.
            Some("usage") => Ok(Arguments::ProviderUsage {
                options,
                provider_id,
                json,
            }),
            Some("model") => Ok(Arguments::ProviderModelSelect {
                options,
                provider_id: provider_id
                    .ok_or_else(|| "provider model requires PROFILE_ID".to_owned())?,
                model: provider_model
                    .ok_or_else(|| "provider model requires --model".to_owned())?,
                json,
            }),
            Some("credential") => match provider_subaction.as_deref() {
                Some("set") if credential_yes => {
                    Err("--yes is accepted only by provider credential clear".into())
                }
                Some("set") => Ok(Arguments::ProviderCredential {
                    options,
                    provider_id: provider_id
                        .ok_or_else(|| "provider credential set requires PROFILE_ID".to_owned())?,
                    action: ProviderCredentialAction::Set,
                    json,
                }),
                Some("clear") => Ok(Arguments::ProviderCredential {
                    options,
                    provider_id: provider_id.ok_or_else(|| {
                        "provider credential clear requires PROFILE_ID".to_owned()
                    })?,
                    action: ProviderCredentialAction::Clear { yes: credential_yes },
                    json,
                }),
                _ => Err("provider credential requires 'set PROFILE_ID' or 'clear PROFILE_ID'".into()),
            },
            _ => Err(
                "provider requires 'presets', 'list', 'add', 'save', 'select', 'models', 'model', 'budget', 'context', 'credential', 'probe', 'login', 'login-new', 'logout', 'accounts', or 'account'".into(),
            ),
        },
        "sessions" if prompt.is_some() => Err("sessions does not accept a prompt".into()),
        "sessions" => Ok(Arguments::Sessions {
            options,
            query: session_query,
            filter: session_filter,
            limit: session_limit,
            cursor: session_cursor,
            json,
        }),
        "session" if session_action.as_deref() == Some("worktree") => {
            Ok(Arguments::SessionWorktree {
                options,
                action: TreeAction::parse(&session_tree)?,
                json,
            })
        }
        "session" if session_action.as_deref() != Some("select") => {
            let target = session_target
                .ok_or_else(|| "session requires a session action and SESSION_ID".to_owned())?;
            if session_action.as_deref() == Some("ask") {
                return Ok(Arguments::SessionAsk {
                    options,
                    session_id: target,
                    question: session_title
                        .filter(|question| !question.trim().is_empty())
                        .ok_or_else(|| {
                            "session ask requires SESSION_ID and a question".to_owned()
                        })?,
                    json,
                });
            }
            if session_action.as_deref() == Some("undo") && session_title.is_none() {
                return Ok(Arguments::SessionUndo {
                    options,
                    session_id: target,
                    call_id: session_call,
                    json,
                });
            }
            if session_action.as_deref() == Some("recap") && session_title.is_none() {
                return Ok(Arguments::SessionRecap {
                    options,
                    session_id: target,
                    json,
                });
            }
            if session_action.as_deref() == Some("fork") {
                return Ok(Arguments::SessionFork {
                    options,
                    source_session_id: target,
                    title: session_title.ok_or_else(|| {
                        "session fork requires SOURCE_SESSION_ID --title TITLE".to_owned()
                    })?,
                    through: session_run,
                    json,
                });
            }
            let action = match session_action.as_deref() {
                Some("inspect") if session_title.is_none() => SessionAction::Inspect {
                    session_id: target,
                },
                Some("work") if session_title.is_none() => SessionAction::Work {
                    session_id: target,
                },
                Some("title") => SessionAction::Title {
                    session_id: target,
                    title: session_title.ok_or_else(|| {
                        "session title requires SESSION_ID and TITLE".to_owned()
                    })?,
                },
                Some("pin") if session_title.is_none() => SessionAction::Pin {
                    session_id: target,
                    pinned: true,
                },
                Some("unpin") if session_title.is_none() => SessionAction::Pin {
                    session_id: target,
                    pinned: false,
                },
                Some("archive") if session_title.is_none() => SessionAction::Archive {
                    session_id: target,
                    archived: true,
                },
                Some("unarchive") if session_title.is_none() => SessionAction::Archive {
                    session_id: target,
                    archived: false,
                },
                Some(action @ ("back" | "leave-out" | "include")) if session_title.is_none() => {
                    let run_id = session_run
                        .ok_or_else(|| format!("session {action} requires SESSION_ID and RUN_ID"))?;
                    match action {
                        "back" => SessionAction::Back {
                            session_id: target,
                            run_id,
                        },
                        action => SessionAction::FromModel {
                            session_id: target,
                            run_id,
                            left_out: action == "leave-out",
                        },
                    }
                }
                Some("plan") if session_title.is_none() => SessionAction::PlanFirst {
                    session_id: target,
                    on: session_plan
                        .ok_or_else(|| "session plan requires SESSION_ID and on or off".to_owned())?,
                },
                Some("bring-back") if session_title.is_none() => SessionAction::BringBack {
                    session_id: target,
                },
                _ => return Err("session requires 'select ID', 'inspect ID', 'work ID', 'title ID TITLE', 'pin ID', 'unpin ID', 'archive ID', 'unarchive ID', 'back ID RUN_ID', 'bring-back ID', 'leave-out ID RUN_ID', 'include ID RUN_ID', 'plan ID on|off', 'recap ID', 'undo ID [CALL_ID]', 'ask ID QUESTION', or 'fork ID --title TITLE'".into()),
            };
            Ok(Arguments::SessionOrganize { options, action, json })
        }
        "session" => Ok(Arguments::SessionSelect {
            options,
            session_id: session_id
                .ok_or_else(|| "session select requires a session ID".to_owned())?,
            json,
        }),
        "goal" if prompt.is_some() => Err("goal does not accept a prompt".into()),
        "goal" => match goal_action.as_deref() {
            Some("limits") if goal_objective.is_none() && goal_token_budget.is_none() && goal_tool_budget.is_none() && goal_time_budget_seconds.is_none() && goal_runners.is_none() && goal_attestation_summary.is_none() && goal_invocation_iterations.is_none() && goal_invocation_seconds.is_none() && !goal_owner_attestation_required => {
                if goal_limits.is_none() && !goal_remove_aggregate { return Err("goal limits requires --limits or --remove-aggregate".into()); }
                Ok(Arguments::Goal { options, action: GoalAction::Limits { goal_id: goal_limit_id.ok_or_else(|| "goal limits requires --goal-id".to_owned())?, limits: goal_limits }, json })
            },
            Some("criteria")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none()
                    && goal_limits.is_none()
                    && goal_attestation_summary.is_none()
                    && goal_invocation_iterations.is_none()
                    && goal_invocation_seconds.is_none() =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Criteria {
                        goal_id: goal_limit_id
                            .ok_or_else(|| "goal criteria requires --goal-id".to_owned())?,
                        runners: goal_runners
                            .ok_or_else(|| "goal criteria requires --runners".to_owned())?,
                        owner_attestation_required: goal_owner_attestation_required,
                    },
                    json,
                })
            }
            Some("attest")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none()
                    && goal_limits.is_none()
                    && goal_runners.is_none()
                    && goal_invocation_iterations.is_none()
                    && goal_invocation_seconds.is_none()
                    && !goal_owner_attestation_required =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Attest {
                        goal_id: goal_limit_id
                            .ok_or_else(|| "goal attest requires --goal-id".to_owned())?,
                        summary: goal_attestation_summary
                            .ok_or_else(|| "goal attest requires --summary".to_owned())?,
                    },
                    json,
                })
            }
            Some(mode @ ("supervise" | "deliver"))
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none()
                    && goal_limits.is_none()
                    && goal_runners.is_none()
                    && goal_attestation_summary.is_none()
                    && !goal_owner_attestation_required =>
            {
                let goal_id = goal_limit_id.ok_or_else(|| format!("goal {mode} requires --goal-id"))?;
                let iteration_limit = goal_invocation_iterations.ok_or_else(|| format!("goal {mode} requires --iterations"))?;
                let elapsed_seconds = goal_invocation_seconds.ok_or_else(|| format!("goal {mode} requires --elapsed-seconds"))?;
                Ok(Arguments::Goal {
                    options,
                    action: if mode == "deliver" { GoalAction::Deliver { goal_id, iteration_limit, elapsed_seconds } } else { GoalAction::Supervise { goal_id, iteration_limit, elapsed_seconds } },
                    json,
                })
            }
            Some("status")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none()
                    && goal_limits.is_none()
                    && goal_limit_id.is_none()
                    && goal_runners.is_none()
                    && goal_attestation_summary.is_none()
                    && goal_invocation_iterations.is_none()
                    && goal_invocation_seconds.is_none()
                    && !goal_owner_attestation_required =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Status,
                    json,
                })
            }
            Some("set") => Ok(Arguments::Goal {
                options,
                action: GoalAction::Set {
                    objective: goal_objective
                        .ok_or_else(|| "goal set requires an objective".to_owned())?,
                    token_budget: goal_token_budget,
                    tool_budget: goal_tool_budget,
                    time_budget_seconds: goal_time_budget_seconds,
                },
                json,
            }),
            Some("pause")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none() =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Pause,
                    json,
                })
            }
            Some("resume")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none() =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Resume,
                    json,
                })
            }
            Some("clear")
                if goal_objective.is_none()
                    && goal_token_budget.is_none()
                    && goal_tool_budget.is_none()
                    && goal_time_budget_seconds.is_none() =>
            {
                Ok(Arguments::Goal {
                    options,
                    action: GoalAction::Clear,
                    json,
                })
            }
            _ => {
                Err("goal requires 'status', 'set OBJECTIVE', 'limits', 'criteria', 'attest', 'supervise', 'deliver', 'pause', 'resume', or 'clear'".into())
            }
        },
        "workspace" if prompt.is_some() => Err("workspace does not accept a prompt".into()),
        "workspace" => match workspace_action.as_deref() {
            Some("status") if workspace_path.is_none() => Ok(Arguments::Workspace {
                action: WorkspaceAction::Status,
                database: options.database,
                json,
            }),
            Some("set") => Ok(Arguments::Workspace {
                action: WorkspaceAction::Set {
                    path: workspace_path
                        .ok_or_else(|| "workspace set requires PATH".to_owned())?,
                },
                database: options.database,
                json,
            }),
            Some("list") if workspace_path.is_none() => Ok(Arguments::Workspace {
                action: WorkspaceAction::List,
                database: options.database,
                json,
            }),
            Some(action @ ("hide" | "show")) => Ok(Arguments::Workspace {
                action: WorkspaceAction::Listed {
                    path: workspace_path
                        .ok_or_else(|| format!("workspace {action} requires PATH"))?,
                    listed: action == "show",
                },
                database: options.database,
                json,
            }),
            _ => Err(
                "workspace requires 'status', 'set PATH', 'list', 'hide PATH' or 'show PATH'"
                    .into(),
            ),
        },
        "harness" if prompt.is_some() => Err("harness does not accept a prompt".into()),
        "harness" => match harness_action.as_deref() {
            Some("backend") if harness_visibility.is_none() => {
                let enabled = match harness_target.as_deref() { Some("enable") => true, Some("disable") => false, _ => return Err("harness backend requires enable|disable".into()) };
                Ok(Arguments::Harness { options, action: HarnessAction::SetBackend { enabled }, json })
            }
            Some("modules") if harness_visibility.is_none() => Ok(Arguments::Harness {
                options,
                action: HarnessAction::Modules {
                    query: harness_target.unwrap_or_default(),
                },
                json,
            }),
            Some("module") => {
                let module_id = harness_target.ok_or("harness module requires MODULE_ID")?;
                let action = match harness_visibility.as_deref() {
                    Some("install") => argentum_domain::ModuleAction::Install,
                    Some("enable") => argentum_domain::ModuleAction::Enable,
                    Some("disable") => argentum_domain::ModuleAction::Disable,
                    Some("remove") => argentum_domain::ModuleAction::Remove,
                    _ => return Err("harness module requires install|enable|disable|remove".into()),
                };
                Ok(Arguments::Harness { options, action: HarnessAction::SetModule { module_id, action }, json })
            }
            Some("code-servers") if harness_target.is_none() && harness_visibility.is_none() => {
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::CodeServers,
                    json,
                })
            }
            Some("status") if harness_target.is_none() && harness_visibility.is_none() => {
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::Status,
                    json,
                })
            }
            Some("profile") if harness_visibility.is_none() => Ok(Arguments::Harness {
                options,
                action: HarnessAction::SelectProfile {
                    profile_id: harness_target
                        .ok_or_else(|| "harness profile requires PROFILE_ID".to_owned())?,
                },
                json,
            }),
            Some("surface") => {
                let surface = parse_surface_id(
                    harness_target
                        .as_deref()
                        .ok_or_else(|| "harness surface requires SURFACE".to_owned())?,
                )?;
                let visible = match harness_visibility.as_deref() {
                    Some("show") => true,
                    Some("hide") => false,
                    _ => {
                        return Err(
                            "harness surface requires 'show' or 'hide' after SURFACE".into(),
                        )
                    }
                };
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::SetSurface { surface, visible },
                    json,
                })
            }
            Some("execution") if harness_visibility.is_none() => Ok(Arguments::Harness {
                options,
                action: HarnessAction::SelectExecutionProfile {
                    profile_id: harness_target
                        .ok_or_else(|| "harness execution requires PROFILE_ID".to_owned())?,
                },
                json,
            }),
            Some("capability") => {
                let capability_id = harness_target
                    .ok_or_else(|| "harness capability requires CAPABILITY_ID".to_owned())?;
                let enabled = match harness_visibility.as_deref() {
                    Some("enable") => true,
                    Some("disable") => false,
                    _ => {
                        return Err(
                            "harness capability requires 'enable' or 'disable' after CAPABILITY_ID"
                                .into(),
                        )
                    }
                };
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::SetCapability {
                        capability_id,
                        enabled,
                    },
                    json,
                })
            }
            Some("module-setting") => {
                let module_id = harness_target
                    .ok_or_else(|| "harness module-setting requires MODULE_ID".to_owned())?;
                let (key, value) = harness_visibility
                    .as_deref()
                    .and_then(|pair| pair.split_once('='))
                    .ok_or_else(|| {
                        "harness module-setting requires KEY=VALUE after MODULE_ID".to_owned()
                    })?;
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::SetModuleSetting {
                        module_id,
                        key: key.trim().to_owned(),
                        value: value.to_owned(),
                    },
                    json,
                })
            }
            Some("trajectory") if harness_visibility.is_none() => {
                let session_id = harness_target
                    .map(|value| {
                        value
                            .parse()
                            .map_err(|_| "harness trajectory requires a valid SESSION_ID".to_owned())
                    })
                    .transpose()?;
                Ok(Arguments::Harness {
                    options,
                    action: HarnessAction::Trajectory { session_id },
                    json,
                })
            }
            _ => Err("harness requires 'status', 'modules [SEARCH]', 'profile PROFILE_ID', 'surface SURFACE show|hide', 'execution PROFILE_ID', 'capability CAPABILITY_ID enable|disable', 'backend enable|disable', 'module MODULE_ID install|enable|disable|remove', or 'trajectory [SESSION_ID]'".into()),
        },
        "changes" if prompt.is_some() => Err("changes does not accept a prompt".into()),
        "changes" => {
            let parse_target = |label: &str| {
                changes_target
                    .as_deref()
                    .ok_or_else(|| format!("changes {label} requires an identifier"))?
                    .parse()
                    .map_err(|_| format!("changes {label} requires a valid identifier"))
            };
            let action = match (changes_action.as_deref(), changes_subaction.as_deref()) {
                (Some("list"), None) => ChangeAction::List {
                    run_id: parse_target("list")?,
                },
                (Some("page"), None) => {
                    let run_id = changes_target
                        .as_deref()
                        .ok_or("changes page requires --run-id")?
                        .parse()
                        .map_err(|_| "--run-id requires a valid UUID")?;
                    if let Some(text) = changes_cursor.as_deref() {
                        if text.len() > MAX_CHANGE_PAGE_CURSOR_BYTES {
                            return Err(format!(
                                "--cursor exceeds {MAX_CHANGE_PAGE_CURSOR_BYTES} bytes"
                            ));
                        }
                        serde_json::from_str::<argentum_domain::ChangePageCursor>(text)
                            .map_err(|_| "--cursor must be a valid page cursor")?;
                    }
                    ChangeAction::Page {
                        run_id,
                        limit: changes_limit.unwrap_or(64),
                        cursor: changes_cursor,
                    }
                }
                (Some("diff"), None) => ChangeAction::Diff {
                    file_change_id: parse_target("diff")?,
                },
                (Some("restore"), None) => ChangeAction::Restore {
                    file_change_id: parse_target("restore")?,
                },
                (Some("recovery"), None) if changes_target.is_none() => ChangeAction::Recovery,
                (Some("recovery"), Some("retry")) => ChangeAction::RetryRecovery {
                    operation_id: parse_target("recovery retry")?,
                },
                (Some("recovery"), Some("restore")) => ChangeAction::RestoreRecovery {
                    operation_id: parse_target("recovery restore")?,
                },
                _ => return Err("changes requires 'page --run-id RUN_ID', 'list RUN_ID', 'diff FILE_CHANGE_ID', 'restore FILE_CHANGE_ID', 'recovery', 'recovery retry OPERATION_ID', or 'recovery restore OPERATION_ID'".into()),
            };
            Ok(Arguments::Changes { options, action, json })
        }
        unknown => Err(format!("unknown command '{unknown}'")),
    }
}

#[cfg(test)]
mod changes_page_cli_tests {
    use super::*;

    #[test]
    fn changes_page_parser_enforces_bounds_and_accepts_json_contract() {
        let run = "01234567-89ab-cdef-0123-456789abcdef";
        assert!(matches!(
            parse_args(["compact", "--at", "70", "--json"]),
            Ok(Arguments::Compact {
                percent: Some(70),
                deactivate: false,
                ..
            })
        ));
        assert!(parse_args(["compact", "--at", "10", "--json"]).is_err());
        assert!(parse_args(["compact", "--at", "70", "--deactivate", "--json"]).is_err());
        let Ok(Arguments::Compact { ask, .. }) =
            parse_args(["compact", "--from", run, "--note", " the names ", "--json"])
        else {
            panic!("a summary with a note");
        };
        assert_eq!(ask.note.as_deref(), Some("the names"));
        assert!(matches!(
            ask.part,
            argentum_domain::summary_ask::SummaryPart::From(_)
        ));
        for (value, percent) in [("40", Some(40)), ("off", None)] {
            let parsed = parse_args(["compact", "--model-at", value, "--json"]);
            assert!(matches!(
                parsed,
                Ok(Arguments::Compact { model_percent: Some(at), .. }) if at == percent
            ));
        }
        assert!(matches!(
            parse_args(["compact", "--undo", "--json"]),
            Ok(Arguments::Compact { undo: true, .. })
        ));
        for wrong in [
            &["compact", "--undo", "--note", "names", "--json"] as &[&str],
            &["compact", "--from", run, "--before", run, "--json"],
            &["compact", "--from", "2", "--json"],
            &["compact", "--model-at", "5", "--json"],
        ] {
            assert!(parse_args(wrong.iter().copied()).is_err(), "{wrong:?}");
        }
        let default_page = parse_args(["changes", "page", "--run-id", run, "--json"]).unwrap();
        assert!(matches!(
            default_page,
            Arguments::Changes {
                action: ChangeAction::Page {
                    limit: 64,
                    cursor: None,
                    ..
                },
                json: true,
                ..
            }
        ));
        let minimum_page =
            parse_args(["changes", "page", "--run-id", run, "--limit", "1", "--json"]).unwrap();
        assert!(matches!(
            minimum_page,
            Arguments::Changes {
                action: ChangeAction::Page { limit: 1, .. },
                ..
            }
        ));
        let cursor = argentum_domain::ChangePageCursor {
            project_id: argentum_domain::ProjectId::new_v4(),
            session_id: argentum_domain::SessionId::new_v4(),
            run_id: run.parse().unwrap(),
            stamp: 1,
            sequence: 2,
            id: argentum_domain::FileChangeId::new_v4(),
        };
        let cursor_text = serde_json::to_string(&cursor).unwrap();
        let parsed = parse_args([
            "changes",
            "page",
            "--run-id",
            run,
            "--limit",
            "128",
            "--cursor",
            &cursor_text,
            "--json",
        ])
        .unwrap();
        assert!(matches!(
            parsed,
            Arguments::Changes {
                action: ChangeAction::Page { limit: 128, .. },
                json: true,
                ..
            }
        ));
        for field in ["project_id", "session_id", "run_id"] {
            let mut missing = serde_json::to_value(&cursor).unwrap();
            missing.as_object_mut().unwrap().remove(field);
            let text = serde_json::to_string(&missing).unwrap();
            assert!(
                parse_args(["changes", "page", "--run-id", run, "--cursor", &text, "--json"])
                    .is_err()
            );
        }
        assert!(parse_args(["changes", "page", "--run-id", "not-a-uuid", "--json"]).is_err());
        assert!(parse_args([
            "changes",
            "page",
            "--run-id",
            run,
            "--unknown",
            "value",
            "--json"
        ])
        .is_err());
        for limit in ["0", "129", "999999999999999999999999999"] {
            assert!(
                parse_args(["changes", "page", "--run-id", run, "--limit", limit, "--json"])
                    .is_err()
            );
        }
        assert!(
            parse_args(["changes", "page", "--run-id", run, "--cursor", "not-json", "--json"])
                .is_err()
        );
        assert!(parse_args([
            "changes",
            "page",
            "--run-id",
            run,
            "--cursor",
            &"x".repeat(257),
            "--json"
        ])
        .is_err());
        assert!(parse_args([
            "changes", "page", "--run-id", run, "--limit", "64", "--limit", "1", "--json"
        ])
        .is_err());

        assert!(parse_args([
            "changes",
            "page",
            "--run-id",
            run,
            "--unknown",
            "value",
            "--json"
        ])
        .is_err());
    }
}

#[cfg(test)]
mod context_variant_tests {
    use super::*;
    #[test]
    fn context_variants_cli_parser_accepts_presets_and_rejects_ambiguous_configuration() {
        for size in ["8k", "16k", "32K", "64k", "128k", "256k", "32768"] {
            let args = parse_args([
                "provider",
                "context",
                "llama-cpp",
                "--size",
                size,
                "--isolated",
                "--workspace",
                test_abs(r"A:\fixture", "/fixture"),
                "--database",
                test_abs(r"A:\fixture\state.db", "/fixture/state.db"),
            ])
            .unwrap();
            assert!(matches!(
                args,
                Arguments::ProviderContext {
                    context_tokens: Some(_),
                    ..
                }
            ));
        }
        for invalid in ["0", "4k", "12k", "512k", "-1", "0x8000"] {
            assert!(parse_args([
                "provider",
                "context",
                "llama-cpp",
                "--size",
                invalid,
                "--isolated"
            ])
            .is_err());
        }
        assert!(parse_args([
            "provider",
            "context",
            "llama-cpp",
            "--size",
            "32k",
            "--size",
            "64k",
            "--isolated"
        ])
        .is_err());
        assert!(parse_args([
            "provider",
            "context",
            "minimax",
            "--size",
            "32k",
            "--isolated"
        ])
        .is_err());
        assert!(parse_args([
            "provider",
            "context",
            "llama-cpp",
            "--size",
            "32k",
            "--model",
            "other.gguf",
            "--isolated"
        ])
        .is_err());
    }
}

#[cfg(test)]
mod genesis_polish_parser_tests {
    use super::*;

    fn error_of(values: &[&str]) -> String {
        match parse_args(values.iter().copied()) {
            Ok(arguments) => panic!("expected a parser error, got {arguments:?}"),
            Err(message) => message,
        }
    }

    #[test]
    fn each_command_has_its_own_help() {
        for (values, topic) in [
            (&["run", "--help"][..], "run"),
            (&["chat", "-h"][..], "chat"),
            (&["help", "doctor"][..], "doctor"),
            (&["provider", "budget", "--help"][..], "provider"),
        ] {
            match parse_args(values.iter().copied()) {
                Ok(Arguments::Help(Some(found))) => assert_eq!(found, topic),
                other => panic!("{values:?} gave {other:?}"),
            }
        }
        assert!(matches!(parse_args(["--help"]), Ok(Arguments::Help(None))));
        let run = topic_help("run").expect("run has help");
        assert!(run.starts_with("Submit one task"), "{run}");
        assert!(run.contains("argentum run [OPTIONS]"));
        assert!(!run.contains("argentum result"));
        let provider = topic_help("provider").expect("provider has help");
        assert!(provider.contains("argentum provider budget"));
        assert!(topic_help("no-such-command").is_none());
    }

    #[test]
    fn help_text_lists_implemented_subcommands_and_reserved_commands() {
        let text = help_text();
        for expected in [
            "session inspect|work|pin|unpin|archive|unarchive SESSION_ID",
            "session title SESSION_ID TITLE",
            "verification inspect",
            "verification approve RUNNER",
            "instructions [--directory RELATIVE_DIRECTORY]",
            "--remove-aggregate",
            "lm-studio",
            "doctor      Read-only workspace, database, provider, harness and recovery diagnostics",
        ] {
            assert!(text.contains(expected), "help is missing {expected:?}");
        }
        assert!(text.ends_with('\n'));
        #[cfg(feature = "extensions")]
        assert!(text.contains("argentum extensions help"));
        #[cfg(feature = "artifacts")]
        assert!(text.contains("argentum artifacts help"));
    }

    #[test]
    fn fallback_error_messages_list_every_supported_subcommand() {
        let provider = error_of(&["provider"]);
        for expected in [
            "list",
            "add",
            "save",
            "select",
            "models",
            "model",
            "budget",
            "context",
            "credential",
            "probe",
            "login",
            "login-new",
            "logout",
            "accounts",
            "account",
        ] {
            assert!(
                provider.contains(expected),
                "provider error omits {expected}: {provider}"
            );
        }
        assert!(error_of(&["goal"]).contains("deliver"));
        let harness = error_of(&["harness"]);
        assert!(harness.contains("backend"));
        assert!(harness.contains("module"));
        assert!(error_of(&["changes"]).contains("page"));
        assert!(error_of(&["provider", "add"]).contains("preset id"));
        assert!(
            error_of(&["provider", "add", "synthetic-preset"]).contains("unknown provider preset")
        );
        let kind = parse_provider_kind("synthetic-kind").unwrap_err();
        assert!(kind.contains("lm-studio"), "{kind}");
    }

    #[test]
    fn change_page_cursor_bound_accepts_extended_canonical_cursor_and_rejects_overflow() {
        let run = "01234567-89ab-cdef-0123-456789abcdef";
        let cursor = argentum_domain::ChangePageCursor {
            project_id: argentum_domain::ProjectId::new_v4(),
            session_id: argentum_domain::SessionId::new_v4(),
            run_id: run.parse().unwrap(),
            stamp: i64::MIN,
            sequence: i64::MIN,
            id: argentum_domain::FileChangeId::new_v4(),
        };
        let text = serde_json::to_string(&cursor).unwrap();
        assert!(
            text.len() > 256,
            "fixture must exceed the retired 256-byte bound: {}",
            text.len()
        );
        assert!(text.len() <= MAX_CHANGE_PAGE_CURSOR_BYTES);
        assert!(matches!(
            parse_args(["changes", "page", "--run-id", run, "--cursor", &text, "--json"]).unwrap(),
            Arguments::Changes {
                action: ChangeAction::Page {
                    cursor: Some(_),
                    ..
                },
                ..
            }
        ));
        let at_bound = "x".repeat(MAX_CHANGE_PAGE_CURSOR_BYTES);
        assert!(matches!(
            parse_args([
                "changes",
                "page",
                "--run-id",
                run,
                "--cursor",
                &at_bound,
                "--json"
            ]),
            Err(message) if message.contains("valid page cursor")
        ));
        let overflow = "x".repeat(MAX_CHANGE_PAGE_CURSOR_BYTES + 1);
        assert!(matches!(
            parse_args([
                "changes",
                "page",
                "--run-id",
                run,
                "--cursor",
                &overflow,
                "--json"
            ]),
            Err(message) if message.contains("512 bytes")
        ));
    }

    #[test]
    fn reserved_boolean_flags_cannot_satisfy_a_missing_option_value() {
        let run = "01234567-89ab-cdef-0123-456789abcdef";
        for flag in RESERVED_BOOLEAN_FLAGS {
            let message = error_of(&[
                "changes", "page", "--run-id", run, "--cursor", flag, "--json",
            ]);
            assert!(
                message.contains("--cursor requires a value") && message.contains("boolean flag"),
                "reserved {flag} was not rejected: {message}"
            );
        }
        let prompt = error_of(&["run", "--prompt", "--json"]);
        assert!(prompt.contains("--prompt requires a value"), "{prompt}");
        let accounting = parse_accounting_args(&[
            "accounting".to_owned(),
            "inspect".to_owned(),
            "--workspace".to_owned(),
            "--json".to_owned(),
            "--database".to_owned(),
            r"C:\fixture\state.db".to_owned(),
            "--session-id".to_owned(),
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            "--goal-id".to_owned(),
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            "--request-id".to_owned(),
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
        ])
        .unwrap_err();
        assert!(
            accounting.contains("--workspace needs a value") && accounting.contains("boolean flag"),
            "{accounting}"
        );
        assert!(matches!(
            parse_args(["run", "--prompt", "ordinary task", "--json"]),
            Ok(Arguments::Run { prompt, json: true, .. }) if prompt == "ordinary task"
        ));
    }
}

fn parse_accounting_args(values: &[String]) -> Result<Arguments, String> {
    let mode = values
        .get(1)
        .map(String::as_str)
        .ok_or("accounting requires inspect or resolve")?;
    let mut fields = std::collections::BTreeMap::new();
    let mut json = false;
    let mut isolated = false;
    let mut index = 2;
    while index < values.len() {
        let flag = &values[index];
        if flag == "--json" {
            if json {
                return Err("duplicate --json".into());
            }
            json = true;
            index += 1;
            continue;
        }
        if flag == "--isolated" {
            if isolated {
                return Err("duplicate --isolated".into());
            }
            isolated = true;
            index += 1;
            continue;
        }
        if flag == "--no-color" {
            index += 1;
            continue;
        }
        if !matches!(
            flag.as_str(),
            "--workspace"
                | "--database"
                | "--session-id"
                | "--goal-id"
                | "--request-id"
                | "--resolution"
                | "--confirm-reservation"
        ) {
            return Err(format!("unsupported accounting option: {flag}"));
        }
        let value = values
            .get(index + 1)
            .ok_or_else(|| format!("{flag} needs a value"))?;
        if RESERVED_BOOLEAN_FLAGS.contains(&value.as_str()) {
            return Err(format!(
                "{flag} needs a value; {value} is a boolean flag and cannot be consumed as one"
            ));
        }
        if fields.insert(flag.as_str(), value.as_str()).is_some() {
            return Err(format!("duplicate {flag}"));
        }
        index += 2;
    }
    let required = |key| {
        fields
            .get(key)
            .copied()
            .ok_or_else(|| format!("accounting requires {key}"))
    };
    let workspace = PathBuf::from(required("--workspace")?);
    let database = PathBuf::from(required("--database")?);
    if !workspace.is_absolute() || !database.is_absolute() {
        return Err("accounting requires absolute workspace and database paths".into());
    }
    let action = match mode {
        "inspect"
            if !fields.contains_key("--resolution")
                && !fields.contains_key("--confirm-reservation") =>
        {
            AccountingAction::Inspect {
                session_id: argentum_domain::SessionId::parse_str(required("--session-id")?)
                    .map_err(|_| "invalid session ID")?,
                goal_id: argentum_domain::GoalId::parse_str(required("--goal-id")?)
                    .map_err(|_| "invalid goal ID")?,
                request_id: argentum_domain::RunId::parse_str(required("--request-id")?)
                    .map_err(|_| "invalid physical request ID")?,
            }
        }
        "resolve"
            if !fields.contains_key("--session-id")
                && !fields.contains_key("--goal-id")
                && !fields.contains_key("--request-id") =>
        {
            AccountingAction::Resolve {
                resolution_file: PathBuf::from(required("--resolution")?),
                confirm_reservation: fields
                    .get("--confirm-reservation")
                    .map(|v| parse_u64_option(v, "--confirm-reservation"))
                    .transpose()?,
            }
        }
        _ => return Err("incompatible accounting options or action".into()),
    };
    Ok(Arguments::Accounting {
        options: CommonOptions {
            workspace,
            database: Some(database),
            no_color: true,
            isolated,
            ..CommonOptions::default()
        },
        action,
        json,
    })
}

async fn run_accounting_command(
    options: CommonOptions,
    action: AccountingAction,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    use argentum_domain::goal_accounting::{AccountingDecision, AccountingResolution};
    let database = options
        .database
        .as_ref()
        .ok_or("explicit database is required")?;
    match action {
        AccountingAction::Inspect {
            session_id,
            goal_id,
            request_id,
        } => {
            let inspection = Store::inspect_accounting_recovery(
                database,
                &options.workspace,
                session_id,
                goal_id,
                request_id,
            )?;
            if json {
                println!("{}", serde_json::to_string(&inspection)?);
            } else {
                println!("Request: {}\nReservation: {}\nRecoverable: {}\nProvider usage complete: {}\nBlocker: {}",request_id,inspection.charge.reserved_tokens,inspection.recoverable,inspection.provider_usage_complete,inspection.blocker.as_deref().unwrap_or("none"));
            }
        }
        AccountingAction::Resolve {
            resolution_file,
            confirm_reservation,
        } => {
            let mut file = tokio::fs::File::open(resolution_file).await?;
            let mut bytes = Vec::new();
            (&mut file)
                .take(16 * 1024 + 1)
                .read_to_end(&mut bytes)
                .await?;
            if bytes.len() > 16 * 1024 {
                return Err("accounting resolution exceeds16 KiB".into());
            }
            let resolution: AccountingResolution =
                serde_json::from_slice(&bytes).map_err(|_| "invalid accounting resolution JSON")?;
            match &resolution.decision {
                AccountingDecision::OwnerAcceptReservation if confirm_reservation==Some(resolution.binding.reserved_tokens)=>{}
                AccountingDecision::AuthoritativeUsage{..} if confirm_reservation.is_none()=>{}
                _=>return Err("owner acceptance requires --confirm-reservation matching the full exact reservation; authoritative usage cannot use this confirmation".into()),
            }
            let preflight = Store::inspect_accounting_recovery(
                database,
                &options.workspace,
                resolution.binding.session_id,
                resolution.binding.goal_id,
                resolution.binding.request_id,
            )?;
            let b = &resolution.binding;
            if preflight.binding.store_id != b.store_id
                || preflight.binding.physical_store_sha256 != b.physical_store_sha256
                || preflight.binding.project_id != b.project_id
                || preflight.binding.workspace_key != b.workspace_key
                || preflight.binding.run_id != b.run_id
                || preflight.binding.owner_generation != b.owner_generation
                || preflight.binding.owner_id != b.owner_id
                || preflight.binding.reserved_tokens != b.reserved_tokens
            {
                return Err("accounting recovery scope or physical store mismatch".into());
            }
            // Like verification approve and goal limits, this is a direct local
            // owner command, not model/JSONL authority or a physical-key claim.
            let config = options.host_config()?;
            with_one_shot_host(config,move |host|Box::pin(async move {
                let charge=host.local_handle().resolve_accounting_recovery(&resolution)?;
                if json { println!("{}",serde_json::json!({"command_status":"accepted_and_settled","charge":charge,"provider_usage_complete":charge.disposition.as_ref().is_some_and(|d|d.later_observed_usage.is_some() && d.conflicting_later_usage.is_empty()),"inference_dispatched":false,"verifier_dispatched":false})); }
                else { println!("Accounting disposition recorded for {}. Original outcome and usage uncertainty retained; no work started.",charge.request_id); }
                Ok(())
            })).await?;
        }
    }
    Ok(())
}

fn parse_recovery_args(values: &[String]) -> Result<Arguments, String> {
    let action = values
        .get(1)
        .ok_or_else(|| "recovery requires 'inspect', 'reconcile', or 'review'".to_owned())?;
    if !matches!(action.as_str(), "inspect" | "reconcile" | "review") {
        return Err("recovery requires 'inspect', 'reconcile', or 'review'".into());
    }
    let mut database = None;
    let mut run_id = None;
    let mut revision = None;
    let mut json = false;
    let mut index = 2;
    while index < values.len() {
        match values[index].as_str() {
            "--database" => {
                if database.is_some() {
                    return Err("--database may be supplied once".into());
                }
                index += 1;
                database = Some(PathBuf::from(required_value(values, index, "--database")?));
            }
            "--run-id" if action == "review" => {
                if run_id.is_some() {
                    return Err("--run-id may be supplied once".into());
                }
                index += 1;
                run_id = Some(
                    required_value(values, index, "--run-id")?
                        .parse()
                        .map_err(|_| "--run-id requires an exact UUID".to_owned())?,
                );
            }
            "--revision" if action == "review" => {
                if revision.is_some() {
                    return Err("--revision may be supplied once".into());
                }
                index += 1;
                revision = Some(
                    required_value(values, index, "--revision")?
                        .parse()
                        .map_err(|_| "--revision requires an exact UUID".to_owned())?,
                );
            }
            "--json" if !json => json = true,
            value => return Err(format!("unexpected recovery argument '{value}'")),
        }
        index += 1;
    }
    let database = database.unwrap_or(
        AppPaths::discover()
            .map_err(|error| error.to_string())?
            .database,
    );
    let action = match action.as_str() {
        "inspect" => RecoveryAction::Inspect,
        "reconcile" => RecoveryAction::Reconcile,
        "review" => RecoveryAction::Review {
            run_id: run_id.ok_or_else(|| "recovery review requires --run-id".to_owned())?,
            revision: revision.ok_or_else(|| "recovery review requires --revision".to_owned())?,
        },
        _ => unreachable!(),
    };
    Ok(Arguments::Recovery {
        database,
        action,
        json,
    })
}

fn reject_desktop_flags(flags: &[(&str, bool)]) -> Result<(), String> {
    for (name, supplied) in flags {
        if *supplied {
            return Err(format!("{name} is not valid for this desktop action"));
        }
    }
    Ok(())
}

fn desktop_mutation_arguments(
    hwnd: &Option<String>,
    element: &Option<String>,
    confirm: &Option<String>,
) -> Result<(String, String, String), String> {
    Ok((
        hwnd.clone()
            .ok_or_else(|| "this desktop action requires --hwnd <0x...>".to_owned())?,
        element
            .clone()
            .ok_or_else(|| "this desktop action requires --element".to_owned())?,
        confirm
            .clone()
            .ok_or_else(|| "this desktop action requires --confirm <HWND>".to_owned())?,
    ))
}

fn local_model_effective_json(
    settings: &argentum_providers::LocalModelSettings,
    model: &str,
    context_tokens: u32,
) -> serde_json::Value {
    let tuning = argentum_providers::LocalRuntimeTuning::resolve(model, settings, context_tokens);
    serde_json::json!({
        "preset": tuning.preset.id(),
        "context_tokens": tuning.context_tokens,
        "kv_cache": tuning.kv_cache.as_arg(),
        "flash_attention": tuning.flash_attention.as_arg(),
        "sampler_family": format!("{:?}", tuning.sampler_family),
        "temperature": tuning.sampler.temperature,
        "top_p": tuning.sampler.top_p,
        "top_k": tuning.sampler.top_k,
        "repeat_penalty": tuning.sampler.repeat_penalty,
    })
}

fn required_value<'a>(values: &'a [String], index: usize, option: &str) -> Result<&'a str, String> {
    let value = values
        .get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("{option} requires a value"))?;
    if RESERVED_BOOLEAN_FLAGS.contains(&value) {
        return Err(format!(
            "{option} requires a value; {value} is a boolean flag and cannot be consumed as one"
        ));
    }
    Ok(value)
}

fn parse_u64_option(value: &str, option: &str) -> Result<u64, String> {
    value
        .parse::<u64>()
        .map_err(|_| format!("{option} requires a non-negative integer"))
}

fn parse_u32_option(value: &str, option: &str) -> Result<u32, String> {
    value
        .parse::<u32>()
        .map_err(|_| format!("{option} requires a non-negative integer"))
}

fn parse_provider_kind(value: &str) -> Result<argentum_domain::ProviderKind, String> {
    match value {
        "llama-cpp" => Ok(argentum_domain::ProviderKind::LocalLlamaCpp),
        "lm-studio" => Ok(argentum_domain::ProviderKind::LocalLmStudio),
        "openai-compatible" => Ok(argentum_domain::ProviderKind::OpenAiCompatible),
        "anthropic" => Ok(argentum_domain::ProviderKind::Anthropic),
        _ => Err("--kind must be llama-cpp, lm-studio, openai-compatible, or anthropic".to_owned()),
    }
}

fn parse_surface_id(value: &str) -> Result<argentum_domain::SurfaceId, String> {
    argentum_domain::SurfaceId::from_id(value).ok_or_else(|| {
        let known = argentum_domain::SurfaceId::ALL
            .map(argentum_domain::SurfaceId::id)
            .join(", ");
        format!("SURFACE must be one of: {known}")
    })
}

fn parse_verification_runner(value: &str) -> Result<argentum_domain::VerificationRunnerId, String> {
    match value {
        "cargo-fmt-check" => Ok(argentum_domain::VerificationRunnerId::CargoFmtCheck),
        "cargo-check-locked" => Ok(argentum_domain::VerificationRunnerId::CargoCheckLocked),
        "cargo-test-locked" => Ok(argentum_domain::VerificationRunnerId::CargoTestLocked),
        "cargo-clippy-strict" => Ok(argentum_domain::VerificationRunnerId::CargoClippyStrict),
        value
            if value
                .strip_prefix("project:")
                .is_some_and(|id| !id.is_empty()) =>
        {
            Ok(argentum_domain::VerificationRunnerId::Project(
                value
                    .strip_prefix("project:")
                    .unwrap_or_default()
                    .to_owned(),
            ))
        }
        _ => Err("runner accepts a built-in ID or project:ID".to_owned()),
    }
}

fn display_workspace(path: &std::path::Path) -> String {
    let raw = path.display().to_string();
    if let Some(rest) = raw.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = raw.strip_prefix("\\\\?\\") {
        rest.to_owned()
    } else {
        raw
    }
}

fn task_command(
    prompt: String,
    skill: Option<String>,
    images: Vec<argentum_domain::ImageAttachment>,
) -> AppCommand {
    match skill {
        Some(skill) => AppCommand::SubmitTaskWithSkill { prompt, skill },
        None if !images.is_empty() => AppCommand::SubmitTaskWithImages { prompt, images },
        None => AppCommand::SubmitTask { prompt },
    }
}

/// A task with files attached, or the plain task command when there are
/// none. Pictures given with `--image` ride along as files, so one message
/// can carry both flags.
fn task_command_with_files(
    prompt: String,
    skill: Option<String>,
    images: Vec<argentum_domain::ImageAttachment>,
    files: Vec<argentum_domain::attachments::FileAttachment>,
) -> AppCommand {
    if files.is_empty() || skill.is_some() {
        return task_command(prompt, skill, images);
    }
    let mut all = images
        .into_iter()
        .map(|image| argentum_domain::attachments::FileAttachment {
            name: image.name,
            data_base64: image.data_base64,
            pdf_text: None,
            pdf_pages: None,
        })
        .collect::<Vec<_>>();
    all.extend(files);
    AppCommand::SubmitTaskWithFiles { prompt, files: all }
}

/// Read `--file` paths for a task. Each file is read once, here, because the
/// owner named it. A picture is turned upright and shrunk to fit, and UTF-16
/// text becomes UTF-8. The runtime classifies and checks every file again, and
/// refuses with a reason what no model can read.
fn read_file_attachments(
    paths: &[std::path::PathBuf],
) -> Result<Vec<argentum_domain::attachments::FileAttachment>, Box<dyn std::error::Error>> {
    use argentum_domain::attachments as att;
    if paths.len() > att::MAX_ATTACHMENTS {
        return Err(format!("attach at most {} files with --file", att::MAX_ATTACHMENTS).into());
    }
    let mut sizes = Vec::with_capacity(paths.len());
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let file = argentum_cli::attach_input::read_attachment_file(path)
            .map_err(|reason| format!("cannot attach {}: {reason}", path.display()))?;
        let padding = file
            .data_base64
            .bytes()
            .rev()
            .take_while(|b| *b == b'=')
            .count();
        sizes.push((file.data_base64.len() / 4 * 3 - padding) as u64);
        att::check_limits(&sizes).map_err(|reason| reason.to_string())?;
        files.push(file);
    }
    Ok(files)
}

/// Read `--image` files for a task. A picture is turned upright and shrunk to
/// at most 2000 px and 3.75 MiB. The runtime checks the Images module and the
/// model.
fn read_image_attachments(
    paths: &[std::path::PathBuf],
) -> Result<Vec<argentum_domain::ImageAttachment>, Box<dyn std::error::Error>> {
    use base64::Engine;
    if paths.len() > argentum_providers::MAX_ATTACHED_IMAGES {
        return Err("attach at most 4 images with --image".into());
    }
    paths
        .iter()
        .map(|path| {
            let prepared = argentum_cli::attach_input::read_picture_file(path)
                .map_err(|reason| format!("cannot attach image {}: {reason}", path.display()))?;
            Ok(argentum_domain::ImageAttachment {
                name: prepared.name,
                data_base64: base64::engine::general_purpose::STANDARD.encode(prepared.bytes),
            })
        })
        .collect()
}

fn skill_summary_json(summary: &argentum_workspaces::SkillSummary) -> serde_json::Value {
    serde_json::json!({
        "name": summary.name,
        "description": summary.description,
        "path": summary.relative_path,
        "base_path": summary.base_path,
        "digest": summary.digest,
        "valid": summary.valid,
        "error": summary.error,
    })
}

fn print_skill_summary(summary: &argentum_workspaces::SkillSummary) {
    println!(
        "- {}  {}  sha256 {}  {}",
        summary.name.as_deref().unwrap_or("<invalid>"),
        if summary.valid { "valid" } else { "invalid" },
        summary.digest.as_deref().unwrap_or("unavailable"),
        summary
            .error
            .as_deref()
            .unwrap_or(summary.relative_path.as_str())
    );
}

const HELP_BODY: &str = "Argentum Genesis command host\n\n\
Usage:\n  \
argentum\n  \
argentum chat [OPTIONS]\n  \
argentum setup [OPTIONS]\n  \
argentum doctor [--probe-local] [OPTIONS]\n  \
argentum commands [--json]\n  \
argentum serve [OPTIONS]\n  \
argentum run [OPTIONS] [--goal GOAL_ID] --prompt TEXT [--skill NAME]\n  \
argentum run --plan --prompt TEXT [OPTIONS]  (makes a plan and changes nothing)\n  \
argentum run --start-work [--prompt TEXT] [OPTIONS]  (carries out the plan of the session)\n  \
argentum run --worktree --prompt TEXT [OPTIONS]  (a new session in a Git worktree of its own)\n  \
argentum run --final-result [--answer-schema RELATIVE_FILE] --prompt TEXT [OPTIONS]\n  \
argentum result RUN_ID [OPTIONS]\n  \
argentum diagnostics RUN_ID [--json] [OPTIONS]\n  \
argentum accounting inspect --workspace PATH --database PATH --session-id SESSION --goal-id GOAL --request-id REQUEST [--json]\n  \
argentum accounting resolve --workspace PATH --database PATH --resolution FILE [--confirm-reservation EXACT_UNITS] [--json]\n  \
argentum skills list [OPTIONS]\n  \
argentum skills inspect NAME [OPTIONS]\n  \
argentum import [--select ID|NUMBER]... [--all] [--json] [OPTIONS]  (MCP servers, skills and commands from Claude Code, Codex and OpenCode; grants nothing)\n  \
argentum status [OPTIONS]\n  \
argentum provider probe [PROVIDER_ID] [OPTIONS]\n  \
argentum provider list [OPTIONS]\n  \
argentum terminal-diagnostic --synthetic --output ABSOLUTE_NEW_FILE\n  \
argentum local-chat [OPTIONS]  (llama.cpp coding with policy-controlled tools)\n  \
argentum local-text [OPTIONS]  (explicit text-only mode, no tools)\n  \
argentum provider save PROFILE_ID --label LABEL --kind KIND --endpoint URL --model NAME [--select] [OPTIONS]\n  \
argentum provider presets [--json] [OPTIONS]\n  \
argentum provider add PRESET_ID [OPTIONS]\n  \
argentum provider login chatgpt [OPTIONS]  (browser consent, no API key)\n  \
argentum provider login-new chatgpt [OPTIONS]\n  \
argentum provider accounts chatgpt [OPTIONS]\n  \
argentum provider account chatgpt ACCOUNT_ID [OPTIONS]\n  \
argentum provider logout chatgpt [OPTIONS]\n  \
argentum provider remove PROFILE_ID [OPTIONS]  (the last one stays; a saved key is kept)\n  \
argentum provider select PROFILE_ID [OPTIONS]\n  \
argentum provider models PROFILE_ID [OPTIONS]\n  \
argentum provider refresh PROFILE_ID [OPTIONS]\n  \
argentum provider usage [PROFILE_ID] [OPTIONS]  (limits and balance of a provider, and your usage sources)\n  \
argentum usage source list [OPTIONS]\n  \
argentum usage source add LABEL URL [--key-stdin] [OPTIONS]  (key read from standard input)\n  \
argentum usage source remove ID_OR_LABEL [OPTIONS]\n  \
argentum provider model PROFILE_ID --model NAME [OPTIONS]\n  \
argentum provider budget PROFILE_ID --limits TOTAL,INPUT,MAX_OUTPUT,REQUESTED_OUTPUT,UNCERTAINTY [OPTIONS]\n  \
argentum provider context llama-cpp [--size 8k|16k|32k|64k|128k|256k] [OPTIONS]\n  \
argentum context --json [OPTIONS]\n  \
argentum instructions [--directory RELATIVE_DIRECTORY] [OPTIONS]\n  \
argentum compact [--note TEXT] [--before RUN_ID | --from RUN_ID] --json [OPTIONS]\n  \
argentum compact --undo | --at PERCENT | --model-at PERCENT|off | --deactivate | --goal GOAL_ID --json [OPTIONS]\n  \
argentum provider credential set PROFILE_ID < credential.txt\n  \
argentum provider credential clear PROFILE_ID [--yes] [OPTIONS]\n  \
argentum workspace status [OPTIONS]\n  \
argentum workspace set PATH [OPTIONS]\n  \
argentum workspace list [OPTIONS]  (your projects, the last used first)\n  \
argentum workspace hide PATH [OPTIONS]  (takes a project off the list; its chats stay)\n  \
argentum workspace show PATH [OPTIONS]\n  \
argentum sessions [OPTIONS]\n  \
argentum session select SESSION_ID [OPTIONS]\n  \
argentum session inspect|work|pin|unpin|archive|unarchive SESSION_ID [OPTIONS]\n  \
argentum session title SESSION_ID TITLE [OPTIONS]\n  \
argentum session fork SOURCE_SESSION_ID --title TITLE [--through RUN_ID] [OPTIONS]\n  \
argentum session back SESSION_ID RUN_ID [OPTIONS]  (takes a message and everything after it back)\n  \
argentum session bring-back SESSION_ID [OPTIONS]  (undoes the last step back)\n  \
argentum session leave-out|include SESSION_ID RUN_ID [OPTIONS]  (whether the model reads a message)\n  \
argentum session plan SESSION_ID on|off [OPTIONS]  (whether its messages only plan)\n  \
argentum session recap SESSION_ID [--json] [OPTIONS]  (sums up where it stands)\n  \
argentum session undo SESSION_ID [CALL_ID] [--json] [OPTIONS]  (lists what the agent did beyond files, or takes one action back)\n  \
argentum session worktree [always|never] [--json] [OPTIONS]  (lists them, or chooses where new sessions work)\n  \
argentum session worktree SESSION_ID [on|off|bring|take-back|remove] [--json] [OPTIONS]  (where it works, and its changes)\n  \
argentum session ask SESSION_ID QUESTION [--json] [OPTIONS]  (answers from the session, which stays as it is)\n  \
argentum session export SESSION_ID [--database PATH] [--out FILE]\n  \
argentum goal status [OPTIONS]\n  \
argentum goal limits --goal-id GOAL_ID (--limits GOAL_TOKENS,REQUESTS,ITERATIONS,TOOLS,SECONDS,RUN_TOKENS,RUN_REQUESTS,RUN_TOOLS,RUN_SECONDS | --remove-aggregate) [OPTIONS]\n  \
argentum goal criteria --goal-id GOAL_ID --runners RUNNER[,RUNNER] [--owner-attestation-required] [OPTIONS]\n  \
argentum goal attest --goal-id GOAL_ID --summary TEXT [OPTIONS]\n  \
argentum goal supervise --goal-id GOAL_ID --iterations N --elapsed-seconds N [OPTIONS]\n  \
argentum goal deliver --goal-id GOAL_ID --iterations N --elapsed-seconds N [OPTIONS]\n  \
argentum goal set OBJECTIVE [--token-budget N] [--tool-budget N] [--time-budget SECONDS] [OPTIONS]\n  \
argentum goal pause [OPTIONS]\n  \
argentum goal resume [OPTIONS]\n  \
argentum goal clear [OPTIONS]\n  \
argentum harness status [OPTIONS]\n  \
argentum harness modules [SEARCH] [OPTIONS]\n  \
argentum harness profile PROFILE_ID [OPTIONS]\n  \
argentum harness surface SURFACE show|hide [OPTIONS]\n  \
argentum harness execution PROFILE_ID [OPTIONS]\n  \
argentum harness capability CAPABILITY_ID enable|disable [OPTIONS]\n  \
argentum harness module-setting MODULE_ID KEY=VALUE [OPTIONS]\n  \
argentum harness code-servers [OPTIONS]\n  \
argentum harness hook list|remove ID|add ID --point POINT -- PROGRAM [ARG...] [OPTIONS]
  \
argentum harness backend enable|disable [OPTIONS]\n  \
argentum harness module MODULE_ID install|enable|disable|remove [OPTIONS]\n  \
argentum harness trajectory [SESSION_ID] [OPTIONS]\n  \
argentum tool list [OPTIONS]\n  \
argentum learn list|add|remove|propose|compare|approve|rollback [OPTIONS]\n  \
argentum widgets list|show ID|set FILE|move ID PLACE|remove ID|allow ID [OPTIONS]\n  \
argentum voice listen|file WAV_FILE|say TEXT|list [OPTIONS]\n  \
argentum voice set voice|speed|pitch|every-reply VALUE [OPTIONS]\n  \
argentum voice install [--yes] [OPTIONS]\n  \
argentum voice remove [OPTIONS]\n  \
argentum desktop status [OPTIONS]\n  \
argentum desktop list [--json] [OPTIONS]\n  \
argentum desktop inspect --hwnd <0x...> [--depth N] [--json] [OPTIONS]\n  \
argentum desktop screenshot --hwnd <0x...> --output ABSOLUTE_FILE [--json] [OPTIONS]\n  \
argentum desktop invoke --hwnd <0x...> --element <json-or-selector> [--depth N] --confirm <HWND> [--dry-run] [--json] [OPTIONS]\n  \
argentum desktop type --hwnd <0x...> --element <json-or-selector> --text TEXT [--mode value|keys] [--depth N] --confirm <HWND> [--dry-run] [--json] [OPTIONS]\n  \
argentum desktop keys --hwnd <0x...> --element <json-or-selector> --chord CHORD [--chord CHORD ...] [--depth N] --confirm <HWND> [--dry-run] [--json] [OPTIONS]\n  \
  desktop invoke|type|keys --dry-run resolves and revalidates without UIA/SendInput; --confirm HWND remains required. See docs/WINDOWS_APPLICATION_CONTROL.md for the threat model.\n  \
argentum permissions list [OPTIONS]\n  \
argentum permissions select PROFILE_ID [OPTIONS]\n  \
argentum permissions allowed [OPTIONS]  (what you allowed for good, and how often it was used)\n  \
argentum permissions grants [OPTIONS]  (every recorded grant)\n  \
argentum permissions revoke ID [OPTIONS]\n  \
argentum verification list [OPTIONS]\n  \
argentum verification inspect [OPTIONS]\n  \
argentum verification approve RUNNER [OPTIONS]\n  \
argentum verification status [RUN_ID] [OPTIONS]\n\n\
argentum changes page --run-id UUID [--limit N] [--cursor TEXT] --json\n  \
argentum changes list RUN_ID [OPTIONS]\n  \
argentum changes diff FILE_CHANGE_ID [OPTIONS]\n  \
argentum changes restore FILE_CHANGE_ID [OPTIONS]\n  \
argentum changes recovery [retry|restore OPERATION_ID] [OPTIONS]\n\n\
argentum recovery inspect [--database PATH] [--json]\n  \
argentum recovery reconcile [--database PATH] [--json]\n  \
argentum recovery review --run-id RUN_ID --revision REVISION [--database PATH] [--json]\n\n\
argentum device show|list [--json]\n  \
argentum device forget FINGERPRINT\n  \
argentum device pair --listen [PORT]|--connect HOST:PORT [--name NAME]\n  \
argentum device serve [--port PORT]\n  \
argentum device connect HOST[:PORT]\n\n\
argentum market list|search|show|add|on|off|remove|key|tools ...  (modules, MCP servers, skills and models; see argentum market help)\n  \
argentum local status [--json]\n  \
argentum local install-runtime [--yes]\n  \
argentum local models [--json]\n  \
argentum local download MODEL_ID [--yes]\n  \
argentum local search WORDS\n  \
argentum local download OWNER/NAME [FILE_OR_QUANTIZATION] [--text-only] [--yes]  (Hugging Face)\n  \
argentum local use [MODEL_FILE] [--context 32K] [--workspace PATH] [--database PATH]\n\n\
Commands:\n  \
no command  Open the interactive terminal shell\n  \
chat        Open the interactive terminal shell\n  \
  setup       Run deterministic first-run onboarding\n  \
doctor      Read-only workspace, database, provider, harness and recovery diagnostics\n  \
commands    List the CLI surface, availability and feature gates\n  \
page        Read a web page as text, with the Page reader module on\n  \
widgets     List, show, set, move, remove or allow widgets\n  \
serve       Keep one runtime alive and exchange protocol v1 JSONL on stdin/stdout\n  \
  run         Submit one task and stream its output; --final-result emits one settled result\n  \
  result      Read one settled run result without launching work\n  \
  diagnostics Read bounded metadata for one run without launching work\n  \
  skills      List or inspect project-local .agents/skills resources\n  \
status      Show workspace and configured provider information\n  \
provider    Manage and test workspace provider profiles\n  \
workspace   Manage the persisted workspace selection\n  \
sessions    List durable sessions for the current workspace\n  \
session     Select the active session for the current workspace\n  \
goal        Manage the active session goal contract\n  \
harness     Inspect composition, presentation, execution policy, and surfaces\n  \
market      Find, add and remove modules, MCP servers, skills and models\n  \
tool        List registered developer tools and current availability\n  \
desktop     Governed Windows desktop windows: list, inspect, screenshot, invoke, type, keys\n  \
instructions Preview selected project instruction metadata (--directory RELATIVE_DIRECTORY)\n  \
context     Show how full the context is and what fills it; no tool bodies or message text\n  \
permissions Inspect profiles, select local authority, and manage grants\n  \
verification List fixed runners and inspect freshness-bound evidence\n  \
  changes     Inspect durable changes, load a diff, or request approved restore\n\n\
  recovery    Inspect or explicitly reconcile abandoned local owner state\n\n\
Options:\n  \
--workspace PATH   Workspace boundary, defaults to the current directory\n  \
--database PATH    SQLite database path, defaults to Argentum application data\n  \
--isolated         Use explicit workspace/database only; no saved credentials or local runtime\n  \
--probe-local      Add read-only local browser/desktop readiness checks to doctor\n  \
--endpoint URL     Legacy HTTP endpoint field; local inference uses llama.cpp\n  \
  --model NAME       Provider model name\n  \
  --skill NAME       Select one project-local skill for this run only\n  \
  --final-result     Emit one bounded settled result JSON document on stdout\n  \
  --answer-schema FILE  Validate the terminal model answer against one bounded workspace schema; requires --final-result\n  \
  --answer-schema-sha256 SHA256  Optionally require the selected schema file digest\n  \
--label LABEL      Display label for provider save\n  \
--kind KIND        llama-cpp, lm-studio, openai-compatible, or anthropic\n  \
--select           Select a profile when saving it\n  \
--objective TEXT   Goal objective when using 'goal set'\n  \
--token-budget N   Maximum model tokens for the goal contract\n  \
--tool-budget N    Maximum tool calls for the goal contract\n  \
--time-budget N    Maximum goal duration in seconds\n  \
--remove-aggregate  Explicit owner amendment for 'goal limits'; keeps charges and finite per-run safeguards\n  \
--runners LIST     Fixed typed verification runners for 'goal criteria'\n  \
--iterations N     Finite attempt cap for 'goal supervise', maximum 16\n  \
--elapsed-seconds N Overall invocation deadline for 'goal supervise', maximum 86400\n  \
--json             Emit machine-readable output for supported inspection commands; ordinary run remains JSONL\n  \
--jsonl            Use the JSONL command server\n  \
--no-color         Disable terminal color\n  \
--non-interactive  Use the plain line-oriented terminal fallback\n  \
provider credential set reads the secret from stdin and never accepts it as an option\n  \
-V, --version      Print the Argentum version";

fn help_text() -> String {
    let mut text = String::new();
    #[cfg(feature = "extensions")]
    text.push_str("Optional governed extensions: argentum extensions help. Install/configure is not execution approval; activation requires the local owner console.\n");
    #[cfg(feature = "artifacts")]
    text.push_str("Optional local document artifacts: argentum artifacts help. Inspect, serve and verify require an exact owner configuration; serving is not model authority.\n");
    text.push_str(HELP_BODY);
    text.push_str(
        "\nReserved (recognized, not available in this phase): model, profile, module, plugin, mcp, migrate, prompt, self, update.\n",
    );
    text.push('\n');
    text
}

/// The usage lines and description for one command, taken from the full help so
/// the two never disagree. `None` when no such command exists.
fn topic_help(topic: &str) -> Option<String> {
    let prefix = format!("argentum {topic}");
    let usage = HELP_BODY
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.strip_prefix(&prefix)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
        .collect::<Vec<_>>();
    if usage.is_empty() {
        return None;
    }
    let description = HELP_BODY
        .split("Commands:\n")
        .nth(1)
        .and_then(|commands| commands.split("Options:\n").next())
        .and_then(|commands| {
            commands.lines().map(str::trim).find_map(|line| {
                line.strip_prefix(topic)
                    .filter(|rest| rest.starts_with(' '))
                    .map(str::trim)
            })
        });
    let mut text = String::new();
    if let Some(description) = description {
        text.push_str(description);
        text.push_str("\n\n");
    }
    text.push_str("Usage:\n");
    for line in usage {
        text.push_str("  ");
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(
        "\nOptions such as --workspace, --database, --json and --isolated are described in 'argentum help'.\n",
    );
    Some(text)
}

fn print_help() {
    print!("{}", help_text());
}

fn print_commands(json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let entries = command_catalog::COMMANDS;
    if json {
        let rows = entries
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "group": entry.group,
                    "path": entry.path_string(),
                    "summary": entry.summary,
                    "availability": entry.availability().as_str(),
                    "feature": entry.gate.as_str(),
                    "mutation": entry.mutation,
                })
            })
            .collect::<Vec<_>>();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": 1,
                "command": "commands",
                "ok": true,
                "commands": rows,
            }))?
        );
        return Ok(());
    }
    println!(
        "Argentum commands ({} entries)",
        command_catalog::command_count()
    );
    for group in [
        "core",
        "provider",
        "session",
        "goal",
        "harness",
        "desktop",
        "permissions",
        "verification",
        "changes",
        "recovery",
        "extensions",
        "artifacts",
        "reserved",
    ] {
        let group_entries = entries
            .iter()
            .filter(|entry| entry.group == group)
            .collect::<Vec<_>>();
        if group_entries.is_empty() {
            continue;
        }
        println!("\n{group}:");
        for entry in group_entries {
            let gate = entry
                .gate
                .as_str()
                .map(|gate| format!(" [{gate}]"))
                .unwrap_or_default();
            let mutation = if entry.mutation { " [mutation]" } else { "" };
            println!(
                "  {:<28} {:<11} {}{}{}",
                entry.path_string(),
                entry.availability().as_str(),
                entry.summary,
                gate,
                mutation
            );
        }
    }
    Ok(())
}

fn print_version() {
    println!("{}", version_line());
}

fn version_line() -> String {
    let build = if cfg!(feature = "benchmark-unattended") {
        " (benchmark build, disposable containers only)"
    } else {
        ""
    };
    format!("argentum {}{build}", env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use argentum_cli::protocol::RequestEnvelope;

    use super::*;

    #[tokio::test]
    async fn final_result_keeps_the_run_identity_when_events_overflow() {
        // A long run streams far more events than the channel holds. The run
        // identity arrives first and must survive the overflow that follows.
        let (sender, events) = tokio::sync::broadcast::channel(4);
        let run_id = argentum_domain::RunId::new_v4();
        let dispatch = async {
            sender
                .send(argentum_domain::AppEvent::RunStatusChanged {
                    run_id,
                    lifecycle: argentum_domain::TaskLifecycle::Running,
                })
                .unwrap();
            for index in 0..1_000 {
                tokio::task::yield_now().await;
                sender
                    .send(argentum_domain::AppEvent::AssistantDelta {
                        run_id,
                        text: index.to_string(),
                    })
                    .unwrap();
            }
            "done"
        };
        let (result, captured) = dispatch_and_capture_run_id(events, dispatch).await;
        assert_eq!(result, "done");
        assert_eq!(captured, Some(run_id));
    }

    #[tokio::test]
    async fn final_result_reports_no_identity_when_no_run_started() {
        let (sender, events) = tokio::sync::broadcast::channel(4);
        let dispatch = async move {
            sender
                .send(argentum_domain::AppEvent::AssistantDelta {
                    run_id: argentum_domain::RunId::new_v4(),
                    text: "not a run start".into(),
                })
                .unwrap();
            drop(sender);
            "failed before admission"
        };
        let (_, captured) = dispatch_and_capture_run_id(events, dispatch).await;
        assert_eq!(captured, None);
    }

    #[cfg(not(feature = "benchmark-unattended"))]
    #[test]
    fn only_a_benchmark_build_can_stand_in_for_the_owner() {
        assert!(!benchmark_stands_in_for_owner());
    }

    #[cfg(feature = "benchmark-unattended")]
    #[test]
    fn the_disposable_marker_must_be_exact() {
        use std::ffi::OsStr;
        assert!(disposable_marker_is_set(Some(OsStr::new("1"))));
        for value in [None, Some(""), Some("0"), Some("true"), Some("11")] {
            assert!(!disposable_marker_is_set(value.map(OsStr::new)));
        }
    }

    #[tokio::test]
    async fn changes_page_command_preserves_retained_journal_and_workspace() {
        let root = tempfile::tempdir().unwrap();
        let database = root.path().join("journal.sqlite3");
        let run = argentum_domain::RunId::new_v4();
        let store = argentum_store::Store::open(&database).unwrap();
        let scope = store.resolve_workspace(root.path()).unwrap();
        let operation_id = argentum_domain::ChangeOperationId::new_v4();
        store
            .prepare_change_operation(&argentum_store::PreparedChangeOperation {
                operation_id,
                workspace_key: scope.workspace_key.clone(),
                project_id: scope.snapshot.project.id,
                session_id: scope.snapshot.active_session_id.unwrap(),
                run_id: run,
                relative_path: "historical-only.txt".into(),
                kind: argentum_domain::FileChangeKind::Added,
                origin: argentum_domain::FileChangeOrigin::ToolCall,
                before: None,
                after: Some(argentum_domain::FileSnapshotRef {
                    digest: argentum_domain::Sha256Digest(
                        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into(),
                    ),
                    size_bytes: 0,
                    retained: true,
                }),
                before_bytes: None,
                after_bytes: Some(Vec::new()),
                additions: 0,
                removals: 0,
                line_count_availability: argentum_domain::LineCountAvailability::Unknown,
                restored_from: None,
            })
            .unwrap();
        drop(store);
        std::fs::write(
            root.path().join("preserved-source.rs"),
            b"// retained source\n",
        )
        .unwrap();
        let files = || {
            let mut files = std::fs::read_dir(root.path())
                .unwrap()
                .filter_map(|entry| {
                    let path = entry.unwrap().path();
                    let name = path.file_name().unwrap().to_owned();
                    // A normal read-only WAL connection can create coordination files.
                    // SHM contains read locks, not journal records. This fixture has
                    // no concurrent writer: any WAL frames would violate preservation.
                    if name == "journal.sqlite3-shm" {
                        assert_eq!(std::fs::metadata(&path).unwrap().len(), 32768);
                        return None;
                    }
                    if name == "journal.sqlite3-wal" {
                        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
                        return None;
                    }
                    Some((name, std::fs::read(&path).unwrap()))
                })
                .collect::<Vec<_>>();
            files.sort_by(|a, b| a.0.cmp(&b.0));
            files
        };
        let before = files();
        for json in [true, false] {
            let bound = argentum_domain::ChangePageCursor {
                project_id: scope.snapshot.project.id,
                session_id: scope.snapshot.active_session_id.unwrap(),
                run_id: run,
                stamp: 0,
                sequence: 0,
                id: operation_id,
            };
            for foreign in [
                argentum_domain::ChangePageCursor {
                    project_id: argentum_domain::ProjectId::new_v4(),
                    ..bound.clone()
                },
                argentum_domain::ChangePageCursor {
                    session_id: argentum_domain::SessionId::new_v4(),
                    ..bound.clone()
                },
                argentum_domain::ChangePageCursor {
                    run_id: argentum_domain::RunId::new_v4(),
                    ..bound.clone()
                },
            ] {
                assert!(run_changes_command(
                    CommonOptions {
                        workspace: root.path().to_path_buf(),
                        database: Some(database.clone()),
                        ..CommonOptions::isolated()
                    },
                    ChangeAction::Page {
                        run_id: run,
                        limit: 1,
                        cursor: Some(serde_json::to_string(&foreign).unwrap()),
                    },
                    json,
                )
                .await
                .is_err());
                assert!(
                    files() == before,
                    "rejected cursor changed retained storage"
                );
            }
            run_changes_command(
                CommonOptions {
                    workspace: root.path().to_path_buf(),
                    database: Some(database.clone()),
                    ..CommonOptions::isolated()
                },
                ChangeAction::Page {
                    run_id: run,
                    limit: 1,
                    cursor: None,
                },
                json,
            )
            .await
            .unwrap();
            assert!(files() == before, "inspection changed retained storage");
            assert!(!root.path().join("historical-only.txt").exists());
            let store = argentum_store::Store::open_existing_read_only(&database).unwrap();
            let page = store
                .change_page(
                    scope.snapshot.project.id,
                    scope.snapshot.active_session_id.unwrap(),
                    run,
                    1,
                    None,
                )
                .unwrap();
            assert_eq!(page.items.len(), 1);
            assert_eq!(page.items[0].operation_id, Some(operation_id));
            assert_eq!(page.items[0].file_change_id, None);
            assert_eq!(page.items[0].id, operation_id);
            assert_eq!(page.items[0].path, "historical-only.txt");
            assert_eq!(page.items[0].kind, "created");
            assert_eq!(page.items[0].state, "prepared");
            assert!(page.complete);
            assert!(page.next_cursor.is_none());
            assert!(files() == before, "journal read changed retained storage");
        }
    }

    #[test]
    fn f21a_diagnostics_parser_requires_run_id_and_json_is_explicit() {
        let run = argentum_domain::RunId::new_v4();
        assert!(matches!(
            parse_args(["diagnostics", &run.to_string(), "--json"]).unwrap(),
            Arguments::Diagnostics { run_id, json: true, .. } if run_id == run
        ));
        assert!(matches!(
            parse_args(["diagnostics", &run.to_string()]).unwrap(),
            Arguments::Diagnostics { run_id, json: false, .. } if run_id == run
        ));
        assert!(parse_args(["diagnostics"]).is_err());
        assert!(parse_args(["diagnostics", "not-a-run"]).is_err());
    }

    #[test]
    fn local_entry_names_distinguish_coding_from_explicit_text_only() {
        assert!(matches!(
            parse_args(["local-chat"]).unwrap(),
            Arguments::LocalChat {
                text_only: false,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["local-text"]).unwrap(),
            Arguments::LocalChat {
                text_only: true,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn configured_local_setup_selects_coding_and_uncapped_context_bound_budget() {
        let root = tempfile::tempdir().unwrap();
        let config = HostConfig::in_memory(root.path()).with_local_runtime(
            argentum_providers::LocalRuntimeConfig::new(
                root.path().join("unused-bundle.zip"),
                root.path().join("models"),
            )
            .unwrap(),
        );
        let mut host = start_active_host(config).await.unwrap();
        let state = SetupState::new(OnboardingSnapshot::initial());
        for action in ["local", "llama-cpp"] {
            let input = format!("{action}\n");
            let mut reader = BufReader::new(input.as_bytes());
            let mut writer = Vec::new();
            let choice = prompt_provider_with_credentials(
                &host,
                &state,
                &mut reader,
                &mut writer,
                false,
                &mut |_| panic!("local coding requested a key"),
            )
            .await
            .unwrap();
            assert!(
                matches!(choice,ProviderChoice::Coding(AppCommand::SetOnboardingProvider{provider_id}) if provider_id=="llama-cpp")
            );
            let output = String::from_utf8(writer).unwrap();
            assert!(output.contains("[coding supported]"));
            assert!(output.contains("Use llama.cpp coding (tools enabled"));
            assert!(!output.contains("text-only"));
            assert!(!output.contains("no coding tools"));
        }
        assert!(ensure_local_coding_budget(&host).unwrap());
        let budget = host.selected_model_budget().unwrap().unwrap();
        assert_eq!(
            (
                budget.usable_context_tokens,
                budget.maximum_output_tokens,
                budget.requested_output_tokens
            ),
            (8192, 8191, 0)
        );
        assert_eq!(host.execution_policy().unwrap().profile_id, "guided");
        assert!(!host.local_runtime_active("Qwen3.5-0.8B-Q8_0.gguf").await);
        host.shutdown().await.unwrap();
    }

    #[derive(Default)]
    struct FixtureSecrets(Mutex<std::collections::BTreeMap<String, SecretValue>>);
    impl argentum_platform::SecretStore for FixtureSecrets {
        fn get(&self, key: &str) -> Result<Option<SecretValue>, argentum_platform::PlatformError> {
            Ok(self.0.lock().unwrap().get(key).cloned())
        }
        fn set(
            &self,
            key: &str,
            value: SecretValue,
        ) -> Result<(), argentum_platform::PlatformError> {
            self.0.lock().unwrap().insert(key.into(), value);
            Ok(())
        }
        fn delete(&self, key: &str) -> Result<(), argentum_platform::PlatformError> {
            self.0.lock().unwrap().remove(key);
            Ok(())
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "explicit synthetic terminal and temporary OS secret-store check"]
    async fn f20c_entry_native_hidden_setup_round_trip() {
        use argentum_platform::{OsSecretStore, SecretStore};
        assert!(io::stdin().is_terminal() && io::stdout().is_terminal());
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(OsSecretStore::new(format!(
            "com.argentum.synthetic-entry-{}",
            argentum_domain::RunId::new_v4()
        )));
        struct Cleanup(Arc<OsSecretStore>);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete("provider/minimax");
            }
        }
        let _cleanup = Cleanup(store.clone());
        assert!(store.get("provider/minimax").unwrap().is_none());
        let mut host = start_active_host(
            HostConfig::in_memory(directory.path()).with_secret_store(store.clone()),
        )
        .await
        .unwrap();
        let state = SetupState::new(OnboardingSnapshot::initial());
        let mut reader = BufReader::new(tokio::io::stdin());
        let mut writer = tokio::io::stdout();
        println!("SYNTHETIC ONLY. Use minimax, y, and the synthetic key supplied by the test operator. No provider request is made. The separate OS test entry is deleted afterward.");
        let choice = prompt_provider_with_credentials(
            &host,
            &state,
            &mut reader,
            &mut writer,
            true,
            &mut prompt_provider_secret,
        )
        .await
        .unwrap();
        assert!(matches!(choice, ProviderChoice::Coding(_)));
        let saved = store.get("provider/minimax").unwrap().unwrap();
        assert!(
            saved.expose() == "F20C-SYNTHETIC-ENTRY-NOT-REAL",
            "secret did not match the synthetic fixture; value withheld"
        );
        let reply = read_setup_line(
            &mut reader,
            &mut writer,
            "Echo restored. Type ready and Enter: ",
        )
        .await
        .unwrap();
        assert_eq!(reply, "ready");
        host.shutdown().await.unwrap();
        store.delete("provider/minimax").unwrap();
        assert!(store.get("provider/minimax").unwrap().is_none());
        println!(
            "Synthetic hidden input, secure-store round-trip, deletion and restored input passed."
        );
    }

    #[tokio::test]
    async fn f20c_entry_key_cancel_keeps_setup_open_then_saves_without_disclosure() {
        let directory = tempfile::tempdir().unwrap();
        let mut host = start_active_host(
            HostConfig::in_memory(directory.path())
                .with_secret_store(Arc::new(FixtureSecrets::default())),
        )
        .await
        .unwrap();
        let mut state = SetupState::new(OnboardingSnapshot::initial());
        state
            .apply(argentum_cli::onboarding::SetupAction::SelectGuidance {
                level: GuidanceLevel::Guided,
            })
            .unwrap();
        let mut reader = BufReader::new(&b"minimax\ny\nminimax\ny\n"[..]);
        let mut writer = Vec::new();
        let mut calls = 0;
        let choice = prompt_provider_with_credentials(
            &host,
            &state,
            &mut reader,
            &mut writer,
            true,
            &mut |id| {
                assert_eq!(id, "minimax");
                calls += 1;
                if calls == 1 {
                    Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "synthetic cancellation",
                    ))
                } else {
                    Ok(SecretValue::new("F20C-SYNTHETIC-KEY-NEVER-REAL"))
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(calls, 2);
        assert!(
            matches!(choice, ProviderChoice::Coding(AppCommand::SetOnboardingProvider { provider_id }) if provider_id == "minimax")
        );
        assert!(host.provider_credential_configured("minimax"));
        let output = String::from_utf8(writer).unwrap();
        assert!(output.contains("setup is still open") && output.contains("Key saved securely"));
        assert!(!output.contains("F20C-SYNTHETIC-KEY"));
        assert!(!serde_json::to_string(&host.onboarding_snapshot().unwrap())
            .unwrap()
            .contains("F20C-SYNTHETIC-KEY"));
        host.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn f20c_entry_local_alias_is_visible_selected_and_does_not_prompt_for_keys() {
        for action in ["local", "llama-cpp", ""] {
            let directory = tempfile::tempdir().unwrap();
            let mut host = start_active_host(HostConfig::in_memory(directory.path()))
                .await
                .unwrap();
            let state = SetupState::new(OnboardingSnapshot::initial());
            let input = format!("{action}\ny\n");
            let mut reader = BufReader::new(input.as_bytes());
            let mut writer = Vec::new();
            let choice = prompt_provider_with_credentials(
                &host,
                &state,
                &mut reader,
                &mut writer,
                false,
                &mut |_| panic!("local route asked for a key"),
            )
            .await
            .unwrap();
            assert!(matches!(choice, ProviderChoice::LocalChat));
            assert!(selected_profile_needs_local_text(&host).unwrap());
            let output = String::from_utf8(writer).unwrap();
            assert!(
                output.contains("[llama-cpp]")
                    && output.contains("local text chat; no coding tools")
            );
            assert!(!output.contains("tool-template and parser contract"));
            host.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn f20c_entry_completed_setup_preserves_the_selected_text_only_route() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("state.db");
        {
            let store = Store::open(&database).unwrap();
            let scope = store.resolve_workspace(directory.path()).unwrap().snapshot;
            store
                .save_onboarding(
                    scope.project.id,
                    &OnboardingSnapshot::legacy_complete(
                        "llama-cpp",
                        "Qwen3.5-0.8B-Q8_0.gguf",
                        scope.project.workspace_root,
                        "guided",
                    ),
                )
                .unwrap();
        }
        let mut config = HostConfig::in_memory(directory.path());
        config.database = Some(database);
        let host = start_active_host(config).await.unwrap();
        let mut reader = BufReader::new(&b""[..]);
        let mut writer = Vec::new();
        let options = CommonOptions::default();
        let mut prepared =
            ensure_onboarding_with_io(host, options, &mut reader, &mut writer, false)
                .await
                .unwrap();
        assert!(prepared.local_chat);
        assert!(writer.is_empty(), "completed setup restarted the wizard");
        prepared.host.shutdown().await.unwrap();
    }

    #[test]
    fn synthetic_diagnostic_requires_explicit_arming_and_no_host_options() {
        assert!(matches!(
            parse_args([
                "terminal-diagnostic",
                "--synthetic",
                "--output",
                "C:\\temp\\new-trace.jsonl"
            ])
            .unwrap(),
            Arguments::TerminalDiagnostic { .. }
        ));
        assert!(parse_args([
            "terminal-diagnostic",
            "--output",
            "C:\\temp\\new-trace.jsonl"
        ])
        .is_err());
        assert!(parse_args([
            "terminal-diagnostic",
            "--synthetic",
            "--output",
            "C:\\temp\\new-trace.jsonl",
            "--workspace",
            "C:\\private"
        ])
        .is_err());
    }

    #[test]
    fn staging_artifact_directory_is_not_used_as_the_implicit_workspace() {
        let root = PathBuf::from(test_abs(r"C:\", "/"));
        let staging = root
            .join("argentum")
            .join("artifacts")
            .join("windows-cli")
            .join("20260912-175637");
        assert_eq!(
            avoid_staging_artifact_workspace(staging),
            root.join("argentum")
        );
        let ordinary = root.join("projects").join("fixture");
        assert_eq!(avoid_staging_artifact_workspace(ordinary.clone()), ordinary);
    }

    #[test]
    fn machine_and_noninteractive_modes_cannot_claim_direct_local_user_authority() {
        assert!(direct_local_user_interaction(false, false, true, true));
        assert!(!direct_local_user_interaction(true, false, true, true));
        assert!(!direct_local_user_interaction(false, true, true, true));
        assert!(!direct_local_user_interaction(false, false, false, true));
        assert!(!direct_local_user_interaction(false, false, true, false));
    }

    #[test]
    fn local_runtime_launch_plan_displays_the_digest_bound_model_maximum() {
        let mut plan = LocalRuntimeLaunchPlan {
            runtime_id: "llama-cpp".into(),
            runtime_version: "v0.3.0".into(),
            runtime_bundle_sha256: "a".repeat(64),
            executable_sha256: "b".repeat(64),
            program: PathBuf::from(r"C:\runtime\llama-server.exe"),
            arguments: vec!["--offline".into()],
            environment_sha256: argentum_domain::Sha256Digest("c".repeat(64)),
            model: "model.gguf".into(),
            model_path: PathBuf::from(r"C:\models\model.gguf"),
            model_sha256: "d".repeat(64),
            model_size_bytes: 4,
            auxiliary_model_files: vec![argentum_providers::LocalRuntimeAuxiliaryFile {
                kind: argentum_providers::LocalModelComponentKind::Mmproj,
                path: PathBuf::from(r"C:\models\mmproj.gguf"),
                sha256: "e".repeat(64),
                size_bytes: 3,
            }],
            max_model_bytes: 64 * 1024 * 1024,
            managed_active_process_limit: 4,
            managed_cpu_rate_percent: 95,
            managed_process_memory_bytes: 4 * 1024 * 1024 * 1024,
            managed_job_memory_bytes: 4 * 1024 * 1024 * 1024,
            managed_output_hash_limit: 4 * 1024 * 1024,
            generation: 1,
            epoch: "epoch".into(),
            host: "127.0.0.1".into(),
            port: 43_123,
            api_prefix: "/argentum/generation-1/epoch".into(),
            context_tokens: 8_192,
            gpu_layer_policy: "llama.cpp memory fit".into(),
            disabled_features: vec!["web-ui".into()],
        };

        let first_digest = plan.digest();
        let first_display = format_local_runtime_launch_plan(&plan);
        assert!(first_display.contains("Model maximum bytes: 67108864"));
        assert!(first_display.contains("Adapter files: 1"));
        assert!(first_display.contains(r"mmproj: 3 bytes, SHA-256"));
        // Adapters are listed with the model, not among the process arguments.
        assert!(
            first_display.find("mmproj: 3 bytes").unwrap()
                < first_display.find("Exact process arguments:").unwrap()
        );
        assert!(first_display.contains(r"C:\models\mmproj.gguf"));
        assert!(first_display.contains("Managed active process limit: 4"));
        assert!(first_display.contains("Managed CPU rate percent: 95"));
        assert!(first_display.contains("Managed process memory bytes: 4294967296"));
        assert!(first_display.contains("Managed job memory bytes: 4294967296"));
        assert!(first_display.contains("Managed output hash bytes per stream: 4194304"));

        plan.max_model_bytes = 128 * 1024 * 1024;
        assert_ne!(plan.digest(), first_digest);
        assert!(format_local_runtime_launch_plan(&plan).contains("Model maximum bytes: 134217728"));
        let mut digest = plan.digest();
        plan.managed_active_process_limit = 3;
        assert_ne!(plan.digest(), digest);
        digest = plan.digest();
        plan.managed_cpu_rate_percent = 94;
        assert_ne!(plan.digest(), digest);
        digest = plan.digest();
        plan.managed_process_memory_bytes += 1;
        assert_ne!(plan.digest(), digest);
        digest = plan.digest();
        plan.managed_job_memory_bytes += 1;
        assert_ne!(plan.digest(), digest);
        digest = plan.digest();
        plan.managed_output_hash_limit += 1;
        assert_ne!(plan.digest(), digest);
    }

    #[tokio::test]
    async fn declining_runtime_setup_creates_no_runtime_bundle() {
        let directory = tempfile::tempdir().expect("runtime root");
        let root = directory.path().join("runtimes");
        let offer = local_runtime_offers()[0];
        let expected = local_runtime_bundle_path(&root, &offer).expect("bundle path");
        let mut reader = BufReader::new(&b"\n"[..]);
        let (mut writer, mut output_reader) = tokio::io::duplex(16 * 1024);

        prompt_local_runtime_install(&mut reader, &mut writer, true, &root)
            .await
            .expect("declined runtime setup");
        drop(writer);
        let mut output = Vec::new();
        output_reader
            .read_to_end(&mut output)
            .await
            .expect("setup output");

        assert!(!expected.exists());
        assert!(String::from_utf8(output)
            .expect("utf8 setup output")
            .contains("was not downloaded"));
    }

    #[tokio::test]
    async fn declining_local_runtime_activation_mints_no_ticket_and_keeps_cli_usable() {
        let (issuer, verifier, generation) =
            argentum_security::host_authority_channel().expect("authority channel");
        let broker = Arc::new(
            argentum_platform::PlatformAuthorityBroker::bootstrap(generation.clone())
                .await
                .expect("platform authority"),
        );
        let config = argentum_providers::LocalRuntimeConfig::new(
            std::env::temp_dir()
                .join("argentum-test")
                .join("bundle.zip"),
            std::env::temp_dir().join("argentum-test").join("models"),
        )
        .expect("test runtime config");
        let (module, control) = argentum_providers::local_runtime_test_fixture(config, broker);
        let profile = argentum_domain::ProviderProfile {
            id: "llama-cpp".into(),
            label: "llama.cpp".into(),
            kind: argentum_domain::ProviderKind::LocalLlamaCpp,
            endpoint: "local://llama-cpp/".into(),
            model: "model.gguf".into(),
            selected: true,
        };
        let ticket_calls = Arc::new(AtomicUsize::new(0));
        let ticket_probe = Arc::clone(&ticket_calls);
        let mut reader = BufReader::new(&b"no\n"[..]);
        let (mut writer, mut output_reader) = tokio::io::duplex(16 * 1024);
        let prepare_module = Arc::clone(&module);
        let activate_module = Arc::clone(&module);

        let activated = run_local_runtime_terminal_activation(
            "model.gguf",
            &mut reader,
            &mut writer,
            move || async move { prepare_module.prepare(&profile).await },
            move |plan| {
                ticket_probe.fetch_add(1, Ordering::SeqCst);
                let action = argentum_security::LocalAuthorityAction::ActivateLocalRuntime {
                    plan: plan.digest(),
                };
                let ticket = issuer
                    .issue(action.clone(), generation.clone())
                    .map_err(|_| argentum_providers::ProviderError::LocalRuntimeApprovalDenied)?;
                let proof = verifier
                    .consume(ticket, &action, generation)
                    .map_err(|_| argentum_providers::ProviderError::LocalRuntimeApprovalDenied)?;
                LocalRuntimeLaunchApproval::bind(plan, proof)
            },
            move |prepared, approval| async move {
                activate_module
                    .activate(
                        prepared,
                        Some(approval),
                        tokio_util::sync::CancellationToken::new(),
                    )
                    .await
            },
        )
        .await
        .expect("declined launch ceremony");
        drop(writer);
        let mut output = Vec::new();
        output_reader
            .read_to_end(&mut output)
            .await
            .expect("ceremony output");

        assert!(!activated);
        assert_eq!(ticket_calls.load(Ordering::SeqCst), 0);
        assert_eq!(control.launcher_call_count(), 0);
        assert_eq!(control.listener_call_count(), 0);
        assert_eq!(control.network_call_count(), 0);
        assert_eq!(control.provider_call_count(), 0);
        assert!(String::from_utf8(output)
            .expect("utf8 ceremony output")
            .contains("was not started"));

        let workspace = tempfile::tempdir().expect("workspace");
        let mut host = start_active_host(HostConfig::in_memory(workspace.path()))
            .await
            .expect("ordinary host");
        host.client()
            .dispatch(AppCommand::NewSession)
            .await
            .expect("ordinary CLI flow after decline");
        host.shutdown().await.expect("host shutdown");
    }

    #[test]
    fn serve_protocol_has_no_local_runtime_start_option() {
        assert!(parse_args(["serve", "--start-local-runtime"]).is_err());
        assert!(parse_args(["serve", "--json"]).is_err());
    }

    #[tokio::test]
    async fn active_cli_host_uses_composed_runtime_lifecycle() {
        let workspace = tempfile::tempdir().expect("workspace");
        let mut host = start_active_host(HostConfig::in_memory(workspace.path()))
            .await
            .expect("active host");

        let lifecycle = host
            .harness_lifecycle_snapshot()
            .await
            .expect("active lifecycle");
        assert_eq!(lifecycle.generation(), 1);
        assert_eq!(lifecycle.module_ids()[0], "first-party.review-diff");
        host.shutdown().await.expect("active host shutdown");
    }

    #[tokio::test]
    async fn one_shot_active_host_unmounts_after_operation() {
        let workspace = tempfile::tempdir().expect("workspace");
        let observed_host = Arc::new(Mutex::new(None));
        let capture = Arc::clone(&observed_host);

        with_one_shot_host(HostConfig::in_memory(workspace.path()), move |host| {
            let capture = Arc::clone(&capture);
            Box::pin(async move {
                let lifecycle = host
                    .harness_lifecycle_snapshot()
                    .await
                    .expect("mounted lifecycle");
                assert_eq!(lifecycle.module_ids()[0], "first-party.review-diff");
                *capture.lock().expect("observed host lock") = Some(host.lifecycle_observer());
                Ok::<(), Box<dyn std::error::Error>>(())
            })
        })
        .await
        .expect("one-shot host operation");

        let observer = observed_host
            .lock()
            .expect("observed host lock")
            .clone()
            .expect("observed host");
        assert!(observer
            .harness_lifecycle_snapshot()
            .await
            .expect("unmounted lifecycle")
            .module_ids()
            .is_empty());
    }

    #[tokio::test]
    async fn failed_setup_flow_unmounts_its_owned_host() {
        let workspace = tempfile::tempdir().expect("workspace");
        let host = start_active_host(HostConfig::in_memory(workspace.path()))
            .await
            .expect("active host");
        let observer = host.lifecycle_observer();
        let mut reader = BufReader::new(&b""[..]);
        let mut writer = tokio::io::sink();
        let options = CommonOptions {
            workspace: workspace.path().to_path_buf(),
            ..CommonOptions::default()
        };

        let result =
            run_setup_flow(host, options, &mut reader, &mut writer, false, false, false).await;

        assert!(result.is_err());
        assert!(observer
            .harness_lifecycle_snapshot()
            .await
            .expect("unmounted lifecycle")
            .module_ids()
            .is_empty());
    }

    #[test]
    fn parses_run_and_common_options() {
        let parsed = parse_args([
            "run",
            "--workspace",
            "workspace",
            "--database",
            "state.db",
            "--json",
            "--prompt",
            "inspect",
        ])
        .expect("arguments");
        match parsed {
            Arguments::Run {
                options,
                prompt,
                json,
                goal_id: _,
                skill,
                ..
            } => {
                assert_eq!(options.workspace, PathBuf::from("workspace"));
                assert_eq!(options.database, Some(PathBuf::from("state.db")));
                assert_eq!(prompt, "inspect");
                assert_eq!(skill, None);
                assert!(json);
            }
            argument => panic!("unexpected arguments: {argument:?}"),
        }
    }

    #[test]
    fn parses_explicit_skill_run_and_inspection_commands() {
        let run = parse_args([
            "run",
            "--prompt",
            "inspect",
            "--skill",
            "rust-fix-and-verify",
        ])
        .expect("skill run arguments");
        assert!(matches!(
            run,
            Arguments::Run {
                skill: Some(name),
                ..
            } if name == "rust-fix-and-verify"
        ));

        let inspect = parse_args(["skills", "inspect", "rust-fix-and-verify", "--json"])
            .expect("skill inspect arguments");
        assert!(matches!(
            inspect,
            Arguments::Skills {
                action: SkillAction::Inspect { name },
                json: true,
                ..
            } if name == "rust-fix-and-verify"
        ));
    }

    #[test]
    fn parses_final_result_run_and_read_only_lookup() {
        let run = parse_args([
            "run",
            "--final-result",
            "--prompt",
            "read and test",
            "--workspace",
            "workspace",
        ])
        .expect("final result run arguments");
        assert!(matches!(
            run,
            Arguments::Run {
                final_result: true,
                json: false,
                prompt,
                ..
            } if prompt == "read and test"
        ));

        let run_id = "00000000-0000-0000-0000-0000000000f8";
        assert!(matches!(
            parse_args(["result", run_id]).expect("result lookup arguments"),
            Arguments::Result { run_id: parsed, .. } if parsed.to_string() == run_id
        ));
        assert!(parse_args(["run", "--final-result", "--json", "--prompt", "task"]).is_err());
        let schema_run = parse_args([
            "run",
            "--final-result",
            "--answer-schema",
            "contracts/answer.schema.json",
            "--answer-schema-sha256",
            &"ab".repeat(32),
            "--prompt",
            "task",
        ])
        .expect("schema-contracted final result arguments");
        assert!(matches!(
            schema_run,
            Arguments::Run {
                final_result: true,
                answer_schema: Some(path),
                answer_schema_sha256: Some(argentum_domain::Sha256Digest(digest)),
                ..
            } if path == "contracts/answer.schema.json" && digest == "ab".repeat(32)
        ));
        assert!(parse_args(["run", "--answer-schema", "answer.json", "--prompt", "task"]).is_err());
        assert!(parse_args([
            "run",
            "--final-result",
            "--answer-schema-sha256",
            &"ab".repeat(32),
            "--prompt",
            "task"
        ])
        .is_err());
        assert!(parse_args(["result", run_id, "--json"]).is_err());
    }

    #[test]
    fn parses_interactive_launch_and_non_tty_mode() {
        let empty = parse_args(std::iter::empty::<&str>()).expect("default launch");
        assert!(!matches!(empty, Arguments::Help(_)));

        let chat = parse_args(["chat"]).expect("chat launch");
        assert!(!matches!(chat, Arguments::Help(_)));

        assert!(parse_args(["--non-interactive"]).is_ok());
        #[cfg(not(feature = "benchmark-unattended"))]
        assert_eq!(
            version_line(),
            concat!("argentum ", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn parses_setup_with_non_interactive_and_json_options() {
        assert!(matches!(
            parse_args(["setup", "--non-interactive", "--json"]).expect("setup arguments"),
            Arguments::Setup {
                options: CommonOptions {
                    non_interactive: true,
                    ..
                },
                json: true,
            }
        ));
        assert!(parse_args(["setup", "--prompt", "unexpected"]).is_err());
    }

    #[tokio::test]
    async fn setup_input_is_bounded_and_preserves_the_following_line() {
        let mut input = vec![b'a'; MAX_ONBOARDING_INPUT_BYTES + 1];
        input.push(b'\n');
        input.extend_from_slice(b"next\n");
        let mut reader = BufReader::new(input.as_slice());
        let mut writer = tokio::io::sink();
        let error = read_setup_line(&mut reader, &mut writer, "")
            .await
            .expect_err("oversized setup input");
        assert!(error.to_string().contains("size limit"));

        let mut reader = BufReader::new(&b"first\nsecond\n"[..]);
        let first = read_setup_line(&mut reader, &mut writer, "")
            .await
            .expect("first bounded line");
        let second = read_setup_line(&mut reader, &mut writer, "")
            .await
            .expect("second bounded line");
        assert_eq!(first, "first");
        assert_eq!(second, "second");
    }

    #[test]
    fn rejects_missing_values_and_unknown_options() {
        assert!(parse_args(["run", "--prompt"]).is_err());
        assert!(parse_args(["status", "--unknown"]).is_err());
    }

    #[test]
    fn local_commands_parse_and_reject_misuse() {
        use argentum_cli::local_setup::LocalCommand;
        assert!(matches!(
            parse_args(["local", "status"]),
            Ok(Arguments::Local {
                command: LocalCommand::Status { json: false }
            })
        ));
        assert!(matches!(
            parse_args(["local", "models", "--json"]),
            Ok(Arguments::Local {
                command: LocalCommand::Models { json: true }
            })
        ));
        assert!(matches!(
            parse_args(["local", "install-runtime", "--yes"]),
            Ok(Arguments::Local {
                command: LocalCommand::InstallRuntime { yes: true }
            })
        ));
        assert!(matches!(
            parse_args(["local", "download", "Qwen3.5-4B-Q4_K_M.gguf"]),
            Ok(Arguments::Local {
                command: LocalCommand::Download { yes: false, .. }
            })
        ));
        for bad in [
            vec!["local"],
            vec!["local", "download"],
            vec!["local", "install-runtime", "--json"],
            vec!["local", "wipe"],
        ] {
            assert!(parse_args(bad.clone()).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn device_commands_parse() {
        assert!(matches!(
            parse_args(["device", "show", "--json"]),
            Ok(Arguments::Device {
                action: DeviceAction::Show,
                json: true
            })
        ));
        assert!(matches!(
            parse_args(["device", "forget", "3f2a-91bc-07de-55a1-c004"]),
            Ok(Arguments::Device {
                action: DeviceAction::Forget(fingerprint),
                json: false
            }) if fingerprint == "3f2a-91bc-07de-55a1-c004"
        ));
        assert!(matches!(
            parse_args(["device", "pair", "--listen"]),
            Ok(Arguments::Device {
                action: DeviceAction::Pair {
                    peer: PairPeer::Listen(argentum_cli::pairing::PAIRING_PORT),
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            parse_args(["device", "pair", "--connect", "192.168.1.20:47910", "--name", "Phone"]),
            Ok(Arguments::Device {
                action: DeviceAction::Pair {
                    peer: PairPeer::Connect(address),
                    name,
                },
                ..
            }) if address == "192.168.1.20:47910" && name == "Phone"
        ));
        assert!(matches!(
            parse_args(["device", "serve"]),
            Ok(Arguments::Device {
                action: DeviceAction::Serve(argentum_cli::remote_server::SESSION_PORT),
                json: false,
            })
        ));
        assert!(matches!(
            parse_args(["device", "connect", "192.168.1.20"]),
            Ok(Arguments::Device {
                action: DeviceAction::Connect(address),
                json: false,
            }) if address == "192.168.1.20:47911"
        ));
        assert!(parse_args(["device", "serve", "--json"]).is_err());
        assert!(parse_args(["device", "pair"]).is_err());
        assert!(parse_args(["device", "pair", "--listen", "--json"]).is_err());
        assert!(parse_args(["device"]).is_err());
        assert!(parse_args(["device", "forget"]).is_err());
    }

    #[test]
    fn parses_version_and_session_commands() {
        assert!(matches!(
            parse_args(["--version"]).expect("version"),
            Arguments::Version
        ));
        assert!(matches!(
            parse_args(["version"]).expect("version subcommand"),
            Arguments::Version
        ));
        assert!(matches!(
            parse_args(["sessions", "--json"]).expect("sessions"),
            Arguments::Sessions { json: true, .. }
        ));
        let session_id = "00000000-0000-0000-0000-000000000071";
        assert!(matches!(
            parse_args(["session", "select", session_id]).expect("session select"),
            Arguments::SessionSelect { session_id: parsed, .. }
                if parsed.to_string() == session_id
        ));
        assert!(matches!(
            parse_args(["sessions", "--query", "100%", "--archived", "--limit", "3"])
                .expect("session list query"),
            Arguments::Sessions {
                query,
                filter: SessionArchiveFilter::Archived,
                limit: 3,
                ..
            } if query == "100%"
        ));
        assert!(matches!(
            parse_args(["session", "title", session_id, "Unicode title"])
                .expect("session title"),
            Arguments::SessionOrganize {
                action: SessionAction::Title { session_id: parsed, title },
                ..
            } if parsed.to_string() == session_id && title == "Unicode title"
        ));
        assert!(matches!(
            parse_args(["session", "unarchive", session_id]).expect("session unarchive"),
            Arguments::SessionOrganize {
                action: SessionAction::Archive { session_id: parsed, archived: false },
                ..
            } if parsed.to_string() == session_id
        ));
        assert!(matches!(
            parse_args(["session", "fork", session_id, "--title", "Focused branch", "--json"])
                .expect("session fork"),
            Arguments::SessionFork {
                source_session_id: parsed,
                title,
                json: true,
                ..
            } if parsed.to_string() == session_id && title == "Focused branch"
        ));
        let run_id = "22222222-2222-4222-8222-222222222222";
        assert!(matches!(
            parse_args(["session", "fork", session_id, "--title", "Next", "--through", run_id])
                .expect("a fork at a message"),
            Arguments::SessionFork { through: Some(run), .. } if run.to_string() == run_id
        ));
        for (word, plans) in [("on", true), ("off", false)] {
            assert!(matches!(
                parse_args(["session", "plan", session_id, word]).expect("session plan"),
                Arguments::SessionOrganize {
                    action: SessionAction::PlanFirst { on, .. },
                    ..
                } if on == plans
            ));
        }
        assert!(parse_args(["session", "plan", session_id]).is_err());
        assert!(matches!(
            parse_args(["run", "--plan", "--prompt", "Look"]).expect("a plan"),
            Arguments::Run {
                plan: Some(PlanStep::First),
                ..
            }
        ));
        assert!(parse_args(["run", "--plan"]).is_err());
        assert!(matches!(
            parse_args(["run", "--start-work"]).expect("the work"),
            Arguments::Run { plan: Some(PlanStep::Start), prompt, .. }
                if prompt == argentum_domain::session_work::CARRY_OUT_PLAN
        ));
        for wrong in ["--plan", "--final-result"] {
            assert!(parse_args(["run", "--start-work", wrong]).is_err());
        }
        for (action, left_out) in [("leave-out", true), ("include", false)] {
            assert!(matches!(
                parse_args(["session", action, session_id, run_id]).expect("a message"),
                Arguments::SessionOrganize {
                    action: SessionAction::FromModel { left_out: found, .. },
                    ..
                } if found == left_out
            ));
        }
        assert!(matches!(
            parse_args(["session", "back", session_id, run_id]).expect("a message"),
            Arguments::SessionOrganize {
                action: SessionAction::Back { .. },
                ..
            }
        ));
        assert!(matches!(
            parse_args(["session", "bring-back", session_id]).expect("a session"),
            Arguments::SessionOrganize {
                action: SessionAction::BringBack { .. },
                ..
            }
        ));
        assert!(parse_args(["session", "back", session_id]).is_err());
        assert!(parse_args(["session", "back", session_id, "last"]).is_err());
        assert!(parse_args(["session", "fork", session_id]).is_err());
        assert!(matches!(
            parse_args(["session", "ask", session_id, "Why", "that file?", "--json"])
                .expect("a question"),
            Arguments::SessionAsk { question, json: true, .. } if question == "Why that file?"
        ));
        assert!(parse_args(["session", "ask", session_id]).is_err());
        assert!(matches!(
            parse_args(["session", "recap", session_id, "--json"]).expect("a recap"),
            Arguments::SessionRecap { json: true, .. }
        ));
        assert!(parse_args(["session", "recap"]).is_err());
        assert!(matches!(
            parse_args(["session", "undo", session_id, "--json"]).expect("a list"),
            Arguments::SessionUndo {
                call_id: None,
                json: true,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["session", "undo", session_id, session_id]).expect("an undo"),
            Arguments::SessionUndo {
                call_id: Some(_),
                json: false,
                ..
            }
        ));
        assert!(parse_args(["session", "undo", session_id, "last"]).is_err());
        let tree = |words: &[&str]| {
            let words = ["session", "worktree"].iter().chain(words);
            match parse_args(words.copied()) {
                Ok(Arguments::SessionWorktree { action, .. }) => Some(action),
                _ => None,
            }
        };
        let id: argentum_domain::SessionId = session_id.parse().expect("an ID");
        assert_eq!(tree(&[]), Some(TreeAction::List));
        assert_eq!(tree(&["always"]), Some(TreeAction::Always(true)));
        assert_eq!(tree(&[session_id]), Some(TreeAction::Show(id)));
        assert_eq!(
            tree(&[session_id, "off"]),
            Some(TreeAction::Choose(id, false))
        );
        assert_eq!(tree(&[session_id, "bring"]), Some(TreeAction::Bring(id)));
        for wrong in [&["all"][..], &[session_id, "drop"], &["bring", session_id]] {
            assert_eq!(tree(wrong), None);
        }
        assert!(matches!(
            parse_args(["run", "--worktree", "--prompt", "Look"]).expect("a run"),
            Arguments::Run { worktree: true, .. }
        ));
        assert!(parse_args(["run", "--worktree", "--start-work"]).is_err());
        assert!(parse_args(["session", "ask", session_id, " "]).is_err());
        assert!(parse_args(["version", "extra"]).is_err());
        assert!(parse_args(["session", "select", "invalid"]).is_err());
        #[cfg(not(feature = "benchmark-unattended"))]
        assert_eq!(
            version_line(),
            concat!("argentum ", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn parses_goal_lifecycle_commands_and_budgets() {
        assert!(matches!(
            parse_args([
                "goal",
                "set",
                "Ship the bounded slice",
                "--token-budget",
                "4000",
                "--tool-budget",
                "8",
                "--time-budget",
                "1800",
                "--json",
            ])
            .expect("goal set"),
            Arguments::Goal {
                action: GoalAction::Set {
                    objective,
                    token_budget: Some(4000),
                    tool_budget: Some(8),
                    time_budget_seconds: Some(1800),
                },
                json: true,
                ..
            } if objective == "Ship the bounded slice"
        ));
        assert!(matches!(
            parse_args(["goal", "status", "--json"]).expect("goal status"),
            Arguments::Goal {
                action: GoalAction::Status,
                json: true,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["goal", "pause"]).expect("goal pause"),
            Arguments::Goal {
                action: GoalAction::Pause,
                json: false,
                ..
            }
        ));
        let goal_id = "00000000-0000-0000-0000-0000000000b7";
        assert!(matches!(
            parse_args([
                "goal",
                "criteria",
                "--goal-id",
                goal_id,
                "--runners",
                "cargo-fmt-check,cargo-check-locked",
                "--owner-attestation-required",
                "--json",
            ])
            .expect("goal criteria"),
            Arguments::Goal {
                action: GoalAction::Criteria {
                    goal_id: parsed,
                    runners,
                    owner_attestation_required: true,
                },
                json: true,
                ..
            } if parsed.to_string() == goal_id
                && runners == [
                    argentum_domain::VerificationRunnerId::CargoFmtCheck,
                    argentum_domain::VerificationRunnerId::CargoCheckLocked,
                ]
        ));
        assert!(matches!(
            parse_args([
                "goal",
                "attest",
                "--goal-id",
                goal_id,
                "--summary",
                "Owner reviewed the subjective scope",
            ])
            .expect("goal attestation"),
            Arguments::Goal {
                action: GoalAction::Attest {
                    goal_id: parsed,
                    summary,
                },
                ..
            } if parsed.to_string() == goal_id
                && summary == "Owner reviewed the subjective scope"
        ));
        assert!(matches!(
            parse_args([
                "goal",
                "supervise",
                "--goal-id",
                goal_id,
                "--iterations",
                "3",
                "--elapsed-seconds",
                "600",
                "--json",
            ])
            .expect("goal supervision"),
            Arguments::Goal {
                action: GoalAction::Supervise {
                    goal_id: parsed,
                    iteration_limit: 3,
                    elapsed_seconds: 600,
                },
                json: true,
                ..
            } if parsed.to_string() == goal_id
        ));
        assert!(parse_args(["goal", "set"]).is_err());
        assert!(parse_args(["goal", "set", "Objective", "--token-budget", "0"]).is_ok());
        assert!(parse_args(["goal", "pause", "--token-budget", "10"]).is_err());
        assert!(parse_args(["goal", "criteria", "--goal-id", goal_id, "--runners", ""]).is_err());
        assert!(parse_args([
            "goal",
            "criteria",
            "--goal-id",
            goal_id,
            "--runners",
            "arbitrary-shell"
        ])
        .is_err());
        assert!(parse_args([
            "goal",
            "supervise",
            "--goal-id",
            goal_id,
            "--iterations",
            "3"
        ])
        .is_err());
    }

    #[test]
    fn phase4_parses_tool_permission_and_verification_commands() {
        assert!(matches!(
            parse_args(["tool", "list", "--json"]).expect("tool list"),
            Arguments::Tools { json: true, .. }
        ));
        assert!(matches!(
            parse_args(["permissions", "allowed", "--json"]).expect("standing approvals"),
            Arguments::Permissions {
                action: PermissionAction::Allowed,
                json: true,
                ..
            }
        ));
        assert!(parse_args(["permissions", "allowed", "extra"]).is_err());
        assert!(matches!(
            parse_args(["permissions", "list"]).expect("permission list"),
            Arguments::Permissions {
                action: PermissionAction::List,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["permissions", "select", "full-access"])
                .expect("permission select"),
            Arguments::Permissions {
                action: PermissionAction::Select { profile_id },
                ..
            } if profile_id == "full-access"
        ));
        let grant_id = "00000000-0000-0000-0000-0000000000f1";
        assert!(matches!(
            parse_args(["permissions", "revoke", grant_id]).expect("permission revoke"),
            Arguments::Permissions {
                action: PermissionAction::Revoke { grant_id: parsed },
                ..
            } if parsed.to_string() == grant_id
        ));
        assert!(matches!(
            parse_args(["verification", "list", "--json"]).expect("verification list"),
            Arguments::Verification {
                action: VerificationAction::List,
                json: true,
                ..
            }
        ));
        let run_id = "00000000-0000-0000-0000-0000000000f2";
        assert!(matches!(
            parse_args(["verification", "status", run_id]).expect("verification status"),
            Arguments::Verification {
                action: VerificationAction::Status { run_id: Some(parsed) },
                ..
            } if parsed.to_string() == run_id
        ));
        assert!(parse_args(["tool", "run"]).is_err());
        assert!(parse_args(["permissions", "select"]).is_err());
        assert!(parse_args(["permissions", "revoke", "not-an-id"]).is_err());
        assert!(parse_args(["verification", "status", "not-a-run"]).is_err());
    }

    #[test]
    fn parses_harness_inspection_presentation_and_execution_commands() {
        for (verb, expected) in [
            ("install", argentum_domain::ModuleAction::Install),
            ("enable", argentum_domain::ModuleAction::Enable),
            ("disable", argentum_domain::ModuleAction::Disable),
            ("remove", argentum_domain::ModuleAction::Remove),
        ] {
            assert!(
                matches!(parse_args(["harness", "module", "first-party.activity", verb, "--json"]).unwrap(), Arguments::Harness { action: HarnessAction::SetModule { module_id, action }, json: true, .. } if module_id == "first-party.activity" && action == expected)
            );
        }
        assert!(parse_args(["harness", "module", "first-party.activity"]).is_err());
        assert!(
            matches!(parse_args(["harness", "modules", "web"]).unwrap(), Arguments::Harness { action: HarnessAction::Modules { query }, .. } if query == "web")
        );
        assert!(parse_args(["harness", "module", "first-party.activity", "show"]).is_err());
        assert!(matches!(
            parse_args(["harness", "status", "--json"]).expect("harness status"),
            Arguments::Harness {
                action: HarnessAction::Status,
                json: true,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["harness", "code-servers", "--json"]).expect("code servers"),
            Arguments::Harness {
                action: HarnessAction::CodeServers,
                json: true,
                ..
            }
        ));
        assert!(parse_args(["harness", "code-servers", "rust"]).is_err());
        assert!(matches!(
            parse_args(["harness", "profile", "review"]).expect("harness profile"),
            Arguments::Harness {
                action: HarnessAction::SelectProfile { profile_id },
                ..
            } if profile_id == "review"
        ));
        assert!(matches!(
            parse_args(["harness", "surface", "activity", "show"]).expect("harness surface"),
            Arguments::Harness {
                action: HarnessAction::SetSurface {
                    surface: argentum_domain::SurfaceId::Activity,
                    visible: true,
                },
                ..
            }
        ));
        assert!(matches!(
            parse_args(["harness", "execution", "read-only"])
                .expect("execution profile"),
            Arguments::Harness {
                action: HarnessAction::SelectExecutionProfile { profile_id },
                ..
            } if profile_id == "read-only"
        ));
        assert!(matches!(
            parse_args([
                "harness",
                "capability",
                "tool.write-text",
                "disable",
            ])
            .expect("capability disable"),
            Arguments::Harness {
                action: HarnessAction::SetCapability {
                    capability_id,
                    enabled: false,
                },
                ..
            } if capability_id == "tool.write-text"
        ));
        assert!(matches!(
            parse_args([
                "harness",
                "module-setting",
                "web-search",
                "search-address=https://search.example/s?a=b",
            ])
            .expect("module setting"),
            Arguments::Harness {
                action: HarnessAction::SetModuleSetting { module_id, key, value },
                ..
            } if module_id == "web-search"
                && key == "search-address"
                && value == "https://search.example/s?a=b"
        ));
        assert!(parse_args(["harness", "module-setting", "web-search", "no-equals"]).is_err());
        assert!(matches!(
            parse_args([
                "harness",
                "hook",
                "add",
                "lint",
                "--point",
                "before-tool",
                "--tool",
                "execution.shell",
                "--timeout-ms",
                "5000",
                "--",
                "lint-tool",
                "--strict",
            ])
            .expect("hook add"),
            Arguments::Harness {
                action: HarnessAction::Hook(HookCliAction::Add(hook)),
                ..
            } if hook.id == "lint"
                && hook.point == argentum_domain::hooks::HookPoint::BeforeTool
                && hook.tool.as_deref() == Some("execution.shell")
                && hook.timeout_ms == 5000
                && hook.program == "lint-tool"
                && hook.args == ["--strict"]
        ));
        assert!(matches!(
            parse_args(["harness", "hook", "list", "--json"]).expect("hook list"),
            Arguments::Harness {
                action: HarnessAction::Hook(HookCliAction::List),
                json: true,
                ..
            }
        ));
        assert!(parse_args(["harness", "hook", "add", "lint", "--point", "before-tool"]).is_err());
        assert!(
            parse_args(["harness", "hook", "add", "lint", "--point", "later", "--", "x"]).is_err()
        );
        assert!(parse_args(["harness", "hook", "remove"]).is_err());
        assert!(matches!(
            parse_args([
                "run", "--prompt", "what is this?", "--image", "a.png", "--image", "b.jpg",
            ])
            .expect("run with images"),
            Arguments::Run { images, .. }
                if images == vec![std::path::PathBuf::from("a.png"), std::path::PathBuf::from("b.jpg")]
        ));
        assert!(matches!(
            task_command("p".into(), None, Vec::new()),
            AppCommand::SubmitTask { .. }
        ));
        let attachment = argentum_domain::ImageAttachment {
            name: "a.png".into(),
            data_base64: "AA==".into(),
        };
        assert!(matches!(
            task_command("p".into(), None, vec![attachment.clone()]),
            AppCommand::SubmitTaskWithImages { images, .. } if images.len() == 1
        ));
        assert!(read_image_attachments(&[std::path::PathBuf::from("missing-image.png")]).is_err());
        assert!(matches!(
            parse_args(["harness", "trajectory", "--json"]).expect("active session trajectory"),
            Arguments::Harness {
                action: HarnessAction::Trajectory { session_id: None },
                json: true,
                ..
            }
        ));
        let trajectory_session = "00000000-0000-0000-0000-0000000000a1";
        assert!(matches!(
            parse_args(["harness", "trajectory", trajectory_session])
                .expect("explicit session trajectory"),
            Arguments::Harness {
                action: HarnessAction::Trajectory { session_id: Some(session_id) },
                ..
            } if session_id.to_string() == trajectory_session
        ));
        assert!(parse_args(["harness", "surface", "terminal"]).is_err());
        assert!(parse_args(["harness", "surface", "unknown", "show"]).is_err());
        assert!(parse_args(["harness", "profile"]).is_err());
        assert!(parse_args(["harness", "execution"]).is_err());
        assert!(parse_args(["harness", "capability", "tool.read-text", "show"]).is_err());
        assert!(parse_args(["harness", "trajectory", "not-a-session"]).is_err());
    }

    #[test]
    fn parses_explicit_change_inspection_restore_and_recovery_commands() {
        let run_id = "00000000-0000-0000-0000-0000000000c1";
        let file_change_id = "00000000-0000-0000-0000-0000000000c2";
        let operation_id = "00000000-0000-0000-0000-0000000000c3";

        assert!(matches!(
            parse_args(["changes", "list", run_id, "--json"]).expect("changes list"),
            Arguments::Changes {
                action: ChangeAction::List { run_id: parsed },
                json: true,
                ..
            } if parsed.to_string() == run_id
        ));
        assert!(matches!(
            parse_args(["changes", "diff", file_change_id]).expect("changes diff"),
            Arguments::Changes {
                action: ChangeAction::Diff { file_change_id: parsed },
                ..
            } if parsed.to_string() == file_change_id
        ));
        assert!(matches!(
            parse_args(["changes", "restore", file_change_id]).expect("changes restore"),
            Arguments::Changes {
                action: ChangeAction::Restore { file_change_id: parsed },
                ..
            } if parsed.to_string() == file_change_id
        ));
        assert!(matches!(
            parse_args(["changes", "recovery"]).expect("recovery status"),
            Arguments::Changes {
                action: ChangeAction::Recovery,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["changes", "recovery", "retry", operation_id])
                .expect("recovery retry"),
            Arguments::Changes {
                action: ChangeAction::RetryRecovery { operation_id: parsed },
                ..
            } if parsed.to_string() == operation_id
        ));
        assert!(parse_args(["changes", "restore", "not-an-id"]).is_err());
        assert!(parse_args(["changes", "restore", file_change_id, "--yes"]).is_err());
    }

    #[test]
    fn parses_local_owner_recovery_commands_without_host_options() {
        let run_id = "00000000-0000-0000-0000-0000000000d1";
        let revision = "00000000-0000-0000-0000-0000000000d2";
        let database = r"C:\Argentum\state.db";
        assert!(matches!(
            parse_args(["recovery", "inspect", "--database", database, "--json"])
                .expect("recovery inspection"),
            Arguments::Recovery {
                database: parsed,
                action: RecoveryAction::Inspect,
                json: true,
            } if parsed == Path::new(database)
        ));
        assert!(matches!(
            parse_args(["recovery", "reconcile", "--database", database])
                .expect("recovery reconciliation"),
            Arguments::Recovery {
                action: RecoveryAction::Reconcile,
                json: false,
                ..
            }
        ));
        assert!(matches!(
            parse_args([
                "recovery",
                "review",
                "--run-id",
                run_id,
                "--revision",
                revision,
                "--database",
                database,
            ])
            .expect("recovery review"),
            Arguments::Recovery {
                action: RecoveryAction::Review {
                    run_id: parsed_run,
                    revision: parsed_revision,
                },
                ..
            } if parsed_run.to_string() == run_id && parsed_revision.to_string() == revision
        ));
        assert!(parse_args(["recovery", "review", "--run-id", run_id]).is_err());
        assert!(parse_args(["recovery", "inspect", "--workspace", "."]).is_err());
        assert!(parse_args(["recovery", "reconcile", "--run-id", run_id]).is_err());
    }

    #[test]
    fn parses_provider_probe_with_default_and_explicit_ids() {
        assert!(matches!(
            parse_args(["provider", "probe"]).expect("default provider probe"),
            Arguments::ProviderProbe { provider_id, json: false, .. }
                if provider_id == argentum_cli::DEFAULT_PROVIDER_ID
        ));
        assert!(matches!(
            parse_args([
                "provider",
                "probe",
                "openai-compatible",
                "--endpoint",
                "http://127.0.0.1:8080/v1",
                "--json",
            ])
            .expect("explicit provider probe"),
            Arguments::ProviderProbe { options, provider_id, json: true }
                if provider_id == "openai-compatible"
                    && options.endpoint == "http://127.0.0.1:8080/v1"
        ));
        assert!(parse_args(["provider"]).is_err());
        assert!(parse_args(["provider", "status"]).is_err());
        assert!(parse_args(["provider", "probe", "one", "two"]).is_err());
    }

    #[test]
    fn parses_desktop_look_and_run() {
        assert!(matches!(
            parse_args(["desktop", "look", "--window", "Notepad"]).unwrap(),
            Arguments::Desktop { action: DesktopAction::Look { window: Some(window) }, .. }
                if window == "Notepad"
        ));
        let steps = r#"[{"do":"set","on":"Name","text":"Ada"},{"do":"press","on":"Save"}]"#;
        let run = |window: &str, steps: &str, confirm: &str| {
            parse_args([
                "desktop",
                "run",
                "--window",
                window,
                "--steps",
                steps,
                "--confirm",
                confirm,
            ])
        };
        assert!(matches!(
            run("Notepad", steps, "Notepad").unwrap(),
            Arguments::Desktop { action: DesktopAction::Run { steps, dry_run: false, .. }, .. }
                if steps.len() == 2
        ));
        assert!(run("Notepad", steps, "Other").is_err());
        assert!(run("Notepad", "[]", "Notepad").is_err());
        assert!(run("Notepad", r#"[{"do":"set","on":"Name"}]"#, "Notepad").is_err());
        assert!(run(
            "Notepad",
            r#"[{"do":"press","on":"OK","then":1}]"#,
            "Notepad"
        )
        .is_err());
        assert!(parse_args(["desktop", "list", "--window", "Notepad"]).is_err());
        assert!(parse_args(["desktop", "look", "--steps", steps]).is_err());
    }

    #[test]
    fn parses_doctor_and_desktop_commands() {
        assert!(matches!(
            parse_args(["doctor", "--json"]).unwrap(),
            Arguments::Doctor { json: true, .. }
        ));

        assert!(matches!(
            parse_args(["desktop", "list"]).unwrap(),
            Arguments::Desktop {
                action: DesktopAction::List,
                json: false,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["desktop", "inspect", "--hwnd", "0x1234", "--depth", "3"]).unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Inspect { hwnd, depth },
                ..
            } if hwnd == "0x1234" && depth == 3
        ));
        assert!(matches!(
            parse_args([
                "desktop",
                "invoke",
                "--hwnd",
                "0x1234",
                "--element",
                "path=0/1",
                "--confirm",
                "0x1234",
                "--json"
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Invoke {
                    hwnd,
                    element,
                    confirm,
                    ..
                },
                json: true,
                ..
            } if hwnd == "0x1234" && element == "path=0/1" && confirm == "0x1234"
        ));
        assert!(matches!(
            parse_args([
                "desktop",
                "type",
                "--hwnd",
                "0x1234",
                "--element",
                "path=root",
                "--text",
                "hello",
                "--confirm",
                "0x1234"
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Type { mode, .. },
                ..
            } if mode == argentum_domain::desktop::DesktopTextMode::Value
        ));
        assert!(matches!(
            parse_args([
                "desktop",
                "keys",
                "--hwnd",
                "0x1234",
                "--element",
                "path=root",
                "--chord",
                "Ctrl+S",
                "--chord",
                "Enter",
                "--confirm",
                "0x1234"
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Keys { chords, .. },
                ..
            } if chords.len() == 2
        ));
        assert!(matches!(
            parse_args([
                "desktop",
                "screenshot",
                "--hwnd",
                "0x1234",
                "--output",
                test_abs(r"C:\temp\shot.png", "/tmp/shot.png")
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Screenshot { .. },
                ..
            }
        ));
        assert!(parse_args([
            "desktop",
            "invoke",
            "--hwnd",
            "0x1234",
            "--element",
            "path=root"
        ])
        .is_err());
        assert!(parse_args([
            "desktop",
            "invoke",
            "--hwnd",
            "0x1234",
            "--element",
            "path=root",
            "--confirm",
            "0x9999"
        ])
        .is_err());
        assert!(parse_args([
            "desktop",
            "screenshot",
            "--hwnd",
            "0x1234",
            "--output",
            "relative.png"
        ])
        .is_err());
        assert!(matches!(
            parse_args([
                "desktop",
                "invoke",
                "--hwnd",
                "0x1234",
                "--element",
                "path=root",
                "--confirm",
                "0x1234",
                "--dry-run",
                "--json"
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Invoke { dry_run: true, .. },
                json: true,
                ..
            }
        ));
        assert!(matches!(
            parse_args([
                "desktop",
                "keys",
                "--hwnd",
                "0x1234",
                "--element",
                "path=root",
                "--chord",
                "Ctrl+S",
                "--confirm",
                "0x1234",
                "--dry-run"
            ])
            .unwrap(),
            Arguments::Desktop {
                action: DesktopAction::Keys { dry_run: true, .. },
                ..
            }
        ));
        assert!(parse_args(["desktop", "list", "--dry-run"]).is_err());
        assert!(parse_args(["desktop", "unknown"]).is_err());
        assert!(matches!(
            parse_args(["voice", "say", "hello there"]).unwrap(),
            Arguments::Voice { action: VoiceAction::Say(text), .. } if text == "hello there"
        ));
        assert!(parse_args(["voice", "listen", "now"]).is_err());
        for (words, sure) in [
            (&["voice", "install"][..], false),
            (&["voice", "install", "--yes"], true),
        ] {
            assert!(matches!(
                parse_args(words.iter().copied()).unwrap(),
                Arguments::Voice { action: VoiceAction::Install { yes }, .. } if yes == sure
            ));
        }
        assert!(parse_args(["voice", "remove", "--yes"]).is_err());
        assert!(matches!(
            parse_args(["voice", "set", "speed", "-3"]).unwrap(),
            Arguments::Voice { action: VoiceAction::Set(key, value), .. } if key == "speed" && value == "-3"
        ));
        let voices = ["Microsoft Zira - English", "Microsoft David - English"].map(String::from);
        assert_eq!(installed_voice(&voices, "zira").unwrap(), voices[0]);
        assert_eq!(installed_voice(&voices, "").unwrap(), "");
        assert!(installed_voice(&voices, "english").is_err());
        assert!(installed_voice(&voices, "nobody").is_err());
        assert!(matches!(
            parse_args(["learn", "add", "Check CI", "cargo test --locked"]).unwrap(),
            Arguments::Learn { command: AppCommand::AddCorrection { expected, .. }, .. } if expected == ["cargo test --locked"]
        ));
        assert!(matches!(
            parse_args(["learn", "approve", "3", "anyway"]).unwrap(),
            Arguments::Learn {
                command: AppCommand::ApproveWorkflow {
                    revision_id: 3,
                    accept_regressions: true
                },
                ..
            }
        ));
        assert!(parse_args(["learn", "add", "Check CI"]).is_err());
        let widgets = |words: &[&str]| match parse_args(words.iter().copied()).unwrap() {
            Arguments::Widgets { action, .. } => action,
            other => panic!("{other:?}"),
        };
        assert_eq!(widgets(&["widgets"]), WidgetsAction::List);
        assert_eq!(
            widgets(&["widgets", "move", "tests", "status-bar"]),
            WidgetsAction::Move(
                "tests".into(),
                argentum_domain::widgets::WidgetPlace::StatusBar
            )
        );
        let nowhere = parse_args(["widgets", "move", "tests", "moon"]).unwrap_err();
        assert!(nowhere.contains("above-message"), "{nowhere}");
        assert!(parse_args(["widgets", "show"]).is_err());
        assert!(parse_args(["learn", "approve", "x"]).is_err());
        assert!(parse_args(["voice"]).is_err());
    }

    #[test]
    fn desktop_envelope_distinguishes_dry_run_and_failure() {
        let dry = desktop_success(
            "invoke",
            true,
            false,
            serde_json::json!({"pattern": "InvokePattern"}),
        );
        assert_eq!(dry["schema_version"], 1);
        assert_eq!(dry["ok"], true);
        assert_eq!(dry["command"], "desktop.invoke");
        assert_eq!(dry["action"], "invoke");
        assert_eq!(dry["dry_run"], true);
        assert_eq!(dry["applied"], false);

        let applied = desktop_success("type", false, true, serde_json::json!({"characters": 3}));
        assert_eq!(applied["command"], "desktop.type");
        assert_eq!(applied["dry_run"], false);
        assert_eq!(applied["applied"], true);

        let failure = desktop_failure("keys", true, "target changed");
        assert_eq!(failure["ok"], false);
        assert_eq!(failure["command"], "desktop.keys");
        assert_eq!(failure["dry_run"], true);
        assert_eq!(failure["applied"], false);
        assert_eq!(failure["error"]["code"], "command_failed");
        assert_eq!(failure["error"]["message"], "target changed");

        let confirmation = desktop_failure("invoke", false, "--confirm must exactly match --hwnd");
        assert_eq!(confirmation["error"]["code"], "confirmation_mismatch");
        let unavailable = desktop_failure(
            "list",
            false,
            "desktop control is unavailable: rebuild with --features desktop-control",
        );
        assert_eq!(unavailable["error"]["code"], "feature_unavailable");
    }

    #[test]
    fn json_command_path_uses_the_longest_catalog_match() {
        let path = |arguments: &[&str]| {
            command_path_from_args(
                &arguments
                    .iter()
                    .map(|value| value.to_string())
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(path(&["status", "--json"]), "status");
        assert_eq!(path(&["doctor", "--probe-local", "--json"]), "doctor");
        assert_eq!(path(&["provider", "presets", "--json"]), "provider presets");
        assert_eq!(path(&["desktop", "status", "--json"]), "desktop status");
        assert_eq!(
            path(&["extensions", "browser", "check", "--json"]),
            "extensions browser check"
        );
        assert_eq!(path(&["unknown-command", "--json"]), "unknown-command");
    }

    #[test]
    fn command_catalog_reconciles_with_parser_and_help() {
        assert!(matches!(
            parse_args(["commands"]).unwrap(),
            Arguments::Commands { json: false }
        ));
        assert!(matches!(
            parse_args(["commands", "--json"]).unwrap(),
            Arguments::Commands { json: true }
        ));
        let help = help_text();
        for entry in command_catalog::COMMANDS {
            let path = entry.path.to_vec();
            if entry.reserved {
                assert!(
                    matches!(
                        parse_args(path.clone()).unwrap(),
                        Arguments::Unavailable { .. }
                    ),
                    "reserved path did not reach the stub: {}",
                    entry.path_string()
                );
                assert!(
                    help.contains(entry.path[0]),
                    "reserved command missing from help: {}",
                    entry.path[0]
                );
                continue;
            }
            if path.len() == 1 {
                match parse_args(path.clone()) {
                    Ok(_) => {}
                    Err(message) => assert!(
                        !message.contains("unexpected argument")
                            && !message
                                .contains("not available in this version of Argentum Genesis"),
                        "top-level command rejected: {}: {message}",
                        entry.path_string()
                    ),
                }
                assert!(
                    help.contains(entry.path[0]),
                    "top-level command missing from help: {}",
                    entry.path_string()
                );
            } else if entry.gate == command_catalog::Gate::None {
                let family = format!("argentum {} ", entry.path[0]);
                let second = entry.path[1];
                assert!(
                    help.lines()
                        .any(|line| line.contains(&family) && line.contains(second)),
                    "nested command missing from help: {}",
                    entry.path_string()
                );
            }
        }
    }

    #[test]
    fn parses_provider_profile_commands() {
        assert!(matches!(
            parse_args(["provider", "add", "deepseek", "--json"]).unwrap(),
            Arguments::ProviderAdd { preset_id, json: true, .. } if preset_id == "deepseek"
        ));
        assert!(matches!(
            parse_args(["provider", "add", "groq", "--json"]).unwrap(),
            Arguments::ProviderAdd { preset_id, json: true, .. } if preset_id == "groq"
        ));
        assert!(matches!(
            parse_args(["provider", "presets", "--json"]).unwrap(),
            Arguments::ProviderPresets { json: true, .. }
        ));
        assert!(matches!(
            parse_args(["provider", "presets"]).unwrap(),
            Arguments::ProviderPresets { json: false, .. }
        ));
        assert!(parse_args(["provider", "add"]).is_err());
        assert!(parse_args(["provider", "add", "unknown"]).is_err());
        assert!(parse_args(["provider", "add", "amazon-bedrock"]).is_err());
        assert!(parse_args(["provider", "add", "openai-compatible"]).is_err());
        assert!(parse_args([
            "provider",
            "add",
            "deepseek",
            "--endpoint",
            "https://example.com/v1/"
        ])
        .is_err());
        assert!(matches!(
            parse_args(["provider", "list", "--json"]).expect("provider list"),
            Arguments::ProviderList { json: true, .. }
        ));
        assert!(matches!(
            parse_args([
                "provider",
                "save",
                "local-secondary",
                "--label",
                "Secondary local",
                "--kind",
                "openai-compatible",
                "--endpoint",
                "http://127.0.0.1:5678/v1",
                "--model",
                "secondary-model",
                "--select",
                "--json",
            ])
            .expect("provider save"),
            Arguments::ProviderSave { profile, json: true, .. }
                if profile.id == "local-secondary"
                    && profile.label == "Secondary local"
                    && profile.kind == argentum_domain::ProviderKind::OpenAiCompatible
                    && profile.selected
        ));
        assert!(matches!(
            parse_args(["provider", "remove", "deepseek"]).expect("provider remove"),
            Arguments::ProviderRemove { provider_id, json: false, .. } if provider_id == "deepseek"
        ));
        assert!(parse_args(["provider", "remove"]).is_err());
        assert!(matches!(
            parse_args(["provider", "select", "local-secondary"])
                .expect("provider select"),
            Arguments::ProviderSelect { provider_id, .. }
                if provider_id == "local-secondary"
        ));
        assert!(matches!(
            parse_args(["provider", "usage", "opencode-go", "--json"]).expect("provider usage"),
            Arguments::ProviderUsage { provider_id: Some(provider_id), json: true, .. }
                if provider_id == "opencode-go"
        ));
        // Without a profile, only the custom usage sources are shown.
        assert!(matches!(
            parse_args(["provider", "usage"]).expect("provider usage sources"),
            Arguments::ProviderUsage {
                provider_id: None,
                json: false,
                ..
            }
        ));
        assert!(matches!(
            parse_args(["usage", "source", "list", "--json"]).expect("usage source list"),
            Arguments::UsageSource {
                action: UsageSourceAction::List,
                json: true,
                ..
            }
        ));
        assert!(matches!(
            parse_args([
                "usage",
                "source",
                "add",
                "Team gateway",
                "https://usage.example.com/me",
                "--key-stdin"
            ])
            .expect("usage source add"),
            Arguments::UsageSource {
                action: UsageSourceAction::Add { label, url, key_from_stdin: true },
                ..
            } if label == "Team gateway" && url == "https://usage.example.com/me"
        ));
        assert!(matches!(
            parse_args(["usage", "source", "add", "Local", "http://127.0.0.1:9/u"])
                .expect("usage source add without a key"),
            Arguments::UsageSource {
                action: UsageSourceAction::Add {
                    key_from_stdin: false,
                    ..
                },
                ..
            }
        ));
        assert!(matches!(
            parse_args(["usage", "source", "remove", "usage-1"]).expect("usage source remove"),
            Arguments::UsageSource {
                action: UsageSourceAction::Remove { target },
                ..
            } if target == "usage-1"
        ));
        // A key never comes from an argument, and the words must be complete.
        assert!(parse_args(["usage", "source", "add", "Name"]).is_err());
        assert!(parse_args([
            "usage",
            "source",
            "add",
            "Name",
            "https://a.example/",
            "key"
        ])
        .is_err());
        assert!(parse_args(["usage", "source", "list", "--key-stdin"]).is_err());
        assert!(parse_args(["usage", "source", "remove"]).is_err());
        assert!(parse_args(["usage"]).is_err());
        assert!(
            parse_args(["usage", "source", "add", "N", "https://a.example/", "--key"]).is_err()
        );
        assert!(matches!(
            parse_args(["provider", "models", "deepseek", "--json"])
                .expect("provider models"),
            Arguments::ProviderModels { provider_id, json: true, .. }
                if provider_id == "deepseek"
        ));
        assert!(matches!(
            parse_args([
                "provider",
                "model",
                "deepseek",
                "--model",
                "deepseek-chat",
                "--json",
            ])
            .expect("provider model selection"),
            Arguments::ProviderModelSelect { provider_id, model, json: true, .. }
                if provider_id == "deepseek" && model == "deepseek-chat"
        ));
        assert!(parse_args(["provider", "model", "deepseek"]).is_err());
        assert!(parse_args(["provider", "save", "missing-fields"]).is_err());
        assert!(parse_args([
            "provider",
            "save",
            "bad-kind",
            "--label",
            "Bad",
            "--kind",
            "unknown",
            "--endpoint",
            "https://example.test/v1",
            "--model",
            "test",
        ])
        .is_err());
    }

    #[tokio::test]
    async fn isolated_cli_uses_only_explicit_paths_without_credentials_or_local_runtime() {
        let workspace = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let database = data.path().join("isolated.db");
        let arguments = vec![
            "status".to_owned(),
            "--isolated".into(),
            "--workspace".into(),
            workspace.path().display().to_string(),
            "--database".into(),
            database.display().to_string(),
        ];
        let Arguments::Status { options, .. } = parse_args(arguments).unwrap() else {
            panic!("status arguments");
        };
        let config = options.host_config().unwrap();
        assert_eq!(config.database.as_ref(), Some(&database));
        assert!(config.local_runtime.is_none());
        assert!(config.android_inference.is_none());
        let mut host = start_active_host(config).await.unwrap();
        for id in ["openai", "minimax", "deepseek"] {
            assert!(!host.provider_credential_configured(id));
        }
        host.shutdown().await.unwrap();
        assert!(parse_args(["status", "--isolated"]).is_err());
        assert!(parse_args(["workspace", "set", ".", "--isolated"]).is_err());
        assert!(parse_args(["setup", "--isolated"]).is_err());
        assert_eq!(std::fs::read_dir(workspace.path()).unwrap().count(), 0);
    }

    #[test]
    fn model_picker_accepts_bounded_indices_exact_ids_and_optional_manual_entry() {
        let models = vec![
            argentum_domain::ProviderModel {
                inputs: None,
                release_date: None,
                canonical_id: None,
                id: "qwen-small".into(),
                label: "Qwen small".into(),
                context_window_tokens: None,
                thinking_levels: Vec::new(),
                maximum_output_tokens: None,
                free: None,
                supports_tools: None,
            },
            argentum_domain::ProviderModel {
                inputs: None,
                release_date: None,
                canonical_id: None,
                id: "remote-model".into(),
                label: "Remote model".into(),
                context_window_tokens: Some(32_768),
                thinking_levels: Vec::new(),
                maximum_output_tokens: None,
                free: None,
                supports_tools: None,
            },
        ];

        assert_eq!(
            model_picker::select_model(&models, "2", false).expect("indexed model"),
            "remote-model"
        );
        assert_eq!(
            model_picker::select_model(&models, "qwen-small", false).expect("exact model ID"),
            "qwen-small"
        );
        assert_eq!(
            model_picker::select_model(&models, "custom-model", true).expect("manual model"),
            "custom-model"
        );
        assert!(model_picker::select_model(&models, "custom-model", false).is_err());
        assert_eq!(
            model_picker::filter_models(&models, "QWEN")
                .iter()
                .map(|model| model.id.as_str())
                .collect::<Vec<_>>(),
            vec!["qwen-small"]
        );
    }

    #[test]
    fn parses_workspace_and_secure_credential_commands() {
        assert!(matches!(
            parse_args(["workspace", "status", "--json"]).expect("workspace status"),
            Arguments::Workspace {
                action: WorkspaceAction::Status,
                database: None,
                json: true,
            }
        ));
        assert!(matches!(
            parse_args(["workspace", "list", "--json"]).expect("workspace list"),
            Arguments::Workspace {
                action: WorkspaceAction::List,
                json: true,
                ..
            }
        ));
        for (word, on_the_list) in [("hide", false), ("show", true)] {
            assert!(matches!(
                parse_args(["workspace", word, r"A:\workspace"]).expect("workspace list change"),
                Arguments::Workspace {
                    action: WorkspaceAction::Listed { path, listed },
                    ..
                } if path == Path::new(r"A:\workspace") && listed == on_the_list
            ));
            assert!(parse_args(["workspace", word]).is_err());
        }
        assert!(matches!(
            parse_args(["workspace", "set", r"A:\workspace"]).expect("workspace set"),
            Arguments::Workspace {
                action: WorkspaceAction::Set { path },
                database: None,
                json: false,
            } if path == Path::new(r"A:\workspace")
        ));
        assert!(matches!(
            parse_args(["workspace", "set", r"A:\workspace", "--database", r"A:\test.db"])
                .expect("workspace set for another database"),
            Arguments::Workspace { database: Some(database), .. }
                if database == Path::new(r"A:\test.db")
        ));
        assert!(matches!(
            parse_args(["provider", "credential", "set", "minimax", "--json"])
                .expect("credential set"),
            Arguments::ProviderCredential {
                provider_id,
                action: ProviderCredentialAction::Set,
                json: true,
                ..
            } if provider_id == "minimax"
        ));
        assert!(matches!(
            parse_args(["provider", "credential", "clear", "deepseek"])
                .expect("credential clear"),
            Arguments::ProviderCredential {
                provider_id,
                action: ProviderCredentialAction::Clear { yes: false },
                json: false,
                ..
            } if provider_id == "deepseek"
        ));
        assert!(parse_args(["provider", "credential", "set", "minimax", "secret"]).is_err());
        assert!(parse_args(["workspace", "set"]).is_err());
    }

    #[test]
    fn chatgpt_owner_commands_do_not_accept_tokens_or_custom_endpoints() {
        for action in ["login", "login-new", "logout", "accounts"] {
            assert!(matches!(
                parse_args(["provider", action, "chatgpt"]).unwrap(),
                Arguments::ChatGptAuth { .. }
            ));
            assert!(parse_args([
                "provider",
                action,
                "chatgpt",
                "--endpoint",
                "https://evil.invalid/"
            ])
            .is_err());
            assert!(parse_args(["provider", action, "deepseek"]).is_err());
        }
        assert!(matches!(
            parse_args(["provider", "account", "chatgpt", "synthetic_id"]).unwrap(),
            Arguments::ChatGptAuth {
                account: Some(_),
                ..
            }
        ));
        assert!(parse_args(["provider", "account", "chatgpt"]).is_err());
        assert!(parse_args(["provider", "login", "chatgpt", "SYNTHETIC_TOKEN"]).is_err());
        assert!(parse_args([
            "provider",
            "credential",
            "set",
            "chatgpt",
            "SYNTHETIC_TOKEN"
        ])
        .is_err());
    }

    #[test]
    fn formats_selected_provider_profile_for_human_output() {
        let profiles = vec![argentum_domain::ProviderProfile {
            id: "local-secondary".into(),
            label: "Secondary local".into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: "http://127.0.0.1:5678/v1/".into(),
            model: "secondary-model".into(),
            selected: true,
        }];

        assert_eq!(
            format_provider_profiles_human(&profiles),
            "* local-secondary  Secondary local  openai-compatible  secondary-model  http://127.0.0.1:5678/v1/\n"
        );
    }

    #[test]
    fn formats_truthful_provider_connection_state() {
        let connected = argentum_domain::ProviderStatus {
            profile_id: "openai-compatible".into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            label: "OpenAI-compatible".into(),
            endpoint: "http://127.0.0.1:1234/v1/".into(),
            connected: true,
            detail: "Reachable; configured model: local/model".into(),
        };
        let disconnected = argentum_domain::ProviderStatus {
            profile_id: "missing".into(),
            kind: argentum_domain::ProviderKind::Unknown,
            label: "missing".into(),
            endpoint: String::new(),
            connected: false,
            detail: "Not configured".into(),
        };

        assert!(format_provider_status_human(&connected).contains("connected"));
        assert!(format_provider_status_human(&connected).contains("127.0.0.1"));
        assert_eq!(
            format_provider_status_human(&disconnected),
            "missing: disconnected. Not configured"
        );
    }

    #[test]
    fn formats_the_active_session_for_human_output() {
        let project_id = "00000000-0000-0000-0000-000000000081"
            .parse()
            .expect("project id");
        let session_id = "00000000-0000-0000-0000-000000000082"
            .parse()
            .expect("session id");
        let timestamp = argentum_domain::now();
        let snapshot = argentum_domain::WorkspaceSnapshot {
            project: argentum_domain::Project {
                id: project_id,
                name: "Workspace".into(),
                workspace_root: PathBuf::from("workspace"),
                created_at: timestamp,
            },
            sessions: vec![argentum_domain::SessionSummary {
                id: session_id,
                title: "Inspect workspace".into(),
                created_at: timestamp,
                updated_at: timestamp,
                pinned: false,
                archived: false,
                files_changed: 0,
            }],
            active_session_id: Some(session_id),
        };

        assert_eq!(
            format_sessions_human(&snapshot),
            format!("Project: Workspace\n* {session_id}  Inspect workspace\n")
        );
    }

    #[test]
    fn builds_protocol_request_shape_used_by_serve_clients() {
        let request = RequestEnvelope::command("test", AppCommand::NewSession);
        assert_eq!(request.protocol_version, PROTOCOL_VERSION);
        assert!(request.validate().is_ok());
    }
}

#[cfg(test)]
mod cli_polish_tests {
    use super::*;

    #[test]
    fn timestamp_arrays_become_rfc3339_strings_only_when_they_have_the_stored_shape() {
        let value = rfc3339_timestamps(serde_json::json!({
            "started_at": [2026, 317, 18, 4, 5, 123_000_000, 0, 0, 0],
            "plain": [2026, 317, 18, 4, 5, 0, 0, 0, 0],
            "offset": [2024, 60, 1, 2, 3, 0, 2, 30, 0],
            "nested": {"items": [[2026, 1, 0, 0, 0, 0, 0, 0, 0]]},
            "not_a_time": [1, 2, 3],
            "bad_ordinal": [2026, 400, 18, 4, 5, 0, 0, 0, 0],
            "text": "unchanged",
        }));
        assert_eq!(value["started_at"], "2026-11-13T18:04:05.123Z");
        assert_eq!(value["plain"], "2026-11-13T18:04:05Z");
        // 2024 is a leap year, so ordinal 60 is 29 February.
        assert_eq!(value["offset"], "2024-02-29T01:02:03+02:30");
        assert_eq!(value["nested"]["items"][0], "2026-01-01T00:00:00Z");
        assert_eq!(value["not_a_time"], serde_json::json!([1, 2, 3]));
        assert_eq!(
            value["bad_ordinal"],
            serde_json::json!([2026, 400, 18, 4, 5, 0, 0, 0, 0])
        );
        assert_eq!(value["text"], "unchanged");
    }

    #[test]
    fn credential_clear_accepts_yes_only_for_clear() {
        assert!(matches!(
            parse_args(["provider", "credential", "clear", "minimax", "--yes"]).expect("clear"),
            Arguments::ProviderCredential {
                action: ProviderCredentialAction::Clear { yes: true },
                ..
            }
        ));
        assert!(parse_args(["provider", "credential", "set", "minimax", "--yes"]).is_err());
        assert!(parse_args(["provider", "list", "--yes"]).is_err());
    }

    #[test]
    fn ready_message_depends_on_where_the_profile_runs() {
        use argentum_domain::ProviderKind;
        let profile = |kind, endpoint: &str| argentum_domain::ProviderProfile {
            id: "p".into(),
            label: "P".into(),
            kind,
            endpoint: endpoint.into(),
            model: "m".into(),
            selected: true,
        };
        assert!(coding_ready_message(Some(&profile(
            ProviderKind::Anthropic,
            "https://api.anthropic.com/v1/"
        )))
        .starts_with("Provider ready"));
        assert!(coding_ready_message(Some(&profile(
            ProviderKind::OpenAiCompatible,
            "https://api.minimax.io/v1/"
        )))
        .starts_with("Provider ready"));
        assert!(coding_ready_message(Some(&profile(
            ProviderKind::OpenAiCompatible,
            "http://127.0.0.1:1234/v1"
        )))
        .starts_with("Local coding configuration ready"));
        assert!(coding_ready_message(Some(&profile(
            ProviderKind::LocalLlamaCpp,
            "local://llama-cpp/"
        )))
        .starts_with("Local coding configuration ready"));
        assert!(coding_ready_message(None).starts_with("Local coding configuration ready"));
    }
}

/// An absolute path literal for tests: the Windows spelling on Windows, the
/// Unix one elsewhere.
#[cfg(test)]
fn test_abs(windows: &'static str, unix: &'static str) -> &'static str {
    if cfg!(windows) {
        windows
    } else {
        unix
    }
}

#[cfg(test)]
mod local_preset_cli_tests {
    use super::*;

    #[test]
    fn provider_preset_parses_list_preset_and_settings() {
        let workspace = test_abs(r"A:\fixture", "/fixture");
        let database = test_abs(r"A:\fixture\state.db", "/fixture/state.db");
        match parse_args([
            "provider",
            "local-preset",
            "llama-cpp",
            "--list",
            "--isolated",
            "--workspace",
            workspace,
            "--database",
            database,
        ])
        .unwrap()
        {
            Arguments::ProviderPreset { list, changes, .. } => {
                assert!(list);
                assert!(changes.is_empty());
            }
            other => panic!("unexpected arguments: {other:?}"),
        }
        match parse_args([
            "provider",
            "local-preset",
            "llama-cpp",
            "--preset",
            "gpu-8gb",
            "--setting",
            "temperature=0.4",
            "--isolated",
            "--workspace",
            workspace,
            "--database",
            database,
        ])
        .unwrap()
        {
            Arguments::ProviderPreset { list, changes, .. } => {
                assert!(!list);
                assert_eq!(
                    changes,
                    vec![
                        ("preset".to_owned(), "gpu-8gb".to_owned()),
                        ("temperature".to_owned(), "0.4".to_owned()),
                    ]
                );
            }
            other => panic!("unexpected arguments: {other:?}"),
        }
        assert!(parse_args([
            "provider",
            "local-preset",
            "minimax",
            "--list",
            "--isolated",
            "--workspace",
            workspace,
            "--database",
            database,
        ])
        .is_err());
        assert!(parse_args([
            "provider",
            "local-preset",
            "llama-cpp",
            "--setting",
            "no-equals-sign",
            "--isolated",
            "--workspace",
            workspace,
            "--database",
            database,
        ])
        .is_err());
        assert!(parse_args([
            "provider",
            "local-preset",
            "llama-cpp",
            "--list",
            "--preset",
            "gpu-8gb",
            "--isolated",
            "--workspace",
            workspace,
            "--database",
            database,
        ])
        .is_err());
    }
}

#[cfg(test)]
mod tool_limit_flag_tests {
    use super::split_tool_limit_flags;

    fn words(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn tool_limit_flags_are_removed_wherever_they_appear() {
        let (rest, overrides) = split_tool_limit_flags(words(&[
            "--tool-limit",
            "read-lines=1500",
            "chat",
            "--tool-limit=write_bytes=131072",
            "--workspace",
            "a",
        ]))
        .expect("valid flags");
        assert_eq!(rest, words(&["chat", "--workspace", "a"]));
        assert_eq!(overrides.read_lines, Some(1_500));
        assert_eq!(overrides.write_bytes, Some(131_072));
    }

    #[test]
    fn bad_tool_limit_flags_are_refused_not_clamped() {
        assert!(split_tool_limit_flags(words(&["--tool-limit", "read-lines=9000"])).is_err());
        assert!(split_tool_limit_flags(words(&["--tool-limit", "speed=9"])).is_err());
        assert!(split_tool_limit_flags(words(&["--tool-limit"])).is_err());
    }
}
