//! Launching the emulator. Xenia Canary is installed by hand for
//! now (auto-install is issue #5); its path is a setting, and the
//! game path is passed as its first argument.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use retro_hub_core::GameManifest;

/// Which downloaded file to hand to the emulator: an extracted
/// folder's `default.xex` when present, else the first disc image
/// (`.iso`/`.xex`), else the first file. Unverified against a real
/// Xenia install; this is the documented CLI shape `xenia.exe <game>`.
pub fn pick_launch_target<'a>(
    manifest: &GameManifest,
    paths: &'a [PathBuf],
) -> Result<&'a PathBuf, String> {
    if manifest.files.is_empty() || paths.is_empty() {
        return Err("game has no files".to_string());
    }
    let pairs: Vec<(&str, &PathBuf)> = manifest
        .files
        .iter()
        .map(|f| f.name.as_str())
        .zip(paths.iter())
        .collect();
    let base = |name: &str| {
        name.rsplit(['/', '\\'])
            .next()
            .unwrap_or(name)
            .to_lowercase()
    };
    if let Some((_, path)) = pairs.iter().find(|(n, _)| base(n) == "default.xex") {
        return Ok(path);
    }
    if let Some((_, path)) = pairs.iter().find(|(n, _)| {
        let b = base(n);
        b.ends_with(".iso") || b.ends_with(".xex")
    }) {
        return Ok(path);
    }
    Ok(&paths[0])
}

pub fn launch(exe: &Path, target: &Path) -> Result<(), String> {
    if exe.as_os_str().is_empty() {
        return Err("Xenia path is not set (Settings: Xenia executable)".to_string());
    }
    if !exe.is_file() {
        return Err(format!(
            "Xenia executable not found at {} (Settings: Xenia executable)",
            exe.display()
        ));
    }
    let mut command = Command::new(exe);
    command.arg(target);
    // Run from the emulator's own folder so it finds its beside-the-exe
    // config (xenia.config.toml) and relative assets.
    if let Some(parent) = exe.parent() {
        if !parent.as_os_str().is_empty() {
            command.current_dir(parent);
        }
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start Xenia: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use retro_hub_core::{Game, GameKind, HashState, ManifestFile};

    fn manifest(names: &[&str]) -> GameManifest {
        GameManifest {
            game: Game {
                id: 1,
                system_id: "xbox360".to_string(),
                title: "G".to_string(),
                rel_path: "g".to_string(),
                kind: GameKind::Folder,
                size_bytes: 0,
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
            },
            files: names
                .iter()
                .map(|n| ManifestFile {
                    name: n.to_string(),
                    size_bytes: 1,
                })
                .collect(),
        }
    }

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names
            .iter()
            .map(|n| PathBuf::from(format!("/cache/1/{n}")))
            .collect()
    }

    #[test]
    fn launch_target_prefers_default_xex_then_iso() {
        let names = ["Game/readme.txt", "Game/default.xex", "Game/data0000"];
        assert!(pick_launch_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("default.xex"));

        let names = ["data0000", "disc.iso"];
        assert!(pick_launch_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("disc.iso"));

        let names = ["only.bin"];
        assert!(pick_launch_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("only.bin"));
    }

    #[test]
    fn empty_manifest_is_an_error_not_a_panic() {
        // Regression (PR #12 review): a folder game whose files are
        // all symlinks yields an empty manifest after the server fix.
        let err = pick_launch_target(&manifest(&[]), &[]).expect_err("empty must error");
        assert_eq!(err, "game has no files");
    }
}
