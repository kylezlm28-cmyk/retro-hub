//! Read-only admin data (issue #85, ADMIN-V4-SCOPE group B).
//!
//! Additive GET endpoints and fields only: no writes, no new
//! outbound network calls, and nothing here ever exposes a key
//! or secret (provider status reports enabled/keyed booleans
//! only, from the config the server already holds). The game
//! detail response keeps its existing `{game, files}` shape and
//! gains top-level `provenance`, `verification` and `media`
//! fields, so the Windows client (which reads the same shape)
//! is unaffected: unknown JSON fields are ignored there.

use axum::extract::{Extension, Path as AxumPath, State};
use axum::response::IntoResponse as _;
use axum::Json;
use retro_hub_core::{Game, GameManifest};
use serde::{Deserialize, Serialize};

use crate::keyless::CacheRow;
use crate::AppState;

/// One provider's status for the admin status card. `keyed` says
/// whether a credential is configured; the credential itself is
/// never part of this shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProviderStatus {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub keyed: bool,
    pub status: String,
}

/// Where each display field on a game detail came from, in the
/// same merge order `game_detail` applies (sidecar, then keyless,
/// then Wikidata). A field is absent when no source filled it;
/// absent is never reported as filled or verified.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct FieldProvenance {
    /// Only ever "manual": no provider rewrites the scanned
    /// title, so absence means the scan-derived title stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
}

/// Verification derived only from the game's real hash state:
/// `verified` requires a completed hash with a sha256 present.
/// Anything else (deferred, or done without a hash) is
/// `unverified`; missing data is never reported as verified.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verification {
    pub state: String,
    pub hash_state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// One media kind the server really holds today. The kind list
/// is ready for manual/guide/screenshots/soundtrack later, but
/// only kinds with a real store are ever emitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MediaItem {
    pub kind: String,
    pub present: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// The detail response: the existing manifest shape flattened at
/// the top level, plus the additive issue #85 fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameDetailResponse {
    #[serde(flatten)]
    pub manifest: GameManifest,
    pub provenance: FieldProvenance,
    pub verification: Verification,
    pub media: Vec<MediaItem>,
}

fn verification_for(game: &Game) -> Verification {
    let verified = game.hash_state == retro_hub_core::HashState::Done && game.sha256.is_some();
    Verification {
        state: if verified { "verified" } else { "unverified" }.to_string(),
        hash_state: game.hash_state.as_str().to_string(),
        // Issue #90 item 2: the verification hash is reported
        // only under the verified state. A stale stored hash
        // while unverified (deferred, or done-without-hash is
        // impossible here) is omitted from this object; the
        // admin UI renders a hash only when verified, so both
        // sides stay consistent. The game's own `sha256` field
        // in the manifest is untouched (additive-only change).
        sha256: if verified { game.sha256.clone() } else { None },
    }
}

/// Build provenance/media for a game after the normal merges have
/// run. `keyless_row` is the fresh row `apply_cached` would use
/// (already guarded by enabled/hit/freshness), `online_entry` the
/// cached Wikidata hit when enabled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn detail_extras(
    state: &AppState,
    game: &Game,
    keyless_row: Option<&CacheRow>,
    online_entry: Option<&crate::metadata::MetadataEntry>,
    manual: Option<&crate::db::MetadataOverride>,
    manual_cover_present: bool,
) -> (FieldProvenance, Verification, Vec<MediaItem>) {
    let sidecar = state.metadata.get(&game.rel_path);
    let keyless_source = keyless_row.map(|row| row.source.clone());
    // A manual override (issue #7) is the source the user sees
    // for that field, ahead of every provider merge.
    let text_source =
        |in_manual: bool, in_sidecar: bool, in_keyless: bool, in_online: bool| -> Option<String> {
            if in_manual {
                Some("manual".to_string())
            } else if in_sidecar {
                Some("sidecar".to_string())
            } else if in_keyless {
                keyless_source.clone()
            } else if in_online {
                Some("wikidata".to_string())
            } else {
                None
            }
        };
    // Image provenance/media only claim a file that really
    // resolves now: a sidecar entry whose file is gone fills
    // nothing, and neither does an evicted keyless cover/art.
    let sidecar_cover = state.metadata.image_path(&game.rel_path, "cover").is_some();
    let sidecar_art = state.metadata.image_path(&game.rel_path, "art").is_some();
    let keyless_cover = keyless_row.is_some_and(|r| state.keyless.cover_file_ok(r));
    let keyless_art = keyless_row.is_some_and(|r| state.keyless.art_file_ok(r));
    let provenance = FieldProvenance {
        title: manual
            .is_some_and(|o| o.title.is_some())
            .then(|| "manual".to_string()),
        genre: text_source(
            manual.is_some_and(|o| o.genre.is_some()),
            sidecar.is_some_and(|e| e.genre.is_some()),
            keyless_row.is_some_and(|r| r.genre.is_some()),
            online_entry.is_some_and(|e| e.genre.is_some()),
        ),
        year: text_source(
            manual.is_some_and(|o| o.year.is_some()),
            sidecar.is_some_and(|e| e.year.is_some()),
            keyless_row.is_some_and(|r| r.year.is_some()),
            online_entry.is_some_and(|e| e.year.is_some()),
        ),
        developer: text_source(
            manual.is_some_and(|o| o.developer.is_some()),
            sidecar.is_some_and(|e| e.developer.is_some()),
            keyless_row.is_some_and(|r| r.developer.is_some()),
            online_entry.is_some_and(|e| e.developer.is_some()),
        ),
        description: text_source(
            manual.is_some_and(|o| o.description.is_some()),
            sidecar.is_some_and(|e| e.description.is_some()),
            keyless_row.is_some_and(|r| r.description.is_some()),
            online_entry.is_some_and(|e| e.description.is_some()),
        ),
        // Keyless images are labelled "libretro", not the
        // matcher source (Hasheous/DAT): the matcher only
        // identifies the game, while the image bytes always
        // come from libretro-thumbnails. Text fields above
        // keep the matcher source.
        cover: if manual_cover_present {
            Some("manual".to_string())
        } else if sidecar_cover {
            Some("sidecar".to_string())
        } else if keyless_cover {
            Some("libretro".to_string())
        } else {
            None
        },
        // Art follows the same sources as the cover, including
        // the keyless background art (#138): previously only a
        // sidecar art was reported, so libretro-sourced art
        // showed no source and media said absent.
        art: if sidecar_art {
            Some("sidecar".to_string())
        } else if keyless_art {
            Some("libretro".to_string())
        } else {
            None
        },
    };

    // Media reports only files that really resolve on disk now.
    let cover_present = manual_cover_present || sidecar_cover || keyless_cover;
    let art_present = sidecar_art || keyless_art;
    let media = vec![
        MediaItem {
            kind: "cover".to_string(),
            present: cover_present,
            path: if cover_present {
                game.cover.clone()
            } else {
                None
            },
        },
        MediaItem {
            kind: "art".to_string(),
            present: art_present,
            path: if art_present { game.art.clone() } else { None },
        },
    ];

    (provenance, verification_for(game), media)
}

