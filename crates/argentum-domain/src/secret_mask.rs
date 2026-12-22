// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Hides values that look like secrets in a command shown to the owner.
//!
//! This is for reading, not for safety decisions: approvals always show the
//! exact command. It works by pattern, so a secret in an unusual place can
//! still show. A harmless value that looks like a secret may be hidden.

/// What a hidden value is shown as.
pub const MASK: &str = "***";

/// Prefixes of widely used provider and service keys.
const KEY_PREFIXES: &[&str] = &[
    "sk-",
    "sk_",
    "rk_",
    "pk_live_",
    "xai-",
    "gsk_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "hf_",
    "npm_",
    "pypi-",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "AIza",
    "AKIA",
    "ASIA",
    "eyJ",
];
/// Key characters needed after a prefix, so `sk-learn` stays readable.
const MIN_KEY_BODY: usize = 12;
/// A run of letters and digits at least this long, with upper case, lower case
/// and digits, reads as a key. Hex digests have one case and stay readable.
const MIN_RANDOM_RUN: usize = 32;

/// Parts of a name that say its value is a secret.
const SECRET_NAMES: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "apikey",
    "accesskey",
    "privatekey",
    "accountkey",
    "authkey",
    "signingkey",
    "credential",
    "connectionstring",
    "cookie",
];
/// Names that are a secret only as a whole word.
const SECRET_WORDS: &[&str] = &["pass", "pwd", "pat", "auth", "key", "sig", "signature"];

/// True for a name such as `API_TOKEN`, `--client-secret` or `$env:DB_PASSWORD`.
fn names_a_secret(name: &str) -> bool {
    let name = name.rsplit([':', '.']).next().unwrap_or(name);
    let squashed: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    // Counts and limits are about tokens, not secrets.
    if ["maxtokens", "tokens", "tokenlimit", "tokencount"]
        .iter()
        .any(|harmless| squashed.ends_with(harmless))
    {
        return false;
    }
    SECRET_NAMES.iter().any(|part| squashed.contains(part))
        || SECRET_WORDS.contains(&squashed.as_str())
}

/// One command line with the values that look like secrets hidden.
#[must_use]
pub fn mask_command(text: &str) -> String {
    let text = mask_key_blocks(text);
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    // The next word is the value of a flag or header named before it.
    let mut hide_next = false;
    // The next word is a `user:password` pair.
    let mut pair_next = false;
    while !rest.is_empty() {
        let gap = rest.len() - rest.trim_start().len();
        out.push_str(&rest[..gap]);
        rest = &rest[gap..];
        let end = word_end(rest);
        let (word, after) = rest.split_at(end);
        rest = after;
        if word.is_empty() {
            break;
        }
        let bare = word.trim_matches(['"', '\'']);
        if matches!(bare, "|" | "||" | "&&" | ";" | "&") {
            hide_next = false;
            pair_next = false;
        }
        let scheme = matches!(
            bare.to_ascii_lowercase().as_str(),
            "bearer" | "basic" | "digest" | "token"
        );
        if hide_next && scheme {
            // `Authorization: Bearer` still waits for its value.
            out.push_str(word);
            continue;
        }
        if hide_next && !bare.is_empty() && !matches!(bare, "=" | ":") {
            hide_next = bare.starts_with('-') && bare.len() > 1 && names_a_secret(bare);
            if hide_next || (bare.starts_with("--") && bare.len() > 2) {
                // The flag had no value; this is another flag.
                out.push_str(&mask_word(word));
            } else {
                out.push_str(&hidden_like(word));
            }
            continue;
        }
        if pair_next {
            pair_next = false;
            if let Some((user, _)) = bare.split_once(':') {
                out.push_str(&format!("{user}:{MASK}"));
                continue;
            }
        }
        if hide_next {
            out.push_str(word);
            continue;
        }
        pair_next = matches!(bare, "-u" | "--user" | "--proxy-user");
        let flag = bare.starts_with('-') && !bare.contains(['=', ':']);
        let header = bare.ends_with(':') || bare.ends_with('=');
        let name = bare.trim_end_matches([':', '=']);
        let assigned = matches!(rest.trim_start().chars().next(), Some('='))
            && !rest.trim_start().starts_with("==");
        hide_next = (flag || header || assigned) && names_a_secret(name)
            || (header && name.to_ascii_lowercase().ends_with("authorization"))
            || bare.eq_ignore_ascii_case("bearer");
        out.push_str(&mask_word(word));
    }
    out
}

