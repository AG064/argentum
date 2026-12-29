// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One language server at work for one folder.
//!
//! Everything it says is untrusted: it comes from a program that reads the project. It
//! asks for no change that is carried out, and nothing that it names is opened here.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use argentum_domain::code::CodeLanguage;
use argentum_execution::ManagedIpcProcess;
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, BufReader};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use url::Url;

use super::wire;

/// The most that is kept of what a server finds.
const MAX_PROBLEMS_IN_FILE: usize = 200;
const MAX_FILES_WITH_PROBLEMS: usize = 5000;
/// The most files that a server holds open.
const MAX_OPEN: usize = 40;
/// The most files whose time is looked at for changes made without the server.
const MAX_WATCHED: usize = 20_000;

/// How long what is waited for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Waits {
    /// For the server to say hello.
    pub start: Duration,
    /// For it to read the project and look at the files.
    pub work: Duration,
    /// Nothing moved for this long, so it is done.
    pub quiet: Duration,
    /// A server that is done, and still has not said a word about a file, will not.
    pub silence: Duration,
    pub answer: Duration,
}

impl Default for Waits {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(45),
            work: Duration::from_secs(100),
            quiet: Duration::from_millis(1200),
            silence: Duration::from_secs(12),
            answer: Duration::from_secs(20),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Weight {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Problem {
    pub line: u32,
    pub weight: Weight,
    pub code: String,
    pub text: String,
}

/// Where something stands.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Spot {
    /// From the project folder, or whole if it is elsewhere.
    pub path: String,
    pub line: u32,
}

/// What is known of a name.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Known {
    pub about: String,
    pub defined: Vec<Spot>,
    pub used: Vec<Spot>,
}

/// What is wrong in the project, as far as the server knows.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Found {
    /// By file, from the project folder.
    pub problems: BTreeMap<String, Vec<Problem>>,
    /// Files that it said nothing about, so nothing is known of them.
    pub silent: Vec<String>,
    /// Whether it had read everything.
    pub done: bool,
}

/// A file as it is now.
pub(super) struct Source {
    pub path: String,
    pub kind: &'static str,
    pub text: String,
}

#[derive(Debug, Default)]
struct State {
    problems: HashMap<String, (String, Vec<Problem>)>,
    /// When the server last spoke about a file, by the count of its messages.
    spoke: HashMap<String, u64>,
    messages: u64,
    moved: Option<Instant>,
    /// Work that it said it began.
    busy: HashSet<String>,
    /// When it last ended a check of the whole project, by the count of its messages.
    checked: u64,
    /// Whether it says itself that it is ready.
    ready: Option<bool>,
    trouble: Option<String>,
    asked: HashMap<u64, oneshot::Sender<Result<Value, Refused>>>,
    ended: bool,
}

impl State {
    /// Keeps what a server says about one file.
    fn hear_of(&mut self, root: &Path, address: &str, found: Option<&Value>) {
        let Some((file, name)) = shown(root, address) else {
            return;
        };
        let problems: Vec<Problem> = found
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(problem)
            .take(MAX_PROBLEMS_IN_FILE)
            .collect();
        if self.spoke.len() >= MAX_FILES_WITH_PROBLEMS && !self.spoke.contains_key(&file) {
            return;
        }
        self.spoke.insert(file.clone(), self.messages);
        if problems.is_empty() {
            self.problems.remove(&file);
        } else {
            self.problems.insert(file, (name, problems));
        }
    }
}

#[derive(Debug)]
struct Refused {
    code: i64,
    message: String,
}

#[derive(Default)]
struct Files {
    /// What the server was told a file holds, oldest first.
    open: Vec<(String, u64, i64)>,
    times: Option<HashMap<PathBuf, (SystemTime, u64)>>,
}

pub(super) struct Session {
    pub language: &'static CodeLanguage,
    root: PathBuf,
    process: tokio::sync::Mutex<Option<ManagedIpcProcess>>,
    out: mpsc::UnboundedSender<Value>,
    state: Arc<Mutex<State>>,
    moved: watch::Receiver<u64>,
    files: tokio::sync::Mutex<Files>,
    next: Mutex<u64>,
    used: Mutex<Instant>,
    /// Columns count bytes, not the units of UTF-16.
    in_bytes: std::sync::OnceLock<bool>,
    /// It tells what is wrong in a file when it is asked, and not by itself.
    asked_for: std::sync::OnceLock<bool>,
    waits: Waits,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Without the prefix that Windows puts before a long path and that no server knows.
pub(super) fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// What two spellings of one path have in common.
fn key(path: &Path) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path
    }
}

