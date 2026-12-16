//! Automatic PPSSPP install (issue #26, PSP).
//!
//! Downloads one pinned Windows build from the official PPSSPP
//! download site over HTTPS, verifies its size and SHA-256 before
//! touching the archive, then extracts it with the same
//! zip-slip-safe extractor Xenia uses (`xenia.rs`: no traversal,
//! no absolute paths, no symlinks, no Windows device names) into a
//! staging folder and moves it into our own managed folder.
//!
//! Client-managed only, by design: there is no user-configurable
//! PPSSPP path and no detection of a hand-installed PPSSPP. The
//! managed copy runs in PPSSPP's portable mode — the pinned zip
//! ships no `installed.txt`, so PPSSPP puts its memory stick (and
//! with it `ppsspp.ini`, saves and states) in a `memstick` folder
//! beside the exe, i.e. inside our managed folder (verified in
//! the v1.20.4 `Windows/main.cpp` `InitMemstickDirectory`). A
//! user's own PPSSPP setup (Documents/PPSSPP, another install's
//! folder) is never read, used or overwritten.
//!
//! Reinstalls replace only the emulator files: the `memstick`
//! folder is preserved by name, so saves/config survive an
//! upgrade or a repaired install. The managed folder name is
//! stable across versions for the same reason (no per-version
//! folder like Xenia's).
//!
//! Pinned values, verified 2026-12-12 by downloading the archive
//! from the official site and hashing/listing it locally:
//! - Version 1.20.4, `https://www.ppsspp.org/files/1_20_4/ppsspp_win.zip`
//!   (the versioned URL, not the moving `2_0` alias the download
//!   page also links).
//! - 27,658,759 bytes; SHA-256 `a60f04eb...5163` (full value
//!   below); 207 entries extracting to ~56 MiB, with
//!   `PPSSPPWindows64.exe` and `assets/` at the root and no
//!   `installed.txt`.
//!
//! Redistribution licensing does not arise: the client downloads
//! the archive directly from upstream at Play time and nothing is
//! bundled in Retro Hub releases.

// The pinned Windows download/install path below is compiled
// only into Windows builds (see `install`); on Linux the helpers
// stay available to the unit tests but are dead in the binary.
#![cfg_attr(not(windows), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[cfg_attr(not(windows), allow(unused_imports))]
use tokio::io::AsyncWriteExt;

use crate::xenia;

pub const PPSSPP_VERSION: &str = "1.20.4";
pub const PPSSPP_URL: &str = "https://www.ppsspp.org/files/1_20_4/ppsspp_win.zip";
pub const PPSSPP_SHA256: &str = "a60f04ebdb0b5f1655422bd7f88349a46999b17ad5115d6ddb290c3934bd5163";
/// Exact size of the pinned download, checked before unpacking so
/// a different build served at the same URL fails plainly.
pub const PPSSPP_BYTES: u64 = 27_658_759;
pub const PPSSPP_EXE_NAME: &str = "PPSSPPWindows64.exe";
/// PPSSPP's portable memory-stick folder name beside the exe.
pub const MEMSTICK_NAME: &str = "memstick";
/// File inside the managed folder recording the installed
/// pinned version. Written last, after the exe/assets move, so
/// a crash mid-install leaves a stale/absent marker and the next
/// Play repairs the install instead of trusting a partial one;
/// a future pinned-version bump also reinstalls over older
/// installs (the memstick is preserved either way).
pub const VERSION_FILE_NAME: &str = ".ppsspp-version";

/// Cap on the downloaded zip: the real one is ~26 MiB, so 128 MiB
/// is generous headroom; anything larger is refused before the
/// size/SHA-256 checks instead of filling the disk.
const MAX_DOWNLOAD_BYTES: u64 = 128 * 1024 * 1024;

fn download_exceeds_cap(downloaded: u64) -> bool {
    downloaded > MAX_DOWNLOAD_BYTES
}

