//! In-app update check + download + install (issue #35).
//!
//! Slice 1 is check + download + verify. Slice 2 adds `install`:
//! after the UI's explicit confirm (never automatic), Rust
//! re-verifies the file's SHA-256 against the download-time hash
//! and starts that exact installer, and the command then closes
//! the app. No updater plugin and no signing keys are involved;
//! see the integrity note on `install`. The verified installer
//! lands in a known temp location
//! (`<temp>/retro-hub-update/<tag>/<file>`) with its SHA-256.
//!
//! Check channel: the pinned prerelease-inclusive GitHub releases
//! feed of this repo (decided on #35). Deliberately not GitHub's
//! `releases/latest` URL, which only ever serves the latest stable
//! release and would hide prerelease test builds, and no moving
//! `latest` tag is created. (A future signed-release step could
//! replace this hand-rolled flow with the Tauri updater plugin
//! pointed at a pinned versioned `latest.json`.)
//!
//! Integrity in this slice: the downloaded installer's SHA-256
//! must match the release's published `SHA256SUMS.txt` before the
//! file is kept. That proves the bytes match what the release
//! published; it does not prove publisher identity (builds are
//! unsigned for now, accepted on #35).

// On Linux the in-app updater is disabled (#155: the release
// asset it knows is the Windows NSIS installer, and no Linux
// self-update design exists yet); the pure check/download
// helpers below stay compiled for the Windows build and the
// unit tests, but are dead in the Linux binary.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

const REPO: &str = "kylezlm28-cmyk/retro-hub";
/// GitHub API base for this repo's releases (prereleases included).
const API_BASE: &str = "https://api.github.com";
/// The pinned update feed: newest releases of this repo, test
/// (prerelease) builds included. See the module docs.
const RELEASES_FEED_PATH: &str = "/repos/kylezlm28-cmyk/retro-hub/releases?per_page=20";
const CHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
/// Total budget for the tiny checksums file.
const CHECKSUMS_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// Total budget for the installer stream: generous for slow links
/// (256 MiB cap), but bounded so a stalled connection cannot pend
/// forever (review Medium/Low on PR #74).
const INSTALLER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(600);
/// How long verified downloads stay in the temp root before the
/// startup sweep prunes their version folder (review Low on #74).
const UPDATE_TEMP_TTL: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 60 * 60);
const CHECKSUMS_NAME: &str = "SHA256SUMS.txt";
/// The Windows installer asset suffix (NSIS setup executable).
const SETUP_SUFFIX: &str = "-setup.exe";
/// Real installers are ~5 MiB today; 256 MiB is generous headroom
/// and refuses a runaway or wrong-asset download before it fills
/// the disk (same guardrail shape as the Xenia download).
const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;
/// `SHA256SUMS.txt` is a few short lines; cap it small.
const MAX_CHECKSUMS_BYTES: u64 = 64 * 1024;

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// One newer release the UI can offer, in the shape the page needs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCandidate {
    pub tag: String,
    /// Tag without the leading `v` (may carry a suffix, e.g. `0.1.1-test`).
    pub version: String,
    /// Release body ("what's new"), shown as plain text.
    pub notes: Option<String>,
    pub published_at: Option<String>,
    pub installer_name: String,
    pub installer_size: u64,
}

/// Result of one check. `state` is `available`, `current`, or
/// `unavailable`; the command never errors for network/feed
/// problems, so the startup caller can fail open silently and the
/// Settings caller can show `message` as-is.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub state: String,
    pub current_version: String,
    pub candidate: Option<UpdateCandidate>,
    pub message: Option<String>,
}

/// A downloaded and checksum-verified installer in the known temp
/// location, ready for the user to run manually (slice 1) or for
/// slice 2's apply step to consume.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedUpdate {
    pub tag: String,
    pub version: String,
    pub file_name: String,
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

/// Numeric `maj.min.z` core of a version/tag: leading `v` optional,
/// any `-suffix` ignored (`v0.1.1-test` -> `(0, 1, 1)`).
fn parse_version(input: &str) -> (u64, u64, u64) {
    let core = input.trim().trim_start_matches(['v', 'V']);
    let core = core.split('-').next().unwrap_or(core);
    let mut parts = [0u64; 3];
    for (slot, part) in parts.iter_mut().zip(core.split('.')) {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        *slot = digits.parse().unwrap_or(0);
    }
    (parts[0], parts[1], parts[2])
}

fn version_label(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

/// Version embedded in an installer asset name
/// (`Retro.Hub_0.1.0_x64-setup.exe` -> `(0, 1, 0)`): the first
/// `maj.min.z` digit run in the name. This is what the release
/// actually ships, so it outranks the tag when the two drift
/// apart (issue #88: tag `v0.1.1-test` carrying a 0.1.0 build was
/// offered to a 0.1.0 install).
fn asset_version(name: &str) -> Option<(u64, u64, u64)> {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let mut parts = [0u64; 3];
            let mut ok = true;
            let mut j = i;
            for (slot, part) in parts.iter_mut().enumerate() {
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if start == j {
                    ok = false;
                    break;
                }
                *part = name[start..j].parse().ok()?;
                if slot < 2 {
                    if j >= bytes.len() || bytes[j] != b'.' {
                        ok = false;
                        break;
                    }
                    j += 1;
                }
            }
            if ok {
                return Some((parts[0], parts[1], parts[2]));
            }
        }
        i += 1;
    }
    None
}

/// True when the release ships a build strictly newer than the
/// installed one. The installer asset's own version decides when
/// it has one; the tag is only the fallback for asset names
/// without a version. Suffixes (`-test`) never make an equal core
/// newer: `v0.1.0-test` does not update a 0.1.0 install.
fn is_newer_release(
    release: &GithubRelease,
    asset: &GithubAsset,
    current: (u64, u64, u64),
) -> bool {
    let candidate = asset_version(&asset.name).unwrap_or_else(|| parse_version(&release.tag_name));
    candidate > current
}

fn setup_asset(release: &GithubRelease) -> Option<&GithubAsset> {
    release
        .assets
        .iter()
        .find(|a| a.name.ends_with(SETUP_SUFFIX))
}

