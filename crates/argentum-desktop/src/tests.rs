// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window under a pointer and a keyboard, without a window. Text is measured by
//! the system, so a click lands where it would on screen. The clipboard is a test's
//! own.

use std::{sync::Arc, time::Duration};

use argentum_view::{
    settings::{Place, Value},
    turn::{Change, Key, Step, Turn},
};
use gpui::{
    AnyWindowHandle, AppContext, Bounds, ClipboardItem, EntityInputHandler, Focusable,
    HeadlessAppContext, InputEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, PlatformTextSystem, Point, ScrollDelta, ScrollEvent,
    WindowHandle, point, px, size,
};

use crate::{
    chat::FIRST,
    icons,
    kit::SPOTS,
    prepare,
    shell::{Shell, Source},
    theme::{Theme, theme},
    words::At,
};

mod adds;
mod aside;
mod chats;
mod code;
mod composer;
mod first;
mod folders;
mod frame;
mod goal;
mod help;
mod languages;
mod market;
mod panel;
mod planning;
mod question;
mod reader;
mod recap;
mod rewind;
mod search;
mod status;
mod trees;
mod undo;
mod voice;
mod whole;
mod widgets;

struct Desk {
    cx: HeadlessAppContext,
    window: WindowHandle<Shell>,
}

impl Desk {
    fn new() -> Self {
        Self::with(Source::Sample)
    }

    fn with(source: Source) -> Self {
        Self::writing(source, gpui_platform::current_platform(true).text_system())
    }

