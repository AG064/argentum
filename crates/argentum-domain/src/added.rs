// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Servers and skills the owner added to a project, and what they agreed to.
//!
//! This is a list for people. Whether a server may connect is decided by its extension
//! record, and whether a skill is offered to the agent by the text that was agreed to.

use serde::{Deserialize, Serialize};

use crate::Sha256Digest;

pub const MAX_ADDED_ITEMS: usize = 64;
/// One item as it is stored. A server with many tools stays well below it.
pub const MAX_ADDED_ITEM_BYTES: usize = 128 * 1024;
pub const MAX_ADDED_FILES: usize = 64;
/// The variant of a server that was set up somewhere else, such as from the command
/// line. What was set up there is kept as it is.
pub const KEPT: &str = "kept";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedKind {
    Server,
    Skill,
}

/// One thing an item can reach, in the words its owner read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgreedAccess {
    pub area: String,
    pub what: String,
    /// Whether it asks each time.
    pub asks: bool,
}

/// A tool a server offered when it was last turned on. Its text is the server's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedTool {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Whether the agent may see and call it.
    pub on: bool,
}

/// A file that came with a skill, by its path inside the skill's folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedFile {
    pub path: String,
    pub sha256: Sha256Digest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedItem {
    /// The same as in the list it came from, such as `server.context7`.
    pub id: String,
    pub kind: AddedKind,
    pub name: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub version: String,
    /// The address, program or folder it came from.
    #[serde(default)]
    pub source: String,
    /// What its key is called. A program reads it from the variable of this name.
    #[serde(default)]
    pub key_name: String,
    /// The extension namespace of a server, or the folder name of a skill.
    pub place: String,
    /// For a skill: the text that was agreed to. It is offered to the agent only while
    /// its file still has this checksum.
    #[serde(default)]
    pub digest: Option<Sha256Digest>,
    /// Whether a skill is offered to the agent. A server says so in its own record.
    #[serde(default)]
    pub on: bool,
    /// The files that came with it. Removing it removes these and no others.
    #[serde(default)]
    pub files: Vec<AddedFile>,
    #[serde(default)]
    pub tools: Vec<AddedTool>,
    #[serde(default)]
    pub agreed: Vec<AgreedAccess>,
}

/// Why an item that was added cannot be used now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedProblem {
    /// Its program or its text is not the one that was agreed to.
    Changed,
    /// Its program, package or file is not there.
    Missing,
    /// The access mode only allows reading.
    ReadOnly,
    /// Its key is not in the credential store.
    NoKey,
}

/// An item with what is true about it now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddedState {
    pub item: AddedItem,
    pub on: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<AddedProblem>,
    /// Whether a key is saved for it.
    pub has_key: bool,
}

impl AddedItem {
    /// Checks the shape before it is stored.
    pub fn is_valid(&self) -> bool {
        let short = |text: &str, most: usize| {
            !text.is_empty() && text.len() <= most && !text.chars().any(char::is_control)
        };
        let line =
            |text: &str, most: usize| text.len() <= most && !text.chars().any(char::is_control);
        short(&self.id, 128)
            && short(&self.name, 128)
            && short(&self.place, 160)
            && line(&self.variant, 128)
            && line(&self.version, 128)
            && line(&self.source, 4_096)
            && line(&self.key_name, 128)
            && self.files.len() <= MAX_ADDED_FILES
            && self.files.iter().all(|file| short(&file.path, 512))
            && self.tools.len() <= 128
            && self
                .tools
                .iter()
                .all(|tool| short(&tool.name, 128) && tool.description.len() <= 1_024)
            && self.agreed.len() <= 64
            && self
                .agreed
                .iter()
                .all(|entry| short(&entry.area, 64) && short(&entry.what, 512))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item() -> AddedItem {
        AddedItem {
            id: "skill.notes".into(),
            kind: AddedKind::Skill,
            name: "Notes".into(),
            variant: String::new(),
            version: String::new(),
            source: String::new(),
            key_name: String::new(),
            place: "notes".into(),
            digest: None,
            on: false,
            files: Vec::new(),
            tools: Vec::new(),
            agreed: Vec::new(),
        }
    }

    #[test]
    fn an_item_has_a_name_a_place_and_no_control_characters() {
        assert!(item().is_valid());
        let mut nameless = item();
        nameless.name.clear();
        assert!(!nameless.is_valid());
        let mut strange = item();
        strange.source = "https://example.com/\u{1b}[2J".into();
        assert!(!strange.is_valid());
        let mut crowded = item();
        crowded.files = vec![
            AddedFile {
                path: "a".into(),
                sha256: Sha256Digest("0".repeat(64)),
            };
            MAX_ADDED_FILES + 1
        ];
        assert!(!crowded.is_valid());
    }

    #[test]
    fn an_item_with_only_what_is_needed_still_reads() {
        let read: AddedItem = serde_json::from_str(
            r#"{"id":"server.x","kind":"server","name":"X","place":"server-x.server-x"}"#,
        )
        .unwrap();
        assert_eq!(read.kind, AddedKind::Server);
        assert!(!read.on && read.agreed.is_empty() && read.is_valid());
    }
}
