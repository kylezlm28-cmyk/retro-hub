//! Launching the emulator with a client-owned profile (issue #27):
//! Xbox 360 goes to Xenia Canary, PSP to the client-managed PPSSPP
//! (issue #26), the other configured systems to RetroArch when it
//! is already installed. Play should show only
//! the game: fullscreen, no emulator menu/settings chrome, the pad
//! working out of the box, and a clear way back on the pad.
//!
//! Profiles are small text files the client writes and rewrites
//! under its own emulators folder (`profiles/`) and hands over via
//! `--config` (Xenia) / `--appendconfig` (RetroArch). Nothing the
//! user already has — a manual Xenia install, their `retroarch.cfg`
//! — is read for writing or modified.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use retro_hub_core::GameManifest;

/// Profile file names inside the client's `profiles/` folder.
pub const XENIA_PROFILE_FILE: &str = "xenia.config.toml";
pub const RETROARCH_PROFILE_FILE: &str = "retroarch.cfg";
/// RetroArch executable file name on this platform (#155).
#[cfg(windows)]
pub const RETROARCH_EXE: &str = "retroarch.exe";
#[cfg(not(windows))]
pub const RETROARCH_EXE: &str = "retroarch";

/// Xenia Canary profile template. Only settings with documented
/// effect are pinned: fullscreen (the `fullscreen` cvar lives in
/// the Display group and is also passed as `--fullscreen=true`).
const XENIA_PROFILE: &str = "\
# Written by Retro Hub (issue #27) and rewritten on every launch; do not edit.
[Display]
fullscreen = true
";

/// RetroArch appended profile. The user's own retroarch.cfg stays
/// the base config; these keys only layer on top for our launches:
/// fullscreen, never save back over their config, autoconfigure
/// pads, no menu toggle from the pad, and Start+Select quits
/// RetroArch cleanly (`input_quit_gamepad_combo` 4).
/// `write_retroarch_profile` may append the save directories (see
/// there): only when the user's own retroarch.cfg sets neither
/// the directory nor save-in-content for that kind do saves/states
/// pin to `<retroarch dir>/saves|states`, the folders the sync
/// code reads. A user-chosen folder (or saves beside the ROM) is
/// never overridden, so existing progress stays where the game
/// already finds it; removal/eviction still refuse any cache
/// folder holding save files.
const RETROARCH_PROFILE: &str = "\
# Written by Retro Hub (issue #27) and rewritten on every launch; do not edit.
video_fullscreen = \"true\"
video_windowed_fullscreen = \"true\"
config_save_on_exit = \"false\"
input_autodetect_enable = \"true\"
input_menu_toggle_gamepad_combo = \"0\"
input_quit_gamepad_combo = \"4\"
input_exit_emulator = \"escape\"
";

/// XInput button bits for the pad way back to Retro Hub. The
/// pad watcher that polls them is Windows-only, so outside
/// Windows they are only exercised by the unit tests (#155).
#[cfg_attr(not(windows), allow(dead_code))]
pub const XINPUT_GAMEPAD_BACK: u16 = 0x0002;
#[cfg_attr(not(windows), allow(dead_code))]
pub const XINPUT_GAMEPAD_START: u16 = 0x0010;
/// Both buttons together mean "player wants out"; they must stay
/// held this long so a stray press in a menu does not quit.
#[cfg_attr(not(windows), allow(dead_code))]
pub const PAD_EXIT_BUTTONS: u16 = XINPUT_GAMEPAD_BACK | XINPUT_GAMEPAD_START;
#[cfg_attr(not(windows), allow(dead_code))]
pub const PAD_EXIT_HOLD: Duration = Duration::from_millis(1200);
#[cfg_attr(not(windows), allow(dead_code))]
const PAD_POLL_INTERVAL: Duration = Duration::from_millis(100);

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

/// Which downloaded file to hand to PPSSPP (issue #26): the first
/// PSP image (`.iso`/`.cso`/`.pbp`). A manifest with none is an
/// error, never an arbitrary file: handing PPSSPP a readme (or a
/// stray data file from an odd manifest) would fail inside the
/// emulator with a confusing message instead of here, plainly.
pub fn pick_psp_target<'a>(
    manifest: &GameManifest,
    paths: &'a [PathBuf],
) -> Result<&'a PathBuf, String> {
    if manifest.files.is_empty() || paths.is_empty() {
        return Err("game has no files".to_string());
    }
    let is_psp_image = |name: &str| {
        let base = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(name)
            .to_lowercase();
        base.ends_with(".iso") || base.ends_with(".cso") || base.ends_with(".pbp")
    };
    if let Some((_, path)) = manifest
        .files
        .iter()
        .map(|f| f.name.as_str())
        .zip(paths.iter())
        .find(|(n, _)| is_psp_image(n))
    {
        return Ok(path);
    }
    Err("game has no PSP image (.iso/.cso/.pbp) to launch".to_string())
}

