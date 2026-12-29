// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Code checks: the errors, types and uses that an editor shows, for the agent.
//!
//! A language server is a program of this computer that Argentum neither brings nor
//! looks for in the project. The owner allows each one, and it then works with the
//! access of their account, like a command. It stays for the next question, and ends
//! when nobody asked it for a while, when the module is turned off or its approval is
//! taken back, and with Argentum.

mod session;
#[cfg(test)]
mod tests;
mod wire;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use argentum_domain::code::{
    language_of, CodeCall, CodeLanguage, CodeProgram, CodeServer, IDLE_MINUTES, LANGUAGES,
};
use argentum_domain::modules::{ModuleManifest, ModuleToolSpec, CODE_CHECKS};
use argentum_domain::SandboxScope;
use argentum_execution::{
    find_extension_program, find_installed_program, find_node_script, find_program,
    find_toolchain_program, ManagedIpcProcess, ManagedProcessLimits, ProcessSpec,
};
use argentum_security::ScopedPath;
use argentum_tools::{ToolContext, ToolError, ToolExecutionEvidence, ToolResult};
use async_trait::async_trait;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::{untrusted_header, ModuleTool};
use session::{Found, Known, Problem, Session, Source, Spot, Waits, Weight};

/// The most that run side by side. Each one can hold a whole project in memory.
const MAX_RUNNING: usize = 3;
const IDLE_LIMIT: Duration = Duration::from_secs(IDLE_MINUTES * 60);
const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SHOWN: usize = 60;
const GIB: u64 = 1024 * 1024 * 1024;

/// The language servers that run for one open project.
#[derive(Default)]
pub struct CodeServers {
    running: Mutex<Vec<Arc<Session>>>,
    /// One starts at a time, so two questions do not start the same one twice.
    starting: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for CodeServers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        let names = running.iter().map(|session| session.language.server);
        formatter.debug_list().entries(names).finish()
    }
}

/// The program of a language server and what it is started with. Nothing of the project
/// is one.
fn command(language: &CodeLanguage, project: &Path) -> Option<(String, Vec<String>)> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    language.programs.iter().find_map(|(place, arguments)| {
        let (program, script) = match *place {
            CodeProgram::Path(name) => (find_program(name, &[project])?, None),
            CodeProgram::Toolchain(name) => (find_toolchain_program(name, &[project])?, None),
            CodeProgram::Package {
                starter,
                package,
                script,
                least,
            } => {
                let found = find_node_script(starter, package, script, least, &[project])?;
                (found.0, Some(found.1))
            }
            CodeProgram::Extension { name, file } => {
                (find_extension_program(name, file, &[project])?, None)
            }
            CodeProgram::Installed(file) => (find_installed_program(file, &[project])?, None),
        };
        let script = script.iter().map(|script| text(script));
        let arguments = arguments.iter().map(|word| (*word).to_owned());
        Some((text(&program), script.chain(arguments).collect()))
    })
}

