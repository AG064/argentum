// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    worktrees::ChatWorktree, AppEvent, GitStatusSnapshot, GitViewState, TaskLifecycle,
};

use super::super::{tests::Stage, News};
use super::*;
use crate::{jobs::Job, panel::Tab};

impl Stage {
    /// The worktrees as the runtime knows them. `made` says whether the folder is there.
    fn trees(&mut self, always: bool, chats: &[(SessionId, Option<bool>)]) {
        let chats = chats.iter().map(|(session_id, made)| ChatWorktree {
            session_id: *session_id,
            title: "Second".into(),
            made: made.map(|there| MadeWorktree {
                folder: "A:/work.worktrees/calm-otter".into(),
                branch: "argentum/calm-otter".into(),
                away: !there,
                can_take_back: false,
            }),
            making: false,
        });
        self.event(AppEvent::WorktreesChanged(Worktrees {
            available: true,
            always,
            chats: chats.collect(),
        }));
    }

    fn sent_worktree(&self) -> Option<bool> {
        let mut orders = self.desk.out.iter().rev();
        let sent = orders.find_map(|order| match order {
            Order::Send { worktree, .. } => Some(*worktree),
            _ => None,
        });
        sent.expect("something was sent")
    }

    /// What was asked about files, and for which chat.
    fn looks(&mut self) -> Vec<(Option<SessionId>, AppCommand)> {
        let all = self.desk.out.drain(..).filter_map(|order| match order {
            Order::Look { chat, what } => Some((chat, what)),
            _ => None,
        });
        all.collect()
    }

    fn git_of(&mut self, chat: Option<SessionId>, branch: &str) {
        let status = GitStatusSnapshot {
            state: GitViewState::Ready,
            message: String::new(),
            branch: branch.into(),
            files: Vec::new(),
            truncated: false,
        };
        let seen = Ok(Box::new(AppEvent::GitStatusLoaded(status)));
        self.desk.news(News::Seen { chat, seen }, self.now);
    }

    fn branch(&self) -> Option<&str> {
        self.desk.git().map(|(branch, _)| branch)
    }
}

const PROJECT: Option<WorksIn> = Some(WorksIn::Choice { worktree: false });
const WORKTREE: Option<WorksIn> = Some(WorksIn::Choice { worktree: true });

#[test]
fn a_new_chat_chooses_and_an_old_one_has_nothing_to_say() {
    let mut stage = Stage::new();
    stage.desk.go_home();
    // The project is in no repository.
    assert_eq!(stage.desk.works_in(), None);
    stage.send("Hello");
    assert_eq!(stage.sent_worktree(), None);

    let mut stage = Stage::new();
    stage.trees(false, &[]);
    stage.desk.go_home();
    assert_eq!(stage.desk.works_in(), PROJECT);
    stage.desk.work_in(true);
    assert_eq!(stage.desk.works_in(), WORKTREE);
    let run = stage.send("Hello");
    assert_eq!(stage.sent_worktree(), Some(true));
    assert_eq!(stage.desk.works_in(), Some(WorksIn::Making));

    let chat = stage.chats[1];
    stage.desk.news(News::Sending { run, chat }, stage.now);
    assert_eq!(stage.desk.works_in(), Some(WorksIn::Making));
    stage.trees(false, &[(chat, Some(true))]);
    let Some(WorksIn::Worktree(made)) = stage.desk.works_in() else {
        panic!("it is made");
    };
    assert_eq!(made.branch, "argentum/calm-otter");
    // The choice was for that chat only.
    stage.desk.go_home();
    assert_eq!(stage.desk.works_in(), PROJECT);
}

#[test]
fn a_chat_in_the_project_does_not_speak_of_it() {
    let mut stage = Stage::new();
    stage.trees(false, &[]);
    let run = stage.send("Hello");
    assert_eq!(stage.sent_worktree(), None, "the chat is there already");
    assert_eq!(stage.desk.works_in(), None);
    stage.state(run, TaskLifecycle::Complete);
    assert_eq!(stage.desk.works_in(), None);
}

#[test]
fn all_new_chats_can_have_one_and_one_of_them_not() {
    let mut stage = Stage::new();
    stage.trees(true, &[]);
    stage.desk.go_home();
    assert_eq!(stage.desk.works_in(), WORKTREE);
    stage.desk.work_in(false);
    stage.send("Hello");
    assert_eq!(stage.sent_worktree(), Some(false));
}

