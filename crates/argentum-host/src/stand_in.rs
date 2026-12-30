// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What takes the place of a model, the keys of the owner and the microphone in tests
//! of the host and of the surfaces that use it.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use argentum_cli::HostConfig;
use argentum_platform::{PlatformError, SecretStore};
use argentum_security::SecretValue;
use argentum_speech::{Live, Manner as Sound, SpeechError, Stop};
use argentum_view::{
    desk::Order,
    domain::{AppCommand, ProviderKind, ProviderProfile},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::mpsc::UnboundedSender;

use crate::{Given, Source, voice::Speech};

/// The first program that a fresh computer starts can take a minute.
pub const TIME: Duration = Duration::from_secs(180);

/// A command that leaves a file behind.
pub const PROVES: &str = if cfg!(windows) {
    "Set-Content proof.txt ran"
} else {
    "echo ran > proof.txt"
};

/// Answers like a model: what it says depends on the last message.
pub struct Model {
    pub endpoint: String,
    asked: Arc<Mutex<Vec<Value>>>,
    /// Answers to "slow" end once this is set.
    pub go: Arc<AtomicBool>,
}

impl Model {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let endpoint = format!("http://{}/v1/", listener.local_addr().expect("an address"));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let go = Arc::new(AtomicBool::new(false));
        let (seen, open) = (asked.clone(), go.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (seen, open) = (seen.clone(), open.clone());
                std::thread::spawn(move || drop(reply(stream, &seen, &open)));
            }
        });
        Self {
            endpoint,
            asked,
            go,
        }
    }

    pub fn asked(&self) -> Vec<Value> {
        self.asked.lock().expect("the requests").clone()
    }
}

/// The head and the body of a request.
pub fn request(stream: &mut TcpStream) -> std::io::Result<(String, Vec<u8>)> {
    let mut seen = Vec::new();
    let mut chunk = [0; 8192];
    loop {
        let read = stream.read(&mut chunk)?;
        seen.extend_from_slice(&chunk[..read]);
        if let Some(end) = seen.windows(4).position(|part| part == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&seen[..end]).into_owned();
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map_or(0, |(_, value)| value.trim().parse().expect("a length"));
            if seen.len() >= end + 4 + length {
                return Ok((head, seen.split_off(end + 4)));
            }
        }
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
    }
}

/// The first value of this name, however deep it is.
fn find(value: &Value, name: &str) -> Option<Value> {
    match value {
        Value::Object(all) => all.get(name).cloned().or_else(|| {
            let mut inside = all.values();
            inside.find_map(|value| find(value, name))
        }),
        Value::Array(all) => all.iter().find_map(|value| find(value, name)),
        // An answer can hold another one as text.
        Value::String(text) if text.starts_with('{') => {
            find(&serde_json::from_str(text).ok()?, name)
        }
        _ => None,
    }
}

