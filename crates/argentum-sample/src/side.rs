// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What the panel shows of the sample: a folder with a few files, the work of its runs,
//! and files that can be put back.

use argentum_view::{
    desk::{Earlier, Found, Heard, News, Returned},
    domain::{
        AppCommand, AppEvent, BrowserBlock, BrowserBlockKind, BrowserPage, BrowserPageState,
        ChangeRecoverySnapshot, FileChangeId, FileChangeKind, FileChangeOrigin, FileChangeRecord,
        FileSnapshotRef, GitDiffSnapshot, GitViewState, RunId, SessionId, SessionModelUsage,
        Sha256Digest, ToolTrace, WorkspaceEntry,
        session_work::{
            CompactionMark, PutBack, RequestWork, RunWork, SessionWork, SummarizedPart,
            SummaryText, WorkKind, WorkPiece,
        },
        summary_ask::SummaryPart,
    },
    jobs::{Job, Report},
    panel::{Filled, Part, changed},
};
use time::Duration;
use uuid::Uuid;

use super::{Script, Stage, at_once};

/// What the sample answers on the side, a few words at a time.
const ON_THE_SIDE: &str = "It reads the whole file into memory first, so the time \
grows with its size. `read_lines` hands over one line at a time instead:\n\n\
- memory stays flat\n\
- the first session shows at once\n\n\
Nothing else in the project calls the old function.";

fn answer_aside(chat: SessionId, id: u64, question: &str) -> Script {
    let news = |pause, heard| (pause, News::Report(Report::Aside { chat, id, heard }));
    let mut script = vec![news(200, Heard::Thinking)];
    if question.contains("fail") {
        let why = "the model did not answer in time".to_owned();
        script.push(news(400, Heard::Failed(why)));
        return script;
    }
    let words = ON_THE_SIDE.split_inclusive(' ').collect::<Vec<_>>();
    let parts = words.chunks(4).enumerate();
    script.extend(parts.map(|(ix, part)| {
        let pause = if ix == 0 { 700 } else { 45 };
        news(pause, Heard::Text(part.concat()))
    }));
    script.push(news(0, Heard::Done));
    script
}

const IMPORT: &str = include_str!("import.rs.txt");

/// Paths, and what is in the files that can be looked at.
/// A web page. One "nowhere" is not found.
fn page(url: &str) -> BrowserPage {
    use BrowserBlockKind::{Code, Heading1, Heading2, ListItem, Paragraph, Quote};
    let blocks: &[(BrowserBlockKind, &str)] = &[
        (Heading1, "Transactions"),
        (
            Paragraph,
            "Every write needs a transaction. Without one of your own, the database opens one for each statement and waits for the disk **every time**.",
        ),
        (Heading2, "Many rows at once"),
        (
            Paragraph,
            "Begin once, write all rows, and commit once. A reader sees the old rows until the commit, and then all the new ones. See [how readers wait](https://example.com/waiting).",
        ),
        (
            Code,
            "BEGIN IMMEDIATE;\nINSERT INTO session VALUES (1, 'one');\nINSERT INTO session VALUES (2, 'two');\nCOMMIT;",
        ),
        (Heading2, "Kinds"),
        (ListItem, "`DEFERRED` locks when it first writes"),
        (
            ListItem,
            "`IMMEDIATE` locks at once, so a writer waits at the start",
        ),
        (ListItem, "`EXCLUSIVE` keeps readers out as well"),
        (Quote, "Keep a transaction short. Others wait for its end."),
        (Heading2, "When it fails"),
        (
            Paragraph,
            "A failed statement does not end the transaction. Roll it back yourself, or the next one starts inside it.",
        ),
    ];
    let there = !url.contains("nowhere");
    let blocks = blocks
        .iter()
        .filter(|_| there)
        .map(|(kind, text)| BrowserBlock {
            kind: *kind,
            markdown: (*text).to_owned(),
            text: (*text).to_owned(),
        });
    BrowserPage {
        state: if there {
            BrowserPageState::Ready
        } else {
            BrowserPageState::Failed
        },
        message: if there {
            ""
        } else {
            "The page could not be reached."
        }
        .to_owned(),
        url: if url.contains("://") {
            url.to_owned()
        } else {
            format!("https://{url}")
        },
        asked: url.to_owned(),
        title: "Transactions".to_owned(),
        blocks: blocks.collect(),
        truncated: false,
    }
}

