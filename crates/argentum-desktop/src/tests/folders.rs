// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The folders of the list: they fold, and a chat of another one opens with its folder.

use argentum_view::{desk::Order, settings::Value};

use super::*;
use crate::shell::Open;

impl Desk {
    fn title(&mut self) -> String {
        self.shell(|shell, _, _| shell.desk().title().to_owned())
    }

    fn folder(&mut self) -> String {
        self.shell(|shell, _, _| {
            let project = shell.desk().project();
            project.map_or_else(String::new, |project| project.name.clone())
        })
    }

    /// Waits until another folder is open.
    fn moves_to(&mut self, folder: &str) {
        for _ in 0..20 {
            if self.folder() == folder {
                return self.draw();
            }
            self.cx.advance_clock(Duration::from_millis(100));
            self.draw();
        }
        panic!("{folder} never opened");
    }

    fn folders_opened(&mut self) -> Vec<String> {
        let sent = self.sent();
        let folder = |order: &Order| match order {
            Order::Project(folder) => Some(folder.display().to_string()),
            _ => None,
        };
        sent.iter().filter_map(folder).collect()
    }
}

#[test]
fn chats_stand_under_their_folder_and_fold_away() {
    let mut desk = Desk::new();
    for name in ["argentum", "website", "notes", "Footer on small screens"] {
        assert!(desk.sees(name), "{name}");
    }
    desk.click("website");
    assert!(!desk.sees("Footer on small screens"));
    assert!(desk.sees("Reading list for January"));
    desk.click("website");
    assert!(desk.sees("Footer on small screens"));

    // By day no folder stands over them, and the row says which it is.
    desk.shell(|shell, _, cx| {
        shell.settings().clone().update(cx, |settings, cx| {
            settings.choose_word("look.chats", "day", cx);
        });
    });
    desk.arrive();
    assert_eq!(desk.setting("look.chats"), Value::is("day"));
    assert!(!desk.sees("New chat in website"));
    assert!(desk.sees("Footer on small screens"));
}

#[test]
fn a_chat_of_another_folder_opens_with_its_folder() {
    let mut desk = Desk::new();
    desk.sent();
    desk.click("Faster first paint");
    assert_eq!(desk.folders_opened(), ["A:\\projects\\website"]);
    desk.moves_to("website");
    assert_eq!(desk.title(), "Faster first paint");
    // The other folder and its chats are still there.
    assert!(desk.sees("argentum") && desk.sees("Slow session import"));

    desk.click("New chat in notes");
    desk.moves_to("notes");
    assert!(desk.shell(|shell, _, _| shell.desk().is_home()));
}

#[test]
fn work_does_not_stop_for_another_folder_without_a_word() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_live(cx));
    desk.sent();
    assert!(desk.shell(|shell, _, _| shell.desk().is_working()));
    desk.click("Faster first paint");
    assert!(desk.folders_opened().is_empty());
    assert!(desk.sees("Opening website stops the work here"));
    desk.click("Open");
    assert_eq!(desk.folders_opened(), ["A:\\projects\\website"]);
}

#[test]
fn the_folder_at_the_message_box_leads_to_the_others() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.sent();
    desk.shell(|shell, window, cx| shell.show_open(Open::Projects, window, cx));
    assert!(desk.sees("Open another folder"));
    // A chat stays in its folder, so the same folder means a new one there.
    desk.keys("escape");
    assert!(!desk.sees("Open another folder"));
    desk.shell(|shell, window, cx| shell.show_open(Open::Projects, window, cx));
    desk.draw();
    let rows = SPOTS.with_borrow(|spots| {
        let is_folder = |name: &str| ["argentum", "website", "notes"].contains(&name);
        spots.iter().filter(|(name, _)| is_folder(name)).count()
    });
    // In the list, at the box, and in the menu.
    assert_eq!(rows, 3 + 1 + 3);
}
