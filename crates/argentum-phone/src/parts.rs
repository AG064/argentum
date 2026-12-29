// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The head of the chat, the list of chats, and what lies over everything.

use argentum_view::{
    desk::{State, ago, group},
    domain::{SessionId, UsageWindow},
    panel::short,
    say,
};
use serde::Serialize;

use crate::{Phone, now_ms, seconds};

#[derive(Debug, PartialEq, Serialize)]
struct Head<'a> {
    title: &'a str,
    project: &'a str,
    /// Nothing is open, so the first message starts a chat.
    home: bool,
    /// What stands above the box while nothing is open.
    #[serde(skip_serializing_if = "String::is_empty")]
    asks: String,
    loading: bool,
    live: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    meter: Option<Meter>,
    /// The project is not open: it is being opened, or this is why not.
    #[serde(skip_serializing_if = "Option::is_none")]
    closed: Option<&'a str>,
    menu: bool,
    /// Another chat waits for an answer.
    waits: bool,
}

/// How full the context is.
#[derive(Debug, PartialEq, Eq, Serialize)]
struct Meter {
    /// In thousandths.
    part: u32,
    words: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Side<'a> {
    project: &'a str,
    #[serde(skip_serializing_if = "String::is_empty")]
    branch: String,
    lines: Vec<Line>,
    /// How many chats are put away. Nothing when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<usize>,
    unfolded: bool,
    /// What is used up of the plan or of the month.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    used: Vec<Used>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Used {
    name: String,
    shown: String,
    /// Read out in place of the two.
    about: String,
    /// In thousandths, when there is a limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    part: Option<u32>,
    /// Nothing is left.
    #[serde(skip_serializing_if = "is_false")]
    full: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
enum Line {
    Heading {
        heading: &'static str,
    },
    Chat {
        id: SessionId,
        name: String,
        ago: String,
        state: &'static str,
        #[serde(skip_serializing_if = "is_false")]
        open: bool,
        #[serde(skip_serializing_if = "is_false")]
        pinned: bool,
    },
}

fn is_false(is: &bool) -> bool {
    !is
}

#[derive(Serialize)]
struct Question<'a> {
    id: u64,
    title: &'a str,
    text: &'a str,
    facts: &'a [(String, String)],
    yes: &'a str,
    no: &'a str,
}

#[derive(Serialize)]
struct Told<'a> {
    id: u64,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    act: Option<&'a str>,
}

fn thousandths(part: u64, whole: u64) -> u32 {
    let part = part.saturating_mul(1000) / whole.max(1);
    u32::try_from(part.min(1000)).unwrap_or(1000)
}

fn meter(used: u64, most: Option<u64>) -> Meter {
    Meter {
        part: most.map_or(0, |most| thousandths(used, most)),
        words: match most {
            Some(most) => tr!(
                "{used} of {most} tokens",
                used = short(used),
                most = short(most)
            ),
            None => tr!("{amount} tokens", amount = short(used)),
        },
    }
}

/// A branch the app made, without the beginning they all share.
pub fn short_branch(branch: &str) -> &str {
    let own = branch
        .strip_prefix("argentum/")
        .or_else(|| branch.strip_prefix("argentum-"));
    own.filter(|name| !name.is_empty()).unwrap_or(branch)
}

const fn state_name(state: State) -> &'static str {
    match state {
        State::Quiet => "quiet",
        State::Live => "live",
        State::NeedsYou => "needs-you",
    }
}