const FILES: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"2\"\n",
    ),
    (
        "README.md",
        "# argentum\n\nImports sessions and keeps them.\n",
    ),
    (
        "crates/argentum-store/Cargo.toml",
        "[package]\nname = \"argentum-store\"\n",
    ),
    ("crates/argentum-store/src/import.rs", IMPORT),
    (
        "crates/argentum-store/src/lib.rs",
        "mod import;\nmod progress;\n",
    ),
    (
        "crates/argentum-store/src/progress.rs",
        "pub struct Progress {\n    value: AtomicUsize,\n}\n",
    ),
    (
        "crates/argentum-store/tests/import_tests.rs",
        "#[test]\nfn progress_never_goes_back() {\n    let seen = import_in(&[1, 700, 3]);\n}\n",
    ),
    ("crates/argentum-ui/src/lib.rs", "pub mod window;\n"),
    ("docs/IMPORT.md", ""),
];

/// A state of a file, which only has to differ from the others.
pub(super) fn state(path: &str, number: u32) -> Option<FileSnapshotRef> {
    Some(FileSnapshotRef {
        digest: Sha256Digest(format!("{path} {number}")),
        size_bytes: 1,
        retained: true,
    })
}

fn entries(folder: &str) -> Vec<WorkspaceEntry> {
    let within = |path: &'static str| match folder {
        "" => Some(path),
        folder => path.strip_prefix(folder)?.strip_prefix('/'),
    };
    let mut entries: Vec<WorkspaceEntry> = Vec::new();
    for (path, text) in FILES {
        let Some(rest) = within(path) else { continue };
        let (name, directory) = match rest.split_once('/') {
            Some((name, _)) => (name, true),
            None => (rest, false),
        };
        if entries.iter().all(|known| known.name != name) {
            entries.push(WorkspaceEntry {
                path: if folder.is_empty() {
                    name.into()
                } else {
                    format!("{folder}/{name}")
                },
                name: name.into(),
                directory,
                size_bytes: if directory { 0 } else { text.len() as u64 },
            });
        }
    }
    entries.sort_by_key(|entry| (!entry.directory, entry.name.clone()));
    entries
}

impl Stage {
    /// Commands of the panel. Nothing where a command is not one of them.
    pub(super) fn side_command(&self, command: &AppCommand) -> Option<Vec<AppEvent>> {
        let event = match command {
            AppCommand::ListWorkspaceDirectory { path } => AppEvent::WorkspaceDirectoryLoaded {
                path: path.clone(),
                entries: if self.chats.is_empty() {
                    Vec::new()
                } else {
                    entries(path)
                },
                truncated: false,
            },
            AppCommand::BrowserNavigate { url } => AppEvent::BrowserPageLoaded(page(url)),
            AppCommand::PreviewWorkspaceFile { path } => {
                let text = FILES.iter().find(|(known, _)| known == path);
                AppEvent::WorkspaceFilePreviewLoaded {
                    path: path.clone(),
                    text: text.map(|(_, text)| (*text).to_owned()),
                    reason: String::new(),
                }
            }
            AppCommand::LoadGitFileDiff { path } => {
                let known = self.diffs.values().find(|(known, _)| known == path);
                AppEvent::GitDiffLoaded(GitDiffSnapshot {
                    state: GitViewState::Ready,
                    message: String::new(),
                    path: path.clone(),
                    diff: known.map_or_else(String::new, |(_, diff)| (*diff).to_owned()),
                    truncated: false,
                })
            }
            AppCommand::LoadChangeRecovery => {
                AppEvent::ChangeRecoverySnapshotLoaded(ChangeRecoverySnapshot {
                    operations: Vec::new(),
                    recovery_required: false,
                })
            }
            _ => return None,
        };
        Some(vec![event])
    }

