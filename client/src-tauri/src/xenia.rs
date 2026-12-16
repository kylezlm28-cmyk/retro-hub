//! Automatic Xenia Canary install (issue #5, R2).
//!
//! Downloads one pinned Windows build from the official Xenia
//! release repository over HTTPS, verifies its SHA-256 before
//! touching the archive, then extracts it with a zip-slip-safe
//! extractor (no traversal, no absolute paths, no symlinks) into a
//! staging folder and renames it into place. The caller saves the
//! resulting exe path into the client settings.
//!
//! Pinned values, verified 2026-12-10:
//! - Tag `02d2cb5` of `xenia-canary/xenia-canary-releases`
//!   (release "02d2cb5_canary_experimental"), asset
//!   `xenia_canary_windows_.zip`.
//! - SHA-256 taken from that release asset's GitHub API digest and
//!   re-verified locally by downloading the zip
//!   (`sha256sum` matched `1adbb2c1...0796`); the zip contains
//!   `xenia_canary.exe` at its root plus `LICENSE`.

// The pinned Windows download/install path below is compiled
// only into Windows builds (see `install`); on Linux the helpers
// stay available to the unit tests but are dead in the binary.
#![cfg_attr(not(windows), allow(dead_code))]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
#[cfg_attr(not(windows), allow(unused_imports))]
use tokio::io::AsyncWriteExt;

pub const XENIA_VERSION: &str = "02d2cb5";
pub const XENIA_URL: &str = "https://github.com/xenia-canary/xenia-canary-releases/releases/download/02d2cb5/xenia_canary_windows_.zip";
pub const XENIA_SHA256: &str = "1adbb2c1c69cbd5fabadb43d03b4c407db3b245de922e11aba699867c68d0796";
pub const XENIA_EXE_NAME: &str = "xenia_canary.exe";

/// Cap on the downloaded zip: the real one is ~5 MiB, so 64 MiB is
/// generous headroom; anything larger is refused before the SHA-256
/// check instead of filling the disk first.
const MAX_DOWNLOAD_BYTES: u64 = 64 * 1024 * 1024;

/// Cap on total extracted bytes: the real zip extracts to ~16 MiB,
/// so anything near this cap is a zip bomb, not an emulator.
const MAX_EXTRACTED_BYTES: u64 = 256 * 1024 * 1024;

fn download_exceeds_cap(downloaded: u64) -> bool {
    downloaded > MAX_DOWNLOAD_BYTES
}

fn oversized_download_error(downloaded: u64) -> String {
    format!(
        "Xenia download refused: {downloaded} bytes exceeds the 64 MiB ({MAX_DOWNLOAD_BYTES} bytes) limit"
    )
}
const MAX_ENTRIES: usize = 10_000;

/// Managed install folder + exe for the pinned version, under
/// `<emulators_dir>` (the app-data `emulators` folder).
pub fn managed_exe_path(emulators_dir: &Path) -> PathBuf {
    emulators_dir
        .join(format!("xenia-{XENIA_VERSION}"))
        .join(XENIA_EXE_NAME)
}

pub(crate) fn is_https(url: &str) -> bool {
    url.starts_with("https://")
}

/// Streamed SHA-256 of one file.
pub fn sha256_of_file(path: &Path) -> Result<String, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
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

/// Verify `path` against an expected lowercase hex SHA-256.
pub fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_of_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {}: expected {expected}, got {actual}; refusing to unpack",
            path.display()
        ))
    }
}

/// Strict entry-name check, independent of the host OS path rules
/// (a zip made anywhere must not escape on Windows either): no
/// backslashes, no absolute or drive paths, no `..`, no empty,
/// trailing-dot/space or `:`-bearing components (Windows ADS),
/// and no Windows device names (CON, NUL, COM1, ...), which
/// Windows silently maps onto hardware. Shared with the RetroArch
/// 7z extractor (`retroarch.rs`), which applies the same rules.
pub(crate) fn validate_entry_name(name: &str) -> Result<PathBuf, String> {
    let reject = |why: &str| format!("unsafe zip entry {name:?}: {why}");
    if name.is_empty() {
        return Err(reject("empty name"));
    }
    if name.contains('\\') {
        return Err(reject("backslash separator"));
    }
    if name.starts_with('/') {
        return Err(reject("absolute path"));
    }
    let bytes = name.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return Err(reject("drive/absolute path"));
    }
    if name.chars().any(|c| c.is_control()) {
        return Err(reject("control character"));
    }
    let trimmed = name.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(reject("empty name"));
    }
    let mut out = PathBuf::new();
    for part in trimmed.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(reject("traversal or empty component"));
        }
        if part.contains(':') {
            return Err(reject("colon in component"));
        }
        if part.ends_with(['.', ' ']) {
            return Err(reject("trailing dot or space in component"));
        }
        let stem = part.split('.').next().unwrap_or(part).to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem[3..].bytes().all(|b| b.is_ascii_digit())
                && &stem[3..] != "0")
        {
            return Err(reject("Windows device name"));
        }
        out.push(part);
    }
    Ok(out)
}

