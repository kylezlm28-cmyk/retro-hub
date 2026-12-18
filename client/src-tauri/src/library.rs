//! Server calls and the resumable downloader.
//!
//! Requests go to the configured server only. The token is sent as
//! an `Authorization: Bearer` header on manifest/download requests
//! and is never placed in a URL or an error message. Downloads
//! stream chunk by chunk to disk, so a multi-GB image is never held
//! in memory; an interrupted file resumes with HTTP Range.

use std::io::Read;
use std::path::Path;

use retro_hub_core::{Game, GameManifest};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::config::ClientConfig;

/// Report progress at most this often per file (plus at completion).
const PROGRESS_STEP_BYTES: u64 = 1024 * 1024;

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))
}

/// Structured failure for the game list, so the UI can show a
/// specific state (issue #5 part 2) instead of one generic line.
/// `kind` is one of: token_missing, unreachable, unauthorized,
/// unavailable, not_found, server_error, bad_response.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub kind: String,
    pub message: String,
}

pub fn api_error(kind: &str, message: String) -> ApiError {
    ApiError {
        kind: kind.to_string(),
        message,
    }
}

pub fn status_kind(status: reqwest::StatusCode) -> &'static str {
    match status {
        reqwest::StatusCode::UNAUTHORIZED => "unauthorized",
        reqwest::StatusCode::SERVICE_UNAVAILABLE => "unavailable",
        reqwest::StatusCode::NOT_FOUND => "not_found",
        _ => "server_error",
    }
}

/// Human, specific sentence for a non-success status, shared by the
/// list/manifest/download paths. Never includes the token.
pub fn describe_status(context: &str, status: reqwest::StatusCode) -> String {
    match status_kind(status) {
        "unauthorized" => {
            format!(
                "{context}: Pairing expired or invalid, pair again with a new code in Settings (401)."
            )
        }
        "unavailable" => format!("{context}: Pairing is disabled on this server (503)."),
        "not_found" => format!("{context}: not found on the server (404)."),
        _ => format!("{context}: server answered {status}."),
    }
}

/// Token gate with a message the UI can show verbatim.
pub fn require_token(cfg: &ClientConfig) -> Result<(), String> {
    if cfg.has_token() {
        Ok(())
    } else {
        Err("Not paired yet, pair with the server in Settings.".to_string())
    }
}

fn unreachable_error(cfg: &ClientConfig, _e: &reqwest::Error) -> ApiError {
    api_error(
        "unreachable",
        format!(
            "Cannot reach the server at {}. Is retro-hub-server running? For a first test on one PC use http://127.0.0.1:3000.",
            cfg.server_url
        ),
    )
}

fn authed(builder: reqwest::RequestBuilder, cfg: &ClientConfig) -> reqwest::RequestBuilder {
    if cfg.has_token() {
        builder.bearer_auth(&cfg.token)
    } else {
        builder
    }
}

pub async fn list_games(cfg: &ClientConfig, system: Option<&str>) -> Result<Vec<Game>, ApiError> {
    require_token(cfg).map_err(|m| api_error("token_missing", m))?;
    let client = client().map_err(|m| api_error("server_error", m))?;
    let mut request = client.get(format!("{}/api/games", cfg.server_url));
    if let Some(system) = system.filter(|s| !s.is_empty()) {
        request = request.query(&[("system", system)]);
    }
    // Per-machine visibility (issue #7 slice 1) and machine
    // registration in the admin panel (issue #178): present this
    // install's machine id when set. The app mints and persists one
    // at pairing or on the first library load; direct callers with
    // no id still send no header = allow-all, as before this slice.
    if !cfg.machine_id.trim().is_empty() {
        request = request.header("x-machine-id", &cfg.machine_id);
    }
    let response = authed(request, cfg)
        .send()
        .await
        .map_err(|e| unreachable_error(cfg, &e))?;
    if !response.status().is_success() {
        let status = response.status();
        return Err(api_error(
            status_kind(status),
            describe_status("Could not load the library", status),
        ));
    }
    response
        .json::<Vec<Game>>()
        .await
        .map_err(|e| api_error("bad_response", format!("cannot read game list: {e}")))
}

/// One game as the UI receives it (issue #21): the server record
/// (with optional metadata) plus `cached`, which is computed here
/// from the local cache -- never stored on the server. The server's
/// `cover`/`art` endpoint paths have already been replaced with
/// `data:` URLs by the time a `ClientGame` exists, so the web view
/// only ever sees `data:` images (the CSP allows `data:`/`blob:`).
#[derive(Debug, Clone, Serialize)]
pub struct ClientGame {
    #[serde(flatten)]
    pub game: Game,
    pub cached: bool,
}

/// Largest cover/art the client will inline as a data URL.
const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Data URLs already fetched, keyed by server URL + image path +
/// the game's updated-marker fingerprint (see `image_cache_key`),
/// so a Refresh does not refetch covers that are already loaded,
/// but a changed game on the same URL does. Bounded loosely:
/// cleared when full, and cleared outright on config save /
/// pairing (issues #23, #59).
static IMAGE_CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, String>>,
> = std::sync::OnceLock::new();

