//! Shared helpers and language-parameterized hard-text normalization passes
//! (URLs, emails, filepaths, filenames, versions/IPs, numeric dates, phone numbers,
//! tracking/alphanumeric codes, long IDs, numeric/time ranges, fractions, and math).

use regex::{Captures, Regex};
use std::sync::OnceLock;

// ============================================================================
// Boundary & string helpers
// ============================================================================

pub(crate) fn replace_bounded<F, B>(re: &Regex, text: &str, check: B, mut repl: F) -> String
where
    B: Fn(&str, usize, usize) -> bool,
    F: FnMut(&Captures) -> String,
{
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut search_from = 0usize;
    while search_from <= text.len() {
        let Some(caps) = re.captures_at(text, search_from) else {
            break;
        };
        let m = caps.get(0).unwrap();
        if check(text, m.start(), m.end()) {
            out.push_str(&text[last..m.start()]);
            out.push_str(&repl(&caps));
            last = m.end();
            search_from = if m.end() > m.start() {
                m.end()
            } else if m.end() < text.len() {
                m.end() + text[m.end()..].chars().next().unwrap().len_utf8()
            } else {
                break;
            };
        } else if m.start() < text.len() {
            search_from = m.start() + text[m.start()..].chars().next().unwrap().len_utf8();
        } else {
            break;
        }
    }
    out.push_str(&text[last..]);
    out
}

pub(crate) fn prev_char(s: &str, idx: usize) -> Option<char> {
    s[..idx].chars().next_back()
}

pub(crate) fn next_char(s: &str, idx: usize) -> Option<char> {
    s[idx..].chars().next()
}

/// True only when `s[end..]` begins with `.` followed immediately by an ASCII alphanumeric
/// (i.e. another version/number segment), NOT a sentence-ending period.
pub(crate) fn next_is_dot_alnum(s: &str, end: usize) -> bool {
    let rest = &s[end..];
    rest.starts_with('.')
        && rest
            .as_bytes()
            .get(1)
            .is_some_and(u8::is_ascii_alphanumeric)
}

pub(crate) fn is_ascii_alnum_or_slash(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '/'
}

pub(crate) fn is_latin_alnum_or_slash(c: char) -> bool {
    c.is_alphanumeric() || c == '/'
}

pub(crate) fn is_fr_alnum_or_slash(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '/' || ('\u{00C0}'..='\u{00FF}').contains(&c)
}

pub(crate) fn is_fr_alnum_dot_comma(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '.' || c == ',' || ('\u{00C0}'..='\u{00FF}').contains(&c)
}

pub(crate) fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut first = true;
    for part in s.split_whitespace() {
        if !first {
            out.push(' ');
        }
        out.push_str(part);
        first = false;
    }
    out
}

pub(crate) fn spell_out(w: &str) -> String {
    let mut s = String::with_capacity(w.len() * 2);
    for (i, c) in w.chars().enumerate() {
        if i > 0 {
            s.push(' ');
        }
        s.push(c);
    }
    s
}

/// Normalize Unicode minus (`−`, U+2212) to ASCII `-` so numeric rules
/// handle `−12 °C` and `−3 °C` identically to `-12 °C`.
pub(crate) fn normalize_unicode_minus(text: &str) -> String {
    if !text.contains('\u{2212}') {
        return text.to_string();
    }
    text.replace('\u{2212}', "-")
}

pub(crate) fn strip_space_seps(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, ' ' | '\u{00A0}' | '\u{202F}'))
        .collect()
}

pub(crate) fn strip_dot_space_seps(s: &str) -> String {
    s.chars()
        .filter(|&c| !matches!(c, '.' | ' ' | '\u{00A0}' | '\u{202F}'))
        .collect()
}

// ============================================================================
// Language configuration for shared hard-text passes
// ============================================================================

pub(crate) struct HardTextLang {
    pub dot: &'static str,
    pub version_dot: &'static str,
    pub slash: &'static str,
    pub at: &'static str,
    pub dash: &'static str,
    pub underscore: &'static str,
    pub colon: &'static str,
    pub plus: &'static str,
    pub number_word: &'static str,
    pub digits: [&'static str; 10],
    /// Optional localized letter names for A..Z (None -> uppercase spaced letters `A B`).
    pub letters: Option<[&'static str; 26]>,
    pub date_preps: &'static [&'static str],
    pub phone_preps: &'static [&'static str],
    pub int_to_words: fn(i128) -> String,
    pub format_date: fn(day: u32, month: u32, year: Option<i128>, prefix: &str) -> String,
}

impl HardTextLang {
    pub fn digit_words(&self, s: &str) -> String {
        s.bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| self.digits[(b - b'0') as usize])
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn letter_name(&self, ch: char) -> String {
        let up = ch.to_ascii_uppercase();
        if let Some(table) = self.letters {
            if up.is_ascii_uppercase() {
                return table[(up as u8 - b'A') as usize].to_string();
            }
        }
        up.to_string()
    }

    pub fn spell_letters(&self, s: &str) -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphabetic())
            .map(|c| self.letter_name(c))
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn speak_code_segment(&self, seg: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        let bytes = seg.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                parts.push(self.digit_words(&seg[start..i]));
            } else if bytes[i].is_ascii_alphabetic() {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                    i += 1;
                }
                parts.push(self.spell_letters(&seg[start..i]));
            } else {
                i += 1;
            }
        }
        parts.join(" ")
    }
}

