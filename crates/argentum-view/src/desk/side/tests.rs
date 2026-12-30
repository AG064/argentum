// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    session_work::{SummarizedPart, SummaryText, WorkKind},
    ApprovalId, ApprovalScope, Capability, FileChangeKind, FileChangeOrigin, FileChangeRecord,
    FileSnapshotRef, RunId, Sha256Digest, TaskLifecycle, ToolResultState, ToolTrace,
};
use uuid::Uuid;

use super::super::tests::{at, Stage};
use super::*;
use crate::desk::News;

pub(in crate::desk) fn change(
    chat: SessionId,
    run_id: RunId,
    path: &str,
    before: &str,
    after: &str,
) -> FileChangeRecord {
    let kept = |text: &str| {
        (!text.is_empty()).then(|| FileSnapshotRef {
            digest: Sha256Digest(text.into()),
            size_bytes: 1,
            retained: true,
        })
    };
    FileChangeRecord {
        id: Uuid::new_v4(),
        change_set_id: Uuid::nil(),
        project_id: Uuid::nil(),
        session_id: chat,
        run_id,
        revision: 1,
        relative_path: path.into(),
        kind: FileChangeKind::Modified,
        origin: FileChangeOrigin::ToolCall,
        before: kept(before),
        after: kept(after),
        additions: 2,
        removals: 1,
        line_count_availability: Default::default(),
        restored_from: None,
        created_at: at(0),
    }
}

fn jobs(stage: &mut Stage) -> Vec<Job> {
    let out = std::mem::take(&mut stage.desk.out);
    out.into_iter()
        .filter_map(|order| match order {
            Order::Job(job) => Some(job),
            _ => None,
        })
        .collect()
}

fn report(stage: &mut Stage, report: Report) {
    stage.desk.news(News::Report(report), stage.now);
}

fn work(chat: SessionId) -> Report {
    Report::Work {
        chat,
        work: Ok(Box::new(SessionWork {
            session_id: chat,
            runs: Vec::new(),
            requests: Vec::new(),
            truncated: false,
        })),
    }
}

/// A chat where one run changed three files, and a second run one of them again.
fn edited(stage: &mut Stage) -> (SessionId, RunId, RunId) {
    let chat = stage.chat();
    let first = stage.send("Fix it");
    for (path, before, after) in [("a.rs", "1", "2"), ("new.rs", "", "n"), ("b.rs", "x", "y")] {
        let change = change(chat, first, path, before, after);
        stage.event(AppEvent::FileChangeRecorded(change));
    }
    stage.state(first, TaskLifecycle::Complete);
    let second = stage.send("Once more");
    stage.event(AppEvent::FileChangeRecorded(change(
        chat, second, "a.rs", "2", "3",
    )));
    stage.state(second, TaskLifecycle::Complete);
    stage.desk.out.clear();
    (chat, first, second)
}

#[test]
fn a_closed_panel_asks_for_nothing_and_an_open_one_never_piles_up() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    let run = stage.send("Go");
    let trace = ToolTrace {
        id: Uuid::new_v4(),
        run_id: run,
        tool_id: "read_text".into(),
        summary: "a.rs".into(),
        result: ToolResultState::Succeeded,
        duration_ms: Some(3),
        within: None,
    };
    stage.event(AppEvent::ToolFinished(trace.clone()));
    assert!(jobs(&mut stage).is_empty());

    stage.desk.show_side(Some(Tab::Work));
    assert_eq!(jobs(&mut stage), [Job::LoadWork { chat }]);
    // More happens before the answer is here. It is asked for once after it.
    stage.event(AppEvent::ToolFinished(trace.clone()));
    stage.event(AppEvent::ToolFinished(trace));
    assert!(jobs(&mut stage).is_empty());
    report(&mut stage, work(chat));
    assert!(stage.desk.side().work().is_some());
    assert_eq!(jobs(&mut stage), [Job::LoadWork { chat }]);
    report(&mut stage, work(chat));
    assert!(jobs(&mut stage).is_empty());

    // Another chat has its own.
    stage.desk.go_home();
    assert!(stage.desk.side().work().is_none());
    report(&mut stage, work(chat));
    assert!(stage.desk.side().work().is_none());
    let _ = WorkKind::Model;
}

