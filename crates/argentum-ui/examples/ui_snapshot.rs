// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Renders every shell state to a PNG with the software renderer, with no window
//! and no host. This is a visual QA tool. The fixture data below exists only here
//! and never reaches the product.
//!
//! ```text
//! cargo run -p argentum-ui --example ui_snapshot -- OUT_DIR [SCENE_FILTER]
//! ```

use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::rc::Rc;

use argentum_domain::{
    BrowserBlock, BrowserBlockKind, BrowserPage, BrowserPageState, GitDiffSnapshot, GitFileStatus,
    GitStatusSnapshot, GitViewState, HarnessCapabilityKind, HarnessCapabilityState,
    HarnessExecutionPolicy, HarnessReadiness, ProviderUsageRow, SurfaceId, UiPreferences,
};
use argentum_harness::{HarnessFacts, HarnessRegistry};
use argentum_ui::{workbench, App, UiHandle};
use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
use slint::platform::{Platform, WindowAdapter};
use slint::{ComponentHandle, Model, ModelRc, PhysicalSize, SharedString, VecModel};

struct Headless(Rc<MinimalSoftwareWindow>);

impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

const REPLY: &str = "I found the problem. The session store opens a new transaction per row, so a large import holds the write lock for **minutes**.\n\n## What I changed\n\n1. Batched the inserts in `import_sessions`.\n2. Added a `busy_timeout` so readers wait instead of failing.\n3. Kept the public API the same.\n\n```rust\nlet tx = connection.transaction()?;\nfor row in rows {\n    insert_session(&tx, &row)?;\n}\ntx.commit()?;\n```\n\n> The existing tests pass, and the import went from 94 s to 2.1 s on the sample file.\n\n| Step | Before | After |\n| --- | --- | --- |\n| Import | 94 s | 2.1 s |\n| Lookup | 3 ms | 3 ms |\n\nCompared with the other options:\n\n| Option | Where it runs | Needs approval | Notes |\n| :--- | :---: | ---: | --- |\n| `read_file` | Workspace | No | Reads only files inside the resolved workspace and never follows links out of it. |\n| `write_file` | Workspace | Yes | Shows the diff before anything is written to disk. |\n| `shell` | Your machine | Yes | Each command is approved once, for the session, or never. |\n\nSee the [SQLite docs](https://sqlite.org/lang_transaction.html) for why this matters.";

const DIFF: &str = "diff --git a/src/store.rs b/src/store.rs\n--- a/src/store.rs\n+++ b/src/store.rs\n@@ -41,7 +41,9 @@ pub fn import_sessions(rows: &[Row]) -> Result<()> {\n     let connection = open()?;\n-    for row in rows {\n-        insert_session(&connection, row)?;\n+    let tx = connection.transaction()?;\n+    for row in rows {\n+        insert_session(&tx, row)?;\n     }\n+    tx.commit()?;\n     Ok(())\n }\n";

/// A reply whose table has a column of sentences, as models often write.
const LONG_NOTES_TABLE: &str = "| Language | Year | Typing | Notes |
| --- | --- | --- | --- |
| Python | 1991 | Dynamic | Designed around readability, so it uses indentation instead of braces. Its standard library and package ecosystem are the real reason it dominates data work, though the global interpreter lock limits threads. |
| Rust | 2015 | Static | Memory safety without a garbage collector, checked at compile time. The borrow checker takes time to learn, and compile times are long, but whole classes of bugs disappear. |
| Go | 2009 | Static | Small language with fast builds and simple concurrency through goroutines. Generics arrived late, in 1.18, and error handling stays verbose. |";

fn computer_use_approval(ui: &UiHandle) {
    ui.window().set_approval_open(true);
    ui.window().set_approval_action("Use an application".into());
    let mut target = "window \"Untitled - Notepad\"".to_owned();
    for index in 1..=14 {
        target.push_str(&format!("\nset edit \"Field {index}\": \"Value {index}\""));
    }
    ui.window().set_approval_target(target.into());
    ui.window().set_approval_reason("Computer use starts here for the first time. Argentum can read the text in your open windows, and what it reads goes to the model you chose. Where an application draws its text itself, a picture of that window is read on this computer and not sent. Argentum can also press controls, click and type in your applications, with your rights. It does not use password fields, terminals, password managers, administrator windows or its own window. After this, it looks at windows without asking. Pressing, clicking or typing still asks, unless you use Full Access with approvals off. You can turn computer use off in the capabilities at any time.\n\nArgentum requested permission to use an application. The window is \"Untitled - Notepad\" (Notepad.exe).".into());
}

fn conversation(ui: &UiHandle) {
    conversation_with(ui, REPLY);
}

fn conversation_with(ui: &UiHandle, reply: &str) {
    conversation_full(
        ui,
        reply,
        "The trace shows one fsync per row, which points at autocommit.",
    );
}

fn conversation_full(ui: &UiHandle, reply: &str, reasoning: &str) {
    conversation_with_tools(ui, reply, reasoning, &[]);
}

/// What the running turn in the pictures has written so far.
const ANSWER: &str =
    "All store tests pass now. The one failure was a test that counted transactions.";

/// A finished reply whose tool calls ran with these ids, tools and lines.
/// A turn that is still running: a finished step, then one the agent thinks in.
fn live_turn(ui: &UiHandle, answering: bool) {
    use argentum_ui::{markdown_blocks_for_tools as paragraph, ReplyStepView};
    conversation(ui);
    let window = ui.window();
    window.set_active_run_id("run-1".into());
    window.set_running(true);
    window.set_run_state("Running".into());
    window.set_user_prompt("Now run the tests and fix what fails.".into());
    let app = window.global::<App>();
    app.set_live_status(if answering { "Writing" } else { "Thinking" }.into());
    app.set_live_additions(12);
    app.set_live_removals(3);
    app.set_live_segments(ModelRc::new(VecModel::from(vec![
        ReplyStepView {
            reasoning: "The import tests cover the batch path. Run those first.".into(),
            title: "Thought for 4s".into(),
            blocks: paragraph("I will run the store tests first."),
            tools: "Ran `cargo test -p argentum-store --token=***`\nRead src/import.rs".into(),
            tools_title: "Read a file, ran a command".into(),
            tools_running: false,
        },
        ReplyStepView {
            reasoning: "One test still expects a transaction per row. The new batch size makes it write 500 rows at a time, so the count in the test is out of date and not the code.".into(),
            title: if answering { "Thought for 6s" } else { "Thinking" }.into(),
            blocks: if answering {
                paragraph(ANSWER)
            } else {
                ModelRc::default()
            },
            ..Default::default()
        },
    ])));
    if answering {
        app.set_live_final(paragraph(ANSWER));
    }
}

fn conversation_with_tools(
    ui: &UiHandle,
    reply: &str,
    reasoning: &str,
    tools: &[(uuid::Uuid, &str, &str)],
) {
    use argentum_domain::{
        ConversationMessage, ConversationMessageStatus, ConversationRole, ModelUsage,
    };
    let id = argentum_domain::now();
    let user = ConversationMessage {
        id: uuid::Uuid::new_v4(),
        project_id: uuid::Uuid::new_v4(),
        session_id: uuid::Uuid::new_v4(),
        run_id: uuid::Uuid::new_v4(),
        role: ConversationRole::User,
        status: ConversationMessageStatus::Complete,
        created_at: id,
        text: "Imports of large session files take over a minute. Can you find out why and fix it?"
            .into(),
        reasoning: String::new(),
        usage: None,
        profile_id: String::new(),
        model: String::new(),
    };
    let assistant = ConversationMessage {
        role: ConversationRole::Assistant,
        text: reply.into(),
        reasoning: reasoning.into(),
        usage: Some(ModelUsage {
            input_tokens: 41_200,
            output_tokens: 610,
            total_tokens: 41_810,
            context_window_tokens: Some(200_000),
            reasoning_tokens: None,
            cached_input_tokens: None,
            turn_total: None,
        }),
        profile_id: "lm-studio".into(),
        model: "qwen3-coder-next".into(),
        created_at: id + time::Duration::seconds(125),
        ..user.clone()
    };
    let traces = tools
        .iter()
        .map(|(id, tool, line)| argentum_domain::ToolTrace {
            id: *id,
            run_id: assistant.run_id,
            tool_id: (*tool).into(),
            summary: (*line).into(),
            result: argentum_domain::ToolResultState::Succeeded,
            duration_ms: None,
            within: None,
        })
        .collect::<Vec<_>>();
    let window = ui.window();
    window.set_conversation_messages(argentum_ui::conversation_message_model_with_traces(
        &[user, assistant],
        &traces,
    ));
    window.set_session_title("Slow session import".into());
    window.set_usage_reported(true);
    window.set_usage_total_tokens(41_810);
    window.global::<App>().set_usage_total_label("41.8k".into());
    window
        .global::<App>()
        .set_context_window_label("200k".into());
    window
        .global::<App>()
        .set_session_tokens_label("83.6k".into());
    window.set_context_window_reported(true);
    window.set_context_window_tokens(200_000);
}

fn base(ui: &UiHandle) {
    let window = ui.window();
    // Files attached in an earlier scene must not carry over.
    argentum_ui::set_pending_files(window, Vec::new());
    window.set_update_current("0.1.0".into());
    window.set_project_name(workbench::display_project_name("argentum").into());
    window.set_workspace_label("C:\\Projects\\argentum".into());
    window.set_provider_id("lm-studio".into());
    window.set_provider_label("LM Studio".into());
    window.set_provider_kind("lm-studio".into());
    window.set_provider_kind_label("Local".into());
    window.set_provider_endpoint("http://127.0.0.1:1234/v1/".into());
    window.set_provider_model("qwen3-coder-next".into());
    window.set_provider_draft_label("LM Studio".into());
    window.set_provider_draft_endpoint("http://127.0.0.1:1234/v1/".into());
    window.set_provider_draft_model("qwen3-coder-next".into());
    window.set_execution_profile_label("Confirm Before Changes".into());
    window.set_provider_profiles(ModelRc::new(VecModel::from(vec![
        argentum_ui::ProviderProfileView {
            id: "lm-studio".into(),
            label: "LM Studio".into(),
            kind: "lm-studio".into(),
            kind_label: "Local".into(),
            endpoint: "http://127.0.0.1:1234/v1/".into(),
            model: "qwen3-coder-next".into(),
            selected: true,
            credential_configured: false,
            credential_supported: false,
        },
        argentum_ui::ProviderProfileView {
            id: "deepseek".into(),
            label: "DeepSeek".into(),
            kind: "openai-compatible".into(),
            kind_label: "OpenAI-compatible".into(),
            endpoint: "https://api.deepseek.com/v1/".into(),
            model: "deepseek-v4-flash".into(),
            selected: false,
            credential_configured: true,
            credential_supported: true,
        },
    ])));
    window.set_provider_models(ModelRc::new(VecModel::from(vec![
        argentum_ui::ProviderModelView {
            id: "qwen3-coder-next".into(),
            label: "qwen3-coder-next".into(),
            context_window_tokens: 200_000,
            context_window_label: "200k".into(),
            context_window_reported: true,
            selected: true,
            thinking_levels: Default::default(),
            build: Default::default(),
            free: false,
            lacks_tools: false,
            heading: Default::default(),
        },
        argentum_ui::ProviderModelView {
            id: "gemma-4-large".into(),
            label: "gemma-4-large".into(),
            context_window_tokens: 0,
            context_window_label: Default::default(),
            context_window_reported: false,
            selected: false,
            thinking_levels: Default::default(),
            build: Default::default(),
            free: false,
            lacks_tools: false,
            heading: Default::default(),
        },
    ])));
    window.set_session_items(ModelRc::new(VecModel::from(
        [
            ("Slow session import", true, "working", 3),
            ("Add retry to the provider probe", false, "waiting", 1),
            ("Write release notes for 0.1, with every change since the first preview and the known limits", false, "unread", 12),
            ("Why does clippy flag this?", false, "", 0),
        ]
        .map(|(title, active, status, files)| argentum_ui::SessionItemView {
            id: title.into(),
            title: title.into(),
            detail: "".into(),
            active,
            archived: false,
            pinned: false,
            status: status.into(),
            files_changed: files,
        })
        .to_vec(),
    )));
    workbench::apply_preferences(
        window,
        &UiPreferences {
            first_run_complete: true,
            ..UiPreferences::default()
        },
    );
}

fn learning() -> argentum_domain::learning::LearningState {
    use argentum_domain::learning::*;
    let mut state = LearningState::default();
    let correction = "Check the CI configuration before guessing which tests to run";
    state
        .add_case(LearningCase {
            id: 0,
            correction: correction.into(),
            repository: "argentum".into(),
            expected: vec!["cargo test --workspace --locked".into()],
            files: Vec::new(),
            created_at: 0,
        })
        .expect("case");
    state
        .add_revision(
            "Open the CI configuration first. Name the commands it runs on a pull request, exactly as written there.",
            true,
            vec!["argentum".into()],
            0,
        )
        .expect("revision");
    state.revisions[0].comparison = Some(Comparison {
        model: "qwen4".into(),
        baseline: None,
        results: ["argentum", "example-rust", "example-node", "example-python"]
            .into_iter()
            .map(|repository| CaseResult {
                case_id: 1,
                correction: correction.into(),
                repository: repository.into(),
                unseen: repository != "argentum",
                before: repository == "example-rust",
                after: true,
            })
            .collect(),
        before_cost: LearningCost {
            requests: 6,
            input_tokens: 3_120,
            output_tokens: 240,
        },
        after_cost: LearningCost {
            requests: 9,
            input_tokens: 5_480,
            output_tokens: 310,
        },
        created_at: 0,
    });
    state
}

/// The Installed tab with replies read aloud and the list of voices open.
fn voice_choices(ui: &UiHandle) {
    let registry = HarnessRegistry::built_in().expect("registry");
    let mut snapshot = registry.snapshot(
        &argentum_domain::LayoutProfile::default(),
        &HarnessExecutionPolicy::default(),
        &HarnessFacts::default(),
    );
    for capability in &mut snapshot.capabilities {
        capability.enabled |= capability.id == argentum_domain::modules::READ_ALOUD_CAPABILITY;
    }
    ui.apply_event(&argentum_domain::AppEvent::HarnessSnapshotLoaded(snapshot));
    ui.window().set_settings_open(true);
    ui.window().set_settings_section("modules".into());
    let app = ui.window().global::<App>();
    app.set_modules_tab("installed".into());
    let names = [
        "Microsoft David - English (United States)",
        "Microsoft Hazel - English (Great Britain)",
        "Microsoft Zira - English (United States)",
    ];
    app.set_voice_names(slint::ModelRc::new(slint::VecModel::from_iter(
        names.map(slint::SharedString::from),
    )));
    app.set_voice_name(names[2].into());
    app.set_voice_speed(2);
    app.set_voice_every_reply(true);
}

fn modules(ui: &UiHandle, profile: &str) {
    let registry = HarnessRegistry::built_in().expect("registry");
    let layout = registry
        .apply_profile(&argentum_domain::LayoutProfile::default(), profile)
        .expect("profile");
    let snapshot = registry.snapshot(
        &layout,
        &HarnessExecutionPolicy::default(),
        &HarnessFacts::default(),
    );
    ui.apply_event(&argentum_domain::AppEvent::HarnessSnapshotLoaded(snapshot));
    ui.window().set_active_inspector("".into());
    ui.window().set_inspector_collapsed(true);
}