struct CommonRes {
    re_url: Regex,
    re_email: Regex,
    re_bare_domain: Regex,
    re_filepath: Regex,
    re_filename: Regex,
    re_version_3plus: Regex,
    re_version_ctx: Regex,
    re_iso_date: Regex,
    re_slash_ref: Regex,
    re_slash_date_full: Regex,
    re_slash_date_short: Regex,
    re_expiry_mmyy: Regex,
    re_dot_date_full: Regex,
    re_dot_date_short: Regex,
    re_intl_phone: Regex,
    re_nat_zero_phone: Regex,
    re_grouped_id: Regex,
    re_tracking_code: Regex,
    re_hyphen_code: Regex,
    re_plate_code: Regex,
    re_hash_code: Regex,
    re_long_id: Regex,
    re_leading_zero: Regex,
}

fn common_res() -> &'static CommonRes {
    static RES: OnceLock<CommonRes> = OnceLock::new();
    RES.get_or_init(|| CommonRes {
        re_url: Regex::new(
            r"(?i)\b(?:https?://|www\.)[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]+"
        ).unwrap(),
        re_email: Regex::new(
            r"\b([A-Za-z0-9][A-Za-z0-9._%+\-]*)@([A-Za-z0-9][A-Za-z0-9.\-]*\.[A-Za-z]{2,10})\b"
        ).unwrap(),
        // Case-sensitive lowercase TLD so missing-space sentences like `date.It's` never match `.it`
        re_bare_domain: Regex::new(
            r"\b([A-Za-z0-9][A-Za-z0-9\-]{1,61}(?:\.[A-Za-z0-9](?:[A-Za-z0-9\-]{0,61}[A-Za-z0-9])?)*)\.(com|org|net|edu|gov|io|ai|dev|app|co|uk|fr|de|es|pt|cz|eu|br|ch|at|ca|au|jp|cn|info|cloud|tech|shop|sh|ly|me|gg|to|tv|cc|nl|it|pl|be|se|no|dk|fi|nz|in|kr|tw|hk|sg|mx|ar|cl|xyz|site|online|store|blog|news|page|link|so|gl)\b(?:/[A-Za-z0-9\-._~%!$&'()*+,;=:@/]*)?"
        ).unwrap(),
        // Unix/relative filepaths: `/var/log/app/error.log`, `Documents/backup_2026.zip`
        re_filepath: Regex::new(
            r"(?:(?:/[A-Za-z0-9._@\-]+){2,}|[A-Za-z][A-Za-z0-9._@\-]*/[A-Za-z0-9._@/\-]+\.[A-Za-z0-9]{1,6})\b"
        ).unwrap(),
        re_filename: Regex::new(
            r"(?i)\b([A-Za-z0-9][A-Za-z0-9._@\-]*)\.(pdf|png|jpe?g|gif|svg|webp|mp3|mp4|wav|flac|zip|tar|gz|tgz|csv|tsv|json|ya?ml|toml|xml|html?|css|jsx?|tsx?|py|rs|sh|txt|md|docx?|xlsx?|pptx?|conf|cfg|ini|log|sql|env|dmg|apk|ipa|exe|iso|bin)\b"
        ).unwrap(),
        // 3 to 5 dot-separated numeric groups (up to 6 digits per part, e.g. `10.0.19045`, `3.0.0.4.388`, `v2.4.1`)
        re_version_3plus: Regex::new(
            r"\b([vV])?(\d{1,6}(?:\.\d{1,6}){2,4})(?:-(\d{1,4}|[a-zA-Z]{1,6}\d*))?\b"
        ).unwrap(),
        // Context-gated 2-part version: `version 2.4`, `v2.4`, `v. 1.8`
        re_version_ctx: Regex::new(
            r"(?i)\b(version|verze|versão|versión|release|v\.?)\s*(\d{1,3})\.(\d{1,3})\b"
        ).unwrap(),
        re_iso_date: Regex::new(
            r"\b((?:19|20)\d{2})-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])\b"
        ).unwrap(),
        // 3-part slash reference codes where middle part is NOT a 1..12 month (`2026/0917/44`)
        re_slash_ref: Regex::new(
            r"\b(\d{2,6})/(\d{3,6})/(\d{1,6})\b"
        ).unwrap(),
        re_slash_date_full: Regex::new(
            r"\b(0?[1-9]|[12]\d|3[01])/(0?[1-9]|1[0-2])/((?:19|20)\d{2})\b"
        ).unwrap(),
        re_slash_date_short: Regex::new(
            r"\b(0?[1-9]|[12]\d|3[01])/(0?[1-9]|1[0-2])\b"
        ).unwrap(),
        // Card expiry `MM/YY` (`08/27`, `11/29`)
        re_expiry_mmyy: Regex::new(
            r"\b(0[1-9]|1[0-2])/(2[4-9]|3[0-9]|4[0-9])\b"
        ).unwrap(),
        re_dot_date_full: Regex::new(
            r"\b(0?[1-9]|[12]\d|3[01])\.(0?[1-9]|1[0-2])\.((?:19|20)\d{2})\b"
        ).unwrap(),
        re_dot_date_short: Regex::new(
            r"\b(0?[1-9]|[12]\d|3[01])\.(0?[1-9]|1[0-2])\."
        ).unwrap(),
        re_intl_phone: Regex::new(
            r"\+(\d{1,3})((?:[\s.\-]\(?\d{1,9}\)?){2,6})\b"
        ).unwrap(),
        re_nat_zero_phone: Regex::new(
            r"\b(0\d{1,4})((?:[\s\-]\d{2,8}){1,5})\b"
        ).unwrap(),
        re_grouped_id: Regex::new(
            r"\b(\d{2,4}(?:\s+\d{1,4}){2,5})\b"
        ).unwrap(),
        re_tracking_code: Regex::new(
            r"\b(?:1Z(?:\s+[A-Z0-9]{2,4}){2,6}|[A-Z]{2}\s+\d{3,4}(?:\s+\d{3,4}){1,3}(?:\s+[A-Z]{2})?)\b"
        ).unwrap(),
        // Hyphenated alphanumeric codes (`AB-4471-Z`, `X7K-29Q`, `4F-8H-2Q`, `7X-19`, `IC-2042`, `KX-300`)
        re_hyphen_code: Regex::new(
            r"\b([A-Z0-9]{1,5}(?:-[A-Z0-9]{1,6})+)\b"
        ).unwrap(),
        // License plate / serial code with 3+ letter/digit runs (`KTR7A38`, `AB12CD34`)
        re_plate_code: Regex::new(
            r"\b([A-Z]{2,4}\d{1,3}[A-Z]{1,3}\d{1,4})\b"
        ).unwrap(),
        // `#773102`, `#A12`, `#B7`, `#KX-300`
        re_hash_code: Regex::new(r"#([A-Z0-9]+(?:-[A-Z0-9]+)*)\b").unwrap(),
        re_long_id: Regex::new(r"\b(\d{6,16})\b").unwrap(),
        re_leading_zero: Regex::new(r"\b(0\d{1,9})\b").unwrap(),
    })
}

