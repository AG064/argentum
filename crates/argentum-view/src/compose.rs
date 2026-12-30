// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! What is written in the message box, for each chat: text, files and a skill.
//!
//! Text that was not sent is kept over a restart. Files stay in memory only.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use crate::say;
use argentum_domain::{
    attachments::{
        check_limits, refusal_for, strip_attachment_note, AttachmentKind, AttachmentMeta,
        FileAttachment, MAX_ATTACHMENTS, MAX_PICTURES,
    },
    drafts::ComposerDrafts,
    MessageId, SessionId,
};

/// Shorter text is typed again faster than it is looked for.
const WORTH_KEEPING: usize = 12;

/// Stands for the text of a message that is only files.
const ONLY_ONE: &str = "Look at the attached file.";
const ONLY_FILES: &str = "Look at the attached files.";

/// Whether a text was not written by anybody.
pub fn stands_for_files(text: &str) -> bool {
    matches!(text, ONLY_ONE | ONLY_FILES)
}

/// What a file looks like when it is opened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// A small copy of the picture, for a row of files.
    pub small: Option<Arc<Vec<u8>>>,
    pub picture: Option<Arc<Vec<u8>>>,
    pub text: Option<Arc<str>>,
}

/// A file before it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Raw {
    File(PathBuf),
    /// A copy that was made only to be read here. It goes after that, with its folder.
    Copy(PathBuf),
    /// A picture that was copied somewhere, as it is stored in a file.
    Picture(Arc<Vec<u8>>),
}

impl Raw {
    pub fn name(&self) -> String {
        match self {
            Self::File(path) | Self::Copy(path) => path
                .file_name()
                .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned()),
            Self::Picture(_) => "picture.png".into(),
        }
    }
}

/// A file that was read and can go with a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub meta: AttachmentMeta,
    pub file: FileAttachment,
    pub seen: Seen,
}

/// Where a file of a message is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Here(Arc<Loaded>),
    /// Stored with a message, at its place among the files.
    Stored(MessageId, u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attached {
    pub meta: AttachmentMeta,
    pub place: Place,
}

/// "Rust, 4.2 KB", "PDF, 3 pages": what a file is, beside its name.
pub fn about(meta: &AttachmentMeta) -> String {
    let size = say::own_point(argentum_domain::attachments::size_label(meta.size));
    match meta.kind {
        AttachmentKind::Pdf if meta.pages > 0 => {
            count!(
                meta.pages,
                "PDF, {n} page, {size}",
                "PDF, {n} pages, {size}",
                size
            )
        }
        AttachmentKind::Pdf => tr!("PDF, {size}", size),
        AttachmentKind::Text if !meta.language.is_empty() && meta.language != "Text" => {
            format!("{}, {size}", meta.language)
        }
        _ => size,
    }
}

/// All that is sent at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub files: Vec<Attached>,
    pub skill: Option<String>,
}

impl Message {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.files.is_empty()
    }

    /// Whether it is more than text, which a run that works cannot take.
    pub fn is_rich(&self) -> bool {
        !self.files.is_empty() || self.skill.is_some()
    }
}

impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self {
            text: text.trim().to_owned(),
            ..Self::default()
        }
    }
}

impl From<&String> for Message {
    fn from(text: &String) -> Self {
        text.as_str().into()
    }
}

const SKILL: &str = "\n\n[skill: ";

/// The text as it is stored. The name of the skill stays with it, for whoever reads the
/// chat later.
pub fn with_skill(text: &str, skill: Option<&str>) -> String {
    match skill {
        Some(skill) => format!("{text}{SKILL}{skill}]"),
        None => text.to_owned(),
    }
}

/// The text a person wrote and the skill they chose, out of what is stored.
pub fn parts(stored: &str) -> (&str, Option<&str>) {
    let text = strip_attachment_note(stored);
    let Some(at) = text.rfind(SKILL) else {
        return (text, None);
    };
    match text[at + SKILL.len()..].strip_suffix(']') {
        Some(name) if !name.is_empty() && !name.contains(['\n', ']', '[']) => {
            (&text[..at], Some(name))
        }
        _ => (text, None),
    }
}

