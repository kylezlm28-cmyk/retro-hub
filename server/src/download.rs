//! Authenticated ROM download: manifest + streamed files with HTTP
//! Range support for resume.
//!
//! Security shape (R2):
//! - Every endpoint requires `Authorization: Bearer <token>` where the
//!   token comes from `RETRO_HUB_TOKEN`. If no token is configured the
//!   endpoints answer 503: downloads fail closed, never open.
//! - Clients never supply a filesystem path. They address a game by id
//!   and a file by index into the server-built manifest list. The
//!   stored relative path is resolved under the library root with
//!   canonicalization, so `..` segments or symlinks escaping the root
//!   (however they got into the database) answer 404.
//! - Files are streamed from disk in chunks; a multi-GB image is never
//!   loaded into memory. Range requests are single-range only.

use std::fs;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::extract::{Path as AxumPath, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use retro_hub_core::{Game, GameManifest, HashState, ManifestFile};
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use crate::db;
use crate::scan::hash_sources;
use crate::AppState;

pub type ApiResult<T> = Result<T, Response>;

pub(crate) fn err(status: StatusCode, message: &str) -> Response {
    (status, message.to_string()).into_response()
}

fn internal(e: &dyn std::fmt::Display) -> Response {
    // Details go to the server log only; clients get a generic body.
    eprintln!("download internal error: {e}");
    err(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
}

/// Constant-time-ish comparison (length still leaks, contents do not).
fn token_matches(expected: &str, supplied: &str) -> bool {
    let (a, b) = (expected.as_bytes(), supplied.as_bytes());
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as u32;
    }
    diff == 0
}

pub(crate) fn require_token(state: &AppState, headers: &HeaderMap) -> ApiResult<()> {
    let Some(expected) = &state.token else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "downloads are not configured on this server",
        ));
    };
    let supplied = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    match supplied {
        Some(s) if token_matches(expected, s) => Ok(()),
        _ => Err(err(StatusCode::UNAUTHORIZED, "invalid or missing token")),
    }
}

/// Resolve `rel` under `root` and verify the canonical path stays
/// inside the canonical root. Anything else is a 404: the client
/// learns nothing about the server filesystem.
fn resolve_under_root(root: &Path, rel: &str) -> ApiResult<PathBuf> {
    let canonical_root =
        fs::canonicalize(root).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    let candidate = canonical_root.join(rel);
    let canonical =
        fs::canonicalize(&candidate).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    if !canonical.starts_with(&canonical_root) {
        return Err(err(StatusCode::NOT_FOUND, "not found"));
    }
    Ok(canonical)
}

struct SourceFile {
    name: String,
    path: PathBuf,
    size_bytes: u64,
}

/// The files backing one game, in manifest order (sorted by name
/// within the game folder) — the same order the SHA-256 covers.
fn game_sources(state: &AppState, game: &Game) -> ApiResult<Vec<SourceFile>> {
    let resolved = resolve_under_root(&state.root, &game.rel_path)?;
    let metadata = fs::metadata(&resolved).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    if metadata.is_file() {
        let name = resolved
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| game.title.clone());
        return Ok(vec![SourceFile {
            name,
            path: resolved,
            size_bytes: metadata.len(),
        }]);
    }
    if !metadata.is_dir() {
        return Err(err(StatusCode::NOT_FOUND, "not found"));
    }
    let mut files = Vec::new();
    collect(&resolved, &resolved, &mut files).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "cannot read library folder",
        )
    })?;
    // Defense in depth: only serve files whose canonical path stays
    // under the canonical library root, whatever collect() found.
    let canonical_root =
        fs::canonicalize(&state.root).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    files.retain_mut(|f| match fs::canonicalize(&f.path) {
        Ok(canonical) if canonical.starts_with(&canonical_root) => {
            f.path = canonical;
            true
        }
        _ => {
            eprintln!("download: skipping file outside library root");
            false
        }
    });
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

/// Read-only file list for the admin game detail (issue #37, S2):
/// the same traversal-safe listing as the manifest, but with no
/// token check (the admin is open read-only on the LAN until S6),
/// no deferred-hash computation, and no writes. A game whose files
/// cannot be resolved under the library root (deleted since the
/// scan, or a tampered row) answers with an empty list instead of
/// leaking anything about the server filesystem.
pub(crate) fn detail_files(state: &AppState, game: &Game) -> Vec<ManifestFile> {
    match game_sources(state, game) {
        Ok(sources) => sources
            .into_iter()
            .map(|s| ManifestFile {
                name: s.name,
                size_bytes: s.size_bytes,
            })
            .collect(),
        Err(_) => {
            eprintln!(
                "admin detail: no readable files for game {} ({})",
                game.id, game.rel_path
            );
            Vec::new()
        }
    }
}

