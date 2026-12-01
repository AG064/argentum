// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The MCP client and portable skills are in the standard build. For an owner
//! who never turns them on, nothing changes: the capability stays off, no
//! extension is listed, no server is contacted, no program starts and no file
//! appears outside the database.

#![cfg(feature = "extensions")]

use std::collections::BTreeSet;
use std::net::TcpListener;
use std::process::{Command, Stdio};

use argentum_cli::{CommandHost, HostConfig};
use argentum_domain::{AppCommand, ProviderKind, ProviderProfile};
use serde_json::Value;

fn exe() -> std::path::PathBuf {
    std::env::var_os("ARGENTUM_NEXT01_CLI_EXE")
        .map(Into::into)
        .unwrap_or_else(|| env!("CARGO_BIN_EXE_argentum").into())
}

fn names(directory: &std::path::Path) -> BTreeSet<String> {
    std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn query(workspace: &std::path::Path, database: &std::path::Path, action: &str) -> Value {
    let output = Command::new(exe())
        .args(["extensions", action, "--json", "--workspace"])
        .arg(workspace)
        .arg("--database")
        .arg(database)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_standard_build_changes_nothing_until_the_owner_turns_extensions_on() {
    let root = tempfile::tempdir().unwrap();
    let workspace = root.path().join("workspace");
    std::fs::create_dir(&workspace).unwrap();
    std::fs::write(workspace.join("keep.txt"), "unrelated").unwrap();
    let database = root.path().join("store.sqlite3");
    // Stands in for every network address: nothing may connect to it.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let endpoint = format!("http://{}/v1/", listener.local_addr().unwrap());

    let mut config = HostConfig::in_memory(&workspace);
    config.database = Some(database.clone());
    let mut host = CommandHost::start_composed(config).await.unwrap();
    host.local_handle()
        .dispatch(AppCommand::SaveProviderProfile {
            profile: ProviderProfile {
                id: "default-off".into(),
                label: "Never contacted".into(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint,
                model: "fixture-only".into(),
                selected: true,
            },
        })
        .await
        .unwrap();
    let policy = host.execution_policy().unwrap();
    assert_ne!(
        policy.capability_enabled.get("extension.external"),
        Some(&true),
        "extensions start off"
    );
    host.shutdown().await.unwrap();

    for action in ["list", "status"] {
        let document = query(&workspace, &database, action);
        assert_eq!(document["records"], serde_json::json!([]), "{action}");
        if action == "status" {
            assert_eq!(document["readiness"], serde_json::json!([]));
        }
    }

    assert_eq!(names(&workspace), BTreeSet::from(["keep.txt".to_owned()]));
    let outside = names(root.path());
    assert!(
        outside
            .iter()
            .all(|name| name == "workspace" || name.starts_with("store.sqlite3")),
        "unexpected files: {outside:?}"
    );
    assert!(
        matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "no connection was made"
    );
}