fn goal(
    ui: &UiHandle,
    lifecycle: argentum_domain::GoalLifecycle,
    tokens_used: u64,
    token_budget: Option<u64>,
) {
    let now = argentum_domain::now();
    let session_id = uuid::Uuid::new_v4();
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    ui.apply_event(&argentum_domain::AppEvent::GoalSnapshotLoaded {
        session_id,
        goal: Some(Box::new(argentum_domain::Goal {
            id: uuid::Uuid::new_v4(),
            project_id: uuid::Uuid::new_v4(),
            session_id,
            objective: "Make large session imports finish in under five seconds".into(),
            lifecycle,
            token_budget,
            tool_budget: None,
            time_budget_seconds: None,
            tokens_used,
            tools_used: 4,
            iteration: 3,
            next_action: "Run the next task".into(),
            verification_history: Vec::new(),
            created_at: now,
            updated_at: now,
            accounting: Some(argentum_domain::goal_accounting::GoalAccounting::new(false)),
            definition_revision: uuid::Uuid::new_v4(),
            acceptance: None,
            owner_attestation: None,
            completion: None,
            completion_report: None,
        })),
    });
}

fn open_panel(ui: &UiHandle, surface: SurfaceId) {
    ui.window().set_active_inspector(surface.id().into());
    ui.window().set_inspector_collapsed(false);
}

fn git(ui: &UiHandle) {
    ui.apply_event(&argentum_domain::AppEvent::GitStatusLoaded(
        GitStatusSnapshot {
            state: GitViewState::Ready,
            message: String::new(),
            branch: "fix/import-batching".into(),
            files: [
                ("src/store.rs", "M"),
                ("src/import.rs", "M"),
                ("tests/import.rs", "A"),
                ("notes.txt", "?"),
            ]
            .map(|(path, status)| GitFileStatus {
                path: path.into(),
                status: status.into(),
            })
            .to_vec(),
            truncated: false,
        },
    ));
    ui.window().set_git_selected("src/store.rs".into());
    let files = ui.window().get_git_files();
    let rows = (0..files.row_count())
        .filter_map(|index| files.row_data(index))
        .map(|mut file| {
            file.selected = file.path == "src/store.rs";
            file
        })
        .collect::<Vec<_>>();
    ui.window()
        .set_git_files(ModelRc::new(VecModel::from(rows)));
    ui.apply_event(&argentum_domain::AppEvent::GitDiffLoaded(GitDiffSnapshot {
        state: GitViewState::Ready,
        message: String::new(),
        path: "src/store.rs".into(),
        diff: DIFF.into(),
        truncated: false,
    }));
}

fn browser(ui: &UiHandle) {
    let block = |kind, text: &str, markdown: &str| BrowserBlock {
        kind,
        text: text.into(),
        markdown: markdown.into(),
    };
    ui.apply_event(&argentum_domain::AppEvent::BrowserPageLoaded(BrowserPage {
        state: BrowserPageState::Ready,
        message: String::new(),
        asked: "https://sqlite.org/lang_transaction.html".into(),
        url: "https://sqlite.org/lang_transaction.html".into(),
        title: "Transaction".into(),
        blocks: vec![
            block(BrowserBlockKind::Heading2, "Transactions", "Transactions"),
            block(BrowserBlockKind::Paragraph, "No reads or writes occur except within a transaction. Any command that accesses the database will automatically start a transaction if one is not already in effect.", "No reads or writes occur except within a transaction\\. Any command that accesses the database will automatically start a transaction if one is not already in effect\\."),
            block(BrowserBlockKind::ListItem, "DEFERRED means no lock until first use", "**DEFERRED** means no lock until first use"),
            block(BrowserBlockKind::ListItem, "IMMEDIATE starts a write transaction", "**IMMEDIATE** starts a write transaction"),
            block(BrowserBlockKind::Code, "BEGIN IMMEDIATE;\nINSERT INTO t VALUES (1);\nCOMMIT;", ""),
        ],
        truncated: false,
    }));
}

fn usage(ui: &UiHandle) {
    ui.apply_event(&argentum_domain::AppEvent::ProviderUsageLoaded {
        daily: Vec::new(),
        projects: Vec::new(),
        rows: vec![
            ProviderUsageRow {
                profile_id: "lm-studio".into(),
                turns: 84,
                input_tokens: 1_240_000,
                output_tokens: 96_000,
                total_tokens: 1_336_000,
                compaction_tokens: 0,
                month_tokens: 41_800,
                monthly_limit: Some(50_000),
                rate_limits: None,
            },
            ProviderUsageRow {
                profile_id: "deepseek".into(),
                turns: 12,
                input_tokens: 210_000,
                output_tokens: 18_400,
                total_tokens: 228_400,
                compaction_tokens: 0,
                month_tokens: 2_100,
                monthly_limit: None,
                rate_limits: Some(argentum_domain::ProviderRateLimits {
                    requests: Some(argentum_domain::RateLimitWindow {
                        limit: Some(500),
                        remaining: Some(497),
                        resets_at_unix_seconds: Some(unix_now() + 42),
                    }),
                    tokens: Some(argentum_domain::RateLimitWindow {
                        limit: Some(1_000_000),
                        remaining: Some(958_400),
                        resets_at_unix_seconds: Some(unix_now() + 185),
                    }),
                    observed_at_unix_seconds: unix_now() - 20,
                }),
            },
        ],
    });
}

/// A session with replies from two models, a price for one of them, and the
/// latest request's accounting, so the meter knows where compaction starts.
fn session_usage(ui: &UiHandle) {
    use argentum_domain::usage_settings::{ModelPrice, StatusBarItem, UsageSettings};
    use argentum_domain::{
        AppEvent, ConversationMessage, ConversationMessageStatus, ConversationRole,
        ConversationSnapshot, ModelUsage, UsageTotal,
    };
    let project_id = uuid::Uuid::new_v4();
    let session_id = uuid::Uuid::new_v4();
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    let created_at = argentum_domain::now();
    let message = |role, text: &str, model: &str, usage: Option<ModelUsage>| ConversationMessage {
        id: uuid::Uuid::new_v4(),
        project_id,
        session_id,
        run_id: uuid::Uuid::new_v4(),
        role,
        text: text.into(),
        reasoning: String::new(),
        usage,
        profile_id: "deepseek".into(),
        model: model.into(),
        status: ConversationMessageStatus::Complete,
        created_at,
    };
    let usage = |input: u64, cached: u64, output: u64, requests: u32| ModelUsage {
        input_tokens: input / u64::from(requests),
        output_tokens: output / u64::from(requests),
        total_tokens: (input + output) / u64::from(requests),
        reasoning_tokens: None,
        cached_input_tokens: Some(cached / u64::from(requests)),
        context_window_tokens: Some(1_000_000),
        turn_total: Some(UsageTotal {
            requests,
            input_tokens: input,
            cached_input_tokens: cached,
            output_tokens: output,
        }),
    };
    let messages = vec![
        message(
            ConversationRole::User,
            "Imports of large session files take over a minute. Can you find out why and fix it?",
            "",
            None,
        ),
        message(
            ConversationRole::Assistant,
            REPLY,
            "deepseek-v4-pro",
            Some(usage(612_000, 498_000, 9_800, 14)),
        ),
        message(ConversationRole::User, "Now run the tests.", "", None),
        message(
            ConversationRole::Assistant,
            "All 412 tests pass.",
            "deepseek-flash",
            Some(usage(96_000, 71_000, 1_200, 3)),
        ),
    ];
    // The store counts these over the whole session. Here the session is
    // just these replies.
    let mut usage_totals =
        std::collections::BTreeMap::<String, argentum_domain::SessionModelUsage>::new();
    for reply in &messages {
        if let Some(reply_usage) = &reply.usage {
            usage_totals
                .entry(reply.model.clone())
                .or_insert_with(|| argentum_domain::SessionModelUsage {
                    model: reply.model.clone(),
                    ..Default::default()
                })
                .add_reply(reply_usage);
        }
    }
    ui.apply_event(&AppEvent::ConversationSnapshotLoaded(
        ConversationSnapshot {
            left_out: Vec::new(),
            plan: None,
            taken_back: None,
            recap: None,
            undos: Vec::new(),
            continues: None,
            compactions: Vec::new(),
            project_id,
            session_id,
            tool_traces: Vec::new(),
            steering: Vec::new(),
            attachments: Vec::new(),
            usage_totals: usage_totals.into_values().collect(),
            has_older: false,
            messages,
        },
    ));
    let mut settings = UsageSettings {
        status_bar: StatusBarItem::ALL.to_vec(),
        ..UsageSettings::default()
    };
    settings.set_price(
        "deepseek-v4-pro",
        Some(ModelPrice {
            model: "deepseek-v4-pro".into(),
            input: 435_000,
            cached_input: Some(36_000),
            output: 870_000,
        }),
    );
    ui.apply_event(&AppEvent::UsageSettingsLoaded { settings });
    let mut accounting = argentum_domain::context_budget::RequestAccounting {
        method: "estimate".into(),
        capacity_source: String::new(),
        budget_revision: uuid::Uuid::new_v4(),
        profile_id: "deepseek".into(),
        model: "deepseek-flash".into(),
        provider_endpoint: "https://api.deepseek.com/".into(),
        provider_kind: argentum_domain::ProviderKind::OpenAiCompatible,
        accounted_input: 33_400,
        serialized_message_bytes: 0,
        message_components: std::collections::BTreeMap::new(),
        serialized_catalog_bytes: 0,
        serialized_envelope_bytes: 0,
        output_reserve: 32_768,
        uncertainty_allowance: 4_096,
        usable_context: 1_000_000,
        separate_input_limit: None,
        maximum_output: 32_768,
        bundled_model_context_limit: None,
        profile_catalog_context_limit: None,
        profile_catalog_source: None,
        fits: true,
    };
    accounting.fits = true;
    ui.apply_event(&AppEvent::ContextRequestAccounted {
        session_id,
        run_id: uuid::Uuid::new_v4(),
        request_id: uuid::Uuid::new_v4(),
        purpose: "main_generation".into(),
        accounting,
    });
    ui.window().set_provider_id("deepseek".into());
    ui.window().set_provider_label("DeepSeek".into());
    ui.window().set_provider_model("deepseek-flash".into());
    ui.window().global::<App>().set_thinking_available(true);
    ui.window()
        .global::<App>()
        .set_status_limits_label("Requests 497 of 500 left".into());
}

/// The selected provider profile on its official host, so the usage heading
/// can name the provider.
fn selected_profile(ui: &UiHandle, id: &str, label: &str, endpoint: &str, model: &str) {
    ui.apply_event(&argentum_domain::AppEvent::ProviderProfilesSnapshot {
        profiles: vec![argentum_domain::ProviderProfile {
            id: id.into(),
            label: label.into(),
            kind: argentum_domain::ProviderKind::OpenAiCompatible,
            endpoint: endpoint.into(),
            model: model.into(),
            selected: true,
        }],
    });
}

/// An OpenCode Go profile selected, with its three allowance windows. With
/// `limited`, the weekly window refuses requests until it resets.
fn go_usage(ui: &UiHandle, limited: bool) {
    selected_profile(
        ui,
        "opencode-go",
        "OpenCode Go",
        "https://opencode.ai/inference/go/openai/v1/",
        "deepseek-v4.1-flash",
    );
    ui.window().set_provider_id("opencode-go".into());
    ui.window().set_provider_label("OpenCode Go".into());
    ui.window().set_provider_model("deepseek-v4.1-flash".into());
    ui.window()
        .global::<App>()
        .set_status_limits_label("".into());
    let window = |kind, percent, limited, resets_in: Option<u64>| {
        let mut window = argentum_domain::UsageWindow::new(kind, percent);
        if kind == argentum_domain::UsageWindowKind::Session {
            window = window.named("5-hour", "5h");
        }
        window.limited = limited;
        window.resets_at_unix_seconds = resets_in.map(|seconds| unix_now() + seconds);
        window
    };
    use argentum_domain::UsageWindowKind::{Monthly, Session as Rolling, Weekly};
    let windows = if limited {
        vec![
            window(Rolling, 62, false, Some(2 * 3600 + 1500)),
            window(Weekly, 100, true, Some(2 * 86_400 + 5 * 3600)),
            window(Monthly, 71, false, Some(14 * 86_400)),
        ]
    } else {
        vec![
            window(Rolling, 18, false, Some(3 * 3600 + 1200)),
            window(Weekly, 74, false, Some(4 * 86_400 + 7200)),
            window(Monthly, 33, false, Some(19 * 86_400)),
        ]
    };
    ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
        profile_id: "opencode-go".into(),
        report: Some(argentum_domain::UsageReport {
            windows,
            balance: None,
        }),
        error: String::new(),
    });
}

/// OpenCode Go selected with the 5-hour, weekly and monthly shares given in
/// percent. A share of 100 is a window that refuses requests. The windows reset
/// in 2h 10m, 4d 3h and 21d.
fn go_rings(ui: &UiHandle, percents: [u8; 3]) {
    selected_profile(
        ui,
        "opencode-go",
        "OpenCode Go",
        "https://opencode.ai/inference/go/openai/v1/",
        "deepseek-v4.1-flash",
    );
    ui.window().set_provider_id("opencode-go".into());
    ui.window().set_provider_label("OpenCode Go".into());
    ui.window().set_provider_model("deepseek-v4.1-flash".into());
    ui.window()
        .global::<App>()
        .set_status_limits_label("".into());
    use argentum_domain::UsageWindowKind::{Monthly, Session as Rolling, Weekly};
    let resets = [
        (Rolling, 2 * 3600 + 600 + 30),
        (Weekly, 4 * 86_400 + 3 * 3600 + 30),
        (Monthly, 21 * 86_400 + 30),
    ];
    let windows = resets
        .into_iter()
        .zip(percents)
        .map(|((kind, seconds), percent)| {
            let mut window = argentum_domain::UsageWindow::new(kind, percent);
            if kind == argentum_domain::UsageWindowKind::Session {
                window = window.named("5-hour", "5h");
            }
            window.limited = percent >= 100;
            window.resets_at_unix_seconds = Some(unix_now() + seconds);
            window
        })
        .collect();
    ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
        profile_id: "opencode-go".into(),
        report: Some(argentum_domain::UsageReport {
            windows,
            balance: None,
        }),
        error: String::new(),
    });
}

/// A conversation with the usage rings on the sidebar foot, or in the status bar
/// when the sidebar is hidden.
fn rings_scene(ui: &UiHandle, percents: [u8; 3], status_bar: bool) {
    modules(ui, "full");
    session_usage(ui);
    go_rings(ui, percents);
    if status_bar {
        ui.window().global::<App>().set_sidebar_open(false);
    }
}
/// DeepSeek selected with an account balance and no allowance windows, as
/// read on the owner's schedule. `openrouter` shows OpenRouter credits instead.
fn balance_rings(ui: &UiHandle, openrouter: bool) {
    let (id, label, model, balance) = if openrouter {
        (
            "openrouter",
            "OpenRouter",
            "deepseek/deepseek-v4-pro",
            argentum_domain::AccountBalance {
                remaining: "22.25 USD".into(),
                detail: "3.25 of 25.50 USD in credits used".into(),
                short: "$22.25".into(),
                lines: vec![
                    "Credits: $25.50".into(),
                    "Used: $3.25".into(),
                    "Remaining: $22.25".into(),
                ],
            },
        )
    } else {
        (
            "deepseek",
            "DeepSeek",
            "deepseek-v4-pro",
            argentum_domain::AccountBalance {
                remaining: "12.40 USD".into(),
                detail: String::new(),
                short: "$12.40".into(),
                lines: vec![
                    "Total: $12.40".into(),
                    "Granted: $2.40".into(),
                    "Topped up: $10.00".into(),
                ],
            },
        )
    };
    ui.window().set_provider_id(id.into());
    ui.window().set_provider_label(label.into());
    ui.window().set_provider_model(model.into());
    ui.window()
        .global::<App>()
        .set_status_limits_label("".into());
    ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
        profile_id: id.into(),
        report: Some(argentum_domain::UsageReport {
            windows: Vec::new(),
            balance: Some(balance),
        }),
        error: String::new(),
    });
}

