// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The language servers of the code checks as text, for the command line and the
//! terminal shell.

use argentum_domain::code::CodeServer;

/// One line for each language: its server, or where to get it.
pub fn list(servers: &[CodeServer]) -> String {
    let wide = |of: fn(&CodeServer) -> &str| {
        let widths = servers.iter().map(|one| of(one).chars().count());
        widths.max().unwrap_or_default()
    };
    let (languages, names) = (wide(|one| &one.language), wide(|one| &one.server));
    let rows = servers.iter().map(|one| {
        let state = match (one.found, one.running) {
            (_, true) => "running".to_owned(),
            (true, false) => "on this computer".to_owned(),
            (false, false) => format!("not found, get it at {}", one.home),
        };
        format!(
            "{:<languages$}  {:<names$}  {state}\n",
            one.language, one.server
        )
    });
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_says_where_its_server_is() {
        let one = |language: &str, server: &str, found, running| CodeServer {
            language: language.into(),
            server: server.into(),
            home: "https://example.org/".into(),
            found,
            running,
        };
        let text = list(&[
            one("Rust", "rust-analyzer", true, true),
            one("Go", "gopls", false, false),
            one("Python", "Pyright", true, false),
        ]);
        assert_eq!(
            text,
            "Rust    rust-analyzer  running\n\
             Go      gopls          not found, get it at https://example.org/\n\
             Python  Pyright        on this computer\n"
        );
    }
}