    /// Jobs of the panel.
    pub(super) fn side_job(&mut self, job: &Job) -> Option<Script> {
        let report = match job {
            Job::LoadWork { chat } => Report::Work {
                chat: *chat,
                work: Ok(Box::new(self.work_of(*chat))),
            },
            Job::LoadContext { chat } => Report::Context {
                chat: *chat,
                filled: Ok(self.filled(*chat)),
                used: vec![SessionModelUsage {
                    model: "deepseek-flash".into(),
                    input_tokens: 596_000,
                    cached_input_tokens: 464_900,
                    output_tokens: 16_400,
                    total_tokens: 612_400,
                }],
            },
            Job::LoadChange { first, last } => Report::Change {
                first: *first,
                last: *last,
                lines: self.lines(*first, *last),
            },
            Job::Export { path, .. } => Report::Exported {
                path: path.clone(),
                trouble: None,
            },
            Job::PutBack { files } => return Some(self.put_back(files)),
            Job::FindFiles { chat, text } => {
                let wanted = text.to_lowercase();
                let files = FILES.iter().map(|(path, _)| (*path).to_owned());
                Report::FoundFiles(Found {
                    chat: *chat,
                    text: text.clone(),
                    files: files
                        .filter(|path| path.to_lowercase().contains(&wanted))
                        .collect(),
                    more: false,
                })
            }
            Job::Ask {
                chat, id, question, ..
            } => return Some(answer_aside(*chat, *id, question)),
            Job::SumUp { chat, ask } => {
                let mark = self.sum_up(self.place(*chat)?, ask.part);
                return Some(vec![
                    (
                        1_600,
                        News::Event(Box::new(AppEvent::SessionCompacted(Box::new(mark)))),
                    ),
                    (
                        0,
                        News::Report(Report::SummedUp {
                            chat: *chat,
                            why: None,
                        }),
                    ),
                ]);
            }
            _ => return None,
        };
        Some(vec![(0, News::Report(report))])
    }

    /// Puts a summary in the place of messages of a chat.
    fn sum_up(&mut self, chat: usize, asked: SummaryPart) -> CompactionMark {
        let chat = &mut self.chats[chat];
        let mut runs: Vec<_> = chat.messages.iter().map(|message| message.run_id).collect();
        runs.dedup();
        let at = |run| runs.iter().position(|one| *one == run).unwrap_or(0);
        let before = match asked {
            SummaryPart::Older => runs.len().saturating_sub(1),
            SummaryPart::Before(run) => at(run),
            SummaryPart::From(_) => 0,
        };
        let part = match asked {
            SummaryPart::From(run) => runs.last().map(|last| SummarizedPart {
                first: run,
                last: *last,
                messages: u32::try_from(runs.len() - at(run)).unwrap_or(1),
            }),
            _ => None,
        };
        let mark = CompactionMark {
            id: Uuid::new_v4(),
            session_id: chat.id,
            run_id: None,
            before: match asked {
                SummaryPart::Before(run) => Some(run),
                _ => None,
            },
            created_at: self.now,
            before_tokens: Some(148_200),
            after_tokens: Some(if part.is_some() { 96_500 } else { 31_400 }),
            summary: SummaryText {
                objective: "Make the session import fast and show how far it is.".into(),
                decisions: vec![
                    "The import runs in one transaction.".into(),
                    "Progress is reported every 200 rows.".into(),
                ],
                done: vec![
                    "import.rs opens one transaction for all rows.".into(),
                    "All 218 tests of the store pass.".into(),
                ],
                open: vec!["The window does not show the progress yet.".into()],
            },
            part,
            in_use: true,
            until: match part {
                Some(part) => Some(part.last),
                None => before
                    .checked_sub(1)
                    .and_then(|last| runs.get(last).copied()),
            },
        };
        // The new one takes in those of the same messages.
        let taken = |known: &CompactionMark| match (known.part, part) {
            (Some(known), Some(part)) => at(known.first) >= at(part.first),
            (Some(known), None) => at(known.last) < before,
            _ => false,
        };
        chat.marks.retain(|known| !taken(known));
        for known in &mut chat.marks {
            known.in_use &= part.is_some() || known.part.is_some();
        }
        chat.marks.push(mark.clone());
        mark
    }

