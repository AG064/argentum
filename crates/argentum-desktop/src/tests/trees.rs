// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where a chat works: chosen for a new one, and what can be done with its worktree.

use argentum_view::{desk::Order, domain::AppCommand, panel::Tab};

use super::*;

/// What was asked of the runtime about worktrees.
fn asked(orders: &[Order]) -> Vec<&AppCommand> {
    let commands = orders.iter().filter_map(|order| match order {
        Order::App(
            command @ (AppCommand::SetChatWorktree { .. }
            | AppCommand::SetWorktreesAlways { .. }
            | AppCommand::BringWorktree { .. }
            | AppCommand::TakeBackWorktree { .. }
            | AppCommand::RemoveWorktree { .. }),
        ) => Some(command),
        _ => None,
    });
    commands.collect()
}

/// The chat of the sample that has a worktree.
fn in_worktree() -> Desk {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(2, cx));
    desk.arrive();
    desk.sent();
    desk
}

#[test]
fn a_new_chat_gets_a_worktree_when_it_is_chosen() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_home(cx));
    desk.arrive();
    desk.click("main");
    desk.click("New worktree");
    assert!(desk.spot("Project folder").is_none(), "the menu is closed");
    assert!(desk.spot("main").is_none());
    desk.sent();
    desk.write("Try another way");
    desk.keys("enter");
    let sent = desk.sent();
    let worktree = sent.iter().find_map(|order| match order {
        Order::Send { worktree, .. } => Some(*worktree),
        _ => None,
    });
    assert_eq!(worktree, Some(Some(true)));
    desk.comes("quick-heron");
    // The next chat begins in the project again.
    desk.shell(|shell, _, cx| shell.show_home(cx));
    desk.arrive();
    assert!(desk.spot("main").is_some());
}

#[test]
fn a_chat_in_the_project_shows_no_place() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    assert!(desk.spot("Project folder").is_none());
    assert!(desk.spot("calm-otter").is_none());
}

#[test]
fn changes_are_brought_and_taken_back() {
    let mut desk = in_worktree();
    desk.click("calm-otter");
    assert!(desk.spot("Take the changes back").is_none());
    desk.click("Bring changes into the project");
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::BringWorktree { .. }]
    ));
    desk.comes("3 files brought into the project");
    desk.click("Undo");
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::TakeBackWorktree { .. }]
    ));
    desk.comes("3 files taken back");

    // The menu offers the same for as long as there is something to take back.
    desk.click("calm-otter");
    desk.click("Bring changes into the project");
    desk.sent();
    desk.click("calm-otter");
    desk.click("Take the changes back");
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::TakeBackWorktree { .. }]
    ));
}

#[test]
fn the_folder_goes_only_after_a_clear_yes() {
    let mut desk = in_worktree();
    desk.click("calm-otter");
    desk.click("Remove the folder");
    assert!(asked(&desk.sent()).is_empty());
    desk.click("Cancel");
    desk.click("calm-otter");
    desk.click("Remove the folder");
    desk.click("Remove");
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::RemoveWorktree { .. }]
    ));
    // The branch is still there. Nothing can be brought from a folder that is gone.
    desk.click("calm-otter");
    assert!(desk.spot("Bring changes into the project").is_none());
    assert!(desk.spot("Remove the folder").is_none());
}

#[test]
fn new_chats_can_always_get_one_and_the_list_names_them() {
    let mut desk = Desk::new();
    desk.page(Place::Projects);
    desk.arrive();
    desk.sent();
    desk.click("New worktree");
    desk.arrive();
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::SetWorktreesAlways { on: true }]
    ));
    assert_eq!(desk.setting("projects.new-chats"), Value::is("worktree"));

    desk.click("Remove the folder of Retry for the provider check");
    assert!(asked(&desk.sent()).is_empty());
    desk.click("Remove");
    let sent = desk.sent();
    assert!(matches!(
        asked(&sent)[..],
        [AppCommand::RemoveWorktree { .. }]
    ));
    assert!(
        desk.spot("Remove the folder of Retry for the provider check")
            .is_none()
    );
}

#[test]
fn files_of_a_chat_are_read_where_it_works() {
    let mut desk = in_worktree();
    let chat = desk.shell(|shell, _, _| shell.desk().open());
    desk.shell(|shell, _, cx| shell.show_panel(Some(Tab::Files), cx));
    let looks = desk.sent().into_iter().filter_map(|order| match order {
        Order::Look { chat, .. } => Some(chat),
        _ => None,
    });
    let looks: Vec<_> = looks.collect();
    assert!(!looks.is_empty() && looks.iter().all(|one| *one == chat));
    desk.shell(|shell, _, cx| {
        assert_eq!(
            shell.desk().git().map(|(branch, _)| branch),
            Some("argentum/calm-otter")
        );
        shell.show_home(cx);
    });
    desk.arrive();
    desk.shell(|shell, _, _| {
        assert_eq!(shell.desk().git().map(|(branch, _)| branch), Some("main"));
    });
}