/// Write one client profile file, creating its folder first. The
/// file is rewritten from the shipped template on every launch,
/// so edits Xenia/RetroArch make to it while running never stick.
fn write_profile(dir: &Path, file_name: &str, text: &str) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| {
        format!(
            "cannot create emulator profile folder {}: {e}",
            dir.display()
        )
    })?;
    let path = dir.join(file_name);
    std::fs::write(&path, text)
        .map_err(|e| format!("cannot write emulator profile {}: {e}", path.display()))?;
    Ok(path)
}

pub fn write_xenia_profile(dir: &Path) -> Result<PathBuf, String> {
    write_profile(dir, XENIA_PROFILE_FILE, XENIA_PROFILE)
}

/// What the user's own retroarch.cfg says about save locations:
/// a set directory or a save-in-content flag, per kind. Read only
/// for these four keys; the file itself is never modified.
#[derive(Debug, Default, PartialEq, Eq)]
struct UserSaveSettings {
    savefile_directory_set: bool,
    savestate_directory_set: bool,
    save_in_content: bool,
    savestate_in_content: bool,
}

fn cfg_truthy(value: &str) -> bool {
    matches!(
        value.trim().trim_matches('"').to_ascii_lowercase().as_str(),
        "true" | "1" | "yes"
    )
}

/// Parse just the save-location keys out of a retroarch.cfg text.
/// Keys are case-insensitive, values may be quoted or bare, `#`
/// lines are comments, and a later line wins over an earlier one
/// (as RetroArch's own parser does). An empty directory value
/// counts as unset: RetroArch then uses its default folder, which
/// is exactly where we would pin anyway.
fn parse_user_save_settings(text: &str) -> UserSaveSettings {
    let mut out = UserSaveSettings::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"').trim();
        match key.as_str() {
            "savefile_directory" | "save_file_directory" => {
                out.savefile_directory_set = !value.is_empty();
            }
            "savestate_directory" | "savestate_file_directory" => {
                out.savestate_directory_set = !value.is_empty();
            }
            "savefiles_in_content_dir" => out.save_in_content = cfg_truthy(value),
            "savestates_in_content_dir" => out.savestate_in_content = cfg_truthy(value),
            _ => {}
        }
    }
    out
}

/// Write the RetroArch appended profile. The save directories pin
/// to `<retroarch_dir>/saves|states` (the folders save sync reads
/// and writes, `saves::candidate_files`) only for a kind the
/// user's own retroarch.cfg does not already place: no directory
/// key and no save-in-content flag. Pinning over a custom folder
/// or content-directory saves would start the game with none of
/// the player's existing progress, so those users keep their own
/// setting untouched. Nothing existing is moved or deleted, and
/// saves a per-core/per-game override writes into the content
/// (cache) folder stay protected by the removal/eviction refusal
/// (`cache::folder_has_save_files`).
pub fn write_retroarch_profile(dir: &Path, retroarch_dir: &Path) -> Result<PathBuf, String> {
    let user_cfg = std::fs::read_to_string(retroarch_dir.join(RETROARCH_PROFILE_FILE)).ok();
    let user = user_cfg
        .as_deref()
        .map(parse_user_save_settings)
        .unwrap_or_default();
    let cfg_path = |p: &Path| p.display().to_string().replace('\\', "/").replace('"', "");
    let mut text = RETROARCH_PROFILE.to_string();
    if !user.savefile_directory_set && !user.save_in_content {
        text.push_str(&format!(
            "savefile_directory = \"{}\"\n",
            cfg_path(&retroarch_dir.join("saves"))
        ));
    }
    if !user.savestate_directory_set && !user.savestate_in_content {
        text.push_str(&format!(
            "savestate_directory = \"{}\"\n",
            cfg_path(&retroarch_dir.join("states"))
        ));
    }
    write_profile(dir, RETROARCH_PROFILE_FILE, &text)
}