    fn writing(source: Source, text: Arc<dyn PlatformTextSystem>) -> Self {
        let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(icons::Assets));
        cx.update(|cx| {
            prepare(cx, &Default::default());
            cx.set_reduce_motion(true);
        });
        let window = cx
            .open_window(size(px(1280.), px(840.)), |window, cx| {
                cx.new(|cx| Shell::new(source, window, cx))
            })
            .expect("a window");
        let mut desk = Self { cx, window };
        desk.draw();
        desk
    }

    fn any(&self) -> AnyWindowHandle {
        self.window.into()
    }

    fn draw(&mut self) {
        let window = self.any();
        for _ in 0..2 {
            self.cx.run_until_parked();
            SPOTS.with_borrow_mut(Vec::clear);
            self.cx
                .update_window(window, |_, window, cx| {
                    window.refresh();
                    window.draw(cx).clear(cx);
                })
                .expect("drawn");
        }
    }

    fn shell<R>(
        &mut self,
        act: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>) -> R,
    ) -> R {
        let shell = self.window;
        let done = self
            .cx
            .app
            .borrow_mut()
            .update_window(shell.into(), |view, window, cx| {
                let shell = view.downcast::<Shell>().expect("the window");
                shell.update(cx, |shell, cx| act(shell, window, cx))
            })
            .expect("an open window");
        self.draw();
        done
    }

    fn event(&mut self, event: impl InputEvent) {
        let (window, event) = (self.any(), event.to_platform_input());
        self.cx
            .update_window(window, |_, window, cx| {
                window.dispatch_event(event, cx);
            })
            .expect("an open window");
        self.draw();
    }

    fn keys(&mut self, keys: &'static str) {
        let window = self.any();
        for key in keys.split(' ') {
            let key = Keystroke::parse(key).expect("a key");
            self.cx
                .update_window(window, |_, window, cx| {
                    window.dispatch_keystroke(key, cx);
                })
                .expect("an open window");
            self.draw();
        }
    }

    fn press(&mut self, position: Point<Pixels>, clicks: usize) {
        self.event(MouseMoveEvent {
            position,
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        self.event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: clicks,
            first_mouse: false,
        });
    }

    fn drag(&mut self, position: Point<Pixels>) {
        self.event(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
    }

    fn release(&mut self, position: Point<Pixels>) {
        self.event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count: 1,
        });
    }

    /// Where the first control of a name stands. It must be in the window.
    fn spot(&self, name: &str) -> Option<Bounds<Pixels>> {
        SPOTS.with_borrow(|spots| {
            spots
                .iter()
                .find(|(spot, _)| spot == name)
                .map(|(_, bounds)| *bounds)
        })
    }

    /// Takes something out of the menu under the name of the app.
    fn picks_in_menu(&mut self, name: &str) {
        self.click("Argentum menu");
        self.click(name);
    }

    fn click(&mut self, name: &str) {
        // What stands above or below the window is scrolled to first.
        if let Some(spot) = self.spot(name).filter(|spot| spot.center().y < px(0.)) {
            self.event(ScrollEvent {
                position: point(px(760.), px(500.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(120.) - spot.center().y)),
                ..ScrollEvent::default()
            });
        }
        for _ in 0..12 {
            if self
                .spot(name)
                .is_none_or(|spot| spot.center().y < px(800.))
            {
                break;
            }
            self.event(ScrollEvent {
                position: point(px(760.), px(500.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
                ..ScrollEvent::default()
            });
        }
        let spot = self.spot(name).unwrap_or_else(|| {
            let all = SPOTS.with_borrow(|spots| {
                let names: Vec<_> = spots.iter().map(|(name, _)| name.to_string()).collect();
                names.join(", ")
            });
            panic!("no control named {name} among {all}")
        });
        self.press(spot.center(), 1);
        self.release(spot.center());
    }

    /// Writes into the field that has the keyboard.
    fn types(&mut self, text: &str) {
        let window = self.any();
        for letter in text.chars() {
            let key = Keystroke {
                key: letter.to_string(),
                key_char: Some(letter.to_string()),
                ..Keystroke::default()
            };
            self.cx
                .update_window(window, |_, window, cx| {
                    window.dispatch_keystroke(key, cx);
                })
                .expect("an open window");
        }
        self.draw();
    }

    fn setting(&mut self, id: &'static str) -> Value {
        self.shell(|shell, _, cx| shell.settings().read(cx).book().get(id))
    }

    /// Turns a setting on or off, as its switch does.
    fn set(&mut self, id: &'static str, on: bool) {
        self.shell(|shell, _, cx| {
            let settings = shell.settings().clone();
            settings.update(cx, |settings, cx| settings.turn(id, on, cx));
        });
        self.draw();
    }

    /// Opens one page of the settings.
    fn page(&mut self, place: Place) {
        self.shell(|shell, window, cx| shell.show_settings(Some(place), window, cx));
    }

    fn look(&mut self) -> Theme {
        self.cx.update(|cx| theme(cx).clone())
    }

    fn letter(&mut self, at: At, offset: usize) -> Point<Pixels> {
        self.shell(|shell, _, cx| {
            let selection = shell.chat().read(cx).selection.clone();
            selection.borrow().place(at, offset)
        })
    }

    fn selected(&mut self) -> Option<String> {
        self.shell(|shell, _, cx| shell.chat().read(cx).selected_text())
    }

    fn copied(&mut self) -> Option<String> {
        self.cx
            .update(|cx| cx.read_from_clipboard().and_then(|item| item.text()))
    }

    fn written(&mut self) -> String {
        self.shell(|shell, _, cx| shell.field().read(cx).text().to_owned())
    }

    /// The first answer, from its first line. Its address starts with the message
    /// and the step after the prompt.
    fn answer(&mut self) -> u32 {
        self.shell(|shell, window, cx| {
            shell.show_session(0, cx);
            shell.chat().update(cx, |chat, _| {
                chat.list().scroll_to(gpui::ListOffset::default());
            });
            window.refresh();
        });
        self.shell(|shell, _, cx| {
            let answer = shell.chat().read(cx).turns()[0].answer();
            crate::chat::top(answer.expect("an answer")) as u32 + 1
        })
    }
}

#[test]
fn text_is_selected_across_paragraph_code_and_table() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let text = "Every row was committed on its own.";
    let from = desk.letter([FIRST, step, 0, 0], text.find("committed").unwrap());
    let to = desk.letter([FIRST, step, 2, 5], "2.1".len());
    desk.press(from, 1);
    desk.drag(to);
    desk.release(to);
    let selected = desk.selected().expect("a selection");
    assert!(selected.starts_with("committed on its own."), "{selected}");
    assert!(
        selected.contains("busy_timeout, so readers wait instead of failing.\n\nlet tx = "),
        "{selected}"
    );
    assert!(
        selected.ends_with("tx.commit()?;\n\nStep\tBefore\tAfter\nImport, 40,000 rows\t94 s\t2.1"),
        "{selected}"
    );
    desk.keys("ctrl-c");
    assert_eq!(desk.copied(), Some(selected));
}

