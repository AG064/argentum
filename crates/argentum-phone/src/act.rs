// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What was done on the screen.

use std::{path::PathBuf, sync::Arc};

use argentum_view::{
    compose::Raw,
    desk::{Kind, Order, Told},
    domain::{ApprovalScope, RunId, SessionId, attachments::AttachmentKind},
    settings::Place,
    turn::Act as Help,
    voice::Ear,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{
    Phone, SETTLES,
    chat::{Chat, act_of},
    look::System,
    now_ms,
    page::Input,
};

/// A file that was chosen. The screen copied it into the app's own folder.
#[derive(Clone, Deserialize)]
pub struct Picked {
    pub path: PathBuf,
}

/// Where a row that was pressed stands.
#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum On {
    Page,
    Sheet,
    Dock,
}

/// One act, as the screen writes it. It may hold a key that was typed, so it is never
/// printed.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "kebab-case")]
pub enum Act {
    /// How the phone is set up: its languages, its clock and what it is allowed to show.
    System(System),
    /// The screen is new and has nothing.
    Again,
    /// The app came to the front, or left it.
    Front {
        is: bool,
    },

    // The message box
    /// The message, and which text of the core it goes on from.
    Write {
        text: String,
        turned: u64,
    },
    Send,
    /// Sends it once the run ends.
    SendAfter,
    Stop,
    Dictate,
    Talk,
    /// Throws away what is being said.
    Discard,
    Files {
        files: Vec<Picked>,
    },
    DropFile {
        id: u64,
    },
    DropSkill,
    PlanFirst {
        on: bool,
    },

    // The chat
    Fold {
        key: String,
    },
    Older,
    Help {
        run: Option<RunId>,
        act: String,
    },
    Rewrite {
        run: RunId,
    },
    BringBack,
    /// What else can be done with a message.
    More {
        run: RunId,
    },
    /// The model reads the messages of a summary again.
    TakeBack {
        id: Uuid,
    },
    Include {
        run: RunId,
    },
    GoOn {
        run: RunId,
    },
    Read {
        run: RunId,
    },
    Review {
        run: RunId,
    },
    PutBack {
        run: RunId,
    },
    Undo {
        call: String,
    },
    File {
        id: String,
    },
    From,
    /// Copies an answer as it was written.
    Copy {
        run: RunId,
    },
    /// Words that were marked in an answer.
    Quote {
        text: String,
        aside: bool,
    },
    Link {
        address: String,
    },

    // Approvals and questions
    Answer {
        id: Uuid,
        how: String,
    },
    Say {
        id: u64,
        yes: bool,
    },

    // Pages, lists and rows
    Row {
        on: On,
        id: String,
        input: Input,
    },
    Find {
        on: On,
        text: String,
    },
    Back {
        /// A field was handed over just before, because the page is left.
        #[serde(default)]
        typed: bool,
    },
    CloseSheet,
    /// The button of the short message.
    ToastAct {
        id: u64,
    },
    Show {
        what: String,
    },
    Chat {
        id: SessionId,
    },
    ChatMenu {
        id: SessionId,
    },
    /// Folds a folder of the list, or opens it again.
    FoldFolder {
        path: String,
    },
    /// Shows all chats of a folder, or only the newest again.
    RestOfFolder {
        path: String,
    },
    /// Starts a chat in a folder of the list.
    NewIn {
        path: PathBuf,
    },
    /// A folder that was chosen, for a project or as the place of a skill.
    Folder {
        path: PathBuf,
        #[serde(default)]
        skill: bool,
    },
    /// Android has not opened its folders to Argentum yet, or its version never does.
    Folders {
        ever: bool,
        #[serde(default)]
        skill: bool,
    },
    /// What the phone itself could not do.
    Told {
        text: String,
    },
}

impl Phone {
    pub fn act(&mut self, act: Act) {
        self.does(act);
        self.settle();
    }

    pub(crate) fn row_of(&self, run: RunId) -> Option<usize> {
        self.desk
            .entries()
            .iter()
            .position(|entry| entry.run == run)
    }

