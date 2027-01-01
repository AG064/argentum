// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A stand-in for the runtime, for pictures, tests and `--sample`. It takes the same
//! orders and sends the same reports, so a window or a phone cannot tell the difference.

#[macro_use]
extern crate argentum_view;

mod goal;
mod help;
pub use help::ASKED as ASKED_FOR_HELPERS;
mod market;
mod rewind;
mod settings;
pub use settings::left;
mod side;
mod trees;
pub mod widgets;

use std::{collections::HashMap, sync::Arc};

use argentum_view::jobs::Job;
use argentum_view::{
    compose::{Attached, Loaded, Place, Raw},
    desk::{News, Order, ToGoal},
    domain::{
        AppCommand, AppEvent, ApprovalRequest, ApprovalScope, Capability, ConversationMessage,
        ConversationMessageStatus, ConversationRole, ConversationSnapshot, FileChangeKind,
        FileChangeOrigin, FileChangeRecord, GitFileStatus, GitStatusSnapshot, GitViewState,
        MessageId, ModelUsage, Project, ProjectChats, ProviderCatalogSource, ProviderKind,
        ProviderModel, ProviderProfile, RunId, SessionArchiveFilter, SessionId, SessionListRow,
        SessionListSnapshot, SessionSummary, Sha256Digest, SkillSummaryView, Task, TaskId,
        TaskLifecycle, ThinkingMode, ToolResultState, ToolTrace, UiChangeSource, UiPreferences,
        UnifiedDiffSnapshot, WorkspaceSnapshot,
        attachments::MessageAttachment,
        code::CODE_TOOL,
        drafts::ComposerDrafts,
        model_inputs::ModelInput,
        recap::Recap,
        reply_steps::{step_start, thought_mark, tool_mark},
        session_work::{ChatPlan, CompactionMark, Continues},
        undo::{ActionKind, ActionUndo},
    },
};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

pub const FIRST: &str = "Every row was committed on its own. I put the inserts in one transaction and added a `busy_timeout`, so readers wait instead of failing.\n\n```rust\nlet tx = connection.transaction()?;\nfor row in rows {\n    insert_session(&tx, &row)?; // one commit for all rows\n}\ntx.commit()?;\n```\n\n| Step | Before | After |\n|---|---:|---:|\n| Import, 40,000 rows | 94 s | 2.1 s |\n| Lookup | 3 ms | 3 ms |\n\nThe existing tests pass. See the [SQLite docs](https://www.sqlite.org/lang_transaction.html) for why this matters.";

const LAST: &str = "The import now shows a progress bar, and a new test proves that the number never goes back.\n\n- Progress comes from the insert loop, every 200 rows.\n- The bar holds its last value while the transaction commits.";

const PLANNED: &str = "The import knows how far it is only inside its insert loop, so progress has to start there.\n\n1. **Report from the loop.** `import.rs` reports after every 200 rows and once more at the end. More often would slow the import down.\n2. **Never go backwards.** `Progress` keeps the highest number it was given, so a late report changes nothing.\n3. **Test it.** A new test imports rows in uneven batches and checks every number that was reported.\n4. **Check.** `cargo test -p argentum-store` passes, and importing 40,000 rows still takes about two seconds.\n\nThe bar holds its last value while the transaction commits. That takes a moment with a large file.";

const ASKED_FIRST: &str =
    "Importing old sessions takes a minute and a half. Find out why and fix it.";
pub const ASKED_SECOND: &str =
    "Good. Show progress while it runs, and add a test that the number never goes backwards.";

/// The provider of the models on this computer.
const HERE: &str = "llama-cpp";

type Edit = (&'static str, u32, u32, &'static str);

