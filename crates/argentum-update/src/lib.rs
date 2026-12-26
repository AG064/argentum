// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 AG064

//! Checks for, downloads, and installs Argentum releases.
//!
//! Every step runs from an explicit click in Settings. Nothing here runs in the
//! background, and no tool or model can reach it. A download only counts once it
//! matches the SHA-256 published beside it, and the swap restores the previous
//! executable if any step fails.
//!
//! The checksum proves the file arrived intact. Its authenticity rests on TLS to
//! GitHub and on control of the release account, because releases are not signed
//! yet. See `docs/UI_MODULES.md`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;

pub mod addon;
mod der;
pub mod hub;
pub mod runtime_choice;
pub mod sigstore;
pub mod speeds;
pub mod voice;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_URL: &str = "https://api.github.com/repos/AG064/argentum/releases/latest";
/// The desktop app's file name from this version on. Discord matches games by
/// this name, so it must not be `Argentum.exe`.
const EXECUTABLE_ASSET: &str = "argentum-harness.exe";
/// The name the desktop app shipped under before the rename. Releases from
/// 0.1.5 on no longer publish it, so an install still running under it finds no
/// update and is reinstalled from the MSI.
const LEGACY_EXECUTABLE_ASSET: &str = "Argentum.exe";
const CHECKSUM_ASSET: &str = "SHA256SUMS.txt";
const MAX_EXECUTABLE_BYTES: u64 = 512 * 1024 * 1024;
const MAX_CHECKSUM_BYTES: usize = 64 * 1024;
const MAX_METADATA_BYTES: usize = 2 * 1024 * 1024;
const MAX_NOTES_CHARS: usize = 16 * 1024;

/// A plain message, already worded for the person reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError(pub String);

impl std::fmt::Display for UpdateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

fn fail<T>(message: impl Into<String>) -> Result<T, UpdateError> {
    Err(UpdateError(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub page: String,
    pub executable_url: Option<String>,
    pub legacy_executable_url: Option<String>,
    pub checksum_url: Option<String>,
}

impl Release {
    /// The asset this running copy updates from, and its URL. `None` when the
    /// release does not publish that name.
    pub fn executable_for(&self, running: &Path) -> Option<(&'static str, &str)> {
        let (asset, url) = match executable_asset_for(running) {
            EXECUTABLE_ASSET => (EXECUTABLE_ASSET, self.executable_url.as_deref()),
            _ => (
                LEGACY_EXECUTABLE_ASSET,
                self.legacy_executable_url.as_deref(),
            ),
        };
        url.map(|url| (asset, url))
    }
}

/// Which release asset a copy running as `running` installs. Only a copy named
/// `argentum-harness.exe` takes the new asset. Anything else keeps its own name
/// and takes the legacy asset, which holds the same program.
pub fn executable_asset_for(running: &Path) -> &'static str {
    let named_new = running
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case(EXECUTABLE_ASSET));
    if named_new {
        EXECUTABLE_ASSET
    } else {
        LEGACY_EXECUTABLE_ASSET
    }
}

#[derive(Deserialize)]
struct WireRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<WireAsset>,
}

#[derive(Deserialize)]
struct WireAsset {
    name: String,
    browser_download_url: String,
}

