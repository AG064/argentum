// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Web pages in the panel, while their module is on.

use argentum_view::{
    desk::{Order, READER},
    domain::AppCommand,
    panel::Tab,
};

use super::*;

impl Desk {
    fn has_pages(&mut self, on: bool) {
        let command = AppCommand::SetHarnessCapabilityEnabled {
            capability_id: READER.into(),
            enabled: on,
        };
        self.shell(|shell, _, cx| {
            shell.desk().out.push(Order::App(command));
            shell.hear(Vec::new(), cx);
        });
        self.draw();
        self.sent();
    }

    fn opened(&mut self) -> Vec<String> {
        let sent = self.sent();
        let pages = sent.into_iter().filter_map(|order| match order {
            Order::App(AppCommand::BrowserNavigate { url }) => Some(url),
            _ => None,
        });
        pages.collect()
    }

    fn address(&mut self) -> String {
        self.shell(|shell, _, _| shell.desk().reader().address().to_owned())
    }
}

#[test]
fn a_page_is_read_in_the_panel() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.keys("ctrl-.");
    assert!(desk.spot("Files").is_some() && desk.spot("Reader").is_none());

    desk.has_pages(true);
    desk.click("Reader");
    assert_eq!(desk.tab(), Some(Tab::Reader));
    assert!(desk.spot("Load again").is_none());
    // It begins with where to go.
    desk.types("example.com/one");
    desk.keys("enter");
    assert_eq!(desk.opened(), ["example.com/one"]);
    desk.comes("Web page");
    // The address says where the page is from.
    assert_eq!(desk.address(), "https://example.com/one");
    assert!(desk.spot("Open in the browser").is_some());

    // A page that is not there says so, and the way back needs no request.
    desk.shell(|shell, window, cx| shell.write_address(window, cx));
    desk.keys("ctrl-a");
    desk.types("nowhere.example");
    desk.keys("enter");
    assert_eq!(desk.opened(), ["nowhere.example"]);
    assert!(desk.spot("Web page").is_none());
    desk.click("Page before");
    desk.comes("Web page");
    assert_eq!(desk.address(), "https://example.com/one");
    assert!(desk.opened().is_empty());
    desk.click("Load again");
    assert_eq!(desk.opened(), ["https://example.com/one"]);

    // Without the module there is no trace of it.
    desk.has_pages(false);
    assert!(desk.spot("Reader").is_none() && desk.spot("Web page").is_none());
}

#[test]
fn a_link_opens_beside_the_chat_and_a_part_of_the_page_can_be_quoted() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.has_pages(true);
    desk.shell(|shell, _, cx| shell.open_link("https://example.com/two", cx));
    desk.draw();
    assert_eq!(desk.tab(), Some(Tab::Reader));
    assert_eq!(desk.opened(), ["https://example.com/two"]);
    desk.comes("Web page");

    let place = |desk: &mut Desk, block: u32, offset: usize| {
        desk.shell(|shell, _, cx| {
            let selection = shell.sheet().read(cx).selection.clone();
            let place = selection
                .borrow()
                .place([crate::chat::FIRST, 1, block, 0], offset);
            place
        })
    };
    // The link of the page opens the next one.
    let link = place(&mut desk, 3, 135);
    desk.press(link, 1);
    desk.release(link);
    assert_eq!(desk.opened(), ["https://example.com/waiting"]);
    desk.comes("Web page");

    let (from, to) = (place(&mut desk, 1, 0), place(&mut desk, 1, 5));
    desk.press(from, 1);
    desk.drag(to);
    desk.release(to);
    desk.click("Quote");
    assert_eq!(desk.written(), "> Every\n\n");
}