/// Extract `zip_path` into `dest_dir` (created if needed), refusing
/// traversal/absolute/symlink entries and capping the total size.
/// Returns the path of `xenia_canary.exe` inside `dest_dir`.
pub fn extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    extract_zip_with_exe(zip_path, dest_dir, XENIA_EXE_NAME)
}

/// Same safe extraction for another managed emulator whose exe sits
/// at the archive root (PPSSPP, issue #26): the entry rules, caps
/// and symlink refusals are identical, only the expected exe name
/// differs.
pub(crate) fn extract_zip_with_exe(
    zip_path: &Path,
    dest_dir: &Path,
    exe_name: &str,
) -> Result<PathBuf, String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|e| format!("cannot open downloaded zip {}: {e}", zip_path.display()))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| format!("cannot read downloaded zip: {e}"))?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!(
            "zip has {} entries, over the {MAX_ENTRIES} limit; refusing to unpack",
            archive.len()
        ));
    }
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("cannot create emulator folder {}: {e}", dest_dir.display()))?;

    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("cannot read zip entry {i}: {e}"))?;
        let raw_name = entry
            .name()
            .map_err(|e| format!("bad zip entry name at {i}: {e}"))?
            .into_owned();
        let rel = validate_entry_name(&raw_name)?;
        // Second layer: the zip crate's own sanitized path must
        // agree with ours.
        match entry.enclosed_name() {
            Some(enclosed) if enclosed == rel => {}
            _ => return Err(format!("unsafe zip entry {raw_name:?}: traversal")),
        }
        // Symlinks and other non-regular entries never extract.
        if entry.is_symlink() {
            return Err(format!("unsafe zip entry {raw_name:?}: symlink"));
        }
        if let Some(mode) = entry.unix_mode() {
            let kind = mode & 0o170000;
            if kind == 0o120000 {
                return Err(format!("unsafe zip entry {raw_name:?}: symlink"));
            }
            if kind != 0 && kind != 0o100000 && kind != 0o040000 {
                return Err(format!(
                    "unsafe zip entry {raw_name:?}: special file (mode {mode:o})"
                ));
            }
        }
        let out_path = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)
                .map_err(|e| format!("cannot create folder {}: {e}", out_path.display()))?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
        }
        let mut out = std::fs::File::create(&out_path)
            .map_err(|e| format!("cannot write {}: {e}", out_path.display()))?;
        let mut written: u64 = 0;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("cannot unpack {raw_name:?}: {e}"))?;
            if n == 0 {
                break;
            }
            written += n as u64;
            total += n as u64;
            if total > MAX_EXTRACTED_BYTES {
                return Err("extracted size over the 256 MiB cap; refusing to unpack".to_string());
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("cannot write {}: {e}", out_path.display()))?;
        }
        let _ = written;
    }

    let exe = dest_dir.join(exe_name);
    if !exe.is_file() {
        return Err(format!(
            "archive did not contain {exe_name} at its root; refusing to use it"
        ));
    }
    Ok(exe)
}

pub(crate) fn https_only_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))
}

