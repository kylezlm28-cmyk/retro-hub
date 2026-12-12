//! Local download cache: one folder per game under the cache root,
//! files streamed to disk (never held whole in memory), with
//! oldest-first eviction once the size limit is exceeded.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use retro_hub_core::GameManifest;

/// Marker file inside each game folder holding the last-played time.
const LAST_USED_FILE: &str = ".last_used";

/// Cache path for every file of a game, in manifest order.
///
/// Manifest names come from the server's library; a name is treated
/// as a relative path of plain components. Absolute paths, `..`
/// components and drive/ADS separators (`:`) are rejected so a bad
/// or hostile manifest cannot write outside the cache folder.
pub fn manifest_paths(cache_root: &Path, manifest: &GameManifest) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::with_capacity(manifest.files.len());
    for file in &manifest.files {
        if file.name.starts_with(['/', '\\']) {
            return Err(format!("unsafe file name in manifest: {}", file.name));
        }
        let mut path = cache_root.join(manifest.game.id.to_string());
        for component in file.name.split(['/', '\\']) {
            if component.is_empty() || component == "." {
                continue;
            }
            // `..` and `:` (drives/ADS) are unsafe anywhere; trailing
            // dots/spaces and reserved device names (CON, NUL, ...)
            // are silently mangled by Windows, so reject those too.
            if component == ".."
                || component.contains(':')
                || component.ends_with(['.', ' '])
                || is_windows_reserved(component)
            {
                return Err(format!("unsafe file name in manifest: {}", file.name));
            }
            path.push(component);
        }
        if path == cache_root.join(manifest.game.id.to_string()) {
            return Err(format!("empty file name in manifest: {}", file.name));
        }
        out.push(path);
    }
    Ok(out)
}

/// Windows device names that cannot be created as files.
fn is_windows_reserved(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or(component)
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem[3..].bytes().all(|b| b.is_ascii_digit())
            && &stem[3..] != "0")
}

/// Make `path` absolute (lexically resolving `.`/`..` against the
/// current directory) so game paths stay valid after the emulator
/// launch changes the working directory.
pub fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let base = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let mut out = base;
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Whether a file name (already lowercased) is a save/state file
/// RetroArch or a core may write beside the ROM: the common
/// `.srm`/`.sram`/`.sav`, battery/header variants (`.eep`, `.sra`,
/// `.fla`, `.mpk`, `.rtc`, `.nv`, `.dsv`), savestates (`.state`,
/// `.state.auto`, `.state1`–`.state9`). Shared by every path that
/// deletes a cache folder so none of them can take saves with it.
fn is_save_file_name(lower_name: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        ".srm",
        ".sram",
        ".sav",
        ".eep",
        ".sra",
        ".fla",
        ".mpk",
        ".rtc",
        ".nv",
        ".dsv",
        ".state",
        ".state.auto",
        ".state1",
        ".state2",
        ".state3",
        ".state4",
        ".state5",
        ".state6",
        ".state7",
        ".state8",
        ".state9",
    ];
    SUFFIXES.iter().any(|s| lower_name.ends_with(s))
}

/// Delete one game's cache folder (used on hash mismatch so the
/// next Play downloads clean instead of re-hashing corrupt files).
/// A folder holding save/state files (save-in-content-directory
/// configs write them beside the ROM) loses only its non-save
/// files: the bad ROM goes, the saves stay byte-identical, and
/// the folder left behind holds no `.last_used` marker, so it
/// never counts as a cached copy again.
pub fn remove_game(cache_root: &Path, game_id: i64) {
    let dir = cache_root.join(game_id.to_string());
    if folder_has_save_files(&dir) {
        remove_non_save_files(&dir);
        // Prune the folder itself only if nothing (save) remains.
        let _ = fs::remove_dir(&dir);
        return;
    }
    if let Err(e) = fs::remove_dir_all(&dir) {
        if dir.exists() {
            eprintln!("cache: cannot remove game {game_id} folder: {e}");
        }
    }
}

