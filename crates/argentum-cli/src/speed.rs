// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! How fast the local model answers here, and the report the owner may share.
//!
//! One fixed prompt is timed on the model that already runs on this computer. The report
//! names the repository, the quantization, the graphics card, the memory and the speed,
//! nothing else. Argentum never sends it: it is a form in the browser that the owner
//! submits or closes.

use std::{collections::BTreeMap, path::Path};

use argentum_platform::HardwareInfo;
use argentum_providers::LocalSpeedMeasurement;
use argentum_update::{
    hub::{quant_of, valid_repo_id},
    speeds::SpeedReport,
};
use serde::{Deserialize, Serialize};

/// Where downloads record which repository a file came from.
const SOURCES_FILE: &str = "marketplace-sources.json";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Sources {
    /// Local file name to Hugging Face repository.
    files: BTreeMap<String, String>,
}

fn sources(models_dir: &Path) -> Option<Sources> {
    let bytes = std::fs::read(models_dir.join(SOURCES_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Remembers that `file` came from `repo`, so that a report can name it. Without that
/// only the report is missing.
pub fn record_source(models_dir: &Path, file: &str, repo: &str) {
    let mut kept = sources(models_dir).unwrap_or_default();
    kept.files.insert(file.to_owned(), repo.to_owned());
    if let Ok(bytes) = serde_json::to_vec_pretty(&kept) {
        let _ = std::fs::write(models_dir.join(SOURCES_FILE), bytes);
    }
}

/// The repository a model file came from: a download, or one of the pinned models.
fn source_of(models_dir: &Path, file: &str) -> Option<String> {
    let recorded = sources(models_dir).and_then(|sources| sources.files.get(file).cloned());
    recorded
        .or_else(|| {
            let model = argentum_update::addon::model(file)?;
            let path = model.artifact.url.strip_prefix("https://huggingface.co/")?;
            let mut parts = path.split('/');
            Some(format!("{}/{}", parts.next()?, parts.next()?))
        })
        .filter(|repo| valid_repo_id(repo))
}

/// System memory in whole GB as Windows shows it (binary gigabytes, rounded).
fn ram_gb(bytes: u64) -> u32 {
    let gib = (bytes as f64 / (1024.0 * 1024.0 * 1024.0)).round();
    gib.clamp(0.0, f64::from(u32::MAX)) as u32
}

/// The report for a measurement, or why there cannot be one.
pub fn report_for(
    measurement: &LocalSpeedMeasurement,
    models_dir: &Path,
    hardware: &HardwareInfo,
) -> Result<SpeedReport, String> {
    let file = Path::new(&measurement.model).file_name().map_or_else(
        || measurement.model.clone(),
        |name| name.to_string_lossy().into_owned(),
    );
    let repo = source_of(models_dir, &file)
        .ok_or_else(|| format!("It is not known where {file} came from."))?;
    let quant =
        quant_of(&file).ok_or_else(|| format!("The name of {file} does not say its size."))?;
    let gpu = hardware
        .main_gpu()
        .map_or_else(|| "CPU only".to_owned(), |gpu| gpu.name.clone());
    Ok(SpeedReport {
        repo,
        quant,
        gpu,
        ram_gb: ram_gb(hardware.system_memory_bytes),
        tokens_per_second: measurement.tokens_per_second,
    })
}

/// What was measured, and all that a report would hold, for the terminal.
pub fn told(measurement: &LocalSpeedMeasurement, report: &Result<SpeedReport, String>) -> String {
    let measured = format!(
        "{} answers with {:.1} tokens per second here ({} tokens in {:.1} s, {} tokens of context).",
        measurement.model,
        measurement.tokens_per_second,
        measurement.output_tokens,
        measurement.generation_seconds,
        measurement.context_tokens
    );
    match report {
        Ok(report) => format!(
            "{measured}\n\nNothing was sent. To share it, open this form in a browser. This is all it holds:\n\n{}\n\n{}",
            report.entry_json(),
            report.issue_url()
        ),
        Err(why) => format!("{measured}\n\n{why}"),
    }
}

/// Measures the running model and says what came out.
pub async fn measure(
    local: &crate::LocalCommandHandle,
    stop: tokio_util::sync::CancellationToken,
) -> Result<String, crate::HostError> {
    let measurement = local.measure_local_speed(stop).await?;
    let paths = argentum_platform::AppPaths::discover();
    let layout = paths
        .ok()
        .and_then(|paths| crate::local_setup::layout(&paths.data_dir));
    let report = match layout {
        Some(layout) => report_for(
            &measurement,
            &layout.models_dir,
            &argentum_platform::detect_hardware(),
        ),
        None => Err("There is no folder for models here.".to_owned()),
    };
    Ok(told(&measurement, &report))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn measurement(model: &str) -> LocalSpeedMeasurement {
        LocalSpeedMeasurement {
            model: model.into(),
            context_tokens: 16384,
            prompt_tokens: 20,
            output_tokens: 128,
            generation_seconds: 3.2,
            tokens_per_second: 40.0,
        }
    }

    fn hardware() -> HardwareInfo {
        HardwareInfo {
            system_memory_bytes: 34_276_524_032,
            gpus: vec![argentum_platform::GpuInfo {
                name: "Test GPU 8GB".into(),
                dedicated_memory_bytes: 8_589_934_592,
            }],
        }
    }

    #[test]
    fn a_report_names_the_repo_a_file_was_downloaded_from() {
        let folder = tempfile::tempdir().expect("a folder");
        let models = folder.path();
        let report = |model: &str| report_for(&measurement(model), models, &hardware());
        assert!(report("Tiny-Q5_K_M.gguf").is_err());
        record_source(models, "Tiny-Q5_K_M.gguf", "tester/Tiny-GGUF");
        record_source(models, "Other-Q4_0.gguf", "not a repository");
        let tiny = report("Tiny-Q5_K_M.gguf").expect("a report");
        assert_eq!(tiny.repo, "tester/Tiny-GGUF");
        assert_eq!(tiny.quant, "Q5_K_M");
        assert_eq!(tiny.gpu, "Test GPU 8GB");
        assert_eq!(tiny.ram_gb, 32);
        let pinned = report("Qwen3.5-4B-Q4_K_M.gguf").expect("one of the list");
        assert_eq!(pinned.repo, "unsloth/Qwen3.5-4B-GGUF");
        assert!(report("Other-Q4_0.gguf").is_err());
        assert!(report("Mine-Q4_0.gguf").is_err());
    }

    #[test]
    fn the_text_shows_the_whole_report_and_that_nothing_was_sent() {
        let measured = measurement("Qwen3.5-4B-Q4_K_M.gguf");
        let none = std::env::temp_dir().join("argentum-no-models");
        let report = report_for(&measured, &none, &hardware());
        let text = told(&measured, &report);
        let entry = report.expect("a report").entry_json();
        assert!(text.contains(&entry), "{text}");
        assert!(text.contains("Nothing was sent"), "{text}");
        assert!(!none.exists());
    }
}
