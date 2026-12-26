// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Downloading and removing Argentum's own voice, shared by `argentum voice` and
//! Settings > Modules in the desktop app. Only the owner starts a download, after
//! seeing its source, size, checks and destination.

use std::future::Future;
use std::path::Path;

use argentum_platform::AppPaths;
use argentum_update::addon::{Source, Step};
use argentum_update::voice;

use crate::local_setup::{confirmed, finish, report, size_text, Console, ProgressLine};

pub use argentum_speech::OWN_VOICE;

/// Tells the speech engine where the voice is, if this build can speak with it.
/// Returns that folder.
pub fn find() -> Option<std::path::PathBuf> {
    if !argentum_speech::own_voice_supported() {
        return None;
    }
    let folder = voice::folder(&AppPaths::discover().ok()?.data_dir);
    argentum_speech::set_own_voice_folder(folder.clone());
    Some(folder)
}

/// What the owner approves.
pub fn review_text(folder: &Path) -> String {
    format!(
        "Download {OWN_VOICE}, Argentum's own voice. It speaks English, Russian and more on this computer, on the graphics card if it can.\n\nSize: {} in {} files.\nSource: {} at one fixed commit.\nLicense: {}.\nChecks: the size and SHA-256 of every file are pinned in Argentum. A file that does not match is deleted.\nDestination: {}\n\nIf the download stops, nothing is kept. It is data for Argentum's own speech code, and nothing in it is run. What is read aloud stays on this computer.",
        size_text(voice::total_size_bytes()),
        voice::FILES.len(),
        voice::SOURCE,
        voice::LICENSE,
        folder.display(),
    )
}

/// `argentum voice install`. Returns the exit code.
pub async fn install(
    folder: &Path,
    yes: bool,
    source: &impl Source,
    console: Console<'_>,
    cancel: impl Future<Output = ()>,
) -> i32 {
    let Console {
        input,
        out,
        interactive,
    } = console;
    if voice::installed(folder) {
        let _ = writeln!(out, "{OWN_VOICE} is already installed.");
        return 0;
    }
    let _ = writeln!(out, "{}", review_text(folder));
    if !confirmed(yes, interactive, input, out) {
        return crate::local_setup::EXIT_NOT_CONFIRMED;
    }
    let mut line = ProgressLine::new(interactive);
    let result = {
        let install = voice::install(folder, source, |step, received, total| {
            if let Step::Downloading(label) = step {
                line.update(out, label, received, total);
            }
        });
        finish(install, cancel).await
    };
    line.end(out);
    report(result, out, &format!("{OWN_VOICE} is installed."))
}

/// Removes the voice's files. A process that is speaking with it lets go first.
pub fn remove(folder: &Path) -> Result<(), argentum_update::UpdateError> {
    argentum_speech::release_own_voice();
    voice::remove(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Never;

    impl Source for Never {
        async fn fetch(
            &self,
            _: &argentum_update::addon::Artifact,
            _: &Path,
            _: &mut impl FnMut(u64, Option<u64>),
        ) -> Result<(), argentum_update::UpdateError> {
            panic!("nothing may be downloaded without a yes");
        }
    }

    #[tokio::test]
    async fn nothing_downloads_without_a_yes() {
        assert_eq!(OWN_VOICE, voice::LABEL);
        let data = tempfile::tempdir().unwrap();
        let folder = voice::folder(data.path());
        for (interactive, answer) in [(false, ""), (true, "\n"), (true, "no\n")] {
            let mut out = Vec::new();
            let console = Console {
                input: &mut answer.as_bytes(),
                out: &mut out,
                interactive,
            };
            let code = install(&folder, false, &Never, console, std::future::pending()).await;
            assert_eq!(code, crate::local_setup::EXIT_NOT_CONFIRMED);
            let shown = String::from_utf8(out).unwrap();
            for part in [
                "496.8 MB",
                "huggingface.co/bgub/pokka",
                "SHA-256",
                "License",
            ] {
                assert!(shown.contains(part), "{part} is missing from {shown}");
            }
        }
        assert!(!folder.exists());
        remove(&folder).unwrap();
    }
}
