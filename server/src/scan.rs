//! Filesystem discovery for the library scan.
//!
//! Discovery finds candidate games and their sizes; hashing happens in
//! the storage step (`db::apply_scan`) so an unchanged file on a rescan
//! is never re-read. Games are several GB on Xbox 360, so hashing is
//! streamed and skipped above `HASH_LIMIT_BYTES` (see `HashState`).
//!
//! Robustness: one unreadable entry (broken symlink, vanished file,
//! permission denied) never fails the whole scan — it is logged and
//! skipped. Symlinks are skipped entirely: the library is a local
//! folder tree, and following links could pull in files outside it.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use retro_hub_core::GameKind;
use sha2::{Digest, Sha256};

use crate::systems::{
    folder_marker_matches, system_for_file, system_for_folder, SystemDef, SYSTEMS,
};

/// Games larger than this are not hashed during a scan; their hash is
/// computed on first download (issue #3's manifest), not by reading
/// gigabytes of data at every library scan.
pub const HASH_LIMIT_BYTES: u64 = 256 * 1024 * 1024;

/// A game found on disk, before hashing/storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredRom {
    pub system_id: String,
    pub title: String,
    /// Relative to the library root, `/` separators.
    pub rel_path: String,
    pub kind: GameKind,
    pub size_bytes: u64,
    pub modified_unix: i64,
    /// Absolute paths backing this rom (1 for files, N for folders),
    /// in sorted order. Used for hashing and later downloads.
    pub sources: Vec<PathBuf>,
}

pub fn discover(root: &Path) -> io::Result<Vec<DiscoveredRom>> {
    discover_with_systems(root, SYSTEMS)
}

pub fn discover_with_systems(root: &Path, systems: &[SystemDef]) -> io::Result<Vec<DiscoveredRom>> {
    let mut out = Vec::new();
    // Only failure to read the root itself propagates; every entry
    // below it is handled per-entry inside walk.
    let entries = read_entries(root)?;
    walk_entries(root, entries, systems, &mut out);
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn read_entries(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        match entry {
            Ok(e) => entries.push(e.path()),
            Err(e) => eprintln!("scan: skipping unreadable entry in {}: {e}", dir.display()),
        }
    }
    entries.sort();
    Ok(entries)
}

fn walk_entries(
    root: &Path,
    entries: Vec<PathBuf>,
    systems: &[SystemDef],
    out: &mut Vec<DiscoveredRom>,
) {
    for path in entries {
        let metadata = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("scan: skipping {}: {e}", path.display());
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            eprintln!("scan: skipping symlink {}", path.display());
            continue;
        }
        if metadata.is_dir() {
            // The server's own state folder (save sync sidecars
            // under <library>/.retro-hub/, issue #6) is never a
            // game, whatever extensions the files inside happen
            // to have: do not descend into it, and do not let it
            // match as a folder rom either.
            let is_state_dir =
                path.parent() == Some(root) && path.file_name().is_some_and(|n| n == ".retro-hub");
            if is_state_dir {
                continue;
            }
            match folder_rom(root, &path, systems) {
                Ok(Some(rom)) => {
                    out.push(rom);
                    continue; // A game folder is one rom; do not descend.
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("scan: skipping folder {}: {e}", path.display());
                    continue;
                }
            }
            match read_entries(&path) {
                Ok(children) => walk_entries(root, children, systems, out),
                Err(e) => eprintln!("scan: skipping unreadable folder {}: {e}", path.display()),
            }
        } else if metadata.is_file() {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            // Folder-gated systems (PSP, issue #26) match only when
            // a `psp` folder is among the file's ancestors.
            let ancestors = ancestor_folders(root, &path);
            let Some(system) = system_for_file(systems, &ext, &ancestors) else {
                continue;
            };
            out.push(DiscoveredRom {
                system_id: system.id.to_string(),
                title: file_title(&path),
                rel_path: rel_path(root, &path),
                kind: GameKind::File,
                size_bytes: metadata.len(),
                modified_unix: modified_unix(&metadata),
                sources: vec![path],
            });
        }
    }
}