fn collect(base: &Path, dir: &Path, out: &mut Vec<SourceFile>) -> std::io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|e| e.map(|e| e.path()))
        .collect::<std::io::Result<Vec<_>>>()?;
    entries.sort();
    for path in entries {
        // Same rule as the scanner: never follow symlinks. A link
        // inside a game folder must not pull in files outside the
        // library, and must not appear in the manifest (the stored
        // hash was computed over the non-symlink sources only).
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            eprintln!("download: skipping symlink {}", path.display());
            continue;
        }
        if metadata.is_dir() {
            collect(base, &path, out)?;
        } else if metadata.is_file() {
            let rel = path
                .strip_prefix(base)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push(SourceFile {
                name: rel,
                path,
                size_bytes: metadata.len(),
            });
        }
    }
    Ok(())
}

async fn load_game(state: &AppState, id: i64) -> ApiResult<Game> {
    db::get_game(&state.pool, id)
        .await
        .map_err(|e| internal(&e))?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "game not found"))
}

/// `GET /api/games/{id}/manifest` — game record plus the ordered file
/// list. A deferred hash (multi-GB image) is computed here, streamed
/// from disk, stored, and returned; expect the first manifest call for
/// a large game to take as long as reading the whole file once.
pub async fn manifest(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<i64>,
) -> ApiResult<Json<GameManifest>> {
    require_token(&state, &headers)?;
    let mut game = load_game(&state, id).await?;
    let sources = game_sources(&state, &game)?;

    if game.hash_state == HashState::Deferred {
        // Serialize deferred hashing per game (issue #11): concurrent
        // first manifest calls queue here instead of hashing the same
        // multi-GB file twice. The lock is held across the hash and
        // the store, and hash_state is re-checked inside it so a
        // caller that waited reuses the hash the first caller stored.
        let lock = state.hash_lock(id);
        let _guard = lock.lock().await;
        let fresh = load_game(&state, id).await?;
        if fresh.hash_state == HashState::Done && fresh.sha256.is_some() {
            game.sha256 = fresh.sha256;
            game.hash_state = HashState::Done;
        } else {
            let paths: Vec<PathBuf> = sources.iter().map(|s| s.path.clone()).collect();
            // Hashing a multi-GB image is blocking I/O; keep it off the
            // async runtime workers.
            let sha256 = tokio::task::spawn_blocking(move || hash_sources(&paths))
                .await
                .map_err(|e| internal(&e))?
                .map_err(|e| internal(&e))?;
            db::set_game_hash(&state.pool, id, &sha256)
                .await
                .map_err(|e| internal(&e))?;
            game.sha256 = Some(sha256);
            game.hash_state = HashState::Done;
        }
    }

    Ok(Json(GameManifest {
        files: sources
            .into_iter()
            .map(|s| ManifestFile {
                name: s.name,
                size_bytes: s.size_bytes,
            })
            .collect(),
        game,
    }))
}

#[derive(Deserialize)]
pub struct DownloadQuery {
    /// Index into the manifest's file list (never a path).
    pub file: usize,
}

/// Parse a single HTTP byte range. Returns (start, length).
/// Multi-range requests are rejected with 416: resumes are single-range.
fn parse_range(value: Option<&str>, size: u64) -> Result<(u64, u64), ()> {
    let Some(value) = value else {
        return Ok((0, size));
    };
    let spec = value.strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        return Err(());
    }
    let (first, last) = spec.split_once('-').ok_or(())?;
    if first.is_empty() {
        // Suffix range: last N bytes.
        let suffix: u64 = last.parse().map_err(|_| ())?;
        if suffix == 0 || size == 0 {
            return Err(());
        }
        let len = suffix.min(size);
        return Ok((size - len, len));
    }
    let start: u64 = first.parse().map_err(|_| ())?;
    if start >= size {
        return Err(());
    }
    let end = if last.is_empty() {
        size - 1
    } else {
        last.parse().map_err(|_| ())?
    };
    if end < start {
        return Err(());
    }
    let end = end.min(size - 1);
    Ok((start, end - start + 1))
}

