// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::code::RUST;
use tokio::io::{BufReader, DuplexStream};

use super::*;

const QUICK: Waits = Waits {
    start: Duration::from_millis(400),
    work: Duration::from_millis(1500),
    quiet: Duration::from_millis(60),
    silence: Duration::from_millis(400),
    answer: Duration::from_millis(400),
};

/// The other side of a session: a server that says what a test makes it say.
struct Server {
    root: std::path::PathBuf,
    read: BufReader<tokio::io::ReadHalf<DuplexStream>>,
    write: tokio::io::WriteHalf<DuplexStream>,
}

impl Server {
    async fn hears(&mut self) -> Value {
        wire::read(&mut self.read)
            .await
            .unwrap()
            .expect("a message")
    }

    /// The next message with this method. What comes before it is passed over.
    async fn hears_of(&mut self, method: &str) -> Value {
        loop {
            let message = self.hears().await;
            if message["method"] == method {
                return message;
            }
        }
    }

    async fn says(&mut self, message: Value) {
        wire::write(&mut self.write, &message).await.unwrap();
    }

    async fn answers(&mut self, asked: &Value, result: Value) {
        self.says(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }))
            .await;
    }

    async fn notes(&mut self, method: &str, params: Value) {
        self.says(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
            .await;
    }

    fn address(&self, path: &str) -> String {
        let path = path
            .split('/')
            .fold(session::plain(&self.root), |whole, part| whole.join(part));
        url::Url::from_file_path(path).unwrap().into()
    }

    async fn finds(&mut self, path: &str, problems: &[(u32, u32, &str)]) {
        let found: Vec<_> = problems
            .iter()
            .map(|(line, severity, text)| {
                json!({
                    "range": { "start": { "line": line, "character": 0 } },
                    "severity": severity, "code": "E1", "message": text,
                })
            })
            .collect();
        let params = json!({ "uri": self.address(path), "diagnostics": found });
        self.notes("textDocument/publishDiagnostics", params).await;
    }

    async fn is_ready(&mut self, ready: bool) {
        let params = json!({ "health": "ok", "quiescent": ready });
        self.notes("experimental/serverStatus", params).await;
    }
}

struct Stage {
    folder: tempfile::TempDir,
    session: Session,
    server: Server,
}

async fn stage(language: &'static CodeLanguage) -> Stage {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("src")).unwrap();
    let (ours, theirs) = tokio::io::duplex(64 * 1024);
    let (read, write) = tokio::io::split(ours);
    let (their_read, their_write) = tokio::io::split(theirs);
    let mut server = Server {
        root: folder.path().to_path_buf(),
        read: BufReader::new(their_read),
        write: their_write,
    };
    let hello = async {
        let asked = server.hears_of("initialize").await;
        let root = asked["params"]["rootUri"].as_str().unwrap();
        assert!(
            root.starts_with("file:///") && !root.contains('?'),
            "{root}"
        );
        let able = json!({ "capabilities": { "positionEncoding": "utf-8" } });
        server.answers(&asked, able).await;
        server.hears_of("initialized").await;
    };
    let begun = Session::begin(language, folder.path(), read, write, None, QUICK);
    let (session, ()) = tokio::join!(begun, hello);
    Stage {
        session: session.unwrap(),
        folder,
        server,
    }
}

fn source(path: &str, text: &str) -> Source {
    let (_, kind) = language_of(path).unwrap();
    Source {
        path: path.into(),
        kind,
        text: text.into(),
    }
}

fn typescript() -> &'static CodeLanguage {
    language_of("a.ts").unwrap().0
}

