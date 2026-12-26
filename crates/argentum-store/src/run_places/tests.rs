// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use argentum_domain::{
    ConversationMessage, ConversationMessageStatus, ConversationRole, MessageId,
    SessionArchiveFilter,
};

use super::*;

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
        Self {
            _folder: folder,
            store,
            workspace: opened.workspace_key,
            project: opened.snapshot.project.id,
            session: opened.snapshot.active_session_id.unwrap(),
        }
    }

    fn write(&self, session: SessionId, run: RunId, role: ConversationRole, text: &str) {
        self.store
            .append_conversation_message(&ConversationMessage {
                id: MessageId::new_v4(),
                project_id: self.project,
                session_id: session,
                run_id: run,
                role,
                text: text.into(),
                reasoning: String::new(),
                usage: None,
                profile_id: String::new(),
                model: String::new(),
                status: ConversationMessageStatus::Complete,
                created_at: now(),
            })
            .unwrap();
    }

    /// A message and its reply.
    fn talk(&self, session: SessionId, text: &str) -> RunId {
        let run = RunId::new_v4();
        self.write(session, run, ConversationRole::User, text);
        self.write(
            session,
            run,
            ConversationRole::Assistant,
            &format!("re: {text}"),
        );
        run
    }

    fn sent(&self, session: SessionId) -> Vec<String> {
        let snapshot = self
            .store
            .conversation_snapshot(self.project, session)
            .unwrap();
        let sent = snapshot.messages.into_iter();
        sent.filter(|message| message.role == ConversationRole::User)
            .map(|message| message.text)
            .collect()
    }

    /// What the model reads.
    fn read(&self, session: SessionId) -> Vec<String> {
        let window = self.store.context_sources(self.project, session).unwrap();
        window
            .sources
            .into_iter()
            .filter_map(|source| match source {
                crate::ContextSource::Legacy {
                    text,
                    role: ConversationRole::User,
                    ..
                } => Some(text),
                _ => None,
            })
            .collect()
    }

    fn taken_back(&self) -> Option<TakenBack> {
        self.store
            .conversation_snapshot(self.project, self.session)
            .unwrap()
            .taken_back
    }

    fn fork(&self, from: SessionId, through: Option<RunId>) -> SessionId {
        let (session, _) = self
            .store
            .create_session_fork_with_event(
                &self.workspace,
                self.project,
                from,
                "Next",
                None,
                through,
            )
            .unwrap();
        session.id
    }
}

#[test]
fn going_back_takes_a_message_and_all_after_it_out_of_the_chat() {
    let stage = Stage::new();
    let (chat, project) = (stage.session, stage.project);
    stage.talk(chat, "one");
    let two = stage.talk(chat, "two");
    stage.talk(chat, "three");
    assert_eq!(stage.store.go_back(project, chat, two).unwrap(), 2);
    assert_eq!(stage.sent(chat), ["one"]);
    assert_eq!(stage.read(chat), ["one"]);
    let page = stage
        .store
        .history_page(project, chat, None, false)
        .unwrap();
    assert_eq!(page.messages.len(), 2);
    let export = stage.store.export_session(chat).unwrap();
    assert_eq!(export["messages"].as_array().unwrap().len(), 2);
    let found = stage
        .store
        .list_sessions(project, "three", SessionArchiveFilter::All, 10, None)
        .unwrap();
    assert!(found.rows.is_empty(), "what was taken back is not found");
    assert_eq!(
        stage.taken_back(),
        Some(TakenBack {
            messages: 2,
            at: None
        })
    );
    assert!(
        stage.store.go_back(project, chat, two).is_err(),
        "it is no longer there"
    );
    assert_eq!(stage.store.bring_back(project, chat).unwrap(), 2);
    assert_eq!(stage.sent(chat), ["one", "two", "three"]);
    assert_eq!(stage.taken_back(), None);
    assert!(stage.store.bring_back(project, chat).is_err());
}

#[test]
fn a_message_that_was_sent_again_and_the_first_one_can_change_places() {
    let stage = Stage::new();
    let (chat, project) = (stage.session, stage.project);
    let first = stage.talk(chat, "Import is slow");
    stage.talk(chat, "And now?");
    stage.store.go_back(project, chat, first).unwrap();
    let again = stage.talk(chat, "The import takes a minute");
    let there = |run, messages| {
        Some(TakenBack {
            messages,
            at: Some(run),
        })
    };
    assert_eq!(stage.taken_back(), there(again, 2));
    stage.store.bring_back(project, chat).unwrap();
    assert_eq!(stage.sent(chat), ["Import is slow", "And now?"]);
    assert_eq!(stage.taken_back(), there(first, 1));
    stage.store.bring_back(project, chat).unwrap();
    assert_eq!(stage.sent(chat), ["The import takes a minute"]);
    assert_eq!(stage.read(chat), ["The import takes a minute"]);
    assert_eq!(stage.taken_back(), there(again, 2));
}

#[test]
fn a_message_that_is_left_out_stays_in_the_chat_and_stays_left_out() {
    let stage = Stage::new();
    let (chat, project) = (stage.session, stage.project);
    let one = stage.talk(chat, "one");
    stage.talk(chat, "two");
    for _ in 0..2 {
        stage
            .store
            .keep_from_model(project, chat, one, true)
            .unwrap();
    }
    assert_eq!(stage.sent(chat), ["one", "two"]);
    assert_eq!(stage.read(chat), ["two"]);
    let snapshot = stage.store.conversation_snapshot(project, chat).unwrap();
    assert_eq!(snapshot.left_out, [one]);
    // Taking it back and returning it does not show it to the model.
    stage.store.go_back(project, chat, one).unwrap();
    assert_eq!(stage.sent(chat), Vec::<String>::new());
    stage.store.bring_back(project, chat).unwrap();
    assert_eq!(stage.read(chat), ["two"]);
    stage
        .store
        .keep_from_model(project, chat, one, false)
        .unwrap();
    assert_eq!(stage.read(chat), ["one", "two"]);
}

