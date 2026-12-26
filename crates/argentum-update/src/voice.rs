// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The optional download of Argentum's own voice: a speech model that runs on this
//! computer. The owner starts it, in the app or with `argentum voice install`.
//!
//! Every file is pinned here by URL, size and SHA-256, and downloads into a staging
//! folder where it is checked. Renaming that folder is the commit, so the voice is
//! there whole or not at all. The files are data: nothing in them is run.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::addon::{has_size, Artifact, Source, Step};
use crate::UpdateError;

pub const LABEL: &str = "Warden Titan";
pub const SOURCE: &str = "huggingface.co/bgub/pokka";
pub const LICENSE: &str = "Apache-2.0, with word lists under the licenses in its assets folder";

macro_rules! file {
    ($name:literal, $size:literal, $sha256:literal) => {
        Artifact {
            file_name: $name,
            url: concat!(
                "https://huggingface.co/bgub/pokka/resolve/b446ce463298e0b45565b8885c6ab5d74b5e141e/pokka-q8/",
                $name
            ),
            size_bytes: $size,
            sha256: $sha256,
        }
    };
}

/// Pokka 1.0.5, 8-bit, at one commit. The largest file is first, so a full disk or a
/// lost connection shows early.
#[rustfmt::skip]
pub const FILES: [Artifact; 11] = [
    file!("model.safetensors", 486_576_568, "ab8ede4792d1efb9ac0d91825737ed9ae44c7ffdb93ef98463a57afc1f11b514"),
    file!("config.json", 1_683, "fdae4ba6ff648fcf19ab3fa12643a368f14ce7aa0cdfb2a7eecb14850301c23f"),
    file!("tokenizer-v5.json", 961_201, "631b948cc618319785a833f1d210b2d4c4278e7a2690cc0d559578e771036b46"),
    file!("assets/LICENSES.md", 1_659, "2aced9f3ec5c13760b577ca004a8031d8acff3d08f4fc4f380eebbae7539962a"),
    file!("assets/READINGS-LICENSES.txt", 2_691, "8b7ba498bd23943bc21c371ff73086cb40c43b8261a3012d3488975e7a368b53"),
    file!("assets/en_gb.json.gz", 1_425_942, "d428710d59953a0025471750112ba8c60f2e9c355d6127cc3341d49097242a55"),
    file!("assets/en_pos.bin.gz", 1_289_314, "27a7d8252ec54e0d1606bc749c2bb6ca30bd135a6b5ca90b1f0f3fdc8dd636e0"),
    file!("assets/en_us.json.gz", 1_347_651, "321b89f9cb51f374bee52c06d29a12af8bace6319266568d37c61185163f99b0"),
    file!("assets/fr_ipa.json.gz", 1_087_353, "48d90776a0cbcf27e947a4a48f24c73117ae3a2aba37d53ea1568740a9e3dae9"),
    file!("assets/ru_stress.json.gz", 2_319_790, "c90d5eb5144d828b1ba92b423ead39d18c765eef3060e3345f5afb5688539901"),
    file!("assets/zh_phrases.json.gz", 1_803_247, "b96fcd897a3e9c58260b51afbac017f6c9994fb1e1851205fc45f6a199a97837"),
];

pub fn total_size_bytes() -> u64 {
    FILES.iter().map(|file| file.size_bytes).sum()
}

/// Where the voice is, or would be, under Argentum's data folder.
pub fn folder(data_dir: &Path) -> PathBuf {
    data_dir.join("voice").join("warden-titan")
}

fn staging(folder: &Path) -> PathBuf {
    folder.with_extension("download")
}

/// Judged by the size of each file. The checksums were checked before they got here.
pub fn installed(folder: &Path) -> bool {
    all_there(folder, &FILES)
}

fn all_there(folder: &Path, files: &[Artifact]) -> bool {
    files
        .iter()
        .all(|file| has_size(&folder.join(file.file_name), file.size_bytes))
}

/// Deletes what an earlier download left behind when it was killed.
pub fn recover(folder: &Path) -> Result<(), UpdateError> {
    remove_folder(&staging(folder))
}

pub fn remove(folder: &Path) -> Result<(), UpdateError> {
    recover(folder)?;
    remove_folder(folder)
}

fn remove_folder(folder: &Path) -> Result<(), UpdateError> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(UpdateError(format!(
            "{} could not be removed. Another Argentum may be using it.",
            folder.display()
        ))),
        _ => Ok(()),
    }
}