/// A conversation with a balance and no windows on the sidebar foot, or in the
/// status bar when the sidebar is hidden.
fn balance_scene(ui: &UiHandle, openrouter: bool, status_bar: bool) {
    modules(ui, "full");
    session_usage(ui);
    balance_rings(ui, openrouter);
    if status_bar {
        ui.window().global::<App>().set_sidebar_open(false);
    }
}

/// Moonshot selected with a balance and no windows, as its balance endpoint
/// reports it.
fn moonshot_rings(ui: &UiHandle) {
    ui.window().set_provider_id("moonshot".into());
    ui.window().set_provider_label("Moonshot".into());
    ui.window().set_provider_model("kimi-k2".into());
    ui.window()
        .global::<App>()
        .set_status_limits_label("".into());
    ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
        profile_id: "moonshot".into(),
        report: Some(argentum_domain::UsageReport {
            windows: Vec::new(),
            balance: Some(argentum_domain::AccountBalance {
                remaining: "49.58 USD".into(),
                detail: String::new(),
                short: "$49.58".into(),
                lines: vec![
                    "Available: $49.58".into(),
                    "Cash: $46.58".into(),
                    "Voucher: $3.00".into(),
                ],
            }),
        }),
        error: String::new(),
    });
}

/// Vercel AI Gateway selected with a balance and a token pass window.
fn vercel_rings(ui: &UiHandle) {
    selected_profile(
        ui,
        "vercel-gateway",
        "Vercel AI Gateway",
        "https://ai-gateway.vercel.sh/v1/",
        "anthropic/claude-sonnet-4.6",
    );
    ui.window().set_provider_id("vercel-gateway".into());
    ui.window().set_provider_label("Vercel AI Gateway".into());
    ui.window()
        .set_provider_model("anthropic/claude-sonnet-4.6".into());
    ui.window()
        .global::<App>()
        .set_status_limits_label("".into());
    let mut pass = argentum_domain::UsageWindow::new(argentum_domain::UsageWindowKind::Other, 38)
        .named("Token pass", "Pass");
    pass.resets_at_unix_seconds = Some(unix_now() + 12 * 86_400 + 3600);
    ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
        profile_id: "vercel-gateway".into(),
        report: Some(argentum_domain::UsageReport {
            windows: vec![pass],
            balance: Some(argentum_domain::AccountBalance {
                remaining: "18.20 USD".into(),
                detail: String::new(),
                short: "$18.20".into(),
                lines: vec![
                    "Balance: $18.20".into(),
                    "Used: $6.80".into(),
                    "Token pass left: 6.2M of 10M".into(),
                ],
            }),
        }),
        error: String::new(),
    });
}

/// The usage settings the scenes use: every status bar item, and the given
/// custom sources.
fn usage_sources_saved(ui: &UiHandle, sources: &[(&str, &str, &str)]) {
    use argentum_domain::usage_settings::{StatusBarItem, UsageSettings, UsageSourceConfig};
    let settings = UsageSettings {
        status_bar: StatusBarItem::ALL.to_vec(),
        sources: sources
            .iter()
            .map(|(id, label, url)| UsageSourceConfig {
                id: (*id).into(),
                label: (*label).into(),
                url: (*url).into(),
            })
            .collect(),
        ..UsageSettings::default()
    };
    ui.apply_event(&argentum_domain::AppEvent::UsageSettingsLoaded { settings });
}

/// A custom usage source called "Team gateway" with a session, a weekly and a
/// monthly window and a balance, and a second one that could not be read.
fn custom_source(ui: &UiHandle, mode: u8) {
    use argentum_domain::usage_settings::UsageSourceReading;
    use argentum_domain::{AccountBalance, UsageReport, UsageWindow, UsageWindowKind};
    let mut sources = vec![("usage-1", "Team gateway", "https://usage.example.com/v1/me")];
    if mode > 0 {
        sources.push(("usage-2", "Lab proxy", "http://127.0.0.1:8088/usage"));
    }
    usage_sources_saved(ui, &sources);
    let window = |kind, percent, label: &str, resets_in: u64| {
        let mut window = UsageWindow::new(kind, percent);
        window.label = label.into();
        window.resets_at_unix_seconds = Some(unix_now() + resets_in);
        window
    };
    let mut readings = vec![UsageSourceReading {
        id: "usage-1".into(),
        label: "Team gateway".into(),
        report: Some(UsageReport {
            windows: vec![
                window(UsageWindowKind::Session, 22, "", 2 * 3600 + 1500),
                window(UsageWindowKind::Weekly, 64, "", 3 * 86_400 + 7200),
                window(UsageWindowKind::Monthly, 87, "Team monthly", 19 * 86_400),
            ],
            balance: Some(AccountBalance {
                remaining: "340.00 USD".into(),
                detail: String::new(),
                short: "$340.00".into(),
                lines: vec!["Balance: $340.00".into(), "Seats: 12".into()],
            }),
        }),
        error: String::new(),
    }];
    if mode == 1 {
        readings.push(UsageSourceReading {
            id: "usage-2".into(),
            label: "Lab proxy".into(),
            report: None,
            error: "timed out".into(),
        });
    }
    if mode == 2 {
        readings.push(UsageSourceReading {
            id: "usage-2".into(),
            label: "Lab proxy".into(),
            report: Some(UsageReport {
                windows: vec![window(UsageWindowKind::Weekly, 41, "", 5 * 86_400)],
                balance: None,
            }),
            error: String::new(),
        });
    }
    ui.apply_event(&argentum_domain::AppEvent::UsageSourcesLoaded { readings });
}

/// A conversation with the usage rings of Moonshot, Vercel or a custom source.
fn source_scene(ui: &UiHandle, which: &str, status_bar: bool) {
    modules(ui, "full");
    session_usage(ui);
    match which {
        "moonshot" => moonshot_rings(ui),
        "vercel" => vercel_rings(ui),
        "custom-both" => custom_source(ui, 2),
        _ => custom_source(ui, 0),
    }
    if status_bar {
        ui.window().global::<App>().set_sidebar_open(false);
    }
}

/// OpenCode Go selected, with custom usage sources after its three windows.
fn go_with_sources(ui: &UiHandle, mode: u8, status_bar: bool) {
    modules(ui, "full");
    session_usage(ui);
    go_rings(ui, [18, 74, 33]);
    custom_source(ui, mode);
    if status_bar {
        ui.window().global::<App>().set_sidebar_open(false);
    }
}

/// Settings, Usage page, with the saved sources and a form that is empty or
/// filled (the key is masked by the field).
fn source_form(ui: &UiHandle, filled: bool) {
    ui.window().set_settings_open(true);
    ui.window().set_settings_section("usage".into());
    usage_sources_saved(
        ui,
        &[("usage-1", "Team gateway", "https://usage.example.com/v1/me")],
    );
    if filled {
        let app = ui.window().global::<App>();
        app.set_usage_source_name("Lab proxy".into());
        app.set_usage_source_url("https://usage.lab.example.net/api/usage".into());
        app.set_usage_source_key("lab-key-not-a-real-secret".into());
    }
}

/// The form with a mistake the checks refuse.
fn source_form_error(ui: &UiHandle) {
    source_form(ui, true);
    let app = ui.window().global::<App>();
    app.set_usage_source_url("http://usage.lab.example.net/api/usage".into());
    app.set_usage_source_error("Use an https address. Plain http works only for localhost.".into());
}

/// A run stopped at the provider's request limit, with a known reset.
fn limit_stop(ui: &UiHandle, waiting: bool) {
    let session_id = uuid::Uuid::new_v4();
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    ui.window().set_provider_id("deepseek".into());
    ui.window().set_provider_label("DeepSeek".into());
    ui.window().set_provider_model("deepseek-v4-pro".into());
    ui.apply_event(&argentum_domain::AppEvent::ProviderLimitReached {
        session_id,
        run_id: uuid::Uuid::new_v4(),
        profile_id: "deepseek".into(),
        window: "requests".into(),
        resets_at_unix_seconds: Some(unix_now() + 260),
    });
    if waiting {
        ui.window().global::<App>().invoke_limit_wait();
    }
}
type PickerFixture = (
    &'static str,
    &'static str,
    &'static str,
    Vec<(
        &'static str,
        &'static str,
        Vec<argentum_domain::ThinkingMode>,
    )>,
);

/// The model picker open in a session: this session uses another model, and
/// the thinking levels are those of the model in use. `local` shows the local
/// runtime with its hardware presets instead.
fn model_picker(ui: &UiHandle, local: bool) {
    use argentum_domain::{AppEvent, ProviderCatalogSource, ProviderModel, ThinkingMode};
    let session_id = uuid::Uuid::new_v4();
    let window = ui.window();
    window.set_active_session_id(session_id.to_string().into());
    let (provider, label, endpoint, models): PickerFixture = if local {
        (
            "llama-cpp",
            "Local model",
            "http://127.0.0.1:8080/v1/",
            vec![("qwen3-coder-30b", "Qwen3 Coder 30B", Vec::new())],
        )
    } else {
        use ThinkingMode::{High, Low, Max, Medium};
        (
            "openai",
            "OpenAI",
            "https://api.openai.com/v1/",
            vec![
                ("gpt-5.6", "GPT-5.6", vec![Low, Medium, High, Max]),
                (
                    "gpt-5.6-terra",
                    "GPT-5.6 Terra",
                    vec![Low, Medium, High, Max],
                ),
                ("gpt-5.6-luna", "GPT-5.6 Luna", vec![Low, Medium, High, Max]),
            ],
        )
    };
    window.set_provider_id(provider.into());
    window.set_provider_label(label.into());
    window.set_provider_endpoint(endpoint.into());
    window.set_provider_model(models[0].0.into());
    window.set_provider_models_pending("list".into());
    window.set_provider_models_provider_id(provider.into());
    ui.apply_event(&AppEvent::ProviderModelsSnapshot {
        provider_id: provider.into(),
        models: models
            .iter()
            .map(|(id, label, levels)| ProviderModel {
                accepts_images: None,
                release_date: None,
                canonical_id: None,
                id: (*id).into(),
                label: (*label).into(),
                context_window_tokens: Some(if local { 32_768 } else { 400_000 }),
                thinking_levels: levels.clone(),
                maximum_output_tokens: None,
                free: None,
                supports_tools: None,
            })
            .collect(),
        selected_model: models[0].0.into(),
        source: ProviderCatalogSource::Live,
    });
    let app = window.global::<App>();
    if local {
        ui.apply_event(&AppEvent::LocalPresetsLoaded {
            presets: vec![
                ("cpu-only".into(), "CPU only".into()),
                ("gpu-8gb".into(), "GPU with 8 GB".into()),
                ("gpu-12-16gb".into(), "GPU with 12 to 16 GB".into()),
                ("gpu-24gb".into(), "GPU with 24 GB or more".into()),
                ("apple-silicon".into(), "Apple silicon".into()),
            ],
            chosen: None,
            suggested: "gpu-12-16gb".into(),
        });
    } else {
        app.set_model_scope_session(true);
        app.set_thinking_mode("medium".into());
        ui.apply_event(&AppEvent::SessionModelChanged {
            session_id,
            profile_id: provider.into(),
            model: Some("gpt-5.6-luna".into()),
        });
    }
    window.set_provider_menu_open(true);
}
/// The model picker on OpenRouter: free models first under their heading,
/// paid ones after, one model that cannot run tools, and the free-model note.
/// `free_only` turns the Free only filter on.
fn model_picker_openrouter(ui: &UiHandle, free_only: bool) {
    use argentum_domain::{AppEvent, ProviderCatalogSource, ProviderModel, ThinkingMode};
    use ThinkingMode::{High, Low, Medium};
    let window = ui.window();
    window.set_active_session_id(uuid::Uuid::new_v4().to_string().into());
    // OpenRouter is the saved, selected profile, so the list highlights it.
    let profile = |id: &str,
                   label: &str,
                   kind: &str,
                   kind_label: &str,
                   endpoint: &str,
                   model: &str,
                   selected: bool,
                   key: bool| {
        argentum_ui::ProviderProfileView {
            id: id.into(),
            label: label.into(),
            kind: kind.into(),
            kind_label: kind_label.into(),
            endpoint: endpoint.into(),
            model: model.into(),
            selected,
            credential_configured: key,
            credential_supported: key,
        }
    };
    window.set_provider_profiles(ModelRc::new(VecModel::from(vec![
        profile(
            "openrouter",
            "OpenRouter",
            "openai-compatible",
            "OpenAI-compatible",
            "https://openrouter.ai/api/v1/",
            "openai/gpt-5.6",
            true,
            true,
        ),
        profile(
            "deepseek",
            "DeepSeek",
            "openai-compatible",
            "OpenAI-compatible",
            "https://api.deepseek.com/v1/",
            "deepseek-v4-flash",
            false,
            true,
        ),
        profile(
            "lm-studio",
            "LM Studio",
            "lm-studio",
            "Local",
            "http://127.0.0.1:1234/v1/",
            "qwen3-coder-next",
            false,
            false,
        ),
    ])));
    window.set_provider_id("openrouter".into());
    window.set_provider_label("OpenRouter".into());
    window.set_provider_endpoint("https://openrouter.ai/api/v1/".into());
    window.set_provider_model("openai/gpt-5.6".into());
    window.set_provider_models_pending("list".into());
    window.set_provider_models_provider_id("openrouter".into());
    let model = |id: &str,
                 label: &str,
                 context: u64,
                 free: Option<bool>,
                 tools: Option<bool>,
                 think: bool| {
        ProviderModel {
            id: id.into(),
            label: label.into(),
            context_window_tokens: Some(context),
            thinking_levels: if think {
                vec![Low, Medium, High]
            } else {
                Vec::new()
            },
            free,
            supports_tools: tools,
            ..ProviderModel::default()
        }
    };
    ui.apply_event(&AppEvent::ProviderModelsSnapshot {
        provider_id: "openrouter".into(),
        models: vec![
            model(
                "openai/gpt-5.6",
                "OpenAI: GPT-5.6",
                400_000,
                Some(false),
                Some(true),
                true,
            ),
            model(
                "qwen/qwen3-coder:free",
                "Qwen: Qwen3 Coder (free)",
                262_144,
                Some(true),
                Some(true),
                false,
            ),
            model(
                "deepseek/deepseek-v4.1-flash:free",
                "DeepSeek: V4.1 Flash (free)",
                131_072,
                Some(true),
                Some(true),
                true,
            ),
            model(
                "vendor/chat-only:free",
                "Vendor: Chat Only (free)",
                32_768,
                Some(true),
                Some(false),
                false,
            ),
            model(
                "openrouter/auto",
                "Auto Router",
                2_000_000,
                None,
                Some(true),
                false,
            ),
        ],
        selected_model: "openai/gpt-5.6".into(),
        source: ProviderCatalogSource::Live,
    });
    let app = window.global::<App>();
    app.set_model_scope_session(false);
    app.set_provider_free_only(free_only);
    window.set_provider_menu_open(true);
}

