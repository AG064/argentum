// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

use std::process::Command;

use super::*;

/// A project in a folder of its own, so that what stands beside it is known.
struct Place {
    _all: tempfile::TempDir,
    project: PathBuf,
}

fn git(folder: &Path, words: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "core.autocrlf=false"])
        .args(words)
        .current_dir(folder)
        .output()
        .expect("Git runs");
    assert!(
        output.status.success(),
        "{words:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_owned()
}

fn write(folder: &Path, name: &str, content: &str) {
    let file = folder.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

fn read(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).unwrap_or_else(|_| "gone".to_owned())
}

fn numbered(lines: std::ops::Range<u32>) -> String {
    lines.map(|line| format!("line {line}\n")).collect()
}

impl Place {
    fn new() -> Self {
        let all = tempfile::tempdir().unwrap();
        let project = all.path().join("shop");
        fs::create_dir(&project).unwrap();
        for words in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
            &["config", "core.autocrlf", "false"],
        ] {
            git(&project, words);
        }
        write(&project, "long.txt", &numbered(1..40));
        write(&project, "old.txt", "old\n");
        write(&project, ".gitignore", "build/\n");
        git(&project, &["add", "."]);
        git(&project, &["commit", "--quiet", "-m", "first"]);
        Self { _all: all, project }
    }

    /// All that the owner sees of the repository, except branches of ours.
    fn seen(&self) -> String {
        let project = &self.project;
        [
            git(project, &["status", "--short", "--branch"]),
            git(project, &["diff", "--cached"]),
            git(project, &["rev-parse", "HEAD"]),
            git(project, &["stash", "list"]),
        ]
        .join("\n")
    }

    async fn worktree(&self) -> NewWorktree {
        make_worktree(&self.project, &self.project, &go())
            .await
            .expect("a worktree")
    }

    async fn state(&self, made: &NewWorktree) -> String {
        state_of_worktree(&self.project, &made.top, &go())
            .await
            .expect("a state")
    }

    /// Brings what changed since `base`, and says which files that wrote.
    async fn bring(&self, base: &str, theirs: &str) -> Result<Vec<String>, GitError> {
        let fitting = fit_into(&self.project, base, theirs, &go()).await?;
        let files = fitting.files.clone();
        fitting.write(&go()).await?;
        Ok(files)
    }
}

fn go() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test]
async fn a_worktree_starts_with_the_project_as_it_is_now() {
    let place = Place::new();
    write(&place.project, "old.txt", "changed, in no commit\n");
    write(&place.project, "new/file.txt", "new\n");
    write(&place.project, "staged.txt", "staged\n");
    write(&place.project, "build/out.bin", "output\n");
    git(&place.project, &["add", "staged.txt"]);
    let before = place.seen();

    let made = place.worktree().await;
    assert_eq!(read(&made.top, "old.txt"), "changed, in no commit\n");
    assert_eq!(read(&made.top, "new/file.txt"), "new\n");
    assert_eq!(read(&made.top, "staged.txt"), "staged\n");
    assert_eq!(read(&made.top, "build/out.bin"), "gone", "Git ignores it");
    assert_eq!(
        made.top.parent().unwrap().file_name().unwrap(),
        "shop.worktrees"
    );
    assert_eq!(git(&made.top, &["branch", "--show-current"]), made.branch);
    assert!(made.branch.starts_with("argentum/"));
    // What was in no commit is in none there either.
    let there = git(&made.top, &["status", "--short"]);
    assert!(there.contains(" M old.txt") && there.contains("?? staged.txt"));

    // The owner's side is as it was, and no index of ours is left.
    assert_eq!(place.seen(), before);
    let left = fs::read_dir(place.project.join(".git")).unwrap();
    let left = left.filter_map(|file| file.ok()?.file_name().into_string().ok());
    assert_eq!(left.filter(|name| name.starts_with("argentum-")).count(), 0);
    assert!(is_worktree_of(&place.project, &made.top, &go())
        .await
        .unwrap());

    let other = place.worktree().await;
    assert_ne!((other.top, other.branch), (made.top, made.branch));
}

#[tokio::test]
async fn changes_come_back_beside_the_owners_own() {
    let place = Place::new();
    let made = place.worktree().await;
    write(
        &made.top,
        "long.txt",
        &numbered(1..40).replace("line 3\n", "three\n"),
    );
    write(&made.top, "added.txt", "added\n");
    fs::remove_file(made.top.join("old.txt")).unwrap();
    // The owner goes on in the same file, and stages something else.
    let own = numbered(1..40).replace("line 30\n", "thirty\n");
    write(&place.project, "long.txt", &own);
    write(&place.project, "mine.txt", "mine\n");
    git(&place.project, &["add", "mine.txt"]);
    let staged = git(&place.project, &["diff", "--cached"]);

    let state = place.state(&made).await;
    let files = place.bring(&made.start, &state).await.unwrap();
    assert_eq!(files, ["added.txt", "long.txt", "old.txt"]);
    let both = own.replace("line 3\n", "three\n");
    assert_eq!(read(&place.project, "long.txt"), both);
    assert_eq!(read(&place.project, "added.txt"), "added\n");
    assert_eq!(read(&place.project, "old.txt"), "gone");
    assert_eq!(read(&place.project, "mine.txt"), "mine\n");
    // The changes are in no commit, and nothing more is staged than before.
    assert_eq!(git(&place.project, &["diff", "--cached"]), staged);
    let status = git(&place.project, &["status", "--short"]);
    assert!(status.contains(" D old.txt") && status.contains("?? added.txt"));

    // Once more there is nothing new. Then only what came after that.
    assert!(place.bring(&state, &state).await.unwrap().is_empty());
    write(&made.top, "added.txt", "added\nand more\n");
    let later = place.state(&made).await;
    assert_eq!(place.bring(&state, &later).await.unwrap(), ["added.txt"]);
    assert_eq!(read(&place.project, "added.txt"), "added\nand more\n");
    assert_eq!(read(&place.project, "long.txt"), both);
}

