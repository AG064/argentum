// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Chats in a worktree of their own work there and nowhere else, and only the owner
//! brings what they did into the project.

use super::*;
use argentum_domain::session_work::PutBack;
use argentum_domain::worktrees::MadeWorktree;
use serde_json::json;
use tokio::sync::Notify;

/// Does what the message says: "write FILE TEXT", or nothing.
#[derive(Debug, Default)]
struct Model {
    systems: Arc<Mutex<Vec<String>>>,
    /// A message with "wait" is answered once this is told.
    go: Arc<Notify>,
    began: Arc<Notify>,
}

#[async_trait]
impl ModelProvider for Model {
    fn id(&self) -> &'static str {
        "main"
    }
    fn status(&self) -> ProviderStatus {
        test_provider_status("main")
    }
    async fn stream(
        &self,
        request: ModelRequest,
        sender: mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ProviderError> {
        let system = request.system.clone().unwrap_or_default();
        self.systems.lock().unwrap().push(system);
        let asked = request.prompt.clone();
        if asked.contains("wait") {
            self.began.notify_one();
            self.go.notified().await;
        }
        let words: Vec<&str> = asked.split_whitespace().collect();
        let event = match words.as_slice() {
            ["write", file, text] if request.tool_exchanges.is_empty() => {
                let arguments = json!({"path": file, "content": text});
                ProviderEvent::ToolCall(ModelToolCall {
                    id: "write".into(),
                    name: "write_text".into(),
                    arguments: arguments.to_string(),
                })
            }
            _ => ProviderEvent::Delta("Done.".into()),
        };
        for event in [event, ProviderEvent::Completed] {
            sender
                .send(event)
                .await
                .map_err(|_| ProviderError::ConsumerClosed)?;
        }
        Ok(())
    }
}

struct Stage {
    all: tempfile::TempDir,
    runtime: TestRuntime,
    systems: Arc<Mutex<Vec<String>>>,
    go: Arc<Notify>,
    began: Arc<Notify>,
}

fn git(folder: &Path, words: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(words)
        .current_dir(folder)
        .output()
        .expect("Git");
    let why = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{words:?}: {why}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Stage {
    /// A project with a commit and with changes that are in none.
    async fn new(profile: &str) -> Self {
        let this = Self::plain(profile).await;
        let project = this.project();
        for words in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Argentum Test"],
            &["config", "user.email", "argentum-test@example.invalid"],
            &["config", "core.autocrlf", "false"],
            &["add", "."],
            &["commit", "--quiet", "-m", "First"],
        ] {
            git(&project, words);
        }
        std::fs::write(project.join("mine.txt"), "in no commit\n").unwrap();
        this
    }

    /// The same without Git.
    async fn plain(profile: &str) -> Self {
        let all = tempfile::tempdir().unwrap();
        let project = all.path().join("shop");
        std::fs::create_dir(&project).unwrap();
        std::fs::write(project.join("a.txt"), "one\n").unwrap();
        let model = Model::default();
        let (systems, go) = (Arc::clone(&model.systems), Arc::clone(&model.go));
        let began = Arc::clone(&model.began);
        let mut providers = ProviderRegistry::default();
        providers.register(model);
        let workspace = WorkspaceManager::new(
            CapabilityBroker::new(&project, ApprovalPolicy::default()).unwrap(),
        );
        let runtime = test_runtime(
            Store::open_in_memory().unwrap(),
            providers,
            ToolRegistry::with_builtins(workspace.clone()),
            workspace,
        );
        configure_selected_provider(&runtime, "main").await;
        let this = Self {
            all,
            runtime,
            systems,
            go,
            began,
        };
        this.does(AppCommand::SelectExecutionProfile {
            profile_id: profile.into(),
        })
        .await
        .unwrap();
        this
    }

    fn project(&self) -> PathBuf {
        self.all.path().join("shop")
    }

    async fn does(&self, command: AppCommand) -> Result<Vec<AppEvent>, String> {
        let mut events = self.runtime.subscribe();
        let done = self.runtime.dispatch(command).await;
        done.map_err(|error| error.to_string())?;
        Ok(drain_events(&mut events))
    }

    /// A new chat, in a worktree if that is wanted.
    async fn chat(&self, on: bool) -> SessionId {
        self.does(AppCommand::NewSession).await.unwrap();
        let session_id = self.runtime.session_id();
        if on {
            self.does(AppCommand::SetChatWorktree { session_id, on })
                .await
                .unwrap();
        }
        session_id
    }

    async fn open(&self, session_id: SessionId) {
        self.does(AppCommand::SelectSession { session_id })
            .await
            .unwrap();
    }

    fn task(&self, session_id: SessionId, prompt: &str) -> TaskSubmission {
        TaskSubmission {
            id: argentum_domain::TaskId::new_v4(),
            run_id: RunId::new_v4(),
            target: SubmissionTarget {
                project_id: self.runtime.project_id,
                session_id,
                workspace: self.runtime.workspace_root().to_path_buf(),
            },
            prompt: prompt.into(),
            skill: None,
            answer_contract: None,
        }
    }

    async fn say(&self, session: SessionId, prompt: &str) -> Result<Vec<AppEvent>, String> {
        self.open(session).await;
        let mut events = self.runtime.subscribe();
        let done = self
            .runtime
            .submit_bound_task(self.task(session, prompt))
            .await;
        done.result.map_err(|error| error.to_string())?;
        Ok(drain_events(&mut events))
    }

    fn made(&self, session: SessionId) -> MadeWorktree {
        let worktrees = self.runtime.worktrees().unwrap();
        let chat = worktrees.of(session).expect("a chat with a worktree");
        assert!(!chat.making);
        chat.made.clone().expect("it is made")
    }

    fn read(&self, folder: &Path, file: &str) -> String {
        std::fs::read_to_string(folder.join(file)).unwrap_or_else(|_| "gone".into())
    }
}