/// Newest non-draft release newer than `current` that ships a
/// Windows installer asset. Feed order is not trusted; selection
/// is by published time, then version.
fn pick_candidate(releases: &[GithubRelease], current: (u64, u64, u64)) -> Option<UpdateCandidate> {
    let mut best: Option<(&GithubRelease, &GithubAsset)> = None;
    for release in releases {
        if release.draft {
            continue;
        }
        let Some(asset) = setup_asset(release) else {
            continue;
        };
        if !is_newer_release(release, asset, current) {
            continue;
        }
        let better = match best {
            None => true,
            Some((best_release, _)) => {
                let stamp = release.published_at.as_deref().unwrap_or("");
                let best_stamp = best_release.published_at.as_deref().unwrap_or("");
                stamp > best_stamp
                    || (stamp == best_stamp
                        && parse_version(&release.tag_name) > parse_version(&best_release.tag_name))
            }
        };
        if better {
            best = Some((release, asset));
        }
    }
    best.map(|(release, asset)| UpdateCandidate {
        tag: release.tag_name.clone(),
        version: version_label(&release.tag_name),
        notes: release.body.clone().filter(|b| !b.trim().is_empty()),
        published_at: release.published_at.clone(),
        installer_name: asset.name.clone(),
        installer_size: asset.size,
    })
}

fn unavailable(message: String) -> UpdateStatus {
    UpdateStatus {
        state: "unavailable".to_string(),
        current_version: current_version().to_string(),
        candidate: None,
        message: Some(message),
    }
}

fn api_client(timeout: Option<std::time::Duration>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(format!("RetroHub/{}", current_version()))
        // The JSON API must not bounce us anywhere else.
        .redirect(reqwest::redirect::Policy::none());
    if let Some(t) = timeout {
        builder = builder.timeout(t);
    }
    builder
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))
}

/// Hosts a release asset (or a redirect hop to it) may live on:
/// `github.com` itself and GitHub's asset CDN
/// (`objects.githubusercontent.com` and sister subdomains, where
/// release downloads actually redirect). Everything else —
/// including any `http` downgrade — is refused (#74 review).
fn host_allowed(host: Option<&str>) -> bool {
    match host {
        Some("github.com") => true,
        Some(h) => h.ends_with(".githubusercontent.com"),
        None => false,
    }
}

fn is_loopback_host(host: Option<&str>) -> bool {
    matches!(host, Some("127.0.0.1" | "localhost" | "::1" | "[::1]"))
}

fn url_allowed(url: &reqwest::Url, allow_loopback: bool) -> bool {
    if allow_loopback && is_loopback_host(url.host_str()) {
        return matches!(url.scheme(), "http" | "https");
    }
    url.scheme() == "https" && host_allowed(url.host_str())
}

/// Validate a feed-supplied asset URL before requesting it.
fn validate_download_url(url: &str, allow_loopback: bool) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url)
        .map_err(|_| format!("invalid download URL in the release: {url}"))?;
    if url_allowed(&parsed, allow_loopback) {
        return Ok(());
    }
    Err(format!(
        "refusing download from {} (only https on github.com or its asset CDN is allowed)",
        parsed.host_str().unwrap_or("an unknown host")
    ))
}

/// Client for asset/checksum downloads: connect + total timeouts,
/// and a redirect policy that follows at most 5 hops, only to
/// `url_allowed` targets (https on GitHub hosts in production;
/// loopback only via the test seam). Blocked hops surface as the
/// 3xx response, which the caller rejects.
fn download_client(
    total_timeout: std::time::Duration,
    allow_loopback: bool,
) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(format!("RetroHub/{}", current_version()))
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(total_timeout)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            if url_allowed(attempt.url(), allow_loopback) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))
}

/// One update check against the pinned feed. Never errors: every
/// failure (offline, rate-limited, bad feed) comes back as
/// `unavailable` so startup can fail open and Settings can explain.
pub async fn check() -> UpdateStatus {
    // Linux (#155): no in-app update path yet (the known release
    // asset is the Windows NSIS installer). Say so plainly
    // instead of offering a Windows setup file; `unavailable`
    // keeps startup failing open and Settings showing the text.
    #[cfg(not(windows))]
    {
        unavailable(
            "In-app updates are not available on Linux yet; download new versions manually."
                .to_string(),
        )
    }
    #[cfg(windows)]
    check_from(&format!("{API_BASE}{RELEASES_FEED_PATH}")).await
}

async fn check_from(feed_url: &str) -> UpdateStatus {
    let client = match api_client(Some(CHECK_TIMEOUT)) {
        Ok(c) => c,
        Err(e) => return unavailable(e),
    };
    let response = match client
        .get(feed_url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(_) => {
            return unavailable(
                "Couldn't reach GitHub to check for updates. You can keep playing; \
                 try again from Settings when you're back online."
                    .to_string(),
            )
        }
    };
    let status = response.status();
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return unavailable("GitHub rate-limited the update check; try again later.".to_string());
    }
    if !status.is_success() {
        return unavailable(format!("Update check failed (server answered {status})."));
    }
    let releases: Vec<GithubRelease> = match response.json().await {
        Ok(r) => r,
        Err(_) => return unavailable("The update feed answered with unreadable data.".to_string()),
    };
    match pick_candidate(&releases, parse_version(current_version())) {
        Some(candidate) => UpdateStatus {
            state: "available".to_string(),
            current_version: current_version().to_string(),
            candidate: Some(candidate),
            message: None,
        },
        None => UpdateStatus {
            state: "current".to_string(),
            current_version: current_version().to_string(),
            candidate: None,
            message: Some(format!(
                "You're on the latest version ({})",
                current_version()
            )),
        },
    }
}