#[tokio::test]
async fn problems_come_when_the_server_is_done() {
    let Stage {
        session,
        mut server,
        folder,
    } = stage(&RUST).await;
    let first = [source("src/a.rs", "one"), source("src/b.rs", "two")];
    let works = async {
        let opened = server.hears_of("textDocument/didOpen").await;
        let document = &opened["params"]["textDocument"];
        assert_eq!(document["text"], "one");
        assert_eq!(document["languageId"], "rust");
        assert_eq!(document["uri"], server.address("src/a.rs"));
        server.is_ready(false).await;
        server.finds("src/a.rs", &[(0, 1, "an old one")]).await;
        // Longer than it is ever silent, and still at work.
        tokio::time::sleep(QUICK.silence * 2).await;
        server
            .finds(
                "src/a.rs",
                &[(4, 1, "no such\n  name"), (1, 2, "unused"), (2, 4, "hint")],
            )
            .await;
        server.finds("src/c.rs", &[(9, 1, "broken")]).await;
        let check = json!({ "token": "rustAnalyzer/cargo check", "value": { "kind": "begin" } });
        server.notes("$/progress", check).await;
        server.is_ready(true).await;
        tokio::time::sleep(QUICK.quiet * 3).await;
        let end = json!({ "token": "rustAnalyzer/cargo check", "value": { "kind": "end" } });
        server.notes("$/progress", end).await;
        server
    };
    let (found, mut server) = tokio::join!(session.problems(&first), works);
    let found = found.unwrap();
    assert!(found.done && found.silent.is_empty(), "{found:?}");
    let paths = ["src/a.rs".to_owned(), "src/b.rs".to_owned()];
    let (summary, output) = about_problems(&paths, &found, "rust-analyzer");
    assert_eq!(summary, "1 error, 1 warning");
    assert_eq!(
        output,
        "src/a.rs: 1 error, 1 warning\n  line 5: error E1: no such name\n  line 2: warning E1: unused\n\
         src/b.rs: no problems\n\
         \nElsewhere in the project: 1 error\nsrc/c.rs: 1 error\n  line 10: error E1: broken\n"
    );

    // Asked again with nothing new, the answer is there.
    let again = tokio::time::timeout(QUICK.quiet, session.problems(&first)).await;
    assert_eq!(again.expect("at once").unwrap(), found);

    // The server hears of what changed, here and elsewhere in the project.
    std::fs::write(folder.path().join("src/new.rs"), "new").unwrap();
    let second = [source("src/a.rs", "ONE")];
    let works = async {
        let changed = server.hears_of("textDocument/didChange").await;
        assert_eq!(changed["params"]["contentChanges"][0]["text"], "ONE");
        assert_eq!(changed["params"]["textDocument"]["version"], 2);
        server.hears_of("textDocument/didSave").await;
        let outside = server.hears_of("workspace/didChangeWatchedFiles").await;
        let made = json!([{ "uri": server.address("src/new.rs"), "type": 1 }]);
        assert_eq!(outside["params"]["changes"], made);
        server.finds("src/a.rs", &[]).await;
        server.finds("src/c.rs", &[]).await;
        server
    };
    let (found, _server) = tokio::join!(session.problems(&second), works);
    let (summary, output) = about_problems(&paths[..1], &found.unwrap(), "rust-analyzer");
    assert_eq!(
        (summary.as_str(), output.as_str()),
        ("No problems", "src/a.rs: no problems\n")
    );
}

#[tokio::test]
async fn what_is_not_known_is_not_called_clean() {
    // This server says nothing about the file.
    let first = stage(typescript()).await;
    let paths = ["src/a.ts".to_owned()];
    let found = first
        .session
        .problems(&[source("src/a.ts", "one")])
        .await
        .unwrap();
    assert!(found.done);
    let (summary, output) = about_problems(&paths, &found, "the server");
    assert_eq!(summary, "the server is not done yet");
    assert_eq!(
        output,
        "src/a.ts: nothing known, the server said nothing about it\n"
    );

    // This one is still at work when the time is over.
    let mut second = stage(&RUST).await;
    second.server.is_ready(false).await;
    let found = second
        .session
        .problems(&[source("src/a.rs", "one")])
        .await
        .unwrap();
    assert!(!found.done);
    let (_, output) = about_problems(&["src/a.rs".to_owned()], &found, "rust-analyzer");
    assert!(output.ends_with(&format!("\n{NOT_DONE}\n")), "{output}");
}