/// A program and its arguments on one line. Each argument is a whole value, so
/// a secret with spaces in it is hidden whole.
#[must_use]
pub fn mask_arguments(program: &str, args: &[String]) -> String {
    let mut line = mask_command(program);
    let mut hide_next = false;
    let mut pair_next = false;
    for arg in args {
        line.push(' ');
        let is_flag = arg.starts_with('-');
        if hide_next && !arg.starts_with("--") {
            line.push_str(MASK);
            hide_next = false;
            continue;
        }
        if pair_next {
            pair_next = false;
            if let Some((user, _)) = arg.split_once(':') {
                line.push_str(&format!("{user}:{MASK}"));
                continue;
            }
        }
        pair_next = matches!(arg.as_str(), "-u" | "--user" | "--proxy-user");
        hide_next = is_flag && !arg.contains(['=', ':']) && names_a_secret(arg);
        // `--password=two words` is one argument, so its value ends with it.
        match arg.split_once('=') {
            Some((name, value))
                if !value.is_empty()
                    && !name.contains(char::is_whitespace)
                    && !name.contains("://")
                    && names_a_secret(name) =>
            {
                line.push_str(&format!("{name}={MASK}"));
            }
            _ => line.push_str(&mask_command(arg)),
        }
    }
    line
}

/// The end of the first shell word: whitespace ends it, unless quoted.
fn word_end(text: &str) -> usize {
    let mut quote = None;
    for (index, character) in text.char_indices() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if matches!(character, '"' | '\'') && closes(&text[index + 1..], character) => {
                // A quoted text with several words is read word by word, so a
                // header or script inside it is masked and not hidden whole.
                quote = Some(character);
            }
            None if character.is_whitespace() => return index,
            None => {}
        }
        if quote.is_some() && character.is_whitespace() && !assigns_before(&text[..index]) {
            return index;
        }
    }
    text.len()
}

fn closes(text: &str, quote: char) -> bool {
    text.contains(quote)
}

/// True when the open quote is the value of a name, as in `PASSWORD="a b"`, or
/// starts the word, where the whole quoted text is one value.
fn assigns_before(word: &str) -> bool {
    let Some(open) = word.find(['"', '\'']) else {
        return false;
    };
    let before = &word[..open];
    before.is_empty() && !word[1..].contains([':', '=', '-', '/', '$'])
        || before.ends_with(['=', ':']) && names_a_secret(before.trim_end_matches(['=', ':']))
}

/// `***`, with the quotes and closing punctuation of the word it replaces.
fn hidden_like(word: &str) -> String {
    let (word, punctuation) = word.split_at(word.trim_end_matches([';', ',', ')']).len());
    let quote_start = word
        .chars()
        .next()
        .filter(|character| matches!(character, '"' | '\''));
    let quote_end = word
        .chars()
        .next_back()
        .filter(|character| matches!(character, '"' | '\'') && word.len() > 1);
    let mut hidden = String::new();
    hidden.extend(quote_start);
    hidden.push_str(MASK);
    hidden.extend(quote_end);
    hidden.push_str(punctuation);
    hidden
}

