// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What goes with a message: files, pictures, a skill, and text that was not sent.

use std::path::PathBuf;

use argentum_view::{
    compose::Raw,
    desk::Order,
    domain::{AppCommand, drafts::ComposerDrafts},
};
use gpui::{
    ClipboardEntry, ClipboardString, ExternalPaths, FileDropEvent, Image, ImageFormat,
    PlatformInput,
};

use super::*;

const PICTURE: &[u8] = include_bytes!("../../assets/logo.png");

struct Folder(tempfile::TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().expect("a folder"))
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, bytes).expect("a file");
        path
    }
}

impl Desk {
    fn adds(&mut self, files: Vec<PathBuf>) {
        self.shell(|shell, _, cx| shell.attach(files.into_iter().map(Raw::File).collect(), cx));
        self.wait(200);
    }

    pub(super) fn wait(&mut self, ms: u64) {
        self.cx.advance_clock(Duration::from_millis(ms));
        self.draw();
    }

    fn pastes(&mut self, entries: Vec<ClipboardEntry>) {
        self.cx
            .update(|cx| cx.write_to_clipboard(ClipboardItem { entries }));
        self.keys("ctrl-v");
        self.wait(200);
    }

    /// The names of the files that went with the last message, and its skill.
    pub(super) fn went(&mut self) -> Option<(String, Vec<String>, Option<String>)> {
        self.sent().into_iter().rev().find_map(|order| match order {
            Order::Send {
                prompt,
                files,
                skill,
                ..
            } => Some((
                prompt,
                files.into_iter().map(|file| file.meta.name).collect(),
                skill,
            )),
            _ => None,
        })
    }

    fn has_skill(&self, name: &str) -> bool {
        self.sees(name) && self.sees("Remove the skill")
    }

    fn stored(&mut self) -> Vec<ComposerDrafts> {
        let sent = self.shell(|shell, _, _| std::mem::take(&mut shell.sent));
        sent.into_iter()
            .filter_map(|order| match order {
                Order::App(AppCommand::SaveDrafts { drafts }) => Some(drafts),
                _ => None,
            })
            .collect()
    }

    fn drop_event(&mut self, event: FileDropEvent) {
        let window = self.any();
        self.cx
            .update_window(window, |_, window, cx| {
                window.dispatch_event(PlatformInput::FileDrop(event), cx);
            })
            .expect("an open window");
        self.draw();
    }
}

#[test]
fn files_are_shown_taken_out_and_sent() {
    let folder = Folder::new();
    let mut desk = Desk::new();
    desk.adds(vec![
        folder.file("import.rs", b"fn import() {}"),
        folder.file("notes.md", b"# Notes"),
    ]);
    assert!(desk.sees("import.rs") && desk.sees("notes.md"));
    desk.click("Remove notes.md");
    assert!(!desk.sees("notes.md"));
    desk.sent();
    // Only files are a message too.
    desk.click("Send");
    let (prompt, files, _) = desk.went().expect("a message");
    assert_eq!(
        (prompt.as_str(), &files[..]),
        ("Look at the attached file.", &["import.rs".to_owned()][..])
    );
    // It is with the message now, not in the box.
    assert!(desk.sees("import.rs") && !desk.sees("Remove import.rs"));

    // A click shows what it says.
    desk.click("import.rs");
    assert!(desk.sees("Close (Esc)"));
    desk.click("Copy text");
    assert_eq!(desk.copied().as_deref(), Some("fn import() {}"));
    desk.keys("escape");
    assert!(!desk.sees("Close (Esc)") && desk.shell(|shell, _, _| shell.live()));
}

#[test]
fn a_file_no_model_can_read_says_why_and_stays_out() {
    let folder = Folder::new();
    let mut desk = Desk::new();
    desk.adds(vec![folder.file("tool.exe", &[0, 159, 146, 150, 0, 1])]);
    assert!(!desk.sees("tool.exe"));
    assert!(desk.sees("Dismiss"));
    desk.click("Dismiss");
    assert!(!desk.sees("Dismiss"));
    let many = (0..9)
        .map(|n| folder.file(&format!("{n}.txt"), b"x"))
        .collect();
    desk.adds(many);
    assert!(desk.sees("7.txt") && !desk.sees("8.txt") && desk.sees("Dismiss"));
}

#[test]
fn files_are_dropped_and_pasted_and_text_stays_text() {
    let folder = Folder::new();
    let mut desk = Desk::new();
    let paths = ExternalPaths(
        [folder.file("dropped.toml", b"a = 1")]
            .into_iter()
            .collect(),
    );
    let position = point(px(700.), px(300.));
    desk.drop_event(FileDropEvent::Entered { position, paths });
    desk.drop_event(FileDropEvent::Submit { position });
    desk.wait(200);
    assert!(desk.sees("dropped.toml"));

    let copied = ExternalPaths([folder.file("copied.txt", b"one")].into_iter().collect());
    desk.pastes(vec![ClipboardEntry::ExternalPaths(copied)]);
    assert!(desk.sees("copied.txt"));
    let image = Image::from_bytes(ImageFormat::Png, PICTURE.to_vec());
    desk.pastes(vec![ClipboardEntry::Image(image.clone())]);
    assert!(desk.sees("picture.png"));
    assert_eq!(desk.written(), "");
    // Cells of a table come as text and as a picture of it.
    let cells = ClipboardEntry::String(ClipboardString::new("1\t2".into()));
    desk.pastes(vec![cells, ClipboardEntry::Image(image)]);
    assert_eq!(desk.written(), "1\t2");
    let pictures = desk.shell(|shell, _, _| shell.desk().compose.files().len());
    assert_eq!(pictures, 3);
}