/// A file in the message box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub id: u64,
    pub name: String,
    /// Nothing while it is read.
    pub loaded: Option<Attached>,
}

#[derive(Clone, Debug, Default)]
struct Draft {
    text: String,
    /// The longest text since the box was empty, to bring it back once it is cleared.
    longest: String,
    files: Vec<File>,
    skill: Option<String>,
    trouble: Option<String>,
}

/// What was written before a sent message came back to be changed.
struct Aside {
    chat: Option<SessionId>,
    draft: Draft,
    /// The message as it was sent. Nothing when it never was.
    came: Option<String>,
}

#[derive(Default)]
pub struct Compose {
    /// The chat on screen, or nothing for one that is not made yet.
    at: Option<SessionId>,
    drafts: HashMap<Option<SessionId>, Draft>,
    kept: ComposerDrafts,
    /// The chat the runtime has ready for the next first message.
    unused: Option<SessionId>,
    /// There is something to store.
    stale: bool,
    /// The field shows the text of another chat.
    turned: bool,
    files: u64,
    /// The chat something is dictated for now.
    spoken: Option<Option<SessionId>>,
    aside: Option<Aside>,
}

impl Compose {
    fn draft(&self) -> Option<&Draft> {
        self.drafts.get(&self.at)
    }

    fn change(&mut self) -> &mut Draft {
        self.stale = true;
        self.drafts.entry(self.at).or_default()
    }

    pub fn at(&self) -> Option<SessionId> {
        self.at
    }

    pub fn text(&self) -> &str {
        self.draft().map_or("", |draft| &draft.text)
    }

    pub fn files(&self) -> &[File] {
        self.draft().map_or(&[], |draft| &draft.files)
    }

    pub fn skill(&self) -> Option<&str> {
        self.draft()?.skill.as_deref()
    }

    /// Why a file was left out.
    pub fn trouble(&self) -> Option<&str> {
        self.draft()?.trouble.as_deref()
    }

    pub fn close_trouble(&mut self) {
        self.change().trouble = None;
    }

    pub fn is_reading(&self) -> bool {
        self.files().iter().any(|file| file.loaded.is_none())
    }

    pub fn has_pictures(&self) -> bool {
        self.files().iter().any(|file| {
            file.loaded
                .as_ref()
                .is_some_and(|file| file.meta.kind == AttachmentKind::Image)
        })
    }

    /// Whether there is something to send.
    pub fn is_ready(&self) -> bool {
        !self.is_reading() && (!self.text().trim().is_empty() || !self.files().is_empty())
    }

    /// What the field says now.
    pub fn write(&mut self, text: &str) {
        if self.text() == text {
            return;
        }
        let draft = self.change();
        text.clone_into(&mut draft.text);
        if text.trim().is_empty() {
            let longest = std::mem::take(&mut draft.longest);
            self.remember(&longest);
        } else if text.len() >= draft.longest.len() {
            text.clone_into(&mut draft.longest);
        }
    }

    fn remember(&mut self, text: &str) {
        if text.trim().len() >= WORTH_KEEPING {
            self.kept.remember_cleared(text);
        }
    }

    /// Puts text in the box itself, so the field has to show it.
    fn put(&mut self, text: String) {
        let draft = self.change();
        draft.longest.clone_from(&text);
        draft.text = text;
        self.turned = true;
    }

    /// What is dictated from now on belongs to this chat.
    pub fn listen(&mut self) {
        self.spoken = Some(self.at);
    }

    /// Adds spoken words to their chat, which may not be on screen any more.
    pub fn add_words(&mut self, words: &str) {
        let chat = self.spoken.take().unwrap_or(self.at);
        let draft = self.drafts.entry(chat).or_default();
        let between = if draft.text.is_empty() || draft.text.ends_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        draft.text = format!("{}{between}{words}", draft.text);
        draft.longest.clone_from(&draft.text);
        self.stale = true;
        self.turned |= chat == self.at;
    }

    pub fn choose_skill(&mut self, skill: Option<String>) {
        self.change().skill = skill;
    }

