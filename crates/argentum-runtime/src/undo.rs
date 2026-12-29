// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Takes back what the agent did beyond editing files: its work in Git, and its changes
//! to Argentum. What is needed for that is looked up before and after the action, never
//! taken from what a model says. Each step back checks that things still are as the
//! action left them, so nothing that came later is lost.
//!
//! Only the owner can take something back, and it never gives the agent more authority:
//! where the agent turned a capability off, turning it on again is for the settings.

use std::{collections::BTreeMap, path::Path};

use argentum_domain::{
    app_control::{AppPatch, AppSessionPatch},
    undo::{action_words, ActionKind, ActionUndo},
    AppEvent, FileChangeOrigin, GitOperation, RunId, SessionId, Sha256Digest, ToolCallId,
    ToolInput, UiChangeSource, UiPatch,
};
use argentum_execution::{
    can_take_back, look_at_git, succeeded, take_back_in_git, GitLook, GitTakeBack,
    MAX_RESTORED_FILES,
};
use argentum_security::LocalAuthorityAction;
use argentum_tools::ToolResult;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::{
    line_counts_with_availability, snapshots_match, CapturedSnapshot, RuntimeError, RuntimeService,
    WriteApprovalBinding,
};

const GIT_CAPABILITY: &str = "git.write";

const GONE: &str = "this action cannot be taken back";
const DONE: &str = "this was taken back already";
const BUSY: &str = "wait until the agent has finished";
const GIT_OFF: &str = "changes in Git are turned off in the permissions";
const CHANGED: &str = "it was changed again since then";

/// How one action is taken back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Steps {
    /// Both are what was staged, as trees. `head` is the commit that it was compared with.
    Staged {
        head: Option<String>,
        paths: Vec<String>,
        before: String,
        after: String,
    },
    /// The first commit of a repository has none before it.
    Committed {
        branch: Option<String>,
        before: Option<String>,
        after: String,
    },
    BranchMade {
        name: String,
        at: String,
    },
    /// From a branch, or from a commit that was checked out by itself.
    Switched {
        branch: Option<String>,
        commit: String,
        to: String,
    },
    /// The branch is there when it was made for the worktree.
    WorktreeMade {
        /// The whole path, as Git says it.
        path: String,
        branch: Option<(String, String)>,
    },
    /// `made` is what the agent asked for. It is taken back only while it still holds.
    Interface {
        made: UiPatch,
        patch: UiPatch,
    },
    Argentum {
        made: AppPatch,
        patch: AppPatch,
    },
}

impl Steps {
    const fn kind(&self) -> ActionKind {
        match self {
            Self::Staged { .. } => ActionKind::Staging,
            Self::Committed { .. } => ActionKind::Commit,
            Self::BranchMade { .. } | Self::Switched { .. } => ActionKind::Branch,
            Self::WorktreeMade { .. } => ActionKind::Worktree,
            Self::Interface { .. } => ActionKind::Interface,
            Self::Argentum { .. } => ActionKind::Argentum,
        }
    }
}

/// What was there before an action.
pub(super) enum Before {
    Nothing,
    Git {
        head: Option<String>,
        branch: Option<String>,
        staged: Option<String>,
    },
    /// The files that are about to be written over.
    Files(Vec<(String, Option<CapturedSnapshot>)>),
}

fn refused(reason: impl Into<String>) -> RuntimeError {
    RuntimeError::Undo(reason.into())
}

/// The authority for taking back one action, exactly as it was recorded.
fn authority(call: ToolCallId, steps: &str) -> LocalAuthorityAction {
    let mut seen = Sha256::new();
    seen.update(call.as_bytes());
    seen.update(steps);
    LocalAuthorityAction::TakeBack {
        digest: Sha256Digest(hex::encode(seen.finalize())),
    }
}

fn staged_words(paths: &[String]) -> String {
    match paths {
        [one] if one == "." => "Staged all changes".to_owned(),
        [one] => format!("Staged {one}"),
        [first, rest @ ..] => format!("Staged {first} and {} more", rest.len()),
        [] => "Staged changes".to_owned(),
    }
}

impl RuntimeService {
    async fn git(&self, look: GitLook<'_>) -> Option<String> {
        let answer = look_at_git(&look, self.workspace.root(), CancellationToken::new()).await;
        answer.ok().flatten().filter(|line| !line.is_empty())
    }