#[tokio::test]
async fn a_name_has_a_type_a_definition_and_uses() {
    let Stage {
        session,
        mut server,
        folder: _folder,
    } = stage(typescript()).await;
    let text = "const reopen = 1;\n/* \u{e4} */ store.open();\n";
    let works = async {
        let place = json!({ "line": 1, "character": 15 });
        for _ in 0..3 {
            let asked = loop {
                let message = server.hears().await;
                if message.get("id").is_some() {
                    break message;
                }
            };
            assert_eq!(asked["params"]["position"], place, "{asked}");
            let at = |address: String, line: u32| json!({ "uri": address, "range": { "start": { "line": line } } });
            let answer = match asked["method"].as_str().unwrap() {
                "textDocument/hover" => {
                    json!({ "contents": { "kind": "markdown", "value": "```ts\nopen(): void\n```\nOpens it." } })
                }
                "textDocument/definition" => json!([{
                    "targetUri": server.address("src/store.ts"),
                    "targetSelectionRange": { "start": { "line": 6 } },
                }]),
                "textDocument/references" => {
                    let outside = std::env::temp_dir().join("lib.d.ts");
                    let outside = url::Url::from_file_path(outside).unwrap().to_string();
                    let here = server.address("src/a.ts");
                    json!([
                        at(here.clone(), 1),
                        at(here.clone(), 1),
                        at(here, 8),
                        at(outside, 0)
                    ])
                }
                other => panic!("{other}"),
            };
            server.answers(&asked, answer).await;
        }
    };
    let asked = session.symbol(source("src/a.ts", text), "Store.open", None);
    let (known, ()) = tokio::join!(asked, works);
    let (known, done) = known.unwrap();
    let known = known.expect("it is known");
    let (summary, output) = about_symbol("Store.open", Some(&known), "the server", done);
    assert_eq!(summary, "Store.open is used 3 times");
    assert!(
        output.starts_with(
            "open(): void\nOpens it.\n\nDefined in src/store.ts, line 7\nUsed 3 times in 2 files:\n"
        ),
        "{output}"
    );
    assert!(output.contains("  src/a.ts: 2, 9\n"), "{output}");
    assert!(output.contains("lib.d.ts: 1\n"), "{output}");
}

#[tokio::test]
async fn a_name_that_the_file_does_not_hold_is_looked_for_in_the_project() {
    let Stage {
        session,
        mut server,
        folder: _folder,
    } = stage(typescript()).await;
    let works = async {
        let asked = server.hears_of("workspace/symbol").await;
        assert_eq!(asked["params"]["query"], "Store");
        let found = |name: &str, line: u32| {
            json!({ "name": name, "location": {
                "uri": server.address("src/store.ts"), "range": { "start": { "line": line } },
            }})
        };
        let all = json!([found("Store", 3), found("StoreError", 9)]);
        server.answers(&asked, all).await;
    };
    let asked = session.symbol(source("src/a.ts", "nothing"), "Store", None);
    let (known, ()) = tokio::join!(asked, works);
    let (known, done) = known.unwrap();
    let (summary, output) = about_symbol("Store", known.as_ref(), "the server", done);
    assert_eq!(summary, "Found Store");
    assert_eq!(output, "Defined in src/store.ts, line 4\n");
    let (_, output) = about_symbol("Other", None, "the server", true);
    assert_eq!(output, "the server knows nothing of Other here.");
}