    fn does(&mut self, act: Act) {
        let refused = std::mem::take(&mut self.just_refused);
        match act {
            Act::System(system) => self.set_system(system),
            Act::Again => self.forget_drawn(),
            Act::Front { is } => {
                self.front = is;
                if is {
                    self.listed = true;
                    self.desk.came_back(now_ms());
                } else {
                    self.leave();
                    // The microphone is never open while nobody sees it.
                    match self.voice.ear() {
                        Ear::Dictating(_) => self.dictate(),
                        Ear::Live => self.voice.close_ear(),
                        Ear::Writing | Ear::Closed => {}
                    }
                }
            }

            // Something else stands there since, such as an empty box after sending.
            Act::Write { turned, .. } if turned != self.turned => {}
            Act::Write { text, .. } => {
                self.desk.compose.write(&text);
                self.wrote = text;
                if self.wrote == "/" {
                    self.desk.want_skills();
                }
                self.draft_written();
            }
            Act::Send => match self.voice.ear() {
                Ear::Dictating(_) => self.dictate(),
                Ear::Writing => {}
                Ear::Closed | Ear::Live => self.submit_message(false),
            },
            Act::SendAfter => self.submit_message(true),
            Act::Stop => self.desk.stop(),
            Act::Dictate => self.dictate(),
            Act::Talk => self.voice.talk(),
            Act::Discard => self.hush(),
            Act::Files { files } => {
                self.attach(files.into_iter().map(|file| Raw::Copy(file.path)).collect());
            }
            Act::DropFile { id } => {
                self.desk.compose.remove_file(id);
                self.draft_written();
            }
            Act::DropSkill => {
                self.desk.compose.choose_skill(None);
                self.draft_written();
            }
            Act::PlanFirst { on } => self.desk.plan_first(on),

            Act::Fold { key } => {
                let mut chat = std::mem::take(&mut self.chat);
                chat.fold(&mut self.desk, &key);
                self.chat = chat;
            }
            Act::Older => self.desk.want_older(),
            Act::Help { run, act } => {
                if let Some(act) = act_of(&act) {
                    self.help(act, run);
                }
            }
            Act::Rewrite { run } => {
                if let Some(ix) = self.row_of(run) {
                    self.desk.rewrite(ix);
                }
            }
            Act::BringBack => self.desk.bring_back(),
            Act::More { run } => self.message_menu(run),
            Act::TakeBack { id } => self.desk.take_back(id),
            Act::Include { run } => {
                if let Some(ix) = self.row_of(run) {
                    self.desk.leave_out(ix, false);
                }
            }
            Act::GoOn { run } => {
                if let Some(ix) = self.row_of(run) {
                    self.desk.continue_from(ix);
                }
            }
            Act::Read { run } => self.read_aloud(run),
            Act::Review { run } => self.review(run),
            Act::PutBack { run } => {
                let files = self.desk.changed_by(run);
                let files = files.iter().map(|file| self.desk.earlier(file)).collect();
                self.desk.put_back(files);
            }
            Act::Undo { call } => {
                if let Ok(call) = call.parse() {
                    self.desk.undo(call);
                }
            }
            Act::File { id } => self.show_file(&id),
            Act::From => {
                let from = self.desk.continues().map(|(from, _)| from.session_id);
                if let Some(chat) = from {
                    self.show_chat(chat);
                }
            }
            Act::Copy { run } => {
                let row = self.row_of(run);
                if let Some(text) = row.and_then(|row| Chat::answer(&self.desk, row)) {
                    self.copy(&text);
                }
            }
            Act::Quote { text, aside } => {
                if aside {
                    self.open_aside(Some(&text));
                } else {
                    self.quote(&text);
                }
            }
            Act::Link { address } => {
                if address.starts_with("https://") || address.starts_with("http://") {
                    self.open_link(&address);
                }
            }

            Act::Answer { id, how } => self.answer(id, &how),
            Act::Say { id, yes } => self.answer_asked(id, yes),

            Act::Row { on, id, input } => self.pressed(on, &id, &input),
            Act::Find { on, text } => self.finds(on, text),
            // What was typed last is not taken: the page stays and says why.
            Act::Back { typed: true } if refused => {}
            Act::Back { .. } => self.back(),
            Act::CloseSheet => self.sheet = None,
            Act::ToastAct { id } => {
                let toast = self.toast.take_if(|toast| toast.id == id);
                if let Some((_, undo)) = toast.and_then(|toast| toast.undo) {
                    undo(self);
                }
            }
            Act::Show { what } => self.show(&what),
            Act::Chat { id } => self.show_any_chat(id),
            Act::FoldFolder { path } => {
                self.unfolding.fold(&path);
                self.listed = true;
            }
            Act::RestOfFolder { path } => {
                self.unfolding.show_rest(&path);
                self.listed = true;
            }
            Act::NewIn { path } => self.new_in(path),
            Act::ChatMenu { id } => self.chat_menu(id),
            Act::Folder { path, skill: true } => self.skill_folder(&path.to_string_lossy()),
            Act::Folder { path, .. } => self.open_project(path),
            Act::Folders { ever: true, skill } => self.ask_for_folders(skill),
            Act::Folders { .. } => self.say(tr!(
                "This version of Android keeps Argentum in its own folder"
            )),
            Act::Told { text } => self.fail(text),
        }
    }

