// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::Mutex,
};

use argentum_platform::{PlatformError, SecretStore};
use argentum_view::{
    desk::Order,
    jobs::Report,
    market::{By, Shelf},
};

use super::*;
use crate::{CommandHost, HostConfig};

#[derive(Default)]
pub(super) struct Secrets(Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
    fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
        let kept = self.0.lock().unwrap();
        Ok(kept.get(key).map(|text| SecretValue::new(text.clone())))
    }
    fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
        let mut kept = self.0.lock().unwrap();
        kept.insert(key.to_owned(), value.expose().to_owned());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), PlatformError> {
        self.0.lock().unwrap().remove(key);
        Ok(())
    }
}

/// A project with the real runtime, and the shelf the owner sees.
pub(super) struct Desk {
    pub(super) host: CommandHost,
    pub(super) market: Market,
    pub(super) shelf: Shelf,
    pub(super) secrets: Arc<Secrets>,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    root: tempfile::TempDir,
}

impl Desk {
    pub(super) async fn open() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("project");
        std::fs::create_dir(&folder).unwrap();
        let folder = std::fs::canonicalize(folder).unwrap();
        let database = root.path().join("store.sqlite3");
        let secrets = Arc::new(Secrets::default());
        let mut config = HostConfig::in_memory(&folder).with_secret_store(secrets.clone());
        config.database = Some(database.clone());
        let host = CommandHost::start_composed(config).await.unwrap();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let there = Arc::clone(&files);
        let market = Market::new(host.local_handle(), &folder, root.path(), &database)
            .unwrap()
            .with_files(Arc::new(move |address, _| {
                let file = there.lock().unwrap().get(&address).cloned();
                Box::pin(async move { file.ok_or("There is nothing there.".to_owned()) })
            }));
        Self {
            host,
            market,
            shelf: Shelf::new(catalog()),
            secrets,
            files,
            root,
        }
    }

    pub(super) fn project(&self) -> PathBuf {
        self.market.folder.clone()
    }

    fn look(&mut self) {
        let added = self.market.added().unwrap();
        self.shelf.hear(&Report::Added(added));
    }

    /// Does what the shelf asks for, as the window and the command line do.
    async fn act(&mut self, orders: Vec<Order>) -> Result<Option<String>, String> {
        let stop = CancellationToken::new();
        let market = self.market.clone();
        let mut said = None;
        for order in orders {
            let Order::Job(job) = order else {
                panic!("not a job: {order:?}");
            };
            let done = market.work(&job, &|_, _, _| {}, &stop).await;
            let done = done.map(|note| said = note);
            self.look();
            self.shelf.hear(&match &done {
                Ok(()) => Report::Done(job),
                Err(why) => Report::Failed {
                    job,
                    why: why.clone(),
                },
            });
            done?;
        }
        Ok(said)
    }

    async fn get(&mut self, id: &str) -> Result<(), String> {
        let variant = self.shelf.find(id).unwrap().best().id.clone();
        let orders = self.shelf.get(id, &variant, By::Owner).unwrap();
        self.act(orders).await.map(drop)
    }

    async fn turn_on(&mut self, id: &str, key: Option<&str>) -> Result<(), String> {
        let variant = self.shelf.find(id).unwrap().best().id.clone();
        let review = self.shelf.review(id, &variant).unwrap();
        let orders = self.shelf.turn_on(&review, key, By::Owner).unwrap();
        self.act(orders).await.map(drop)
    }

    /// The tools the agent may call.
    fn tools(&self, id: &str) -> Vec<String> {
        let state = self.market.state(id).unwrap().unwrap();
        let record = self.market.record(&state.item.place).unwrap().unwrap();
        record.definition.allowed_tools
    }

    fn keys(&self) -> usize {
        let kept = self.secrets.0.lock().unwrap();
        kept.keys().filter(|key| key.contains("extension")).count()
    }

    /// Nothing keeps a file open when the project was closed.
    pub(super) async fn close(self) {
        let Self {
            host, market, root, ..
        } = self;
        let mut host = host;
        host.shutdown().await.unwrap();
        drop((host, market));
        root.close().unwrap();
    }
}

