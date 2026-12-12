//! Optional per-game display metadata (issue #21 phase 1): genre,
//! year, developer, description, cover/art images, last-played.
//!
//! The store is a local JSON sidecar keyed by each game's
//! `rel_path` (the stable unique key in the games table):
//!
//! ```json
//! {
//!   "xbox360/MyGame.iso": {
//!     "genre": "Shooter",
//!     "year": 2007,
//!     "developer": "Example Studio",
//!     "description": "One short sentence.",
//!     "cover": "covers/my-game.jpg",
//!     "art": "art/my-game.jpg",
//!     "last_played_unix": 1700000100
//!   }
//! }
//! ```
//!
//! `cover`/`art` are paths relative to the sidecar file's folder.
//! A missing sidecar, a missing entry, or a malformed file never
//! breaks the server: it simply serves games without metadata.
//! No external metadata service is wired up here (phase 2 needs
//! an owner account/licence decision).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use axum::extract::{Path as AxumPath, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use retro_hub_core::Game;
use serde::{Deserialize, Serialize};

use crate::download;
use crate::AppState;

/// Largest image served to the client (covers are a few hundred KB;
/// 4 MiB leaves headroom for wide art without unbounded reads).
pub const MAX_IMAGE_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
pub struct MetadataEntry {
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Image path relative to the sidecar folder.
    #[serde(default)]
    pub cover: Option<String>,
    /// Image path relative to the sidecar folder.
    #[serde(default)]
    pub art: Option<String>,
    #[serde(default)]
    pub last_played_unix: Option<i64>,
}

/// Metadata keyed by `rel_path`, plus the folder image paths are
/// resolved under (the sidecar file's own folder).
#[derive(Debug, Clone, Default)]
pub struct MetadataStore {
    entries: HashMap<String, MetadataEntry>,
    dir: PathBuf,
}

impl MetadataStore {
    /// Load the sidecar at `path`. Missing or malformed files yield
    /// an empty store (logged), never an error.
    pub fn load(path: &Path) -> Self {
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(_) => return MetadataStore::default().with_dir(dir),
        };
        match serde_json::from_str::<HashMap<String, MetadataEntry>>(&text) {
            Ok(entries) => MetadataStore { entries, dir },
            Err(e) => {
                eprintln!(
                    "metadata: cannot parse {} ({e}); serving no metadata",
                    path.display()
                );
                MetadataStore::default().with_dir(dir)
            }
        }
    }

    fn with_dir(mut self, dir: PathBuf) -> Self {
        self.dir = dir;
        self
    }

    #[cfg(test)]
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn get(&self, rel_path: &str) -> Option<&MetadataEntry> {
        self.entries.get(rel_path)
    }

    /// Attach this game's entry, if any. `cover`/`art` become the
    /// internal image endpoint paths (never filesystem paths and
    /// never `http://` URLs); the client fetches the bytes through
    /// the paired channel and turns them into `data:` URLs.
    pub fn apply_to(&self, game: &mut Game) {
        let Some(entry) = self.get(&game.rel_path) else {
            return;
        };
        game.genre = entry.genre.clone();
        game.year = entry.year;
        game.developer = entry.developer.clone();
        game.description = entry.description.clone();
        game.last_played_unix = entry.last_played_unix;
        // An entry with at least one real field counts as matched
        // (S4 needs-attention); an empty entry does not.
        if entry.genre.is_some()
            || entry.year.is_some()
            || entry.developer.is_some()
            || entry.description.is_some()
            || entry.cover.is_some()
            || entry.art.is_some()
        {
            game.metadata_source = Some("sidecar".to_string());
        }
        if entry.cover.is_some() {
            game.cover = Some(format!("/api/games/{}/image/cover", game.id));
            if let Some((path, _)) = self.image_path(&game.rel_path, "cover") {
                game.cover_version = image_version_for(&path);
            }
        }
        if entry.art.is_some() {
            game.art = Some(format!("/api/games/{}/image/art", game.id));
            if let Some((path, _)) = self.image_path(&game.rel_path, "art") {
                game.art_version = image_version_for(&path);
            }
        }
    }

    /// Resolve one image (`"cover"` or `"art"`) for `rel_path` to a
    /// file under the sidecar folder. Anything escaping that folder,
    /// a missing file, or a non-image extension answers `None`.
    pub fn image_path(&self, rel_path: &str, kind: &str) -> Option<(PathBuf, &'static str)> {
        let entry = self.get(rel_path)?;
        let rel = match kind {
            "cover" => entry.cover.as_deref()?,
            "art" => entry.art.as_deref()?,
            _ => return None,
        };
        let mime = mime_for(rel)?;
        let root = std::fs::canonicalize(&self.dir).ok()?;
        let candidate = root.join(rel);
        let canonical = std::fs::canonicalize(&candidate).ok()?;
        if !canonical.starts_with(&root) || !canonical.is_file() {
            return None;
        }
        Some((canonical, mime))
    }
}