impl CodeServers {
    fn running(&self) -> Vec<Arc<Session>> {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether none runs.
    pub fn is_idle(&self) -> bool {
        self.running().is_empty()
    }

    /// Each language, and whether its server is on this computer. Nothing is started.
    pub fn list(&self, project: &Path) -> Vec<CodeServer> {
        let running = self.running();
        LANGUAGES
            .iter()
            .map(|language| CodeServer {
                language: language.label.into(),
                server: language.server.into(),
                home: language.home.into(),
                found: command(language, project).is_some(),
                running: running
                    .iter()
                    .any(|session| session.is_for(language, project) && !session.ended()),
            })
            .collect()
    }

    /// Ends every server.
    pub async fn stop_all(&self) {
        self.stop(|_| true).await;
    }

    /// Ends the servers that work in this folder, so it can be moved or removed.
    pub async fn stop_in(&self, folder: &Path) {
        self.stop(|session| session.is_in(folder)).await;
    }

    async fn stop(&self, which: impl Fn(&Session) -> bool) {
        let ending: Vec<_> = {
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            let (ending, staying) = running.drain(..).partition(|session| which(session));
            *running = staying;
            ending
        };
        for session in ending {
            session.end().await;
        }
    }

    /// The server for these files, started if it does not run yet.
    async fn session(
        self: &Arc<Self>,
        language: &'static CodeLanguage,
        project: &Path,
        cancellation: &CancellationToken,
    ) -> Result<Arc<Session>, String> {
        if !cfg!(windows) {
            // Only there can one be held to its limits.
            return Err("language servers run on Windows only so far".into());
        }
        let _one = self.starting.lock().await;
        self.stop(|session| session.ended()).await;
        let running = self.running();
        if let Some(session) = running
            .iter()
            .find(|session| session.is_for(language, project))
        {
            return Ok(Arc::clone(session));
        }
        let server = language.server;
        let (program, arguments) = command(language, project).ok_or_else(|| {
            format!(
                "{server} is not on this computer. The user can get it at {}.",
                language.home
            )
        })?;
        if running.len() >= MAX_RUNNING {
            // The one that nobody asked for the longest makes room.
            if let Some(idle) = running.iter().max_by_key(|session| session.idle()) {
                self.stop(|session| std::ptr::eq(session, idle.as_ref()))
                    .await;
            }
        }
        let failed = |error| format!("{server} did not start: {error}");
        let spec = ProcessSpec::argv(program, arguments, project)
            .map_err(|error| failed(error.to_string()))?;
        let limits =
            ManagedProcessLimits::new(64, 80, 1024 * 1024, 6 * GIB, 10 * GIB).expect("fixed");
        let (process, streams) =
            ManagedIpcProcess::spawn_checked(spec, limits, || !cancellation.is_cancelled())
                .await
                .map_err(|error| failed(error.to_string()))?;
        let session = Session::begin(
            language,
            project,
            streams.read,
            streams.write,
            Some(process),
            Waits::default(),
        )
        .await?;
        let session = Arc::new(session);
        self.keep(&session);
        Ok(session)
    }

    /// Keeps it for the next question, until nobody asked for a while.
    fn keep(self: &Arc<Self>, session: &Arc<Session>) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Arc::clone(session));
        let (all, session) = (Arc::downgrade(self), Arc::downgrade(session));
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(30)).await;
                let (Some(all), Some(session)) = (all.upgrade(), session.upgrade()) else {
                    return;
                };
                if session.ended() || session.idle() > IDLE_LIMIT {
                    all.stop(|other| std::ptr::eq(other, session.as_ref()))
                        .await;
                    return;
                }
            }
        });
    }
}

#[derive(Debug, Default)]
pub(crate) struct InspectCode {
    servers: Arc<CodeServers>,
}

impl InspectCode {
    pub(crate) fn with(servers: Arc<CodeServers>) -> Self {
        Self { servers }
    }
}