fn is_pronounceable_tld_or_ext(s: &str) -> bool {
    matches!(
        s.to_ascii_lowercase().as_str(),
        "com"
            | "org"
            | "net"
            | "edu"
            | "gov"
            | "info"
            | "app"
            | "dev"
            | "shop"
            | "cloud"
            | "tech"
            | "site"
            | "online"
            | "store"
            | "blog"
            | "news"
            | "page"
            | "link"
            | "conf"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "zip"
            | "tar"
            | "log"
            | "doc"
            | "docx"
            | "wav"
            | "flac"
            | "gif"
            | "webp"
            | "bin"
            | "env"
            | "ini"
            | "iso"
            | "bit"
    )
}

fn speak_identifier_token(tok: &str, cfg: &HardTextLang, is_tld_or_ext: bool) -> String {
    if tok.is_empty() {
        return String::new();
    }
    if is_tld_or_ext {
        if is_pronounceable_tld_or_ext(tok) {
            return tok.to_ascii_lowercase();
        }
        return cfg.spell_letters(tok);
    }
    if tok.bytes().all(|b| b.is_ascii_digit()) {
        if tok.starts_with('0') || tok.len() >= 4 {
            return cfg.digit_words(tok);
        }
        return (cfg.int_to_words)(tok.parse().unwrap_or(0));
    }
    // Short mixed tokens like `v3`, `2x`, `3kTx9Q` (URL slug/shortlink token with mixed case+digits)
    let has_dig = tok.bytes().any(|b| b.is_ascii_digit());
    let has_alpha = tok.bytes().any(|b| b.is_ascii_alphabetic());
    if has_dig && has_alpha {
        let has_upper_mid = tok[1..].bytes().any(|b| b.is_ascii_uppercase());
        if has_upper_mid {
            // Shortlink / random token like `3kTx9Q` -> read character-by-character
            return cfg.speak_code_segment(tok);
        }
        let mut parts = Vec::new();
        let bytes = tok.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let s = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let d = &tok[s..i];
                if d.starts_with('0') || d.len() >= 4 {
                    parts.push(cfg.digit_words(d));
                } else {
                    parts.push((cfg.int_to_words)(d.parse().unwrap_or(0)));
                }
            } else {
                let s = i;
                while i < bytes.len() && !bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let w = &tok[s..i];
                if w.len() == 1 {
                    parts.push(cfg.letter_name(w.chars().next().unwrap()));
                } else {
                    parts.push(w.to_string());
                }
            }
        }
        return parts.join(" ");
    }
    if tok.len() == 1 && tok.as_bytes()[0].is_ascii_alphabetic() {
        return cfg.letter_name(tok.chars().next().unwrap());
    }
    tok.to_string()
}

fn speak_delimited_ident(s: &str, cfg: &HardTextLang, last_dot_is_ext: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let last_dot = if last_dot_is_ext { s.rfind('.') } else { None };
    let mut start = 0usize;
    let bytes = s.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        let sym = match b {
            b'/' => Some(cfg.slash),
            b'.' => Some(cfg.dot),
            b'_' => Some(cfg.underscore),
            b'-' => Some(cfg.dash),
            b'@' => Some(cfg.at),
            b':' => Some(cfg.colon),
            _ => None,
        };
        if let Some(sym_word) = sym {
            if idx > start {
                let is_ext = last_dot.is_some_and(|ld| start == ld + 1);
                out.push(speak_identifier_token(&s[start..idx], cfg, is_ext));
            }
            out.push(sym_word.to_string());
            start = idx + 1;
        }
    }
    if start < s.len() {
        let is_ext = last_dot.is_some_and(|ld| start == ld + 1);
        out.push(speak_identifier_token(&s[start..], cfg, is_ext));
    }
    out.into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn speak_url(raw: &str, cfg: &HardTextLang) -> String {
    let mut out = Vec::new();
    let rest = if let Some(r) = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("HTTPS://"))
    {
        out.push(cfg.spell_letters("https"));
        out.push(cfg.colon.to_string());
        out.push(cfg.slash.to_string());
        out.push(cfg.slash.to_string());
        r
    } else if let Some(r) = raw
        .strip_prefix("http://")
        .or_else(|| raw.strip_prefix("HTTP://"))
    {
        out.push(cfg.spell_letters("http"));
        out.push(cfg.colon.to_string());
        out.push(cfg.slash.to_string());
        out.push(cfg.slash.to_string());
        r
    } else {
        raw
    };
    let rest = rest.trim_end_matches('/');
    if let Some((host, path)) = rest.split_once('/') {
        out.push(speak_delimited_ident(host, cfg, true));
        if !path.is_empty() {
            out.push(cfg.slash.to_string());
            out.push(speak_delimited_ident(path, cfg, false));
        }
    } else {
        out.push(speak_delimited_ident(rest, cfg, true));
    }
    out.join(" ")
}