/// Extensions an applied manual cover may carry (issue #7 cover
/// slice), matching `keyless::sniff_image` exactly: the stored
/// pointer is re-checked against this list before any file is
/// touched, so a tampered row cannot point elsewhere.
pub(crate) const MANUAL_COVER_EXTS: [&str; 3] = ["png", "jpg", "webp"];

/// The server-chosen file name for one game's manual cover.
pub(crate) fn manual_cover_file_name(game_id: i64, ext: &str) -> Option<String> {
    if MANUAL_COVER_EXTS.contains(&ext) {
        Some(format!("{game_id}.{ext}"))
    } else {
        None
    }
}

/// Resolve a stored manual-cover pointer to a real file under
/// `dir` (canonicalized, size-capped like every served image).
pub(crate) fn resolve_manual_cover(
    dir: &Path,
    row: &crate::db::CoverOverride,
) -> Option<(PathBuf, &'static str)> {
    let file_name = manual_cover_file_name(row.game_id, &row.ext)?;
    let mime = mime_for(&file_name)?;
    let root = std::fs::canonicalize(dir).ok()?;
    let canonical = std::fs::canonicalize(root.join(file_name)).ok()?;
    if !canonical.starts_with(&root) || !canonical.is_file() {
        return None;
    }
    if std::fs::metadata(&canonical).map(|m| m.len()).unwrap_or(0) > MAX_IMAGE_BYTES {
        return None;
    }
    Some((canonical, mime))
}

/// Point `game.cover` at the manual override when its file really
/// resolves; returns whether it did. The version marker tracks
/// the manual file, so applying/removing busts client caches.
pub(crate) fn apply_manual_cover(
    game: &mut Game,
    dir: &Path,
    row: &crate::db::CoverOverride,
) -> bool {
    let Some((path, _)) = resolve_manual_cover(dir, row) else {
        return false;
    };
    game.cover = Some(format!("/api/games/{}/image/cover", game.id));
    game.cover_version = image_version_for(&path);
    true
}

/// Load one game's manual-cover pointer and resolve its file.
pub(crate) async fn manual_cover_image(
    pool: &sqlx::SqlitePool,
    dir: &Path,
    game_id: i64,
) -> Option<(PathBuf, &'static str)> {
    let row = crate::db::load_cover_override(pool, game_id).await.ok()??;
    resolve_manual_cover(dir, &row)
}

/// Cache marker for one image file (issue #68): modification
/// time plus size, so a file replaced on disk at the same path
/// produces a different marker (a same-size replacement still
/// changes the mtime; a same-mtime rewrite changes the size).
/// `None` when the path cannot be stat'ed as a file.
pub(crate) fn image_version_for(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .unwrap_or_default();
    Some(format!(
        "{}:{}:{}",
        modified.as_secs(),
        modified.subsec_nanos(),
        meta.len()
    ))
}

/// Content type for an image path, by extension (allow-list only).
pub fn mime_for(path: &str) -> Option<&'static str> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else if lower.ends_with(".png") {
        Some("image/png")
    } else if lower.ends_with(".webp") {
        Some("image/webp")
    } else if lower.ends_with(".gif") {
        Some("image/gif")
    } else if lower.ends_with(".avif") {
        Some("image/avif")
    } else {
        None
    }
}

fn err(status: StatusCode) -> Response {
    (status, "not found").into_response()
}

/// `GET /api/games/{id}/image/{kind}` where kind is `cover` or
/// `art`. Same bearer token as manifest/download (the paired
/// channel); the client turns the bytes into a `data:` URL, so the
/// bytes never reach the web view as a server URL.
pub async fn game_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((id, kind)): AxumPath<(i64, String)>,
) -> Response {
    serve_image(state, headers, id, kind, true).await
}

/// `GET /admin/games/{id}/image/{kind}`: the same capped bytes for
/// the read-only admin UI (issue #38, S4), with the same posture
/// as the unauthenticated detail endpoint until S6 login lands.
/// The paired client endpoint above keeps its token requirement.
pub async fn admin_game_image(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((id, kind)): AxumPath<(i64, String)>,
) -> Response {
    serve_image(state, headers, id, kind, false).await
}