/// A release tag safe to use in a URL and as a folder name.
fn valid_tag(tag: &str) -> bool {
    // "." and ".." pass the charset check below but are path
    // traversal/directory aliases, never release tags (#74 review).
    tag != "."
        && tag != ".."
        && !tag.is_empty()
        && tag.len() <= 100
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_installer_name(name: &str) -> bool {
    !name.is_empty() && !name.contains(['/', '\\']) && name.ends_with(SETUP_SUFFIX)
}

/// Asset names compare equal when they differ only by the
/// space/dot rename GitHub applies on upload (`Retro Hub_...` in
/// the sums file, `Retro.Hub_...` as the release asset, issue
/// #88). Only that one separator is normalized; the hash still
/// has to match exactly.
fn asset_names_match(entry: &str, file_name: &str) -> bool {
    entry == file_name || entry.replace(' ', ".") == file_name.replace(' ', ".")
}

/// Expected lowercase SHA-256 for `file_name` from a
/// `SHA256SUMS.txt` body (`<hash>  <name>` lines; a `*` binary
/// marker before the name is tolerated). The name is the rest of
/// the line after the hash, so names containing spaces parse as
/// one name. An exact-name entry wins over normalized matches;
/// that cannot bypass the hash check because the returned hash
/// is still compared exactly against the downloaded bytes.
/// Normalized matches must agree on a single hash or the lookup
/// refuses (None) instead of guessing.
fn parse_checksums(text: &str, file_name: &str) -> Option<String> {
    let mut normalized: Option<String> = None;
    for line in text.lines() {
        let Some(split) = line.find(|c: char| c.is_whitespace()) else {
            continue;
        };
        let (hash, rest) = line.split_at(split);
        let name = rest.trim().trim_start_matches('*');
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) || name.is_empty() {
            continue;
        }
        if name == file_name {
            return Some(hash.to_lowercase());
        }
        if asset_names_match(name, file_name) {
            let hash = hash.to_lowercase();
            match &normalized {
                None => normalized = Some(hash),
                Some(found) if *found == hash => {}
                Some(_) => return None,
            }
        }
    }
    normalized
}

fn update_root() -> PathBuf {
    std::env::temp_dir().join("retro-hub-update")
}

/// `<temp>/retro-hub-update/<tag>/` — the known slice-1 landing
/// spot for verified downloads.
fn update_dir(tag: &str) -> PathBuf {
    update_root().join(tag)
}

fn is_part_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "part")
}

fn older_than(
    mtime: Option<std::time::SystemTime>,
    ttl: std::time::Duration,
    now: std::time::SystemTime,
) -> bool {
    mtime.is_some_and(|t| now.duration_since(t).map(|d| d >= ttl).unwrap_or(false))
}

/// Startup sweep of the update temp root (#74 review): removes
/// leftover `.part` files (never a completed verified download)
/// at any age, and prunes whole version folders untouched for
/// the TTL. Best-effort throughout, like the staging cleanups:
/// a folder that cannot be read or removed is simply skipped.
pub fn sweep_old_downloads() {
    sweep_update_temp(
        &update_root(),
        UPDATE_TEMP_TTL,
        std::time::SystemTime::now(),
    );
}

fn sweep_update_temp(root: &Path, ttl: std::time::Duration, now: std::time::SystemTime) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_dir() {
            if let Ok(inner) = std::fs::read_dir(&path) {
                for file in inner.flatten() {
                    let file_path = file.path();
                    if is_part_file(&file_path) {
                        let _ = std::fs::remove_file(&file_path);
                    }
                }
            }
            // Age by the newest contained file (last download
            // activity in that version folder); an empty folder
            // falls back to its own mtime.
            let mut newest: Option<std::time::SystemTime> = None;
            if let Ok(inner) = std::fs::read_dir(&path) {
                for file in inner.flatten() {
                    if let Ok(m) = file.metadata().and_then(|m| m.modified()) {
                        newest = Some(newest.map_or(m, |n: std::time::SystemTime| n.max(m)));
                    }
                }
            }
            let newest = newest.or_else(|| meta.modified().ok());
            if older_than(newest, ttl, now) {
                let _ = std::fs::remove_dir_all(&path);
            }
        } else if is_part_file(&path) {
            let _ = std::fs::remove_file(&path);
        }
    }
}

async fn fetch_release_by_tag(
    client: &reqwest::Client,
    api_base: &str,
    tag: &str,
) -> Result<GithubRelease, String> {
    let url = format!("{api_base}/repos/{REPO}/releases/tags/{tag}");
    let response = client
        .get(&url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("couldn't reach GitHub for the release: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "release {tag} answered {} while looking up the download",
            response.status()
        ));
    }
    response
        .json()
        .await
        .map_err(|e| format!("release {tag} answered with unreadable data: {e}"))
}

/// Download one release's installer to the known temp location and
/// verify it against the release's `SHA256SUMS.txt`. The asset URL
/// and expected hash are re-read from the release itself (never
/// trusted from the caller beyond tag + asset name). On any
/// failure the partial/mismatched file is deleted and nothing is
/// kept. `on_progress(downloaded, total)` fires per chunk.
pub async fn download<F>(
    tag: &str,
    installer_name: &str,
    on_progress: F,
) -> Result<DownloadedUpdate, String>
where
    F: Fn(u64, u64),
{
    // Linux (#155): see `check`; never download the Windows
    // installer there.
    #[cfg(not(windows))]
    {
        let _ = (tag, installer_name, &on_progress);
        Err(
            "In-app updates are not available on Linux yet; download new versions manually"
                .to_string(),
        )
    }
    #[cfg(windows)]
    download_from(API_BASE, tag, installer_name, false, on_progress).await
}

