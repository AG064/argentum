// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The fixed Git commands that look at a repository around an action of the agent, and
//! that take the action back. No text of a model reaches them: names and paths come from
//! the operation that was carried out, and object IDs from Git itself. None of them runs
//! a hook, talks to a server, or loses a commit that something still points to.

use std::path::Path;

use argentum_domain::GitOperation;
use tokio_util::sync::CancellationToken;

use crate::{
    executable::resolve_fixed_executable,
    git::{git_environment, validate_branch_name, validate_git_path, validate_git_paths},
    git::{validate_git_reference, validate_worktree_path},
    GitError, ProcessError, ProcessResult, ProcessRunner, ProcessSpec, ProcessState,
};

/// The most files whose earlier content is looked up before a restore.
pub const MAX_RESTORED_FILES: usize = 64;

/// A question to a repository. The answer is one line, or nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitLook<'a> {
    /// The commit that is checked out. A new repository has none.
    Head,
    /// The branch that is checked out, unless a commit is checked out by itself.
    CurrentBranch,
    /// The commit a branch is at.
    Branch(&'a str),
    /// What is staged, as a tree.
    Staged,
    /// The commit and the ones it was made from.
    Parents(&'a str),
    /// A branch of a server that has the commit.
    OnServer(&'a str),
    /// What is staged under these paths and is not in this tree.
    StagedSince(&'a str, &'a [String]),
    /// The whole path of the worktree in a folder.
    Worktree(&'a str),
    /// What is in a worktree and in no commit, ignored files too.
    Uncommitted(&'a str),
    /// The files that a restore would write, apart by NUL.
    Restored {
        path: &'a str,
        source: Option<&'a str>,
    },
}

/// Takes one action back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitTakeBack<'a> {
    /// Stages for these paths what was staged in this tree.
    Stage(&'a str, &'a [String]),
    /// Moves the branch from the first commit to the second. Files and what is staged stay.
    MoveHead(&'a str, Option<&'a str>),
    DropBranch(&'a str),
    SwitchTo(&'a str),
    CheckOut(&'a str),
    /// By its whole path. Git takes the end of one for any worktree that ends in it. It
    /// refuses one with changes in it, but says nothing about ignored files.
    RemoveWorktree(&'a str),
}

impl GitLook<'_> {
    fn arguments(&self) -> Result<Vec<String>, GitError> {
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        Ok(match self {
            Self::Head => words(&["rev-parse", "--quiet", "--verify", "HEAD^{commit}"]),
            Self::CurrentBranch => words(&["symbolic-ref", "--quiet", "--short", "HEAD"]),
            Self::Branch(name) => {
                validate_branch_name(name)?;
                let name = format!("refs/heads/{name}");
                words(&["rev-parse", "--quiet", "--verify", &name])
            }
            Self::Staged => words(&["write-tree"]),
            Self::Parents(commit) => {
                validate_object(commit)?;
                words(&["rev-list", "--parents", "--max-count=1", commit])
            }
            Self::OnServer(commit) => {
                validate_object(commit)?;
                let holds = format!("--contains={commit}");
                words(&[
                    "for-each-ref",
                    "--count=1",
                    "--format=%(refname)",
                    &holds,
                    "refs/remotes",
                ])
            }
            Self::StagedSince(tree, paths) => {
                validate_object(tree)?;
                validate_git_paths(paths)?;
                let mut all: Vec<String> =
                    words(&["diff-index", "--cached", "--name-only", "-z", tree, "--"]);
                all.extend(paths.iter().cloned());
                all
            }
            Self::Worktree(path) => {
                validate_worktree_path(path)?;
                words(&["-C", path, "rev-parse", "--show-toplevel"])
            }
            Self::Uncommitted(path) => {
                validate_worktree_path(path)?;
                words(&["-C", path, "status", "--porcelain", "--ignored"])
            }
            Self::Restored { path, source } => {
                validate_git_path(path)?;
                let mut all: Vec<String> = words(&[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--name-only",
                    "--relative",
                    "-z",
                ]);
                if let Some(source) = source {
                    validate_git_reference(source)?;
                    all.push((*source).to_owned());
                }
                all.extend(["--".to_owned(), (*path).to_owned()]);
                all
            }
        })
    }
}

impl GitTakeBack<'_> {
    fn arguments(&self) -> Result<Vec<String>, GitError> {
        let words = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect();
        Ok(match self {
            Self::Stage(tree, paths) => {
                validate_object(tree)?;
                validate_git_paths(paths)?;
                let mut all: Vec<String> = words(&["reset", "--quiet", tree, "--"]);
                all.extend(paths.iter().cloned());
                all
            }
            // Git moves it only while it is still at the first one.
            Self::MoveHead(from, Some(to)) => {
                validate_object(from)?;
                validate_object(to)?;
                words(&[
                    "update-ref",
                    "-m",
                    "argentum: commit taken back",
                    "HEAD",
                    to,
                    from,
                ])
            }
            Self::MoveHead(from, None) => {
                validate_object(from)?;
                words(&["update-ref", "-d", "HEAD", from])
            }
            Self::DropBranch(name) => {
                validate_branch_name(name)?;
                words(&["branch", "--quiet", "-D", "--", name])
            }
            Self::SwitchTo(name) => {
                validate_branch_name(name)?;
                words(&["switch", "--quiet", "--no-guess", name])
            }
            Self::CheckOut(commit) => {
                validate_object(commit)?;
                words(&["switch", "--quiet", "--detach", commit])
            }
            Self::RemoveWorktree(path) => {
                validate_worktree_path(path)?;
                words(&["worktree", "remove", "--", path])
            }
        })
    }
}

/// The whole ID of an object, as Git prints it.
pub fn validate_object(id: &str) -> Result<(), GitError> {
    let whole = matches!(id.len(), 40 | 64);
    if whole
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        Ok(())
    } else {
        Err(GitError::InvalidReference)
    }
}

/// Git with these arguments. No hook of the repository runs.
pub(crate) fn spec(arguments: Vec<String>, repository: &Path) -> Result<ProcessSpec, GitError> {
    let executable = resolve_fixed_executable("git", &[repository])
        .ok_or_else(|| ProcessError::FixedExecutableUnavailable("git".into()))?;
    let mut all: Vec<String> = ["core.fsmonitor=false", "core.hooksPath=/dev/null"]
        .into_iter()
        .flat_map(|setting| ["-c".to_owned(), setting.to_owned()])
        .collect();
    all.extend(arguments);
    let spec = ProcessSpec::argv(executable.to_string_lossy().into_owned(), all, repository)?;
    Ok(spec.with_environment(git_environment())?)
}

/// Whether Git carried it out.
pub fn succeeded(result: &ProcessResult) -> bool {
    result.state == ProcessState::Exited && result.exit_code == Some(0)
}

/// Asks a repository. Nothing where Git has no answer.
pub async fn look_at_git(
    look: &GitLook<'_>,
    repository: &Path,
    cancellation: CancellationToken,
) -> Result<Option<String>, GitError> {
    let spec = spec(look.arguments()?, repository)?;
    let result = ProcessRunner.run(spec, cancellation).await?;
    let whole = succeeded(&result) && !result.stdout_truncated;
    Ok(whole.then(|| result.stdout.trim_end_matches(['\n', '\r']).to_owned()))
}

pub async fn take_back_in_git(
    action: &GitTakeBack<'_>,
    repository: &Path,
    cancellation: CancellationToken,
) -> Result<ProcessResult, GitError> {
    let spec = spec(action.arguments()?, repository)?;
    Ok(ProcessRunner.run(spec, cancellation).await?)
}

/// Whether an operation leaves something behind that can be taken back here.
pub const fn can_take_back(operation: &GitOperation) -> bool {
    matches!(
        operation,
        GitOperation::Add { .. }
            | GitOperation::Commit { .. }
            | GitOperation::BranchCreate { .. }
            | GitOperation::BranchSwitch { .. }
            | GitOperation::WorktreeCreate { .. }
    )
}