/// Cleared drafts listed above the composer, ready to bring back.
/// A PNG of a soft diagonal gradient, for picture cards.
fn gradient_png(width: u32, height: u32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.push((40 + x * 180 / width) as u8);
            pixels.push((60 + y * 120 / height) as u8);
            pixels.push((150 + (x + y) * 90 / (width + height)) as u8);
        }
    }
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("png header")
        .write_image_data(&pixels)
        .expect("png data");
    out
}

const SOURCE_FILE: &str = "use std::path::Path;\n\npub fn import_sessions(rows: &[Row]) -> Result<()> {\n    let connection = open()?;\n    let tx = connection.transaction()?;\n    for row in rows {\n        insert_session(&tx, row)?;\n    }\n    tx.commit()?;\n    Ok(())\n}\n\nfn open() -> Result<Connection> {\n    Connection::open(Path::new(\"sessions.db\"))\n}\n";
const REPORT_TEXT: &str = "Quarterly storage report\nImport latency by file size\n\nSmall files finish in under a second. Files above 40 MB spend most of their time waiting on the disk, one commit per row.\n\nRecommendation: batch the inserts in one transaction.";

fn file(
    name: &str,
    bytes: &[u8],
    pdf_text: Option<&str>,
    pdf_pages: Option<u32>,
) -> argentum_domain::attachments::FileAttachment {
    use base64::Engine;
    argentum_domain::attachments::FileAttachment {
        name: name.into(),
        data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        pdf_text: pdf_text.map(str::to_owned),
        pdf_pages,
    }
}

fn sample_files() -> Vec<argentum_domain::attachments::FileAttachment> {
    vec![
        file("error-screenshot.png", &gradient_png(640, 400), None, None),
        file("import.rs", SOURCE_FILE.as_bytes(), None, None),
        file(
            "storage-report.pdf",
            b"%PDF-1.7\n",
            Some(REPORT_TEXT),
            Some(3),
        ),
        file(
            "session-export.zip",
            &[0x50, 0x4B, 3, 4, 0, 0, 0, 0],
            None,
            None,
        ),
    ]
}

/// The composer with one file of each kind attached.
fn composer_with_files(ui: &UiHandle) {
    ui.window().global::<App>().set_file_picker_available(true);
    ui.window().global::<App>().set_images_module_on(true);
    argentum_ui::set_pending_files(ui.window(), sample_files());
    ui.window()
        .set_draft("Why is this import slow? The report and the screenshot are attached.".into());
}

/// The composer right after a paste and a drop: one picture still being
/// prepared, one that failed, and one ready.
fn composer_preparing(ui: &UiHandle) {
    ui.window().global::<App>().set_file_picker_available(true);
    ui.window().global::<App>().set_images_module_on(true);
    let ready = sample_files().into_iter().take(1).collect();
    argentum_ui::set_pending_files(ui.window(), ready);
    argentum_ui::begin_preparing(ui.window(), "pasted-image.png");
    let failed = argentum_ui::begin_preparing(ui.window(), "IMG_2041.HEIC");
    argentum_ui::finish_preparing(
        ui.window(),
        failed,
        Err("HEIC pictures are not supported yet. Save it as JPEG or PNG.".into()),
    );
    ui.window().set_draft("What is in these pictures?".into());
}

/// A sent message with its files, read back from the store as after a restart.
fn sent_with_files(ui: &UiHandle) {
    use argentum_domain::attachments::{describe, MessageAttachment};
    use argentum_domain::{ConversationMessage, ConversationMessageStatus, ConversationRole};
    let project_id = uuid::Uuid::new_v4();
    let session_id = uuid::Uuid::new_v4();
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    let user = ConversationMessage {
        id: uuid::Uuid::new_v4(),
        project_id,
        session_id,
        run_id: uuid::Uuid::new_v4(),
        role: ConversationRole::User,
        status: ConversationMessageStatus::Complete,
        created_at: argentum_domain::now(),
        text: "Why is this import slow? The report and the screenshot are attached.\n\n[attached files: error-screenshot.png, import.rs, storage-report.pdf]".into(),
        reasoning: String::new(),
        usage: None,
        profile_id: String::new(),
        model: String::new(),
    };
    let reply = ConversationMessage {
        id: uuid::Uuid::new_v4(),
        role: ConversationRole::Assistant,
        text: "The report and `import_sessions` agree: every row commits on its own. Wrapping the loop in one transaction removes the per-row fsync.".into(),
        model: "qwen3-coder-next".into(),
        profile_id: "lm-studio".into(),
        created_at: user.created_at + time::Duration::seconds(18),
        ..user.clone()
    };
    let png = gradient_png(640, 400);
    let stored = [
        ("error-screenshot.png", png.clone(), None, None),
        ("import.rs", SOURCE_FILE.as_bytes().to_vec(), None, None),
        (
            "storage-report.pdf",
            b"%PDF-1.7\n".to_vec(),
            Some(REPORT_TEXT.to_owned()),
            Some(3),
        ),
    ];
    let contents = stored
        .iter()
        .map(
            |(name, bytes, text, pages)| argentum_domain::attachments::AttachmentContent {
                meta: describe(name, bytes, text.as_deref(), *pages),
                bytes: bytes.clone(),
                text: text.clone(),
            },
        )
        .collect::<Vec<_>>();
    let attachments = contents
        .iter()
        .enumerate()
        .map(|(ordinal, content)| MessageAttachment {
            message_id: user.id,
            ordinal: ordinal as u32,
            meta: content.meta.clone(),
        })
        .collect();
    ui.set_attachment_loader(move |_, _, ordinal| contents.get(ordinal as usize).cloned());
    ui.apply_event(&argentum_domain::AppEvent::ConversationSnapshotLoaded(
        argentum_domain::ConversationSnapshot {
            left_out: Vec::new(),
            plan: None,
            taken_back: None,
            recap: None,
            undos: Vec::new(),
            continues: None,
            compactions: Vec::new(),
            project_id,
            session_id,
            messages: vec![user, reply],
            tool_traces: Vec::new(),
            steering: Vec::new(),
            attachments,
            usage_totals: Vec::new(),
            has_older: false,
        },
    ));
    ui.window().set_session_title("Slow session import".into());
}

fn cleared_drafts(ui: &UiHandle) {
    let mut drafts = argentum_domain::drafts::ComposerDrafts::default();
    drafts.remember_cleared("Check whether the import still holds the write lock while it parses");
    drafts.remember_cleared("Write a test for the busy_timeout path\nand run it on Windows");
    drafts.remember_cleared("Explain why clippy flags the borrow in insert_session");
    ui.apply_event(&argentum_domain::AppEvent::DraftsLoaded { drafts });
    ui.window()
        .set_draft("Also update the release notes for the import change".into());
    ui.window().global::<App>().set_drafts_open(true);
}
/// A run at work: the line under it shows its time and its tokens so far.
fn running_with_tokens(ui: &UiHandle) {
    ui.window().set_running(true);
    ui.window().set_run_state("Running".into());
    let app = ui.window().global::<App>();
    app.set_live_status("Running a command".into());
    app.set_run_tokens_label("12.4k tokens".into());
}
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Two local model requests in the Requests panel: one whose server reported
/// every timing field, and one that reported only part of it.
fn local_requests(ui: &UiHandle) {
    use argentum_domain::{AppEvent, LocalResponseTiming};
    let session_id = uuid::Uuid::new_v4();
    ui.window()
        .set_active_session_id(session_id.to_string().into());
    let accounting = argentum_domain::context_budget::RequestAccounting {
        method: "estimated".into(),
        capacity_source: "owner".into(),
        budget_revision: uuid::Uuid::nil(),
        profile_id: "lm-studio".into(),
        model: "qwen3-coder-next".into(),
        provider_endpoint: "http://127.0.0.1:8080/v1/".into(),
        provider_kind: argentum_domain::ProviderKind::OpenAiCompatible,
        accounted_input: 9_000,
        serialized_message_bytes: 20_000,
        message_components: [
            ("current_task".to_owned(), 1_000),
            ("current_complete_exchanges".to_owned(), 15_000),
            ("host_guidance_and_fresh_instructions".to_owned(), 4_000),
        ]
        .into_iter()
        .collect(),
        serialized_catalog_bytes: 9_000,
        serialized_envelope_bytes: 100,
        output_reserve: 8_000,
        uncertainty_allowance: 2_000,
        usable_context: 32_000,
        separate_input_limit: None,
        maximum_output: 8_000,
        bundled_model_context_limit: None,
        profile_catalog_context_limit: None,
        profile_catalog_source: None,
        fits: true,
    };
    let timings = [
        LocalResponseTiming {
            prompt_tokens: Some(8_112),
            prefill_ms: Some(12_034.5),
            prefill_tokens_per_second: Some(674.1),
            first_token_ms: Some(12_310.0),
            output_tokens: None,
            generation_ms: None,
            generation_tokens_per_second: None,
            total_ms: Some(12_900.0),
        },
        LocalResponseTiming {
            prompt_tokens: Some(812),
            prefill_ms: Some(1_204.5),
            prefill_tokens_per_second: Some(674.1),
            first_token_ms: Some(1_301.0),
            output_tokens: Some(128),
            generation_ms: Some(3_100.0),
            generation_tokens_per_second: Some(41.3),
            total_ms: Some(4_420.0),
        },
    ];
    for timing in timings {
        let (run_id, request_id) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        ui.apply_event(&AppEvent::ContextRequestAccounted {
            session_id,
            run_id,
            request_id,
            purpose: "main_generation".into(),
            accounting: accounting.clone(),
        });
        for outcome in ["started", "stopped"] {
            ui.apply_event(&AppEvent::ModelRequestAttempt {
                session_id,
                run_id,
                request_id,
                purpose: "main_generation".into(),
                attempt: 1,
                max_attempts: 3,
                outcome: outcome.into(),
                error_class: None,
                status: (outcome == "stopped").then_some(200),
                planned_delay_ms: None,
                stop_reason: (outcome == "stopped").then(|| "completed".into()),
            });
        }
        ui.apply_event(&AppEvent::LocalResponseTiming {
            session_id,
            run_id,
            request_id,
            timing: Box::new(timing),
        });
    }
}

/// The conversation with the context meter set to `percent` of a 100k window.
fn ring_at(ui: &UiHandle, percent: i32) {
    modules(ui, "full");
    session_usage(ui);
    ui.window().set_usage_reported(true);
    ui.window().set_context_window_reported(true);
    ui.window().set_context_window_tokens(100_000);
    ui.window().set_usage_total_tokens(percent * 1_000);
    ui.window()
        .global::<App>()
        .set_context_meter_label(format!("{percent}k").into());
}

fn silver(ui: &UiHandle) {
    workbench::apply_preferences(
        ui.window(),
        &UiPreferences {
            preset: "silver".into(),
            first_run_complete: true,
            ..UiPreferences::default()
        },
    );
}

fn capabilities(ui: &UiHandle) {
    // Keeps the import honest if the shape changes.
    let _ = (
        HarnessCapabilityKind::Tool,
        HarnessReadiness::Ready,
        std::mem::size_of::<HarnessCapabilityState>(),
    );
    let _ = ui;
}

fn provider_catalog(ui: &UiHandle) {
    let preset = |id: &str, label: &str, group: &str, local: bool, supported: bool| {
        argentum_ui::ProviderPresetView {
            id: id.into(),
            label: label.into(),
            kind: "openai-compatible".into(),
            kind_label: "OpenAI compatible".into(),
            endpoint: format!("https://{id}.example.test/v1/").into(),
            default_model: "fixture-model".into(),
            credential: if local {
                "No credential required".into()
            } else {
                "Saved credential required".into()
            },
            api_key_env: "".into(),
            docs_url: "https://example.test/docs".into(),
            group: group.into(),
            group_label: group.into(),
            local,
            supported,
            tested: id == "deepseek",
            notes: if supported {
                "".into()
            } else {
                "This route has no adapter yet.".into()
            },
            detail: if local {
                "Runs on this computer".into()
            } else {
                "API key".into()
            },
            model: "fixture-model".into(),
            needs_key: !local,
            featured: matches!(
                id,
                "minimax" | "deepseek" | "openai" | "llama-cpp" | "custom"
            ),
            icon: if local { "hard-drive" } else { "provider" }.into(),
        }
    };
    let hosted = vec![
        preset("minimax", "MiniMax", "hosted", false, true),
        preset("deepseek", "DeepSeek", "hosted", false, true),
        preset("openai", "OpenAI", "hosted", false, true),
    ];
    let aggregator = vec![preset(
        "openrouter",
        "OpenRouter",
        "aggregator",
        false,
        true,
    )];
    let local = vec![preset("llama-cpp", "Local llama.cpp", "local", true, true)];
    let custom = vec![preset("custom", "Custom server", "custom", true, true)];
    let unsupported = vec![preset(
        "vendor",
        "Vendor route",
        "unsupported",
        false,
        false,
    )];
    let window = ui.window();
    let mut all = hosted.clone();
    all.extend(aggregator.clone());
    all.extend(local.clone());
    all.extend(custom.clone());
    window.set_provider_preset_detail(hosted[1].clone());
    window.set_provider_presets(ModelRc::new(VecModel::from(all)));
    window.set_provider_presets_hosted(ModelRc::new(VecModel::from(hosted)));
    window.set_provider_presets_aggregator(ModelRc::new(VecModel::from(aggregator)));
    window.set_provider_presets_local(ModelRc::new(VecModel::from(local)));
    window.set_provider_presets_custom(ModelRc::new(VecModel::from(custom)));
    window.set_provider_presets_unsupported(ModelRc::new(VecModel::from(unsupported)));
}