#[tokio::test]
async fn what_was_brought_can_be_taken_back() {
    let place = Place::new();
    write(&place.project, "long.txt", &numbered(1..41));
    let made = place.worktree().await;
    write(
        &made.top,
        "long.txt",
        &numbered(1..41).replace("line 3\n", "three\n"),
    );
    write(&made.top, "added.txt", "added\n");
    let state = place.state(&made).await;
    let fitting = fit_into(&place.project, &made.start, &state, &go())
        .await
        .unwrap();
    let (before, after) = (fitting.before.clone(), fitting.after.clone());
    fitting.write(&go()).await.unwrap();
    // The owner went on since then, and keeps that.
    let went_on = read(&place.project, "long.txt").replace("line 35\n", "thirty-five\n");
    write(&place.project, "long.txt", &went_on);

    let files = place.bring(&after, &before).await.unwrap();
    assert_eq!(files, ["added.txt", "long.txt"]);
    let now = numbered(1..41).replace("line 35\n", "thirty-five\n");
    assert_eq!(read(&place.project, "long.txt"), now);
    assert_eq!(read(&place.project, "added.txt"), "gone");
}

#[tokio::test]
async fn nothing_is_written_where_both_changed_the_same_lines() {
    let place = Place::new();
    let made = place.worktree().await;
    write(&made.top, "old.txt", "theirs\n");
    write(&made.top, "added.txt", "added\n");
    write(&place.project, "old.txt", "mine\n");
    let before = place.seen();
    let state = place.state(&made).await;
    let refused = place.bring(&made.start, &state).await;
    assert!(matches!(&refused, Err(GitError::Collides(files)) if files == &["old.txt"]));
    let words = refused.unwrap_err().to_string();
    assert!(words.contains("old.txt"), "{words}");
    assert_eq!(place.seen(), before);
    assert_eq!(read(&place.project, "old.txt"), "mine\n");
    assert_eq!(read(&place.project, "added.txt"), "gone");
}

#[tokio::test]
async fn a_file_that_changes_meanwhile_is_not_written_over() {
    let place = Place::new();
    let made = place.worktree().await;
    write(&made.top, "old.txt", "theirs\n");
    let state = place.state(&made).await;
    let fitting = fit_into(&place.project, &made.start, &state, &go())
        .await
        .unwrap();
    write(&place.project, "old.txt", "written just now, by hand\n");
    let refused = fitting.write(&go()).await;
    assert!(matches!(refused, Err(GitError::Refused(_))));
    assert_eq!(
        read(&place.project, "old.txt"),
        "written just now, by hand\n"
    );
}

#[tokio::test]
async fn a_folder_that_was_put_away_comes_back_as_it_was() {
    let place = Place::new();
    let made = place.worktree().await;
    write(&made.top, "old.txt", "in no commit\n");
    write(&made.top, "new.txt", "new\n");
    write(&made.top, "build/out.bin", "output\n");
    // A link that leads out of the folder stays a link.
    let outside = place.project.parent().unwrap().join("outside");
    write(&outside, "precious.txt", "precious\n");
    #[cfg(windows)]
    let linked = Command::new("cmd.exe")
        .args(["/C", "mklink", "/J"])
        .arg(made.top.join("build").join("link"))
        .arg(&outside)
        .output()
        .unwrap()
        .status
        .success();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&outside, made.top.join("build/link")).is_ok();
    assert!(linked);

    let away = put_worktree_away(&place.project, &made.top, &go())
        .await
        .unwrap();
    assert_eq!(away.as_ref(), Some(&made.branch));
    assert!(!made.top.exists() && !made.top.parent().unwrap().exists());
    assert_eq!(read(&outside, "precious.txt"), "precious\n");
    let known = git(&place.project, &["worktree", "list"]);
    assert_eq!(known.lines().count(), 1, "{known}");
    let gone = put_worktree_away(&place.project, &made.top, &go()).await;
    assert!(matches!(gone, Err(GitError::NoWorktree)));

    fetch_worktree(&place.project, &made.top, &made.branch, &go())
        .await
        .unwrap();
    assert_eq!(read(&made.top, "old.txt"), "in no commit\n");
    assert_eq!(read(&made.top, "new.txt"), "new\n");
    assert_eq!(read(&made.top, "build/out.bin"), "gone");
    assert_eq!(git(&made.top, &["branch", "--show-current"]), made.branch);
    let refs = git(&place.project, &["for-each-ref", "refs/argentum"]);
    assert!(refs.is_empty(), "nothing is left over: {refs}");
}

