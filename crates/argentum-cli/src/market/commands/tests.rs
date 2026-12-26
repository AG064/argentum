// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::sync::atomic::{AtomicBool, Ordering};

use super::super::tests::{server, Desk as Project};
use super::*;

/// Somebody at a console, or nobody.
#[derive(Default)]
struct Someone {
    there: AtomicBool,
    agrees: AtomicBool,
    types: Mutex<String>,
    said: Mutex<Vec<String>>,
    asked: Mutex<Vec<String>>,
}

impl Owner for Someone {
    fn say(&self, text: &str) {
        self.said.lock().unwrap().push(text.to_owned());
    }
    fn hint(&self, _: &str) {}
    fn agrees(&self, question: &str) -> Option<bool> {
        if !self.there.load(Ordering::SeqCst) {
            return None;
        }
        if question.is_empty() {
            return Some(true);
        }
        self.asked.lock().unwrap().push(question.to_owned());
        Some(self.agrees.load(Ordering::SeqCst))
    }
    fn types(&self, need: &Need) -> Result<SecretValue, String> {
        let typed = self.types.lock().unwrap().clone();
        self.asked.lock().unwrap().push(need.name.to_string());
        Ok(SecretValue::new(typed))
    }
}

struct Console {
    project: Project,
    owner: Someone,
}

impl Console {
    async fn open() -> Self {
        Self {
            project: Project::open().await,
            owner: Someone::default(),
        }
    }

    fn owner(&self, there: bool, agrees: bool, types: &str) {
        self.owner.there.store(there, Ordering::SeqCst);
        self.owner.agrees.store(agrees, Ordering::SeqCst);
        types.clone_into(&mut self.owner.types.lock().unwrap());
    }

    /// Runs one command as a new start of the program does. Returns what was said.
    async fn run(&self, words: &[&str]) -> Result<String, String> {
        self.owner.said.lock().unwrap().clear();
        self.owner.asked.lock().unwrap().clear();
        let words: Vec<String> = words.iter().map(|word| (*word).to_owned()).collect();
        let project = &self.project;
        let mut desk = Desk::new(
            project.host.local_handle(),
            project.market.clone(),
            None,
            project.secrets.clone(),
            &self.owner,
        );
        desk.run(&Asked::parse(&words)?).await?;
        Ok(self.owner.said.lock().unwrap().join("\n"))
    }

