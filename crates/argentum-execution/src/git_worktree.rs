// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! A chat's own worktree: a copy of the project as it is now, beside the project, on a
//! branch of its own. And the way back for what was changed in it.
//!
//! What a folder holds is kept as a commit that is on no branch, made with an index of
//! its own. So what is in no commit yet goes along, and neither the owner's index nor a
//! branch changes.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{
    executable::resolve_fixed_executable,
    git::validate_branch_name,
    git_undo::{spec, succeeded, validate_object},
    GitError, ProcessResult, ProcessRunner, ProcessState,
};

/// A checkout of a large project takes a while.
const LONG: Duration = Duration::from_secs(600);
/// A list of files this long is not read to its end.
const LIST_BYTES: usize = 1024 * 1024;
/// What is in no commit is stored in the repository, so there is a limit to it.
const MAX_NEW_FILES: usize = 10_000;
const MAX_NEW_BYTES: u64 = 512 * 1024 * 1024;
const MESSAGE: &str = "Argentum: a folder as it was";

const FIRST: [&str; 24] = [
    "amber", "bold", "brisk", "bright", "calm", "clear", "cool", "crisp", "deep", "early", "fair",
    "fine", "keen", "light", "mild", "neat", "pale", "plain", "quiet", "quick", "sharp", "still",
    "swift", "warm",
];
const SECOND: [&str; 24] = [
    "basalt", "bronze", "cedar", "chrome", "cobalt", "copper", "coral", "flint", "garnet",
    "granite", "indigo", "iron", "ivory", "jade", "linen", "marble", "nickel", "onyx", "opal",
    "pewter", "quartz", "silver", "slate", "topaz",
];

/// A repository, seen from one of its folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// The folder with the whole checkout.
    pub top: PathBuf,
    /// The way from there to the folder that was asked about. Empty when it is the same.
    pub inside: String,
    /// What Git keeps for all worktrees together.
    shared: PathBuf,
    /// What Git keeps for this one.
    own: PathBuf,
}

/// A worktree that was made for a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorktree {
    pub top: PathBuf,
    pub inside: String,
    pub branch: String,
    /// What it started with, as a commit.
    pub start: String,
}

/// A folder's files at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    /// The commit that is checked out.
    head: String,
    commit: String,
    tree: String,
}

/// Goes away with the file it names.
struct OwnIndex(PathBuf);

impl OwnIndex {
    fn of(repository: &Repository) -> Self {
        let name = format!("argentum-{}.index", Uuid::new_v4().simple());
        Self(repository.own.join(name))
    }
}

impl Drop for OwnIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(self.0.with_extension("index.lock"));
    }
}

/// The first line in which Git says why it did not do something.
pub fn why_git_refused(result: &ProcessResult) -> String {
    match result.state {
        ProcessState::Cancelled => return "it was stopped".to_owned(),
        ProcessState::TimedOut => return "it took too long".to_owned(),
        ProcessState::Exited => {}
    }
    let said = result.stderr.lines().map(|line| {
        let line = line.trim();
        let line = line.strip_prefix("fatal: ").unwrap_or(line);
        line.strip_prefix("error: ").unwrap_or(line)
    });
    said.into_iter()
        .find(|line| !line.is_empty() && !line.starts_with("warning:"))
        .unwrap_or("it gave no reason")
        .to_owned()
}

/// Git in one folder, with an index of its own where one is given.
struct Git<'a> {
    folder: &'a Path,
    index: Option<&'a Path>,
    stop: &'a CancellationToken,
}

impl<'a> Git<'a> {
    fn at(folder: &'a Path, stop: &'a CancellationToken) -> Self {
        Self {
            folder,
            index: None,
            stop,
        }
    }

    fn with(folder: &'a Path, index: &'a OwnIndex, stop: &'a CancellationToken) -> Self {
        Self {
            folder,
            index: Some(&index.0),
            stop,
        }
    }

    async fn run(&self, words: &[&str]) -> Result<ProcessResult, GitError> {
        let mut all = vec!["-c".to_owned(), "core.longpaths=true".to_owned()];
        all.extend(words.iter().map(|word| (*word).to_owned()));
        let mut spec = spec(all, self.folder)?
            .with_timeout(LONG)?
            .with_output_limit(LIST_BYTES)?;
        if let Some(index) = self.index {
            spec = spec.with_git_index(index)?;
        }
        Ok(ProcessRunner.run(spec, self.stop.clone()).await?)
    }