/// Delete every non-save file under `dir` (recursively), pruning
/// subfolders left empty. Save files and any folder still
/// holding them are kept exactly as they are.
fn remove_non_save_files(dir: &Path) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_non_save_files(&path);
            let _ = fs::remove_dir(&path);
        } else {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !is_save_file_name(&name) {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

/// "Remove from this device" (#79 slice 6, R2): delete one game's
/// downloaded copy — its whole folder under the cache root — so
/// it can be downloaded again later. This is the user-requested
/// path, so unlike `remove_game` it proves containment first and
/// reports refusals instead of deleting quietly:
///
/// - the id must be positive (server ids are), so the folder name
///   is always plain digits, never a traversal;
/// - the folder must resolve (no symlinks) to exactly
///   `<cache root>/<id>`, a direct child of the canonical root;
/// - the folder must carry our `.last_used` marker, like the
///   eviction guards — an unrelated numeric folder a user kept
///   in a custom cache root is never deleted;
/// - the folder must hold no save/state files
///   (`folder_has_save_files`): with save-in-content-directory
///   RetroArch puts saves beside the ROM, inside this folder,
///   and those are the player's progress, never cache copies;
/// - a missing folder is already-removed, not an error.
///
/// Nothing outside the cache root is touched: saves and states
/// live under the emulator's RetroArch folder, never here, and
/// the function receives no other path. The caller gates a
/// running emulator / active download before calling (main.rs).
pub fn remove_cached_game(cache_root: &Path, game_id: i64) -> Result<(), String> {
    if game_id <= 0 {
        return Err(format!("invalid game id: {game_id}"));
    }
    let root =
        fs::canonicalize(cache_root).map_err(|e| format!("cache folder is not available: {e}"))?;
    let dir = root.join(game_id.to_string());
    if !dir.exists() {
        return Ok(());
    }
    let canonical =
        fs::canonicalize(&dir).map_err(|e| format!("cannot check the cached game folder: {e}"))?;
    if canonical != dir {
        return Err(
            "refusing to remove a folder that is not directly inside the cache folder".to_string(),
        );
    }
    if !dir.join(LAST_USED_FILE).is_file() {
        return Err("this folder was not put here by Retro Hub; leaving it alone".to_string());
    }
    // A RetroArch config that saves into the content directory
    // puts .srm/.state files inside this folder (#79 slice 6
    // review). Those are the player's saves, not cache copies:
    // refuse rather than delete anyone's progress.
    if folder_has_save_files(&dir) {
        return Err(
            "This game's folder on this PC contains save files. Retro Hub will not delete a folder with saves in it."
                .to_string(),
        );
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("cannot remove the downloaded game copy: {e}"))
}

/// Whether `dir` holds any save/state file at any depth (see
/// `is_save_file_name` for the extensions), case-insensitive.
/// RetroArch normally writes them under its own saves/states
/// folders, but a user config with save-in-content-directory
/// puts them beside the ROM — inside the cache folder about to
/// be removed or evicted. Shared by every destructive path so
/// none of them can take saves with it.
pub fn folder_has_save_files(dir: &Path) -> bool {
    fn walk(dir: &Path) -> bool {
        let Ok(read_dir) = fs::read_dir(dir) else {
            return false;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if walk(&path) {
                    return true;
                }
            } else {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if is_save_file_name(&name) {
                    return true;
                }
            }
        }
        false
    }
    walk(dir)
}

pub fn touch_last_used(cache_root: &Path, game_id: i64) {
    let dir = cache_root.join(game_id.to_string());
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = fs::write(dir.join(LAST_USED_FILE), now.to_string());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub game_id: i64,
    pub size_bytes: u64,
    pub last_used_unix: i64,
}

/// Oldest-first eviction plan: game ids to delete so the total fits
/// `limit_bytes` (0 = unlimited). Protected games are never
/// evicted, even if they alone exceed the limit: the game being
/// played now, plus every game whose emulator is still running
/// from an earlier Play (#13 — on Windows their open files are
/// locked, so evicting one would half-delete its folder).
pub fn plan_evictions(entries: &[CacheEntry], limit_bytes: u64, protected: &[i64]) -> Vec<i64> {
    if limit_bytes == 0 {
        return Vec::new();
    }
    let mut total: u64 = entries.iter().map(|e| e.size_bytes).sum();
    let mut candidates: Vec<&CacheEntry> = entries
        .iter()
        .filter(|e| !protected.contains(&e.game_id))
        .collect();
    candidates.sort_by_key(|e| e.last_used_unix);
    let mut evict = Vec::new();
    for entry in candidates {
        if total <= limit_bytes {
            break;
        }
        total -= entry.size_bytes;
        evict.push(entry.game_id);
    }
    evict
}

pub fn scan_entries(cache_root: &Path) -> Vec<CacheEntry> {
    let Ok(read_dir) = fs::read_dir(cache_root) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let Ok(game_id) = name.parse::<i64>() else {
            continue;
        };
        // Only folders we created (they carry the .last_used marker)
        // count as games. A user-supplied cache root may contain
        // unrelated numeric folders (e.g. "2024") that must never be
        // measured or deleted.
        if !path.join(LAST_USED_FILE).is_file() {
            continue;
        }
        entries.push(CacheEntry {
            game_id,
            size_bytes: dir_size(&path),
            last_used_unix: last_used(&path),
        });
    }
    entries
}