#[tokio::test]
async fn a_server_gets_answers_and_changes_nothing() {
    let mut stage = stage(&RUST).await;
    let server = &mut stage.server;
    for (number, method, params, answer) in [
        (
            1,
            "workspace/configuration",
            json!({ "items": [{ "section": "rust-analyzer" }, { "section": "python" }] }),
            json!([{
                "cargo": { "targetDir": true }, "cachePriming": { "enable": false },
                "checkOnSave": true,
            }, null]),
        ),
        (
            2,
            "workspace/applyEdit",
            json!({ "edit": {} }),
            json!({ "applied": false }),
        ),
        (
            3,
            "window/workDoneProgress/create",
            json!({ "token": 1 }),
            Value::Null,
        ),
    ] {
        server
            .says(json!({ "jsonrpc": "2.0", "id": number, "method": method, "params": params }))
            .await;
        let heard = server.hears().await;
        assert_eq!(heard["id"], number);
        assert_eq!(heard["result"], answer, "{method}");
    }
    server
        .says(json!({ "jsonrpc": "2.0", "id": "x", "method": "window/showDocument", "params": {} }))
        .await;
    let heard = server.hears().await;
    assert_eq!(
        (&heard["id"], &heard["error"]["code"]),
        (&json!("x"), &json!(-32601))
    );
}

#[tokio::test]
async fn one_that_stops_says_so() {
    let Stage {
        session,
        server,
        folder: _folder,
    } = stage(&RUST).await;
    assert!(!session.ended());
    drop(server);
    let asked = session.problems(&[source("src/a.rs", "one")]).await;
    assert_eq!(asked.unwrap_err(), "rust-analyzer stopped.");
    assert!(session.ended());

    // One that says nothing at all is not waited for.
    let folder = tempfile::tempdir().unwrap();
    let (ours, _theirs) = tokio::io::duplex(1024);
    let (read, write) = tokio::io::split(ours);
    let begun = Session::begin(&RUST, folder.path(), read, write, None, QUICK).await;
    assert_eq!(
        begun.err().as_deref(),
        Some("rust-analyzer did not answer.")
    );
}

#[tokio::test]
async fn a_server_belongs_to_a_folder() {
    let stage = stage(&RUST).await;
    let folder = stage.folder.path();
    assert!(stage.session.is_for(&RUST, folder));
    assert!(!stage.session.is_for(typescript(), folder));
    assert!(!stage.session.is_for(&RUST, &folder.join("src")));
    assert!(stage.session.is_in(folder) && stage.session.is_in(folder.parent().unwrap()));
    assert!(!stage.session.is_in(&folder.join("src")));

    let servers = Arc::<CodeServers>::default();
    servers.keep(&Arc::new(stage.session));
    let listed = servers.list(folder);
    let running: Vec<_> = listed.iter().filter(|server| server.running).collect();
    assert_eq!((listed.len(), running.len()), (LANGUAGES.len(), 1));
    assert_eq!(running[0].server, "rust-analyzer");
    servers.stop_in(&folder.join("src")).await;
    assert_eq!(servers.running().len(), 1);
    servers.stop_in(folder).await;
    assert!(servers.running().is_empty());
}

#[test]
fn a_long_list_is_cut() {
    let problem = |line| Problem {
        line,
        weight: Weight::Error,
        code: String::new(),
        text: "wrong".into(),
    };
    let found = Found {
        problems: [("a.rs".to_owned(), (1..=70).map(problem).collect())].into(),
        silent: Vec::new(),
        done: true,
    };
    let (summary, output) = about_problems(&["a.rs".to_owned()], &found, "it");
    assert_eq!(summary, "70 errors");
    assert_eq!(output.lines().count(), 1 + MAX_SHOWN + 1);
    assert!(output.ends_with("  line 60: error: wrong\n  10 more\n"));
}

/// With the servers of this computer. Run these by hand with `--ignored --nocapture`.
struct Real {
    folder: tempfile::TempDir,
    servers: Arc<CodeServers>,
    session: Arc<Session>,
    start: std::time::Instant,
}

impl Real {
    async fn new(language: &'static CodeLanguage, files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let servers = Arc::<CodeServers>::default();
        let start = std::time::Instant::now();
        let session = servers
            .session(language, folder.path(), &CancellationToken::new())
            .await
            .unwrap();
        println!("{} answered after {:?}", language.server, start.elapsed());
        Self {
            folder,
            servers,
            session,
            start,
        }
    }

