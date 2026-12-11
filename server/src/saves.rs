//! Save sync storage and endpoints (issue #6, slice 1).
//!
//! Saves live as files under `<library>/.retro-hub/saves/`, one
//! folder per version: `saves/<game_id>/<machine_id>/v<version>/`.
//! The `save_versions`/`save_files` tables only index them. Every
//! endpoint sits behind the same bearer token gate as the ROM
//! download (`require_token`): the pairing token is shared by the
//! household, so the client also sends a per install machine id
//! header; the server treats it as opaque text.
//!
//! Upload is two steps so a half finished upload never becomes a
//! version: `POST .../saves/file` stages one file (hash checked)
//! under a staging folder, then `POST .../saves/commit` moves the
//! staged files into a new immutable version. The latest version
//! is the newest by the client's `played_unix` timestamp, ties
//! broken by stored time, then machine, then version. Only the
//! last 10 versions per game and machine are kept.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Bytes;
use axum::extract::{Path as AxumPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use retro_hub_core::{SaveCommitRequest, SaveCommitResponse, SaveFileInfo, SaveManifest};
use sha2::Digest;
use sqlx::SqlitePool;
use tokio::io::AsyncReadExt;

use crate::download::{err, require_token, ApiResult};
use crate::AppState;

pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_VERSION_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_FILES_PER_VERSION: usize = 32;
pub const KEEP_VERSIONS: i64 = 10;

fn commit_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn saves_dir(state: &AppState) -> PathBuf {
    state.root.join(".retro-hub").join("saves")
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Machine and upload ids: short opaque tokens, never paths.
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A save file name: one plain component (`game.srm`), never a path.
fn valid_save_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 128 {
        return false;
    }
    if name == "." || name == ".." || name.ends_with(['.', ' ']) {
        return false;
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return false;
    }
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem[3..].bytes().all(|b| b.is_ascii_digit()))
}

fn version_dir(root: &Path, game_id: i64, machine_id: &str, version: i64) -> PathBuf {
    root.join(game_id.to_string())
        .join(machine_id)
        .join(format!("v{version}"))
}

fn staging_dir(root: &Path, game_id: i64, machine_id: &str, upload_id: &str) -> PathBuf {
    root.join(".staging")
        .join(game_id.to_string())
        .join(machine_id)
        .join(upload_id)
}

fn internal(e: &dyn std::fmt::Display) -> Response {
    eprintln!("saves internal error: {e}");
    err(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

#[derive(sqlx::FromRow)]
struct VersionRow {
    game_id: i64,
    machine_id: String,
    version: i64,
    played_unix: i64,
    #[allow(dead_code)]
    stored_unix: i64,
}

#[derive(sqlx::FromRow)]
struct FileRow {
    name: String,
    sha256: String,
    size_bytes: i64,
}

async fn load_game(state: &AppState, id: i64) -> ApiResult<()> {
    match crate::db::get_game(&state.pool, id).await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(err(StatusCode::NOT_FOUND, "game not found")),
        Err(e) => Err(internal(&e)),
    }
}

async fn manifest_of(pool: &SqlitePool, row: &VersionRow) -> Result<SaveManifest, sqlx::Error> {
    let files = sqlx::query_as::<_, FileRow>(
        "SELECT name, sha256, size_bytes FROM save_files \
         WHERE game_id = ? AND machine_id = ? AND version = ? ORDER BY name",
    )
    .bind(row.game_id)
    .bind(&row.machine_id)
    .bind(row.version)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|f| SaveFileInfo {
        name: f.name,
        size_bytes: f.size_bytes.max(0) as u64,
        sha256: f.sha256,
    })
    .collect();
    Ok(SaveManifest {
        game_id: row.game_id,
        machine_id: row.machine_id.clone(),
        version: row.version,
        played_unix: row.played_unix,
        files,
    })
}

