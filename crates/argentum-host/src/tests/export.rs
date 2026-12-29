// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A chat as a file.

use argentum_view::jobs::Secret;

use super::*;

const KEY: &str = "a-key-of-this-test-0123456789";

impl Room {
    /// Writes the open chat into a file and gives what came back.
    fn exports(&mut self, name: &str) -> (PathBuf, Option<String>) {
        let path = self.root.path().join(name);
        let chat = self.desk.open().expect("a chat");
        let reports = self.job(Job::Export { chat, path });
        let mut files = reports.into_iter().filter_map(|report| match report {
            Report::Exported { path, trouble } => Some((path, trouble)),
            _ => None,
        });
        files.next().expect("a report of the file")
    }
}

#[test]
fn a_chat_is_written_into_a_file_without_saved_keys() {
    let model = Model::start();
    let mut room = Room::with(&model);
    room.does(Job::SaveKey {
        provider: "deepseek".into(),
        key: Secret::new(KEY),
    });
    room.say(&format!("The lantern is lit, and {KEY} is the key"));
    room.ended();
    let (path, trouble) = room.exports("chat.json");
    assert_eq!(trouble, None);
    let written = std::fs::read_to_string(path).expect("a file");
    let json: serde_json::Value = serde_json::from_str(&written).expect("JSON");
    assert!(json["session"].is_object());
    assert!(written.contains("The lantern is lit") && written.contains("All good."));
    assert!(!written.contains(KEY));

    // Where it cannot be written, that is said.
    let (_, trouble) = room.exports("nowhere/chat.json");
    let trouble = trouble.expect("a reason");
    assert!(
        trouble.starts_with("The file could not be written."),
        "{trouble}"
    );
}