/// Xenia arguments: game first, then our profile and fullscreen
/// cvar overrides (the documented frontend shape).
pub fn xenia_args(target: &Path, profile: &Path) -> Vec<String> {
    vec![
        target.display().to_string(),
        "--config".to_string(),
        profile.display().to_string(),
        "--fullscreen=true".to_string(),
    ]
}

/// RetroArch core library file for a system, as installed under
/// `<retroarch dir>/cores/`. `None` = no RetroArch wiring (yet).
/// Core libraries are `.dll` builds on Windows and `.so` builds
/// everywhere else (#155); the stems are the pinned core names.
#[cfg(windows)]
pub fn retroarch_core_for_system(system_id: &str) -> Option<&'static str> {
    match system_id {
        "snes" => Some("snes9x_libretro.dll"),
        // mGBA covers the whole Game Boy family (issue #119):
        // one already-installed core, no new download source.
        "gba" | "gb" | "gbc" => Some("mgba_libretro.dll"),
        // melonDS from the same pinned cores bundle (issue #26);
        // its BIOS/firmware files are optional in the core info,
        // so none are bundled or fetched.
        "nds" => Some("melonds_libretro.dll"),
        _ => None,
    }
}

/// Non-Windows twin of `retroarch_core_for_system` (#155): the
/// same cores as `.so` libraries, as a distro RetroArch install
/// (or a downloaded Linux cores bundle) lays them out.
#[cfg(not(windows))]
pub fn retroarch_core_for_system(system_id: &str) -> Option<&'static str> {
    match system_id {
        "snes" => Some("snes9x_libretro.so"),
        "gba" | "gb" | "gbc" => Some("mgba_libretro.so"),
        "nds" => Some("melonds_libretro.so"),
        _ => None,
    }
}

pub fn retroarch_core_path(exe: &Path, core_file: &str) -> PathBuf {
    let dir = exe.parent().unwrap_or_else(|| Path::new("."));
    dir.join("cores").join(core_file)
}

/// RetroArch arguments: this core, our appended profile,
/// fullscreen, content last so the game loads directly.
pub fn retroarch_args(core: &Path, target: &Path, profile: &Path) -> Vec<String> {
    vec![
        "-L".to_string(),
        core.display().to_string(),
        "--appendconfig".to_string(),
        profile.display().to_string(),
        "--fullscreen".to_string(),
        target.display().to_string(),
    ]
}

/// Where an already-installed RetroArch may live, in preference
/// order: our managed emulators folder, then the standard
/// per-machine install locations. Nothing is downloaded.
pub fn retroarch_candidates(emulators_root: &Path) -> Vec<PathBuf> {
    let mut candidates = vec![
        emulators_root.join("retroarch").join(RETROARCH_EXE),
        emulators_root.join(RETROARCH_EXE),
    ];
    #[cfg(windows)]
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(var) {
            if !base.trim().is_empty() {
                candidates.push(Path::new(&base).join("RetroArch").join(RETROARCH_EXE));
            }
        }
    }
    // Linux (#155): a distro or user install found through PATH
    // (usually `/usr/bin` or `~/.local/bin`), then the usual
    // per-user bin folder as a fallback when PATH is minimal
    // (e.g. launched from a desktop file with a trimmed PATH).
    #[cfg(not(windows))]
    {
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                candidates.push(dir.join(RETROARCH_EXE));
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                candidates.push(
                    Path::new(&home)
                        .join(".local")
                        .join("bin")
                        .join(RETROARCH_EXE),
                );
            }
        }
    }
    candidates
}

/// First executable named `name` found in the `PATH` folders, as
/// an absolute path. Used on Linux to launch a system-installed
/// emulator (PPSSPP, #155) the same way a terminal would.
/// Windows-only builds never call it (managed installs there).
#[cfg(not(windows))]
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

pub fn find_retroarch(emulators_root: &Path) -> Option<PathBuf> {
    retroarch_candidates(emulators_root)
        .into_iter()
        .find(|path| path.is_file())
}

