// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The panel beside a chat, and putting files back.

use argentum_view::{
    domain::session_work::PutBack,
    jobs::Job,
    panel::Tab,
    settings::{Place, Width},
};

use super::*;

const IMPORT: &str = "crates/argentum-store/src/import.rs";

impl Desk {
    pub(super) fn tab(&mut self) -> Option<Tab> {
        self.shell(|shell, _, _| shell.desk().side().tab())
    }

    fn opens(&mut self, chat: usize) {
        self.shell(|shell, _, cx| shell.show_session(chat, cx));
        self.arrive();
    }

    /// The files of this chat that can be put back.
    fn changed(&mut self) -> Vec<String> {
        self.shell(|shell, _, _| {
            let files = shell.desk().changed_files().into_iter();
            files.map(|file| file.path).collect()
        })
    }

    fn put_back(&mut self) -> Vec<Vec<PutBack>> {
        let orders = self.sent().into_iter();
        orders
            .filter_map(|order| match order {
                argentum_view::desk::Order::Job(Job::PutBack { files }) => {
                    Some(files.into_iter().map(|file| file.what).collect())
                }
                _ => None,
            })
            .collect()
    }
}

#[test]
fn the_panel_opens_where_it_was_left_and_the_ring_leads_to_the_context() {
    let mut desk = Desk::new();
    desk.opens(1);
    assert_eq!(desk.tab(), None);
    desk.keys("ctrl-.");
    assert_eq!(desk.tab(), Some(Tab::Work));
    assert!(desk.sees("Time") && desk.sees("Steps"));
    desk.click("Files");
    assert_eq!(desk.tab(), Some(Tab::Files));
    desk.click("Close panel (Ctrl .)");
    assert_eq!(desk.tab(), None);
    desk.click("Side panel (Ctrl .)");
    assert_eq!(desk.tab(), Some(Tab::Files));
    desk.click("Context used");
    assert_eq!(desk.tab(), Some(Tab::Context));
    assert!(desk.sees("Requests") && desk.sees("This chat"));
    desk.click("Context used");
    assert_eq!(desk.tab(), None);
}

/// Both say how full the context is. They must never say different things.
#[test]
fn the_ring_and_the_panel_say_the_same() {
    let mut desk = Desk::new();
    desk.opens(1);
    desk.click("Context used");
    let same = |desk: &mut Desk| {
        desk.shell(|shell, _, _| {
            let filled = shell.desk().filled().expect("a context");
            let filled = filled.expect("no problem");
            let (used, window) = shell.desk().meter().expect("a ring");
            assert_eq!((filled.used, Some(filled.window)), (used, window));
            used
        })
    };
    let before = same(&mut desk);
    desk.shell(|shell, _, cx| shell.sum_up_for_test(cx));
    desk.arrive();
    assert!(same(&mut desk) != before);
    assert_eq!(same(&mut desk), 31_400);
}

#[test]
fn a_part_that_is_hidden_takes_its_tab_along() {
    let mut desk = Desk::new();
    desk.opens(1);
    desk.keys("ctrl-.");
    desk.click("Files");
    desk.page(Place::Shown);
    desk.click("Files");
    desk.keys("escape escape");
    assert!(desk.spot("Files").is_none());
    assert!(desk.spot("Close panel (Ctrl .)").is_none());
    assert!(desk.spot("Side panel (Ctrl .)").is_some());
}

#[test]
fn a_run_is_reviewed_and_goes_back_after_a_question() {
    let mut desk = Desk::new();
    desk.opens(1);
    assert_eq!(desk.changed().len(), 3);
    desk.click("Review");
    assert_eq!(desk.tab(), Some(Tab::Changes));
    assert!(desk.spot(IMPORT).is_some());
    desk.sent();

    desk.click("Restore all");
    // Nothing happens before the answer.
    assert!(desk.put_back().is_empty());
    assert!(
        desk.spot("Restore 3 files to before these changes?")
            .is_some()
    );
    desk.click("Keep them");
    assert!(desk.put_back().is_empty());
    assert_eq!(desk.changed().len(), 3);

    desk.click("Restore all");
    desk.click("Restore files");
    let orders = desk.put_back();
    assert_eq!(orders.iter().map(Vec::len).collect::<Vec<_>>(), [3]);
    desk.comes("3 files restored");
    let left = desk.changed();
    assert!(left.is_empty(), "{left:?}");
    desk.click("Undo");
    desk.arrive();
    assert_eq!(desk.changed().len(), 3);
}

#[test]
fn a_file_is_found_looked_at_and_added_to_the_message() {
    let mut desk = Desk::new();
    desk.opens(1);
    desk.keys("ctrl-.");
    desk.click("Files");
    desk.click("crates");
    desk.arrive();
    assert!(desk.spot("argentum-store").is_some());
    desk.click("crates");
    assert!(desk.spot("argentum-store").is_none());

    let tab = desk.spot("Files").expect("the tab");
    let field = point(tab.center().x, tab.bottom() + px(38.));
    desk.press(field, 1);
    desk.release(field);
    desk.types("import.rs");
    desk.wait(200);
    desk.arrive();
    desk.click(IMPORT);
    desk.arrive();
    assert!(desk.spot("Copy text").is_some());
    desk.click("Copy text");
    let copied = desk.copied().expect("the text");
    assert!(copied.contains("pub fn import_sessions"), "{copied}");
    desk.click("All files");
    assert!(desk.spot("Copy text").is_none());
}

#[test]
fn an_edge_is_dragged_and_the_width_stays() {
    let mut desk = Desk::new();
    desk.opens(1);
    desk.keys("ctrl-.");
    let before = desk.look().panel_width;
    let panel = desk.spot("Side panel").expect("a panel");
    let from = point(panel.left(), px(400.));
    desk.press(from, 1);
    desk.drag(point(from.x - px(60.), from.y));
    desk.release(point(from.x - px(60.), from.y));
    assert_eq!(desk.look().panel_width, before + px(60.));
    // It goes no further than there is room for the chat.
    let from = point(from.x - px(60.), from.y);
    desk.press(from, 1);
    desk.drag(point(px(20.), from.y));
    desk.release(point(px(20.), from.y));
    let (width, side) = (desk.look().panel_width, desk.look().sidebar_width);
    assert!(px(1280.) - width - side >= px(380.), "{width}");
    // Moving on without the button changes nothing.
    desk.event(MouseMoveEvent {
        position: point(px(900.), from.y),
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    assert_eq!(desk.look().panel_width, width);
    desk.shell(|shell, _, cx| {
        shell.settings().clone().update(cx, |settings, cx| {
            settings.set_width(Width::Panel, 440, cx);
        });
    });
    assert_eq!(desk.look().panel_width, px(440.));
}

#[test]
fn older_messages_were_summed_up_and_the_line_opens() {
    let mut desk = Desk::new();
    desk.opens(1);
    desk.shell(|shell, _, cx| shell.sum_up_for_test(cx));
    desk.arrive();
    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.go_to_end(cx)));
    let line = "Earlier messages summarized, 148k to 31k tokens";
    desk.comes(line);
    let tall = |desk: &Desk| desk.spot(line).expect("the line").top();
    let before = tall(&desk);
    desk.click(line);
    // At the end of the chat the summary takes its room above the message box.
    assert!(tall(&desk) < before - px(100.));
    let open = desk.shell(|shell, _, cx| shell.chat().read(cx).has_read_marks());
    assert!(open);
}
