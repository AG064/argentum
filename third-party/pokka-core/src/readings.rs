//! Longest-match phonetic readings. Bundle-specific Mandarin phrases take
//! precedence over generic readings, even across a longer fallback word.
use crate::frontend::BpeTokenizer;
use std::{collections::HashMap, sync::OnceLock};
use unicode_script::{Script, UnicodeScript};

type Readings = HashMap<String, Vec<String>>;

struct Lexicon {
    words: Readings,
    longest: usize,
}

impl Lexicon {
    fn bundled(data: &[u8]) -> Self {
        let words: Readings = serde_json::from_reader(flate2::read::GzDecoder::new(data))
            .expect("invalid compiled pronunciation table");
        let longest = words.keys().map(|w| w.chars().count()).max().unwrap_or(1);
        Self { words, longest }
    }
}

pub struct Phrases {
    words: crate::frontend::CompactStrMap,
    longest: usize,
}

impl Phrases {
    pub fn from_json_slice(bytes: &[u8]) -> Result<Self, String> {
        let words: crate::frontend::CompactStrMap =
            serde_json::from_slice(bytes).map_err(|e| format!("Invalid Mandarin phrases: {e}"))?;
        let longest = words.max_key_chars();
        Ok(Self { words, longest })
    }
}

fn syllable(tok: &BpeTokenizer, lang: &str, reading: &str) -> Option<Vec<u32>> {
    let tone = reading.chars().last()?;
    let base = reading.strip_suffix(tone)?;
    let id = |unit: &str| tok.token_to_id(&format!("<{lang}:{unit}>"));
    let tone_id = id(&format!("t{tone}"))?;
    if lang == "zh" {
        let vowel = base.replace("u:", "ü").replace('v', "ü");
        return Some(vec![id(&vowel)?, tone_id]);
    }
    // Try the empty onset last for syllabic m/ng and vowel-initial rimes.
    for onset in [
        "gw", "kw", "ng", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "w", "h", "z", "c",
        "s", "j", "",
    ] {
        if let Some(rime) = base.strip_prefix(onset) {
            if let Some(r) = id(&format!("r:{rime}")) {
                let o = if onset.is_empty() { "none" } else { onset };
                return Some(vec![id(&format!("o:{o}"))?, r, tone_id]);
            }
        }
    }
    None
}

fn append(out: &mut Vec<u32>, tok: &BpeTokenizer, lang: &str, c: char, reading: &str) {
    let units: Option<Vec<_>> = reading
        .split_whitespace()
        .map(|s| syllable(tok, lang, s))
        .collect();
    if let Some(tokens) = units.filter(|v| !v.is_empty()) {
        out.extend(tokens.into_iter().flatten());
    } else {
        out.extend(tok.encode_literal(&c.to_string()));
    }
}

pub fn encode(tok: &BpeTokenizer, lang: &str, text: &str, phrases: Option<&Phrases>) -> Vec<u32> {
    static ZH: OnceLock<Lexicon> = OnceLock::new();
    static YUE: OnceLock<Lexicon> = OnceLock::new();
    let lex = if lang == "zh" {
        ZH.get_or_init(|| Lexicon::bundled(include_bytes!("../data/zh.json.gz")))
    } else {
        YUE.get_or_init(|| Lexicon::bundled(include_bytes!("../data/yue.json.gz")))
    };
    let han = |c: char| c.script() == Script::Han || c == '々';
    let mut out = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let offset = rest.find(han).unwrap_or(rest.len());
        out.extend(tok.encode_literal(&rest[..offset]));
        rest = &rest[offset..];
        let end = rest.find(|c| !han(c)).unwrap_or(rest.len());
        let run = &rest[..end];
        rest = &rest[end..];
        let bounds: Vec<_> = run
            .char_indices()
            .map(|(i, _)| i)
            .chain([run.len()])
            .collect();
        let n = bounds.len() - 1;
        let word = |i: usize, j: usize| &run[bounds[i]..bounds[j]];
        let mut i = 0;
        let fallback = |start: usize, stop: usize, out: &mut Vec<u32>| {
            let mut k = start;
            while k < stop {
                let hit = (k + 1..=stop.min(k + lex.longest))
                    .rev()
                    .find_map(|j| lex.words.get(word(k, j)).map(|row| (j, row)));
                if let Some((j, row)) = hit {
                    for (c, r) in word(k, j).chars().zip(row) {
                        append(out, tok, lang, c, r);
                    }
                    k = j;
                } else {
                    out.extend(tok.encode_literal(word(k, k + 1)));
                    k += 1;
                }
            }
        };
        let mut pending = 0;
        if let Some(p) = phrases {
            while i < n {
                let hit = (i + 2..=n.min(i + p.longest)).rev().find_map(|j| {
                    p.words
                        .get(word(i, j))
                        .filter(|r| r.split_whitespace().count() == j - i)
                        .map(|row| (j, row))
                });
                if let Some((j, row)) = hit {
                    fallback(pending, i, &mut out);
                    for (c, r) in word(i, j).chars().zip(row.split_whitespace()) {
                        append(&mut out, tok, lang, c, r);
                    }
                    i = j;
                    pending = i;
                } else {
                    i += 1;
                }
            }
        }
        fallback(pending, n, &mut out);
    }
    out
}

/// The host supplies contextual kana and pitch accents from Open JTalk.
/// Keep punctuation and code-switched text in the original BPE vocabulary.
pub fn japanese<E>(
    tok: &BpeTokenizer,
    text: &str,
    mut read: impl FnMut(&str) -> Result<Vec<String>, E>,
) -> Result<Vec<u32>, E> {
    let japanese = |c: char| {
        matches!(
            c.script(),
            Script::Han | Script::Hiragana | Script::Katakana
        ) || matches!(c, 'ー' | '々')
    };
    let mut rest = text;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let start = rest.find(japanese).unwrap_or(rest.len());
        out.extend(tok.encode_literal(&rest[..start]));
        rest = &rest[start..];
        if rest.is_empty() {
            break;
        }
        let end = rest.find(|c| !japanese(c)).unwrap_or(rest.len());
        let span = &rest[..end];
        let units = read(span)?;
        let ids: Option<Vec<_>> = units.iter().map(|unit| tok.token_to_id(unit)).collect();
        out.extend(
            ids.filter(|v| !v.is_empty())
                .unwrap_or_else(|| tok.encode_literal(span)),
        );
        rest = &rest[end..];
    }
    Ok(out)
}