/// Game ids already on this PC (issue #21): a marked game folder
/// holding at least one byte. Partial downloads have no marker yet
/// and empty folders hold nothing, so neither counts as cached.
/// This is client-local knowledge, never server data.
pub fn cached_game_ids(cache_root: &Path) -> std::collections::HashSet<i64> {
    scan_entries(cache_root)
        .into_iter()
        .filter(|e| e.size_bytes > 0)
        .map(|e| e.game_id)
        .collect()
}

/// Evict oldest games until the cache fits the limit, skipping
/// every protected game id. Returns the evicted game ids.
/// A folder holding save/state files (save-in-content-directory
/// configs write them beside the ROM) is skipped too, exactly
/// like a protected game: automatic eviction must never delete
/// saves the explicit remove command would refuse to touch.
pub fn evict(cache_root: &Path, limit_bytes: u64, protected: &[i64]) -> Vec<i64> {
    let entries = scan_entries(cache_root);
    let mut guarded: Vec<i64> = protected.to_vec();
    for entry in &entries {
        if !guarded.contains(&entry.game_id)
            && folder_has_save_files(&cache_root.join(entry.game_id.to_string()))
        {
            guarded.push(entry.game_id);
        }
    }
    let evicted = plan_evictions(&entries, limit_bytes, &guarded);
    for game_id in &evicted {
        let dir = cache_root.join(game_id.to_string());
        if let Err(e) = fs::remove_dir_all(&dir) {
            eprintln!("cache: cannot evict game {game_id}: {e}");
        }
    }
    evicted
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0;
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(metadata) = fs::metadata(&path) else {
            continue;
        };
        if path
            .file_name()
            .map(|n| n == LAST_USED_FILE)
            .unwrap_or(false)
        {
            continue;
        }
        total += if metadata.is_dir() {
            dir_size(&path)
        } else if metadata.is_file() {
            metadata.len()
        } else {
            0
        };
    }
    total
}