fn image_cache() -> &'static std::sync::Mutex<std::collections::HashMap<String, String>> {
    IMAGE_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

/// Cache key for one image: the serving server plus the endpoint
/// path (which embeds the game id) plus the game's fingerprint.
/// Keying by path alone served a stale image after the configured
/// server changed, the database was reset (ids reused), or a cover
/// file was replaced at the same path on a different server
/// (issue #23). The fingerprint additionally covers a DB reset or
/// replacement on the *same* URL: the reported game changed, so
/// its key changes and the image is refetched (issue #59).
fn image_cache_key(cfg: &ClientConfig, server_path: &str, fingerprint: &str) -> String {
    format!("{}|{server_path}|{fingerprint}", cfg.server_url)
}

/// The changed-game marker folded into every image key for one
/// game: its updated/hash fields plus identity and size, i.e.
/// everything list_games reports that would differ after a scan,
/// a DB reset, or a re-hash. An unchanged listing reproduces the
/// same fingerprint, so Refresh still hits the cache. `version`
/// is the server's per-image file marker (issue #68: mtime+size
/// of the cover/art file), so a file replaced on disk at the
/// same path also changes the fingerprint; old servers report
/// none and keep the pre-#68 fingerprint.
fn game_image_fingerprint(game: &Game, version: Option<&str>) -> String {
    format!(
        "{}:{}:{:?}:{}:{}:{}:{}",
        game.modified_unix,
        game.sha256.as_deref().unwrap_or(""),
        game.hash_state,
        game.rel_path,
        game.title,
        game.size_bytes,
        version.unwrap_or("")
    )
}

/// Drop every inlined image. Called when the config is saved or a
/// new pairing completes, so the next listing refetches covers
/// from the (possibly new) server instead of showing images
/// fetched under the old server/sign-in (issue #23).
pub fn clear_image_cache() {
    image_cache().lock().expect("image cache lock").clear();
}

const IMAGE_MIMES: [&str; 5] = [
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/gif",
    "image/avif",
];

/// Only the server's own image endpoints may be fetched: a fixed
/// `/api/games/{id}/image/{cover,art}` shape, no scheme, no query,
/// no traversal. Anything else (a hostile or buggy server replying
/// with an outside URL) is dropped, never followed.
pub fn is_safe_image_path(path: &str) -> bool {
    if path.contains(['?', '#', '\\', ':', '%']) || path.contains("..") || path.contains("//") {
        return false;
    }
    let Some(rest) = path.strip_prefix("/api/games/") else {
        return false;
    };
    let mut parts = rest.split('/');
    let Some(id) = parts.next() else { return false };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(parts.next(), Some("image"))
        && matches!(parts.next(), Some("cover" | "art"))
        && parts.next().is_none()
}

/// `data:{mime};base64,...` for already-fetched image bytes.
pub fn data_url(mime: &str, bytes: &[u8]) -> Option<String> {
    if !IMAGE_MIMES.contains(&mime) || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    Some(format!("data:{mime};base64,{}", base64_encode(bytes)))
}

/// Minimal standard base64 (with padding); kept local so the client
/// gains no new dependency or network surface.
pub fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0] as u32,
            *chunk.get(1).unwrap_or(&0) as u32,
            *chunk.get(2).unwrap_or(&0) as u32,
        ];
        let n = (b[0] << 16) | (b[1] << 8) | b[2];
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Read a response body as a stream, aborting as soon as more than
/// `max` bytes arrive. A chunked or lying-`Content-Length` body can
/// therefore never buffer unbounded data in memory before the size
/// cap is checked (same pattern as the server's keyless fetches).
async fn read_capped(mut response: reqwest::Response, max: usize) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let chunk = response.chunk().await.ok()?;
        let Some(chunk) = chunk else { break };
        if out.len() + chunk.len() > max {
            return None;
        }
        out.extend_from_slice(&chunk);
    }
    Some(out)
}

/// Fetch one cover/art through the paired (bearer) channel and
/// inline it as a data URL. Any failure (missing art, oversized,
/// wrong type, unreachable) yields `None`: the UI then shows its
/// typeset fallback instead of failing the whole list.
async fn fetch_image_data_url(
    cfg: &ClientConfig,
    server_path: &str,
    fingerprint: &str,
) -> Option<String> {
    if !is_safe_image_path(server_path) {
        return None;
    }
    let cache_key = image_cache_key(cfg, server_path, fingerprint);
    if let Some(hit) = image_cache()
        .lock()
        .expect("image cache lock")
        .get(&cache_key)
        .cloned()
    {
        return Some(hit);
    }
    let client = client().ok()?;
    let url = format!("{}{server_path}", cfg.server_url);
    let response = authed(client.get(url), cfg).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    // Abort early on a declared oversized body; the streamed cap
    // below still guards chunked or lying-length replies.
    if response
        .content_length()
        .is_some_and(|len| len > MAX_IMAGE_BYTES as u64)
    {
        return None;
    }
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|m| IMAGE_MIMES.contains(&m.as_str()))?;
    let bytes = read_capped(response, MAX_IMAGE_BYTES).await?;
    let url = data_url(&mime, &bytes)?;
    let mut cache = image_cache().lock().expect("image cache lock");
    if cache.len() >= 512 {
        cache.clear();
    }
    cache.insert(cache_key, url.clone());
    Some(url)
}