    /// What Git answers, or why it did not.
    async fn ask(&self, words: &[&str]) -> Result<String, GitError> {
        let result = self.run(words).await?;
        if !succeeded(&result) {
            return Err(GitError::Refused(why_git_refused(&result)));
        }
        if result.stdout_truncated {
            return Err(GitError::PathLimit);
        }
        Ok(result.stdout.trim_end_matches(['\n', '\r']).to_owned())
    }

    /// An answer that may be no.
    async fn find(&self, words: &[&str]) -> Result<Option<String>, GitError> {
        let result = self.run(words).await?;
        if matches!(result.state, ProcessState::Cancelled) {
            return Err(GitError::Refused(why_git_refused(&result)));
        }
        let answer = result.stdout.trim_end_matches(['\n', '\r']);
        Ok((succeeded(&result) && !answer.is_empty()).then(|| answer.to_owned()))
    }

    /// A commit on no branch. It does not carry the name of the owner.
    async fn commit(&self, tree: &str, parent: &str) -> Result<String, GitError> {
        let who = ["author", "committer"].map(|role| {
            [
                "-c".to_owned(),
                format!("{role}.name=Argentum"),
                "-c".to_owned(),
                format!("{role}.email=argentum@localhost.invalid"),
            ]
        });
        let mut words: Vec<&str> = who.iter().flatten().map(String::as_str).collect();
        words.extend(["commit-tree", tree, "-p", parent, "-m", MESSAGE]);
        self.ask(&words).await
    }

    async fn object(&self, name: &str) -> Result<Option<String>, GitError> {
        self.find(&["rev-parse", "--quiet", "--verify", name]).await
    }
}

fn text(path: &Path) -> Result<&str, GitError> {
    path.to_str().ok_or(GitError::InvalidPath)
}

/// Git writes paths with slashes on every system.
fn native(path: &str) -> PathBuf {
    #[cfg(windows)]
    let path = path.replace('/', "\\");
    path.into()
}

fn names(list: &str) -> impl Iterator<Item = &str> {
    list.split('\0').filter(|name| !name.is_empty())
}

/// Whether Git is on this computer. One in the project's folder does not count.
pub fn has_git(folder: &Path) -> bool {
    resolve_fixed_executable("git", &[folder]).is_some()
}

/// The repository a folder is in, or nothing where there is none.
pub async fn repository_of(
    folder: &Path,
    stop: &CancellationToken,
) -> Result<Option<Repository>, GitError> {
    let words = [
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-common-dir",
        "--git-dir",
        "--show-prefix",
    ];
    let result = Git::at(folder, stop).run(&words).await?;
    if !succeeded(&result) {
        let none = result.stderr.contains("not a git repository")
            || result.stderr.contains("must be run in a work tree");
        return if none {
            Ok(None)
        } else {
            Err(GitError::Refused(why_git_refused(&result)))
        };
    }
    let mut lines = result.stdout.lines();
    let mut next = || lines.next().unwrap_or_default().to_owned();
    let (top, shared, own, inside) = (next(), next(), next(), next());
    if top.is_empty() || shared.is_empty() || own.is_empty() {
        return Ok(None);
    }
    Ok(Some(Repository {
        top: native(&top),
        inside: inside.trim_end_matches('/').to_owned(),
        shared: shared.into(),
        own: own.into(),
    }))
}

async fn needed(folder: &Path, stop: &CancellationToken) -> Result<Repository, GitError> {
    repository_of(folder, stop)
        .await?
        .ok_or(GitError::NoRepository)
}

/// Looks at the files of a folder and keeps them as they are now. The index that is
/// given holds the same files afterwards.
async fn keep(
    folder: &Path,
    repository: &Repository,
    index: &OwnIndex,
    stop: &CancellationToken,
) -> Result<Kept, GitError> {
    let plain = Git::at(folder, stop);
    let own = Git::with(folder, index, stop);
    let head = plain
        .object("HEAD^{commit}")
        .await?
        .ok_or(GitError::NoCommit)?;
    ensure_room(folder, &plain).await?;
    // With a copy of the index, only files that changed are read.
    match tokio::fs::copy(repository.own.join("index"), &index.0).await {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            own.ask(&["read-tree", &head]).await?;
        }
        Err(error) => return Err(GitError::Files(error.to_string())),
    }
    own.ask(&["add", "--all", "--", "."]).await?;
    let tree = own.ask(&["write-tree"]).await?;
    let known = plain.object(&format!("{head}^{{tree}}")).await?;
    let commit = if known.as_ref() == Some(&tree) {
        head.clone()
    } else {
        own.commit(&tree, &head).await?
    };
    Ok(Kept { head, commit, tree })
}