/// The local models section of Settings > Providers and the first-run offer, with
/// fixture rows. `state` is the add-on state: idle, confirm or installing.
fn local_models(ui: &UiHandle, state: &str) {
    let app = ui.window().global::<App>();
    app.set_addon_supported(true);
    app.set_addon_runtime_available(true);
    app.set_addon_runtime_installed(false);
    app.set_addon_any_installed(false);
    app.set_addon_runtime_size("38.9 MB".into());
    app.set_addon_runtime_offer(
        "llama.cpp runs models on this computer. It is optional, and Argentum works without it. 38.9 MB download from github.com/ggml-org/llama.cpp. NVIDIA GeForce RTX 4060 found. The Vulkan build uses NVIDIA GPUs with the normal graphics driver and needs no CUDA install. The CUDA build needs separate CUDA files and is not offered yet. Needs: Windows 10 or 11 on x64. For GPU use, a graphics driver with Vulkan support. Argentum extracts it into its own data folder and changes no system files, PATH or registry.".into(),
    );
    app.set_addon_hardware("This computer: 34 GB of system memory, NVIDIA GeForce RTX 4060 with 8.6 GB of GPU memory. Read locally and never sent.".into());
    app.set_addon_fit_rule("Fit estimate: the model file plus an estimated 8,192-token cache, compared with this computer's GPU and system memory. The review shows the full rule.".into());
    app.set_addon_detail("llama.cpp is not installed. Local models are optional. Install it to run one on this computer.".into());
    app.set_addon_error(false);
    app.set_addon_percent(-1);
    app.set_addon_active_id("".into());
    app.set_addon_state(state.into());
    #[allow(clippy::type_complexity)]
    let rows: [(&str, &str, &str, &str, &str, &str, &str, bool); 11] = [
        (
            "Qwen3.5 0.8B",
            "Q8_0",
            "833.6 MB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-0.8B-Q8_0.gguf",
            true,
        ),
        (
            "Qwen3.5 0.8B",
            "Q4_0",
            "563.0 MB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-0.8B-Q4_0.gguf",
            false,
        ),
        (
            "Qwen3.5 2B",
            "Q4_K_M",
            "1.28 GB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-2B-Q4_K_M.gguf",
            false,
        ),
        (
            "Qwen3.5 2B",
            "Q5_K_M",
            "1.44 GB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-2B-Q5_K_M.gguf",
            false,
        ),
        (
            "Qwen3.5 2B",
            "Q8_0",
            "2.01 GB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-2B-Q8_0.gguf",
            false,
        ),
        (
            "Qwen3.5 4B",
            "Q4_K_M",
            "2.74 GB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-4B-Q4_K_M.gguf",
            false,
        ),
        (
            "Qwen3.5 4B",
            "Q8_0",
            "4.48 GB",
            "Fits on GPU",
            "Fits fully on GPU",
            "ok",
            "Qwen3.5-4B-Q8_0.gguf",
            false,
        ),
        (
            "Inkling-2-Mini",
            "AD-Q4_K",
            "17.21 GB",
            "Needs offload",
            "Fits with offload to system memory",
            "secondary",
            "Inkling-2-Mini-AD-Q4_K.gguf",
            false,
        ),
        (
            "Example 70B",
            "Q4_K_M",
            "42.5 GB",
            "Too large",
            "Will not fit",
            "danger",
            "Example-70B-Q4_K_M.gguf",
            false,
        ),
        (
            "Example 7B",
            "Q4_K_M",
            "4.37 GB",
            "CPU only",
            "Runs on the CPU",
            "secondary",
            "Example-7B-Q4_K_M.gguf",
            false,
        ),
        (
            "Example 7B",
            "Q8_0",
            "7.70 GB",
            "Needs offload",
            "Fits with offload to system memory",
            "secondary",
            "Example-7B-Q8_0.gguf",
            false,
        ),
    ];
    let mut previous = "";
    let views = rows
        .iter()
        .map(
            |(family, quant, size, fit, fit_detail, tone, id, installed)| {
                let first = *family != previous;
                previous = family;
                argentum_ui::AddonModelView {
                    id: (*id).into(),
                    label: format!("{family} {quant}").into(),
                    family: (*family).into(),
                    quant: (*quant).into(),
                    show_family: first,
                    detail: "1 model file, Apache-2.0, Hugging Face, example/GGUF".into(),
                    size: (*size).into(),
                    fit: (*fit).into(),
                    fit_detail: (*fit_detail).into(),
                    fit_tone: (*tone).into(),
                    installed: *installed,
                }
            },
        )
        .collect::<Vec<_>>();
    app.set_addon_models(ModelRc::new(VecModel::from(views)));
    let downloaded = [
        (
            "Qwen3.5-4B-Q4_K_M.gguf",
            "2.74 GB, starts with 32K tokens of context. Fits fully on GPU.",
            true,
        ),
        (
            "a-model-with-a-long-file-name-Coder-14B-Instruct-UD-Q4_K_XL.gguf",
            "9.05 GB, starts with 32K tokens of context. Fits with offload to system memory.",
            false,
        ),
    ];
    app.set_local_run_models(ModelRc::new(VecModel::from(
        downloaded
            .iter()
            .map(|(name, detail, running)| argentum_ui::LocalRunView {
                name: (*name).into(),
                detail: (*detail).into(),
                fit: if *running {
                    "Fits on GPU"
                } else {
                    "Needs offload"
                }
                .into(),
                fit_tone: if *running { "ok" } else { "secondary" }.into(),
                running: *running,
            })
            .collect::<Vec<_>>(),
    )));
    app.set_local_run_active(downloaded[1].0.into());
    app.set_local_run_state("confirm".into());
    app.set_local_run_text(
        "Start a-model-with-a-long-file-name-Coder-14B-Instruct-UD-Q4_K_XL.gguf (9.05 GB) with 32K tokens of context. Fits with offload to system memory.\nProgram: llama.cpp v0.4.0 at C:\\Example\\runtimes\\llama-server.exe\nIt answers only to Argentum, on 127.0.0.1:60164, and stops when Argentum closes. It may use up to 14.2 GB of memory.\nModel SHA-256: 49738991d8d1441056f9048043a518bf61ff8c83bb51eed9b621358f7797da30"
            .into(),
    );
}

/// The model marketplace in Settings > Providers, with fixture search results.
fn marketplace(ui: &UiHandle, state: &str) {
    let app = ui.window().global::<App>();
    local_models(ui, "idle");
    app.set_addon_runtime_installed(true);
    app.set_addon_any_installed(true);
    app.set_addon_detail("llama.cpp and your listed models are installed.".into());
    app.set_market_supported(true);
    app.set_market_query("qwen coder".into());
    app.set_market_hardware("This computer: 34 GB of system memory, Example GPU with 8.6 GB of GPU memory. Read locally and never sent. Fit marks use the launcher's own memory rules at a 8192-token context, with an estimated KV cache; llama.cpp measures again at launch.".into());
    app.set_market_state(state.into());
    app.set_market_detail(
        "3 GGUF repositories, most downloaded first. Open one to see its files.".into(),
    );
    app.set_market_results(ModelRc::new(VecModel::from(
        [
            ("unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF", "412.3k downloads, 1.1k likes, apache-2.0 license"),
            ("bartowski/Qwen2.5-Coder-7B-Instruct-GGUF", "98.4k downloads, 310 likes, apache-2.0 license"),
            ("tester/Gated-Coder-GGUF", "1.2k downloads, 12 likes, license not stated, gated: needs a token and accepted terms"),
        ]
        .iter()
        .map(|(id, detail)| argentum_ui::MarketRepoView {
            id: (*id).into(),
            detail: (*detail).into(),
        })
        .collect::<Vec<_>>(),
    )));
    app.set_market_repo_title("bartowski/Qwen2.5-Coder-7B-Instruct-GGUF".into());
    app.set_market_repo_detail(
        "apache-2.0 license, context length 32768 tokens, 7.6B parameters, qwen2 architecture, commit 0123456789ab".into(),
    );
    app.set_market_files(ModelRc::new(VecModel::from(
        [
            ("Q4_K_M, recommended for this computer", "4.68 GB, Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf"),
            ("Q8_0", "8.10 GB, Qwen2.5-Coder-7B-Instruct-Q8_0.gguf"),
            ("F16, 2 parts", "15.24 GB, Qwen2.5-Coder-7B-Instruct-F16-00001-of-00002.gguf, Qwen2.5-Coder-7B-Instruct-F16-00002-of-00002.gguf"),
        ]
        .iter()
        .enumerate()
        .map(|(index, (label, detail))| argentum_ui::MarketFileView {
            index: index as i32,
            label: (*label).into(),
            detail: (*detail).into(),
            fit: ["Fits fully on GPU", "Fits with offload to system memory", "Will not fit"][index].into(),
            fit_tone: ["ok", "secondary", "danger"][index].into(),
            speed: ["Reported 41.5 tokens/s on Example GPU with 32 GB RAM", "No reported speed yet", "No reported speed yet"][index].into(),
        })
        .collect::<Vec<_>>(),
    )));
    if state != "results" {
        app.set_market_detail("".into());
    }
    app.set_market_can_download(true);
    app.set_market_confirm_text(
        "Q4_K_M from huggingface.co/bartowski/Qwen2.5-Coder-7B-Instruct-GGUF at commit 0123456789ab.
Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf: 4.68 GB, checked against the SHA-256 Hugging Face publishes (65b8fcd92af6b4fe...).
License: apache-2.0. Read it on the model page before you use the model.
Needs 4.68 GB on disk, 92.10 GB is free.
The files go to the model folder in your Argentum data folder. A file that fails its check is deleted. Nothing runs until you start the local model, which asks for approval."
            .into(),
    );
}

/// The desktop first start before any project exists.
fn first_run_project(ui: &UiHandle) {
    ui.window().set_first_run_open(true);
    ui.window().set_first_run_stage("project".into());
    let app = ui.window().global::<App>();
    app.set_workspace_picker_available(true);
    app.set_default_workspace_path("C:\\Users\\you\\Documents\\Argentum".into());
}

fn record_lines(lines: &[(&str, &str)]) -> ModelRc<argentum_ui::RecordLineView> {
    ModelRc::new(VecModel::from(
        lines
            .iter()
            .map(|(label, detail)| argentum_ui::RecordLineView {
                label: (*label).into(),
                detail: (*detail).into(),
            })
            .collect::<Vec<_>>(),
    ))
}

/// The model list and stored tiers as they arrive once the page is up, with a
/// summaries model chosen.
fn tiers_reply(ui: &UiHandle) {
    use argentum_domain::model_tiers::{ModelStep, ModelTier, ModelTierSettings};
    use argentum_domain::{AppEvent, ProviderModel};
    let model = |id: &str| ProviderModel {
        accepts_images: None,
        release_date: None,
        canonical_id: None,
        id: id.into(),
        label: id.into(),
        context_window_tokens: Some(128_000),
        thinking_levels: Vec::new(),
        maximum_output_tokens: None,
        free: None,
        supports_tools: None,
    };
    ui.window()
        .set_provider_models_provider_id("lm-studio".into());
    ui.apply_event(&AppEvent::ProviderModelsSnapshot {
        provider_id: "lm-studio".into(),
        models: vec![model("qwen3-coder-next"), model("qwen3-8b")],
        selected_model: "qwen3-coder-next".into(),
        source: argentum_domain::ProviderCatalogSource::Live,
    });
    ui.apply_event(&AppEvent::ModelTiersLoaded {
        settings: ModelTierSettings {
            tiers: vec![ModelTier {
                name: "app-summaries".into(),
                profile_id: "lm-studio".into(),
                model: "qwen3-8b".into(),
            }],
            steps: [(ModelStep::Summaries, "app-summaries".to_owned())].into(),
            session_titles: false,
        },
        profiles: vec![("lm-studio".into(), "LM Studio".into())],
        selected_profile_id: Some("lm-studio".into()),
        plan_model: None,
        recap_after: Default::default(),
        notice: None,
        refused: false,
    });
}

struct Scene {
    name: &'static str,
    size: (u32, u32),
    setup: fn(&UiHandle),
}