    /// Takes the names of files that are read now, and gives each a number.
    pub fn add_files(&mut self, names: Vec<String>) -> Vec<u64> {
        let room = MAX_ATTACHMENTS.saturating_sub(self.files().len());
        let over = names.len() > room;
        let first = self.files;
        let files: Vec<File> = names
            .into_iter()
            .take(room)
            .zip(first..)
            .map(|(name, id)| File {
                id,
                name,
                loaded: None,
            })
            .collect();
        let ids: Vec<u64> = files.iter().map(|file| file.id).collect();
        self.files += ids.len() as u64;
        let draft = self.change();
        draft.files.extend(files);
        draft.trouble = over.then(|| {
            tr!(
                "A message takes {MAX_ATTACHMENTS} files. The rest was left out",
                MAX_ATTACHMENTS
            )
        });
        ids
    }

    /// Takes a file that was read, or why it was not.
    pub fn read(&mut self, id: u64, read: Result<Arc<Loaded>, String>) {
        let has = |draft: &&mut Draft| draft.files.iter().any(|file| file.id == id);
        // It was taken out, or its chat was closed.
        let aside = self.aside.iter_mut().map(|aside| &mut aside.draft);
        let Some(draft) = self.drafts.values_mut().chain(aside).find(has) else {
            return;
        };
        let read = read.and_then(|loaded| match refusal_for(&loaded.meta) {
            Some(why) => Err(why),
            None => Ok(loaded),
        });
        let read = read.and_then(|loaded| {
            let mut sizes: Vec<u64> = draft
                .files
                .iter()
                .filter_map(|file| Some(file.loaded.as_ref()?.meta.size))
                .collect();
            sizes.push(loaded.meta.size);
            let is_picture = |meta: &AttachmentMeta| meta.kind == AttachmentKind::Image;
            let pictures = draft.files.iter().filter_map(|file| file.loaded.as_ref());
            let pictures = pictures.filter(|file| is_picture(&file.meta)).count();
            if is_picture(&loaded.meta) && pictures >= MAX_PICTURES {
                return Err(tr!("A message takes {MAX_PICTURES} pictures", MAX_PICTURES));
            }
            check_limits(&sizes).map(|()| loaded)
        });
        match read {
            Ok(loaded) => {
                for file in draft.files.iter_mut().filter(|file| file.id == id) {
                    file.name.clone_from(&loaded.meta.name);
                    file.loaded = Some(Attached {
                        meta: loaded.meta.clone(),
                        place: Place::Here(loaded.clone()),
                    });
                }
            }
            Err(why) => {
                draft.files.retain(|file| file.id != id);
                draft.trouble = Some(why);
            }
        }
    }

    pub fn remove_file(&mut self, id: u64) {
        self.change().files.retain(|file| file.id != id);
    }

    /// Takes everything out, to send it.
    pub fn take(&mut self) -> Option<Message> {
        if !self.is_ready() {
            return None;
        }
        let draft = std::mem::take(self.change());
        let text = match (draft.text.trim(), draft.files.len()) {
            ("", 1) => ONLY_ONE,
            ("", _) => ONLY_FILES,
            (text, _) => text,
        };
        Some(Message {
            text: text.to_owned(),
            files: draft
                .files
                .into_iter()
                .filter_map(|file| file.loaded)
                .collect(),
            skill: draft.skill,
        })
    }

    /// Puts a message back in the box, to change it. What is written there already stays
    /// among the earlier drafts.
    pub fn give_back(&mut self, message: Message) {
        let written = std::mem::take(&mut self.change().text);
        self.kept.remember_cleared(&written);
        let start = self.files;
        self.files += message.files.len() as u64;
        let draft = self.change();
        draft.skill = message.skill;
        draft.files = message
            .files
            .into_iter()
            .zip(start..)
            .map(|(file, id)| File {
                id,
                name: file.meta.name.clone(),
                loaded: Some(file),
            })
            .collect();
        self.put(message.text);
    }

    /// Puts a sent message in the box to change it, and what was there aside.
    pub fn set_aside(&mut self, message: Message, was_sent: bool) {
        self.take_up();
        self.aside = Some(Aside {
            chat: self.at,
            draft: std::mem::take(self.change()),
            came: was_sent.then(|| message.text.clone()),
        });
        self.give_back(message);
    }

