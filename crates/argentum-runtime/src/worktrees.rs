// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Chats that work in a Git worktree of their own.
//!
//! A runtime that works for such a chat is the same runtime with another folder. All that
//! belongs to the project stays there: skills, servers, widgets, permissions and history.
//! The sandbox is the worktree, so the chat cannot write to the project itself. Its
//! changes come into the project only when the owner says so.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Mutex,
};

use argentum_domain::{
    worktrees::{BroughtChanges, ChatWorktree, MadeWorktree, Worktrees},
    AppCommand, AppEvent, ApprovalId, FileChangeRecord, RunId, SessionId, Sha256Digest,
    TaskLifecycle,
};
use argentum_execution::{
    fetch_worktree, fit_into, has_git, is_in_place, make_worktree, put_worktree_away,
    state_of_worktree, verification_workspace_key, GitError,
};
use argentum_security::{CapabilityBroker, LocalAuthorityAction};
use argentum_store::{StoredBrought, StoredPlace, StoredWorktree};
use argentum_workspaces::WorkspaceManager;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex as AsyncMutex;
use tokio_util::sync::CancellationToken;

use super::{RuntimeError, RuntimeService};

const GUIDANCE: &str = "This chat works in a Git worktree of its own, a copy of the project on a branch of its own. What you change here is not in the owner's folder until the owner brings it there. Files that Git ignores, such as installed packages and build output, are not here unless you made them.\n";

#[derive(Default)]
pub(super) struct WorktreeControl {
    /// The chats whose worktree is being made.
    making: Mutex<BTreeSet<SessionId>>,
    /// One thing at a time happens to the worktrees of a project.
    turn: AsyncMutex<()>,
}

/// Says that a worktree is being made, as long as it lives.
struct Making<'a> {
    runtime: &'a RuntimeService,
    session: SessionId,
}

impl<'a> Making<'a> {
    fn new(runtime: &'a RuntimeService, session: SessionId) -> Self {
        if let Ok(mut making) = runtime.worktrees.making.lock() {
            making.insert(session);
        }
        runtime.publish_worktrees();
        Self { runtime, session }
    }
}

impl Drop for Making<'_> {
    fn drop(&mut self) {
        if let Ok(mut making) = self.runtime.worktrees.making.lock() {
            making.remove(&self.session);
        }
        self.runtime.publish_worktrees();
    }
}

fn refused(error: GitError) -> RuntimeError {
    RuntimeError::Worktree(error.to_string())
}

/// What the owner is asked to confirm when a command from outside wants it.
pub(crate) fn authority_action(command: &AppCommand) -> Option<LocalAuthorityAction> {
    let (what, session) = match command {
        AppCommand::BringWorktree { session_id } => ("bring", session_id),
        AppCommand::TakeBackWorktree { session_id } => ("take_back", session_id),
        AppCommand::RemoveWorktree { session_id } => ("remove", session_id),
        _ => return None,
    };
    let mut seen = Sha256::new();
    seen.update(b"argentum.worktree.v1\0");
    seen.update(what);
    seen.update(session.as_bytes());
    Some(LocalAuthorityAction::MoveWorktree {
        digest: Sha256Digest(hex::encode(seen.finalize())),
    })
}

impl RuntimeService {
    /// The folder of the project, wherever a chat works.
    pub(super) fn home(&self) -> &Path {
        self.home.root()
    }

    fn can_have_worktrees(&self) -> bool {
        let home = self.home();
        // No process is started for this, since it is asked often.
        !cfg!(target_os = "android")
            && home.ancestors().any(|folder| folder.join(".git").exists())
            && has_git(home)
    }

    fn is_making(&self, session: SessionId) -> Result<bool, RuntimeError> {
        let making = self.worktrees.making.lock();
        Ok(making
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .contains(&session))
    }