#[tokio::test]
async fn the_first_message_makes_the_worktree_and_the_work_is_done_there() {
    let stage = Stage::new("full-access").await;
    assert!(stage.runtime.worktrees().unwrap().available);
    let session_id = stage.chat(true).await;
    let made = stage.runtime.worktrees().unwrap().of(session_id).cloned();
    assert_eq!(made.expect("wanted").made, None);
    assert!(!stage.all.path().join("shop.worktrees").exists());

    let events = stage.say(session_id, "write a.txt two").await.unwrap();
    let made = stage.made(session_id);
    assert!(made.branch.starts_with("argentum/") && !made.away);
    assert_eq!(stage.read(&made.folder, "a.txt"), "two");
    assert_eq!(stage.read(&made.folder, "mine.txt"), "in no commit\n");
    assert_eq!(stage.read(&stage.project(), "a.txt"), "one\n");
    let told = stage.systems.lock().unwrap().last().unwrap().clone();
    assert!(told.contains("a Git worktree of its own"));
    // The window can say what takes the time.
    let making = events.iter().any(|event| {
        matches!(event, AppEvent::WorktreesChanged(worktrees)
            if worktrees.of(session_id).is_some_and(|chat| chat.making))
    });
    assert!(making);

    // The next one goes on in the same folder.
    stage.say(session_id, "write b.txt three").await.unwrap();
    assert_eq!(stage.made(session_id), made);
    assert_eq!(stage.read(&made.folder, "b.txt"), "three");
    // A chat that began stays where it is.
    let off = AppCommand::SetChatWorktree {
        session_id,
        on: false,
    };
    assert!(stage.does(off).await.unwrap_err().contains("keeps"));

    // Another chat works in the project and is told nothing of this.
    let other = stage.chat(false).await;
    stage.say(other, "write a.txt mine").await.unwrap();
    assert_eq!(stage.read(&stage.project(), "a.txt"), "mine");
    assert_eq!(stage.read(&made.folder, "a.txt"), "two");
    let told = stage.systems.lock().unwrap().last().unwrap().clone();
    assert!(!told.contains("a Git worktree of its own"));
}

