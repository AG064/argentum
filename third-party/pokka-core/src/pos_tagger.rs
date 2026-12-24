//! Pure-Rust zero-dependency Averaged Perceptron English POS tagger & Misaki heteronym resolver.
//!
//! Bit-exact mirror of `pokka/frontend/pos_tagger.py` reading the same compact
//! `PPOS` v1 binary asset (`en_pos.bin.gz`). Compiles cleanly to native CPU and
//! `wasm32-unknown-unknown` with exact `i32` integer scoring over `i8` weights.

use flate2::read::GzDecoder;
use std::collections::HashMap;
use std::io::Read;

const NON_POS_KEYS: &[&str] = &[
    "STRONG",
    "CONSONANT",
    "VOWEL",
    "ARGUE",
    "DRAIN",
    "SEW",
    "None",
];

fn norm_word(w: &str) -> String {
    let b = w.as_bytes();
    if b.len() == 4 && b.iter().all(u8::is_ascii_digit) {
        return "!YEAR".to_string();
    }
    if b.first().is_some_and(u8::is_ascii_digit) {
        return "!DIGITS".to_string();
    }
    w.to_lowercase()
}

fn word_shape(raw: &str, is_start: bool) -> &'static str {
    let mut char_count = 0usize;
    let mut has_upper = false;
    let mut has_lower = false;
    let mut first_upper = false;
    for (idx, ch) in raw.chars().enumerate() {
        char_count += 1;
        if ch.is_uppercase() {
            has_upper = true;
            if idx == 0 {
                first_upper = true;
            }
        } else if ch.is_lowercase() {
            has_lower = true;
        }
    }
    if char_count > 1 && has_upper && !has_lower {
        return "U";
    }
    if first_upper {
        if is_start {
            "S"
        } else {
            "T"
        }
    } else {
        "l"
    }
}

fn suffix3(s: &str) -> &str {
    match s.char_indices().rev().nth(2) {
        Some((idx, _)) => &s[idx..],
        None => s,
    }
}

fn first_char_str(s: &str) -> &str {
    match s.chars().next() {
        Some(c) => &s[..c.len_utf8()],
        None => "",
    }
}

/// Return true if a Misaki dict entry is POS-keyed (and not semantic/phonological/weak-strong).
pub fn is_resolvable_heteronym(entry: &HashMap<String, Option<String>>) -> bool {
    !entry.keys().any(|k| NON_POS_KEYS.contains(&k.as_str()))
}

/// Resolve a Misaki heteronym dict using a Penn Treebank POS tag.
///
/// Mirrors `pokka.frontend.pos_tagger.resolve_en_heteronym` bit-for-bit.
pub fn resolve_en_heteronym<'a>(
    word: &str,
    entry: &'a HashMap<String, Option<String>>,
    tag: &str,
    next_word: Option<&str>,
) -> Option<&'a str> {
    if !is_resolvable_heteronym(entry) {
        return None;
    }

    let low = word.to_lowercase();

    // `used`: /jˈust/ ONLY when immediately followed by "to" (case-insensitive);
    // otherwise /jˈuzd/ ("He used a hammer").
    if low == "used" {
        let key = if next_word.is_some_and(|nw| nw.eq_ignore_ascii_case("to")) {
            "VBD"
        } else {
            "DEFAULT"
        };
        return entry.get(key).and_then(|v| v.as_deref());
    }

    // `Polish` vs `polish`: capitalized `Polish` -> /pˈOlɪʃ/ unless verb ("Polish the silver");
    // lowercase `polish` (verb or noun, e.g. "nail polish") -> /pˈɑlɪʃ/.
    if low == "polish" {
        let key = if word == "Polish" && !tag.starts_with("VB") {
            "ADJ"
        } else {
            "VERB"
        };
        return entry.get(key).and_then(|v| v.as_deref());
    }

    // Exact PTB tag first (VBD, VBN, DT only — intentionally excluding VBP so
    // present non-3sg "I read books" uses DEFAULT /ɹˈid/ instead of past tense).
    if matches!(tag, "VBD" | "VBN" | "DT") {
        if let Some(val) = entry.get(tag) {
            return val.as_deref();
        }
    }

    // Coarse Penn Treebank -> Misaki tag mapping.
    let mapped = if tag.starts_with("NN") {
        Some("NOUN")
    } else if tag.starts_with("VB") {
        Some("VERB")
    } else if tag.starts_with("JJ") {
        Some("ADJ")
    } else if tag.starts_with("RB") {
        Some("ADV")
    } else {
        None
    };

    if let Some(mkey) = mapped {
        if let Some(val) = entry.get(mkey) {
            return val.as_deref();
        }
    }

    entry.get("DEFAULT").and_then(|v| v.as_deref())
}

