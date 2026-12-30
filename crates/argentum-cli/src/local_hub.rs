// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! `argentum local search` and `argentum local download OWNER/NAME`: GGUF
//! models from Hugging Face on the command line. The desktop marketplace shows
//! the same review text and uses the same checks. Every request starts from a
//! command the owner typed, and a download needs their confirmation.

use std::future::Future;
use std::path::Path;

use argentum_platform::SecretStore;
use argentum_providers::MemoryFacts;
use argentum_update::addon::Layout;
use argentum_update::hub::{self, Hub, HubToken, Repo, Variant, VariantKind};

use crate::local_setup::{
    confirmed, fit_badge, percent, size_text, Console, EXIT_CANCELLED, EXIT_FAILED,
    EXIT_NOT_CONFIRMED, EXIT_OK,
};
use crate::local_use::{set_projector, suggested_start, LocalModelFile};

/// Where the optional token is kept in the OS credential store.
pub const HUB_TOKEN_KEY: &str = "marketplace/huggingface-token";

pub fn hub_token(secrets: &dyn SecretStore) -> Option<HubToken> {
    secrets
        .get(HUB_TOKEN_KEY)
        .ok()
        .flatten()
        .and_then(|value| HubToken::new(value.expose()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubCommand {
    Search {
        query: String,
    },
    /// Without a file, the repository's files are listed.
    Download {
        repo: String,
        file: Option<String>,
        /// Leaves out the file that lets the model read pictures.
        text_only: bool,
        yes: bool,
    },
}

pub async fn run(
    command: HubCommand,
    layout: &Layout,
    memory: &MemoryFacts,
    token: Option<HubToken>,
    console: Console<'_>,
    cancel: impl Future<Output = ()>,
) -> i32 {
    let Console {
        input,
        out,
        interactive,
    } = console;
    let has_token = token.is_some();
    let hub = match Hub::new(token) {
        Ok(hub) => hub,
        Err(error) => {
            let _ = writeln!(out, "{error}");
            return EXIT_FAILED;
        }
    };
    let (repo_id, file, text_only, yes) = match command {
        HubCommand::Search { query } => {
            return match hub.search(&query).await {
                Ok(results) if results.is_empty() => {
                    let _ = writeln!(out, "No GGUF model matches.");
                    EXIT_OK
                }
                Ok(results) => {
                    for result in results {
                        let _ = writeln!(
                            out,
                            "{:<60} {:>10} downloads  {}{}",
                            result.id,
                            result.downloads,
                            result.license.as_deref().unwrap_or("no license stated"),
                            if result.gated { ", gated" } else { "" }
                        );
                    }
                    let _ = writeln!(
                        out,
                        "\nSee a model's files with: argentum local download OWNER/NAME"
                    );
                    EXIT_OK
                }
                Err(error) => {
                    let _ = writeln!(out, "{error}");
                    EXIT_FAILED
                }
            };
        }
        HubCommand::Download {
            repo,
            file,
            text_only,
            yes,
        } => (repo, file, text_only, yes),
    };
    let repo = match hub.repo(&repo_id).await {
        Ok(repo) => repo,
        Err(error) => {
            let _ = writeln!(out, "{error}");
            return EXIT_FAILED;
        }
    };
    let Some(file) = file else {
        let _ = write!(out, "{}", files_text(&repo, memory));
        return EXIT_OK;
    };
    let Some(variant) = find_variant(&repo, &file) else {
        let _ = write!(
            out,
            "{} has no single file or quantization named {file}. Its files:\n{}",
            repo.id,
            files_text(&repo, memory)
        );
        return EXIT_FAILED;
    };
    let mut variant = variant.clone();
    if text_only {
        variant = variant.text_only();
    }
    let variant = &variant;
    let plan = match hub::plan_download(&repo, variant, &layout.models_dir) {
        Ok(plan) => plan,
        Err(error) => {
            let _ = writeln!(out, "{error}");
            return EXIT_FAILED;
        }
    };
    let _ = writeln!(
        out,
        "{}",
        review_text(&repo, variant, &plan, &layout.models_dir, has_token)
    );
    if plan.space_problem().is_some() {
        return EXIT_FAILED;
    }
    if !confirmed(yes, interactive, input, out) {
        return EXIT_NOT_CONFIRMED;
    }
    let mut last = (usize::MAX, u8::MAX);
    let result = {
        let download = hub.download(&repo, variant, &layout.models_dir, |progress| {
            let now = percent(progress.received, Some(progress.total)).unwrap_or(0) / 10;
            if last != (progress.file, now) {
                last = (progress.file, now);
                let _ = writeln!(
                    out,
                    "{} file {} of {}: {}%",
                    if progress.checking {
                        "Checking"
                    } else {
                        "Downloading"
                    },
                    progress.file + 1,
                    progress.files,
                    u32::from(now) * 10
                );
            }
        });
        tokio::select! {
            result = download => Some(result),
            () = cancel => None,
        }
    };
    match result {
        Some(Ok(path)) => {
            let eyes = variant.projector.as_ref().map(|file| &*file.local_name);
            let linked = eyes.map_or(Ok(()), |eyes| {
                set_projector(&layout.models_dir, variant.model_file(), Some(eyes))
            });
            if let Err(error) = linked {
                let _ = writeln!(
                    out,
                    "The model was downloaded but cannot read pictures: {error}"
                );
            }
            let _ = writeln!(
                out,
                "Downloaded and checked: {}\nUse it with: argentum local use {}",
                path.display(),
                variant.model_file()
            );
            EXIT_OK
        }
        Some(Err(error)) => {
            let _ = writeln!(out, "The download did not finish: {error}");
            EXIT_FAILED
        }
        None => {
            let _ = writeln!(
                out,
                "Cancelled. The part already downloaded is kept, and the same command resumes it."
            );
            EXIT_CANCELLED
        }
    }
}

/// A file or quantization by name, without regard to case. `None` when it
/// names nothing or more than one.
fn find_variant<'a>(repo: &'a Repo, name: &str) -> Option<&'a Variant> {
    let by_file = repo.variants.iter().find(|variant| {
        variant
            .files
            .iter()
            .any(|file| file.path.eq_ignore_ascii_case(name) || file.local_name == name)
    });
    by_file.or_else(|| {
        let mut matches = repo.variants.iter().filter(|variant| {
            variant.kind == VariantKind::Model
                && variant
                    .quant
                    .as_deref()
                    .is_some_and(|quant| quant.eq_ignore_ascii_case(name))
        });
        matches.next().filter(|_| matches.next().is_none())
    })
}

fn files_text(repo: &Repo, memory: &MemoryFacts) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for variant in &repo.variants {
        let state = if variant.kind == VariantKind::Projector {
            "vision projector".to_owned()
        } else {
            let start = suggested_start(
                &LocalModelFile {
                    name: variant.model_file().into(),
                    size_bytes: variant.size_bytes(),
                    trained_context: repo.context_length,
                    projector_bytes: variant.projector.as_ref().map(|file| file.size_bytes),
                },
                memory,
            );
            let reads = match &variant.projector {
                Some(file) => format!(", reads pictures with {} more", size_text(file.size_bytes)),
                None => String::new(),
            };
            format!(
                "{}, {}K context{reads}",
                fit_badge(start.fit),
                start.context_tokens / 1024
            )
        };
        let _ = writeln!(
            text,
            "{:<56} {:>9}  {state}",
            variant.model_file(),
            size_text(variant.size_bytes())
        );
    }
    let _ = writeln!(
        text,
        "\nDownload one with: argentum local download {} FILE_OR_QUANTIZATION",
        repo.id
    );
    text
}