    /// Which chats work in a worktree of their own.
    pub fn worktrees(&self) -> Result<Worktrees, RuntimeError> {
        let making = self
            .worktrees
            .making
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .clone();
        let chats = self.store.session_worktrees(self.project_id)?;
        let chats = chats.into_iter().map(|chat| ChatWorktree {
            session_id: chat.session,
            title: chat.title,
            making: making.contains(&chat.session),
            made: chat.made.map(|made| MadeWorktree {
                folder: made.folder(),
                away: made.is_away(),
                can_take_back: made.brought.is_some(),
                branch: made.branch,
            }),
        });
        Ok(Worktrees {
            chats: chats.collect(),
            always: self.store.worktrees_always(self.project_id)?,
            available: self.can_have_worktrees(),
        })
    }

    pub(super) fn publish_worktrees(&self) {
        if let Ok(worktrees) = self.worktrees() {
            self.publish_transient(AppEvent::WorktreesChanged(worktrees));
        }
    }

    pub(super) fn set_chat_worktree(
        &self,
        session: SessionId,
        on: bool,
    ) -> Result<(), RuntimeError> {
        if on && !self.can_have_worktrees() {
            return Err(refused(GitError::NoRepository));
        }
        if self.is_making(session)? {
            return Err(RuntimeError::Worktree(
                "it is being made right now. Wait for it first".into(),
            ));
        }
        let changed = self
            .store
            .want_session_worktree(self.project_id, session, None, on)?;
        if changed {
            self.publish_worktrees();
        }
        Ok(())
    }

    pub(super) fn set_worktrees_always(&self, on: bool) -> Result<(), RuntimeError> {
        self.store.set_worktrees_always(self.project_id, on)?;
        self.publish_worktrees();
        Ok(())
    }

    /// A new chat gets a worktree where the owner wants that for all of them.
    pub(super) fn begin_chat_place(&self, session: SessionId) -> Result<(), RuntimeError> {
        if self.store.worktrees_always(self.project_id)? && self.can_have_worktrees() {
            self.store
                .want_session_worktree(self.project_id, session, None, true)?;
            self.publish_worktrees();
        }
        Ok(())
    }

    /// A chat that goes on from another one gets a worktree if that one has one. It
    /// starts with the files as they are there.
    pub(super) fn fork_chat_place(
        &self,
        source: SessionId,
        fork: SessionId,
    ) -> Result<(), RuntimeError> {
        let from = self.store.session_worktree(self.project_id, source)?;
        if from.is_some() {
            self.store
                .want_session_worktree(self.project_id, fork, Some(source), true)?;
            self.publish_worktrees();
        }
        Ok(())
    }