pub(crate) fn preceded_by_any_word(prefix: &str, words: &[&str]) -> bool {
    let trimmed = prefix.trim_end();
    if trimmed.is_empty() || trimmed.len() == prefix.len() {
        return false;
    }
    let last_word = trimmed
        .rsplit(|c: char| !c.is_alphabetic() && c != '\'')
        .next()
        .unwrap_or("");
    if last_word.is_empty() {
        return false;
    }
    let lower = last_word.to_lowercase();
    words.iter().any(|w| *w == lower)
}

fn followed_by_currency_or_unit(rest: &str) -> bool {
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    let first = trimmed.chars().next().unwrap();
    if matches!(first, '€' | '$' | '£' | '¥' | '%' | '°') {
        return true;
    }
    let w: String = trimmed
        .chars()
        .take_while(|c| c.is_alphabetic() || *c == 'č' || *c == 'Č')
        .collect();
    matches!(
        w.to_lowercase().as_str(),
        "euro"
            | "euros"
            | "dollar"
            | "dollars"
            | "dólar"
            | "dólares"
            | "real"
            | "reais"
            | "kč"
            | "korun"
            | "koruny"
            | "pound"
            | "pounds"
            | "libra"
            | "libras"
            | "pfund"
            | "chf"
            | "usd"
            | "eur"
            | "gbp"
            | "km"
            | "kg"
            | "hektarů"
            | "hectares"
            | "kilometers"
            | "kilometres"
            | "kilomètres"
            | "kilómetros"
            | "quilômetros"
            | "kilometer"
            | "kilometrů"
            | "million"
            | "millions"
            | "billion"
            | "billions"
            | "mil"
            | "mld"
            | "mio"
            | "mrd"
            | "tsd"
            | "milliard"
            | "milliards"
    )
}

fn is_space_thousands_shape(s: &str) -> bool {
    let groups: Vec<&str> = s.split_whitespace().collect();
    if groups.len() < 2 {
        return false;
    }
    groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3)
}

fn speak_version_parts(ver: &str, cfg: &HardTextLang) -> String {
    ver.split('.')
        .map(|part| {
            if part.len() > 1 && part.starts_with('0') {
                cfg.digit_words(part)
            } else {
                (cfg.int_to_words)(part.parse().unwrap_or(0))
            }
        })
        .collect::<Vec<_>>()
        .join(&format!(" {} ", cfg.version_dot))
}

/// Pass 1: URLs, emails, bare domains (with paths), filepaths, filenames, dotted versions & IPs.
pub(crate) fn normalize_web_files_versions(text: &str, cfg: &HardTextLang) -> String {
    let r = common_res();

    // 1a. Full URLs (`https://...`, `http://...`, `www....`)
    let s = r
        .re_url
        .replace_all(text, |c: &Captures| {
            let full = &c[0];
            let trimmed = full.trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
            let trail = &full[trimmed.len()..];
            format!("{}{trail}", speak_url(trimmed, cfg))
        })
        .into_owned();

    // 1b. Emails
    let s = r
        .re_email
        .replace_all(&s, |c: &Captures| {
            let user = speak_delimited_ident(&c[1], cfg, false);
            let host = speak_delimited_ident(&c[2], cfg, true);
            format!("{user} {} {host}", cfg.at)
        })
        .into_owned();

    // 1c. Bare domains with optional paths (`gradium.sh/docs`, `bit.ly/3kTx9Q`, `status.example.com`)
    // Run BEFORE `re_filename` so `gradium.sh/docs` isn't split at `.sh`!
    let s = replace_bounded(
        &r.re_bare_domain,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c == '@' || c == '/')
                && !next_char(src, end).is_some_and(|c| c == '\'')
        },
        |c| {
            let full = &c[0];
            let trimmed = full.trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
            let trail = &full[trimmed.len()..];
            format!("{}{trail}", speak_url(trimmed, cfg))
        },
    );

    // 1d. Filepaths (`/var/log/app/error.log`, `Documents/backup_2026.zip`)
    let s = replace_bounded(
        &r.re_filepath,
        &s,
        |src, start, _| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || matches!(c, '@' | ':'))
        },
        |c| {
            let full = &c[0];
            let trimmed = full.trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
            let trail = &full[trimmed.len()..];
            format!("{}{trail}", speak_delimited_ident(trimmed, cfg, true))
        },
    );

    // 1e. Standalone filenames (`report_final_v3.pdf`, `logo_dark@2x.png`, `nginx.conf`)
    let s = replace_bounded(
        &r.re_filename,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(|c| c == '/' || c == '@'),
        |c| {
            let stem = speak_delimited_ident(&c[1], cfg, false);
            let ext = speak_identifier_token(&c[2], cfg, true);
            format!("{stem} {} {ext}", cfg.dot)
        },
    );

    // 1f. 3+ part dotted versions & IPv4 addresses (`2.4.1`, `v2.4.1`, `10.0.19045`, `3.0.0.4.388`, `6.5.0-14`)
    // Run BEFORE `re_version_ctx` so `v2.4.1.` isn't partially matched by 2-part `v2.4`!
    let s = replace_bounded(
        &r.re_version_3plus,
        &s,
        |src, start, end| {
            if prev_char(src, start)
                .is_some_and(|c| c == '/' || c == '.' || c.is_ascii_alphanumeric())
            {
                return false;
            }
            if next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
                || next_is_dot_alnum(src, end)
            {
                return false;
            }
            let matched = &src[start..end];
            if !matched.starts_with(['v', 'V']) && !matched.contains('-') {
                let parts: Vec<&str> = matched.split('.').collect();
                if parts.len() == 3 && parts[2].len() == 4 {
                    if let (Ok(d), Ok(m), Ok(y)) = (
                        parts[0].parse::<u32>(),
                        parts[1].parse::<u32>(),
                        parts[2].parse::<u32>(),
                    ) {
                        if (1..=31).contains(&d)
                            && (1..=12).contains(&m)
                            && (1900..=2099).contains(&y)
                        {
                            return false;
                        }
                    }
                }
            }
            true
        },
        |c| {
            let mut out = String::new();
            if c.get(1).is_some() {
                out.push_str(&cfg.letter_name('V'));
                out.push(' ');
            }
            out.push_str(&speak_version_parts(&c[2], cfg));
            if let Some(suf) = c.get(3) {
                out.push(' ');
                out.push_str(cfg.dash);
                out.push(' ');
                out.push_str(&speak_identifier_token(suf.as_str(), cfg, false));
            }
            out
        },
    );

    // 1g. Context-gated 2-part versions (`version 2.4`, `v2.4`, `v. 1.8`)
    replace_bounded(
        &r.re_version_ctx,
        &s,
        |src, _, end| {
            !next_char(src, end).is_some_and(|c| c.is_ascii_digit()) && !next_is_dot_alnum(src, end)
        },
        |c| {
            let label = &c[1];
            let spoken_label =
                if label.eq_ignore_ascii_case("v") || label.eq_ignore_ascii_case("v.") {
                    cfg.letter_name('V')
                } else {
                    label.to_string()
                };
            let ver = format!("{}.{}", &c[2], &c[3]);
            format!("{spoken_label} {}", speak_version_parts(&ver, cfg))
        },
    )
}