/// `(major, minor, patch, is_release)`, so a pre-release sorts below its release.
fn version_key(version: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = version.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (trimmed, None),
    };
    let core = core.split('+').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().map_or(Some(0), |part| part.parse().ok())?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch, pre.is_none()))
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (version_key(candidate), version_key(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// Assets may only come from GitHub over https.
fn trusted_asset_url(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.host_str() == Some("github.com")).then(|| url.to_string())
}

pub fn parse_release(payload: &[u8]) -> Result<Release, UpdateError> {
    let wire: WireRelease = serde_json::from_slice(payload)
        .map_err(|_| UpdateError("The release information could not be read.".into()))?;
    if version_key(&wire.tag_name).is_none() {
        return fail("The latest release does not have a readable version.");
    }
    let asset = |name: &str| {
        wire.assets
            .iter()
            .find(|asset| asset.name == name)
            .and_then(|asset| trusted_asset_url(&asset.browser_download_url))
    };
    Ok(Release {
        version: wire.tag_name.trim_start_matches(['v', 'V']).to_owned(),
        notes: wire
            .body
            .as_deref()
            .unwrap_or_default()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect(),
        page: wire.html_url.clone(),
        executable_url: asset(EXECUTABLE_ASSET),
        legacy_executable_url: asset(LEGACY_EXECUTABLE_ASSET),
        checksum_url: asset(CHECKSUM_ASSET),
    })
}

fn client() -> Result<reqwest::Client, UpdateError> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::limited(5))
        .connect_timeout(Duration::from_secs(15))
        // A download that receives nothing for this long has stalled. Without
        // it a dropped connection could leave the progress bar stuck forever.
        .read_timeout(Duration::from_secs(60))
        .user_agent(concat!("Argentum/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .build()
        .map_err(|_| UpdateError("The update request could not be prepared.".into()))
}

async fn fetch_bounded(
    client: &reqwest::Client,
    url: &str,
    limit: usize,
) -> Result<Vec<u8>, UpdateError> {
    let mut response = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json, */*")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|_| UpdateError("Argentum could not reach GitHub.".into()))?;
    if !response.status().is_success() {
        return fail(format!(
            "GitHub answered with status {}.",
            response.status().as_u16()
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| UpdateError(format!("The download stopped early: {error}")))?
    {
        if body.len() + chunk.len() > limit {
            return fail("The response was larger than expected.");
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub async fn check_latest() -> Result<Release, UpdateError> {
    let client = client()?;
    parse_release(&fetch_bounded(&client, RELEASES_URL, MAX_METADATA_BYTES).await?)
}

/// Find one file's digest in `sha256sum`-style text.
pub fn checksum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let digest = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == file && digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| digest.to_ascii_lowercase())
    })
}

/// Download into `directory` and return the file's path once its checksum matches.
/// On a mismatch or any failure the partial file is removed.
pub async fn download_verified(
    release: &Release,
    running: &Path,
    directory: &Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, UpdateError> {
    let (Some((asset, executable_url)), Some(checksum_url)) = (
        release.executable_for(running),
        release.checksum_url.as_deref(),
    ) else {
        return fail("This release has no Windows update package.");
    };
    download_with(
        &client()?,
        &release.version,
        asset,
        executable_url,
        checksum_url,
        directory,
        &mut progress,
    )
    .await
}

async fn download_with(
    client: &reqwest::Client,
    version: &str,
    asset: &str,
    executable_url: &str,
    checksum_url: &str,
    directory: &Path,
    progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<PathBuf, UpdateError> {
    let sums = fetch_bounded(client, checksum_url, MAX_CHECKSUM_BYTES).await?;
    let expected = checksum_for(&String::from_utf8_lossy(&sums), asset)
        .ok_or_else(|| UpdateError("This release does not list a checksum for the app.".into()))?;

    fs::create_dir_all(directory)
        .map_err(|_| UpdateError("The update folder could not be created.".into()))?;
    let partial = directory.join(format!("Argentum-{version}.partial"));
    let finished = directory.join(format!("Argentum-{version}.exe"));
    let guard = PartialFile::create(&partial)
        .map_err(|_| UpdateError("The update file could not be created.".into()))?;
    stream_checked(
        client,
        executable_url,
        &expected,
        None,
        MAX_EXECUTABLE_BYTES,
        guard.file()?,
        progress,
    )
    .await?;
    guard.finish(&finished)?;
    Ok(finished)
}

/// A download in progress. It is removed when dropped unless [`Self::finish`]
/// moved it into place, so a failure or an abandoned download leaves nothing.
pub(crate) struct PartialFile {
    path: PathBuf,
    file: Option<fs::File>,
}

impl PartialFile {
    pub(crate) fn create(path: &Path) -> std::io::Result<Self> {
        let _ = fs::remove_file(path);
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            file: Some(file),
        })
    }

    pub(crate) fn file(&self) -> Result<&fs::File, UpdateError> {
        self.file
            .as_ref()
            .ok_or_else(|| UpdateError("The download file is closed.".into()))
    }

    pub(crate) fn finish(mut self, target: &Path) -> Result<(), UpdateError> {
        drop(self.file.take());
        fs::rename(&self.path, target)
            .map_err(|error| UpdateError(format!("The download could not be saved: {error}")))?;
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for PartialFile {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Gets a small file whose checksum is known, such as a part of a skill.
pub async fn fetch_checked(url: &str, sha256: &str, limit: usize) -> Result<Vec<u8>, UpdateError> {
    let mut response = client()?
        .get(url)
        .send()
        .await
        .map_err(|_| UpdateError("The download could not start.".into()))?;
    if !response.status().is_success() {
        return fail(format!(
            "The download answered with status {}.",
            response.status().as_u16()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| UpdateError("The download was cut off.".into()))?
    {
        if bytes.len() + chunk.len() > limit {
            return fail("The download is larger than Argentum accepts.");
        }
        bytes.extend_from_slice(&chunk);
    }
    if hex(&Sha256::digest(&bytes)) != sha256 {
        return fail("The download is not the expected file, so it was discarded.");
    }
    Ok(bytes)
}

/// Stream `url` into `file` and confirm its SHA-256, and its size when one is
/// pinned. Anything over `limit` bytes stops the download.
pub(crate) async fn stream_checked(
    client: &reqwest::Client,
    url: &str,
    expected_sha256: &str,
    exact_size: Option<u64>,
    limit: u64,
    mut file: &fs::File,
    progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<(), UpdateError> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|error| UpdateError(format!("The download could not start: {error}")))?;
    if !response.status().is_success() {
        return fail(format!(
            "The download answered with status {}.",
            response.status().as_u16()
        ));
    }
    let total = response.content_length().or(exact_size);
    if total.is_some_and(|total| total > limit) {
        return fail("The download is larger than Argentum accepts.");
    }
    if let (Some(announced), Some(exact)) = (response.content_length(), exact_size) {
        if announced != exact {
            return fail("The download is not the expected size, so it was discarded.");
        }
    }
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| UpdateError(format!("The download stopped early: {error}")))?
    {
        received += chunk.len() as u64;
        if received > limit || exact_size.is_some_and(|exact| received > exact) {
            return fail("The download is larger than Argentum accepts.");
        }
        hasher.update(&chunk);
        file.write_all(&chunk).map_err(|error| {
            UpdateError(format!(
                "The download could not be saved ({error}). Check free disk space."
            ))
        })?;
        progress(received, total);
    }
    if exact_size.is_some_and(|exact| received != exact) {
        return fail("The download stopped early.");
    }
    file.sync_all()
        .map_err(|error| UpdateError(format!("The download could not be saved: {error}")))?;
    if hex(&hasher.finalize()) != expected_sha256 {
        return fail("The download does not match its published checksum, so it was discarded.");
    }
    Ok(())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Feed a reader's bytes into a hasher. sha2 0.11 no longer implements
/// `io::Write` for its hashers, so this reads in chunks instead.
pub(crate) fn hash_reader(
    reader: &mut impl std::io::Read,
    hasher: &mut Sha256,
) -> std::io::Result<()> {
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        hasher.update(&buffer[..read]);
    }
}

/// Whether this process may replace its own executable.
pub fn install_blocker(executable: &Path) -> Option<&'static str> {
    if cfg!(debug_assertions) {
        return Some("This is a development build, so it does not replace itself.");
    }
    if !cfg!(windows) {
        return Some("Installing from the app is only available on Windows so far.");
    }
    let in_build_tree = executable
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case("target"));
    in_build_tree.then_some("This copy runs from a build folder, so it does not replace itself.")
}

/// Put `verified` where `executable` is. The running file can be renamed on Windows
/// but not overwritten, so it moves aside first and comes back if anything fails.
pub fn swap_executable(executable: &Path, verified: &Path) -> Result<(), UpdateError> {
    let staged = executable.with_extension("update-new");
    let previous = executable.with_extension("update-old");
    let _ = fs::remove_file(&previous);
    fs::copy(verified, &staged).map_err(|_| {
        UpdateError(
            "Argentum cannot write to its own folder, so the update was not installed.".into(),
        )
    })?;
    if fs::rename(executable, &previous).is_err() {
        let _ = fs::remove_file(&staged);
        return fail("The running app could not be moved aside, so nothing changed.");
    }
    if fs::rename(&staged, executable).is_err() {
        let _ = fs::rename(&previous, executable);
        let _ = fs::remove_file(&staged);
        return fail("The new version could not be put in place, so the old one was restored.");
    }
    Ok(())
}

/// Undo [`swap_executable`] when the new version could not be started.
pub fn restore_previous(executable: &Path) -> Result<(), UpdateError> {
    let previous = executable.with_extension("update-old");
    let _ = fs::remove_file(executable);
    fs::rename(&previous, executable)
        .map_err(|_| UpdateError("The previous version could not be restored.".into()))
}

/// Remove what the last update left behind. Called at startup, when the previous
/// executable is no longer running.
pub fn clean_after_update(executable: &Path) {
    let _ = fs::remove_file(executable.with_extension("update-old"));
    let _ = fs::remove_file(executable.with_extension("update-new"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.1.1", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "1.0.0-rc.1"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("nonsense", "0.1.0"));
        assert!(!is_newer("1.2.3.4", "0.1.0"));
    }

    fn release_json(executable_url: &str, legacy_url: &str) -> Vec<u8> {
        serde_json::json!({
            "tag_name": "v0.2.0",
            "body": "Notes",
            "html_url": "https://github.com/AG064/argentum/releases/tag/v0.2.0",
            "assets": [
                { "name": "argentum-harness.exe", "browser_download_url": executable_url },
                { "name": "Argentum.exe", "browser_download_url": legacy_url },
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/AG064/argentum/releases/download/v0.2.0/SHA256SUMS.txt" },
                { "name": "other.zip", "browser_download_url": "https://github.com/x" }
            ]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn release_parsing_finds_the_package() {
        let release = parse_release(&release_json(
            "https://github.com/AG064/argentum/releases/download/v0.2.0/argentum-harness.exe",
            "https://github.com/AG064/argentum/releases/download/v0.2.0/Argentum.exe",
        ))
        .expect("release");
        assert_eq!(release.version, "0.2.0");
        assert!(release.executable_url.is_some());
        assert!(release.legacy_executable_url.is_some());
        assert!(release.checksum_url.is_some());
    }

    #[test]
    fn each_running_name_takes_its_own_asset() {
        assert_eq!(
            executable_asset_for(Path::new(r"argentum-harness.exe")),
            EXECUTABLE_ASSET
        );
        assert_eq!(
            executable_asset_for(Path::new(r"ARGENTUM-HARNESS.EXE")),
            EXECUTABLE_ASSET
        );
        assert_eq!(
            executable_asset_for(Path::new(r"Argentum.exe")),
            LEGACY_EXECUTABLE_ASSET
        );
        let release = Release {
            version: "0.2.0".into(),
            notes: String::new(),
            page: String::new(),
            executable_url: Some("https://github.com/AG064/argentum/a".into()),
            legacy_executable_url: None,
            checksum_url: None,
        };
        assert_eq!(
            release.executable_for(Path::new(r"argentum-harness.exe")),
            Some((EXECUTABLE_ASSET, "https://github.com/AG064/argentum/a"))
        );
        // A release that only publishes the new name cannot update a legacy install.
        assert_eq!(release.executable_for(Path::new(r"Argentum.exe")), None);
    }

    #[test]
    fn assets_from_anywhere_else_are_ignored() {
        for url in [
            "http://github.com/AG064/argentum/Argentum.exe",
            "https://evil.example/Argentum.exe",
            "https://github.com.evil.example/Argentum.exe",
            "not a url",
        ] {
            let release = parse_release(&release_json(url, url)).expect("release");
            assert_eq!(release.executable_url, None, "{url}");
            assert_eq!(release.legacy_executable_url, None, "{url}");
        }
    }

    #[test]
    fn malformed_metadata_is_an_error() {
        assert!(parse_release(b"{").is_err());
        assert!(parse_release(br#"{"tag_name":"latest"}"#).is_err());
    }

    #[test]
    fn checksums_must_be_well_formed_and_exact() {
        let digest = "a".repeat(64);
        let sums = format!(
            "{digest}  Argentum.exe\n{}  Other.exe\nshort  Bad.exe\n",
            "b".repeat(64)
        );
        assert_eq!(checksum_for(&sums, "Argentum.exe"), Some(digest.clone()));
        assert_eq!(
            checksum_for(&format!("{digest} *Argentum.exe"), "Argentum.exe"),
            Some(digest)
        );
        assert_eq!(checksum_for(&sums, "Bad.exe"), None);
        assert_eq!(checksum_for(&sums, "Argentum"), None);
    }

    #[tokio::test]
    async fn a_release_without_the_package_downloads_nothing() {
        let release = Release {
            version: "0.2.0".into(),
            notes: String::new(),
            page: String::new(),
            executable_url: None,
            legacy_executable_url: None,
            checksum_url: None,
        };
        let directory =
            std::env::temp_dir().join(format!("argentum-update-{}", std::process::id()));
        let result = download_verified(
            &release,
            Path::new(r"argentum-harness.exe"),
            &directory,
            |_, _| {},
        )
        .await;
        assert!(result.is_err());
        assert!(!directory.exists());
    }

    /// Answers each request by path, over a real socket, until the test ends.
    fn serve(routes: Vec<(&'static str, Vec<u8>)>) -> String {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut request = [0u8; 2048];
                let read = stream.read(&mut request).unwrap_or(0);
                let head = String::from_utf8_lossy(&request[..read]).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let body = routes
                    .iter()
                    .find(|(route, _)| *route == path)
                    .map(|(_, body)| body.clone());
                let (status, body) = match body {
                    Some(body) => ("200 OK", body),
                    None => ("404 Not Found", Vec::new()),
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        format!("http://{address}")
    }

    async fn download(base: &str, directory: &Path) -> Result<PathBuf, UpdateError> {
        download_with(
            &reqwest::Client::new(),
            "9.9.9",
            EXECUTABLE_ASSET,
            &format!("{base}/argentum-harness.exe"),
            &format!("{base}/SHA256SUMS.txt"),
            directory,
            &mut |_, _| {},
        )
        .await
    }

    #[tokio::test]
    async fn a_matching_download_is_kept() {
        let payload = b"new program".to_vec();
        let sums = format!("{}  argentum-harness.exe\n", hex(&Sha256::digest(&payload)));
        let base = serve(vec![
            ("/argentum-harness.exe", payload.clone()),
            ("/SHA256SUMS.txt", sums.into_bytes()),
        ]);
        let directory = scratch("match");
        let path = download(&base, &directory).await.expect("download");
        assert_eq!(fs::read(&path).expect("read"), payload);
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[tokio::test]
    async fn a_tampered_download_is_discarded() {
        let sums = format!(
            "{}  argentum-harness.exe\n",
            hex(&Sha256::digest(b"the real program"))
        );
        let base = serve(vec![
            ("/argentum-harness.exe", b"something else".to_vec()),
            ("/SHA256SUMS.txt", sums.into_bytes()),
        ]);
        let directory = scratch("tampered");
        let error = download(&base, &directory).await.expect_err("mismatch");
        assert!(error.0.contains("checksum"), "{}", error.0);
        assert_eq!(fs::read_dir(&directory).expect("list").count(), 0);
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[tokio::test]
    async fn a_release_with_no_listed_checksum_downloads_nothing() {
        let base = serve(vec![
            ("/argentum-harness.exe", b"program".to_vec()),
            ("/SHA256SUMS.txt", b"nothing useful here".to_vec()),
        ]);
        let directory = scratch("unlisted");
        assert!(download(&base, &directory).await.is_err());
        assert_eq!(fs::read_dir(&directory).expect("list").count(), 0);
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[tokio::test]
    async fn a_legacy_install_downloads_the_legacy_asset() {
        let payload = b"same program".to_vec();
        let sums = format!("{}  Argentum.exe\n", hex(&Sha256::digest(&payload)));
        let base = serve(vec![
            ("/Argentum.exe", payload.clone()),
            ("/SHA256SUMS.txt", sums.into_bytes()),
        ]);
        let directory = scratch("legacy");
        let path = download_with(
            &reqwest::Client::new(),
            "9.9.9",
            LEGACY_EXECUTABLE_ASSET,
            &format!("{base}/Argentum.exe"),
            &format!("{base}/SHA256SUMS.txt"),
            &directory,
            &mut |_, _| {},
        )
        .await
        .expect("download");
        assert_eq!(fs::read(&path).expect("read"), payload);
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    fn scratch(name: &str) -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("argentum-update-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("scratch");
        directory
    }

    #[test]
    fn swap_replaces_the_executable_and_can_be_undone() {
        let directory = scratch("swap");
        let executable = directory.join("Argentum.exe");
        let verified = directory.join("verified.bin");
        fs::write(&executable, "old").expect("old");
        fs::write(&verified, "new").expect("new");

        swap_executable(&executable, &verified).expect("swap");
        assert_eq!(fs::read_to_string(&executable).expect("read"), "new");
        assert_eq!(
            fs::read_to_string(executable.with_extension("update-old")).expect("read"),
            "old"
        );

        restore_previous(&executable).expect("restore");
        assert_eq!(fs::read_to_string(&executable).expect("read"), "old");
        assert!(!executable.with_extension("update-old").exists());
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[test]
    fn a_failed_swap_leaves_the_original_in_place() {
        let directory = scratch("fail");
        let executable = directory.join("Argentum.exe");
        fs::write(&executable, "old").expect("old");

        let missing = directory.join("does-not-exist");
        assert!(swap_executable(&executable, &missing).is_err());
        assert_eq!(fs::read_to_string(&executable).expect("read"), "old");
        assert!(!executable.with_extension("update-new").exists());
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[test]
    fn cleanup_removes_only_update_leftovers() {
        let directory = scratch("clean");
        let executable = directory.join("Argentum.exe");
        fs::write(&executable, "current").expect("current");
        fs::write(executable.with_extension("update-old"), "x").expect("old");
        clean_after_update(&executable);
        assert!(executable.exists());
        assert!(!executable.with_extension("update-old").exists());
        fs::remove_dir_all(&directory).expect("cleanup");
    }

    #[test]
    fn build_folders_never_replace_themselves() {
        assert!(install_blocker(Path::new(r"C:\repo\target\release\argentum.exe")).is_some());
    }
}