fn one_line(text: &str, most: usize) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut shown: String = words
        .chars()
        .filter(|letter| !letter.is_control())
        .take(most)
        .collect();
    if words.chars().count() > most {
        shown.push_str("...");
    }
    shown
}

impl Session {
    /// Says hello to a server that was just started.
    pub async fn begin<R, W>(
        language: &'static CodeLanguage,
        root: &Path,
        read: R,
        mut write: W,
        process: Option<ManagedIpcProcess>,
        waits: Waits,
    ) -> Result<Self, String>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let root = plain(root);
        let state = Arc::new(Mutex::new(State::default()));
        let (out, mut to_send) = mpsc::unbounded_channel::<Value>();
        let (tell, moved) = watch::channel(0);
        tokio::spawn(async move {
            while let Some(message) = to_send.recv().await {
                if wire::write(&mut write, &message).await.is_err() {
                    break;
                }
            }
        });
        let listener = Listener {
            root: root.clone(),
            state: Arc::clone(&state),
            out: out.downgrade(),
            settings: settings(language),
        };
        tokio::spawn(async move {
            let mut read = BufReader::new(read);
            while let Ok(Some(message)) = wire::read(&mut read).await {
                listener.hear(message);
                tell.send_modify(|count| *count += 1);
            }
            let mut state = lock(&listener.state);
            state.ended = true;
            state.asked.clear();
            drop(state);
            tell.send_modify(|count| *count += 1);
        });
        let session = Self {
            language,
            root,
            process: tokio::sync::Mutex::new(process),
            out,
            state,
            moved,
            files: tokio::sync::Mutex::default(),
            next: Mutex::new(0),
            used: Mutex::new(Instant::now()),
            in_bytes: std::sync::OnceLock::new(),
            asked_for: std::sync::OnceLock::new(),
            waits,
        };
        match session.hello().await {
            Ok(()) => Ok(session),
            Err(why) => {
                let said = session.end().await;
                Err(match said.is_empty() {
                    true => why,
                    false => format!("{why} It said: {said}"),
                })
            }
        }
    }

    async fn hello(&self) -> Result<(), String> {
        let server = self.language.server;
        let root = Url::from_directory_path(&self.root)
            .map_err(|()| "the project folder has no address".to_owned())?;
        let name = self.root.file_name().map(|name| name.to_string_lossy());
        let hello = json!({
            "processId": std::process::id(),
            "clientInfo": { "name": "Argentum", "version": env!("CARGO_PKG_VERSION") },
            "rootUri": root.as_str(),
            "workspaceFolders": [{ "uri": root.as_str(), "name": name.unwrap_or_default() }],
            "initializationOptions": settings(self.language),
            "capabilities": {
                "general": { "positionEncodings": ["utf-8", "utf-16"] },
                "window": { "workDoneProgress": true },
                "workspace": { "configuration": true, "workspaceFolders": true, "symbol": {} },
                "textDocument": {
                    "synchronization": { "didSave": true },
                    "publishDiagnostics": {},
                    "hover": { "contentFormat": ["plaintext", "markdown"] },
                    "definition": { "linkSupport": true },
                    "references": {}
                },
                "experimental": { "serverStatusNotification": true }
            }
        });
        let answer = self.ask("initialize", hello, self.waits.start).await;
        let answer = answer.map_err(|refused| match refused.code {
            GONE => format!("{server} stopped as soon as it started."),
            LATE => format!("{server} did not answer."),
            _ => format!(
                "{server} refused to start: {}",
                one_line(&refused.message, 300)
            ),
        })?;
        let counts = answer.pointer("/capabilities/positionEncoding");
        let _ = self
            .in_bytes
            .set(counts.and_then(Value::as_str) == Some("utf-8"));
        // rust-analyzer does both, and what cargo finds comes by itself.
        let _ = self.asked_for.set(
            self.language.id != argentum_domain::code::RUST.id
                && answer.pointer("/capabilities/diagnosticProvider").is_some(),
        );
        self.tell("initialized", json!({}));
        Ok(())
    }

    pub fn is_for(&self, language: &CodeLanguage, root: &Path) -> bool {
        self.language.id == language.id && key(&self.root) == key(&plain(root))
    }

    pub fn is_in(&self, folder: &Path) -> bool {
        let folder = key(&plain(folder));
        let root = key(&self.root);
        root == folder || root.starts_with(&format!("{}/", folder.trim_end_matches('/')))
    }

    pub fn ended(&self) -> bool {
        lock(&self.state).ended
    }

    pub fn idle(&self) -> Duration {
        lock(&self.used).elapsed()
    }

    /// Ends the server and gives back the end of what it wrote to its error stream.
    pub async fn end(&self) -> String {
        let Some(mut process) = self.process.lock().await.take() else {
            return String::new();
        };
        let said = process.terminate_and_tell().await.unwrap_or_default();
        let last: Vec<&str> = said.lines().rev().take(6).collect();
        one_line(&last.into_iter().rev().collect::<Vec<_>>().join(" "), 500)
    }

    fn tell(&self, method: &str, params: Value) {
        let _ = self
            .out
            .send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    async fn ask(&self, method: &str, params: Value, limit: Duration) -> Result<Value, Refused> {
        let until = Instant::now() + limit;
        loop {
            let (answer, coming) = oneshot::channel();
            let id = {
                let mut next = lock(&self.next);
                *next += 1;
                *next
            };
            {
                let mut state = lock(&self.state);
                if state.ended {
                    return Err(gone());
                }
                state.asked.insert(id, answer);
            }
            let message =
                json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params.clone() });
            let _ = self.out.send(message);
            let answer = match tokio::time::timeout_at(until, coming).await {
                Ok(Ok(answer)) => answer,
                Ok(Err(_)) => Err(gone()),
                Err(_) => {
                    lock(&self.state).asked.remove(&id);
                    self.tell("$/cancelRequest", json!({ "id": id }));
                    return Err(Refused {
                        code: LATE,
                        message: "no answer".into(),
                    });
                }
            };
            match answer {
                // The project changed under the question. It is asked again.
                Err(refused) if refused.code == CONTENT_MODIFIED && Instant::now() < until => {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                answer => return answer,
            }
        }
    }

    fn whole(&self, path: &str) -> PathBuf {
        path.split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .fold(self.root.clone(), |whole, part| whole.join(part))
    }

    fn address(&self, path: &str) -> Result<String, String> {
        Url::from_file_path(self.whole(path))
            .map(String::from)
            .map_err(|()| format!("{path} has no address"))
    }

    /// Tells the server what these files hold now, and what else changed in the project.
    /// The answer is what is waited for: the files, and the count of messages before.
    async fn show(&self, sources: &[Source]) -> Result<(Vec<String>, u64), String> {
        *lock(&self.used) = Instant::now();
        let mut files = self.files.lock().await;
        let before = lock(&self.state).messages;
        let (root, language) = (self.root.clone(), self.language);
        let now = tokio::task::spawn_blocking(move || times(&root, language))
            .await
            .unwrap_or_default();
        let changed = files.changes(now);
        let mut waited = Vec::new();
        for source in sources {
            let address = self.address(&source.path)?;
            let digest = digest(&source.text);
            let place = files
                .open
                .iter()
                .position(|(open, ..)| *open == source.path);
            let version = match place {
                None => {
                    self.tell(
                        "textDocument/didOpen",
                        json!({ "textDocument": {
                            "uri": address, "languageId": source.kind, "version": 1,
                            "text": source.text,
                        }}),
                    );
                    1
                }
                Some(place) => {
                    let (_, known, version) = files.open.remove(place);
                    if known == digest {
                        files.open.push((source.path.clone(), known, version));
                        continue;
                    }
                    self.tell(
                        "textDocument/didChange",
                        json!({
                            "textDocument": { "uri": address, "version": version + 1 },
                            "contentChanges": [{ "text": source.text }],
                        }),
                    );
                    version + 1
                }
            };
            self.tell(
                "textDocument/didSave",
                json!({ "textDocument": { "uri": address }, "text": source.text }),
            );
            files.open.push((source.path.clone(), digest, version));
            waited.push(key(&self.whole(&source.path)));
        }
        while files.open.len() > MAX_OPEN {
            let (path, ..) = files.open.remove(0);
            if let Ok(address) = self.address(&path) {
                self.tell(
                    "textDocument/didClose",
                    json!({ "textDocument": { "uri": address } }),
                );
            }
        }
        if !changed.is_empty() {
            self.tell(
                "workspace/didChangeWatchedFiles",
                json!({ "changes": changed }),
            );
        }
        if !(waited.is_empty() && changed.is_empty()) {
            // From here on the silence counts anew.
            lock(&self.state).moved = Some(Instant::now());
        }
        Ok((waited, before))
    }

    /// Waits until the server is done. False when it still works at the end of the time.
    async fn settle(&self, waited: &[String], before: u64) -> Result<bool, String> {
        let until = Instant::now() + self.waits.work;
        let mut moved = self.moved.clone();
        loop {
            {
                let state = lock(&self.state);
                if state.ended {
                    return Err(self.stopped());
                }
                let still = state
                    .moved
                    .map_or(self.waits.silence, |moved| moved.elapsed());
                let ready = state.busy.is_empty()
                    && match state.ready {
                        Some(ready) => ready,
                        None => self.language.id != argentum_domain::code::RUST.id,
                    };
                let spoke = state.checked > before
                    || waited
                        .iter()
                        .all(|file| state.spoke.get(file).is_some_and(|at| *at > before));
                let enough = if spoke {
                    self.waits.quiet
                } else {
                    self.waits.silence
                };
                if ready && still >= enough {
                    return Ok(true);
                }
            }
            if Instant::now() >= until {
                return Ok(false);
            }
            let _ = tokio::time::timeout(Duration::from_millis(100), moved.changed()).await;
        }
    }

    fn stopped(&self) -> String {
        format!("{} stopped.", self.language.server)
    }

    /// What is wrong in the project.
    pub async fn problems(&self, sources: &[Source]) -> Result<Found, String> {
        let (mut waited, before) = self.show(sources).await?;
        let ask = self.asked_for.get() == Some(&true);
        if ask {
            waited.clear();
        }
        let done = self.settle(&waited, before).await?;
        if ask {
            self.ask_about(sources).await?;
        }
        *lock(&self.used) = Instant::now();
        let state = lock(&self.state);
        if state.problems.is_empty() {
            if let Some(trouble) = &state.trouble {
                return Err(format!(
                    "{} could not read the project: {trouble}",
                    self.language.server
                ));
            }
        }
        let silent = sources.iter().filter(|source| {
            state.checked == 0 && !state.spoke.contains_key(&key(&self.whole(&source.path)))
        });
        Ok(Found {
            silent: silent.map(|source| source.path.clone()).collect(),
            problems: state.problems.values().cloned().collect(),
            done,
        })
    }

    /// Asks about each file. What was known of the others may be wrong by now.
    async fn ask_about(&self, sources: &[Source]) -> Result<(), String> {
        let addresses = sources
            .iter()
            .map(|source| self.address(&source.path))
            .collect::<Result<Vec<_>, _>>()?;
        let mut answers = Vec::with_capacity(sources.len());
        for address in &addresses {
            let about = json!({ "textDocument": { "uri": address } });
            let answer = self
                .ask("textDocument/diagnostic", about, self.waits.work)
                .await;
            answers.push(answer);
        }
        let mut state = lock(&self.state);
        state.problems.clear();
        state.spoke.clear();
        for (address, answer) in addresses.iter().zip(answers) {
            match answer {
                Ok(answer) => state.hear_of(&self.root, address, answer.get("items")),
                Err(refused) if refused.code == GONE => {
                    drop(state);
                    return Err(self.stopped());
                }
                // Nothing is known of this file, and the answer says so.
                Err(_) => {}
            }
        }
        Ok(())
    }

    /// What is known of a name that stands in a file, and whether the server had read
    /// the whole project.
    pub async fn symbol(
        &self,
        source: Source,
        symbol: &str,
        line: Option<u32>,
    ) -> Result<(Option<Known>, bool), String> {
        let last = symbol.rsplit(['.', ':', '#']).next().unwrap_or(symbol);
        let place = position(&source.text, last, line, self.in_bytes.get() == Some(&true));
        let path = source.path.clone();
        let (_, before) = self.show(&[source]).await?;
        let done = self.settle(&[], before).await?;
        let Some((line, column)) = place else {
            return Ok((self.by_name(last).await?, done));
        };
        let at = json!({
            "textDocument": { "uri": self.address(&path)? },
            "position": { "line": line, "character": column },
        });
        let mut uses = at.clone();
        uses["context"] = json!({ "includeDeclaration": false });
        let limit = self.waits.answer;
        let (about, defined, used) = tokio::join!(
            self.ask("textDocument/hover", at.clone(), limit),
            self.ask("textDocument/definition", at, limit),
            self.ask("textDocument/references", uses, limit),
        );
        if let (Err(refused), Err(_), Err(_)) = (&about, &defined, &used) {
            if refused.code == GONE {
                return Err(self.stopped());
            }
            return Err(format!(
                "{} has no answer: {}",
                self.language.server,
                one_line(&refused.message, 200)
            ));
        }
        *lock(&self.used) = Instant::now();
        let known = Known {
            about: about.map(|about| words(&about)).unwrap_or_default(),
            defined: self.spots(&defined.unwrap_or_default()),
            used: self.spots(&used.unwrap_or_default()),
        };
        Ok(((known != Known::default()).then_some(known), done))
    }

    /// Where the project defines this name, when the file does not hold it.
    async fn by_name(&self, name: &str) -> Result<Option<Known>, String> {
        let found = self
            .ask(
                "workspace/symbol",
                json!({ "query": name }),
                self.waits.answer,
            )
            .await;
        let found = match found {
            Ok(found) => found,
            Err(refused) if refused.code == GONE => return Err(self.stopped()),
            Err(_) => return Ok(None),
        };
        let exact: Vec<Value> = found
            .as_array()
            .into_iter()
            .flatten()
            .filter(|symbol| symbol.get("name").and_then(Value::as_str) == Some(name))
            .filter_map(|symbol| symbol.get("location").cloned())
            .collect();
        let defined = self.spots(&Value::Array(exact));
        Ok((!defined.is_empty()).then(|| Known {
            defined,
            ..Known::default()
        }))
    }

    fn spots(&self, answer: &Value) -> Vec<Spot> {
        let all: Vec<&Value> = match answer {
            Value::Array(all) => all.iter().collect(),
            Value::Null => Vec::new(),
            one => vec![one],
        };
        let mut spots: Vec<Spot> = all
            .into_iter()
            .filter_map(|spot| {
                let address = spot.get("uri").or_else(|| spot.get("targetUri"))?;
                let range = spot
                    .get("range")
                    .or_else(|| spot.get("targetSelectionRange"));
                let line = range
                    .and_then(|range| range.pointer("/start/line"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                Some(Spot {
                    path: shown(&self.root, address.as_str()?)?.1,
                    line: u32::try_from(line).ok()?.saturating_add(1),
                })
            })
            .collect();
        spots.sort();
        spots.dedup();
        spots
    }
}

const GONE: i64 = 1;
const LATE: i64 = 2;
const CONTENT_MODIFIED: i64 = -32801;

fn gone() -> Refused {
    Refused {
        code: GONE,
        message: "it stopped".into(),
    }
}

/// What a server is told when it asks how to work.
fn settings(language: &CodeLanguage) -> Value {
    if language.id == argentum_domain::code::RUST.id {
        // A folder of its own, so it never waits for a build and no build waits for it.
        json!({
            "cargo": { "targetDir": true },
            "cachePriming": { "enable": false },
            "checkOnSave": true,
        })
    } else {
        json!({})
    }
}

fn digest(text: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// The path of an address: what it is known by, and as it is shown.
fn shown(root: &Path, address: &str) -> Option<(String, String)> {
    let path = Url::parse(address).ok()?.to_file_path().ok()?;
    let (whole, root) = (key(&path), key(root));
    let text = path.to_string_lossy().replace('\\', "/");
    let inside = whole
        .strip_prefix(root.trim_end_matches('/'))
        .and_then(|rest| rest.strip_prefix('/'));
    let shown = match inside {
        // The letters as the file has them, not as they are compared.
        Some(rest) => text
            .get(text.len().checked_sub(rest.len())?..)
            .unwrap_or(rest)
            .to_owned(),
        None => text,
    };
    Some((whole, one_line(&shown, 400)))
}

/// The text of a hover, whatever form it has.
fn words(answer: &Value) -> String {
    fn text(value: &Value) -> String {
        match value {
            Value::String(text) => text.clone(),
            Value::Array(all) => all.iter().map(text).collect::<Vec<_>>().join("\n"),
            Value::Object(fields) => fields.get("value").map(text).unwrap_or_default(),
            _ => String::new(),
        }
    }
    let all = answer.get("contents").map(text).unwrap_or_default();
    let lines: Vec<&str> = all
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty() && !line.starts_with("```"))
        .collect();
    let kept: String = lines
        .join("\n")
        .chars()
        .filter(|letter| *letter == '\n' || !letter.is_control())
        .take(2000)
        .collect();
    kept.trim().to_owned()
}

/// Where a name stands: the line it was named with, or its first place as a whole word.
fn position(text: &str, name: &str, line: Option<u32>, in_bytes: bool) -> Option<(u32, u32)> {
    let part = |letter: char| letter.is_alphanumeric() || letter == '_';
    let column = |row: &str| {
        row.match_indices(name)
            .map(|(at, _)| at)
            .find(|at| !row[..*at].ends_with(part) && !row[*at + name.len()..].starts_with(part))
    };
    let mut rows = text.lines().enumerate();
    let (row, at, line) = match line {
        Some(line) => {
            let (_, row) = rows.nth(line as usize - 1)?;
            (row, column(row)?, line - 1)
        }
        None => rows
            .filter_map(|(number, row)| Some((row, column(row)?, u32::try_from(number).ok()?)))
            .next()?,
    };
    let before = &row[..at];
    let column = if in_bytes {
        before.len()
    } else {
        before.encode_utf16().count()
    };
    Some((line, u32::try_from(column).ok()?))
}

impl Files {
    /// The files of the language that came, went or changed since the last look.
    fn changes(&mut self, now: HashMap<PathBuf, (SystemTime, u64)>) -> Vec<Value> {
        const MADE: u8 = 1;
        const CHANGED: u8 = 2;
        const GONE: u8 = 3;
        let Some(before) = self.times.replace(now) else {
            // The server reads the project itself when it starts.
            return Vec::new();
        };
        let now = self.times.as_ref().expect("just set");
        let come = now
            .iter()
            .filter_map(|(path, time)| match before.get(path) {
                None => Some((path, MADE)),
                Some(known) if known != time => Some((path, CHANGED)),
                Some(_) => None,
            });
        let gone = before
            .keys()
            .filter(|path| !now.contains_key(*path))
            .map(|path| (path, GONE));
        come.chain(gone)
            .filter_map(|(path, kind)| {
                let address = Url::from_file_path(path).ok()?;
                Some(json!({ "uri": address.as_str(), "type": kind }))
            })
            .collect()
    }
}

/// When each source file of the project was last written. What starts with a dot and the
/// folders of packages and builds are left out, and no link is followed.
fn times(root: &Path, language: &CodeLanguage) -> HashMap<PathBuf, (SystemTime, u64)> {
    const SETTINGS: [&str; 9] = [
        "Cargo.toml",
        "Cargo.lock",
        "package.json",
        "tsconfig.json",
        "pyproject.toml",
        "pyrightconfig.json",
        "go.mod",
        "go.work",
        "compile_commands.json",
    ];
    let mut known = HashMap::new();
    let mut folders = vec![root.to_path_buf()];
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_WATCHED * 4 || known.len() >= MAX_WATCHED {
                return known;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                let left_out = name.starts_with('.')
                    || ["target", "node_modules", "vendor", "dist", "build"]
                        .contains(&name.as_ref());
                if !left_out {
                    folders.push(entry.path());
                }
            } else if kind.is_file() {
                let source = argentum_domain::code::language_of(&name)
                    .is_some_and(|(of, _)| of.id == language.id);
                if source || SETTINGS.contains(&name.as_ref()) {
                    if let Ok(about) = entry.metadata() {
                        let time = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                        known.insert(entry.path(), (time, about.len()));
                    }
                }
            }
        }
    }
    known
}

