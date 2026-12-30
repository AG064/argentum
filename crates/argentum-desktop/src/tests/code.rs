// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Code checks: their page in the Marketplace, their line in a chat, and their question.

use argentum_view::{
    desk::{Kind, News},
    domain::{
        AppCommand, AppEvent, ApprovalRequest, ApprovalScope, Capability, Sha256Digest,
        code::{CODE_CAPABILITY, CODE_TOOL},
    },
    market::PROGRAMS,
    turn::{Step, With},
};
use uuid::Uuid;

use super::*;
use crate::market::At;

fn asked(desk: &mut Desk) -> usize {
    let commands = desk.commands();
    let asks = |one: &&AppCommand| matches!(one, AppCommand::ListCodeServers);
    commands.iter().filter(asks).count()
}

#[test]
fn the_page_lists_what_is_here_and_offers_what_is_not() {
    if !PROGRAMS {
        return;
    }
    let mut desk = Desk::new();
    desk.shell(|shell, window, cx| {
        shell.show_market(At::Item(CODE_CAPABILITY.into()), window, cx);
    });
    desk.arrive();
    assert_eq!(asked(&mut desk), 1);
    for name in ["Get Pyright", "Get gopls"] {
        assert!(desk.sees(name), "{name}");
    }
    assert!(!desk.sees("Get rust-analyzer"));

    // Who comes back may have installed one. Another page does not ask.
    let back = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| {
            shell
                .market()
                .clone()
                .update(cx, |one, cx| one.came_back(cx))
        });
        desk.arrive();
        asked(desk)
    };
    assert_eq!(back(&mut desk), 1);
    desk.shell(|shell, window, cx| {
        shell.show_market(At::Item("module.web-search".into()), window, cx);
    });
    desk.arrive();
    desk.sent();
    assert_eq!(back(&mut desk), 0);
}

#[test]
fn a_check_is_one_line_with_its_result() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    let checks = desk.shell(|shell, _, cx| {
        let chat = shell.chat().read(cx);
        let steps = chat.turns().iter().flat_map(|turn| turn.steps());
        let checks = steps.filter_map(|(_, step)| match step {
            Step::Used {
                with: With::Code,
                name,
                detail,
                ..
            } => Some((name.clone(), detail.clone())),
            _ => None,
        });
        checks.collect::<Vec<_>>()
    });
    assert_eq!(checks, [("Checked 3 files".into(), "No problems".into())]);
}

#[test]
fn a_language_server_is_allowed_by_name_and_no_wider() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| {
        shell.show_live(cx);
        let run_id = shell.desk().working().expect("a run that works");
        let request = ApprovalRequest {
            id: Uuid::new_v4(),
            run_id,
            tool_id: CODE_TOOL.into(),
            action: "Check code".into(),
            target: "rust-analyzer".into(),
            binding: Sha256Digest(String::new()),
            reason: "Argentum requested permission to check code.".into(),
            capabilities: vec![Capability::ExternalProcess],
            scope: ApprovalScope::Once,
            expires_at: None,
        };
        shell.hear_one(
            News::Event(Box::new(AppEvent::ApprovalRequested(request))),
            cx,
        );
    });
    desk.draw();
    let ask = desk.shell(|shell, _, _| shell.desk().ask().cloned());
    let ask = ask.expect("a question");
    assert_eq!(ask.kind, Kind::Code);
    assert!(ask.wider.is_empty());
    assert_eq!(
        ask.always.expect("a lasting answer").covers,
        "rust-analyzer in this project"
    );
}
