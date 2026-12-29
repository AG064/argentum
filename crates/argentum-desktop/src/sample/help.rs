// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A run of the sample that lets helpers look at three crates at the same time.

use argentum_view::domain::{
    AppEvent, RunId, ToolResultState, ToolTrace, helpers::HELPER_TOOL, reply_steps::tool_mark,
};
use uuid::Uuid;

use super::{Beat, Stage};

/// Asking for helpers starts this run.
pub const ASKED: &str = "Look for the same warning in the other crates. Use helpers, one for each crate, and fix what they find.";

/// What one helper does, and what it answers.
#[derive(Clone, Copy)]
pub struct Part {
    title: &'static str,
    calls: &'static [(&'static str, &'static str)],
    answer: &'static str,
    ms: u64,
}

const PARTS: &[Part] = &[
    Part {
        title: "Check the store crate",
        calls: &[
            ("search_text", "collect::<Vec<_>>().len()"),
            ("read_text", "crates/argentum-store/src/import.rs"),
        ],
        answer: "One place collects rows only to count them.\n\n- `crates/argentum-store/src/import.rs:212`: `rows.collect::<Vec<_>>().len()`. `rows.count()` gives the same number, and the list is not used again.",
        ms: 14_000,
    },
    Part {
        title: "Check the tools crate",
        calls: &[
            ("search_text", "collect::<Vec<_>>().len()"),
            ("search_text", "needless_collect"),
        ],
        answer: "Nothing to change. Every list in this crate is used after it was counted.",
        ms: 9_000,
    },
    Part {
        title: "Check the view crate",
        calls: &[
            ("search_text", "collect::<Vec<_>>().len()"),
            ("read_text", "crates/argentum-view/src/find.rs"),
            ("read_text", "crates/argentum-view/src/panel.rs"),
        ],
        answer: "Two places collect only to count, `find.rs:88` and `panel.rs:140`. Both can use `count()`.",
        ms: 21_000,
    },
];

pub const RUN: &[Beat] = &[
    Beat::Think(
        "Three crates do not depend on each other here, so three helpers can look at the same time.",
        2_000,
    ),
    Beat::Help(PARTS),
    Beat::Next,
    Beat::Edit(&[
        (
            "crates/argentum-store/src/import.rs",
            1,
            1,
            "@@ -212,1 +212,1 @@\n-    let known = rows.collect::<Vec<_>>().len();\n+    let known = rows.count();",
        ),
        (
            "crates/argentum-view/src/find.rs",
            1,
            1,
            "@@ -88,1 +88,1 @@\n-    let found = hits.collect::<Vec<_>>().len();\n+    let found = hits.count();",
        ),
        (
            "crates/argentum-view/src/panel.rs",
            1,
            1,
            "@@ -140,1 +140,1 @@\n-    let open = tabs.collect::<Vec<_>>().len();\n+    let open = tabs.count();",
        ),
    ]),
    Beat::Next,
    Beat::Say(
        "The warning was in three more places, two of them in the view crate. Each one now counts without building a list first. The tools crate had none.",
    ),
];

impl Stage {
    /// All parts at the same time, step by step.
    pub(super) fn help(
        &mut self,
        chat: usize,
        run: RunId,
        parts: &[Part],
        (out, reasoning): (&mut Vec<(u64, AppEvent)>, &mut String),
        at: usize,
    ) {
        let helpers: Vec<Uuid> = parts.iter().map(|_| Uuid::new_v4()).collect();
        let trace = |id, within, tool: &str, summary: String| ToolTrace {
            id,
            run_id: run,
            tool_id: tool.into(),
            summary,
            result: ToolResultState::Running,
            duration_ms: None,
            within,
        };
        for (part, &helper) in parts.iter().zip(&helpers) {
            let mark = tool_mark(at, &helper.to_string());
            reasoning.push_str(&mark);
            let mark = AppEvent::AssistantReasoningDelta {
                run_id: run,
                text: mark,
            };
            let started = trace(helper, None, HELPER_TOOL, part.title.into());
            out.extend([(90, mark), (0, AppEvent::ToolStarted(started))]);
        }
        let mut finish = |out: &mut Vec<_>, pause, mut trace: ToolTrace, ms| {
            trace.result = ToolResultState::Succeeded;
            trace.duration_ms = Some(ms);
            out.push((pause, AppEvent::ToolFinished(trace.clone())));
            self.chats[chat].traces.push(trace);
        };
        let steps = parts.iter().map(|part| part.calls.len()).max();
        for step in 0..steps.unwrap_or_default() {
            let mut now = Vec::new();
            for (part, &helper) in parts.iter().zip(&helpers) {
                if let Some(&(tool, what)) = part.calls.get(step) {
                    let call = trace(Uuid::new_v4(), Some(helper), tool, what.into());
                    out.push((180, AppEvent::ToolStarted(call.clone())));
                    now.push(call);
                }
            }
            for call in now {
                finish(out, 700, call, 40);
            }
            for (part, &helper) in parts.iter().zip(&helpers) {
                if part.calls.len() == step + 1 {
                    let said = format!("{}\n\n{}", part.title, part.answer);
                    finish(out, 400, trace(helper, None, HELPER_TOOL, said), part.ms);
                }
            }
        }
    }
}
