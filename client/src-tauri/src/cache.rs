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

/// Delete one game's cache folder (used on hash mismatch so the
/// next Play downloads clean instead of re-hashing corrupt files).
pub fn remove_game(cache_root: &Path, game_id: i64) {
    let dir = cache_root.join(game_id.to_string());
    if let Err(e) = fs::remove_dir_all(&dir) {
        if dir.exists() {
            eprintln!("cache: cannot remove game {game_id} folder: {e}");
        }
    }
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
pub fn evict(cache_root: &Path, limit_bytes: u64, protected: &[i64]) -> Vec<i64> {
    let evicted = plan_evictions(&scan_entries(cache_root), limit_bytes, protected);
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