#[tokio::test]
async fn a_yes_works_in_the_folder_of_the_chat_that_asked() {
    let stage = Stage::new("confirm-before-changes").await;
    let session = stage.chat(true).await;
    let mut events = stage.runtime.subscribe();
    let runtime = stage.runtime.runtime.clone();
    let task = stage.task(session, "write a.txt two");
    let run = tokio::spawn(async move { runtime.submit_bound_task(task).await.result });
    let approval_id = loop {
        if let AppEvent::ApprovalRequested(request) = events.recv().await.unwrap() {
            break request.id;
        }
    };
    // The owner looks at another chat, which works in the project.
    stage.chat(false).await;
    stage
        .does(AppCommand::ApproveTool {
            approval_id,
            scope: ApprovalScope::Once,
        })
        .await
        .unwrap();
    run.await.unwrap().unwrap();
    assert_eq!(stage.read(&stage.made(session).folder, "a.txt"), "two");
    assert_eq!(stage.read(&stage.project(), "a.txt"), "one\n");
}

#[tokio::test]
async fn only_the_owner_brings_changes_into_the_project() {
    let stage = Stage::new("full-access").await;
    let session_id = stage.chat(true).await;
    stage.say(session_id, "write new.txt two").await.unwrap();
    let bring = AppCommand::BringWorktree { session_id };
    let alone = stage.runtime.runtime.dispatch(bring.clone()).await;
    assert!(matches!(alone, Err(RuntimeError::LocalAuthorityRequired)));
    assert_eq!(stage.read(&stage.project(), "new.txt"), "gone");

    let files = |events: &[AppEvent]| {
        events.iter().find_map(|event| match event {
            AppEvent::WorktreeBrought(brought) => Some((brought.files.clone(), brought.taken_back)),
            _ => None,
        })
    };
    let events = stage.does(bring.clone()).await.unwrap();
    assert_eq!(files(&events), Some((vec!["new.txt".into()], false)));
    assert_eq!(stage.read(&stage.project(), "new.txt"), "two");
    assert_eq!(stage.read(&stage.project(), "mine.txt"), "in no commit\n");
    assert!(git(&stage.project(), &["diff", "--cached"]).is_empty());
    assert!(stage.made(session_id).can_take_back);
    // Nothing new, and what was brought can still be taken back.
    let events = stage.does(bring.clone()).await.unwrap();
    assert_eq!(files(&events), Some((vec![], false)));

    let back = AppCommand::TakeBackWorktree { session_id };
    let events = stage.does(back.clone()).await.unwrap();
    assert_eq!(files(&events), Some((vec!["new.txt".into()], true)));
    assert_eq!(stage.read(&stage.project(), "new.txt"), "gone");
    assert!(stage.does(back).await.unwrap_err().contains("nothing"));
    // It is new to the project once more.
    stage.does(bring.clone()).await.unwrap();
    assert_eq!(stage.read(&stage.project(), "new.txt"), "two");

    // Where both changed the same lines, the names are said and nothing is written.
    stage.say(session_id, "write a.txt theirs").await.unwrap();
    std::fs::write(stage.project().join("a.txt"), "mine\n").unwrap();
    let why = stage.does(bring).await.unwrap_err();
    assert!(why.contains("a.txt"), "{why}");
    assert_eq!(stage.read(&stage.project(), "a.txt"), "mine\n");
}

