#![cfg(windows)]
// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::path::{Path, PathBuf};
use std::process::Command;

use argentum_domain::{
    now, ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId, ProjectId,
    RunId, SessionForkSnapshot, SessionId,
};
use argentum_store::Store;

fn executable() -> PathBuf {
    std::env::var_os("ARGENTUM_F17B_CLI_EXE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_argentum")))
}

fn append_pair(
    store: &Store,
    project_id: ProjectId,
    session_id: SessionId,
    user_text: &str,
    assistant_text: &str,
) -> MessageId {
    let run_id = RunId::new_v4();
    let mut last_message_id = None;
    for (role, text) in [
        (ConversationRole::User, user_text),
        (ConversationRole::Assistant, assistant_text),
    ] {
        let id = MessageId::new_v4();
        store
            .append_conversation_message(&ConversationMessage {
                id,
                project_id,
                session_id,
                run_id,
                role,
                text: text.into(),
                reasoning: String::new(),
                usage: None,
                profile_id: if role == ConversationRole::Assistant {
                    "fixture".into()
                } else {
                    String::new()
                },
                model: if role == ConversationRole::Assistant {
                    "fixture".into()
                } else {
                    String::new()
                },
                status: ConversationMessageStatus::Complete,
                created_at: now(),
            })
            .expect("conversation message");
        last_message_id = Some(id);
    }
    last_message_id.expect("assistant message")
}

fn cli_args(workspace: &Path, database: &Path) -> Vec<String> {
    vec![
        "--isolated".into(),
        "--workspace".into(),
        workspace.to_string_lossy().into_owned(),
        "--database".into(),
        database.to_string_lossy().into_owned(),
        "--json".into(),
        "--no-color".into(),
    ]
}

#[test]
fn public_fork_command_pins_history_without_selecting_or_changing_workspace() {
    let fixture = tempfile::tempdir().expect("fixture");
    let workspace = fixture.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let observed_file = workspace.join("observed.txt");
    let original_file = b"f17b-original-file-canary\r\n";
    std::fs::write(&observed_file, original_file).expect("observed file");
    let database = fixture.path().join("state.db");

    let store = Store::open(&database).expect("store");
    let resolution = store
        .resolve_workspace(&workspace)
        .expect("workspace resolution");
    let project_id = resolution.snapshot.project.id;
    let source_session_id = resolution
        .snapshot
        .active_session_id
        .expect("source session");
    let cutoff = append_pair(
        &store,
        project_id,
        source_session_id,
        "read observed.txt",
        "The read completed. The file body is not repeated here.",
    );
    drop(store);

    let mut arguments = vec![
        "session".into(),
        "fork".into(),
        source_session_id.to_string(),
        "--title".into(),
        "Focused branch".into(),
    ];
    arguments.extend(cli_args(&workspace, &database));
    let output = Command::new(executable())
        .args(&arguments)
        .output()
        .expect("public fork command");
    assert!(
        output.status.success(),
        "fork failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let fork: SessionForkSnapshot =
        serde_json::from_slice(&output.stdout).expect("fork snapshot JSON");
    assert_eq!(fork.source_session_id, source_session_id);
    assert_eq!(fork.cutoff.last_message_id, cutoff);
    assert_ne!(fork.child_session_id, source_session_id);
    assert_eq!(
        std::fs::read(&observed_file).expect("file after fork"),
        original_file
    );

    let store = Store::open(&database).expect("reopen store");
    assert_eq!(
        store
            .workspace_snapshot(project_id)
            .expect("workspace snapshot")
            .active_session_id,
        Some(source_session_id)
    );
    append_pair(
        &store,
        project_id,
        source_session_id,
        "later parent request",
        "later-parent-only-canary",
    );
    let child_before_restart = store
        .conversation_snapshot(project_id, fork.child_session_id)
        .expect("child conversation");
    let inherited = child_before_restart
        .messages
        .iter()
        .map(|message| message.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(inherited.contains("read observed.txt"));
    assert!(!inherited.contains("later-parent-only-canary"));
    drop(store);

    let reopened = Store::open(&database).expect("clean restart store");
    let stored_fork = reopened
        .session_fork_snapshot(project_id, fork.child_session_id)
        .expect("stored fork")
        .expect("fork lineage");
    assert_eq!(stored_fork, fork);
    assert_eq!(
        reopened
            .conversation_snapshot(project_id, fork.child_session_id)
            .expect("restarted child conversation"),
        child_before_restart
    );
    drop(reopened);

    let mut select_arguments = vec![
        "session".into(),
        "select".into(),
        fork.child_session_id.to_string(),
    ];
    select_arguments.extend(cli_args(&workspace, &database));
    let selected = Command::new(executable())
        .args(&select_arguments)
        .output()
        .expect("explicit child selection");
    assert!(
        selected.status.success(),
        "selection failed: {}",
        String::from_utf8_lossy(&selected.stderr)
    );
    let reopened = Store::open(&database).expect("selected store");
    assert_eq!(
        reopened
            .workspace_snapshot(project_id)
            .expect("selected snapshot")
            .active_session_id,
        Some(fork.child_session_id)
    );
    assert_eq!(
        std::fs::read(&observed_file).expect("final file"),
        original_file
    );
}

/// Answers one request to the model, and gives what was sent.
fn answer_once(listener: &std::net::TcpListener, answer: &str) -> serde_json::Value {
    use std::io::{BufRead, BufReader, Read, Write};
    let (mut stream, _) = listener.accept().expect("a request");
    let mut reader = BufReader::new(stream.try_clone().expect("the same stream"));
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("a header");
        if line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().expect("a length");
            }
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("the request");
    let said = serde_json::json!({"choices": [
        {"index": 0, "delta": {"content": answer}, "finish_reason": "stop"}
    ]});
    let used = serde_json::json!({"choices": [], "usage":
        {"prompt_tokens": 120, "completion_tokens": 8, "total_tokens": 128}});
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: {said}\n\ndata: {used}\n\ndata: [DONE]\n\n"
    )
    .expect("the answer");
    serde_json::from_slice(&body).expect("a JSON request")
}