impl Phone {
    fn head(&self) -> Head<'_> {
        let desk = &self.desk;
        let project = desk.project().map_or("", |project| &project.name);
        let home = desk.is_home();
        let closed = match (desk.project(), desk.not_started()) {
            (Some(_), _) => None,
            (None, why) => Some(why.unwrap_or("")),
        };
        let shows = self.is_shown("shown.context-meter");
        Head {
            title: if home { project } else { desk.title() },
            project,
            home,
            asks: match (home, project) {
                (false, _) => String::new(),
                (true, "") => tr!("What should we do?").to_owned(),
                (true, name) => tr!("What should we do in {name}?", name),
            },
            loading: desk.loading(),
            live: self.live(),
            meter: desk
                .meter()
                .filter(|_| shows)
                .map(|(used, most)| meter(used, most)),
            closed,
            menu: desk.open().is_some(),
            waits: desk.elsewhere().is_some(),
        }
    }

    fn line(&self, row: &argentum_view::desk::Row, now: i64) -> Line {
        Line::Chat {
            id: row.id,
            name: row.name().to_owned(),
            ago: ago(row.updated, now, self.offset()),
            state: state_name(self.desk.state(row.id)),
            open: self.desk.open() == Some(row.id),
            pinned: row.pinned,
        }
    }

    fn side(&self) -> Side<'_> {
        let now = now_ms();
        let mut lines = Vec::new();
        let mut heading = "";
        if self.is_shown("shown.sessions") {
            for row in self.desk.rows() {
                let group = group(row, now, self.offset());
                if group != heading {
                    heading = group;
                    lines.push(Line::Heading { heading });
                }
                lines.push(self.line(row, now));
            }
        }
        let archived = self.desk.archived();
        if self.archived {
            lines.extend(archived.iter().map(|row| self.line(row, now)));
        }
        let git = self.desk.git().map(|(branch, changed)| {
            let branch = short_branch(branch);
            match changed {
                0 => branch.to_owned(),
                changed => count!(
                    changed,
                    "{branch}, {n} changed",
                    "{branch}, {n} changed",
                    branch
                ),
            }
        });
        Side {
            project: self.desk.project().map_or("", |project| &project.name),
            branch: git.unwrap_or_default(),
            lines,
            archived: (!archived.is_empty()).then_some(archived.len()),
            unfolded: self.archived,
            used: self.used(),
        }
    }

    /// What is used of the plan of the chosen provider, and of the month.
    fn used(&self) -> Vec<Used> {
        let Some(profile) = self.desk.profile() else {
            return Vec::new();
        };
        let now = seconds();
        let left = self.known.left(&profile.id, now).unwrap_or_default();
        let of_window = |window: &UsageWindow| {
            let UsageWindow {
                percent, limited, ..
            } = window;
            let name = say::allowance(window);
            Used {
                shown: format!("{percent}%"),
                about: match say::starts_anew_in(window, now) {
                    Some(time) => tr!(
                        "{name}: {percent}% used, resets in {time}",
                        name,
                        percent,
                        time
                    ),
                    None => tr!("{name}: {percent}% used", name, percent),
                },
                part: Some(u32::from(*percent).min(100) * 10),
                full: *limited,
                name,
            }
        };
        let mut all: Vec<Used> = left.windows.iter().take(3).map(of_window).collect();
        if let Some((used, limit)) = self.desk.month()
            && (all.is_empty() || limit.is_some())
        {
            let month = say::month_alone(time::OffsetDateTime::now_utc().month());
            let words = match limit {
                Some(limit) => tr!(
                    "{used} of {most} tokens",
                    used = short(used),
                    most = short(limit)
                ),
                None => tr!("{amount} tokens", amount = short(used)),
            };
            all.push(Used {
                name: month.to_owned(),
                about: format!("{month}: {words}"),
                shown: match limit {
                    Some(limit) => {
                        format!(
                            "{} {}",
                            short(used),
                            tr!("of {limit}", limit = short(limit))
                        )
                    }
                    None => short(used),
                },
                part: limit.map(|limit| thousandths(used, limit)),
                full: limit.is_some_and(|limit| used >= limit),
            });
        }
        all
    }

    pub(crate) fn draw_parts(&mut self) {
        let head = serde_json::to_string(&self.head()).unwrap_or_default();
        self.give("head", head);
        if std::mem::take(&mut self.listed) {
            let side = serde_json::to_string(&self.side()).unwrap_or_default();
            self.give("side", side);
        }
        let mut chat = std::mem::take(&mut self.chat);
        chat.speaks = self.voice.speaks();
        chat.short = !self.is_shown("shown.reasoning");
        chat.reading = self.reading();
        if let Some(patch) = chat.draw(&mut self.desk) {
            self.screen.show("chat", &patch.json());
        }
        for (id, bytes) in chat.pictures(&self.desk) {
            self.keep_picture(&id, &bytes);
        }
        self.chat = chat;
        self.draw_dock();
        let asks = self.asks.as_ref().map(|asked| Question {
            id: asked.id,
            title: &asked.title,
            text: &asked.text,
            facts: &asked.facts,
            yes: &asked.yes,
            no: &asked.no,
        });
        let asks = serde_json::to_string(&asks).unwrap_or_default();
        self.give("asks", asks);
        let toast = self.toast.as_ref().map(|toast| Told {
            id: toast.id,
            text: &toast.text,
            act: toast.undo.as_ref().map(|(label, _)| label.as_str()),
        });
        let toast = serde_json::to_string(&toast).unwrap_or_default();
        self.give("toast", toast);
        // Drawing asked for what it lacks, such as a picture or an older part.
        if !self.desk.out.is_empty() {
            self.settle();
        }
    }
}