/// If `dir` is a game folder, return it as one folder rom.
///
/// Markers are decided from DIRECT children only — a file marker or a
/// `dataNNNN` file directly inside `dir`, or a direct `*.data`
/// subfolder (the GOD package layout `<game>.data/Data0000`) whose
/// direct files match. Deciding from descendants would misclassify
/// any ancestor of a game folder (e.g. a per-system folder holding
/// several games) as one giant game. The recursive walk that sums
/// sizes and collects sources runs only after a match.
fn folder_rom(root: &Path, dir: &Path, systems: &[SystemDef]) -> io::Result<Option<DiscoveredRom>> {
    let entries = read_entries(dir)?;
    let mut direct_files: Vec<String> = Vec::new();
    let mut data_subdirs: Vec<PathBuf> = Vec::new();
    for path in &entries {
        let Ok(metadata) = fs::symlink_metadata(path) else {
            continue;
        };
        if metadata.file_type().is_symlink() {
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if metadata.is_dir() {
            if name.to_lowercase().ends_with(".data") {
                data_subdirs.push(path.clone());
            }
        } else if metadata.is_file() {
            direct_files.push(name);
        }
    }

    let mut matched: Option<&SystemDef> = system_for_folder(systems, &direct_files);
    if matched.is_none() {
        for subdir in &data_subdirs {
            let names: Vec<String> = match read_entries(subdir) {
                Ok(children) => children
                    .iter()
                    .filter(|p| {
                        fs::symlink_metadata(p)
                            .map(|m| m.is_file() && !m.file_type().is_symlink())
                            .unwrap_or(false)
                    })
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect(),
                Err(e) => {
                    eprintln!("scan: skipping unreadable folder {}: {e}", subdir.display());
                    continue;
                }
            };
            matched = systems.iter().find(|s| folder_marker_matches(s, &names));
            if matched.is_some() {
                break;
            }
        }
    }
    let Some(system) = matched else {
        return Ok(None);
    };

    let mut sources: Vec<(String, PathBuf)> = Vec::new();
    let mut size_bytes = 0u64;
    let mut modified_unix = 0i64;
    collect_files(dir, dir, &mut |rel, path, metadata| {
        size_bytes += metadata.len();
        modified_unix = modified_unix.max(modified_unix_of(metadata));
        sources.push((rel, path.to_path_buf()));
    });
    // Hash/manifest order: sorted by path relative to the game folder.
    sources.sort();
    Ok(Some(DiscoveredRom {
        system_id: system.id.to_string(),
        title: dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        rel_path: rel_path(root, dir),
        kind: GameKind::Folder,
        size_bytes,
        modified_unix,
        sources: sources.into_iter().map(|(_, p)| p).collect(),
    }))
}

fn collect_files<F>(base: &Path, dir: &Path, f: &mut F)
where
    F: FnMut(String, &Path, &fs::Metadata),
{
    let entries = match read_entries(dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("scan: skipping unreadable folder {}: {e}", dir.display());
            return;
        }
    };
    for path in entries {
        let metadata = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) => {
                eprintln!("scan: skipping {}: {e}", path.display());
                continue;
            }
        };
        if metadata.file_type().is_symlink() {
            eprintln!("scan: skipping symlink {}", path.display());
            continue;
        }
        if metadata.is_dir() {
            collect_files(base, &path, f);
        } else if metadata.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            f(rel, &path, &metadata);
        }
    }
}