#[test]
fn the_copy_button_of_a_table_covers_no_word() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let end = desk.letter([FIRST, step, 2, 2], "After".len());
    let beside = SPOTS.with_borrow(|spots| {
        let copy = spots.iter().filter(|(name, _)| name == "Copy");
        copy.map(|(_, bounds)| *bounds)
            .find(|bounds| bounds.top() < end.y && end.y < bounds.bottom())
    });
    let button = beside.expect("a button in the line of the names");
    assert!(end.x < button.left(), "{end:?} {button:?}");
}

#[test]
fn a_selection_works_backwards_by_word_and_by_block() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let at = [FIRST, step, 0, 0];
    let (row, own) = (desk.letter(at, 6), desk.letter(at, 34));
    desk.press(own, 1);
    desk.drag(row);
    desk.release(row);
    assert_eq!(
        desk.selected().as_deref(),
        Some("row was committed on its own")
    );
    let word = desk.letter(at, 16);
    desk.press(word, 2);
    desk.release(word);
    assert_eq!(desk.selected().as_deref(), Some("committed"));
    desk.press(word, 3);
    desk.release(word);
    assert!(desk.selected().unwrap().ends_with("instead of failing."));
    desk.press(word, 1);
    desk.release(word);
    assert_eq!(desk.selected(), None);
}

#[test]
fn everything_selects_and_folded_work_stays_out() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let place = desk.letter([FIRST, step, 0, 0], 3);
    desk.press(place, 1);
    desk.release(place);
    desk.keys("ctrl-a");
    let all = desk.selected().unwrap();
    assert!(all.starts_with("Importing old sessions takes"));
    assert!(all.ends_with("for why this matters."));
    assert!(!all.contains("218 passed"), "folded output was copied");
    desk.shell(|shell, _, cx| shell.chat().update(cx, |chat, cx| chat.open_all(0, cx)));
    desk.keys("ctrl-a");
    assert!(desk.selected().unwrap().contains("218 passed"));
}

#[test]
fn words_in_any_script_are_typed_moved_over_and_taken_back() {
    let mut desk = Desk::new();
    for word in ["Привет", "õhtu", "\u{1F469}\u{200d}\u{1F4BB}"] {
        desk.shell(|shell, window, cx| {
            shell.field().clone().update(cx, |field, cx| {
                field.replace_text_in_range(None, word, window, cx);
                field.replace_text_in_range(None, " ", window, cx);
            })
        });
    }
    assert_eq!(desk.written(), "Привет õhtu \u{1F469}\u{200d}\u{1F4BB} ");
    // The joined picture is one letter.
    desk.keys("backspace backspace");
    assert_eq!(desk.written(), "Привет õhtu ");
    desk.keys("ctrl-backspace");
    assert_eq!(desk.written(), "Привет ");
    desk.keys("ctrl-z");
    assert_eq!(desk.written(), "Привет õhtu ");
    desk.keys("ctrl-shift-z home shift-end ctrl-c");
    assert_eq!(desk.copied().as_deref(), Some("Привет "));
    desk.keys("ctrl-x");
    assert_eq!(desk.written(), "");
    desk.cx
        .update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("two\r\nlines".into())));
    desk.keys("ctrl-v up home delete");
    assert_eq!(desk.written(), "wo\nlines");
}

#[test]
fn an_input_method_composes_in_place() {
    let mut desk = Desk::new();
    let compose = |desk: &mut Desk, text: &'static str| {
        desk.shell(|shell, window, cx| {
            shell.field().clone().update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, text, None, window, cx);
                field.marked_text_range(window, cx)
            })
        })
    };
    desk.shell(|shell, window, cx| {
        shell.field().clone().update(cx, |field, cx| {
            field.replace_text_in_range(None, "Ü ", window, cx);
        })
    });
    assert_eq!(compose(&mut desk, "に"), Some(2..3));
    assert_eq!(compose(&mut desk, "にほ"), Some(2..4));
    desk.shell(|shell, window, cx| {
        shell.field().clone().update(cx, |field, cx| {
            field.replace_text_in_range(None, "日本", window, cx);
            assert_eq!(field.marked_text_range(window, cx), None);
        })
    });
    assert_eq!(desk.written(), "Ü 日本");
    desk.keys("ctrl-z");
    assert_eq!(desk.written(), "Ü ");
}