/// The list the UI gets: server games + optional metadata, images
/// inlined as data URLs, and `cached` from the local cache. Image
/// failures degrade per game; list failures keep the exact
/// `ApiError` kinds the UI already handles (issue #5 part 2).
pub async fn list_games_for_ui(
    cfg: &ClientConfig,
    system: Option<&str>,
    cache_root: &Path,
) -> Result<Vec<ClientGame>, ApiError> {
    let mut games = list_games(cfg, system).await?;
    let cached_ids = crate::cache::cached_game_ids(cache_root);
    for game in &mut games {
        // Fingerprint before cover/art are replaced with data URLs
        // (#59, #68): a changed entry, or a replaced image file,
        // on the same URL misses the cache.
        if let Some(path) = game.cover.clone() {
            let fingerprint = game_image_fingerprint(game, game.cover_version.as_deref());
            game.cover = fetch_image_data_url(cfg, &path, &fingerprint).await;
        }
        if let Some(path) = game.art.clone() {
            let fingerprint = game_image_fingerprint(game, game.art_version.as_deref());
            game.art = fetch_image_data_url(cfg, &path, &fingerprint).await;
        }
    }
    Ok(games
        .into_iter()
        .map(|game| ClientGame {
            cached: cached_ids.contains(&game.id),
            game,
        })
        .collect())
}

/// Pairing code as typed (`4821-7730`) -> bare digits for the wire.
pub fn normalize_pairing_code(input: &str) -> Result<String, String> {
    let digits: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit()) {
        Ok(digits)
    } else {
        Err("pairing code must be 8 digits (like the server printed, e.g. 4821-7730)".to_string())
    }
}

pub fn pair_status_message(status: reqwest::StatusCode) -> String {
    match status {
        reqwest::StatusCode::UNAUTHORIZED => {
            "Pairing expired or invalid, pair again with a new code (401). Restart the server to print a new code, then try again.".to_string()
        }
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            "Too many wrong pairing codes: the server locked pairing for a few minutes. Wait, then try the code printed by the server.".to_string()
        }
        reqwest::StatusCode::SERVICE_UNAVAILABLE => {
            "Pairing is disabled on this server (503). Use Advanced sign-in in Settings if the server owner gave you a sign-in value.".to_string()
        }
        other => describe_status("Pairing failed", other),
    }
}

#[derive(Deserialize)]
struct PairResponse {
    token: String,
}

/// Exchange a one-time pairing code for the download token
/// (`POST /api/pair`, issue #5 part 3). The token is returned to the
/// caller to store in Settings; it is never logged or shown.
pub async fn pair_with_code(server_url: &str, code: &str) -> Result<String, String> {
    let digits = normalize_pairing_code(code)?;
    let client = client()?;
    let response = client
        .post(format!("{server_url}/api/pair"))
        .json(&serde_json::json!({ "code": digits }))
        .send()
        .await
        .map_err(|_| {
            format!("Cannot reach the server at {server_url}. Is retro-hub-server running?")
        })?;
    if !response.status().is_success() {
        return Err(pair_status_message(response.status()));
    }
    let parsed: PairResponse = response
        .json()
        .await
        .map_err(|e| format!("cannot read pairing response: {e}"))?;
    if parsed.token.trim().is_empty() {
        return Err("server answered pairing without a sign-in value".to_string());
    }
    Ok(parsed.token)
}

pub async fn fetch_manifest(cfg: &ClientConfig, game_id: i64) -> Result<GameManifest, String> {
    require_token(cfg)?;
    let client = client()?;
    let url = format!("{}/api/games/{game_id}/manifest", cfg.server_url);
    let response = authed(client.get(url), cfg)
        .send()
        .await
        .map_err(|e| unreachable_error(cfg, &e).message)?;
    if !response.status().is_success() {
        return Err(describe_status(
            "Manifest request failed",
            response.status(),
        ));
    }
    response
        .json::<GameManifest>()
        .await
        .map_err(|e| format!("cannot read manifest: {e}"))
}

