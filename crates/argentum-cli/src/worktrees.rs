// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where sessions work, as text for the command line and the terminal shell.

use std::path::Path;

use argentum_domain::{
    worktrees::{BroughtChanges, ChatWorktree, Worktrees},
    SessionId,
};

/// What goes with the folder of a worktree, and what stays.
pub const REMOVES: &str = "The branch and its changes stay, and the next message makes the folder again. Files that Git ignores, such as installed packages, are deleted.";

fn folder(path: &Path) -> String {
    let path = path.display().to_string();
    path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
}

/// Where a session with a worktree works.
pub fn place(chat: &ChatWorktree) -> String {
    match &chat.made {
        None if chat.making => "Its worktree is being made.".to_owned(),
        None => "The next message makes a worktree for it.".to_owned(),
        Some(made) if made.away => format!(
            "Works on {}. Its folder was removed, and the next message makes it again.",
            made.branch
        ),
        Some(made) => format!("Works on {} in {}", made.branch, folder(&made.folder)),
    }
}

/// Where one session works.
pub fn of_session(worktrees: &Worktrees, session: SessionId) -> String {
    match worktrees.of(session) {
        Some(chat) => place(chat),
        None => "Works in the folder of the project.".to_owned(),
    }
}

/// Where new sessions work, and the sessions with a worktree.
pub fn list(worktrees: &Worktrees) -> String {
    if !worktrees.available {
        return "Worktrees need a Git repository, and this project has none.\n".to_owned();
    }
    let mut text = match worktrees.always {
        true => "New sessions get a worktree.\n".to_owned(),
        false => "New sessions work in the folder of the project.\n".to_owned(),
    };
    for chat in &worktrees.chats {
        let row = format!("{}  {}\n    {}\n", chat.session_id, chat.title, place(chat));
        text.push_str(&row);
    }
    text
}

/// What came into the project, or went out of it again.
pub fn brought(brought: &BroughtChanges) -> String {
    let count = match brought.files.len() {
        0 => return "Nothing new to bring.".to_owned(),
        1 => "1 file".to_owned(),
        count => format!("{count} files"),
    };
    let what = match brought.taken_back {
        true => "taken back",
        false => "brought into the project",
    };
    format!("{count} {what}:\n  {}", brought.files.join("\n  "))
}

#[cfg(test)]
mod tests {
    use argentum_domain::worktrees::MadeWorktree;

    use super::*;

    #[test]
    fn sessions_are_listed_with_where_they_work() {
        let session = SessionId::new_v4();
        let mut worktrees = Worktrees::default();
        assert!(list(&worktrees).contains("need a Git repository"));
        worktrees.available = true;
        assert_eq!(
            list(&worktrees),
            "New sessions work in the folder of the project.\n"
        );
        worktrees.always = true;
        worktrees.chats.push(ChatWorktree {
            session_id: session,
            title: "Faster import".into(),
            made: None,
            making: false,
        });
        assert!(of_session(&worktrees, session).contains("next message makes"));
        worktrees.chats[0].made = Some(MadeWorktree {
            folder: r"\\?\A:\work.worktrees\calm-otter".into(),
            branch: "argentum/calm-otter".into(),
            away: false,
            can_take_back: false,
        });
        assert_eq!(
            list(&worktrees),
            format!(
                "New sessions get a worktree.\n{session}  Faster import\n    Works on argentum/calm-otter in A:\\work.worktrees\\calm-otter\n"
            )
        );
        assert!(of_session(&worktrees, SessionId::new_v4()).contains("folder of the project"));
    }

    #[test]
    fn brought_files_are_named() {
        let mut changes = BroughtChanges {
            session_id: SessionId::new_v4(),
            files: Vec::new(),
            taken_back: false,
        };
        assert_eq!(brought(&changes), "Nothing new to bring.");
        changes.files = vec!["src/a.rs".into(), "b.txt".into()];
        assert_eq!(
            brought(&changes),
            "2 files brought into the project:\n  src/a.rs\n  b.txt"
        );
        changes.taken_back = true;
        changes.files.pop();
        assert_eq!(brought(&changes), "1 file taken back:\n  src/a.rs");
    }
}
