//! Filesystem discovery for the library scan.
//!
//! Discovery finds candidate games and their sizes; hashing happens in
//! the storage step (`db::apply_scan`) so an unchanged file on a rescan
//! is never re-read. Games are several GB on Xbox 360, so hashing is
//! streamed and skipped above `HASH_LIMIT_BYTES` (see `HashState`).

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use retro_hub_core::GameKind;
use sha2::{Digest, Sha256};

use crate::systems::{system_for_extension, system_for_folder, SystemDef, SYSTEMS};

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
    walk(root, root, systems, &mut out)?;
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn walk(
    root: &Path,
    dir: &Path,
    systems: &[SystemDef],
    out: &mut Vec<DiscoveredRom>,
) -> io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort();

    for path in entries {
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            if let Some(rom) = folder_rom(root, &path, systems)? {
                out.push(rom);
                continue; // A game folder is one rom; do not descend.
            }
            walk(root, &path, systems, out)?;
        } else if metadata.is_file() {
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            let Some(system) = system_for_extension(systems, &ext) else {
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
    Ok(())
}

/// If `dir` directly contains files that mark it as a game folder for
/// some system, return it as one folder rom.
fn folder_rom(root: &Path, dir: &Path, systems: &[SystemDef]) -> io::Result<Option<DiscoveredRom>> {
    let mut names = Vec::new();
    let mut sources = Vec::new();
    let mut size_bytes = 0u64;
    let mut modified_unix = 0i64;
    collect_files(dir, &mut |rel, path, metadata| {
        if let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) {
            names.push(name);
        }
        size_bytes += metadata.len();
        modified_unix = modified_unix.max(modified_unix_of(metadata));
        sources.push((rel, path.to_path_buf()));
    })?;

    let Some(system) = system_for_folder(systems, &names) else {
        return Ok(None);
    };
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

fn collect_files<F>(dir: &Path, f: &mut F) -> io::Result<()>
where
    F: FnMut(String, &Path, &fs::Metadata),
{
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort();
    for path in entries {
        let metadata = fs::metadata(&path)?;
        if metadata.is_dir() {
            collect_files(&path, f)?;
        } else if metadata.is_file() {
            let rel = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            f(rel, &path, &metadata);
        }
    }
    Ok(())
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

/// SHA-256 of a rom's sources, streamed in 64 KiB chunks (never loads a
/// multi-GB image into memory). For folders the files are hashed in
/// sorted-path order, concatenated; this is the definition the
/// download manifest in issue #3 must reproduce.
pub fn hash_rom(rom: &DiscoveredRom) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    for path in &rom.sources {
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

        let roms = discover(tmp.path()).expect("scan");
        assert_eq!(roms.len(), 2);
        assert!(roms
            .iter()
            .any(|r| r.system_id == "snes" && r.title == "Chrono"));
        assert!(roms.iter().any(|r| r.system_id == "gba"));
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
            hash_rom(&roms[0]).expect("hash"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