fn scenes() -> Vec<Scene> {
    /// The Limits page with one saved tool limit, one set on the command line,
    /// and a run budget of 30 minutes.
    fn limits_page(ui: &UiHandle) {
        use argentum_domain::run_budget::RunBudget;
        use argentum_domain::tool_limits::ToolLimitOverrides;
        use argentum_domain::AppEvent;
        ui.window().set_settings_open(true);
        ui.window().set_settings_section("limits".into());
        ui.apply_event(&AppEvent::LimitsLoaded {
            tool_limits: ToolLimitOverrides {
                read_lines: Some(1_500),
                ..ToolLimitOverrides::default()
            },
            command_line: ToolLimitOverrides {
                search_files: Some(16_384),
                ..ToolLimitOverrides::default()
            },
            run_budget: RunBudget {
                max_tokens: 2_000_000,
                max_seconds: 1_800,
                ..RunBudget::default()
            },
            can_save_tool_limits: true,
        });
    }
    /// The Providers page, which holds Models by task.
    fn tiers_page(ui: &UiHandle) {
        ui.window().set_settings_open(true);
        ui.window().set_settings_section("providers".into());
    }
    fn s(name: &'static str, size: (u32, u32), setup: fn(&UiHandle)) -> Scene {
        Scene { name, size, setup }
    }
    const D: (u32, u32) = (1280, 820);
    vec![
        s("70-first-run-local-offer", D, |ui| {
            provider_catalog(ui);
            local_models(ui, "idle");
            ui.window().set_first_run_open(true);
            ui.window().set_first_run_stage("provider".into());
        }),
        s("71-first-run-runtime-review", D, |ui| {
            local_models(ui, "confirm");
            let app = ui.window().global::<App>();
            app.set_addon_active_id("runtime".into());
            app.set_addon_confirm_text("Install the llama.cpp runtime, the engine that runs local models.

Build: llama.cpp b12650, Windows x64, Vulkan prerelease (38.9 MB download, MIT license).
Why this build: NVIDIA GeForce RTX 4060 found. The Vulkan build uses NVIDIA GPUs with the normal graphics driver and needs no CUDA install.
Needs: Windows 10 or 11 on x64. For GPU use, a graphics driver with Vulkan support.
Source: https://github.com/ggml-org/llama.cpp/releases/download/b12650/llama-b12650-bin-win-vulkan-x64.zip
Checks: its SHA-256 (6dea3c0a...b6876) is pinned in Argentum, and it must also be listed in llama.cpp's signed build attestation. A file that does not match is deleted.
Destination: C:\\Users\\you\\AppData\\Roaming\\Argentum\\runtimes\\llama-cpp

Only this one file is downloaded, over HTTPS. If a check fails or the download stops, the partial file is removed. Nothing runs until you start a local model, which asks for approval. No installer runs and no system settings change.".into());
            ui.window().set_first_run_open(true);
            ui.window().set_first_run_stage("runtime".into());
        }),
        s("72-settings-providers-no-runtime", D, |ui| {
            modules(ui, "standard");
            local_models(ui, "idle");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("73-settings-local-models-fit", (1280, 1500), |ui| {
            modules(ui, "standard");
            local_models(ui, "idle");
            let app = ui.window().global::<App>();
            app.set_addon_runtime_installed(true);
            app.set_addon_any_installed(true);
            app.set_addon_detail("llama.cpp and your listed models are installed.".into());
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s(
            "74-settings-local-models-downloading-42",
            (1280, 1500),
            |ui| {
                modules(ui, "standard");
                local_models(ui, "installing");
                let app = ui.window().global::<App>();
                app.set_addon_runtime_installed(true);
                app.set_addon_any_installed(true);
                app.set_addon_active_id("Qwen3.5-4B-Q4_K_M.gguf".into());
                app.set_addon_percent(42);
                app.set_addon_detail("Downloading Qwen3.5-4B-Q4_K_M.gguf, 42%.".into());
                ui.window().set_settings_open(true);
                ui.window().set_settings_section("providers".into());
            },
        ),
        s("75-settings-local-models-review", (1280, 1500), |ui| {
            modules(ui, "standard");
            local_models(ui, "confirm");
            let app = ui.window().global::<App>();
            app.set_addon_runtime_installed(true);
            app.set_addon_any_installed(true);
            app.set_addon_active_id("Qwen3.5-4B-Q4_K_M.gguf".into());
            app.set_addon_confirm_text("Download Qwen3.5 4B Q4_K_M (Apache-2.0 license, Hugging Face, unsloth/Qwen3.5-4B-GGUF).
This computer: Fits fully on GPU. Fit estimate: the model file plus an estimated KV cache for an 8,192-token context. Fits on the GPU when that is within GPU memory minus a 1 GiB margin.

Qwen3.5-4B-Q4_K_M.gguf: 2.74 GB, from huggingface.co
  https://huggingface.co/unsloth/Qwen3.5-4B-GGUF/resolve/e87f176479d0855a907a41277aca2f8ee7a09523/Qwen3.5-4B-Q4_K_M.gguf
  SHA-256 00fe7986ff5f6b463e62455821146049db6f9313603938a70800d1fb69ef11a4

Each file's SHA-256 is pinned in Argentum, and a file that does not match is deleted. Model files have no publisher signature to check. The files go to C:\\Users\\you\\AppData\\Roaming\\Argentum\\models and are written to a temporary file first.".into());
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("78-local-models-on-this-computer", (1280, 900), |ui| {
            modules(ui, "standard");
            local_models(ui, "idle");
            let app = ui.window().global::<App>();
            app.set_addon_runtime_installed(true);
            app.set_addon_any_installed(true);
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("79-local-models-on-this-computer-phone", (360, 760), |ui| {
            modules(ui, "standard");
            local_models(ui, "idle");
            let app = ui.window().global::<App>();
            app.set_addon_runtime_installed(true);
            app.set_addon_any_installed(true);
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("76-settings-refresh-failed", D, |ui| {
            modules(ui, "standard");
            ui.window().set_provider_models_error("Checking is taking longer than 20 seconds. Showing the last known state. Press Refresh to try again.".into());
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("77-settings-refresh-checking-phone", (360, 760), |ui| {
            modules(ui, "standard");
            ui.window().set_provider_models_loading(true);
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("00-first-run-project", D, |ui| {
            first_run_project(ui);
        }),
        s("00-first-run-project-refused", D, |ui| {
            first_run_project(ui);
            let app = ui.window().global::<App>();
            app.set_workspace_draft("D:\\no such folder".into());
            app.set_workspace_notice("That folder cannot be opened.".into());
        }),
        s("00-first-run-project-narrow", (420, 820), |ui| {
            first_run_project(ui);
            ui.window()
                .global::<App>()
                .set_workspace_draft("C:\\Users\\you\\projects\\shop".into());
        }),
        s("01-first-run-provider", D, |ui| {
            provider_catalog(ui);
            modules(ui, "focused");
            ui.window().set_first_run_open(true);
        }),
        s("01b-first-run-server", D, |ui| {
            modules(ui, "focused");
            ui.window().set_first_run_open(true);
            ui.window().set_first_run_stage("server".into());
        }),
        s("02-first-run-modules", D, |ui| {
            modules(ui, "focused");
            ui.window().set_first_run_open(true);
            ui.window().set_first_run_stage("modules".into());
        }),
        s("03-minimal-empty", D, |ui| modules(ui, "focused")),
        s("04-minimal-chat", D, |ui| {
            modules(ui, "focused");
            conversation(ui);
        }),
        s("05-standard-chat", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
        }),
        // Text selected in a reply, with the selection bar. The drag comes from
        // UI_SNAPSHOT_DRAG (see `select_text`).
        s("05-select-text", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
        }),
        s("05-select-text-light", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            silver(ui);
        }),
        s("05-select-text-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
        }),
        s("06-full-git", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::GitDiff);
            git(ui);
        }),
        s("07-full-browser", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Browser);
            browser(ui);
        }),
        s("08-full-usage", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
        }),
        s("08-full-usage-session", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
        }),
        s("08-full-usage-session-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            silver(ui);
        }),
        s("rings-sidebar-low", D, |ui| {
            rings_scene(ui, [12, 18, 6], false)
        }),
        s("rings-sidebar-warn", D, |ui| {
            rings_scene(ui, [34, 85, 41], false)
        }),
        s("rings-sidebar-limited", D, |ui| {
            rings_scene(ui, [62, 100, 71], false)
        }),
        s("rings-sidebar-low-light", D, |ui| {
            rings_scene(ui, [12, 18, 6], false);
            silver(ui);
        }),
        s("rings-sidebar-warn-light", D, |ui| {
            rings_scene(ui, [34, 85, 41], false);
            silver(ui);
        }),
        s("rings-sidebar-limited-light", D, |ui| {
            rings_scene(ui, [62, 100, 71], false);
            silver(ui);
        }),
        s("rings-status-low", D, |ui| {
            rings_scene(ui, [12, 18, 6], true)
        }),
        s("rings-status-warn", D, |ui| {
            rings_scene(ui, [34, 85, 41], true)
        }),
        s("rings-status-limited", D, |ui| {
            rings_scene(ui, [62, 100, 71], true)
        }),
        s("rings-status-warn-light", D, |ui| {
            rings_scene(ui, [34, 85, 41], true);
            silver(ui);
        }),
        s("rings-hover-sidebar-warn", D, |ui| {
            rings_scene(ui, [34, 85, 41], false)
        }),
        s("rings-hover-sidebar-failed", D, |ui| {
            rings_scene(ui, [34, 85, 41], false);
            ui.apply_event(&argentum_domain::AppEvent::UsageLoaded {
                profile_id: "opencode-go".into(),
                report: None,
                error: "timed out".into(),
            });
        }),
        s("rings-hover-sidebar-limited-light", D, |ui| {
            rings_scene(ui, [62, 100, 71], false);
            silver(ui);
        }),
        s("rings-hover-status-warn", D, |ui| {
            rings_scene(ui, [34, 85, 41], true)
        }),
        s("rings-hover-status-limited-light", D, |ui| {
            rings_scene(ui, [62, 100, 71], true);
            silver(ui);
        }),
        s("rings-drawer-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            rings_scene(ui, [34, 85, 41], false);
            ui.window().set_drawer_open(true);
        }),
        s("balance-sidebar-deepseek", D, |ui| {
            balance_scene(ui, false, false)
        }),
        s("balance-sidebar-openrouter", D, |ui| {
            balance_scene(ui, true, false)
        }),
        s("balance-sidebar-deepseek-light", D, |ui| {
            balance_scene(ui, false, false);
            silver(ui);
        }),
        s("balance-status-deepseek", D, |ui| {
            balance_scene(ui, false, true)
        }),
        s("balance-status-openrouter-light", D, |ui| {
            balance_scene(ui, true, true);
            silver(ui);
        }),
        s("rings-hover-sidebar-balance-deepseek", D, |ui| {
            balance_scene(ui, false, false)
        }),
        s("rings-hover-sidebar-balance-openrouter-light", D, |ui| {
            balance_scene(ui, true, false);
            silver(ui);
        }),
        s("rings-hover-status-balance-deepseek", D, |ui| {
            balance_scene(ui, false, true)
        }),
        s("balance-usage-deepseek", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            balance_rings(ui, false);
        }),
        s("balance-usage-openrouter-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            balance_rings(ui, true);
            silver(ui);
        }),
        s("src-moonshot-sidebar", D, |ui| {
            source_scene(ui, "moonshot", false)
        }),
        s("src-moonshot-sidebar-light", D, |ui| {
            source_scene(ui, "moonshot", false);
            silver(ui);
        }),
        s("src-moonshot-status", D, |ui| {
            source_scene(ui, "moonshot", true)
        }),
        s("rings-hover-sidebar-src-moonshot", D, |ui| {
            source_scene(ui, "moonshot", false)
        }),
        s("src-moonshot-usage", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            moonshot_rings(ui);
        }),
        s("src-moonshot-usage-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            moonshot_rings(ui);
            silver(ui);
        }),
        s("src-moonshot-drawer-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "moonshot", false);
            ui.window().set_drawer_open(true);
        }),
        s("src-moonshot-drawer-phone-light", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "moonshot", false);
            ui.window().set_drawer_open(true);
            silver(ui);
        }),
        s("src-vercel-sidebar", D, |ui| {
            source_scene(ui, "vercel", false)
        }),
        s("src-vercel-sidebar-light", D, |ui| {
            source_scene(ui, "vercel", false);
            silver(ui);
        }),
        s("rings-hover-sidebar-src-vercel", D, |ui| {
            source_scene(ui, "vercel", false)
        }),
        s("src-vercel-usage", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            vercel_rings(ui);
        }),
        s("src-vercel-usage-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            vercel_rings(ui);
            silver(ui);
        }),
        s("src-vercel-drawer-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "vercel", false);
            ui.window().set_drawer_open(true);
        }),
        s("src-vercel-drawer-phone-light", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "vercel", false);
            ui.window().set_drawer_open(true);
            silver(ui);
        }),
        s("src-custom-sidebar", D, |ui| {
            source_scene(ui, "custom", false)
        }),
        s("src-custom-sidebar-light", D, |ui| {
            source_scene(ui, "custom", false);
            silver(ui);
        }),
        s("src-custom-status", D, |ui| {
            source_scene(ui, "custom", true)
        }),
        s("rings-hover-sidebar-src-custom", D, |ui| {
            source_scene(ui, "custom", false)
        }),
        s("src-custom-usage", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            custom_source(ui, 1);
        }),
        s("src-custom-usage-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            custom_source(ui, 1);
            silver(ui);
        }),
        s("src-custom-usage-with-go", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            go_usage(ui, false);
            custom_source(ui, 1);
        }),
        s("src-gogo-sidebar", D, |ui| go_with_sources(ui, 1, false)),
        s("src-gogo-sidebar-light", D, |ui| {
            go_with_sources(ui, 1, false);
            silver(ui);
        }),
        s("src-gogo-status", D, |ui| go_with_sources(ui, 1, true)),
        s("src-gogo-status-light", D, |ui| {
            go_with_sources(ui, 1, true);
            silver(ui);
        }),
        s("rings-hover-sidebar-src-gogo", D, |ui| {
            go_with_sources(ui, 2, false)
        }),
        s("rings-hover-sidebar-src-gogo-light", D, |ui| {
            go_with_sources(ui, 2, false);
            silver(ui);
        }),
        s("rings-hover-status-src-gogo", D, |ui| {
            go_with_sources(ui, 2, true)
        }),
        s("src-gogo-drawer-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            go_with_sources(ui, 1, false);
            ui.window().set_drawer_open(true);
        }),
        s("src-gogo-drawer-phone-light", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            go_with_sources(ui, 1, false);
            ui.window().set_drawer_open(true);
            silver(ui);
        }),
        s("src-custom-drawer-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "custom", false);
            ui.window().set_drawer_open(true);
        }),
        s("src-custom-drawer-phone-light", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            source_scene(ui, "custom", false);
            ui.window().set_drawer_open(true);
            silver(ui);
        }),
        s("src-custom-usage-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            custom_source(ui, 1);
        }),
        s("src-custom-usage-phone-light", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            custom_source(ui, 1);
            silver(ui);
        }),
        s("src-form-empty", D, |ui| source_form(ui, false)),
        s("src-form-empty-light", D, |ui| {
            source_form(ui, false);
            silver(ui);
        }),
        s("src-form-filled", D, |ui| source_form(ui, true)),
        s("src-form-filled-light", D, |ui| {
            source_form(ui, true);
            silver(ui);
        }),
        s("src-form-error", D, source_form_error),
        s("src-form-empty-phone", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            source_form(ui, false);
        }),
        s("src-form-filled-phone", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            source_form(ui, true);
        }),
        s("src-form-filled-phone-light", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            source_form(ui, true);
            silver(ui);
        }),
        s("rings-none-sidebar", D, |ui| {
            modules(ui, "full");
            session_usage(ui);
        }),
        s("go-usage", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            go_usage(ui, false);
        }),
        s("go-usage-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            go_usage(ui, false);
            silver(ui);
        }),
        s("go-usage-limited", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            go_usage(ui, true);
        }),
        s("go-usage-limited-light", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            go_usage(ui, true);
            silver(ui);
        }),
        s("08-full-usage-session-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            session_usage(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
        }),
        s("08-full-running-tokens", (1440, 900), |ui| {
            modules(ui, "full");
            session_usage(ui);
            running_with_tokens(ui);
        }),
        s("ring-25", (1440, 900), |ui| ring_at(ui, 25)),
        s("ring-25-light", (1440, 900), |ui| {
            ring_at(ui, 25);
            silver(ui);
        }),
        s("ring-50", (1440, 900), |ui| ring_at(ui, 50)),
        s("ring-50-light", (1440, 900), |ui| {
            ring_at(ui, 50);
            silver(ui);
        }),
        s("ring-75", (1440, 900), |ui| ring_at(ui, 75)),
        s("ring-75-light", (1440, 900), |ui| {
            ring_at(ui, 75);
            silver(ui);
        }),
        s("ring-95", (1440, 900), |ui| ring_at(ui, 95)),
        s("ring-95-light", (1440, 900), |ui| {
            ring_at(ui, 95);
            silver(ui);
        }),
        s("ring-100", (1440, 900), |ui| ring_at(ui, 100)),
        s("ring-100-light", (1440, 900), |ui| {
            ring_at(ui, 100);
            silver(ui);
        }),
        s("08-model-picker", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker(ui, false);
        }),
        s("08-model-picker-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker(ui, false);
            silver(ui);
        }),
        s("08-model-picker-local", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker(ui, true);
        }),
        s("08-model-picker-openrouter", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker_openrouter(ui, false);
        }),
        s("08-model-picker-openrouter-free-only", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker_openrouter(ui, true);
        }),
        s("08-model-picker-openrouter-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            model_picker_openrouter(ui, false);
            silver(ui);
        }),
        s("08-model-picker-openrouter-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            model_picker_openrouter(ui, false);
        }),
        s("08-model-picker-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            model_picker(ui, false);
        }),
        s("09-attach-composer", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
        }),
        s("09-attach-composer-narrow", (420, 820), |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
        }),
        s("09-attach-preparing", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_preparing(ui);
        }),
        s("09-attach-preparing-narrow", (420, 820), |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_preparing(ui);
        }),
        s("09-attach-sent", D, |ui| {
            modules(ui, "standard");
            sent_with_files(ui);
        }),
        s("09-attach-sent-narrow", (420, 820), |ui| {
            modules(ui, "standard");
            sent_with_files(ui);
        }),
        s("09-attach-preview-text", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
            ui.window()
                .global::<App>()
                .invoke_open_attachment("".into(), 1);
        }),
        s("09-attach-preview-image", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
            ui.window()
                .global::<App>()
                .invoke_open_attachment("".into(), 0);
        }),
        s("09-attach-preview-pdf", (420, 820), |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
            ui.window()
                .global::<App>()
                .invoke_open_attachment("".into(), 2);
        }),
        s("09-attach-preview-other", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            composer_with_files(ui);
            ui.window()
                .global::<App>()
                .invoke_open_attachment("".into(), 3);
        }),
        s("08-drafts", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            cleared_drafts(ui);
        }),
        s("08-drafts-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            cleared_drafts(ui);
            silver(ui);
        }),
        s("08-drafts-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            cleared_drafts(ui);
        }),
        s("08-limit-stop", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            limit_stop(ui, false);
        }),
        s("08-limit-stop-waiting-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            limit_stop(ui, true);
            silver(ui);
        }),
        s("08-limit-stop-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            limit_stop(ui, false);
        }),
        s("08-full-usage-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
            silver(ui);
        }),
        s("08-full-usage-narrow", (900, 820), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
        }),
        s("08-full-requests-local-timing", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Requests);
            local_requests(ui);
        }),
        s("08-full-requests-local-timing-light", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Requests);
            local_requests(ui);
            silver(ui);
        }),
        s("08-full-usage-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Usage);
            usage(ui);
        }),
        s("08-full-requests-local-timing-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Requests);
            local_requests(ui);
        }),
        s("08-full-requests-local-timing-narrow", (900, 820), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Requests);
            local_requests(ui);
            silver(ui);
        }),
        s("47-full-activity-off", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Activity);
            ui.window().set_activity_module_enabled(false);
        }),
        s("48-running-queue", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
            ui.window().set_draft("Also update the changelog".into());
            ui.window()
                .global::<App>()
                .set_queued_prompts(ModelRc::new(VecModel::from(vec![
                    SharedString::from("Run the tests again"),
                    SharedString::from("Summarize what changed"),
                ])));
            ui.window()
                .global::<App>()
                .set_steer_notice("Your note was added to the run.".into());
        }),
        s("55-composer-queued-followups", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
            ui.window()
                .global::<App>()
                .set_queued_prompts(ModelRc::new(VecModel::from(vec![
                    SharedString::from("Run the tests again and tell me which ones are slow"),
                    SharedString::from("Summarize what changed
and list the files touched, with a line each for the reason"),
                    SharedString::from("Then open a draft pull request description for the import fix, written for a reviewer who has not seen the session"),
                ])));
        }),
        s("56-phone-composer-queued-followups", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
            ui.window()
                .global::<App>()
                .set_queued_prompts(ModelRc::new(VecModel::from(vec![
                    SharedString::from("Run the tests again and tell me which ones are slow"),
                    SharedString::from("Summarize what changed"),
                ])));
        }),
        s("57-hover-owner-message-actions", D, |ui| {
            modules(ui, "standard");
            conversation_with(ui, "Batching the inserts in one transaction fixes it.");
        }),
        s("58-phone-owner-message-actions", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation_with(ui, "Batching the inserts in one transaction fixes it.");
        }),
        s("59-steering-note-kept-after-run", D, |ui| {
            modules(ui, "standard");
            conversation_with(ui, "Batching the inserts in one transaction fixes it.");
            // The stored history with the note the run took, as after a restart.
            let model = ui.window().get_conversation_messages();
            let mut rows = (0..model.row_count())
                .filter_map(|row| model.row_data(row))
                .collect::<Vec<_>>();
            rows.insert(
                1,
                argentum_ui::ConversationMessageView {
                    role: "user".into(),
                    note: "Sent during the run.".into(),
                    text: "Keep the fix small and do not touch the schema".into(),
                    state: "Complete".into(),
                    ..Default::default()
                },
            );
            ui.window()
                .set_conversation_messages(ModelRc::new(VecModel::from(rows)));
        }),
        s("60-live-turn-thinking", D, |ui| {
            modules(ui, "standard");
            live_turn(ui, false);
        }),
        s("60b-live-turn-answering", D, |ui| {
            modules(ui, "standard");
            live_turn(ui, true);
        }),
        s("60c-live-turn-closed", D, |ui| {
            modules(ui, "standard");
            live_turn(ui, false);
            ui.window()
                .global::<App>()
                .invoke_set_row_open("run-1/work-closed".into(), true);
        }),
        s("60f-live-turn-command", D, |ui| {
            modules(ui, "standard");
            live_turn(ui, true);
            ui.window()
                .global::<App>()
                .invoke_set_row_open("run-1/w0/t".into(), true);
        }),
        s("60d-phone-live-turn", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            live_turn(ui, false);
        }),
        s("60e-live-turn-light", D, |ui| {
            modules(ui, "standard");
            live_turn(ui, false);
            silver(ui);
        }),
        s("49-phone-running", (360, 760), |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
        }),
        s("50-phone-everything-panel", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Changes);
        }),
        s("51-phone-long-notes-table", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation_with(ui, LONG_NOTES_TABLE);
        }),
        s("52-phone-sent-messages", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
            ui.window()
                .set_user_prompt("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into());
            ui.window()
                .global::<App>()
                .set_live_steers(ModelRc::new(VecModel::from(vec![
                    argentum_ui::SteerNoteView {
                        run_id: "".into(),
                        entry_id: "".into(),
                        text: "Keep it short".into(),
                        note: "Steering. Added to the run.".into(),
                    },
                ])));
        }),
        s("53-desktop-sent-messages", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_running(true);
            ui.window().set_run_state("Running".into());
            ui.window().set_user_prompt(
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into(),
            );
        }),
        s("54-phone-reply-steps", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            use argentum_domain::reply_steps::{step_start, thought_mark, tool_mark};
            let first = "I will check the import loop first.";
            let reply =
                format!("{first}The loop opens one transaction per row. Batching them fixes it.");
            let ids = [
                uuid::Uuid::new_v4(),
                uuid::Uuid::new_v4(),
                uuid::Uuid::new_v4(),
            ];
            let reasoning = format!(
                "The user reports slow imports. Look at the store first.{}{}{}{}Profile one import.{}{}{}The trace shows one fsync per row.{}",
                thought_mark(6_000),
                tool_mark(first.len(), &ids[0].to_string()),
                tool_mark(first.len(), &ids[1].to_string()),
                step_start(first.len()),
                thought_mark(3_000),
                tool_mark(first.len(), &ids[2].to_string()),
                step_start(first.len()),
                thought_mark(9_000),
            );
            conversation_with_tools(
                ui,
                &reply,
                &reasoning,
                &[
                    (ids[0], "read_text", "Read `store/import.rs`"),
                    (ids[1], "read_text", "Read `store/session.rs`"),
                    (ids[2], "execute_shell", "argentum import big.json --trace"),
                ],
            );
        }),
        s("09-git-blocked", D, |ui| {
            modules(ui, "review");
            conversation(ui);
            open_panel(ui, SurfaceId::GitDiff);
            ui.window().set_git_state("blocked".into());
            ui.window().set_git_message("Git runs as an external process, and this project does not allow that yet. You can allow it under Permissions.".into());
        }),
        s("10-settings-providers", D, |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
        }),
        s("10b-settings-marketplace-results", D, |ui| {
            modules(ui, "standard");
            marketplace(ui, "results");
            ui.window().set_settings_open(true);
        }),
        s("10c-settings-marketplace-repo", D, |ui| {
            modules(ui, "standard");
            marketplace(ui, "repo");
            ui.window().set_settings_open(true);
        }),
        s("10e-settings-marketplace-report", D, |ui| {
            modules(ui, "standard");
            marketplace(ui, "repo");
            let app = ui.window().global::<App>();
            app.set_market_report_state("ready".into());
            app.set_market_report_text("Measured on this computer: 41.5 tokens per second (128 tokens in 3.1 s) for Qwen3.5-4B-Q4_K_M.gguf at a 16384-token context. Nothing has been sent.

If you choose to share it, this is the whole report:

{
  \"repo\": \"unsloth/Qwen3.5-4B-GGUF\",
  \"quant\": \"Q4_K_M\",
  \"gpu\": \"Example GPU\",
  \"ram_gb\": 32,
  \"tokens_per_second\": 41.5
}

\"Open report on GitHub\" opens a prefilled issue in your browser. You submit it there, or close it. Argentum does not send it.".into());
            ui.window().set_settings_open(true);
        }),
        s("10d-settings-marketplace-confirm", D, |ui| {
            modules(ui, "standard");
            marketplace(ui, "confirm");
            ui.window().set_settings_open(true);
        }),
        s("11-settings-modules", D, |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
        }),
        s("11c-settings-modules-installed", (1280, 1500), |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
            ui.window()
                .global::<App>()
                .set_modules_tab("installed".into());
        }),
        s("11d-settings-modules-interface", D, |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
            ui.window()
                .global::<App>()
                .set_modules_tab("interface".into());
        }),
        s("11e-settings-modules-phone", (360, 760), |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
        }),
        s("11f-learning", (420, 2300), |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("workspace".into());
            ui.window().global::<App>().set_learning_on(true);
            ui.apply_event(&argentum_domain::AppEvent::LearningSnapshot {
                state: Box::new(learning()),
                most_requests: 40,
                notice: Some("Compared version 2: 3 improved, 0 got worse.".into()),
                refused: false,
                operation: None,
            });
        }),
        s("11h-voice-choices", (1280, 2000), voice_choices),
        s("11i-voice-choices-light", (1280, 2000), |ui| {
            voice_choices(ui);
            silver(ui);
        }),
        s("11j-voice-choices-phone", (360, 2600), voice_choices),
        s("11n-voice-choices-own", (560, 2600), |ui| {
            voice_choices(ui);
            let app = ui.window().global::<App>();
            app.set_own_voice("Warden Titan".into());
            app.set_own_voice_size("496.8 MB".into());
        }),
        s("11o-voice-choices-own-confirm", (560, 2600), |ui| {
            voice_choices(ui);
            let app = ui.window().global::<App>();
            app.set_own_voice("Warden Titan".into());
            app.set_addon_active_id("own-voice".into());
            app.set_addon_confirm_text(
                "Download Warden Titan, Argentum's own voice.\n\nSize: 496.8 MB in 11 files."
                    .into(),
            );
            app.set_addon_state("confirm".into());
        }),
        s("11p-voice-choices-own-installed", (560, 2600), |ui| {
            voice_choices(ui);
            let app = ui.window().global::<App>();
            app.set_own_voice("Warden Titan".into());
            app.set_own_voice_installed(true);
        }),
        s("11g-voice", D, |ui| {
            modules(ui, "standard");
            let app = ui.window().global::<App>();
            app.set_voice_input_on(true);
            app.set_read_aloud_on(true);
            app.set_voice_state("listening".into());
            app.set_voice_seconds(12);
        }),
        s("11k-voice-phone", (407, 760), |ui| {
            modules(ui, "standard");
            let app = ui.window().global::<App>();
            app.set_voice_input_on(true);
            app.set_file_picker_available(true);
        }),
        s("11l-voice-live-phone", (407, 760), |ui| {
            modules(ui, "standard");
            let app = ui.window().global::<App>();
            app.set_voice_input_on(true);
            app.set_file_picker_available(true);
            app.set_voice_state("live".into());
        }),
        s("11m-voice-live-light", D, |ui| {
            modules(ui, "standard");
            let app = ui.window().global::<App>();
            app.set_voice_input_on(true);
            app.set_voice_state("live".into());
            silver(ui);
        }),
        s("11b-settings-modules-tall", (1280, 1500), |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
        }),
        s("12-settings-appearance", D, |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("appearance".into());
            ui.window()
                .set_ui_last_agent_change("theme to ember, text size to 110%".into());
        }),
        s("13-settings-permissions", D, |ui| {
            modules(ui, "standard");
            capabilities(ui);
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("permissions".into());
        }),
        s("13e-settings-tiers", D, |ui| {
            modules(ui, "standard");
            tiers_page(ui);
        }),
        s("13f-settings-tiers-light", D, |ui| {
            modules(ui, "standard");
            tiers_page(ui);
            silver(ui);
        }),
        s("13g-settings-tiers-open", D, |ui| {
            modules(ui, "standard");
            tiers_page(ui);
        }),
        s("13b-settings-limits", D, |ui| {
            modules(ui, "standard");
            limits_page(ui);
        }),
        s("13c-settings-limits-light", D, |ui| {
            modules(ui, "standard");
            limits_page(ui);
            silver(ui);
        }),
        s("13d-settings-limits-phone", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            limits_page(ui);
        }),
        s("25-settings-updates", D, |ui| {
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("updates".into());
            ui.window().set_update_current("0.1.0".into());
            ui.window().set_update_state("available".into());
            ui.window().set_update_version("0.2.0".into());
            workbench::set_update_notes(
                ui.window(),
                "## New\n\n- A faster session import\n- Fixes to the Git panel",
            );
        }),
        s("26-first-run-key", D, |ui| {
            provider_catalog(ui);
            ui.window().set_first_run_open(true);
            ui.window().set_first_run_stage("key".into());
            ui.window().set_provider_label("DeepSeek".into());
            ui.window().set_provider_credential_supported(true);
        }),
        s("27-settings-catalog", (1280, 1500), |ui| {
            modules(ui, "standard");
            provider_catalog(ui);
            ui.window().set_provider_credential_supported(true);
            ui.window().set_provider_credential_configured(true);
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("providers".into());
        }),
        s("28-settings-verification", D, |ui| {
            modules(ui, "standard");
            ui.window()
                .set_verification_runners(ModelRc::new(VecModel::from(vec![
                    argentum_ui::VerificationRunnerView {
                        id: "cargo-test".into(),
                        origin: "Workspace".into(),
                        state: "Not run".into(),
                        detail: "Runs the workspace tests with no network.".into(),
                        available: true,
                        approval_required: true,
                        approved: false,
                        definition: "cargo test --workspace --locked".into(),
                    },
                ])));
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("verification".into());
        }),
        s("29-settings-capabilities", D, |ui| {
            modules(ui, "standard");
            ui.window()
                .set_browser_summary("Installed, not activated".into());
            ui.window().set_browser_extensions_built(true);
            ui.window().set_browser_definition_ready(true);
            ui.window().set_browser_configured(true);
            ui.window()
                .set_browser_readiness_detail("Adapter handshake passed with 8 tools.".into());
            ui.window().set_desktop_summary("Not built".into());
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("capabilities".into());
        }),
        s("30-settings-diagnostics", D, |ui| {
            modules(ui, "standard");
            ui.window()
                .set_accounting_summary("3 runs, 12 requests".into());
            ui.window().set_accounting_runs(record_lines(&[
                ("Run 1", "4,120 tokens, completed"),
                ("Run 2", "9,880 tokens, completed"),
            ]));
            ui.window()
                .set_context_summary("18% of the context window".into());
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("diagnostics".into());
        }),
        s("31-settings-tools", D, |ui| {
            modules(ui, "standard");
            ui.window()
                .set_tool_catalog(ModelRc::new(VecModel::from(vec![
                    argentum_ui::ToolCatalogView {
                        id: "ui_update".into(),
                        capability: "tool.ui-update".into(),
                        title: "Change interface".into(),
                        summary:
                            "Change modules, layout, or theme. Each change waits for one approval."
                                .into(),
                        risk: "Mutation".into(),
                        requires_approval: true,
                    },
                ])));
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("tools".into());
        }),
        s("61-settings-import", (1440, 900), |ui| {
            use argentum_domain::imports::{ImportItemView, ImportOrigin};
            modules(ui, "full");
            let item =
                |id: &str, kind: &str, summary: &str, destination: Option<&str>| ImportItemView {
                    id: id.into(),
                    kind: kind.into(),
                    name: id.rsplit(':').next().unwrap_or(id).into(),
                    origin: ImportOrigin::ClaudeCodeProject,
                    summary: summary.into(),
                    source_path: ".claude".into(),
                    destination: destination.map(Into::into),
                    dropped: if kind == "skill" {
                        vec!["the allowed-tools field".into()]
                    } else {
                        vec![]
                    },
                    conflict: None,
                    importable: kind != "instructions",
                };
            ui.apply_event(&argentum_domain::AppEvent::ImportScanSnapshot {
                items: vec![
                    item(
                        "instructions:claude_code_project:CLAUDE.md",
                        "instructions",
                        "Instructions CLAUDE.md: loaded with AGENTS.md, nothing to import",
                        None,
                    ),
                    item(
                        "mcp:claude_code_project:github",
                        "mcp_server",
                        "MCP server github: npx -y @modelcontextprotocol/server-github",
                        None,
                    ),
                    item(
                        "skill:claude_code_project:release-review",
                        "skill",
                        "Skill release-review: Check a release before tagging",
                        Some(".agents/skills/release-review/SKILL.md"),
                    ),
                ],
                problems: vec![],
                results: vec![],
            });
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("tools".into());
        }),
        s("62-settings-memory", (1440, 1700), |ui| {
            use argentum_domain::memory::{MemoryAuthor, MemoryNote};
            modules(ui, "full");
            let note = |id: i64, text: &str, author: MemoryAuthor| MemoryNote {
                id,
                text: text.into(),
                author,
                created_at: 0,
                updated_at: 0,
            };
            ui.apply_event(&argentum_domain::AppEvent::MemorySnapshot {
                notes: vec![
                    note(
                        2,
                        "Run cargo test -p argentum-store before a commit.",
                        MemoryAuthor::Agent,
                    ),
                    note(
                        1,
                        "Plain language in docs, no em dashes.",
                        MemoryAuthor::Owner,
                    ),
                ],
                notice: None,
                refused: false,
            });
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("workspace".into());
        }),
        s("32-goal-panel", (1440, 900), |ui| {
            modules(ui, "full");
            conversation(ui);
            ui.window().set_goal_id("goal-1".into());
            open_panel(ui, SurfaceId::Goal);
        }),
        s("34-goal-card-empty", D, |ui| {
            modules(ui, "full");
            conversation(ui);
        }),
        s("35-goal-card-active", D, |ui| {
            modules(ui, "full");
            conversation(ui);
            goal(
                ui,
                argentum_domain::GoalLifecycle::Active,
                12_400,
                Some(50_000),
            );
        }),
        s("36-goal-card-paused", D, |ui| {
            modules(ui, "full");
            conversation(ui);
            goal(ui, argentum_domain::GoalLifecycle::Paused, 12_400, None);
        }),
        s("37-goal-card-phone", (360, 760), |ui| {
            modules(ui, "full");
            conversation(ui);
            goal(
                ui,
                argentum_domain::GoalLifecycle::Active,
                12_400,
                Some(50_000),
            );
        }),
        s("38-goal-card-phone-empty", (360, 760), |ui| {
            modules(ui, "full");
            conversation(ui);
        }),
        s("39-goal-card-report", (360, 760), |ui| {
            modules(ui, "full");
            conversation(ui);
            goal(ui, argentum_domain::GoalLifecycle::Active, 12_400, None);
            ui.window().set_goal_report_pending(true);
            ui.window().set_goal_report_status("complete".into());
            ui.window().set_goal_report_summary(
                "Batched the inserts and added a busy timeout. The sample import now takes 2.1 s."
                    .into(),
            );
        }),
        s("39b-goal-card-needs-input", (360, 760), |ui| {
            modules(ui, "full");
            conversation(ui);
            goal(ui, argentum_domain::GoalLifecycle::Active, 12_400, None);
            ui.window().set_goal_report_pending(true);
            ui.window().set_goal_report_status("needs_input".into());
            ui.window().set_goal_report_summary(
                "The import has two schemas. Should the old one keep working?".into(),
            );
        }),
        s("33-session-actions", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_session_actions_open(true);
            ui.window()
                .set_session_actions_title("Why does clippy flag this?".into());
            ui.window()
                .set_session_rename_draft("Why does clippy flag this?".into());
        }),
        s("14-approval", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_approval_open(true);
            ui.window()
                .set_approval_action("Change the interface".into());
            ui.window()
                .set_approval_target("theme to ember, text size to 110%, turn on browser".into());
            ui.window().set_approval_reason("The agent asked to change how Argentum looks. This grants no permissions, and you can undo it afterwards.".into());
        }),
        s("14b-approval-computer-use", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            computer_use_approval(ui);
        }),
        s("14c-approval-computer-use-narrow", (420, 760), |ui| {
            modules(ui, "standard");
            conversation(ui);
            computer_use_approval(ui);
        }),
        s("15-provider-menu", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_provider_menu_open(true);
        }),
        s("16-palette", D, |ui| {
            modules(ui, "full");
            conversation(ui);
            ui.window().set_command_palette_open(true);
            ui.window().global::<App>().invoke_palette_query("".into());
        }),
        s("17-toast", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window()
                .set_toast_text("Agent changed: theme to ember, text size to 110%".into());
            ui.window().set_toast_undo_token("{}".into());
        }),
        s("18-tablet-panel", (820, 1000), |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::GitDiff);
            git(ui);
        }),
        s("19-phone-430", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
        }),
        s("20-phone-360-empty", (360, 720), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard")
        }),
        s("40-phone-360-table", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
        }),
        s("41-phone-360-palette", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_command_palette_open(true);
            ui.window().global::<App>().invoke_palette_query("".into());
        }),
        s("42-phone-360-settings-verification", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("verification".into());
        }),
        s("43-phone-360-settings-modules", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("modules".into());
        }),
        s("44-phone-360-approval-scopes", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_approval_open(true);
            ui.window().set_approval_action("Run a command".into());
            ui.window()
                .set_approval_target("cargo test --workspace".into());
            ui.window().set_approval_scope("once".into());
            ui.window()
                .set_approval_scope_choices(ModelRc::new(VecModel::from(vec![
                    argentum_ui::ApprovalScopeChoiceView {
                        id: "once".into(),
                        label: "Once".into(),
                    },
                    argentum_ui::ApprovalScopeChoiceView {
                        id: "session".into(),
                        label: "This session".into(),
                    },
                ])));
        }),
        s("45-context-meter-amber", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_usage_total_tokens(150_000);
            ui.window()
                .global::<App>()
                .set_usage_total_label("150k".into());
        }),
        s("46-context-meter-red", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_usage_total_tokens(190_000);
            ui.window()
                .global::<App>()
                .set_usage_total_label("190k".into());
        }),
        s("21-phone-360-settings", (360, 720), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            ui.window().set_settings_open(true);
            ui.window().set_settings_section("appearance".into());
        }),
        s("22-phone-430-drawer", (430, 880), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            ui.window().set_drawer_open(true);
        }),
        s("23-theme-silver", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            workbench::apply_preferences(
                ui.window(),
                &UiPreferences {
                    preset: "silver".into(),
                    first_run_complete: true,
                    ..UiPreferences::default()
                },
            );
        }),
        s("24-theme-ember-spacious", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            workbench::apply_preferences(
                ui.window(),
                &UiPreferences {
                    preset: "ember".into(),
                    density: argentum_domain::UiDensity::Spacious,
                    font_percent: 115,
                    first_run_complete: true,
                    ..UiPreferences::default()
                },
            );
        }),
        s("55-files-panel", D, |ui| {
            modules(ui, "full");
            conversation(ui);
            open_panel(ui, SurfaceId::Files);
            files(ui);
        }),
        s("56-question-card", D, |ui| {
            modules(ui, "standard");
            conversation(ui);
            question(ui);
        }),
        s("57-phone-question-card", (360, 760), |ui| {
            ui.window().set_touch_device(true);
            modules(ui, "standard");
            conversation(ui);
            question(ui);
        }),
    ]
}