    fn lines(&self, first: FileChangeId, last: FileChangeId) -> Result<String, String> {
        let one = |id| self.diffs.get(&id).map(|(_, diff)| (*diff).to_owned());
        match (one(first), one(last)) {
            (Some(lines), _) if first == last => Ok(lines),
            (Some(lines), Some(more)) => Ok(format!("{lines}\n{more}")),
            _ => Err("The earlier version is no longer kept.".into()),
        }
    }

    pub(super) fn put_back(&mut self, files: &[Earlier]) -> Script {
        let mut script = Script::new();
        let mut returned = Returned::default();
        for file in files {
            let PutBack::Change(id) = file.what else {
                continue;
            };
            let known = self.chats.iter().position(|chat| {
                let mut files = chat.files.iter();
                files.any(|change| change.id == id)
            });
            let Some(chat) = known.map(|chat| &mut self.chats[chat]) else {
                continue;
            };
            let first = chat.files.iter().find(|change| change.id == id);
            let last = chat
                .files
                .iter()
                .rfind(|one| one.relative_path == file.path);
            let (Some(first), Some(last)) = (first, last) else {
                continue;
            };
            let change = FileChangeRecord {
                id: Uuid::new_v4(),
                kind: if first.before.is_none() {
                    FileChangeKind::Deleted
                } else {
                    FileChangeKind::Modified
                },
                origin: FileChangeOrigin::Restore,
                before: last.after.clone(),
                after: first.before.clone(),
                additions: last.removals,
                removals: last.additions,
                restored_from: Some(id),
                ..last.clone()
            };
            returned.done.push(Earlier {
                path: file.path.clone(),
                what: PutBack::Change(change.id),
                removes: false,
                later: false,
            });
            chat.files.push(change.clone());
            script.push(at_once(AppEvent::FileChangeRecorded(change)));
        }
        script.push((0, News::Report(Report::Returned(returned))));
        script
    }

    /// How much of the context the runs of a chat take, by what was said and done.
    fn weights(&self, chat: SessionId) -> Vec<(RunId, u64)> {
        let mut runs: Vec<(RunId, u64)> = Vec::new();
        let Some(chat) = self.place(chat).map(|chat| &self.chats[chat]) else {
            return runs;
        };
        for message in &chat.messages {
            let size = message.text.len() as u64;
            match runs.last_mut() {
                Some((run, sum)) if *run == message.run_id => *sum += size,
                _ => runs.push((message.run_id, size)),
            }
        }
        for (run, sum) in &mut runs {
            *sum += 700 * chat.traces.iter().filter(|one| one.run_id == *run).count() as u64;
        }
        runs
    }