#[test]
fn a_question_about_a_session_is_answered_and_the_session_stays() {
    let fixture = tempfile::tempdir().expect("fixture");
    let workspace = fixture.path().join("workspace");
    std::fs::create_dir(&workspace).expect("workspace");
    let database = fixture.path().join("state.db");
    let store = Store::open(&database).expect("store");
    let resolution = store.resolve_workspace(&workspace).expect("resolution");
    let session = resolution.snapshot.active_session_id.expect("a session");
    append_pair(
        &store,
        resolution.snapshot.project.id,
        session,
        "Read the note",
        "The note says seven.",
    );
    drop(store);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let endpoint = format!("http://{}/v1/", listener.local_addr().expect("an address"));
    let run = |arguments: &[&str]| {
        let output = Command::new(executable())
            .args(arguments)
            .args(cli_args(&workspace, &database))
            .env("RUST_LOG", "off")
            .output()
            .expect("the program");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("text")
    };
    run(&[
        "provider",
        "save",
        "fixture",
        "--label",
        "Fixture",
        "--kind",
        "openai-compatible",
        "--endpoint",
        &endpoint,
        "--model",
        "fixture-model",
        "--select",
    ]);
    run(&[
        "provider",
        "budget",
        "fixture",
        "--limits",
        "204800,196608,4096,4096,1024",
    ]);
    let id = session.to_string();
    let before = run(&["session", "inspect", &id]);
    let server = std::thread::spawn(move || answer_once(&listener, "Seven, it says."));
    let answer = run(&["session", "ask", &id, "Which number", "was it?"]);
    let sent = server.join().expect("the server").to_string();
    assert!(sent.contains("The note says seven.") && sent.contains("Which number was it?"));
    let answer: serde_json::Value = serde_json::from_str(&answer).expect("JSON");
    assert_eq!(answer["answer"], "Seven, it says.");
    assert_eq!(answer["model"], "fixture-model");
    assert_eq!(answer["question"], "Which number was it?");
    assert_eq!(run(&["session", "inspect", &id]), before);
}

/// Turns a module on as the owner's own window does.
fn turn_on(folder: &Path, capability: &str) {
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    runtime.block_on(async {
        let mut config = argentum_cli::HostConfig::in_memory(folder);
        config.database = Some(folder.join("state.db"));
        let mut host = argentum_cli::CommandHost::start(config).expect("the host");
        host.local_handle()
            .dispatch(argentum_domain::AppCommand::SetHarnessCapabilityEnabled {
                capability_id: capability.into(),
                enabled: true,
            })
            .await
            .expect("the owner turns it on");
        host.shutdown().await.expect("closed");
    });
}

