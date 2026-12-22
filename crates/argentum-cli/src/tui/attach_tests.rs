// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Attachments in the terminal, with a stubbed clipboard. Nothing here reads
//! the real clipboard.

use super::*;
use crate::clipboard::{Clipboard, ClipboardSource, Picture};
use argentum_domain::{ProjectId, SessionId};
use std::path::Path;
use std::sync::Mutex;

struct Stub {
    held: Mutex<Clipboard>,
    text: Option<String>,
}

impl ClipboardSource for Stub {
    fn read(&self) -> Clipboard {
        self.held.lock().expect("lock").clone()
    }
    fn read_text(&self) -> Result<String, String> {
        self.text.clone().ok_or_else(|| "no text".to_owned())
    }
}

fn state_with(workspace: &Path, held: Clipboard, text: Option<&str>) -> TuiState {
    let mut state = TuiState::new(workspace.to_path_buf(), true);
    state.project_id = Some(ProjectId::new_v4());
    state.active_session_id = Some(SessionId::new_v4());
    state.set_clipboard(Arc::new(Stub {
        held: Mutex::new(held),
        text: text.map(str::to_owned),
    }));
    state
}

/// Runs the attach job of an action to its end, as the event loop would.
fn finish(state: &mut TuiState, action: TuiAction) -> TuiAction {
    let TuiAction::Attach(request) = action else {
        panic!("expected an attach action");
    };
    let mut last = TuiAction::Redraw;
    for message in state.attach_job(request).run_collect() {
        last = state.apply_attach_message(message);
    }
    last
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
        width,
        height,
        image::Rgb([9, 99, 199]),
    ))
    .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
    .expect("png");
    out
}

#[test]
fn ctrl_v_and_alt_v_attach_a_clipboard_picture() {
    let directory = tempfile::tempdir().expect("dir");
    for key in [
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::ALT),
        KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL),
    ] {
        let mut state = state_with(
            directory.path(),
            Clipboard::Picture(Picture::Encoded(png(30, 20))),
            None,
        );
        let input = map_key_event(key).expect("a paste");
        assert_eq!(input, InputEvent::PasteClipboard);
        let action = state.apply_input(input);
        // The job's first message puts a chip on screen at once.
        let TuiAction::Attach(request) = action else {
            panic!("attach");
        };
        let mut messages = state.attach_job(request).run_collect().into_iter();
        state.apply_attach_message(messages.next().expect("started"));
        assert!(state
            .render(80)
            .contains("[Image #1 pasted-image.png preparing]"));
        assert!(state.files_preparing());
        state.apply_attach_message(messages.next().expect("finished"));
        assert!(!state.files_preparing());
        let screen = state.render(80);
        assert!(screen.contains("[Image #1 pasted-image.png "), "{screen}");
        assert!(!screen.contains("preparing"));
    }
}

#[test]
fn clipboard_files_attach_and_text_falls_back_to_a_text_paste() {
    let directory = tempfile::tempdir().expect("dir");
    let file = directory.path().join("main.rs");
    std::fs::write(&file, "fn main() {}\n").expect("write");
    let mut state = state_with(directory.path(), Clipboard::Files(vec![file]), None);
    let action = state.apply_input(InputEvent::PasteClipboard);
    finish(&mut state, action);
    assert_eq!(state.pending_file_names(), vec!["main.rs"]);
    assert!(state.render(80).contains("[File #1 main.rs 13 B]"));

    let mut text = state_with(directory.path(), Clipboard::Nothing, Some("hello there"));
    let action = text.apply_input(InputEvent::PasteClipboard);
    finish(&mut text, action);
    assert_eq!(text.composer(), "hello there");
    assert!(text.pending_file_names().is_empty());
}

#[test]
fn a_pasted_picture_path_becomes_a_chip_and_other_text_stays_text() {
    let directory = tempfile::tempdir().expect("dir");
    let file = directory.path().join("my shot.png");
    std::fs::write(&file, png(30, 20)).expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    let action = state.apply_input(InputEvent::Paste(format!("\"{}\"", file.display())));
    finish(&mut state, action);
    assert_eq!(state.pending_file_names().len(), 1);
    assert_eq!(state.composer(), "");
    // Words that are not files are text.
    assert_eq!(
        state.apply_input(InputEvent::Paste("see my notes".into())),
        TuiAction::Redraw
    );
    assert_eq!(state.composer(), "see my notes");
}

