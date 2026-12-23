// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One model run for `benchmarks/computer_use/run.py`. Not part of a release.
//!
//! It stands in for the owner in one thing: it says yes to using the program it
//! is given, and to listing the open windows. Everything else that asks is refused. The database is in memory,
//! so nothing of the owner's setup is read or changed.
//!
//! `computer_use_bench PROGRAM WORKSPACE ENDPOINT MODEL LIMITS THINKING PROMPT`

use argentum_cli::{CommandHost, HostConfig};
use argentum_domain::{
    AppCommand, AppEvent, ApprovalRequest, ApprovalScope, ProviderKind, ProviderProfile,
    ThinkingMode,
};

fn answer(program: &str, approval: &ApprovalRequest) -> AppCommand {
    let approval_id = approval.id;
    // Argentum ends the reason with the window it found: its title in quotes
    // and its program. The dialogs of the program count too.
    let found = approval.reason.ends_with(&format!("\" ({program})."));
    // The list of windows, which stays between this computer and the endpoint.
    let list = approval.tool_id == "desktop_look" && approval.target == "open windows";
    if list || matches!(approval.tool_id.as_str(), "desktop_look" | "desktop_run") && found {
        AppCommand::ApproveTool {
            approval_id,
            scope: ApprovalScope::Once,
        }
    } else {
        AppCommand::RejectTool { approval_id }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // An unoptimized build needs more than the 1 MB that Windows gives here.
    let worker = std::thread::Builder::new().stack_size(32 << 20).spawn(|| {
        tokio::runtime::Builder::new_multi_thread()
            .thread_stack_size(16 << 20)
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?
            .block_on(run())
            .map_err(|error| error.to_string())
    })?;
    Ok(worker.join().map_err(|_| "the run panicked")??)
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let values = std::env::args().skip(1).collect::<Vec<_>>();
    let [program, workspace, endpoint, model, limits, thinking, prompt] = &values[..] else {
        return Err("needs PROGRAM WORKSPACE ENDPOINT MODEL LIMITS THINKING PROMPT".into());
    };
    let mut host = CommandHost::start_composed(HostConfig::in_memory(workspace)).await?;
    let owner = host.local_handle();
    let profile = argentum_providers::normalize_provider_profile(ProviderProfile {
        id: "benchmark".into(),
        label: "Benchmark".into(),
        kind: ProviderKind::OpenAiCompatible,
        endpoint: endpoint.clone(),
        model: model.clone(),
        selected: false,
    })?;
    owner
        .dispatch(AppCommand::SaveProviderProfile { profile })
        .await?;
    owner
        .dispatch(AppCommand::SelectProviderProfile {
            provider_id: "benchmark".into(),
        })
        .await?;
    host.declare_model_budget(
        "benchmark",
        argentum_cli::parse_model_budget_limits(limits)?,
    )?;
    let mode = match thinking.as_str() {
        "off" => ThinkingMode::Off,
        "low" => ThinkingMode::Low,
        "medium" => ThinkingMode::Medium,
        "high" => ThinkingMode::High,
        _ => return Err("THINKING is off, low, medium or high".into()),
    };
    owner.dispatch(AppCommand::SetThinkingMode { mode }).await?;
    owner
        .dispatch(AppCommand::SelectExecutionProfile {
            profile_id: "guided".into(),
        })
        .await?;
    owner
        .dispatch(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: "desktop.control".into(),
            enabled: true,
        })
        .await?;

    let mut events = host.subscribe();
    let (asker, asked) = (owner.clone(), program.clone());
    let log = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    if let AppEvent::ApprovalRequested(approval) = &event {
                        let (owner, answer) = (asker.clone(), answer(&asked, approval));
                        tokio::spawn(async move { owner.dispatch(answer).await });
                    }
                    if let Ok(line) = serde_json::to_string(&event) {
                        println!("{line}");
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    let run = host
        .client()
        .dispatch(AppCommand::SubmitTask {
            prompt: prompt.clone(),
        })
        .await;
    host.shutdown().await?;
    log.abort();
    Ok(run?)
}