#[test]
fn enter_sends_shift_enter_does_not() {
    let mut desk = Desk::new();
    desk.keys("enter");
    assert!(desk.shell(|shell, _, cx| shell.chat().read(cx).turns().is_empty()));
    desk.shell(|shell, window, cx| {
        shell
            .field()
            .clone()
            .update(cx, |field, cx| field.write("Show progress", window, cx));
    });
    desk.keys("shift-enter");
    assert_eq!(desk.written(), "Show progress\n");
    desk.keys("enter");
    assert_eq!(desk.written(), "");
    let (prompt, live) = desk.shell(|shell, _, cx| {
        let live = shell.live();
        (shell.chat().read(cx).turns()[0].prompt.clone(), live)
    });
    assert_eq!(prompt, "Show progress");
    assert!(live);
}

/// The fault the redesign started from: work shown again with every model turn.
#[test]
fn a_run_shows_each_step_once_and_stops_at_its_question() {
    let mut desk = Desk::new();
    desk.shell(|shell, window, cx| {
        shell
            .field()
            .clone()
            .update(cx, |field, cx| field.write("Show progress", window, cx));
    });
    desk.keys("enter");
    let mut before: Vec<Key> = Vec::new();
    let mut allowed = false;
    for _ in 0..400 {
        desk.cx.advance_clock(Duration::from_millis(100));
        desk.draw();
        let (now, asks, live) = desk.shell(|shell, _, cx| {
            let turn = shell.chat().read(cx).turns()[0].clone();
            let keys: Vec<Key> = turn.steps().iter().map(|(key, _)| key.clone()).collect();
            (keys, shell.desk().ask().is_some(), turn.is_live())
        });
        assert_eq!(now[..before.len()], before[..], "a drawn step moved");
        let mut unique = now.clone();
        unique.sort_by(|a, b| a.0.cmp(&b.0));
        unique.dedup();
        assert_eq!(unique.len(), now.len(), "a step shows twice");
        before = now;
        if asks {
            assert!(!allowed, "asked twice");
            let ran = desk.shell(|shell, _, cx| {
                let turn = &shell.chat().read(cx).turns()[0];
                turn.steps()
                    .iter()
                    .any(|(_, step)| matches!(step, Step::Ran { .. }))
            });
            assert!(!ran, "the command ran before the answer");
            allowed = true;
            desk.shell(|shell, _, _| shell.wait_to_answer());
            desk.click("Allow once");
        }
        if !live {
            break;
        }
    }
    assert!(allowed, "never asked");
    desk.shell(|shell, _, cx| {
        let turn = &shell.chat().read(cx).turns()[0];
        assert!(!turn.is_live());
        assert!(turn.answer().is_some());
    });
}

#[test]
fn a_session_of_ten_thousand_messages_opens_scrolls_and_keeps_its_place() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| {
        shell.show_session(0, cx);
        shell.chat().update(cx, |chat, cx| {
            let first = chat.turns()[0].clone();
            let turns = (0..5000).map(|_| (first.clone(), "Model".into()));
            chat.show(turns.collect(), cx);
        });
    });
    let top = |desk: &mut Desk| {
        desk.shell(|shell, _, cx| shell.chat().read(cx).list().logical_scroll_top())
    };
    assert!(top(&mut desk).item_ix > 4990);
    desk.shell(|shell, _, cx| {
        let chat = shell.chat().read(cx);
        chat.list().scroll_to(gpui::ListOffset {
            item_ix: 2500,
            offset_in_item: px(40.),
        });
    });
    // New text at the end must not move someone who reads above.
    desk.shell(|shell, _, cx| {
        shell.chat().update(cx, |chat, cx| {
            let mut turn = Turn::new("Next");
            turn.apply(Change::Say(Key::new("s"), "Text ".repeat(300)));
            chat.set(5000, Arc::new(turn), "Model".into(), cx);
        });
    });
    let now = top(&mut desk);
    assert_eq!((now.item_ix, now.offset_in_item), (2500, px(40.)));
}

#[test]
fn the_keyboard_reaches_every_control() {
    let mut desk = Desk::new();
    let mut places = 0;
    let first = desk.shell(|shell, window, cx| {
        window.focus(&shell.field().focus_handle(cx), cx);
        window.focused(cx)
    });
    for _ in 0..80 {
        desk.keys("tab");
        places += 1;
        if desk.shell(|_, window, cx| window.focused(cx)) == first {
            break;
        }
    }
    assert!((15..70).contains(&places), "{places} places");
}