fn range_not_satisfiable(size: u64) -> Response {
    let mut response = err(StatusCode::RANGE_NOT_SATISFIABLE, "range not satisfiable");
    if let Ok(v) = header::HeaderValue::from_str(&format!("bytes */{size}")) {
        response.headers_mut().insert(header::CONTENT_RANGE, v);
    }
    response
}

/// `GET /api/games/{id}/download?file={index}` — one manifest file,
/// streamed, with single-range resume support.
pub async fn download(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<i64>,
    Query(query): Query<DownloadQuery>,
) -> ApiResult<Response> {
    require_token(&state, &headers)?;
    let game = load_game(&state, id).await?;
    let sources = game_sources(&state, &game)?;
    let Some(source) = sources.get(query.file) else {
        return Err(err(StatusCode::NOT_FOUND, "file not found"));
    };
    let size = source.size_bytes;

    let range_header = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_string());
    let (start, length) = match parse_range(range_header.as_deref(), size) {
        Ok(v) => v,
        Err(()) => return Ok(range_not_satisfiable(size)),
    };

    // Re-check at serve time: the canonical path must still be under
    // the canonical root (guards a path swapped in after listing).
    let canonical_root =
        fs::canonicalize(&state.root).map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    let canonical_path = fs::canonicalize(&source.path)
        .ok()
        .filter(|p| p.starts_with(&canonical_root))
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "not found"))?;
    let mut file = tokio::fs::File::open(&canonical_path)
        .await
        .map_err(|_| err(StatusCode::NOT_FOUND, "not found"))?;
    file.seek(std::io::SeekFrom::Start(start))
        .await
        .map_err(|e| internal(&e))?;
    let limited = file.take(length);
    let stream = tokio_util::io::ReaderStream::new(limited);

    let status = if range_header.is_some() {
        StatusCode::PARTIAL_CONTENT
    } else {
        StatusCode::OK
    };
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    let h = response.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/octet-stream"),
    );
    h.insert(
        header::ACCEPT_RANGES,
        header::HeaderValue::from_static("bytes"),
    );
    if let Ok(v) = header::HeaderValue::from_str(&length.to_string()) {
        h.insert(header::CONTENT_LENGTH, v);
    }
    if range_header.is_some() {
        let end = start + length - 1;
        if let Ok(v) = header::HeaderValue::from_str(&format!("bytes {start}-{end}/{size}")) {
            h.insert(header::CONTENT_RANGE, v);
        }
    }
    if game.hash_state == HashState::Done {
        if let Some(sha) = &game.sha256 {
            if let Ok(v) = header::HeaderValue::from_str(&format!("\"{sha}\"")) {
                h.insert(header::ETAG, v);
            }
        }
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::discover;
    use axum::http::Request;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir()
                .join(format!("retro-hub-dl-{name}-{}-{n}", std::process::id()));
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
        tmp: Tmp,
        pool: sqlx::SqlitePool,
        game_id: i64,
        state: crate::AppState,
    }

    async fn fixture(name: &str, token: Option<&str>) -> (axum::Router, Fixture) {
        let tmp = Tmp::new(name);
        let root = tmp.path().join("library");
        fs::create_dir_all(root.join("GOD Game")).expect("mkdir");
        fs::write(root.join("Game.iso"), b"0123456789").expect("iso");
        fs::write(root.join("GOD Game/data0000"), b"AAAA").expect("d0");
        fs::write(root.join("GOD Game/data0001"), b"BB").expect("d1");

        let pool = sqlx::SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        let found = discover(&root).expect("discover");
        db::apply_scan(&pool, &found).await.expect("apply");
        let games = db::list_games(&pool, Some("xbox360")).await.expect("list");
        let game_id = games
            .iter()
            .find(|g| g.title == "Game")
            .expect("iso game")
            .id;

        let state = crate::AppState {
            pool: pool.clone(),
            root,
            token: token.map(str::to_string),
            pairing: crate::pairing::shared_disabled(),
            metadata: std::sync::Arc::new(crate::metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(crate::providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(crate::keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        };
        let app = crate::app(state.clone());
        (
            app,
            Fixture {
                tmp,
                pool,
                game_id,
                state,
            },
        )
    }

    fn request(uri: String, token: Option<&str>, range: Option<&str>) -> Request<Body> {
        let mut builder = Request::builder().uri(uri);
        if let Some(t) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {t}"));
        }
        if let Some(r) = range {
            builder = builder.header(header::RANGE, r);
        }
        builder.body(Body::empty()).expect("request")
    }

    async fn body_bytes(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body")
            .to_vec()
    }

    #[tokio::test]
    async fn bad_or_missing_token_is_unauthorized() {
        let (app, fx) = fixture("auth", Some("secret")).await;
        for token in [None, Some("wrong"), Some("SECRET")] {
            let response = app
                .clone()
                .oneshot(request(
                    format!("/api/games/{}/manifest", fx.game_id),
                    token,
                    None,
                ))
                .await
                .expect("response");
            assert_eq!(
                response.status(),
                StatusCode::UNAUTHORIZED,
                "token: {token:?}"
            );
        }
    }

    #[tokio::test]
    async fn downloads_disabled_when_no_token_configured() {
        let (app, fx) = fixture("notoken", None).await;
        let response = app
            .oneshot(request(
                format!("/api/games/{}/manifest", fx.game_id),
                Some("anything"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn manifest_and_full_download_with_good_token() {
        let (app, fx) = fixture("happy", Some("secret")).await;
        let response = app
            .clone()
            .oneshot(request(
                format!("/api/games/{}/manifest", fx.game_id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let manifest: GameManifest =
            serde_json::from_slice(&body_bytes(response).await).expect("manifest");
        assert_eq!(manifest.files.len(), 1);
        assert_eq!(manifest.files[0].name, "Game.iso");
        assert_eq!(manifest.files[0].size_bytes, 10);
        assert_eq!(manifest.game.hash_state, HashState::Done);
        assert!(manifest.game.sha256.is_some());

        let response = app
            .oneshot(request(
                format!("/api/games/{}/download?file=0", fx.game_id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers().get(header::ACCEPT_RANGES).unwrap(),
            "bytes"
        );
        assert_eq!(body_bytes(response).await, b"0123456789");
    }

    #[tokio::test]
    async fn range_requests_resume_and_validate() {
        let (app, fx) = fixture("range", Some("secret")).await;
        let cases: &[(&str, &[u8], &str)] = &[
            ("bytes=2-5", b"2345", "bytes 2-5/10"),
            ("bytes=7-", b"789", "bytes 7-9/10"),
            ("bytes=-3", b"789", "bytes 7-9/10"),
            ("bytes=0-99", b"0123456789", "bytes 0-9/10"),
        ];
        for (range, expected, content_range) in cases {
            let response = app
                .clone()
                .oneshot(request(
                    format!("/api/games/{}/download?file=0", fx.game_id),
                    Some("secret"),
                    Some(range),
                ))
                .await
                .expect("response");
            assert_eq!(
                response.status(),
                StatusCode::PARTIAL_CONTENT,
                "range {range}"
            );
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .unwrap()
                    .to_str()
                    .unwrap(),
                *content_range,
                "range {range}"
            );
            assert_eq!(body_bytes(response).await, *expected, "range {range}");
        }

        for bad in [
            "bytes=10-",
            "bytes=5-2",
            "bytes=1-2,4-5",
            "items=0-1",
            "bytes=x-",
        ] {
            let response = app
                .clone()
                .oneshot(request(
                    format!("/api/games/{}/download?file=0", fx.game_id),
                    Some("secret"),
                    Some(bad),
                ))
                .await
                .expect("response");
            assert_eq!(
                response.status(),
                StatusCode::RANGE_NOT_SATISFIABLE,
                "range {bad}"
            );
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .unwrap()
                    .to_str()
                    .unwrap(),
                "bytes */10"
            );
        }
    }

    #[tokio::test]
    async fn traversal_row_answers_404() {
        let (app, fx) = fixture("traversal", Some("secret")).await;
        let outside = fx.tmp.path().join("outside.iso");
        fs::write(&outside, b"secret").expect("outside");
        sqlx::query(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('xbox360', 'Escape', '../outside.iso', 'file', 6, 0, NULL, 'deferred')",
        )
        .execute(&fx.pool)
        .await
        .expect("insert escape row");
        let games = db::list_games(&fx.pool, None).await.expect("list");
        let escape_id = games.iter().find(|g| g.title == "Escape").unwrap().id;

        for uri in [
            format!("/api/games/{escape_id}/manifest"),
            format!("/api/games/{escape_id}/download?file=0"),
        ] {
            let response = app
                .clone()
                .oneshot(request(uri.clone(), Some("secret"), None))
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "uri {uri}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlink_escaping_root_answers_404() {
        let (app, fx) = fixture("symlink", Some("secret")).await;
        let outside = fx.tmp.path().join("outside.iso");
        fs::write(&outside, b"secret").expect("outside");
        let root = fx.tmp.path().join("library");
        std::os::unix::fs::symlink(&outside, root.join("Link.iso")).expect("symlink");
        sqlx::query(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('xbox360', 'Link', 'Link.iso', 'file', 6, 0, NULL, 'deferred')",
        )
        .execute(&fx.pool)
        .await
        .expect("insert link row");
        let games = db::list_games(&fx.pool, None).await.expect("list");
        let link_id = games.iter().find(|g| g.title == "Link").unwrap().id;

        let response = app
            .oneshot(request(
                format!("/api/games/{link_id}/manifest"),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlink_inside_folder_game_is_not_listed_or_served() {
        let (app, fx) = fixture("folder-symlink", Some("secret")).await;
        let outside = fx.tmp.path().join("outside.bin");
        fs::write(&outside, b"secret-outside").expect("outside");
        let god_dir = fx.tmp.path().join("library/GOD Game");
        std::os::unix::fs::symlink(&outside, god_dir.join("data0002")).expect("symlink");
        // A symlink to a file inside the library is skipped too: the
        // scanner skips every symlink, so the manifest must match the
        // sources the stored hash covers.
        std::os::unix::fs::symlink(god_dir.join("data0000"), god_dir.join("data0003"))
            .expect("symlink inside");

        let games = db::list_games(&fx.pool, Some("xbox360"))
            .await
            .expect("list");
        let god = games.iter().find(|g| g.title == "GOD Game").expect("god");

        let response = app
            .clone()
            .oneshot(request(
                format!("/api/games/{}/manifest", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let manifest: GameManifest =
            serde_json::from_slice(&body_bytes(response).await).expect("manifest");
        let names: Vec<&str> = manifest.files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec!["data0000", "data0001"]);

        // The symlink would sort third (data0002); it must not be served.
        let response = app
            .clone()
            .oneshot(request(
                format!("/api/games/{}/download?file=2", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        let response = app
            .oneshot(request(
                format!("/api/games/{}/download?file=0", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(body_bytes(response).await, b"AAAA");
    }

    #[tokio::test]
    async fn folder_manifest_lists_files_and_hash_mismatch_is_detectable() {
        let (app, fx) = fixture("folder", Some("secret")).await;
        let games = db::list_games(&fx.pool, Some("xbox360"))
            .await
            .expect("list");
        let god = games.iter().find(|g| g.title == "GOD Game").expect("god");

        let response = app
            .clone()
            .oneshot(request(
                format!("/api/games/{}/manifest", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        let manifest: GameManifest =
            serde_json::from_slice(&body_bytes(response).await).expect("manifest");
        assert_eq!(manifest.files.len(), 2);
        assert_eq!(manifest.files[0].name, "data0000");
        assert_eq!(manifest.files[0].size_bytes, 4);
        assert_eq!(manifest.files[1].name, "data0001");
        assert_eq!(manifest.files[1].size_bytes, 2);

        let response = app
            .clone()
            .oneshot(request(
                format!("/api/games/{}/download?file=1", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(body_bytes(response).await, b"BB");

        let response = app
            .oneshot(request(
                format!("/api/games/{}/download?file=9", god.id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);

        // Tamper after scan (same length): stored hash no longer matches
        // a fresh hash of the bytes — the client's post-download check.
        let iso = fx.tmp.path().join("library/Game.iso");
        fs::write(&iso, b"tampered!!").expect("tamper");
        let games = db::list_games(&fx.pool, Some("xbox360"))
            .await
            .expect("list2");
        let game = games.iter().find(|g| g.title == "Game").expect("game");
        let fresh = hash_sources(&[iso]).expect("fresh hash");
        assert_ne!(game.sha256.as_deref(), Some(fresh.as_str()));
    }

    #[tokio::test]
    async fn deferred_hash_is_filled_in_by_manifest() {
        let (app, fx) = fixture("deferred", Some("secret")).await;
        sqlx::query("UPDATE games SET sha256 = NULL, hash_state = 'deferred' WHERE id = ?")
            .bind(fx.game_id)
            .execute(&fx.pool)
            .await
            .expect("defer");
        let response = app
            .oneshot(request(
                format!("/api/games/{}/manifest", fx.game_id),
                Some("secret"),
                None,
            ))
            .await
            .expect("response");
        let manifest: GameManifest =
            serde_json::from_slice(&body_bytes(response).await).expect("manifest");
        assert_eq!(manifest.game.hash_state, HashState::Done);
        let iso = fx.tmp.path().join("library/Game.iso");
        assert_eq!(
            manifest.game.sha256.as_deref(),
            Some(hash_sources(&[iso]).expect("hash").as_str())
        );
        let game = db::get_game(&fx.pool, fx.game_id)
            .await
            .expect("get")
            .expect("game");
        assert_eq!(game.hash_state, HashState::Done);
    }

    /// Issue #11: a manifest caller that waits on the per-game lock
    /// re-checks hash_state inside the lock and reuses the stored
    /// hash instead of hashing the file again. The sentinel stored
    /// here differs from the file's real hash, so a re-hash would
    /// be visible in the response.
    #[tokio::test]
    async fn waiting_manifest_reuses_hash_stored_behind_lock() {
        let (app, fx) = fixture("deferred-lock-wait", Some("secret")).await;
        sqlx::query("UPDATE games SET sha256 = NULL, hash_state = 'deferred' WHERE id = ?")
            .bind(fx.game_id)
            .execute(&fx.pool)
            .await
            .expect("defer");
        let lock = fx.state.hash_lock(fx.game_id);
        let guard = lock.lock().await;
        let uri = format!("/api/games/{}/manifest", fx.game_id);
        let task = tokio::spawn(async move {
            app.oneshot(request(uri, Some("secret"), None))
                .await
                .expect("response")
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(
            !task.is_finished(),
            "manifest must wait on the per-game lock"
        );
        // Simulate the first caller finishing while this one waits.
        db::set_game_hash(&fx.pool, fx.game_id, "stored-behind-lock")
            .await
            .expect("store sentinel hash");
        drop(guard);
        let response = task.await.expect("manifest task");
        assert_eq!(response.status(), StatusCode::OK);
        let manifest: GameManifest =
            serde_json::from_slice(&body_bytes(response).await).expect("manifest");
        assert_eq!(manifest.game.hash_state, HashState::Done);
        assert_eq!(
            manifest.game.sha256.as_deref(),
            Some("stored-behind-lock"),
            "waiter must reuse the stored hash, not re-hash the file"
        );
    }

    /// Issue #11: two concurrent first manifest calls for the same
    /// deferred game both succeed with the same stored hash.
    #[tokio::test]
    async fn concurrent_first_manifests_share_one_hash() {
        let (app, fx) = fixture("deferred-concurrent", Some("secret")).await;
        sqlx::query("UPDATE games SET sha256 = NULL, hash_state = 'deferred' WHERE id = ?")
            .bind(fx.game_id)
            .execute(&fx.pool)
            .await
            .expect("defer");
        let uri = format!("/api/games/{}/manifest", fx.game_id);
        let fetch = |app: axum::Router, uri: String| {
            tokio::spawn(async move {
                let response = app
                    .oneshot(request(uri, Some("secret"), None))
                    .await
                    .expect("response");
                let status = response.status();
                let bytes = body_bytes(response).await;
                (status, bytes)
            })
        };
        let first = fetch(app.clone(), uri.clone());
        let second = fetch(app, uri);
        let mut manifests = Vec::new();
        for task in [first, second] {
            let (status, bytes) = task.await.expect("manifest task");
            assert_eq!(status, StatusCode::OK);
            manifests.push(serde_json::from_slice::<GameManifest>(&bytes).expect("manifest"));
        }
        let iso = fx.tmp.path().join("library/Game.iso");
        let expected = hash_sources(&[iso]).expect("hash");
        for manifest in &manifests {
            assert_eq!(manifest.game.hash_state, HashState::Done);
            assert_eq!(manifest.game.sha256.as_deref(), Some(expected.as_str()));
        }
        let game = db::get_game(&fx.pool, fx.game_id)
            .await
            .expect("get")
            .expect("game");
        assert_eq!(game.hash_state, HashState::Done);
        assert_eq!(game.sha256.as_deref(), Some(expected.as_str()));
    }
}