async fn download_from<F>(
    api_base: &str,
    tag: &str,
    installer_name: &str,
    allow_loopback: bool,
    on_progress: F,
) -> Result<DownloadedUpdate, String>
where
    F: Fn(u64, u64),
{
    if !valid_tag(tag) {
        return Err(format!("invalid release tag {tag:?}"));
    }
    if !valid_installer_name(installer_name) {
        return Err(format!("invalid installer name {installer_name:?}"));
    }
    let api = api_client(Some(CHECK_TIMEOUT))?;
    let release = fetch_release_by_tag(&api, api_base, tag).await?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == installer_name)
        .ok_or_else(|| format!("installer {installer_name} not found in release {tag}"))?;
    if asset.size > MAX_INSTALLER_BYTES {
        return Err(format!(
            "installer is {} bytes, over the {} byte limit; refusing to download",
            asset.size, MAX_INSTALLER_BYTES
        ));
    }
    let checksums_asset = release
        .assets
        .iter()
        .find(|a| a.name == CHECKSUMS_NAME)
        .ok_or_else(|| {
            format!("release {tag} has no {CHECKSUMS_NAME}; refusing an unverified download")
        })?;

    // Feed-supplied URLs are validated before any request, and
    // fetches use the timeout+redirect-policy download client.
    validate_download_url(&asset.browser_download_url, allow_loopback)?;
    validate_download_url(&checksums_asset.browser_download_url, allow_loopback)?;

    // Expected hash first (fail fast before the big download).
    let sums_client = download_client(CHECKSUMS_TIMEOUT, allow_loopback)?;
    let mut sums_response = sums_client
        .get(&checksums_asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("couldn't download {CHECKSUMS_NAME}: {e}"))?;
    if !sums_response.status().is_success() {
        return Err(format!(
            "{CHECKSUMS_NAME} answered {}",
            sums_response.status()
        ));
    }
    let mut sums: Vec<u8> = Vec::new();
    while let Some(chunk) = sums_response
        .chunk()
        .await
        .map_err(|e| format!("{CHECKSUMS_NAME} download interrupted: {e}"))?
    {
        if sums.len() as u64 + chunk.len() as u64 > MAX_CHECKSUMS_BYTES {
            return Err(format!(
                "{CHECKSUMS_NAME} is over the size limit; refusing it"
            ));
        }
        sums.extend_from_slice(&chunk);
    }
    let sums_text = String::from_utf8_lossy(&sums);
    let expected = parse_checksums(&sums_text, installer_name).ok_or_else(|| {
        format!("no checksum entry for {installer_name} in {CHECKSUMS_NAME}; refusing the download")
    })?;

    let dir = update_dir(tag);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("cannot create download folder: {e}"))?;
    let dest = dir.join(installer_name);
    let part = dir.join(format!("{installer_name}.part"));

    let client = download_client(INSTALLER_TIMEOUT, allow_loopback)?;
    let mut response = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .map_err(|e| format!("couldn't start the installer download: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("installer download answered {}", response.status()));
    }
    let total = response.content_length().unwrap_or(asset.size);
    let mut downloaded: u64 = 0;
    let mut hasher = Sha256::new();
    let mut too_large = false;
    let mut stream_error: Option<String> = None;
    {
        let mut file = tokio::fs::File::create(&part)
            .await
            .map_err(|e| format!("cannot create download file: {e}"))?;
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(e) => {
                    stream_error = Some(format!("installer download interrupted: {e}"));
                    break;
                }
            };
            downloaded += chunk.len() as u64;
            if downloaded > MAX_INSTALLER_BYTES {
                too_large = true;
                break;
            }
            hasher.update(&chunk);
            if let Err(e) = file.write_all(&chunk).await {
                stream_error = Some(format!("cannot write download file: {e}"));
                break;
            }
            on_progress(downloaded, total);
        }
        if !too_large && stream_error.is_none() {
            if let Err(e) = file.flush().await {
                stream_error = Some(format!("cannot finish download file: {e}"));
            }
        }
    }
    // Any failure after the .part file exists removes it: a kept
    // partial is never a valid verified download (#74 review).
    if let Some(e) = stream_error {
        tokio::fs::remove_file(&part).await.ok();
        return Err(e);
    }
    if too_large {
        tokio::fs::remove_file(&part).await.ok();
        return Err(format!(
            "installer download refused: over the {MAX_INSTALLER_BYTES} byte limit"
        ));
    }
    let actual: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(&expected) {
        tokio::fs::remove_file(&part).await.ok();
        return Err(format!(
            "checksum mismatch for {installer_name}: the downloaded file was deleted and \
             nothing was installed"
        ));
    }
    tokio::fs::remove_file(&dest).await.ok();
    tokio::fs::rename(&part, &dest)
        .await
        .map_err(|e| format!("cannot keep the downloaded installer: {e}"))?;
    on_progress(downloaded, total);
    Ok(DownloadedUpdate {
        tag: tag.to_string(),
        version: version_label(tag),
        file_name: installer_name.to_string(),
        path: dest.display().to_string(),
        size_bytes: downloaded,
        sha256: actual,
    })
}

/// Canonical path of a file inside the update download folder.
/// Refuses anything outside it, so neither the folder opener nor
/// the installer launch can be pointed at an arbitrary file.
fn canonical_update_file(path: &str) -> Result<PathBuf, String> {
    let root = update_root();
    let canonical_root = root
        .canonicalize()
        .map_err(|_| "update download folder not found".to_string())?;
    let canonical = Path::new(path)
        .canonicalize()
        .map_err(|_| "downloaded installer not found".to_string())?;
    if !canonical.starts_with(&canonical_root) {
        return Err("refusing to use a file outside the update download folder".to_string());
    }
    Ok(canonical)
}

/// Streaming SHA-256 of one file, lowercase hex (the form the
/// release checksums and `DownloadedUpdate.sha256` carry).
/// Test-only since `install` hashes through its held handle.
#[cfg(test)]
fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = open_shared_read(path)?;
    hash_reader(&mut file)
}

fn hash_reader<R: std::io::Read>(reader: &mut R) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("cannot read the downloaded installer: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Open the installer for reading with `FILE_SHARE_READ` on
/// Windows (#128 QA Low): other processes may read the file but
/// cannot write to or replace it while the handle is open, which
/// closes the gap between hashing the file and spawning it.
/// The caller keeps the handle until after the spawn.
fn open_shared_read(path: &Path) -> Result<std::fs::File, String> {
    let opened = {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ (0x0000_0001): share read, deny write/delete.
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0x0000_0001)
                .open(path)
        }
        #[cfg(not(windows))]
        {
            std::fs::File::open(path)
        }
    };
    opened.map_err(|e| format!("cannot read the downloaded installer: {e}"))
}