/// Hides the secret parts inside one word: assignments, web addresses and
/// key-shaped text.
fn mask_word(word: &str) -> String {
    let word = mask_address(word);
    let mut out = String::with_capacity(word.len());
    let mut start = 0;
    // Names and values inside a word, such as `a=b&token=c` or `{"key":"v"}`.
    while start < word.len() {
        let part = &word[start..];
        let Some(at) = part.find(['=', ':']) else {
            out.push_str(&mask_keys(part));
            return out;
        };
        let name_start = part[..at]
            .rfind(|character: char| {
                !(character.is_alphanumeric() || matches!(character, '_' | '-' | '.'))
                    && !matches!(character, '"' | '\'')
            })
            .map_or(0, |index| {
                index + part[index..].chars().next().map_or(1, char::len_utf8)
            });
        let name = part[name_start..at].trim_matches(['"', '\'']);
        let value = &part[at + 1..];
        let open = value
            .chars()
            .next()
            .filter(|character| matches!(character, '"' | '\''));
        let body = &value[open.map_or(0, char::len_utf8)..];
        let length = match open {
            Some(quote) => body.find(quote).unwrap_or(body.len()),
            None => body
                .find(['&', ',', ';', '"', '\'', '}', ')', '|'])
                .unwrap_or(body.len()),
        };
        let is_scheme = value.starts_with("//");
        if length > 0 && !is_scheme && names_a_secret(name) && !body.starts_with(MASK) {
            out.push_str(&mask_keys(&part[..=at]));
            out.extend(open);
            out.push_str(MASK);
            start += at + 1 + open.map_or(0, char::len_utf8) + length;
        } else {
            out.push_str(&mask_keys(&part[..=at]));
            start += at + 1;
        }
    }
    out
}

/// Hides the password in `scheme://user:password@host`.
fn mask_address(word: &str) -> String {
    let Some(scheme) = word.find("://") else {
        return word.to_owned();
    };
    let start = scheme + 3;
    let host_end = word[start..]
        .find(['/', '?', '#', '"', '\''])
        .map_or(word.len(), |index| start + index);
    let Some(at) = word[start..host_end].rfind('@') else {
        return word.to_owned();
    };
    let user = &word[start..start + at];
    let shown = match user.split_once(':') {
        Some((name, _)) => format!("{name}:{MASK}"),
        // A lone long name is usually a token.
        None if user.len() >= MIN_KEY_BODY => MASK.to_owned(),
        None => user.to_owned(),
    };
    format!("{}{shown}{}", &word[..start], &word[start + at..])
}

/// Hides key-shaped text wherever it stands in `text`.
fn mask_keys(text: &str) -> String {
    let key_char =
        |character: char| character.is_ascii_alphanumeric() || matches!(character, '-' | '_');
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let start = rest.find(key_char).unwrap_or(rest.len());
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = rest
            .find(|character| !key_char(character) && character != '.')
            .unwrap_or(rest.len());
        let run = &rest[..end];
        let prefixed = KEY_PREFIXES.iter().any(|prefix| {
            run.strip_prefix(prefix)
                .is_some_and(|body| body.len() >= MIN_KEY_BODY)
        });
        let random = run.split(['.', '-', '_']).any(|piece| {
            piece.len() >= MIN_RANDOM_RUN
                && piece.bytes().any(|byte| byte.is_ascii_uppercase())
                && piece.bytes().any(|byte| byte.is_ascii_lowercase())
                && piece.bytes().any(|byte| byte.is_ascii_digit())
        });
        out.push_str(if prefixed || random { MASK } else { run });
        rest = &rest[end..];
    }
    out
}

