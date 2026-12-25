// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Turns Markdown into blocks. Text comes from models and web pages, so it is
//! untrusted: raw HTML stays literal and links keep only http and https targets.

use std::ops::Range;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// More blocks than this in one message are cut, so a hostile reply cannot stall
/// the window.
pub const MAX_BLOCKS: usize = 1500;
pub const MAX_COLUMNS: usize = 24;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub range: Range<usize>,
    pub marks: Marks,
    pub link: Option<String>,
}

/// Plain text with the parts of it that look different.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rich {
    pub text: String,
    pub spans: Vec<Span>,
}

impl Rich {
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            spans: Vec::new(),
        }
    }

    fn push(&mut self, text: &str, marks: Marks, link: Option<&str>) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if marks == Marks::default() && link.is_none() {
            return;
        }
        if let Some(last) = self.spans.last_mut() {
            if last.range.end == start && last.marks == marks && last.link.as_deref() == link {
                last.range.end = self.text.len();
                return;
            }
        }
        self.spans.push(Span {
            range: start..self.text.len(),
            marks,
            link: link.map(str::to_owned),
        });
    }

    fn trim_end(&mut self) {
        let len = self.text.trim_end().len();
        self.text.truncate(len);
        self.spans.retain_mut(|span| {
            span.range.end = span.range.end.min(len);
            span.range.start < span.range.end
        });
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(Rich),
    Heading(u8, Rich),
    Code {
        lang: String,
        text: String,
    },
    /// `marker` is empty for a bullet, and the number with its dot otherwise.
    /// `task` holds the state of a check box.
    Item {
        depth: u8,
        marker: String,
        task: Option<bool>,
        text: Rich,
    },
    Quote(Rich),
    Table {
        align: Vec<Align>,
        head: Vec<Rich>,
        rows: Vec<Vec<Rich>>,
    },
    Rule,
}

impl Block {
    /// Every text of the block that can be selected, in reading order. The place in
    /// this list is the text's address, so the window and copying always agree.
    pub fn texts(&self) -> Vec<&str> {
        match self {
            Self::Text(text) | Self::Heading(_, text) | Self::Quote(text) => vec![&text.text],
            Self::Item { text, .. } => vec![&text.text],
            Self::Code { text, .. } => vec![text],
            Self::Table { head, rows, .. } => head
                .iter()
                .chain(rows.iter().flatten())
                .map(|cell| cell.text.as_str())
                .collect(),
            Self::Rule => Vec::new(),
        }
    }

    /// Columns of a table, so copied cells keep their rows.
    pub fn columns(&self) -> usize {
        match self {
            Self::Table { head, .. } => head.len().max(1),
            _ => 1,
        }
    }
}

fn safe_link(target: &str) -> Option<String> {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        .then(|| target.chars().filter(|c| !c.is_control()).collect())
}

fn level(level: HeadingLevel) -> u8 {
    level as u8
}

struct Item {
    marker: String,
    task: Option<bool>,
    written: bool,
}

/// Alignment, head and rows of a table that is being read.
type Table = (Vec<Align>, Vec<Rich>, Vec<Vec<Rich>>);