/// Pass 2: Numeric dates (ISO `YYYY-MM-DD`, slash `DD/MM/YYYY` & `DD/MM`, `MM/YY` expiry,
/// dot `DD.MM.YYYY` & `DD.MM.`, plus 3-part numeric slash references like `2026/0917/44`).
pub(crate) fn normalize_numeric_dates(
    text: &str,
    cfg: &HardTextLang,
    allow_en_mdy_fallback: bool,
) -> String {
    let r = common_res();

    // 2a. ISO YYYY-MM-DD
    let s = replace_bounded(
        &r.re_iso_date,
        text,
        |src, start, end| {
            !prev_char(src, start)
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
                && !next_char(src, end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '/')
        },
        |c| {
            let y: i128 = c[1].parse().unwrap_or(2000);
            let m: u32 = c[2].parse().unwrap_or(1);
            let d: u32 = c[3].parse().unwrap_or(1);
            let start = c.get(0).unwrap().start();
            (cfg.format_date)(d, m, Some(y), &text[..start])
        },
    );

    // 2b. 3-part slash numeric reference (`2026/0917/44`)
    let s = replace_bounded(
        &r.re_slash_ref,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
        },
        |c| {
            format!(
                "{} {} {} {} {}",
                cfg.digit_words(&c[1]),
                cfg.slash,
                cfg.digit_words(&c[2]),
                cfg.slash,
                cfg.digit_words(&c[3])
            )
        },
    );

    // 2c. Full slash date DD/MM/YYYY
    let s = replace_bounded(
        &r.re_slash_date_full,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
        },
        |c| {
            let a: u32 = c[1].parse().unwrap_or(1);
            let b: u32 = c[2].parse().unwrap_or(1);
            let y: i128 = c[3].parse().unwrap_or(2000);
            let (d, m) = if allow_en_mdy_fallback && a <= 12 && b > 12 {
                (b, a)
            } else {
                (a, b)
            };
            let start = c.get(0).unwrap().start();
            (cfg.format_date)(d, m, Some(y), &s[..start])
        },
    );

    // 2d. Full dot date DD.MM.YYYY (allow sentence-ending period!)
    let s = replace_bounded(
        &r.re_dot_date_full,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '.')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
                && !next_is_dot_alnum(src, end)
        },
        |c| {
            let d: u32 = c[1].parse().unwrap_or(1);
            let m: u32 = c[2].parse().unwrap_or(1);
            let y: i128 = c[3].parse().unwrap_or(2000);
            let start = c.get(0).unwrap().start();
            (cfg.format_date)(d, m, Some(y), &s[..start])
        },
    );

    // 2e. Card expiry MM/YY (`08/27`, `11/29`)
    let s = replace_bounded(
        &r.re_expiry_mmyy,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
        },
        |c| format!("{}, {}", cfg.digit_words(&c[1]), cfg.digit_words(&c[2])),
    );

    // 2f. Short slash date DD/MM (preserves proper fractions `1/2`, `3/4` and `24/7`)
    let s = replace_bounded(
        &r.re_slash_date_short,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
                || next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == '/')
            {
                return false;
            }
            let matched = &src[start..end];
            if matched == "24/7" {
                return false;
            }
            let (a_s, b_s) = matched.split_once('/').unwrap();
            let a: u32 = a_s.parse().unwrap_or(0);
            let b: u32 = b_s.parse().unwrap_or(0);
            if !(1..=31).contains(&a) || !(1..=12).contains(&b) {
                return false;
            }
            // Zero-padded (`09/10`, `14/03`), day > 12 (`31/12`), or improper-fraction
            // pair with 2-digit day/month (`12/10`, `12/11`, `11/10`)
            if a_s.starts_with('0') || b_s.starts_with('0') || a > 12 || (a >= 10 && b >= 10) {
                return true;
            }
            preceded_by_any_word(&src[..start], cfg.date_preps)
        },
        |c| {
            let d: u32 = c[1].parse().unwrap_or(1);
            let m: u32 = c[2].parse().unwrap_or(1);
            let start = c.get(0).unwrap().start();
            (cfg.format_date)(d, m, None, &s[..start])
        },
    );

    // 2g. Short dot date DD.MM. (`am 14.03.`, `am 09.10.`)
    replace_bounded(
        &r.re_dot_date_short,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '.')
                || next_char(src, end).is_some_and(|c| c.is_ascii_digit() || c == '.')
            {
                return false;
            }
            let matched = &src[start..end - 1];
            let Some((a_s, b_s)) = matched.split_once('.') else {
                return false;
            };
            let a: u32 = a_s.parse().unwrap_or(0);
            let b: u32 = b_s.parse().unwrap_or(0);
            if !(1..=31).contains(&a) || !(1..=12).contains(&b) {
                return false;
            }
            a_s.starts_with('0')
                || b_s.starts_with('0')
                || a > 12
                || preceded_by_any_word(&src[..start], cfg.date_preps)
        },
        |c| {
            let d: u32 = c[1].parse().unwrap_or(1);
            let m: u32 = c[2].parse().unwrap_or(1);
            let start = c.get(0).unwrap().start();
            let end = c.get(0).unwrap().end();
            let rest = &s[end..];
            let keep_dot = rest.trim().is_empty()
                || (rest.starts_with(' ')
                    && rest
                        .trim_start()
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_uppercase()));
            let formatted = (cfg.format_date)(d, m, None, &s[..start]);
            if keep_dot {
                format!("{formatted}.")
            } else {
                formatted
            }
        },
    )
}