#[test]
fn the_files_of_a_chat_and_of_a_run_are_told_apart() {
    let mut stage = Stage::new();
    let (_, first, second) = edited(&mut stage);
    let paths =
        |files: Vec<Changed>| -> Vec<String> { files.into_iter().map(|file| file.path).collect() };
    assert_eq!(
        paths(stage.desk.changed_files()),
        ["a.rs", "new.rs", "b.rs"]
    );
    assert_eq!(paths(stage.desk.changed_by(second)), ["a.rs"]);

    let of_first = stage.desk.changed_by(first);
    let earlier: Vec<_> = of_first
        .iter()
        .map(|file| stage.desk.earlier(file))
        .map(|file| (file.path, file.removes, file.later))
        .collect();
    assert_eq!(
        earlier,
        [
            ("a.rs".to_owned(), false, true),
            ("new.rs".to_owned(), true, false),
            ("b.rs".to_owned(), false, false),
        ]
    );
}

#[test]
fn files_go_back_after_a_question_that_names_them() {
    let mut stage = Stage::new();
    let (_, first, _) = edited(&mut stage);
    let files: Vec<_> = stage
        .desk
        .changed_by(first)
        .iter()
        .map(|file| stage.desk.earlier(file))
        .collect();
    stage.desk.put_back(files.clone());
    assert_eq!(stage.desk.side().back(), Some(&Back::Asks(files.clone())));
    assert!(jobs(&mut stage).is_empty());
    stage.desk.answer_back(false);
    assert_eq!(stage.desk.side().back(), None);

    stage.desk.put_back(files.clone());
    stage.desk.answer_back(true);
    assert_eq!(
        jobs(&mut stage),
        [Job::PutBack {
            files: files.clone()
        }]
    );
    // A second answer does nothing, and nothing else can start meanwhile.
    stage.desk.answer_back(true);
    stage.desk.put_back(files.clone());
    assert!(jobs(&mut stage).is_empty());

    // The runtime asks for its record. That is not a second question to the owner.
    let mut ask = |tool: &str, path: &str| -> ApprovalId {
        stage.approval(first, tool, path, Capability::WriteFiles)
    };
    ask("restore_file", "a.rs");
    let other = ask("restore_file", "secret.rs");
    let write = ask("write_text", "a.rs");
    let asked: Vec<_> = stage.desk.asks.iter().map(|ask| ask.id).collect();
    assert_eq!(asked, [other, write]);
    stage.desk.answer(other, Some(ApprovalScope::Once));

    let returned = Returned {
        done: files[1..].to_vec(),
        left: vec![("a.rs".into(), "It was changed since.".into())],
    };
    report(&mut stage, Report::Returned(returned.clone()));
    assert_eq!(stage.desk.side().back(), None);
    assert_eq!(stage.desk.take_returned(), Some(returned));
    let said = stage.desk.notice().map(|notice| notice.text.as_str());
    assert_eq!(said, Some("a.rs: It was changed since."));
    assert_eq!(stage.desk.take_returned(), None);
}

#[test]
fn one_file_that_only_gets_its_old_text_back_needs_no_question() {
    let mut stage = Stage::new();
    edited(&mut stage);
    let file = stage.desk.changed_files().remove(0);
    let earlier = stage.desk.earlier(&file);
    assert!(!earlier.later);
    stage.desk.put_back(vec![earlier.clone()]);
    assert_eq!(
        jobs(&mut stage),
        [Job::PutBack {
            files: vec![earlier]
        }]
    );
    report(&mut stage, Report::Returned(Returned::default()));

    // While a run works nothing can go back.
    stage.send("Go on");
    let earlier = stage.desk.earlier(&file);
    stage.desk.put_back(vec![earlier]);
    assert_eq!(stage.desk.side().back(), None);
}

#[test]
fn marks_stand_where_older_messages_were_summed_up() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    let first = stage.send("One");
    stage.state(first, TaskLifecycle::Complete);
    let at_run = |stage: &Stage, ix: usize| -> Vec<Uuid> {
        let marks = stage.desk.marks().into_iter();
        marks
            .filter(|(at, _)| *at == ix)
            .map(|(_, mark)| mark.id)
            .collect()
    };
    let mark = |run_id, second| CompactionMark {
        id: Uuid::new_v4(),
        session_id: chat,
        run_id,
        before: None,
        created_at: at(second),
        before_tokens: Some(148_000),
        after_tokens: Some(31_000),
        summary: SummaryText::default(),
        part: None,
        in_use: true,
        until: None,
    };
    // The owner asked for one after the first run.
    let own = mark(None, stage.now + 5_000);
    stage.event(AppEvent::SessionCompacted(Box::new(own.clone())));
    stage.event(AppEvent::SessionCompacted(Box::new(own.clone())));
    assert_eq!(at_run(&stage, 1), [own.id]);
    stage.now += 10_000;
    let second = stage.send("Two");
    assert_eq!(at_run(&stage, 1), [own.id]);
    assert!(at_run(&stage, 2).is_empty());
    // And one was needed for the run after it.
    let needed = mark(Some(second), stage.now + 20_000);
    stage.event(AppEvent::SessionCompacted(Box::new(needed.clone())));
    assert_eq!(at_run(&stage, 1), [own.id, needed.id]);
    assert_eq!(
        crate::panel::summed_up(&own),
        "Earlier messages summarized, 148k to 31k tokens"
    );
}