/// New files that Git does not know go along, but a folder full of data does not.
async fn ensure_room(folder: &Path, git: &Git<'_>) -> Result<(), GitError> {
    let list = [
        "ls-files",
        "--others",
        "--exclude-standard",
        "-z",
        "--",
        ".",
    ];
    let files = match git.ask(&list).await {
        Ok(files) => files,
        Err(GitError::PathLimit) => return Err(GitError::TooMuchNew),
        Err(error) => return Err(error),
    };
    let sizes = names(&files).map(|name| {
        let file = fs::symlink_metadata(folder.join(name));
        file.map_or(0, |file| file.len())
    });
    let (count, bytes) = sizes.fold((0, 0_u64), |(count, all), one| {
        (count + 1, all.saturating_add(one))
    });
    if count > MAX_NEW_FILES || bytes > MAX_NEW_BYTES {
        return Err(GitError::TooMuchNew);
    }
    Ok(())
}

/// The folder beside a project where the worktrees of its chats are.
pub fn worktrees_beside(top: &Path) -> Option<PathBuf> {
    let name = top.file_name()?.to_str()?;
    Some(top.parent()?.join(format!("{name}.worktrees")))
}

/// A real folder, and no link to another place.
fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_dir() && !found.is_symlink())
}

/// Whether the folder of a chat is the one that was made, and no link on the way to it
/// leads to another place.
pub fn is_in_place(top: &Path, inside: &str) -> bool {
    let mut folder = top.to_path_buf();
    let mut below = Path::new(inside).components();
    top.parent().is_some_and(is_real_folder)
        && is_real_folder(top)
        && below.all(|part| {
            folder.push(part);
            is_real_folder(&folder)
        })
}

fn random_name(attempt: usize) -> String {
    let seed = Uuid::new_v4().as_u128();
    let pick = |words: &[&'static str], seed: u128| {
        words[usize::try_from(seed % words.len() as u128).unwrap_or_default()]
    };
    let name = format!("{}-{}", pick(&FIRST, seed), pick(&SECOND, seed >> 64));
    if attempt < 8 {
        name
    } else {
        format!("{name}-{:04x}", (seed >> 32) & 0xffff)
    }
}

/// Makes a worktree for a chat. It starts with what `from` holds now, which is the
/// project's folder or the worktree of another chat.
pub async fn make_worktree(
    project: &Path,
    from: &Path,
    stop: &CancellationToken,
) -> Result<NewWorktree, GitError> {
    let repository = needed(project, stop).await?;
    let source = needed(from, stop).await?;
    if source.shared != repository.shared {
        return Err(GitError::NoRepository);
    }
    let beside = worktrees_beside(&repository.top).ok_or(GitError::NoRoomBeside)?;
    let made = fs::create_dir(&beside);
    if !is_real_folder(&beside) {
        return Err(match made {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                GitError::Files(format!("{} could not be made: {error}", beside.display()))
            }
            _ => GitError::NoRoomBeside,
        });
    }
    let started = async {
        let index = OwnIndex::of(&source);
        let kept = keep(from, &source, &index, stop).await?;
        let git = Git::at(project, stop);
        // A branch of this name leaves no room for branches below it.
        let below = git.object("refs/heads/argentum").await?.is_none();
        for attempt in 0..32 {
            let name = random_name(attempt);
            let branch = format!("argentum{}{name}", if below { '/' } else { '-' });
            validate_branch_name(&branch)?;
            let top = beside.join(&name);
            let taken = fs::symlink_metadata(&top).is_ok()
                || git.object(&format!("refs/heads/{branch}")).await?.is_some();
            if taken {
                continue;
            }
            let new = Branch::New(&branch, &kept.head);
            let made = check_out(&git, &top, new, &kept.head, &kept.commit).await;
            if let Err(error) = made {
                clear(project, &top).await;
                let _ = Git::at(project, &CancellationToken::new())
                    .run(&["branch", "--quiet", "-D", "--", &branch])
                    .await;
                return Err(error);
            }
            return Ok(NewWorktree {
                top,
                inside: repository.inside.clone(),
                branch,
                start: kept.commit,
            });
        }
        Err(GitError::NoRoomBeside)
    };
    let started = started.await;
    if started.is_err() {
        // Only an empty folder goes.
        let _ = fs::remove_dir(&beside);
    }
    started
}

enum Branch<'a> {
    New(&'a str, &'a str),
    Known(&'a str),
}