/// Download the pinned zip into `emulators_dir`, verify it, extract
/// it to a staging folder, and rename that into the managed folder.
/// `on_progress(downloaded, total)` reports download progress
/// (`total` is 0 when the server sent no length).
pub async fn install(
    emulators_dir: &Path,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf, String> {
    // Linux (#155): Xenia Canary has no official Linux build
    // pinned here, so the Windows auto-install is disabled
    // cleanly. A manually configured Xenia path in Settings is
    // still honoured by `ensure_xenia` (main.rs) when the file
    // exists; Xbox 360 Play otherwise fails plainly here.
    #[cfg(not(windows))]
    {
        let _ = (emulators_dir, on_progress);
        Err(
            "Xenia auto-install is not available on Linux yet; Xbox 360 games cannot be \
             played on Linux yet (set a manual Xenia path in Settings if you have a \
             Linux build)"
                .to_string(),
        )
    }
    #[cfg(windows)]
    install_pinned_windows(emulators_dir, on_progress).await
}

/// Windows pinned download + install (see the module docs).
#[cfg(windows)]
async fn install_pinned_windows(
    emulators_dir: &Path,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf, String> {
    if !is_https(XENIA_URL) {
        return Err("refusing to download Xenia from a non-HTTPS URL".to_string());
    }
    let exe = managed_exe_path(emulators_dir);
    if exe.is_file() {
        return Ok(exe);
    }
    tokio::fs::create_dir_all(emulators_dir)
        .await
        .map_err(|e| format!("cannot create emulator folder: {e}"))?;

    let zip_tmp = emulators_dir.join(format!(".xenia-{XENIA_VERSION}.zip.tmp"));
    tokio::fs::remove_file(&zip_tmp).await.ok();

    let client = https_only_client()?;
    let mut response = client
        .get(XENIA_URL)
        .send()
        .await
        .map_err(|e| format!("cannot download Xenia Canary: {e}"))?;
    if response.url().scheme() != "https" {
        return Err("download redirected away from HTTPS; refusing".to_string());
    }
    if !response.status().is_success() {
        return Err(format!(
            "Xenia download failed: server answered {}",
            response.status()
        ));
    }
    let total = response.content_length().unwrap_or(0);
    if download_exceeds_cap(total) {
        return Err(oversized_download_error(total));
    }
    let mut downloaded: u64 = 0;
    let mut too_large = false;
    {
        let mut file = tokio::fs::File::create(&zip_tmp)
            .await
            .map_err(|e| format!("cannot create download file: {e}"))?;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("Xenia download interrupted: {e}"))?
        {
            downloaded += chunk.len() as u64;
            if download_exceeds_cap(downloaded) {
                too_large = true;
                break;
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("cannot write download file: {e}"))?;
            on_progress(downloaded, total);
        }
        if !too_large {
            file.flush()
                .await
                .map_err(|e| format!("cannot finish download file: {e}"))?;
        }
    }
    if too_large {
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(oversized_download_error(downloaded));
    }
    // Verify the whole download before it is unpacked; on mismatch
    // the file is deleted and nothing was extracted.
    if let Err(e) = verify_sha256(&zip_tmp, XENIA_SHA256) {
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(e);
    }
    on_progress(downloaded, total);

    let staging = emulators_dir.join(format!(".xenia-staging-{XENIA_VERSION}"));
    let final_dir = exe
        .parent()
        .expect("managed exe path has a parent")
        .to_path_buf();
    tokio::fs::remove_dir_all(&staging).await.ok();
    let staging_zip = zip_tmp.clone();
    let staging2 = staging.clone();
    let extracted = tokio::task::spawn_blocking(move || extract_zip(&staging_zip, &staging2))
        .await
        .map_err(|e| format!("unpack worker failed: {e}"))?;
    if let Err(e) = extracted {
        tokio::fs::remove_dir_all(&staging).await.ok();
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(e);
    }
    // Both names are constants we built, so these removals only ever
    // touch our own staging/managed folders.
    tokio::fs::remove_dir_all(&final_dir).await.ok();
    tokio::fs::rename(&staging, &final_dir)
        .await
        .map_err(|e| format!("cannot move Xenia into place: {e}"))?;
    tokio::fs::remove_file(&zip_tmp).await.ok();
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("retro-hub-xenia-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8], Option<u32>)]) {
        let file = std::fs::File::create(path).expect("zip file");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data, mode) in entries {
            let mut opts = options;
            if let Some(mode) = mode {
                opts = opts.unix_permissions(*mode);
            }
            writer.start_file(*name, opts).expect("start entry");
            writer.write_all(data).expect("write entry");
        }
        writer.finish().expect("finish zip");
    }

    #[test]
    fn pinned_source_is_https_official_github_release() {
        assert!(is_https(XENIA_URL));
        assert_eq!(
            XENIA_URL,
            "https://github.com/xenia-canary/xenia-canary-releases/releases/download/02d2cb5/xenia_canary_windows_.zip"
        );
        assert_eq!(XENIA_SHA256.len(), 64);
        assert!(XENIA_SHA256
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn download_cap_is_64_mib_and_refuses_above_it() {
        assert_eq!(MAX_DOWNLOAD_BYTES, 64 * 1024 * 1024);
        assert!(!download_exceeds_cap(0));
        assert!(!download_exceeds_cap(MAX_DOWNLOAD_BYTES));
        assert!(download_exceeds_cap(MAX_DOWNLOAD_BYTES + 1));
        let err = oversized_download_error(MAX_DOWNLOAD_BYTES + 1);
        assert!(err.contains("refused"), "{err}");
        assert!(err.contains("64 MiB"), "{err}");
    }

    #[test]
    fn entry_names_reject_traversal_absolute_and_drive_paths() {
        for bad in [
            "../evil.txt",
            "a/../../evil.txt",
            "a/../b",
            "/abs.txt",
            "C:/evil.exe",
            "C:\\evil.exe",
            "a\\b.txt",
            "file.txt:ads",
            "",
            ".",
            "a//b",
            // Windows device names and trailing dots/spaces (#129):
            // Windows would map or silently mangle these on extract.
            "CON",
            "con.txt",
            "NUL",
            "aux.ini",
            "COM1.txt",
            "lpt9",
            "file.",
            "dir/file.txt ",
            "dir./file.txt",
        ] {
            assert!(validate_entry_name(bad).is_err(), "must reject {bad:?}");
        }
        assert!(validate_entry_name("xenia_canary.exe").is_ok());
        assert!(validate_entry_name("sub/dir/file.txt").is_ok());
        assert!(validate_entry_name("sub/dir/").is_ok());
        // COM10 is not a reserved device name.
        assert!(validate_entry_name("COM10.txt").is_ok());
    }

    #[test]
    fn checksum_verification_accepts_match_and_rejects_mismatch() {
        let dir = tmpdir("hash");
        let file = dir.join("xenia.zip");
        std::fs::write(&file, b"abc").expect("write");
        // SHA-256 of "abc".
        let good = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        verify_sha256(&file, good).expect("matching checksum must pass");
        let err = verify_sha256(&file, &"0".repeat(64)).expect_err("wrong checksum must fail");
        assert!(err.contains("checksum mismatch"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_good_zip_places_exe_at_root() {
        let dir = tmpdir("good");
        let zip_path = dir.join("xenia.zip");
        make_zip(
            &zip_path,
            &[
                ("LICENSE", b"license text", None),
                ("xenia_canary.exe", b"fake emulator", None),
            ],
        );
        let dest = dir.join("out");
        let exe = extract_zip(&zip_path, &dest).expect("extract");
        assert_eq!(exe, dest.join("xenia_canary.exe"));
        assert_eq!(std::fs::read(&exe).expect("read exe"), b"fake emulator");
        assert_eq!(
            std::fs::read(dest.join("LICENSE")).expect("read license"),
            b"license text"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_traversal_without_writing_outside() {
        let dir = tmpdir("slip");
        let zip_path = dir.join("evil.zip");
        make_zip(
            &zip_path,
            &[
                ("xenia_canary.exe", b"fake", None),
                ("../evil.txt", b"pwned", None),
            ],
        );
        let dest = dir.join("out");
        let err = extract_zip(&zip_path, &dest).expect_err("traversal must be rejected");
        assert!(err.contains("unsafe"), "{err}");
        assert!(!dir.join("evil.txt").exists(), "nothing may escape dest");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_absolute_path_entry() {
        let dir = tmpdir("abs");
        let zip_path = dir.join("abs.zip");
        make_zip(&zip_path, &[("/tmp/evil.txt", b"pwned", None)]);
        let err = extract_zip(&zip_path, &dir.join("out")).expect_err("absolute must fail");
        assert!(err.contains("unsafe"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_symlink_entry() {
        let dir = tmpdir("link");
        let zip_path = dir.join("link.zip");
        make_zip(&zip_path, &[("xenia_canary.exe", b"target", None)]);
        // The zip writer strips file-type bits, so craft a real
        // symlink entry the way Info-ZIP writes one: patch the
        // central directory to mark the entry Unix + symlink mode
        // (0o120777) in its external attributes.
        let mut bytes = std::fs::read(&zip_path).expect("read zip");
        let sig = [0x50u8, 0x4b, 0x01, 0x02]; // PK\x01\x02 central header
        let at = bytes
            .windows(4)
            .position(|w| w == sig)
            .expect("central header");
        bytes[at + 5] = 3; // version made by: Unix
        bytes[at + 38..at + 42].copy_from_slice(&((0o120777u32) << 16).to_le_bytes());
        std::fs::write(&zip_path, &bytes).expect("rewrite zip");
        let err = extract_zip(&zip_path, &dir.join("out")).expect_err("symlink must fail");
        assert!(err.contains("symlink"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_zip_without_exe_at_root() {
        let dir = tmpdir("noexe");
        let zip_path = dir.join("x.zip");
        make_zip(&zip_path, &[("readme.txt", b"hi", None)]);
        let err = extract_zip(&zip_path, &dir.join("out")).expect_err("no exe must fail");
        assert!(err.contains("did not contain"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
