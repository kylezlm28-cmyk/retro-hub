#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Retro Hub client: talks to the server, downloads games into the
//! local cache, verifies them, and launches the emulator.
//!
//! The web UI (`client/src/`) is a thin view: every network, disk
//! and process action happens in these Rust commands, so the look
//! can be replaced later without touching this logic. Dynamic
//! values reach the page only as text (the page never injects them
//! as HTML), and the token never leaves this process.

mod cache;
mod config;
mod downloads;
mod launch;
mod library;
mod ppsspp;
mod retroarch;
mod saves;
mod update;
mod xenia;

use std::path::{Path, PathBuf};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use config::ClientConfig;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigView {
    server_url: String,
    xenia_path: String,
    cache_dir: String,
    cache_limit_mb: u64,
    has_token: bool,
    audio_available: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayResult {
    title: String,
    launched_path: String,
    verified: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct XeniaProgressEvent {
    downloaded_bytes: u64,
    total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PpssppProgressEvent {
    downloaded_bytes: u64,
    total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RetroarchProgressEvent {
    downloaded_bytes: u64,
    total_bytes: u64,
    stage: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateProgressEvent {
    downloaded_bytes: u64,
    total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProgressEvent {
    game_id: i64,
    file_name: String,
    file_index: usize,
    file_count: usize,
    downloaded_bytes: u64,
    total_bytes: u64,
}

fn config_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|d| d.join("config.json"))
        .map_err(|e| format!("cannot find config folder: {e}"))
}

fn cache_root(app: &AppHandle, cfg: &ClientConfig) -> Result<PathBuf, String> {
    // Always absolute: launch() changes the working directory to the
    // emulator's folder, which would break relative game paths.
    if !cfg.cache_dir.trim().is_empty() {
        return Ok(cache::absolutize(&PathBuf::from(cfg.cache_dir.trim())));
    }
    app.path()
        .app_cache_dir()
        .map(|d| cache::absolutize(&d.join("games")))
        .map_err(|e| format!("cannot find cache folder: {e}"))
}

fn load_config(app: &AppHandle) -> Result<ClientConfig, String> {
    Ok(ClientConfig::load(&config_path(app)?))
}

fn emulators_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| cache::absolutize(&d.join("emulators")))
        .map_err(|e| format!("cannot find app data folder: {e}"))
}

/// Save sync bookkeeping (issue #6): last synced version per game.
fn save_state_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| cache::absolutize(&d.join("saves-state")))
        .map_err(|e| format!("cannot find app data folder: {e}"))
}

/// Local copies kept when a both sides changed conflict is resolved
/// in favour of the server save (issue #6).
fn save_backup_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| cache::absolutize(&d.join("saves-backups")))
        .map_err(|e| format!("cannot find app data folder: {e}"))
}

/// Resolve the Xenia executable to launch with (issue #5): a manual
/// path from Settings wins while the file exists; otherwise the
/// managed auto-install is used, downloading it first if needed,
/// and the resolved path is saved back into Settings.
async fn ensure_xenia(app: &AppHandle, cfg: &mut ClientConfig) -> Result<PathBuf, String> {
    let manual = cfg.xenia_path.trim();
    if !manual.is_empty() && Path::new(manual).is_file() {
        return Ok(PathBuf::from(manual));
    }
    let root = emulators_root(app)?;
    let managed = xenia::managed_exe_path(&root);
    if managed.is_file() {
        cfg.xenia_path = managed.display().to_string();
        cfg.save(&config_path(app)?)?;
        return Ok(managed);
    }
    let app2 = app.clone();
    let exe = xenia::install(&root, &move |downloaded, total| {
        let _ = app2.emit(
            "xenia-progress",
            XeniaProgressEvent {
                downloaded_bytes: downloaded,
                total_bytes: total,
            },
        );
    })
    .await?;
    cfg.xenia_path = exe.display().to_string();
    cfg.save(&config_path(app)?)?;
    Ok(exe)
}