#[test]
fn messages_of_another_chat_cannot_be_reached() {
    let stage = Stage::new();
    let (chat, project) = (stage.session, stage.project);
    let other = stage.store.create_session(project, "Other").unwrap().id;
    let run = stage.talk(other, "there");
    stage.talk(chat, "here");
    assert!(stage.store.go_back(project, chat, run).is_err());
    assert!(stage
        .store
        .keep_from_model(project, chat, run, true)
        .is_err());
    assert!(stage
        .store
        .go_back(ProjectId::new_v4(), other, run)
        .is_err());
    assert_eq!(stage.sent(other), ["there"]);
}

#[test]
fn a_fork_goes_on_from_any_message_and_shows_what_was_said() {
    let stage = Stage::new();
    let (chat, project) = (stage.session, stage.project);
    let one = stage.talk(chat, "one");
    stage.talk(chat, "two");
    let next = stage.fork(chat, Some(one));
    stage.talk(next, "other two");
    assert_eq!(stage.sent(next), ["one", "other two"]);
    assert_eq!(stage.read(next), ["one", "other two"]);
    let snapshot = stage.store.conversation_snapshot(project, next).unwrap();
    let from = snapshot.continues.unwrap();
    assert_eq!(from.session_id, chat);
    assert_eq!(snapshot.messages[0].session_id, chat);
    assert_eq!(snapshot.messages[0].text, "one");
    // Going back in the first chat does not reach into the second.
    stage.store.go_back(project, chat, one).unwrap();
    assert_eq!(stage.sent(next), ["one", "other two"]);
    assert_eq!(stage.read(next), ["one", "other two"]);
}

#[test]
fn a_fork_of_a_fork_knows_both() {
    let stage = Stage::new();
    let chat = stage.session;
    let one = stage.talk(chat, "one");
    stage.talk(chat, "two");
    let second = stage.fork(chat, None);
    let three = stage.talk(second, "three");
    stage.talk(second, "four");
    let third = stage.fork(second, Some(three));
    stage.talk(third, "five");
    assert_eq!(stage.sent(third), ["one", "two", "three", "five"]);
    assert_eq!(stage.read(third), ["one", "two", "three", "five"]);
    // From a message that the second only goes on from.
    let early = stage.fork(third, Some(one));
    assert_eq!(stage.sent(early), ["one"]);
    assert_eq!(stage.read(early), ["one"]);
}

#[test]
fn a_fork_of_a_long_chat_takes_its_newest_part() {
    let stage = Stage::new();
    let chat = stage.session;
    // More than the model can read, and more than a record could once name.
    let count = argentum_domain::MAX_SESSION_FORK_SOURCES;
    for number in 0..count {
        stage.talk(chat, &number.to_string());
    }
    let plan = stage
        .store
        .session_fork_plan(stage.project, chat, "Next", None)
        .unwrap();
    assert_eq!(plan.source_message_ids.len(), 2 * count);
    assert_eq!(
        plan.sources.len(),
        argentum_domain::MAX_SESSION_FORK_SOURCES
    );
    assert_eq!(plan.omitted_older_sources, count as u64);
    // A database of an earlier version gets room for it, and keeps what it had.
    let early = stage.fork(chat, None);
    {
        let connection = stage.store.connection.lock().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE small (
                     child_session_id TEXT PRIMARY KEY, project_id TEXT, source_session_id TEXT,
                     created_at INTEGER, payload TEXT CHECK(length(CAST(payload AS BLOB)) <= 65536)
                 );
                 INSERT INTO small SELECT child_session_id, project_id, source_session_id,
                     created_at, '{}' FROM session_forks;
                 DROP TABLE session_forks;
                 ALTER TABLE small RENAME TO session_forks;",
            )
            .unwrap();
        for _ in 0..2 {
            crate::session_forks::migrate(&connection).unwrap();
        }
        let kept: String = connection
            .query_row("SELECT child_session_id FROM session_forks", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kept, early.to_string());
    }
    let next = stage.fork(chat, None);
    assert_eq!(
        stage.sent(next).last().unwrap(),
        &(count - 1).to_string(),
        "the newest message is there"
    );
    assert_eq!(stage.read(next).last().unwrap(), &(count - 1).to_string());
    // A fork of it leaves out no more than it has to.
    stage.talk(next, "after");
    let after = stage
        .store
        .session_fork_plan(stage.project, next, "Next", None)
        .unwrap();
    assert_eq!(after.omitted_older_sources, count as u64 + 2);
}

#[test]
fn a_chat_that_goes_on_from_another_is_read_page_by_page() {
    let stage = Stage::new();
    let chat = stage.session;
    for number in 0..120 {
        stage.talk(chat, &number.to_string());
    }
    let next = stage.fork(chat, None);
    stage.talk(next, "last");
    let mut page = stage
        .store
        .conversation_snapshot(stage.project, next)
        .unwrap();
    let mut all = page.messages.clone();
    while page.has_older {
        page = stage
            .store
            .conversation_page_before(stage.project, next, all[0].id)
            .unwrap();
        assert!(!page.messages.is_empty());
        all.splice(0..0, page.messages.clone());
    }
    let sent: Vec<_> = all
        .iter()
        .filter(|message| message.role == ConversationRole::User)
        .map(|message| message.text.clone())
        .collect();
    let mut expected: Vec<_> = (0..120).map(|number| number.to_string()).collect();
    expected.push("last".into());
    assert_eq!(sent, expected);
}