    fn pressed(&mut self, on: On, id: &str, input: &Input) {
        let deeds = match on {
            On::Page => &self.page_deeds,
            On::Sheet => &self.sheet_deeds,
            On::Dock => &self.dock_deeds,
        };
        let Some(deed) = deeds.get(id).cloned() else {
            return;
        };
        let layer = match on {
            On::Page => self.pages.last_mut(),
            On::Sheet => self.sheet.as_mut(),
            On::Dock => None,
        };
        if let Some(layer) = layer {
            layer.failed = None;
            layer.refused.take_if(|(field, _)| field == id);
        }
        deed(self, input);
    }

    fn finds(&mut self, on: On, text: String) {
        let layer = match on {
            On::Sheet => self.sheet.as_mut(),
            _ => self.pages.last_mut(),
        };
        let Some(layer) = layer else { return };
        layer.find = text;
        let (name, text) = (layer.name.clone(), layer.find.trim().to_owned());
        if name == "market" && self.shelf.hub().is_some_and(|hub| hub.text != text) {
            self.shelf.leave_hub();
        } else if name == "search" {
            self.desk.look_for(&text);
        } else if name == "panel" {
            self.desk.find_files(&text);
        }
    }

    /// One step back: the question, the list, the page and then the chat. The screen
    /// leaves the app when nothing of it is open.
    pub fn back(&mut self) {
        if let Some(id) = self.asks.as_ref().map(|asked| asked.id) {
            return self.answer_asked(id, false);
        }
        if self.sheet.take().is_some() {
            return;
        }
        if let Some(page) = self.pages.last_mut() {
            if !page.find.is_empty() {
                page.find.clear();
                self.shelf.leave_hub();
                return;
            }
            let name = page.name.clone();
            self.pages.pop();
            return self.left(&name);
        }
        if self.first.is_some() {
            return self.first_back();
        }
        if self.desk.rewriting().is_some() {
            return self.desk.stop_rewriting();
        }
        if !self.desk.is_home() {
            self.desk.go_home();
        }
    }

    // The message box

    pub(crate) fn live(&self) -> bool {
        self.desk.working().is_some()
    }

    /// Why the pictures of the message cannot be sent, and whether turning them on helps.
    pub(crate) fn blind(&self) -> Option<(String, bool)> {
        if !self.desk.compose.has_pictures() {
            return None;
        }
        if !self.book.has_module("module.images") {
            return Some((tr!("Pictures in messages are off").to_owned(), true));
        }
        let model = self.desk.model()?;
        let listed = self.book.get("models.images");
        let mut listed = listed.word().split(',').map(str::trim);
        if self.desk.reads_pictures() || listed.any(|one| one == model) {
            return None;
        }
        let name = self.desk.model_name().unwrap_or_default();
        Some((tr!("{name} does not read pictures", name), false))
    }