/// Resolve the PPSSPP executable for PSP (issue #26): the
/// client-managed install only. A hand-installed PPSSPP is never
/// looked for, used or touched; when the managed exe is missing
/// the pinned official build is downloaded into our own emulators
/// folder (`ppsspp::install`), its memory stick preserved across
/// reinstalls.
async fn ensure_ppsspp(app: &AppHandle) -> Result<PathBuf, String> {
    let root = emulators_root(app)?;
    if let Some(exe) = ppsspp::usable_managed(&root) {
        return Ok(exe);
    }
    let app2 = app.clone();
    ppsspp::install(&root, &move |downloaded, total| {
        let _ = app2.emit(
            "ppsspp-progress",
            PpssppProgressEvent {
                downloaded_bytes: downloaded,
                total_bytes: total,
            },
        );
    })
    .await
}

/// Resolve the RetroArch executable for one system (issue #127):
/// an already-usable install — managed or hand-installed, exe
/// plus this system's core — wins untouched and nothing is
/// downloaded. Otherwise the pinned buildbot files are installed
/// into our own emulators folder (`retroarch::install`), never
/// over an existing user install.
async fn ensure_retroarch(app: &AppHandle, system_id: &str) -> Result<PathBuf, String> {
    let root = emulators_root(app)?;
    // Finish any startup restore first (#129 QA follow-up), under
    // the same install lock, so this Play's save sync never races
    // saves being merged back in.
    retroarch::restore_parked_deferred(root.clone()).await;
    if let Some(exe) = retroarch::usable_existing(&root, system_id) {
        return Ok(exe);
    }
    let app2 = app.clone();
    retroarch::install(&root, system_id, &move |downloaded, total, stage| {
        let _ = app2.emit(
            "retroarch-progress",
            RetroarchProgressEvent {
                downloaded_bytes: downloaded,
                total_bytes: total,
                stage: stage.to_string(),
            },
        );
    })
    .await
}

/// A GStreamer plugin directory with the audio plugins WebKitGTK needs
/// for HTML media (`appsink`) and the automatic audio sink (issue #161).
/// Only Linux builds call the probe; tests exercise it on every platform.
#[cfg(any(target_os = "linux", test))]
fn audio_plugin_dir_has_audio(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    let mut appsink = false;
    let mut autoaudiosink = false;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("libgstapp.so") {
            appsink = true;
        }
        if name.starts_with("libgstautodetect.so") {
            autoaudiosink = true;
        }
    }
    appsink && autoaudiosink
}

#[cfg(any(target_os = "linux", test))]
fn audio_plugins_available_in(dirs: &[PathBuf]) -> bool {
    dirs.iter().any(|dir| audio_plugin_dir_has_audio(dir))
}

/// Whether the Linux webview can find the GStreamer plugins it needs.
/// The AppImage bundles matching plugins and its AppRun hook points
/// `GST_PLUGIN_SYSTEM_PATH_1_0` inside the bundle; `.deb`/system runs
/// use the distribution plugin directories. On other platforms the
/// native webview has its own media stack.
fn audio_plugins_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        let mut dirs = Vec::new();
        if let Ok(appdir) = std::env::var("APPDIR") {
            if !appdir.trim().is_empty() {
                dirs.push(PathBuf::from(appdir).join("usr/lib/gstreamer-1.0"));
            }
        }
        for key in ["GST_PLUGIN_SYSTEM_PATH_1_0", "GST_PLUGIN_SYSTEM_PATH"] {
            if let Ok(raw) = std::env::var(key) {
                for part in raw.split(':') {
                    let part = part.trim();
                    if !part.is_empty() {
                        dirs.push(PathBuf::from(part));
                    }
                }
            }
        }
        for dir in [
            "/usr/lib/gstreamer-1.0",
            "/usr/lib/x86_64-linux-gnu/gstreamer-1.0",
            "/usr/lib/aarch64-linux-gnu/gstreamer-1.0",
            "/usr/lib64/gstreamer-1.0",
        ] {
            dirs.push(PathBuf::from(dir));
        }
        audio_plugins_available_in(&dirs)
    }
    #[cfg(not(target_os = "linux"))]
    {
        true
    }
}

