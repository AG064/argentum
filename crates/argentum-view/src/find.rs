// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! One search over the chats, what Argentum can do, the settings, the Marketplace and
//! the projects.

use argentum_domain::{widgets::WidgetPlace, SessionId};

use crate::{
    desk::{ago, Desk, READER},
    market::Shelf,
    panel::Tab,
    say::Said,
    settings::{self, Book, Hit, Place},
    words::{rank, terms},
};

/// Something Argentum does at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deed {
    NewChat,
    Attach,
    Model,
    Permissions,
    Dictate,
    Goal,
    Plan,
    /// A part of the panel beside the chat.
    Panel(Tab),
    SumUp,
    /// Tells where the chat stands.
    Recap,
    /// Goes on in a new chat, and leaves this one as it is.
    GoOn,
    /// Asks something that does not become a part of the chat.
    Aside,
    Export,
    Folder,
    Sidebar,
    Market,
    Settings,
    Update,
    Report,
}

impl Deed {
    const ALL: [Self; 24] = [
        Self::NewChat,
        Self::Attach,
        Self::Model,
        Self::Permissions,
        Self::Dictate,
        Self::Goal,
        Self::Plan,
        Self::Panel(Tab::Work),
        Self::Panel(Tab::Changes),
        Self::Panel(Tab::Files),
        Self::Panel(Tab::Context),
        Self::Panel(Tab::Reader),
        Self::Panel(Tab::Widgets),
        Self::Recap,
        Self::SumUp,
        Self::GoOn,
        Self::Aside,
        Self::Export,
        Self::Folder,
        Self::Sidebar,
        Self::Market,
        Self::Settings,
        Self::Update,
        Self::Report,
    ];

    /// What an empty search offers.
    const FIRST: [Self; 5] = [
        Self::NewChat,
        Self::Attach,
        Self::Folder,
        Self::Market,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        self.name().now()
    }

    const fn name(self) -> Said {
        Said::new(match self {
            Self::NewChat => said!("New chat"),
            Self::Attach => said!("Attach files"),
            Self::Model => said!("Choose a model"),
            Self::Permissions => said!("Change permissions"),
            Self::Dictate => said!("Dictate"),
            Self::Goal => said!("Goal"),
            Self::Plan => said!("Plan first"),
            Self::Panel(tab) => tab.name().english(),
            Self::Recap => said!("Recap"),
            Self::SumUp => said!("Summarize earlier messages"),
            Self::GoOn => said!("Continue in a new chat"),
            Self::Aside => said!("Side question"),
            Self::Export => said!("Export this chat"),
            Self::Folder => said!("Open a folder"),
            Self::Sidebar => said!("Show or hide the sidebar"),
            Self::Market => said!("Marketplace"),
            Self::Settings => said!("Settings"),
            Self::Update => said!("Check for updates"),
            Self::Report => said!("Report a problem"),
        })
    }

    const fn words(self) -> Said {
        Said::new(match self {
            Self::NewChat => said!("start session conversation"),
            Self::Attach => said!("add file picture image pdf photo"),
            Self::Model => said!("switch provider llm thinking"),
            Self::Permissions => said!("mode approvals access full ask"),
            Self::Dictate => said!("voice speak microphone record"),
            Self::Goal => said!("target objective until done autonomous limits checks"),
            Self::Plan => said!("planning mode read only before work architect"),
            Self::Panel(Tab::Work) => said!("side panel plan steps activity timeline"),
            Self::Panel(Tab::Changes) => said!("side panel diff git edited files review"),
            Self::Panel(Tab::Files) => said!("side panel folder tree browse open"),
            Self::Panel(Tab::Context) => said!("side panel tokens usage window requests"),
            Self::Panel(Tab::Reader) => said!("side panel web page browser url address site open"),
            Self::Panel(Tab::Widgets) => said!("side panel dashboard"),
            Self::Recap => said!("where it stands catch up summary status"),
            Self::SumUp => said!("compact context shorten tokens summary"),
            Self::GoOn => said!("fork branch copy duplicate session"),
            Self::Export => said!("save file json download backup session"),
            Self::Aside => said!("ask quick btw explain clarify separate"),
            Self::Folder => said!("project workspace switch"),
            Self::Sidebar => said!("panel chats list"),
            Self::Market => said!("modules plugins skills servers mcp themes models store"),
            Self::Settings => said!("preferences options configure"),
            Self::Update => said!("version upgrade new"),
            Self::Report => said!("bug issue github feedback help"),
        })
    }

