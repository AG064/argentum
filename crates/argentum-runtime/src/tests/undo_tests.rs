// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Taking back what the agent did in Git and in Argentum.

use argentum_domain::{
    app_control::{AppPatch, AppSessionPatch},
    undo::ActionUndo,
    GitOperation, UiLanguage, UiPatch,
};

use super::*;

struct Fixture {
    root: tempfile::TempDir,
    runtime: TestRuntime,
}

fn git(root: &Path, arguments: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .expect("git");
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    /// A repository with one commit, where the agent does not have to ask.
    async fn new() -> Self {
        let this = Self::empty().await;
        std::fs::write(this.root.path().join("a.txt"), "one\n").unwrap();
        this.git(&["add", "a.txt"]);
        this.git(&["commit", "--quiet", "-m", "First"]);
        this
    }

    async fn empty() -> Self {
        let root = tempfile::tempdir().unwrap();
        for arguments in [
            vec!["init", "--quiet", "--initial-branch=main"],
            vec!["config", "user.name", "Argentum Test"],
            vec!["config", "user.email", "argentum-test@example.invalid"],
            vec!["config", "core.autocrlf", "false"],
        ] {
            git(root.path(), &arguments);
        }
        let workspace = WorkspaceManager::new(
            CapabilityBroker::new(root.path(), ApprovalPolicy::default()).unwrap(),
        );
        let runtime = test_runtime(
            Store::open_in_memory().unwrap(),
            ProviderRegistry::default(),
            ToolRegistry::with_builtins(workspace.clone()),
            workspace,
        );
        runtime
            .dispatch(AppCommand::SelectExecutionProfile {
                profile_id: "full-access".into(),
            })
            .await
            .unwrap();
        Self { root, runtime }
    }

    fn git(&self, arguments: &[&str]) -> String {
        git(self.root.path(), arguments)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.path().join(file), text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.root.path().join(file)).unwrap()
    }

    /// The agent does something. Says what can be taken back afterwards.
    async fn does(&self, input: ToolInput) -> Option<ActionUndo> {
        let call_id = Uuid::new_v4();
        let request = ToolRequest {
            call_id,
            run_id: RunId::new_v4(),
            input,
        };
        self.runtime.request_tool(request).await.unwrap();
        let kept = self.undos().into_iter();
        kept.rev().find(|undo| undo.call_id == call_id)
    }

    async fn in_git(&self, operation: GitOperation) -> Option<ActionUndo> {
        self.does(ToolInput::Git { operation }).await
    }

    async fn commits(&self, message: &str) -> ActionUndo {
        let message = message.into();
        let done = self.in_git(GitOperation::Commit { message }).await;
        done.expect("a commit can be taken back")
    }

    fn undos(&self) -> Vec<ActionUndo> {
        let session = self.runtime.session_id();
        self.runtime.store.action_undos(session).unwrap()
    }

    async fn back(&self, undo: &ActionUndo) -> Result<(), String> {
        let command = AppCommand::UndoAction {
            session_id: self.runtime.session_id(),
            call_id: undo.call_id,
        };
        let done = self.runtime.dispatch(command).await;
        done.map_err(|error| error.to_string())
    }
}

#[tokio::test]
async fn staging_is_taken_back_and_the_owners_stays() {
    let fixture = Fixture::new().await;
    fixture.write("a.txt", "two\n");
    fixture.write("mine.txt", "mine\n");
    fixture.write("b.txt", "b\n");
    fixture.git(&["add", "mine.txt"]);
    let paths = vec!["a.txt".into(), "b.txt".into()];
    let undo = fixture.in_git(GitOperation::Add { paths }).await.unwrap();
    assert_eq!(undo.what, "Staged a.txt and 1 more");
    let staged = || fixture.git(&["diff", "--cached", "--name-only"]);
    assert_eq!(staged(), "a.txt\nb.txt\nmine.txt");
    fixture.back(&undo).await.unwrap();
    assert_eq!(staged(), "mine.txt");
    assert_eq!(fixture.read("a.txt"), "two\n");
    assert!(fixture.undos()[0].undone);
    assert!(fixture.back(&undo).await.unwrap_err().contains("already"));

    // What the owner staged on top of it is not lost.
    let paths = vec!["a.txt".into()];
    let undo = fixture.in_git(GitOperation::Add { paths }).await.unwrap();
    fixture.write("a.txt", "three\n");
    fixture.git(&["add", "a.txt"]);
    assert!(fixture.back(&undo).await.unwrap_err().contains("staged"));
    assert_eq!(staged(), "a.txt\nmine.txt");
    // Nothing changed, so there is nothing to take back.
    let paths = vec!["a.txt".into()];
    assert_eq!(fixture.in_git(GitOperation::Add { paths }).await, None);
}