fn oversized_download_error(downloaded: u64) -> String {
    format!(
        "PPSSPP download refused: {downloaded} bytes exceeds the 128 MiB ({MAX_DOWNLOAD_BYTES} bytes) limit"
    )
}

/// Managed install folder under `<emulators_dir>`. Stable across
/// versions so the memstick (saves/config) inside it survives.
pub fn managed_dir(emulators_dir: &Path) -> PathBuf {
    emulators_dir.join("ppsspp")
}

/// Managed exe path: the only PPSSPP this client ever launches.
pub fn managed_exe_path(emulators_dir: &Path) -> PathBuf {
    managed_dir(emulators_dir).join(PPSSPP_EXE_NAME)
}

/// The managed memory stick holding PPSSPP's own profile, saves
/// and states. PPSSPP creates and fills it in portable mode; the
/// path is named here so the layout is explicit (and tested) in
/// one place. No production code needs it yet: PPSSPP finds the
/// folder beside its own exe.
#[allow(dead_code)]
pub fn memstick_dir(emulators_dir: &Path) -> PathBuf {
    managed_dir(emulators_dir).join(MEMSTICK_NAME)
}

/// The managed exe when a usable install already exists: the exe
/// file, the `assets/` folder it needs beside it (a plain folder,
/// not a link), and the stored version matching the pinned one.
/// Anything less — a partial move, a hand-broken folder, or an
/// older pinned version after a bump — is not usable, and
/// `install` repairs it (preserving the memstick).
pub fn usable_managed(emulators_dir: &Path) -> Option<PathBuf> {
    let exe = managed_exe_path(emulators_dir);
    let managed_ok = exe.is_file()
        && std::fs::symlink_metadata(managed_dir(emulators_dir).join("assets"))
            .map(|m| m.is_dir() && !m.file_type().is_symlink())
            .unwrap_or(false)
        && installed_version(emulators_dir).as_deref() == Some(PPSSPP_VERSION);
    if managed_ok {
        return Some(exe);
    }
    // Linux (#155): there is no pinned Linux download yet (no
    // verified URL/hash to pin), so a distro-installed `ppsspp`
    // found on PATH plays PSP games instead. Windows keeps the
    // managed-only rule above: a hand-installed PPSSPP there is
    // never looked for, used or touched.
    #[cfg(not(windows))]
    if let Some(system) = crate::launch::find_on_path("ppsspp") {
        return Some(system);
    }
    None
}

/// The pinned version recorded at install time, if the marker
/// file is present and readable.
fn installed_version(emulators_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(managed_dir(emulators_dir).join(VERSION_FILE_NAME)).ok()?;
    Some(text.trim().to_string())
}

/// Extract with the shared Xenia extractor rules and caps,
/// expecting `PPSSPPWindows64.exe` at the archive root.
pub(crate) fn extract_zip(zip_path: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    xenia::extract_zip_with_exe(zip_path, dest_dir, PPSSPP_EXE_NAME)
}

/// Remove one file, symlink or folder tree without following a
/// link at the top level itself. Only ever called on entries
/// inside our own staging/managed folders.
fn remove_entry(path: &Path) -> Result<(), String> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot inspect {}: {e}", path.display())),
    };
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
    .map_err(|e| format!("cannot remove {}: {e}", path.display()))
}

