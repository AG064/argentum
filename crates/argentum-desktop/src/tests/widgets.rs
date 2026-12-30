// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Widgets in the window: where they stand, how they are carried, and what is asked
//! before one runs a command.

use argentum_view::{
    desk::{News, Order, WIDGETS},
    domain::{
        AppCommand, AppEvent,
        widgets::{KeptWidget, WidgetAuthor, WidgetChange, WidgetPlace},
    },
    panel::Tab,
    settings::Place,
};

use super::*;
use argentum_sample::widgets::examples;

impl Desk {
    fn with_widgets(ids: &[&str]) -> Self {
        let mut desk = Self::new();
        for kept in examples() {
            if ids.contains(&kept.widget.id.as_str()) {
                let kept = Box::new(kept);
                desk.does(AppCommand::SaveWidget { kept });
            }
        }
        desk.arrive();
        desk.sent();
        desk
    }

    pub(super) fn does(&mut self, command: AppCommand) {
        self.shell(|shell, _, cx| {
            shell.desk().out.push(Order::App(command));
            shell.hear(Vec::new(), cx);
        });
        self.draw();
    }

    fn place_of(&mut self, id: &str) -> WidgetPlace {
        self.shell(|shell, _, _| shell.desk().widget(id).expect("a widget").widget.place)
    }

    fn order_of_widgets(&mut self) -> Vec<String> {
        self.shell(|shell, _, _| {
            let list = shell.desk().widgets().iter();
            list.map(|kept| kept.widget.id.clone()).collect()
        })
    }

    /// The widgets that were read since the last look.
    fn widgets_read(&mut self) -> Vec<String> {
        let reads = self
            .commands()
            .into_iter()
            .filter_map(|command| match command {
                AppCommand::RefreshWidget { id } => Some(id),
                _ => None,
            });
        reads.collect()
    }

    /// Takes something by its middle and carries it, without letting it go.
    fn carries(&mut self, name: &str) {
        self.draw();
        let from = self.spot(name).expect("something to carry").center();
        self.press(from, 1);
        self.drag(from + point(px(6.), px(6.)));
        self.draw();
    }

    fn lets_go(&mut self, position: Point<Pixels>) {
        self.drag(position);
        self.release(position);
        self.draw();
    }
}

#[test]
fn a_widget_shows_its_values_and_its_buttons_only_write() {
    let mut desk = Desk::with_widgets(&["tests", "size"]);
    desk.comes("Tests");
    desk.write("Look at this first.");
    desk.click("Fix them");
    assert_eq!(
        desk.written(),
        "Look at this first.\n\nFix the 3 failing tests."
    );
    let sent = desk.sent();
    assert!(!sent.iter().any(|order| matches!(order, Order::Send { .. })));

    // The panel has a page for them while one stands there.
    desk.shell(|shell, _, cx| shell.show_panel(Some(Tab::Widgets), cx));
    desk.click("Open the largest");
    assert_eq!(desk.tab(), Some(Tab::Files));
    desk.shell(|shell, _, cx| shell.show_panel(Some(Tab::Widgets), cx));
    desk.has_pages(true);
    desk.click("Guide");
    assert_eq!(desk.opened(), ["https://example.com/files"]);
}

#[test]
fn a_command_runs_only_after_a_yes_that_was_read() {
    let mut desk = Desk::with_widgets(&["commit"]);
    let allows = |desk: &mut Desk| {
        let commands = desk.commands().into_iter();
        let allows = commands.filter(|one| matches!(one, AppCommand::AllowWidget { .. }));
        allows.count()
    };
    // It waits in the status bar by its title.
    desk.click("Last commit");
    desk.does(AppCommand::ListWidgets);
    desk.shell(|shell, _, _| shell.widgets_ask_now());
    desk.click("Last commit: always allow");
    assert_eq!(allows(&mut desk), 0, "the first moment does not count");
    desk.shell(|shell, _, _| shell.widgets_wait_to_answer());
    desk.click("Last commit: always allow");
    assert_eq!(allows(&mut desk), 1);
    desk.comes("Last commit: 12 minutes ago");
    assert!(!desk.sees("Last commit: always allow"));
}

#[test]
fn a_widget_is_carried_to_another_place() {
    let mut desk = Desk::with_widgets(&["tests", "release"]);
    assert_eq!(desk.order_of_widgets(), ["tests", "release"]);
    // In front of another one.
    desk.carries("Before 0.2.0");
    let first = desk.spot("Tests").expect("the first").center();
    desk.lets_go(first);
    assert_eq!(desk.order_of_widgets(), ["release", "tests"]);

    // To a place that is empty, which shows only while something is carried.
    assert!(!desk.sees("Move to: Side panel"));
    desk.carries("Tests");
    assert!(desk.sees("Move to: Status bar"));
    let panel = desk.spot("Move to: Side panel").expect("a place").center();
    desk.lets_go(panel);
    assert_eq!(desk.place_of("tests"), WidgetPlace::SidePanel);
    assert!(!desk.sees("Move to: Side panel"));

    // Anywhere else over the conversation it floats where it was let go.
    desk.carries("Before 0.2.0");
    desk.lets_go(point(px(700.), px(120.)));
    assert_eq!(desk.place_of("release"), WidgetPlace::Floating);
    let title = desk.spot("Before 0.2.0").expect("it floats");
    assert!((title.center().x - px(700.)).abs() < px(80.), "{title:?}");
    assert!((title.center().y - px(120.)).abs() < px(24.), "{title:?}");
    // A press without a move folds it.
    desk.click("Before 0.2.0");
    assert_eq!(desk.place_of("release"), WidgetPlace::Floating);
}