/// The latest version row for a game: newest `played_unix` first.
async fn head_row(pool: &SqlitePool, game_id: i64) -> Result<Option<VersionRow>, sqlx::Error> {
    sqlx::query_as::<_, VersionRow>(
        "SELECT game_id, machine_id, version, played_unix, stored_unix \
         FROM save_versions WHERE game_id = ? \
         ORDER BY played_unix DESC, stored_unix DESC, machine_id DESC, version DESC LIMIT 1",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await
}

/// `GET /api/games/{id}/saves` — the latest save version, or 404
/// when the server has no save for this game yet.
pub async fn head(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<i64>,
) -> ApiResult<Json<SaveManifest>> {
    require_token(&state, &headers)?;
    load_game(&state, id).await?;
    let row = head_row(&state.pool, id)
        .await
        .map_err(|e| internal(&e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no save yet"))?;
    let manifest = manifest_of(&state.pool, &row)
        .await
        .map_err(|e| internal(&e))?;
    Ok(Json(manifest))
}

/// `GET /api/games/{id}/saves/latest/{index}` — one file of the
/// latest version by index (never a client supplied path), streamed.
pub async fn latest_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((id, index)): AxumPath<(i64, usize)>,
) -> ApiResult<Response> {
    require_token(&state, &headers)?;
    load_game(&state, id).await?;
    let row = head_row(&state.pool, id)
        .await
        .map_err(|e| internal(&e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "no save yet"))?;
    let manifest = manifest_of(&state.pool, &row)
        .await
        .map_err(|e| internal(&e))?;
    let Some(file) = manifest.files.get(index) else {
        return Err(err(StatusCode::NOT_FOUND, "file not found"));
    };
    let root = saves_dir(&state);
    let candidate = version_dir(&root, id, &row.machine_id, row.version).join(&file.name);
    let canonical_root =
        fs::canonicalize(&root).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    let canonical = fs::canonicalize(&candidate)
        .ok()
        .filter(|p| p.starts_with(&canonical_root))
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "not found"))?;
    let stream_file = tokio::fs::File::open(&canonical)
        .await
        .map_err(|e| internal(&e))?;
    let size = stream_file
        .metadata()
        .await
        .map_err(|e| internal(&e))?
        .len();
    let stream = tokio_util::io::ReaderStream::new(stream_file.take(size));
    let mut response = Response::new(axum::body::Body::from_stream(stream));
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(v) = header::HeaderValue::from_str(&size.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    if let Ok(v) = header::HeaderValue::from_str(&format!("\"{}\"", file.sha256)) {
        h.insert(header::ETAG, v);
    }
    Ok(response)
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

async fn sha256_of_file(path: &Path) -> std::io::Result<String> {
    let mut file = tokio::fs::File::open(path).await?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// `POST /api/games/{id}/saves/file` — stage one file of an upload.
/// Headers: `x-machine-id`, `x-upload-id`, `x-save-name`,
/// `x-save-sha256`. The body is the raw file bytes (the route caps
/// them at `MAX_FILE_BYTES`); nothing here is visible to other
/// clients until a commit moves it into a version.
pub async fn upload_file(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<i64>,
    body: Bytes,
) -> ApiResult<Response> {
    require_token(&state, &headers)?;
    load_game(&state, id).await?;
    let machine_id = header_str(&headers, "x-machine-id").unwrap_or_default();
    let upload_id = header_str(&headers, "x-upload-id").unwrap_or_default();
    let save_name = header_str(&headers, "x-save-name").unwrap_or_default();
    let expected_sha = header_str(&headers, "x-save-sha256").unwrap_or_default();
    if !valid_id(machine_id) || !valid_id(upload_id) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid machine or upload id"));
    }
    if !valid_save_name(save_name) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid save name"));
    }
    if expected_sha.len() != 64 || !expected_sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid save hash"));
    }
    if body.len() as u64 > MAX_FILE_BYTES {
        return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "save file too large"));
    }
    if sha256_hex(&body) != expected_sha.to_ascii_lowercase() {
        return Err(err(StatusCode::BAD_REQUEST, "save hash mismatch"));
    }
    let dir = staging_dir(&saves_dir(&state), id, machine_id, upload_id);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| internal(&e))?;
    let part = dir.join(format!("{save_name}.part"));
    tokio::fs::write(&part, &body)
        .await
        .map_err(|e| internal(&e))?;
    tokio::fs::rename(&part, dir.join(save_name))
        .await
        .map_err(|e| internal(&e))?;
    Ok((StatusCode::CREATED, "staged").into_response())
}