/// Folder names between the library root and `path` (the file
/// itself excluded), for folder-gated system matching.
fn ancestor_folders(root: &Path, path: &Path) -> Vec<String> {
    let Ok(rel) = path.strip_prefix(root) else {
        return Vec::new();
    };
    let mut folders: Vec<String> = rel
        .parent()
        .map(|parent| {
            parent
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    folders.retain(|f| !f.is_empty());
    folders
}

fn file_title(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn rel_path(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn modified_unix(metadata: &fs::Metadata) -> i64 {
    modified_unix_of(metadata)
}

fn modified_unix_of(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// SHA-256 over the concatenation of the given files, in order,
/// streamed in 64 KiB chunks (never loads a multi-GB image into
/// memory). For folders the caller passes sources in sorted
/// relative-path order; that concatenation is the definition the
/// download manifest in issue #3 must reproduce.
pub fn hash_sources(sources: &[PathBuf]) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    for path in sources {
        let mut file = fs::File::open(path)?;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir()
                .join(format!("retro-hub-scan-{name}-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).expect("tmp dir");
            Tmp(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write(path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(path, bytes).expect("write");
    }

    #[test]
    fn discovers_iso_and_xex_files_as_xbox360() {
        let tmp = Tmp::new("files");
        write(&tmp.path().join("Game One.iso"), b"iso-bytes");
        write(&tmp.path().join("Game Two.xex"), b"x");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 2);
        assert!(roms.iter().all(|r| r.system_id == "xbox360"));
        assert!(roms.iter().all(|r| r.kind == GameKind::File));
        let one = roms.iter().find(|r| r.title == "Game One").expect("one");
        assert_eq!(one.size_bytes, 9);
        assert_eq!(one.rel_path, "Game One.iso");
    }

    #[test]
    fn ignores_unknown_files_and_finds_nested_known_ones() {
        let tmp = Tmp::new("nested");
        write(&tmp.path().join("notes.txt"), b"hello");
        write(&tmp.path().join("cover.zip"), b"PK");
        write(&tmp.path().join("snes/Chrono.sfc"), b"rom");
        write(&tmp.path().join("gba/Advance.gba"), b"rom");
        write(&tmp.path().join("gb/Tetris.gb"), b"rom");
        write(&tmp.path().join("gbc/Zelda.gbc"), b"rom");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 4);
        assert!(roms
            .iter()
            .any(|r| r.system_id == "snes" && r.title == "Chrono"));
        assert!(roms.iter().any(|r| r.system_id == "gba"));
        assert!(roms
            .iter()
            .any(|r| r.system_id == "gb" && r.title == "Tetris"));
        assert!(roms
            .iter()
            .any(|r| r.system_id == "gbc" && r.title == "Zelda"));
    }

    #[test]
    fn psp_folder_claims_iso_cso_pbp_and_iso_elsewhere_stays_xbox360() {
        let tmp = Tmp::new("psp");
        // PSP games live in their own folder (issue #26).
        write(&tmp.path().join("psp/Game One.iso"), b"iso");
        write(&tmp.path().join("psp/Game Two.cso"), b"cso");
        write(&tmp.path().join("psp/Game Three.pbp"), b"pbp");
        write(&tmp.path().join("PSP/Game Four.ISO"), b"iso");
        // Outside the folder: .iso is still Xbox 360, and the
        // PSP-only extensions claim nothing.
        write(&tmp.path().join("Console Game.iso"), b"iso");
        write(&tmp.path().join("Stray.cso"), b"cso");
        write(&tmp.path().join("roms/Stray.pbp"), b"pbp");

        let roms = discover(tmp.path()).expect("scan");
        let by_title = |title: &str| {
            roms.iter()
                .find(|r| r.title == title)
                .unwrap_or_else(|| panic!("{title} must be scanned: {roms:?}"))
                .system_id
                .clone()
        };
        assert_eq!(by_title("Game One"), "psp");
        assert_eq!(by_title("Game Two"), "psp");
        assert_eq!(by_title("Game Three"), "psp");
        assert_eq!(by_title("Game Four"), "psp");
        assert_eq!(by_title("Console Game"), "xbox360");
        assert!(
            !roms.iter().any(|r| r.title.starts_with("Stray")),
            "folder-gated extensions outside psp/ claim nothing: {roms:?}"
        );
        assert_eq!(roms.len(), 5);
        let one = roms.iter().find(|r| r.title == "Game One").expect("one");
        assert_eq!(one.kind, GameKind::File);
        assert_eq!(one.rel_path, "psp/Game One.iso");
    }

    #[test]
    fn retro_hub_state_folder_is_never_scanned_as_games() {
        let tmp = Tmp::new("statefolder");
        write(&tmp.path().join("Real Game.sfc"), b"rom");
        // Save sync stores files under .retro-hub/saves/, including
        // names that carry ROM extensions; none may be indexed.
        write(
            &tmp.path().join(".retro-hub/saves/7/mach-a/v1/Game.sfc"),
            b"save bytes",
        );
        write(
            &tmp.path().join(".retro-hub/saves/7/mach-a/v1/Game.iso"),
            b"save bytes",
        );
        write(
            &tmp.path().join(".retro-hub/online-cache/covers/cover.iso"),
            b"cover bytes",
        );

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].title, "Real Game");
        assert!(!roms[0].rel_path.starts_with(".retro-hub"));
    }

    #[test]
    fn god_folder_is_one_rom_with_summed_size() {
        let tmp = Tmp::new("god");
        write(&tmp.path().join("GOD Game/data0000"), b"12345");
        write(&tmp.path().join("GOD Game/data0001"), b"678");
        write(&tmp.path().join("GOD Game/data0002"), b"9");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 1);
        let rom = &roms[0];
        assert_eq!(rom.system_id, "xbox360");
        assert_eq!(rom.kind, GameKind::Folder);
        assert_eq!(rom.title, "GOD Game");
        assert_eq!(rom.size_bytes, 9);
        assert_eq!(rom.sources.len(), 3);
    }

    #[test]
    fn extracted_folder_with_default_xex_is_one_rom() {
        let tmp = Tmp::new("extracted");
        write(&tmp.path().join("Extracted/default.xex"), b"exe");
        write(&tmp.path().join("Extracted/other.iso"), b"disc");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 1);
        assert_eq!(roms[0].kind, GameKind::Folder);
        assert_eq!(roms[0].size_bytes, 7);
    }

    #[test]
    fn hash_of_small_file_matches_known_sha256() {
        let tmp = Tmp::new("hash");
        write(&tmp.path().join("tiny.iso"), b"abc");

        let roms = discover(tmp.path()).expect("scan");
        // SHA-256 of "abc" (FIPS 180-4 example digest).
        assert_eq!(
            hash_sources(&roms[0].sources).expect("hash"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn per_system_folder_with_multiple_games_is_not_one_rom() {
        // Regression (PR #9): folder markers must come from
        // direct children only, or any ancestor of a game folder (here a
        // per-system folder) becomes one giant game.
        let tmp = Tmp::new("persystem");
        write(&tmp.path().join("xbox360/GameA/default.xex"), b"a");
        write(&tmp.path().join("xbox360/GameB/default.xex"), b"bb");
        write(&tmp.path().join("xbox360/Disc.iso"), b"disc");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 3, "roms: {roms:?}");
        assert!(roms.iter().all(|r| r.rel_path != "xbox360"));
        assert!(roms
            .iter()
            .any(|r| r.title == "GameA" && r.kind == GameKind::Folder));
        assert!(roms
            .iter()
            .any(|r| r.title == "GameB" && r.kind == GameKind::Folder));
        assert!(roms
            .iter()
            .any(|r| r.title == "Disc" && r.kind == GameKind::File));
    }

    #[test]
    fn god_data_subfolder_layout_is_one_rom() {
        // Real GOD layout: <game>.data/Data0000 (capital D).
        let tmp = Tmp::new("goddata");
        write(
            &tmp.path().join("Some Game/Some Game.data/Data0000"),
            b"1234",
        );
        write(&tmp.path().join("Some Game/Some Game.data/Data0001"), b"56");

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 1, "roms: {roms:?}");
        assert_eq!(roms[0].kind, GameKind::Folder);
        assert_eq!(roms[0].title, "Some Game");
        assert_eq!(roms[0].size_bytes, 6);
        assert_eq!(roms[0].sources.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn broken_and_dangling_symlinks_do_not_fail_scan() {
        let tmp = Tmp::new("badsymlink");
        write(&tmp.path().join("snes/Chrono.sfc"), b"rom");
        std::os::unix::fs::symlink(
            tmp.path().join("does-not-exist.iso"),
            tmp.path().join("snes/dangling.iso"),
        )
        .expect("symlink");
        std::os::unix::fs::symlink(
            tmp.path().join("snes/Chrono.sfc"),
            tmp.path().join("Link.sfc"),
        )
        .expect("symlink");

        let roms = discover(tmp.path()).expect("scan must not fail on bad entries");
        assert_eq!(roms.len(), 1, "roms: {roms:?}");
        assert_eq!(roms[0].title, "Chrono");
    }
}