/// Pass 3: Tracking codes, `#code`, hyphenated alphanumeric codes, license plates,
/// international & national phone numbers, grouped IDs, long IDs, and leading-zero codes.
pub(crate) fn normalize_codes_and_phones(text: &str, cfg: &HardTextLang) -> String {
    let r = common_res();

    // 3a. Multi-token tracking codes (`1Z 999 AA1 01 2345 6784`, `RR 123 456 789 GB`)
    let s = r
        .re_tracking_code
        .replace_all(text, |c: &Captures| {
            c[0].split_whitespace()
                .map(|tok| cfg.speak_code_segment(tok))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .into_owned();

    // 3b. `#code` (`#773102`, `#A12`, `#B7`, `#KX-300`, `#7`)
    let s = replace_bounded(
        &r.re_hash_code,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(|c| c.is_alphanumeric()),
        |c| {
            let body = &c[1];
            let spoken = if body.bytes().all(|b| b.is_ascii_digit()) {
                if body.len() >= 5 || (body.len() >= 2 && body.starts_with('0')) {
                    cfg.digit_words(body)
                } else {
                    (cfg.int_to_words)(body.parse().unwrap_or(0))
                }
            } else {
                body.split('-')
                    .map(|seg| cfg.speak_code_segment(seg))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!("{} {spoken}", cfg.number_word)
        },
    );

    // 3c. Hyphenated alphanumeric codes (`AB-4471-Z`, `X7K-29Q`, `4F-8H-2Q`, `7X-19`, `IC-2042`)
    let s = replace_bounded(
        &r.re_hyphen_code,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '-')
                || next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == '-')
            {
                return false;
            }
            let m = &src[start..end];
            // Must contain at least one uppercase letter AND at least one digit
            if !m.bytes().any(|b| b.is_ascii_digit()) || !m.bytes().any(|b| b.is_ascii_uppercase())
            {
                return false;
            }
            // Skip well-known pronounceable hyphenated names like `COVID-19`
            if m.starts_with("COVID-") {
                return false;
            }
            true
        },
        |c| {
            c[1].split('-')
                .map(|seg| cfg.speak_code_segment(seg))
                .collect::<Vec<_>>()
                .join(", ")
        },
    );

    // 3d. License plates / alternating alphanumeric serials (`KTR7A38`)
    let s = replace_bounded(
        &r.re_plate_code,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric())
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| cfg.speak_code_segment(&c[1]),
    );

    // 3e. International phone numbers (`+33 6 77 90 04 56`, `+49 69 96011100`, `+55 31 3296-0111`)
    let s = replace_bounded(
        &r.re_intl_phone,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_alphanumeric())
                || next_char(src, end).is_some_and(|c| c.is_alphanumeric())
            {
                return false;
            }
            src[start..end].bytes().filter(u8::is_ascii_digit).count() >= 7
        },
        |c| {
            let cc = cfg.digit_words(&c[1]);
            let groups: Vec<String> = c[2]
                .split(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '.' | '(' | ')'))
                .filter(|g| !g.is_empty())
                .map(|g| cfg.digit_words(g))
                .collect();
            format!("{} {cc}, {}", cfg.plus, groups.join(", "))
        },
    );

    // 3f. National leading-zero phone numbers (`020 7946 0018`, `01 42 68 53 00`, `030 79460018`)
    let s = replace_bounded(
        &r.re_nat_zero_phone,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '+')
                || next_char(src, end).is_some_and(|c| c.is_alphanumeric())
            {
                return false;
            }
            src[start..end].bytes().filter(u8::is_ascii_digit).count() >= 7
        },
        |c| {
            let mut groups = vec![cfg.digit_words(&c[1])];
            for g in c[2]
                .split(|ch: char| ch.is_whitespace() || ch == '-')
                .filter(|g| !g.is_empty())
            {
                groups.push(cfg.digit_words(g));
            }
            groups.join(", ")
        },
    );

    // 3g. Grouped policy / tracking / 9-digit national phone numbers
    let s = replace_bounded(
        &r.re_grouped_id,
        &s,
        |src, start, end| {
            if prev_char(src, start)
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '+' | '$' | '€' | '£'))
                || next_char(src, end)
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, ',' | '.'))
            {
                return false;
            }
            let matched = &src[start..end];
            let total_digits = matched.bytes().filter(u8::is_ascii_digit).count();
            if total_digits < 7 || followed_by_currency_or_unit(&src[end..]) {
                return false;
            }
            if !is_space_thousands_shape(matched) {
                return true;
            }
            total_digits == 9 && !matched.ends_with("000")
        },
        |c| {
            c[1].split_whitespace()
                .map(|g| cfg.digit_words(g))
                .collect::<Vec<_>>()
                .join(", ")
        },
    );

    // 3h. Short 6-digit helpline numbers when preceded by phone context (`die 116 117`)
    static RE_HELPLINE: OnceLock<Regex> = OnceLock::new();
    let re_helpline = RE_HELPLINE.get_or_init(|| Regex::new(r"\b(\d{3})\s+(\d{3})\b").unwrap());
    let s = replace_bounded(
        re_helpline,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| c.is_alphanumeric())
                || next_char(src, end)
                    .is_some_and(|c| c.is_alphanumeric() || matches!(c, ',' | '.'))
            {
                return false;
            }
            let matched = &src[start..end];
            !matched.ends_with("000")
                && !followed_by_currency_or_unit(&src[end..])
                && preceded_by_any_word(&src[..start], cfg.phone_preps)
        },
        |c| format!("{}, {}", cfg.digit_words(&c[1]), cfg.digit_words(&c[2])),
    );

    // 3i. Long unbroken 6+ digit order/reference IDs (`48213907`, `773102`)
    let s = replace_bounded(
        &r.re_long_id,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, '$' | '€' | '£' | '¥' | '.' | ',' | '+' | '-')
            }) {
                return false;
            }
            if next_char(src, end).is_some_and(|c| c.is_alphanumeric() || matches!(c, '.' | ',')) {
                return false;
            }
            let d = &src[start..end];
            !d.ends_with("000") && !followed_by_currency_or_unit(&src[end..])
        },
        |c| cfg.digit_words(&c[1]),
    );

    // 3j. Leading-zero codes (`00412`, `07` standalone — guarding against `30 000`, `1 010`, `50 000`)
    replace_bounded(
        &r.re_leading_zero,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, ':' | '.' | ',' | '/' | '+' | '-')
            }) || next_char(src, end)
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, ':' | '.' | ',' | '/' | '%'))
            {
                return false;
            }
            if end - start == 3 {
                let before = src[..start].trim_end_matches([' ', '\u{00A0}', '\u{202F}']);
                if before.len() < start && before.as_bytes().last().is_some_and(u8::is_ascii_digit)
                {
                    return false;
                }
            }
            true
        },
        |c| cfg.digit_words(&c[1]),
    )
}