    /// What the agent is told about its folder.
    pub(super) fn worktree_context(
        &self,
        session: SessionId,
    ) -> Result<Option<&'static str>, RuntimeError> {
        let chat = self.store.session_worktree(self.project_id, session)?;
        Ok(chat.is_some().then_some(GUIDANCE))
    }

    fn working_in(&self, place: &StoredPlace) -> Result<Self, RuntimeError> {
        // The sandbox follows the folder, so this must be the one that was made.
        if !is_in_place(&place.top, &place.inside) {
            return Err(refused(GitError::NoWorktree));
        }
        let broker = CapabilityBroker::new(place.folder(), self.home.policy().clone())?;
        Ok(Self {
            workspace: WorkspaceManager::new(broker),
            ..self.clone()
        })
    }

    pub(super) fn at_home(&self) -> Self {
        Self {
            workspace: self.home.clone(),
            ..self.clone()
        }
    }

    /// This runtime in the folder of a chat. It never falls back to the project: the
    /// files of a chat with a worktree are not there.
    pub(super) fn in_folder_of(&self, session: SessionId) -> Result<Self, RuntimeError> {
        let chat = self.store.session_worktree(self.project_id, session)?;
        match chat.and_then(|chat| chat.made) {
            Some(made) if made.is_away() => Err(RuntimeError::WorktreeAway),
            Some(made) => self.working_in(&made),
            None => Ok(self.at_home()),
        }
    }

    /// The same for what only reads. The project stands in where the folder is not there.
    pub(super) fn near_folder_of(&self, session: SessionId) -> Self {
        self.in_folder_of(session)
            .unwrap_or_else(|_| self.at_home())
    }

    /// The folder this runtime works in, as checks and their receipts name it.
    pub(super) fn work_key(&self) -> String {
        verification_workspace_key(self.workspace.root())
    }

    /// Whether the files of a chat are where this runtime works.
    fn shares_files_with(&self, session: SessionId) -> bool {
        self.in_folder_of(session)
            .is_ok_and(|there| there.workspace.root() == self.workspace.root())
    }

    /// This runtime where a command has its files, or nothing for one that has none.
    pub(super) fn in_folder_for(&self, command: &AppCommand) -> Result<Option<Self>, RuntimeError> {
        let session = match command {
            AppCommand::RequestTool { request } => Some(self.run_session(request.run_id)),
            AppCommand::ApproveTool { approval_id, .. } => {
                self.session_of_approval(*approval_id)?
            }
            AppCommand::RequestRestore { file_change_id } => self
                .store
                .file_change(self.project_id, *file_change_id)?
                .map(|change| change.session_id),
            AppCommand::RetryChangeRecovery { operation_id }
            | AppCommand::RequestRecoveryRestore { operation_id } => self
                .store
                .change_operation(self.project_id, *operation_id)?
                .map(|operation| operation.session_id),
            AppCommand::UndoAction { session_id, .. } => Some(*session_id),
            AppCommand::LoadContextSnapshot
            | AppCommand::InspectVerificationRunners
            | AppCommand::ReviewProjectVerification { .. }
            | AppCommand::ApproveProjectVerification { .. }
            | AppCommand::LoadVerificationEvidence { .. } => {
                return Ok(Some(self.near_folder_of(self.session_id())));
            }
            _ => None,
        };
        session
            .map(|session| self.in_folder_of(session))
            .transpose()
    }

    fn session_of_approval(&self, approval: ApprovalId) -> Result<Option<SessionId>, RuntimeError> {
        let run = self
            .pending_approvals
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&approval)
            .map(|pending| pending.request.run_id);
        if let Some(run) = run {
            return Ok(Some(self.run_session(run)));
        }
        let restores = self
            .pending_restores
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        Ok(restores
            .get(&approval)
            .map(|pending| pending.source_session_id))
    }

    /// What happened to a file since a change, by all who work in the same folder.
    pub(super) fn changes_in_same_folder(
        &self,
        record: &FileChangeRecord,
    ) -> Result<Vec<FileChangeRecord>, RuntimeError> {
        let mut here = BTreeMap::from([(record.session_id, true)]);
        let mut changes = self.store.changes_from(record)?;
        changes.retain(|change| {
            *here
                .entry(change.session_id)
                .or_insert_with(|| self.shares_files_with(change.session_id))
        });
        Ok(changes)
    }

    /// Whether a change to this file was cut off here and is not settled yet.
    pub(super) fn is_in_recovery(&self, path: &str) -> Result<bool, RuntimeError> {
        let unfinished = self.store.unfinished_change_operations(self.project_id)?;
        Ok(unfinished.iter().any(|operation| {
            operation.relative_path == path && self.shares_files_with(operation.session_id)
        }))
    }

    /// Ends a run whose folder could not be made.
    pub(super) fn end_without_folder(
        &self,
        session: SessionId,
        run: RunId,
        error: RuntimeError,
    ) -> Result<(), RuntimeError> {
        self.publish_conversation_snapshot(session)?;
        let stopped = self
            .cancellation_tokens
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&run)
            .is_some_and(CancellationToken::is_cancelled);
        if stopped {
            return self.emit(AppEvent::RunStatusChanged {
                run_id: run,
                lifecycle: TaskLifecycle::Cancelled,
            });
        }
        self.fail_run(run, &error)?;
        Err(error)
    }

    /// The same for a goal, before its first run.
    pub(super) async fn in_folder_for_goal(
        &self,
        session: SessionId,
    ) -> Result<Self, RuntimeError> {
        let stop = self.shutdown_cancellation.child_token();
        self.in_ready_folder(session, &stop).await
    }

    /// The same for a run that begins. Its first message makes the worktree, and one that
    /// was removed is made again.
    pub(super) async fn in_folder_for_run(
        &self,
        session: SessionId,
        run: RunId,
    ) -> Result<Self, RuntimeError> {
        let stop = self
            .cancellation_tokens
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .get(&run)
            .cloned()
            .unwrap_or_default();
        self.in_ready_folder(session, &stop).await
    }

    async fn in_ready_folder(
        &self,
        session: SessionId,
        stop: &CancellationToken,
    ) -> Result<Self, RuntimeError> {
        if self
            .store
            .session_worktree(self.project_id, session)?
            .is_none()
        {
            return Ok(self.at_home());
        }
        // It could be going away right now, or be made for a goal.
        let _turn = self.worktrees.turn.lock().await;
        let made = self
            .store
            .session_worktree(self.project_id, session)?
            .and_then(|chat| chat.made)
            .filter(|made| !made.is_away());
        let place = match made {
            Some(made) => made,
            None => {
                let _making = Making::new(self, session);
                // Nobody changes the choice from here on.
                let chat = self
                    .store
                    .session_worktree(self.project_id, session)?
                    .ok_or_else(|| refused(GitError::NoWorktree))?;
                let place = self.make_place(&chat, stop).await?;
                self.store.save_session_worktree(session, &place)?;
                place
            }
        };
        self.working_in(&place)
    }

    async fn make_place(
        &self,
        chat: &StoredWorktree,
        stop: &CancellationToken,
    ) -> Result<StoredPlace, RuntimeError> {
        let home = self.home();
        if let Some(made) = &chat.made {
            fetch_worktree(home, &made.top, &made.branch, stop)
                .await
                .map_err(refused)?;
            return Ok(made.clone());
        }
        let source = match chat.starts_from {
            Some(source) => self.store.session_worktree(self.project_id, source)?,
            None => None,
        };
        let source = source.and_then(|source| source.made);
        if let Some(source) = source.as_ref().filter(|source| source.is_away()) {
            fetch_worktree(home, &source.top, &source.branch, stop)
                .await
                .map_err(refused)?;
        }
        let from = source
            .as_ref()
            .map_or(home.to_path_buf(), StoredPlace::folder);
        let made = make_worktree(home, &from, stop).await.map_err(refused)?;
        Ok(StoredPlace {
            top: made.top,
            inside: made.inside,
            branch: made.branch,
            // What the other chat changed is new to the project here too.
            base: source.map_or(made.start, |source| source.base),
            brought: None,
        })
    }

    /// Refuses while a run could write to the same files.
    fn ensure_quiet(&self, session: SessionId, project: bool) -> Result<(), RuntimeError> {
        let mut working: BTreeSet<SessionId> = self
            .active_session_runs
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?
            .keys()
            .copied()
            .collect();
        let goals = self
            .active_supervisors
            .lock()
            .map_err(|_| RuntimeError::StateLockPoisoned)?;
        working.extend(goals.keys().copied());
        drop(goals);
        if working.contains(&session) {
            return Err(RuntimeError::Worktree(
                "this chat is still working. Try again when it is done".into(),
            ));
        }
        if project {
            for other in working {
                let place = self.store.session_worktree(self.project_id, other)?;
                if place.is_none() {
                    return Err(RuntimeError::Worktree(
                        "another chat is working in the project. Try again when it is done".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    fn made_place(&self, session: SessionId) -> Result<StoredPlace, RuntimeError> {
        self.store
            .session_worktree(self.project_id, session)?
            .and_then(|chat| chat.made)
            .ok_or_else(|| refused(GitError::NoWorktree))
    }

    fn brought(&self, session_id: SessionId, files: Vec<String>, taken_back: bool) {
        self.publish_transient(AppEvent::WorktreeBrought(BroughtChanges {
            session_id,
            files,
            taken_back,
        }));
        self.publish_worktrees();
    }

    /// Writes into the project what changed in the worktree of a chat since the last
    /// time. It stands there in no commit, beside what the owner changed.
    pub(super) async fn bring_worktree(&self, session: SessionId) -> Result<(), RuntimeError> {
        let _turn = self.worktrees.turn.lock().await;
        self.ensure_quiet(session, true)?;
        let mut place = self.made_place(session)?;
        if place.is_away() {
            return Err(RuntimeError::WorktreeAway);
        }
        let (home, stop) = (self.home(), self.shutdown_cancellation.child_token());
        let theirs = state_of_worktree(home, &place.top, &stop)
            .await
            .map_err(refused)?;
        let fitting = fit_into(home, &place.base, &theirs, &stop)
            .await
            .map_err(refused)?;
        let files = fitting.files.clone();
        if files.is_empty() {
            self.brought(session, files, false);
            return Ok(());
        }
        // This is kept first. So files that were written before an error can be taken
        // back too.
        let was = place.clone();
        place.brought = Some(StoredBrought {
            before: fitting.before.clone(),
            after: fitting.after.clone(),
            base: std::mem::replace(&mut place.base, theirs),
        });
        self.store.save_session_worktree(session, &place)?;
        if let Err(error) = fitting.write(&stop).await {
            if self.is_as_before(&place).await {
                self.store.save_session_worktree(session, &was)?;
            }
            self.publish_worktrees();
            return Err(refused(error));
        }
        self.brought(session, files, false);
        Ok(())
    }

    /// Whether nothing of the last changes is in the project.
    async fn is_as_before(&self, place: &StoredPlace) -> bool {
        let Some(brought) = &place.brought else {
            return true;
        };
        let stop = self.shutdown_cancellation.child_token();
        let fitting = fit_into(self.home(), &brought.after, &brought.before, &stop).await;
        fitting.is_ok_and(|fitting| fitting.files.is_empty())
    }

    /// Takes what was brought last out of the project again. What the owner changed since
    /// then stays.
    pub(super) async fn take_back_worktree(&self, session: SessionId) -> Result<(), RuntimeError> {
        let _turn = self.worktrees.turn.lock().await;
        self.ensure_quiet(session, true)?;
        let mut place = self.made_place(session)?;
        let Some(brought) = place.brought.take() else {
            return Err(RuntimeError::Worktree(
                "there is nothing to take back".into(),
            ));
        };
        let (home, stop) = (self.home(), self.shutdown_cancellation.child_token());
        let fitting = fit_into(home, &brought.after, &brought.before, &stop)
            .await
            .map_err(refused)?;
        let files = fitting.files.clone();
        fitting.write(&stop).await.map_err(refused)?;
        place.base = brought.base;
        self.store.save_session_worktree(session, &place)?;
        self.brought(session, files, true);
        Ok(())
    }

    /// Removes the folder of a worktree. Its branch and its changes stay in the
    /// repository, and the next message makes the folder again.
    pub(super) async fn remove_worktree(&self, session: SessionId) -> Result<(), RuntimeError> {
        let _turn = self.worktrees.turn.lock().await;
        self.ensure_quiet(session, false)?;
        let mut place = self.made_place(session)?;
        let stop = self.shutdown_cancellation.child_token();
        // One that works there would hold the folder.
        self.code_servers.stop_in(&place.top).await;
        let branch = put_worktree_away(self.home(), &place.top, &stop)
            .await
            .map_err(refused)?;
        if let Some(branch) = branch.filter(|branch| *branch != place.branch) {
            place.branch = branch;
            self.store.save_session_worktree(session, &place)?;
        }
        self.publish_worktrees();
        Ok(())
    }
}