#[test]
fn summing_up_says_that_it_works_until_it_is_done() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.desk.sum_up(SummaryPart::Older, "");
    assert!(!stage.desk.is_summing(), "there is nothing to sum up yet");
    let run = stage.send("One");
    stage.state(run, TaskLifecycle::Complete);
    jobs(&mut stage);
    stage.desk.sum_up(SummaryPart::Older, " the names ");
    stage.desk.sum_up(SummaryPart::Older, "");
    let ask = SummaryAsk::new("the names", SummaryPart::Older);
    assert_eq!(jobs(&mut stage), [Job::SumUp { chat, ask }]);
    let progress = |phase: &str| AppEvent::ContextCompactionProgress {
        session_id: chat,
        operation_id: Uuid::nil(),
        phase: phase.into(),
    };
    stage.event(progress("model_work_started_usage_may_be_consumed"));
    stage.event(progress("settled"));
    assert!(stage.desk.is_summing(), "its report is not here yet");
    report(&mut stage, Report::SummedUp { chat, why: None });
    assert!(!stage.desk.is_summing());

    // A run that needs room says it on its own.
    stage.event(progress("model_work_started_usage_may_be_consumed"));
    assert!(stage.desk.is_summing());
    stage.event(progress("settled"));
    assert!(!stage.desk.is_summing());
}

#[test]
fn folders_and_files_of_the_project_open_and_say_why_not() {
    let mut stage = Stage::new();
    stage.desk.show_side(Some(Tab::Files));
    let chat = Some(stage.chat());
    let list = |path: &str| Order::Look {
        chat,
        what: AppCommand::ListWorkspaceDirectory { path: path.into() },
    };
    let seen = |stage: &mut Stage, event: AppEvent| {
        let seen = Ok(Box::new(event));
        stage.desk.news(News::Seen { chat, seen }, 0);
    };
    assert!(stage.desk.out.contains(&list("")));
    stage.desk.unfold("src", true);
    assert!(stage.desk.out.contains(&list("src")));
    let folder = AppEvent::WorkspaceDirectoryLoaded {
        path: "src".into(),
        entries: Vec::new(),
        truncated: true,
    };
    // One that somebody else asked for may be from another folder.
    stage.event(folder.clone());
    assert!(stage.desk.side().folder("src").is_none());
    seen(&mut stage, folder);
    assert!(stage.desk.side().folder("src").unwrap().more);

    stage.desk.look_into(Some("src/a.rs"));
    assert_eq!(stage.desk.side().file().unwrap().text, None);
    // An answer for a file that is no longer looked at is not shown.
    let loaded = |path: &str| AppEvent::WorkspaceFilePreviewLoaded {
        path: path.into(),
        text: Some("fn main() {}".into()),
        reason: String::new(),
    };
    seen(&mut stage, loaded("src/b.rs"));
    assert_eq!(stage.desk.side().file().unwrap().text, None);
    seen(&mut stage, loaded("src/a.rs"));
    let text = stage.desk.side().file().unwrap().text.clone().unwrap();
    assert_eq!(&*text.unwrap(), "fn main() {}");

    stage.desk.look_into(Some("gone.rs"));
    stage.desk.news(
        News::Seen {
            chat,
            seen: Err((
                Box::new(AppCommand::PreviewWorkspaceFile {
                    path: "gone.rs".into(),
                }),
                "the file does not exist".into(),
            )),
        },
        0,
    );
    let why = stage.desk.side().file().unwrap().text.clone().unwrap();
    assert_eq!(why.unwrap_err(), "The file does not exist.");
    assert_eq!(stage.desk.notice(), None);

    stage.desk.find_files(" note ");
    let found = |text: &str| {
        Report::FoundFiles(Found {
            chat,
            text: text.into(),
            files: vec!["note.txt".into()],
            more: false,
        })
    };
    report(&mut stage, found("not"));
    assert_eq!(stage.desk.side().found(), None);
    report(&mut stage, found("note"));
    assert_eq!(stage.desk.side().found().unwrap().files, ["note.txt"]);
    stage.desk.find_files("");
    assert_eq!(stage.desk.side().found(), None);
}

#[test]
fn the_file_of_a_chat_is_named_after_it() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    stage.workspace(Some(chat));
    assert_eq!(stage.desk.file_name(chat), "Argentum First.json");
    let name = file_name("Why? a/b\\c: \"d\"");
    assert_eq!(name, "Argentum Why a b c d.json");
    assert_eq!(file_name("..."), "Argentum.json");
    assert!(file_name(&"long ".repeat(40)).chars().count() < 80);
}