#[async_trait]
impl ModuleTool for InspectCode {
    fn module(&self) -> &'static ModuleManifest {
        &CODE_CHECKS
    }

    fn spec(&self) -> &'static ModuleToolSpec {
        &CODE_CHECKS.tools[0]
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "minItems": 1,
                    "maxItems": argentum_domain::code::MAX_CODE_FILES,
                    "description": "Files of the project, all of one language: Rust, TypeScript or JavaScript, Python, Go, C or C++."
                },
                "symbol": {
                    "type": "string",
                    "description": "One name that stands in the file, such as Store::open. Leave it out to get errors and warnings."
                },
                "line": {
                    "type": "integer",
                    "minimum": 1,
                    "description": "The line the symbol stands on, when the file has it more than once."
                }
            },
            "required": ["paths"],
            "additionalProperties": false
        })
    }

    fn parse(&self, arguments: &Value) -> Result<Value, String> {
        let call = CodeCall::read(arguments)?;
        serde_json::to_value(call).map_err(|error| error.to_string())
    }

    /// The server, so an answer for longer covers it for every file of the project.
    fn approval_target(&self, arguments: &Value, _settings: &BTreeMap<String, String>) -> String {
        CodeCall::read(arguments)
            .and_then(|call| call.language())
            .map_or_else(
                |_| "language server".into(),
                |language| language.server.into(),
            )
    }

    fn describe(&self, arguments: &Value) -> String {
        let does = CodeCall::read(arguments)
            .and_then(|call| call.language())
            .map_or("It reads the project", |language| language.does);
        format!(
            "{does}. It has the access of your account and ends after {IDLE_MINUTES} minutes without a question"
        )
    }

    async fn run(
        &self,
        arguments: &Value,
        _settings: &BTreeMap<String, String>,
        context: &ToolContext,
    ) -> Result<ToolResult, ToolError> {
        let call = CodeCall::read(arguments).map_err(ToolError::InvalidInput)?;
        let language = call.language().map_err(ToolError::InvalidInput)?;
        let mut sources = Vec::with_capacity(call.paths.len());
        let mut paths = Vec::with_capacity(call.paths.len());
        for path in &call.paths {
            // However it was written, inside the project it has one name.
            let scope = SandboxScope::WorkspaceWrite;
            let place = context.workspace.resolve_path_with_scope(path, scope)?;
            let ScopedPath::Workspace { relative, .. } = place else {
                return Err(ToolError::InvalidInput(format!(
                    "{path} is not in the project"
                )));
            };
            let parts: Vec<_> = relative
                .components()
                .filter(|part| matches!(part, std::path::Component::Normal(_)))
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            let path = parts.join("/");
            sources.push(Source {
                kind: language_of(&path).map_or("", |(_, kind)| kind),
                text: context
                    .workspace
                    .read_text_bounded(&path, MAX_SOURCE_BYTES)?,
                path: path.clone(),
            });
            paths.push(path);
        }
        let session = self
            .servers
            .session(language, context.workspace.root(), &context.cancellation)
            .await
            .map_err(ToolError::Execution)?;
        let server = language.server;
        let (summary, output) = match (&call.symbol, sources.pop()) {
            (Some(symbol), Some(source)) => {
                let known = session.symbol(source, symbol, call.line).await;
                let (known, done) = known.map_err(ToolError::Execution)?;
                about_symbol(symbol, known.as_ref(), server, done)
            }
            (_, last) => {
                sources.extend(last);
                let found = session.problems(&sources).await;
                about_problems(&paths, &found.map_err(ToolError::Execution)?, server)
            }
        };
        Ok(ToolResult {
            summary,
            output: format!("{}\n\n{output}", untrusted_header(server)),
            evidence: ToolExecutionEvidence::default(),
        })
    }
}

/// "2 errors, 1 warning".
fn count(problems: &[&Problem]) -> String {
    let of = |weight| {
        problems
            .iter()
            .filter(|problem| problem.weight == weight)
            .count()
    };
    let words = |number: usize, one: &str| match number {
        1 => format!("1 {one}"),
        number => format!("{number} {one}s"),
    };
    match (of(Weight::Error), of(Weight::Warning)) {
        (0, 0) => "no problems".to_owned(),
        (errors, 0) => words(errors, "error"),
        (0, warnings) => words(warnings, "warning"),
        (errors, warnings) => {
            format!("{}, {}", words(errors, "error"), words(warnings, "warning"))
        }
    }
}

const NOT_DONE: &str =
    "It has not read the whole project yet, so more can come. Ask again in a while.";