// Settings

#[test]
fn a_switch_a_slider_and_a_number_take_effect_at_once() {
    let mut desk = Desk::new();
    desk.keys("ctrl-,");
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()));
    desk.click("Appearance");

    let calm = desk.setting("look.calm").on();
    desk.click("Reduce motion");
    assert_eq!(desk.setting("look.calm").on(), !calm);

    // The slider follows the pointer, also beyond its end, and lets go.
    let track = desk.spot("Text size").expect("the slider");
    let before = desk.look().size(100.);
    desk.press(track.center(), 1);
    desk.drag(Point::new(
        track.right() + px(200.),
        track.center().y + px(90.),
    ));
    desk.release(track.center());
    let most = desk.setting("look.text-size").amount().expect("an amount");
    assert!(desk.look().size(100.) > before);
    desk.drag(track.origin);
    assert_eq!(desk.setting("look.text-size").amount(), Some(most));

    // The same amount, typed.
    let shown = format!("Text size: {most}%");
    desk.click(&shown);
    desk.keys("ctrl-a");
    desk.types("90");
    desk.keys("enter");
    assert_eq!(desk.setting("look.text-size").amount(), Some(90));

    // Too much is refused, and the field stays to put it right.
    desk.click("Text size: 90%");
    desk.keys("ctrl-a");
    desk.types("900");
    desk.keys("enter");
    assert_eq!(desk.setting("look.text-size").amount(), Some(90));
    let refused = SPOTS.with_borrow(|spots| {
        spots
            .iter()
            .any(|(name, _)| name.starts_with("From ") && name.ends_with('%'))
    });
    assert!(refused, "the field says what fits");
    desk.keys("escape");
    assert!(desk.spot("Text size: 90%").is_some());
}

#[test]
fn another_font_leaves_a_way_back() {
    let mut desk = Desk::new();
    // As Windows names them: the default text font is not among them.
    let names = "Arial,Calibri,Cambria,Candara,Cascadia Mono,Consolas,Constantia,Corbel,\
                 Georgia,Segoe UI,Segoe UI Variable Display,Segoe UI Variable Text,Tahoma";
    desk.shell(|shell, _, cx| {
        let settings = shell.settings().clone();
        settings.update(cx, |settings, _| settings.list_fonts(names.split(',')));
    });
    desk.page(Place::Appearance);
    for (id, row) in [("look.font", "Text"), ("look.code-font", "Code")] {
        let first = desk.setting(id);
        desk.click(row);
        desk.types("consolas");
        desk.click("Consolas");
        assert_eq!(desk.setting(id).word(), "Consolas");
        desk.click(row);
        desk.click("Recommended");
        assert_eq!(desk.setting(id), first);

        // It is also found by its own name.
        desk.click(row);
        desk.types(&first.word().to_lowercase());
        assert!(desk.spot("Recommended").is_some());
        assert!(desk.spot("Georgia").is_none());
        assert!(desk.spot(first.word()).is_none(), "the same font twice");
        desk.keys("escape");
    }
}

#[test]
fn escape_goes_back_one_step_at_a_time() {
    let mut desk = Desk::new();
    desk.page(Place::Appearance);
    desk.click("What is shown");
    assert!(desk.spot("Back to Appearance").is_some());
    desk.keys("escape");
    assert!(desk.spot("Your theme").is_some());

    desk.click("Models");
    // A plan can be made by any model. A step stays with the provider of the chat.
    desk.click("Plans");
    assert!(desk.spot("Claude Opus 5.6").is_some(), "the list is open");
    desk.keys("escape");
    desk.click("First request");
    assert!(desk.spot("DeepSeek V4.1 Pro").is_some(), "the list is open");
    assert!(desk.spot("Claude Opus 5.6").is_none());
    desk.keys("escape");
    assert!(desk.spot("DeepSeek V4.1 Pro").is_none());
    assert!(desk.shell(|shell, _, _| shell.is_in_settings()));
    desk.keys("escape");
    assert!(!desk.shell(|shell, _, _| shell.is_in_settings()));

    // Back in the chat, the keyboard is in the message box.
    desk.types("hello");
    assert_eq!(desk.written(), "hello");
}