    /// Puts back what was there before a sent message came. Words that were changed in
    /// it are an earlier draft.
    pub fn take_up(&mut self) {
        let Some(Aside { chat, draft, came }) = self.aside.take() else {
            return;
        };
        let changed = self.drafts.insert(chat, draft);
        // The text of the message as it was sent is in the chat anyway.
        if let Some(draft) = changed.filter(|draft| came.as_ref() != Some(&draft.text)) {
            self.remember(&draft.text);
        }
        self.stale = true;
        self.turned |= chat == self.at;
    }

    /// Keeps text that has no place any more.
    pub fn keep(&mut self, text: &str) {
        self.remember(text);
        self.stale = true;
    }

    /// Text that was cleared without being sent, newest first.
    pub fn earlier(&self) -> &[String] {
        &self.kept.recent
    }

    pub fn use_earlier(&mut self, ix: usize) {
        if ix >= self.kept.recent.len() {
            return;
        }
        let text = self.kept.recent.remove(ix);
        let written = self.text().to_owned();
        self.kept.remember_cleared(&written);
        self.put(text);
    }

    // Which chat it is.

    /// Another chat is on screen.
    pub fn go(&mut self, chat: Option<SessionId>) {
        if self.at != chat {
            self.at = chat;
            self.bring_in(chat);
            self.turned = true;
        }
    }

    /// The chat on screen was made with its first message.
    pub fn made(&mut self, chat: SessionId) {
        if self.at.is_none() {
            self.at = Some(chat);
            if self.spoken == Some(None) {
                self.spoken = Some(Some(chat));
            }
            if let Some(draft) = self.drafts.remove(&None) {
                self.drafts.insert(Some(chat), draft);
            }
            self.stale = true;
        }
    }

    /// The chat that the next first message goes to. Its draft is the one of the empty
    /// window.
    pub fn set_unused(&mut self, chat: Option<SessionId>) {
        self.unused = chat;
        self.bring_in(None);
    }

    /// What was stored when Argentum was closed. Anything written since stays.
    pub fn load(&mut self, drafts: &ComposerDrafts) {
        self.kept = drafts.clone();
        self.bring_in(None);
        self.bring_in(self.at);
    }

    fn bring_in(&mut self, place: Option<SessionId>) {
        let Some(chat) = place.or(self.unused) else {
            return;
        };
        let Some(text) = self.kept.take_for_session(chat) else {
            return;
        };
        let draft = self.drafts.entry(place).or_default();
        if draft.text.is_empty() {
            draft.longest.clone_from(&text);
            draft.text = text;
            self.turned |= self.at == place;
        }
    }

    /// The field has to show the text once more.
    pub fn turn(&mut self) {
        self.turned = true;
    }

    /// The text the field has to show, once, after it changed here.
    pub fn turned(&mut self) -> Option<String> {
        std::mem::take(&mut self.turned).then(|| self.text().to_owned())
    }

    /// What has to be stored, once.
    pub fn unsaved(&mut self) -> Option<ComposerDrafts> {
        if !std::mem::take(&mut self.stale) {
            return None;
        }
        let mut all = self.kept.clone();
        let aside = self.aside.as_ref();
        for (place, draft) in &self.drafts {
            let aside = aside.filter(|aside| aside.chat == *place);
            let mut text = &draft.text;
            if let Some(aside) = aside {
                if aside.came.as_ref() != Some(text) {
                    all.remember_cleared(text);
                }
                text = &aside.draft.text;
            }
            match place.or(self.unused) {
                Some(chat) => all.keep_for_session(chat, text),
                None => all.remember_cleared(text),
            }
        }
        Some(all)
    }
}

#[cfg(test)]
mod tests {
    use argentum_domain::attachments::describe;
    use uuid::Uuid;

    use super::*;

    pub fn loaded(name: &str, bytes: &[u8]) -> Arc<Loaded> {
        let meta = describe(name, bytes, None, None);
        Arc::new(Loaded {
            seen: Seen::default(),
            file: FileAttachment {
                name: meta.name.clone(),
                data_base64: String::new(),
                pdf_text: None,
                pdf_pages: None,
            },
            meta,
        })
    }