    pub const fn icon(self) -> &'static str {
        match self {
            Self::NewChat => "square-pen",
            Self::Attach => "paperclip",
            Self::Model => "cpu",
            Self::Permissions => "shield-check",
            Self::Dictate => "mic",
            Self::Goal => "target",
            Self::Plan => "list-checks",
            Self::Panel(Tab::Work) => "workflow",
            Self::Panel(Tab::Changes) => "file-diff",
            Self::Panel(Tab::Files) => "file",
            Self::Panel(Tab::Context) => "gauge",
            Self::Panel(Tab::Reader) => "globe",
            Self::Panel(Tab::Widgets) => "layout-dashboard",
            Self::Recap => "align-left",
            Self::SumUp => "fold-vertical",
            Self::GoOn => "git-fork",
            Self::Aside => "message-circle-question",
            Self::Export => "download",
            Self::Report => "external-link",
            Self::Folder => "folder",
            Self::Sidebar => "panel-left",
            Self::Market => "boxes",
            Self::Settings => "settings",
            Self::Update => "refresh",
        }
    }

    pub fn keys(self) -> Option<&'static str> {
        match self {
            Self::NewChat => Some(tr!("Ctrl N")),
            Self::Dictate => Some(tr!("Ctrl Shift D")),
            Self::Aside => Some(tr!("Ctrl ;")),
            Self::Sidebar => Some(tr!("Ctrl B")),
            Self::Settings => Some(tr!("Ctrl ,")),
            _ => None,
        }
    }
}

/// What a row opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    Chat(SessionId),
    Do(Deed),
    Page(Place),
    Setting(&'static str),
    Item(String),
    /// A folder that was worked in before.
    Project(String),
    /// Uses a skill for the next message.
    Skill(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub go: Go,
    pub name: String,
    /// Where it is, or what was found in it.
    pub note: String,
    /// The note is a sentence, not a place.
    pub quotes: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    pub rows: Vec<Row>,
}

/// Where the search looks.
pub struct Around<'a> {
    pub desk: &'a Desk,
    pub book: &'a Book,
    pub shelf: &'a Shelf,
    pub listens: bool,
    pub now: i64,
    pub offset: i32,
}

/// How many rows a group shows. More words find fewer.
const MOST: usize = 5;

type Ranked = (usize, Row);