/// A page of a server on this computer, and what the command says while the module is
/// off.
#[test]
fn a_page_is_printed_as_text_once_its_module_is_on() {
    use std::io::{BufRead, BufReader, Write};
    let folder = tempfile::tempdir().expect("a folder");
    let command = |arguments: &[&str]| {
        std::process::Command::new(env!("CARGO_BIN_EXE_argentum"))
            .args(arguments)
            .arg("--workspace")
            .arg(folder.path())
            .arg("--database")
            .arg(folder.path().join("state.db"))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("the command runs")
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("its address").to_string();
    let off = command(&["page", &address]);
    assert!(!off.status.success());
    let why = String::from_utf8_lossy(&off.stderr).into_owned();
    assert!(why.contains("Turn on the Page reader"), "{why}");

    // The owner's own window turns it on. A script like this one cannot.
    let on = command(&["harness", "capability", "browser.reader", "enable"]);
    assert!(!on.status.success(), "{on:?}");
    turn_on(folder.path(), "browser.reader");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("a request");
        let mut lines = BufReader::new(stream.try_clone().expect("the stream")).lines();
        let asked = lines.next().expect("a line").expect("a request line");
        while lines
            .next()
            .is_some_and(|line| !line.expect("a header").is_empty())
        {}
        let page = "<title>Notes</title><h2>Lantern</h2><p>It is <b>lit</b>.\u{1b}[2J</p>\
                    <ul><li>one<li>two</ul><script>evil()</script>";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        )
        .expect("the page is sent");
        asked
    });
    let read = command(&["page", &address]);
    assert!(read.status.success(), "{read:?}");
    assert!(server.join().expect("the server").starts_with("GET / "));
    let text = String::from_utf8_lossy(&read.stdout).into_owned();
    assert!(
        text.starts_with(&format!("Notes\nhttp://{address}/\n")),
        "{text}"
    );
    assert!(text.contains("## Lantern\n\nIt is lit.") && text.contains("- one\n- two\n"));
    assert!(!text.contains("evil") && !text.contains('\u{1b}'));
}

#[test]
fn widgets_are_kept_read_and_moved_from_the_command_line() {
    let folder = tempfile::tempdir().expect("a folder");
    let command = |arguments: &[&str]| {
        let ran = std::process::Command::new(env!("CARGO_BIN_EXE_argentum"))
            .args(arguments)
            .arg("--workspace")
            .arg(folder.path())
            .arg("--database")
            .arg(folder.path().join("state.db"))
            .stdin(std::process::Stdio::null())
            .output()
            .expect("the command runs");
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\r', "");
        (ran.status.success(), text(&ran.stdout), text(&ran.stderr))
    };
    let write = |name: &str, text: &str| {
        let path = folder.path().join(name);
        std::fs::write(&path, text).expect("the file");
        path.display().to_string()
    };
    write("tests.json", r#"{"passed": 41}"#);
    let widget = write(
        "widget.json",
        r#"{"id": "tests", "title": "Tests", "source": {"file": "tests.json"},
            "parts": [{"kind": "value", "label": "Passed", "value": "{{passed}}"}]}"#,
    );
    let (done, _, why) = command(&["widgets", "set", &widget]);
    assert!(!done && why.contains("widgets are off"), "{why}");
    turn_on(folder.path(), "module.widgets");
    assert_eq!(
        command(&["widgets", "set", &widget]),
        (
            true,
            "tests  Tests  Sidebar  tests.json\n".into(),
            String::new()
        )
    );
    assert_eq!(
        command(&["widgets", "show", "tests"]).1,
        "Tests\nPassed: 41\n"
    );
    let (done, _, why) = command(&["widgets", "show", "other"]);
    assert!(!done && why.contains("no widget named other"), "{why}");
    let moved = command(&["widgets", "move", "tests", "status-bar"]).1;
    assert_eq!(moved, "tests  Tests  Status bar  tests.json\n");

    // A command is not run before the owner said yes at a terminal.
    let runs = write(
        "runs.json",
        r#"{"id": "branch", "title": "Branch", "source": {"command": ["cmd", "/C", "echo main"]}}"#,
    );
    assert!(command(&["widgets", "set", &runs]).0);
    assert_eq!(
        command(&["widgets", "show", "branch"]).1,
        "Branch\nIt wants to run this: cmd /C \"echo main\"\n\
         To allow it: argentum widgets allow branch\n"
    );
    let (done, _, why) = command(&["widgets", "allow", "branch"]);
    assert!(!done && why.contains("needs a terminal"), "{why}");
    assert_eq!(
        command(&["widgets", "remove", "branch"]).1,
        "tests  Tests  Status bar  tests.json\n"
    );
}
