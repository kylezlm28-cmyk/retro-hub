//! Launching the emulator. Xenia Canary is installed by hand for
//! now (auto-install is issue #5); its path is a setting, and the
//! game path is passed as its first argument.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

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

/// Spawn the emulator and hand back its handle so the caller can
/// keep it registered (see `RunningGames`): a game whose emulator
/// is still running must not be evicted from the cache (#13).
pub fn launch(exe: &Path, target: &Path) -> Result<Child, String> {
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
        .map_err(|e| format!("cannot start Xenia: {e}"))
}

/// Drop the entries `is_exited` reports as exited.
fn prune_exited<T>(entries: &mut Vec<T>, mut is_exited: impl FnMut(&mut T) -> bool) {
    let mut kept = Vec::with_capacity(entries.len());
    for mut entry in entries.drain(..) {
        if !is_exited(&mut entry) {
            kept.push(entry);
        }
    }
    *entries = kept;
}

/// Game ids in order, first occurrence only (a game can be
/// launched again while an earlier emulator still runs).
fn unique_ids<T>(entries: &[T], game_id: impl Fn(&T) -> i64) -> Vec<i64> {
    let mut ids: Vec<i64> = Vec::new();
    for entry in entries {
        let id = game_id(entry);
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Emulator processes this client has spawned and not yet seen
/// exit, keyed by game. Dropping a `Child` does not stop the
/// process, so handles must be kept to know what is still running.
#[derive(Default)]
pub struct RunningGames(Vec<(i64, Child)>);

impl RunningGames {
    fn prune_exited(&mut self) {
        prune_exited(&mut self.0, |(_, child)| match child.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => false,
            // Unknown: keep protecting the game rather than risk
            // evicting files a live emulator still has open.
            Err(e) => {
                eprintln!("launch: cannot poll emulator process: {e}");
                false
            }
        });
    }

    fn register(&mut self, game_id: i64, child: Child) {
        self.prune_exited();
        self.0.push((game_id, child));
    }

    /// Still-running game ids, pruning the ones that already exited.
    fn protected_ids(&mut self) -> Vec<i64> {
        self.prune_exited();
        unique_ids(&self.0, |(id, _)| *id)
    }
}

static RUNNING_GAMES: Mutex<RunningGames> = Mutex::new(RunningGames(Vec::new()));

fn running_games() -> std::sync::MutexGuard<'static, RunningGames> {
    RUNNING_GAMES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Remember a spawned emulator so cache eviction protects its game
/// until the process exits (#13).
pub fn register_running(game_id: i64, child: Child) {
    running_games().register(game_id, child);
}

/// Game ids whose emulator is still running (exited ones are
/// pruned). Pass these to the eviction planner as protected.
pub fn running_game_ids() -> Vec<i64> {
    running_games().protected_ids()
}

/// The full protected set for an eviction around a Play (#13/#61):
/// every still-running game, plus the game being played now (its
/// emulator has not launched yet, so it is not in the registry).
pub fn protected_game_ids(current_game_id: i64) -> Vec<i64> {
    protected_with_running(current_game_id, running_game_ids())
}

fn protected_with_running(current_game_id: i64, mut running: Vec<i64>) -> Vec<i64> {
    if !running.contains(&current_game_id) {
        running.push(current_game_id);
    }
    running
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
    fn prune_exited_drops_exited_and_unique_ids_dedupes() {
        // Fake entries (game id, exited?): the second element stands
        // in for a Child that try_wait reports as exited (#13).
        let mut entries: Vec<(i64, bool)> = vec![(1, false), (2, true), (1, false), (3, true)];
        prune_exited(&mut entries, |(_, exited)| *exited);
        assert_eq!(entries, vec![(1, false), (1, false)]);
        // Relaunching a still-running game must not duplicate it in
        // the protected set.
        assert_eq!(unique_ids(&entries, |(id, _)| *id), vec![1]);
        assert_eq!(
            unique_ids::<(i64, bool)>(&[], |(id, _)| *id),
            Vec::<i64>::new()
        );
    }

    #[test]
    fn protected_set_is_running_games_plus_current_once() {
        // #61 Low2: Play's eviction protection is exactly the pure
        // helper's output — running games keep their order and the
        // current game is appended only when not already running.
        assert_eq!(protected_with_running(4, vec![1, 2]), vec![1, 2, 4]);
        assert_eq!(protected_with_running(2, vec![1, 2]), vec![1, 2]);
        assert_eq!(protected_with_running(9, Vec::new()), vec![9]);
    }

    #[cfg(windows)]
    fn spawn_exited() -> Child {
        Command::new("cmd")
            .args(["/C", "exit", "0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn exited helper")
    }

    #[cfg(not(windows))]
    fn spawn_exited() -> Child {
        Command::new("true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn exited helper")
    }

    #[cfg(windows)]
    fn spawn_sleeper() -> Child {
        // ping sleeps ~1s per count on Windows with no output delay.
        Command::new("ping")
            .args(["-n", "31", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleeper helper")
    }

    #[cfg(not(windows))]
    fn spawn_sleeper() -> Child {
        Command::new("sleep")
            .arg("30")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn sleeper helper")
    }

    #[test]
    fn real_processes_prune_exited_and_keep_running_protected() {
        // #61 Low1: exercises the real try_wait mapping in
        // RunningGames::prune_exited (the fake-entry test above
        // cannot catch Ok(Some)/Ok(None) being swapped).
        let mut games = RunningGames::default();
        games.register(11, spawn_exited());
        games.register(22, spawn_sleeper());
        // The exited helper may take a moment to actually exit;
        // poll the prune path (bounded) until only game 22 remains.
        let mut protected = Vec::new();
        for _ in 0..100 {
            protected = games.protected_ids();
            if protected == vec![22] {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // Clean up the sleeper whatever the assert outcome.
        for (_, child) in &mut games.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(
            protected,
            vec![22],
            "exited game 11 pruned, still-running game 22 protected"
        );
    }

    #[test]
    fn empty_manifest_is_an_error_not_a_panic() {
        // Regression (PR #12 review): a folder game whose files are
        // all symlinks yields an empty manifest after the server fix.
        let err = pick_launch_target(&manifest(&[]), &[]).expect_err("empty must error");
        assert_eq!(err, "game has no files");
    }
}