fn about_problems(paths: &[String], found: &Found, server: &str) -> (String, String) {
    let same = |one: &str, other: &str| {
        if cfg!(windows) {
            one.eq_ignore_ascii_case(other)
        } else {
            one == other
        }
    };
    let asked = |path: &str| paths.iter().any(|asked| same(asked, path));
    let mut output = String::new();
    let mut left = MAX_SHOWN;
    let mut list = |output: &mut String, path: &str, problems: &[Problem]| {
        let all: Vec<&Problem> = problems.iter().collect();
        let _ = writeln!(output, "{path}: {}", count(&all));
        let mut all = all;
        all.sort_by_key(|problem| (problem.weight, problem.line));
        let cut = all.len().saturating_sub(left);
        all.truncate(left);
        left -= all.len();
        for Problem {
            line,
            weight,
            code,
            text,
        } in all
        {
            let kind = match weight {
                Weight::Error => "error",
                Weight::Warning => "warning",
            };
            let code = if code.is_empty() {
                String::new()
            } else {
                format!(" {code}")
            };
            let _ = writeln!(output, "  line {line}: {kind}{code}: {text}");
        }
        if cut > 0 {
            let _ = writeln!(output, "  {cut} more");
        }
    };
    let mut here = Vec::new();
    for path in paths {
        let problems = found
            .problems
            .iter()
            .find(|(known, _)| same(known, path))
            .map_or(&[][..], |(_, problems)| problems);
        if problems.is_empty() && found.silent.contains(path) {
            let _ = writeln!(
                output,
                "{path}: nothing known, {server} said nothing about it"
            );
        } else {
            list(&mut output, path, problems);
        }
        here.extend(problems);
    }
    let elsewhere: Vec<_> = found
        .problems
        .iter()
        .filter(|(path, _)| !asked(path))
        .collect();
    if !elsewhere.is_empty() {
        let all: Vec<&Problem> = elsewhere
            .iter()
            .flat_map(|(_, problems)| problems.iter())
            .collect();
        let _ = writeln!(output, "\nElsewhere in the project: {}", count(&all));
        for (path, problems) in elsewhere {
            list(&mut output, path, problems);
        }
    }
    if !found.done {
        let _ = writeln!(output, "\n{NOT_DONE}");
    }
    let nothing_known = here.is_empty() && !found.silent.is_empty();
    let summary = if nothing_known || (here.is_empty() && !found.done) {
        format!("{server} is not done yet")
    } else {
        let mut count = count(&here);
        if let Some(first) = count.get(..1).map(str::to_uppercase) {
            count.replace_range(..1, &first);
        }
        count
    };
    (summary, output)
}

fn about_symbol(symbol: &str, known: Option<&Known>, server: &str, done: bool) -> (String, String) {
    let Some(known) = known else {
        let mut output = format!("{server} knows nothing of {symbol} here.");
        if !done {
            output = format!("{output} {NOT_DONE}");
        }
        return (format!("Nothing known of {symbol}"), output);
    };
    let mut output = String::new();
    if !known.about.is_empty() {
        let _ = writeln!(output, "{}\n", known.about);
    }
    for Spot { path, line } in known.defined.iter().take(10) {
        let _ = writeln!(output, "Defined in {path}, line {line}");
    }
    let mut files: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for Spot { path, line } in &known.used {
        files.entry(path).or_default().push(line.to_string());
    }
    if !files.is_empty() {
        let places = known.used.len();
        let _ = writeln!(
            output,
            "Used {places} {} in {} {}:",
            if places == 1 { "time" } else { "times" },
            files.len(),
            if files.len() == 1 { "file" } else { "files" },
        );
        let more = files.len().saturating_sub(40);
        for (path, lines) in files.into_iter().take(40) {
            let cut = lines.len() > 30;
            let _ = writeln!(
                output,
                "  {path}: {}{}",
                lines[..lines.len().min(30)].join(", "),
                if cut { " and more" } else { "" }
            );
        }
        if more > 0 {
            let _ = writeln!(output, "  {more} more files");
        }
    }
    if !done {
        let _ = writeln!(output, "\n{NOT_DONE}");
    }
    let summary = match known.used.len() {
        0 => format!("Found {symbol}"),
        1 => format!("{symbol} is used once"),
        times => format!("{symbol} is used {times} times"),
    };
    (summary, output)
}