#[test]
fn a_pasted_path_to_any_other_file_stays_text_with_a_hint() {
    let directory = tempfile::tempdir().expect("dir");
    let file = directory.path().join(".env");
    std::fs::write(
        &file,
        "SECRET=1
",
    )
    .expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    let pasted = file.display().to_string();
    let action = state.apply_input(InputEvent::Paste(pasted.clone()));
    assert_eq!(action, TuiAction::Redraw);
    assert!(state.pending_file_names().is_empty());
    assert_eq!(state.composer(), pasted);
    assert!(state.status.contains("/attach"), "{}", state.status);
    // A picture mixed with a text file is text as well.
    let mut mixed = state_with(directory.path(), Clipboard::Nothing, None);
    let shot = directory.path().join("a.png");
    std::fs::write(&shot, [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]).expect("write");
    let action = mixed.apply_input(InputEvent::Paste(format!(
        "\"{}\" \"{}\"",
        shot.display(),
        file.display()
    )));
    assert_eq!(action, TuiAction::Redraw);
    assert!(mixed.pending_file_names().is_empty());
}

#[test]
fn attach_and_detach_commands_manage_the_chips() {
    let directory = tempfile::tempdir().expect("dir");
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(directory.path().join(name), name).expect("write");
    }
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text(
        "/attach a.txt b.txt missing.txt c.txt".into(),
    ));
    let action = state.apply_input(InputEvent::Enter);
    // The chips are there before the files are read.
    assert!(state.render(100).contains("preparing"));
    finish(&mut state, action);
    assert_eq!(state.pending_file_names(), vec!["a.txt", "b.txt", "c.txt"]);
    assert!(state.status.contains("Attached 3"), "{}", state.status);
    assert!(state.status.contains("missing.txt could not be read"));
    state.apply_input(InputEvent::Text("/detach 2".into()));
    state.apply_input(InputEvent::Enter);
    assert_eq!(state.pending_file_names(), vec!["a.txt", "c.txt"]);
    state.apply_input(InputEvent::Text("/detach".into()));
    state.apply_input(InputEvent::Enter);
    assert!(state.pending_file_names().is_empty());
    let names: Vec<_> = menu::COMMANDS.iter().map(|c| c.name).collect();
    assert!(names.contains(&"/attach") && names.contains(&"/detach"));
}

#[test]
fn backspace_on_an_empty_composer_removes_the_last_chip() {
    let directory = tempfile::tempdir().expect("dir");
    for name in ["a.txt", "b.txt"] {
        std::fs::write(directory.path().join(name), name).expect("write");
    }
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach a.txt b.txt".into()));
    let action = state.apply_input(InputEvent::Enter);
    finish(&mut state, action);
    state.apply_input(InputEvent::Text("x".into()));
    state.apply_input(InputEvent::Backspace);
    assert_eq!(state.pending_file_names().len(), 2, "text goes first");
    state.apply_input(InputEvent::Backspace);
    assert_eq!(state.pending_file_names(), vec!["a.txt"]);
}

#[test]
fn removing_a_preparing_chip_cancels_it() {
    let directory = tempfile::tempdir().expect("dir");
    std::fs::write(directory.path().join("a.txt"), "a").expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach a.txt".into()));
    let action = state.apply_input(InputEvent::Enter);
    state.apply_input(InputEvent::Backspace);
    assert!(state.pending_file_names().is_empty());
    finish(&mut state, action);
    assert!(
        state.pending_file_names().is_empty(),
        "the result is dropped"
    );
}

#[test]
fn a_refused_picture_is_named_in_the_status_line() {
    let directory = tempfile::tempdir().expect("dir");
    let mut heic = vec![0, 0, 0, 24];
    heic.extend_from_slice(b"ftypheic");
    heic.extend_from_slice(&[0; 20]);
    std::fs::write(directory.path().join("IMG_1.HEIC"), heic).expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach IMG_1.HEIC".into()));
    let action = state.apply_input(InputEvent::Enter);
    finish(&mut state, action);
    assert!(state.pending_file_names().is_empty());
    assert!(state.status.contains("HEIC pictures are not supported yet"));
}

#[test]
fn submit_sends_the_files_and_clears_the_chips_only_when_dispatched() {
    let directory = tempfile::tempdir().expect("dir");
    std::fs::write(directory.path().join("a.txt"), "alpha").expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach a.txt".into()));
    let action = state.apply_input(InputEvent::Enter);
    // Still preparing: sending is refused and everything is kept.
    state.apply_input(InputEvent::Text("read this".into()));
    assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
    assert!(state.status.contains("still being prepared"));
    assert_eq!(state.composer(), "read this");
    finish(&mut state, action);
    let action = state.apply_input(InputEvent::Enter);
    let TuiAction::Dispatch(AppCommand::SubmitTaskWithFiles { prompt, files }) = action else {
        panic!("expected files to be dispatched");
    };
    assert_eq!(prompt, "read this");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "a.txt");
    assert!(state.pending_file_names().is_empty());
    assert_eq!(state.composer(), "");
}