fn files(ui: &UiHandle) {
    let entry = |path: &str, directory: bool, size_bytes: u64| argentum_domain::WorkspaceEntry {
        path: path.into(),
        name: path.rsplit('/').next().unwrap_or(path).into(),
        directory,
        size_bytes,
    };
    ui.apply_event(&argentum_domain::AppEvent::WorkspaceDirectoryLoaded {
        path: "src".into(),
        entries: vec![
            entry("src/store", true, 0),
            entry("src/ui", true, 0),
            entry("src/import.rs", false, 4_212),
            entry("src/lib.rs", false, 812),
            entry("src/main.rs", false, 1_390),
        ],
        truncated: false,
    });
    let app = ui.window().global::<App>();
    app.set_change_files(ModelRc::new(VecModel::from(vec![
        argentum_ui::FileChangeView {
            id: "change".into(),
            path: "src/import.rs".into(),
            kind: "Modified".into(),
            revision: 1,
            selected: false,
            restore_available: true,
            restore_reason: SharedString::default(),
        },
    ])));
    app.set_files_preview_path("src/import.rs".into());
    ui.apply_event(&argentum_domain::AppEvent::WorkspaceFilePreviewLoaded {
        path: "src/import.rs".into(),
        text: Some(
            "pub fn import_sessions(rows: &[Row]) -> Result<()> {\n    let connection = open()?;\n    let tx = connection.transaction()?;\n    for row in rows {\n        insert_session(&tx, row)?;\n    }\n    tx.commit()?;\n    Ok(())\n}\n"
                .into(),
        ),
        reason: String::new(),
    });
}