/// Splits Markdown into blocks.
pub fn blocks(source: &str) -> Vec<Block> {
    // The first letter of a table row that is still arriving. Alone it is not a row,
    // so it would end the table for a moment.
    let source = match source.rsplit_once('\n') {
        Some((before, "|" | "| ")) => before,
        _ => source,
    };
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out: Vec<Block> = Vec::new();
    let mut text = Rich::default();
    let mut marks = Marks::default();
    let mut link: Option<String> = None;
    let mut code: Option<(String, String)> = None;
    let mut heading: Option<u8> = None;
    let mut lists: Vec<Option<u64>> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    let mut quotes = 0usize;
    let mut table: Option<Table> = None;
    let mut row: Vec<Rich> = Vec::new();

    fn flush(
        out: &mut Vec<Block>,
        text: &mut Rich,
        heading: Option<u8>,
        items: &mut [Item],
        quotes: usize,
    ) {
        text.trim_end();
        let text = std::mem::take(text);
        let depth = items.len().saturating_sub(1).min(8) as u8;
        if let Some(item) = items.last_mut() {
            if text.text.is_empty() && item.written {
                return;
            }
            // A second paragraph of the same item keeps its place without a marker.
            let first = !std::mem::replace(&mut item.written, true);
            out.push(Block::Item {
                depth,
                marker: if first {
                    item.marker.clone()
                } else {
                    " ".into()
                },
                task: item.task.filter(|_| first),
                text,
            });
        } else if text.text.is_empty() {
        } else if let Some(level) = heading {
            out.push(Block::Heading(level, text));
        } else if quotes > 0 {
            out.push(Block::Quote(text));
        } else {
            out.push(Block::Text(text));
        }
    }

    for event in Parser::new_ext(source, options) {
        if out.len() >= MAX_BLOCKS {
            break;
        }
        match event {
            Event::Start(tag) => match tag {
                Tag::Heading { level: found, .. } => heading = Some(level(found)),
                Tag::BlockQuote(_) => quotes += 1,
                Tag::CodeBlock(kind) => {
                    if !text.text.is_empty() {
                        flush(&mut out, &mut text, None, &mut items, quotes);
                    }
                    let lang = match kind {
                        CodeBlockKind::Fenced(info) => info
                            .split([' ', ',', '{'])
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(24)
                            .collect(),
                        CodeBlockKind::Indented => String::new(),
                    };
                    code = Some((lang, String::new()));
                }
                Tag::List(start) => {
                    if !text.text.is_empty() {
                        flush(&mut out, &mut text, None, &mut items, quotes);
                    }
                    lists.push(start);
                }
                Tag::Item => {
                    let marker = match lists.last_mut() {
                        Some(Some(number)) => {
                            let marker = format!("{number}.");
                            *number += 1;
                            marker
                        }
                        _ => String::new(),
                    };
                    items.push(Item {
                        marker,
                        task: None,
                        written: false,
                    });
                }
                Tag::Emphasis => marks.italic = true,
                Tag::Strong => marks.bold = true,
                Tag::Strikethrough => marks.strike = true,
                Tag::Link { dest_url, .. } => link = safe_link(&dest_url),
                Tag::Image { .. } => {}
                Tag::Table(columns) => {
                    let align = columns
                        .iter()
                        .take(MAX_COLUMNS)
                        .map(|column| match column {
                            Alignment::Center => Align::Center,
                            Alignment::Right => Align::End,
                            _ => Align::Start,
                        })
                        .collect();
                    table = Some((align, Vec::new(), Vec::new()));
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => flush(&mut out, &mut text, heading, &mut items, quotes),
                TagEnd::Heading(_) => {
                    flush(&mut out, &mut text, heading, &mut items, quotes);
                    heading = None;
                }
                TagEnd::BlockQuote(_) => quotes = quotes.saturating_sub(1),
                TagEnd::CodeBlock => {
                    if let Some((lang, mut body)) = code.take() {
                        if body.ends_with('\n') {
                            body.pop();
                        }
                        out.push(Block::Code { lang, text: body });
                    }
                }
                TagEnd::List(_) => {
                    lists.pop();
                }
                TagEnd::Item => {
                    if !text.text.is_empty() || items.last().is_some_and(|item| !item.written) {
                        flush(&mut out, &mut text, None, &mut items, quotes);
                    }
                    items.pop();
                }
                TagEnd::Emphasis => marks.italic = false,
                TagEnd::Strong => marks.bold = false,
                TagEnd::Strikethrough => marks.strike = false,
                TagEnd::Link => link = None,
                TagEnd::TableCell => {
                    text.trim_end();
                    let cell = std::mem::take(&mut text);
                    if row.len() < MAX_COLUMNS {
                        row.push(cell);
                    }
                }
                TagEnd::TableHead => {
                    if let Some((_, head, _)) = table.as_mut() {
                        *head = std::mem::take(&mut row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some((_, head, rows)) = table.as_mut() {
                        row.resize(head.len(), Rich::default());
                        rows.push(std::mem::take(&mut row));
                    }
                }
                TagEnd::Table => {
                    if let Some((align, head, rows)) = table.take() {
                        out.push(Block::Table { align, head, rows });
                    }
                }
                _ => {}
            },
            Event::Text(value) => match code.as_mut() {
                Some((_, body)) => body.push_str(&value),
                None => text.push(&value, marks, link.as_deref()),
            },
            Event::Code(value) => text.push(
                &value,
                Marks {
                    code: true,
                    ..marks
                },
                link.as_deref(),
            ),
            Event::Html(value) | Event::InlineHtml(value) => {
                text.push(&value, marks, link.as_deref());
            }
            Event::SoftBreak => text.push(" ", marks, link.as_deref()),
            Event::HardBreak => text.push("\n", marks, link.as_deref()),
            Event::Rule => out.push(Block::Rule),
            Event::TaskListMarker(done) => {
                if let Some(item) = items.last_mut() {
                    item.task = Some(done);
                }
            }
            _ => {}
        }
    }
    // A reply that is still arriving can stop in the middle of anything.
    if let Some((lang, body)) = code {
        out.push(Block::Code { lang, text: body });
    }
    if let Some((align, head, rows)) = table {
        if !head.is_empty() {
            out.push(Block::Table { align, head, rows });
        }
    }
    if !text.text.is_empty() {
        flush(&mut out, &mut text, heading, &mut items, quotes);
    }
    out.truncate(MAX_BLOCKS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rich(block: &Block) -> &Rich {
        match block {
            Block::Text(text) | Block::Quote(text) | Block::Heading(_, text) => text,
            Block::Item { text, .. } => text,
            other => panic!("no text in {other:?}"),
        }
    }

    #[test]
    fn marks_and_links_point_at_their_own_text() {
        let blocks = blocks("Use **bold**, `code` and [the docs](https://docs.rs/x).");
        let text = rich(&blocks[0]);
        assert_eq!(text.text, "Use bold, code and the docs.");
        let part = |ix: usize| &text.text[text.spans[ix].range.clone()];
        assert_eq!((part(0), part(1), part(2)), ("bold", "code", "the docs"));
        assert!(text.spans[0].marks.bold && text.spans[1].marks.code);
        assert_eq!(text.spans[2].link.as_deref(), Some("https://docs.rs/x"));
    }

    #[test]
    fn only_web_links_open_and_html_stays_text() {
        let blocks = blocks("[a](javascript:alert(1)) [b](file:///c:/x) <b>hi</b>");
        let text = rich(&blocks[0]);
        assert!(text.spans.iter().all(|span| span.link.is_none()));
        assert_eq!(text.text, "a b <b>hi</b>");
    }

    #[test]
    fn lists_keep_numbers_depth_and_check_boxes() {
        let blocks = blocks("3. three\n4. four\n   - inner\n\n- [x] done\n- [ ] open\n");
        let items: Vec<_> = blocks
            .iter()
            .map(|block| match block {
                Block::Item {
                    depth,
                    marker,
                    task,
                    text,
                } => (*depth, marker.as_str(), *task, text.text.as_str()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            items,
            [
                (0, "3.", None, "three"),
                (0, "4.", None, "four"),
                (1, "", None, "inner"),
                (0, "", Some(true), "done"),
                (0, "", Some(false), "open"),
            ]
        );
    }

    #[test]
    fn tables_have_even_rows_and_an_address_for_each_cell() {
        let blocks = blocks("| a | b |\n|:-:|--:|\n| 1 | 2 |\n| 3 |\n");
        let Block::Table { align, rows, .. } = &blocks[0] else {
            panic!("{blocks:?}")
        };
        assert_eq!(align, &[Align::Center, Align::End]);
        assert!(rows.iter().all(|row| row.len() == 2));
        assert_eq!(blocks[0].texts(), ["a", "b", "1", "2", "3", ""]);
        assert_eq!(blocks[0].columns(), 2);
    }

    /// While a reply arrives, what is already drawn must not jump: a longer prefix
    /// has the same finished blocks at the start.
    #[test]
    fn a_reply_cut_anywhere_still_reads() {
        let source = "# Title\n\nText with **bold**.\n\n```rust\nlet x = 1;\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n- one\n- two\n";
        let whole = blocks(source);
        for end in 0..=source.len() {
            let part = blocks(&source[..end]);
            assert!(part.len() <= whole.len() + 1, "{end}: {part:?}");
            for (ix, block) in part.iter().enumerate().take(part.len().saturating_sub(1)) {
                assert_eq!(block, &whole[ix], "cut at {end}");
            }
        }
    }

    #[test]
    fn a_hostile_message_is_cut() {
        assert_eq!(blocks(&"---\n\n".repeat(5000)).len(), MAX_BLOCKS);
        let wide = format!("|{}\n|{}\n", "a|".repeat(90), "-|".repeat(90));
        let Some(Block::Table { head, .. }) = blocks(&wide).into_iter().next() else {
            panic!("no table")
        };
        assert_eq!(head.len(), MAX_COLUMNS);
    }
}