/// Download one manifest file to `dest`, resuming from whatever is
/// already there. `on_progress(current_file_bytes, file_size)` is
/// called at most every MiB and once at completion.
pub async fn download_file(
    cfg: &ClientConfig,
    game_id: i64,
    file_index: usize,
    dest: &Path,
    expected_size: u64,
    on_progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("cannot create cache folder: {e}"))?;
    }
    if expected_size == 0 {
        tokio::fs::File::create(dest)
            .await
            .map_err(|e| format!("cannot create cache file: {e}"))?;
        on_progress(0, 0);
        return Ok(());
    }
    let mut existing = tokio::fs::metadata(dest)
        .await
        .map(|m| m.len())
        .unwrap_or(0);
    if existing == expected_size {
        on_progress(existing, expected_size);
        return Ok(());
    }
    if existing > expected_size {
        // Stale or corrupt partial: start this file over.
        tokio::fs::remove_file(dest).await.ok();
        existing = 0;
    }

    let client = client()?;
    let url = format!(
        "{}/api/games/{game_id}/download?file={file_index}",
        cfg.server_url
    );
    let mut request = client.get(&url);
    if existing > 0 {
        request = request.header(reqwest::header::RANGE, format!("bytes={existing}-"));
    }
    let mut response = authed(request, cfg)
        .send()
        .await
        .map_err(|e| format!("download failed: {e}"))?;

    // 206 = server honored Range (append); 200 = it ignored Range
    // (rewrite from scratch). Anything else is an error.
    let append = match response.status() {
        reqwest::StatusCode::PARTIAL_CONTENT => {
            if existing == 0 {
                return Err("server sent a partial file without a Range request".to_string());
            }
            // The resume offset must match what we already have on
            // disk, or appending would corrupt the file silently.
            if let Some(value) = response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
            {
                match content_range_start(value) {
                    Some(start) if start == existing => {}
                    _ => {
                        return Err(format!(
                            "server resumed at the wrong offset ({value}); press Play to retry"
                        ));
                    }
                }
            }
            true
        }
        reqwest::StatusCode::OK => false,
        status => {
            return Err(describe_status("Download failed", status));
        }
    };

    let mut file = if append {
        tokio::fs::OpenOptions::new().append(true).open(dest).await
    } else {
        tokio::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(dest)
            .await
    }
    .map_err(|e| format!("cannot open cache file: {e}"))?;
    let mut current = if append { existing } else { 0 };
    let mut last_reported = 0u64;
    on_progress(current, expected_size);

    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("download interrupted: {e}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("cannot write cache file: {e}"))?;
        current += chunk.len() as u64;
        if current - last_reported >= PROGRESS_STEP_BYTES || current >= expected_size {
            on_progress(current, expected_size);
            last_reported = current;
        }
    }
    file.flush()
        .await
        .map_err(|e| format!("cannot finish cache file: {e}"))?;

    if current != expected_size {
        return Err(format!(
            "incomplete download: got {current} of {expected_size} bytes (press Play again to resume)"
        ));
    }
    on_progress(current, expected_size);
    Ok(())
}

/// Start offset of a `Content-Range: bytes <start>-<end>/<total>`
/// header value, if it parses.
pub fn content_range_start(value: &str) -> Option<u64> {
    let range = value.strip_prefix("bytes ")?.split('/').next()?;
    let start = range.split('-').next()?;
    start.trim().parse().ok()
}

