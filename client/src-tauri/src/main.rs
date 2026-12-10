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
mod launch;
mod library;

use std::path::{Path, PathBuf};

use retro_hub_core::Game;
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

fn view(cfg: &ClientConfig, cache_dir: &Path) -> ConfigView {
    ConfigView {
        server_url: cfg.server_url.clone(),
        xenia_path: cfg.xenia_path.clone(),
        cache_dir: cache_dir.display().to_string(),
        cache_limit_mb: cfg.cache_limit_mb,
        has_token: cfg.has_token(),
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
    let root = cache_root(&app, &cfg)?;
    Ok(view(&cfg, &root))
}

#[tauri::command]
async fn list_games(app: AppHandle, system: Option<String>) -> Result<Vec<Game>, String> {
    let cfg = load_config(&app)?;
    library::list_games(&cfg, system.as_deref()).await
}

/// Play: fetch the manifest, download every file with resume into
/// the cache, verify the SHA-256, evict old games past the cache
/// limit, then launch Xenia with the game path.
#[tauri::command]
async fn play_game(app: AppHandle, game_id: i64) -> Result<PlayResult, String> {
    let cfg = load_config(&app)?;
    if cfg.xenia_path.trim().is_empty() {
        return Err("Xenia path is not set (Settings: Xenia executable)".to_string());
    }
    let manifest = library::fetch_manifest(&cfg, game_id).await?;
    let root = cache_root(&app, &cfg)?;
    let paths = cache::manifest_paths(&root, &manifest)?;
    let total_bytes: u64 = manifest.files.iter().map(|f| f.size_bytes).sum();

    for (index, file) in manifest.files.iter().enumerate() {
        let completed_before: u64 = manifest.files[..index].iter().map(|f| f.size_bytes).sum();
        let app2 = app.clone();
        let file_name = file.name.clone();
        let file_count = manifest.files.len();
        library::download_file(
            &cfg,
            game_id,
            index,
            &paths[index],
            file.size_bytes,
            &move |current, _size| {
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
        .await?;
    }

    let mut verified = false;
    if let Some(expected) = &manifest.game.sha256 {
        let expected = expected.to_lowercase();
        let hash_paths = paths.clone();
        let actual = tauri::async_runtime::spawn_blocking(move || library::hash_files(&hash_paths))
            .await
            .map_err(|e| format!("hash worker failed: {e}"))??;
        if actual != expected {
            // Self-heal: drop this game's cached files so the next
            // Play downloads clean instead of skipping the download
            // (sizes match) and failing the hash forever.
            cache::remove_game(&root, game_id);
            return Err(format!(
                "downloaded files did not match the server hash for \"{}\"; cache cleared, press Play to download again",
                manifest.game.title
            ));
        }
        verified = true;
    }

    cache::touch_last_used(&root, game_id);
    let evicted = cache::evict(&root, cfg.cache_limit_bytes(), game_id);
    if !evicted.is_empty() {
        eprintln!("cache: evicted old games {evicted:?} to fit the limit");
    }

    let target = launch::pick_launch_target(&manifest, &paths)?.clone();
    launch::launch(PathBuf::from(&cfg.xenia_path).as_path(), &target)?;

    Ok(PlayResult {
        title: manifest.game.title.clone(),
        launched_path: target.display().to_string(),
        verified,
    })
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            list_games,
            play_game
        ])
        .run(tauri::generate_context!())
        .expect("error while running Retro Hub");
}
