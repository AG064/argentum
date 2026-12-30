// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    now,
    session_work::{CompactionMark, SummarizedPart, SummaryText},
    ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId,
};

use super::*;
use crate::ContextSource;

struct Stage {
    _folder: tempfile::TempDir,
    store: Store,
    workspace: String,
    project: ProjectId,
    session: SessionId,
}

impl Stage {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open_in_memory().unwrap();
        let opened = store.resolve_workspace(folder.path()).unwrap();
        let project = opened.snapshot.project.id;
        store.set_context_access(project, "a").unwrap();
        Self {
            _folder: folder,
            store,
            workspace: opened.workspace_key,
            project,
            session: opened.snapshot.active_session_id.unwrap(),
        }
    }

    fn talk(&self, text: &str) -> RunId {
        let run = RunId::new_v4();
        for (role, text) in [
            (ConversationRole::User, text.to_owned()),
            (ConversationRole::Assistant, format!("re: {text}")),
        ] {
            self.store
                .append_conversation_message(&ConversationMessage {
                    id: MessageId::new_v4(),
                    project_id: self.project,
                    session_id: self.session,
                    run_id: run,
                    role,
                    text,
                    reasoning: String::new(),
                    usage: None,
                    profile_id: String::new(),
                    model: String::new(),
                    status: ConversationMessageStatus::Complete,
                    created_at: now(),
                })
                .unwrap();
        }
        run
    }

    /// Sums up a message and all after it, and writes the line for the chat.
    fn sum_up(&self, first: RunId, text: &str) -> Result<Uuid, StoreError> {
        let id = Uuid::new_v4();
        let runs = self.store.runs_from(self.project, self.session, first)?;
        let token = self
            .store
            .summary_snapshot(self.project, self.session)?
            .token;
        self.store.summarize_part_if(
            token,
            &NewPart {
                id,
                project: self.project,
                session: self.session,
                runs: &runs,
                access: "a",
                text,
            },
            || true,
        )?;
        self.store.record_compaction(
            self.project,
            &CompactionMark {
                id,
                session_id: self.session,
                run_id: None,
                before: None,
                created_at: now(),
                before_tokens: None,
                after_tokens: None,
                summary: SummaryText::default(),
                part: Some(SummarizedPart {
                    first,
                    last: runs[runs.len() - 1],
                    messages: u32::try_from(runs.len()).unwrap(),
                }),
                in_use: false,
                until: None,
            },
        )?;
        Ok(id)
    }

    /// What the model reads of a session, without the answers.
    fn read_in(&self, session: SessionId) -> Vec<String> {
        let window = self.store.context_sources(self.project, session).unwrap();
        let sources = window.sources.into_iter();
        sources
            .filter_map(|source| match source {
                ContextSource::Legacy {
                    text,
                    role: ConversationRole::User,
                    ..
                } => Some(text),
                ContextSource::Summary { text, .. } => Some(format!("({text})")),
                _ => None,
            })
            .collect()
    }

    fn read(&self) -> Vec<String> {
        self.read_in(self.session)
    }

    fn take_back(&self, id: Uuid) -> Result<(), StoreError> {
        self.store.take_back_summary(self.project, self.session, id)
    }

    /// The lines in the chat, and which of them can be taken back.
    fn marks(&self) -> Vec<(Uuid, bool)> {
        let chat = self
            .store
            .conversation_snapshot(self.project, self.session)
            .unwrap();
        let marks = chat.compactions.iter();
        marks.map(|mark| (mark.id, mark.in_use)).collect()
    }
}

#[test]
fn a_summary_stands_in_the_place_of_its_messages_until_it_is_taken_back() {
    let stage = Stage::new();
    stage.talk("one");
    let second = stage.talk("two");
    let third = stage.talk("three");
    let id = stage.sum_up(second, "2 and 3").unwrap();
    stage.talk("four");
    assert_eq!(stage.read(), ["one", "(2 and 3)", "four"]);
    assert_eq!(stage.marks(), [(id, true)]);
    // Everything is still in the chat.
    let chat = stage
        .store
        .conversation_snapshot(stage.project, stage.session)
        .unwrap();
    assert_eq!(chat.messages.len(), 8);
    // It cannot begin inside of itself.
    assert!(stage.sum_up(third, "3").is_err());

    stage.take_back(id).unwrap();
    assert_eq!(stage.read(), ["one", "two", "three", "four"]);
    assert_eq!(stage.marks(), []);
    assert!(stage.take_back(id).is_err());
}