/// Pass 4: Numeric ranges (`3-5`, `10-15`, `80-100`, `9-5`).
/// Expands ONLY the left number and connector so any suffix (`%`, `km/h`, `°C`, `€`, `h`, `Uhr`)
/// attached to the right number is still handled by downstream unit/currency/percent passes.
pub(crate) fn normalize_numeric_ranges(
    text: &str,
    range_word: &str,
    score_when_desc: bool,
    decimal_fn: fn(&str) -> String,
) -> String {
    static RE_RANGE: OnceLock<Regex> = OnceLock::new();
    let re = RE_RANGE
        .get_or_init(|| Regex::new(r"(\d+(?:[,.]\d+)?)\s*[-–—]\s*(\d+(?:[,.]\d+)?)").unwrap());
    replace_bounded(
        re,
        text,
        |src, start, end| {
            if prev_char(src, start).is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, '-' | '–' | '—' | ':' | '/' | '.')
            }) {
                return false;
            }
            if next_char(src, end).is_some_and(|c| {
                c.is_alphanumeric() || matches!(c, '-' | '–' | '—' | ':' | '/' | '.')
            }) {
                return false;
            }
            let matched = &src[start..end];
            if let Some((_, rhs)) = matched.split_once(['-', '–', '—']) {
                let rhs = rhs.trim();
                if rhs.len() >= 2
                    && rhs.starts_with('0')
                    && !rhs.starts_with("0.")
                    && !rhs.starts_with("0,")
                {
                    return false;
                }
            }
            true
        },
        |c| {
            let a_s = &c[1];
            let b_s = &c[2];
            let a_f: f64 = a_s.replace(',', ".").parse().unwrap_or(0.0);
            let b_f: f64 = b_s.replace(',', ".").parse().unwrap_or(0.0);
            let left = decimal_fn(a_s);
            if score_when_desc && a_f > b_f {
                format!("{left} {b_s}")
            } else {
                format!("{left} {range_word} {b_s}")
            }
        },
    )
}

pub(crate) struct MathFracWords {
    pub and_half: &'static str,
    pub half: &'static str,
    pub quarter: &'static str,
    pub three_quarters: &'static str,
    pub third: &'static str,
    pub two_thirds: &'static str,
    pub plus: &'static str,
    pub minus: &'static str,
    pub times: &'static str,
    pub by: &'static str,
    pub equals: &'static str,
    pub plus_minus: &'static str,
    pub gte: &'static str,
    pub lte: &'static str,
}