struct Listener {
    root: PathBuf,
    state: Arc<Mutex<State>>,
    out: mpsc::WeakUnboundedSender<Value>,
    settings: Value,
}

impl Listener {
    fn hear(&self, mut message: Value) {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let id = message.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => {
                let answer = self.answer(&method, &message["params"]);
                let message = match answer {
                    Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    None => json!({ "jsonrpc": "2.0", "id": id, "error": {
                        "code": -32601, "message": "not offered",
                    }}),
                };
                if let Some(out) = self.out.upgrade() {
                    let _ = out.send(message);
                }
            }
            (Some(method), None) => self.note(&method, &message["params"]),
            (None, Some(id)) => {
                let asked = id
                    .as_u64()
                    .and_then(|id| lock(&self.state).asked.remove(&id));
                if let Some(asked) = asked {
                    let _ = asked.send(match message.get("error") {
                        Some(error) => Err(Refused {
                            code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                            message: error
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                        }),
                        None => Ok(message["result"].take()),
                    });
                }
            }
            (None, None) => {}
        }
    }

    /// The answer to a question of the server. It changes no file through this window.
    fn answer(&self, method: &str, params: &Value) -> Option<Value> {
        match method {
            "workspace/configuration" => {
                let asked = params.get("items").and_then(Value::as_array);
                let answers = asked.into_iter().flatten().take(64).map(|item| {
                    match item.get("section").and_then(Value::as_str) {
                        Some("rust-analyzer") => self.settings.clone(),
                        _ => Value::Null,
                    }
                });
                Some(answers.collect())
            }
            "workspace/applyEdit" => Some(json!({ "applied": false })),
            "workspace/workspaceFolders"
            | "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create"
            | "window/showMessageRequest"
            | "workspace/diagnostic/refresh" => Some(Value::Null),
            _ => None,
        }
    }

    fn note(&self, method: &str, params: &Value) {
        let mut state = lock(&self.state);
        state.messages += 1;
        let count = state.messages;
        match method {
            "textDocument/publishDiagnostics" => {
                if let Some(address) = params.get("uri").and_then(Value::as_str) {
                    state.hear_of(&self.root, address, params.get("diagnostics"));
                }
            }
            "$/progress" => {
                let token = params.get("token").map(Value::to_string);
                let kind = params.pointer("/value/kind").and_then(Value::as_str);
                match (token, kind) {
                    (Some(token), Some("end")) => {
                        // With cargo behind it, a file without a word has no problem.
                        if token.to_lowercase().contains("check") {
                            state.checked = count;
                        }
                        state.busy.remove(&token);
                    }
                    (Some(token), Some("begin" | "report")) if state.busy.len() < 1000 => {
                        state.busy.insert(token);
                    }
                    _ => {}
                }
            }
            "experimental/serverStatus" => {
                state.ready = params.get("quiescent").and_then(Value::as_bool);
                let bad = params.get("health").and_then(Value::as_str) == Some("error");
                let why = params.get("message").and_then(Value::as_str);
                state.trouble = why.filter(|_| bad).map(|why| one_line(why, 300));
            }
            // What it writes to its log is no sign of work.
            _ => return,
        }
        state.moved = Some(Instant::now());
    }
}

fn problem(found: &Value) -> Option<Problem> {
    let weight = match found.get("severity").and_then(Value::as_u64) {
        Some(1) | None => Weight::Error,
        Some(2) => Weight::Warning,
        // Hints are for an editor.
        Some(_) => return None,
    };
    let line = found.pointer("/range/start/line").and_then(Value::as_u64)?;
    let code = match found.get("code") {
        Some(Value::String(code)) => one_line(code, 60),
        Some(Value::Number(code)) => code.to_string(),
        _ => String::new(),
    };
    Some(Problem {
        line: u32::try_from(line).ok()?.saturating_add(1),
        weight,
        code,
        text: one_line(found.get("message").and_then(Value::as_str)?, 400),
    })
}