/// What the owner approves: every file, its size, where it comes from, how it
/// is checked, where it goes, and the disk space it needs.
pub fn review_text(
    repo: &Repo,
    variant: &Variant,
    plan: &hub::DownloadPlan,
    models_dir: &Path,
    has_token: bool,
) -> String {
    let mut lines = vec![format!(
        "{} from huggingface.co/{} at commit {}.",
        variant.label(),
        repo.id,
        &repo.commit[..12]
    )];
    for file in variant.downloads() {
        let state = if plan.present.contains(&file.local_name) {
            " Already in the model folder, checked again before it is kept."
        } else {
            ""
        };
        let what = if variant.projector.as_ref() == Some(file) {
            ", so the model can read pictures (leave it out with --text-only)"
        } else {
            ""
        };
        lines.push(format!(
            "{}{what}: {}, checked against the SHA-256 Hugging Face publishes ({}...).{state}",
            file.path,
            hub::size_text(file.size_bytes),
            &file.sha256[..16]
        ));
    }
    lines.push(format!(
        "License: {}. Read it on the model page before you use the model.",
        repo.license.as_deref().unwrap_or("not stated")
    ));
    let space = match (plan.space_problem(), plan.free_bytes) {
        (Some(problem), _) => problem,
        (None, Some(free)) => format!(
            "Needs {} on disk, {} is free.",
            hub::size_text(plan.remaining_bytes),
            hub::size_text(free)
        ),
        (None, None) => format!(
            "Needs {} on disk. Free space could not be read.",
            hub::size_text(plan.remaining_bytes)
        ),
    };
    lines.push(space);
    if plan.resumed_bytes > 0 {
        lines.push(format!(
            "{} were downloaded earlier and will be resumed.",
            hub::size_text(plan.resumed_bytes)
        ));
    }
    if repo.gated && !has_token {
        lines.push("This model is gated, so the download needs a Hugging Face token and its accepted terms.".into());
    }
    lines.push(format!(
        "The files go to {}. A file that fails its check is deleted. Nothing runs until you start the local model, which asks for approval.",
        models_dir.display()
    ));
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_found_by_name_or_by_a_quantization_that_names_one() {
        let file = |name: &str, digit: &str| {
            serde_json::json!({ "rfilename": name, "size": 2_500_000_000_u64,
                "lfs": { "sha256": digit.repeat(64), "size": 2_500_000_000_u64 } })
        };
        let payload = serde_json::json!({
            "id": "tester/Tiny-GGUF",
            "sha": "0123456789abcdef0123456789abcdef01234567",
            "siblings": [
                file("Tiny-Q4_K_M.gguf", "a"), file("Tiny-Q8_0.gguf", "b"),
                file("Other-Q8_0.gguf", "c"), file("mmproj-F16.gguf", "d"),
            ]
        });
        let repo = hub::parse_repo(&serde_json::to_vec(&payload).unwrap()).unwrap();
        let found = |name| find_variant(&repo, name).map(Variant::model_file);
        assert_eq!(found("q4_k_m"), Some("Tiny-Q4_K_M.gguf"));
        assert_eq!(found("Other-Q8_0.gguf"), Some("Other-Q8_0.gguf"));
        assert_eq!(found("Q8_0"), None, "two files have it");
        assert_eq!(found("F16"), None, "a projector is not a model");
        assert_eq!(found("Q2_K"), None);
        let text = files_text(
            &repo,
            &MemoryFacts {
                system_memory_bytes: 32 << 30,
                gpu_memory_bytes: Some(8 << 30),
            },
        );
        assert!(
            text.contains("vision projector") && text.contains("K context"),
            "{text}"
        );
    }
}