#[tokio::test]
async fn a_folder_the_owner_deleted_comes_back_with_its_commits() {
    let place = Place::new();
    let made = place.worktree().await;
    write(&made.top, "done.txt", "done\n");
    git(&made.top, &["add", "."]);
    git(&made.top, &["commit", "--quiet", "-m", "done"]);
    fs::remove_dir_all(&made.top).unwrap();
    assert!(!is_worktree_of(&place.project, &made.top, &go())
        .await
        .unwrap());
    fetch_worktree(&place.project, &made.top, &made.branch, &go())
        .await
        .unwrap();
    assert_eq!(read(&made.top, "done.txt"), "done\n");
    let taken = fetch_worktree(&place.project, &made.top, &made.branch, &go()).await;
    assert!(matches!(taken, Err(GitError::FolderTaken)));
}

#[tokio::test]
async fn no_other_folder_is_ever_put_away() {
    let place = Place::new();
    let other = Place::new();
    let foreign = other.worktree().await;
    let beside = place.project.parent().unwrap().join("beside");
    write(&beside, "file.txt", "file\n");
    for folder in [
        &place.project,
        &beside,
        &foreign.top,
        &foreign.top.join("build"),
    ] {
        let refused = put_worktree_away(&place.project, folder, &go()).await;
        assert!(matches!(refused, Err(GitError::NoWorktree)), "{folder:?}");
        assert!(folder.exists() || folder.ends_with("build"));
    }
}

#[tokio::test]
async fn a_link_beside_the_project_is_not_followed() {
    let place = Place::new();
    let elsewhere = place.project.parent().unwrap().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let beside = worktrees_beside(&place.project).unwrap();
    #[cfg(windows)]
    let linked = Command::new("cmd.exe")
        .args(["/C", "mklink", "/J"])
        .arg(&beside)
        .arg(&elsewhere)
        .output()
        .unwrap()
        .status
        .success();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink(&elsewhere, &beside).is_ok();
    assert!(linked);
    let refused = make_worktree(&place.project, &place.project, &go()).await;
    assert!(matches!(refused, Err(GitError::NoRoomBeside)));
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(git(&place.project, &["branch", "--list", "argentum*"]).is_empty());
}

#[tokio::test]
async fn a_project_deep_in_its_repository_stays_where_it_is() {
    let place = Place::new();
    let deep = place.project.join("apps/one");
    write(&deep, "app.txt", "app\n");
    let made = make_worktree(&deep, &deep, &go()).await.unwrap();
    assert_eq!(made.inside, "apps/one");
    assert_eq!(
        made.top.parent().unwrap().file_name().unwrap(),
        "shop.worktrees"
    );
    assert_eq!(read(&made.top.join(&made.inside), "app.txt"), "app\n");
}

#[tokio::test]
async fn without_a_repository_or_a_commit_there_is_no_worktree() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(repository_of(folder.path(), &go()).await.unwrap(), None);
    let none = make_worktree(folder.path(), folder.path(), &go()).await;
    assert!(matches!(none, Err(GitError::NoRepository)));
    git(folder.path(), &["init", "--quiet"]);
    let empty = make_worktree(folder.path(), folder.path(), &go()).await;
    assert!(matches!(empty, Err(GitError::NoCommit)), "{empty:?}");
    let beside = worktrees_beside(&fs::canonicalize(folder.path()).unwrap()).unwrap();
    assert!(!beside.exists(), "nothing is left behind");
}

#[tokio::test]
async fn hooks_of_the_repository_do_not_run() {
    let place = Place::new();
    let hook = "#!/bin/sh\necho ran >> \"$(git rev-parse --git-common-dir)/ran.txt\"\n";
    for name in [
        "post-checkout",
        "pre-commit",
        "post-commit",
        "reference-transaction",
    ] {
        write(&place.project.join(".git/hooks"), name, hook);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = place.project.join(".git/hooks").join(name);
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let made = place.worktree().await;
    write(&made.top, "old.txt", "changed\n");
    let state = place.state(&made).await;
    place.bring(&made.start, &state).await.unwrap();
    put_worktree_away(&place.project, &made.top, &go())
        .await
        .unwrap();
    assert_eq!(read(&place.project.join(".git"), "ran.txt"), "gone");
}

#[tokio::test]
async fn one_that_is_stopped_leaves_nothing_behind() {
    let place = Place::new();
    let stop = go();
    stop.cancel();
    let stopped = make_worktree(&place.project, &place.project, &stop).await;
    assert!(stopped.is_err());
    assert!(!worktrees_beside(&place.project).unwrap().exists());
    assert!(git(&place.project, &["branch", "--list", "argentum/*"]).is_empty());
}
