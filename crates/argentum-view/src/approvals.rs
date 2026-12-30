// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was allowed for good, in an order people can read: where it counts, then the
//! program. Not one long list.

use argentum_domain::AuditId;
pub use argentum_domain::StandingKind as Kind;

/// Where an approval counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    /// The chat that is open.
    Chat,
    /// This project, in every chat.
    Project,
    OtherChat(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allowed {
    pub id: AuditId,
    pub place: Where,
    pub kind: Kind,
    /// The program of a command. Empty for others.
    pub program: String,
    /// The command, the address or the file, exactly as it was approved.
    pub what: String,
    /// Days since it was used, or since it was approved when it never was.
    pub days: u32,
    pub uses: u32,
}

impl Allowed {
    /// "Used 6 times, last today".
    pub fn used(&self) -> String {
        let when = in_a_sentence(&ago(self.days));
        match self.uses {
            0 => tr!("Not used yet").to_owned(),
            uses => count!(
                uses,
                "Used once, {when}",
                "Used {n} times, last {when}",
                when
            ),
        }
    }
}

/// The program a command starts, without its folder.
pub fn program(command: &str) -> String {
    let command = command.trim_start();
    let first = match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next(),
        None => command.split_whitespace().next(),
    };
    let name = first.unwrap_or_default().rsplit(['/', '\\']).next();
    let name = name.unwrap_or_default();
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Commands,
    Websites,
    Files,
    Unused,
}

impl Filter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Commands,
        Self::Websites,
        Self::Files,
        Self::Unused,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => tr!("All"),
            Self::Commands => tr!("Commands"),
            Self::Websites => tr!("Websites"),
            Self::Files => tr!("Files"),
            Self::Unused => tr!("Unused"),
        }
    }

    /// "Unused" means not for a month.
    pub fn takes(self, allowed: &Allowed) -> bool {
        match self {
            Self::All => true,
            Self::Commands => allowed.kind == Kind::Command,
            Self::Websites => allowed.kind == Kind::Website,
            Self::Files => allowed.kind == Kind::Files,
            Self::Unused => allowed.days >= 30,
        }
    }
}

/// One line of a place: one approval, or a program with several.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    One(Allowed),
    Program { name: String, all: Vec<Allowed> },
}

impl Line {
    pub fn ids(&self) -> Vec<AuditId> {
        match self {
            Self::One(one) => vec![one.id],
            Self::Program { all, .. } => all.iter().map(|one| one.id).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub place: Where,
    pub label: String,
    /// Other chats start closed.
    pub open: bool,
    pub lines: Vec<Line>,
}

impl Group {
    pub fn ids(&self) -> Vec<AuditId> {
        self.lines.iter().flat_map(Line::ids).collect()
    }
}

/// This chat, this project, then other chats by name.
pub fn groups(all: &[Allowed], filter: Filter, search: &str) -> Vec<Group> {
    let search = search.trim().to_lowercase();
    let mut found: Vec<&Allowed> = all
        .iter()
        .filter(|one| filter.takes(one) && one.what.to_lowercase().contains(&search))
        .collect();
    found.sort_by(|a, b| {
        a.days
            .cmp(&b.days)
            .then(b.uses.cmp(&a.uses))
            .then(a.what.cmp(&b.what))
    });
    let mut places: Vec<&Where> = Vec::new();
    for one in &found {
        if !places.contains(&&one.place) {
            places.push(&one.place);
        }
    }
    places.sort_by_key(|place| match place {
        Where::Chat => (0, ""),
        Where::Project => (1, ""),
        Where::OtherChat(name) => (2, name.as_str()),
    });
    places
        .into_iter()
        .map(|place| {
            let mut lines: Vec<Line> = Vec::new();
            for one in found.iter().filter(|one| one.place == *place) {
                let known = lines.iter_mut().find(|line| match line {
                    Line::One(other) => !one.program.is_empty() && other.program == one.program,
                    Line::Program { name, .. } => *name == one.program,
                });
                match known {
                    Some(Line::Program { all, .. }) => all.push((*one).clone()),
                    Some(line) => {
                        let Line::One(first) = line.clone() else {
                            continue;
                        };
                        *line = Line::Program {
                            name: one.program.clone(),
                            all: vec![first, (*one).clone()],
                        };
                    }
                    None => lines.push(Line::One((*one).clone())),
                }
            }
            Group {
                label: match place {
                    Where::Chat => tr!("This chat").to_owned(),
                    Where::Project => tr!("This project").to_owned(),
                    Where::OtherChat(name) => name.clone(),
                },
                // A search or a filter shows what it found.
                open: !matches!(place, Where::OtherChat(_))
                    || filter != Filter::All
                    || !search.is_empty(),
                place: place.clone(),
                lines,
            }
        })
        .collect()
}

/// "Last used 3 days ago", for a few that are shown as one.
pub fn last_used(days: u32) -> String {
    tr!("Last used {when}", when = in_a_sentence(&ago(days)))
}

fn in_a_sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(letters).collect()
    })
}

