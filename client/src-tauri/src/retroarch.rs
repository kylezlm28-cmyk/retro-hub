//! Automatic RetroArch + cores install (issue #127, open part of
//! #27, R2), the RetroArch analogue of the Xenia auto-install
//! (`xenia.rs`): only when no usable RetroArch is found (an exe
//! with the needed core beside it, managed or user-installed),
//! download the pinned stable build and cores bundle from the
//! official libretro buildbot over HTTPS, verify each SHA-256
//! before touching the archive, and extract into a staging folder
//! under the app's own emulators folder, renamed into place. A
//! previous managed folder is parked aside first and its saves,
//! states and system/ are merged per file (the archive ships
//! saves/ and states/ empty) and its retroarch.cfg restored into
//! the new install; the parked folder is deleted only when empty
//! (#129 review).
//!
//! Nothing the user already has is ever overwritten: an existing
//! usable install is used as-is and nothing is downloaded, and
//! every write here stays under `<emulators>/retroarch/` (our own
//! folder) — a hand-installed RetroArch, its saves and its config
//! are never touched. From a cores bundle only the two core DLLs
//! this client launches are written; the rest is decoded past and
//! discarded, never extracted.
//!
//! Licensing: the client redistributes nothing. It downloads the
//! unmodified upstream files from libretro at Play time, exactly
//! like the Xenia install; RetroArch and the cores remain under
//! their upstream licenses (GPLv3 and their core licenses cover
//! the downloaded binaries as libretro distributes them).
//!
//! Pinned values, verified 2026-12-12 by downloading both files
//! from the URLs below and hashing them locally (`sha256sum`
//! matched the constants; `7z l` showed the layouts):
//! - RetroArch 1.22.2 stable, `RetroArch.7z` (202,509,078 bytes):
//!   one root folder `RetroArch-Win64/` holding `retroarch.exe`
//!   plus assets/libraries, no cores (14,808 files, ~542 MiB out).
//! - The same release's `RetroArch_cores.7z` (229,761,684 bytes):
//!   `RetroArch-Win64/cores/<core>.dll` for every core (197 files,
//!   ~1.4 GiB out — only the two we launch are ever written).

// The pinned Windows download/install path below is compiled
// only into Windows builds (see `install`); on Linux the helpers
// stay available to the unit tests but are dead in the binary.
#![cfg_attr(not(windows), allow(dead_code))]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tokio::io::AsyncWriteExt;

use crate::launch::{self, RETROARCH_EXE};
use crate::xenia;

/// Serializes installs (#129 review): two Plays racing to install
/// RetroArch cannot share the download temp file or the staging
/// folders. The loser re-checks `usable_existing` under the lock
/// and downloads nothing.
static INSTALL_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

async fn lock_install() -> tokio::sync::MutexGuard<'static, ()> {
    INSTALL_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

pub const RETROARCH_VERSION: &str = "1.22.2";
pub const RETROARCH_URL: &str =
    "https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch.7z";
pub const RETROARCH_SHA256: &str =
    "b2139b1d0f9d4526dc6b5ce23cbb3efdc766096fa6f2c3df016818b486ac6372";
pub const RETROARCH_BYTES: u64 = 202_509_078;

pub const CORES_URL: &str =
    "https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch_cores.7z";
pub const CORES_SHA256: &str = "86b871e11b9b4772ac644b40a38f2c8e9449da1f355eae7da08aa061148547b0";
pub const CORES_BYTES: u64 = 229_761_684;

/// The only cores this client launches (see
/// `launch::retroarch_core_for_system`): all are taken from one
/// cores-bundle download, so a later SNES or Game Boy Play never
/// downloads the bundle again.
pub const PINNED_CORES: [&str; 3] = [
    "snes9x_libretro.dll",
    "mgba_libretro.dll",
    "melonds_libretro.dll",
];

/// Root folder inside both pinned archives.
const ARCHIVE_ROOT: &str = "RetroArch-Win64";

/// Download caps: the real files are ~193 and ~219 MiB, so 256 MiB
/// each is headroom, not room for a different file.
const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
/// RetroArch.7z really extracts to ~542 MiB; anything near this
/// cap is a zip bomb, not an emulator.
const MAX_EXTRACTED_BYTES: u64 = 768 * 1024 * 1024;
/// The three written cores really total ~9 MiB.
const MAX_CORE_BYTES: u64 = 64 * 1024 * 1024;
/// RetroArch.7z really has 15,646 entries; the cores bundle 199.
const MAX_ENTRIES: usize = 50_000;

fn download_exceeds_cap(downloaded: u64) -> bool {
    downloaded > MAX_DOWNLOAD_BYTES
}

fn oversized_download_error(label: &str, downloaded: u64) -> String {
    format!(
        "{label} is too large to download safely ({downloaded} bytes, over the 256 MiB limit); nothing was installed"
    )
}

fn is_https(url: &str) -> bool {
    url.starts_with("https://")
}

/// Our managed RetroArch folder: `<emulators>/retroarch/`, the
/// first candidate `launch::find_retroarch` already prefers.
pub fn managed_dir(emulators_dir: &Path) -> PathBuf {
    emulators_dir.join("retroarch")
}

pub fn managed_exe_path(emulators_dir: &Path) -> PathBuf {
    managed_dir(emulators_dir).join(RETROARCH_EXE)
}

/// First candidate with both the exe and `core_file` beside it —
/// a RetroArch the game could actually launch with, managed or
/// hand-installed. Pure over the candidate list so the detection
/// rule is testable without the environment.
fn usable_among(candidates: &[PathBuf], core_file: &str) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|exe| exe.is_file() && launch::retroarch_core_path(exe, core_file).is_file())
        .cloned()
}

/// A usable RetroArch for `system_id`, if one is already on this
/// PC. When this returns `Some`, nothing is downloaded and the
/// existing install (ours or the user's) is used untouched.
pub fn usable_existing(emulators_dir: &Path, system_id: &str) -> Option<PathBuf> {
    let core_file = launch::retroarch_core_for_system(system_id)?;
    usable_among(&launch::retroarch_candidates(emulators_dir), core_file)
}

/// Whether an entry's windows attributes mark a reparse point /
/// symlink (0x400, FILE_ATTRIBUTE_REPARSE_POINT) or a Unix symlink
/// in the high mode bits. Such entries never extract.
fn has_link_attributes(attrs: u32) -> bool {
    attrs & 0x400 != 0 || (attrs >> 16) & 0o170000 == 0o120000
}

