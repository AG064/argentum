// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Web pages as text, beside the chat. A page is loaded by a click of the person and by
//! nothing else, and no part of it reaches a model until the person quotes it.

use std::sync::Arc;

use argentum_domain::{AppCommand, BrowserBlock, BrowserBlockKind, BrowserPage, BrowserPageState};

use super::{Desk, Order};
use crate::say::of_core;
use crate::turn::{Change, Key, Outcome, Turn};

/// The module it belongs to.
pub const READER: &str = "browser.reader";
/// How many pages stay at hand for going back.
const KEPT: usize = 20;
/// How much of a page is one row of the list, so that a long one is drawn in parts.
const PART: usize = 1_500;

/// What was there to read at an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub address: String,
    pub title: String,
    /// Why there is no page.
    pub trouble: Option<String>,
    parts: Vec<Arc<Turn>>,
}

impl Sheet {
    fn new(page: &BrowserPage) -> Self {
        let trouble = (page.state != BrowserPageState::Ready).then(|| of_core(&page.message));
        let title = page.title.trim().to_owned();
        let mut parts = parts(page);
        if trouble.is_none() && parts.is_empty() {
            parts.push(part(tr!("This page has no text.")));
        }
        Self {
            address: page.url.clone(),
            title,
            trouble,
            parts,
        }
    }

    pub fn parts(&self) -> &[Arc<Turn>] {
        &self.parts
    }
}

/// Where a page that is on its way goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum To {
    Next,
    Same,
}

#[derive(Debug, Default)]
pub struct Reader {
    sheets: Vec<Arc<Sheet>>,
    at: usize,
    asked: Option<(String, To)>,
    /// Another page is to be drawn.
    fresh: bool,
}

impl Reader {
    pub fn sheet(&self) -> Option<&Arc<Sheet>> {
        self.sheets.get(self.at)
    }

    pub fn loads(&self) -> bool {
        self.asked.is_some()
    }

    /// The address of the page that is there or on its way.
    pub fn address(&self) -> &str {
        match (&self.asked, self.sheet()) {
            (Some((address, _)), _) => address,
            (None, Some(sheet)) => &sheet.address,
            (None, None) => "",
        }
    }

    pub fn can_go(&self, back: bool) -> bool {
        if back {
            self.at > 0
        } else {
            self.at + 1 < self.sheets.len()
        }
    }

    /// Whether another page is to be drawn, once.
    pub fn take_fresh(&mut self) -> bool {
        std::mem::take(&mut self.fresh)
    }

    fn take(&mut self, page: &BrowserPage) {
        // A page that nobody waits for any more is dropped.
        let Some((_, to)) = self.asked.take_if(|(address, _)| *address == page.asked) else {
            return;
        };
        let sheet = Arc::new(Sheet::new(page));
        // One that did not load makes room for the next try.
        let replaces = to == To::Same || self.sheet().is_some_and(|sheet| sheet.trouble.is_some());
        if replaces && self.at < self.sheets.len() {
            self.sheets[self.at] = sheet;
        } else {
            self.sheets.truncate(self.at + 1);
            self.sheets.push(sheet);
            let more = self.sheets.len().saturating_sub(KEPT);
            self.sheets.drain(..more);
            self.at = self.sheets.len() - 1;
        }
        self.fresh = true;
    }
}

impl Desk {
    pub fn reader(&self) -> &Reader {
        &self.reader
    }

    pub fn reader_mut(&mut self) -> &mut Reader {
        &mut self.reader
    }

    /// Loads the page of an address or a link.
    pub fn read_page(&mut self, address: &str) {
        self.ask_page(address, To::Next);
    }

    pub fn read_page_again(&mut self) {
        let address = self.reader.address().to_owned();
        self.ask_page(&address, To::Same);
    }

    fn ask_page(&mut self, address: &str, to: To) {
        let address = address.trim();
        if address.is_empty() || !self.ready {
            return;
        }
        let url = address.to_owned();
        self.reader.asked = Some((url.clone(), to));
        self.out
            .push(Order::App(AppCommand::BrowserNavigate { url }));
        self.dirty.head = true;
    }

