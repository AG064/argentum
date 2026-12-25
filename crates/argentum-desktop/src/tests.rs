// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The window under a pointer and a keyboard, without a window. Text is measured by
//! the system, so a click lands where it would on screen. The clipboard is a test's
//! own.

use std::{sync::Arc, time::Duration};

use argentum_view::{
    domain::UiPreferences,
    turn::{Change, Key, Step, Turn},
};
use gpui::{
    AnyWindowHandle, AppContext, ClipboardItem, EntityInputHandler, Focusable, HeadlessAppContext,
    InputEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, WindowHandle, px, size,
};

use crate::{icons, prepare, sample, shell::Shell, words::At};

struct Desk {
    cx: HeadlessAppContext,
    window: WindowHandle<Shell>,
}

impl Desk {
    fn new() -> Self {
        let text = gpui_platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(icons::Assets));
        cx.update(|cx| {
            prepare(cx, &UiPreferences::default());
            cx.set_reduce_motion(true);
        });
        let window = cx
            .open_window(size(px(1280.), px(840.)), |window, cx| {
                cx.new(|cx| Shell::new(window, cx))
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
        sample::first().answer().expect("an answer") as u32 + 1
    }
}

#[test]
fn text_is_selected_across_paragraph_code_and_table() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let text = "Every row was committed on its own.";
    let from = desk.letter([0, step, 0, 0], text.find("committed").unwrap());
    let to = desk.letter([0, step, 2, 5], "2.1".len());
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
fn a_selection_works_backwards_by_word_and_by_block() {
    let mut desk = Desk::new();
    let step = desk.answer();
    let at = [0, step, 0, 0];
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
    let place = desk.letter([0, step, 0, 0], 3);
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
        let live = shell.live(cx);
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
            (keys, shell.asks(), turn.is_live())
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
            desk.shell(|shell, _, cx| shell.answer(true, cx));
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
    let turns: Vec<Turn> = (0..5000).map(|_| sample::first()).collect();
    desk.shell(|shell, _, cx| {
        shell.show_session(0, cx);
        shell
            .chat()
            .update(cx, |chat, cx| chat.show(turns, "Model", cx));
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
            chat.begin_quietly(Turn::new("Next"), "Model", cx);
            chat.apply(Change::Say(Key::new("s"), "Text ".repeat(300)), cx);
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
