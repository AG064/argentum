// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Chats in a worktree of their own with the real runtime and a real repository.

use std::path::Path;

use argentum_view::{desk::WorksIn, domain::ApprovalScope};

use super::*;

fn git(folder: &Path, words: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(words)
        .current_dir(folder)
        .output()
        .expect("Git");
    let why = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{words:?}: {why}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Room {
    /// A project in a repository with one commit.
    fn in_repository(model: &Model) -> Self {
        let root = tempfile::tempdir().expect("a folder");
        let project = root.path().join("project");
        std::fs::create_dir_all(&project).expect("a folder");
        std::fs::write(project.join("note.txt"), "zero").expect("a file");
        for words in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Argentum Test"],
            &["config", "user.email", "test@argentum.test"],
            &["config", "core.autocrlf", "false"],
            &["add", "."],
            &["commit", "--quiet", "-m", "First"],
        ] {
            git(&project, words);
        }
        let mut room = Self::open(root, Arc::default());
        connect(&room.host.as_ref().expect("open").orders(), model);
        room.until("the model", |desk| {
            desk.profile()
                .is_some_and(|profile| profile.id == "stand-in")
        });
        room.until("the repository", |desk| desk.worktrees().available);
        room
    }

    fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }

    #[track_caller]
    fn writes_there(&mut self, words: &str) {
        self.say(&format!("Write the note: {words}."));
        self.until("the question", |desk| desk.ask().is_some());
        let ask = self.desk.ask().expect("a question").id;
        self.desk.answer(ask, Some(ApprovalScope::Action));
        self.ended();
    }

    #[track_caller]
    fn brought(&mut self) -> (Vec<String>, bool) {
        let news = std::cell::RefCell::new(None);
        let began = Instant::now();
        while news.borrow().is_none() {
            self.pump();
            assert!(began.elapsed() < TIME, "{:?}", self.desk.notice());
            *news.borrow_mut() = self.desk.take_brought();
            std::thread::sleep(Duration::from_millis(5));
        }
        let brought = news.into_inner().expect("what was brought");
        (brought.files, brought.taken_back)
    }
}

fn note(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("note.txt")).expect("the note")
}

#[test]
fn a_chat_works_in_its_worktree_until_its_changes_are_brought() {
    let model = Model::start();
    let mut room = Room::in_repository(&model);
    room.until("the branch", |desk| {
        desk.git().map(|(branch, _)| branch) == Some("main")
    });
    room.desk.work_in(true);
    room.writes_there("one");

    let Some(WorksIn::Worktree(made)) = room.desk.works_in() else {
        panic!("{:?}", room.desk.works_in());
    };
    let project = room.project();
    assert_eq!(
        (note(&made.folder), note(&project)),
        ("one".into(), "zero".into())
    );
    // What the window shows of Git is from there as well.
    let branch = made.branch.clone();
    room.until("the branch of the chat", |desk| {
        desk.git() == Some((branch.as_str(), 1))
    });

    room.desk.bring_changes();
    assert_eq!(room.brought(), (vec!["note.txt".to_owned()], false));
    assert_eq!(note(&project), "one");
    assert_eq!(git(&project, &["branch", "--show-current"]), "main");
    let chat = room.desk.open().expect("a chat");
    room.desk.take_changes_back(chat);
    assert_eq!(room.brought(), (vec!["note.txt".to_owned()], true));
    assert_eq!(note(&project), "zero");

    // The chat keeps its place after a restart, and a removed folder comes back with the
    // next message.
    let mut room = room.again();
    if room.desk.open() != Some(chat) {
        room.desk.open_chat(chat);
    }
    room.until("the chat", |desk| !desk.entries().is_empty());
    room.until("its worktree", |desk| {
        matches!(desk.works_in(), Some(WorksIn::Worktree(_)))
    });
    room.desk.remove_worktree();
    room.until("the folder to go", |desk| desk.folder().is_none());
    assert!(!made.folder.exists());
    room.writes_there("two");
    assert_eq!(
        (note(&made.folder), note(&project)),
        ("two".into(), "zero".into())
    );

    // A new chat works in the project again.
    room.desk.go_home();
    assert_eq!(
        room.desk.works_in(),
        Some(WorksIn::Choice { worktree: false })
    );
    room.until("the branch of the project", |desk| {
        desk.git().map(|(branch, _)| branch) == Some("main")
    });
}
