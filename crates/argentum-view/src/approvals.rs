// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was always allowed, in an order people can read: where it counts, then the
//! program. Not one long list.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Website,
    Files,
}

/// Where an approval counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Where {
    Chat,
    Project(String),
    Everywhere,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allowed {
    pub id: u64,
    pub place: Where,
    pub kind: Kind,
    /// The program of a command. Empty for others.
    pub program: String,
    /// The command, the site or the folder, as it was approved.
    pub what: String,
    pub days_since_use: u32,
    pub uses: u32,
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

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Commands => "Commands",
            Self::Websites => "Websites",
            Self::Files => "Files",
            Self::Unused => "Unused",
        }
    }

    /// "Unused" means not for a month.
    pub fn takes(self, allowed: &Allowed) -> bool {
        match self {
            Self::All => true,
            Self::Commands => allowed.kind == Kind::Command,
            Self::Websites => allowed.kind == Kind::Website,
            Self::Files => allowed.kind == Kind::Files,
            Self::Unused => allowed.days_since_use >= 30,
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
    pub fn ids(&self) -> Vec<u64> {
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
    /// Other projects start closed.
    pub open: bool,
    pub lines: Vec<Line>,
}

impl Group {
    pub fn ids(&self) -> Vec<u64> {
        self.lines.iter().flat_map(Line::ids).collect()
    }
}

/// This chat, this project, every project, then other projects by name.
pub fn groups(all: &[Allowed], project: &str, filter: Filter, search: &str) -> Vec<Group> {
    let search = search.trim().to_lowercase();
    let mut found: Vec<&Allowed> = all
        .iter()
        .filter(|one| filter.takes(one) && one.what.to_lowercase().contains(&search))
        .collect();
    found.sort_by(|a, b| {
        a.days_since_use
            .cmp(&b.days_since_use)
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
        Where::Project(name) if name == project => (1, ""),
        Where::Everywhere => (2, ""),
        Where::Project(name) => (3, name.as_str()),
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
            let own = *place == Where::Project(project.to_owned());
            Group {
                label: match place {
                    Where::Chat => "This chat".to_owned(),
                    Where::Everywhere => "Every project".to_owned(),
                    Where::Project(name) => name.clone(),
                },
                // A search or a filter shows what it found.
                open: own
                    || !matches!(place, Where::Project(_))
                    || filter != Filter::All
                    || !search.is_empty(),
                place: place.clone(),
                lines,
            }
        })
        .collect()
}

/// "Today", "3 days ago", "2 months ago".
pub fn ago(days: u32) -> String {
    match days {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        2..=29 => format!("{days} days ago"),
        30..=59 => "1 month ago".to_owned(),
        _ => format!("{} months ago", days / 30),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Vec<Allowed> {
        let here = || Where::Project("argentum".into());
        [
            (here(), Kind::Command, "cargo", "cargo test", 0, 42),
            (here(), Kind::Command, "cargo", "cargo clippy", 0, 17),
            (here(), Kind::Command, "gh", "gh pr view", 4, 9),
            (
                here(),
                Kind::Command,
                "cargo",
                "cargo build --release",
                41,
                3,
            ),
            (here(), Kind::Website, "", "docs.rs", 0, 28),
            (here(), Kind::Website, "", "crates.io", 2, 28),
            (Where::Everywhere, Kind::Command, "rg", "rg", 0, 210),
            (
                Where::Project("website".into()),
                Kind::Command,
                "npm",
                "npm test",
                53,
                4,
            ),
            (Where::Chat, Kind::Files, "", "Delete in target", 0, 2),
        ]
        .into_iter()
        .enumerate()
        .map(|(ix, (place, kind, program, what, days, uses))| Allowed {
            id: ix as u64,
            place,
            kind,
            program: program.into(),
            what: what.into(),
            days_since_use: days,
            uses,
        })
        .collect()
    }

    #[test]
    fn places_come_in_order_and_programs_share_a_line() {
        let groups = groups(&some(), "argentum", Filter::All, "");
        let labels: Vec<_> = groups.iter().map(|g| (g.label.as_str(), g.open)).collect();
        assert_eq!(
            labels,
            [
                ("This chat", true),
                ("argentum", true),
                ("Every project", true),
                ("website", false)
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
        assert_eq!(names, ["cargo 3", "docs.rs", "crates.io", "gh pr view"]);
        let mut ids: Vec<_> = groups.iter().flat_map(Group::ids).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..9).collect::<Vec<_>>());
    }

    #[test]
    fn a_filter_shows_only_what_it_names() {
        let unused = groups(&some(), "argentum", Filter::Unused, "");
        let ids: Vec<_> = unused.iter().flat_map(Group::ids).collect();
        assert_eq!(ids, [3, 7]);
        assert!(unused.iter().all(|group| group.open));
        let found = groups(&some(), "argentum", Filter::All, "CARGO");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].ids().len(), 3);
        assert!(groups(&some(), "argentum", Filter::Websites, "cargo").is_empty());
        assert_eq!(
            (ago(0), ago(4), ago(41)),
            ("Today".into(), "4 days ago".into(), "1 month ago".into())
        );
    }
}
