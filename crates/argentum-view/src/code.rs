// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Colours for code. A small reader that knows words, strings, numbers and comments
//! is enough for a chat, and it cannot fail on code that is cut or wrong.

use std::ops::Range;

/// The lines of a change as [`crate::panel::only_lines`] writes them. A difference that a
/// model writes in a message is a `diff`, and stays as it is.
pub const CHANGES: &str = "changes";

pub fn is_change(lang: &str) -> bool {
    lang == "diff" || lang == CHANGES
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Text,
    Number,
    Note,
    Name,
    Type,
    Add,
    Remove,
}

struct Rules {
    words: &'static [&'static str],
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    any_case: bool,
}

#[rustfmt::skip]
const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern",
    "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
    "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
];
#[rustfmt::skip]
const SCRIPT: &[&str] = &[
    "async", "await", "break", "case", "catch", "class", "const", "continue", "default", "delete",
    "do", "else", "enum", "export", "extends", "false", "finally", "for", "from", "function", "if",
    "implements", "import", "in", "instanceof", "interface", "let", "new", "null", "of", "return",
    "static", "super", "switch", "this", "throw", "true", "try", "type", "typeof", "undefined",
    "var", "void", "while", "yield",
];
#[rustfmt::skip]
const PYTHON: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is",
    "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "self", "True", "try",
    "while", "with", "yield",
];
#[rustfmt::skip]
const C_LIKE: &[&str] = &[
    "abstract", "auto", "bool", "break", "case", "catch", "char", "class", "const", "constexpr",
    "continue", "default", "defer", "do", "double", "else", "enum", "extends", "false", "final",
    "float", "for", "fun", "func", "go", "if", "implements", "import", "include", "int",
    "interface", "internal", "long", "map", "namespace", "new", "nil", "null", "nullptr",
    "object", "override", "package", "private", "protected", "public", "range", "return", "short",
    "signed", "sizeof", "static", "string", "struct", "super", "switch", "template", "this",
    "throw", "true", "try", "type", "typedef", "typename", "unsigned", "using", "val", "var",
    "virtual", "void", "volatile", "when", "while",
];
#[rustfmt::skip]
const SHELL: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in",
    "local", "return", "set", "then", "until", "while", "param", "foreach",
];
#[rustfmt::skip]
const SQL: &[&str] = &[
    "add", "all", "alter", "and", "as", "asc", "begin", "by", "case", "commit", "create",
    "default", "delete", "desc", "distinct", "drop", "else", "end", "exists", "from", "group",
    "having", "if", "in", "index", "inner", "insert", "into", "is", "join", "key", "left", "like",
    "limit", "not", "null", "on", "or", "order", "outer", "pragma", "primary", "references",
    "rollback", "select", "set", "table", "then", "transaction", "union", "unique", "update",
    "values", "when", "where", "with",
];
#[rustfmt::skip]
const DATA: &[&str] = &["true", "false", "null", "yes", "no", "on", "off"];

fn rules(lang: &str) -> Option<Rules> {
    let c = Some(("/*", "*/"));
    let (words, line, block, quotes, any_case): (_, &[&str], _, &[char], _) = match lang {
        "rust" | "rs" => (RUST, &["//"], c, &['"'], false),
        "js" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" | "mjs" => {
            (SCRIPT, &["//"], c, &['"', '\'', '`'], false)
        }
        "py" | "python" => (PYTHON, &["#"], None, &['"', '\''], false),
        "c" | "h" | "cpp" | "hpp" | "c++" | "cs" | "csharp" | "java" | "kotlin" | "kt" | "go"
        | "swift" | "slint" => (C_LIKE, &["//"], c, &['"', '\''], false),
        "sh" | "bash" | "zsh" | "shell" | "console" | "powershell" | "ps1" | "pwsh" => {
            (SHELL, &["#"], None, &['"', '\''], false)
        }
        "sql" | "sqlite" => (SQL, &["--"], c, &['\'', '"'], true),
        "json" | "jsonc" => (DATA, &["//"], None, &['"'], false),
        "toml" | "yaml" | "yml" | "ini" => (DATA, &["#"], None, &['"', '\''], false),
        _ => return None,
    };
    Some(Rules {
        words,
        line,
        block,
        quotes,
        any_case,
    })
}

/// The name shown above a code block.
pub fn label(lang: &str) -> String {
    match lang.to_ascii_lowercase().as_str() {
        "" => tr!("Text").into(),
        "rs" | "rust" => "Rust".into(),
        "js" | "javascript" | "mjs" => "JavaScript".into(),
        "ts" | "typescript" => "TypeScript".into(),
        "py" | "python" => "Python".into(),
        "sh" | "bash" | "shell" | "console" => tr!("Shell").into(),
        "ps1" | "pwsh" | "powershell" => "PowerShell".into(),
        "kt" | "kotlin" => "Kotlin".into(),
        "cs" | "csharp" => "C#".into(),
        "cpp" | "c++" => "C++".into(),
        "sql" | "json" | "toml" | "yaml" | "html" | "css" | "xml" => lang.to_ascii_uppercase(),
        _ => lang.into(),
    }
}