#[tokio::test]
async fn the_last_commit_is_taken_back_and_its_changes_stay_staged() {
    let fixture = Fixture::new().await;
    let first = fixture.git(&["rev-parse", "HEAD"]);
    fixture.write("a.txt", "two\n");
    fixture.git(&["add", "a.txt"]);
    let undo = fixture.commits("Second").await;
    assert_eq!(undo.what, "Committed \"Second\"");

    // Only the owner can.
    let command = AppCommand::UndoAction {
        session_id: fixture.runtime.session_id(),
        call_id: undo.call_id,
    };
    assert!(matches!(
        fixture.runtime.runtime.dispatch(command).await,
        Err(RuntimeError::LocalAuthorityRequired)
    ));

    fixture.git(&["switch", "--quiet", "--create", "other"]);
    assert!(fixture.back(&undo).await.unwrap_err().contains("branch"));
    fixture.git(&["switch", "--quiet", "main"]);
    fixture.back(&undo).await.unwrap();
    assert_eq!(fixture.git(&["rev-parse", "HEAD"]), first);
    assert_eq!(fixture.git(&["diff", "--cached", "--name-only"]), "a.txt");
    assert_eq!(fixture.read("a.txt"), "two\n");

    let undo = fixture.commits("Again").await;
    fixture.git(&["commit", "--quiet", "--allow-empty", "-m", "Mine"]);
    assert!(fixture.back(&undo).await.unwrap_err().contains("last"));
    fixture.git(&["reset", "--quiet", "--hard", "HEAD~1"]);
    fixture.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    assert!(fixture.back(&undo).await.unwrap_err().contains("pushed"));
}

#[tokio::test]
async fn the_first_commit_of_a_repository_is_taken_back() {
    let fixture = Fixture::empty().await;
    fixture.write("a.txt", "one\n");
    let paths = vec![".".into()];
    let staged = fixture.in_git(GitOperation::Add { paths }).await.unwrap();
    assert_eq!(staged.what, "Staged all changes");
    let commit = fixture.commits("First").await;
    fixture.back(&commit).await.unwrap();
    assert_eq!(fixture.git(&["status", "--porcelain"]), "A  a.txt");
    fixture.back(&staged).await.unwrap();
    assert_eq!(fixture.git(&["status", "--porcelain"]), "?? a.txt");
}

#[tokio::test]
async fn branches_and_worktrees_are_taken_back_while_they_are_as_made() {
    let fixture = Fixture::new().await;
    let make = |name: &str| GitOperation::BranchCreate {
        name: name.into(),
        start_point: None,
    };
    let branches = || fixture.git(&["branch", "--format=%(refname:short)"]);
    let made = fixture.in_git(make("feature")).await.unwrap();
    assert_eq!(made.what, "Created the branch feature");
    let name = "feature".into();
    let switched = fixture.in_git(GitOperation::BranchSwitch { name }).await;
    let switched = switched.unwrap();
    // It is checked out, so it cannot go yet.
    assert!(fixture
        .back(&made)
        .await
        .unwrap_err()
        .contains("Git refused"));
    fixture.back(&switched).await.unwrap();
    assert_eq!(fixture.git(&["branch", "--show-current"]), "main");
    assert!(fixture.back(&switched).await.is_err());
    fixture.back(&made).await.unwrap();
    assert_eq!(branches(), "main");

    let made = fixture.in_git(make("used")).await.unwrap();
    fixture.git(&["switch", "--quiet", "used"]);
    fixture.git(&["commit", "--quiet", "--allow-empty", "-m", "Work"]);
    fixture.git(&["switch", "--quiet", "main"]);
    assert!(fixture
        .back(&made)
        .await
        .unwrap_err()
        .contains("new commits"));
    assert!(branches().contains("used"));

    let worktree = GitOperation::WorktreeCreate {
        path: "side".into(),
        branch: "side".into(),
        create_branch: true,
    };
    let made = fixture.in_git(worktree).await.unwrap();
    let extra = fixture.root.path().join("side").join("mine.txt");
    std::fs::write(&extra, "mine\n").unwrap();
    assert!(fixture
        .back(&made)
        .await
        .unwrap_err()
        .contains("in no commit"));
    assert!(extra.exists());
    // Git itself says nothing about ignored files, and would delete them.
    let side = fixture.root.path().join("side");
    std::fs::remove_file(&extra).unwrap();
    std::fs::write(fixture.root.path().join(".git/info/exclude"), "*.env\n").unwrap();
    std::fs::write(side.join("keys.env"), "mine\n").unwrap();
    assert!(fixture
        .back(&made)
        .await
        .unwrap_err()
        .contains("in no commit"));
    assert!(side.join("keys.env").exists());
    std::fs::remove_file(side.join("keys.env")).unwrap();
    // Another worktree whose path has the same end is not taken for it.
    let away = tempfile::tempdir().unwrap();
    let other = away.path().join("side");
    let other_path = other.to_str().unwrap();
    fixture.git(&["worktree", "add", "-q", "-b", "other", other_path]);
    fixture.git(&["worktree", "move", "side", "moved"]);
    assert!(fixture.back(&made).await.unwrap_err().contains("is gone"));
    assert!(other.exists());
    fixture.git(&["worktree", "move", "moved", "side"]);
    fixture.back(&made).await.unwrap();
    assert!(other.exists() && !side.exists());
    assert!(!branches().contains("side"));
}