#[test]
fn an_empty_chat_changes_its_mind_and_a_refusal_is_said() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.trees(false, &[]);
    assert_eq!(stage.desk.works_in(), PROJECT);
    stage.desk.work_in(true);
    let on = AppCommand::SetChatWorktree {
        session_id: chat,
        on: true,
    };
    assert_eq!(stage.desk.out.last(), Some(&Order::App(on.clone())));
    assert_eq!(stage.desk.works_in(), WORKTREE);
    let refused = News::Failed {
        order: Box::new(on),
        error: "a chat keeps the place where it began".into(),
    };
    stage.desk.news(refused, stage.now);
    assert_eq!(stage.desk.works_in(), PROJECT);
    let why = stage.desk.notice().expect("why");
    assert_eq!(why.text, "A chat keeps the place where it began.");

    // A worktree that could not be made leaves the choice open.
    stage.trees(false, &[(chat, None)]);
    let run = stage.send("Hello");
    assert_eq!(stage.desk.works_in(), Some(WorksIn::Making));
    stage.state(run, TaskLifecycle::Failed);
    assert_eq!(stage.desk.works_in(), WORKTREE);
}

#[test]
fn files_and_git_are_those_of_the_chat() {
    let mut stage = Stage::new();
    let [one, two] = stage.chats;
    stage.trees(false, &[(two, Some(true))]);
    stage.desk.show_side(Some(Tab::Files));
    stage.git_of(Some(one), "main");
    assert_eq!(stage.branch(), Some("main"));
    stage.desk.look_into(Some("a.rs"));
    stage.desk.find_files("a");
    stage.desk.out.clear();
    stage.desk.take_dirty();

    stage.desk.open_chat(two);
    let worktree = PathBuf::from("A:/work.worktrees/calm-otter");
    assert_eq!(stage.desk.folder(), Some(worktree));
    assert_eq!(stage.branch(), None);
    assert!(stage.desk.take_dirty().folder);
    let again = Order::Job(Job::FindFiles {
        chat: Some(two),
        text: "a".into(),
    });
    assert!(stage.desk.out.contains(&again));
    let looks = stage.looks();
    assert!(looks.iter().all(|(chat, _)| *chat == Some(two)));
    for what in [
        AppCommand::RefreshGitStatus,
        AppCommand::PreviewWorkspaceFile {
            path: "a.rs".into(),
        },
        AppCommand::ListWorkspaceDirectory {
            path: String::new(),
        },
    ] {
        assert!(looks.contains(&(Some(two), what)));
    }
    // An answer from the other folder comes too late.
    stage.git_of(Some(one), "main");
    assert_eq!(stage.branch(), None);
    stage.git_of(Some(two), "argentum/calm-otter");
    assert_eq!(stage.branch(), Some("argentum/calm-otter"));

    // A chat in the same folder keeps what was read.
    stage.desk.open_chat(one);
    stage.git_of(Some(one), "main");
    stage.looks();
    stage.desk.go_home();
    assert_eq!(stage.branch(), Some("main"));
    assert_eq!(stage.looks(), []);
}

#[test]
fn a_folder_that_went_away_shows_nothing_of_the_project() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.trees(false, &[(chat, Some(true))]);
    stage.git_of(Some(chat), "argentum/calm-otter");
    stage.trees(false, &[(chat, Some(false))]);
    assert_eq!((stage.desk.folder(), stage.branch()), (None, None));
    stage.git_of(None, "main");
    assert_eq!(stage.branch(), None);
}

#[test]
fn what_came_into_the_project_is_said_once_and_can_go_back() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.trees(false, &[(chat, Some(true))]);
    stage.desk.bring_changes();
    let bring = Order::App(AppCommand::BringWorktree { session_id: chat });
    assert_eq!(stage.desk.out.last(), Some(&bring));
    let brought = BroughtChanges {
        session_id: chat,
        files: vec!["a.rs".into()],
        taken_back: false,
    };
    stage.event(AppEvent::WorktreeBrought(brought.clone()));
    assert_eq!(stage.desk.take_brought(), Some(brought));
    assert_eq!(stage.desk.take_brought(), None);
    stage.desk.take_changes_back(chat);
    let back = AppCommand::TakeBackWorktree { session_id: chat };
    assert_eq!(stage.desk.out.last(), Some(&Order::App(back.clone())));
    let refused = News::Failed {
        order: Box::new(back),
        error: "there is nothing to take back".into(),
    };
    stage.desk.news(refused, stage.now);
    let why = stage.desk.notice().expect("why");
    assert_eq!(why.text, "There is nothing to take back.");
}