struct MathRes {
    mixed_half: Regex,
    ascii_frac: Regex,
    pm: Regex,
    plus: Regex,
    minus: Regex,
    dim_x: Regex,
    num_x: Regex,
    x_num: Regex,
    times: Regex,
    eq_num: Regex,
    eq_word: Regex,
}

/// Pass 5: Unicode & ASCII common fractions (`1½`, `½`, `¾`, `1/4`, `3/4`, `1/3`),
/// comparisons (`≥`, `≤`), multiplication (`2×`, `×2`, `A × B`), and arithmetic (`+`, `-`, `=`, `±`).
pub(crate) fn normalize_fractions_and_math(
    text: &str,
    w: &MathFracWords,
    expand_ascii_fracs: bool,
) -> String {
    static RES: OnceLock<MathRes> = OnceLock::new();
    let r = RES.get_or_init(|| MathRes {
        mixed_half: Regex::new(r"(\d+)½").unwrap(),
        ascii_frac: Regex::new(r"\b(1/2|1/3|2/3|1/4|3/4)\b").unwrap(),
        pm: Regex::new(r"±\s*(\d)").unwrap(),
        plus: Regex::new(r"(\d)\s+\+\s+(\d)").unwrap(),
        minus: Regex::new(r"(\d)\s+-\s+(\d)").unwrap(),
        dim_x: Regex::new(r"\s+×\s+").unwrap(),
        num_x: Regex::new(r"(\d+(?:[,.]\d+)?)×").unwrap(),
        x_num: Regex::new(r"×(\d+(?:[,.]\d+)?)").unwrap(),
        times: Regex::new(r"(\d)\s*×\s*(\d)").unwrap(),
        eq_num: Regex::new(r"(\d)\s*=\s*(-?\d)").unwrap(),
        eq_word: Regex::new(r"\s+=\s+").unwrap(),
    });
    let s = r
        .mixed_half
        .replace_all(text, |c: &Captures| format!("{} {}", &c[1], w.and_half))
        .into_owned();
    let s = if expand_ascii_fracs {
        replace_bounded(
            &r.ascii_frac,
            &s,
            |src, start, end| {
                !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '/')
                    && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == '/')
            },
            |c| match &c[1] {
                "1/2" => w.half.to_string(),
                "1/3" => w.third.to_string(),
                "2/3" => w.two_thirds.to_string(),
                "1/4" => w.quarter.to_string(),
                _ => w.three_quarters.to_string(),
            },
        )
    } else {
        s
    };
    let s = s
        .replace('½', w.half)
        .replace('¼', w.quarter)
        .replace('¾', w.three_quarters)
        .replace('⅓', w.third)
        .replace('⅔', w.two_thirds)
        .replace('≥', &format!(" {} ", w.gte))
        .replace('≤', &format!(" {} ", w.lte));
    let s =
        r.pm.replace_all(&s, |c: &Captures| format!("{} {}", w.plus_minus, &c[1]))
            .into_owned();
    let s = r
        .plus
        .replace_all(&s, |c: &Captures| format!("{} {} {}", &c[1], w.plus, &c[2]))
        .into_owned();
    let s = r
        .minus
        .replace_all(&s, |c: &Captures| {
            format!("{} {} {}", &c[1], w.minus, &c[2])
        })
        .into_owned();
    let s = r
        .times
        .replace_all(&s, |c: &Captures| {
            format!("{} {} {}", &c[1], w.times, &c[2])
        })
        .into_owned();
    let s = r
        .num_x
        .replace_all(&s, |c: &Captures| format!("{} {}", &c[1], w.times))
        .into_owned();
    let s = r
        .x_num
        .replace_all(&s, |c: &Captures| format!("{} {}", w.times, &c[1]))
        .into_owned();
    let s = r.dim_x.replace_all(&s, format!(" {} ", w.by)).into_owned();
    let s = r
        .eq_num
        .replace_all(&s, |c: &Captures| {
            format!("{} {} {}", &c[1], w.equals, &c[2])
        })
        .into_owned();
    r.eq_word
        .replace_all(&s, format!(" {} ", w.equals))
        .into_owned()
}

/// Zero-padded numeric hyphen codes (`2026-0417`) that are neither ISO dates nor ranges.
pub(crate) fn normalize_zero_padded_hyphen_codes(text: &str, cfg: &HardTextLang) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\b(\d{2,4})-(0\d{2,6})\b").unwrap());
    replace_bounded(
        re,
        text,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '-')
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == '-')
        },
        |c| format!("{}, {}", cfg.digit_words(&c[1]), cfg.digit_words(&c[2])),
    )
}

/// Compact product/model codes like `S24`, `PS5`, `X1`, `T2`, `8a` (excluding `1080p`, `720p`, `H264`, `32B`, `Suite 402BC`).
pub(crate) fn normalize_short_model_codes(text: &str, cfg: &HardTextLang) -> String {
    static RE_MODEL: OnceLock<Regex> = OnceLock::new();
    // 1-2 uppercase letters + 1-2 digits (e.g. S24, PS5, X1, T2, B12, A4, D1)
    let re = RE_MODEL.get_or_init(|| Regex::new(r"\b([A-Z]{1,2})(\d{1,2})\b").unwrap());
    replace_bounded(
        re,
        text,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric())
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| {
            let letters = cfg.spell_letters(&c[1]);
            let num = (cfg.int_to_words)(c[2].parse().unwrap_or(0));
            format!("{letters} {num}")
        },
    )
}
