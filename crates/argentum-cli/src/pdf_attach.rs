// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! The text of a PDF the owner attaches. A PDF is untrusted input, so it is
//! never parsed in this process: the fixed PDF worker reads it in its own
//! isolated process and this module only reads the worker's bounded report.
//! Where the worker is not installed (it ships in the optional artifacts
//! package, on Windows) there is no text, and the runtime refuses the PDF
//! with a reason.

/// The page text and page count in a worker report, or nothing when the
/// report is not what the worker writes.
pub fn parse_pdf_manifest(manifest: &[u8]) -> (Option<String>, Option<u32>) {
    let Ok(report) = serde_json::from_slice::<serde_json::Value>(manifest) else {
        return (None, None);
    };
    let pages = report["pages"].as_array();
    let text = pages.map(|pages| {
        pages
            .iter()
            .filter_map(|page| page["text"].as_str())
            .map(|text| text.replace("\r\n", "\n"))
            .collect::<Vec<_>>()
            .join("\n\n")
    });
    let count = report["page_count"]
        .as_u64()
        .and_then(|count| u32::try_from(count).ok())
        .or_else(|| pages.and_then(|pages| u32::try_from(pages.len()).ok()));
    (text.filter(|text| !text.trim().is_empty()), count)
}

/// The text and page count of a PDF, or nothing when it cannot be read here.
#[cfg(all(windows, feature = "artifacts"))]
pub fn read_pdf_text(pdf: &[u8]) -> (Option<String>, Option<u32>) {
    use sha2::{Digest, Sha256};
    let Some(root) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.join("artifacts")))
    else {
        return (None, None);
    };
    let worker = root.join("argentum-pdf-worker.exe");
    let pdfium = root.join("pdfium.dll");
    let Ok(worker_bytes) = std::fs::read(&worker) else {
        return (None, None);
    };
    let worker_sha = format!("{:x}", Sha256::digest(&worker_bytes));
    let Ok(paths) = argentum_platform::AppPaths::discover() else {
        return (None, None);
    };
    let private_root = paths.data_dir.join("pdf-read");
    let pdf = pdf.to_vec();
    // The caller may already be inside a runtime, so the worker gets its own
    // thread and runtime.
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let run = runtime
            .block_on(argentum_execution::run_isolated_pdf_worker(
                &worker,
                &worker_sha,
                &pdfium,
                &pdf,
                &private_root,
                &tokio_util::sync::CancellationToken::new(),
            ))
            .ok()?;
        let manifest = (run.exit_code == Some(0) && !run.timed_out)
            .then(|| std::fs::read(run.directory.join("output/render.json")).ok())
            .flatten();
        let _ = std::fs::remove_dir_all(&run.directory);
        Some(parse_pdf_manifest(&manifest?))
    })
    .join()
    .ok()
    .flatten()
    .unwrap_or((None, None))
}

#[cfg(not(all(windows, feature = "artifacts")))]
pub fn read_pdf_text(_pdf: &[u8]) -> (Option<String>, Option<u32>) {
    (None, None)
}

#[cfg(test)]
mod tests {
    use super::parse_pdf_manifest;

    #[test]
    fn the_worker_report_gives_text_and_page_count() {
        let report = serde_json::json!({
            "page_count": 2,
            "pages": [{"number": 1, "text": "Hello\r\nworld"}, {"number": 2, "text": "Second"}]
        });
        let (text, pages) = parse_pdf_manifest(report.to_string().as_bytes());
        assert_eq!(text.as_deref(), Some("Hello\nworld\n\nSecond"));
        assert_eq!(pages, Some(2));
    }

    #[test]
    fn an_unreadable_or_empty_report_gives_no_text() {
        assert_eq!(parse_pdf_manifest(b"not json"), (None, None));
        let scanned = serde_json::json!({"page_count": 1, "pages": [{"text": "  \n"}]});
        assert_eq!(
            parse_pdf_manifest(scanned.to_string().as_bytes()),
            (None, Some(1))
        );
    }
}