#[tokio::test]
async fn changes_wait_while_a_chat_works_on_the_same_files() {
    let stage = Stage::new("full-access").await;
    let session_id = stage.chat(true).await;
    stage.say(session_id, "write new.txt two").await.unwrap();
    let other = stage.chat(false).await;
    for (busy, commands) in [
        (session_id, 2),
        // One in the project itself does not stand in the way of the folder.
        (other, 1),
    ] {
        let runtime = stage.runtime.runtime.clone();
        let task = stage.task(busy, "wait");
        stage.open(busy).await;
        let run = tokio::spawn(async move { runtime.submit_bound_task(task).await.result });
        stage.began.notified().await;
        let refused = [
            AppCommand::BringWorktree { session_id },
            AppCommand::RemoveWorktree { session_id },
        ];
        for command in refused.into_iter().take(commands) {
            let why = stage.does(command).await.unwrap_err();
            assert!(why.contains("working"), "{why}");
        }
        stage.go.notify_one();
        run.await.unwrap().unwrap();
    }
    assert_eq!(stage.read(&stage.project(), "new.txt"), "gone");
    assert!(!stage.made(session_id).away);
}

#[tokio::test]
async fn a_folder_that_was_removed_comes_back_with_the_next_message() {
    let stage = Stage::new("full-access").await;
    let session_id = stage.chat(true).await;
    let events = stage.say(session_id, "write a.txt two").await.unwrap();
    let change = events.iter().find_map(|event| match event {
        AppEvent::FileChangeRecorded(change) => Some(change.id),
        _ => None,
    });
    let change = change.expect("a change");
    let made = stage.made(session_id);
    stage
        .does(AppCommand::RemoveWorktree { session_id })
        .await
        .unwrap();
    assert!(!made.folder.exists() && stage.made(session_id).away);

    // Nothing of this chat falls back to the files of the project.
    let why = stage.runtime.put_back(PutBack::Change(change)).unwrap_err();
    assert!(matches!(why, RuntimeError::WorktreeAway), "{why}");
    let preview = AppCommand::PreviewWorkspaceFile {
        path: "a.txt".into(),
    };
    assert!(stage.does(preview).await.unwrap_err().contains("removed"));
    let status = stage.does(AppCommand::RefreshGitStatus).await.unwrap();
    assert!(status.iter().any(|event| {
        matches!(event, AppEvent::GitStatusLoaded(git) if git.message.contains("removed"))
    }));
    assert_eq!(stage.read(&stage.project(), "a.txt"), "one\n");

    stage.say(session_id, "write b.txt three").await.unwrap();
    assert_eq!(stage.made(session_id), made);
    assert_eq!(stage.read(&made.folder, "a.txt"), "two");
    assert_eq!(stage.read(&made.folder, "b.txt"), "three");
    // Now the change is put back, in the worktree.
    stage.runtime.put_back(PutBack::Change(change)).unwrap();
    assert_eq!(stage.read(&made.folder, "a.txt"), "one\n");
}

#[tokio::test]
async fn an_edit_is_put_back_where_it_was_made() {
    let stage = Stage::new("full-access").await;
    let one = stage.chat(true).await;
    let change = |events: Vec<AppEvent>| {
        let change = events.into_iter().find_map(|event| match event {
            AppEvent::FileChangeRecorded(change) => Some(change.id),
            _ => None,
        });
        PutBack::Change(change.expect("a change"))
    };
    let first = change(stage.say(one, "write a.txt two").await.unwrap());
    // The same file, changed later in the project, does not stand in the way.
    let other = stage.chat(false).await;
    let second = change(stage.say(other, "write a.txt three").await.unwrap());
    stage.runtime.put_back(first).unwrap();
    assert_eq!(stage.read(&stage.made(one).folder, "a.txt"), "one\n");
    assert_eq!(stage.read(&stage.project(), "a.txt"), "three");
    stage.runtime.put_back(second).unwrap();
    assert_eq!(stage.read(&stage.project(), "a.txt"), "one\n");
}

#[tokio::test]
async fn a_message_fails_where_no_worktree_can_be_made() {
    let stage = Stage::new("full-access").await;
    std::fs::write(stage.all.path().join("shop.worktrees"), "a file").unwrap();
    let session_id = stage.chat(true).await;
    let why = stage.say(session_id, "write a.txt two").await.unwrap_err();
    assert!(why.contains("no place"), "{why}");
    assert_eq!(stage.read(&stage.project(), "a.txt"), "one\n");
    assert!(
        stage.systems.lock().unwrap().is_empty(),
        "no model was asked"
    );
    // It works once that is out of the way.
    std::fs::remove_file(stage.all.path().join("shop.worktrees")).unwrap();
    stage.say(session_id, "write a.txt two").await.unwrap();
    let folder = stage.made(session_id).folder;
    assert_eq!(stage.read(&folder, "a.txt"), "two");
}