/// Slice 2 (issue #35): start the exact downloaded installer after
/// re-verifying its SHA-256 against the hash recorded at download
/// time. Confinement and the installer-name rule are re-checked
/// here, and any mismatch refuses without starting anything.
/// The caller (the Tauri command) closes the app right after this
/// returns Ok; this function never waits for the installer.
/// Integrity note: the expected hash originates from the same
/// release's `SHA256SUMS.txt` (same channel as the download), and
/// builds are unsigned, so this proves the bytes are unchanged
/// since verification, not publisher identity.
pub fn install(path: &str, expected_sha256: &str) -> Result<(), String> {
    let canonical = canonical_update_file(path)?;
    let file_name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !valid_installer_name(file_name) {
        return Err("refusing to start a file that is not a downloaded installer".to_string());
    }
    let expected = expected_sha256.trim();
    if expected.is_empty() {
        return Err("refusing to install without the verified checksum".to_string());
    }
    // Hash through the shared-read handle and keep it open until
    // after the spawn, so the bytes that were verified are the
    // bytes that start (#128 QA Low, hash-to-spawn TOCTOU).
    let mut held = open_shared_read(&canonical)?;
    let actual = hash_reader(&mut held)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(
            "installer checksum no longer matches the verified download; not starting it"
                .to_string(),
        );
    }
    #[cfg(windows)]
    {
        std::process::Command::new(&canonical)
            .spawn()
            .map_err(|e| format!("cannot start the installer: {e}"))?;
        drop(held);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err(
            "installing an update in-app is not available on Linux yet; download the new \
             version manually"
                .to_string(),
        )
    }
}