fn view(cfg: &ClientConfig, cache_dir: &Path) -> ConfigView {
    ConfigView {
        server_url: cfg.server_url.clone(),
        xenia_path: cfg.xenia_path.clone(),
        cache_dir: cache_dir.display().to_string(),
        cache_limit_mb: cfg.cache_limit_mb,
        has_token: cfg.has_token(),
        audio_available: audio_plugins_available(),
    }
}

#[tauri::command]
async fn get_config(app: AppHandle) -> Result<ConfigView, String> {
    let cfg = load_config(&app)?;
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

#[tauri::command]
async fn save_config(
    app: AppHandle,
    server_url: String,
    xenia_path: String,
    cache_limit_mb: u64,
    token: Option<String>,
) -> Result<ConfigView, String> {
    let mut cfg = load_config(&app)?;
    cfg.server_url = config::normalize_server_url(&server_url)?;
    cfg.xenia_path = xenia_path.trim().to_string();
    cfg.cache_limit_mb = cache_limit_mb;
    cfg.token = config::apply_token_update(&cfg.token, token.as_deref());
    cfg.save(&config_path(&app)?)?;
    // Server/sign-in may have changed: drop inlined images fetched
    // under the old config (issue #23).
    library::clear_image_cache();
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

#[tauri::command]
async fn list_games(
    app: AppHandle,
    system: Option<String>,
) -> Result<Vec<library::ClientGame>, library::ApiError> {
    let mut cfg =
        ClientConfig::load(&config_path(&app).map_err(|m| library::api_error("server_error", m))?);
    // Every library listing carries this install's machine id so the
    // server registers the machine for admin visibility (#178); old
    // configs mint and persist one on their first listing.
    saves::ensure_machine_id(&app, &mut cfg);
    let root = cache_root(&app, &cfg).map_err(|m| library::api_error("server_error", m))?;
    library::list_games_for_ui(&cfg, system.as_deref(), &root).await
}

/// Read-only local saves for one game (issue #105): the files
/// RetroArch wrote beside its executable for this game's cached
/// ROM (name, size, date), newest first. Metadata only: nothing
/// is read into memory beyond stat calls, created, written or
/// deleted, and no network call is made. A game with no local
/// RetroArch saves (not downloaded yet, no RetroArch install, or
/// an emulator without save sync) simply returns an empty list.
#[tauri::command]
async fn list_game_saves(
    app: AppHandle,
    game_id: i64,
) -> Result<Vec<saves::LocalSaveFile>, String> {
    let cfg = load_config(&app)?;
    let root = cache_root(&app, &cfg)?;
    let emu_root = emulators_root(&app)?;
    let Some(exe) = launch::find_retroarch(&emu_root) else {
        return Ok(Vec::new());
    };
    let retroarch_dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let Some(target) = saves::cached_launch_target(&root, game_id) else {
        return Ok(Vec::new());
    };
    Ok(saves::local_saves_for(&retroarch_dir, &target))
}

/// Kept server save versions for one game (issue #6 history
/// slice), newest first, each marked when this PC made it. An
/// empty list means the server has no save for this game yet; a
/// network failure is an error, never an empty list.
#[tauri::command]
async fn list_save_versions(
    app: AppHandle,
    game_id: i64,
) -> Result<Vec<saves::SaveVersionView>, String> {
    let mut cfg = load_config(&app)?;
    let machine_id = saves::ensure_machine_id(&app, &mut cfg);
    saves::fetch_version_views(&cfg, &machine_id, game_id).await
}

/// Restore one kept server save version (issue #6 history
/// slice). Refuses while a Play/download/save-upload holds the
/// game-change lock or a download job is active; the running
/// game check itself lives in `saves::restore_version`. The
/// current local save is backed up before anything is replaced,
/// and the restored save uploads as a new version afterwards.
#[tauri::command]
async fn restore_save_version(
    app: AppHandle,
    game_id: i64,
    machine_id: String,
    version: i64,
) -> Result<saves::RestoreOutcome, String> {
    let _guard = downloads::try_lock_game_changes().ok_or_else(|| {
        "a game download or save sync is active; finish it before restoring".to_string()
    })?;
    if downloads::has_active_download() {
        return Err("a game download is active; finish it before restoring".to_string());
    }
    let mut cfg = load_config(&app)?;
    let own_machine = saves::ensure_machine_id(&app, &mut cfg);
    let root = cache_root(&app, &cfg)?;
    let emu_root = emulators_root(&app)?;
    let Some(exe) = launch::find_retroarch(&emu_root) else {
        return Err(
            "RetroArch is not installed on this PC, so saves cannot be restored".to_string(),
        );
    };
    let retroarch_dir = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let Some(target) = saves::cached_launch_target(&root, game_id) else {
        return Err("download this game first, then restore its save".to_string());
    };
    saves::restore_version(
        &cfg,
        &own_machine,
        game_id,
        &machine_id,
        version,
        &retroarch_dir,
        &target,
        &save_state_dir(&app)?,
        &save_backup_dir(&app)?,
    )
    .await
}

/// Answer the save-conflict dialog (issue #6, slice 2): unblocks
/// the waiting `prepare` inside play_game with the player's pick
/// ("local" / "remote" / "latest" / "cancel").
#[tauri::command]
fn resolve_save_conflict(choice: String) -> Result<(), String> {
    let choice = saves::parse_conflict_choice(&choice)?;
    saves::resolve_conflict(choice)
}

/// First-run pairing (issue #5 part 3): exchange the one-time code
/// printed by the server for its token and store that token plus
/// the server URL. The token itself never leaves this process.
#[tauri::command]
async fn pair_server(
    app: AppHandle,
    server_url: String,
    code: String,
) -> Result<ConfigView, String> {
    let mut cfg = load_config(&app)?;
    let url = config::normalize_server_url(&server_url)?;
    cfg.token = library::pair_with_code(&url, &code).await?;
    cfg.server_url = url;
    // A freshly paired PC gets its machine id now (issue #178), so the
    // first library load already identifies this machine to the server.
    saves::fill_machine_id(&mut cfg);
    cfg.save(&config_path(&app)?)?;
    // New pairing (possibly a new server): refetch covers fresh.
    library::clear_image_cache();
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

/// Disconnect this PC from its paired server (issue #158):
/// clears the stored pairing token and drops cached inlined
/// images, so the first-access pairing screen returns. The
/// remembered server URL stays prefilled for re-pairing.
#[tauri::command]
async fn unpair_server(app: AppHandle) -> Result<ConfigView, String> {
    let mut cfg = load_config(&app)?;
    cfg.token.clear();
    cfg.save(&config_path(&app)?)?;
    library::clear_image_cache();
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

/// In-app update check (issue #35, slice 1): never errors for
/// network/feed problems — see `update::UpdateStatus`.
#[tauri::command]
async fn check_for_update() -> update::UpdateStatus {
    update::check().await
}

/// Download one verified update installer into the known temp
/// location (see `update::download`). The installer is never
/// executed by the client in this slice.
#[tauri::command]
async fn download_update(
    app: AppHandle,
    tag: String,
    installer_name: String,
) -> Result<update::DownloadedUpdate, String> {
    let app2 = app.clone();
    update::download(&tag, &installer_name, move |downloaded, total| {
        let _ = app2.emit(
            "update-progress",
            UpdateProgressEvent {
                downloaded_bytes: downloaded,
                total_bytes: total,
            },
        );
    })
    .await
}

/// Open Explorer with the verified installer selected, so the
/// user can run it manually. Never executes the installer.
#[tauri::command]
async fn show_update_file(path: String) -> Result<(), String> {
    update::show_in_folder(&path)
}

/// Slice 2 (issue #35): start the exact downloaded installer,
/// after Rust re-verifies its SHA-256 against the download-time
/// hash, then close the app so the installer can replace files.
/// Only ever reached from the UI's explicit Install-now confirm;
/// nothing calls this automatically. A plain Rust command like
/// the other update commands, so no new Tauri capability is
/// needed for it.
#[tauri::command]
fn install_update(app: AppHandle, path: String, sha256: String) -> Result<(), String> {
    // Rust-side gate (#128 QA Low): the UI checks the same
    // conditions, but closing the app must never cut into work
    // the UI did not see. Holding the game-change lock excludes
    // a Play/resume download and an in-flight save upload (the
    // close watcher takes it before uploading); the running and
    // job checks cover the windows the lock does not.
    let _guard = downloads::try_lock_game_changes().ok_or_else(|| {
        "a game download or save sync is active; finish it before installing".to_string()
    })?;
    if !launch::running_game_ids().is_empty() {
        return Err("close the game before installing the update".to_string());
    }
    if downloads::has_active_download() {
        return Err("a game download is active; finish it before installing".to_string());
    }
    update::install(&path, &sha256)?;
    app.exit(0);
    Ok(())
}

/// Settings button: fetch Xenia Canary now (the same automatic
/// install Play performs when no valid Xenia path is set).
#[tauri::command]
async fn install_xenia(app: AppHandle) -> Result<ConfigView, String> {
    let mut cfg = load_config(&app)?;
    ensure_xenia(&app, &mut cfg).await?;
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

/// Download every manifest file into the cache and verify the
/// SHA-256 when the manifest carries one (issue #104): the loop
/// play_game always ran, now tracked as a Downloads job so the
/// Downloads screen can pause/resume/cancel it.
/// `library::download_file` (resume-by-size over the partial
/// file) and `library::hash_files` are reused untouched.
/// Pause/cancel abort the per-file task, which keeps the
/// partial file on disk for a later resume; a hash mismatch
/// still throws this game's cache folder away, as before.
/// Returns whether a manifest hash was present and verified.
async fn download_and_verify(
    app: &AppHandle,
    cfg: &ClientConfig,
    game_id: i64,
    manifest: &retro_hub_core::GameManifest,
    root: &Path,
    paths: &[PathBuf],
    total_bytes: u64,
) -> Result<bool, String> {
    downloads::start_downloading(game_id);
    for (index, file) in manifest.files.iter().enumerate() {
        if downloads::state_of(game_id) != Some(downloads::JobState::Downloading) {
            return Err(downloads::stopped_message(game_id));
        }
        let completed_before: u64 = manifest.files[..index].iter().map(|f| f.size_bytes).sum();
        let app2 = app.clone();
        let cfg2 = cfg.clone();
        let dest = paths[index].clone();
        let file_name = file.name.clone();
        let file_count = manifest.files.len();
        let expected_size = file.size_bytes;
        let task = tokio::spawn(async move {
            library::download_file(
                &cfg2,
                game_id,
                index,
                &dest,
                expected_size,
                &move |current, _size| {
                    downloads::update_progress(game_id, completed_before + current, total_bytes);
                    let _ = app2.emit(
                        "download-progress",
                        ProgressEvent {
                            game_id,
                            file_name: file_name.clone(),
                            file_index: index,
                            file_count,
                            downloaded_bytes: completed_before + current,
                            total_bytes,
                        },
                    );
                },
            )
            .await
        });
        downloads::set_abort_handle(game_id, task.abort_handle());
        match task.await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                downloads::mark_failed(game_id, &e);
                return Err(e);
            }
            Err(_aborted) => {
                // Aborted by pause/cancel: the registry state
                // already says which, and the partial file stays.
                if matches!(
                    downloads::state_of(game_id),
                    Some(downloads::JobState::Paused) | Some(downloads::JobState::Cancelled)
                ) {
                    return Err(downloads::stopped_message(game_id));
                }
                downloads::mark_failed(game_id, "download stopped");
                return Err("download stopped".to_string());
            }
        }
    }

    // A pause/cancel racing the last file must not fall through to
    // hashing and launching the emulator (#175 review).
    if downloads::state_of(game_id) != Some(downloads::JobState::Downloading) {
        return Err(downloads::stopped_message(game_id));
    }

    let mut verified = false;
    if let Some(expected) = &manifest.game.sha256 {
        let expected = expected.to_lowercase();
        let hash_paths = paths.to_vec();
        let actual = tauri::async_runtime::spawn_blocking(move || library::hash_files(&hash_paths))
            .await
            .map_err(|e| format!("hash worker failed: {e}"))??;
        if actual != expected {
            // Self-heal: drop this game's cached files so the next
            // Play downloads clean instead of skipping the download
            // (sizes match) and failing the hash forever.
            cache::remove_game(root, game_id);
            let message = format!(
                "downloaded files did not match the server hash for \"{}\"; cache cleared, press Play to download again",
                manifest.game.title
            );
            downloads::mark_failed(game_id, &message);
            return Err(message);
        }
        verified = true;
    }
    downloads::mark_done(game_id);
    Ok(verified)
}

/// The Downloads screen (issue #104): list every tracked job.
#[tauri::command]
fn list_downloads() -> Vec<downloads::DownloadJob> {
    downloads::list()
}

/// Pause a running download. The partial file stays on disk.
#[tauri::command]
fn pause_download(game_id: i64) -> Result<downloads::DownloadJob, String> {
    downloads::pause(game_id)
}

/// Cancel a download: stop it, keep the partial file.
#[tauri::command]
fn cancel_download(game_id: i64) -> Result<downloads::DownloadJob, String> {
    downloads::cancel(game_id)
}

/// Clear a finished entry from the list. Deletes nothing.
#[tauri::command]
fn clear_download(game_id: i64) -> Result<(), String> {
    downloads::clear(game_id)
}

/// "Remove from this device" (#79 slice 6, R2): delete only this
/// game's downloaded copy in the client cache, so it can be
/// downloaded again. Saves, states, the server and the library
/// are never touched (the cache remover only ever sees the one
/// numbered folder under the cache root). Blocked while the
/// game's emulator is running or its download is in flight;
/// the frontend confirms first, with Keep focused by default.
#[tauri::command]
async fn remove_game_from_device(app: AppHandle, game_id: i64) -> Result<(), String> {
    // Check+delete under the same lock Play/resume hold while
    // downloading (#79 slice 6 review): atomic against a Play
    // starting between the checks below and the delete.
    let _guard = downloads::lock_game_changes().await;
    if launch::running_game_ids().contains(&game_id) {
        return Err(
            "This game is running. Close it before removing it from this device.".to_string(),
        );
    }
    match downloads::state_of(game_id) {
        Some(downloads::JobState::Waiting | downloads::JobState::Downloading) => {
            return Err(
                "This game is downloading. Wait for the download to finish, or cancel it first."
                    .to_string(),
            );
        }
        Some(downloads::JobState::Paused) => {
            return Err(
                "This game's download is paused. Cancel the download first, then remove it."
                    .to_string(),
            );
        }
        _ => {}
    }
    let cfg = load_config(&app)?;
    let root = cache_root(&app, &cfg)?;
    cache::remove_cached_game(&root, game_id)?;
    // The copy is gone: drop the stale finished entry so the
    // Downloads screen cannot offer resume against nothing.
    // List-only, and active jobs were already refused above.
    let _ = downloads::clear(game_id);
    Ok(())
}

/// Resume a paused/cancelled/failed download in the background:
/// fetch the manifest again and continue through the same
/// download-and-verify path as Play, resuming each file from
/// the partial data already on disk. Launching stays Play's
/// job; the job ends Done (or Failed) in the list.
#[tauri::command]
async fn resume_download(app: AppHandle, game_id: i64) -> Result<downloads::DownloadJob, String> {
    downloads::try_resume(game_id)?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = resume_download_inner(&app2, game_id).await {
            // download_and_verify already marks failures; this
            // covers the manifest/config fetches before it runs.
            // A pause/cancel that landed meanwhile is no longer
            // Downloading, so mark_failed leaves it alone.
            downloads::mark_failed(game_id, &e);
        }
    });
    downloads::get(game_id).ok_or_else(|| "download not found".to_string())
}

async fn resume_download_inner(app: &AppHandle, game_id: i64) -> Result<(), String> {
    // Same lock as Play/remove (#79 slice 6 review): a resume
    // writing this game's folder cannot race its removal.
    let _guard = downloads::lock_game_changes().await;
    let cfg = load_config(app)?;
    let manifest = library::fetch_manifest(&cfg, game_id).await?;
    let root = cache_root(app, &cfg)?;
    let paths = cache::manifest_paths(&root, &manifest)?;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size_bytes).sum();
    download_and_verify(app, &cfg, game_id, &manifest, &root, &paths, total_bytes).await?;
    Ok(())
}