/// The provider list for `GET /admin/api/providers`, from the
/// config the server already holds. No key material exists in
/// this shape, and no provider is queried.
pub fn provider_statuses(state: &AppState) -> Vec<ProviderStatus> {
    let online = state.online.enabled();
    let keyless = state.keyless.enabled();
    // Only providers that really exist in this codebase are
    // listed: Wikidata (online text facts), Libretro thumbnails
    // (covers and background art) and Hasheous (hash lookup),
    // the last two behind the one keyless matcher. Services
    // with no implementation here are not advertised at all.
    vec![
        ProviderStatus {
            id: "wikidata".to_string(),
            name: "Wikidata".to_string(),
            enabled: online,
            keyed: false,
            status: if online {
                "Enabled; no account or key needed".to_string()
            } else {
                "Disabled (set RETRO_HUB_METADATA_ONLINE=1 to enable)".to_string()
            },
        },
        ProviderStatus {
            id: "libretro".to_string(),
            name: "Libretro thumbnails".to_string(),
            enabled: keyless,
            keyed: false,
            status: if keyless {
                "Enabled via keyless matching (covers and art); no key needed".to_string()
            } else {
                "Disabled (set RETRO_HUB_METADATA_KEYLESS=1 to enable)".to_string()
            },
        },
        ProviderStatus {
            id: "hasheous".to_string(),
            name: "Hasheous".to_string(),
            enabled: keyless,
            keyed: false,
            status: if keyless {
                "Enabled via keyless matching; keyless lookup, no key".to_string()
            } else {
                "Disabled (set RETRO_HUB_METADATA_KEYLESS=1 to enable)".to_string()
            },
        },
    ]
}

/// `GET /admin/api/providers` — provider status, read-only like
/// the rest of the admin surface (open until admin auth, S6).
pub async fn providers(
    State(state): State<AppState>,
) -> Result<Json<Vec<ProviderStatus>>, (axum::http::StatusCode, String)> {
    Ok(Json(provider_statuses(&state)))
}

// --- Manual metadata overrides (issue #7, first write slice) ---
//
// Display-only corrections stored in `game_metadata_overrides`:
// title/genre/year/developer/description the admin typed in.
// They overlay the scanned/provider values at read time and are
// reversible (DELETE restores the originals); ROM files, hashes
// and saves are never touched. Writes sit behind the admin
// session guard (route layer in main.rs) plus the double-submit
// CSRF check in the handlers below.

/// The five correctable display fields, as JSON. Absent or null
/// means "no override for this field"; an empty string is
/// cleaned to null by validation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetadataFields {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MetadataOverrideResponse {
    pub game_id: i64,
    /// Values without the manual override (scanned + providers).
    pub original: MetadataFields,
    /// The stored override, or null when there is none.
    #[serde(rename = "override")]
    pub override_: Option<MetadataFields>,
    /// What the panel and the client show now.
    pub effective: MetadataFields,
}

fn fields_of(game: &Game) -> MetadataFields {
    MetadataFields {
        title: Some(game.title.clone()),
        genre: game.genre.clone(),
        year: game.year,
        developer: game.developer.clone(),
        description: game.description.clone(),
    }
}

fn fields_of_override(o: &crate::db::MetadataOverride) -> MetadataFields {
    MetadataFields {
        title: o.title.clone(),
        genre: o.genre.clone(),
        year: o.year,
        developer: o.developer.clone(),
        description: o.description.clone(),
    }
}

