// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Writing to the agent and reading what it does.

use argentum_view::domain::AppCommand;

use super::*;

#[test]
fn a_message_gets_its_answer() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "new" }));
    let turned = rig.part("text")["turned"].clone();
    rig.act(json!({ "do": "write", "text": "Find out why", "turned": turned }));
    rig.act(json!({ "do": "send" }));
    let sent =
        |order: &Order| matches!(order, Order::Send { prompt, .. } if prompt == "Find out why");
    assert!(rig.sent.iter().any(sent), "{:?}", rig.sent);
    let chat = json!(rig.chat()).to_string();
    assert!(chat.contains("Find out why"), "{chat}");
}

/// A chat whose agent wants to run a command.
fn asking() -> Rig {
    let mut rig = Rig::new();
    rig.stage.rewind();
    let chat = rig.stage.chat(1);
    rig.act(json!({ "do": "show", "what": "new" }));
    rig.act(json!({ "do": "chat", "id": chat }));
    let turned = rig.part("text")["turned"].clone();
    let text = argentum_sample::ASKED_SECOND;
    rig.act(json!({ "do": "write", "text": text, "turned": turned }));
    rig.act(json!({ "do": "send" }));
    rig
}

fn answers(rig: &Rig) -> usize {
    let is = |order: &&Order| {
        matches!(
            order,
            Order::App(AppCommand::ApproveTool { .. } | AppCommand::RejectTool { .. })
        )
    };
    rig.sent.iter().filter(is).count()
}

#[test]
fn a_command_waits_for_a_yes_that_was_meant_for_it() {
    let mut rig = asking();
    let ask = rig.part("ask");
    assert!(ask.to_string().contains("cargo test"), "{ask:#}");
    let yes = json!({ "do": "answer", "id": ask["id"], "how": "once" });
    // A press that was on its way when the question came is no answer.
    rig.act(yes.clone());
    assert_eq!(answers(&rig), 0);
    std::thread::sleep(SETTLES);
    // Nor is an answer to another question.
    rig.act(json!({ "do": "answer", "id": uuid::Uuid::new_v4(), "how": "once" }));
    assert_eq!(answers(&rig), 0);
    rig.act(yes);
    assert_eq!(answers(&rig), 1);
    assert!(rig.part("ask").is_null());
    let chat = json!(rig.chat()).to_string();
    assert!(chat.contains("progress bar"), "{chat}");
}

#[test]
fn a_no_runs_nothing() {
    let mut rig = asking();
    std::thread::sleep(SETTLES);
    let id = rig.part("ask")["id"].clone();
    rig.act(json!({ "do": "answer", "id": id, "how": "deny" }));
    let denied = |order: &Order| matches!(order, Order::App(AppCommand::RejectTool { .. }));
    assert!(rig.sent.iter().any(denied));
    assert!(rig.part("ask").is_null());
}

#[test]
fn a_new_screen_gets_the_same_chat() {
    let mut rig = asking();
    std::thread::sleep(SETTLES);
    let id = rig.part("ask")["id"].clone();
    rig.act(json!({ "do": "answer", "id": id, "how": "once" }));
    // What came in pieces is what stands there when it is drawn at once.
    let parts = |rig: &Rig| {
        let mut parts = rig.glass.0.borrow().parts.clone();
        // The message box is told to take the text again.
        parts.remove("text");
        parts
    };
    let (chat, before) = (rig.chat(), parts(&rig));
    assert!(chat.len() > 8);
    *rig.glass.0.borrow_mut() = Seen::default();
    rig.act(json!({ "do": "again" }));
    assert_eq!(rig.chat(), chat);
    assert_eq!(parts(&rig), before);
}

#[test]
fn what_is_written_stays_when_the_screen_is_late() {
    let mut rig = Rig::new();
    rig.act(json!({ "do": "show", "what": "new" }));
    let turned = rig.part("text")["turned"].clone();
    rig.act(json!({ "do": "write", "text": "One", "turned": turned }));
    rig.act(json!({ "do": "send" }));
    assert_ne!(rig.part("text")["turned"], turned);
    // The keyboard still sends letters of the message that is already gone.
    rig.act(json!({ "do": "write", "text": "One m", "turned": turned }));
    assert_eq!(rig.phone.desk.compose.text(), "");
}

#[test]
fn an_answer_can_be_copied_and_quoted() {
    let mut rig = Rig::new();
    let run = rig.phone.desk.entries()[0].run;
    rig.act(json!({ "do": "copy", "run": run }));
    let copied = rig.wants().pop().expect("a text for the clipboard");
    assert_eq!(copied["kind"], "copy");
    assert!(copied["text"].as_str().unwrap().contains("busy_timeout"));
    rig.act(json!({ "do": "quote", "text": "one transaction", "aside": false }));
    assert!(rig.phone.desk.compose.text().contains("one transaction"));
}
