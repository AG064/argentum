// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The list of chats: under the folder each one works in, or all of them by day.
//!
//! The runtime works in one folder at a time. The chats of the others are known by name,
//! and opening one of them opens its folder first.

use std::{cmp::Reverse, collections::HashSet, path::PathBuf};

use argentum_domain::{ProjectChats, ProjectOverview, SessionId, UiChatList};

use super::{group, is_unused, ms, Desk, Order, Row, State};

/// How many chats of a folder are listed before the rest is asked for.
const FEW: usize = 6;

/// A folder that is not open, with its newest chats.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub path: String,
    pub name: String,
    pub chats: Vec<Row>,
}

/// The folders of the list. They stay while the window moves from one to another.
#[derive(Default)]
pub(super) struct Folders {
    /// Every folder by its path, in an order that stays while the window is open.
    order: Vec<String>,
    /// All but the open one.
    others: Vec<Folder>,
    /// What opens together with a folder.
    pub(super) wanted: Option<Wanted>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    Chat(SessionId),
    New,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Heading(&'static str),
    /// A folder by its path. Its chats follow, unless it is folded.
    Folder(String),
    Chat(SessionId),
    /// Shows the other chats of a folder, or only the newest again. The number is how
    /// many are not shown.
    Rest(String, usize),
    /// Opens the chats that were put away.
    Archived(usize),
}

/// What the person did with the list.
#[derive(Clone, Debug, Default)]
pub struct Unfolding {
    /// Folders that show no chats.
    pub folded: HashSet<String>,
    /// Folders that show all of theirs.
    pub whole: HashSet<String>,
    /// The chats that were put away are shown.
    pub archived: bool,
}

impl Unfolding {
    pub fn fold(&mut self, path: &str) {
        if !self.folded.remove(path) {
            self.folded.insert(path.to_owned());
        }
    }

    pub fn show_rest(&mut self, path: &str) {
        if !self.whole.remove(path) {
            self.whole.insert(path.to_owned());
        }
    }
}

impl Folders {
    pub(super) fn heard(&mut self, projects: Vec<ProjectChats>, open: Option<&str>) {
        for project in &projects {
            if !self.order.contains(&project.workspace_root) {
                self.order.push(project.workspace_root.clone());
            }
        }
        self.others = projects
            .into_iter()
            .filter(|project| Some(project.workspace_root.as_str()) != open)
            .map(|project| Folder {
                chats: project
                    .chats
                    .into_iter()
                    .filter(|chat| !chat.archived && !is_unused(&chat.title))
                    .map(|chat| Row {
                        id: chat.id,
                        title: chat.title,
                        updated: ms(chat.updated_at),
                        pinned: chat.pinned,
                        archived: false,
                    })
                    .collect(),
                path: project.workspace_root,
                name: project.name,
            })
            .collect();
    }

    /// A folder that was opened for the first time stands first.
    pub(super) fn opened(&mut self, path: &str) {
        self.others.retain(|folder| folder.path != path);
        if !self.order.iter().any(|known| known == path) {
            self.order.insert(0, path.to_owned());
        }
    }

    /// Folders that were taken off the list are gone.
    pub(super) fn keep(&mut self, projects: &[ProjectOverview]) {
        self.others
            .retain(|folder| projects.iter().any(|one| one.workspace_root == folder.path));
    }
}

impl Desk {
    /// Works in another folder, and opens one of its chats there or a new one. What was
    /// listed stays in sight until the folder is open.
    pub fn move_to(&mut self, folder: PathBuf, chat: Option<SessionId>) {
        let mut folders = std::mem::take(&mut self.folders);
        if let Some(project) = &self.project {
            let path = project.workspace_root.display().to_string();
            folders.others.retain(|folder| folder.path != path);
            folders.others.push(Folder {
                path,
                name: project.name.clone(),
                chats: self.rows().into_iter().cloned().collect(),
            });
        }
        folders.wanted = Some(chat.map_or(Wanted::New, Wanted::Chat));
        *self = Self {
            folders,
            // Until the chat is there, nothing says that this is a new one.
            loading: chat.is_some(),
            preferences: std::mem::take(&mut self.preferences),
            ..Self::default()
        };
        self.compose.turn();
        self.out.push(Order::Project(folder));
    }

    /// What stands under the name of a chat: what it does, or by day the folder it is in
    /// when that is not the open one.
    pub fn under(&self, chat: SessionId, now: i64) -> Option<String> {
        self.doing(chat, now).or_else(|| {
            let by_day = self.preferences.chat_list == Some(UiChatList::Day);
            let folder = self.other_folder(chat).filter(|_| by_day)?;
            Some(self.folder_name(&folder.path))
        })
    }

    /// The chat that opens as soon as its folder is open.
    pub fn opening(&self) -> Option<SessionId> {
        match self.folders.wanted {
            Some(Wanted::Chat(chat)) => Some(chat),
            _ => None,
        }
    }