fn last_used(dir: &Path) -> i64 {
    if let Ok(text) = fs::read_to_string(dir.join(LAST_USED_FILE)) {
        if let Ok(v) = text.trim().parse::<i64>() {
            return v;
        }
    }
    fs::metadata(dir)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use retro_hub_core::{Game, GameKind, HashState, ManifestFile};

    fn entry(game_id: i64, size_bytes: u64, last_used_unix: i64) -> CacheEntry {
        CacheEntry {
            game_id,
            size_bytes,
            last_used_unix,
        }
    }

    #[test]
    fn eviction_is_oldest_first_and_keeps_current_game() {
        let entries = vec![
            entry(1, 100, 10),
            entry(2, 100, 20),
            entry(3, 100, 30),
            entry(4, 100, 40),
        ];
        // playing game 1 (the oldest): evict 2 then 3 to fit 200.
        assert_eq!(plan_evictions(&entries, 200, &[1]), vec![2, 3]);
        assert_eq!(plan_evictions(&entries, 0, &[1]), Vec::<i64>::new());
        assert_eq!(plan_evictions(&entries, 10_000, &[1]), Vec::<i64>::new());
        // current game alone over the limit: everything else goes.
        assert_eq!(plan_evictions(&entries, 50, &[4]), vec![1, 2, 3]);
    }

    #[test]
    fn eviction_never_takes_a_still_running_game() {
        // Game 1 is the oldest but its emulator from an earlier Play
        // is still running; game 4 is being played now (#13).
        let entries = vec![
            entry(1, 100, 10),
            entry(2, 100, 20),
            entry(3, 100, 30),
            entry(4, 100, 40),
        ];
        assert_eq!(plan_evictions(&entries, 200, &[4, 1]), vec![2, 3]);
        // Protected games alone over the limit: only unprotected go.
        assert_eq!(plan_evictions(&entries, 50, &[4, 1]), vec![2, 3]);
        // Running game protected, current game the previously
        // evictable oldest: eviction reaches for the next oldest.
        assert_eq!(plan_evictions(&entries, 200, &[2, 1]), vec![3, 4]);
    }

    #[test]
    fn manifest_paths_stay_inside_the_game_folder() {
        let manifest = GameManifest {
            game: Game {
                id: 7,
                system_id: "xbox360".to_string(),
                title: "G".to_string(),
                rel_path: "g".to_string(),
                kind: GameKind::Folder,
                size_bytes: 3,
                modified_unix: 0,
                sha256: None,
                hash_state: HashState::Deferred,
                genre: None,
                year: None,
                developer: None,
                description: None,
                cover: None,
                art: None,
                last_played_unix: None,
                metadata_source: None,
                cover_version: None,
                art_version: None,
            },
            files: vec![
                ManifestFile {
                    name: "Game/Game.data/Data0000".to_string(),
                    size_bytes: 1,
                },
                ManifestFile {
                    name: "Game.iso".to_string(),
                    size_bytes: 2,
                },
            ],
        };
        let paths = manifest_paths(Path::new("/cache"), &manifest).expect("paths");
        assert_eq!(paths.len(), 2);
        assert!(paths[0].starts_with("/cache/7"));
        assert!(paths[0].ends_with("Data0000"));
        assert!(paths[1].ends_with("Game.iso"));

        for bad in [
            "../evil.iso",
            "Game/../../evil.iso",
            "C:\\evil.iso",
            "",
            "/abs.iso",
            "CON",
            "NUL.txt",
            "COM1",
            "file.iso ",
            "dir./x.iso",
        ] {
            let mut manifest = manifest.clone();
            manifest.files = vec![ManifestFile {
                name: bad.to_string(),
                size_bytes: 1,
            }];
            assert!(
                manifest_paths(Path::new("/cache"), &manifest).is_err(),
                "name {bad:?} must be rejected"
            );
        }
    }

    fn temp_root(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("root");
        dir
    }

    #[test]
    fn eviction_ignores_folders_without_marker_and_remove_game_clears_one_game() {
        // Regression (PR #12 review): a numeric folder without our
        // .last_used marker (e.g. a user's "2024" folder inside a
        // chosen cache root) must never be deleted by eviction.
        let root = temp_root("evict");
        for (id, used) in [(1i64, "10"), (2, "20")] {
            let dir = root.join(id.to_string());
            fs::create_dir_all(&dir).expect("game dir");
            fs::write(dir.join("disc.iso"), b"12345").expect("file");
            fs::write(dir.join(LAST_USED_FILE), used).expect("marker");
        }
        let user_dir = root.join("2024");
        fs::create_dir_all(&user_dir).expect("user dir");
        fs::write(user_dir.join("keep.txt"), b"keep").expect("user file");

        let entries = scan_entries(&root);
        assert_eq!(
            entries.len(),
            2,
            "only marked game folders count: {entries:?}"
        );
        let evicted = evict(&root, 1, &[2]); // keep game 2, evict game 1
        assert_eq!(evicted, vec![1]);
        assert!(user_dir.join("keep.txt").exists(), "user folder untouched");
        assert!(!root.join("1").exists());

        // remove_game (hash-mismatch self-heal) clears only that game.
        remove_game(&root, 2);
        assert!(!root.join("2").exists());
        assert!(user_dir.join("keep.txt").exists());
        let _ = fs::remove_dir_all(&root);
    }

    /// "Remove from this device" (#79 slice 6, R2): removes only
    /// that game's marked cache folder. The game's saves/states
    /// (kept under the RetroArch folder, simulated here as a
    /// separate tree with the same stem) and every other game's
    /// copy stay byte-identical.
    #[test]
    fn remove_cached_game_deletes_only_that_copy_and_never_saves() {
        let root = temp_root("remove-device");
        for id in [7_i64, 8] {
            let dir = root.join(id.to_string());
            fs::create_dir_all(dir.join("Game")).expect("game dir");
            fs::write(dir.join("Game/disc.iso"), b"rom-bytes").expect("rom");
            fs::write(dir.join(LAST_USED_FILE), "10").expect("marker");
        }
        // The RetroArch save tree for the same game stem.
        let ra = temp_root("remove-device-saves");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/Game.srm"), b"save-progress").expect("srm");
        fs::write(ra.join("states/Game.state.auto"), b"state-progress").expect("state");

        remove_cached_game(&root, 7).expect("remove game 7 copy");

        assert!(!root.join("7").exists(), "game 7 copy gone");
        assert!(
            root.join("8/Game/disc.iso").exists(),
            "the other game's copy stays"
        );
        assert_eq!(
            fs::read(ra.join("saves/Game.srm")).expect("srm after"),
            b"save-progress",
            "saves untouched"
        );
        assert_eq!(
            fs::read(ra.join("states/Game.state.auto")).expect("state after"),
            b"state-progress",
            "states untouched"
        );
        // Idempotent: removing again is already-removed, not an error.
        remove_cached_game(&root, 7).expect("second remove is a no-op");
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&ra);
    }

    /// The refusal side of "Remove from this device": no invalid
    /// id, no unmarked folder and no escape from the cache root
    /// is ever deleted.
    #[test]
    fn remove_cached_game_refuses_invalid_unmarked_and_missing_root() {
        let root = temp_root("remove-refuse");
        // An unrelated numeric folder (no marker) must survive.
        let user_dir = root.join("2024");
        fs::create_dir_all(&user_dir).expect("user dir");
        fs::write(user_dir.join("keep.txt"), b"keep").expect("keep");
        assert!(
            remove_cached_game(&root, 2024).is_err(),
            "unmarked folder refused"
        );
        assert!(
            user_dir.join("keep.txt").exists(),
            "unmarked folder untouched"
        );

        for bad_id in [0_i64, -1, -2024] {
            assert!(
                remove_cached_game(&root, bad_id).is_err(),
                "invalid id {bad_id} refused"
            );
        }
        assert!(
            remove_cached_game(&root.join("does-not-exist"), 7).is_err(),
            "a missing cache root is an error, never a guess"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Save-in-content-directory residue: a marked cache folder
    /// holding .srm/.state files among the ROM files must be
    /// refused by removal (nothing deleted), at any depth and
    /// case. This is the folder an ordinary cache copy also
    /// looks like right up until a save lands in it.
    #[test]
    fn remove_cached_game_refuses_a_folder_holding_saves() {
        let root = temp_root("remove-saves-inside");
        let dir = root.join("7");
        fs::create_dir_all(dir.join("states")).expect("states subdir");
        fs::write(dir.join("disc.iso"), b"rom").expect("rom");
        fs::write(dir.join(LAST_USED_FILE), "10").expect("marker");
        assert!(
            remove_cached_game(&root, 7).is_ok(),
            "plain copy removes cleanly"
        );
        // Rebuild as a save-in-content-directory folder.
        fs::create_dir_all(&dir).expect("game dir");
        fs::write(dir.join("disc.iso"), b"rom").expect("rom");
        fs::write(dir.join(LAST_USED_FILE), "10").expect("marker");
        fs::write(dir.join("Game.SRM"), b"save-progress").expect("srm");
        assert!(
            remove_cached_game(&root, 7).is_err(),
            "folder with a .srm refused"
        );
        assert_eq!(
            fs::read(dir.join("Game.SRM")).expect("srm intact"),
            b"save-progress"
        );
        fs::remove_file(dir.join("Game.SRM")).expect("remove srm");
        fs::create_dir_all(dir.join("states")).expect("states subdir");
        fs::write(dir.join("states/Game.state.auto"), b"state-progress").expect("state");
        assert!(
            remove_cached_game(&root, 7).is_err(),
            "nested .state.auto also refused"
        );
        assert!(dir.join("disc.iso").exists(), "ROM copy also untouched");
        assert!(folder_has_save_files(&dir));
        let _ = fs::remove_dir_all(&root);
    }

    /// Automatic eviction takes the same guard: the oldest game
    /// is skipped when its folder holds saves, and the next
    /// oldest is evicted instead. Saves and ROM both survive.
    #[test]
    fn eviction_skips_a_folder_holding_save_files() {
        let root = temp_root("evict-saves");
        for (id, used) in [(1_i64, "10"), (2, "20"), (3, "30")] {
            let dir = root.join(id.to_string());
            fs::create_dir_all(&dir).expect("game dir");
            fs::write(dir.join("disc.iso"), vec![0u8; 100]).expect("rom");
            fs::write(dir.join(LAST_USED_FILE), used).expect("marker");
        }
        fs::write(root.join("1/Game.srm"), b"save-progress").expect("srm in oldest");
        // Room for about two copies: game 1 would be first
        // evicted if unguarded; the guard moves eviction to 2.
        let evicted = evict(&root, 250, &[]);
        assert_eq!(evicted, vec![2], "eviction skips the save-holding folder");
        assert_eq!(
            fs::read(root.join("1/Game.srm")).expect("srm intact"),
            b"save-progress"
        );
        assert!(root.join("1/disc.iso").exists(), "guarded game untouched");
        assert!(!root.join("2").exists(), "next-oldest evicted instead");
        assert!(root.join("3/disc.iso").exists(), "newest kept by the cap");
        let _ = fs::remove_dir_all(&root);
    }

    /// A symlinked cache folder must never be followed out of the
    /// cache root. Unix-only (Windows symlink creation needs a
    /// privilege the CI runner may not grant); the digit-only id
    /// and marker checks above cover the portable cases.
    #[cfg(unix)]
    #[test]
    fn remove_cached_game_refuses_a_symlinked_folder() {
        let root = temp_root("remove-symlink");
        let outside = temp_root("remove-symlink-outside");
        fs::write(outside.join("keep.txt"), b"keep").expect("keep");
        fs::write(outside.join(LAST_USED_FILE), "10").expect("marker");
        std::os::unix::fs::symlink(&outside, root.join("9")).expect("symlink");
        assert!(
            remove_cached_game(&root, 9).is_err(),
            "a folder resolving outside the cache root is refused"
        );
        assert!(
            outside.join("keep.txt").exists(),
            "outside folder untouched"
        );
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    /// Hash-mismatch throwaway (#79 slice 6 review, Low): the bad
    /// ROM is deleted so the next Play downloads clean, but save
    /// files in the same folder (save-in-content-directory) stay
    /// byte-identical — across the extended extensions too.
    #[test]
    fn remove_game_deletes_the_bad_rom_but_keeps_saves() {
        let root = temp_root("remove-game-keeps-saves");
        let dir = root.join("7");
        fs::create_dir_all(dir.join("nested")).expect("nested dir");
        fs::write(dir.join("disc.iso"), b"corrupt-rom").expect("rom");
        fs::write(dir.join("notes.txt"), b"junk").expect("junk");
        fs::write(dir.join(LAST_USED_FILE), "10").expect("marker");
        fs::write(dir.join("Game.srm"), b"save-progress").expect("srm");
        fs::write(dir.join("Game.eep"), b"eeprom-progress").expect("eep");
        fs::write(dir.join("nested/Game.state3"), b"state-progress").expect("state3");

        remove_game(&root, 7);

        assert!(!dir.join("disc.iso").exists(), "bad ROM deleted");
        assert!(!dir.join("notes.txt").exists(), "non-save file deleted");
        assert!(!dir.join(LAST_USED_FILE).exists(), "marker deleted");
        assert_eq!(
            fs::read(dir.join("Game.srm")).expect("srm after"),
            b"save-progress",
            "srm kept byte-identical"
        );
        assert_eq!(
            fs::read(dir.join("Game.eep")).expect("eep after"),
            b"eeprom-progress",
            "extended extension kept"
        );
        assert_eq!(
            fs::read(dir.join("nested/Game.state3")).expect("state3 after"),
            b"state-progress",
            "numbered state kept"
        );
        let _ = fs::remove_dir_all(&root);
    }

    /// Without saves the throwaway still removes the whole folder,
    /// and every extended save extension protects a folder (the
    /// name predicate behind removal, eviction and the throwaway).
    #[test]
    fn remove_game_without_saves_and_extended_save_extensions() {
        let root = temp_root("remove-game-plain");
        let dir = root.join("8");
        fs::create_dir_all(&dir).expect("game dir");
        fs::write(dir.join("disc.iso"), b"rom").expect("rom");
        fs::write(dir.join(LAST_USED_FILE), "10").expect("marker");
        remove_game(&root, 8);
        assert!(!dir.exists(), "plain folder fully gone");

        for ext in [
            "eep", "sra", "fla", "mpk", "rtc", "nv", "dsv", "state1", "state9", "sram", "sav",
        ] {
            let name = format!("game.{ext}");
            assert!(is_save_file_name(&name), "{name} is a save file");
        }
        for not_save in ["disc.iso", "game.sfc", "game.state10", "notes.txt"] {
            assert!(
                !is_save_file_name(not_save),
                "{not_save} is not a save file"
            );
        }
        assert!(is_save_file_name("game.state.auto"));
        assert!(is_save_file_name("game.state"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cached_ids_need_marker_and_content() {
        let root = temp_root("cached");
        // Downloaded before: marker + an actual disc file.
        let full = root.join("3");
        fs::create_dir_all(&full).expect("full dir");
        fs::write(full.join("disc.iso"), b"12345").expect("disc");
        fs::write(full.join(LAST_USED_FILE), "10").expect("marker");
        // Marker but no content: not cached.
        let empty = root.join("4");
        fs::create_dir_all(&empty).expect("empty dir");
        fs::write(empty.join(LAST_USED_FILE), "10").expect("marker");
        // Content but no marker (interrupted download): not cached.
        let partial = root.join("5");
        fs::create_dir_all(&partial).expect("partial dir");
        fs::write(partial.join("disc.iso"), b"123").expect("partial disc");

        let ids = cached_game_ids(&root);
        assert!(ids.contains(&3), "downloaded game is cached: {ids:?}");
        assert!(!ids.contains(&4), "empty folder is not cached");
        assert!(!ids.contains(&5), "unmarked partial is not cached");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn absolutize_makes_relative_paths_absolute() {
        let already_abs = std::env::current_dir().expect("cwd").join("a").join("b");
        assert_eq!(absolutize(&already_abs), already_abs);
        let abs = absolutize(Path::new("cache/games"));
        assert!(abs.is_absolute(), "{abs:?}");
        assert!(abs.ends_with("cache/games"), "{abs:?}");
        let up = absolutize(Path::new("cache/../games"));
        assert!(
            up.is_absolute() && !up.to_string_lossy().contains(".."),
            "{up:?}"
        );
        assert!(up.ends_with("games"), "{up:?}");
    }
}
