// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Code checks through the whole runtime: a server of this computer starts only with
//! the owner's yes, and ends when that yes is taken back.

use super::widget_tests::Fixture;
use super::*;
use argentum_domain::code::{CodeServer, CODE_CAPABILITY, CODE_TOOL, LANGUAGES};
use serde_json::{json, Value};

async fn fixture() -> Fixture {
    let fixture = Fixture::with(CODE_TOOL).await;
    std::fs::write(fixture.root.path().join("a.cpp"), "int a() { return b; }\n").unwrap();
    std::fs::write(fixture.root.path().join("a.go"), "package a\n").unwrap();
    fixture
}

fn check(path: &str) -> Value {
    json!({ "paths": [path] })
}

async fn servers(fixture: &Fixture) -> Vec<CodeServer> {
    fixture.heard();
    fixture.does(AppCommand::ListCodeServers).await;
    let events = fixture.heard().into_iter();
    let mut lists = events.filter_map(|event| match event {
        AppEvent::CodeServersLoaded { servers } => Some(servers),
        _ => None,
    });
    lists.next().expect("a list")
}

#[tokio::test]
async fn it_is_off_until_the_owner_turns_it_on() {
    let fixture = fixture().await;
    fixture.mode("guided").await;
    assert_eq!(fixture.agent(check("a.cpp"), true).await, None);
    assert!(!fixture.offered().contains(&CODE_TOOL.to_owned()));
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    assert!(fixture.agent(check("a.cpp"), false).await.is_some());
    assert!(fixture.offered().contains(&CODE_TOOL.to_owned()));
    assert!(fixture.owner.code_servers.is_idle());
}

#[tokio::test]
async fn a_server_asks_like_a_command_and_says_what_it_does() {
    let fixture = fixture().await;
    fixture.switch(CODE_CAPABILITY).await;
    // Files change without a question here, and commands still ask.
    for mode in ["guided", "automatic"] {
        fixture.mode(mode).await;
        let asked = fixture
            .agent(check("a.cpp"), false)
            .await
            .expect("a question");
        assert_eq!(asked.target, "clangd", "{mode}");
        assert_eq!(asked.capabilities, [Capability::ExternalProcess]);
        assert!(
            asked.reason.contains("access of your account"),
            "{}",
            asked.reason
        );
        assert!(
            asked.reason.contains("clangd only, for this tool"),
            "{}",
            asked.reason
        );
        assert!(fixture.owner.code_servers.is_idle(), "{mode}");
    }
    // Where nothing runs, nothing is asked.
    fixture.mode("observe").await;
    assert_eq!(fixture.agent(check("a.cpp"), true).await, None);
    assert!(fixture.owner.code_servers.is_idle());
}

#[tokio::test]
async fn a_wrong_call_starts_nothing() {
    let fixture = fixture().await;
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    for wrong in [
        json!({ "paths": [] }),
        json!({ "paths": ["a.cpp", "a.go"] }),
        json!({ "paths": ["notes.md"] }),
        json!({ "paths": ["a.cpp"], "command": "x" }),
    ] {
        assert_eq!(fixture.agent(wrong.clone(), true).await, None, "{wrong}");
    }
    // A file outside the project is refused, whatever was answered.
    let outside = fixture.root.path().parent().unwrap().join("other.cpp");
    for path in ["../other.cpp", outside.to_str().unwrap()] {
        fixture.agent(check(path), true).await;
        assert!(fixture.owner.code_servers.is_idle(), "{path}");
        assert!(!fixture.answer().contains("no problems"), "{path}");
    }
}

#[tokio::test]
async fn the_list_names_every_language_and_starts_nothing() {
    let fixture = fixture().await;
    let list = servers(&fixture).await;
    assert_eq!(list.len(), LANGUAGES.len());
    assert!(list
        .iter()
        .all(|server| !server.running && server.home.starts_with("https://")));
    assert!(fixture.owner.code_servers.is_idle());
}

/// They run only where one can be held to its limits.
#[cfg(not(windows))]
#[tokio::test]
async fn elsewhere_the_agent_hears_that_they_run_on_windows() {
    let fixture = fixture().await;
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    assert!(fixture.agent(check("a.go"), true).await.is_some());
    let answer = fixture.answer();
    assert!(answer.contains("run on Windows only so far"), "{answer}");
    assert!(fixture.owner.code_servers.is_idle());
}

#[cfg(windows)]
#[tokio::test]
async fn a_server_that_is_not_here_says_where_to_get_it() {
    let fixture = fixture().await;
    let list = servers(&fixture).await;
    if list
        .iter()
        .any(|server| server.server == "gopls" && server.found)
    {
        return;
    }
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    fixture.heard();
    assert!(fixture.agent(check("a.go"), true).await.is_some());
    let answer = fixture.answer();
    assert!(answer.contains("gopls is not on this computer"), "{answer}");
    assert!(answer.contains("https://go.dev/gopls/"), "{answer}");
    let said = fixture.heard().into_iter().find_map(|event| match event {
        AppEvent::ToolFinished(trace) if trace.tool_id == CODE_TOOL => Some(trace.summary),
        _ => None,
    });
    let said = said.expect("it ended");
    assert!(
        said.starts_with("Checked a.go\n\ngopls is not on this computer"),
        "{said}"
    );
}

/// Run by hand with `--ignored`, on a computer with clangd.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs clangd"]
async fn a_real_server_stays_until_its_approval_is_taken_back() {
    let fixture = fixture().await;
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    assert!(fixture.agent(check("a.cpp"), true).await.is_some());
    let answer = fixture.answer();
    assert!(answer.contains("line 1: error"), "{answer}");
    let runs = |list: Vec<CodeServer>| list.iter().any(|server| server.running);
    assert!(runs(servers(&fixture).await));

    // One yes is for one call.
    assert!(fixture.agent(check("a.cpp"), false).await.is_some());
    assert!(
        runs(servers(&fixture).await),
        "a no ends nothing that was allowed"
    );

    // Turned off, it ends at once, and in a mode that only reads as well.
    fixture
        .does(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: CODE_CAPABILITY.into(),
            enabled: false,
        })
        .await;
    assert!(fixture.owner.code_servers.is_idle());
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    fixture.agent(check("a.cpp"), true).await;
    assert!(!fixture.owner.code_servers.is_idle());
    fixture.mode("observe").await;
    assert!(fixture.owner.code_servers.is_idle());

    // And with the app.
    fixture.switch(CODE_CAPABILITY).await;
    fixture.mode("guided").await;
    fixture.agent(check("a.cpp"), true).await;
    assert!(!fixture.owner.code_servers.is_idle());
    fixture.owner.shutdown().await.unwrap();
    assert!(fixture.owner.code_servers.is_idle());
}