#[test]
fn a_part_of_a_chat_is_summed_up_and_taken_back() {
    let mut stage = Stage::new();
    let chat = stage.chat();
    let runs: Vec<RunId> = (0..4).map(|_| Uuid::new_v4()).collect();
    let texts = [
        (runs[0], "one"),
        (runs[1], "two"),
        (runs[2], "three"),
        (runs[3], "four"),
    ];
    stage.stored(&texts, |_| {});
    let places = |stage: &Stage| -> (String, String) {
        let sums = stage.desk.sums_at();
        let line = |yes: Vec<bool>| yes.iter().map(|yes| if *yes { 'x' } else { '-' }).collect();
        let (to, from) = sums.into_iter().unzip();
        (line(to), line(from))
    };
    // Nothing stands before the first one.
    assert_eq!(places(&stage), ("-xxx".into(), "xxxx".into()));
    assert_eq!(stage.desk.sums(SummaryPart::Older), None);
    assert_eq!(stage.desk.sums(SummaryPart::Before(runs[2])), Some(2));
    assert_eq!(stage.desk.sums(SummaryPart::From(runs[1])), Some(3));

    stage.desk.sum_up(SummaryPart::Before(runs[0]), "");
    assert!(jobs(&mut stage).is_empty());
    stage.desk.sum_up(SummaryPart::From(runs[2]), "names");
    let ask = SummaryAsk::new("names", SummaryPart::From(runs[2]));
    assert_eq!(jobs(&mut stage), [Job::SumUp { chat, ask }]);
    assert_eq!(places(&stage), ("----".into(), "----".into()));

    let part = CompactionMark {
        id: Uuid::new_v4(),
        session_id: chat,
        run_id: None,
        before: None,
        created_at: at(stage.now),
        before_tokens: Some(12_000),
        after_tokens: Some(2_000),
        summary: SummaryText::default(),
        part: Some(SummarizedPart {
            first: runs[2],
            last: runs[3],
            messages: 2,
        }),
        in_use: true,
        until: Some(runs[3]),
    };
    stage.event(AppEvent::SessionCompacted(Box::new(part.clone())));
    report(&mut stage, Report::SummedUp { chat, why: None });
    let again = Order::App(AppCommand::SelectSession { session_id: chat });
    assert!(
        std::mem::take(&mut stage.desk.out).contains(&again),
        "the chat is read again"
    );
    assert_eq!(places(&stage), ("-x--".into(), "xx--".into()));
    let marks = stage.desk.marks();
    assert_eq!(marks[0].0, 4, "it stands after its last message");
    assert_eq!(
        crate::panel::summed_up(marks[0].1),
        "The 2 messages above summarized, 12k to 2k tokens"
    );

    // One of the start stands in front of the message it was asked for.
    let start = CompactionMark {
        id: Uuid::new_v4(),
        before: Some(runs[1]),
        part: None,
        until: Some(runs[0]),
        ..part.clone()
    };
    let both = [start.clone(), part.clone()];
    stage.stored(&texts, |chat| chat.compactions = both.to_vec());
    let marks = stage.desk.marks().into_iter();
    let mut marks: Vec<_> = marks.map(|(ix, mark)| (ix, mark.id)).collect();
    marks.sort_by_key(|(ix, _)| *ix);
    assert_eq!(marks, [(1, start.id), (4, part.id)]);
    assert_eq!(places(&stage), ("----".into(), "-x--".into()));

    assert!(stage.desk.can_take_back(part.id));
    stage.desk.out.clear();
    stage.desk.take_back(part.id);
    let order = AppCommand::TakeBackSummary {
        session_id: chat,
        summary_id: part.id,
    };
    assert_eq!(
        std::mem::take(&mut stage.desk.out),
        [Order::App(order.clone())]
    );
    assert_eq!(places(&stage), ("--xx".into(), "-xxx".into()));
    // It did not work, so the chat is read again.
    stage.desk.news(
        News::Failed {
            order: Box::new(order),
            error: "the session still works; stop it or wait for it first".into(),
        },
        stage.now,
    );
    assert!(std::mem::take(&mut stage.desk.out).contains(&again));
    stage.stored(&texts, |chat| chat.compactions = both.to_vec());
    assert_eq!(places(&stage), ("----".into(), "-x--".into()));
    // Another device took it back.
    stage.stored(&texts, |chat| chat.compactions = vec![start.clone()]);
    assert_eq!(stage.desk.marks().len(), 1);
}