    pub(crate) fn submit_message(&mut self, after: bool) {
        let ready = self.desk.compose.is_ready() && self.desk.ready();
        if !ready || self.blind().is_some() {
            return;
        }
        if !self.live() && self.desk.model().is_none() {
            return self.models();
        }
        if !self.desk.has_room() {
            if self.desk.open().is_some() {
                self.say(tr!("No more messages can wait for this run"));
            }
            return;
        }
        let Some(message) = self.desk.compose.take() else {
            return;
        };
        match self.desk.heed(message, now_ms()) {
            Told::Message(message) if after && self.desk.rewriting().is_none() => {
                self.desk.send_after(message, now_ms());
            }
            Told::Message(message) => {
                self.desk.send(message, now_ms());
            }
            Told::Goal => self.show_goal(),
            Told::Done => {}
        }
        self.settle();
        self.store_drafts();
    }

    fn answer(&mut self, id: Uuid, how: &str) {
        let settled = |since: tokio::time::Instant| since.elapsed() >= SETTLES;
        let Some(ask) = self.desk.ask().filter(|ask| ask.id == id) else {
            return;
        };
        if !self
            .asked
            .is_some_and(|(asked, since)| asked == id && settled(since))
        {
            return;
        }
        let scope = match how.split_once(':') {
            Some(("wider", ix)) => ix.parse().ok().and_then(|ix: usize| ask.wider.get(ix)),
            _ => ask.always.as_ref().filter(|_| how == "always"),
        };
        let scope = scope.map(|offer| offer.scope.clone());
        let answer = match (how, scope) {
            ("deny", _) => None,
            ("once", _) => Some(ApprovalScope::Once),
            (_, Some(scope)) => Some(scope),
            _ => return,
        };
        self.desk.answer(id, answer);
    }

    fn answer_asked(&mut self, id: u64, yes: bool) {
        let settled = |since: tokio::time::Instant| since.elapsed() >= SETTLES;
        let answered = self
            .asks
            .take_if(|asked| asked.id == id && (!yes || settled(asked.since)));
        if let Some(asked) = answered {
            if yes {
                (asked.act)(self);
            } else if let Some(leave) = asked.leave {
                leave(self);
            }
        }
    }

    // What a problem offers

    pub(crate) fn help(&mut self, act: Help, run: Option<RunId>) {
        let row = run.and_then(|run| self.row_of(run));
        match (act, row) {
            (Help::TryAgain, None) => self.desk.retry(),
            (Help::Everywhere, _) => self.desk.use_everywhere(),
            _ => self.desk.close_notice(),
        }
        match act {
            Help::TryAgain => {
                if let Some(row) = row {
                    self.desk.again(row, now_ms());
                }
            }
            Help::Everywhere => {}
            Help::ChooseModel => self.models(),
            Help::NewChat => self.new_chat(),
            Help::AddProvider => self.go(Place::Models),
            Help::Usage => self.go(Place::Usage),
            Help::Record => {
                self.turn_on("shown.trajectory");
                self.show_panel(None);
            }
        }
    }

    // Chats and projects

    /// Folders of the phone are open only to apps their owner allows it.
    fn ask_for_folders(&mut self, skill: bool) {
        self.ask(
            tr!("Open folders of this phone?"),
            tr!(
                "Android opens them only to apps with All files access. Turn it on for Argentum, then choose the folder."
            ),
            tr!("Open settings"),
            move |phone| {
                let what = if skill { "skill" } else { "" };
                phone.want(&serde_json::json!({ "kind": "all-files", "for": what }));
            },
        );
    }

    pub(crate) fn new_chat(&mut self) {
        self.close_all();
        self.desk.go_home();
    }

    pub(crate) fn show_chat(&mut self, chat: SessionId) {
        self.close_all();
        self.desk.open_chat(chat);
    }

    pub(crate) fn close_all(&mut self) {
        self.pages.clear();
        self.sheet = None;
        self.asks = None;
        self.desk.show_side(None);
    }

    /// Opens a chat of any folder that is listed.
    pub(crate) fn show_any_chat(&mut self, chat: SessionId) {
        match self.desk.other_folder(chat) {
            Some(folder) => self.go_to_folder(PathBuf::from(&folder.path), Some(chat)),
            None => self.show_chat(chat),
        }
    }

    pub(crate) fn new_in(&mut self, path: PathBuf) {
        if self.desk.is_open_folder(&path.display().to_string()) {
            self.new_chat();
        } else {
            self.open_project(path);
        }
    }

    pub(crate) fn open_project(&mut self, path: PathBuf) {
        self.go_to_folder(path, None);
    }

