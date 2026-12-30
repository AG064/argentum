// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Text with the parts of it that look different, as the phone counts letters.

use std::ops::Range;

use argentum_view::{
    code,
    markdown::{Align, Block, Rich},
};
use serde::Serialize;

/// Where a part begins and ends, how it looks, and where it leads.
pub type Part = (u32, u32, u8, Option<String>);

const BOLD: u8 = 1;
const ITALIC: u8 = 2;
const STRIKE: u8 = 4;
const CODE: u8 = 8;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Words {
    #[serde(rename = "t")]
    pub text: String,
    #[serde(rename = "p", skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<Part>,
}

/// Turns places in UTF-8 into places in UTF-16. The ranges come in order, so the text is
/// read once.
struct Places<'a> {
    text: &'a str,
    byte: usize,
    unit: u32,
}

impl<'a> Places<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            byte: 0,
            unit: 0,
        }
    }

    fn at(&mut self, byte: usize) -> u32 {
        if byte < self.byte {
            (self.byte, self.unit) = (0, 0);
        }
        let units = self.text[self.byte..byte].encode_utf16().count();
        self.unit += u32::try_from(units).unwrap_or(u32::MAX);
        self.byte = byte;
        self.unit
    }

    fn range(&mut self, range: &Range<usize>) -> (u32, u32) {
        (self.at(range.start), self.at(range.end))
    }
}

impl From<&Rich> for Words {
    fn from(rich: &Rich) -> Self {
        let mut places = Places::new(&rich.text);
        let parts = rich.spans.iter().map(|span| {
            let (from, to) = places.range(&span.range);
            let looks = [
                (span.marks.bold, BOLD),
                (span.marks.italic, ITALIC),
                (span.marks.strike, STRIKE),
                (span.marks.code, CODE),
            ];
            let look = looks
                .into_iter()
                .filter_map(|(is, look)| is.then_some(look))
                .sum();
            (from, to, look, span.link.clone())
        });
        Self {
            parts: parts.collect(),
            text: rich.text.clone(),
        }
    }
}

/// Code with its colours. The number is that of the colour.
pub fn colored(lang: &str, text: &str) -> Words {
    let mut places = Places::new(text);
    let parts = code::parts(lang, text).into_iter().map(|(range, kind)| {
        let (from, to) = places.range(&range);
        (from, to, kind as u8, None)
    });
    Words {
        parts: parts.collect(),
        text: text.to_owned(),
    }
}

/// A piece of an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "is", rename_all = "kebab-case")]
pub enum Piece {
    Text {
        words: Words,
    },
    Heading {
        level: u8,
        words: Words,
    },
    Code {
        title: String,
        diff: bool,
        /// Its lines have numbers.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        numbers: bool,
        words: Words,
    },
    Item {
        depth: u8,
        marker: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        done: Option<bool>,
        words: Words,
    },
    Quote {
        words: Words,
    },
    Table {
        /// 0 is the start, 1 the middle and 2 the end.
        align: Vec<u8>,
        head: Vec<Words>,
        rows: Vec<Vec<Words>>,
    },
    Rule,
}

impl From<&Block> for Piece {
    fn from(block: &Block) -> Self {
        let all = |cells: &Vec<Rich>| cells.iter().map(Words::from).collect();
        match block {
            Block::Text(text) => Self::Text { words: text.into() },
            Block::Heading(level, text) => Self::Heading {
                level: *level,
                words: text.into(),
            },
            Block::Code { lang, text } => code_piece(lang, text),
            Block::Item {
                depth,
                marker,
                task,
                text,
            } => Self::Item {
                depth: *depth,
                marker: marker.clone(),
                done: *task,
                words: text.into(),
            },
            Block::Quote(text) => Self::Quote { words: text.into() },
            Block::Table { align, head, rows } => Self::Table {
                align: align
                    .iter()
                    .map(|align| match align {
                        Align::Start => 0,
                        Align::Center => 1,
                        Align::End => 2,
                    })
                    .collect(),
                head: all(head),
                rows: rows.iter().map(all).collect(),
            },
            Block::Rule => Self::Rule,
        }
    }
}

pub fn code_piece(lang: &str, text: &str) -> Piece {
    let diff = code::is_change(lang);
    Piece::Code {
        title: if diff {
            tr!("Changes").to_owned()
        } else {
            code::label(lang)
        },
        diff,
        numbers: false,
        words: colored(lang, text),
    }
}

#[cfg(test)]
mod tests {
    use argentum_view::markdown::blocks;

    use super::*;

    #[test]
    fn places_are_counted_as_the_phone_does() {
        let all = blocks("\u{1f600} **\u{43f}\u{440}\u{438}** and `x`, [here](https://a.example)");
        let Piece::Text { words } = Piece::from(&all[0]) else {
            panic!("a text");
        };
        let units: Vec<u16> = words.text.encode_utf16().collect();
        let of = |part: &Part| {
            String::from_utf16(&units[part.0 as usize..part.1 as usize]).expect("whole letters")
        };
        let read: Vec<_> = words.parts.iter().map(|part| (of(part), part.2)).collect();
        assert_eq!(
            read,
            [
                ("\u{43f}\u{440}\u{438}".to_owned(), BOLD),
                ("x".to_owned(), CODE),
                ("here".to_owned(), 0)
            ]
        );
        assert_eq!(words.parts[2].3.as_deref(), Some("https://a.example"));
    }

    #[test]
    fn code_names_its_language_and_its_colours() {
        let Piece::Code {
            title, diff, words, ..
        } = code_piece("rust", "fn a() {}")
        else {
            panic!("code");
        };
        assert_eq!((title.as_str(), diff), ("Rust", false));
        assert!(!words.parts.is_empty());
        assert!(matches!(
            code_piece("diff", "+a"),
            Piece::Code { diff: true, .. }
        ));
    }
}