pub struct EnPosTagger {
    classes: Vec<String>,
    /// Shared UTF-8 byte arena for `tagdict` words and `feat_index` feature keys.
    arena: Box<[u8]>,
    /// Sorted by word bytes: `(off, len, class_idx)`.
    tagdict: Box<[(u32, u8, u8)]>,
    /// Sorted by feature bytes: `(off, len, weight_start, weight_len)`.
    feat_index: Box<[(u32, u16, u32, u8)]>,
    /// Flat packed `(tag_idx, weight_i8)` entries for cache-friendly, low-overhead lookup.
    weights_data: Box<[(u8, i8)]>,
}

impl EnPosTagger {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let owned;
        let data: &[u8] = if bytes.len() >= 2 && bytes[0] == 0x1F && bytes[1] == 0x8B {
            let mut dec = GzDecoder::new(bytes);
            let mut buf = Vec::new();
            dec.read_to_end(&mut buf)
                .map_err(|e| format!("Failed to gunzip en_pos.bin.gz: {e}"))?;
            owned = buf;
            &owned
        } else {
            bytes
        };

        if data.len() < 8 || &data[..4] != b"PPOS" {
            return Err("Invalid en_pos binary header (expected PPOS magic)".to_string());
        }
        let version = data[4];
        let flags = data[5];
        if version != 1 || flags != 0 {
            return Err(format!("Unsupported PPOS version={version} flags={flags}"));
        }
        let n_classes = u16::from_le_bytes([data[6], data[7]]) as usize;
        let mut pos = 8usize;

        let read_slice = |pos: &mut usize, len: usize| -> Result<&[u8], String> {
            if *pos + len > data.len() {
                return Err("Unexpected EOF in en_pos binary".to_string());
            }
            let raw = &data[*pos..*pos + len];
            std::str::from_utf8(raw).map_err(|e| format!("Invalid UTF-8 in en_pos binary: {e}"))?;
            *pos += len;
            Ok(raw)
        };

        let mut classes = Vec::with_capacity(n_classes);
        for _ in 0..n_classes {
            if pos >= data.len() {
                return Err("Unexpected EOF reading classes".to_string());
            }
            let clen = data[pos] as usize;
            pos += 1;
            let raw = read_slice(&mut pos, clen)?;
            classes.push(std::str::from_utf8(raw).unwrap().to_string());
        }

        let mut arena = Vec::with_capacity(data.len() / 2);

        if pos + 4 > data.len() {
            return Err("Unexpected EOF reading tagdict count".to_string());
        }
        let n_tagdict = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        let mut tagdict = Vec::with_capacity(n_tagdict);
        for _ in 0..n_tagdict {
            if pos + 2 > data.len() {
                return Err("Unexpected EOF reading tagdict entry".to_string());
            }
            let wlen = data[pos];
            let tag_idx = data[pos + 1];
            pos += 2;
            if (tag_idx as usize) >= n_classes {
                return Err("Out-of-range tag_idx in tagdict".to_string());
            }
            let raw = read_slice(&mut pos, wlen as usize)?;
            let off = u32::try_from(arena.len()).map_err(|_| "en_pos arena overflow")?;
            arena.extend_from_slice(raw);
            tagdict.push((off, wlen, tag_idx));
        }

        if pos + 4 > data.len() {
            return Err("Unexpected EOF reading feature count".to_string());
        }
        let n_features = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        let mut feat_index = Vec::with_capacity(n_features);
        let mut weights_data = Vec::with_capacity(n_features * 3);
        for _ in 0..n_features {
            if pos + 3 > data.len() {
                return Err("Unexpected EOF reading feature header".to_string());
            }
            let flen = u16::from_le_bytes([data[pos], data[pos + 1]]);
            let nw = data[pos + 2];
            pos += 3;
            let raw = read_slice(&mut pos, flen as usize)?;
            let off = u32::try_from(arena.len()).map_err(|_| "en_pos arena overflow")?;
            arena.extend_from_slice(raw);
            let start = weights_data.len() as u32;
            let need = (nw as usize) * 2;
            if pos + need > data.len() {
                return Err("Unexpected EOF reading feature weights".to_string());
            }
            for _ in 0..nw {
                let ci = data[pos];
                let w = data[pos + 1] as i8;
                pos += 2;
                if (ci as usize) >= n_classes {
                    return Err("Out-of-range class index in weights".to_string());
                }
                weights_data.push((ci, w));
            }
            feat_index.push((off, flen, start, nw));
        }