#[test]
fn files_alone_send_with_a_short_default_prompt() {
    let directory = tempfile::tempdir().expect("dir");
    std::fs::write(directory.path().join("a.txt"), "alpha").expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach a.txt".into()));
    let action = state.apply_input(InputEvent::Enter);
    finish(&mut state, action);
    let TuiAction::Dispatch(AppCommand::SubmitTaskWithFiles { prompt, .. }) =
        state.apply_input(InputEvent::Enter)
    else {
        panic!("dispatch");
    };
    assert_eq!(prompt, attach::DEFAULT_PROMPT);
}

#[test]
fn local_text_mode_and_steering_refuse_and_keep_the_chips() {
    let directory = tempfile::tempdir().expect("dir");
    std::fs::write(directory.path().join("a.txt"), "alpha").expect("write");
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach a.txt".into()));
    let action = state.apply_input(InputEvent::Enter);
    finish(&mut state, action);

    state.active_run_id = Some(RunId::new_v4());
    state.apply_input(InputEvent::Text("/steer change course".into()));
    assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
    assert!(state.status.contains("Steering cannot carry attachments"));
    assert_eq!(state.pending_file_names(), vec!["a.txt"]);
    state.clear_composer();

    state.apply_input(InputEvent::Text("and a message".into()));
    assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
    assert!(state.status.contains("still working"));
    assert_eq!(state.pending_file_names(), vec!["a.txt"]);
    state.active_run_id = None;
    state.clear_composer();

    state.local_text_mode = true;
    state.apply_input(InputEvent::Text("hello".into()));
    assert_eq!(state.apply_input(InputEvent::Enter), TuiAction::Redraw);
    assert!(state.status.contains("local text-only"));
    assert_eq!(state.pending_file_names(), vec!["a.txt"]);
}

#[test]
fn the_limits_match_the_desktop_app() {
    let directory = tempfile::tempdir().expect("dir");
    let mut words = String::from("/attach");
    for index in 0..10 {
        let name = format!("{index}.txt");
        std::fs::write(directory.path().join(&name), "x").expect("write");
        words.push(' ');
        words.push_str(&name);
    }
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text(words));
    let action = state.apply_input(InputEvent::Enter);
    finish(&mut state, action);
    assert_eq!(state.pending_file_names().len(), 8);
    assert!(state.status.contains("at most 8"), "{}", state.status);
}

#[test]
fn mixed_text_and_picture_use_selected_bytes_once_and_do_not_leak_into_the_next_turn() {
    use base64::Engine as _;
    let directory = tempfile::tempdir().expect("workspace");
    let note = directory.path().join("note.txt");
    let image = directory.path().join("small.png");
    let pixels = png(12, 8);
    std::fs::write(&note, "selected text").unwrap();
    std::fs::write(&image, &pixels).unwrap();
    let mut state = state_with(directory.path(), Clipboard::Nothing, None);
    state.apply_input(InputEvent::Text("/attach note.txt small.png".into()));
    let prepare = state.apply_input(InputEvent::Enter);
    finish(&mut state, prepare);
    // Changing files after the cards are ready must not change what is sent.
    std::fs::write(&note, "new private contents").unwrap();
    std::fs::remove_file(&image).unwrap();
    state.apply_input(InputEvent::Text("Compare both.".into()));
    let TuiAction::Dispatch(AppCommand::SubmitTaskWithFiles { prompt, files }) =
        state.apply_input(InputEvent::Enter)
    else {
        panic!("expected a mixed-file submission");
    };
    assert_eq!(prompt, "Compare both.");
    assert_eq!(files.len(), 2);
    let decode = |index: usize| {
        base64::engine::general_purpose::STANDARD
            .decode(&files[index].data_base64)
            .unwrap()
    };
    assert_eq!(files[0].name, "note.txt");
    assert_eq!(decode(0), b"selected text");
    assert_eq!(files[1].name, "small.png");
    assert_eq!(decode(1), pixels);
    state.apply_input(InputEvent::Text("Next turn.".into()));
    assert!(!matches!(
        state.apply_input(InputEvent::Enter),
        TuiAction::Dispatch(AppCommand::SubmitTaskWithFiles { .. })
    ));
}