    fn filled(&self, chat: SessionId) -> Filled {
        let here = self.place(chat).map(|chat| &self.chats[chat]);
        let summed = here.is_some_and(|chat| !chat.marks.is_empty());
        let mut parts = if summed {
            vec![
                (Part::Tools, 12_100),
                (Part::Chat, 9_300),
                (Part::Instructions, 8_200),
                (Part::Summary, 1_800),
            ]
        } else {
            vec![
                (Part::Chat, 31_800),
                (Part::Tools, 12_100),
                (Part::Instructions, 8_200),
            ]
        };
        let mut runs = self.weights(chat);
        let share = |sum: u64, of: u64, tokens: u64| tokens * sum / of.max(1);
        let sum = |runs: &[(RunId, u64)]| runs.iter().map(|(_, size)| size).sum::<u64>();
        let all = sum(&runs);
        runs.retain(|(run, _)| here.is_some_and(|chat| !chat.left_out.contains(run)));
        let read = sum(&runs);
        for (part, tokens) in &mut parts {
            if *part == Part::Chat {
                *tokens = share(read, all, *tokens);
                for (_, size) in &mut runs {
                    *size = share(*size, read, *tokens);
                }
            }
        }
        Filled {
            used: parts.iter().map(|(_, tokens)| tokens).sum(),
            window: 128_000,
            parts,
            summed_up: summed,
            left_out: 0,
            runs,
        }
    }

    /// The tools of each run, with what the model and the owner did between them.
    fn work_of(&self, session_id: SessionId) -> SessionWork {
        let mut work = SessionWork {
            session_id,
            runs: Vec::new(),
            requests: Vec::new(),
            truncated: false,
        };
        let Some(chat) = self.place(session_id).map(|chat| &self.chats[chat]) else {
            return work;
        };
        let mut runs: Vec<Uuid> = chat.messages.iter().map(|one| one.run_id).collect();
        runs.dedup();
        let mut sent = 6_200;
        for run in runs {
            let mut at = 0;
            let mut pieces = Vec::new();
            let mut add = |what: WorkKind, ms: u64| {
                pieces.push(WorkPiece {
                    what,
                    from_ms: at,
                    to_ms: at + ms,
                });
                at += ms;
            };
            let tools: Vec<&ToolTrace> = chat
                .traces
                .iter()
                .filter(|trace| trace.run_id == run)
                .collect();
            for (ix, trace) in tools.iter().enumerate() {
                let thinks = 2_400 + 1_300 * (ix as u64 % 3);
                add(WorkKind::Model, thinks);
                work.requests.push(RequestWork {
                    run_id: run,
                    ended_at: self.now,
                    took_ms: Some(thinks),
                    profile_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    side: None,
                    input_tokens: sent + 1_900 + 600 * (ix as u64 % 4),
                    cached_input_tokens: sent,
                    output_tokens: 210 + 90 * (ix as u64 % 5),
                    reasoning_tokens: 0,
                });
                sent += 1_900 + 600 * (ix as u64 % 4);
                if trace.tool_id == "execute_shell" {
                    add(WorkKind::Waiting, 7_300);
                }
                let ms = trace.duration_ms.unwrap_or(4_000).max(300);
                add(WorkKind::Tool((*trace).clone()), ms);
            }
            let ended = !self.held.iter().any(|held| held.run == run);
            let mut times = chat.messages.iter().filter(|one| one.run_id == run);
            let took = match (times.next(), times.next_back()) {
                (Some(asked), Some(reply)) => {
                    (reply.created_at - asked.created_at).whole_milliseconds()
                }
                _ => 0,
            };
            if ended {
                add(WorkKind::Model, 3_800);
                // The rest of the time the chat names went into the answer.
                let rest = (took as u64).saturating_sub(pieces.last().map_or(0, |one| one.to_ms));
                if let Some(last) = pieces.last_mut() {
                    last.to_ms += rest;
                    at = last.to_ms;
                }
            }
            work.runs.push(RunWork {
                run_id: run,
                began_at: self.now - Duration::minutes(3),
                total_ms: at,
                ended,
                pieces,
            });
        }
        work
    }

    /// The files that Git lists: those the chats changed.
    pub(super) fn git_paths(&self) -> Vec<String> {
        let Some(chat) = self.chats.get(1) else {
            return Vec::new();
        };
        changed(&chat.files)
            .into_iter()
            .map(|file| file.path)
            .collect()
    }
}