    /// Looks at what an action is about to change. Where that fails the action goes on,
    /// and there is nothing to take back afterwards.
    pub(super) async fn before_action(&self, input: &ToolInput) -> Before {
        match input {
            ToolInput::Git {
                operation: GitOperation::Restore { path, source },
            } => {
                let look = GitLook::Restored {
                    path,
                    source: source.as_deref(),
                };
                let files = self.git(look).await.unwrap_or_default();
                let files: Vec<&str> = files.split('\0').filter(|file| !file.is_empty()).collect();
                if files.len() > MAX_RESTORED_FILES {
                    return Before::Nothing;
                }
                let read = |file: &str| Some((file.to_owned(), self.current_snapshot(file).ok()?));
                Before::Files(files.into_iter().filter_map(read).collect())
            }
            ToolInput::Git { operation } if can_take_back(operation) => {
                let staged = matches!(operation, GitOperation::Add { .. });
                Before::Git {
                    head: self.git(GitLook::Head).await,
                    branch: self.git(GitLook::CurrentBranch).await,
                    staged: if staged {
                        self.git(GitLook::Staged).await
                    } else {
                        None
                    },
                }
            }
            _ => Before::Nothing,
        }
    }

    /// Keeps what takes an action back, once it is done.
    pub(super) async fn after_action(
        &self,
        (session, run, call): (SessionId, RunId, ToolCallId),
        input: &ToolInput,
        before: Before,
        result: &ToolResult,
    ) {
        let ToolInput::Git { operation } = input else {
            return;
        };
        if result.evidence.outcome != argentum_domain::ExecutionOutcome::Succeeded {
            return;
        }
        let kept = match before {
            Before::Nothing => return,
            Before::Files(files) => {
                for (path, before) in files {
                    // The change stands with the others of the run, and is restored there.
                    let _ = self.keep_overwritten(session, run, &path, before);
                }
                return;
            }
            Before::Git {
                head,
                branch,
                staged,
            } => self.git_steps(operation, head, branch, staged).await,
        };
        if let Some((what, steps)) = kept {
            self.keep_undo((session, run, call), &what, &steps);
        }
    }

    async fn git_steps(
        &self,
        operation: &GitOperation,
        head: Option<String>,
        branch: Option<String>,
        staged: Option<String>,
    ) -> Option<(String, Steps)> {
        Some(match operation {
            GitOperation::Add { paths } => {
                let (before, after) = (staged?, self.git(GitLook::Staged).await?);
                if before == after {
                    return None;
                }
                let paths = paths.clone();
                let steps = Steps::Staged {
                    head,
                    paths: paths.clone(),
                    before,
                    after,
                };
                (staged_words(&paths), steps)
            }
            GitOperation::Commit { message } => {
                let after = self.git(GitLook::Head).await?;
                let line = self.git(GitLook::Parents(&after)).await?;
                let parents: Vec<&str> = line.split_whitespace().skip(1).collect();
                // A commit that joins two histories ends a merge, and that cannot be
                // opened again.
                if Some(&after) == head.as_ref()
                    || parents != head.as_deref().into_iter().collect::<Vec<_>>()
                {
                    return None;
                }
                let words = format!("Committed \"{message}\"");
                (
                    words,
                    Steps::Committed {
                        branch: self.git(GitLook::CurrentBranch).await,
                        before: head,
                        after,
                    },
                )
            }
            GitOperation::BranchCreate { name, .. } => {
                let at = self.git(GitLook::Branch(name)).await?;
                let name = name.clone();
                (
                    format!("Created the branch {name}"),
                    Steps::BranchMade { name, at },
                )
            }
            GitOperation::BranchSwitch { name } => {
                if branch.as_ref() == Some(name) {
                    return None;
                }
                let steps = Steps::Switched {
                    branch,
                    commit: head?,
                    to: name.clone(),
                };
                (format!("Switched to {name}"), steps)
            }
            GitOperation::WorktreeCreate {
                path,
                branch,
                create_branch,
            } => {
                let made = if *create_branch {
                    Some((branch.clone(), self.git(GitLook::Branch(branch)).await?))
                } else {
                    None
                };
                let steps = Steps::WorktreeMade {
                    path: self.git(GitLook::Worktree(path)).await?,
                    branch: made,
                };
                (format!("Created a worktree in {path}"), steps)
            }
            _ => return None,
        })
    }

    /// Records what Git wrote over, as if the agent had edited the file itself.
    fn keep_overwritten(
        &self,
        session: SessionId,
        run: RunId,
        path: &str,
        before: Option<CapturedSnapshot>,
    ) -> Result<(), RuntimeError> {
        let after = self.current_snapshot(path)?;
        if snapshots_match(before.as_ref(), after.as_ref()) {
            return Ok(());
        }
        self.ensure_path_not_in_recovery(path)?;
        let (additions, removals, line_count_availability) =
            line_counts_with_availability(before.as_ref(), after.as_ref());
        let binding = WriteApprovalBinding {
            relative_path: path.to_owned(),
            before,
            after,
            origin: FileChangeOrigin::ToolCall,
            restored_from: None,
            additions,
            removals,
            line_count_availability,
        };
        let operation = self.change_operation(session, run, &binding);
        self.store.prepare_change_operation(&operation)?;
        self.store
            .mark_change_operation_applied(operation.operation_id)?;
        let record = self
            .store
            .finalize_change_operation(operation.operation_id)?;
        self.publish_transient(AppEvent::FileChangeRecorded(record));
        Ok(())
    }