#[test]
fn search_finds_a_setting_and_changes_it_in_place() {
    let mut desk = Desk::new();
    desk.keys("ctrl-, ctrl-f");
    desk.types("animation");
    let calm = desk.setting("look.calm").on();
    desk.click("Reduce motion");
    assert_eq!(desk.setting("look.calm").on(), !calm);
    desk.click("Open page");
    assert!(desk.spot("Your theme").is_some());
}

#[test]
fn what_is_removed_comes_back() {
    let mut desk = Desk::new();
    desk.page(Place::Memory);
    let name = "Forget: Use rebase for pull requests";
    desk.click(name);
    assert!(desk.spot(name).is_none());
    desk.click("Undo");
    assert!(desk.spot(name).is_some());

    desk.click("Add a memory");
    desk.types("Speak plainly");
    desk.keys("enter");
    assert!(desk.spot("Forget: Speak plainly").is_some());
}

#[test]
fn an_own_command_is_added_for_a_tool_and_comes_back_when_removed() {
    use argentum_view::domain::{
        AppCommand,
        hooks::{AgentHook, HookPoint},
    };
    let mut desk = Desk::new();
    desk.page(Place::Agent);
    desk.click("Hooks");
    for there in ["When a run starts", "Before a tool", "After a tool"] {
        assert!(desk.spot(there).is_some(), "{there}");
    }
    // Nothing runs there, so nothing is said about it.
    assert!(desk.spot("When a run ends").is_none());

    desk.click("Add a command");
    desk.types("cargo test \"my case\"");
    desk.click("For which tool");
    desk.types("shell");
    desk.click("Shell commands");
    desk.keys("tab");
    desk.types("soon");
    desk.click("Add");
    assert!(desk.sees("From 1 second to 5 minutes"));
    desk.keys("ctrl-a");
    desk.types("2 minutes");
    desk.keys("enter");
    let name = "Remove cargo test \"my case\"";
    assert!(desk.spot(name).is_some());
    let added = |desk: &mut Desk| {
        let commands = desk.commands().into_iter().rev();
        let mut hooks = commands.filter_map(|command| match command {
            AppCommand::AddAgentHook { hook } => Some(hook),
            _ => None,
        });
        hooks.next().expect("a hook")
    };
    let hook = AgentHook {
        id: "cargo-2".into(),
        point: HookPoint::AfterTool,
        tool: Some("execute_shell".into()),
        program: "cargo".into(),
        args: vec!["test".into(), "my case".into()],
        timeout_ms: 120_000,
    };
    assert_eq!(added(&mut desk), hook);

    desk.click(name);
    assert!(desk.spot(name).is_none());
    desk.click("Undo");
    assert!(desk.spot(name).is_some());
    assert_eq!(added(&mut desk), hook);

    // At the end of a run there is no tool to choose.
    desk.click("Add a command");
    desk.types("notify done");
    desk.click("When it runs");
    desk.click("When a run ends");
    assert!(desk.spot("For which tool").is_none());
    desk.click("Add");
    assert_eq!(added(&mut desk).point, HookPoint::RunStop);
    assert!(desk.spot("Remove notify done").is_some());
}

#[test]
fn hooks_have_a_page_only_while_their_module_is_on() {
    let mut desk = Desk::new();
    desk.does(
        argentum_view::domain::AppCommand::SetHarnessCapabilityEnabled {
            capability_id: argentum_view::hooks::HOOKS.into(),
            enabled: false,
        },
    );
    desk.page(Place::Agent);
    assert!(desk.spot("Corrections").is_some());
    assert!(desk.spot("Hooks").is_none());
}

#[test]
fn full_access_is_asked_for_and_careful_modes_are_not() {
    let mut desk = Desk::new();
    let mode = |desk: &mut Desk| desk.shell(|shell, _, cx| shell.settings().read(cx).mode().id());
    desk.page(Place::Permissions);
    desk.click("Guided");
    assert_eq!(mode(&mut desk), "guided");

    desk.click("Full access");
    assert_eq!(mode(&mut desk), "guided", "nothing happens before the yes");
    desk.click("Cancel");
    assert_eq!(mode(&mut desk), "guided");
    desk.click("Full access");
    desk.click("Turn on");
    assert_eq!(mode(&mut desk), "full-access");
    desk.click("Observe");
    assert_eq!(mode(&mut desk), "observe");
}