    /// The folder of a chat, unless it is the open one.
    pub fn other_folder(&self, chat: SessionId) -> Option<&Folder> {
        let has = |folder: &&Folder| folder.chats.iter().any(|row| row.id == chat);
        self.folders.others.iter().find(has)
    }

    /// The chats of all other folders.
    pub fn rows_elsewhere(&self) -> impl Iterator<Item = &Row> {
        let others = self.folders.others.iter();
        others.flat_map(|folder| &folder.chats)
    }

    /// A chat of any folder that is listed.
    pub fn any_row(&self, chat: SessionId) -> Option<&Row> {
        self.row(chat).or_else(|| {
            let folder = self.other_folder(chat)?;
            folder.chats.iter().find(|row| row.id == chat)
        })
    }

    fn open_path(&self) -> Option<String> {
        let project = self.project.as_ref()?;
        Some(project.workspace_root.display().to_string())
    }

    pub fn is_open_folder(&self, path: &str) -> bool {
        self.open_path().as_deref() == Some(path)
    }

    /// The name of a folder. Two of the same name say what they are in.
    pub fn folder_name(&self, path: &str) -> String {
        let open = self.open_path();
        let of = |path: &str| {
            if open.as_deref() == Some(path) {
                return self.project.as_ref().map(|project| project.name.as_str());
            }
            let other = self.folders.others.iter().find(|one| one.path == path);
            other.map(|folder| folder.name.as_str())
        };
        let name = of(path).unwrap_or_default();
        let same = |other: &&String| other.as_str() != path && of(other) == Some(name);
        let mut above = path.rsplit(['/', '\\']).filter(|part| !part.is_empty());
        match self.folders.order.iter().find(same).and(above.nth(1)) {
            Some(above) => format!("{above}/{name}"),
            None => name.to_owned(),
        }
    }

    /// Whether there is more than the open folder.
    pub fn has_folders(&self) -> bool {
        !self.folders.others.is_empty()
    }

    /// Every folder by its path: the open one, then the others as they are listed.
    pub fn folders(&self) -> Vec<String> {
        let open = self.open_path();
        let is_known = |path: &&String| {
            Some(*path) != open.as_ref() && self.folders.others.iter().any(|one| one.path == **path)
        };
        let others = self.folders.order.iter().filter(is_known).cloned();
        open.iter().cloned().chain(others).collect()
    }

    /// The list from top to bottom.
    pub fn list(&self, how: &Unfolding, now: i64, offset_seconds: i32) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut all = self.rows();
        all.extend(self.rows_elsewhere());
        all.sort_by_key(|row| (!row.pinned, Reverse(row.updated)));
        if self.preferences.chat_list == Some(UiChatList::Day) {
            let mut heading = "";
            for row in all {
                let group = group(row, now, offset_seconds);
                if group != heading {
                    heading = group;
                    lines.push(Line::Heading(group));
                }
                lines.push(Line::Chat(row.id));
            }
        } else {
            let pinned = all.iter().take_while(|row| row.pinned);
            let mut pinned = pinned.map(|row| Line::Chat(row.id)).peekable();
            if pinned.peek().is_some() {
                lines.push(Line::Heading(tr!("Pinned")));
                lines.extend(pinned);
            }
            self.by_folder(how, &mut lines);
        }
        let archived = self.archived();
        if !archived.is_empty() {
            lines.push(Line::Archived(archived.len()));
            if how.archived {
                lines.extend(archived.iter().map(|row| Line::Chat(row.id)));
            }
        }
        lines
    }