/// Delete all but the newest `KEEP_VERSIONS` versions of one game
/// and machine (rows and folders). Called after a commit.
async fn prune_old_versions(state: &AppState, game_id: i64, machine_id: &str) {
    let versions: Vec<i64> = match sqlx::query_scalar(
        "SELECT version FROM save_versions WHERE game_id = ? AND machine_id = ? \
         ORDER BY version DESC",
    )
    .bind(game_id)
    .bind(machine_id)
    .fetch_all(&state.pool)
    .await
    {
        Ok(v) => v,
        Err(e) => {
            eprintln!("saves: cannot list versions to prune: {e}");
            return;
        }
    };
    for version in versions.iter().skip(KEEP_VERSIONS as usize) {
        if let Err(e) = sqlx::query(
            "DELETE FROM save_files WHERE game_id = ? AND machine_id = ? AND version = ?",
        )
        .bind(game_id)
        .bind(machine_id)
        .bind(version)
        .execute(&state.pool)
        .await
        {
            eprintln!("saves: cannot delete pruned files of v{version}: {e}");
        }
        if let Err(e) = sqlx::query(
            "DELETE FROM save_versions WHERE game_id = ? AND machine_id = ? AND version = ?",
        )
        .bind(game_id)
        .bind(machine_id)
        .bind(version)
        .execute(&state.pool)
        .await
        {
            eprintln!("saves: cannot delete pruned version v{version}: {e}");
        }
        let dir = version_dir(&saves_dir(state), game_id, machine_id, *version);
        if let Err(e) = tokio::fs::remove_dir_all(&dir).await {
            if dir.exists() {
                eprintln!("saves: cannot remove pruned folder {}: {e}", dir.display());
            }
        }
    }
}