#[test]
fn the_menu_moves_a_widget_and_removes_it_with_a_way_back() {
    let mut desk = Desk::with_widgets(&["tests", "release"]);
    desk.click("Before 0.2.0: more");
    desk.click("Move up");
    assert_eq!(desk.order_of_widgets(), ["release", "tests"]);
    desk.click("Before 0.2.0: more");
    desk.click("Move to");
    desk.click("Status bar");
    assert_eq!(desk.place_of("release"), WidgetPlace::StatusBar);

    // From the status bar the menu opens inside of the card.
    desk.click("Before 0.2.0: 2 of 3 done");
    desk.click("Before 0.2.0: more");
    desk.click("Show in every project");
    let everywhere = |desk: &mut Desk| {
        desk.shell(|shell, _, _| shell.desk().widget("release").map(|kept| kept.project))
    };
    assert_eq!(everywhere(&mut desk), Some(None));

    desk.click("Tests: more");
    desk.click("Remove");
    assert_eq!(desk.order_of_widgets(), ["release"]);
    desk.click("Undo");
    desk.arrive();
    assert_eq!(desk.order_of_widgets(), ["release", "tests"]);
}

#[test]
fn what_the_agent_changed_is_told_and_can_be_taken_back() {
    let mut desk = Desk::with_widgets(&["tests"]);
    let kept: KeptWidget = examples().remove(1);
    let title = kept.widget.title.clone();
    desk.does(AppCommand::SaveWidget {
        kept: Box::new(kept.clone()),
    });
    let mut widgets = desk.shell(|shell, _, _| shell.desk().widgets().to_vec());
    let change = WidgetChange {
        id: kept.widget.id.clone(),
        title,
        by: WidgetAuthor::Agent,
        gone: false,
        before: None,
    };
    let told = |widgets: &[KeptWidget], change: &WidgetChange| {
        News::Event(Box::new(AppEvent::WidgetsLoaded {
            widgets: widgets.to_vec(),
            change: Some(change.clone()),
        }))
    };
    let news = told(&widgets, &change);
    desk.shell(|shell, _, cx| shell.hear(vec![news], cx));
    desk.comes("Before 0.2.0 added");
    desk.click("Undo");
    desk.arrive();
    assert_eq!(desk.order_of_widgets(), ["tests"]);

    // One that was changed goes back to what it was.
    let before = widgets.remove(0);
    let mut after = before.clone();
    after.widget.place = WidgetPlace::StatusBar;
    let change = WidgetChange {
        id: before.widget.id.clone(),
        title: before.widget.title.clone(),
        before: Some(Box::new(before)),
        ..change
    };
    let news = told(&[after], &change);
    desk.shell(|shell, _, cx| shell.hear(vec![news], cx));
    desk.comes("Tests changed");
    assert_eq!(desk.place_of("tests"), WidgetPlace::StatusBar);
    desk.click("Undo");
    desk.arrive();
    assert_eq!(desk.place_of("tests"), WidgetPlace::Sidebar);
}

#[test]
fn only_what_is_on_screen_is_read() {
    let mut desk = Desk::with_widgets(&["tests", "import", "week"]);
    desk.shell(|shell, _, cx| shell.show_session(1, cx));
    desk.arrive();
    desk.widgets_read();
    // Nothing was read of the panel, which was closed.
    desk.shell(|shell, _, cx| shell.show_panel(Some(Tab::Widgets), cx));
    desk.draw();
    assert_eq!(desk.widgets_read(), ["import"]);
    // What follows the replies is read after one, and the rest is not.
    desk.types("Go on");
    desk.click("Send");
    desk.comes("Allow once");
    desk.shell(|shell, _, _| shell.wait_to_answer());
    desk.click("Allow once");
    desk.arrive();
    assert_eq!(desk.widgets_read(), ["import"]);

    // Off, they are gone from everywhere. On again, they are all there.
    let switch = |desk: &mut Desk, on: bool| {
        desk.does(AppCommand::SetHarnessCapabilityEnabled {
            capability_id: WIDGETS.into(),
            enabled: on,
        });
        desk.arrive();
    };
    switch(&mut desk, false);
    assert!(!desk.sees("Tests") && !desk.sees("Widgets"));
    assert!(desk.order_of_widgets().is_empty());
    switch(&mut desk, true);
    assert!(desk.sees("Tests"));
    assert_eq!(desk.order_of_widgets(), ["tests", "import", "week"]);
}

#[test]
fn the_settings_list_every_widget_while_the_module_is_on() {
    let mut desk = Desk::with_widgets(&["tests", "week"]);
    desk.page(Place::Appearance);
    desk.click("Widgets");
    // Also one that stands where nothing is to be seen now.
    assert!(desk.sees("Remove Tests") && desk.sees("Remove Tokens this week"));
    let place = WidgetPlace::StatusBar;
    desk.click("Place of Tests");
    desk.click(place.label());
    assert_eq!(desk.place_of("tests"), place);
    desk.click("Remove Tests");
    assert_eq!(desk.order_of_widgets(), ["week"]);
    desk.click("Undo");
    desk.arrive();
    assert!(desk.sees("Remove Tests"));

    // Asking for one only starts a message.
    desk.click("Ask for a widget");
    assert_eq!(desk.written(), "Make a widget that shows ");
    assert!(
        desk.sent()
            .iter()
            .all(|order| !matches!(order, Order::Send { .. }))
    );

    desk.does(AppCommand::SetHarnessCapabilityEnabled {
        capability_id: WIDGETS.into(),
        enabled: false,
    });
    desk.page(Place::Appearance);
    assert!(!desk.sees("Widgets"));
}