/// Checks a branch out into a folder that is not there yet, and puts there what is in no
/// commit. That stays in no commit there too.
async fn check_out(
    git: &Git<'_>,
    top: &Path,
    branch: Branch<'_>,
    head: &str,
    state: &str,
) -> Result<(), GitError> {
    let folder = text(top)?;
    match branch {
        Branch::New(name, at) => {
            let words = [
                "worktree",
                "add",
                "--quiet",
                "--no-track",
                "-b",
                name,
                folder,
                at,
            ];
            git.ask(&words).await?;
        }
        Branch::Known(name) => {
            git.ask(&["worktree", "add", "--quiet", folder, name])
                .await?;
        }
    }
    if state == head {
        return Ok(());
    }
    let there = Git::at(top, git.stop);
    there.ask(&["read-tree", "-m", "-u", "HEAD", state]).await?;
    there.ask(&["reset", "--quiet"]).await?;
    Ok(())
}

/// Takes away a folder that this made, and what Git knows of it.
async fn clear(project: &Path, top: &Path) {
    let folder = top.to_path_buf();
    // This never follows a link out of the folder. Git's own way did, at times.
    let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(folder)).await;
    if let Some(folder) = top.to_str() {
        let _ = Git::at(project, &CancellationToken::new())
            .run(&["worktree", "remove", "--force", "--", folder])
            .await;
    }
}

/// Whether the folder is there and Git knows it as a worktree of the project.
pub async fn is_worktree_of(
    project: &Path,
    top: &Path,
    stop: &CancellationToken,
) -> Result<bool, GitError> {
    Ok(own_worktree(project, top, stop).await?.is_some())
}

async fn own_worktree(
    project: &Path,
    top: &Path,
    stop: &CancellationToken,
) -> Result<Option<Repository>, GitError> {
    if !is_real_folder(top) || !top.join(".git").is_file() {
        return Ok(None);
    }
    let main = needed(project, stop).await?;
    let Some(found) = repository_of(top, stop).await? else {
        return Ok(None);
    };
    let same = found.inside.is_empty() && found.shared == main.shared && found.own != found.shared;
    Ok(same.then_some(found))
}

/// Removes the folder of a worktree. Its branch stays, and what is in no commit is kept
/// in the repository, so [`fetch_worktree`] makes the same folder again. Only what Git
/// ignores, such as build output, is gone. The answer is the branch that was checked out.
pub async fn put_worktree_away(
    project: &Path,
    top: &Path,
    stop: &CancellationToken,
) -> Result<Option<String>, GitError> {
    let Some(repository) = own_worktree(project, top, stop).await? else {
        return Err(GitError::NoWorktree);
    };
    let name = top
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(GitError::InvalidPath)?;
    let git = Git::at(top, stop);
    let branch = git
        .find(&["symbolic-ref", "--quiet", "--short", "HEAD"])
        .await?;
    let kept = {
        let index = OwnIndex::of(&repository);
        keep(top, &repository, &index, stop).await?
    };
    // Without a branch, nothing else holds the commit.
    if kept.commit != kept.head || branch.is_none() {
        git.ask(&["update-ref", &kept_as(name), &kept.commit])
            .await?;
    }
    // A folder that a program works in cannot be moved. Then nothing was lost yet.
    let going = top.with_file_name(format!("{name}.{}", Uuid::new_v4().simple()));
    let moved = tokio::fs::rename(top, &going).await;
    if moved.is_err() {
        return Err(GitError::FolderInUse);
    }
    let _ = tokio::task::spawn_blocking(move || fs::remove_dir_all(going)).await;
    clear(project, top).await;
    if let Some(beside) = top.parent() {
        let _ = fs::remove_dir(beside);
    }
    Ok(branch)
}

fn kept_as(name: &str) -> String {
    format!("refs/argentum/kept/{name}")
}