/// One pinned download, streamed to `tmp_path` under the size cap,
/// checked against the pinned byte size and SHA-256 before
/// return. On any failure the temp file is deleted and nothing
/// was extracted. `stage` names the download in progress events
/// ("emulator" / "cores").
#[allow(clippy::too_many_arguments)]
async fn download_pinned(
    url: &str,
    sha256: &str,
    expected_bytes: u64,
    label: &str,
    tmp_path: &Path,
    stage: &str,
    on_progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
) -> Result<(), String> {
    if !is_https(url) {
        return Err(format!("refusing to download {label} from a non-HTTPS URL"));
    }
    tokio::fs::remove_file(tmp_path).await.ok();
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || attempt.url().scheme() != "https" {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("cannot download {label}: {e}"))?;
    if response.url().scheme() != "https" {
        return Err("download redirected away from HTTPS; refusing".to_string());
    }
    if !response.status().is_success() {
        return Err(format!(
            "{label} download failed: the server answered {}",
            response.status()
        ));
    }
    let total = response.content_length().unwrap_or(0);
    if download_exceeds_cap(total) {
        return Err(oversized_download_error(label, total));
    }
    let mut downloaded: u64 = 0;
    let mut too_large = false;
    {
        let mut file = tokio::fs::File::create(tmp_path)
            .await
            .map_err(|e| format!("cannot create download file: {e}"))?;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("{label} download interrupted: {e}"))?
        {
            downloaded += chunk.len() as u64;
            if download_exceeds_cap(downloaded) {
                too_large = true;
                break;
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("cannot write download file: {e}"))?;
            on_progress(downloaded, total, stage);
        }
        if !too_large {
            file.flush()
                .await
                .map_err(|e| format!("cannot finish download file: {e}"))?;
        }
    }
    if too_large {
        tokio::fs::remove_file(tmp_path).await.ok();
        return Err(oversized_download_error(label, downloaded));
    }
    if downloaded != expected_bytes {
        tokio::fs::remove_file(tmp_path).await.ok();
        return Err(format!(
            "{label} download has {downloaded} bytes, not the pinned {expected_bytes}; nothing was installed"
        ));
    }
    if let Err(e) = xenia::verify_sha256(tmp_path, sha256) {
        tokio::fs::remove_file(tmp_path).await.ok();
        return Err(e);
    }
    on_progress(downloaded, total, stage);
    Ok(())
}

/// Copy one entry stream to `out`, counting against `total` and
/// the cap. Returns the new total.
fn copy_capped(
    read: &mut dyn Read,
    out: &mut impl Write,
    total: u64,
    cap: u64,
    what: &str,
) -> Result<u64, String> {
    let mut total = total;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = read
            .read(&mut buf)
            .map_err(|e| format!("cannot unpack {what}: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > cap {
            return Err(format!(
                "extracted size is over the {} MiB safety limit; refusing to unpack",
                cap / (1024 * 1024)
            ));
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("cannot write {what}: {e}"))?;
    }
    Ok(total)
}

/// Extract every entry of `archive_path` into `dest_dir` (created
/// if needed) with the same rules as the Xenia zip extractor: no
/// traversal/absolute/drive names, no links, entry and size caps.
fn extract_7z_all(archive_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let mut reader =
        sevenz_rust2::ArchiveReader::open(archive_path, sevenz_rust2::Password::empty())
            .map_err(|e| format!("cannot read the downloaded RetroArch archive: {e:?}"))?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("cannot create emulator folder {}: {e}", dest_dir.display()))?;
    let mut failure: Option<String> = None;
    let mut total: u64 = 0;
    let mut count: usize = 0;
    reader
        .for_each_entries(|entry, read| {
            if failure.is_some() {
                return Ok(false);
            }
            count += 1;
            if count > MAX_ENTRIES {
                failure = Some(format!(
                    "the downloaded archive has over {MAX_ENTRIES} files; refusing to unpack it"
                ));
                return Ok(false);
            }
            if entry.is_anti_item() {
                failure = Some(format!(
                    "unsafe archive entry {:?}: deletion marker",
                    entry.name()
                ));
                return Ok(false);
            }
            let rel = match xenia::validate_entry_name(entry.name()) {
                Ok(rel) => rel,
                Err(e) => {
                    failure = Some(e);
                    return Ok(false);
                }
            };
            if has_link_attributes(entry.windows_attributes()) {
                failure = Some(format!("unsafe archive entry {:?}: link", entry.name()));
                return Ok(false);
            }
            let out_path = dest_dir.join(&rel);
            if entry.is_directory() {
                if let Err(e) = std::fs::create_dir_all(&out_path) {
                    failure = Some(format!("cannot create folder {}: {e}", out_path.display()));
                    return Ok(false);
                }
                return Ok(true);
            }
            if let Some(parent) = out_path.parent() {
                if let Err(e) = std::fs::create_dir_all(parent) {
                    failure = Some(format!("cannot create folder {}: {e}", parent.display()));
                    return Ok(false);
                }
            }
            let mut out = match std::fs::File::create(&out_path) {
                Ok(f) => f,
                Err(e) => {
                    failure = Some(format!("cannot write {}: {e}", out_path.display()));
                    return Ok(false);
                }
            };
            match copy_capped(read, &mut out, total, MAX_EXTRACTED_BYTES, entry.name()) {
                Ok(new_total) => total = new_total,
                Err(e) => failure = Some(e),
            }
            Ok(failure.is_none())
        })
        .map_err(|e| format!("cannot unpack the downloaded RetroArch archive: {e:?}"))?;
    match failure {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Whether `name` is a pinned core entry: `.../cores/<dll>` with
/// the file name exactly one of `wanted`.
fn is_wanted_core(name: &str, wanted: &[&str]) -> Option<&'static str> {
    let parts: Vec<&str> = name.split('/').collect();
    if parts.len() < 2 || parts[parts.len() - 2] != "cores" {
        return None;
    }
    let file = parts[parts.len() - 1];
    PINNED_CORES
        .iter()
        .copied()
        .find(|c| *c == file && wanted.contains(c))
}

/// Extract only the wanted core DLLs from the cores bundle into
/// `dest_dir`, flat by file name. Every entry name is validated
/// (a traversal anywhere refuses the archive); unwanted entries
/// are decoded past, never written. Returns the written names.
fn extract_7z_cores(
    archive_path: &Path,
    dest_dir: &Path,
    wanted: &[&str],
) -> Result<Vec<String>, String> {
    let mut reader =
        sevenz_rust2::ArchiveReader::open(archive_path, sevenz_rust2::Password::empty())
            .map_err(|e| format!("cannot read the downloaded cores archive: {e:?}"))?;
    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("cannot create cores folder {}: {e}", dest_dir.display()))?;
    let mut failure: Option<String> = None;
    let mut total: u64 = 0;
    let mut written: Vec<String> = Vec::new();
    reader
        .for_each_entries(|entry, read| {
            if failure.is_some() {
                return Ok(false);
            }
            if entry.is_anti_item() {
                failure = Some(format!(
                    "unsafe archive entry {:?}: deletion marker",
                    entry.name()
                ));
                return Ok(false);
            }
            if let Err(e) = xenia::validate_entry_name(entry.name()) {
                failure = Some(e);
                return Ok(false);
            }
            if has_link_attributes(entry.windows_attributes()) {
                failure = Some(format!("unsafe archive entry {:?}: link", entry.name()));
                return Ok(false);
            }
            let Some(core) = is_wanted_core(entry.name(), wanted) else {
                return Ok(true);
            };
            if entry.is_directory() {
                return Ok(true);
            }
            let out_path = dest_dir.join(core);
            let mut out = match std::fs::File::create(&out_path) {
                Ok(f) => f,
                Err(e) => {
                    failure = Some(format!("cannot write {}: {e}", out_path.display()));
                    return Ok(false);
                }
            };
            match copy_capped(read, &mut out, total, MAX_CORE_BYTES, entry.name()) {
                Ok(new_total) => {
                    total = new_total;
                    written.push(core.to_string());
                }
                Err(e) => failure = Some(e),
            }
            Ok(failure.is_none())
        })
        .map_err(|e| format!("cannot unpack the downloaded cores archive: {e:?}"))?;
    match failure {
        Some(e) => Err(e),
        None => Ok(written),
    }
}