/// Open Explorer with the verified installer selected. Refuses any
/// path outside the update download folder. This never executes
/// the installer itself: running it stays a manual user decision.
pub fn show_in_folder(path: &str) -> Result<(), String> {
    let canonical = canonical_update_file(path)?;
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(format!("/select,{}", canonical.display()))
            .spawn()
            .map_err(|e| format!("cannot open the folder: {e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        // Linux (#155): open the containing folder with the
        // desktop handler. The path is the already-confined
        // canonical file; `xdg-open` gets it as one argument
        // (no shell), and its parent is what the user browses.
        let folder = canonical.parent().unwrap_or(canonical.as_path());
        std::process::Command::new("xdg-open")
            .arg(folder)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot open the folder: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex as StdMutex;

    #[test]
    fn version_core_ignores_prefix_and_suffix() {
        assert_eq!(parse_version("v0.1.1-test"), (0, 1, 1));
        assert_eq!(parse_version("0.2.0"), (0, 2, 0));
        assert_eq!(parse_version("v1"), (1, 0, 0));
        assert_eq!(parse_version("v0.1.0-test"), (0, 1, 0));
        assert!(parse_version("v0.1.1-test") > parse_version("v0.1.0"));
        assert_eq!(version_label("v0.1.1-test"), "0.1.1-test");
    }

    fn release(
        tag: &str,
        published: &str,
        draft: bool,
        installer: Option<(&str, u64)>,
    ) -> GithubRelease {
        let mut assets = vec![GithubAsset {
            name: "retro-hub-server.exe".to_string(),
            size: 10,
            browser_download_url: "https://example.invalid/server.exe".to_string(),
        }];
        if let Some((name, size)) = installer {
            assets.push(GithubAsset {
                name: name.to_string(),
                size,
                browser_download_url: format!("https://example.invalid/{name}"),
            });
        }
        GithubRelease {
            tag_name: tag.to_string(),
            body: Some("notes".to_string()),
            published_at: Some(published.to_string()),
            draft,
            assets,
        }
    }

    #[test]
    fn pick_candidate_skips_drafts_older_and_installerless_releases() {
        let releases = vec![
            release(
                "v9.9.9",
                "2026-12-12T00:00:00Z",
                true,
                Some(("New-setup.exe", 1)),
            ),
            release(
                "v0.1.0-test",
                "2026-12-10T21:00:00Z",
                false,
                Some(("Old-setup.exe", 1)),
            ),
            release("v0.2.0", "2026-12-11T00:00:00Z", false, None),
            release(
                "v0.1.1-test",
                "2026-12-10T22:00:00Z",
                false,
                Some(("Retro.Hub_0.1.1_x64-setup.exe", 4998615)),
            ),
        ];
        let picked = pick_candidate(&releases, (0, 1, 0)).expect("candidate");
        assert_eq!(picked.tag, "v0.1.1-test");
        assert_eq!(picked.version, "0.1.1-test");
        assert_eq!(picked.installer_name, "Retro.Hub_0.1.1_x64-setup.exe");
        assert_eq!(picked.installer_size, 4998615);
        assert_eq!(picked.notes.as_deref(), Some("notes"));
        // Nothing newer than 0.2.0 in this feed.
        assert!(pick_candidate(&releases, (0, 2, 0)).is_none());
        assert!(pick_candidate(&releases, (9, 9, 9)).is_none());
    }

    #[test]
    fn drifted_tag_does_not_offer_older_or_equal_asset_builds() {
        // Issue #88 repro: tag v0.1.1-test carrying the 0.1.0 build
        // must not be offered to a 0.1.0 install.
        let drifted = vec![release(
            "v0.1.1-test",
            "2026-12-10T22:00:00Z",
            false,
            Some(("Retro.Hub_0.1.0_x64-setup.exe", 1)),
        )];
        assert!(pick_candidate(&drifted, (0, 1, 0)).is_none());
        // An equal-core -test tag is not newer either.
        let equal_test = vec![release(
            "v0.1.0-test",
            "2026-12-10T22:00:00Z",
            false,
            Some(("Retro.Hub_0.1.0_x64-setup.exe", 1)),
        )];
        assert!(pick_candidate(&equal_test, (0, 1, 0)).is_none());
        // A truly newer asset build is offered.
        let newer = vec![release(
            "v0.1.1-test",
            "2026-12-10T22:00:00Z",
            false,
            Some(("Retro.Hub_0.1.1_x64-setup.exe", 1)),
        )];
        assert!(pick_candidate(&newer, (0, 1, 0)).is_some());
        assert!(pick_candidate(&newer, (0, 1, 1)).is_none());
        // Asset names without a version fall back to the tag.
        let unversioned = vec![release(
            "v0.2.0",
            "2026-12-10T22:00:00Z",
            false,
            Some(("Retro.Hub_x64-setup.exe", 1)),
        )];
        assert!(pick_candidate(&unversioned, (0, 1, 0)).is_some());
        assert_eq!(
            asset_version("Retro.Hub_0.1.0_x64-setup.exe"),
            Some((0, 1, 0))
        );
        assert_eq!(asset_version("retro-hub-server.exe"), None);
    }

    #[test]
    fn checksums_parse_finds_installer_and_rejects_junk() {
        let text = "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789  Retro.Hub_0.1.0_x64-setup.exe\n\
                    deadbeef  other.bin\n\
                    not-a-hash  Retro.Hub_0.1.0_x64-setup.exe\n";
        assert_eq!(
            parse_checksums(text, "Retro.Hub_0.1.0_x64-setup.exe").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
        assert_eq!(parse_checksums(text, "missing-setup.exe"), None);
        // Binary-marker form.
        let text2 =
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef *Retro.Hub-setup.exe\n";
        assert_eq!(
            parse_checksums(text2, "Retro.Hub-setup.exe").as_deref(),
            Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
        );
        // Issue #88: the sums entry carries the pre-rename name
        // with a space; the asset name has the dot GitHub substituted.
        let spaced = "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789  Retro Hub_0.1.0_x64-setup.exe\n";
        assert_eq!(
            parse_checksums(spaced, "Retro.Hub_0.1.0_x64-setup.exe").as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"),
            "space/dot rename still finds the entry"
        );
        // A different version under normalized matching never matches.
        assert_eq!(
            parse_checksums(spaced, "Retro.Hub_0.1.1_x64-setup.exe"),
            None
        );
        // Two normalized matches with different hashes refuse.
        let ambiguous = format!(
            "{}  Retro Hub_0.1.0_x64-setup.exe\n{}  Retro Hub_0.1.0_x64-setup.exe\n",
            "a".repeat(64),
            "b".repeat(64)
        );
        assert_eq!(
            parse_checksums(&ambiguous, "Retro.Hub_0.1.0_x64-setup.exe"),
            None,
            "ambiguous normalized entries refuse instead of guessing"
        );
    }

    #[test]
    fn tag_and_installer_name_validation() {
        assert!(valid_tag("v0.1.1-test"));
        assert!(!valid_tag("../evil"));
        assert!(!valid_tag("a/b"));
        assert!(!valid_tag(""));
        assert!(!valid_tag("."), "dot alias rejected explicitly");
        assert!(!valid_tag(".."), "dot-dot alias rejected explicitly");
        assert!(valid_installer_name("Retro.Hub_0.1.0_x64-setup.exe"));
        assert!(!valid_installer_name("dir/evil-setup.exe"));
        assert!(!valid_installer_name("retro-hub-server.exe"));
    }

    #[test]
    fn show_in_folder_rejects_paths_outside_the_update_folder() {
        let outside = std::env::temp_dir().join(format!(
            "retro-hub-update-outside-test-{}-{:?}.exe",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&outside, b"x").expect("write outside");
        // Ensure the update root exists so only the prefix check
        // can reject this (not a missing-folder error).
        let root = update_dir("v0.0.0-test");
        std::fs::create_dir_all(&root).expect("update root");
        let err = show_in_folder(&outside.display().to_string())
            .expect_err("outside path must be refused");
        assert!(err.contains("outside"), "unexpected error: {err}");
        let _ = std::fs::remove_file(&outside);
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn unique_tag(suffix: &str) -> String {
        format!(
            "v0.0.0-{suffix}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        )
    }

    #[test]
    fn hash_file_matches_the_download_digest() {
        let dir = update_dir(&unique_tag("hash"));
        std::fs::create_dir_all(&dir).expect("update dir");
        let file = dir.join("Retro.Hub_0.0.0_x64-setup.exe");
        std::fs::write(&file, b"known installer bytes").expect("write");
        assert_eq!(
            hash_file(&file).expect("hash"),
            sha256_hex(b"known installer bytes")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_refuses_a_checksum_mismatch_without_starting() {
        let tag = unique_tag("mismatch");
        let dir = update_dir(&tag);
        std::fs::create_dir_all(&dir).expect("update dir");
        let file = dir.join("Retro.Hub_0.0.0_x64-setup.exe");
        std::fs::write(&file, b"installer bytes").expect("write");
        let err = install(&file.display().to_string(), &sha256_hex(b"other bytes"))
            .expect_err("mismatch must refuse");
        assert!(err.contains("no longer matches"), "unexpected error: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_refuses_non_installer_names_inside_the_folder() {
        let tag = unique_tag("name");
        let dir = update_dir(&tag);
        std::fs::create_dir_all(&dir).expect("update dir");
        let file = dir.join("notes.txt");
        std::fs::write(&file, b"installer bytes").expect("write");
        let err = install(&file.display().to_string(), &sha256_hex(b"installer bytes"))
            .expect_err("non-installer name must refuse");
        assert!(
            err.contains("not a downloaded installer"),
            "unexpected error: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_refuses_paths_outside_the_update_folder() {
        let outside = std::env::temp_dir().join(format!(
            "retro-hub-install-outside-{}-{:?}.exe",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&outside, b"x").expect("write outside");
        let root = update_dir("v0.0.0-test");
        std::fs::create_dir_all(&root).expect("update root");
        let err = install(&outside.display().to_string(), &sha256_hex(b"x"))
            .expect_err("outside path must refuse");
        assert!(err.contains("outside"), "unexpected error: {err}");
        let _ = std::fs::remove_file(&outside);
    }

    /// Slice-1 download flow against the loopback stand-in: the
    /// verified installer lands in the known temp location with
    /// progress reported; a wrong checksum deletes the file.
    #[tokio::test]
    async fn download_verifies_checksums_and_lands_in_temp() {
        let tag = "v0.1.1-test";
        let installer = "Retro.Hub_0.1.0_x64-setup.exe";
        let payload: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
        let good_hash = sha256_hex(&payload);

        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            installer,
            true,
            InstallerKind::Normal,
            3,
        )
        .await;
        let progress = std::sync::Arc::new(StdMutex::new(Vec::new()));
        let seen = progress.clone();
        let result = download_from(&base, tag, installer, true, move |downloaded, total| {
            seen.lock()
                .expect("progress lock")
                .push((downloaded, total));
        })
        .await
        .expect("download verifies");
        let expected_path = update_dir(tag).join(installer);
        assert_eq!(result.path, expected_path.display().to_string());
        assert_eq!(result.file_name, installer);
        assert_eq!(result.version, "0.1.1-test");
        assert_eq!(result.size_bytes, payload.len() as u64);
        assert_eq!(result.sha256, good_hash);
        assert_eq!(
            std::fs::read(&expected_path).expect("landed installer"),
            payload,
            "verified file lands in the known temp location"
        );
        let last_progress = {
            let guard = progress.lock().expect("progress lock");
            guard.last().copied()
        };
        assert_eq!(
            last_progress,
            Some((payload.len() as u64, payload.len() as u64)),
            "progress reaches completion"
        );
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));

        // Mismatch: same flow with a wrong expected hash must
        // error and keep no installer file.
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &"0".repeat(64),
            installer,
            true,
            InstallerKind::Normal,
            3,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("mismatched checksum must fail");
        assert!(err.contains("checksum mismatch"), "unexpected error: {err}");
        assert!(
            !expected_path.exists(),
            "mismatched download is deleted, nothing kept"
        );
        let _ = std::fs::remove_file(expected_path.with_file_name(format!("{installer}.part")));
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));
    }

    /// Issue #88: the sums file names the installer with the
    /// space GitHub renamed to a dot in the asset name. The
    /// download verifies against that entry, and a wrong hash
    /// under the spaced name is still refused outright.
    #[tokio::test]
    async fn download_matches_space_named_sums_entry() {
        // Distinct tag per download test: they run in parallel and
        // each owns its temp version folder (the redirect test
        // owns v0.1.3-test).
        let tag = "v0.1.5-test";
        let installer = "Retro.Hub_0.1.0_x64-setup.exe";
        let spaced = "Retro Hub_0.1.0_x64-setup.exe";
        let payload: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        let good_hash = sha256_hex(&payload);
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            spaced,
            true,
            InstallerKind::Normal,
            3,
        )
        .await;
        let result = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect("space-named sums entry verifies the dot-named asset");
        assert_eq!(result.sha256, good_hash);
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));

        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &"0".repeat(64),
            spaced,
            true,
            InstallerKind::Normal,
            3,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("wrong hash under the spaced name must fail");
        assert!(err.contains("checksum mismatch"), "unexpected error: {err}");
        assert!(!update_dir(tag).join(installer).exists(), "nothing kept");
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));
    }

    /// #74 review: refusal paths must fail closed before any
    /// installer bytes are kept — no checksums asset in the
    /// release, and no checksums entry for the installer.
    #[tokio::test]
    async fn download_refuses_without_checksums_asset_or_entry() {
        // Distinct tag per download test: they run in parallel
        // and each owns its temp version folder.
        let tag = "v0.1.2-test";
        let installer = "Retro.Hub_0.1.0_x64-setup.exe";
        let payload: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let good_hash = sha256_hex(&payload);
        let dest = update_dir(tag).join(installer);
        let part = update_dir(tag).join(format!("{installer}.part"));
        let _ = std::fs::remove_dir_all(update_dir(tag));

        // No SHA256SUMS.txt asset at all: refuse after the
        // release lookup alone (1 request), keep nothing.
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            installer,
            false,
            InstallerKind::Normal,
            1,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("missing checksums asset must refuse");
        assert!(err.contains("no SHA256SUMS"), "unexpected error: {err}");
        assert!(!dest.exists() && !part.exists(), "nothing kept");
        handle.await.expect("fixture task");

        // Checksums present but no entry for this installer:
        // refuse after release + checksums (2 requests).
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            "other-setup.exe",
            true,
            InstallerKind::Normal,
            2,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("missing checksum entry must refuse");
        assert!(err.contains("no checksum entry"), "unexpected error: {err}");
        assert!(!dest.exists() && !part.exists(), "nothing kept");
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));
    }

    /// #74 review: same-host (allowlisted) redirects land after
    /// verification; a blocked cross-host redirect and a
    /// truncated body error out and keep no file (no .part left).
    #[tokio::test]
    async fn download_redirects_and_truncation() {
        let tag = "v0.1.3-test";
        let installer = "Retro.Hub_0.1.0_x64-setup.exe";
        let payload: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        let good_hash = sha256_hex(&payload);
        let dest = update_dir(tag).join(installer);
        let part = update_dir(tag).join(format!("{installer}.part"));

        // Same-host redirect (loopback seam): release, checksums,
        // installer 301, then the final target — 4 requests.
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            installer,
            true,
            InstallerKind::RedirectSameHost,
            4,
        )
        .await;
        let result = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect("same-host redirect lands verified");
        assert_eq!(result.sha256, good_hash);
        assert_eq!(std::fs::read(&dest).expect("landed"), payload);
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));

        // Blocked redirect: refused at the 301 (3 requests).
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            installer,
            true,
            InstallerKind::RedirectBlocked,
            3,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("blocked redirect must fail");
        assert!(err.contains("answered 301"), "unexpected error: {err}");
        assert!(!dest.exists() && !part.exists(), "nothing kept");
        handle.await.expect("fixture task");

        // Truncated body (declared longer than sent): stream
        // error, .part removed.
        let (base, handle) = serve_download_fixture(
            tag,
            installer,
            &payload,
            &good_hash,
            installer,
            true,
            InstallerKind::Truncated,
            3,
        )
        .await;
        let err = download_from(&base, tag, installer, true, |_, _| {})
            .await
            .expect_err("truncated body must fail");
        assert!(err.contains("interrupted"), "unexpected error: {err}");
        assert!(!dest.exists() && !part.exists(), "partial removed");
        handle.await.expect("fixture task");
        let _ = std::fs::remove_dir_all(update_dir(tag));
    }

    #[test]
    fn download_url_validation() {
        // Production rule (allow_loopback=false).
        assert!(validate_download_url(
            "https://github.com/o/r/releases/download/v1/x-setup.exe",
            false
        )
        .is_ok());
        assert!(validate_download_url("https://objects.githubusercontent.com/x", false).is_ok());
        assert!(validate_download_url("https://raw.githubusercontent.com/x", false).is_ok());
        assert!(validate_download_url("http://github.com/x-setup.exe", false).is_err());
        assert!(validate_download_url("https://evil.example.com/x-setup.exe", false).is_err());
        assert!(validate_download_url("https://sub.github.com/x", false).is_err());
        assert!(validate_download_url("http://127.0.0.1:8080/x", false).is_err());
        // Test seam only.
        assert!(validate_download_url("http://127.0.0.1:8080/x", true).is_ok());
        assert!(validate_download_url("https://evil.example.com/x", true).is_err());
    }

    #[test]
    fn sweep_prunes_old_version_folders_and_part_files() {
        let root = std::env::temp_dir().join(format!(
            "retro-hub-update-sweep-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let old_dir = root.join("v0.0.1-old");
        let new_dir = root.join("v0.1.1-test");
        std::fs::create_dir_all(&old_dir).expect("old dir");
        std::fs::create_dir_all(&new_dir).expect("new dir");
        let now = std::time::SystemTime::now();
        let set_mtime = |path: &std::path::Path, when: std::time::SystemTime| {
            std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .expect("open for mtime")
                .set_modified(when)
                .expect("set mtime");
        };
        std::fs::write(old_dir.join("old-setup.exe"), b"old").expect("old file");
        set_mtime(
            &old_dir.join("old-setup.exe"),
            now - std::time::Duration::from_secs(30 * 24 * 60 * 60),
        );
        std::fs::write(new_dir.join("new-setup.exe"), b"new").expect("new file");
        std::fs::write(new_dir.join("leftover-setup.exe.part"), b"part").expect("part file");
        std::fs::write(root.join("stray.part"), b"part").expect("stray part");

        sweep_update_temp(&root, std::time::Duration::from_secs(7 * 24 * 60 * 60), now);

        assert!(!old_dir.exists(), "stale version folder pruned");
        assert!(
            new_dir.join("new-setup.exe").exists(),
            "fresh download kept"
        );
        assert!(
            !new_dir.join("leftover-setup.exe.part").exists(),
            "leftover .part removed at any age"
        );
        assert!(
            !root.join("stray.part").exists(),
            "stray .part at root removed"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum InstallerKind {
        Normal,
        RedirectSameHost,
        RedirectBlocked,
        Truncated,
    }

    /// Serve the requests of `download_from` (release JSON by
    /// tag, checksums, installer) on loopback, answering by path
    /// regardless of order. `requests` is the exact number of
    /// HTTP requests the flow under test is expected to make, so
    /// the server task finishes exactly then.
    #[allow(clippy::too_many_arguments)]
    async fn serve_download_fixture(
        tag: &str,
        installer: &str,
        payload: &[u8],
        expected_hash: &str,
        sums_entry_name: &str,
        include_sums: bool,
        kind: InstallerKind,
        requests: usize,
    ) -> (String, tokio::task::JoinHandle<()>) {
        // Std listener on a blocking thread: the fixture must not
        // depend on tokio's `net` feature being enabled in the
        // client-only build.
        use std::io::{Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base = format!("http://{addr}");
        let release_path = format!("/repos/{REPO}/releases/tags/{tag}");
        let mut assets = vec![serde_json::json!({
            "name": installer, "size": payload.len(),
            "browser_download_url": format!("{base}/dl/{installer}")
        })];
        if include_sums {
            assets.push(serde_json::json!({
                "name": CHECKSUMS_NAME, "size": 100,
                "browser_download_url": format!("{base}/dl/{CHECKSUMS_NAME}")
            }));
        }
        let release_json = serde_json::json!({
            "tag_name": tag,
            "body": "test release",
            "published_at": "2026-12-10T22:19:01Z",
            "draft": false,
            "prerelease": true,
            "assets": assets,
        })
        .to_string();
        let sums = format!("{expected_hash}  {sums_entry_name}\n");
        // (status, body, Location header, declared length override)
        type Route = (u16, Vec<u8>, Option<String>, Option<u64>);
        let mut routes: HashMap<String, Route> = HashMap::new();
        routes.insert(release_path, (200, release_json.into_bytes(), None, None));
        routes.insert(
            format!("/dl/{CHECKSUMS_NAME}"),
            (200, sums.into_bytes(), None, None),
        );
        match kind {
            InstallerKind::Normal => {
                routes.insert(
                    format!("/dl/{installer}"),
                    (200, payload.to_vec(), None, None),
                );
            }
            InstallerKind::RedirectSameHost => {
                routes.insert(
                    format!("/dl/{installer}"),
                    (
                        301,
                        Vec::new(),
                        Some(format!("{base}/dl/{installer}-final")),
                        None,
                    ),
                );
                routes.insert(
                    format!("/dl/{installer}-final"),
                    (200, payload.to_vec(), None, None),
                );
            }
            InstallerKind::RedirectBlocked => {
                routes.insert(
                    format!("/dl/{installer}"),
                    (
                        301,
                        Vec::new(),
                        Some("https://example.invalid/evil-setup.exe".to_string()),
                        None,
                    ),
                );
            }
            InstallerKind::Truncated => {
                // Declare more bytes than are sent, then close:
                // the client stream must error, not hang or keep
                // the partial file.
                routes.insert(
                    format!("/dl/{installer}"),
                    (
                        200,
                        payload.to_vec(),
                        None,
                        Some(payload.len() as u64 + 4096),
                    ),
                );
            }
        }
        let handle = tokio::task::spawn_blocking(move || {
            for _ in 0..requests {
                let Ok((mut sock, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0u8; 8192];
                let mut req: Vec<u8> = Vec::new();
                loop {
                    match sock.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let text = String::from_utf8_lossy(&req);
                let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
                let (status, body, location, declared) =
                    routes
                        .get(&path)
                        .cloned()
                        .unwrap_or((404, b"nope".to_vec(), None, None));
                let mut header = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
                    declared.unwrap_or(body.len() as u64)
                );
                if let Some(loc) = location {
                    header.push_str(&format!("Location: {loc}\r\n"));
                }
                header.push_str("\r\n");
                if sock.write_all(header.as_bytes()).is_err() {
                    return;
                }
                if sock.write_all(&body).is_err() {
                    return;
                }
                let _ = sock.shutdown(std::net::Shutdown::Both);
            }
        });
        (base, handle)
    }
}