/// Makes the folder of a worktree again, as it was when it was put away. A folder that
/// the owner deleted comes back as its branch is.
pub async fn fetch_worktree(
    project: &Path,
    top: &Path,
    branch: &str,
    stop: &CancellationToken,
) -> Result<(), GitError> {
    validate_branch_name(branch)?;
    if fs::symlink_metadata(top).is_ok() {
        return Err(GitError::FolderTaken);
    }
    let name = top.file_name().and_then(|name| name.to_str());
    let name = kept_as(name.ok_or(GitError::InvalidPath)?);
    let git = Git::at(project, stop);
    let at = git
        .object(&format!("refs/heads/{branch}^{{commit}}"))
        .await?;
    let kept = git.object(&format!("{name}^{{commit}}")).await?;
    let commit = kept.or(at.clone()).ok_or(GitError::NoWorktree)?;
    let head = match &at {
        Some(at) => at.clone(),
        // The branch is gone, so it begins again where the work began.
        None => git
            .object(&format!("{commit}^"))
            .await?
            .unwrap_or(commit.clone()),
    };
    if let Some(beside) = top.parent() {
        let _ = fs::create_dir(beside);
        if !is_real_folder(beside) {
            return Err(GitError::NoRoomBeside);
        }
    }
    // Git still knows a folder that was deleted without it.
    clear(project, top).await;
    let branch = match at {
        Some(_) => Branch::Known(branch),
        None => Branch::New(branch, &head),
    };
    if let Err(error) = check_out(&git, top, branch, &head, &commit).await {
        clear(project, top).await;
        return Err(error);
    }
    // What it held is in the folder again.
    let _ = git.run(&["update-ref", "-d", &name]).await;
    Ok(())
}

/// What a worktree holds now, as a commit.
pub async fn state_of_worktree(
    project: &Path,
    top: &Path,
    stop: &CancellationToken,
) -> Result<String, GitError> {
    let Some(repository) = own_worktree(project, top, stop).await? else {
        return Err(GitError::NoWorktree);
    };
    let index = OwnIndex::of(&repository);
    Ok(keep(top, &repository, &index, stop).await?.commit)
}

/// Changes that fit into a folder and are not written yet.
pub struct Fitting<'a> {
    folder: &'a Path,
    index: OwnIndex,
    /// What the folder held, and what it will hold.
    pub before: String,
    pub after: String,
    /// What is written, added or deleted.
    pub files: Vec<String>,
}

/// Sees how what changed between two commits fits into a folder with changes of its own.
/// Nothing is written yet. The owner's index and branch are never written to, so the
/// changes stand there like any others that are in no commit.
pub async fn fit_into<'a>(
    folder: &'a Path,
    base: &str,
    theirs: &str,
    stop: &CancellationToken,
) -> Result<Fitting<'a>, GitError> {
    validate_object(base)?;
    validate_object(theirs)?;
    let repository = needed(folder, stop).await?;
    let index = OwnIndex::of(&repository);
    let ours = keep(folder, &repository, &index, stop).await?;
    let git = Git::at(folder, stop);
    let mut words = vec![
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
    ];
    let named = format!("--merge-base={base}");
    // Git throws commits away that are on no branch, after some weeks. It then finds an
    // older one that both have in common.
    if git.object(&format!("{base}^{{commit}}")).await?.is_some() {
        words.push(&named);
    }
    words.extend([ours.commit.as_str(), theirs]);
    let merged = git.run(&words).await?;
    let mut said = names(&merged.stdout);
    let tree = said.next().unwrap_or_default().trim().to_owned();
    if merged.state == ProcessState::Exited && merged.exit_code == Some(1) {
        let mut files: Vec<String> = said.map(str::to_owned).collect();
        files.sort_unstable();
        files.dedup();
        return Err(GitError::Collides(files));
    }
    if !succeeded(&merged) {
        let old = merged.stderr.contains("usage:") || merged.stderr.contains("unknown option");
        return Err(if old {
            GitError::TooOld
        } else {
            GitError::Refused(why_git_refused(&merged))
        });
    }
    validate_object(&tree)?;
    let changed = [
        "diff-tree",
        "-r",
        "--name-only",
        "--no-renames",
        "-z",
        &ours.tree,
        &tree,
    ];
    let files = git.ask(&changed).await?;
    let files: Vec<String> = names(&files).map(str::to_owned).collect();
    let after = if files.is_empty() {
        ours.commit.clone()
    } else {
        git.commit(&tree, &ours.commit).await?
    };
    Ok(Fitting {
        folder,
        index,
        before: ours.commit,
        after,
        files,
    })
}

impl Fitting<'_> {
    /// Writes the files. Git looks at each of them first, and writes none where one was
    /// changed since.
    pub async fn write(self, stop: &CancellationToken) -> Result<(), GitError> {
        if self.files.is_empty() {
            return Ok(());
        }
        let git = Git::with(self.folder, &self.index, stop);
        git.ask(&["read-tree", "-m", "-u", &self.before, &self.after])
            .await
            .map(drop)
    }
}

// The Git tests run real Git; Android has none.
#[cfg(test)]
#[cfg(not(target_os = "android"))]
mod tests;