    #[test]
    fn every_chat_keeps_what_was_written_in_it() {
        let mut compose = Compose::default();
        let chat = Uuid::new_v4();
        compose.write("Add a test for");
        compose.go(Some(chat));
        assert_eq!(compose.turned().as_deref(), Some(""));
        compose.write("Fix the export");
        compose.go(None);
        assert_eq!(compose.turned().as_deref(), Some("Add a test for"));
        assert_eq!(compose.turned(), None);
        compose.go(Some(chat));
        assert_eq!(compose.text(), "Fix the export");
    }

    #[test]
    fn a_new_chat_keeps_what_is_written_while_it_is_made() {
        let mut compose = Compose::default();
        compose.write("First");
        assert_eq!(compose.take().map(|one| one.text).as_deref(), Some("First"));
        compose.write("And then");
        let chat = Uuid::new_v4();
        compose.made(chat);
        assert_eq!(compose.text(), "And then");
        assert_eq!(compose.turned(), None);
        compose.go(None);
        assert_eq!(compose.text(), "");
    }

    #[test]
    fn unsent_text_comes_back_after_a_restart() {
        let (chat, unused) = (Uuid::new_v4(), Uuid::new_v4());
        let mut compose = Compose::default();
        compose.set_unused(Some(unused));
        compose.write("For a new chat");
        compose.go(Some(chat));
        compose.write("For this chat");
        let stored = compose.unsaved().unwrap();
        assert_eq!(compose.unsaved(), None);

        let mut again = Compose::default();
        again.load(&stored);
        // The list of chats may come after the drafts.
        again.set_unused(Some(unused));
        assert_eq!(again.turned().as_deref(), Some("For a new chat"));
        again.go(Some(chat));
        assert_eq!(again.text(), "For this chat");
        again.take();
        assert!(!again.unsaved().unwrap().sessions.contains_key(&chat));

        // What was typed before the drafts came is not replaced.
        let mut early = Compose::default();
        early.set_unused(Some(unused));
        early.write("Typed already");
        early.load(&stored);
        assert_eq!(early.text(), "Typed already");
    }

    #[test]
    fn text_without_a_chat_to_keep_it_in_is_an_earlier_draft() {
        let mut compose = Compose::default();
        compose.write("Compare the two parsers");
        assert_eq!(
            compose.unsaved().unwrap().recent,
            ["Compare the two parsers"]
        );
        // It is not among them while it is still in the box.
        assert!(compose.earlier().is_empty());
    }

    #[test]
    fn cleared_text_can_be_brought_back() {
        let mut compose = Compose::default();
        for text in ["Compare the two parsers", "Compare", "C", ""] {
            compose.write(text);
        }
        assert_eq!(compose.earlier(), ["Compare the two parsers"]);
        compose.write("ok");
        compose.write("");
        assert_eq!(compose.earlier().len(), 1);
        compose.write("Something else entirely");
        compose.use_earlier(0);
        assert_eq!(compose.turned().as_deref(), Some("Compare the two parsers"));
        assert_eq!(compose.earlier(), ["Something else entirely"]);
        // What is sent is no draft.
        compose.take();
        assert_eq!(compose.earlier().len(), 1);
    }

    #[test]
    fn a_sent_message_is_changed_beside_what_was_being_written() {
        let chat = Uuid::new_v4();
        let mut compose = Compose::default();
        compose.go(Some(chat));
        compose.write("And then the export");
        let file = compose.add_files(vec!["notes.md".into()])[0];
        compose.turned();
        compose.set_aside(Message::from("Import is slow"), true);
        assert_eq!(compose.turned().as_deref(), Some("Import is slow"));
        assert!(compose.files().is_empty());
        // A file that is still read belongs to the other text.
        compose.read(file, Ok(loaded("notes.md", b"text")));
        compose.write("The import takes a minute");
        let stored = compose.unsaved().unwrap();
        assert_eq!(stored.sessions[&chat], "And then the export");
        assert_eq!(stored.recent, ["The import takes a minute"]);

        // It is sent.
        assert!(compose.take().is_some());
        compose.take_up();
        assert_eq!(compose.turned().as_deref(), Some("And then the export"));
        assert!(compose.files()[0].loaded.is_some());
        assert!(compose.earlier().is_empty());

        // It is not sent after all. What was changed in it can be found again.
        compose.set_aside(Message::from("Import is slow"), true);
        compose.take_up();
        assert!(compose.earlier().is_empty());
        compose.set_aside(Message::from("Import is slow"), true);
        compose.write("Import is slow today");
        compose.take_up();
        assert_eq!(compose.earlier(), ["Import is slow today"]);
        assert_eq!(compose.text(), "And then the export");
    }