/// `POST /api/games/{id}/saves/commit` — move the staged files of
/// one upload into a new version, then enforce the version cap.
/// The response says whether the new version is the latest by
/// timestamp; when it is not, both copies stay kept.
pub async fn commit(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<i64>,
    Json(req): Json<SaveCommitRequest>,
) -> ApiResult<Json<SaveCommitResponse>> {
    require_token(&state, &headers)?;
    load_game(&state, id).await?;
    if !valid_id(&req.machine_id) || !valid_id(&req.upload_id) {
        return Err(err(StatusCode::BAD_REQUEST, "invalid machine or upload id"));
    }
    if req.files.is_empty() || req.files.len() > MAX_FILES_PER_VERSION {
        return Err(err(StatusCode::BAD_REQUEST, "invalid file list"));
    }
    let mut total: u64 = 0;
    let mut seen: Vec<&str> = Vec::new();
    for f in &req.files {
        if !valid_save_name(&f.name) || seen.contains(&f.name.as_str()) {
            return Err(err(StatusCode::BAD_REQUEST, "invalid file list"));
        }
        seen.push(&f.name);
        total = total.saturating_add(f.size_bytes);
    }
    if total > MAX_VERSION_BYTES {
        return Err(err(StatusCode::PAYLOAD_TOO_LARGE, "save version too large"));
    }
    let root = saves_dir(&state);
    let stage = staging_dir(&root, id, &req.machine_id, &req.upload_id);
    // Validate every staged file before moving any of them, so a
    // bad commit leaves no half version behind.
    for f in &req.files {
        let path = stage.join(&f.name);
        let meta = tokio::fs::metadata(&path)
            .await
            .map_err(|_| err(StatusCode::BAD_REQUEST, "staged file missing"))?;
        if meta.len() != f.size_bytes {
            return Err(err(StatusCode::BAD_REQUEST, "save size mismatch"));
        }
        let actual = sha256_of_file(&path).await.map_err(|e| internal(&e))?;
        if actual != f.sha256.to_ascii_lowercase() {
            return Err(err(StatusCode::BAD_REQUEST, "save hash mismatch"));
        }
    }

    let _guard = commit_lock().lock().await;
    let version: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM save_versions \
         WHERE game_id = ? AND machine_id = ?",
    )
    .bind(id)
    .bind(&req.machine_id)
    .fetch_one(&state.pool)
    .await
    .map_err(|e| internal(&e))?;
    let target = version_dir(&root, id, &req.machine_id, version);
    if let Err(e) = tokio::fs::create_dir_all(&target).await {
        return Err(internal(&e));
    }
    let mut moved: Vec<PathBuf> = Vec::new();
    for f in &req.files {
        let dest = target.join(&f.name);
        if let Err(e) = tokio::fs::rename(stage.join(&f.name), &dest).await {
            for done in &moved {
                let _ = tokio::fs::remove_file(done).await;
            }
            let _ = tokio::fs::remove_dir_all(&target).await;
            return Err(internal(&e));
        }
        moved.push(dest);
    }
    let played_unix = if req.played_unix > 0 {
        req.played_unix
    } else {
        now_unix()
    };
    let stored = async {
        let mut tx = state.pool.begin().await?;
        sqlx::query(
            "INSERT INTO save_versions (game_id, machine_id, version, played_unix, stored_unix) \
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(id)
        .bind(&req.machine_id)
        .bind(version)
        .bind(played_unix)
        .bind(now_unix())
        .execute(&mut *tx)
        .await?;
        for f in &req.files {
            sqlx::query(
                "INSERT INTO save_files (game_id, machine_id, version, name, sha256, size_bytes) \
                 VALUES (?, ?, ?, ?, ?, ?)",
            )
            .bind(id)
            .bind(&req.machine_id)
            .bind(version)
            .bind(&f.name)
            .bind(f.sha256.to_ascii_lowercase())
            .bind(f.size_bytes as i64)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok::<(), sqlx::Error>(())
    }
    .await;
    if let Err(e) = stored {
        let _ = tokio::fs::remove_dir_all(&target).await;
        return Err(internal(&e));
    }
    let _ = tokio::fs::remove_dir_all(&stage).await;

    prune_old_versions(&state, id, &req.machine_id).await;

    let row = VersionRow {
        game_id: id,
        machine_id: req.machine_id.clone(),
        version,
        played_unix,
        stored_unix: now_unix(),
    };
    let committed = manifest_of(&state.pool, &row)
        .await
        .map_err(|e| internal(&e))?;
    let is_latest = head_row(&state.pool, id)
        .await
        .map_err(|e| internal(&e))?
        .is_some_and(|h| h.machine_id == row.machine_id && h.version == row.version);
    Ok(Json(SaveCommitResponse {
        committed,
        is_latest,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir()
                .join(format!("retro-hub-saves-{name}-{}-{n}", std::process::id()));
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

    struct Fixture {
        _tmp: Tmp,
        pool: SqlitePool,
        root: PathBuf,
        game_id: i64,
        app: axum::Router,
    }

    /// One isolated game row per test (unique rel_path), so the
    /// shared in-memory database cannot leak saves between tests.
    async fn fixture(name: &str, token: Option<&str>) -> Fixture {
        let tmp = Tmp::new(name);
        let root = tmp.path().join("library");
        fs::create_dir_all(&root).expect("mkdir");
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        crate::db::init_schema(&pool).await.expect("schema");
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let rel = format!("saves-{name}-{}-{n}.sfc", std::process::id());
        let game_id: i64 = sqlx::query_scalar(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, hash_state) \
             VALUES ('snes', 'Save Game', ?, 'file', 1, 0, 'done') RETURNING id",
        )
        .bind(&rel)
        .fetch_one(&pool)
        .await
        .expect("insert game");
        let state = crate::AppState {
            pool: pool.clone(),
            root: root.clone(),
            token: token.map(str::to_string),
            pairing: crate::pairing::shared_disabled(),
            metadata: std::sync::Arc::new(crate::metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(crate::providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(crate::keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
        };
        let app = crate::app(state);
        Fixture {
            _tmp: tmp,
            pool,
            root,
            game_id,
            app,
        }
    }

    fn auth(
        builder: axum::http::request::Builder,
        token: Option<&str>,
    ) -> axum::http::request::Builder {
        match token {
            Some(t) => builder.header(header::AUTHORIZATION, format!("Bearer {t}")),
            None => builder,
        }
    }

    async fn upload(
        fx: &Fixture,
        machine: &str,
        upload_id: &str,
        name: &str,
        bytes: &[u8],
        token: Option<&str>,
    ) -> StatusCode {
        let req = auth(
            Request::builder()
                .method("POST")
                .uri(format!("/api/games/{}/saves/file", fx.game_id))
                .header("x-machine-id", machine)
                .header("x-upload-id", upload_id)
                .header("x-save-name", name)
                .header("x-save-sha256", sha256_hex(bytes)),
            token,
        )
        .body(Body::from(bytes.to_vec()))
        .expect("request");
        fx.app
            .clone()
            .oneshot(req)
            .await
            .expect("response")
            .status()
    }

    async fn commit(
        fx: &Fixture,
        machine: &str,
        upload_id: &str,
        played_unix: i64,
        files: Vec<SaveFileInfo>,
        token: Option<&str>,
    ) -> (StatusCode, Vec<u8>) {
        let payload = serde_json::to_string(&SaveCommitRequest {
            machine_id: machine.to_string(),
            upload_id: upload_id.to_string(),
            played_unix,
            files,
        })
        .expect("payload");
        let req = auth(
            Request::builder()
                .method("POST")
                .uri(format!("/api/games/{}/saves/commit", fx.game_id))
                .header("content-type", "application/json"),
            token,
        )
        .body(Body::from(payload))
        .expect("request");
        let response = fx.app.clone().oneshot(req).await.expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body")
            .to_vec();
        (status, bytes)
    }

    fn info(name: &str, bytes: &[u8]) -> SaveFileInfo {
        SaveFileInfo {
            name: name.to_string(),
            size_bytes: bytes.len() as u64,
            sha256: sha256_hex(bytes),
        }
    }

    async fn get(fx: &Fixture, uri: String, token: Option<&str>) -> (StatusCode, Vec<u8>) {
        let req = auth(Request::builder().uri(uri), token)
            .body(Body::empty())
            .expect("request");
        let response = fx.app.clone().oneshot(req).await.expect("response");
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body")
            .to_vec();
        (status, bytes)
    }

    /// Upload then commit a one file version; returns the payload.
    async fn put_version(
        fx: &Fixture,
        machine: &str,
        upload_id: &str,
        name: &str,
        bytes: &[u8],
        played_unix: i64,
    ) -> SaveCommitResponse {
        assert_eq!(
            upload(fx, machine, upload_id, name, bytes, Some("secret")).await,
            StatusCode::CREATED
        );
        let (status, body) = commit(
            fx,
            machine,
            upload_id,
            played_unix,
            vec![info(name, bytes)],
            Some("secret"),
        )
        .await;
        assert_eq!(
            status,
            StatusCode::OK,
            "commit body: {}",
            String::from_utf8_lossy(&body)
        );
        serde_json::from_slice(&body).expect("commit response")
    }

    #[tokio::test]
    async fn saves_require_token_and_missing_save_is_404() {
        let fx = fixture("auth", Some("secret")).await;
        for token in [None, Some("wrong")] {
            let (status, _) = get(&fx, format!("/api/games/{}/saves", fx.game_id), token).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "token: {token:?}");
            assert_eq!(
                upload(&fx, "mach-auth", "up1", "game.srm", b"data", token).await,
                StatusCode::UNAUTHORIZED
            );
        }
        let (status, _) = get(
            &fx,
            format!("/api/games/{}/saves", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // No token configured on the server: fail closed (503).
        let fx = fixture("notoken", None).await;
        let (status, _) = get(
            &fx,
            format!("/api/games/{}/saves", fx.game_id),
            Some("anything"),
        )
        .await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn upload_commit_head_and_latest_download() {
        let fx = fixture("happy", Some("secret")).await;
        assert_eq!(
            upload(
                &fx,
                "mach-a",
                "up1",
                "game.srm",
                b"srm-bytes",
                Some("secret")
            )
            .await,
            StatusCode::CREATED
        );
        assert_eq!(
            upload(
                &fx,
                "mach-a",
                "up1",
                "game.state",
                b"state-bytes",
                Some("secret")
            )
            .await,
            StatusCode::CREATED
        );
        let (status, body) = commit(
            &fx,
            "mach-a",
            "up1",
            1_700_000_000,
            vec![
                info("game.srm", b"srm-bytes"),
                info("game.state", b"state-bytes"),
            ],
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let committed: SaveCommitResponse = serde_json::from_slice(&body).expect("commit response");
        assert!(committed.is_latest);
        assert_eq!(committed.committed.version, 1);
        assert_eq!(committed.committed.files.len(), 2);

        let (status, body) = get(
            &fx,
            format!("/api/games/{}/saves", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let head: SaveManifest = serde_json::from_slice(&body).expect("head");
        assert_eq!(head.machine_id, "mach-a");
        assert_eq!(head.played_unix, 1_700_000_000);
        // Files are ordered by name: game.srm first.
        assert_eq!(head.files[0].name, "game.srm");

        let (status, bytes) = get(
            &fx,
            format!("/api/games/{}/saves/latest/0", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bytes, b"srm-bytes");
        let (_status, bytes) = get(
            &fx,
            format!("/api/games/{}/saves/latest/1", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(bytes, b"state-bytes");
        let (status, _) = get(
            &fx,
            format!("/api/games/{}/saves/latest/9", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn bad_hash_and_traversal_names_are_refused() {
        let fx = fixture("badhash", Some("secret")).await;
        // Wrong sha256 header.
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/games/{}/saves/file", fx.game_id))
            .header(header::AUTHORIZATION, "Bearer secret")
            .header("x-machine-id", "mach-b")
            .header("x-upload-id", "up1")
            .header("x-save-name", "game.srm")
            .header("x-save-sha256", "0".repeat(64))
            .body(Body::from("data"))
            .expect("request");
        let response = fx.app.clone().oneshot(req).await.expect("response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        // Path traversal in the save name and in the machine id.
        assert_eq!(
            upload(&fx, "mach-b", "up1", "../evil.srm", b"data", Some("secret")).await,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            upload(&fx, "../x", "up1", "game.srm", b"data", Some("secret")).await,
            StatusCode::BAD_REQUEST
        );
        // Backslash separators are refused too.
        assert_eq!(
            upload(
                &fx,
                "mach-b",
                "up1",
                "..\\evil.srm",
                b"data",
                Some("secret")
            )
            .await,
            StatusCode::BAD_REQUEST
        );

        // Nothing was staged, so a commit cannot create a version.
        let (status, _) = commit(
            &fx,
            "mach-b",
            "up1",
            100,
            vec![info("game.srm", b"data")],
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = get(
            &fx,
            format!("/api/games/{}/saves", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn newest_by_timestamp_wins_and_both_copies_are_kept() {
        let fx = fixture("newest", Some("secret")).await;
        let a = put_version(&fx, "mach-new-a", "up-a1", "game.srm", b"a-newer", 2_000).await;
        assert!(a.is_latest);
        // An older played save from another PC is stored but the
        // newer one stays latest (keep both, use newest).
        let b_old = put_version(&fx, "mach-new-b", "up-b1", "game.srm", b"b-older", 1_000).await;
        assert!(!b_old.is_latest);
        let (status, body) = get(
            &fx,
            format!("/api/games/{}/saves", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let head: SaveManifest = serde_json::from_slice(&body).expect("head");
        assert_eq!(head.machine_id, "mach-new-a");
        assert_eq!(head.played_unix, 2_000);

        // Once B's save is newer, it becomes the latest; A's version
        // rows are still on disk.
        let b_new = put_version(&fx, "mach-new-b", "up-b2", "game.srm", b"b-newest", 3_000).await;
        assert!(b_new.is_latest);
        let a_rows: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM save_versions WHERE game_id = ? AND machine_id = 'mach-new-a'",
        )
        .bind(fx.game_id)
        .fetch_one(&fx.pool)
        .await
        .expect("count a");
        assert_eq!(a_rows, 1);
        let (status, bytes) = get(
            &fx,
            format!("/api/games/{}/saves/latest/0", fx.game_id),
            Some("secret"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bytes, b"b-newest");
    }

    #[tokio::test]
    async fn version_cap_keeps_only_last_10_per_game_and_machine() {
        let fx = fixture("cap", Some("secret")).await;
        for seq in 1..=11_i64 {
            let resp = put_version(
                &fx,
                "mach-cap",
                &format!("up-cap-{seq}"),
                "game.srm",
                format!("save-{seq}").as_bytes(),
                1_000 + seq,
            )
            .await;
            assert_eq!(resp.committed.version, seq);
        }
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM save_versions WHERE game_id = ? AND machine_id = 'mach-cap'",
        )
        .bind(fx.game_id)
        .fetch_one(&fx.pool)
        .await
        .expect("count");
        assert_eq!(count, KEEP_VERSIONS);
        let oldest: i64 = sqlx::query_scalar(
            "SELECT MIN(version) FROM save_versions WHERE game_id = ? AND machine_id = 'mach-cap'",
        )
        .bind(fx.game_id)
        .fetch_one(&fx.pool)
        .await
        .expect("oldest");
        assert_eq!(oldest, 2);
        let root = saves_dir_of(&fx.root);
        assert!(!version_dir(&root, fx.game_id, "mach-cap", 1).exists());
        assert!(version_dir(&root, fx.game_id, "mach-cap", 2).exists());
        assert!(version_dir(&root, fx.game_id, "mach-cap", 11).exists());
    }

    fn saves_dir_of(root: &Path) -> PathBuf {
        root.join(".retro-hub").join("saves")
    }
}