/// Folders in a previous managed install that belong to the
/// player, not to the archive (the real archive ships `saves/`
/// and `states/` empty, and a user may drop BIOS files in
/// `system/`): merged per file into a fresh install (#129 review).
const PRESERVED_DIRS: [&str; 3] = ["saves", "states", "system"];

/// Move every entry of `src_dir` whose name is absent in
/// `dst_dir` into it, recursing into subfolders present on both
/// sides. Entries present on both sides stay where they are (in
/// the parked folder) — nothing is ever overwritten.
fn merge_dir_entries(src_dir: &Path, dst_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let src = entry.path();
        let dst = dst_dir.join(entry.file_name());
        if !dst.exists() {
            let _ = std::fs::rename(&src, &dst);
        } else if src.is_dir() && dst.is_dir() {
            merge_dir_entries(&src, &dst);
        }
    }
}

/// Whether `dir` holds nothing at any depth (only empty folders).
fn is_empty_tree(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .flatten()
        .all(|e| e.path().is_dir() && is_empty_tree(&e.path()))
}

/// Whether two files have identical bytes (size first, then the
/// SHA-256 the Xenia installer already uses).
fn same_bytes(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    match (xenia::sha256_of_file(a), xenia::sha256_of_file(b)) {
        (Ok(ha), Ok(hb)) => ha == hb,
        _ => false,
    }
}

/// Whether a metadata entry is a symlink/junction/reparse point,
/// by its own (non-followed) metadata — the same test the
/// extractors refuse. Anything else that is not a plain file or
/// directory is skipped by the caller too.
fn entry_is_link(md: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        md.file_type().is_symlink() || has_link_attributes(md.file_attributes())
    }
    #[cfg(not(windows))]
    {
        md.file_type().is_symlink()
    }
}

/// Prune a parked folder of files the new install already has,
/// byte for byte (#129 QA follow-up): each reinstall otherwise
/// leaves the whole old install (~542 MB) parked forever. Only
/// plain files outside `saves/`/`states/`/`system/` and not
/// `retroarch.cfg` are candidates, and only when the same
/// relative path in the new install is byte-identical — anything
/// that differs, was not shipped, that cannot be proven
/// identical, or that is a link (never followed: `symlink_metadata`
/// per entry, and `saves/`/`states/`/`system/` are not descended
/// into at all) stays. Folders left empty are removed; the parked
/// root itself is removed by the caller only when nothing remains.
fn prune_identical(aside: &Path, final_dir: &Path) {
    fn walk(dir: &Path, aside_root: &Path, final_dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(rel) = path.strip_prefix(aside_root) else {
                continue;
            };
            let first = rel
                .components()
                .next()
                .map(|c| c.as_os_str().to_string_lossy());
            let preserved = matches!(first.as_deref(), Some("saves" | "states" | "system"));
            let Ok(md) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if entry_is_link(&md) {
                continue;
            }
            if md.is_dir() {
                if preserved {
                    continue;
                }
                walk(&path, aside_root, final_dir);
                let _ = std::fs::remove_dir(&path);
                continue;
            }
            if !md.is_file() || preserved || rel == Path::new("retroarch.cfg") {
                continue;
            }
            let counterpart = final_dir.join(rel);
            if counterpart.is_file() && same_bytes(&path, &counterpart) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    walk(aside, aside, final_dir);
}

/// Restore the player's files from a parked previous install into
/// `final_dir`: `saves/`, `states/` and `system/` merged per file
/// (the archive ships the first two empty, so a whole-folder move
/// would lose the player's progress — #129 HIGH), and
/// `retroarch.cfg` moved when the new install has none. The
/// parked folder is then pruned of files byte-identical to the
/// new install and removed only when nothing remains in it;
/// when in doubt it is kept, untouched (#129 MEDIUM).
fn merge_preserved(aside: &Path, final_dir: &Path) {
    for name in PRESERVED_DIRS {
        let src_dir = aside.join(name);
        if !src_dir.is_dir() {
            continue;
        }
        let dst_dir = final_dir.join(name);
        let _ = std::fs::create_dir_all(&dst_dir);
        merge_dir_entries(&src_dir, &dst_dir);
    }
    let src_cfg = aside.join("retroarch.cfg");
    let dst_cfg = final_dir.join("retroarch.cfg");
    if src_cfg.is_file() && !dst_cfg.exists() {
        if let Some(p) = dst_cfg.parent() {
            let _ = std::fs::create_dir_all(p);
        }
        let _ = std::fs::rename(&src_cfg, &dst_cfg);
    }
    prune_identical(aside, final_dir);
    if is_empty_tree(aside) {
        let _ = std::fs::remove_dir_all(aside);
    } else {
        eprintln!(
            "retroarch: keeping the replaced folder {} with files the new install does not have",
            aside.display()
        );
    }
}

/// Creation order encoded in a parked folder name:
/// `.retroarch-old-<version>` is the first, `-2`, `-3`, ... follow
/// (`unused_aside_dir` never reuses a name). A trailing all-digit
/// component after the version is the sequence number.
fn parked_sequence(name: &std::ffi::OsStr) -> u64 {
    let text = name.to_string_lossy();
    match text
        .rsplit_once('-')
        .and_then(|(_, tail)| tail.parse::<u64>().ok())
    {
        // ".retroarch-old-1.22.2" ends in the version itself, whose
        // last dash-separated piece is not all digits.
        Some(n) if text.contains(&format!("-{RETROARCH_VERSION}-")) => n,
        _ => 1,
    }
}

/// Newest modification time among the parked folder's preserved
/// files (saves/states/system), or the epoch if it holds none.
/// This is the recency that decides which parked save wins: a
/// folder parked by an older naming bug may carry a lower
/// sequence number than a folder parked before it.
fn newest_preserved_mtime(aside: &Path) -> std::time::SystemTime {
    fn newest_in(dir: &Path, best: &mut Option<std::time::SystemTime>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(md) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if entry_is_link(&md) {
                continue;
            }
            if md.is_dir() {
                newest_in(&path, best);
            } else if md.is_file() {
                if let Ok(mtime) = md.modified() {
                    if best.is_none_or(|b| mtime > b) {
                        *best = Some(mtime);
                    }
                }
            }
        }
    }
    let mut best = None;
    for name in PRESERVED_DIRS {
        newest_in(&aside.join(name), &mut best);
    }
    best.unwrap_or(std::time::SystemTime::UNIX_EPOCH)
}

/// A parked folder's own modification time: set when the folder
/// was last changed in place, before it was renamed aside — the
/// parking-time tiebreak when preserved-file times tie.
fn folder_modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::symlink_metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
}

