// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Chats that work in a Git worktree of their own: a copy of the project beside it, on a
//! branch of its own. So two chats never write to the same files.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::SessionId;

/// Where the chats of a project work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktrees {
    /// The project is in a Git repository.
    pub available: bool,
    /// New chats get a worktree by themselves.
    #[serde(default)]
    pub always: bool,
    /// The chats that have one or get one. All others work in the project's folder.
    #[serde(default)]
    pub chats: Vec<ChatWorktree>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatWorktree {
    pub session_id: SessionId,
    /// What the chat is called.
    #[serde(default)]
    pub title: String,
    /// Nothing until the first message makes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<MadeWorktree>,
    /// It is being made now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub making: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MadeWorktree {
    /// The folder the chat works in.
    pub folder: PathBuf,
    pub branch: String,
    /// The folder is gone. The next message makes it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
    /// What was brought into the project last can be taken back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub can_take_back: bool,
}

/// Files of the project that were written with the changes of a worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroughtChanges {
    pub session_id: SessionId,
    /// None when there was nothing new.
    pub files: Vec<String>,
    /// The changes were taken out of the project again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taken_back: bool,
}

impl Worktrees {
    pub fn of(&self, session: SessionId) -> Option<&ChatWorktree> {
        self.chats.iter().find(|chat| chat.session_id == session)
    }
}
