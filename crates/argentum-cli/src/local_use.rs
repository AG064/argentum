// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Using a downloaded model: which files can run, how much context to give
//! one, and selecting it. The desktop app, the terminal interface and
//! `argentum local use` share this. Nothing here starts a process: that still
//! needs the owner's approval of the exact launch.

use std::io::Read;
use std::path::Path;

use argentum_domain::{model_inputs::ModelInput, AppCommand};
use argentum_providers::{
    local_model_adapters, local_model_adapters_path, local_model_fit, LocalModelComponentKind,
    LocalModelFit, MemoryFacts, SIDECAR_CONTEXT_TOKENS, SIDECAR_CONTEXT_VARIANTS,
};

use crate::{HostError, LocalCommandHandle, DEFAULT_PROVIDER_ID};

/// The least context an agent with tools is comfortable in.
const AGENT_CONTEXT_TOKENS: u32 = 32_768;
/// Beyond this, a local model reads its prompt slowly and remembers little of it.
const LARGEST_SUGGESTED_CONTEXT: u32 = 65_536;
/// The metadata of a GGUF file comes first. Its token list can be tens of
/// megabytes, but the model's own numbers are written before it.
const METADATA_READ_BYTES: u64 = 1024 * 1024;

/// One model file that can be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModelFile {
    pub name: String,
    /// All parts of a split model together.
    pub size_bytes: u64,
    /// The context length the model was trained for, when the file says it.
    pub trained_context: Option<u64>,
    /// The size of the file that lets it read pictures, when it is there and linked.
    pub projector_bytes: Option<u64>,
}

impl LocalModelFile {
    pub fn reads_pictures(&self) -> bool {
        self.projector_bytes.is_some()
    }

    fn fit(&self, context_tokens: u32, memory: &MemoryFacts) -> LocalModelFit {
        let bytes = self.size_bytes + self.projector_bytes.unwrap_or_default();
        local_model_fit(bytes, self.reads_pictures(), context_tokens, memory).fit
    }
}

/// How a model would be started here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SuggestedStart {
    pub context_tokens: u32,
    pub fit: LocalModelFit,
}

/// The models in the folder that can be started: not image projectors, and one
/// entry for a model split into parts.
pub fn local_model_files(models_dir: &Path) -> Vec<LocalModelFile> {
    let Ok(entries) = std::fs::read_dir(models_dir) else {
        return Vec::new();
    };
    let files = entries
        .take(512)
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let size = entry.metadata().ok()?.len();
            (name.len() <= 256
                && !name.chars().any(char::is_control)
                && name.to_ascii_lowercase().ends_with(".gguf"))
            .then_some((name, size))
        })
        .collect::<Vec<_>>();
    let mut models = files
        .iter()
        .filter(|(name, _)| {
            !name.to_ascii_lowercase().contains("mmproj")
                && split_part(name).is_none_or(|(_, part)| part == 1)
        })
        .map(|(name, size)| {
            let size_bytes = match split_part(name) {
                Some((stem, _)) => files
                    .iter()
                    .filter(|(other, _)| split_part(other).is_some_and(|(s, _)| s == stem))
                    .map(|(_, size)| *size)
                    .sum(),
                None => *size,
            };
            LocalModelFile {
                name: name.clone(),
                size_bytes,
                trained_context: trained_context(&models_dir.join(name)),
                projector_bytes: projector(models_dir, name)
                    .and_then(|file| files.iter().find(|(name, _)| *name == file))
                    .map(|(_, size)| *size),
            }
        })
        .collect::<Vec<_>>();
    models.sort_by(|left, right| left.name.cmp(&right.name));
    models
}

/// The file that lets this model read pictures, as its list of extra files names it.
fn projector(models_dir: &Path, model: &str) -> Option<String> {
    let listed = local_model_adapters(models_dir, model).ok()?;
    let mut listed = listed.into_iter();
    let found = listed.find(|extra| extra.kind == LocalModelComponentKind::Mmproj);
    found.map(|extra| extra.filename)
}

/// What a model takes in, for a list. Not known is said, not guessed.
pub fn takes(inputs: Option<&[ModelInput]>) -> String {
    match inputs {
        Some(inputs) => argentum_view::takes::list(inputs),
        None => "text, pictures not known".to_owned(),
    }
}