async fn serve_image(
    state: AppState,
    headers: HeaderMap,
    id: i64,
    kind: String,
    require_token: bool,
) -> Response {
    if kind != "cover" && kind != "art" {
        return err(StatusCode::NOT_FOUND);
    }
    if require_token {
        if let Err(response) = download::require_token(&state, &headers) {
            return response;
        }
    }
    let game = match crate::db::get_game(&state.pool, id).await {
        Ok(Some(game)) => game,
        Ok(None) => return err(StatusCode::NOT_FOUND),
        Err(e) => {
            eprintln!("metadata: game lookup failed: {e}");
            return err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    // An applied manual cover (issue #7) wins for the cover
    // kind; then sidecar (existing #21 behavior), then the S4
    // keyless cover cache.
    let manual = if kind == "cover" {
        manual_cover_image(&state.pool, &state.manual_covers_dir, game.id).await
    } else {
        None
    };
    let found = match manual {
        Some(found) => Some(found),
        None => match state.metadata.image_path(&game.rel_path, &kind) {
            Some(found) => Some(found),
            None => {
                state
                    .keyless
                    .cover_image(&state.pool, &game.rel_path, &kind)
                    .await
            }
        },
    };
    let Some((path, mime)) = found else {
        return err(StatusCode::NOT_FOUND);
    };
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > MAX_IMAGE_BYTES {
        eprintln!(
            "metadata: image {} too large ({size} bytes)",
            path.display()
        );
        return err(StatusCode::NOT_FOUND);
    }
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(_) => return err(StatusCode::NOT_FOUND),
    };
    let mut response = Response::new(axum::body::Body::from(bytes));
    if let Ok(value) = axum::http::HeaderValue::from_str(mime) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    if let Ok(value) = axum::http::HeaderValue::from_str("private, max-age=3600") {
        response.headers_mut().insert(header::CACHE_CONTROL, value);
    }
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir()
                .join(format!("retro-hub-meta-{name}-{}-{n}", std::process::id()));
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

    const SIDECAR: &str = r#"{
        "xbox360/Full.iso": {
            "genre": "Shooter", "year": 2007, "developer": "Example Studio",
            "description": "One short sentence.",
            "cover": "covers/full.jpg", "art": "art/full.png",
            "last_played_unix": 1700000100
        },
        "xbox360/Sparse.iso": { "genre": "Puzzle" }
    }"#;

    fn store_with_images(tmp: &Tmp) -> MetadataStore {
        fs::create_dir_all(tmp.path().join("covers")).expect("covers");
        fs::create_dir_all(tmp.path().join("art")).expect("art");
        // Generated placeholder bytes (not real artwork).
        fs::write(tmp.path().join("covers/full.jpg"), b"fake-jpeg").expect("cover");
        fs::write(tmp.path().join("art/full.png"), b"fake-png").expect("art");
        fs::write(tmp.path().join("metadata.json"), SIDECAR).expect("sidecar");
        MetadataStore::load(&tmp.path().join("metadata.json"))
    }

    #[test]
    fn sidecar_fills_full_entry_and_leaves_missing_game_bare() {
        let tmp = Tmp::new("load");
        let store = store_with_images(&tmp);

        let mut full = Game {
            id: 7,
            system_id: "xbox360".to_string(),
            title: "Full".to_string(),
            rel_path: "xbox360/Full.iso".to_string(),
            kind: retro_hub_core::GameKind::File,
            size_bytes: 1,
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
        };
        store.apply_to(&mut full);
        assert_eq!(full.genre.as_deref(), Some("Shooter"));
        assert_eq!(full.year, Some(2007));
        assert_eq!(full.developer.as_deref(), Some("Example Studio"));
        assert_eq!(full.description.as_deref(), Some("One short sentence."));
        assert_eq!(full.last_played_unix, Some(1_700_000_100));
        // Endpoint paths only: no filesystem path, no http URL.
        assert_eq!(full.cover.as_deref(), Some("/api/games/7/image/cover"));
        assert_eq!(full.art.as_deref(), Some("/api/games/7/image/art"));

        let (cover_path, mime) = store
            .image_path("xbox360/Full.iso", "cover")
            .expect("cover resolves");
        assert_eq!(mime, "image/jpeg");
        assert_eq!(fs::read(&cover_path).expect("read"), b"fake-jpeg");
        let (_, art_mime) = store
            .image_path("xbox360/Full.iso", "art")
            .expect("art resolves");
        assert_eq!(art_mime, "image/png");

        // Sparse entry: only genre; no cover/art invented.
        let mut sparse = full.clone();
        sparse.id = 8;
        sparse.rel_path = "xbox360/Sparse.iso".to_string();
        sparse.genre = None;
        sparse.cover = None;
        sparse.art = None;
        store.apply_to(&mut sparse);
        assert_eq!(sparse.genre.as_deref(), Some("Puzzle"));
        assert_eq!(sparse.cover, None);
        assert_eq!(sparse.art, None);
        assert!(store.image_path("xbox360/Sparse.iso", "cover").is_none());

        // Unknown game: untouched.
        let mut bare = full.clone();
        bare.rel_path = "xbox360/Other.iso".to_string();
        bare.genre = None;
        bare.cover = None;
        bare.art = None;
        store.apply_to(&mut bare);
        assert_eq!(bare.genre, None);
        assert_eq!(bare.cover, None);
    }

    /// Issue #68: the version marker must change when the cover
    /// file is replaced at the same path (every games-table
    /// field stays identical), and stay put when it is not. If
    /// `apply_to` stops stamping the marker, this fails.
    #[test]
    fn image_version_changes_when_cover_file_replaced() {
        let tmp = Tmp::new("version");
        let store = store_with_images(&tmp);
        let mut game = Game {
            id: 7,
            system_id: "xbox360".to_string(),
            title: "Full".to_string(),
            rel_path: "xbox360/Full.iso".to_string(),
            kind: retro_hub_core::GameKind::File,
            size_bytes: 1,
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
        };
        store.apply_to(&mut game);
        let before = game.cover_version.clone().expect("cover version");
        let art_before = game.art_version.clone().expect("art version");
        // Unchanged file: re-listing reproduces the same marker.
        let mut again = game.clone();
        again.cover = None;
        again.art = None;
        again.cover_version = None;
        again.art_version = None;
        store.apply_to(&mut again);
        assert_eq!(again.cover_version.as_deref(), Some(before.as_str()));
        assert_eq!(again.art_version.as_deref(), Some(art_before.as_str()));

        // Replace the cover bytes (different size) at the same path.
        fs::write(tmp.path().join("covers/full.jpg"), b"replaced-jpeg-bytes")
            .expect("replaced cover");
        let mut replaced = game.clone();
        replaced.cover = None;
        replaced.cover_version = None;
        store.apply_to(&mut replaced);
        assert_ne!(
            replaced.cover_version.as_deref(),
            Some(before.as_str()),
            "replaced cover file must change the version marker"
        );
        // Only-art/game fields are untouched by a cover swap.
        assert_eq!(replaced.cover.as_deref(), game.cover.as_deref());
        assert!(image_version_for(&tmp.path().join("covers/nope.jpg")).is_none());
    }

    #[test]
    fn missing_and_malformed_sidecars_tolerate_to_empty_store() {
        let tmp = Tmp::new("tolerate");
        let missing = MetadataStore::load(&tmp.path().join("nope.json"));
        assert!(missing.get("xbox360/Full.iso").is_none());

        fs::write(tmp.path().join("metadata.json"), "{not json").expect("write");
        let broken = MetadataStore::load(&tmp.path().join("metadata.json"));
        assert!(broken.get("xbox360/Full.iso").is_none());
    }

    #[test]
    fn image_paths_cannot_escape_the_sidecar_folder() {
        let tmp = Tmp::new("escape");
        fs::write(
            tmp.path().parent().unwrap().join("escape-meta-probe.jpg"),
            b"x",
        )
        .ok();
        let outside = tmp.path().join("../escape-meta-probe.jpg");
        let sidecar = format!(
            r#"{{"xbox360/Full.iso": {{"cover": {:?}, "art": "covers/missing.jpg"}},"xbox360/Evil.iso": {{"cover": "evil.txt"}}}}"#,
            outside.to_string_lossy().replace('\\', "/")
        );
        fs::create_dir_all(tmp.path().join("covers")).expect("covers");
        fs::write(tmp.path().join("evil.txt"), b"nope").expect("txt");
        fs::write(tmp.path().join("metadata.json"), sidecar).expect("sidecar");
        let store = MetadataStore::load(&tmp.path().join("metadata.json"));
        assert!(
            store.image_path("xbox360/Full.iso", "cover").is_none(),
            "escaping/absolute image path must not resolve"
        );
        assert!(
            store.image_path("xbox360/Full.iso", "art").is_none(),
            "missing image must not resolve"
        );
        assert!(
            store.image_path("xbox360/Evil.iso", "cover").is_none(),
            "non-image extension must not resolve"
        );
        assert!(store.image_path("xbox360/Full.iso", "banner").is_none());
    }
}
