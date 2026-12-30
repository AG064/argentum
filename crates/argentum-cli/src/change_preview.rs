// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The change a tool asks to make, as lines for a terminal. The core has already made
//! every hidden character of it visible.

use argentum_domain::{ChangePreview, FileChangeKind};

/// Each file with what happens to it and its changed lines.
pub fn lines(changes: &[ChangePreview]) -> Vec<String> {
    let mut lines = Vec::new();
    for change in changes {
        lines.push(head(change));
        match &change.diff {
            Some(diff) => lines.extend(changed(diff)),
            None => lines.push("  Its text cannot be shown.".into()),
        }
        if change.truncated {
            lines.push("  Only the start of this change is shown.".into());
        }
    }
    lines
}

fn head(change: &ChangePreview) -> String {
    let count = |count: u32, what: &str| match count {
        0 => None,
        1 => Some(format!("1 line {what}")),
        count => Some(format!("{count} lines {what}")),
    };
    let kind = match change.kind {
        FileChangeKind::Added => Some("new file".to_owned()),
        FileChangeKind::Modified => None,
        FileChangeKind::Deleted => Some("file removed".to_owned()),
    };
    let says: Vec<String> = [
        kind,
        count(change.additions, "added"),
        count(change.removals, "removed"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if says.is_empty() {
        return change.relative_path.clone();
    }
    format!("{}: {}", change.relative_path, says.join(", "))
}

/// The lines of a difference without the names of the files.
fn changed(diff: &str) -> impl Iterator<Item = String> + '_ {
    diff.lines()
        .skip_while(|line| !line.starts_with("@@ "))
        .filter(|line| !line.starts_with("\\ "))
        .enumerate()
        .filter_map(|(at, line)| match goes_on(line) {
            // The start of a file needs no word.
            Some(from) if at == 0 && from <= 1 => None,
            Some(from) => Some(format!("  Line {from}")),
            None => Some(format!("  {line}")),
        })
}

/// The line at which a group of changes such as `@@ -41,7 +43,9 @@` starts.
fn goes_on(line: &str) -> Option<u32> {
    let (_, now) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (now, _) = now.split_once(" @@")?;
    now.split(',').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: FileChangeKind, additions: u32, removals: u32) -> ChangePreview {
        ChangePreview {
            relative_path: "src/a.rs".into(),
            kind,
            additions,
            removals,
            diff: None,
            truncated: false,
        }
    }

    #[test]
    fn a_change_says_its_file_and_its_lines() {
        let edited = ChangePreview {
            diff: Some(
                "--- src/a.rs\n+++ src/a.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n same\n\
                 @@ -41,1 +41,2 @@\n+more\n\\ No newline at end of file\n"
                    .into(),
            ),
            truncated: true,
            ..change(FileChangeKind::Modified, 2, 1)
        };
        assert_eq!(
            lines(&[edited]),
            [
                "src/a.rs: 2 lines added, 1 line removed",
                "  -old",
                "  +new",
                "   same",
                "  Line 41",
                "  +more",
                "  Only the start of this change is shown.",
            ]
        );
    }

    #[test]
    fn a_file_without_text_still_says_what_happens_to_it() {
        assert_eq!(
            lines(&[change(FileChangeKind::Deleted, 0, 3)]),
            [
                "src/a.rs: file removed, 3 lines removed",
                "  Its text cannot be shown."
            ]
        );
        assert_eq!(
            lines(&[change(FileChangeKind::Added, 0, 0)])[0],
            "src/a.rs: new file"
        );
    }
}