    #[test]
    fn files_are_read_before_they_are_sent() {
        let mut compose = Compose::default();
        let ids = compose.add_files(vec!["main.rs".into(), "photo.zip".into()]);
        assert!(compose.is_reading() && !compose.is_ready());
        assert_eq!(compose.take(), None);
        compose.read(ids[0], Ok(loaded("main.rs", b"fn main() {}")));
        compose.read(ids[1], Ok(loaded("photo.zip", &[0x50, 0x4b, 3, 4, 0, 0])));
        assert_eq!(compose.files().len(), 1);
        assert!(compose.trouble().unwrap().contains("photo.zip"));
        let message = compose.take().unwrap();
        assert_eq!(message.text, ONLY_ONE);
        assert_eq!(message.files[0].meta.name, "main.rs");
        assert!(compose.files().is_empty() && compose.trouble().is_none());
    }

    #[test]
    fn a_message_takes_no_more_files_than_the_runtime_does() {
        let mut compose = Compose::default();
        let ids = compose.add_files((0..11).map(|n| format!("{n}.txt")).collect());
        assert_eq!(ids.len(), MAX_ATTACHMENTS);
        assert!(compose.trouble().is_some());
        let big = vec![b'x'; 200 * 1024];
        for id in ids {
            compose.read(id, Ok(loaded("a.txt", &big)));
        }
        assert_eq!(compose.files().len(), MAX_ATTACHMENTS);
        assert!(compose.add_files(vec!["more.txt".into()]).is_empty());
    }

    #[test]
    fn a_file_stays_with_the_chat_it_was_picked_for() {
        let mut compose = Compose::default();
        let ids = compose.add_files(vec!["a.txt".into()]);
        compose.go(Some(Uuid::new_v4()));
        compose.read(ids[0], Ok(loaded("a.txt", b"x")));
        assert!(compose.files().is_empty());
        compose.go(None);
        assert!(compose.files()[0].loaded.is_some());
        // One that was taken out meanwhile does not come back.
        compose.remove_file(ids[0]);
        compose.read(ids[0], Ok(loaded("a.txt", b"x")));
        assert!(compose.files().is_empty());
    }

    #[test]
    fn spoken_words_go_to_their_chat() {
        let mut compose = Compose::default();
        let chat = Uuid::new_v4();
        compose.write("Fix it.");
        compose.listen();
        compose.go(Some(chat));
        compose.turned();
        compose.add_words("Then test.");
        assert_eq!(compose.turned(), None);
        compose.add_words("Here.");
        assert_eq!(compose.turned().as_deref(), Some("Here."));
        compose.go(None);
        assert_eq!(compose.text(), "Fix it. Then test.");
        compose.write("Line.\n");
        compose.add_words("Next.");
        assert_eq!(compose.text(), "Line.\nNext.");
        // A chat that is made meanwhile takes them along.
        compose.listen();
        compose.made(Uuid::new_v4());
        compose.write("");
        compose.add_words("Over here.");
        assert_eq!(compose.text(), "Over here.");
    }

    #[test]
    fn the_name_of_a_skill_stays_with_the_message() {
        let stored = with_skill("Build the page", Some("frontend-design"));
        assert_eq!(parts(&stored), ("Build the page", Some("frontend-design")));
        let both = format!("{stored}\n\n[attached files: a.png, b.png]");
        assert_eq!(parts(&both), ("Build the page", Some("frontend-design")));
        assert_eq!(parts("Plain"), ("Plain", None));
        let quoted = "See\n\n[skill: a]\nand more";
        assert_eq!(parts(quoted), (quoted, None));
        assert_eq!(with_skill("Plain", None), "Plain");
    }
}