/// Merge any parked previous installs back into the managed
/// folder. Runs at app startup and at the start of every install,
/// so a swap interrupted between the renames still ends with the
/// player's saves in place. Newest parked folder first (#129 QA
/// follow-up): when two parked folders hold a save with the same
/// name, the copy from the folder with the newest preserved-file
/// modification time is the one merged in and used; ties break
/// by the parked folder's own modification (parking) time, then
/// by sequence number. The older copy stays on disk in its
/// parked folder (pruning never touches saves/).
pub fn restore_parked(emulators_dir: &Path) {
    let Ok(entries) = std::fs::read_dir(emulators_dir) else {
        return;
    };
    let mut parked: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(".retroarch-old"))
        })
        .collect();
    parked.sort_by(|a, b| {
        newest_preserved_mtime(b)
            .cmp(&newest_preserved_mtime(a))
            .then_with(|| folder_modified(b).cmp(&folder_modified(a)))
            .then_with(|| {
                let (ka, kb) = (
                    a.file_name().map(parked_sequence).unwrap_or(1),
                    b.file_name().map(parked_sequence).unwrap_or(1),
                );
                kb.cmp(&ka)
            })
    });
    let final_dir = managed_dir(emulators_dir);
    for aside in &parked {
        merge_preserved(aside, &final_dir);
    }
}

/// `restore_parked` under the install lock, off the calling
/// thread (#129 QA follow-up): used at app startup so hashing a
/// big parked tree (~542 MB after a crash mid-prune) never delays
/// the window, and awaited by `ensure_retroarch` so a Play cannot
/// race the restore. Serialized against `install()` by the same
/// lock both take.
pub async fn restore_parked_deferred(emulators_dir: PathBuf) {
    let _install_guard = lock_install().await;
    let _ = tokio::task::spawn_blocking(move || restore_parked(&emulators_dir)).await;
}

/// Next `.retroarch-old-<version>[-n]` folder name beside the
/// managed folder: always one past the highest sequence already
/// present, never a reused lower name (#129 QA follow-up — after
/// `-1` is removed while `-2` survives, the next park must be
/// `-3`, or ordering would treat the older folder as newer). An
/// existing folder is never reused or cleared: it may hold saves
/// from an earlier reinstall.
fn unused_aside_dir(parent: &Path) -> PathBuf {
    let prefix = format!(".retroarch-old-{RETROARCH_VERSION}");
    let mut max_seq = 0u64;
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(&prefix) {
                max_seq = max_seq.max(parked_sequence(&name));
            }
        }
    }
    if max_seq == 0 {
        parent.join(prefix)
    } else {
        parent.join(format!("{prefix}-{}", max_seq + 1))
    }
}

/// Swap a freshly extracted install into `final_dir` without ever
/// deleting the player's files from a previous managed install
/// (#129 review): the old folder is renamed aside, the new one
/// renamed into place, then `saves/`, `states/` and
/// `retroarch.cfg` are moved back wherever the new install has
/// none. The parked folder is removed only when it holds no
/// save/state files and no retroarch.cfg; otherwise it stays,
/// untouched, beside the managed folder.
fn replace_managed_dir(final_dir: &Path, extracted_root: &Path) -> Result<(), String> {
    if !final_dir.exists() {
        return std::fs::rename(extracted_root, final_dir)
            .map_err(|e| format!("cannot move RetroArch into place: {e}"));
    }
    let parent = final_dir
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let aside = unused_aside_dir(&parent);
    std::fs::rename(final_dir, &aside)
        .map_err(|e| format!("cannot set the old RetroArch folder aside: {e}"))?;
    if let Err(e) = std::fs::rename(extracted_root, final_dir) {
        // Put the old folder back rather than leave nothing usable.
        let _ = std::fs::rename(&aside, final_dir);
        return Err(format!("cannot move RetroArch into place: {e}"));
    }
    merge_preserved(&aside, final_dir);
    Ok(())
}

/// Install (or reuse) a usable RetroArch for `system_id`:
/// an existing usable install wins untouched; otherwise the
/// pinned RetroArch and the cores bundle are downloaded into our
/// own managed folder. `on_progress(downloaded, total, stage)`
/// reports download progress (`stage` is "emulator" or "cores").
pub async fn install(
    emulators_dir: &Path,
    system_id: &str,
    on_progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
) -> Result<PathBuf, String> {
    // Linux (#155): pinned downloads are the Windows builds; no
    // Linux archive is pinned/verified yet. An existing usable
    // install (managed folder, or a distro RetroArch from PATH
    // with this system's `.so` core beside it, see
    // `launch::retroarch_candidates`) still wins untouched;
    // otherwise Play fails plainly here instead of downloading
    // a Windows build.
    #[cfg(not(windows))]
    {
        let _ = on_progress;
        if let Some(exe) = usable_existing(emulators_dir, system_id) {
            return Ok(exe);
        }
        let core_hint = launch::retroarch_core_for_system(system_id)
            .map(|core| format!(" with its `{core}` core"))
            .unwrap_or_default();
        Err(format!(
            "RetroArch auto-install is not available on Linux yet; install RetroArch \
             from your distro{core_hint} to play this system"
        ))
    }
    #[cfg(windows)]
    install_pinned_windows(emulators_dir, system_id, on_progress).await
}

