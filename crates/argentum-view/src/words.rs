// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Finding things by what is typed.

/// What is typed, as the words it consists of.
pub fn terms(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// Every word has to match the start of a word in the name or around it. Smaller is
/// better: names count more than what is around them.
pub fn rank(terms: &[String], name: &str, around: &str) -> Option<usize> {
    let (name, around) = (name.to_lowercase(), around.to_lowercase());
    let starts = |text: &str, term: &str| {
        // "v4.1" is one word, and so is what someone types with a hyphen in it.
        let inside = |c: char| c.is_alphanumeric() || c == '.';
        text.match_indices(term)
            .any(|(at, _)| !text[..at].ends_with(inside))
    };
    let mut rank = usize::from(!name.starts_with(terms.first()?.as_str()));
    for term in terms {
        if starts(&name, term) {
        } else if starts(&around, term) {
            rank += 10;
        } else {
            return None;
        }
    }
    Some(rank)
}
