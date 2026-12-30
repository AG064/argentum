// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The bar at the top of the window: it moves the window, and its buttons work.

use argentum_view::settings::Place;

use super::*;
use crate::{
    frame::{held, pretend},
    shell::HEAD,
};

impl Desk {
    /// Takes hold of the bar where nothing stands, and lets it go.
    fn holds(&mut self, position: Point<Pixels>) -> bool {
        self.press(position, 1);
        let held = held();
        // Somewhere else, so that nothing is clicked.
        self.release(point(px(3.), px(830.)));
        held
    }

    /// Every control in the bar must get its own presses.
    fn bar_works(&mut self, page: &str) {
        let controls: Vec<_> = SPOTS.with_borrow(|spots| {
            let inside =
                |spot: &Bounds<Pixels>| spot.center().y < px(HEAD) && spot.size.height <= px(HEAD);
            let spots = spots.iter().filter(|(_, spot)| inside(spot));
            spots
                .map(|(name, spot)| (name.to_string(), *spot))
                .collect()
        });
        for (name, spot) in controls {
            assert!(
                !self.holds(spot.center()),
                "{page}: {name} drags the window"
            );
        }
    }
}

#[test]
fn every_button_in_the_bar_gets_its_press() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_home(cx));
    desk.bar_works("a new chat");
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    for name in ["Argentum menu", "Hide sidebar", "Side panel (Ctrl .)"] {
        assert!(desk.spot(name).is_some(), "{name}");
    }
    desk.bar_works("a chat");
    // Beside the buttons it is the bar that is held.
    assert!(desk.holds(point(px(800.), px(HEAD / 2.))));
    assert!(!desk.holds(point(px(800.), px(HEAD * 3.))));

    desk.click("Hide sidebar");
    assert!(desk.spot("Show sidebar").is_some());
    desk.bar_works("without the sidebar");
    desk.click("Show sidebar");
    desk.picks_in_menu("Marketplace");
    desk.bar_works("the Marketplace");
    for place in Place::PAGES.into_iter().chain(Place::INSIDE) {
        desk.page(place);
        desk.bar_works(place.label());
        assert!(desk.holds(point(px(800.), px(HEAD / 2.))), "{place:?}");
    }
    let mut desk = Desk::never_used();
    desk.bar_works("the first start");
    assert!(desk.holds(point(px(800.), px(HEAD / 2.))));
}

#[test]
fn a_window_without_a_frame_gets_one() {
    let mut desk = Desk::new();
    let before = desk.shell(|_, window, _| crate::frame::room(window));
    pretend(true);
    desk.shell(|shell, _, cx| shell.show_live(cx));
    let room = desk.shell(|_, window, _| crate::frame::room(window));
    assert_eq!(before.width - room.width, px(20.));
    for name in ["Minimize", "Maximize", "Close"] {
        assert!(desk.spot(name).is_some(), "{name}");
    }
    desk.bar_works("a chat");
    // What is over the window stands inside the frame as well.
    let close = desk.spot("Close").unwrap();
    assert_eq!(close.right(), before.width - px(10.));
    // The work of the agent is not lost by a press.
    desk.click("Close");
    assert!(desk.sees("Closing stops the work"));
    pretend(false);
}
