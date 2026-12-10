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
        "unauthorized" => format!(
            "{context}: the server rejected the token (401 unauthorized). Check that the token in Settings matches RETRO_HUB_TOKEN on the server."
        ),
        "unavailable" => format!(
            "{context}: the server is not configured for downloads (503). Start retro-hub-server with RETRO_HUB_TOKEN set."
        ),
        "not_found" => format!("{context}: not found on the server (404)."),
        _ => format!("{context}: server answered {status}."),
    }
}

/// Token gate with a message the UI can show verbatim.
pub fn require_token(cfg: &ClientConfig) -> Result<(), String> {
    if cfg.has_token() {
        Ok(())
    } else {
        Err("Token not set: enter the server token in Settings (the same value as RETRO_HUB_TOKEN on the server), save settings, then try again.".to_string())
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
            "Pairing code rejected (401): wrong, expired, or already used. Restart the server to print a new code, then try again.".to_string()
        }
        reqwest::StatusCode::TOO_MANY_REQUESTS => {
            "Too many wrong pairing codes: the server locked pairing for a few minutes. Wait, then try the code printed by the server.".to_string()
        }
        reqwest::StatusCode::SERVICE_UNAVAILABLE => {
            "Pairing is disabled on this server (503): it was started with a RETRO_HUB_TOKEN. Paste that token into Settings instead of a pairing code.".to_string()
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
        return Err("server answered pairing without a token".to_string());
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
            m401.contains("401") && m401.contains("RETRO_HUB_TOKEN"),
            "{m401}"
        );
        let m503 = describe_status("Ctx", StatusCode::SERVICE_UNAVAILABLE);
        assert!(
            m503.contains("503") && m503.contains("RETRO_HUB_TOKEN"),
            "{m503}"
        );
    }

    #[test]
    fn missing_token_is_named_not_silent() {
        let cfg = ClientConfig::default();
        let err = require_token(&cfg).expect_err("no token must fail");
        assert!(err.starts_with("Token not set"), "{err}");
        assert!(err.contains("Settings"), "{err}");
        let cfg = ClientConfig {
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        require_token(&cfg).expect("token set");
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