#[test]
fn a_picture_waits_for_a_model_that_reads_it() {
    let folder = Folder::new();
    let mut desk = Desk::new();
    desk.shell(|shell, window, cx| shell.show_open(crate::shell::Open::Models, window, cx));
    desk.arrive();
    desk.click("DeepSeek V4.1 Pro");
    desk.adds(vec![folder.file("screen.png", PICTURE)]);
    desk.write("What is wrong here?");
    desk.sent();
    desk.keys("enter");
    assert_eq!(desk.went(), None);
    if desk.sees("Turn on") {
        desk.click("Turn on");
        if !desk.sees("Send") {
            // The Marketplace says what it does before it is on.
            desk.click("Turn on");
            desk.wait(400);
            desk.shell(|shell, window, cx| {
                shell.show_home(cx);
                let handle = shell.field().focus_handle(cx);
                window.focus(&handle, cx);
            });
        }
    }
    assert!(desk.sees("screen.png"), "it is still there");
    desk.click("Choose a model");
    desk.click("Claude Opus 5.6");
    desk.wait(100);
    assert!(!desk.sees("Choose a model"));
    desk.sent();
    desk.click("Send");
    let (prompt, files, _) = desk.went().expect("a message");
    assert_eq!(prompt, "What is wrong here?");
    assert_eq!(files, ["screen.png"]);
    // The picture is shown with it and opens.
    desk.click("screen.png");
    assert!(desk.sees("Close (Esc)"));
}

#[test]
fn a_slash_finds_a_skill_without_the_mouse() {
    let mut desk = Desk::new();
    desk.types("/");
    assert!(desk.sees("release-notes") && desk.sees("frontend-design"));
    desk.types("web");
    assert!(desk.sees("webapp-testing") && !desk.sees("release-notes"));
    desk.keys("enter");
    assert!(desk.has_skill("webapp-testing"));
    assert_eq!(desk.written(), "");
    desk.sent();
    desk.write("Test the start page");
    desk.keys("enter");
    let (prompt, _, skill) = desk.went().expect("a message");
    assert_eq!(skill.as_deref(), Some("webapp-testing"));
    assert!(prompt.starts_with("Test the start page"));
    assert!(!desk.sees("Remove the skill"));

    // Another one is marked with the arrows, and Escape only closes the list.
    let mut desk = Desk::new();
    desk.types("/");
    desk.keys("down down down tab");
    assert!(desk.has_skill("webapp-testing"));
    desk.click("Remove the skill");
    desk.types("/");
    desk.keys("escape");
    assert!(!desk.sees("release-notes"));
    assert_eq!(desk.written(), "/");
    // A path is no skill.
    desk.types("usr/bin");
    desk.sent();
    desk.keys("enter");
    assert_eq!(desk.went().expect("a message").0, "/usr/bin");
}

#[test]
fn the_plus_offers_files_skills_and_earlier_drafts() {
    let mut desk = Desk::new();
    desk.click("Add files and more");
    assert!(desk.sees("Files") && desk.sees("Skills") && !desk.sees("Earlier drafts"));
    desk.click("Skills");
    desk.click("frontend-design");
    assert!(desk.has_skill("frontend-design") && !desk.sees("Get skills"));

    desk.write("Rewrite the import in one go");
    desk.keys("ctrl-a backspace");
    desk.click("Add files and more");
    desk.click("Earlier drafts");
    desk.click("Rewrite the import in one go");
    assert_eq!(desk.written(), "Rewrite the import in one go");
    desk.click("Add files and more");
    desk.click("Skills");
    desk.click("Get skills");
    assert!(desk.shell(|shell, _, _| shell.is_in_market()));
}

#[test]
fn what_is_not_sent_stays_with_its_chat() {
    let mut desk = Desk::new();
    desk.write("A new idea");
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert_eq!(desk.written(), "");
    desk.write("Ship on Friday");
    desk.shell(|shell, _, cx| shell.show_home(cx));
    assert_eq!(desk.written(), "A new idea");
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert_eq!(desk.written(), "Ship on Friday");

    // It is stored once, a moment later.
    desk.stored();
    desk.wait(300);
    assert!(desk.stored().is_empty());
    desk.write(".");
    desk.wait(1000);
    let stored = desk.stored();
    assert_eq!(stored.len(), 1);
    assert!(
        stored[0]
            .sessions
            .values()
            .any(|text| text == "Ship on Friday.")
    );
    desk.wait(2000);
    assert!(desk.stored().is_empty());

    // It is there again after a restart.
    desk.shell(|shell, _, cx| shell.reopen(stored[0].clone(), cx));
    desk.wait(100);
    desk.shell(|shell, _, cx| shell.show_session(0, cx));
    assert_eq!(desk.written(), "Ship on Friday.");

    // Closing does not wait for the moment.
    desk.write(" Or Monday");
    desk.stored();
    assert!(desk.shell(|shell, _, cx| shell.may_close(cx)));
    assert_eq!(desk.stored().len(), 1);
}

#[test]
fn a_message_with_files_waits_for_the_run_and_can_be_taken_back() {
    let folder = Folder::new();
    let mut desk = Desk::new();
    desk.write("Show progress");
    desk.keys("enter");
    desk.write("Compare it with this");
    desk.adds(vec![folder.file("old.rs", b"fn old() {}")]);
    desk.keys("enter");
    assert_eq!(desk.written(), "");
    assert!(desk.sees("1 file") && !desk.sees("Remove old.rs"));
    let joins = |order: &Order| matches!(order, Order::Steer { .. });
    assert!(!desk.sent().iter().any(joins));
    desk.click("Edit");
    assert_eq!(desk.written(), "Compare it with this");
    assert!(desk.sees("Remove old.rs") && !desk.sees("1 file"));
}