/// Whether a projector came with a download: `mmproj-<model>-<checksum>.gguf`. One that the
/// owner put here is left alone.
fn came_with_a_download(name: &str) -> bool {
    let stem = name.strip_prefix("mmproj-");
    let sum = stem.and_then(|stem| stem.strip_suffix(".gguf")?.rsplit_once('-'));
    sum.is_some_and(|(_, sum)| sum.len() == 8 && sum.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Links the file that lets a model read pictures, or takes it away with `None`. Other
/// extra files the owner listed for the model stay.
pub fn set_projector(models_dir: &Path, model: &str, file: Option<&str>) -> std::io::Result<()> {
    let before = projector(models_dir, model);
    if before.as_deref() == file {
        return Ok(());
    }
    let path = local_model_adapters_path(models_dir, model);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let is_projector = |line: &&str| {
        let word = line.split_whitespace().next().unwrap_or_default();
        word.eq_ignore_ascii_case("mmproj")
    };
    let mut lines: Vec<String> = text
        .lines()
        .filter(|line| !is_projector(line))
        .map(str::to_owned)
        .collect();
    lines.extend(file.map(|file| format!("mmproj {file}")));
    if lines.iter().all(|line| line.trim().is_empty()) {
        std::fs::remove_file(&path)?;
    } else {
        let fresh = path.with_extension("adapters.new");
        std::fs::write(&fresh, lines.join("\n") + "\n")?;
        std::fs::rename(&fresh, &path)?;
    }
    match before {
        Some(before) => delete_unused_projector(models_dir, &before),
        None => Ok(()),
    }
}

/// Deletes a projector that came with a download once no model names it.
fn delete_unused_projector(models_dir: &Path, name: &str) -> std::io::Result<()> {
    let used = local_model_files(models_dir)
        .iter()
        .any(|model| projector(models_dir, &model.name).as_deref() == Some(name));
    if used || !came_with_a_download(name) {
        return Ok(());
    }
    match std::fs::remove_file(models_dir.join(name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Deletes a model that [`local_model_files`] lists, with all its parts and what came with
/// it for pictures. Everything else in the folder stays.
pub fn delete_model_files(models_dir: &Path, name: &str) -> std::io::Result<()> {
    let gone = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let listed = local_model_files(models_dir);
    let model = listed.iter().find(|model| model.name == name);
    let name = model.ok_or_else(gone)?.name.as_str();
    let projector = projector(models_dir, name);
    let parts = split_part(name).map(|(stem, _)| {
        let entries = std::fs::read_dir(models_dir).into_iter().flatten();
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|other| split_part(other).is_some_and(|(other, _)| other == stem))
            .collect::<Vec<_>>()
    });
    // The first part goes last. Until then the model is still listed, and can be
    // deleted again when a part of it was in use.
    let mut parts = parts.unwrap_or_else(|| vec![name.to_owned()]);
    parts.sort_by(|left, right| right.cmp(left));
    for part in parts {
        std::fs::remove_file(models_dir.join(part))?;
    }
    match std::fs::remove_file(local_model_adapters_path(models_dir, name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    match projector {
        Some(projector) => delete_unused_projector(models_dir, &projector),
        None => Ok(()),
    }
}

/// `model-00002-of-00005.gguf` is part 2 of `model`.
fn split_part(name: &str) -> Option<(&str, u32)> {
    let stem = name.get(..name.len().checked_sub(5)?)?;
    let (rest, total) = stem.rsplit_once("-of-")?;
    let (stem, part) = rest.rsplit_once('-')?;
    let number = |text: &str| {
        (text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    number(total)?;
    Some((stem, number(part)?))
}

/// The context to start a model with: the largest up to 64K that stays on the
/// GPU. Otherwise 32K if that runs at all, because less leaves an agent little
/// room, and then the largest smaller one that does.
pub fn suggested_start(model: &LocalModelFile, memory: &MemoryFacts) -> SuggestedStart {
    let fit = |context_tokens| SuggestedStart {
        context_tokens,
        fit: model.fit(context_tokens, memory),
    };
    let sizes = SIDECAR_CONTEXT_VARIANTS
        .iter()
        .copied()
        .filter(|size| *size <= LARGEST_SUGGESTED_CONTEXT)
        .filter(|size| {
            *size == SIDECAR_CONTEXT_TOKENS
                || model
                    .trained_context
                    .is_none_or(|trained| u64::from(*size) <= trained)
        })
        .map(fit)
        .collect::<Vec<_>>();
    sizes
        .iter()
        .rev()
        .find(|start| start.fit == LocalModelFit::FullGpu)
        .filter(|start| start.context_tokens >= AGENT_CONTEXT_TOKENS)
        .or_else(|| {
            sizes.iter().rev().find(|start| {
                start.context_tokens <= AGENT_CONTEXT_TOKENS && start.fit != LocalModelFit::TooLarge
            })
        })
        .copied()
        .unwrap_or_else(|| fit(SIDECAR_CONTEXT_TOKENS))
}

/// How a model starts with the context size the owner chose, or the suggested one.
pub fn start_with(
    model: &LocalModelFile,
    memory: &MemoryFacts,
    chosen: Option<u32>,
) -> SuggestedStart {
    match chosen {
        Some(context_tokens) => SuggestedStart {
            context_tokens,
            fit: model.fit(context_tokens, memory),
        },
        None => suggested_start(model, memory),
    }
}

/// The `<architecture>.context_length` a GGUF file states. Untrusted input:
/// only the start is read, and anything unexpected gives `None`.
fn trained_context(path: &Path) -> Option<u64> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(METADATA_READ_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    let mut reader = Gguf { bytes: &bytes };
    if reader.take(4)? != b"GGUF" || !(2..=3).contains(&reader.u32()?) {
        return None;
    }
    reader.u64()?;
    let pairs = reader.u64()?;
    for _ in 0..pairs.min(512) {
        let key = reader.string()?;
        let kind = reader.u32()?;
        if key.ends_with(b".context_length") {
            return match kind {
                4 => reader.u32().map(u64::from),
                10 => reader.u64(),
                _ => None,
            }
            .filter(|tokens| *tokens > 0);
        }
        reader.skip(kind)?;
    }
    None
}

struct Gguf<'a> {
    bytes: &'a [u8],
}

impl<'a> Gguf<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(count)?;
        self.bytes = rest;
        Some(taken)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn string(&mut self) -> Option<&'a [u8]> {
        let length = usize::try_from(self.u64()?).ok()?;
        self.take(length)
    }
    /// Passes over one value. Arrays end the search: only the token list and
    /// what follows it are arrays, and they come after the model's numbers.
    fn skip(&mut self, kind: u32) -> Option<()> {
        match kind {
            0 | 1 | 7 => self.take(1).map(drop),
            2 | 3 => self.take(2).map(drop),
            4..=6 => self.take(4).map(drop),
            8 => self.string().map(drop),
            9 => {
                let element = self.u32()?;
                let count = self.u64()?;
                for _ in 0..count.min(4096) {
                    if element == 9 {
                        return None;
                    }
                    self.skip(element)?;
                }
                (count <= 4096).then_some(())
            }
            10..=12 => self.take(8).map(drop),
            _ => None,
        }
    }
}

impl LocalCommandHandle {
    /// The context to start this model with here, or the smallest size when
    /// the file is not in the model folder.
    pub(crate) fn suggested_local_context(&self, model: &str) -> u32 {
        self.local_runtime
            .as_ref()
            .and_then(|module| {
                local_model_files(module.models_dir())
                    .into_iter()
                    .find(|file| file.name == model)
            })
            .map_or(SIDECAR_CONTEXT_TOKENS, |file| {
                let hardware = argentum_platform::detect_hardware();
                suggested_start(&file, &crate::local_setup::memory_facts(&hardware)).context_tokens
            })
    }

    /// The context size the owner set for this model. The smallest size counts
    /// as not set: earlier versions stored it for every local model.
    pub fn chosen_local_context(&self, model: &str) -> Option<u32> {
        let mut profile = self
            .provider_profiles()
            .ok()?
            .into_iter()
            .find(|profile| profile.id == DEFAULT_PROVIDER_ID)?;
        profile.model = model.to_owned();
        let budget = self.profile_model_budget(&profile).ok()??;
        argentum_providers::sidecar_context_for_limit(budget.usable_context_tokens)
            .ok()
            .filter(|tokens| *tokens != SIDECAR_CONTEXT_TOKENS)
    }

    /// Selects llama.cpp with this model and context size. Runs nothing.
    pub async fn select_local_model(
        &self,
        model: &str,
        context_tokens: u32,
    ) -> Result<(), HostError> {
        let id = DEFAULT_PROVIDER_ID.to_owned();
        self.dispatch(AppCommand::SelectProviderProfile {
            provider_id: id.clone(),
        })
        .await?;
        self.dispatch(AppCommand::SelectProviderModel {
            provider_id: id.clone(),
            model: model.to_owned(),
        })
        .await?;
        self.configure_local_context(&id, context_tokens)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn metadata(pairs: &[(&str, u32, Vec<u8>)]) -> Vec<u8> {
        let mut bytes = b"GGUF".to_vec();
        bytes.extend(3_u32.to_le_bytes());
        bytes.extend(0_u64.to_le_bytes());
        bytes.extend((pairs.len() as u64).to_le_bytes());
        for (key, kind, value) in pairs {
            bytes.extend((key.len() as u64).to_le_bytes());
            bytes.extend(key.as_bytes());
            bytes.extend(kind.to_le_bytes());
            bytes.extend(value);
        }
        bytes
    }

    fn text(value: &str) -> Vec<u8> {
        let mut bytes = (value.len() as u64).to_le_bytes().to_vec();
        bytes.extend(value.as_bytes());
        bytes
    }

    #[test]
    fn the_folder_lists_models_once_and_leaves_projectors_out() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| std::fs::write(folder.path().join(name), bytes);
        let head = metadata(&[
            ("general.architecture", 8, text("qwen3")),
            ("qwen3.context_length", 4, 40_960_u32.to_le_bytes().to_vec()),
        ]);
        write("b.gguf", &head).unwrap();
        write("mmproj-b.gguf", b"GGUF").unwrap();
        write("a-00001-of-00002.gguf", &[0; 10]).unwrap();
        write("a-00002-of-00002.gguf", &[0; 7]).unwrap();
        write("notes.txt", b"").unwrap();
        let models = local_model_files(folder.path());
        assert_eq!(
            models.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["a-00001-of-00002.gguf", "b.gguf"]
        );
        assert_eq!(models[0].size_bytes, 17);
        assert_eq!(models[0].trained_context, None);
        assert_eq!(models[1].trained_context, Some(40_960));
        assert!(local_model_files(&folder.path().join("missing")).is_empty());
    }

    #[test]
    fn a_model_is_deleted_with_all_its_parts_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        let names = [
            "big-00001-of-00002.gguf",
            "big-00002-of-00002.gguf",
            "bigger-00001-of-00002.gguf",
            "mmproj-small.gguf",
            "notes.txt",
            "small.gguf",
        ];
        for name in names {
            std::fs::write(folder.path().join(name), b"GGUF").unwrap();
        }
        let left = || {
            let mut left: Vec<_> = std::fs::read_dir(folder.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            left.sort();
            left
        };
        for refused in ["notes.txt", "mmproj-small.gguf", "../small.gguf", ""] {
            assert!(delete_model_files(folder.path(), refused).is_err());
        }
        assert_eq!(left(), names);
        delete_model_files(folder.path(), "big-00001-of-00002.gguf").unwrap();
        delete_model_files(folder.path(), "small.gguf").unwrap();
        assert_eq!(left(), &names[2..5]);
    }

    #[test]
    fn what_a_model_takes_in_is_said_or_not_known() {
        let both = [ModelInput::Text, ModelInput::Image];
        assert_eq!(takes(Some(&both)), "text, pictures");
        assert_eq!(takes(None), "text, pictures not known");
    }

    #[test]
    fn what_reads_pictures_is_linked_counted_and_goes_with_its_last_model() {
        let folder = tempfile::tempdir().unwrap();
        let models = folder.path();
        let eyes = "mmproj-Tiny-0123abcd.gguf";
        for (name, size) in [("tiny-q4.gguf", 4), ("tiny-q8.gguf", 8), (eyes, 3)] {
            std::fs::write(models.join(name), vec![0; size]).unwrap();
        }
        let list = local_model_adapters_path(models, "tiny-q4.gguf");
        std::fs::write(&list, "# mine\nlora style.gguf\n").unwrap();
        let reads = || {
            let all = local_model_files(models);
            all.iter()
                .map(|one| one.projector_bytes)
                .collect::<Vec<_>>()
        };
        assert_eq!(reads(), [None, None]);
        for model in ["tiny-q4.gguf", "tiny-q8.gguf"] {
            set_projector(models, model, Some(eyes)).unwrap();
            set_projector(models, model, Some(eyes)).unwrap();
        }
        assert_eq!(reads(), [Some(3), Some(3)]);
        let kept = std::fs::read_to_string(&list).unwrap();
        assert_eq!(kept, format!("# mine\nlora style.gguf\nmmproj {eyes}\n"));

        // The other model still needs it.
        delete_model_files(models, "tiny-q4.gguf").unwrap();
        assert!(!list.exists() && models.join(eyes).exists());
        set_projector(models, "tiny-q8.gguf", None).unwrap();
        assert_eq!(reads(), [None]);
        assert!(!models.join(eyes).exists());
        assert!(!local_model_adapters_path(models, "tiny-q8.gguf").exists());

        // One that the owner put here stays, and one that is gone does not count.
        std::fs::write(models.join("mmproj-own.gguf"), b"own").unwrap();
        set_projector(models, "tiny-q8.gguf", Some("mmproj-own.gguf")).unwrap();
        assert_eq!(reads(), [Some(3)]);
        delete_model_files(models, "tiny-q8.gguf").unwrap();
        assert!(models.join("mmproj-own.gguf").exists());
        std::fs::write(models.join("tiny-q8.gguf"), b"GGUF").unwrap();
        set_projector(models, "tiny-q8.gguf", Some("mmproj-gone-0123abcd.gguf")).unwrap();
        assert_eq!(reads(), [None]);
    }

    #[test]
    fn broken_metadata_is_ignored() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("m.gguf");
        let whole = metadata(&[
            ("general.name", 8, text("x")),
            ("x.context_length", 10, 4096_u64.to_le_bytes().to_vec()),
        ]);
        for end in 0..whole.len() {
            std::fs::write(&path, &whole[..end]).unwrap();
            assert_eq!(trained_context(&path), None, "{end}");
        }
        std::fs::write(&path, &whole).unwrap();
        assert_eq!(trained_context(&path), Some(4096));
        // A string that claims to be longer than the file.
        let mut bytes = metadata(&[]);
        bytes[16..24].copy_from_slice(&1_u64.to_le_bytes());
        bytes.extend(u64::MAX.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(trained_context(&path), None);
    }

    #[test]
    fn the_context_is_as_large_as_this_computer_and_the_model_allow() {
        let pc = |ram: u64, gpu: Option<u64>| MemoryFacts {
            system_memory_bytes: ram * 1024 * 1024 * 1024,
            gpu_memory_bytes: gpu.map(|gpu| gpu * 1024 * 1024 * 1024),
        };
        let model = |size_bytes, trained_context| LocalModelFile {
            name: "m.gguf".into(),
            size_bytes,
            trained_context,
            projector_bytes: None,
        };
        let start = |size, trained, memory| suggested_start(&model(size, trained), &memory);
        let small = start(GB, Some(262_144), pc(32, Some(8)));
        assert_eq!(
            (small.context_tokens, small.fit),
            (65_536, LocalModelFit::FullGpu)
        );
        assert_eq!(
            start(GB, Some(40_960), pc(32, Some(8))).context_tokens,
            32_768
        );
        assert_eq!(
            start(GB, Some(4_096), pc(32, Some(8))).context_tokens,
            8_192
        );
        // Too large for the GPU: still 32K, with part of it in system memory.
        let offloaded = start(12 * GB, None, pc(64, Some(8)));
        assert_eq!(
            (offloaded.context_tokens, offloaded.fit),
            (32_768, LocalModelFit::Offload)
        );
        assert_eq!(
            start(90 * GB, None, pc(16, Some(8))).fit,
            LocalModelFit::TooLarge
        );
    }
}
