// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The head of the chat, the list of chats, and what lies over everything.

use std::borrow::Cow;

use argentum_view::{
    desk::{State, ago, list},
    domain::SessionId,
    known::standing,
    panel::short,
    say,
    turn::Outcome,
};
use serde::Serialize;

use crate::{Phone, called, is_own, now_ms, seconds};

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
struct Side {
    lines: Vec<Line>,
    /// How many chats are put away. Nothing when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    archived: Option<String>,
    unfolded: bool,
    /// The chats that are put away, once their row is opened.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    away: Vec<Line>,
    /// What is used up of the plan or of the month.
    #[serde(skip_serializing_if = "Option::is_none")]
    used: Option<Used>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Used {
    /// One or two short lines, each of which says what its number is.
    lines: Vec<String>,
    /// Read out in place of them.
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
    Folder {
        folder: String,
        name: String,
        /// It is the open one.
        #[serde(skip_serializing_if = "is_false")]
        here: bool,
        #[serde(skip_serializing_if = "is_false")]
        folded: bool,
        new: String,
    },
    /// Shows the other chats of a folder, or only the newest again.
    Rest {
        rest: String,
        name: String,
    },
    Chat {
        id: SessionId,
        name: String,
        /// What it does, or where it is.
        #[serde(skip_serializing_if = "String::is_empty")]
        under: String,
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

/// What goes on, for the notifications of the phone. The last end stays, so that one can
/// tell of it when nobody looks at the app.
#[derive(Serialize)]
struct Works<'a> {
    title: Cow<'a, str>,
    text: &'static str,
    live: bool,
    /// It goes on only with an answer.
    asks: bool,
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
        let project = self.here();
        let home = desk.is_home();
        let own = desk
            .project()
            .is_some_and(|one| is_own(&one.workspace_root));
        let closed = match (desk.project(), desk.not_started()) {
            (Some(_), _) => None,
            (None, why) => Some(why.unwrap_or("")),
        };
        let shows = self.is_shown("shown.context-meter");
        Head {
            title: if home { tr!("New chat") } else { desk.title() },
            project,
            home,
            asks: match (home, project) {
                (false, _) => String::new(),
                _ if own => tr!("What should we do?").to_owned(),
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
            under: self.desk.under(row.id, now).unwrap_or_default(),
            ago: ago(row.updated, now, self.offset()),
            state: state_name(self.desk.state(row.id)),
            open: self.desk.open() == Some(row.id) || self.desk.opening() == Some(row.id),
            pinned: row.pinned,
        }
    }

    /// A line of the list. The chats that were put away have their own place.
    fn listed(&self, line: list::Line, now: i64) -> Option<Line> {
        Some(match line {
            list::Line::Heading(heading) => Line::Heading { heading },
            list::Line::Folder(folder) => {
                let name = self.desk.folder_name(&folder);
                let name = called(&name, folder.as_ref()).to_owned();
                Line::Folder {
                    here: self.desk.is_open_folder(&folder),
                    folded: self.unfolding.folded.contains(&folder),
                    new: tr!("New chat in {name}", name),
                    name,
                    folder,
                }
            }
            list::Line::Chat(chat) => self.line(self.desk.any_row(chat)?, now),
            list::Line::Rest(rest, left) => Line::Rest {
                rest,
                name: match left {
                    0 => tr!("Show less").to_owned(),
                    left => count!(left, "Show {n} more", "Show {n} more"),
                },
            },
            list::Line::Archived(_) => return None,
        })
    }

    fn side(&self) -> Side {
        let now = now_ms();
        let mut lines = Vec::new();
        if self.is_shown("shown.sessions") {
            let all = self.desk.list(&self.unfolding, now, self.offset());
            lines.extend(all.into_iter().map_while(|line| self.listed(line, now)));
        }
        let archived = self.desk.archived();
        let away = if self.unfolding.archived {
            archived.iter().map(|row| self.line(row, now)).collect()
        } else {
            Vec::new()
        };
        Side {
            lines,
            archived: (!archived.is_empty())
                .then(|| count!(archived.len(), "{n} chat", "{n} chats")),
            unfolded: self.unfolding.archived,
            away,
            used: self.used(),
        }
    }

    /// What is used of the plan of the chosen provider, and of the month.
    fn used(&self) -> Option<Used> {
        let profile = self.desk.profile()?;
        let now = seconds();
        let left = self.known.left(&profile.id, now);
        let all = standing(&say::provider(profile), left, self.desk.month(), now)?;
        Some(Used {
            about: all.about.join(", "),
            part: all.part.map(|part| (part * 1_000.) as u32),
            full: all.full,
            lines: all.lines,
        })
    }

    fn works(&self) -> Option<Works<'_>> {
        if let Some((count, row, state)) = self.desk.busy() {
            let asks = state == State::NeedsYou;
            let title = match row {
                _ if count > 1 && !asks => count!(count, "{n} chat", "{n} chats").into(),
                Some(row) => row.name().into(),
                None => tr!("New chat").into(),
            };
            return Some(Works {
                title,
                text: if asks {
                    tr!("Needs you")
                } else {
                    tr!("Working")
                },
                live: true,
                asks,
            });
        }
        let (row, outcome, asks) = self.desk.last_end()?;
        // What the owner stopped is no news.
        let text = match outcome {
            _ if asks => tr!("Needs you"),
            Outcome::Done => tr!("Done"),
            Outcome::Failed => tr!("Failed"),
            Outcome::Running | Outcome::Stopped | Outcome::Skipped => return None,
        };
        Some(Works {
            title: row.name().into(),
            text,
            live: false,
            asks,
        })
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
        let works = serde_json::to_string(&self.works()).unwrap_or_default();
        self.give("works", works);
        // Drawing asked for what it lacks, such as a picture or an older part.
        if !self.desk.out.is_empty() {
            self.settle();
        }
    }
}