    async fn check(&self, path: &str, text: &str) -> (String, String) {
        std::fs::write(self.folder.path().join(path), text).unwrap();
        let found = self.session.problems(&[source(path, text)]).await.unwrap();
        let server = self.session.language.server;
        let (summary, output) = about_problems(&[path.to_owned()], &found, server);
        println!(
            "{:?}, done {}: {summary}\n{output}",
            self.start.elapsed(),
            found.done
        );
        (summary, output)
    }

    async fn look_up(&self, path: &str, text: &str, symbol: &str) -> String {
        let asked = self.session.symbol(source(path, text), symbol, None).await;
        let (known, done) = asked.unwrap();
        let server = self.session.language.server;
        let (summary, output) = about_symbol(symbol, known.as_ref(), server, done);
        println!(
            "{:?}, done {done}: {summary}\n{output}",
            self.start.elapsed()
        );
        output
    }

    async fn end(self) {
        self.servers.stop_all().await;
        drop(self.session);
        self.folder.close().expect("nothing holds the folder");
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs rust-analyzer"]
async fn the_real_rust_analyzer_finds_a_mistake() {
    let manifest = "[package]\nname = \"small\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
    let store = "/// Keeps things.\npub struct Store;\n\nimpl Store {\n    pub fn open(at: &str) -> Self {\n        let _ = at;\n        Self\n    }\n}\n";
    let wrong = "mod store;\n\npub fn size() -> usize {\n    let unused = 1;\n    store::Store::open(\"a\")\n}\n";
    let right = "mod store;\n\npub fn size() -> usize {\n    let _ = store::Store::open(\"a\");\n    1\n}\n";
    let files = [
        ("Cargo.toml", manifest),
        ("src/store.rs", store),
        ("src/lib.rs", wrong),
    ];
    let real = Real::new(&RUST, &files).await;
    let (_, output) = real.check("src/lib.rs", wrong).await;
    assert!(output.contains("line 5: error E0308"), "{output}");
    let (summary, output) = real.check("src/lib.rs", right).await;
    assert_eq!(summary, "No problems", "{output}");
    let output = real.look_up("src/lib.rs", right, "Store::open").await;
    assert!(
        output.contains("Defined in src/store.rs, line 5"),
        "{output}"
    );
    real.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs TypeScript 7"]
async fn the_real_typescript_finds_a_mistake() {
    let store = "export function open(at: string): number {\n  return at.length;\n}\n";
    let wrong = "import { open } from './store';\nexport const size: string = open('a');\n";
    let right = "import { open } from './store';\nexport const size: number = open('a');\n";
    let settings =
        r#"{"compilerOptions":{"strict":true,"module":"esnext","moduleResolution":"bundler"}}"#;
    let files = [
        ("tsconfig.json", settings),
        ("src/store.ts", store),
        ("src/a.ts", wrong),
    ];
    let real = Real::new(typescript(), &files).await;
    let (_, output) = real.check("src/a.ts", wrong).await;
    assert!(output.contains("line 2: error 2322"), "{output}");
    let (summary, output) = real.check("src/a.ts", right).await;
    assert_eq!(summary, "No problems", "{output}");
    let output = real.look_up("src/a.ts", right, "open").await;
    assert!(
        output.contains("Defined in src/store.ts, line 1"),
        "{output}"
    );
    real.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs clangd"]
async fn the_real_clangd_finds_a_mistake() {
    let header = "#pragma once\nint open_store(int at);\n";
    let wrong = "#include \"store.h\"\nint size() { return open_store(\"a\"); }\n";
    let right = "#include \"store.h\"\nint size() { return open_store(1); }\n";
    let files = [("src/store.h", header), ("src/a.cpp", wrong)];
    let real = Real::new(language_of("a.cpp").unwrap().0, &files).await;
    let (_, output) = real.check("src/a.cpp", wrong).await;
    assert!(output.contains("line 2: error"), "{output}");
    let (summary, output) = real.check("src/a.cpp", right).await;
    assert_eq!(summary, "No problems", "{output}");
    let output = real.look_up("src/a.cpp", right, "open_store").await;
    assert!(
        output.contains("Defined in src/store.h, line 2"),
        "{output}"
    );
    real.end().await;
}