#[test]
fn a_later_summary_takes_an_earlier_one_in_and_gives_it_back() {
    let stage = Stage::new();
    let first = stage.talk("one");
    let second = stage.talk("two");
    let inner = stage.sum_up(second, "2").unwrap();
    stage.talk("three");
    let outer = stage.sum_up(first, "1 to 3").unwrap();
    assert_eq!(stage.read(), ["(1 to 3)"]);
    assert_eq!(stage.marks(), [(outer, true)]);
    assert!(stage.take_back(inner).is_err());
    stage.take_back(outer).unwrap();
    assert_eq!(stage.read(), ["one", "(2)", "three"]);
    assert_eq!(stage.marks(), [(inner, true)]);
}

#[test]
fn messages_come_back_when_one_of_them_leaves() {
    let stage = Stage::new();
    let first = stage.talk("one");
    let second = stage.talk("two");
    let id = stage.sum_up(first, "1 and 2").unwrap();
    let store = &stage.store;
    store.go_back(stage.project, stage.session, second).unwrap();
    assert_eq!(stage.read(), ["one"]);
    assert_eq!(stage.marks(), []);
    store.bring_back(stage.project, stage.session).unwrap();
    assert_eq!(stage.read(), ["(1 and 2)"]);

    let keep = |left_out| {
        store
            .keep_from_model(stage.project, stage.session, first, left_out)
            .unwrap();
    };
    keep(true);
    assert_eq!(stage.read(), ["two"]);
    keep(false);
    assert_eq!(stage.read(), ["(1 and 2)"]);
    assert_eq!(stage.marks(), [(id, true)]);
}

#[test]
fn other_access_rules_read_the_messages_themselves() {
    let stage = Stage::new();
    let first = stage.talk("one");
    stage.sum_up(first, "1").unwrap();
    stage.store.set_context_access(stage.project, "b").unwrap();
    assert_eq!(stage.read(), ["one"]);
    assert_eq!(stage.marks(), []);
    stage.store.set_context_access(stage.project, "a").unwrap();
    assert_eq!(stage.read(), ["(1)"]);
}

#[test]
fn a_new_session_from_here_takes_the_messages_and_not_the_summary() {
    let stage = Stage::new();
    let first = stage.talk("one");
    stage.talk("two");
    stage.sum_up(first, "1 and 2").unwrap();
    let (next, _) = stage
        .store
        .create_session_fork_with_event(
            &stage.workspace,
            stage.project,
            stage.session,
            "Next",
            None,
            None,
        )
        .unwrap();
    assert_eq!(stage.read_in(next.id), ["one", "two"]);
}

#[test]
fn nothing_is_stored_when_the_session_changed_or_the_text_is_too_long() {
    let stage = Stage::new();
    let run = stage.talk("one");
    let token = |stage: &Stage| {
        let snapshot = stage.store.summary_snapshot(stage.project, stage.session);
        snapshot.unwrap().token
    };
    let part = |text: &str, token, runs: &[RunId], active: bool| {
        stage.store.summarize_part_if(
            token,
            &NewPart {
                id: Uuid::new_v4(),
                project: stage.project,
                session: stage.session,
                runs,
                access: "a",
                text,
            },
            || active,
        )
    };
    let before = token(&stage);
    stage.talk("two");
    assert!(part("1", before, &[run], true).is_err());
    assert!(part("1", token(&stage), &[run], false).is_err());
    assert!(part("1", token(&stage), &[RunId::new_v4()], true).is_err());
    assert!(part("1", token(&stage), &[], true).is_err());
    let long = "x".repeat(MAX_PART_TEXT_BYTES + 1);
    assert!(part(&long, token(&stage), &[run], true).is_err());
    assert_eq!(stage.read(), ["one", "two"]);
}