    /// Opens a chat of another folder, or a new one there. What works in this folder
    /// would stop, so that is asked first.
    fn go_to_folder(&mut self, path: PathBuf, chat: Option<SessionId>) {
        if !self.desk.is_working() {
            return self.move_to(path, chat);
        }
        let name = self.desk.folder_name(&path.display().to_string());
        let name = match name.is_empty() {
            true => path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned()),
            false => Some(crate::called(&name, &path).to_owned()),
        };
        let name = name.unwrap_or_default();
        self.close_all();
        self.say_with(
            tr!("Opening {name} stops the work here", name),
            tr!("Open"),
            move |phone| phone.move_to(path.clone(), chat),
        );
    }

    fn move_to(&mut self, path: PathBuf, chat: Option<SessionId>) {
        self.leave();
        self.leave_voice();
        self.close_all();
        self.desk.move_to(path, chat);
        self.known = argentum_view::known::Known::default();
        self.voice.start_over();
        self.sent = None;
        self.first_known = false;
        if let Some(first) = &mut self.first {
            first.stands(argentum_view::first::Folder::Opening);
        }
        self.read_modules();
    }

    /// Opens what was chosen in the drawer or beside the message box.
    pub(crate) fn show(&mut self, what: &str) {
        match what {
            "new" => self.new_chat(),
            "app" => self.app_menu(),
            "folders" => self.folder_menu(),
            "settings" => self.settings_list(),
            "market" => self.market(None),
            "search" => self.search_page(),
            "projects" => self.go(Place::Projects),
            "archived" => {
                self.unfolding.archived = !self.unfolding.archived;
                self.listed = true;
            }
            "usage" => self.go(Place::Usage),
            "add" => self.add_menu(),
            "models" => self.models(),
            "modes" => self.modes(),
            "panel" => self.show_panel(None),
            "menu" => {
                if let Some(chat) = self.desk.open() {
                    self.chat_menu(chat);
                }
            }
            "again" => {
                self.desk = argentum_view::desk::Desk::default();
                self.pass(Order::Again);
            }
            "context" | "cost" | "cached" | "limits" => self.show_number(what),
            "folder" => self.want(&serde_json::json!({ "kind": "folder" })),
            _ => {}
        }
    }

    fn show_file(&mut self, id: &str) {
        let count = self.desk.entries().len();
        let file = (0..count).find_map(|ix| {
            let turn = self.desk.turn(ix)?;
            let mut files = turn.files.iter();
            files.find(|file| Chat::file_id(file) == id).cloned()
        });
        let Some(file) = file else { return };
        self.desk.want_file(&file);
        let (id, name) = (id.to_owned(), file.meta.name.clone());
        let picture = file.meta.kind == AttachmentKind::Image;
        self.page("file", move |phone, _| {
            let mut paper = crate::page::Paper::new("file", name.clone());
            let seen = phone.desk.seen(&file);
            match seen {
                None => paper.waits(),
                Some(Some(seen)) if picture => {
                    if let Some(bytes) = &seen.picture {
                        phone.keep_picture(&format!("{id}:whole"), bytes);
                        paper.picture(&format!("{id}:whole"), &name);
                    }
                }
                Some(Some(seen)) => {
                    if let Some(text) = &seen.text {
                        paper.piece(crate::words::code_piece(&name, text));
                    }
                }
                Some(None) => {
                    paper.words(tr!("This file is not here any more"));
                }
            }
            Some(paper)
        });
    }

    /// The bytes of a picture, for the screen to fetch.
    pub(crate) fn keep_picture(&self, id: &str, bytes: &Arc<Vec<u8>>) {
        if let Ok(mut all) = self.pictures.lock() {
            all.entry(id.to_owned()).or_insert_with(|| bytes.clone());
        }
    }
}

/// The picture of what an approval is about.
pub const fn mark(kind: Kind) -> &'static str {
    match kind {
        Kind::Command => "terminal",
        Kind::Files => "file-diff",
        Kind::Web => "globe",
        Kind::Computer => "pointer",
        Kind::Server => "plug",
        Kind::Code => "code",
        Kind::App | Kind::Other => "shield-check",
    }
}