#[tokio::test]
async fn what_git_writes_over_can_be_restored() {
    let fixture = Fixture::new().await;
    fixture.write("a.txt", "work that is not committed\n");
    let run_id = RunId::new_v4();
    let request = ToolRequest {
        call_id: Uuid::new_v4(),
        run_id,
        input: ToolInput::Git {
            operation: GitOperation::Restore {
                path: ".".into(),
                source: None,
            },
        },
    };
    fixture.runtime.request_tool(request).await.unwrap();
    assert_eq!(fixture.read("a.txt"), "one\n");
    let (project, session) = (fixture.runtime.project_id, fixture.runtime.session_id());
    let (changes, _) = fixture
        .runtime
        .store
        .session_file_changes(project, session, 10)
        .unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].run_id, run_id);
    let before = changes[0].before.as_ref().unwrap();
    let kept = fixture.runtime.store.change_blob(project, &before.digest);
    assert_eq!(
        kept.unwrap().as_deref(),
        Some(b"work that is not committed\n".as_slice())
    );
}

#[tokio::test]
async fn changes_to_argentum_are_taken_back() {
    let fixture = Fixture::empty().await;
    let runtime = &fixture.runtime;
    let session = runtime.session_id();
    let title = || runtime.inspect_session(session).unwrap().title;
    let before = title();
    let patch = Box::new(AppPatch {
        sessions: vec![AppSessionPatch {
            title: Some("Import".into()),
            pinned: Some(false),
            ..AppSessionPatch::default()
        }],
        ..AppPatch::default()
    });
    let named = fixture.does(ToolInput::UpdateApp { patch }).await.unwrap();
    assert_eq!(title(), "Import");
    let rename = |title: &str| {
        let title = Some(title.to_owned());
        runtime
            .organize_session(session, title, None, None)
            .unwrap();
    };
    rename("Mine");
    assert!(fixture
        .back(&named)
        .await
        .unwrap_err()
        .contains("changed again"));
    assert_eq!(title(), "Mine");
    rename("Import");
    fixture.back(&named).await.unwrap();
    assert_eq!(title(), before);

    let wide = || runtime.store.load_ui_preferences().unwrap().chat_width;
    let before = wide();
    let patch = Box::new(UiPatch {
        chat_width: Some(before + 40),
        ..UiPatch::default()
    });
    let widened = fixture.does(ToolInput::UpdateUi { patch }).await.unwrap();
    assert_eq!(wide(), before + 40);
    fixture.back(&widened).await.unwrap();
    assert_eq!(wide(), before);

    let language = || runtime.store.load_ui_preferences().unwrap().language;
    let patch = Box::new(UiPatch {
        language: Some(UiLanguage::Russian),
        ..UiPatch::default()
    });
    let spoken = fixture.does(ToolInput::UpdateUi { patch }).await.unwrap();
    assert_eq!(language(), Some(UiLanguage::Russian));
    fixture.back(&spoken).await.unwrap();
    assert_eq!(language(), None);
}

#[tokio::test]
async fn an_undo_gives_the_agent_no_authority() {
    let fixture = Fixture::empty().await;
    let runtime = &fixture.runtime;
    let set = |on: bool| {
        Box::new(AppPatch {
            capabilities: [("module.web-fetch".to_owned(), on)].into(),
            ..AppPatch::default()
        })
    };
    let is_on = || {
        let policy = runtime.load_execution_policy().unwrap();
        runtime.with_harness(|harness| harness.capability_is_enabled(&policy, "module.web-fetch"))
    };
    let start = is_on();
    for on in [!start, start] {
        let patch = set(on);
        fixture.does(ToolInput::UpdateApp { patch }).await;
        runtime.settle_app_changes(RunId::new_v4(), None);
        assert_eq!(is_on(), on);
        let undo = fixture.undos().into_iter().rev().find(|undo| !undo.undone);
        if on {
            let undo = undo.expect("turning it on is taken back");
            fixture.back(&undo).await.unwrap();
            assert!(!is_on());
            // As it was for the next turn of this test.
            let patch = set(true);
            fixture.does(ToolInput::UpdateApp { patch }).await;
            runtime.settle_app_changes(RunId::new_v4(), None);
            let again = fixture.undos().into_iter().rev().find(|undo| !undo.undone);
            runtime
                .store
                .mark_action_undone(runtime.project_id, again.unwrap().call_id)
                .unwrap();
        } else {
            assert_eq!(undo, None, "turning it on again is for the settings");
        }
    }
}