/// Play: fetch the manifest, resolve the system's emulator, then
/// download every file with resume into the cache, verify the
/// SHA-256, evict old games past the cache limit, and launch the
/// game fullscreen under the client's emulator profile (#27).
/// The manifest comes first so the system is known before any
/// emulator work; the download/verify code itself is unchanged.
#[tauri::command]
async fn play_game(app: AppHandle, game_id: i64) -> Result<PlayResult, String> {
    let mut cfg = load_config(&app)?;
    let manifest = library::fetch_manifest(&cfg, game_id).await?;
    let system_id = manifest.game.system_id.clone();
    let emu_root = emulators_root(&app)?;
    // Resolve (and, for Xenia, auto-install) the emulator before
    // downloading the game, so a missing emulator fails fast with
    // a plain message instead of after a multi-GB download.
    let mut xenia_exe: Option<PathBuf> = None;
    let mut retroarch_exe: Option<PathBuf> = None;
    let mut ppsspp_exe: Option<PathBuf> = None;
    if system_id == "psp" {
        // Auto-install the managed PPSSPP on first Play (issue
        // #26); a user's own PPSSPP setup is never used or touched.
        ppsspp_exe = Some(ensure_ppsspp(&app).await?);
    } else if system_id == "xbox360" {
        // Auto-install Xenia on first Play (or when the configured
        // path no longer exists); a valid manual path wins.
        xenia_exe = Some(ensure_xenia(&app, &mut cfg).await?);
    } else if launch::retroarch_core_for_system(&system_id).is_some() {
        // Auto-install RetroArch + the core on first Play when no
        // usable install is found (issue #127); an existing usable
        // install is used as-is, untouched.
        retroarch_exe = Some(ensure_retroarch(&app, &system_id).await?);
    } else {
        return Err(format!(
            "no emulator is configured for system {system_id} yet"
        ));
    }
    let root = cache_root(&app, &cfg)?;
    let paths = cache::manifest_paths(&root, &manifest)?;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size_bytes).sum();

    // Hold the game-change lock from registration to launch
    // (#79 slice 6 review): removal waits behind it, so its
    // check+delete can never race this download.
    let _guard = downloads::lock_game_changes().await;
    downloads::begin(game_id, &manifest.game.title, total_bytes)?;
    let verified =
        download_and_verify(&app, &cfg, game_id, &manifest, &root, &paths, total_bytes).await?;

    cache::touch_last_used(&root, game_id);
    // Protect the game being played now plus every game whose
    // emulator is still running from an earlier Play (#13): their
    // files may be locked open, and evicting one half-deletes it.
    let protected = launch::protected_game_ids(game_id);
    let evicted = cache::evict(&root, cfg.cache_limit_bytes(), &protected);
    if !evicted.is_empty() {
        eprintln!("cache: evicted old games {evicted:?} to fit the limit");
    }

    let target = if ppsspp_exe.is_some() {
        launch::pick_psp_target(&manifest, &paths)?.clone()
    } else {
        launch::pick_launch_target(&manifest, &paths)?.clone()
    };
    let profiles = emu_root.join("profiles");
    if let Some(exe) = ppsspp_exe {
        let child = launch::launch_ppsspp(exe.as_path(), &target)?;
        let pid = child.id();
        launch::register_running(game_id, child);
        // Hold Back+Start on the pad to close PPSSPP cleanly and
        // land back here (the same pad way back as Xenia, #27);
        // PPSSPP's profile/saves stay in the managed memstick.
        launch::spawn_pad_exit_watcher(pid);
    } else if let Some(exe) = xenia_exe {
        let profile = launch::write_xenia_profile(&profiles)?;
        let child = launch::launch_xenia(exe.as_path(), &target, &profile)?;
        let pid = child.id();
        launch::register_running(game_id, child);
        // Hold Back+Start on the pad to close Xenia cleanly and
        // land back here (Xenia has no pad-quit of its own, #27).
        launch::spawn_pad_exit_watcher(pid);
    } else if let Some(exe) = retroarch_exe {
        // Save sync (issue #6, slice 1): fetch the latest server
        // save before launch when the local one is unchanged (or
        // resolve a conflict by timestamp, keeping both copies).
        // Launch arguments themselves are untouched (#27).
        let retroarch_dir = exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        // Save sync (issue #6): a both-sides-changed conflict
        // stops Play here until the player picks in the dialog
        // (slice 2); cancelling answers with the marker error.
        let pending = saves::prepare(
            &app,
            &mut cfg,
            game_id,
            &manifest.game.title,
            &retroarch_dir,
            &target,
            &save_state_dir(&app)?,
            &save_backup_dir(&app)?,
        )
        .await?;
        let profile = launch::write_retroarch_profile(&profiles, &retroarch_dir)?;
        let child = launch::launch_retroarch(exe.as_path(), &system_id, &target, &profile)?;
        let pid = child.id();
        launch::register_running(game_id, child);
        // Upload changed saves when RetroArch exits (issue #6).
        saves::spawn_close_watcher(app.clone(), pid, pending);
    } else {
        return Err("no emulator is configured for this game".to_string());
    }

    Ok(PlayResult {
        title: manifest.game.title.clone(),
        launched_path: target.display().to_string(),
        verified,
    })
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            // Prune stale update downloads/partials from earlier
            // runs before anything can offer them (#74 review).
            update::sweep_old_downloads();
            // A RetroArch reinstall interrupted mid-swap parked the
            // previous managed folder aside: merge its saves back
            // (#129 QA follow-up), so recovery does not depend on
            // the next Play — including when the emulator in use
            // is a hand-installed RetroArch, not the managed one.
            // In a background task under the install lock: hashing
            // a big parked tree must not delay the window, and a
            // racing Play/install serializes on the same lock.
            if let Ok(root) = emulators_root(app.handle()) {
                tauri::async_runtime::spawn(async move {
                    retroarch::restore_parked_deferred(root).await;
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            list_games,
            list_game_saves,
            list_save_versions,
            restore_save_version,
            resolve_save_conflict,
            play_game,
            list_downloads,
            pause_download,
            resume_download,
            cancel_download,
            clear_download,
            remove_game_from_device,
            install_xenia,
            pair_server,
            unpair_server,
            check_for_update,
            download_update,
            show_update_file,
            install_update
        ])
        .run(tauri::generate_context!())
        .expect("error while running Retro Hub");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_plugin_probe_requires_appsink_and_autoaudiosink() {
        let dir = std::env::temp_dir().join(format!("retro-hub-gst-probe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("tmp dir");
        assert!(
            !audio_plugin_dir_has_audio(&dir),
            "empty dir has no audio plugins"
        );
        std::fs::write(dir.join("libgstapp.so"), b"").expect("app plugin");
        assert!(
            !audio_plugin_dir_has_audio(&dir),
            "appsink alone is not enough"
        );
        std::fs::write(dir.join("libgstautodetect.so"), b"").expect("autodetect plugin");
        assert!(audio_plugin_dir_has_audio(&dir), "both audio plugins found");
        assert!(audio_plugins_available_in(&[
            PathBuf::from("/no/such/dir"),
            dir.clone()
        ]));
        assert!(!audio_plugins_available_in(&[PathBuf::from(
            "/no/such/dir"
        )]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