    fn keep_undo(
        &self,
        (session, run, call): (SessionId, RunId, ToolCallId),
        what: &str,
        steps: &Steps,
    ) {
        let undo = ActionUndo {
            call_id: call,
            run_id: run,
            kind: steps.kind(),
            what: action_words(what),
            undone: false,
        };
        // The action is done either way. Without a record it only cannot be taken back.
        let kept = serde_json::to_string(steps).is_ok_and(|steps| {
            let project = self.project_id;
            let kept = self.store.save_action_undo(project, session, &undo, &steps);
            kept.is_ok()
        });
        if kept {
            self.publish_transient(AppEvent::ActionUndoChanged {
                session_id: session,
                undo,
            });
        }
    }

    pub(super) fn keep_interface_undo(
        &self,
        place: (SessionId, RunId, ToolCallId),
        made: &UiPatch,
        patch: UiPatch,
    ) {
        if patch != UiPatch::default() {
            let what = format!("Interface: {}", made.describe());
            let made = made.clone();
            self.keep_undo(place, &what, &Steps::Interface { made, patch });
        }
    }

    /// `patch` says how it was. It is kept only when it takes all of the action back.
    pub(super) fn keep_app_undo(
        &self,
        place: (SessionId, RunId, ToolCallId),
        made: &AppPatch,
        patch: Option<AppPatch>,
    ) {
        if let Some(patch) = patch.filter(|patch| *patch != AppPatch::default()) {
            let what = made.describe().replace('\n', ", ");
            let made = made.clone();
            self.keep_undo(place, &what, &Steps::Argentum { made, patch });
        }
    }

    /// How sessions are called and sorted now, for the parts that a change touches.
    pub(super) fn sessions_before(
        &self,
        here: SessionId,
        changes: &[AppSessionPatch],
    ) -> Result<Vec<AppSessionPatch>, RuntimeError> {
        let mut before: BTreeMap<SessionId, AppSessionPatch> = BTreeMap::new();
        for change in changes {
            let id = change.id.unwrap_or(here);
            let row = self.inspect_session(id)?;
            let patch = before.entry(id).or_default();
            patch.id = Some(id);
            if change
                .title
                .as_ref()
                .is_some_and(|title| title.trim() != row.title)
            {
                patch.title = Some(row.title.clone());
            }
            if change.pinned.is_some_and(|pinned| pinned != row.pinned) {
                patch.pinned = Some(row.pinned);
            }
            if change
                .archived
                .is_some_and(|archived| archived != row.archived)
            {
                patch.archived = Some(row.archived);
            }
        }
        let says = |patch: &AppSessionPatch| {
            patch.title.is_some() || patch.pinned.is_some() || patch.archived.is_some()
        };
        Ok(before.into_values().filter(says).collect())
    }

    /// What the owner has to vouch for before an action is taken back.
    pub(crate) fn undo_authority(
        &self,
        session: SessionId,
        call: ToolCallId,
    ) -> Result<LocalAuthorityAction, RuntimeError> {
        let (_, steps) = self
            .store
            .action_undo(self.project_id, session, call)?
            .ok_or_else(|| refused(GONE))?;
        Ok(authority(call, &steps))
    }

    /// What the agent did beyond files in a session, oldest first.
    pub fn action_undos(&self, session: SessionId) -> Result<Vec<ActionUndo>, RuntimeError> {
        Ok(self.store.action_undos(session)?)
    }

    pub(super) async fn undo_action(
        &self,
        session: SessionId,
        call: ToolCallId,
    ) -> Result<(), RuntimeError> {
        let (undo, steps) = self
            .store
            .action_undo(self.project_id, session, call)?
            .ok_or_else(|| refused(GONE))?;
        if undo.undone {
            return Err(refused(DONE));
        }
        self.ensure_restore_host_idle(undo.run_id)
            .map_err(|error| match error {
                RuntimeError::RestoreBusy => refused(BUSY),
                other => other,
            })?;
        let steps: Steps = serde_json::from_str(&steps).map_err(|_| refused(GONE))?;
        match steps {
            Steps::Interface { made, patch } => {
                if !self.ui_patch_holds(&made)? {
                    return Err(refused(CHANGED));
                }
                self.apply_ui_patch(&patch, UiChangeSource::User)?;
            }
            Steps::Argentum { made, patch } => {
                if !self.app_patch_holds(session, &made)? {
                    return Err(refused(CHANGED));
                }
                self.take_app_patch_back(session, &patch)?;
            }
            steps => {
                if !self.module_capability_enabled(GIT_CAPABILITY)? {
                    return Err(refused(GIT_OFF));
                }
                self.take_git_back(&steps).await?;
            }
        }
        self.store.mark_action_undone(self.project_id, call)?;
        self.publish_transient(AppEvent::ActionUndoChanged {
            session_id: session,
            undo: ActionUndo {
                undone: true,
                ..undo
            },
        });
        Ok(())
    }