fn clean_text(
    value: Option<String>,
    name: &str,
    max_chars: usize,
    allow_newline: bool,
) -> Result<Option<String>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > max_chars {
        return Err(format!("{name} is too long"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() && !(allow_newline && c == '\n'))
    {
        return Err(format!("{name} contains control characters"));
    }
    Ok(Some(trimmed.to_string()))
}

/// Validate and clean a PUT body into an override row (issue #7).
/// Pure so the rules are unit-testable without a router.
fn validate_override(
    body: MetadataFields,
    game_id: i64,
    now: i64,
) -> Result<crate::db::MetadataOverride, String> {
    let year = match body.year {
        Some(y) if !(1900..=2100).contains(&y) => {
            return Err("year must be between 1900 and 2100".to_string());
        }
        other => other,
    };
    Ok(crate::db::MetadataOverride {
        game_id,
        title: clean_text(body.title, "title", 256, false)?,
        genre: clean_text(body.genre, "genre", 128, false)?,
        year,
        developer: clean_text(body.developer, "developer", 128, false)?,
        description: clean_text(body.description, "description", 4096, true)?,
        updated_unix: now,
    })
}

fn override_is_empty(o: &crate::db::MetadataOverride) -> bool {
    o.title.is_none()
        && o.genre.is_none()
        && o.year.is_none()
        && o.developer.is_none()
        && o.description.is_none()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn err_response(status: axum::http::StatusCode, message: &str) -> axum::response::Response {
    (status, message.to_string()).into_response()
}

/// The game with provider merges applied but NO manual override:
/// what the corrected fields fall back to. Mirrors the merge
/// order of `game_detail` in main.rs.
async fn merged_original(state: &AppState, game: &mut Game) {
    state.metadata.apply_to(game);
    if state.keyless.enabled() {
        if let Ok(rows) = crate::keyless::load_rows(&state.pool).await {
            state.keyless.apply_cached(&rows, game);
        }
    }
    state.online.apply_cached(game);
}

async fn override_response(
    state: &AppState,
    id: i64,
) -> Result<Json<MetadataOverrideResponse>, axum::response::Response> {
    let mut original_game = crate::db::get_game_raw(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("metadata override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .ok_or_else(|| err_response(axum::http::StatusCode::NOT_FOUND, "game not found"))?;
    merged_original(state, &mut original_game).await;
    let stored = crate::db::load_override(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("metadata override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    let mut effective_game = original_game.clone();
    if let Some(o) = &stored {
        crate::db::apply_override(&mut effective_game, o);
    }
    Ok(Json(MetadataOverrideResponse {
        game_id: id,
        original: fields_of(&original_game),
        override_: stored.as_ref().map(fields_of_override),
        effective: fields_of(&effective_game),
    }))
}

/// `GET /admin/api/games/{id}/metadata-override` — original,
/// override and effective display fields for the edit form.
pub async fn get_metadata_override(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<MetadataOverrideResponse>, axum::response::Response> {
    override_response(&state, id).await
}

/// `PUT /admin/api/games/{id}/metadata-override` — replace the
/// manual override (full replacement: a field left empty/null
/// clears that field's override). An all-empty body deletes the
/// override, like restore-original. Session + CSRF required
/// (in addition to the route guard's session check).
pub async fn put_metadata_override(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<i64>,
    Json(body): Json<MetadataFields>,
) -> Result<Json<MetadataOverrideResponse>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    if crate::db::get_game_raw(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("metadata override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .is_none()
    {
        return Err(err_response(
            axum::http::StatusCode::NOT_FOUND,
            "game not found",
        ));
    }
    let cleaned = validate_override(body, id, now_unix())
        .map_err(|e| err_response(axum::http::StatusCode::BAD_REQUEST, &e))?;
    let write = if override_is_empty(&cleaned) {
        crate::db::delete_override(&state.pool, id).await
    } else {
        crate::db::upsert_override(&state.pool, &cleaned).await
    };
    write.map_err(|e| {
        eprintln!("metadata override write failed: {e}");
        err_response(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error",
        )
    })?;
    override_response(&state, id).await
}

/// `DELETE /admin/api/games/{id}/metadata-override` — restore
/// the original values by removing the override row.
pub async fn delete_metadata_override(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<MetadataOverrideResponse>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    if crate::db::get_game_raw(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("metadata override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .is_none()
    {
        return Err(err_response(
            axum::http::StatusCode::NOT_FOUND,
            "game not found",
        ));
    }
    crate::db::delete_override(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("metadata override delete failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    override_response(&state, id).await
}

// --- Applied manual covers (issue #7 cover slice) ---
//
// An admin-chosen image per game, stored as `<game_id>.<ext>`
// under the manual-covers dir (sibling of the keyless cache, so
// cache eviction can never remove it) and pointed to by
// `game_cover_overrides`. It wins over sidecar/provider covers
// at read time; removing it restores the original cover exactly
// as if it had never been applied. ROM files and saves are
// never touched. Writes sit behind the admin session guard
// (route layer in main.rs) plus the double-submit CSRF check.

/// What the panel needs to show the cover controls' state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoverOverrideResponse {
    pub game_id: i64,
    /// A manual cover file really resolves right now.
    pub manual: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_unix: Option<i64>,
}

/// Validate one uploaded cover: non-empty, within the served
/// image cap, magic bytes of a PNG/JPEG/WebP, and a declared
/// Content-Type (when sent) matching those bytes. Pure so the
/// rules are unit-testable without a router.
fn validate_cover_upload(
    bytes: &[u8],
    content_type: Option<&str>,
) -> Result<(&'static str, &'static str), String> {
    if bytes.is_empty() {
        return Err("cover image is empty".to_string());
    }
    if bytes.len() as u64 > crate::metadata::MAX_IMAGE_BYTES {
        return Err(format!(
            "cover image is too large (max {} bytes)",
            crate::metadata::MAX_IMAGE_BYTES
        ));
    }
    let Some((ext, mime)) = crate::keyless::sniff_image(bytes) else {
        return Err("cover must be a PNG, JPEG, or WebP image".to_string());
    };
    if let Some(declared) = content_type {
        let declared = declared
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let matches = declared == mime || (mime == "image/jpeg" && declared == "image/jpg");
        if !declared.is_empty() && !matches {
            return Err("content type does not match the image bytes".to_string());
        }
    }
    Ok((ext, mime))
}

/// Write the manual cover file (tmp + rename, like the keyless
/// store) and drop this game's other-extension files.
fn write_cover_file(
    dir: &std::path::Path,
    game_id: i64,
    ext: &str,
    bytes: &[u8],
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let file_name = crate::metadata::manual_cover_file_name(game_id, ext)
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad ext"))?;
    let tmp = dir.join(format!("{file_name}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, dir.join(&file_name))?;
    for other in crate::metadata::MANUAL_COVER_EXTS {
        if other != ext {
            if let Some(name) = crate::metadata::manual_cover_file_name(game_id, other) {
                let _ = std::fs::remove_file(dir.join(name));
            }
        }
    }
    Ok(())
}

fn remove_cover_files(dir: &std::path::Path, game_id: i64) {
    for ext in crate::metadata::MANUAL_COVER_EXTS {
        if let Some(name) = crate::metadata::manual_cover_file_name(game_id, ext) {
            let _ = std::fs::remove_file(dir.join(name));
        }
    }
}

async fn cover_game_exists(state: &AppState, id: i64) -> Result<(), axum::response::Response> {
    let exists = crate::db::get_game_raw(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("cover override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .is_some();
    if exists {
        Ok(())
    } else {
        Err(err_response(
            axum::http::StatusCode::NOT_FOUND,
            "game not found",
        ))
    }
}

async fn cover_response(
    state: &AppState,
    id: i64,
) -> Result<Json<CoverOverrideResponse>, axum::response::Response> {
    let row = crate::db::load_cover_override(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("cover override load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    // `manual` reports what the user actually sees: the pointer
    // counts only when its file really resolves.
    let resolved = row
        .as_ref()
        .filter(|r| crate::metadata::resolve_manual_cover(&state.manual_covers_dir, r).is_some());
    Ok(Json(CoverOverrideResponse {
        game_id: id,
        manual: resolved.is_some(),
        mime: resolved.map(|r| r.mime.clone()),
        size_bytes: resolved.map(|r| r.size_bytes),
        updated_unix: resolved.map(|r| r.updated_unix),
    }))
}

/// `GET /admin/api/games/{id}/cover` — whether an applied manual
/// cover is in effect for this game.
pub async fn get_cover_override(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<CoverOverrideResponse>, axum::response::Response> {
    cover_game_exists(&state, id).await?;
    cover_response(&state, id).await
}

/// `PUT /admin/api/games/{id}/cover` — apply an uploaded image
/// (raw body, PNG/JPEG/WebP, capped at the served-image limit)
/// as this game's cover. Session + CSRF required.
pub async fn put_cover_override(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<i64>,
    body: axum::body::Bytes,
) -> Result<Json<CoverOverrideResponse>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    cover_game_exists(&state, id).await?;
    let declared = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let (ext, mime) = validate_cover_upload(&body, declared)
        .map_err(|e| err_response(axum::http::StatusCode::BAD_REQUEST, &e))?;
    let size_bytes = body.len() as i64;
    let dir = state.manual_covers_dir.clone();
    tokio::task::spawn_blocking(move || write_cover_file(&dir, id, ext, &body))
        .await
        .map_err(|e| {
            eprintln!("cover write task failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .map_err(|e| {
            eprintln!("cover write failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "could not store the cover image",
            )
        })?;
    let row = crate::db::CoverOverride {
        game_id: id,
        ext: ext.to_string(),
        mime: mime.to_string(),
        size_bytes,
        updated_unix: now_unix(),
    };
    if let Err(e) = crate::db::upsert_cover_override(&state.pool, &row).await {
        eprintln!("cover override write failed: {e}");
        remove_cover_files(&state.manual_covers_dir, id);
        return Err(err_response(
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error",
        ));
    }
    cover_response(&state, id).await
}

/// `DELETE /admin/api/games/{id}/cover` — remove the applied
/// manual cover, restoring the original provider/sidecar cover.
/// Session + CSRF required.
pub async fn delete_cover_override(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<CoverOverrideResponse>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    cover_game_exists(&state, id).await?;
    crate::db::delete_cover_override(&state.pool, id)
        .await
        .map_err(|e| {
            eprintln!("cover override delete failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    remove_cover_files(&state.manual_covers_dir, id);
    cover_response(&state, id).await
}

// --- Per-machine system visibility (issue #7 slice 1) ---
//
// Machines are known by the id the paired client presents
// (`x-machine-id`, same validation as the saves channel).
// `selection` absent = no admin choice stored (all systems,
// the historical default); a stored list restricts that
// machine's games listing to those systems. Reads need the
// admin session (route guard in main.rs); writes also need
// the CSRF check. Nothing here touches pairing/token auth.

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MachineResponse {
    pub id: String,
    /// The stored selection, or null when none is stored.
    pub selection: Option<Vec<String>>,
    /// What the machine sees now: the selection, or every
    /// registered system when no selection is stored.
    pub allowed: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineSystemsBody {
    pub systems: Vec<String>,
}

async fn machines_response(
    state: &AppState,
) -> Result<Json<Vec<MachineResponse>>, axum::response::Response> {
    let all_ids: Vec<String> = crate::db::list_systems(&state.pool)
        .await
        .map(|systems| systems.into_iter().map(|s| s.id).collect())
        .map_err(|e| {
            eprintln!("machine list load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    let rows = crate::db::load_all_machines(&state.pool)
        .await
        .map_err(|e| {
            eprintln!("machine list load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    Ok(Json(
        rows.into_iter()
            .map(|row| {
                let selection = match &row.selection {
                    crate::db::MachineSelection::None => None,
                    crate::db::MachineSelection::Selected(ids) => Some(ids.clone()),
                };
                MachineResponse {
                    allowed: selection.clone().unwrap_or_else(|| all_ids.clone()),
                    id: row.machine_id,
                    selection,
                }
            })
            .collect(),
    ))
}

/// `GET /admin/api/machines` — known machines and their
/// stored system selections.
pub async fn list_machines(
    State(state): State<AppState>,
) -> Result<Json<Vec<MachineResponse>>, axum::response::Response> {
    machines_response(&state).await
}

fn machine_id_or_400(id: &str) -> Result<(), axum::response::Response> {
    if crate::saves::valid_id(id) {
        Ok(())
    } else {
        Err(err_response(
            axum::http::StatusCode::BAD_REQUEST,
            "invalid machine id",
        ))
    }
}

/// `PUT /admin/api/machines/{id}/systems` — store the shown
/// systems for one machine (empty list = sees none). Unknown
/// system ids are refused and change nothing. Session + CSRF.
pub async fn put_machine_systems(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<String>,
    Json(body): Json<MachineSystemsBody>,
) -> Result<Json<Vec<MachineResponse>>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    machine_id_or_400(&id)?;
    let all_ids: Vec<String> = crate::db::list_systems(&state.pool)
        .await
        .map(|systems| systems.into_iter().map(|s| s.id).collect())
        .map_err(|e| {
            eprintln!("machine systems load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    for wanted in &body.systems {
        if !all_ids.contains(wanted) {
            return Err(err_response(
                axum::http::StatusCode::BAD_REQUEST,
                &format!("unknown system: {wanted}"),
            ));
        }
    }
    // Canonical order (the registered-systems order), deduped.
    let selected: Vec<String> = all_ids
        .into_iter()
        .filter(|candidate| body.systems.contains(candidate))
        .collect();
    crate::db::upsert_machine_selection(&state.pool, &id, &selected, now_unix())
        .await
        .map_err(|e| {
            eprintln!("machine selection write failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    machines_response(&state).await
}

/// `DELETE /admin/api/machines/{id}/systems` — clear the
/// stored selection, back to the allow-all default. The
/// machine stays known. Session + CSRF.
pub async fn delete_machine_systems(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Extension(sess): Extension<crate::admin_auth::SessionInfo>,
    AxumPath(id): AxumPath<String>,
) -> Result<Json<Vec<MachineResponse>>, axum::response::Response> {
    crate::admin_auth::require_write_csrf(&headers, &sess)?;
    machine_id_or_400(&id)?;
    let known = crate::db::load_machine(&state.pool, &id)
        .await
        .map_err(|e| {
            eprintln!("machine load failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?
        .is_some();
    if !known {
        return Err(err_response(
            axum::http::StatusCode::NOT_FOUND,
            "machine not found",
        ));
    }
    crate::db::clear_machine_selection(&state.pool, &id)
        .await
        .map_err(|e| {
            eprintln!("machine selection clear failed: {e}");
            err_response(
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error",
            )
        })?;
    machines_response(&state).await
}

/// Classify a save file name. Distinguishable only by filename:
/// RetroArch battery saves are `.srm`, save states are
/// `.state` / `.state.auto`; everything else is `other`. Nothing
/// inside the file is ever parsed for this.
pub fn classify_save_file(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".srm") {
        "save"
    } else if lower.ends_with(".state") || lower.ends_with(".state.auto") {
        "save_state"
    } else {
        "other"
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminSaveFile {
    pub name: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminSaveVersion {
    pub machine_id: String,
    pub version: i64,
    pub played_unix: i64,
    /// Upload/store time (issue #110, additive): the listing is
    /// ordered newest-first by this field, so consumers can see
    /// the order the cap kept.
    pub stored_unix: i64,
    pub files: Vec<AdminSaveFile>,
}

/// Read-only saves listing for one game (issue #85 item 4). The
/// client-facing saves API keeps its token gate; this admin
/// listing follows the open read-only admin pattern of the
/// detail endpoint.
/// Cap on save versions listed (and therefore per-version file
/// queries run) by `admin_saves` (issue #90 item 3). The
/// response reports the cap and whether it truncated the list,
/// so a capped listing is never mistaken for the whole history.
pub const ADMIN_SAVES_VERSION_LIMIT: i64 = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AdminSavesResponse {
    pub game_id: i64,
    pub classification_basis: String,
    pub saves: usize,
    pub save_states: usize,
    pub other: usize,
    pub versions: Vec<AdminSaveVersion>,
    /// Issue #90 item 3 (additive): the version cap applied.
    pub limit: i64,
    /// Total stored versions for the game (before the cap).
    pub total_versions: i64,
    /// True when the cap dropped older rows (`versions` holds
    /// the newest `limit`).
    /// The counts above cover the listed versions only.
    pub truncated: bool,
    /// Issue #110 (additive): how `versions` is ordered, and
    /// therefore which rows the cap kept: newest upload first.
    pub order: String,
}

#[derive(sqlx::FromRow)]
struct SaveVersionRow {
    machine_id: String,
    version: i64,
    played_unix: i64,
    stored_unix: i64,
}

#[derive(sqlx::FromRow)]
struct SaveFileRow {
    name: String,
    sha256: String,
    size_bytes: i64,
}

/// `GET /admin/api/games/{id}/saves` — stored save versions
/// for the game, newest upload first (`stored_unix` DESC),
/// capped at `ADMIN_SAVES_VERSION_LIMIT` kept-newest rows (see
/// the response `limit`/`total_versions`/`truncated`/`order`
/// fields; issue #110), with each file classified as save /
/// save_state / other. Unknown games are 404.
pub async fn admin_saves(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<i64>,
) -> Result<Json<AdminSavesResponse>, (axum::http::StatusCode, String)> {
    let internal = |e: &dyn std::fmt::Display| {
        eprintln!("admin saves query failed: {e}");
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    };
    match crate::db::get_game(&state.pool, id).await {
        Ok(Some(_)) => {}
        Ok(None) => {
            return Err((
                axum::http::StatusCode::NOT_FOUND,
                "game not found".to_string(),
            ));
        }
        Err(e) => return Err(internal(&e)),
    }
    let total_versions: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM save_versions WHERE game_id = ?")
            .bind(id)
            .fetch_one(&state.pool)
            .await
            .map_err(|e| internal(&e))?;
    // Fetch one row past the cap so truncation is detected
    // without a second count pass over the page itself. The cap
    // keeps the newest uploads (issue #110): stored_unix DESC,
    // with version/machine as deterministic tie-breakers for
    // rows stored in the same second.
    let mut rows = sqlx::query_as::<_, SaveVersionRow>(
        "SELECT machine_id, version, played_unix, stored_unix FROM save_versions \
         WHERE game_id = ? ORDER BY stored_unix DESC, version DESC, machine_id DESC LIMIT ?",
    )
    .bind(id)
    .bind(ADMIN_SAVES_VERSION_LIMIT + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(|e| internal(&e))?;
    let truncated = rows.len() as i64 > ADMIN_SAVES_VERSION_LIMIT;
    if truncated {
        rows.truncate(ADMIN_SAVES_VERSION_LIMIT as usize);
    }
    let mut versions = Vec::new();
    let (mut saves, mut save_states, mut other) = (0usize, 0usize, 0usize);
    for row in &rows {
        let files = sqlx::query_as::<_, SaveFileRow>(
            "SELECT name, sha256, size_bytes FROM save_files \
             WHERE game_id = ? AND machine_id = ? AND version = ? ORDER BY name",
        )
        .bind(id)
        .bind(&row.machine_id)
        .bind(row.version)
        .fetch_all(&state.pool)
        .await
        .map_err(|e| internal(&e))?;
        let mut listed = Vec::new();
        for f in files {
            let kind = classify_save_file(&f.name).to_string();
            match kind.as_str() {
                "save" => saves += 1,
                "save_state" => save_states += 1,
                _ => other += 1,
            }
            listed.push(AdminSaveFile {
                name: f.name,
                size_bytes: f.size_bytes.max(0) as u64,
                sha256: f.sha256,
                kind,
            });
        }
        versions.push(AdminSaveVersion {
            machine_id: row.machine_id.clone(),
            version: row.version,
            played_unix: row.played_unix,
            stored_unix: row.stored_unix,
            files: listed,
        });
    }
    Ok(Json(AdminSavesResponse {
        game_id: id,
        classification_basis: "filename_extension".to_string(),
        saves,
        save_states,
        other,
        versions,
        limit: ADMIN_SAVES_VERSION_LIMIT,
        total_versions,
        truncated,
        order: "stored_unix_desc".to_string(),
    }))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tower::ServiceExt;

    static NEXT: AtomicUsize = AtomicUsize::new(0);
    const SECRET: &str = "super-secret-token-value";

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!(
                "retro-hub-admin-data-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).expect("tmp dir");
            Tmp(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    async fn pool() -> sqlx::SqlitePool {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        crate::db::init_schema(&pool).await.expect("schema");
        pool
    }

    async fn insert_game(
        pool: &sqlx::SqlitePool,
        rel: &str,
        size: i64,
        modified: i64,
        sha: Option<&str>,
        hash_state: &str,
    ) -> i64 {
        sqlx::query_scalar(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state) \
             VALUES ('snes', 'Game', ?, 'file', ?, ?, ?, ?) RETURNING id",
        )
        .bind(rel)
        .bind(size)
        .bind(modified)
        .bind(sha)
        .bind(hash_state)
        .fetch_one(pool)
        .await
        .expect("insert game")
    }

    async fn app(
        pool: sqlx::SqlitePool,
        root: PathBuf,
        metadata: crate::metadata::MetadataStore,
        online: crate::providers::OnlineProvider,
        keyless: crate::keyless::KeylessMatcher,
    ) -> axum::Router {
        // Seeded session (issue #118): the admin API is gated,
        // so tests present rh_admin=test-session-token (see get).
        sqlx::query(
            "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES (?, ?, 0, 9999999999)",
        )
        .bind(crate::admin_auth::sha256_hex("test-session-token"))
        .bind(crate::admin_auth::sha256_hex("test-csrf"))
        .execute(&pool)
        .await
        .expect("session row");
        crate::app(crate::AppState {
            pool,
            root,
            token: Some(SECRET.to_string()),
            pairing: crate::pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata),
            online: std::sync::Arc::new(online),
            keyless: std::sync::Arc::new(keyless),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        })
    }

    async fn get(
        app: &axum::Router,
        method: Method,
        uri: String,
    ) -> (StatusCode, String, serde_json::Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "127.0.0.1")
            .header("cookie", "rh_admin=test-session-token")
            .body(Body::empty())
            .expect("request");
        let response = app.clone().oneshot(req).await.expect("response");
        let status = response.status();
        let text = String::from_utf8(
            axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body")
                .to_vec(),
        )
        .expect("utf8");
        let value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        (status, text, value)
    }

    #[tokio::test]
    async fn providers_status_is_honest_and_leaks_no_secret() {
        let tmp = Tmp::new("providers");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        let p = pool().await;
        let dat_dir = tmp.path().join("dats");
        std::fs::create_dir_all(&dat_dir).expect("dat dir");
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::new(true, tmp.path().join("wikidata.json")),
            crate::keyless::KeylessMatcher::new(true, &dat_dir, tmp.path().join("covers")),
        )
        .await;
        let (status, text, value) =
            get(&app, Method::GET, "/admin/api/providers".to_string()).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!text.contains(SECRET), "token must never leak: {text}");
        let list = value.as_array().expect("provider array");
        for entry in list {
            let keys: Vec<&str> = entry
                .as_object()
                .expect("object")
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(
                keys,
                vec!["enabled", "id", "keyed", "name", "status"],
                "no key-shaped fields: {entry}"
            );
        }
        let by_id = |id: &str| {
            list.iter()
                .find(|e| e["id"] == id)
                .unwrap_or_else(|| panic!("provider {id} listed"))
                .clone()
        };
        let wikidata = by_id("wikidata");
        assert_eq!(wikidata["enabled"], true);
        assert_eq!(wikidata["keyed"], false);
        for id in ["libretro", "hasheous"] {
            assert_eq!(by_id(id)["enabled"], true, "{id}");
            assert_eq!(by_id(id)["keyed"], false, "{id}");
        }
        // Only providers that exist in the code are listed:
        // services never implemented here are not advertised.
        assert_eq!(list.len(), 3, "wikidata, libretro, hasheous only: {list:?}");
        for id in ["thegamesdb", "igdb", "screenscraper"] {
            assert!(
                list.iter().all(|e| e["id"] != id),
                "{id} has no implementation and must not be listed"
            );
        }
        let (status, _, _) = get(&app, Method::POST, "/admin/api/providers".to_string()).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn detail_reports_sidecar_provenance_verified_and_real_media() {
        let tmp = Tmp::new("detail-sidecar");
        let root = tmp.path().join("library");
        let game_rel = "snes/Game.sfc";
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join(game_rel), b"rom-bytes").expect("rom");
        let meta_dir = tmp.path().join("meta");
        std::fs::create_dir_all(meta_dir.join("covers")).expect("covers dir");
        std::fs::write(meta_dir.join("covers/c.jpg"), b"jpeg").expect("cover file");
        std::fs::write(
            meta_dir.join("metadata.json"),
            format!(r#"{{"{game_rel}": {{"genre": "RPG", "cover": "covers/c.jpg"}}}}"#),
        )
        .expect("sidecar");
        let p = pool().await;
        let gid = insert_game(&p, game_rel, 9, 100, Some("abc123"), "done").await;
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::load(&meta_dir.join("metadata.json")),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        // Existing shape intact for current clients.
        assert_eq!(v["game"]["title"], "Game");
        assert!(v["files"].is_array());
        assert_eq!(v["provenance"]["genre"], "sidecar");
        assert_eq!(v["provenance"]["cover"], "sidecar");
        assert!(
            v["provenance"]
                .as_object()
                .expect("provenance")
                .get("year")
                .is_none(),
            "unknown field stays absent: {}",
            v["provenance"]
        );
        assert_eq!(v["verification"]["state"], "verified");
        assert_eq!(v["verification"]["sha256"], "abc123");
        let media = v["media"].as_array().expect("media array");
        let kinds: Vec<&str> = media
            .iter()
            .map(|m| m["kind"].as_str().expect("kind"))
            .collect();
        assert_eq!(
            kinds,
            vec!["cover", "art"],
            "only media the server really has"
        );
        assert_eq!(media[0]["present"], true);
        assert_eq!(media[0]["path"], format!("/api/games/{gid}/image/cover"));
        assert_eq!(media[1]["present"], false);
        assert!(media[1].as_object().expect("art").get("path").is_none());
        // Unknown game: 404.
        let (status, _, _) =
            get(&app, Method::GET, "/api/games/999999999/detail".to_string()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn detail_sidecar_cover_with_missing_file_claims_no_source() {
        // Slice-B honesty fix: a sidecar entry naming a cover
        // file that is not on disk fills no cover provenance
        // and no present media (text fields still count).
        let tmp = Tmp::new("detail-sidecar-missing");
        let root = tmp.path().join("library");
        let game_rel = "snes/Game.sfc";
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join(game_rel), b"rom-bytes").expect("rom");
        let meta_dir = tmp.path().join("meta");
        std::fs::create_dir_all(&meta_dir).expect("meta dir");
        std::fs::write(
            meta_dir.join("metadata.json"),
            format!(r#"{{"{game_rel}": {{"genre": "RPG", "cover": "covers/gone.jpg", "art": "art/gone.png"}}}}"#),
        )
        .expect("sidecar");
        let p = pool().await;
        let gid = insert_game(&p, game_rel, 9, 100, None, "deferred").await;
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::load(&meta_dir.join("metadata.json")),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["provenance"]["genre"], "sidecar");
        let prov = v["provenance"].as_object().expect("provenance");
        assert!(
            prov.get("cover").is_none(),
            "missing cover file fills nothing: {prov:?}"
        );
        assert!(
            prov.get("art").is_none(),
            "missing art file fills nothing: {prov:?}"
        );
        let media = v["media"].as_array().expect("media array");
        assert_eq!(media[0]["present"], false);
        assert_eq!(media[1]["present"], false);
    }

    #[tokio::test]
    async fn detail_deferred_is_unverified_and_invents_nothing() {
        let tmp = Tmp::new("detail-deferred");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        std::fs::write(root.join("Game.sfc"), b"rom").expect("rom");
        let p = pool().await;
        let gid = insert_game(&p, "Game.sfc", 3, 100, None, "deferred").await;
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        let prov = v["provenance"].as_object().expect("provenance");
        for field in [
            "title",
            "genre",
            "year",
            "developer",
            "description",
            "cover",
            "art",
        ] {
            assert!(prov.get(field).is_none(), "{field} must stay absent");
        }
        assert_eq!(v["verification"]["state"], "unverified");
        assert_eq!(v["verification"]["hash_state"], "deferred");
        assert!(v["verification"]
            .as_object()
            .expect("verification")
            .get("sha256")
            .is_none());
        let media = v["media"].as_array().expect("media");
        assert_eq!(media.len(), 2);
        assert!(media.iter().all(|m| m["present"] == false));
    }

    #[tokio::test]
    async fn detail_done_without_sha256_is_unverified_and_omits_hash() {
        // Issue #90 item 1: hash_state=done with sha256 NULL must
        // be unverified. (Mutating "verified" to ignore the hash
        // would flip this test red.)
        let tmp = Tmp::new("detail-done-null");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        std::fs::write(root.join("Game.sfc"), b"rom").expect("rom");
        let p = pool().await;
        let gid = insert_game(&p, "Game.sfc", 3, 100, None, "done").await;
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["verification"]["state"], "unverified");
        assert_eq!(v["verification"]["hash_state"], "done");
        assert!(
            v["verification"]
                .as_object()
                .expect("verification")
                .get("sha256")
                .is_none(),
            "no hash is reported for done-without-sha256"
        );
    }

    #[tokio::test]
    async fn detail_unverified_omits_stale_verification_sha256() {
        // Issue #90 item 2: a stale stored hash under a deferred
        // game is unverified, and verification.sha256 is omitted
        // entirely (not merely nulled).
        let tmp = Tmp::new("detail-stale-hash");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        std::fs::write(root.join("Game.sfc"), b"rom").expect("rom");
        let p = pool().await;
        let gid = insert_game(&p, "Game.sfc", 3, 100, Some("stalehash"), "deferred").await;
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, text, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["verification"]["state"], "unverified");
        assert_eq!(v["verification"]["hash_state"], "deferred");
        assert!(
            v["verification"]
                .as_object()
                .expect("verification")
                .get("sha256")
                .is_none(),
            "stale hash must not appear under verification"
        );
        // The manifest game object keeps its own sha256 field
        // (additive-only change here); only verification omits it.
        assert_eq!(v["game"]["sha256"], "stalehash");
        assert!(!text.is_empty());
    }

    #[tokio::test]
    async fn detail_provenance_follows_keyless_then_wikidata() {
        let tmp = Tmp::new("detail-mixed");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        std::fs::write(root.join("Game.sfc"), b"rom-bytes!").expect("rom");
        let p = pool().await;
        let gid = insert_game(&p, "Game.sfc", 10, 4242, None, "deferred").await;
        // Fresh keyless row for this exact file (size+mtime match,
        // empty DAT fingerprint, a hit not a miss), with stored
        // background art beside it (image #138).
        let covers_dir = tmp.path().join("covers");
        std::fs::create_dir_all(&covers_dir).expect("covers dir");
        std::fs::write(covers_dir.join("art.png"), b"art-bytes").expect("art file");
        std::fs::write(covers_dir.join("cover.png"), b"cover-bytes").expect("cover file");
        sqlx::query(
            "INSERT INTO metadata_cache (rel_path, canonical_name, source, genre, developer, \
             size_bytes, modified_unix, fetched_unix, dat_fingerprint, cover_pending, art_file, cover_file) \
             VALUES ('Game.sfc', 'Canon Game', 'Hasheous', 'Shooter', 'Keyless Dev', 10, 4242, 1700000000, '', 0, 'art.png', 'cover.png')",
        )
        .execute(&p)
        .await
        .expect("keyless row");
        // Wikidata cache entry with only a year.
        let wiki_path = tmp.path().join("wikidata.json");
        std::fs::write(&wiki_path, r#"{"Game.sfc": {"year": 1994}}"#).expect("wiki cache");
        let dat_dir = tmp.path().join("dats");
        std::fs::create_dir_all(&dat_dir).expect("dat dir");
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::new(true, wiki_path),
            crate::keyless::KeylessMatcher::new(true, &dat_dir, tmp.path().join("covers")),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/api/games/{gid}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["provenance"]["genre"], "Hasheous");
        assert_eq!(v["provenance"]["developer"], "Hasheous");
        assert_eq!(v["provenance"]["year"], "wikidata");
        assert!(
            v["provenance"]
                .as_object()
                .expect("prov")
                .get("description")
                .is_none(),
            "description from nowhere stays absent"
        );
        // Keyless images are labelled "libretro" (where the
        // bytes come from), not the matcher source asserted
        // for the text fields above (QA Low on #145).
        assert_eq!(v["provenance"]["art"], "libretro");
        assert_eq!(v["provenance"]["cover"], "libretro");
        let media = v["media"].as_array().expect("media");
        assert_eq!(media[0]["kind"], "cover");
        assert_eq!(media[0]["present"], true);
        assert_eq!(media[0]["path"], format!("/api/games/{gid}/image/cover"));
        assert_eq!(media[1]["kind"], "art");
        assert_eq!(media[1]["present"], true);
        assert_eq!(media[1]["path"], format!("/api/games/{gid}/image/art"));
        // No manual title correction: title provenance stays absent.
        assert!(v["provenance"]
            .as_object()
            .expect("prov")
            .get("title")
            .is_none());
    }

    #[tokio::test]
    async fn admin_saves_classifies_files_and_404s_unknown_games() {
        let tmp = Tmp::new("admin-saves");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        let p = pool().await;
        let gid = insert_game(&p, "SaveGame.sfc", 3, 100, None, "deferred").await;
        for (machine, version, played) in [("mach-a", 1_i64, 100_i64), ("mach-b", 2_i64, 200_i64)] {
            sqlx::query(
                "INSERT INTO save_versions (game_id, machine_id, version, played_unix, stored_unix) \
                 VALUES (?, ?, ?, ?, ?)",
            )
            .bind(gid)
            .bind(machine)
            .bind(version)
            .bind(played)
            .bind(played)
            .execute(&p)
            .await
            .expect("version row");
        }
        for (machine, version, name) in [
            ("mach-a", 1_i64, "game.srm"),
            ("mach-a", 1_i64, "game.state"),
            ("mach-a", 1_i64, "game.state.auto"),
            ("mach-b", 2_i64, "game.srm"),
            ("mach-b", 2_i64, "notes.bin"),
        ] {
            sqlx::query(
                "INSERT INTO save_files (game_id, machine_id, version, name, sha256, size_bytes) \
                 VALUES (?, ?, ?, ?, ?, 10)",
            )
            .bind(gid)
            .bind(machine)
            .bind(version)
            .bind(name)
            .bind("a".repeat(64))
            .execute(&p)
            .await
            .expect("file row");
        }
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, text, v) =
            get(&app, Method::GET, format!("/admin/api/games/{gid}/saves")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(!text.contains(SECRET), "token must never leak");
        assert_eq!(v["classification_basis"], "filename_extension");
        assert_eq!(v["saves"], 2);
        assert_eq!(v["save_states"], 2);
        assert_eq!(v["other"], 1);
        assert_eq!(v["versions"].as_array().expect("versions").len(), 2);
        let a_files = v["versions"]
            .as_array()
            .expect("versions")
            .iter()
            .find(|ver| ver["machine_id"] == "mach-a")
            .expect("mach-a version");
        let state_entry = a_files["files"]
            .as_array()
            .expect("files")
            .iter()
            .find(|f| f["name"] == "game.state.auto")
            .expect("autosave listed");
        assert_eq!(state_entry["kind"], "save_state");
        let (status, _, _) = get(
            &app,
            Method::GET,
            "/admin/api/games/999999999/saves".to_string(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, _) = get(&app, Method::POST, format!("/admin/api/games/{gid}/saves")).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    }
    #[tokio::test]
    async fn admin_saves_caps_versions_and_reports_truncation() {
        // Issue #90 item 3: more stored versions than the cap
        // lists exactly the cap, flags truncation, and reports
        // the true total. Counts cover listed versions only.
        let tmp = Tmp::new("admin-saves-cap");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        let p = pool().await;
        let gid = insert_game(&p, "SaveGame.sfc", 3, 100, None, "deferred").await;
        let total = super::ADMIN_SAVES_VERSION_LIMIT + 5;
        for version in 1..=total {
            sqlx::query(
                "INSERT INTO save_versions (game_id, machine_id, version, played_unix, stored_unix)                  VALUES (?, 'mach-a', ?, ?, ?)",
            )
            .bind(gid)
            .bind(version)
            .bind(version)
            .bind(version)
            .execute(&p)
            .await
            .expect("version row");
            sqlx::query(
                "INSERT INTO save_files (game_id, machine_id, version, name, sha256, size_bytes)                  VALUES (?, 'mach-a', ?, 'game.srm', ?, 10)",
            )
            .bind(gid)
            .bind(version)
            .bind("a".repeat(64))
            .execute(&p)
            .await
            .expect("file row");
        }
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/admin/api/games/{gid}/saves")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["limit"], super::ADMIN_SAVES_VERSION_LIMIT);
        assert_eq!(v["total_versions"], total);
        assert_eq!(v["truncated"], true);
        assert_eq!(
            v["versions"].as_array().expect("versions").len() as i64,
            super::ADMIN_SAVES_VERSION_LIMIT
        );
        assert_eq!(v["saves"], super::ADMIN_SAVES_VERSION_LIMIT as usize);
    }
    #[tokio::test]
    async fn admin_saves_cap_keeps_newest_across_machines() {
        // Issue #110: 60 versions across two machines. mach-a
        // holds the oldest uploads, mach-b the newest, so the
        // old machine_id-first ordering would keep mach-a whole
        // and cut mach-b. Newest-first must keep all of mach-b
        // plus mach-a's newest 20, dropping mach-a 1..=10.
        let tmp = Tmp::new("admin-saves-newest");
        let root = tmp.path().join("library");
        std::fs::create_dir_all(&root).expect("mkdir");
        let p = pool().await;
        let gid = insert_game(&p, "SaveGame.sfc", 3, 100, None, "deferred").await;
        for version in 1..=30_i64 {
            for (machine, stored) in [("mach-a", 1000 + version), ("mach-b", 5000 + version)] {
                sqlx::query(
                    "INSERT INTO save_versions (game_id, machine_id, version, played_unix, stored_unix) \
                     VALUES (?, ?, ?, ?, ?)",
                )
                .bind(gid)
                .bind(machine)
                .bind(version)
                .bind(stored)
                .bind(stored)
                .execute(&p)
                .await
                .expect("version row");
                sqlx::query(
                    "INSERT INTO save_files (game_id, machine_id, version, name, sha256, size_bytes) \
                     VALUES (?, ?, ?, 'game.srm', ?, 10)",
                )
                .bind(gid)
                .bind(machine)
                .bind(version)
                .bind("a".repeat(64))
                .execute(&p)
                .await
                .expect("file row");
            }
        }
        let app = app(
            p,
            root,
            crate::metadata::MetadataStore::empty(),
            crate::providers::OnlineProvider::disabled(),
            crate::keyless::KeylessMatcher::disabled(),
        )
        .await;
        let (status, _, v) = get(&app, Method::GET, format!("/admin/api/games/{gid}/saves")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(v["order"], "stored_unix_desc");
        assert_eq!(v["limit"], super::ADMIN_SAVES_VERSION_LIMIT);
        assert_eq!(v["total_versions"], 60);
        assert_eq!(v["truncated"], true);
        let versions = v["versions"].as_array().expect("versions");
        assert_eq!(versions.len() as i64, super::ADMIN_SAVES_VERSION_LIMIT);
        // Newest first: mach-b v30 (stored 5030) leads, and the
        // stored_unix sequence is non-increasing.
        assert_eq!(versions[0]["machine_id"], "mach-b");
        assert_eq!(versions[0]["version"], 30);
        assert_eq!(versions[0]["stored_unix"], 5030);
        for w in versions.windows(2) {
            assert!(
                w[0]["stored_unix"].as_i64().unwrap() >= w[1]["stored_unix"].as_i64().unwrap(),
                "newest-first order"
            );
        }
        let kept: Vec<(String, i64)> = versions
            .iter()
            .map(|ver| {
                (
                    ver["machine_id"].as_str().unwrap().to_string(),
                    ver["version"].as_i64().unwrap(),
                )
            })
            .collect();
        // All of mach-b survives; only mach-a's newest survive.
        for version in 1..=30_i64 {
            assert!(
                kept.contains(&("mach-b".to_string(), version)),
                "mach-b {version} kept"
            );
        }
        for version in 1..=10_i64 {
            assert!(
                !kept.contains(&("mach-a".to_string(), version)),
                "oldest mach-a {version} truncated"
            );
        }
        for version in 11..=30_i64 {
            assert!(
                kept.contains(&("mach-a".to_string(), version)),
                "mach-a {version} kept"
            );
        }
        assert_eq!(v["saves"], super::ADMIN_SAVES_VERSION_LIMIT as usize);
    }

    #[test]
    fn validate_override_trims_clears_and_bounds_fields() {
        let body = super::MetadataFields {
            title: Some("  Fixed Name  ".to_string()),
            genre: Some("   ".to_string()),
            year: Some(1999),
            developer: Some("Studio".to_string()),
            description: Some("Line one\nLine two".to_string()),
        };
        let cleaned = super::validate_override(body, 7, 123).expect("valid");
        assert_eq!(cleaned.title.as_deref(), Some("Fixed Name"));
        assert_eq!(cleaned.genre, None, "blank clears the field");
        assert_eq!(cleaned.year, Some(1999));
        assert!(cleaned.description.is_some_and(|d| d.contains('\n')));

        for bad in [
            super::MetadataFields {
                year: Some(1899),
                ..super::MetadataFields::default()
            },
            super::MetadataFields {
                year: Some(2101),
                ..super::MetadataFields::default()
            },
            super::MetadataFields {
                title: Some("x".repeat(257)),
                ..super::MetadataFields::default()
            },
            super::MetadataFields {
                genre: Some("bad\u{7f}genre".to_string()),
                ..super::MetadataFields::default()
            },
        ] {
            assert!(super::validate_override(bad, 7, 123).is_err());
        }
        let empty =
            super::validate_override(super::MetadataFields::default(), 7, 123).expect("empty ok");
        assert!(
            super::override_is_empty(&empty),
            "all-empty is the delete case"
        );
    }

    #[test]
    fn validate_cover_upload_sniffs_type_and_bounds_size() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        let jpg = b"\xff\xd8\xff\xe0rest";
        let webp = b"RIFF\x04\x00\x00\x00WEBPrest";
        assert_eq!(
            super::validate_cover_upload(png, Some("image/png")),
            Ok(("png", "image/png"))
        );
        assert_eq!(
            super::validate_cover_upload(jpg, Some("image/jpeg")),
            Ok(("jpg", "image/jpeg"))
        );
        assert_eq!(
            super::validate_cover_upload(jpg, Some("image/jpg")),
            Ok(("jpg", "image/jpeg")),
            "nonstandard jpg alias accepted"
        );
        assert_eq!(
            super::validate_cover_upload(webp, Some("image/webp; charset=binary")),
            Ok(("webp", "image/webp")),
            "parameters on the declared type are ignored"
        );
        assert_eq!(
            super::validate_cover_upload(png, None),
            Ok(("png", "image/png")),
            "no declared type: the sniffed bytes alone decide"
        );
        // SVG/GIF/text are not in the sniff allow-list.
        for bad in [
            &b"<svg xmlns='x'></svg>"[..],
            &b"GIF89arest"[..],
            &b"<html>nope</html>"[..],
            &b""[..],
        ] {
            assert!(super::validate_cover_upload(bad, Some("image/png")).is_err());
        }
        // Declared type must match the actual bytes.
        assert!(super::validate_cover_upload(png, Some("image/jpeg")).is_err());
        assert!(super::validate_cover_upload(png, Some("application/octet-stream")).is_err());
        // Size cap: one byte over the served-image limit fails.
        let mut over = b"\x89PNG\r\n\x1a\n".to_vec();
        over.resize(crate::metadata::MAX_IMAGE_BYTES as usize + 1, 0);
        assert!(super::validate_cover_upload(&over, Some("image/png")).is_err());
    }
}