#[tokio::test]
async fn new_chats_get_one_by_themselves_and_a_fork_goes_on_from_its_source() {
    let stage = Stage::new("full-access").await;
    stage
        .does(AppCommand::SetWorktreesAlways { on: true })
        .await
        .unwrap();
    assert!(stage.runtime.worktrees().unwrap().always);
    let source = stage.chat(false).await;
    assert!(stage.runtime.worktrees().unwrap().of(source).is_some());
    stage.say(source, "write a.txt two").await.unwrap();

    let through = None;
    let preview = stage.runtime.session_fork_preview(source, "Fork", through);
    let last = preview.unwrap().cutoff.last_message_id;
    let fork = stage.runtime.fork_session(source, "Fork", Some(last), None);
    let fork = fork.unwrap().child_session_id;
    stage.say(fork, "write b.txt three").await.unwrap();
    let (from, to) = (stage.made(source), stage.made(fork));
    assert_ne!(from.folder, to.folder);
    assert_eq!(stage.read(&to.folder, "a.txt"), "two");
    assert_eq!(stage.read(&from.folder, "b.txt"), "gone");
    // All of it is new to the project.
    let bring = AppCommand::BringWorktree { session_id: fork };
    stage.does(bring).await.unwrap();
    assert_eq!(stage.read(&stage.project(), "a.txt"), "two");
    assert_eq!(stage.read(&stage.project(), "b.txt"), "three");

    stage
        .does(AppCommand::SetWorktreesAlways { on: false })
        .await
        .unwrap();
    let plain = stage.chat(false).await;
    assert!(stage.runtime.worktrees().unwrap().of(plain).is_none());
}

#[tokio::test]
async fn a_project_without_git_has_no_worktrees() {
    let stage = Stage::plain("full-access").await;
    assert!(!stage.runtime.worktrees().unwrap().available);
    stage.does(AppCommand::NewSession).await.unwrap();
    let on = AppCommand::SetChatWorktree {
        session_id: stage.runtime.session_id(),
        on: true,
    };
    assert!(stage.does(on).await.unwrap_err().contains("Git"));
    // The choice for all new chats waits for a repository.
    stage
        .does(AppCommand::SetWorktreesAlways { on: true })
        .await
        .unwrap();
    let session = stage.chat(false).await;
    stage.say(session, "write a.txt two").await.unwrap();
    assert_eq!(stage.read(&stage.project(), "a.txt"), "two");
}

#[tokio::test]
async fn a_link_where_the_folder_was_is_not_followed() {
    let stage = Stage::new("full-access").await;
    let session = stage.chat(true).await;
    stage.say(session, "write a.txt two").await.unwrap();
    let made = stage.made(session);
    let elsewhere = stage.all.path().join("elsewhere");
    std::fs::rename(&made.folder, &elsewhere).unwrap();
    #[cfg(windows)]
    let linked = std::process::Command::new("cmd.exe")
        .args(["/C", "mklink", "/J"])
        .arg(&made.folder)
        .arg(&elsewhere)
        .output()
        .unwrap()
        .status
        .success();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&elsewhere, &made.folder).is_ok();
    assert!(linked && made.folder.join(".git").is_file());

    let why = stage.say(session, "write a.txt three").await.unwrap_err();
    assert!(why.contains("not there"), "{why}");
    assert_eq!(stage.read(&elsewhere, "a.txt"), "two");
    let looked = stage.runtime.look(
        Some(session),
        AppCommand::PreviewWorkspaceFile {
            path: "a.txt".into(),
        },
    );
    assert!(looked.await.is_err());
}