    /// Goes to the page before or after this one. It is still at hand, so nothing is
    /// loaded.
    pub fn turn_page(&mut self, back: bool) {
        if self.reader.can_go(back) {
            self.reader.at = if back {
                self.reader.at - 1
            } else {
                self.reader.at + 1
            };
            self.reader.asked = None;
            self.reader.fresh = true;
            self.dirty.head = true;
        }
    }

    /// Waits for no page any more.
    pub fn stop_page(&mut self) {
        self.reader.asked = None;
        self.dirty.head = true;
    }

    pub(super) fn take_page(&mut self, page: &BrowserPage) {
        self.reader.take(page);
        self.dirty.head = true;
    }

    /// The runtime did not take the request.
    pub(super) fn page_not_taken(&mut self, url: &str, why: &str) {
        self.take_page(&BrowserPage {
            state: BrowserPageState::Failed,
            message: super::problem(why).text,
            url: url.to_owned(),
            asked: url.to_owned(),
            title: String::new(),
            blocks: Vec::new(),
            truncated: false,
        });
    }
}

/// Text that is drawn as a part of an answer is.
fn part(text: &str) -> Arc<Turn> {
    let mut turn = Turn::new(String::new());
    turn.apply(Change::Say(Key::new("page"), text.to_owned()));
    turn.apply(Change::Ended(Outcome::Done, 0));
    Arc::new(turn)
}

fn parts(page: &BrowserPage) -> Vec<Arc<Turn>> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut before = None;
    // The page has a name even where its text does not begin with one.
    let first = page.blocks.iter().find(|block| !block.text.is_empty());
    let named = first.is_some_and(|block| block.kind == BrowserBlockKind::Heading1);
    if !named && !page.blocks.is_empty() && !page.title.trim().is_empty() {
        text = format!("# {}", literal(page.title.trim()));
        before = Some(BrowserBlockKind::Heading1);
    }
    for block in &page.blocks {
        // A list stays in one part, so its lines keep their distance.
        let same_list =
            block.kind == BrowserBlockKind::ListItem && before == Some(BrowserBlockKind::ListItem);
        if text.len() > PART && !same_list {
            parts.push(part(&std::mem::take(&mut text)));
        }
        if !text.is_empty() {
            text.push_str(if same_list { "\n" } else { "\n\n" });
        }
        text.push_str(&source(block));
        before = Some(block.kind);
    }
    if page.truncated {
        text.push_str("\n\n---\n\n");
        text.push_str(tr!(
            "The page goes on. Open it in the browser to read the rest."
        ));
    }
    if !text.is_empty() {
        parts.push(part(&text));
    }
    parts
}

/// A block as Markdown.
fn source(block: &BrowserBlock) -> String {
    // A line of its own would begin something else.
    let line = || block.markdown.replace('\n', " ");
    match block.kind {
        BrowserBlockKind::Heading1 => format!("# {}", line()),
        BrowserBlockKind::Heading2 => format!("## {}", line()),
        BrowserBlockKind::Heading3 => format!("### {}", line()),
        BrowserBlockKind::Paragraph => start(&line()),
        BrowserBlockKind::ListItem => format!("- {}", start(&line())),
        BrowserBlockKind::Quote => format!("> {}", start(&line())),
        BrowserBlockKind::Rule => "---".to_owned(),
        BrowserBlockKind::Code => {
            let mut fence = "```".to_owned();
            while block.markdown.contains(&fence) {
                fence.push('`');
            }
            format!("{fence}\n{}\n{fence}", block.markdown)
        }
    }
}

/// Text at the start of a line that Markdown would take for a list or a line.
fn start(text: &str) -> String {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    match text.as_bytes().get(digits) {
        Some(b'.') if digits > 0 => format!("{}\\{}", &text[..digits], &text[digits..]),
        Some(b'-' | b'+' | b'=') if digits == 0 => format!("\\{text}"),
        _ => text.to_owned(),
    }
}

fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for letter in text.chars() {
        if letter.is_ascii_punctuation() {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}

#[cfg(test)]
mod tests;