    fn by_folder(&self, how: &Unfolding, lines: &mut Vec<Line>) {
        let open = self.open_path();
        for path in &self.folders.order {
            let near = open.as_ref() == Some(path);
            let other = self.folders.others.iter().find(|one| one.path == *path);
            let rows = match other {
                _ if near => self.rows(),
                Some(folder) => folder.chats.iter().collect(),
                None => continue,
            };
            lines.push(Line::Folder(path.clone()));
            let rows: Vec<_> = rows.into_iter().filter(|row| !row.pinned).collect();
            // What is open or works is seen whatever is folded.
            let stays = |row: &Row| {
                self.open == Some(row.id)
                    || self.opening() == Some(row.id)
                    || self.state(row.id) != State::Quiet
            };
            let few = match () {
                () if how.folded.contains(path) => 0,
                // Nothing stands under the only folder.
                () if how.whole.contains(path) || !self.has_folders() => rows.len(),
                () => FEW,
            };
            let shown = rows.iter().enumerate();
            let shown = shown.filter(|(ix, row)| *ix < few || stays(row));
            let shown: Vec<_> = shown.map(|(_, row)| Line::Chat(row.id)).collect();
            let left = rows.len() - shown.len();
            lines.extend(shown);
            if few > 0 && self.has_folders() && rows.len() > FEW {
                lines.push(Line::Rest(path.clone(), left));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use argentum_domain::{SessionSummary, UiPreferences};
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::{super::tests::Stage, super::News, *};

    const WEBSITE: &str = "/work/website";

    fn chat(title: &str, minutes: i64) -> SessionSummary {
        let at = OffsetDateTime::from_unix_timestamp(1_800_000_000 + minutes * 60).unwrap();
        SessionSummary {
            id: Uuid::new_v4(),
            title: title.into(),
            created_at: at,
            updated_at: at,
            pinned: false,
            archived: false,
            files_changed: 0,
        }
    }

    /// The project of the stage, and a website with eight chats.
    fn two_folders(stage: &mut Stage) -> (String, Vec<SessionId>) {
        let project = stage.desk.project().unwrap();
        let here = project.workspace_root.display().to_string();
        let mut chats: Vec<_> = (0..8).map(|ix| chat(&format!("Page {ix}"), -ix)).collect();
        chats.push(chat("New session", -20));
        let ids = chats.iter().take(8).map(|chat| chat.id).collect();
        let of = |name: &str, path: &str, chats| ProjectChats {
            name: name.into(),
            workspace_root: path.into(),
            chats,
        };
        let projects = vec![
            of("website", WEBSITE, chats),
            of(&project.name.clone(), &here, Vec::new()),
        ];
        stage.desk.news(News::Folders(projects), 0);
        (here, ids)
    }

    fn list(stage: &Stage, how: &Unfolding) -> Vec<Line> {
        stage.desk.list(how, 1_800_000_000_000, 0)
    }

    #[test]
    fn chats_stand_under_their_folder() {
        let mut stage = Stage::new();
        let first = stage.chat();
        let (here, pages) = two_folders(&mut stage);
        let mut how = Unfolding::default();
        let few: Vec<_> = pages[..6].iter().map(|chat| Line::Chat(*chat)).collect();
        let near = [Line::Folder(here.clone()), Line::Chat(first)];
        let far = Line::Folder(WEBSITE.into());
        let expected = [
            near.to_vec(),
            vec![far.clone()],
            few,
            vec![Line::Rest(WEBSITE.into(), 2)],
        ];
        assert_eq!(list(&stage, &how), expected.concat());

        how.show_rest(WEBSITE);
        let whole = list(&stage, &how);
        assert!(whole.contains(&Line::Chat(pages[7])));
        assert!(whole.contains(&Line::Rest(WEBSITE.into(), 0)));

        how.fold(WEBSITE);
        assert_eq!(list(&stage, &how), [near.to_vec(), vec![far]].concat());
        // The open chat stays in sight.
        stage.desk.open_chat(first);
        how.fold(&here);
        assert!(list(&stage, &how).contains(&Line::Chat(first)));
    }

    #[test]
    fn by_day_the_chats_of_all_folders_stand_together() {
        let mut stage = Stage::new();
        let (_, pages) = two_folders(&mut stage);
        stage.desk.preferences = UiPreferences {
            chat_list: Some(UiChatList::Day),
            ..UiPreferences::default()
        };
        let lines = list(&stage, &Unfolding::default());
        assert!(!lines.iter().any(|line| matches!(line, Line::Folder(_))));
        let chats = lines.iter().filter(|line| matches!(line, Line::Chat(_)));
        assert_eq!(chats.count(), pages.len() + 1);
        assert_eq!(stage.desk.other_folder(pages[0]).unwrap().name, "website");
        let under = |chat| stage.desk.under(chat, 0);
        assert_eq!(under(pages[0]).as_deref(), Some("website"));
        assert_eq!(under(stage.desk.rows()[0].id), None);
    }

    #[test]
    fn a_chat_of_another_folder_opens_with_it() {
        let mut stage = Stage::new();
        let first = stage.chat();
        let (here, pages) = two_folders(&mut stage);
        let before = list(&stage, &Unfolding::default());
        stage.desk.move_to(WEBSITE.into(), Some(pages[1]));
        assert!(stage.desk.loading() && !stage.desk.is_home());
        assert_eq!(stage.desk.opening(), Some(pages[1]));
        assert_eq!(
            stage.desk.out,
            [Order::Project(Path::new(WEBSITE).to_path_buf())]
        );
        // Nothing in the list moves meanwhile.
        assert_eq!(list(&stage, &Unfolding::default()), before);
        assert_eq!(stage.desk.other_folder(first).unwrap().path, here);
        // It could not be opened, and the old one comes back.
        stage.desk.news(News::NotOpened("Gone".into()), 0);
        assert_eq!(stage.desk.opening(), None);
        assert!(!stage.desk.loading());
    }

    #[test]
    fn two_folders_of_one_name_say_what_they_are_in() {
        let mut stage = Stage::new();
        let of = |path: &str| ProjectChats {
            name: "app".into(),
            workspace_root: path.into(),
            chats: Vec::new(),
        };
        let projects = vec![of("/work/one/app"), of("C:\\work\\two\\app")];
        stage.desk.news(News::Folders(projects), 0);
        assert_eq!(stage.desk.folder_name("/work/one/app"), "one/app");
        assert_eq!(stage.desk.folder_name("C:\\work\\two\\app"), "two/app");
    }
}
