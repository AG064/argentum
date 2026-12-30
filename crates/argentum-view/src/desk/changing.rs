// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What a yes would do to each file, line by line.

use argentum_domain::{ChangePreview, FileChangeKind};

/// More is read in the file after the change.
const LINES: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Same,
    Added,
    Removed,
    /// Says at which line of the file it goes on.
    Place,
}

impl Sign {
    pub const fn mark(self) -> &'static str {
        match self {
            Self::Added => "+",
            Self::Removed => "\u{2212}",
            Self::Same | Self::Place => "",
        }
    }
}

/// One file that would change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changing {
    pub path: String,
    /// Whether it is new or goes away. A file that only changes needs no word.
    pub word: Option<&'static str>,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<(Sign, String)>,
    /// What cannot be seen here.
    pub note: Option<&'static str>,
}

/// The files in words, with as many lines as one reads before an answer.
pub(super) fn changing(all: &[ChangePreview]) -> Vec<Changing> {
    let mut room = LINES;
    all.iter()
        .map(|one| {
            let mut lines = one.diff.as_deref().map(lines).unwrap_or_default();
            let whole = !one.truncated && lines.len() <= room;
            lines.truncate(room);
            room -= lines.len();
            Changing {
                path: one.relative_path.clone(),
                word: match one.kind {
                    FileChangeKind::Added => Some(tr!("New")),
                    FileChangeKind::Modified => None,
                    FileChangeKind::Deleted => Some(tr!("Removed")),
                },
                added: one.additions,
                removed: one.removals,
                lines,
                note: match one.diff {
                    None => Some(tr!("This file cannot be shown as text")),
                    Some(_) if !whole => Some(tr!("Only the start of this change is shown")),
                    Some(_) => None,
                },
            }
        })
        .collect()
}

fn lines(diff: &str) -> Vec<(Sign, String)> {
    let mut out = Vec::new();
    let mut lines = diff.lines().skip_while(|line| !line.starts_with("@@ "));
    let first = lines.next().and_then(crate::panel::goes_on);
    let place = |(at, _): (u32, &str)| (Sign::Place, tr!("Line {at}", at));
    // The start of a file needs no word.
    out.extend(first.filter(|(at, _)| *at > 1).map(place));
    for line in lines {
        if let Some(on) = crate::panel::goes_on(line) {
            out.push(place(on));
            continue;
        }
        let sign = match line.as_bytes().first() {
            Some(b'+') => Sign::Added,
            Some(b'-') => Sign::Removed,
            Some(b' ') => Sign::Same,
            // What Git says of a last line without an end is nothing one can see.
            _ => continue,
        };
        out.push((sign, line[1..].replace('\t', "    ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(diff: Option<&str>) -> ChangePreview {
        ChangePreview {
            relative_path: "src/a.rs".into(),
            kind: FileChangeKind::Modified,
            additions: 2,
            removals: 1,
            diff: diff.map(str::to_owned),
            truncated: false,
        }
    }

    #[test]
    fn a_change_is_read_line_by_line() {
        let diff = "--- src/a.rs\n+++ src/a.rs\n@@ -1,2 +1,2 @@\n-old\n+new\n same\n\
                    @@ -41,1 +41,2 @@ fn a() {\n+\tmore\n\\ No newline at end of file\n";
        let all = changing(&[preview(Some(diff))]);
        let line = |sign, text: &str| (sign, text.to_owned());
        assert_eq!(
            all[0].lines,
            [
                line(Sign::Removed, "old"),
                line(Sign::Added, "new"),
                line(Sign::Same, "same"),
                line(Sign::Place, "Line 41"),
                line(Sign::Added, "    more"),
            ]
        );
        assert_eq!((all[0].word, all[0].note), (None, None));
    }

    #[test]
    fn what_is_not_shown_is_said() {
        let long = format!("@@ -0,0 +1,900 @@\n{}", "+a\n".repeat(900));
        let all = changing(&[preview(Some(&long)), preview(Some(&long)), preview(None)]);
        assert_eq!(all[0].lines.len(), LINES);
        assert!(all[1].lines.is_empty());
        assert!(all.iter().all(|one| one.note.is_some()));
    }
}
