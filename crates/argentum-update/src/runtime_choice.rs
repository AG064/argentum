// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Which llama.cpp build Argentum offers for this computer, and why.
//!
//! llama.cpp publishes one archive per platform and graphics backend. Argentum
//! only offers an archive it has pinned by size and SHA-256 and whose publisher
//! attestation it checks, so the choice is among the pinned archives, never an
//! arbitrary file from the release page. Today that is the Windows x64 Vulkan
//! build. The choice is a pure function of the platform and the GPU names the
//! operating system reports, so it is the same in the app and on the command
//! line, and it can be tested without a computer of each kind.

use crate::addon::{Artifact, LLAMA_CPP_RUNTIME};

/// What Argentum offers for one computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeChoice {
    /// The archive to install, or `None` when no pinned build fits this computer.
    pub artifact: Option<Artifact>,
    /// The graphics backend of that archive, such as "Vulkan".
    pub backend: &'static str,
    /// One plain sentence on why this build was chosen, or why none was.
    pub reason: String,
    /// What the build needs to run.
    pub needs: String,
}

fn gpu_vendor(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("nvidia") || lower.contains("geforce") || lower.contains("quadro") {
        Some("NVIDIA")
    } else if lower.contains("radeon") || lower.contains("amd") {
        Some("AMD")
    } else if lower.contains("intel") || lower.contains("arc") {
        Some("Intel")
    } else {
        None
    }
}

/// Pick the pinned llama.cpp archive for `os` and `arch` (as in
/// `std::env::consts`), given the GPU names the system reports, largest first.
pub fn choose_runtime(os: &str, arch: &str, gpu_names: &[&str]) -> RuntimeChoice {
    if os != "windows" || arch != "x86_64" {
        return RuntimeChoice {
            artifact: None,
            backend: "none",
            reason: format!(
                "Argentum installs llama.cpp only on Windows x64 for now. This computer is {os} {arch}."
            ),
            needs: "Run your own llama-server and add it as a custom endpoint instead.".into(),
        };
    }
    let reason = match gpu_names.first() {
        None => "No GPU was found. This build also runs on the CPU, more slowly.".to_owned(),
        Some(name) => match gpu_vendor(name) {
            Some("NVIDIA") => format!(
                "{name} found. The Vulkan build uses NVIDIA GPUs with the normal graphics driver and needs no CUDA install. The CUDA build needs separate CUDA files and is not offered yet."
            ),
            Some(vendor) => format!(
                "{name} found. The Vulkan build uses {vendor} GPUs with the normal graphics driver. It is the only GPU build Argentum offers."
            ),
            None => format!(
                "{name} found. The Vulkan build uses most GPUs with a current graphics driver. It is the only GPU build Argentum offers."
            ),
        },
    };
    RuntimeChoice {
        artifact: Some(LLAMA_CPP_RUNTIME.artifact),
        backend: "Vulkan",
        reason,
        needs: "Windows 10 or 11 on x64. For GPU use, a graphics driver with Vulkan support. Argentum extracts it into its own data folder and changes no system files, PATH or registry.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_x64_gets_the_pinned_vulkan_archive_for_any_gpu() {
        for gpus in [
            &["NVIDIA GeForce RTX 4060"][..],
            &["AMD Radeon RX 7600"][..],
            &["Intel(R) Arc(TM) A380"][..],
            &["Some Unknown Adapter"][..],
            &[][..],
        ] {
            let choice = choose_runtime("windows", "x86_64", gpus);
            assert_eq!(
                choice.artifact,
                Some(LLAMA_CPP_RUNTIME.artifact),
                "{gpus:?}"
            );
            assert_eq!(choice.backend, "Vulkan");
            assert!(!choice.reason.is_empty());
        }
    }

    #[test]
    fn the_reason_names_the_gpu_and_why_not_cuda() {
        let nvidia = choose_runtime("windows", "x86_64", &["NVIDIA GeForce RTX 4060"]);
        assert!(nvidia.reason.contains("RTX 4060"), "{}", nvidia.reason);
        assert!(nvidia.reason.contains("CUDA"), "{}", nvidia.reason);
        let amd = choose_runtime("windows", "x86_64", &["AMD Radeon RX 7600"]);
        assert!(amd.reason.contains("AMD"), "{}", amd.reason);
        let none = choose_runtime("windows", "x86_64", &[]);
        assert!(none.reason.contains("CPU"), "{}", none.reason);
    }

    #[test]
    fn other_platforms_are_not_offered_a_build() {
        for (os, arch) in [
            ("windows", "aarch64"),
            ("linux", "x86_64"),
            ("macos", "aarch64"),
            ("android", "aarch64"),
        ] {
            let choice = choose_runtime(os, arch, &["NVIDIA GeForce RTX 4060"]);
            assert_eq!(choice.artifact, None, "{os} {arch}");
            assert!(choice.reason.contains(os), "{}", choice.reason);
        }
    }

    #[test]
    fn the_chosen_archive_is_a_release_asset_of_the_official_repository() {
        let artifact = choose_runtime("windows", "x86_64", &[])
            .artifact
            .expect("pinned");
        assert!(artifact
            .url
            .starts_with("https://github.com/ggml-org/llama.cpp/releases/download/"));
        assert!(artifact.url.ends_with(artifact.file_name));
        assert_eq!(artifact.sha256.len(), 64);
    }
}