/// The coloured parts of `text`, in order and without overlap.
pub fn parts(lang: &str, text: &str) -> Vec<(Range<usize>, Kind)> {
    let lang = lang.to_ascii_lowercase();
    if lang == "diff" || lang == "patch" {
        return diff(text);
    }
    if lang == CHANGES {
        return changes(text);
    }
    let Some(rules) = rules(&lang) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(first) = text[at..].chars().next() {
        let rest = &text[at..];
        let start_of_word = at == 0
            || !text[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
        if rules.line.iter().any(|mark| rest.starts_with(mark))
            && (first != '#' || start_of_word && !text[..at].ends_with(['$', '{']))
        {
            let end = at + rest.find('\n').unwrap_or(rest.len());
            out.push((at..end, Kind::Note));
            at = end;
        } else if let Some((open, close)) = rules.block.filter(|(open, _)| rest.starts_with(open)) {
            let end = rest[open.len()..]
                .find(close)
                .map_or(text.len(), |found| at + open.len() + found + close.len());
            out.push((at..end, Kind::Note));
            at = end;
        } else if rules.quotes.contains(&first) {
            let end = at + quoted(rest, first);
            // A key in JSON is a name, not a value.
            let key = lang.starts_with("json") && text[end..].trim_start().starts_with(':');
            out.push((at..end, if key { Kind::Name } else { Kind::Text }));
            at = end;
        } else if first.is_ascii_digit() && start_of_word {
            let len = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '_'))
                .unwrap_or(rest.len());
            let len = rest[..len].trim_end_matches('.').len();
            out.push((at..at + len, Kind::Number));
            at += len;
        } else if first.is_alphabetic() || first == '_' {
            let len = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let word = &rest[..len];
            let after = &rest[len..];
            let known = if rules.any_case {
                rules.words.contains(&word.to_ascii_lowercase().as_str())
            } else {
                rules.words.contains(&word)
            };
            let kind = if known {
                Some(Kind::Word)
            } else if after.starts_with('(') || after.starts_with("!(") {
                Some(Kind::Name)
            } else if rules.words.len() > 10
                && first.is_uppercase()
                && word.chars().any(char::is_lowercase)
            {
                Some(Kind::Type)
            } else {
                None
            };
            if let Some(kind) = kind {
                out.push((at..at + len, kind));
            }
            at += len;
        } else {
            at += first.len_utf8();
        }
    }
    out
}

/// Length of a quoted text, up to its closing mark or the end of the line.
fn quoted(rest: &str, mark: char) -> usize {
    let mut escaped = false;
    for (ix, c) in rest.char_indices().skip(1) {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == mark {
            return ix + c.len_utf8();
        } else if c == '\n' && mark != '`' {
            return ix;
        }
    }
    rest.len()
}

fn diff(text: &str) -> Vec<(Range<usize>, Kind)> {
    by_line(text, |line| match line.as_bytes().first() {
        Some(b'+') if !line.starts_with("+++") => Some(Kind::Add),
        Some(b'-') if !line.starts_with("---") => Some(Kind::Remove),
        Some(b'@') => Some(Kind::Note),
        _ => None,
    })
}

/// Here a line that is no line of the file says where the next ones are.
fn changes(text: &str) -> Vec<(Range<usize>, Kind)> {
    by_line(text, |line| match line.as_bytes().first() {
        Some(b'+') => Some(Kind::Add),
        Some(b'-') => Some(Kind::Remove),
        Some(b' ') => None,
        _ => Some(Kind::Note),
    })
}

fn by_line(text: &str, of: impl Fn(&str) -> Option<Kind>) -> Vec<(Range<usize>, Kind)> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let end = at + line.trim_end_matches('\n').len();
        let kind = of(line);
        if let (Some(kind), true) = (kind, end > at) {
            out.push((at..end, kind));
        }
        at += line.len();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(lang: &str, text: &'a str) -> Vec<(&'a str, Kind)> {
        parts(lang, text)
            .into_iter()
            .map(|(range, kind)| (&text[range], kind))
            .collect()
    }

    #[test]
    fn rust_words_strings_and_notes() {
        assert_eq!(
            found("rust", "let tx = open(\"a\\\"b\", 0x1f)?; // done"),
            [
                ("let", Kind::Word),
                ("open", Kind::Name),
                ("\"a\\\"b\"", Kind::Text),
                ("0x1f", Kind::Number),
                ("// done", Kind::Note),
            ]
        );
    }

    #[test]
    fn sql_ignores_case_and_json_keys_are_names() {
        assert_eq!(found("sql", "Select x")[0], ("Select", Kind::Word));
        assert_eq!(
            found("json", "{\"a\": \"b\", \"n\": 2}"),
            [
                ("\"a\"", Kind::Name),
                ("\"b\"", Kind::Text),
                ("\"n\"", Kind::Name),
                ("2", Kind::Number),
            ]
        );
    }

    #[test]
    fn a_change_colours_each_line_by_its_sign() {
        assert_eq!(
            found(CHANGES, "Line 4  fn a()\n--- a note\n+x\n same\n"),
            [
                ("Line 4  fn a()", Kind::Note),
                ("--- a note", Kind::Remove),
                ("+x", Kind::Add),
            ]
        );
    }

    #[test]
    fn diffs_colour_whole_lines_but_not_file_names() {
        assert_eq!(
            found("diff", "--- a\n+++ b\n@@ 1 @@\n-old\n+new\n same"),
            [
                ("@@ 1 @@", Kind::Note),
                ("-old", Kind::Remove),
                ("+new", Kind::Add),
            ]
        );
    }

    /// Any cut of any text must give ordered parts on character borders.
    #[test]
    fn cut_or_wrong_code_never_breaks() {
        let text = "fn ä(\"ü\\ /* x \u{1F600} `y` 'z # $1 -- \n}\n\"é";
        for lang in [
            "rust", "ts", "py", "sh", "sql", "json", "toml", "diff", "go", "nope",
        ] {
            for (end, _) in text.char_indices().chain([(text.len(), ' ')]) {
                let mut last = 0;
                for (range, _) in parts(lang, &text[..end]) {
                    assert!(range.start >= last && range.end > range.start, "{lang}");
                    assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
                    last = range.end;
                }
            }
        }
    }
}