    fn asked(&self) -> Vec<String> {
        self.owner.asked.lock().unwrap().clone()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_needs_a_person_and_a_yes() {
    let console = Console::open().await;
    let address = server(Some("right"));
    let add = ["add-server", "Notes", &address, "--key"];
    // Text from a pipe is nobody.
    assert_eq!(console.run(&add).await.unwrap_err(), NOBODY);
    assert!(console.project.market.added().unwrap().items.is_empty());

    console.owner(true, false, "right");
    assert_eq!(console.run(&add).await.unwrap_err(), "Nothing was changed.");
    assert_eq!(console.asked(), ["Turn on Notes?"]);
    let listed = console.run(&["list", "--kind", "server"]).await.unwrap();
    assert!(listed.contains("off   own.server.notes  Notes"), "{listed}");

    console.owner(true, true, "wrong");
    let why = console.run(&["on", "notes"]).await.unwrap_err();
    assert_eq!(
        why,
        "The server wants a key, or did not take the one it got."
    );

    console.owner(true, true, "right");
    let said = console.run(&["on", "Notes"]).await.unwrap();
    assert!(
        said.contains("Tools: Every tool it offers, asks first"),
        "{said}"
    );
    assert!(said.ends_with("Notes is on, with 2 tools."), "{said}");
    assert_eq!(console.asked(), ["Turn on Notes?", "Key"]);

    // Fewer tools need no yes, and more of them do.
    console.owner(false, false, "");
    let tools = console.run(&["tools", "notes", "--without", "write"]);
    assert!(tools.await.unwrap().contains("off  write"));
    let all = console.run(&["tools", "notes", "--all"]).await;
    assert_eq!(all.unwrap_err(), NOBODY);
    let unknown = console.run(&["tools", "notes", "--without", "fly"]).await;
    assert_eq!(unknown.unwrap_err(), "Notes has no tool fly.");

    assert_eq!(
        console.run(&["off", "notes"]).await.unwrap(),
        "Notes is off."
    );
    assert_eq!(console.run(&["on", "notes"]).await.unwrap_err(), NOBODY);
    assert_eq!(console.run(&["remove", "notes"]).await.unwrap_err(), NOBODY);
    console.run(&["remove", "notes", "--yes"]).await.unwrap();
    assert!(console.run(&["show", "notes"]).await.is_err());
    console.project.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_there_is_can_be_found_and_read() {
    let console = Console::open().await;
    let found = console.run(&["search", "documentation"]).await.unwrap();
    assert!(found.contains("MCP servers") && found.contains("Context7"));
    let context = console.project.shelf.search("context7", None)[0].clone();
    let shown = console.run(&["show", "Context7"]).await.unwrap();
    assert!(shown.starts_with(&format!("Context7 ({})", context.id)));
    assert!(shown.contains("It can reach\n") && shown.contains(&*context.license));

    let written = console.run(&["show", &context.id, "--json"]).await.unwrap();
    let written: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(written["state"], "not here");
    assert_eq!(written["kind"], "MCP server");
    let listed = console.run(&["list", "--json"]).await.unwrap();
    let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
    assert!(listed["items"].is_array());
    assert_eq!(
        console.run(&["search", "qzx"]).await.unwrap(),
        "Nothing found."
    );
    let why = console.run(&["on", &context.id]).await.unwrap_err();
    assert!(why.contains("argentum market add"), "{why}");
    console.project.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_goes_on_with_its_service_and_off() {
    let console = Console::open().await;
    console.owner(true, true, "tvly-secret");
    let on = ["add", "module.web-search", "--variant", "tavily"];
    let said = console.run(&on).await.unwrap();
    assert!(said.ends_with("is on."), "{said}");
    assert!(!said.contains("tvly-secret"));
    let shown = console.run(&["show", "module.web-search", "--json"]);
    let shown: serde_json::Value = serde_json::from_str(&shown.await.unwrap()).unwrap();
    assert_eq!(
        (&shown["state"], &shown["variant"]),
        (&json!("on"), &json!("tavily"))
    );
    assert_eq!(console.project.market.search_keys(), ["tavily"]);

    let key = [
        "key",
        "module.web-search",
        "--variant",
        "tavily",
        "--remove",
    ];
    console.run(&key).await.unwrap();
    assert!(console.project.market.search_keys().is_empty());
    let shown = console.run(&["show", "module.web-search"]).await.unwrap();
    assert!(shown.contains("State    off"), "{shown}");
    let gone = console.run(&["remove", "module.web-search"]).await;
    assert!(gone.unwrap_err().contains("part of Argentum"));
    console.project.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_can_be_a_skill() {
    let console = Console::open().await;
    let folder = console.project.project().join("my-steps");
    std::fs::create_dir(&folder).unwrap();
    let text = "---\nname: my-steps\ndescription: How we do it\n---\nDo it well.\n";
    std::fs::write(folder.join("SKILL.md"), text).unwrap();
    console.owner(true, true, "");
    let folder = folder.to_string_lossy().into_owned();
    let said = console.run(&["add-skill", &folder]).await.unwrap();
    assert!(said.ends_with("my-steps is on."), "{said}");
    let listed = console.run(&["list", "--kind", "skill"]).await.unwrap();
    assert!(listed.contains("on    own.skill.my-steps"), "{listed}");
    console.project.close().await;
}

#[test]
fn a_command_is_read_as_it_was_typed() {
    let parse = |line: &str| {
        let words: Vec<String> = line.split('|').map(str::to_owned).collect();
        Asked::parse(&words)
    };
    // What belongs to a program is not an option of this command.
    let asked = parse("add-server|Files|--key|API_KEY|--|npx|-y|a b|--json").unwrap();
    assert_eq!(asked.words[2..], ["npx", "-y", "\"a b\"", "--json"]);
    assert_eq!(asked.key.as_deref(), Some("API_KEY"));
    assert!(!asked.json);
    let asked = parse("add-server|Notes|https://example.com/mcp|--key").unwrap();
    assert_eq!(asked.key.as_deref(), Some(""));
    assert!(!asked.only_reads());
    assert!(parse("tools|notes").unwrap().only_reads());
    assert!(!parse("tools|notes|--all").unwrap().only_reads());
    assert!(parse("list|--kind|thing").is_err());
    assert!(parse("add|a|--variant").is_err());
    assert!(parse("add|a|--force").is_err());
}

#[test]
fn a_model_of_hugging_face_is_known_by_its_place() {
    assert!(is_repo("Qwen/Qwen3.5-4B-GGUF"));
    for text in ["Qwen", "a/b/c", "../b", "/b", "a/", "a/b c", "https://a/b"] {
        assert!(!is_repo(text), "{text}");
    }
}