/// What a model does in one request, in order.
#[derive(Clone, Copy)]
enum Beat {
    Think(&'static str, u64),
    Say(&'static str),
    Read(&'static str),
    Search(&'static str),
    Edit(&'static [Edit]),
    /// The command, what it writes, and how long it works.
    Run(&'static str, &'static str, u64),
    /// What a language server was asked, and what it found.
    Check(&'static str, &'static str),
    /// Helpers that work side by side.
    Help(&'static [help::Part]),
    /// The next request to the model.
    Next,
}

const FIRST_RUN: &[Beat] = &[
    Beat::Think(
        "The import reads quickly, so the time must go into writing. Each insert may open its own transaction.",
        6_000,
    ),
    Beat::Read("crates/argentum-store/src/import.rs"),
    Beat::Search("transaction("),
    Beat::Next,
    Beat::Edit(&[(
        "crates/argentum-store/src/import.rs",
        42,
        11,
        "@@ -41,7 +41,9 @@ pub fn import_sessions(rows: &[Row]) -> Result<()> {\n     let connection = open()?;\n-    for row in rows {\n-        insert_session(&connection, row)?;\n-    }\n+    let tx = connection.transaction()?;\n+    for row in rows {\n+        insert_session(&tx, row)?;\n+    }\n+    tx.commit()?;\n     Ok(())",
    )]),
    Beat::Next,
    Beat::Run(
        "cargo test -p argentum-store",
        "running 218 tests\ntest result: ok. 218 passed; 0 failed; finished in 21.40s",
        48_000,
    ),
    Beat::Next,
    Beat::Say(FIRST),
];

const SECOND_RUN: &[Beat] = &[
    Beat::Think(
        "The insert loop is the only place that knows how many rows are done. Reporting every row would be slow, so every 200 rows is enough.",
        4_000,
    ),
    Beat::Say(
        "The insert loop is the only place that knows how far it is. I will report from there.",
    ),
    Beat::Read("crates/argentum-store/src/import.rs"),
    Beat::Read("crates/argentum-store/src/progress.rs"),
    Beat::Search("fn report"),
    Beat::Next,
    Beat::Edit(&[
        (
            "crates/argentum-store/src/import.rs",
            24,
            6,
            "@@ -48,6 +48,12 @@\n     for (done, row) in rows.iter().enumerate() {\n         insert_session(&tx, row)?;\n+        if done % 200 == 0 {\n+            progress.report(done);\n+        }\n     }",
        ),
        (
            "crates/argentum-store/src/progress.rs",
            11,
            2,
            "@@ -3,4 +3,9 @@\n pub struct Progress {\n-    value: usize,\n+    value: AtomicUsize,\n }",
        ),
    ]),
    Beat::Next,
    Beat::Say(
        "Now a test that feeds rows in uneven batches and checks that the number never goes down.",
    ),
    Beat::Edit(&[(
        "crates/argentum-store/tests/import_tests.rs",
        38,
        0,
        "@@ -0,0 +1,4 @@\n+#[test]\n+fn progress_never_goes_back() {\n+    let seen = import_in(&[1, 700, 3]);\n+}",
    )]),
    Beat::Next,
    Beat::Check("Checked 3 files", "No problems"),
    Beat::Next,
    Beat::Run(
        "cargo test -p argentum-store import",
        "   Compiling argentum-store v0.1.10\n    Finished `test` profile in 9.81s\ntest import_tests::progress_never_goes_back ... ok\ntest result: ok. 14 passed; 0 failed",
        21_000,
    ),
    Beat::Next,
    Beat::Say(LAST),
];

/// A run that only plans.
const PLAN_RUN: &[Beat] = &[
    Beat::Think(
        "The insert loop is the only place that knows how many rows are done, so the numbers have to come from there.",
        3_000,
    ),
    Beat::Read("crates/argentum-store/src/import.rs"),
    Beat::Read("crates/argentum-store/src/progress.rs"),
    Beat::Search("fn report"),
    Beat::Next,
    Beat::Say(PLANNED),
];

/// The start of a run up to its command, for a picture of work that goes on.
const WORKING_RUN: &[Beat] = &[Beat::Run("cargo test -p argentum-store import", "", 21_000)];

/// A chat with everything a person and an agent said in it.
struct Chat {
    id: SessionId,
    title: String,
    age: Duration,
    pinned: bool,
    archived: bool,
    messages: Vec<ConversationMessage>,
    traces: Vec<ToolTrace>,
    files: Vec<FileChangeRecord>,
    /// Where its older messages were summed up.
    marks: Vec<CompactionMark>,
    /// The files that went with its messages.
    with: Vec<(MessageId, u32, Arc<Loaded>)>,
    /// The runs that the model does not read.
    left_out: Vec<RunId>,
    /// It plans before it works.
    plan: Option<ChatPlan>,
    recap: Option<Recap>,
    /// What the agent did beyond files, and can be taken back.
    undos: Vec<ActionUndo>,
    gone: Option<rewind::Gone>,
    /// The chat it goes on from.
    continues: Option<Continues>,
}

impl Chat {
    fn summary(&self, now: OffsetDateTime) -> SessionSummary {
        SessionSummary {
            id: self.id,
            title: self.title.clone(),
            created_at: now - self.age,
            updated_at: now - self.age,
            pinned: self.pinned,
            archived: self.archived,
            files_changed: 0,
        }
    }

    fn new(title: &str, age: Duration, pinned: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            age,
            pinned,
            archived: false,
            messages: Vec::new(),
            traces: Vec::new(),
            files: Vec::new(),
            marks: Vec::new(),
            with: Vec::new(),
            left_out: Vec::new(),
            plan: None,
            recap: None,
            undos: Vec::new(),
            gone: None,
            continues: None,
        }
    }
}

/// A run that goes on after its question is answered.
struct Held {
    ask: Uuid,
    chat: usize,
    run: RunId,
    rest: Vec<(u64, AppEvent)>,
}

pub struct Stage {
    now: OffsetDateTime,
    project: Project,
    chats: Vec<Chat>,
    /// The folders that are not open, with their chats.
    elsewhere: Vec<(String, Vec<Chat>)>,
    diffs: HashMap<Uuid, (&'static str, &'static str)>,
    outputs: HashMap<Uuid, &'static str>,
    profiles: Vec<ProviderProfile>,
    here: Vec<(String, String)>,
    preferences: UiPreferences,
    kept: settings::Kept,
    held: Vec<Held>,
    drafts: ComposerDrafts,
    goals: goal::Goals,
    widgets: widgets::Shown,
    trees: argentum_view::domain::worktrees::Worktrees,
    /// The chat that was opened last.
    selected: Option<SessionId>,
    /// Runs end after so many events, for a picture of helpers that work.
    stops_at: usize,
}

/// What comes back, each after a pause in milliseconds.
pub type Script = Vec<(u64, News)>;

fn at_once(event: AppEvent) -> (u64, News) {
    (0, News::Event(Box::new(event)))
}

fn profile(id: &str, label: &str, model: &str, selected: bool) -> ProviderProfile {
    ProviderProfile {
        id: id.into(),
        label: label.into(),
        kind: if id == HERE {
            ProviderKind::LocalLlamaCpp
        } else {
            ProviderKind::OpenAiCompatible
        },
        endpoint: match id {
            "deepseek" => "https://api.deepseek.com/v1/".into(),
            "anthropic" => "https://api.anthropic.com/v1/".into(),
            "opencode-go" => "https://opencode.ai/inference/go/openai/v1".into(),
            _ => format!("https://{id}.example/v1/"),
        },
        model: model.into(),
        selected,
    }
}

/// What the models of the sample take in.
fn taken_by(id: &str) -> Option<Vec<ModelInput>> {
    use ModelInput::{File, Image, Text};
    Some(match id {
        _ if id.contains("claude") => vec![Text, Image, File],
        "deepseek-flash" => vec![Text, Image],
        "deepseek-pro" => vec![Text],
        // The models of this computer say it themselves.
        _ => return None,
    })
}

fn model(id: &str, label: &str, window: u64) -> ProviderModel {
    ProviderModel {
        id: id.into(),
        label: label.into(),
        context_window_tokens: Some(window),
        thinking_levels: vec![ThinkingMode::Low, ThinkingMode::High, ThinkingMode::Max],
        inputs: taken_by(id),
        release_date: None,
        canonical_id: None,
        maximum_output_tokens: None,
        free: None,
        supports_tools: Some(true),
    }
}

impl Stage {
    pub fn new(look: UiPreferences) -> Self {
        let now = OffsetDateTime::now_utc();
        let chat =
            |title: &str, minutes, pinned| Chat::new(title, Duration::minutes(minutes), pinned);
        let chats = vec![
            chat("Release checklist", 5 * 24 * 60, true),
            chat("Slow session import", 0, false),
            chat("Retry for the provider check", 12, false),
            chat("Release notes for 0.1.10", 34, false),
            chat("Why does clippy flag this", 52, false),
            chat("Voice chunk timing", 9 * 24 * 60, false),
            chat("Phone pairing over Wi-Fi", 12 * 24 * 60, false),
        ];
        let named = |ix: usize| (chats[ix].id, chats[ix].title.clone());
        let mut stage = Self {
            now,
            kept: settings::Kept::new(now, [named(1), named(5)]),
            project: Project {
                id: Uuid::new_v4(),
                name: "argentum".into(),
                workspace_root: "A:\\projects\\argentum".into(),
                created_at: now,
            },
            chats,
            elsewhere: Vec::new(),
            diffs: HashMap::new(),
            outputs: HashMap::new(),
            profiles: vec![
                profile("deepseek", "DeepSeek", "deepseek-flash", true),
                profile("anthropic", "Anthropic", "claude-sonnet-5-6", false),
            ],
            here: Vec::new(),
            preferences: UiPreferences {
                thinking: ThinkingMode::High,
                ..look
            },
            held: Vec::new(),
            drafts: ComposerDrafts::default(),
            goals: goal::Goals::default(),
            widgets: widgets::Shown::default(),
            trees: argentum_view::domain::worktrees::Worktrees::default(),
            selected: None,
            stops_at: 0,
        };
        let day = 24 * 60;
        for (name, chats) in [
            (
                "website",
                vec![
                    chat("Footer on small screens", 3 * 60, false),
                    chat("Faster first paint", day + 200, false),
                    chat("Broken link on the pricing page", 3 * day, false),
                ],
            ),
            (
                "notes",
                vec![chat("Reading list for January", 2 * day, false)],
            ),
        ] {
            let here = std::mem::replace(&mut stage.chats, chats);
            stage.store_first();
            let chats = std::mem::replace(&mut stage.chats, here);
            stage.elsewhere.push((name.to_owned(), chats));
        }
        stage.store_first();
        stage.store(1, ASKED_SECOND, SECOND_RUN, 72);
        stage.store(4, help::ASKED, help::RUN, 58);
        stage.give_worktree(2);
        stage.did(1, ActionKind::Staging, "Staged import.rs and 2 more");
        stage.did(
            1,
            ActionKind::Commit,
            "Committed \"Show how far the import is\"",
        );
        stage
    }

    fn store_first(&mut self) {
        for chat in 0..self.chats.len() {
            self.store(chat, ASKED_FIRST, FIRST_RUN, 125);
        }
    }

    /// The other folders of the list with their chats.
    fn folders(&self) -> News {
        let of = |name: &str, root: String, chats: &[Chat]| ProjectChats {
            name: name.into(),
            workspace_root: root,
            chats: chats.iter().map(|chat| chat.summary(self.now)).collect(),
        };
        let here = self.project.workspace_root.display().to_string();
        let mut all = vec![of(&self.project.name, here.clone(), &self.chats)];
        for (name, chats) in &self.elsewhere {
            let root = format!("A:\\projects\\{name}");
            if root != here {
                all.push(of(name, root, chats));
            }
        }
        News::Folders(all)
    }

    /// Takes the chats of another folder, if it has any.
    fn go_to(&mut self, before: &str) {
        let now = &self.project.name;
        let there = self.elsewhere.iter().position(|(name, _)| name == now);
        if let Some(ix) = there {
            let (_, chats) = self.elsewhere.remove(ix);
            let chats = std::mem::replace(&mut self.chats, chats);
            self.elsewhere.insert(0, (before.to_owned(), chats));
        }
    }

    /// A window that was never used, before and after its first folder is chosen.
    pub fn never_used(look: UiPreferences) -> Self {
        let mut stage = Self::new(look);
        stage.chats.clear();
        stage.elsewhere.clear();
        stage.profiles = vec![profile(HERE, "llama.cpp", "", true)];
        stage.kept.never_used();
        stage
    }

    /// Everything the runtime reports when a project opens.
    pub fn start(&self) -> Script {
        let mut script = vec![
            at_once(AppEvent::ProviderProfilesSnapshot {
                profiles: self.profiles.clone(),
            }),
            at_once(self.harness()),
            at_once(self.models("deepseek".into())),
        ];
        if let Some(chat) = self.chats.get(1) {
            script.insert(0, at_once(self.workspace(Some(chat.id))));
            script.insert(1, at_once(self.conversation(1)));
        } else {
            script.insert(0, at_once(self.workspace(None)));
        }
        script.extend(self.kept.start().into_iter().map(at_once));
        script.push((0, News::Report(self.kept.in_memory())));
        script.push((0, self.folders()));
        script.push((0, News::Ready));
        script
    }

    pub fn chat(&self, ix: usize) -> SessionId {
        self.chats[ix].id
    }

    /// Takes the second run out of its chat, so that it can be played.
    pub fn rewind(&mut self) {
        let chat = &mut self.chats[1];
        chat.messages.truncate(2);
        let run = chat.messages[0].run_id;
        chat.traces.retain(|trace| trace.run_id == run);
        chat.files.retain(|file| file.run_id == run);
    }

    fn workspace(&self, active: Option<SessionId>) -> AppEvent {
        AppEvent::WorkspaceStateLoaded(WorkspaceSnapshot {
            project: self.project.clone(),
            sessions: self
                .chats
                .iter()
                .map(|chat| chat.summary(self.now))
                .collect(),
            active_session_id: active,
        })
    }

    /// The last run of a chat did something beyond files.
    fn did(&mut self, ix: usize, kind: ActionKind, what: &str) {
        let chat = &mut self.chats[ix];
        if let Some(run_id) = chat.messages.last().map(|message| message.run_id) {
            chat.undos.push(ActionUndo {
                call_id: Uuid::new_v4(),
                run_id,
                kind,
                what: what.into(),
                undone: false,
            });
        }
    }

    fn conversation(&self, ix: usize) -> AppEvent {
        AppEvent::ConversationSnapshotLoaded(self.stored(&self.chats[ix]))
    }

    fn stored(&self, chat: &Chat) -> ConversationSnapshot {
        ConversationSnapshot {
            left_out: chat.left_out.clone(),
            taken_back: chat.gone.as_ref().map(rewind::Gone::told),
            plan: chat.plan,
            recap: chat.recap.clone(),
            questions: Vec::new(),
            undos: chat.undos.clone(),
            continues: chat.continues.clone(),
            compactions: chat.marks.clone(),
            project_id: self.project.id,
            session_id: chat.id,
            messages: chat.messages.clone(),
            tool_traces: chat
                .traces
                .iter()
                .filter(|trace| chat.messages.iter().any(|one| one.run_id == trace.run_id))
                .cloned()
                .collect(),
            steering: Vec::new(),
            attachments: chat
                .with
                .iter()
                .map(|(message_id, ordinal, file)| MessageAttachment {
                    message_id: *message_id,
                    ordinal: *ordinal,
                    meta: file.meta.clone(),
                })
                .collect(),
            usage_totals: Vec::new(),
            has_older: false,
        }
    }

    fn harness(&self) -> AppEvent {
        AppEvent::HarnessSnapshotLoaded(self.kept.harness())
    }

    fn preferences(&self) -> AppEvent {
        AppEvent::UiPreferencesLoaded {
            preferences: Box::new(self.preferences.clone()),
            source: UiChangeSource::User,
            summary: String::new(),
            undo: None,
        }
    }

    fn place(&self, chat: SessionId) -> Option<usize> {
        self.chats.iter().position(|known| known.id == chat)
    }

    fn usage(&self) -> ModelUsage {
        ModelUsage {
            input_tokens: 29_800,
            output_tokens: 1_200,
            total_tokens: 31_000,
            reasoning_tokens: None,
            cached_input_tokens: None,
            context_window_tokens: Some(128_000),
            turn_total: None,
        }
    }

    /// Everything a run reports, and what stays of it. Commands stop at their question.
    fn play(
        &mut self,
        chat: usize,
        run: RunId,
        beats: &[Beat],
        ask: bool,
    ) -> (Vec<(u64, AppEvent)>, Option<Held>) {
        let chat_id = self.chats[chat].id;
        let mut out: Vec<(u64, AppEvent)> = Vec::new();
        let mut held = None;
        let (mut reasoning, mut text) = (String::new(), String::new());
        for beat in beats {
            let think = |out: &mut Vec<(u64, AppEvent)>, pause, more: String, all: &mut String| {
                all.push_str(&more);
                out.push((
                    pause,
                    AppEvent::AssistantReasoningDelta {
                        run_id: run,
                        text: more,
                    },
                ));
            };
            let (tool, summary, pause, took) = match *beat {
                Beat::Next => {
                    think(&mut out, 90, step_start(text.len()), &mut reasoning);
                    continue;
                }
                Beat::Think(words, took) => {
                    for part in words.split_inclusive(". ") {
                        think(&mut out, 650, part.into(), &mut reasoning);
                    }
                    think(&mut out, 90, thought_mark(took), &mut reasoning);
                    continue;
                }
                Beat::Say(words) => {
                    for part in words.split_inclusive("\n\n") {
                        text.push_str(part);
                        out.push((
                            260,
                            AppEvent::AssistantDelta {
                                run_id: run,
                                text: part.into(),
                            },
                        ));
                    }
                    continue;
                }
                Beat::Help(parts) => {
                    self.help(chat, run, parts, (&mut out, &mut reasoning), text.len());
                    continue;
                }
                Beat::Read(path) => ("read_text", path.to_owned(), 120, 12),
                Beat::Search(what) => ("search_text", what.to_owned(), 180, 30),
                Beat::Edit(edits) => {
                    let lines: Vec<_> = edits
                        .iter()
                        .map(|(path, ..)| format!("Modify {path:?}"))
                        .collect();
                    ("edit_text", lines.join("\n"), 480, 900)
                }
                Beat::Run(command, _, took) => ("execute_shell", command.to_owned(), 1_900, took),
                Beat::Check(..) => (CODE_TOOL, "rust-analyzer".to_owned(), 700, 1_400),
            };
            let call = Uuid::new_v4();
            think(
                &mut out,
                90,
                tool_mark(text.len(), &call.to_string()),
                &mut reasoning,
            );
            let mut trace = ToolTrace {
                id: call,
                run_id: run,
                tool_id: tool.into(),
                summary,
                result: ToolResultState::Running,
                duration_ms: None,
                within: None,
            };
            if let (Beat::Run(command, ..), true) = (beat, ask) {
                let id = Uuid::new_v4();
                let waits = TaskLifecycle::WaitingForApproval;
                out.push((
                    90,
                    AppEvent::RunStatusChanged {
                        run_id: run,
                        lifecycle: waits,
                    },
                ));
                out.push((0, AppEvent::ApprovalRequested(question(id, run, command))));
                held = Some((id, out.len()));
            }
            if let Beat::Check(what, found) = beat {
                out.push((
                    0,
                    AppEvent::ToolActivity {
                        run_id: run,
                        tool_call_id: call,
                        text: (*what).into(),
                    },
                ));
                out.push((90, AppEvent::ToolStarted(trace.clone())));
                trace.summary = format!("{what}\n\n{found}");
            } else {
                out.push((90, AppEvent::ToolStarted(trace.clone())));
            }
            if let Beat::Edit(edits) = beat {
                for &(path, additions, removals, diff) in *edits {
                    let id = Uuid::new_v4();
                    self.diffs.insert(id, (path, diff));
                    let made = diff.starts_with("@@ -0,0");
                    let before = self.chats[chat].files.iter();
                    let number = before.filter(|one| one.relative_path == path).count() as u32;
                    let file = FileChangeRecord {
                        id,
                        change_set_id: run,
                        project_id: self.project.id,
                        session_id: chat_id,
                        run_id: run,
                        revision: 1,
                        relative_path: path.into(),
                        kind: if made {
                            FileChangeKind::Added
                        } else {
                            FileChangeKind::Modified
                        },
                        origin: FileChangeOrigin::ToolCall,
                        before: (!made).then(|| side::state(path, number)).flatten(),
                        after: side::state(path, number + 1),
                        additions,
                        removals,
                        line_count_availability: Default::default(),
                        restored_from: None,
                        created_at: self.now,
                    };
                    self.chats[chat].files.push(file.clone());
                    out.push((0, AppEvent::FileChangeRecorded(file)));
                }
                trace.summary = trace.summary.replace("Modify", "Modified");
            }
            if let Beat::Run(_, output, _) = beat {
                self.outputs.insert(call, output);
            }
            trace.result = ToolResultState::Succeeded;
            trace.duration_ms = Some(took);
            out.push((pause, AppEvent::ToolFinished(trace.clone())));
            self.chats[chat].traces.push(trace);
        }
        let held = held.map(|(ask, at)| Held {
            ask,
            chat,
            run,
            rest: out.split_off(at),
        });
        self.remember(chat, run, ConversationRole::Assistant, text, reasoning);
        (out, held)
    }

    fn remember(
        &mut self,
        chat: usize,
        run: RunId,
        role: ConversationRole,
        text: String,
        reasoning: String,
    ) {
        let usage = (role == ConversationRole::Assistant).then(|| self.usage());
        let project_id = self.project.id;
        let chat = &mut self.chats[chat];
        chat.messages.push(ConversationMessage {
            id: Uuid::new_v4(),
            project_id,
            session_id: chat.id,
            run_id: run,
            role,
            text,
            reasoning,
            usage,
            profile_id: "deepseek".into(),
            model: "deepseek-flash".into(),
            status: ConversationMessageStatus::Complete,
            created_at: self.now - chat.age,
        });
    }

    fn store(&mut self, chat: usize, prompt: &str, beats: &[Beat], seconds: i64) {
        let run = Uuid::new_v4();
        self.remember(
            chat,
            run,
            ConversationRole::User,
            prompt.into(),
            String::new(),
        );
        self.play(chat, run, beats, false);
        if let [.., asked, reply] = &mut self.chats[chat].messages[..] {
            asked.created_at = reply.created_at - Duration::seconds(seconds);
        }
    }

    fn end(&mut self, chat: usize, run: RunId, script: &mut Script) {
        script.push(at_once(AppEvent::ModelUsageUpdated {
            session_id: self.chats[chat].id,
            run_id: run,
            profile_id: "deepseek".into(),
            model: "deepseek-flash".into(),
            usage: self.usage(),
        }));
        script.push((
            260,
            News::Event(Box::new(AppEvent::RunStatusChanged {
                run_id: run,
                lifecycle: TaskLifecycle::Complete,
            })),
        ));
        script.push(at_once(self.conversation(chat)));
        script.extend(self.goal_after(self.chats[chat].id, run));
        script.push((
            0,
            News::Sent {
                run,
                taken: true,
                error: None,
            },
        ));
    }

    fn file(&self, message: MessageId, ordinal: u32) -> Option<&Arc<Loaded>> {
        let mut all = self.chats.iter().flat_map(|chat| &chat.with);
        all.find(|(one, at, _)| (*one, *at) == (message, ordinal))
            .map(|(_, _, file)| file)
    }

    /// Gives a stored chat files, for its first message.
    pub fn attach(&mut self, chat: usize, files: Vec<Arc<Loaded>>) {
        let chat = &mut self.chats[chat];
        let message = chat.messages[0].id;
        chat.with = files
            .into_iter()
            .zip(0..)
            .map(|(file, ordinal)| (message, ordinal, file))
            .collect();
    }

    pub fn set_drafts(&mut self, drafts: ComposerDrafts) {
        self.drafts = drafts;
    }

    fn skills(&self) -> AppEvent {
        let skill = |name: &str, about: &str| SkillSummaryView {
            name: name.into(),
            description: about.into(),
            relative_path: String::new(),
            digest: String::new(),
            valid: true,
            error: String::new(),
        };
        let skills = if self.chats.is_empty() {
            Vec::new()
        } else {
            vec![
                skill(
                    "release-notes",
                    "Writes the notes for a release from its commits",
                ),
                skill(
                    "frontend-design",
                    "Designs and builds pages with a look of their own",
                ),
                skill("webapp-testing", "Tests a web page in a real browser"),
            ]
        };
        AppEvent::SkillCatalogSnapshot {
            skills,
            complete: true,
        }
    }

    /// The chats whose title or messages hold these words.
    fn look_for(&self, query: String, filter: SessionArchiveFilter, limit: u16) -> AppEvent {
        let words = query.to_lowercase();
        let row = |chat: &Chat| {
            let titled = chat.title.to_lowercase().contains(&words);
            let mut lines = chat.messages.iter().flat_map(|one| one.text.lines());
            let line = lines.find(|line| line.to_lowercase().contains(&words));
            (titled || line.is_some()).then(|| SessionListRow {
                id: chat.id,
                title: chat.title.clone(),
                created_at: self.now - chat.age,
                last_activity_at: self.now - chat.age,
                pinned: chat.pinned,
                archived: chat.archived,
                selected: false,
                files_changed: 0,
                matched_text: line.filter(|_| !titled).map(str::to_owned),
            })
        };
        AppEvent::SessionListLoaded(SessionListSnapshot {
            project_id: self.project.id,
            rows: self.chats.iter().filter_map(row).collect(),
            has_more: false,
            next_cursor: None,
            query,
            filter,
            limit,
        })
    }

    fn send(
        &mut self,
        (run, task): (RunId, TaskId),
        chat: Option<SessionId>,
        prompt: &str,
        files: Vec<Attached>,
        plan: bool,
    ) -> Script {
        let mut script = Script::new();
        let chat = match chat.and_then(|chat| self.place(chat)) {
            Some(chat) => chat,
            None => {
                let id = self.empty_chat(&mut script);
                script.push((0, News::Sending { run, chat: id }));
                self.chats.len() - 1
            }
        };
        script.push(at_once(AppEvent::TaskAccepted(Task {
            id: task,
            session_id: self.chats[chat].id,
            prompt: prompt.into(),
            lifecycle: TaskLifecycle::Queued,
            created_at: self.now,
        })));
        script.push(at_once(AppEvent::RunStatusChanged {
            run_id: run,
            lifecycle: TaskLifecycle::Planning,
        }));
        self.remember(
            chat,
            run,
            ConversationRole::User,
            prompt.into(),
            String::new(),
        );
        let files = files.into_iter().filter_map(|file| match file.place {
            Place::Here(loaded) => Some(loaded),
            Place::Stored(message, ordinal) => self.file(message, ordinal).cloned(),
        });
        let files: Vec<_> = files.collect();
        let message = self.chats[chat].messages.last().map(|one| one.id);
        self.chats[chat].with.extend(
            files
                .into_iter()
                .zip(0..)
                .filter_map(|(file, ordinal)| Some((message?, ordinal, file))),
        );
        if plan {
            self.chats[chat].plan = Some(ChatPlan::default());
        }
        let beats = if self.chats[chat].plan.is_some() {
            PLAN_RUN
        } else if prompt == help::ASKED {
            help::RUN
        } else {
            SECOND_RUN
        };
        let (mut events, held) = self.play(chat, run, beats, true);
        if self.stops_at > 0 {
            events.truncate(self.stops_at);
            script.extend(later(events));
            return script;
        }
        script.extend(later(events));
        if let Some(plan) = &mut self.chats[chat].plan {
            plan.ready = Some(run);
        }
        if held.is_none() {
            self.end(chat, run, &mut script);
        }
        self.held.extend(held);
        script
    }

    /// A chat nothing was written to.
    fn empty_chat(&mut self, script: &mut Script) -> SessionId {
        let chat = Chat::new("Show progress", Duration::ZERO, false);
        let id = chat.id;
        self.chats.push(chat);
        script.push(at_once(self.workspace(Some(id))));
        self.selected = Some(id);
        id
    }

    /// The next run stays where its helpers work.
    pub fn hold_helpers(&mut self) {
        self.stops_at = 17;
    }

    /// Goes on with the command only, for a picture of a run that works.
    pub fn hold_command(&mut self) {
        for held in &mut self.held {
            held.rest.truncate(WORKING_RUN.len());
        }
    }

    fn answered(&mut self, ask: Uuid, approved: bool) -> Script {
        let Some(held) = self.held.iter().position(|held| held.ask == ask) else {
            return Script::new();
        };
        let held = self.held.remove(held);
        let run_id = held.run;
        let mut script = vec![at_once(AppEvent::ApprovalResolved {
            approval_id: ask,
            approved,
        })];
        if approved {
            script.push(at_once(AppEvent::RunStatusChanged {
                run_id,
                lifecycle: TaskLifecycle::Running,
            }));
            let whole = held.rest.len() > WORKING_RUN.len();
            script.extend(later(held.rest));
            if whole {
                self.end(held.chat, run_id, &mut script);
            }
        } else {
            script.push(at_once(AppEvent::RunStatusChanged {
                run_id,
                lifecycle: TaskLifecycle::Cancelled,
            }));
        }
        script
    }

    /// Whether this order ends what is being played.
    pub fn stops(order: &Order) -> bool {
        matches!(
            order,
            Order::App(AppCommand::CancelRun { .. })
                | Order::Goal(ToGoal::Tell {
                    what: AppCommand::PauseGoal,
                    ..
                })
                | Order::Job(
                    Job::LeaveItem { .. }
                        | Job::LeaveModel
                        | Job::LeaveSpeed
                        | Job::LeaveVoice
                        | Job::StopListening
                        | Job::StopReading
                )
        )
    }

    /// The run an order is about.
    pub fn run_of(&self, order: &Order) -> Option<RunId> {
        match order {
            Order::Send { run, .. } => Some(*run),
            Order::App(AppCommand::CancelRun { run_id }) => Some(*run_id),
            Order::Goal(ToGoal::Tell {
                chat,
                what: AppCommand::PauseGoal,
            }) => self.goals.run_of(*chat),
            Order::App(
                AppCommand::ApproveTool { approval_id, .. }
                | AppCommand::RejectTool { approval_id },
            ) => {
                let held = self.held.iter().find(|held| held.ask == *approval_id);
                held.map(|held| held.run)
            }
            Order::Job(job) => market::run_of(job),
            _ => None,
        }
    }

    /// The models of this computer, as their ID and name.
    pub fn set_here(&mut self, here: Vec<(String, String)>) -> Script {
        let used = self
            .profiles
            .iter()
            .find(|one| one.id == HERE && one.selected);
        let used = used.map(|one| one.model.clone());
        // Until a provider is added there is only this one.
        let only = used.is_some() && self.profiles.len() == 1;
        let used = used.filter(|used| here.iter().any(|(id, _)| id == used));
        self.profiles.retain(|profile| profile.id != HERE);
        if only || !here.is_empty() {
            let first = here.first().map_or("", |(id, _)| id.as_str());
            let model = used.as_deref().unwrap_or(first);
            self.profiles
                .push(profile(HERE, "llama.cpp", model, only || used.is_some()));
        }
        self.here = here;
        vec![
            at_once(AppEvent::ProviderProfilesSnapshot {
                profiles: self.profiles.clone(),
            }),
            at_once(self.models(HERE.to_owned())),
        ]
    }

    pub fn order(&mut self, order: Order) -> Script {
        let command = match order {
            Order::Send {
                run,
                task,
                chat,
                prompt,
                files,
                skill: _,
                goal,
                plan,
                worktree,
                back,
            } => {
                let mut script = match (chat, back) {
                    (Some(chat), Some(back)) => self.go_back(chat, &back, run),
                    _ => Script::new(),
                };
                if let Some(chat) = chat.filter(|_| goal.is_some()) {
                    self.goals.works(chat, run);
                }
                script.extend(self.send((run, task), chat, &prompt, files, plan));
                self.begin_there(worktree, &mut script);
                return script;
            }
            Order::BringBack { chat, files } => return self.bring_back(chat, &files),
            Order::Read { id, raw } => {
                // Reading takes a moment.
                let pause = if matches!(raw, Raw::Picture(_)) {
                    0
                } else {
                    120
                };
                let read = argentum_host::read(&raw);
                return vec![(pause, News::Read { id, read })];
            }
            Order::File {
                message, ordinal, ..
            } => {
                let seen = self.file(message, ordinal).map(|file| file.seen.clone());
                let seen = News::File {
                    message,
                    ordinal,
                    seen,
                };
                return vec![(120, seen)];
            }
            Order::Output { call, .. } => {
                let text = self.outputs.get(&call).copied().unwrap_or_default().into();
                return vec![(0, News::Output { call, text })];
            }
            Order::Job(job) => return self.job(job),
            Order::Goal(order) => return self.goal(order),
            Order::Project(folder) => {
                // Read the same way on a system with other paths.
                let path = folder.display().to_string();
                let name = path.rsplit(['\\', '/']).next().unwrap_or_default();
                let before = std::mem::replace(&mut self.project.name, name.to_owned());
                self.project.workspace_root = folder;
                self.go_to(&before);
                let mut script = self.start();
                // A folder takes a moment to open.
                script[0].0 = 300;
                return script;
            }
            Order::Look { chat, what } => return self.look(chat, &what),
            Order::App(command) => command,
            _ => return Script::new(),
        };
        if let Some(events) = self.worktree_command(&command) {
            return events.into_iter().map(at_once).collect();
        }
        if let Some(script) = self.goal_command(&command) {
            return script;
        }
        if let Some(events) = self.chat_command(&command) {
            // A model takes its time to write one.
            let wait = u64::from(matches!(command, AppCommand::MakeRecap { .. })) * 1_200;
            let events = events.into_iter().map(at_once);
            return events.map(|(_, news)| (wait, news)).collect();
        }
        self.widgets.on = self.kept.is_on(argentum_view::desk::WIDGETS);
        if let Some(events) = self.widget_command(&command) {
            return events.into_iter().map(at_once).collect();
        }
        if let Some(events) = self.side_command(&command) {
            return events.into_iter().map(at_once).collect();
        }
        if let Some(events) = self.kept.command(&command, &mut self.profiles) {
            return events.into_iter().map(at_once).collect();
        }
        let mut events = Vec::new();
        let activate = matches!(command, AppCommand::ActivateProviderModel { .. });
        match command {
            AppCommand::LoadUiPreferences => events.push(self.preferences()),
            AppCommand::SetThinkingMode { mode } => {
                self.preferences.thinking = mode;
                events.push(self.preferences());
            }
            AppCommand::UpdateUiPreferences { patch } => {
                if let Ok(changed) = self.preferences.with_patch(&patch) {
                    self.preferences = changed;
                }
                events.push(self.preferences());
            }
            AppCommand::ListSkillCatalog => events.push(self.skills()),
            AppCommand::ListSessions {
                query,
                filter,
                limit,
                ..
            } => {
                let found = self.look_for(query, filter, limit);
                return vec![(60, News::Event(Box::new(found)))];
            }
            AppCommand::LoadDrafts => events.push(AppEvent::DraftsLoaded {
                drafts: self.drafts.clone(),
            }),
            AppCommand::SaveDrafts { drafts } => self.drafts = drafts,
            AppCommand::SelectSession { session_id } => {
                self.selected = Some(session_id);
                events.extend(self.place(session_id).map(|chat| self.conversation(chat)));
                let goal = self.goal_of(session_id);
                return events.into_iter().map(at_once).chain(goal).collect();
            }
            AppCommand::LoadSessionChanges { session_id } => {
                if let Some(chat) = self.place(session_id) {
                    events.push(AppEvent::SessionChangesLoaded {
                        session_id,
                        files: self.chats[chat].files.clone(),
                        truncated: false,
                    });
                }
            }
            AppCommand::LoadUnifiedDiff { file_change_id } => {
                if let Some((path, text)) = self.diffs.get(&file_change_id) {
                    events.push(AppEvent::UnifiedDiffLoaded(UnifiedDiffSnapshot {
                        file_change_id,
                        relative_path: (*path).into(),
                        text: (*text).into(),
                        line_count: text.lines().count() as u32,
                        byte_count: text.len() as u64,
                        truncated: false,
                        available: true,
                        unavailable_reason: String::new(),
                    }));
                }
            }
            AppCommand::ListProviderModels { provider_id } => events.push(self.models(provider_id)),
            AppCommand::SetSessionModel { session_id, model } => {
                let selected = self.profiles.iter().find(|profile| profile.selected);
                events.push(AppEvent::SessionModelChanged {
                    session_id,
                    profile_id: selected.map(|one| one.id.clone()).unwrap_or_default(),
                    model,
                });
            }
            AppCommand::SelectProviderModel { provider_id, model }
            | AppCommand::ActivateProviderModel { provider_id, model } => {
                for profile in &mut self.profiles {
                    if activate {
                        profile.selected = profile.id == provider_id;
                    }
                    if profile.id == provider_id {
                        profile.model.clone_from(&model);
                    }
                }
                events.push(AppEvent::ProviderProfilesSnapshot {
                    profiles: self.profiles.clone(),
                });
            }
            AppCommand::SetSessionPinned { session_id, pinned } => {
                events.extend(self.about(session_id, |chat| chat.pinned = pinned));
            }
            AppCommand::SetSessionArchived {
                session_id,
                archived,
            } => events.extend(self.about(session_id, |chat| chat.archived = archived)),
            AppCommand::SetSessionTitle { session_id, title } => {
                events.extend(self.about(session_id, |chat| chat.title = title));
            }
            AppCommand::ApproveTool { approval_id, .. } => return self.answered(approval_id, true),
            AppCommand::RejectTool { approval_id } => return self.answered(approval_id, false),
            AppCommand::CancelRun { run_id } => return self.cancelled(run_id),
            _ => {}
        }
        events.into_iter().map(at_once).collect()
    }

    fn cancelled(&mut self, run: RunId) -> Script {
        self.held.retain(|held| held.run != run);
        vec![
            at_once(AppEvent::RunStatusChanged {
                run_id: run,
                lifecycle: TaskLifecycle::Cancelled,
            }),
            (
                0,
                News::Sent {
                    run,
                    taken: true,
                    error: None,
                },
            ),
        ]
    }

    fn job(&mut self, job: Job) -> Script {
        if let Some(script) = self.side_job(&job) {
            return script;
        }
        let mut script = self.kept.job(job, &mut self.profiles);
        let here = self.kept.here();
        if self.here != here {
            script.extend(self.set_here(here));
        }
        script
    }

    fn about(&mut self, chat: SessionId, change: impl FnOnce(&mut Chat)) -> Option<AppEvent> {
        let chat = self.place(chat)?;
        let chat = &mut self.chats[chat];
        change(chat);
        Some(AppEvent::SessionMetadataChanged {
            session_id: chat.id,
            title: chat.title.clone(),
            pinned: chat.pinned,
            archived: chat.archived,
        })
    }

    fn models(&self, provider_id: String) -> AppEvent {
        let models = match provider_id.as_str() {
            "deepseek" => vec![
                model("deepseek-flash", "DeepSeek V4.1 Flash", 128_000),
                model("deepseek-pro", "DeepSeek V4.1 Pro", 128_000),
            ],
            "anthropic" => vec![
                model("claude-opus-5-6", "Claude Opus 5.6", 1_000_000),
                model("claude-sonnet-5-6", "Claude Sonnet 5.6", 1_000_000),
            ],
            _ => {
                let here = self.here.iter();
                here.map(|(id, name)| model(id, name, 65_536)).collect()
            }
        };
        AppEvent::ProviderModelsSnapshot {
            provider_id,
            selected_model: String::new(),
            models,
            source: ProviderCatalogSource::Live,
        }
    }
}

fn later(events: Vec<(u64, AppEvent)>) -> impl Iterator<Item = (u64, News)> {
    events
        .into_iter()
        .map(|(pause, event)| (pause, News::Event(Box::new(event))))
}

fn question(id: Uuid, run_id: RunId, command: &str) -> ApprovalRequest {
    ApprovalRequest {
        id,
        run_id,
        tool_id: "execute_shell".into(),
        action: "Execute explicit shell command".into(),
        target: format!("{command}\ncwd workspace root; timeout 120000 ms; environment none"),
        binding: Sha256Digest(String::new()),
        reason: "Argentum requested permission to execute explicit shell command.".into(),
        capabilities: vec![Capability::ExecuteShell],
        scope: ApprovalScope::Once,
        expires_at: None,
    }
}

fn git(paths: Vec<String>, branch: &str) -> AppEvent {
    let file = |path: String| GitFileStatus {
        status: if path.contains("tests") { "?" } else { "M" }.into(),
        path,
    };
    AppEvent::GitStatusLoaded(GitStatusSnapshot {
        state: GitViewState::Ready,
        message: String::new(),
        branch: branch.into(),
        files: paths.into_iter().map(file).collect(),
        truncated: false,
    })
}