/// SHA-256 over the concatenation of `paths`, in order, streamed in
/// 64 KiB chunks: the same definition the server hashes with.
pub fn hash_files(paths: &[std::path::PathBuf]) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    for path in paths {
        let mut file = std::fs::File::open(path)
            .map_err(|e| format!("cannot open downloaded file {}: {e}", path.display()))?;
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("cannot read downloaded file: {e}"))?;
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
    use std::io::Write;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn pairing_code_and_status_messages() {
        use reqwest::StatusCode;
        assert_eq!(
            normalize_pairing_code("4821-7730").expect("dash"),
            "48217730"
        );
        assert_eq!(
            normalize_pairing_code(" 48217730 ").expect("spaces"),
            "48217730"
        );
        assert!(normalize_pairing_code("4821").is_err());
        assert!(normalize_pairing_code("abcd-efgh").is_err());
        assert!(pair_status_message(StatusCode::UNAUTHORIZED).contains("401"));
        assert!(pair_status_message(StatusCode::TOO_MANY_REQUESTS).contains("locked"));
        assert!(pair_status_message(StatusCode::SERVICE_UNAVAILABLE).contains("503"));
        assert!(!pair_status_message(StatusCode::SERVICE_UNAVAILABLE)
            .to_lowercase()
            .contains("token"));
        assert!(pair_status_message(StatusCode::UNAUTHORIZED)
            .contains("Pairing expired or invalid, pair again"));
    }

    #[test]
    fn status_kinds_and_messages_are_specific() {
        use reqwest::StatusCode;
        assert_eq!(status_kind(StatusCode::UNAUTHORIZED), "unauthorized");
        assert_eq!(status_kind(StatusCode::SERVICE_UNAVAILABLE), "unavailable");
        assert_eq!(status_kind(StatusCode::NOT_FOUND), "not_found");
        assert_eq!(
            status_kind(StatusCode::INTERNAL_SERVER_ERROR),
            "server_error"
        );
        let m401 = describe_status("Ctx", StatusCode::UNAUTHORIZED);
        assert!(
            m401.contains("401")
                && m401.contains("Pairing expired or invalid, pair again")
                && !m401.to_lowercase().contains("token"),
            "{m401}"
        );
        let m503 = describe_status("Ctx", StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            m503.contains("503")
                && m503.contains("Pairing is disabled on this server")
                && !m503.to_lowercase().contains("token"),
            "{m503}"
        );
    }

    #[test]
    fn missing_token_is_named_not_silent() {
        let cfg = ClientConfig::default();
        let err = require_token(&cfg).expect_err("no token must fail");
        assert!(err.starts_with("Not paired yet"), "{err}");
        assert!(err.contains("pair with the server in Settings"), "{err}");
        assert!(!err.to_lowercase().contains("token"), "{err}");
        let cfg = ClientConfig {
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        require_token(&cfg).expect("token set");
    }

    #[test]
    fn base64_and_data_url_vectors() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"fake-jpeg"), "ZmFrZS1qcGVn");
        assert_eq!(
            data_url("image/jpeg", b"\xff\xd8\xff").expect("jpeg data url"),
            "data:image/jpeg;base64,/9j/"
        );
        // Only image types inline; anything else is dropped.
        assert_eq!(data_url("text/html", b"<script>"), None);
        assert_eq!(
            data_url("image/jpeg", &vec![0u8; MAX_IMAGE_BYTES + 1]),
            None
        );
    }

    #[test]
    fn only_the_servers_own_image_paths_are_fetched() {
        assert!(is_safe_image_path("/api/games/7/image/cover"));
        assert!(is_safe_image_path("/api/games/7/image/art"));
        for bad in [
            "https://evil.example/cover.jpg",
            "http://127.0.0.1:3000/api/games/7/image/cover",
            "/api/games/7/image/cover?file=../secret",
            "/api/games/../image/cover",
            "/api/games/7/download?file=0",
            "/api/games/7/image/banner",
            "/api/games/x/image/cover",
            "/api/games/7/image/cover/extra",
            "covers/full.jpg",
            "",
        ] {
            assert!(!is_safe_image_path(bad), "{bad:?} must be rejected");
        }
    }

    fn bare_game(id: i64, title: &str) -> Game {
        Game {
            id,
            system_id: "xbox360".to_string(),
            title: title.to_string(),
            rel_path: format!("xbox360/{title}.iso"),
            kind: retro_hub_core::GameKind::File,
            size_bytes: 10,
            modified_unix: 0,
            sha256: None,
            hash_state: retro_hub_core::HashState::Done,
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
        }
    }

    /// Serializes the tests that share the process-wide image
    /// cache, so a clear in one cannot flake another's counts.
    fn image_cache_serial() -> &'static tokio::sync::Mutex<()> {
        static SERIAL: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        SERIAL.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    /// Loopback stand-in for the server API: serves the game list,
    /// one JPEG cover, a 404 art, and records every request line.
    async fn serve_list_and_images(
        games_json: String,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        // Two list calls: list+cover+art, then list+art again
        // (the loaded cover comes from the client image cache).
        serve_list_and_images_n(games_json, 5).await
    }

    async fn serve_list_and_images_n(
        games_json: String,
        request_count: usize,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            let mut seen = Vec::new();
            for _ in 0..request_count {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 8192];
                let mut request = Vec::new();
                loop {
                    let n = socket.read(&mut buf).await.expect("read");
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                seen.push(text.clone());
                let (status, content_type, body): (&str, &str, Vec<u8>) =
                    if text.contains("GET /api/games?") || text.contains("GET /api/games ") {
                        ("200 OK", "application/json", games_json.as_bytes().to_vec())
                    } else if text.contains("/image/cover") {
                        ("200 OK", "image/jpeg", vec![0xff, 0xd8, 0xff])
                    } else {
                        ("404 Not Found", "text/plain", b"not found".to_vec())
                    };
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.expect("write");
                socket.write_all(&body).await.expect("write body");
            }
            seen
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn ui_list_inlines_images_marks_cached_and_drops_hostile_paths() {
        let _serial = image_cache_serial().lock().await;
        let mut full = bare_game(7, "Full");
        full.genre = Some("Shooter".to_string());
        full.year = Some(2007);
        full.developer = Some("Example Studio".to_string());
        full.description = Some("One short sentence.".to_string());
        full.cover = Some("/api/games/7/image/cover".to_string());
        full.art = Some("/api/games/7/image/art".to_string());
        full.last_played_unix = Some(1_700_000_100);
        let bare = bare_game(8, "Bare");
        let mut hostile = bare_game(9, "Hostile");
        hostile.cover = Some("https://evil.example/steal.jpg".to_string());
        let games_json = serde_json::to_string(&vec![full, bare, hostile]).expect("games json");

        // Local cache: only game 7 is downloaded (marker + content).
        let root = std::env::temp_dir().join(format!("retro-hub-ui-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cached_dir = root.join("7");
        std::fs::create_dir_all(&cached_dir).expect("cache dir");
        std::fs::write(cached_dir.join("disc.iso"), b"0123456789").expect("disc");
        std::fs::write(cached_dir.join(".last_used"), "10").expect("marker");

        let (base, server) = serve_list_and_images(games_json).await;
        let cfg = ClientConfig {
            server_url: base,
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        let games = list_games_for_ui(&cfg, Some("xbox360"), &root)
            .await
            .expect("ui list");
        // Second listing (Refresh): the already-loaded cover must
        // come from the client image cache, not the server again.
        let games_again = list_games_for_ui(&cfg, Some("xbox360"), &root)
            .await
            .expect("ui list again");
        assert_eq!(
            games_again[0].game.cover.as_deref(),
            Some("data:image/jpeg;base64,/9j/"),
            "cover still inlined on refresh"
        );
        let requests = server.await.expect("server");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(games.len(), 3);
        let full = &games[0];
        assert!(full.cached, "game 7 has a marked cache folder with content");
        assert_eq!(full.game.genre.as_deref(), Some("Shooter"));
        assert_eq!(full.game.year, Some(2007));
        // CSP delivery: a data: URL (allowed by img-src data:), never
        // the server path and never an http URL.
        assert_eq!(
            full.game.cover.as_deref(),
            Some("data:image/jpeg;base64,/9j/")
        );
        assert_eq!(full.game.art, None, "404 art falls back to no art");

        let bare = &games[1];
        assert!(!bare.cached, "game 8 was never downloaded");
        assert_eq!(bare.game.genre, None);
        assert_eq!(bare.game.cover, None);

        let hostile = &games[2];
        assert!(!hostile.cached);
        assert_eq!(
            hostile.game.cover, None,
            "outside URL is dropped, not fetched"
        );

        // Flat JSON the UI reads: cached sits beside the game fields.
        let json = serde_json::to_string(&games[0]).expect("client game json");
        assert!(json.contains("\"cached\":true"), "{json}");
        assert!(json.contains("\"genre\":\"Shooter\""), "{json}");
        assert!(json.contains("data:image/jpeg;base64,/9j/"), "{json}");

        // Exactly 5 requests (list+cover+art, then list+art): the
        // hostile cover was never fetched, the cover was fetched
        // only once across both listings, and it carried the token.
        assert_eq!(requests.len(), 5, "requests: {requests:?}");
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.contains("/image/cover"))
                .count(),
            1,
            "loaded cover is not refetched on refresh: {requests:?}"
        );
        assert!(
            requests.iter().all(|r| !r.contains("evil.example")),
            "no request to the hostile URL: {requests:?}"
        );
        let image_request = requests
            .iter()
            .find(|r| r.contains("/image/cover"))
            .expect("cover request");
        assert!(
            image_request
                .to_lowercase()
                .contains("authorization: bearer secret"),
            "image fetch uses the paired channel: {image_request}"
        );
    }

    #[tokio::test]
    async fn list_games_sends_machine_id_only_when_set() {
        // Issue #7 slice 1: the listing presents this install's
        // existing machine id so the server can apply its
        // stored system selection. Unset id = no header =
        // allow-all, exactly as before.
        let (base, server) = serve_list_and_images_n("[]".to_string(), 1).await;
        let cfg = ClientConfig {
            server_url: base,
            token: "secret".to_string(),
            machine_id: "0123456789abcdef0123456789abcdef".to_string(),
            ..ClientConfig::default()
        };
        let games = list_games(&cfg, None).await.expect("list with id");
        assert!(games.is_empty());
        let requests = server.await.expect("server");
        assert_eq!(requests.len(), 1);
        assert!(
            requests[0]
                .to_lowercase()
                .contains("x-machine-id: 0123456789abcdef0123456789abcdef"),
            "machine header sent on the listing: {}",
            requests[0]
        );

        let (base, server) = serve_list_and_images_n("[]".to_string(), 1).await;
        let cfg = ClientConfig {
            server_url: base,
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        let games = list_games(&cfg, None).await.expect("list without id");
        assert!(games.is_empty());
        let requests = server.await.expect("server");
        assert!(
            !requests[0].to_lowercase().contains("x-machine-id"),
            "no machine header when unset: {}",
            requests[0]
        );
    }

    #[tokio::test]
    async fn oversized_image_is_dropped_without_failing_the_list() {
        let mut full = bare_game(42, "Huge");
        full.genre = Some("Shooter".to_string());
        full.cover = Some("/api/games/42/image/cover".to_string());
        let games_json = serde_json::to_string(&vec![full]).expect("games json");

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.expect("accept");
                let mut buf = vec![0u8; 8192];
                let mut request = Vec::new();
                loop {
                    let n = socket.read(&mut buf).await.expect("read");
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                let is_image = text.contains("/image/cover");
                let (content_type, body): (&str, Vec<u8>) = if is_image {
                    // One byte past the cap, streamed without a
                    // Content-Length: the client must abort on the
                    // streamed cap, not buffer the body whole first.
                    ("image/jpeg", vec![0u8; MAX_IMAGE_BYTES + 1])
                } else {
                    ("application/json", games_json.as_bytes().to_vec())
                };
                let head = if is_image {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                };
                // The client may drop the connection once the cap is
                // exceeded; a write error here is expected, not a fail.
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });

        let root =
            std::env::temp_dir().join(format!("retro-hub-ui-oversized-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("cache dir");
        let cfg = ClientConfig {
            server_url: format!("http://{addr}"),
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        let games = list_games_for_ui(&cfg, None, &root)
            .await
            .expect("list still succeeds");
        server.await.expect("server");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(games.len(), 1);
        assert_eq!(games[0].game.genre.as_deref(), Some("Shooter"));
        assert_eq!(
            games[0].game.cover, None,
            "oversized cover drops to the typeset fallback"
        );
        assert!(!games[0].cached, "nothing downloaded locally");
    }

    /// Issue #23: the image cache is keyed by server URL + path and
    /// can be cleared (config save / pairing). The same cover path
    /// on a second server must be fetched from that server, and
    /// after a clear the next listing refetches it.
    #[tokio::test]
    async fn image_cache_keyed_by_server_url_and_cleared_on_demand() {
        let _serial = image_cache_serial().lock().await;
        let mut full = bare_game(43, "Keyed");
        full.cover = Some("/api/games/43/image/cover".to_string());
        let games_json = serde_json::to_string(&vec![full]).expect("games json");

        let cfg_for = |base: String| ClientConfig {
            server_url: base,
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        // The key itself separates servers for the same path.
        let one = cfg_for("http://127.0.0.1:1111".to_string());
        let two = cfg_for("http://127.0.0.1:2222".to_string());
        assert_ne!(
            image_cache_key(&one, "/api/games/43/image/cover", "fp"),
            image_cache_key(&two, "/api/games/43/image/cover", "fp"),
        );
        // Same server, same path, changed game fingerprint: the key
        // must differ too, or a same-URL DB reset serves stale art.
        assert_ne!(
            image_cache_key(&one, "/api/games/43/image/cover", "before"),
            image_cache_key(&one, "/api/games/43/image/cover", "after"),
        );

        let root = std::env::temp_dir().join(format!("retro-hub-ui-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("cache dir");

        // First server: list + cover.
        let (base_one, server_one) = serve_list_and_images_n(games_json.clone(), 2).await;
        let games = list_games_for_ui(&cfg_for(base_one), None, &root)
            .await
            .expect("list one");
        assert_eq!(
            games[0].game.cover.as_deref(),
            Some("data:image/jpeg;base64,/9j/")
        );
        let seen_one = server_one.await.expect("server one");
        assert_eq!(seen_one.len(), 2, "requests one: {seen_one:?}");

        // Second server (same path, different URL): list + cover,
        // then list again after a clear (list + cover once more).
        let (base_two, server_two) = serve_list_and_images_n(games_json, 4).await;
        let cfg_two = cfg_for(base_two);
        let games = list_games_for_ui(&cfg_two, None, &root)
            .await
            .expect("list two");
        assert_eq!(
            games[0].game.cover.as_deref(),
            Some("data:image/jpeg;base64,/9j/"),
            "cover fetched from the second server, not the first server's cache"
        );
        clear_image_cache();
        let games = list_games_for_ui(&cfg_two, None, &root)
            .await
            .expect("list two after clear");
        assert_eq!(
            games[0].game.cover.as_deref(),
            Some("data:image/jpeg;base64,/9j/")
        );
        let seen_two = server_two.await.expect("server two");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(seen_two.len(), 4, "requests two: {seen_two:?}");
        assert_eq!(
            seen_two
                .iter()
                .filter(|r| r.contains("/image/cover"))
                .count(),
            2,
            "cover fetched once per server, and again after the clear: {seen_two:?}"
        );
    }

    /// Issues #59/#68: same server URL, same image path, but the listed
    /// game changed (DB reset / re-scan), then only the server's
    /// cover-version marker changed (file replaced on disk): the
    /// cover must be refetched both times. Removing the
    /// fingerprint (or the version) from the cache key serves a
    /// stale cover again and fails this test.
    #[tokio::test]
    async fn image_cache_same_url_changed_game_refetches_cover() {
        let _serial = image_cache_serial().lock().await;
        clear_image_cache();
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let mut before = bare_game(44, "Before");
        before.cover = Some("/api/games/44/image/cover".to_string());
        let mut after = before.clone();
        after.modified_unix = 1_700_000_000;
        after.sha256 = Some("0".repeat(64));
        after.cover_version = Some("1700000000:0:3".to_string());
        // #68 phase: identical to `after` in every pre-#68 field;
        // only the cover-version marker (the replaced file's
        // mtime+size) moves.
        let mut replaced = after.clone();
        replaced.cover_version = Some("1700000100:0:4".to_string());
        let json_before = serde_json::to_string(&vec![before]).expect("json before");
        let json_after = serde_json::to_string(&vec![after]).expect("json after");
        let json_replaced = serde_json::to_string(&vec![replaced]).expect("json replaced");
        let cover_before: Vec<u8> = vec![0xff, 0xd8, 0xff];
        let cover_after: Vec<u8> = vec![0xff, 0xd8, 0x00];
        let cover_replaced: Vec<u8> = vec![0xff, 0xd8, 0x01, 0x02];
        let expect_before = data_url("image/jpeg", &cover_before).expect("before cover data url");
        let expect_after = data_url("image/jpeg", &cover_after).expect("after cover data url");
        let expect_replaced =
            data_url("image/jpeg", &cover_replaced).expect("replaced cover data url");
        assert_ne!(expect_before, expect_after);
        assert_ne!(expect_after, expect_replaced);

        // Stateful loopback server: lists switch from the before
        // entry to the after entry, covers switch with them.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let lists = Arc::new(AtomicUsize::new(0));
        let covers = Arc::new(AtomicUsize::new(0));
        let seen_lists = Arc::clone(&lists);
        let seen_covers = Arc::clone(&covers);
        let (json_before, json_after, json_replaced) = (
            json_before.clone(),
            json_after.clone(),
            json_replaced.clone(),
        );
        let server = tokio::spawn(async move {
            loop {
                let (mut socket, _) = match listener.accept().await {
                    Ok(pair) => pair,
                    Err(_) => return,
                };
                let mut buf = vec![0u8; 8192];
                let mut request = Vec::new();
                while let Ok(n) = socket.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    request.extend_from_slice(&buf[..n]);
                    if request.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let text = String::from_utf8_lossy(&request).into_owned();
                let (content_type, body): (&str, Vec<u8>) = if text.contains("/image/cover") {
                    let n = seen_covers.fetch_add(1, Ordering::SeqCst);
                    (
                        "image/jpeg",
                        if n == 0 {
                            vec![0xff, 0xd8, 0xff]
                        } else if n == 1 {
                            vec![0xff, 0xd8, 0x00]
                        } else {
                            vec![0xff, 0xd8, 0x01, 0x02]
                        },
                    )
                } else {
                    let n = seen_lists.fetch_add(1, Ordering::SeqCst);
                    (
                        "application/json",
                        if n == 0 {
                            json_before.as_bytes().to_vec()
                        } else if n == 1 {
                            json_after.as_bytes().to_vec()
                        } else {
                            json_replaced.as_bytes().to_vec()
                        },
                    )
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            }
        });

        let root =
            std::env::temp_dir().join(format!("retro-hub-ui-same-url-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("cache dir");
        let cfg = ClientConfig {
            server_url: format!("http://{addr}"),
            token: "secret".to_string(),
            ..ClientConfig::default()
        };

        let first = list_games_for_ui(&cfg, None, &root)
            .await
            .expect("list before");
        assert_eq!(first[0].game.cover.as_deref(), Some(expect_before.as_str()));
        // Same URL, same path: the game entry changed, so the
        // cover is refetched and the new bytes are inlined.
        let second = list_games_for_ui(&cfg, None, &root)
            .await
            .expect("list after");
        assert_eq!(
            second[0].game.cover.as_deref(),
            Some(expect_after.as_str()),
            "changed game on the same URL must not serve the cached cover"
        );
        // #68: same URL, same path, every pre-#68 field identical;
        // only cover_version moved (file replaced on disk), so
        // the cover is refetched instead of serving `after`.
        let third = list_games_for_ui(&cfg, None, &root)
            .await
            .expect("list replaced");
        assert_eq!(
            third[0].game.cover.as_deref(),
            Some(expect_replaced.as_str()),
            "changed cover_version on the same URL must not serve the cached cover"
        );
        // Unchanged fourth listing: cache hit again, no new fetch.
        let fourth = list_games_for_ui(&cfg, None, &root)
            .await
            .expect("list replaced again");
        assert_eq!(
            fourth[0].game.cover.as_deref(),
            Some(expect_replaced.as_str())
        );

        let (list_count, cover_count) =
            (lists.load(Ordering::SeqCst), covers.load(Ordering::SeqCst));
        server.abort();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(list_count, 4, "four listings");
        assert_eq!(
            cover_count, 3,
            "cover fetched for before + after + replaced, then served from cache"
        );
    }

    #[test]
    fn content_range_start_parses_server_value() {
        assert_eq!(content_range_start("bytes 4-9/10"), Some(4));
        assert_eq!(content_range_start("bytes 0-0/1"), Some(0));
        assert_eq!(content_range_start("items 4-9/10"), None);
        assert_eq!(content_range_start("bytes */10"), None);
        assert_eq!(content_range_start(""), None);
    }

    #[test]
    fn hash_of_abc_matches_known_sha256() {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-client-hash-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("dir");
        let file = dir.join("a.bin");
        std::fs::write(&file, b"abc").expect("write");
        assert_eq!(
            hash_files(&[file]).expect("hash"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One-shot HTTP server that records the Range header and
    /// answers like the real server: 206 with the requested slice.
    async fn serve_slice(body: &'static [u8]) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buf = vec![0u8; 8192];
            let mut request = Vec::new();
            loop {
                let n = socket.read(&mut buf).await.expect("read");
                if n == 0 {
                    break;
                }
                request.extend_from_slice(&buf[..n]);
                if request.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let range = text
                .lines()
                .find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("range: bytes=")
                        .map(|v| v.to_string())
                })
                .unwrap_or_default();
            let start: usize = range.split('-').next().unwrap_or("0").parse().unwrap_or(0);
            let slice = &body[start.min(body.len())..];
            let response = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nConnection: close\r\n\r\n",
                slice.len(),
                start,
                body.len().saturating_sub(1),
                body.len()
            );
            socket.write_all(response.as_bytes()).await.expect("write");
            socket.write_all(slice).await.expect("write body");
            text
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn download_resumes_with_range_and_appends() {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-client-dl-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).expect("dir");
        let dest = dir.join("Game.iso");
        let mut partial = std::fs::File::create(&dest).expect("partial");
        partial.write_all(b"0123").expect("partial bytes");
        drop(partial);

        let (base, server) = serve_slice(b"0123456789").await;
        let cfg = ClientConfig {
            server_url: base,
            ..ClientConfig::default()
        };
        download_file(&cfg, 7, 0, &dest, 10, &|_, _| {})
            .await
            .expect("download");
        let request = server.await.expect("server");
        assert!(
            request.to_lowercase().contains("range: bytes=4-"),
            "request must resume at byte 4: {request}"
        );
        assert_eq!(std::fs::read(&dest).expect("read"), b"0123456789");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
