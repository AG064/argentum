// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Where a problem with Argentum is reported.

/// The page for a new GitHub issue, with the version and the system filled in.
/// Only those two facts go in; nothing from sessions or settings is added.
pub fn issue_report_url(version: &str, platform: &str) -> String {
    let body = format!(
        "Version: {version}\nPlatform: {platform}\n\nWhat happened:\n\nWhat you expected:\n"
    );
    let encoded: String = body
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(byte).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect();
    format!("https://github.com/AG064/argentum/issues/new?body={encoded}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_issue_page_carries_only_version_and_platform() {
        let url = issue_report_url("0.2.0", "windows");
        assert!(url.starts_with("https://github.com/AG064/argentum/issues/new?body="));
        assert!(url.contains("Version%3A%200.2.0%0APlatform%3A%20windows%0A"));
        assert!(!url.contains(' ') && !url.contains('\n'));
    }
}
