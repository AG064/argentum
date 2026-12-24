//! Sentence and clause boundaries shared by native, Python and WASM inference.
use regex::Regex;
use std::sync::OnceLock;

/// Recommended per-chunk token budget by language.
/// Cantonese (`yue`) emits 3 phonetic tokens per character (onset + rime + tone)
/// and has an ~8s training-segment EOS prior, so capping chunks at 110 tokens
/// splits multi-clause sentences cleanly at commas and prevents early EOS.
pub fn default_max_tokens(language: &str) -> usize {
    match language {
        "yue" => 110,
        _ => 280,
    }
}

fn sentences(text: &str) -> Vec<&str> {
    static ABBREV: OnceLock<Regex> = OnceLock::new();
    let abbrev = ABBREV.get_or_init(|| Regex::new(
        r#"(?:^|[\s(\["“‘])(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|St|Mt|vs|etc|Inc|Ltd|Co|No|Fig|Vol|Ch|Sec|pp|p|e\.g|i\.e|U\.S|U\.K|Jan|Feb|Mar|Apr|Aug|Sept|Sep|Oct|Nov|Dec|[A-Z])\.$"#
    ).unwrap());
    let mut out = Vec::new();
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if i < start {
            continue;
        }
        let end = i + c.len_utf8();
        let rest = &text[end..];
        let after = rest.trim_start_matches(['”', '’', '」', '』', '"', '\'', ')', ']']);
        if matches!(c, '。' | '！' | '？' | '؟' | '।' | '۔')
            || (matches!(c, '.' | '!' | '?')
                && after.starts_with(char::is_whitespace)
                && !abbrev.is_match(&text[start..end]))
        {
            let next = text.len() - after.len();
            out.push(text[start..next].trim());
            start = next;
        }
    }
    if !text[start..].trim().is_empty() {
        out.push(text[start..].trim());
    }
    out
}

// Progressively split an oversized sentence at clauses, words, then Unicode scalars.
fn fit<'a, E>(
    text: &'a str,
    level: u8,
    max: usize,
    count: &mut impl FnMut(&str) -> Result<usize, E>,
    out: &mut Vec<&'a str>,
) -> Result<(), E> {
    if count(text)? <= max || level == 3 {
        out.push(text);
        return Ok(());
    }
    let mut start = 0;
    let mut prev = 0;
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let space = text[end..].starts_with(char::is_whitespace);
        let boundary = match level {
            0 => "、，؛".contains(c) || (space && ";:,—–".contains(c)),
            1 => space && !c.is_whitespace(),
            _ => true,
        };
        if !boundary && end != text.len() {
            continue;
        }
        if prev > start && count(text[start..end].trim())? > max {
            fit(text[start..prev].trim(), level + 1, max, count, out)?;
            start = prev;
        }
        prev = end;
    }
    fit(text[start..].trim(), level + 1, max, count, out)
}

pub fn split<E>(
    text: &str,
    max: usize,
    by_sentence: bool,
    min: usize,
    mut count: impl FnMut(&str) -> Result<usize, E>,
) -> Result<Vec<(String, bool)>, E> {
    let mut chunks: Vec<(String, bool)> = Vec::new();
    for para in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(last) = chunks.last_mut() {
            last.1 = true;
        }
        let mut units = Vec::new();
        for sentence in sentences(para) {
            fit(sentence, 0, max, &mut count, &mut units)?;
        }
        let mut cur = String::new();
        for unit in units {
            if cur.is_empty() {
                cur.push_str(unit);
                continue;
            }
            if !by_sentence || count(&cur)? < min {
                let combined = format!("{cur} {unit}");
                if count(&combined)? <= max {
                    cur = combined;
                    continue;
                }
            }
            chunks.push((cur, false));
            cur = unit.to_string();
        }
        if let Some((prev, false)) = chunks.last_mut() {
            if by_sentence && count(&cur)? < min {
                let combined = format!("{prev} {cur}");
                if count(&combined)? <= max {
                    *prev = combined;
                    continue;
                }
            }
        }
        if !cur.is_empty() {
            chunks.push((cur, false));
        }
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_words_and_quotes() {
        let plan = split(
            "Dr. Lu said “Yes!” Next.\n一二三四五六七八九十。",
            18,
            true,
            0,
            |s| Ok::<_, ()>(s.chars().count()),
        )
        .unwrap();
        assert_eq!(plan[0], ("Dr. Lu said “Yes!”".into(), false));
        assert_eq!(plan[1], ("Next.".into(), true));
        let long = "one 這是一個非常長的句子 two";
        let plan = split(long, 4, true, 0, |s| Ok::<_, ()>(s.chars().count())).unwrap();
        assert!(plan
            .iter()
            .all(|(s, _)| !s.is_empty() && s.chars().count() <= 4));
        assert_eq!(
            plan.into_iter().map(|(s, _)| s).collect::<String>(),
            long.replace(' ', "")
        );
    }

    #[test]
    fn count_errors_propagate() {
        assert_eq!(
            split("Hi!", 280, true, 25, |_| Err("bad input")),
            Err("bad input")
        );
    }
}