#[test]
fn approvals_go_one_by_one_by_program_or_by_place() {
    let mut desk = Desk::new();
    let left =
        |desk: &mut Desk| desk.shell(|shell, _, cx| shell.settings().read(cx).allowed_count());
    desk.page(Place::Approvals);
    let all = left(&mut desk);
    desk.click("Revoke docs.rs");
    assert_eq!(left(&mut desk), all - 1);
    desk.click("Revoke all of cargo");
    assert_eq!(left(&mut desk), all - 5);
    // The runtime gives no approval back. Only a new question can.
    assert!(desk.spot("Undo").is_none());
    desk.click("Websites");
    assert!(desk.spot("Revoke all of git").is_none());
    desk.click("All");
    desk.click("Revoke all");
    assert_eq!(left(&mut desk), 2, "those of the two chats stay");
}

#[test]
fn undo_takes_back_one_thing_and_leaves_what_came_after_it() {
    let mut desk = Desk::new();
    let mode = |desk: &mut Desk| desk.shell(|shell, _, cx| shell.settings().read(cx).mode().id());
    desk.page(Place::Memory);
    let name = "Forget: Use rebase for pull requests";
    desk.click(name);
    desk.page(Place::Permissions);
    desk.click("Observe");
    desk.click("Undo");
    assert_eq!(mode(&mut desk), "observe");
    assert!(desk.spot("Undo").is_none(), "once");
    desk.page(Place::Memory);
    assert!(desk.spot(name).is_some());
}

#[test]
fn a_key_is_never_shown_and_only_saved_by_enter() {
    let mut desk = Desk::new();
    desk.page(Place::Models);
    desk.click("Anthropic");
    desk.click("Replace");
    desk.types("not-a-real-key");
    desk.keys("ctrl-a ctrl-c");
    assert_ne!(desk.copied().as_deref(), Some("not-a-real-key"));
    desk.keys("escape");
    assert!(desk.spot("Replace").is_some());
}

#[test]
fn every_page_opens_and_the_keyboard_walks_through_it() {
    let mut desk = Desk::new();
    // There is no voice on other systems yet.
    let here = |place: &Place| cfg!(windows) || *place != Place::Voice;
    let places = Place::PAGES.into_iter().chain(Place::INSIDE);
    for place in places.filter(here) {
        desk.page(place);
        let title = desk.spot(place.label());
        assert!(
            title.is_some() || place == Place::Provider,
            "{place:?} has no title"
        );
        let mut known = Vec::new();
        for _ in 0..12 {
            desk.keys("tab");
            let at = desk.shell(|_, window, cx| window.focused(cx));
            assert!(at.is_some(), "{place:?} loses the keyboard");
            known.push(at);
        }
        known.dedup();
        assert_eq!(known.len(), 12, "{place:?} holds the keyboard");
    }
}

#[test]
fn colours_that_cannot_be_read_are_refused() {
    let mut desk = Desk::new();
    desk.page(Place::YourTheme);
    let accent = desk.look().accent;
    desk.click("Accent #2F8F7B");
    assert_ne!(desk.look().accent, accent);

    // A light background turns the whole theme light and keeps it readable.
    desk.click("Background #F6F6F7");
    assert!(desk.look().light);
    assert!(desk.look().text.l < 0.4);
    desk.click("Reset colors");
    assert_eq!(desk.look().accent, accent);
}

#[test]
fn the_chat_follows_the_models_and_the_parts_that_are_set() {
    let mut desk = Desk::new();
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert!(desk.spot("Context used").is_some());
    desk.page(Place::Shown);
    desk.click("Minimal");
    desk.keys("escape escape");
    assert!(desk.spot("Context used").is_none());
    // The standard set is what a new project starts with.
    desk.page(Place::Shown);
    for (set, plan, bar) in [
        ("Standard", true, false),
        ("Everything", true, true),
        ("Minimal", false, false),
    ] {
        desk.click(set);
        assert_eq!(desk.setting("shown.plan").on(), plan, "{set}");
        assert_eq!(desk.setting("shown.status-bar").on(), bar, "{set}");
        assert!(desk.setting("shown.reasoning").on(), "{set}");
    }
    desk.keys("escape escape");
    desk.keys("ctrl-,");
    desk.click("Models");
    desk.click("Low");
    assert_eq!(desk.setting("models.thinking").word(), "low");
}