/// Hides everything from a private key header to its footer, or to the end.
fn mask_key_blocks(text: &str) -> String {
    let Some(start) = text.find("-----BEGIN ") else {
        return text.to_owned();
    };
    let after = &text[start..];
    let end = after
        .find("-----END ")
        .and_then(|footer| {
            let name = footer + "-----END ".len();
            after[name..].find("-----").map(|dashes| name + dashes + 5)
        })
        .unwrap_or(after.len());
    format!("{}{MASK}{}", &text[..start], &after[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_commands_stay_as_they_are() {
        for command in [
            "cargo test --workspace --locked -j 2",
            "git commit -s -m \"fix: keep the token count\"",
            "git show 3070ef82b6fe9319f1818dd9f210d1f961bf59a2 --stat",
            "npm run build && node dist/index.js --port=8080",
            "Get-ChildItem -Path C:\\Users -Recurse | Select-Object -First 5",
            "python -m pytest tests/test_auth.py -k login",
            "curl https://example.com/a?page=2&sort=asc",
            "llama-server --max-tokens 4096 --ctx-size 32768",
            "pip install sk-learn",
            "echo \"hello there world\"",
            "$a = 1; if ($a -eq 1) { 'yes' }",
            "docker run -p 8080:80 -v /a:/b image:latest",
        ] {
            assert_eq!(mask_command(command), command);
        }
    }

    #[test]
    fn secret_values_are_hidden_and_the_rest_stays() {
        for (command, shown) in [
            ("run --token=abc123", "run --token=***"),
            ("run --token abc123 --fast", "run --token *** --fast"),
            ("run --token --fast", "run --token --fast"),
            ("API_KEY=abc cargo run", "API_KEY=*** cargo run"),
            ("DB_PASSWORD=\"two words\" app", "DB_PASSWORD=\"***\" app"),
            (
                "$env:GITHUB_TOKEN = 'abc'; gh pr list",
                "$env:GITHUB_TOKEN = '***'; gh pr list",
            ),
            (
                "$env:GITHUB_TOKEN='abc'; gh pr list",
                "$env:GITHUB_TOKEN='***'; gh pr list",
            ),
            (
                "curl -H \"Authorization: Bearer abc.def\" https://example.com",
                "curl -H \"Authorization: Bearer ***\" https://example.com",
            ),
            (
                "curl -H 'X-Api-Key: abc' https://example.com",
                "curl -H 'X-Api-Key: ***' https://example.com",
            ),
            (
                "curl -u me:hunter2 https://example.com",
                "curl -u me:*** https://example.com",
            ),
            (
                "git clone https://me:hunter2@example.com/a.git",
                "git clone https://me:***@example.com/a.git",
            ),
            (
                "curl \"https://example.com/a?token=abc&page=2\"",
                "curl \"https://example.com/a?token=***&page=2\"",
            ),
            (
                "echo ghp_0123456789abcdefABCDEF > a.txt",
                "echo *** > a.txt",
            ),
            ("login aB3dE5gH7jK9mN1pQ3sT5vW7yZ9bC1dE", "login ***"),
            (
                "curl -d '{\"password\":\"hunter2\",\"user\":\"me\"}' x",
                "curl -d '{\"password\":\"***\",\"user\":\"me\"}' x",
            ),
        ] {
            assert_eq!(mask_command(command), shown, "{command}");
        }
        let key = "echo '-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----' > k";
        assert_eq!(mask_command(key), "echo '***' > k");
        assert_eq!(
            mask_command("x -----BEGIN RSA PRIVATE KEY-----\nabc"),
            "x ***"
        );
    }

    #[test]
    fn a_masked_command_masks_to_itself() {
        for command in [
            "run --token abc123 --fast",
            "curl -H \"Authorization: Bearer abc.def\" https://me:pw@example.com?key=1",
            "DB_PASSWORD=\"two words\" app",
        ] {
            let once = mask_command(command);
            assert_eq!(mask_command(&once), once);
        }
    }

    #[test]
    fn arguments_are_hidden_whole() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            mask_arguments("app", &args(&["--password", "two words", "go"])),
            "app --password *** go"
        );
        assert_eq!(
            mask_arguments("app", &args(&["--password=two words", "-v"])),
            "app --password=*** -v"
        );
        assert_eq!(
            mask_arguments("curl", &args(&["-H", "Authorization: Bearer abc"])),
            "curl -H Authorization: Bearer ***"
        );
        assert_eq!(
            mask_arguments("cargo", &args(&["test", "-p", "argentum-ui"])),
            "cargo test -p argentum-ui"
        );
    }

    #[test]
    fn odd_input_does_not_panic() {
        for text in [
            "",
            " ",
            "\"",
            "'",
            "=",
            "://@",
            "é=é",
            "--token",
            "\"é: \u{1f600}",
            "a:'",
        ] {
            let _ = mask_command(text);
            let _ = mask_arguments(text, &[text.to_owned(), text.to_owned()]);
        }
    }
}