/// Deletes the staging folder unless it was committed, also when the install is
/// dropped part way by a Cancel button.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Downloads the voice. Progress counts all files together.
pub async fn install(
    folder: &Path,
    source: &impl Source,
    progress: impl FnMut(Step, u64, Option<u64>),
) -> Result<(), UpdateError> {
    install_files(folder, &FILES, source, progress).await
}

async fn install_files(
    folder: &Path,
    files: &[Artifact],
    source: &impl Source,
    mut progress: impl FnMut(Step, u64, Option<u64>),
) -> Result<(), UpdateError> {
    if all_there(folder, files) {
        return Ok(());
    }
    recover(folder)?;
    let staging = Staging(staging(folder));
    let total = files.iter().map(|file| file.size_bytes).sum();
    let mut before = 0;
    for file in files {
        let target = staging.0.join(file.file_name);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| {
                UpdateError(format!(
                    "The voice download folder could not be created: {error}"
                ))
            })?;
        }
        source
            .fetch(file, &target, &mut |received, _| {
                progress(Step::Downloading(LABEL), before + received, Some(total));
            })
            .await?;
        before += file.size_bytes;
    }
    progress(Step::Placing, 0, None);
    // What is there now is not whole.
    remove_folder(folder)?;
    fs::rename(&staging.0, folder)
        .map_err(|error| UpdateError(format!("The voice could not be put in place: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;

    const BODY: &[u8] = b"voice";
    const SMALL: [Artifact; 2] = [
        Artifact {
            file_name: "model.safetensors",
            url: "",
            size_bytes: 5,
            sha256: "",
        },
        Artifact {
            file_name: "assets/en_us.json.gz",
            url: "",
            size_bytes: 5,
            sha256: "",
        },
    ];

    /// Writes each file, and fails or hangs at the one named.
    struct Fixture {
        fails: Option<&'static str>,
        hangs: Option<&'static str>,
    }

    impl Source for Fixture {
        async fn fetch(
            &self,
            artifact: &Artifact,
            destination: &Path,
            progress: &mut impl FnMut(u64, Option<u64>),
        ) -> Result<(), UpdateError> {
            progress(artifact.size_bytes, Some(artifact.size_bytes));
            if self.fails == Some(artifact.file_name) {
                return Err(UpdateError("checksum".into()));
            }
            if self.hangs == Some(artifact.file_name) {
                std::future::pending::<()>().await;
            }
            fs::write(destination, BODY).unwrap();
            Ok(())
        }
    }

    fn block_on<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn the_voice_is_there_whole_or_not_at_all() {
        let data = std::env::temp_dir().join(format!("argentum-voice-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let folder = folder(&data);
        let last = Some(SMALL[1].file_name);
        let run = |fails, hangs, seen: &mut Vec<u64>| {
            let source = Fixture { fails, hangs };
            block_on(async {
                let install = install_files(&folder, &SMALL, &source, |step, received, total| {
                    if step == Step::Downloading(LABEL) {
                        assert_eq!(total, Some(10));
                        seen.push(received);
                    }
                });
                tokio::select! {
                    result = install => result,
                    () = tokio::time::sleep(std::time::Duration::from_millis(100)) => {
                        Err(UpdateError("cancelled".into()))
                    }
                }
            })
        };
        let left = || fs::read_dir(data.join("voice")).unwrap().count();

        assert_eq!(run(last, None, &mut vec![]).unwrap_err().0, "checksum");
        assert_eq!(left(), 0);
        assert_eq!(run(None, last, &mut vec![]).unwrap_err().0, "cancelled");
        assert_eq!(left(), 0);
        // Killed part way, and a damaged voice from before.
        fs::create_dir_all(staging(&folder)).unwrap();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("model.safetensors"), b"bad").unwrap();
        let mut seen = Vec::new();
        run(None, None, &mut seen).unwrap();
        assert_eq!(seen, [5, 10]);
        assert!(all_there(&folder, &SMALL));
        assert!(!installed(&folder), "the real files are larger");
        assert_eq!(left(), 1);
        // A second time downloads nothing.
        seen.clear();
        run(last, None, &mut seen).unwrap();
        assert!(seen.is_empty());
        remove(&folder).unwrap();
        remove(&folder).unwrap();
        assert_eq!(left(), 0);
        fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn every_file_is_pinned_to_one_commit() {
        for file in FILES {
            assert!(file.url.starts_with(
                "https://huggingface.co/bgub/pokka/resolve/b446ce463298e0b45565b8885c6ab5d74b5e141e/"
            ));
            assert!(file.url.ends_with(file.file_name));
            assert!(!file.file_name.contains(".."));
            assert_eq!(file.sha256.len(), 64);
        }
        assert_eq!(total_size_bytes(), 496_817_099);
    }
}