/// "Today", "3 days ago", "2 months ago".
pub fn ago(days: u32) -> String {
    match days {
        0 => tr!("Today").to_owned(),
        1 => tr!("Yesterday").to_owned(),
        2..=29 => count!(days, "{n} day ago", "{n} days ago"),
        _ => count!(days / 30, "{n} month ago", "{n} months ago"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(number: u128) -> AuditId {
        AuditId::from_u128(number)
    }

    fn some() -> Vec<Allowed> {
        let here = Where::Project;
        let other = Where::OtherChat("Fix the site".into());
        [
            (&here, Kind::Command, "cargo test", 0, 42),
            (&here, Kind::Command, "cargo clippy", 0, 17),
            (&here, Kind::Command, "gh pr view", 4, 9),
            (&here, Kind::Command, "cargo build --release", 41, 3),
            (&here, Kind::Website, "docs.rs", 0, 28),
            (&here, Kind::Website, "crates.io", 2, 28),
            (&here, Kind::Command, "rg", 0, 210),
            (&other, Kind::Command, "npm test", 53, 4),
            (&Where::Chat, Kind::Files, "Every change to files", 0, 2),
        ]
        .into_iter()
        .enumerate()
        .map(|(ix, (place, kind, what, days, uses))| Allowed {
            id: id(ix as u128),
            place: place.clone(),
            kind,
            program: if kind == Kind::Command {
                program(what)
            } else {
                String::new()
            },
            what: what.into(),
            days,
            uses,
        })
        .collect()
    }

    #[test]
    fn places_come_in_order_and_programs_share_a_line() {
        let groups = groups(&some(), Filter::All, "");
        let labels: Vec<_> = groups.iter().map(|g| (g.label.as_str(), g.open)).collect();
        assert_eq!(
            labels,
            [
                ("This chat", true),
                ("This project", true),
                ("Fix the site", false)
            ]
        );
        let names: Vec<_> = groups[1]
            .lines
            .iter()
            .map(|line| match line {
                Line::One(one) => one.what.clone(),
                Line::Program { name, all } => format!("{name} {}", all.len()),
            })
            .collect();
        // Two sites are two lines: only programs are put together.
        assert_eq!(
            names,
            ["rg", "cargo 3", "docs.rs", "crates.io", "gh pr view"]
        );
        let mut ids: Vec<_> = groups.iter().flat_map(Group::ids).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..9).map(id).collect::<Vec<_>>());
    }

    #[test]
    fn a_filter_shows_only_what_it_names() {
        let unused = groups(&some(), Filter::Unused, "");
        let ids: Vec<_> = unused.iter().flat_map(Group::ids).collect();
        assert_eq!(ids, [id(3), id(7)]);
        assert!(unused.iter().all(|group| group.open));
        let found = groups(&some(), Filter::All, "CARGO");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ids().len(), 3);
        assert!(groups(&some(), Filter::Websites, "cargo").is_empty());
        assert_eq!(
            (ago(0), ago(4), ago(41)),
            ("Today".into(), "4 days ago".into(), "1 month ago".into())
        );
        let mut one = some().remove(0);
        let mut says = |days, uses| {
            (one.days, one.uses) = (days, uses);
            one.used()
        };
        assert_eq!(says(0, 6), "Used 6 times, last today");
        assert_eq!(says(4, 1), "Used once, 4 days ago");
        assert_eq!(says(4, 0), "Not used yet");
        assert_eq!(last_used(1), "Last used yesterday");
    }

    #[test]
    fn a_program_is_named_without_its_folder() {
        for (command, name) in [
            ("cargo test --workspace", "cargo"),
            ("\"C:\\Program Files\\Git\\bin\\git.exe\" status", "git"),
            ("/usr/bin/env python", "env"),
            (".\\build.ps1 -Fast", "build.ps1"),
            ("", ""),
        ] {
            assert_eq!(program(command), name, "{command}");
        }
    }
}