fn reply(mut stream: TcpStream, seen: &Mutex<Vec<Value>>, go: &AtomicBool) -> std::io::Result<()> {
    let (head, body) = request(&mut stream)?;
    if head.starts_with("GET") {
        let list = json!({"object": "list", "data": [
            {"id": "stand-in", "object": "model", "context_length": 204_800},
            {"id": "stand-in-2", "object": "model", "context_length": 300_000},
            {"id": "unknown", "object": "model"},
        ]})
        .to_string();
        return write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{list}",
            list.len()
        );
    }
    let request: Value = serde_json::from_slice(&body)?;
    let messages = request["messages"].as_array().cloned().unwrap_or_default();
    seen.lock().expect("the requests").push(request);
    let last = messages.last().cloned().unwrap_or_default();
    let words = messages
        .iter()
        .rfind(|message| message["role"] == "user")
        .map(|message| message["content"].to_string())
        .unwrap_or_default();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
    )?;
    let mut say = |delta: Value, end: Option<&str>| {
        let part = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": end}]});
        write!(stream, "data: {part}\n\n")?;
        stream.flush()
    };
    if last["role"] != "tool" && words.contains("run it") {
        let arguments =
            json!({"command": format!("{PROVES}; echo 'it ran'"), "timeout_ms": 100_000});
        let call = json!({"tool_calls": [{"index": 0, "id": "call-1", "type": "function",
            "function": {"name": "execute_shell", "arguments": arguments.to_string()}}]});
        say(call, Some("tool_calls"))?;
    } else if last["role"] != "tool" && words.contains("Show the branch") {
        let command = if cfg!(windows) {
            json!(["cmd", "/C", "echo main"])
        } else {
            json!(["echo", "main"])
        };
        let widget = json!({"id": "branch", "title": "Branch", "source": {"command": command},
            "parts": [{"kind": "value", "label": "Now on", "value": "{{.}}"}]});
        let arguments = json!({"action": "write", "widget": widget}).to_string();
        let call = json!({"tool_calls": [{"index": 0, "id": "call-1", "type": "function",
            "function": {"name": "widgets", "arguments": arguments}}]});
        say(call, Some("tool_calls"))?;
    } else if last["role"] != "tool" && words.contains("Write the note: ") {
        let text = words.split("Write the note: ").last().unwrap_or_default();
        let text = text.split('.').next().unwrap_or_default();
        let arguments = json!({"path": "note.txt", "content": text}).to_string();
        let call = json!({"tool_calls": [{"index": 0, "id": format!("call-{}", messages.len()),
            "type": "function", "function": {"name": "write_text", "arguments": arguments}}]});
        say(call, Some("tool_calls"))?;
    } else if words.contains("read the ticket") && !last.to_string().contains("the moon") {
        // It knows the server from what it was told, and asks for the tool by its name.
        let told = messages[0]["content"].as_str().unwrap_or_default();
        let mut servers = told
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        let server = servers.find(|line: &Value| line["name"] == "Tickets");
        let namespace = server.unwrap_or_default()["namespace"].clone();
        let answer: Value = last["content"]
            .as_str()
            .and_then(|text| {
                text.lines()
                    .find_map(|line| serde_json::from_str(line).ok())
            })
            .unwrap_or_default();
        let handle = find(&answer, "handle");
        let operation = match handle {
            Some(handle) => json!({"action": "invoke", "namespace": namespace,
                "handle": handle, "arguments": {"number": 7}}),
            None => json!({"action": "discover_tools", "namespace": namespace, "tool": "read"}),
        };
        let arguments = json!({"operation": operation}).to_string();
        let call = json!({"tool_calls": [{"index": 0, "id": format!("call-{}", messages.len()),
            "type": "function", "function": {"name": "extension", "arguments": arguments}}]});
        say(call, Some("tool_calls"))?;
    } else if words.contains("bounded_goal_continuation") {
        let report = json!({"status": "ready", "remaining": [], "summary": "The crate is there."});
        say(json!({"content": report.to_string()}), Some("stop"))?;
    } else if words.contains("slow") {
        say(json!({"content": "One. "}), None)?;
        let began = Instant::now();
        while !go.load(Ordering::SeqCst) {
            if began.elapsed() > TIME {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        say(json!({"content": "Two."}), Some("stop"))?;
    } else {
        say(json!({"content": "All "}), None)?;
        say(json!({"content": "good."}), Some("stop"))?;
    }
    let used = json!({"choices": [], "usage":
        {"prompt_tokens": 1200, "completion_tokens": 34, "total_tokens": 1234}});
    write!(stream, "data: {used}\n\ndata: [DONE]\n\n")
}

/// Keeps secrets for as long as a test takes.
#[derive(Default)]
pub struct Secrets(pub Mutex<HashMap<String, String>>);

impl SecretStore for Secrets {
    fn get(&self, key: &str) -> Result<Option<SecretValue>, PlatformError> {
        let kept = self.0.lock().expect("the secrets").get(key).cloned();
        Ok(kept.map(SecretValue::new))
    }

    fn set(&self, key: &str, value: SecretValue) -> Result<(), PlatformError> {
        let value = value.expose().to_owned();
        let mut kept = self.0.lock().expect("the secrets");
        kept.insert(key.to_owned(), value);
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), PlatformError> {
        self.0.lock().expect("the secrets").remove(key);
        Ok(())
    }
}

/// A folder for the project and its data. The data stay when the runtime ends.
pub fn source(root: &TempDir) -> Source {
    source_with(root, Arc::default(), Arc::default())
}

pub fn source_with(root: &TempDir, secrets: Arc<Secrets>, silent: Arc<Silent>) -> Source {
    let project = root.path().join("project");
    std::fs::create_dir_all(&project).expect("a folder");
    let data = root.path().join("state.db");
    let folder = root.path().join("data");
    std::fs::create_dir_all(&folder).expect("a folder");
    Source::Given(Given {
        config: Box::new(move |folder| {
            let mut config = HostConfig::in_memory(folder).with_secret_store(secrets.clone());
            config.database = Some(data.clone());
            Ok(config)
        }),
        first: Some(project),
        data: Some(folder),
        speech: silent,
        remember: Box::new(|_| {}),
        opens: Arc::new(|_| false),
    })
}

/// Connects the stand-in model.
pub fn connect(orders: &UnboundedSender<Order>, model: &Model) {
    for command in [
        AppCommand::SaveProviderProfile {
            profile: ProviderProfile {
                id: "stand-in".into(),
                label: "Stand-in".into(),
                kind: ProviderKind::OpenAiCompatible,
                endpoint: model.endpoint.clone(),
                model: "stand-in".into(),
                selected: true,
            },
        },
        AppCommand::SaveProviderBudget {
            profile_id: "stand-in".into(),
            limits: [204_800, 196_608, 4096, 4096, 1024],
        },
    ] {
        // One lane keeps their order: this one goes beside it, so it is waited for.
        orders.send(Order::App(command)).expect("the host is open");
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Writes down what it is asked for, and goes on until it is stopped.
#[derive(Default)]
pub struct Silent {
    did: Mutex<Vec<String>>,
    /// How many use the microphone and the speakers now, and the most there were.
    pub open: Mutex<[(usize, usize); 2]>,
    /// The sentences of live talk that are still to come.
    pub says: Mutex<Vec<&'static str>>,
    pub broken: AtomicBool,
}

pub const MICROPHONE: usize = 0;
pub const SPEAKERS: usize = 1;

impl Silent {
    fn note(&self, what: String) {
        self.did.lock().expect("the notes").push(what);
    }

    pub fn did(&self) -> Vec<String> {
        self.did.lock().expect("the notes").clone()
    }

    fn uses(&self, which: usize, on: bool) {
        let mut open = self.open.lock().expect("the count");
        let (now, most) = &mut open[which];
        if on {
            *now += 1;
        } else {
            *now -= 1;
        }
        *most = (*most).max(*now);
    }

    fn until(stop: &Stop) {
        while !stop.is_stopped() {
            std::thread::sleep(Duration::from_millis(2));
        }
        // Closing takes a moment.
        std::thread::sleep(Duration::from_millis(30));
    }
}

impl Speech for Silent {
    fn voices(&self) -> Result<Vec<String>, SpeechError> {
        Ok(vec!["Test voice".into()])
    }

    fn listen(&self, stop: &Stop) -> Result<String, SpeechError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(SpeechError::NoMicrophone);
        }
        self.uses(MICROPHONE, true);
        self.note("listens".into());
        Self::until(stop);
        self.uses(MICROPHONE, false);
        Ok("Add a test.".into())
    }

    fn talk(&self, live: &Live, phrase: &mut dyn FnMut(String)) -> Result<(), SpeechError> {
        self.uses(MICROPHONE, true);
        self.note("talks".into());
        while !live.stop.is_stopped() {
            let next = if live.is_held() {
                None
            } else {
                self.says.lock().expect("the sentences").pop()
            };
            if let Some(next) = next {
                phrase(next.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        phrase("Said too late".into());
        self.uses(MICROPHONE, false);
        Ok(())
    }

    fn speak(&self, text: &str, sound: &Sound, stop: &Stop) -> Result<(), SpeechError> {
        self.uses(SPEAKERS, true);
        self.note(format!("{}: {text}", sound.voice));
        Self::until(stop);
        self.uses(SPEAKERS, false);
        Ok(())
    }

    fn prepare(&self, _: &Sound) {}
}
