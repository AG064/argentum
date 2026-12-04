// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Turns Markdown into the block model the shell renders. Text comes from models
//! and web pages, so it is treated as untrusted: raw HTML stays literal and links
//! keep only http and https targets.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use slint::{ModelRc, VecModel};

use crate::{RichBlockView, TableRowView};

const MAX_BLOCKS: usize = 1500;

fn escape_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for character in text.chars() {
        if matches!(
            character,
            '\\' | '`'
                | '*'
                | '_'
                | '['
                | ']'
                | '<'
                | '>'
                | '&'
                | '~'
                | '!'
                | '('
                | ')'
                | '|'
                | '#'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

fn safe_link(target: &str) -> Option<String> {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    Some(
        target
            .replace('(', "%28")
            .replace(')', "%29")
            .replace(' ', "%20"),
    )
}

pub(crate) fn make_block(
    kind: &str,
    text: String,
    markdown: Option<&str>,
    lang: &str,
    depth: i32,
    marker: &str,
) -> RichBlockView {
    let styled = markdown.and_then(|markdown| slint::StyledText::from_markdown(markdown).ok());
    RichBlockView {
        kind: kind.into(),
        rich: styled.is_some(),
        styled: styled.unwrap_or_default(),
        text: text.into(),
        lang: lang.into(),
        depth,
        marker: marker.into(),
        rows: ModelRc::default(),
        weights: ModelRc::default(),
        aligns: ModelRc::default(),
        wide: ModelRc::default(),
    }
}

const MAX_TABLE_COLUMNS: usize = 24;
const MAX_TABLE_ROWS: usize = 400;
/// A column with a cell this long holds sentences, not values.
const WIDE_COLUMN_CHARS: usize = 60;

/// Plain table data before it becomes a Slint block. Rows are padded to the
/// widest row so every row has the same number of cells.
#[derive(Debug, PartialEq)]
pub(crate) struct TableData {
    pub rows: Vec<Vec<String>>,
    pub aligns: Vec<i32>,
    pub weights: Vec<f32>,
    pub wide: Vec<bool>,
}

pub(crate) fn table_data(rows: &[Vec<String>], alignments: &[Alignment]) -> TableData {
    let columns = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(alignments.len())
        .min(MAX_TABLE_COLUMNS);
    let rows = rows
        .iter()
        .take(MAX_TABLE_ROWS)
        .map(|row| {
            (0..columns)
                .map(|column| row.get(column).cloned().unwrap_or_default())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let aligns = (0..columns)
        .map(|column| match alignments.get(column) {
            Some(Alignment::Center) => 1,
            Some(Alignment::Right) => 2,
            _ => 0,
        })
        .collect();
    // A column's share follows its longest cell on a square-root curve, so a
    // column of paragraphs gets clearly more room than a column of years, and
    // one huge cell still cannot starve the others. A flat cap gave a notes
    // column the same narrow width as the rest, so each row grew screens tall.
    let longest = (0..columns)
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let raw = longest
        .iter()
        .map(|length| ((*length).clamp(4, 600) as f32).sqrt())
        .collect::<Vec<_>>();
    let total = raw.iter().sum::<f32>().max(1.0);
    TableData {
        rows,
        aligns,
        weights: raw.into_iter().map(|width| width / total).collect(),
        wide: longest
            .iter()
            .map(|length| *length >= WIDE_COLUMN_CHARS)
            .collect(),
    }
}

fn make_table(rows: &[Vec<String>], alignments: &[Alignment]) -> RichBlockView {
    let data = table_data(rows, alignments);
    let mut block = make_block("table", render_table(&data.rows), None, "", 0, "");
    block.rows = ModelRc::new(VecModel::from(
        data.rows
            .iter()
            .enumerate()
            .map(|(index, row)| TableRowView {
                cells: ModelRc::new(VecModel::from(
                    row.iter().map(|cell| cell.into()).collect::<Vec<_>>(),
                )),
                head: index == 0,
            })
            .collect::<Vec<_>>(),
    ));
    block.weights = ModelRc::new(VecModel::from(data.weights));
    block.aligns = ModelRc::new(VecModel::from(data.aligns));
    block.wide = ModelRc::new(VecModel::from(data.wide));
    block
}

#[derive(Default)]
struct Inline {
    plain: String,
    markdown: String,
    formatted: bool,
}

impl Inline {
    fn text(&mut self, text: &str) {
        self.plain.push_str(text);
        self.markdown.push_str(&escape_inline(text));
    }

    fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

struct ListState {
    next: Option<u64>,
}

/// How far into a growing reply the blocks are final: the end of the last
/// blank line, outside a code fence, that is followed by a line which starts a
/// block of its own. Parsing the two sides apart then gives the same blocks as
/// parsing the whole. Returns 0 when there is no such place.
pub(crate) fn settled_prefix(source: &str) -> usize {
    let mut fence: Option<(char, usize)> = None;
    let mut blank = false;
    let mut settled = 0;
    let mut at = 0;
    for line in source.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let body = line.trim_start_matches(' ');
        let indent = line.len() - body.len();
        let first = body.chars().next().unwrap_or('\n');
        let run = body.chars().take_while(|c| *c == first).count();
        if let Some((mark, length)) = fence {
            if indent < 4 && first == mark && run >= length && body[run..].trim().is_empty() {
                fence = None;
            }
            continue;
        }
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        // A list, quote or indented line may continue what came before.
        if blank && indent == 0 && (first.is_alphabetic() || matches!(first, '#' | '`' | '~')) {
            settled = start;
        }
        blank = false;
        if indent < 4 && matches!(first, '`' | '~') && run >= 3 {
            fence = Some((first, run));
        }
    }
    settled
}

pub fn parse(source: &str) -> Vec<RichBlockView> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    let mut blocks = Vec::new();
    let mut inline = Inline::default();
    let mut lists: Vec<ListState> = Vec::new();
    let mut marker = String::new();
    let mut quote_depth = 0usize;
    let mut code: Option<(String, String)> = None;
    let mut table: Vec<Vec<String>> = Vec::new();
    let mut in_table = false;
    let mut table_alignments: Vec<Alignment> = Vec::new();
    let mut link_open = false;

    let flush = |inline: &mut Inline,
                 blocks: &mut Vec<RichBlockView>,
                 kind: &str,
                 depth: i32,
                 marker: &str| {
        let piece = inline.take();
        if piece.plain.trim().is_empty() {
            return;
        }
        let text = piece.plain.trim_end().to_owned();
        let markdown = piece.formatted.then_some(piece.markdown.trim().to_owned());
        blocks.push(make_block(
            kind,
            text,
            markdown.as_deref(),
            "",
            depth,
            marker,
        ));
    };

    for event in Parser::new_ext(source, options) {
        if blocks.len() >= MAX_BLOCKS {
            break;
        }
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(lang) => lang
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    CodeBlockKind::Indented => String::new(),
                };
                code = Some((lang, String::new()));
            }
            Event::End(TagEnd::CodeBlock) => {
                if let Some((lang, body)) = code.take() {
                    blocks.push(make_block(
                        "code",
                        body.trim_end_matches('\n').to_owned(),
                        None,
                        &lang,
                        0,
                        "",
                    ));
                }
            }
            Event::Text(text) if code.is_some() => {
                if let Some((_, body)) = code.as_mut() {
                    body.push_str(&text);
                }
            }
            Event::Start(Tag::Table(alignments)) => {
                in_table = true;
                table_alignments = alignments;
                table.clear();
            }
            Event::End(TagEnd::Table) => {
                in_table = false;
                blocks.push(make_table(&table, &table_alignments));
            }
            Event::Start(Tag::TableHead | Tag::TableRow) if in_table => table.push(Vec::new()),
            Event::Start(Tag::TableCell) if in_table => inline = Inline::default(),
            Event::End(TagEnd::TableCell) if in_table => {
                let cell = inline.take().plain.trim().to_owned();
                if let Some(row) = table.last_mut() {
                    row.push(cell);
                }
            }
            Event::Start(Tag::List(first)) => {
                let depth = lists.len().saturating_sub(1) as i32;
                flush(&mut inline, &mut blocks, "li", depth, &marker);
                lists.push(ListState { next: first });
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                let depth = lists.len().saturating_sub(1) as i32;
                flush(&mut inline, &mut blocks, "li", depth, &marker);
                marker = match lists.last_mut() {
                    Some(ListState { next: Some(next) }) => {
                        let label = format!("{next}.");
                        *next += 1;
                        label
                    }
                    _ => "\u{2022}".to_owned(),
                };
            }
            Event::End(TagEnd::Item) => {
                let depth = lists.len().saturating_sub(1) as i32;
                flush(&mut inline, &mut blocks, "li", depth, &marker);
            }
            Event::Start(Tag::Paragraph) | Event::Start(Tag::Heading { .. }) => {}
            Event::End(TagEnd::Paragraph) => {
                if lists.is_empty() {
                    let kind = if quote_depth > 0 { "quote" } else { "p" };
                    flush(&mut inline, &mut blocks, kind, 0, "");
                } else {
                    // Tight and loose list items both collect into one block, with
                    // a following nested list flushing it.
                    inline.plain.push(' ');
                    inline.markdown.push(' ');
                }
            }
            Event::End(TagEnd::Heading(level)) => {
                let kind = match level {
                    HeadingLevel::H1 => "h1",
                    HeadingLevel::H2 => "h2",
                    _ => "h3",
                };
                flush(&mut inline, &mut blocks, kind, 0, "");
            }
            Event::Start(Tag::BlockQuote(_)) => quote_depth += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote_depth = quote_depth.saturating_sub(1),
            Event::Rule => blocks.push(make_block("hr", String::new(), None, "", 0, "")),
            Event::Start(Tag::Strong) | Event::End(TagEnd::Strong) => {
                inline.markdown.push_str("**");
                inline.formatted = true;
            }
            Event::Start(Tag::Emphasis) | Event::End(TagEnd::Emphasis) => {
                inline.markdown.push('*');
                inline.formatted = true;
            }
            Event::Start(Tag::Strikethrough) | Event::End(TagEnd::Strikethrough) => {
                inline.markdown.push_str("~~");
                inline.formatted = true;
            }
            Event::Code(text) => {
                inline.plain.push_str(&text);
                if INLINE_CODE_STYLE {
                    let ticks = if text.contains('`') { "``" } else { "`" };
                    inline.markdown.push_str(ticks);
                    inline.markdown.push_str(&text);
                    inline.markdown.push_str(ticks);
                    inline.formatted = true;
                } else {
                    inline.markdown.push_str(&escape_inline(&text));
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                link_open = false;
                if let Some(target) = safe_link(&dest_url) {
                    inline.markdown.push('[');
                    inline.formatted = true;
                    link_open = true;
                    // Pushed on close, so remember it in the markdown buffer's tail.
                    LINK_TARGET.with(|cell| cell.replace(target));
                }
            }
            Event::End(TagEnd::Link) => {
                if link_open {
                    let target = LINK_TARGET.with(|cell| cell.take());
                    inline.markdown.push_str("](");
                    inline.markdown.push_str(&target);
                    inline.markdown.push(')');
                    link_open = false;
                }
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => inline.text(&text),
            Event::SoftBreak => inline.text(" "),
            Event::HardBreak => {
                inline.plain.push('\n');
                inline.markdown.push_str("  \n");
            }
            _ => {}
        }
    }
    flush(&mut inline, &mut blocks, "p", 0, "");
    blocks
}

thread_local! {
    static LINK_TARGET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Slint draws a rounded box under each run of monospace glyphs. On Android
/// the monospace font splits ordinary text into one-character runs, so inline
/// code showed every character in its own box. There it is plain text instead.
const INLINE_CODE_STYLE: bool = !cfg!(target_os = "android");

fn render_table(rows: &[Vec<String>]) -> String {
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let mut out = String::new();
    for (index, row) in rows.iter().enumerate() {
        let line = (0..columns)
            .map(|column| {
                let cell = row.get(column).map_or("", String::as_str);
                let pad = widths[column].saturating_sub(cell.chars().count());
                format!("{cell}{}", " ".repeat(pad))
            })
            .collect::<Vec<_>>()
            .join(" │ ");
        out.push_str(line.trim_end());
        out.push('\n');
        if index == 0 && rows.len() > 1 {
            let rule = widths
                .iter()
                .map(|width| "─".repeat(*width))
                .collect::<Vec<_>>()
                .join("─┼─");
            out.push_str(&rule);
            out.push('\n');
        }
    }
    out.trim_end().to_owned()
}

pub fn model(source: &str) -> ModelRc<RichBlockView> {
    ModelRc::new(VecModel::from(parse(source)))
}

#[cfg(test)]
mod tests {
    use slint::Model;

    use super::*;

    fn kinds(source: &str) -> Vec<String> {
        parse(source)
            .iter()
            .map(|block| block.kind.to_string())
            .collect()
    }

    #[test]
    fn splits_common_structure() {
        let source = "# Title\n\nSome **bold** text.\n\n- one\n- two\n\n```rust\nfn a() {}\n```\n\n> quote\n\n---\n";
        assert_eq!(
            kinds(source),
            ["h1", "p", "li", "li", "code", "quote", "hr"]
        );
    }

    #[test]
    fn plain_paragraphs_stay_selectable_and_formatted_ones_use_rich_text() {
        let blocks = parse("just words\n\nwith `code` inside");
        assert!(!blocks[0].rich);
        assert_eq!(blocks[0].text, "just words");
        assert!(blocks[1].rich);
        assert_eq!(blocks[1].text, "with code inside");
    }

    #[test]
    fn code_blocks_keep_language_and_text() {
        let blocks = parse("```python title=x\nprint(1)\n  print(2)\n```");
        assert_eq!(blocks[0].lang, "python");
        assert_eq!(blocks[0].text, "print(1)\n  print(2)");
    }

    #[test]
    fn ordered_lists_number_from_their_start() {
        let blocks = parse("3. a\n4. b\n");
        assert_eq!(blocks[0].marker, "3.");
        assert_eq!(blocks[1].marker, "4.");
    }

    #[test]
    fn nested_lists_gain_depth() {
        let blocks = parse("- a\n  - b\n- c\n");
        let shape = blocks
            .iter()
            .map(|block| (block.text.to_string(), block.depth))
            .collect::<Vec<_>>();
        assert_eq!(
            shape,
            [
                ("a".to_owned(), 0),
                ("b".to_owned(), 1),
                ("c".to_owned(), 0)
            ]
        );
    }

    fn cells(block: &RichBlockView) -> Vec<Vec<String>> {
        block
            .rows
            .iter()
            .map(|row| row.cells.iter().map(|cell| cell.to_string()).collect())
            .collect()
    }

    fn aligns(block: &RichBlockView) -> Vec<i32> {
        block.aligns.iter().collect()
    }

    #[test]
    fn tables_keep_a_copyable_aligned_text_form() {
        let blocks = parse("| A | Long |\n| - | - |\n| 1 | 2 |\n");
        assert_eq!(blocks[0].kind, "table");
        assert_eq!(
            blocks[0].text,
            "A \u{2502} Long\n\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n1 \u{2502} 2"
        );
    }

    #[test]
    fn tables_become_header_and_body_rows() {
        let blocks = parse("| A | B |\n| - | - |\n| 1 | 2 |\n| 3 | 4 |\n");
        assert_eq!(cells(&blocks[0]), [["A", "B"], ["1", "2"], ["3", "4"]]);
        let heads = blocks[0]
            .rows
            .iter()
            .map(|row| row.head)
            .collect::<Vec<_>>();
        assert_eq!(heads, [true, false, false]);
    }

    #[test]
    fn table_alignment_row_sets_column_alignment() {
        let blocks = parse("| L | C | R | N |\n| :-- | :-: | --: | --- |\n| a | b | c | d |\n");
        assert_eq!(aligns(&blocks[0]), [0, 1, 2, 0]);
    }

    #[test]
    fn columns_of_sentences_get_more_room_than_columns_of_values() {
        let notes = "Designed around readability, so it uses indentation instead of braces and rewards writing code that looks like pseudocode. ".repeat(4);
        let rows = vec![
            vec!["Language".to_owned(), "Year".to_owned(), "Notes".to_owned()],
            vec!["Python".to_owned(), "1991".to_owned(), notes],
        ];
        let data = table_data(&rows, &[]);
        assert_eq!(data.wide, vec![false, false, true]);
        assert!(data.weights[2] > 0.5, "{:?}", data.weights);
        assert!(data.weights[1] < data.weights[0], "{:?}", data.weights);
        let short = table_data(
            &[
                vec!["Step".to_owned(), "Before".to_owned(), "After".to_owned()],
                vec!["Import".to_owned(), "94 s".to_owned(), "2.1 s".to_owned()],
            ],
            &[],
        );
        assert_eq!(short.wide, vec![false, false, false]);
    }

    #[test]
    fn uneven_table_rows_are_padded_to_the_widest_row() {
        let blocks = parse("| A | B | C |\n| - | - | - |\n| 1 |\n| 1 | 2 | 3 | 4 |\n");
        let rows = cells(&blocks[0]);
        assert!(rows.iter().all(|row| row.len() == rows[0].len()));
        assert_eq!(rows[1], ["1", "", ""]);
        assert_eq!(blocks[0].weights.row_count(), rows[0].len());
        let total: f32 = blocks[0].weights.iter().sum();
        assert!((total - 1.0).abs() < 0.001);
    }

    #[test]
    fn table_cells_keep_inline_code_and_escaped_pipes() {
        let blocks = parse(
            "| Call | Note |\n| - | - |\n| `read(path)` | a \\| b |\n| `x \\| y` | **bold** |\n",
        );
        let rows = cells(&blocks[0]);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][0], "read(path)");
        assert_eq!(rows[1][1], "a | b");
        assert_eq!(rows[2][0], "x | y");
        assert_eq!(rows[2][1], "bold");
    }

    #[test]
    fn partial_streamed_tables_never_panic() {
        for source in ["| a |\n| -", "| a | b |\n| - | - |\n|", "|||\n|-|-|\n"] {
            let _ = parse(source);
        }
    }

    #[test]
    fn unsafe_links_and_raw_html_stay_inert() {
        let blocks = parse("[x](javascript:alert(1)) <font color=red>y</font>");
        assert!(blocks[0].text.contains('x'));
        assert!(blocks[0].text.contains("<font color=red>"));
        // Nothing here counts as a link, so the block stays plain text.
        assert!(!blocks[0].rich);
    }

    #[test]
    fn incomplete_streaming_markdown_never_panics() {
        for source in ["```rust\nfn", "**bold", "- ", "| a |", "[link](", "> "] {
            let _ = parse(source);
        }
    }
}