        let arena = arena.into_boxed_slice();
        tagdict.sort_unstable_by(|&(o1, l1, _), &(o2, l2, _)| {
            arena[o1 as usize..o1 as usize + l1 as usize]
                .cmp(&arena[o2 as usize..o2 as usize + l2 as usize])
        });
        feat_index.sort_unstable_by(|&(o1, l1, _, _), &(o2, l2, _, _)| {
            arena[o1 as usize..o1 as usize + l1 as usize]
                .cmp(&arena[o2 as usize..o2 as usize + l2 as usize])
        });

        Ok(Self {
            classes,
            arena,
            tagdict: tagdict.into_boxed_slice(),
            feat_index: feat_index.into_boxed_slice(),
            weights_data: weights_data.into_boxed_slice(),
        })
    }

    #[inline]
    fn get_tagdict(&self, word: &str) -> Option<usize> {
        let target = word.as_bytes();
        let idx = self
            .tagdict
            .binary_search_by(|&(o, l, _)| {
                self.arena[o as usize..o as usize + l as usize].cmp(target)
            })
            .ok()?;
        Some(self.tagdict[idx].2 as usize)
    }

    #[inline]
    fn add_feat(&self, feat: &str, scores: &mut [i32]) {
        let target = feat.as_bytes();
        if let Ok(idx) = self.feat_index.binary_search_by(|&(o, l, _, _)| {
            self.arena[o as usize..o as usize + l as usize].cmp(target)
        }) {
            let &(_, _, start, nw) = &self.feat_index[idx];
            let s = start as usize;
            for &(ci, w) in &self.weights_data[s..s + nw as usize] {
                scores[ci as usize] += w as i32;
            }
        }
    }

    /// Tag a sequence of English word/punctuation tokens with Penn Treebank POS tags.
    pub fn tag<'a>(&'a self, tokens: &[&str]) -> Vec<&'a str> {
        let n = tokens.len();
        if n == 0 {
            return Vec::new();
        }
        let n_cls = self.classes.len();
        let mut context: Vec<String> = Vec::with_capacity(n + 4);
        context.push("-START-".to_string());
        context.push("-START2-".to_string());
        for &tok in tokens {
            context.push(norm_word(tok));
        }
        context.push("-END-".to_string());
        context.push("-END2-".to_string());

        let mut prev: &str = "-START-";
        let mut prev2: &str = "-START2-";
        let mut out: Vec<&'a str> = Vec::with_capacity(n);
        let mut scores = vec![0i32; n_cls];
        let mut buf = String::with_capacity(64);

        for (j, &tok) in tokens.iter().enumerate() {
            let tag_str: &'a str = if let Some(ci) = self.get_tagdict(tok) {
                self.classes[ci].as_str()
            } else {
                scores.fill(0);
                let i = j + 2;
                let w = context[i].as_str();
                let w_m1 = context[i - 1].as_str();
                let w_m2 = context[i - 2].as_str();
                let w_p1 = context[i + 1].as_str();
                let w_p2 = context[i + 2].as_str();
                let s0 = suffix3(w);
                let sh = word_shape(tok, j == 0);

                // 1. bias
                self.add_feat("b", &mut scores);

                // Helper macro to reuse `buf` with zero heap allocations per feature.
                macro_rules! score_f {
                    ($($part:expr),+) => {{
                        buf.clear();
                        $(buf.push_str($part);)+
                        self.add_feat(&buf, &mut scores);
                    }};
                }

                score_f!("s0:", s0);
                score_f!("p0:", first_char_str(w));
                score_f!("t1:", prev);
                score_f!("t2:", prev2);
                score_f!("t12:", prev, " ", prev2);
                score_f!("w0:", w);
                score_f!("tw:", prev, " ", w);
                score_f!("wm1:", w_m1);
                score_f!("sm1:", suffix3(w_m1));
                score_f!("wm2:", w_m2);
                score_f!("wp1:", w_p1);
                score_f!("sp1:", suffix3(w_p1));
                score_f!("wp2:", w_p2);
                score_f!("sh:", sh);
                score_f!("ts:", prev, " ", s0);
                score_f!("w-10:", w_m1, " ", w);
                score_f!("w0+1:", w, " ", w_p1);

                let mut best_ci = 0usize;
                let mut best_s = scores[0];
                for (ci, &s) in scores.iter().enumerate().skip(1) {
                    if s > best_s {
                        best_s = s;
                        best_ci = ci;
                    }
                }
                self.classes[best_ci].as_str()
            };
            out.push(tag_str);
            prev2 = prev;
            prev = tag_str;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_of(pairs: &[(&str, Option<&str>)]) -> HashMap<String, Option<String>> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.map(str::to_string)))
            .collect()
    }

    #[test]
    fn test_unicode_suffix_and_shape() {
        assert_eq!(suffix3("café"), "afé");
        assert_eq!(suffix3("ab"), "ab");
        assert_eq!(suffix3("hello"), "llo");
        assert_eq!(word_shape("NASA", false), "U");
        assert_eq!(word_shape("Polish", false), "T");
        assert_eq!(word_shape("Polish", true), "S");
        assert_eq!(word_shape("polish", false), "l");
        assert_eq!(word_shape("A", true), "S");
    }

    #[test]
    fn test_resolve_misaki_rules() {
        let read_e = map_of(&[
            ("DEFAULT", Some("ɹˈid")),
            ("ADJ", Some("ɹˈɛd")),
            ("VBD", Some("ɹˈɛd")),
            ("VBN", Some("ɹˈɛd")),
            ("VBP", Some("ɹˈɛd")),
        ]);
        assert_eq!(
            resolve_en_heteronym("read", &read_e, "VBD", None),
            Some("ɹˈɛd")
        );
        assert_eq!(
            resolve_en_heteronym("read", &read_e, "VBN", None),
            Some("ɹˈɛd")
        );
        assert_eq!(
            resolve_en_heteronym("read", &read_e, "JJ", None),
            Some("ɹˈɛd")
        );
        // VBP MUST fall back to DEFAULT (present tense), NOT past tense!
        assert_eq!(
            resolve_en_heteronym("read", &read_e, "VBP", None),
            Some("ɹˈid")
        );
        assert_eq!(
            resolve_en_heteronym("read", &read_e, "VB", None),
            Some("ɹˈid")
        );

        let used_e = map_of(&[("DEFAULT", Some("jˈuzd")), ("VBD", Some("jˈust"))]);
        assert_eq!(
            resolve_en_heteronym("used", &used_e, "VBD", Some("to")),
            Some("jˈust")
        );
        assert_eq!(
            resolve_en_heteronym("used", &used_e, "VBD", Some("TO")),
            Some("jˈust")
        );
        assert_eq!(
            resolve_en_heteronym("used", &used_e, "VBD", Some("a")),
            Some("jˈuzd")
        );
        assert_eq!(
            resolve_en_heteronym("used", &used_e, "VBD", None),
            Some("jˈuzd")
        );

        let polish_e = map_of(&[("ADJ", Some("pˈOlɪʃ")), ("VERB", Some("pˈɑlɪʃ"))]);
        assert_eq!(
            resolve_en_heteronym("Polish", &polish_e, "JJ", None),
            Some("pˈOlɪʃ")
        );
        assert_eq!(
            resolve_en_heteronym("Polish", &polish_e, "NNP", None),
            Some("pˈOlɪʃ")
        );
        assert_eq!(
            resolve_en_heteronym("Polish", &polish_e, "VB", None),
            Some("pˈɑlɪʃ")
        );
        assert_eq!(
            resolve_en_heteronym("polish", &polish_e, "NN", None),
            Some("pˈɑlɪʃ")
        );
        assert_eq!(
            resolve_en_heteronym("polish", &polish_e, "VB", None),
            Some("pˈɑlɪʃ")
        );

        let aa_e = map_of(&[("DEFAULT", Some("ˈɑˌɑ")), ("NOUN", None)]);
        assert_eq!(resolve_en_heteronym("AA", &aa_e, "NNP", None), None);
        assert_eq!(resolve_en_heteronym("AA", &aa_e, "UH", None), Some("ˈɑˌɑ"));

        let the_e = map_of(&[("CONSONANT", Some("ðə")), ("VOWEL", Some("ði"))]);
        assert!(!is_resolvable_heteronym(&the_e));
        assert_eq!(resolve_en_heteronym("the", &the_e, "DT", None), None);

        let have_e = map_of(&[("DEFAULT", Some("hæv")), ("None", Some("hˈæv"))]);
        assert!(!is_resolvable_heteronym(&have_e));
    }

    #[test]
    fn test_ppos_v1_binary_roundtrip() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"PPOS");
        raw.extend_from_slice(&[1u8, 0u8]);
        raw.extend_from_slice(&2u16.to_le_bytes());
        for cls in ["NN", "VB"] {
            raw.push(cls.len() as u8);
            raw.extend_from_slice(cls.as_bytes());
        }
        raw.extend_from_slice(&1u32.to_le_bytes());
        raw.extend_from_slice(&[3u8, 0u8]);
        raw.extend_from_slice(b"cat");
        raw.extend_from_slice(&1u32.to_le_bytes());
        let f = b"w0:run";
        raw.extend_from_slice(&(f.len() as u16).to_le_bytes());
        raw.push(1u8);
        raw.extend_from_slice(f);
        raw.extend_from_slice(&[1u8, 10i8 as u8]);

        let tagger = EnPosTagger::from_bytes(&raw).unwrap();
        assert_eq!(tagger.tag(&["cat", "run"]), vec!["NN", "VB"]);
    }
}