impl Around<'_> {
    fn has(&self, deed: Deed) -> bool {
        match deed {
            Deed::Dictate => self.listens,
            Deed::Model => !self.desk.providers().is_empty(),
            Deed::Permissions => self.desk.mode().is_some(),
            Deed::Plan => self.desk.ready(),
            Deed::Goal => {
                self.book.get("shown.goal").on() && self.desk.ready() && !self.desk.is_busy()
            }
            Deed::Panel(Tab::Reader) => self.desk.ready() && self.book.has_module(READER),
            Deed::Panel(Tab::Widgets) => {
                let mut there = self.desk.widgets_at(WidgetPlace::SidePanel);
                there.next().is_some()
            }
            Deed::Panel(tab) => {
                self.desk.ready() && tab.shown_by().iter().any(|id| self.book.get(id).on())
            }
            Deed::Recap => self.desk.can_recap(),
            Deed::SumUp => self.desk.can_sum_up(),
            Deed::Aside => self.desk.can_ask_aside(),
            Deed::Export => self.desk.open().is_some() && !self.desk.entries().is_empty(),
            Deed::GoOn => {
                let open = self.desk.open();
                open.is_some_and(|chat| self.desk.can_continue_chat(chat))
            }
            _ => true,
        }
    }

    fn deed(deed: Deed) -> Row {
        Row {
            go: Go::Do(deed),
            name: deed.label().to_owned(),
            note: String::new(),
            quotes: false,
        }
    }

    fn chat(&self, chat: &crate::desk::Row) -> Row {
        Row {
            go: Go::Chat(chat.id),
            name: chat.name().to_owned(),
            note: match self.desk.other_folder(chat.id) {
                Some(folder) => self.desk.folder_name(&folder.path),
                None if chat.archived => tr!("Archived").to_owned(),
                None => ago(chat.updated, self.now, self.offset),
            },
            quotes: false,
        }
    }

    fn start(&self) -> Vec<Group> {
        let mut chats = self.desk.rows();
        chats.sort_by_key(|row| std::cmp::Reverse(row.updated));
        let open = self.desk.open();
        let chats = chats.into_iter().filter(|row| Some(row.id) != open);
        vec![
            Group {
                title: tr!("Recent"),
                rows: chats.take(MOST).map(|row| self.chat(row)).collect(),
            },
            Group {
                title: tr!("Actions"),
                rows: Deed::FIRST
                    .into_iter()
                    .filter(|deed| self.has(*deed))
                    .map(Self::deed)
                    .collect(),
            },
        ]
    }

    fn chats(&self, terms: &[String]) -> Vec<Ranked> {
        let here = self.desk.rows().into_iter().chain(self.desk.archived());
        let all = here.chain(self.desk.rows_elsewhere());
        all.filter_map(|row| Some((rank(terms, row.name(), "")?, self.chat(row))))
            .collect()
    }

    fn deeds(&self, terms: &[String]) -> Vec<Ranked> {
        let all = Deed::ALL.into_iter().filter(|deed| self.has(*deed));
        all.filter_map(|deed| {
            let around = format!("{} {}", deed.name().both(), deed.words().both());
            Some((rank(terms, deed.label(), &around)?, Self::deed(deed)))
        })
        .collect()
    }

    fn settings(&self, text: &str, terms: &[String]) -> Vec<Ranked> {
        // The list is in order already. Only how good the names fit is left to say.
        let fit = |name: &str| rank(terms, name, "").unwrap_or(1 + 10 * terms.len());
        settings::search(text, self.book)
            .into_iter()
            .map(|hit| match hit {
                Hit::Place(place) => (
                    fit(place.label()),
                    Row {
                        go: Go::Page(place),
                        name: place.label().to_owned(),
                        note: place
                            .parent()
                            .map(|parent| parent.label().to_owned())
                            .unwrap_or_default(),
                        quotes: false,
                    },
                ),
                Hit::Setting(setting) => (
                    fit(setting.label.now()),
                    Row {
                        go: Go::Setting(setting.id),
                        name: setting.label.now().to_owned(),
                        note: setting.place.label().to_owned(),
                        quotes: false,
                    },
                ),
            })
            .collect()
    }

    fn items(&self, text: &str, terms: &[String]) -> Vec<Ranked> {
        let fit = |name: &str| rank(terms, name, "").unwrap_or(1 + 10 * terms.len());
        let row = |item: &crate::market::Item| {
            (
                fit(&item.title()),
                Row {
                    go: Go::Item(item.id.to_string()),
                    name: item.title().into_owned(),
                    note: item.kind.one().to_owned(),
                    quotes: false,
                },
            )
        };
        self.shelf.search(text, None).into_iter().map(row).collect()
    }

    fn projects(&self, terms: &[String]) -> Vec<Ranked> {
        let others = self.desk.projects().iter().filter(|one| !one.current);
        others
            .filter_map(|one| {
                let folder = one.workspace_root.trim_start_matches(r"\\?\");
                Some((
                    rank(terms, &one.name, folder)?,
                    Row {
                        go: Go::Project(one.workspace_root.clone()),
                        name: one.name.clone(),
                        note: folder.to_owned(),
                        quotes: false,
                    },
                ))
            })
            .collect()
    }

    fn skills(&self, terms: &[String]) -> Vec<Ranked> {
        let skills = self.desk.skills().iter();
        skills
            .filter_map(|skill| {
                Some((
                    rank(terms, &skill.name, &format!("{} skill", skill.about))?,
                    Row {
                        go: Go::Skill(skill.name.clone()),
                        name: skill.name.clone(),
                        note: skill.about.clone(),
                        quotes: true,
                    },
                ))
            })
            .collect()
    }

    /// What fits, best groups first. An empty text shows where one was and what is done
    /// most.
    pub fn find(&self, text: &str) -> Vec<Group> {
        let terms = terms(text);
        let mut groups = if terms.is_empty() {
            self.start()
        } else {
            let mut found = [
                (tr!("Chats"), self.chats(&terms)),
                (tr!("Actions"), self.deeds(&terms)),
                (tr!("Settings"), self.settings(text, &terms)),
                (tr!("Marketplace"), self.items(text, &terms)),
                (tr!("Skills"), self.skills(&terms)),
                (tr!("Projects"), self.projects(&terms)),
            ];
            for (_, rows) in &mut found {
                rows.sort_by_key(|(rank, _)| *rank);
                rows.truncate(MOST);
            }
            found.sort_by_key(|(_, rows)| rows.first().map(|(rank, _)| *rank));
            found
                .into_iter()
                .map(|(title, rows)| Group {
                    title,
                    rows: rows.into_iter().map(|(_, row)| row).collect(),
                })
                .collect()
        };
        // Messages are found a moment later. At the end they move nothing.
        let shown = |chat: SessionId| {
            let mut rows = groups.iter().flat_map(|group: &Group| &group.rows);
            rows.any(|row| row.go == Go::Chat(chat))
        };
        let messages = self
            .desk
            .messages(text)
            .iter()
            .filter(|(chat, _)| !shown(*chat))
            .filter_map(|(chat, words)| {
                Some(Row {
                    go: Go::Chat(*chat),
                    name: self.desk.row(*chat)?.name().to_owned(),
                    note: words.clone(),
                    quotes: true,
                })
            })
            .take(MOST)
            .collect();
        groups.push(Group {
            title: tr!("In messages"),
            rows: messages,
        });
        groups.retain(|group| !group.rows.is_empty());
        groups
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::{
        AppEvent, Project, ProjectOverview, SessionArchiveFilter, SessionListRow,
        SessionListSnapshot, SessionSummary, SkillSummaryView, WorkspaceSnapshot,
    };
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::*;
    use crate::{
        desk::{News, Order},
        market::catalog,
    };

    const NOW: i64 = 1_798_200_000_000;

    fn at(minutes: i64) -> OffsetDateTime {
        OffsetDateTime::from_unix_timestamp(NOW / 1000 - minutes * 60).unwrap()
    }

    struct Window {
        desk: Desk,
        book: Book,
        shelf: Shelf,
        chats: Vec<SessionId>,
    }

    impl Window {
        fn new(titles: &[&str]) -> Self {
            let chats: Vec<_> = titles.iter().map(|_| Uuid::new_v4()).collect();
            let sessions = titles.iter().zip(&chats).enumerate();
            let mut desk = Desk::default();
            let mut hear = |event| desk.news(News::Event(Box::new(event)), NOW);
            hear(AppEvent::WorkspaceStateLoaded(WorkspaceSnapshot {
                project: Project {
                    id: Uuid::new_v4(),
                    name: "argentum".into(),
                    workspace_root: "A:/work".into(),
                    created_at: at(0),
                },
                sessions: sessions
                    .map(|(ix, (title, id))| SessionSummary {
                        id: *id,
                        title: (*title).into(),
                        created_at: at(0),
                        updated_at: at(ix as i64 * 10),
                        pinned: false,
                        archived: title.starts_with("Old"),
                        files_changed: 0,
                    })
                    .collect(),
                active_session_id: None,
            }));
            hear(AppEvent::ProviderUsageLoaded {
                rows: Vec::new(),
                daily: Vec::new(),
                projects: vec![ProjectOverview {
                    name: "website".into(),
                    workspace_root: r"\\?\A:\sites\website".into(),
                    sessions: 1,
                    last_activity: None,
                    input_tokens: 0,
                    output_tokens: 0,
                    current: false,
                }],
            });
            hear(AppEvent::SkillCatalogSnapshot {
                skills: vec![SkillSummaryView {
                    name: "frontend-design".into(),
                    description: "Builds pages that look right".into(),
                    relative_path: String::new(),
                    digest: String::new(),
                    valid: true,
                    error: String::new(),
                }],
                complete: true,
            });
            Self {
                desk,
                book: Book::default(),
                shelf: Shelf::new(catalog()),
                chats,
            }
        }

        fn find(&self, text: &str) -> Vec<Group> {
            Around {
                desk: &self.desk,
                book: &self.book,
                shelf: &self.shelf,
                listens: false,
                now: NOW,
                offset: 0,
            }
            .find(text)
        }

        fn first(&self, text: &str) -> Go {
            self.find(text)[0].rows[0].go.clone()
        }

        fn titles(&self, text: &str) -> Vec<&'static str> {
            self.find(text).iter().map(|group| group.title).collect()
        }
    }

    #[test]
    fn an_empty_search_shows_the_last_chats_and_what_is_done_most() {
        let window = Window::new(&["Fix the export", "New session", "Old plan", "Add dark mode"]);
        let groups = window.find("");
        assert_eq!(window.titles("  "), ["Recent", "Actions"]);
        let names: Vec<_> = groups[0].rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Fix the export", "Add dark mode"]);
        assert_eq!(groups[0].rows[0].note, "now");
        assert_eq!(groups[1].rows[0].go, Go::Do(Deed::NewChat));
        // A project without chats still has something to do.
        assert_eq!(Window::new(&[]).titles(""), ["Actions"]);
    }

    #[test]
    fn the_best_name_comes_first_wherever_it_is() {
        let window = Window::new(&["Export the report", "Old export"]);
        let exports: Vec<_> = window.find("exp")[0]
            .rows
            .iter()
            .map(|row| (row.go.clone(), row.note.clone()))
            .collect();
        assert_eq!(
            exports,
            [
                (Go::Chat(window.chats[0]), "now".to_owned()),
                (Go::Chat(window.chats[1]), "Archived".to_owned()),
            ]
        );
        assert_eq!(window.first("set"), Go::Do(Deed::Settings));
        assert_eq!(window.first("perm"), Go::Page(Place::Permissions));
        assert_eq!(
            window.first("website"),
            Go::Project(r"\\?\A:\sites\website".into())
        );
        assert_eq!(
            window.first("frontend-"),
            Go::Skill("frontend-design".into())
        );
        assert_eq!(window.first("start session"), Go::Do(Deed::NewChat));
        assert!(window.titles("model").contains(&"Marketplace"));
        assert!(window.find("zzzzz").is_empty());
    }

    #[test]
    fn only_what_works_here_is_offered() {
        let mut window = Window::new(&[]);
        let has = |window: &Window, listens, deed| {
            let around = Around {
                desk: &window.desk,
                book: &window.book,
                shelf: &window.shelf,
                listens,
                now: NOW,
                offset: 0,
            };
            around.has(deed)
        };
        assert!(!has(&window, false, Deed::Dictate));
        assert!(has(&window, true, Deed::Dictate));
        // Without a provider there is no model to choose.
        assert!(!has(&window, true, Deed::Model));
        window.desk = Desk::default();
        assert!(!has(&window, true, Deed::Permissions));
    }

    #[test]
    fn words_in_old_messages_come_last_and_only_for_what_is_asked() {
        let mut window = Window::new(&["Fix the parser", "Release plan"]);
        window.desk.look_for("parser");
        window.desk.look_for("parser speed");
        let asked: Vec<_> = window
            .desk
            .out
            .iter()
            .filter(|order| matches!(order, Order::App(command) if format!("{command:?}").starts_with("ListSessions")))
            .collect();
        assert_eq!(asked.len(), 2);
        let answer = |window: &mut Window, query: &str| {
            let rows = window.chats.iter().map(|id| SessionListRow {
                id: *id,
                title: String::new(),
                created_at: at(0),
                last_activity_at: at(0),
                pinned: false,
                archived: false,
                selected: false,
                files_changed: 0,
                matched_text: Some("the parser speed is fine".into()),
            });
            let snapshot = SessionListSnapshot {
                project_id: Uuid::new_v4(),
                rows: rows.collect(),
                has_more: false,
                next_cursor: None,
                query: query.into(),
                filter: SessionArchiveFilter::All,
                limit: 20,
            };
            window.desk.news(
                News::Event(Box::new(AppEvent::SessionListLoaded(snapshot))),
                NOW,
            );
        };
        answer(&mut window, "parser speed");
        // The answer to what was typed before comes late and changes nothing.
        answer(&mut window, "parser");
        let groups = window.find("parser speed");
        let last = groups.last().unwrap();
        assert_eq!((last.title, last.rows.len()), ("In messages", 2));
        assert_eq!(last.rows[0].note, "the parser speed is fine");
        // A chat stands in the list once.
        answer(&mut window, "parser");
        let groups = window.find("parser");
        let last = groups.last().unwrap();
        assert_eq!(last.title, "In messages");
        assert_eq!(last.rows.len(), 1);
        assert_eq!(last.rows[0].go, Go::Chat(window.chats[1]));
    }
}