fn spawn_emulator(exe: &Path, args: &[String], what: &str) -> Result<Child, String> {
    if exe.as_os_str().is_empty() {
        return Err(format!("{what} path is not set"));
    }
    if !exe.is_file() {
        return Err(format!("{what} executable not found at {}", exe.display()));
    }
    let mut command = Command::new(exe);
    command.args(args);
    // Run from the emulator's own folder so it finds its
    // beside-the-exe assets (and, for a manually pointed Xenia,
    // behaves exactly as a manual launch would).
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
        .map_err(|e| format!("cannot start {what}: {e}"))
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

/// Whether the emulator process with this pid is still registered
/// as running (exited entries are pruned). The pad watcher uses
/// it to notice the emulator closing on its own (#27, #13).
pub fn is_process_running(pid: u32) -> bool {
    let mut games = running_games();
    games.prune_exited();
    games.0.iter().any(|(_, child)| child.id() == pid)
}

/// Launch Xenia in fullscreen with our profile. The child handle
/// goes back to the caller for `spawn_pad_exit_watcher`.
pub fn launch_xenia(exe: &Path, target: &Path, profile: &Path) -> Result<Child, String> {
    spawn_emulator(exe, &xenia_args(target, profile), "Xenia")
}

/// PPSSPP arguments: the game, then fullscreen. There is no
/// profile file to hand over: the pinned build runs in portable
/// mode (no `installed.txt` ships), so its config and saves live
/// in the `memstick` folder inside our managed folder — that
/// folder IS the client-managed profile (`ppsspp.rs`). The
/// `--fullscreen` flag is not saved back by PPSSPP
/// (`DoNotSaveSetting` in its command-line parser), so nothing
/// the player changes in PPSSPP's menus leaks into later Plays
/// through this flag; their own settings still persist in the
/// managed memstick, exactly as a portable install behaves.
pub fn ppsspp_args(target: &Path) -> Vec<String> {
    vec![target.display().to_string(), "--fullscreen".to_string()]
}

/// Launch the managed PPSSPP in fullscreen. The child handle
/// goes back to the caller for `spawn_pad_exit_watcher` (the
/// Back+Start way back, as with Xenia; PPSSPP's own pause menu
/// is Esc/click for mouse users).
pub fn launch_ppsspp(exe: &Path, target: &Path) -> Result<Child, String> {
    spawn_emulator(exe, &ppsspp_args(target), "PPSSPP")
}

/// Launch RetroArch for one system with its core and our appended
/// profile. Fails plainly (for the Retro Hub UI to show) when the
/// system has no core mapping or the core is not installed.
pub fn launch_retroarch(
    exe: &Path,
    system_id: &str,
    target: &Path,
    profile: &Path,
) -> Result<Child, String> {
    let Some(core_file) = retroarch_core_for_system(system_id) else {
        return Err(format!(
            "no emulator is configured for system {system_id} yet"
        ));
    };
    let core = retroarch_core_path(exe, core_file);
    if !core.is_file() {
        return Err(format!(
            "RetroArch core {core_file} is not installed next to RetroArch ({}); \
             install the core to play this system",
            core.display()
        ));
    }
    // The caller registers the child as running (#13). RetroArch
    // owns the pad way back (Start+Select quit combo in our
    // profile), so no pad watcher is needed for this path.
    spawn_emulator(exe, &retroarch_args(&core, target, profile), "RetroArch")
}

/// Next "combo held since" stamp: the first moment the combo was
/// seen held, or `None` as soon as it is released. (Only the
/// Windows watcher calls these in production; tests do everywhere.)
#[allow(dead_code)]
fn combo_held_since(prev: Option<Instant>, now: Instant, held: bool) -> Option<Instant> {
    if held {
        Some(prev.unwrap_or(now))
    } else {
        None
    }
}

#[allow(dead_code)]
fn combo_completed(since: Option<Instant>, now: Instant) -> bool {
    since.is_some_and(|t| now.duration_since(t) >= PAD_EXIT_HOLD)
}

/// Xenia has no pad-quit hotkey of its own, so the client watches
/// the pad: hold Back+Start to close Xenia cleanly and land back
/// in Retro Hub. The `Child` itself stays in the running-games
/// registry (#13), so the watcher tracks the emulator by pid and
/// stops as soon as the registry prunes it. On non-Windows there
/// is no watcher.
pub fn spawn_pad_exit_watcher(pid: u32) {
    #[cfg(windows)]
    pad_watch::spawn(pid);
    #[cfg(not(windows))]
    {
        let _ = pid;
    }
}

#[cfg(windows)]
mod pad_watch {
    use super::*;

    // Minimal XInput surface, declared by hand so the client gains
    // no new dependency for one polled button combo.
    #[repr(C)]
    #[allow(dead_code)]
    struct XInputGamepad {
        w_buttons: u16,
        b_left_trigger: u8,
        b_right_trigger: u8,
        s_thumb_lx: i16,
        s_thumb_ly: i16,
        s_thumb_rx: i16,
        s_thumb_ry: i16,
    }

    #[repr(C)]
    #[allow(dead_code)]
    struct XInputState {
        dw_packet_number: u32,
        gamepad: XInputGamepad,
    }

    #[link(name = "xinput")]
    extern "system" {
        fn XInputGetState(user_index: u32, state: *mut XInputState) -> u32;
    }

    const ERROR_SUCCESS: u32 = 0;
    const MAX_USERS: u32 = 4;

    fn pad_exit_combo_held() -> bool {
        let mut state = XInputState {
            dw_packet_number: 0,
            gamepad: XInputGamepad {
                w_buttons: 0,
                b_left_trigger: 0,
                b_right_trigger: 0,
                s_thumb_lx: 0,
                s_thumb_ly: 0,
                s_thumb_rx: 0,
                s_thumb_ry: 0,
            },
        };
        (0..MAX_USERS).any(|user| {
            // SAFETY: `state` is a valid, aligned out-pointer for
            // the call's duration; XInputGetState writes one
            // XINPUT_STATE worth of bytes into it.
            let connected = unsafe { XInputGetState(user, &mut state) } == ERROR_SUCCESS;
            connected && state.gamepad.w_buttons & PAD_EXIT_BUTTONS == PAD_EXIT_BUTTONS
        })
    }

    /// Ask the emulator window to close the way Alt+F4 would
    /// (`taskkill` without `/F` sends WM_CLOSE; `/F` would be the
    /// hard kill we only use as a timeout fallback).
    fn request_close(pid: u32, force: bool) {
        let mut args = vec!["/PID".to_string(), pid.to_string()];
        if force {
            args.push("/F".to_string());
        }
        let _ = Command::new("taskkill")
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    pub fn spawn(pid: u32) {
        std::thread::spawn(move || {
            let mut held_since: Option<Instant> = None;
            loop {
                if !is_process_running(pid) {
                    return;
                }
                let now = Instant::now();
                held_since = combo_held_since(held_since, now, pad_exit_combo_held());
                if combo_completed(held_since, now) {
                    break;
                }
                std::thread::sleep(PAD_POLL_INTERVAL);
            }
            request_close(pid, false);
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if !is_process_running(pid) {
                    return;
                }
                if Instant::now() >= deadline {
                    request_close(pid, true);
                    return;
                }
                std::thread::sleep(PAD_POLL_INTERVAL);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use retro_hub_core::{Game, GameKind, HashState, ManifestFile};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("retro-hub-launch-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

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
                cover_version: None,
                art_version: None,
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

    #[test]
    fn xenia_profile_is_fullscreen_and_args_put_game_first() {
        assert!(
            XENIA_PROFILE.contains("[Display]"),
            "profile: {XENIA_PROFILE}"
        );
        assert!(
            XENIA_PROFILE.contains("fullscreen = true"),
            "profile: {XENIA_PROFILE}"
        );
        let args = xenia_args(
            Path::new("C:/cache/1/Game.iso"),
            Path::new("C:/profiles/xenia.config.toml"),
        );
        assert_eq!(
            args,
            vec![
                "C:/cache/1/Game.iso",
                "--config",
                "C:/profiles/xenia.config.toml",
                "--fullscreen=true",
            ]
        );
    }

    #[test]
    fn psp_target_prefers_psp_images_and_args_put_game_first() {
        let names = ["readme.txt", "Game.cso"];
        assert!(pick_psp_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("Game.cso"));

        let names = ["Game.pbp"];
        assert!(pick_psp_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("Game.pbp"));

        let names = ["GAME.ISO", "other.txt"];
        assert!(pick_psp_target(&manifest(&names), &paths(&names))
            .expect("target")
            .ends_with("GAME.ISO"));

        // No PSP image in the manifest is an error, never an
        // arbitrary file handed to PPSSPP (reviewer probe).
        let names = ["only.bin"];
        let err = pick_psp_target(&manifest(&names), &paths(&names))
            .expect_err("no PSP image must error");
        assert!(err.contains("no PSP image"), "{err}");
        let names = ["readme.txt"];
        assert!(pick_psp_target(&manifest(&names), &paths(&names)).is_err());

        let err = pick_psp_target(&manifest(&[]), &[]).expect_err("empty must error");
        assert_eq!(err, "game has no files");

        // Game first, then the fullscreen flag; no profile file is
        // handed over (the managed memstick is the profile).
        let args = ppsspp_args(Path::new("C:/cache/1/Game.iso"));
        assert_eq!(args, vec!["C:/cache/1/Game.iso", "--fullscreen"]);
    }

    #[test]
    fn profiles_are_written_under_the_client_folder_and_rewritten() {
        let dir = tmpdir("profiles");
        let profile_dir = dir.join("profiles");
        let xenia = write_xenia_profile(&profile_dir).expect("xenia profile");
        assert_eq!(xenia, profile_dir.join(XENIA_PROFILE_FILE));
        assert!(std::fs::read_to_string(&xenia)
            .expect("read")
            .contains("fullscreen = true"));
        // A stale/hand-edited profile is rewritten from the template.
        std::fs::write(&xenia, "fullscreen = false").expect("stale");
        write_xenia_profile(&profile_dir).expect("rewrite");
        assert!(std::fs::read_to_string(&xenia)
            .expect("read")
            .contains("fullscreen = true"));

        let ra_dir = dir.join("RetroArch");
        let retroarch = write_retroarch_profile(&profile_dir, &ra_dir).expect("retroarch profile");
        let text = std::fs::read_to_string(&retroarch).expect("read");
        assert!(text.contains("video_fullscreen = \"true\""), "{text}");
        // Saves/states pin to the folders save sync reads, with
        // forward slashes for the config parser (#79 slice 6).
        let slashes = |p: &Path| p.display().to_string().replace('\\', "/");
        assert!(
            text.contains(&format!(
                "savefile_directory = \"{}\"",
                slashes(&ra_dir.join("saves"))
            )),
            "savefile_directory pinned: {text}"
        );
        assert!(
            text.contains(&format!(
                "savestate_directory = \"{}\"",
                slashes(&ra_dir.join("states"))
            )),
            "savestate_directory pinned: {text}"
        );
        assert!(
            text.contains("config_save_on_exit = \"false\""),
            "user config must never be overwritten: {text}"
        );
        assert!(text.contains("input_quit_gamepad_combo = \"4\""), "{text}");
        assert!(
            text.contains("input_menu_toggle_gamepad_combo = \"0\""),
            "{text}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// #79 slice 6 review (MEDIUM): pinning must never hide a
    /// user's existing progress. Default (no user cfg): both
    /// kinds pin. Custom directories: only the kinds the user did
    /// not set pin. Save-in-content flags: that kind never pins.
    #[test]
    fn retroarch_profile_pins_save_dirs_only_when_user_did_not_choose() {
        let dir = tmpdir("ra-save-pins");
        let profile_dir = dir.join("profiles");
        let ra_dir = dir.join("RetroArch");
        std::fs::create_dir_all(&ra_dir).expect("ra dir");
        let slashes = |p: &Path| p.display().to_string().replace('\\', "/");
        let read_profile = |ra: &Path| {
            std::fs::read_to_string(write_retroarch_profile(&profile_dir, ra).expect("profile"))
                .expect("read")
        };

        // Default: no retroarch.cfg at all -> both pin.
        let text = read_profile(&ra_dir);
        assert!(
            text.contains(&format!(
                "savefile_directory = \"{}\"",
                slashes(&ra_dir.join("saves"))
            )),
            "default saves pin: {text}"
        );
        assert!(
            text.contains(&format!(
                "savestate_directory = \"{}\"",
                slashes(&ra_dir.join("states"))
            )),
            "default states pin: {text}"
        );

        // Custom savefile dir only: saves keep the user's folder,
        // states still pin to the sync folder.
        std::fs::write(
            ra_dir.join(RETROARCH_PROFILE_FILE),
            "savefile_directory = \"D:/My Saves\"\n",
        )
        .expect("user cfg");
        let text = read_profile(&ra_dir);
        assert!(
            !text.contains("savefile_directory"),
            "custom savefile dir not overridden: {text}"
        );
        assert!(
            text.contains("savestate_directory"),
            "unset states still pin: {text}"
        );

        // Custom directories for both kinds: neither pins.
        std::fs::write(
            ra_dir.join(RETROARCH_PROFILE_FILE),
            "savefile_directory = \"D:/My Saves\"\nsavestate_directory = \"D:/My States\"\n",
        )
        .expect("user cfg");
        let text = read_profile(&ra_dir);
        assert!(
            !text.contains("savefile_directory") && !text.contains("savestate_directory"),
            "both custom dirs respected: {text}"
        );
        // The user's own file is read-only for us.
        assert_eq!(
            std::fs::read_to_string(ra_dir.join(RETROARCH_PROFILE_FILE)).expect("user cfg"),
            "savefile_directory = \"D:/My Saves\"\nsavestate_directory = \"D:/My States\"\n"
        );

        // Save-in-content for both kinds: neither pins, so the
        // beside-the-ROM saves the game already finds stay found.
        std::fs::write(
            ra_dir.join(RETROARCH_PROFILE_FILE),
            "savefiles_in_content_dir = \"true\"\nsavestates_in_content_dir = \"true\"\n",
        )
        .expect("user cfg");
        let text = read_profile(&ra_dir);
        assert!(
            !text.contains("savefile_directory") && !text.contains("savestate_directory"),
            "save-in-content never pinned over: {text}"
        );

        // Save-in-content for saves only: states still pin.
        std::fs::write(
            ra_dir.join(RETROARCH_PROFILE_FILE),
            "savefiles_in_content_dir = true\nsavestates_in_content_dir = \"false\"\n",
        )
        .expect("user cfg");
        let text = read_profile(&ra_dir);
        assert!(
            !text.contains("savefile_directory"),
            "saves in content: {text}"
        );
        assert!(
            text.contains("savestate_directory"),
            "states not in content pin: {text}"
        );

        // Parser edges: comments, bare values, later line wins,
        // empty directory counts as unset.
        let parsed = parse_user_save_settings(
            "# savefile_directory = \"D:/Ignored\"\nSAVEFILE_DIRECTORY = \"\"\nsavefile_directory = D:/Saves\nsavestates_in_content_dir = \"1\"\n",
        );
        assert!(
            parsed.savefile_directory_set,
            "later bare value wins: {parsed:?}"
        );
        assert!(parsed.savestate_in_content, "1 is truthy: {parsed:?}");
        assert_eq!(
            parse_user_save_settings(
                "savefile_directory = \"D:/Saves\"\nsavefile_directory = \"\"\n"
            ),
            UserSaveSettings::default(),
            "a later empty value unsets the directory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retroarch_cores_and_args_match_the_installed_layout() {
        // Core libraries carry the platform suffix (#155): .dll on
        // Windows, .so elsewhere; the stems stay the pinned names.
        #[cfg(windows)]
        let ext = "dll";
        #[cfg(not(windows))]
        let ext = "so";
        let core = |stem: &str| format!("{stem}_libretro.{ext}");
        assert_eq!(
            retroarch_core_for_system("snes").map(|c| c.to_string()),
            Some(core("snes9x"))
        );
        assert_eq!(
            retroarch_core_for_system("gba").map(|c| c.to_string()),
            Some(core("mgba"))
        );
        assert_eq!(
            retroarch_core_for_system("gb").map(|c| c.to_string()),
            Some(core("mgba"))
        );
        assert_eq!(
            retroarch_core_for_system("gbc").map(|c| c.to_string()),
            Some(core("mgba"))
        );
        assert_eq!(
            retroarch_core_for_system("nds").map(|c| c.to_string()),
            Some(core("melonds"))
        );
        assert_eq!(retroarch_core_for_system("xbox360"), None);
        assert_eq!(retroarch_core_for_system("psp"), None);
        assert_eq!(retroarch_core_for_system("ps2"), None);

        let exe = Path::new("C:/RetroArch/retroarch.exe");
        let core_path = retroarch_core_path(exe, &core("snes9x"));
        // Path separators differ per OS (Windows joins with `\`).
        let slashes = |p: &Path| p.display().to_string().replace('\\', "/");
        let expected_core = format!("C:/RetroArch/cores/{}", core("snes9x"));
        assert_eq!(slashes(&core_path), expected_core);

        let args = retroarch_args(
            &core_path,
            Path::new("C:/cache/2/game.sfc"),
            Path::new("C:/profiles/retroarch.cfg"),
        );
        let args: Vec<String> = args.iter().map(|a| a.replace('\\', "/")).collect();
        assert_eq!(
            args,
            vec![
                "-L",
                expected_core.as_str(),
                "--appendconfig",
                "C:/profiles/retroarch.cfg",
                "--fullscreen",
                "C:/cache/2/game.sfc",
            ]
        );
    }

    #[test]
    fn retroarch_is_found_in_the_managed_folder_first() {
        let dir = tmpdir("ra-find");
        // On Windows nothing else is searched with an empty
        // emulators folder; on Linux a system RetroArch in PATH
        // legitimately counts as installed (#155), so only the
        // managed-first preference below is asserted there.
        #[cfg(windows)]
        assert!(find_retroarch(&dir).is_none(), "nothing installed yet");
        let managed = dir.join("retroarch").join(RETROARCH_EXE);
        std::fs::create_dir_all(managed.parent().expect("parent")).expect("ra dir");
        std::fs::write(&managed, b"fake exe").expect("exe");
        assert_eq!(find_retroarch(&dir), Some(managed));
        let candidates = retroarch_candidates(&dir);
        assert_eq!(candidates[0], dir.join("retroarch").join(RETROARCH_EXE));
        assert_eq!(candidates[1], dir.join(RETROARCH_EXE));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(not(windows))]
    fn linux_candidates_include_path_and_user_bin() {
        // #155: a distro RetroArch is found through PATH; the
        // per-user bin folder is a fallback after it.
        let candidates = retroarch_candidates(Path::new("/emu"));
        assert!(
            candidates
                .iter()
                .any(|p| p == &PathBuf::from("/usr/bin/retroarch") || p.ends_with("retroarch")),
            "PATH candidates present: {candidates:?}"
        );
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                let user_bin = Path::new(&home).join(".local/bin/retroarch");
                assert!(candidates.contains(&user_bin), "{candidates:?}");
                // It is a fallback after the managed folder, but
                // PATH may legitimately list ~/.local/bin early
                // (the GitHub runner does), so no exact position.
                let pos = candidates.iter().position(|p| p == &user_bin).expect("pos");
                assert!(
                    pos >= 2,
                    "user bin after managed candidates: {candidates:?}"
                );
            }
        }
        assert_eq!(RETROARCH_EXE, "retroarch");
        assert_eq!(
            retroarch_core_for_system("snes"),
            Some("snes9x_libretro.so")
        );
        // PATH lookup resolves a real system binary to an absolute
        // path and reports a missing name as absent (#155).
        let sh = find_on_path("sh").expect("sh is on PATH");
        assert!(sh.is_absolute() && sh.ends_with("sh"), "{sh:?}");
        assert!(find_on_path("retro-hub-no-such-binary-155").is_none());
    }

    #[test]
    fn pad_exit_needs_back_and_start_held() {
        assert_eq!(XINPUT_GAMEPAD_BACK, 0x0002);
        assert_eq!(XINPUT_GAMEPAD_START, 0x0010);
        assert_eq!(PAD_EXIT_BUTTONS, 0x0012);
        assert_eq!(PAD_EXIT_HOLD, Duration::from_millis(1200));

        let t0 = Instant::now();
        // Not held: no stamp, never complete.
        assert_eq!(combo_held_since(None, t0, false), None);
        assert!(!combo_completed(None, t0 + PAD_EXIT_HOLD * 2));
        // Held: stamps at first sight and completes only after the hold.
        let since = combo_held_since(None, t0, true);
        assert_eq!(since, Some(t0));
        assert_eq!(
            combo_held_since(since, t0 + Duration::from_millis(100), true),
            since
        );
        assert!(!combo_completed(
            since,
            t0 + PAD_EXIT_HOLD - Duration::from_millis(1)
        ));
        assert!(combo_completed(since, t0 + PAD_EXIT_HOLD));
        // Released early: the hold resets.
        assert_eq!(
            combo_held_since(since, t0 + Duration::from_millis(200), false),
            None
        );
    }

    #[test]
    fn retroarch_launch_without_core_fails_plainly() {
        let dir = tmpdir("ra-missing");
        let exe = dir.join(RETROARCH_EXE);
        std::fs::write(&exe, b"fake exe").expect("exe");
        let err = launch_retroarch(&exe, "snes", Path::new("game.sfc"), Path::new("p.cfg"))
            .expect_err("missing core must fail before spawning");
        let expected_core = retroarch_core_for_system("snes").expect("snes core");
        assert!(err.contains(expected_core), "{err}");
        let err = launch_retroarch(&exe, "xbox360", Path::new("g.iso"), Path::new("p.cfg"))
            .expect_err("xbox360 is Xenia, not RetroArch");
        assert!(err.contains("no emulator is configured"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