fn question(ui: &UiHandle) {
    let app = ui.window().global::<App>();
    app.set_question_text(
        "Should the import keep sessions that fail to parse, or skip them and list them at the end?"
            .into(),
    );
    app.set_question_choices(ModelRc::new(VecModel::from(vec![
        SharedString::from("Keep them"),
        SharedString::from("Skip and list them"),
    ])));
}

fn save(buffer: &slint::SharedPixelBuffer<slint::Rgba8Pixel>, path: &Path) {
    let file = File::create(path).expect("create png");
    let mut encoder = png::Encoder::new(BufWriter::new(file), buffer.width(), buffer.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer
        .write_image_data(buffer.as_bytes())
        .expect("png data");
}

/// Presses, drags and releases the mouse between the logical points in
/// UI_SNAPSHOT_DRAG ("x1,y1,x2,y2"). The same point twice is a click, and
/// "x,y,x,y,2" or "...,3" clicks that many times for a word or a paragraph.
fn select_text(ui: &UiHandle) {
    use slint::platform::{PointerEventButton, WindowEvent};
    let Ok(spec) = std::env::var("UI_SNAPSHOT_DRAG") else {
        return;
    };
    let v: Vec<f32> = spec
        .split(',')
        .filter_map(|n| n.trim().parse().ok())
        .collect();
    if v.len() < 4 {
        return;
    }
    let clicks = v.get(4).copied().unwrap_or(1.0) as usize;
    let window = ui.window().window();
    let settle = || {
        slint::platform::update_timers_and_animations();
        let _ = window.take_snapshot();
    };
    let at = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved {
        position: at(v[0], v[1]),
    });
    for _ in 0..clicks {
        window.dispatch_event(WindowEvent::PointerPressed {
            position: at(v[0], v[1]),
            button,
        });
        if clicks == 1 {
            for step in 1..=8 {
                let t = step as f32 / 8.0;
                window.dispatch_event(WindowEvent::PointerMoved {
                    position: at(v[0] + (v[2] - v[0]) * t, v[1] + (v[3] - v[1]) * t),
                });
                settle();
            }
        }
        window.dispatch_event(WindowEvent::PointerReleased {
            position: at(v[2], v[3]),
            button,
        });
    }
    for _ in 0..6 {
        std::thread::sleep(std::time::Duration::from_millis(40));
        settle();
    }
}

/// Where the mouse rests for the scenes that show a tooltip, in logical
/// pixels, found by looking at the scene once.
fn hover_point(name: &str, size: (u32, u32)) -> Option<(f32, f32)> {
    let (width, height) = (size.0 as f32, size.1 as f32);
    if !name.starts_with("rings-hover") {
        return None;
    }
    Some(if name.contains("sidebar") {
        (SIDEBAR_RINGS_X, height - 57.0)
    } else {
        let x = if name.contains("balance") {
            STATUS_BALANCE_X
        } else {
            STATUS_RINGS_X
        };
        (width - x, height - 12.0)
    })
}
const SIDEBAR_RINGS_X: f32 = 215.0;
const STATUS_RINGS_X: f32 = 150.0;
const STATUS_BALANCE_X: f32 = 122.0;
fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().expect("usage: ui_snapshot OUT_DIR [FILTER]");
    let filter = args.next().unwrap_or_default();
    std::fs::create_dir_all(&out).expect("output directory");

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Headless(window.clone()))).expect("platform");

    for scene in scenes() {
        if !filter.is_empty() && !scene.name.contains(&filter) {
            continue;
        }
        let ui = UiHandle::new().expect("window");
        argentum_ui::connect_commands(ui.window(), |_| {});
        base(&ui);
        (scene.setup)(&ui);
        let scale = std::env::var("UI_SNAPSHOT_SCALE")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(1.0);
        ui.window()
            .window()
            .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: scale,
            });
        ui.window().window().set_size(PhysicalSize::new(
            (scene.size.0 as f32 * scale) as u32,
            (scene.size.1 as f32 * scale) as u32,
        ));
        ui.show().expect("show");
        // Let bindings settle, layout resolve, and timers fire before capturing.
        for _ in 0..4 {
            slint::platform::update_timers_and_animations();
            let _ = ui.window().window().take_snapshot();
        }
        // The card closes the list when it is built, so it opens after that.
        if scene.name.contains("voice-choices") {
            ui.window().global::<App>().set_voice_choosing(true);
            let _ = ui.window().window().take_snapshot();
        }
        // Models by task is below the provider form: it loads once it is up,
        // then these scenes scroll the same way.
        if scene.name.contains("tiers") {
            tiers_reply(&ui);
            if scene.name.contains("open") {
                ui.window()
                    .global::<App>()
                    .set_tiers_open_step("summaries".into());
            }
        }
        // The marketplace sits at the bottom of Settings > Providers, so these
        // scenes scroll the page with the mouse wheel before capturing.
        if scene.name.contains("marketplace")
            || scene.name.contains("tiers")
            || scene.name.contains("local-models")
        {
            let (width, height) = (scene.size.0 as f32, scene.size.1 as f32);
            for _ in 0..12 {
                ui.window().window().dispatch_event(
                    slint::platform::WindowEvent::PointerScrolled {
                        position: slint::LogicalPosition::new(width * 0.6, height * 0.5),
                        delta_x: 0.0,
                        delta_y: -400.0,
                    },
                );
                slint::platform::update_timers_and_animations();
                let _ = ui.window().window().take_snapshot();
            }
        }
        // Back up from the end of the page to the downloaded models.
        if scene.name.contains("on-this-computer") {
            let (width, height) = (scene.size.0 as f32, scene.size.1 as f32);
            ui.window()
                .window()
                .dispatch_event(slint::platform::WindowEvent::PointerScrolled {
                    position: slint::LogicalPosition::new(width * 0.6, height * 0.5),
                    delta_x: 0.0,
                    delta_y: 700.0,
                });
            slint::platform::update_timers_and_animations();
            let _ = ui.window().window().take_snapshot();
        }
        if scene.name.contains("select-text") {
            select_text(&ui);
        }
        // UI_SNAPSHOT_HOVER ("x,y") rests the pointer there in hover scenes;
        // otherwise a scene may name its own hover point.
        let env_point = if scene.name.contains("hover") {
            std::env::var("UI_SNAPSHOT_HOVER")
                .ok()
                .map(|spec| {
                    spec.split(',')
                        .filter_map(|n| n.trim().parse::<f32>().ok())
                        .collect::<Vec<_>>()
                })
                .filter(|v| v.len() == 2)
                .map(|v| (v[0], v[1]))
        } else {
            None
        };
        if let Some((x, y)) = env_point.or_else(|| hover_point(scene.name, scene.size)) {
            let window = ui.window().window();
            window.dispatch_event(slint::platform::WindowEvent::PointerMoved {
                position: slint::LogicalPosition::new(x, y),
            });
            for _ in 0..6 {
                std::thread::sleep(std::time::Duration::from_millis(40));
                slint::platform::update_timers_and_animations();
                let _ = window.take_snapshot();
            }
        }
        let image = ui.window().window().take_snapshot().expect("snapshot");
        let path = Path::new(&out).join(format!("{}.png", scene.name));
        save(&image, &path);
        println!("{}", path.display());
        ui.hide().expect("hide");
    }
}