    async fn carry_out(&self, action: GitTakeBack<'_>) -> Result<(), RuntimeError> {
        let root: &Path = self.workspace.root();
        let result = take_back_in_git(&action, root, CancellationToken::new())
            .await
            .map_err(|error| refused(error.to_string()))?;
        if succeeded(&result) {
            return Ok(());
        }
        let said = result.stderr.lines().map(str::trim);
        let said = said.map(|line| {
            line.trim_start_matches("fatal: ")
                .trim_start_matches("error: ")
        });
        let why = said.into_iter().find(|line| !line.is_empty());
        Err(refused(format!(
            "Git refused: {}",
            action_words(why.unwrap_or("it gave no reason"))
        )))
    }

    async fn take_git_back(&self, steps: &Steps) -> Result<(), RuntimeError> {
        match steps {
            Steps::Staged {
                head,
                paths,
                before,
                after,
            } => {
                if self.git(GitLook::Head).await != *head {
                    return Err(refused("something else was committed since then"));
                }
                let root = self.workspace.root();
                let look = GitLook::StagedSince(after, paths);
                let since = look_at_git(&look, root, CancellationToken::new()).await;
                // No answer is not the same as no difference.
                if !matches!(since, Ok(Some(files)) if files.is_empty()) {
                    return Err(refused("something else was staged since then"));
                }
                self.carry_out(GitTakeBack::Stage(before, paths)).await
            }
            Steps::Committed {
                branch,
                before,
                after,
            } => {
                if self.git(GitLook::CurrentBranch).await != *branch {
                    return Err(refused("another branch is checked out now"));
                }
                if self.git(GitLook::Head).await.as_ref() != Some(after) {
                    return Err(refused("it is not the last commit any more"));
                }
                let root = self.workspace.root();
                let look = GitLook::OnServer(after);
                let there = look_at_git(&look, root, CancellationToken::new()).await;
                if !matches!(there, Ok(Some(servers)) if servers.is_empty()) {
                    return Err(refused("the commit was pushed already"));
                }
                self.carry_out(GitTakeBack::MoveHead(after, before.as_deref()))
                    .await
            }
            Steps::BranchMade { name, at } => {
                self.ensure_branch_is_as_made(name, at).await?;
                self.carry_out(GitTakeBack::DropBranch(name)).await
            }
            Steps::Switched { branch, commit, to } => {
                if self.git(GitLook::CurrentBranch).await.as_ref() != Some(to) {
                    return Err(refused("another branch is checked out now"));
                }
                match branch {
                    Some(branch) => self.carry_out(GitTakeBack::SwitchTo(branch)).await,
                    None => self.carry_out(GitTakeBack::CheckOut(commit)).await,
                }
            }
            Steps::WorktreeMade { path, branch } => {
                if let Some((name, at)) = branch {
                    self.ensure_branch_is_as_made(name, at).await?;
                }
                if self.git(GitLook::Worktree(path)).await.as_ref() != Some(path) {
                    return Err(refused("the worktree is gone"));
                }
                let root = self.workspace.root();
                let look = GitLook::Uncommitted(path);
                let left = look_at_git(&look, root, CancellationToken::new()).await;
                if !matches!(left, Ok(Some(files)) if files.is_empty()) {
                    return Err(refused("the worktree has files that are in no commit"));
                }
                self.code_servers.stop_in(std::path::Path::new(path)).await;
                self.carry_out(GitTakeBack::RemoveWorktree(path)).await?;
                match branch {
                    Some((name, _)) => self.carry_out(GitTakeBack::DropBranch(name)).await,
                    None => Ok(()),
                }
            }
            Steps::Interface { .. } | Steps::Argentum { .. } => Err(refused(GONE)),
        }
    }

    async fn ensure_branch_is_as_made(&self, name: &str, at: &str) -> Result<(), RuntimeError> {
        match self.git(GitLook::Branch(name)).await {
            Some(now) if now == at => Ok(()),
            Some(_) => Err(refused(format!("the branch {name} has new commits"))),
            None => Err(refused(format!("the branch {name} is gone"))),
        }
    }
}