/// Windows pinned download + install (see the module docs).
#[cfg(windows)]
async fn install_pinned_windows(
    emulators_dir: &Path,
    system_id: &str,
    on_progress: &(dyn Fn(u64, u64, &str) + Send + Sync),
) -> Result<PathBuf, String> {
    // One install at a time (#129 review): the temp and staging
    // paths below are shared, and the usable check must be
    // re-taken under the lock so a racing Play downloads nothing.
    let _install_guard = lock_install().await;
    // A previous install that crashed mid-swap left a parked
    // folder behind: merge the player's files back first (#129).
    restore_parked(emulators_dir);
    let Some(core_file) = launch::retroarch_core_for_system(system_id) else {
        return Err(format!(
            "no emulator is configured for system {system_id} yet"
        ));
    };
    if let Some(exe) = usable_existing(emulators_dir, system_id) {
        return Ok(exe);
    }
    tokio::fs::create_dir_all(emulators_dir)
        .await
        .map_err(|e| format!("cannot create emulator folder: {e}"))?;
    let managed = managed_exe_path(emulators_dir);
    if !managed.is_file() {
        let tmp = emulators_dir.join(format!(".retroarch-{RETROARCH_VERSION}.7z.tmp"));
        download_pinned(
            RETROARCH_URL,
            RETROARCH_SHA256,
            RETROARCH_BYTES,
            "RetroArch",
            &tmp,
            "emulator",
            on_progress,
        )
        .await?;
        let staging = emulators_dir.join(format!(".retroarch-staging-{RETROARCH_VERSION}"));
        tokio::fs::remove_dir_all(&staging).await.ok();
        let (staging_zip, staging_dir) = (tmp.clone(), staging.clone());
        let extracted =
            tokio::task::spawn_blocking(move || extract_7z_all(&staging_zip, &staging_dir))
                .await
                .map_err(|e| format!("unpack worker failed: {e}"))?;
        if let Err(e) = extracted {
            tokio::fs::remove_dir_all(&staging).await.ok();
            tokio::fs::remove_file(&tmp).await.ok();
            return Err(e);
        }
        let extracted_root = staging.join(ARCHIVE_ROOT);
        if !extracted_root.join(RETROARCH_EXE).is_file() {
            tokio::fs::remove_dir_all(&staging).await.ok();
            tokio::fs::remove_file(&tmp).await.ok();
            return Err(
                "the downloaded RetroArch archive did not contain the emulator where expected; nothing was installed"
                    .to_string(),
            );
        }
        // `final_dir` is a constant path inside our own emulators
        // folder, reached only when its exe is missing. The swap
        // parks any previous managed folder aside and restores
        // the player's saves/states/config — it never deletes
        // them (#129 review).
        let final_dir = managed_dir(emulators_dir);
        let (root_in, final_in) = (extracted_root.clone(), final_dir.clone());
        let replaced =
            tokio::task::spawn_blocking(move || replace_managed_dir(&final_in, &root_in))
                .await
                .map_err(|e| format!("unpack worker failed: {e}"))?;
        if let Err(e) = replaced {
            tokio::fs::remove_dir_all(&staging).await.ok();
            tokio::fs::remove_file(&tmp).await.ok();
            return Err(e);
        }
        tokio::fs::remove_dir_all(&staging).await.ok();
        tokio::fs::remove_file(&tmp).await.ok();
    }
    let managed_core = launch::retroarch_core_path(&managed, core_file);
    if !managed_core.is_file() {
        let tmp = emulators_dir.join(format!(".retroarch-cores-{RETROARCH_VERSION}.7z.tmp"));
        download_pinned(
            CORES_URL,
            CORES_SHA256,
            CORES_BYTES,
            "emulator cores",
            &tmp,
            "cores",
            on_progress,
        )
        .await?;
        let staging = emulators_dir.join(format!(".retroarch-cores-staging-{RETROARCH_VERSION}"));
        tokio::fs::remove_dir_all(&staging).await.ok();
        let (staging_zip, staging_dir) = (tmp.clone(), staging.clone());
        let extracted = tokio::task::spawn_blocking(move || {
            extract_7z_cores(&staging_zip, &staging_dir, &PINNED_CORES)
        })
        .await
        .map_err(|e| format!("unpack worker failed: {e}"))?;
        let written = match extracted {
            Ok(w) => w,
            Err(e) => {
                tokio::fs::remove_dir_all(&staging).await.ok();
                tokio::fs::remove_file(&tmp).await.ok();
                return Err(e);
            }
        };
        let cores_dir = managed_dir(emulators_dir).join("cores");
        tokio::fs::create_dir_all(&cores_dir)
            .await
            .map_err(|e| format!("cannot create cores folder: {e}"))?;
        for name in &written {
            let from = staging.join(name);
            let to = cores_dir.join(name);
            if tokio::fs::rename(&from, &to).await.is_err() {
                tokio::fs::copy(&from, &to)
                    .await
                    .map_err(|e| format!("cannot install emulator core {name}: {e}"))?;
            }
        }
        tokio::fs::remove_dir_all(&staging).await.ok();
        tokio::fs::remove_file(&tmp).await.ok();
        if !managed_core.is_file() {
            return Err(format!(
                "the downloaded emulator cores did not include {core_file}; this system cannot be played yet"
            ));
        }
    }
    if managed.is_file() && managed_core.is_file() {
        Ok(managed)
    } else {
        Err("RetroArch could not be installed on this PC yet; check the connection and press Play to try again".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-retroarch-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

    fn make_7z(path: &Path, entries: &[(&str, &[u8])]) {
        let dir = path.parent().expect("parent").to_path_buf();
        let mut writer = sevenz_rust2::ArchiveWriter::create(path).expect("7z writer");
        for (i, (name, data)) in entries.iter().enumerate() {
            let src = dir.join(format!(".src-{i}"));
            std::fs::write(&src, data).expect("src file");
            let entry = sevenz_rust2::ArchiveEntry::from_path(&src, (*name).to_string());
            writer
                .push_archive_entry(entry, Some(std::fs::File::open(&src).expect("src open")))
                .expect("push entry");
            let _ = std::fs::remove_file(&src);
        }
        writer.finish().expect("finish 7z");
    }

    #[test]
    fn pinned_sources_are_https_official_buildbot_with_real_hashes() {
        assert!(is_https(RETROARCH_URL) && is_https(CORES_URL));
        assert_eq!(
            RETROARCH_URL,
            "https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch.7z"
        );
        assert_eq!(
            CORES_URL,
            "https://buildbot.libretro.com/stable/1.22.2/windows/x86_64/RetroArch_cores.7z"
        );
        for (sha, bytes) in [
            (RETROARCH_SHA256, RETROARCH_BYTES),
            (CORES_SHA256, CORES_BYTES),
        ] {
            assert_eq!(sha.len(), 64);
            assert!(sha
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert!(
                bytes > 0 && bytes < MAX_DOWNLOAD_BYTES,
                "pinned size under cap"
            );
        }
        assert_ne!(RETROARCH_SHA256, CORES_SHA256);
        assert_eq!(
            PINNED_CORES,
            [
                "snes9x_libretro.dll",
                "mgba_libretro.dll",
                "melonds_libretro.dll"
            ]
        );
        // The pinned cores are exactly the cores launch can ask
        // for. PINNED_CORES names the Windows bundle's `.dll`
        // files (the only bundle downloaded, on Windows); on
        // Linux launch asks for the same stems as `.so` files
        // from a distro install (#155), so compare stems there.
        #[cfg(windows)]
        {
            assert_eq!(
                launch::retroarch_core_for_system("snes"),
                Some(PINNED_CORES[0])
            );
            for sys in ["gba", "gb", "gbc"] {
                assert_eq!(
                    launch::retroarch_core_for_system(sys),
                    Some(PINNED_CORES[1])
                );
            }
            assert_eq!(
                launch::retroarch_core_for_system("nds"),
                Some(PINNED_CORES[2])
            );
        }
        #[cfg(not(windows))]
        {
            let stem = |sys: &str| {
                launch::retroarch_core_for_system(sys)
                    .expect("core")
                    .trim_end_matches(".so")
                    .to_string()
            };
            assert_eq!(stem("snes"), "snes9x_libretro");
            assert_eq!(stem("gba"), "mgba_libretro");
            assert_eq!(stem("gb"), "mgba_libretro");
            assert_eq!(stem("gbc"), "mgba_libretro");
            assert_eq!(stem("nds"), "melonds_libretro");
        }
    }

    #[test]
    fn download_cap_refuses_above_256_mib() {
        assert!(!download_exceeds_cap(0));
        assert!(!download_exceeds_cap(MAX_DOWNLOAD_BYTES));
        assert!(download_exceeds_cap(MAX_DOWNLOAD_BYTES + 1));
        let err = oversized_download_error("RetroArch", MAX_DOWNLOAD_BYTES + 1);
        assert!(err.contains("too large"), "{err}");
        assert!(err.contains("nothing was installed"), "{err}");
    }

    #[test]
    fn existing_install_detection_needs_exe_and_core() {
        let dir = tmpdir("detect");
        // A hand-installed RetroArch outside our folder, with core.
        let user_exe = dir.join("Program Files/RetroArch/retroarch.exe");
        std::fs::create_dir_all(user_exe.parent().expect("parent")).expect("user dir");
        std::fs::write(&user_exe, b"exe").expect("exe");
        let user_core = launch::retroarch_core_path(&user_exe, "snes9x_libretro.dll");
        std::fs::create_dir_all(user_core.parent().expect("parent")).expect("cores dir");
        std::fs::write(&user_core, b"core").expect("core");
        // Our managed folder has the (other) core only: not usable
        // for SNES, and usable detection must skip to the user one.
        let managed_exe = managed_exe_path(&dir);
        std::fs::create_dir_all(managed_exe.parent().expect("parent")).expect("managed dir");
        std::fs::write(&managed_exe, b"exe").expect("managed exe");
        let mgba = launch::retroarch_core_path(&managed_exe, "mgba_libretro.dll");
        std::fs::create_dir_all(mgba.parent().expect("parent")).expect("managed cores");
        std::fs::write(&mgba, b"core").expect("mgba");

        let candidates = vec![managed_exe.clone(), user_exe.clone()];
        assert_eq!(
            usable_among(&candidates, "snes9x_libretro.dll"),
            Some(user_exe.clone()),
            "exe-without-core is skipped; the usable user install wins"
        );
        assert_eq!(
            usable_among(&candidates, "mgba_libretro.dll"),
            Some(managed_exe),
            "managed exe+core is usable for GBA"
        );
        assert_eq!(
            usable_among(&candidates, "nope_libretro.dll"),
            None,
            "no core anywhere is not usable"
        );
        assert_eq!(usable_among(&[], "mgba_libretro.dll"), None);
        // And through the real candidate list: nothing in an empty
        // emulators folder counts as usable.
        let empty = dir.join("empty-emu");
        std::fs::create_dir_all(&empty).expect("empty emu");
        assert_eq!(usable_existing(&empty, "snes"), None);
        assert_eq!(usable_existing(&empty, "xbox360"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hash_mismatch_against_the_pinned_sha256_is_refused() {
        let dir = tmpdir("hash");
        let file = dir.join("RetroArch.7z");
        std::fs::write(&file, b"not the pinned build").expect("write");
        for pinned in [RETROARCH_SHA256, CORES_SHA256] {
            let err = xenia::verify_sha256(&file, pinned)
                .expect_err("wrong content must fail against the pinned hash");
            assert!(err.contains("checksum mismatch"), "{err}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_all_places_files_and_rejects_traversal() {
        let dir = tmpdir("extract");
        let good = dir.join("good.7z");
        make_7z(
            &good,
            &[
                ("RetroArch-Win64/retroarch.exe", b"fake emulator"),
                ("RetroArch-Win64/assets/x.bin", b"asset"),
            ],
        );
        let dest = dir.join("out");
        extract_7z_all(&good, &dest).expect("extract good");
        assert_eq!(
            std::fs::read(dest.join("RetroArch-Win64/retroarch.exe")).expect("exe"),
            b"fake emulator"
        );

        let evil = dir.join("evil.7z");
        make_7z(
            &evil,
            &[
                ("RetroArch-Win64/retroarch.exe", b"fake"),
                ("../evil.txt", b"pwned"),
            ],
        );
        let err = extract_7z_all(&evil, &dir.join("out2")).expect_err("traversal must fail");
        assert!(err.contains("unsafe"), "{err}");
        assert!(!dir.join("evil.txt").exists(), "nothing may escape dest");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_cores_writes_only_the_pinned_dlls() {
        let base = tmpdir("cores");
        let archive = base.join("cores.7z");
        make_7z(
            &archive,
            &[
                ("RetroArch-Win64/cores/snes9x_libretro.dll", b"snes core"),
                ("RetroArch-Win64/cores/mgba_libretro.dll", b"gba core"),
                ("RetroArch-Win64/cores/melonds_libretro.dll", b"ds core"),
                ("RetroArch-Win64/cores/other_libretro.dll", b"unwanted"),
                ("RetroArch-Win64/retroarch.exe", b"not a core"),
            ],
        );
        let dest = base.join("cores-out");
        let written = extract_7z_cores(&archive, &dest, &PINNED_CORES).expect("extract cores");
        assert_eq!(written.len(), 3, "all pinned cores written: {written:?}");
        assert_eq!(
            std::fs::read(dest.join("snes9x_libretro.dll")).expect("snes"),
            b"snes core"
        );
        assert_eq!(
            std::fs::read(dest.join("mgba_libretro.dll")).expect("mgba"),
            b"gba core"
        );
        assert_eq!(
            std::fs::read(dest.join("melonds_libretro.dll")).expect("nds"),
            b"ds core"
        );
        assert!(
            !dest.join("other_libretro.dll").exists(),
            "unwanted core not written"
        );
        assert!(!dest.join("retroarch.exe").exists(), "non-core not written");
        // The selection predicate: only .../cores/<pinned dll>.
        assert_eq!(
            is_wanted_core("RetroArch-Win64/cores/mgba_libretro.dll", &PINNED_CORES),
            Some("mgba_libretro.dll")
        );
        assert_eq!(
            is_wanted_core("RetroArch-Win64/mgba_libretro.dll", &PINNED_CORES),
            None
        );
        assert_eq!(
            is_wanted_core("cores/../mgba_libretro.dll", &PINNED_CORES),
            None
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Stamp a file with an exact modification time so ordering
    /// tests never depend on the kernel clock tick between two
    /// writes in the same test (#135 QA follow-up).
    fn set_mtime(path: &Path, unix_secs: u64) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open for stamp");
        file.set_times(
            std::fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix_secs)),
        )
        .expect("stamp mtime");
    }

    fn aside_dirs(parent: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(parent)
            .expect("parent")
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with(".retroarch-old"))
            })
            .collect()
    }

    /// #129 review (HIGH): the real archive ships empty saves/
    /// and states/, so the restore must merge per file into those
    /// existing folders — a whole-folder restore would leave the
    /// player starting with no progress.
    #[test]
    fn reinstall_merges_saves_into_the_archives_empty_folders() {
        let base = tmpdir("replace");
        let final_dir = base.join("retroarch");
        std::fs::create_dir_all(final_dir.join("saves")).expect("saves");
        std::fs::create_dir_all(final_dir.join("states")).expect("states");
        std::fs::create_dir_all(final_dir.join("system")).expect("system");
        std::fs::write(final_dir.join("saves/Game.srm"), b"save-progress").expect("srm");
        std::fs::write(final_dir.join("states/Game.state"), b"state-progress").expect("state");
        std::fs::write(final_dir.join("system/gba_bios.bin"), b"bios").expect("bios");
        std::fs::write(final_dir.join("retroarch.cfg"), b"user config").expect("cfg");
        std::fs::write(final_dir.join("old.dll"), b"old").expect("old dll");
        // A staging install shaped like the real archive: empty
        // saves/ and states/ already present.
        let extracted = base.join("staging/RetroArch-Win64");
        std::fs::create_dir_all(extracted.join("saves")).expect("empty saves");
        std::fs::create_dir_all(extracted.join("states")).expect("empty states");
        std::fs::write(extracted.join("retroarch.exe"), b"new exe").expect("exe");

        replace_managed_dir(&final_dir, &extracted).expect("replace");

        assert_eq!(
            std::fs::read(final_dir.join("retroarch.exe")).expect("new exe"),
            b"new exe"
        );
        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("srm after"),
            b"save-progress",
            "save merged into the existing saves/ byte-identical"
        );
        assert_eq!(
            std::fs::read(final_dir.join("states/Game.state")).expect("state after"),
            b"state-progress"
        );
        assert_eq!(
            std::fs::read(final_dir.join("system/gba_bios.bin")).expect("bios after"),
            b"bios",
            "system/ merged the same way"
        );
        assert_eq!(
            std::fs::read(final_dir.join("retroarch.cfg")).expect("cfg after"),
            b"user config",
            "user config restored"
        );
        assert!(!final_dir.join("old.dll").exists(), "old binaries replaced");
        // The parked folder still holds old.dll (not shipped by the
        // new install in this fixture): when in doubt it is kept.
        let parked = aside_dirs(&base);
        assert_eq!(parked.len(), 1, "parked folder kept: {parked:?}");
        assert!(parked[0].join("old.dll").exists());
        assert!(
            !parked[0].join("saves/Game.srm").exists(),
            "the save moved, it was not copied"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Per-file merge: a save whose name is absent in the new
    /// saves/ joins the saves already there; the emptied parked
    /// folder is then removed.
    #[test]
    fn reinstall_merges_new_saves_beside_existing_ones() {
        let base = tmpdir("replace-keep");
        let final_dir = base.join("retroarch");
        std::fs::create_dir_all(final_dir.join("saves")).expect("saves");
        std::fs::write(final_dir.join("saves/Game.srm"), b"precious").expect("srm");
        let extracted = base.join("staging/RetroArch-Win64");
        std::fs::create_dir_all(extracted.join("saves")).expect("new saves");
        std::fs::write(extracted.join("saves/Other.srm"), b"new").expect("other");
        std::fs::write(extracted.join("retroarch.exe"), b"new exe").expect("exe");

        replace_managed_dir(&final_dir, &extracted).expect("replace");

        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("merged srm"),
            b"precious",
            "old save merged beside the new one"
        );
        assert!(final_dir.join("saves/Other.srm").exists(), "new save kept");
        assert!(
            aside_dirs(&base).is_empty(),
            "parked folder empty after the merge, so removed"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #129 review (MEDIUM): user files outside saves/states/
    /// system/ (here assets/) are never deleted with the parked
    /// folder; it is kept whole.
    #[test]
    fn reinstall_keeps_parked_folder_holding_user_files() {
        let base = tmpdir("replace-plain");
        let final_dir = base.join("retroarch");
        std::fs::create_dir_all(final_dir.join("assets")).expect("assets");
        std::fs::write(final_dir.join("assets/old.bin"), b"user file").expect("old");
        let extracted = base.join("staging/RetroArch-Win64");
        std::fs::create_dir_all(&extracted).expect("extracted");
        std::fs::write(extracted.join("retroarch.exe"), b"new exe").expect("exe");

        replace_managed_dir(&final_dir, &extracted).expect("replace");

        assert!(final_dir.join("retroarch.exe").exists());
        let parked = aside_dirs(&base);
        assert_eq!(parked.len(), 1, "parked folder kept: {parked:?}");
        assert_eq!(
            std::fs::read(parked[0].join("assets/old.bin")).expect("parked file"),
            b"user file"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A crash mid-swap leaves a parked folder beside a new,
    /// usable install: the merge at the next install start puts
    /// the player's saves, system files and config back.
    #[test]
    fn restore_parked_merges_a_crashed_swap() {
        let base = tmpdir("restore-parked");
        let emu = base.clone();
        let final_dir = managed_dir(&emu);
        std::fs::create_dir_all(final_dir.join("saves")).expect("empty saves");
        std::fs::create_dir_all(final_dir.join("states")).expect("empty states");
        std::fs::write(final_dir.join("retroarch.exe"), b"new exe").expect("exe");
        let parked = emu.join(".retroarch-old-1.22.2");
        std::fs::create_dir_all(parked.join("saves")).expect("parked saves");
        std::fs::create_dir_all(parked.join("system")).expect("parked system");
        std::fs::write(parked.join("saves/Game.srm"), b"save-progress").expect("srm");
        std::fs::write(parked.join("system/gba_bios.bin"), b"bios").expect("bios");
        std::fs::write(parked.join("retroarch.cfg"), b"user config").expect("cfg");

        restore_parked(&emu);

        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("srm restored"),
            b"save-progress"
        );
        assert_eq!(
            std::fs::read(final_dir.join("system/gba_bios.bin")).expect("bios restored"),
            b"bios"
        );
        assert_eq!(
            std::fs::read(final_dir.join("retroarch.cfg")).expect("cfg restored"),
            b"user config"
        );
        assert!(
            aside_dirs(&base).is_empty(),
            "emptied parked folder removed"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #129 QA follow-up (prune): after the merge, parked files
    /// byte-identical to the new install are deleted so a
    /// reinstall does not leave ~542 MB parked forever — but
    /// files that differ, were not shipped, or live in saves/
    /// states/ system/ or retroarch.cfg are never pruned.
    #[test]
    fn reinstall_prunes_only_byte_identical_parked_files() {
        let base = tmpdir("replace-prune");
        let final_dir = base.join("retroarch");
        std::fs::create_dir_all(final_dir.join("assets")).expect("assets");
        std::fs::create_dir_all(final_dir.join("saves")).expect("saves");
        std::fs::create_dir_all(final_dir.join("system")).expect("system");
        std::fs::write(final_dir.join("retroarch.exe"), b"same exe").expect("old exe");
        std::fs::write(final_dir.join("assets/same.bin"), b"identical").expect("same");
        std::fs::write(final_dir.join("assets/diff.bin"), b"old version").expect("diff");
        std::fs::write(final_dir.join("assets/only-old.bin"), b"user file").expect("only");
        std::fs::write(final_dir.join("saves/Game.srm"), b"progress").expect("srm");
        std::fs::write(final_dir.join("system/bios.bin"), b"bios").expect("bios");
        let extracted = base.join("staging/RetroArch-Win64");
        std::fs::create_dir_all(extracted.join("assets")).expect("new assets");
        std::fs::create_dir_all(extracted.join("system")).expect("new system");
        std::fs::write(extracted.join("retroarch.exe"), b"same exe").expect("new exe");
        std::fs::write(extracted.join("assets/same.bin"), b"identical").expect("new same");
        std::fs::write(extracted.join("assets/diff.bin"), b"new version").expect("new diff");
        // Even a byte-identical system/ file is never pruned.
        std::fs::write(extracted.join("system/bios.bin"), b"bios").expect("new bios");

        replace_managed_dir(&final_dir, &extracted).expect("replace");

        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("srm merged"),
            b"progress"
        );
        let parked = aside_dirs(&base);
        assert_eq!(parked.len(), 1, "parked folder kept: {parked:?}");
        let aside = &parked[0];
        assert!(
            !aside.join("retroarch.exe").exists(),
            "identical exe pruned"
        );
        assert!(
            !aside.join("assets/same.bin").exists(),
            "identical file pruned"
        );
        assert_eq!(
            std::fs::read(aside.join("assets/diff.bin")).expect("diff kept"),
            b"old version",
            "differing file kept"
        );
        assert_eq!(
            std::fs::read(aside.join("assets/only-old.bin")).expect("unshipped kept"),
            b"user file",
            "file not shipped by the new install kept"
        );
        assert!(
            aside.join("system/bios.bin").exists(),
            "system/ is never pruned, even when identical"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #129 QA follow-up (ordering): with two parked folders
    /// holding a save of the same name, the newest parked folder's
    /// save is the one merged in and used; the older copy stays
    /// on disk in its parked folder.
    #[test]
    fn restore_parked_newest_save_wins_and_older_stays() {
        let base = tmpdir("parked-order");
        let final_dir = managed_dir(&base);
        std::fs::create_dir_all(final_dir.join("saves")).expect("empty saves");
        std::fs::write(final_dir.join("retroarch.exe"), b"exe").expect("exe");
        let older = base.join(".retroarch-old-1.22.2");
        let newer = base.join(".retroarch-old-1.22.2-2");
        for (dir, bytes, stamp) in [
            (&older, b"older save" as &[u8], 1_700_000_000),
            (&newer, b"newer save", 1_700_000_100),
        ] {
            std::fs::create_dir_all(dir.join("saves")).expect("parked saves");
            std::fs::write(dir.join("saves/Game.srm"), bytes).expect("parked srm");
            set_mtime(&dir.join("saves/Game.srm"), stamp);
        }
        assert_eq!(
            parked_sequence(older.file_name().expect("name")),
            1,
            "base parked name is sequence 1"
        );
        assert_eq!(parked_sequence(newer.file_name().expect("name")), 2);

        restore_parked(&base);

        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("used save"),
            b"newer save",
            "the newest parked save is the one used"
        );
        assert!(older.exists(), "older parked folder kept on disk");
        assert_eq!(
            std::fs::read(older.join("saves/Game.srm")).expect("older srm kept"),
            b"older save",
            "the losing copy is preserved byte-identical"
        );
        assert!(!newer.exists(), "newest parked folder emptied by the merge");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #129 QA follow-up: parked names are never reused at or
    /// below the highest existing sequence, so ordering by
    /// sequence can never invert.
    #[test]
    fn unused_aside_dir_never_reuses_a_lower_sequence() {
        let base = tmpdir("aside-names");
        assert_eq!(
            unused_aside_dir(&base),
            base.join(".retroarch-old-1.22.2"),
            "first park takes the base name"
        );
        std::fs::create_dir_all(base.join(".retroarch-old-1.22.2-2")).expect("parked -2");
        assert_eq!(
            unused_aside_dir(&base),
            base.join(".retroarch-old-1.22.2-3"),
            "next park is past the highest existing sequence"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Legacy state from the naming bug (QA probe): the newer
    /// parked folder carries the base name while an older one
    /// carries `-2`. Ordering by newest preserved-file mtime
    /// still picks the newer folder's save.
    #[test]
    fn restore_parked_newest_save_wins_even_with_inverted_names() {
        let base = tmpdir("parked-inverted");
        let final_dir = managed_dir(&base);
        std::fs::create_dir_all(final_dir.join("saves")).expect("empty saves");
        let older = base.join(".retroarch-old-1.22.2-2");
        let newer = base.join(".retroarch-old-1.22.2");
        // Written in real order: older folder first, newer second,
        // with distinct mtimes stamped explicitly (two writes in
        // one test can share a kernel clock tick on Linux).
        std::fs::create_dir_all(older.join("saves")).expect("older saves");
        std::fs::write(older.join("saves/Game.srm"), b"older save").expect("older srm");
        set_mtime(&older.join("saves/Game.srm"), 1_700_000_000);
        std::fs::create_dir_all(newer.join("saves")).expect("newer saves");
        std::fs::write(newer.join("saves/Game.srm"), b"newer save").expect("newer srm");
        set_mtime(&newer.join("saves/Game.srm"), 1_700_000_100);

        restore_parked(&base);

        assert_eq!(
            std::fs::read(final_dir.join("saves/Game.srm")).expect("winning save"),
            b"newer save"
        );
        assert_eq!(
            std::fs::read(older.join("saves/Game.srm")).expect("older kept"),
            b"older save",
            "the losing copy stays on disk"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// #129 QA probe: a directory link inside the parked folder
    /// must not let the prune reach outside the parked tree.
    /// (Unix-only like the other symlink test: Windows junction
    /// creation needs a privilege the CI runner may not grant;
    /// the guard itself is platform code.)
    #[cfg(unix)]
    #[test]
    fn prune_does_not_follow_a_link_outside_the_parked_tree() {
        let base = tmpdir("prune-link-out");
        let final_dir = managed_dir(&base);
        std::fs::create_dir_all(final_dir.join("ext")).expect("final ext");
        std::fs::write(final_dir.join("ext/x.bin"), b"identical").expect("final x");
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).expect("outside");
        std::fs::write(outside.join("x.bin"), b"identical").expect("outside x");
        let aside = base.join(".retroarch-old-1.22.2");
        std::fs::create_dir_all(&aside).expect("parked");
        std::os::unix::fs::symlink(&outside, aside.join("ext")).expect("link");

        restore_parked(&base);

        assert_eq!(
            std::fs::read(outside.join("x.bin")).expect("outside survives"),
            b"identical",
            "prune must not reach through the link"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// QA probe: a `cores` link inside the parked folder pointing
    /// at the fresh install must not let the prune delete the new
    /// install's own core DLLs.
    #[cfg(unix)]
    #[test]
    fn prune_does_not_follow_a_link_to_the_new_install() {
        let base = tmpdir("prune-link-self");
        let final_dir = managed_dir(&base);
        std::fs::create_dir_all(final_dir.join("cores")).expect("cores");
        std::fs::write(final_dir.join("cores/snes9x.dll"), b"core dll").expect("snes");
        std::fs::write(final_dir.join("cores/mgba.dll"), b"core dll 2").expect("mgba");
        let aside = base.join(".retroarch-old-1.22.2");
        std::fs::create_dir_all(&aside).expect("parked");
        std::os::unix::fs::symlink(final_dir.join("cores"), aside.join("cores")).expect("link");

        restore_parked(&base);

        assert_eq!(
            std::fs::read(final_dir.join("cores/snes9x.dll")).expect("snes survives"),
            b"core dll"
        );
        assert_eq!(
            std::fs::read(final_dir.join("cores/mgba.dll")).expect("mgba survives"),
            b"core dll 2"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn link_attributes_and_caps_are_guarded() {
        assert!(has_link_attributes(0x400), "reparse point");
        assert!(has_link_attributes(0o120777 << 16), "unix symlink mode");
        assert!(!has_link_attributes(0x20), "plain archive file");
        assert!(!has_link_attributes(0), "no attributes");
        // Extraction cap: a tiny cap turn a good archive away.
        let dir = tmpdir("cap");
        let archive = dir.join("big.7z");
        make_7z(&archive, &[("a.bin", &vec![7u8; 4096])]);
        let mut reader =
            sevenz_rust2::ArchiveReader::open(&archive, sevenz_rust2::Password::empty())
                .expect("open");
        let mut total = 0u64;
        let dest = dir.join("out");
        std::fs::create_dir_all(&dest).expect("dest");
        let mut out = std::fs::File::create(dest.join("a.bin")).expect("out");
        let mut failure = None;
        reader
            .for_each_entries(|_entry, read| {
                match copy_capped(read, &mut out, total, 1024, "a.bin") {
                    Ok(t) => total = t,
                    Err(e) => failure = Some(e),
                }
                Ok(failure.is_none())
            })
            .expect("iterate");
        assert!(failure.is_some_and(|e| e.contains("safety limit")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