/// Move a freshly extracted staging tree into the managed folder,
/// replacing the emulator files but never the memory stick: an
/// entry named `memstick` in the managed folder (saves, states,
/// `ppsspp.ini`) is kept untouched, and a `memstick` in the
/// archive (the pinned one ships none) is never moved over it.
fn move_into_place(staging: &Path, final_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(final_dir)
        .map_err(|e| format!("cannot create emulator folder {}: {e}", final_dir.display()))?;
    let mut entries: Vec<PathBuf> = std::fs::read_dir(staging)
        .map_err(|e| format!("cannot read staging folder {}: {e}", staging.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    entries.sort();
    // The exe moves last: until it lands, the previous install
    // (or its absence) still describes the folder, and a crash
    // mid-move cannot leave a new exe beside stale assets being
    // reported as a complete install.
    entries.sort_by_key(|e| e.file_name().map(|n| n == PPSSPP_EXE_NAME).unwrap_or(false));
    for entry in entries {
        let Some(name) = entry.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if name == MEMSTICK_NAME {
            continue;
        }
        let dest = final_dir.join(&name);
        remove_entry(&dest)?;
        std::fs::rename(&entry, &dest).map_err(|e| {
            format!(
                "cannot move {} into {}: {e}",
                entry.display(),
                dest.display()
            )
        })?;
    }
    Ok(())
}

static INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn lock_install() -> tokio::sync::MutexGuard<'static, ()> {
    INSTALL_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

/// Install the pinned PPSSPP into `<emulators_dir>/ppsspp` unless
/// a usable managed install already exists (see `usable_managed`:
/// exe + assets + recorded pinned version, so a partial move or
/// an older pinned version is repaired/reinstalled here).
/// Serialized so two Plays cannot
/// share the download/staging files. `on_progress(downloaded,
/// total)` reports download progress (`total` is 0 when the
/// server sent no length). The existing memory stick is
/// preserved (see `move_into_place`).
pub async fn install(
    emulators_dir: &Path,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf, String> {
    // Linux (#155): the pinned download is the Windows build; no
    // Linux archive is pinned/verified yet, so auto-install is
    // disabled cleanly. `ensure_ppsspp` uses a system `ppsspp`
    // from PATH first (see `usable_managed`), and PSP Play fails
    // plainly with this message when neither exists.
    #[cfg(not(windows))]
    {
        let _ = (emulators_dir, on_progress);
        Err(
            "PPSSPP auto-install is not available on Linux yet; install PPSSPP from your \
             distro (the `ppsspp` command) to play PSP games"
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
    let _guard = lock_install().await;
    if !xenia::is_https(PPSSPP_URL) {
        return Err("refusing to download PPSSPP from a non-HTTPS URL".to_string());
    }
    let exe = managed_exe_path(emulators_dir);
    if let Some(usable) = usable_managed(emulators_dir) {
        return Ok(usable);
    }
    tokio::fs::create_dir_all(emulators_dir)
        .await
        .map_err(|e| format!("cannot create emulator folder: {e}"))?;

    let zip_tmp = emulators_dir.join(format!(".ppsspp-{PPSSPP_VERSION}.zip.tmp"));
    tokio::fs::remove_file(&zip_tmp).await.ok();

    let client = xenia::https_only_client()?;
    let mut response = client
        .get(PPSSPP_URL)
        .send()
        .await
        .map_err(|e| format!("cannot download PPSSPP: {e}"))?;
    if response.url().scheme() != "https" {
        return Err("download redirected away from HTTPS; refusing".to_string());
    }
    if !response.status().is_success() {
        return Err(format!(
            "PPSSPP download failed: server answered {}",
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
            .map_err(|e| format!("PPSSPP download interrupted: {e}"))?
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
    // The pinned build, exactly: size first (plain message), then
    // the whole-file SHA-256 before anything is unpacked; on
    // either mismatch the file is deleted and nothing extracted.
    if downloaded != PPSSPP_BYTES {
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(format!(
            "PPSSPP download has an unexpected size: expected {PPSSPP_BYTES} bytes, got {downloaded}; refusing to unpack"
        ));
    }
    if let Err(e) = xenia::verify_sha256(&zip_tmp, PPSSPP_SHA256) {
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(e);
    }
    on_progress(downloaded, total);

    let staging = emulators_dir.join(format!(".ppsspp-staging-{PPSSPP_VERSION}"));
    let final_dir = managed_dir(emulators_dir);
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
    let final2 = final_dir.clone();
    let staging3 = staging.clone();
    let moved = tokio::task::spawn_blocking(move || move_into_place(&staging3, &final2))
        .await
        .map_err(|e| format!("unpack worker failed: {e}"))?;
    if let Err(e) = moved {
        tokio::fs::remove_dir_all(&staging).await.ok();
        tokio::fs::remove_file(&zip_tmp).await.ok();
        return Err(e);
    }
    // Record the installed pinned version last: a crash anywhere
    // above leaves the marker absent/stale, so the next Play
    // reinstalls (repairing a partial move) instead of trusting
    // the folder; a future version bump mismatches the same way.
    let version_path = managed_dir(emulators_dir).join(VERSION_FILE_NAME);
    tokio::fs::write(&version_path, PPSSPP_VERSION)
        .await
        .map_err(|e| format!("cannot record the PPSSPP version: {e}"))?;
    tokio::fs::remove_dir_all(&staging).await.ok();
    tokio::fs::remove_file(&zip_tmp).await.ok();
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("retro-hub-ppsspp-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).expect("zip file");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, options).expect("start entry");
            writer.write_all(data).expect("write entry");
        }
        writer.finish().expect("finish zip");
    }

    #[test]
    fn pinned_source_is_https_official_site_with_real_hash_and_size() {
        assert!(xenia::is_https(PPSSPP_URL));
        assert_eq!(
            PPSSPP_URL,
            "https://www.ppsspp.org/files/1_20_4/ppsspp_win.zip"
        );
        assert_eq!(PPSSPP_VERSION, "1.20.4");
        assert_eq!(PPSSPP_SHA256.len(), 64);
        assert!(PPSSPP_SHA256
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        // The real archive sizes measured 2026-12-12.
        assert_eq!(PPSSPP_BYTES, 27_658_759);
        const { assert!(PPSSPP_BYTES < MAX_DOWNLOAD_BYTES) }
        assert!(!download_exceeds_cap(MAX_DOWNLOAD_BYTES));
        assert!(download_exceeds_cap(MAX_DOWNLOAD_BYTES + 1));
    }

    #[test]
    fn managed_paths_live_in_one_stable_folder_with_memstick_beside_exe() {
        let root = Path::new("emulators");
        assert_eq!(managed_dir(root), Path::new("emulators/ppsspp"));
        assert_eq!(
            managed_exe_path(root),
            Path::new("emulators/ppsspp/PPSSPPWindows64.exe")
        );
        assert_eq!(memstick_dir(root), Path::new("emulators/ppsspp/memstick"));
        assert!(usable_managed(root).is_none());
    }

    #[test]
    fn usable_requires_exe_assets_and_the_recorded_pinned_version() {
        let dir = tmpdir("usable");
        let managed = managed_dir(&dir);
        std::fs::create_dir_all(&managed).expect("managed dir");
        // Exe alone (a partial move) is not usable.
        std::fs::write(managed.join(PPSSPP_EXE_NAME), b"exe").expect("exe");
        assert!(usable_managed(&dir).is_none(), "exe without assets");
        // Assets alone do not complete it either (no version yet).
        std::fs::create_dir_all(managed.join("assets")).expect("assets");
        assert!(usable_managed(&dir).is_none(), "no recorded version");
        // A stale recorded version (pre-bump install) is not usable:
        // install() will reinstall over it, keeping the memstick.
        std::fs::write(managed.join(VERSION_FILE_NAME), "0.0.0").expect("old version");
        assert!(usable_managed(&dir).is_none(), "stale version");
        // The pinned version completes the install.
        std::fs::write(managed.join(VERSION_FILE_NAME), PPSSPP_VERSION).expect("version");
        assert_eq!(usable_managed(&dir), Some(managed_exe_path(&dir)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_good_zip_places_exe_and_assets_at_root() {
        let dir = tmpdir("good");
        let zip_path = dir.join("ppsspp.zip");
        make_zip(
            &zip_path,
            &[
                ("PPSSPPWindows64.exe", b"fake emulator"),
                ("assets/flash0/font/ltn0.pgf", b"font"),
                ("README.md", b"readme"),
            ],
        );
        let dest = dir.join("out");
        let exe = extract_zip(&zip_path, &dest).expect("extract");
        assert_eq!(exe, dest.join("PPSSPPWindows64.exe"));
        assert_eq!(std::fs::read(&exe).expect("read exe"), b"fake emulator");
        assert!(dest.join("assets/flash0/font/ltn0.pgf").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_traversal_without_writing_outside() {
        let dir = tmpdir("slip");
        let zip_path = dir.join("evil.zip");
        make_zip(
            &zip_path,
            &[("PPSSPPWindows64.exe", b"fake"), ("../evil.txt", b"pwned")],
        );
        let err = extract_zip(&zip_path, &dir.join("out")).expect_err("traversal must fail");
        assert!(err.contains("unsafe"), "{err}");
        assert!(!dir.join("evil.txt").exists(), "nothing may escape dest");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_rejects_zip_without_exe_at_root() {
        let dir = tmpdir("noexe");
        let zip_path = dir.join("x.zip");
        make_zip(&zip_path, &[("sub/PPSSPPWindows64.exe", b"nested")]);
        let err = extract_zip(&zip_path, &dir.join("out")).expect_err("nested exe must fail");
        assert!(err.contains("did not contain"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn move_into_place_preserves_the_memstick_and_replaces_emulator_files() {
        let dir = tmpdir("place");
        let staging = dir.join("staging");
        let managed = dir.join("ppsspp");
        // Previous install: emulator files plus a lived-in memstick.
        std::fs::create_dir_all(managed.join("memstick/PSP/SAVEDATA/ULUS00001"))
            .expect("memstick save dir");
        std::fs::write(
            managed.join("memstick/PSP/SAVEDATA/ULUS00001/SAVEDATA.BIN"),
            b"player progress",
        )
        .expect("save");
        std::fs::write(managed.join("memstick/ppsspp.ini"), b"[Core]").expect("ini");
        std::fs::write(managed.join("PPSSPPWindows64.exe"), b"old exe").expect("old exe");
        std::fs::write(managed.join("stale.txt"), b"stale").expect("stale");
        // Fresh staging like the real archive: exe + assets, plus a
        // decoy memstick the archive must never move over ours.
        std::fs::create_dir_all(staging.join("assets")).expect("assets");
        std::fs::create_dir_all(staging.join("memstick")).expect("decoy memstick");
        std::fs::write(staging.join("memstick/decoy.txt"), b"decoy").expect("decoy");
        std::fs::write(staging.join("PPSSPPWindows64.exe"), b"new exe").expect("new exe");
        std::fs::write(staging.join("assets/x.bin"), b"asset").expect("asset");

        move_into_place(&staging, &managed).expect("move into place");

        assert_eq!(
            std::fs::read(managed.join("PPSSPPWindows64.exe")).expect("exe"),
            b"new exe",
            "the emulator binary is replaced"
        );
        assert_eq!(
            std::fs::read(managed.join("assets/x.bin")).expect("asset"),
            b"asset"
        );
        assert_eq!(
            std::fs::read(managed.join("memstick/PSP/SAVEDATA/ULUS00001/SAVEDATA.BIN"))
                .expect("save survives"),
            b"player progress",
            "saves in the memstick are never touched"
        );
        assert!(
            managed.join("memstick/ppsspp.ini").is_file(),
            "config survives"
        );
        assert!(!managed.join("memstick/decoy.txt").exists());
        // A fresh install into a missing folder works the same way
        // (the first move consumed the staging entries, so restage).
        std::fs::write(staging.join("PPSSPPWindows64.exe"), b"new exe").expect("restage exe");
        let fresh = dir.join("fresh");
        move_into_place(&staging, &fresh).expect("fresh place");
        assert!(fresh.join("PPSSPPWindows64.exe").is_file());
        assert!(
            !fresh.join("memstick").exists(),
            "archive memstick never moves"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