/// An MCP server on this computer that wants `key`.
pub(super) fn server(key: Option<&'static str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut length, mut may) = (0, key.is_none());
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                let line = line.trim();
                let (name, value) = line.split_once(": ").unwrap_or((line, ""));
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.parse().unwrap(),
                    "authorization" => may |= value.strip_prefix("Bearer ") == key,
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            if reader.read_exact(&mut body).is_err() {
                continue;
            }
            let (status, answer) = if !may {
                ("401 Unauthorized", String::new())
            } else {
                match answer(&body) {
                    Some(answer) => ("200 OK", answer),
                    None => ("202 Accepted", String::new()),
                }
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            );
        }
    });
    address
}

fn answer(body: &[u8]) -> Option<String> {
    let asked: serde_json::Value = serde_json::from_slice(body).ok()?;
    let id = asked.get("id")?;
    let schema = serde_json::json!({"type": "object"});
    let result = match asked["method"].as_str()? {
        "initialize" => serde_json::json!({
            "protocolVersion": "2025-11-25",
            "serverInfo": {"name": "test", "version": "1"},
            "capabilities": {"tools": {}},
        }),
        "tools/list" => serde_json::json!({"tools": [
            {"name": "read", "description": "Reads", "inputSchema": schema},
            {"name": "write", "description": "Writes", "inputSchema": schema},
        ]}),
        _ => {
            let error = serde_json::json!({"code": -32601, "message": "unknown"});
            let answer = serde_json::json!({"jsonrpc": "2.0", "id": id, "error": error});
            return Some(answer.to_string());
        }
    };
    Some(serde_json::json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_a_key_goes_on_off_and_away() {
    let mut desk = Desk::open().await;
    let address = server(Some("right"));
    let (id, orders) = desk
        .shelf
        .add_server("My notes", &address, Some(("Key", "wrong")), By::Owner)
        .unwrap();
    // Adding contacts nobody, so a wrong key shows only when it is turned on.
    desk.act(orders).await.unwrap();
    assert!(!desk.shelf.is_on(&id));
    assert_eq!(desk.keys(), 1);
    let why = desk.turn_on(&id, None).await.unwrap_err();
    assert_eq!(
        why,
        "The server wants a key, or did not take the one it got."
    );
    assert_eq!(desk.shelf.failed(&id), Some(&*why));
    assert!(!desk.shelf.is_on(&id));

    desk.turn_on(&id, Some("right")).await.unwrap();
    assert!(desk.shelf.is_on(&id));
    assert_eq!(desk.shelf.failed(&id), None);
    let offered = &desk.shelf.have(&id).unwrap().tools;
    assert_eq!(offered[1].description, "Writes");
    assert_eq!(desk.tools(&id), ["read", "write"]);

    let orders = desk.shelf.set_tool(&id, "write", false, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(desk.shelf.is_on(&id));
    assert_eq!(desk.tools(&id), ["read"]);

    // The choice stays while it is off, and the key too.
    let orders = desk.shelf.turn_off(&id, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(!desk.shelf.is_on(&id));
    desk.turn_on(&id, None).await.unwrap();
    assert_eq!(desk.tools(&id), ["read"]);

    // Another key is tried at once. One that does not work turns the server off.
    let orders = desk.shelf.save_key(&id, "own", "right", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(desk.shelf.is_on(&id));
    let orders = desk.shelf.save_key(&id, "own", "wrong", By::Owner).unwrap();
    assert!(desk.act(orders).await.is_err());
    assert!(!desk.shelf.is_on(&id));

    let orders = desk.shelf.forget_key(&id, "own", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert_eq!(desk.keys(), 0);
    assert_eq!(desk.shelf.problem(&id), Some(AddedProblem::NoKey));
    // A key alone turns nothing on that was off.
    let orders = desk.shelf.save_key(&id, "own", "right", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(!desk.shelf.is_on(&id));

    let orders = desk.shelf.remove(&id, "own", By::Owner).unwrap();
    assert_eq!(desk.act(orders).await.unwrap(), None);
    assert!(desk.shelf.find(&id).is_none());
    assert_eq!(desk.keys(), 0);
    assert!(desk.market.local.extension_records().unwrap().is_empty());
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_does_not_answer_is_not_turned_on() {
    let mut desk = Desk::open().await;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/mcp", listener.local_addr().unwrap());
    drop(listener);
    let (id, orders) = desk
        .shelf
        .add_server("Gone", &address, None, By::Owner)
        .unwrap();
    desk.act(orders).await.unwrap();
    let why = desk.turn_on(&id, None).await.unwrap_err();
    assert_eq!(why, "The server did not answer as an MCP server.");
    let record = &desk.market.local.extension_records().unwrap()[0];
    assert!(!record.active);

    // One that was stopped in the middle is not on either.
    let (id, orders) = desk
        .shelf
        .add_server("Late", &server(None), None, By::Owner)
        .unwrap();
    desk.act(orders).await.unwrap();
    let item = desk.shelf.find(&id).unwrap().clone();
    let stop = CancellationToken::new();
    stop.cancel();
    let put = Put {
        item: &item,
        variant: "own",
        key: None,
        left_out: &[],
        on: true,
    };
    let stopped = desk.market.put(put, &|_, _, _| {}, &stop).await;
    assert_eq!(stopped, Err(STOPPED.to_owned()));
    desk.look();
    assert!(!desk.shelf.is_on(&id));
    desk.close().await;
}

/// Windows brings PowerShell along, and only there a program can be a server.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread")]
async fn a_program_gets_its_key_by_name_and_its_arguments() {
    const SCRIPT: &str = r#"
param([string]$mode)
while ($null -ne ($line = [Console]::In.ReadLine())) {
    $asked = $line | ConvertFrom-Json
    if ($null -eq $asked.id) { continue }
    $id = $asked.id | ConvertTo-Json -Compress
    $tool = 'no_key'
    if ($env:NOTES_KEY -eq 'right') { $tool = 'has_key' }
    if ($asked.method -eq 'initialize') {
        $body = '"result":{"protocolVersion":"2025-11-25","serverInfo":{"name":"test","version":"1"},"capabilities":{"tools":{}}}'
    } elseif ($asked.method -eq 'tools/list') {
        $body = '"result":{"tools":[{"name":"' + $tool + '","description":"' + $mode + '","inputSchema":{"type":"object"}}]}'
    } else {
        $body = '"error":{"code":-32601,"message":"unknown"}'
    }
    [Console]::Out.WriteLine('{"jsonrpc":"2.0","id":' + $id + ',' + $body + '}')
}
"#;
    let mut desk = Desk::open().await;
    let script = desk.root.path().join("a server.ps1");
    std::fs::write(&script, SCRIPT).unwrap();
    let line = format!(
        "powershell -NoProfile -ExecutionPolicy Bypass -File \"{}\" \"two words\"",
        script.display()
    );
    let (id, orders) = desk
        .shelf
        .add_server("Notes", &line, Some(("NOTES_KEY", "right")), By::Owner)
        .unwrap();
    desk.act(orders).await.unwrap();
    desk.turn_on(&id, None).await.unwrap();
    let tools = &desk.shelf.have(&id).unwrap().tools;
    assert_eq!(tools[0].name, "has_key");
    assert_eq!(tools[0].description, "two words");

    let (id, orders) = desk
        .shelf
        .add_server("Nothing", "no-such-program --serve", None, By::Owner)
        .unwrap();
    let why = desk.act(orders).await.unwrap_err();
    assert_eq!(why, "no-such-program is not on this computer.");
    // It never came, so it only leaves the list.
    assert!(desk.shelf.remove(&id, "own", By::Owner).unwrap().is_empty());
    assert!(desk.shelf.find(&id).is_none());
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_was_set_up_somewhere_else_is_shown_and_kept() {
    let mut desk = Desk::open().await;
    let address = server(None);
    let (id, orders) = desk
        .shelf
        .add_server("Other", &address, None, By::Owner)
        .unwrap();
    desk.act(orders).await.unwrap();
    // The same definition without a word about it in the list.
    let state = desk.market.state(&id).unwrap().unwrap();
    let mut definition = desk.market.record(&state.item.place).unwrap().unwrap();
    let orders = desk.shelf.remove(&id, "own", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    definition.definition.resource_prefixes = vec!["memo://".into()];
    let place = definition.definition.namespace.clone();
    let local = &desk.market.local;
    local
        .configure_extension(definition.definition)
        .await
        .unwrap();

    desk.look();
    let id = format!("own.server.{place}");
    let item = desk.shelf.find(&id).unwrap();
    assert_eq!(item.line, address);
    assert!(!desk.shelf.is_on(&id));
    desk.turn_on(&id, None).await.unwrap();
    assert!(desk.shelf.is_on(&id));
    let record = desk.market.record(&place).unwrap().unwrap();
    assert_eq!(record.definition.resource_prefixes, ["memo://"]);
    assert_eq!(record.definition.allowed_tools, ["read", "write"]);
    let orders = desk.shelf.remove(&id, "own", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(desk.market.local.extension_records().unwrap().is_empty());
    desk.close().await;
}

/// Whoever has an older text gets the new one only when the version says so.
#[test]
fn a_changed_skill_of_ours_has_a_new_version() {
    let ours = [
        (
            "skill.review-changes",
            "1",
            "61097bcdef741674578e7e0ba51d3fbda0456df0ee90cfc9a4a6800783bbb37f",
        ),
        (
            "skill.find-the-cause",
            "1",
            "8849e5451a26e3875a93cc2260c3f09bb5e5f51d6b39a4f802babf2c4ef85be7",
        ),
        (
            "skill.release-notes",
            "1",
            "8d5aa1230668ba56718d8246ec12572a96467708c392cc69a4e28673ae3357e7",
        ),
        (
            "skill.project-instructions",
            "1",
            "90b93a794e32308721902dcf49069b87f346f86f878e014da86c23bf0d0939ed",
        ),
        (
            "skill.write-a-skill",
            "1",
            "4352137259c7fcc20a1c9cbdf286f9f19169da2ddfdb7f0f0770438bf0b1350c",
        ),
        (
            "skill.design-a-widget",
            "1",
            "3a9d342b910f6d01fdc0e5afc63b68530d31c52821dd206b43938feed62d1cf7",
        ),
    ];
    let items = catalog();
    let packed: Vec<_> = items
        .iter()
        .filter_map(|item| match &item.best().run {
            Run::Packed(files) => Some((item, files)),
            _ => None,
        })
        .collect();
    assert_eq!(packed.len(), ours.len());
    for ((item, files), (id, version, known)) in packed.iter().zip(ours) {
        assert_eq!((&*item.id, &*item.best().version), (id, version));
        let text = &files[0].1;
        assert_eq!(
            sum(text.as_bytes()),
            known,
            "{id} changed, so it needs a new version"
        );
        // The agent decides by this line whether to read the rest.
        let about = text
            .lines()
            .find_map(|line| line.strip_prefix("description: "));
        assert!(about.is_some_and(|about| about.contains("Use ") && about.len() <= 250));
        assert_eq!(item.best().bytes, None);
        assert_eq!(item.publisher, "Argentum");
    }
}

/// A skill that is part of Argentum is written without a download, and what somebody
/// changed in one stays whole when a newer version cannot take its place.
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_of_ours_is_written_again_and_never_over_a_change() {
    let mut desk = Desk::open().await;
    let id = "skill.review-changes";
    desk.look();
    desk.turn_on(id, None).await.unwrap();
    assert!(desk.shelf.is_on(id));
    let folder = desk.project().join(".agents/skills/review-changes");
    let file = folder.join("SKILL.md");
    let text = std::fs::read_to_string(&file).unwrap();
    let state = desk.market.state(id).unwrap().unwrap();
    assert_eq!(
        (&*state.item.place, &*state.item.version),
        ("review-changes", "1")
    );
    let place = check_skill_document(&text).unwrap();
    assert_eq!(place, "review-changes");

    // Its files are gone, and come back. It asks again before the agent reads it.
    std::fs::remove_dir_all(&folder).unwrap();
    desk.look();
    assert_eq!(desk.shelf.problem(id), Some(AddedProblem::Missing));
    desk.get(id).await.unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    assert_eq!(desk.shelf.problem(id), None);
    assert!(!desk.shelf.is_on(id));
    desk.turn_on(id, None).await.unwrap();

    // A newer one with a second file, and then one more while the owner has changed that.
    let newer = |version: &str| {
        let mut items = catalog();
        let item = items.iter_mut().find(|item| item.id == id).unwrap();
        let variant = &mut item.variants[0];
        variant.version = version.to_owned().into();
        let Run::Packed(files) = &mut variant.run else {
            panic!("it is downloaded");
        };
        files.push(("more.md".into(), format!("Version {version}").into()));
        Shelf::new(items)
    };
    desk.shelf = newer("2");
    desk.look();
    let orders = desk.shelf.update(id, None, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(desk.shelf.is_on(id) && folder.join("more.md").exists());
    let mine = format!("{text}Mine.\n");
    std::fs::write(&file, &mine).unwrap();
    desk.shelf = newer("3");
    desk.look();
    assert_eq!(desk.shelf.problem(id), Some(AddedProblem::Changed));
    let orders = desk.shelf.update(id, None, By::Owner).unwrap();
    let why = desk.act(orders).await.unwrap_err();
    assert!(why.contains("so they stay"), "{why}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), mine);
    assert_eq!(
        std::fs::read_to_string(folder.join("more.md")).unwrap(),
        "Version 2"
    );
    // It is still on the list.
    assert!(desk.market.state(id).unwrap().is_some());
    desk.close().await;
}

fn skill_text(name: &str, body: &str) -> String {
    format!("---\nname: {name}\ndescription: Writes notes.\n---\n{body}\n")
}

/// The list with a skill in it that has two files.
fn listed(text: &str, version: &str) -> Vec<Item> {
    let mut items = catalog();
    let skill = items.iter_mut().find(|item| item.kind == Kind::Skill);
    let item = skill.unwrap();
    item.id = "skill.notes".into();
    item.name = "Notes".into();
    let variant = &mut item.variants[0];
    variant.version = version.to_owned().into();
    let file = |path: &str, bytes: &[u8]| (path.to_owned().into(), sum(bytes).into());
    variant.run = Run::Files {
        base: "https://files.test/".into(),
        files: vec![
            file("SKILL.md", text.as_bytes()),
            file("more/a.txt", b"more"),
        ],
    };
    items
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skill_is_written_checked_and_taken_away_again() {
    let mut desk = Desk::open().await;
    let text = skill_text("notes", "One.");
    desk.shelf = Shelf::new(listed(&text, "1"));
    desk.look();
    let folder = desk.project().join(".agents/skills/notes");
    let serve = |desk: &Desk, text: &str| {
        let mut files = desk.files.lock().unwrap();
        files.insert("https://files.test/SKILL.md".into(), text.into());
        files.insert("https://files.test/more/a.txt".into(), b"more".to_vec());
    };

    serve(&desk, "Not what was read.");
    let why = desk.get("skill.notes").await.unwrap_err();
    assert!(why.contains("not the expected file"), "{why}");
    assert!(!folder.exists());

    serve(&desk, &text);
    desk.get("skill.notes").await.unwrap();
    assert!(folder.exists() && !desk.shelf.is_on("skill.notes"));
    desk.turn_on("skill.notes", None).await.unwrap();
    assert!(desk.shelf.is_on("skill.notes"));
    let written = std::fs::read_to_string(folder.join("SKILL.md")).unwrap();
    assert_eq!(written, text);
    assert!(folder.join("more/a.txt").is_file());

    // Off and on again gets nothing.
    let orders = desk.shelf.turn_off("skill.notes", By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(!desk.shelf.is_on("skill.notes") && folder.exists());
    desk.files.lock().unwrap().clear();
    desk.turn_on("skill.notes", None).await.unwrap();

    // A newer version takes its place.
    let newer = skill_text("notes", "Two.");
    desk.shelf = Shelf::new(listed(&newer, "2"));
    desk.look();
    assert_eq!(desk.shelf.updates().len(), 1);
    serve(&desk, &newer);
    let orders = desk.shelf.update("skill.notes", None, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(desk.shelf.is_on("skill.notes") && desk.shelf.updates().is_empty());
    let written = std::fs::read_to_string(folder.join("SKILL.md")).unwrap();
    assert_eq!(written, newer);

    // What somebody changed is not ours to delete.
    std::fs::write(folder.join("SKILL.md"), "Changed.").unwrap();
    desk.look();
    assert_eq!(
        desk.shelf.problem("skill.notes"),
        Some(AddedProblem::Missing)
    );
    let variant = desk.shelf.find("skill.notes").unwrap().best().id.clone();
    let orders = desk
        .shelf
        .remove("skill.notes", &variant, By::Owner)
        .unwrap();
    let said = desk.act(orders).await.unwrap().unwrap();
    assert_eq!(
        said,
        "Files in .agents/skills/notes were changed, so they stay."
    );
    assert!(folder.join("SKILL.md").exists() && !folder.join("more").exists());
    desk.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_and_what_the_project_has_can_be_skills() {
    let mut desk = Desk::open().await;
    let own = desk.root.path().join("From here");
    std::fs::create_dir_all(own.join(".git")).unwrap();
    std::fs::write(own.join(".git/config"), "x").unwrap();
    let typed = own.to_string_lossy().into_owned();
    let (id, orders) = desk.shelf.add_skill(&typed, By::Owner).unwrap();
    let why = desk.act(orders).await.unwrap_err();
    assert_eq!(why, "There is no SKILL.md in this folder.");
    desk.shelf.remove(&id, "own", By::Owner).unwrap();

    std::fs::write(own.join("SKILL.md"), skill_text("from-here", "Do it.")).unwrap();
    let (id, orders) = desk.shelf.add_skill(&typed, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    let folder = desk.project().join(".agents/skills/from-here");
    assert!(folder.join("SKILL.md").is_file() && !folder.join(".git").exists());
    assert!(!desk.shelf.is_on(&id));
    desk.turn_on(&id, None).await.unwrap();
    assert!(desk.shelf.is_on(&id));

    // One the project brought along is there, off, and not ours to remove.
    let theirs = desk.project().join(".agents/skills/theirs");
    std::fs::create_dir_all(&theirs).unwrap();
    std::fs::write(theirs.join("SKILL.md"), skill_text("theirs", "Do it.")).unwrap();
    desk.look();
    let id = "project.skill.theirs";
    assert!(!desk.shelf.is_on(id));
    assert_eq!(desk.shelf.find(id).unwrap().line, "Writes notes.");
    desk.turn_on(id, None).await.unwrap();
    assert!(desk.shelf.is_on(id) && !desk.shelf.can_remove(id));
    let orders = desk.shelf.turn_off(id, By::Owner).unwrap();
    desk.act(orders).await.unwrap();
    assert!(!desk.shelf.is_on(id) && theirs.join("SKILL.md").is_file());
    desk.close().await;
}

#[test]
fn a_program_is_found_by_its_path_or_its_name() {
    let root = tempfile::tempdir().unwrap();
    let spaced = root.path().join("my tools");
    std::fs::create_dir(&spaced).unwrap();
    let tool = spaced.join(format!("tool{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&tool, "x").unwrap();
    let project = root.path().join("project");
    std::fs::create_dir(&project).unwrap();
    let line = format!("{} --serve \"a b\" \"\"", tool.display());
    let (found, args) = program(&line, &project).unwrap();
    assert_eq!(found, tool);
    assert_eq!(args, ["--serve", "a b", ""]);
    let quoted = format!("\"{}\" x", tool.display());
    // A quoted path is one word.
    assert_eq!(split_command(&quoted)[0], tool.to_string_lossy());
    for wrong in ["", "  ", "./tool", "no-such-program"] {
        assert!(program(wrong, &project).is_err(), "{wrong:?}");
    }
    if cfg!(windows) {
        let script = spaced.join("run.cmd");
        std::fs::write(&script, "x").unwrap();
        assert!(program(&script.to_string_lossy(), &project).is_err());
    }
}

#[test]
fn a_place_is_never_shared() {
    assert_eq!(namespace("server.context7"), "context7.context7");
    let own = namespace("own.server.context7");
    assert!(own.starts_with("own-context7-"));
    assert_ne!(
        namespace("own.server.my notes"),
        namespace("own.server.my-notes")
    );
    for id in [
        "own.server.\u{444}\u{430}\u{439}\u{43b}",
        "own.server.-",
        "own.server.x",
    ] {
        let place = namespace(id);
        let (package, name) = place.split_once('.').unwrap();
        assert!(
            package::valid_id(package) && package::valid_id(name),
            "{place}"
        );
    }
}

#[test]
fn a_project_shows_what_it_uses() {
    let root = tempfile::tempdir().unwrap();
    let at = root.path();
    assert_eq!(signs(at), []);
    std::fs::create_dir(at.join(".git")).unwrap();
    std::fs::write(at.join(".git/config"), "url = git@github.com:a/b.git").unwrap();
    std::fs::write(at.join("App.sln"), "").unwrap();
    std::fs::write(at.join("wrangler.toml"), "").unwrap();
    std::fs::write(
        at.join("package.json"),
        r#"{"devDependencies":{"playwright":"1"}}"#,
    )
    .unwrap();
    let all = [
        Sign::GitHub,
        Sign::Browser,
        Sign::Microsoft,
        Sign::Cloudflare,
    ];
    assert_eq!(signs(at), all);

    // A worktree keeps its remote in the main copy.
    let tree = at.join("tree");
    std::fs::create_dir_all(at.join(".git/worktrees/tree")).unwrap();
    std::fs::create_dir(&tree).unwrap();
    std::fs::write(at.join(".git/worktrees/tree/commondir"), "../..\n").unwrap();
    let link = format!("gitdir: {}\n", at.join(".git/worktrees/tree").display());
    std::fs::write(tree.join(".git"), link).unwrap();
    assert_eq!(signs(&tree), [Sign::GitHub]);
}

#[test]
fn every_model_of_the_list_says_how_it_would_run() {
    let small = MemoryFacts {
        system_memory_bytes: 4 << 30,
        gpu_memory_bytes: None,
    };
    let large = MemoryFacts {
        system_memory_bytes: 128 << 30,
        gpu_memory_bytes: Some(96 << 30),
    };
    let files = catalog()
        .iter()
        .flat_map(|item| item.variants.clone())
        .filter(|variant| variant.file().is_some())
        .count();
    let (small, large) = (fits(&small), fits(&large));
    assert_eq!((small.len(), large.len()), (files, files));
    assert!(large.values().all(|fit| *fit == Fit::Graphics));
    assert!(small.values().any(|fit| *fit == Fit::TooLarge));
}

/// Contacts one public server without a key and gets the skills of the list, to see
/// that they are what the list says.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "contacts public servers"]
async fn the_list_works_against_the_real_services() {
    let mut desk = Desk::open().await;
    let data = desk.root.path().to_path_buf();
    let database = data.join("store.sqlite3");
    let folder = desk.project();
    desk.market = Market::new(desk.market.local.clone(), &folder, &data, &database).unwrap();
    desk.look();
    let free: Vec<_> = catalog()
        .into_iter()
        .filter(|item| {
            let best = item.best();
            matches!(best.run, Run::Remote(_) | Run::Files { .. })
                && !best.need.as_ref().is_some_and(|need| need.secret)
        })
        .map(|item| item.id)
        .collect();
    let mut wrong = Vec::new();
    for id in free {
        if id.starts_with("skill.") {
            if let Err(why) = desk.get(&id).await {
                wrong.push(format!("{id}: {why}"));
                continue;
            }
        }
        match desk.turn_on(&id, None).await {
            Ok(()) => {
                let have = desk.shelf.have(&id).unwrap();
                println!("{id}: on, {} tools", have.tools.len());
            }
            Err(why) => wrong.push(format!("{id}: {why}")),
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    desk.close().await;
}
