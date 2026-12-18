mod admin;
mod admin_auth;
mod admin_data;
mod db;
mod download;
mod keyless;
mod metadata;
mod pairing;
mod providers;
mod saves;
mod scan;
mod systems;

use std::path::{Path, PathBuf};

use axum::extract::{Query, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use retro_hub_core::{Game, Health, SystemInfo};
use serde::Deserialize;
use sqlx::SqlitePool;

#[derive(Clone)]
struct AppState {
    pool: SqlitePool,
    /// Library root that game paths are resolved under.
    root: PathBuf,
    /// Bearer token for the download endpoints; `None` disables them.
    token: Option<String>,
    /// First-run pairing state (issue #5 part 3); disabled when the
    /// token comes from `RETRO_HUB_TOKEN`.
    pairing: pairing::SharedPairing,
    /// Optional display metadata from the local sidecar (issue #21).
    metadata: std::sync::Arc<metadata::MetadataStore>,
    /// Opt-in no-account online metadata (issue #21 phase 2);
    /// disabled unless RETRO_HUB_METADATA_ONLINE=1.
    online: std::sync::Arc<providers::OnlineProvider>,
    /// Opt-in keyless matching (issue #38, S4): DAT identity,
    /// Hasheous hash lookup and libretro-thumbnails covers,
    /// cached in the metadata_cache table + local cover files.
    /// Disabled unless RETRO_HUB_METADATA_KEYLESS=1.
    keyless: std::sync::Arc<keyless::KeylessMatcher>,
    /// Per-game locks for deferred hashing (issue #11): one lock per
    /// game id, created on first use and kept for the server's life
    /// (bounded by the number of games ever manifest-requested while
    /// deferred). Concurrent first manifest calls for the same game
    /// queue on its lock instead of hashing the file twice.
    hash_locks: std::sync::Arc<
        std::sync::Mutex<std::collections::HashMap<i64, std::sync::Arc<tokio::sync::Mutex<()>>>>,
    >,
    /// Admin login state (issue #118, S6): Host allowlist,
    /// global login backoff, Argon2 concurrency cap.
    admin: std::sync::Arc<admin_auth::AdminAuthState>,
    /// Applied manual covers (issue #7 cover slice): admin-chosen
    /// images under the metadata dir, one `<game_id>.<ext>` file
    /// per game, pointed to by `game_cover_overrides`. Sibling of
    /// the keyless cover cache so its eviction never removes them.
    manual_covers_dir: PathBuf,
}

impl AppState {
    fn pairing_enabled(&self) -> bool {
        self.pairing
            .lock()
            .expect("pairing lock poisoned")
            .enabled()
    }

    /// The deferred-hash lock for one game, creating it on first use.
    fn hash_lock(&self, game_id: i64) -> std::sync::Arc<tokio::sync::Mutex<()>> {
        self.hash_locks
            .lock()
            .expect("hash lock map poisoned")
            .entry(game_id)
            .or_insert_with(|| std::sync::Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

async fn health() -> Json<Health> {
    Json(Health::ok("retro-hub-server"))
}

#[derive(Deserialize)]
struct GamesQuery {
    system: Option<String>,
}

async fn list_systems(
    State(state): State<AppState>,
) -> Result<Json<Vec<SystemInfo>>, (axum::http::StatusCode, String)> {
    db::list_systems(&state.pool).await.map(Json).map_err(|e| {
        eprintln!("systems query failed: {e}");
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })
}

/// The requesting machine's stored system selection, from the
/// `x-machine-id` header the paired client already sends on
/// its saves channel (issue #7 slice 1). `None` = allow all:
/// no/invalid header, unknown machine, no selection stored,
/// or a failed lookup — visibility fails open to the
/// historical default, never closed by accident. A valid id
/// is noted as seen so the admin panel can list the machine.
async fn machine_allowed_systems(
    state: &AppState,
    headers: &axum::http::HeaderMap,
) -> Option<Vec<String>> {
    let machine_id = headers
        .get("x-machine-id")
        .and_then(|v| v.to_str().ok())
        .filter(|id| saves::valid_id(id))?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if let Err(e) = db::register_machine_seen(&state.pool, machine_id, now).await {
        eprintln!("machine visibility: register seen failed: {e}");
    }
    match db::load_machine(&state.pool, machine_id).await {
        Ok(Some(db::MachineRow {
            selection: db::MachineSelection::Selected(ids),
            ..
        })) => Some(ids),
        Ok(_) => None,
        Err(e) => {
            eprintln!("machine visibility: selection load failed: {e}");
            None
        }
    }
}

async fn list_games(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    Query(query): Query<GamesQuery>,
) -> Result<Json<Vec<Game>>, (axum::http::StatusCode, String)> {
    let mut games = db::list_games(&state.pool, query.system.as_deref())
        .await
        .map_err(|e| {
            eprintln!("games query failed: {e}");
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;
    // Per-machine visibility (issue #7 slice 1): a stored
    // selection hides other systems' games from this machine's
    // listing only — no selection (or no machine id) keeps the
    // historical allow-all listing unchanged.
    if let Some(allowed) = machine_allowed_systems(&state, &headers).await {
        games.retain(|g| allowed.contains(&g.system_id));
    }
    // Merge optional display metadata; games without an entry keep
    // the fields absent (None fields are skipped in the JSON). The
    // sidecar wins; the opt-in online provider (off by default)
    // only fills fields still empty from its in-memory cache. The
    // list never waits on the network: games still missing facts
    // are warmed in a background task (throttled, written back
    // once per batch) for the next listing. Downloads never
    // depend on any of this.
    // Keyless cache rows (S4): loaded per listing (the library is
    // small); a failed load just means no keyless fields/warming
    // this time, never a failed list.
    let keyless_rows = if state.keyless.enabled() {
        keyless::load_rows(&state.pool).await.unwrap_or_else(|e| {
            eprintln!("keyless metadata: cache load failed: {e}");
            Default::default()
        })
    } else {
        Default::default()
    };
    // Manual metadata overrides (issue #7) win over every
    // provider merge above; db::list_games already applied them
    // to the title, this re-applies after the merges overwrote
    // genre/year/developer/description.
    let overrides = db::load_all_overrides(&state.pool)
        .await
        .unwrap_or_default();
    // Applied manual covers (issue #7) win over every provider
    // cover above, same as the metadata overrides win on text.
    let cover_overrides = db::load_all_cover_overrides(&state.pool)
        .await
        .unwrap_or_default();
    let mut warm_items: Vec<(String, String)> = Vec::new();
    for game in &mut games {
        state.metadata.apply_to(game);
        state.keyless.apply_cached(&keyless_rows, game);
        state.online.apply_cached(game);
        if let Some(o) = overrides.get(&game.id) {
            db::apply_override(game, o);
        }
        if let Some(c) = cover_overrides.get(&game.id) {
            metadata::apply_manual_cover(game, &state.manual_covers_dir, c);
        }
        if state.online.needs_warm(game) {
            warm_items.push((game.rel_path.clone(), game.title.clone()));
        }
    }
    if !warm_items.is_empty() {
        let online = state.online.clone();
        tokio::spawn(async move {
            online.warm(warm_items).await;
        });
    }
    let keyless_items = keyless::warm_items(&games, &keyless_rows, &state.keyless);
    if !keyless_items.is_empty() {
        let matcher = state.keyless.clone();
        let pool = state.pool.clone();
        let root = state.root.clone();
        tokio::spawn(async move {
            matcher.warm(&pool, &root, keyless_items).await;
        });
    }
    Ok(Json(games))
}

/// `GET /api/games/{id}/detail` — one game plus its file list, for
/// the read-only admin detail screens (issue #37, S2). Same JSON
/// shape as the download manifest, but deliberately unlike it: no
/// token (admin is open read-only until S6), no deferred-hash
/// computation, no writes. Unknown ids are 404; a game whose files
/// vanished since the scan answers with an empty file list.
async fn game_detail(
    State(state): State<AppState>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<Json<admin_data::GameDetailResponse>, (axum::http::StatusCode, String)> {
    let mut game = db::get_game(&state.pool, id).await.map_err(|e| {
        eprintln!("game detail query failed: {e}");
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;
    let Some(game) = game.as_mut() else {
        return Err((
            axum::http::StatusCode::NOT_FOUND,
            "game not found".to_string(),
        ));
    };
    state.metadata.apply_to(game);
    let keyless_rows = if state.keyless.enabled() {
        keyless::load_rows(&state.pool).await.ok()
    } else {
        None
    };
    if let Some(rows) = &keyless_rows {
        state.keyless.apply_cached(rows, game);
    }
    state.online.apply_cached(game);
    // Manual override (issue #7) wins over the merges and is
    // reported as its own provenance source below.
    let manual_override = db::load_override(&state.pool, game.id).await.map_err(|e| {
        eprintln!("game detail override query failed: {e}");
        (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            "internal error".to_string(),
        )
    })?;
    if let Some(o) = &manual_override {
        db::apply_override(game, o);
    }
    // Applied manual cover (issue #7) wins over provider covers
    // and is reported as its own provenance source below.
    let manual_cover = db::load_cover_override(&state.pool, game.id)
        .await
        .map_err(|e| {
            eprintln!("game detail cover override query failed: {e}");
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })?;
    let manual_cover_present = manual_cover
        .as_ref()
        .is_some_and(|c| metadata::apply_manual_cover(game, &state.manual_covers_dir, c));
    // Additive read-only extras (issue #85): provenance mirrors
    // the merge order above; verification and media report only
    // what the server really holds.
    let keyless_row = keyless_rows
        .as_ref()
        .and_then(|rows| state.keyless.fresh_row(rows, game));
    let online_entry = state.online.cached_entry(&game.rel_path);
    let (provenance, verification, media) = admin_data::detail_extras(
        &state,
        game,
        keyless_row,
        online_entry.as_ref(),
        manual_override.as_ref(),
        manual_cover_present,
    );
    let files = download::detail_files(&state, game);
    Ok(Json(admin_data::GameDetailResponse {
        manifest: retro_hub_core::GameManifest {
            game: game.clone(),
            files,
        },
        provenance,
        verification,
        media,
    }))
}

async fn plain_not_found() -> axum::http::StatusCode {
    axum::http::StatusCode::NOT_FOUND
}

/// Which surfaces one listener serves (issue #130): the
/// default single listener serves everything; with
/// `RETRO_HUB_ADMIN_ADDR` set, the main listener serves only
/// the client API and a second loopback listener serves only
/// the admin surface (for Tailscale Serve to target), so the
/// LAN port can refuse admin routes entirely.
#[derive(Clone, Copy, PartialEq)]
enum AdminSurface {
    All,
    AdminOnly,
    NoAdmin,
}

/// Parse `RETRO_HUB_ADMIN_ADDR`: an IP loopback address only
/// (e.g. `127.0.0.1:3012`). Anything else refuses to start,
/// so the split admin listener can never face the network.
fn parse_admin_addr(raw: &str) -> Result<std::net::SocketAddr, String> {
    let addr: std::net::SocketAddr = raw
        .trim()
        .parse()
        .map_err(|_| format!("RETRO_HUB_ADMIN_ADDR '{raw}' is not an IP address:port"))?;
    if !addr.ip().is_loopback() {
        return Err(format!(
            "RETRO_HUB_ADMIN_ADDR '{raw}' is not loopback; the admin listener must stay on this machine"
        ));
    }
    Ok(addr)
}

/// Default single-listener surface; `main` picks surfaces
/// explicitly, tests enter through here.
#[allow(dead_code)]
fn app(state: AppState) -> Router {
    app_with_surface(state, AdminSurface::All)
}

fn app_with_surface(state: AppState, surface: AdminSurface) -> Router {
    // Protected admin surface (issue #118, S6): the read-only
    // admin API moved under /admin/api/* so the Path=/admin
    // session cookie reaches pages and API alike, plus the
    // embedded admin pages/assets. The guard fails closed:
    // unauthenticated API calls get 401, page loads redirect
    // to login (or to setup while no password exists).
    let protected_admin = Router::new()
        .route("/admin/api/providers", get(admin_data::providers))
        .route("/admin/api/games/{id}/saves", get(admin_data::admin_saves))
        // Manual metadata overrides (issue #7 first write slice):
        // session-guarded by this router's layer, CSRF-checked in
        // the handlers, body capped small (five short fields).
        .route(
            "/admin/api/games/{id}/metadata-override",
            get(admin_data::get_metadata_override)
                .put(admin_data::put_metadata_override)
                .delete(admin_data::delete_metadata_override)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024)),
        )
        // Applied manual covers (issue #7 cover slice): same
        // session guard + in-handler CSRF; the raw image body is
        // capped at the served-image limit (the handler also
        // sniffs type and re-checks size, so the cap is a backstop).
        .route(
            "/admin/api/games/{id}/cover",
            get(admin_data::get_cover_override)
                .put(admin_data::put_cover_override)
                .delete(admin_data::delete_cover_override)
                .layer(axum::extract::DefaultBodyLimit::max(
                    metadata::MAX_IMAGE_BYTES as usize,
                )),
        )
        // Per-machine system visibility (issue #7 slice 1):
        // session-guarded, CSRF-checked writes, small body.
        .route("/admin/api/machines", get(admin_data::list_machines))
        .route(
            "/admin/api/machines/{id}/systems",
            put(admin_data::put_machine_systems)
                .delete(admin_data::delete_machine_systems)
                .layer(axum::extract::DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/admin/api/logout", post(admin_auth::logout))
        .route(
            "/admin/games/{id}/image/{kind}",
            get(metadata::admin_game_image),
        )
        .route("/admin", get(admin::index))
        .route("/admin/", get(admin::index))
        .route("/admin/logic.js", get(admin::logic_js))
        .route("/admin/app.js", get(admin::app_js))
        .route("/admin/assets/{system}", get(admin::asset))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            admin_auth::guard,
        ))
        // Plain 404 fallback outside the guard (QA on #122):
        // added after layering, so unknown paths answer 404,
        // never a login/setup redirect, and merging cannot
        // turn the guard into the whole app's fallback.
        .fallback(plain_not_found);
    let client_routes = Router::new()
        .route("/health", get(health))
        .route("/api/systems", get(list_systems))
        .route("/api/games", get(list_games))
        .route("/api/games/{id}/detail", get(game_detail))
        .route("/api/games/{id}/manifest", get(download::manifest))
        .route("/api/games/{id}/download", get(download::download))
        .route("/api/games/{id}/image/{kind}", get(metadata::game_image))
        // Save sync (issue #6, slice 1): token gated like downloads.
        .route("/api/games/{id}/saves", get(saves::head))
        .route(
            "/api/games/{id}/saves/latest/{index}",
            get(saves::latest_file),
        )
        .route("/api/games/{id}/saves/versions", get(saves::versions))
        .route(
            "/api/games/{id}/saves/versions/{machine}/{version}/{index}",
            get(saves::version_file),
        )
        .route("/api/games/{id}/saves/file", post(saves::upload_file))
        .route("/api/games/{id}/saves/commit", post(saves::commit))
        .route("/api/pair", post(pairing::pair));
    // Admin login/setup (issue #118): public pages and the
    // two POSTs (Host/Origin checked in the handlers, body
    // capped). The GET pages carry the Host allowlist too
    // (route_layer: these routes only, no fallback effect);
    // style.css, auth.js and i18n.js are public so the
    // login/setup pages render (in English or pt-BR by
    // system language) before authentication; they carry
    // no data, only strings and the sign-in form code.
    let admin_routes = Router::new()
        .merge(
            Router::new()
                .route("/admin/login", get(admin::login_page))
                .route("/admin/setup", get(admin::setup_page))
                .route_layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    admin_auth::host_guard,
                )),
        )
        .route("/admin/style.css", get(admin::style))
        .route("/admin/auth.js", get(admin::auth_js))
        .route("/admin/i18n.js", get(admin::i18n_js))
        .route(
            "/admin/api/login",
            post(admin_auth::login).layer(axum::extract::DefaultBodyLimit::max(
                admin_auth::LOGIN_BODY_LIMIT,
            )),
        )
        .route(
            "/admin/api/setup",
            post(admin_auth::setup).layer(axum::extract::DefaultBodyLimit::max(
                admin_auth::LOGIN_BODY_LIMIT,
            )),
        )
        .merge(protected_admin)
        .route("/favicon.ico", get(admin::favicon));
    let router = match surface {
        AdminSurface::All => client_routes.merge(admin_routes),
        AdminSurface::AdminOnly => admin_routes,
        // Main listener in split mode: client API only. Admin
        // paths are plain 404 here, never a login redirect.
        AdminSurface::NoAdmin => client_routes.fallback(plain_not_found),
    };
    // Capture the TCP peer for the admin handlers' Secure
    // cookie decision (issue #130); outermost so it runs first.
    router
        .layer(axum::middleware::from_fn(admin_auth::capture_peer))
        .with_state(state)
}

/// Keyless startup housekeeping (issue #75 item 2): the one
/// seam `main` calls at startup, pinned behaviourally by
/// `keyless_startup_housekeeping_runs_init_store` below —
/// clearing leftover `*.tmp` cover writes is `init_store`'s
/// signature effect, so an emptied or bypassed helper fails
/// that test, and renaming `init_store` breaks this call at
/// compile time rather than a source-text scan.
async fn keyless_startup_housekeeping(keyless: &keyless::KeylessMatcher, pool: &SqlitePool) {
    keyless.init_store(pool).await;
}

/// Shell-only admin recovery (issues #118, #157): clears the
/// admin account and every session so the owner can register a
/// new username and password from an allowed admin host through
/// `/admin/setup`. Web account changes stay unavailable until
/// TLS-or-loopback.
async fn clear_admin_account_at(database_url: &str) -> Result<u64, Box<dyn std::error::Error>> {
    let pool = SqlitePool::connect(database_url).await?;
    db::init_schema(&pool).await?;
    admin_auth::harden_db_permissions(database_url);
    let removed = admin_auth::clear_admin_account(&pool).await?;
    pool.close().await;
    Ok(removed)
}

async fn run_clear_admin_account() -> Result<(), Box<dyn std::error::Error>> {
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://retro-hub.db?mode=rwc".to_string());
    // Never create a database here: a lost DATABASE_URL under
    // sudo must stop loudly, not clear a brand-new empty file.
    if let Err(e) = admin_auth::require_existing_db_file(&database_url) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    let removed = clear_admin_account_at(&database_url).await?;
    if removed > 0 {
        println!("Admin account cleared. All admin sessions have been signed out.");
    } else {
        println!("No admin account existed. All admin sessions have been signed out.");
    }
    println!(
        "Open /admin/setup from an allowed admin host to register the username and password again."
    );
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match std::env::args().nth(1).as_deref() {
        Some("clear-admin-account") => return run_clear_admin_account().await,
        Some("-h" | "--help") => {
            println!("usage: retro-hub-server [clear-admin-account]");
            return Ok(());
        }
        Some(other) => {
            eprintln!("unknown command: {other}");
            eprintln!("usage: retro-hub-server [clear-admin-account]");
            std::process::exit(2);
        }
        None => {}
    }
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://retro-hub.db?mode=rwc".to_string());
    let pool = SqlitePool::connect(&database_url).await?;
    db::init_schema(&pool).await?;
    admin_auth::harden_db_permissions(&database_url);

    let library_dir =
        std::env::var("RETRO_HUB_LIBRARY_DIR").unwrap_or_else(|_| "library".to_string());
    let root = Path::new(&library_dir);
    if root.is_dir() {
        // A failed scan must not stop the server from coming up with
        // whatever library it already has.
        match scan::discover(root) {
            Ok(discovered) => match db::apply_scan(&pool, &discovered).await {
                Ok(report) => println!(
                    "library scan of {library_dir}: {} found, {} unchanged, {} updated, {} removed, {} hashed, {} deferred, {} skipped",
                    report.found,
                    report.unchanged,
                    report.upserted,
                    report.removed,
                    report.hashed,
                    report.hash_deferred,
                    report.skipped
                ),
                Err(e) => eprintln!("library scan failed to store results: {e}"),
            },
            Err(e) => eprintln!("library scan of {library_dir} failed: {e}"),
        }
    } else {
        println!("library dir {library_dir} not found; serving empty library");
    }

    // Token source (issue #5 part 3): RETRO_HUB_TOKEN overrides;
    // otherwise a 256-bit token is generated once, stored in the
    // token file, and handed out once via a fresh pairing code.
    let env_token = std::env::var("RETRO_HUB_TOKEN")
        .ok()
        .filter(|t| !t.trim().is_empty());
    let (token, pairing_state) = match env_token {
        Some(t) => {
            println!("RETRO_HUB_TOKEN set; pairing disabled, downloads use that token");
            (Some(t), pairing::PairingState::disabled())
        }
        None => {
            let token_path = pairing::token_file_path();
            let token = pairing::load_or_create_token(&token_path)?;
            let mut ps = pairing::PairingState::disabled();
            let code = ps.new_code()?;
            println!(
                "download token stored in {} (never printed)",
                token_path.display()
            );
            println!(
                "Pairing code: {code}  (enter it in the client within 10 minutes; one use only, restart the server for a new code)"
            );
            (Some(token), ps)
        }
    };
    // Optional display metadata sidecar (issue #21 phase 1):
    // RETRO_HUB_METADATA_FILE wins; otherwise
    // <library>/.retro-hub/metadata.json. Missing = no metadata.
    let metadata_path = std::env::var("RETRO_HUB_METADATA_FILE")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(".retro-hub").join("metadata.json"));
    let metadata_store = metadata::MetadataStore::load(&metadata_path);
    println!("metadata sidecar: {}", metadata_path.display());
    // Opt-in online metadata (issue #21 phase 2): off unless
    // RETRO_HUB_METADATA_ONLINE=1. Wikidata facts are CC0.
    let online_enabled = std::env::var("RETRO_HUB_METADATA_ONLINE")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    let online_cache_path = metadata_path
        .parent()
        .map(|p| p.join("online-cache").join("wikidata.json"))
        .unwrap_or_else(|| PathBuf::from("online-cache/wikidata.json"));
    let online = providers::OnlineProvider::new(online_enabled, online_cache_path);
    if online_enabled {
        println!("online metadata: Wikidata (CC0) enabled, cached on disk");
    }
    // Keyless matching (issue #38, S4): opt-in like the Wikidata
    // provider, because enabling it sends file hashes to
    // hasheous.org and ROM file names (the local file name first,
    // then the canonical name) to the libretro-thumbnails CDN.
    // DATs are operator-supplied (RETRO_HUB_DAT_DIR or
    // <metadata dir>/dats); covers are stored under the metadata
    // dir's online-cache/covers. See keyless.rs module docs.
    let keyless_enabled = std::env::var("RETRO_HUB_METADATA_KEYLESS")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);
    let metadata_dir = metadata_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let dat_dir = std::env::var("RETRO_HUB_DAT_DIR")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| metadata_dir.join("dats"));
    let covers_dir = metadata_dir.join("online-cache").join("covers");
    let keyless = keyless::KeylessMatcher::new(keyless_enabled, &dat_dir, covers_dir);
    // Startup housekeeping: clear leftover temp cover writes and
    // enforce the cover-store cap once.
    keyless_startup_housekeeping(&keyless, &pool).await;
    // Save sync housekeeping (issue #6): sweep staged uploads
    // abandoned for over a day; only successful commits clean up
    // after themselves, so failures would otherwise pile up.
    saves::sweep_staging_at_startup(root);
    if keyless_enabled {
        println!(
            "keyless metadata: DAT identity + Hasheous + libretro-thumbnails enabled (DAT dir {})",
            dat_dir.display()
        );
    }

    // Admin login (issue #118, S6; username + password since
    // #157): fail closed until the first allowed admin visit
    // registers the single account through /admin/setup.
    let admin_hosts =
        admin_auth::hosts_from_env(std::env::var("RETRO_HUB_ADMIN_HOSTS").ok().as_deref());
    if !admin_auth::account_exists(&pool).await {
        println!(
            "web admin locked: no admin account yet. Open /admin/setup from an allowed admin host to choose the username and password."
        );
    }

    // Split admin listener (issue #130): with
    // RETRO_HUB_ADMIN_ADDR set to a loopback address, the
    // admin surface moves to its own listener (the target for
    // Tailscale Serve) and this main listener refuses admin
    // routes. Unset: one listener, behaviour unchanged.
    let admin_addr = match std::env::var("RETRO_HUB_ADMIN_ADDR") {
        Ok(raw) if !raw.trim().is_empty() => match parse_admin_addr(&raw) {
            Ok(addr) => Some(addr),
            Err(e) => {
                eprintln!("{e}; nothing started");
                std::process::exit(2);
            }
        },
        _ => None,
    };

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("retro-hub-server listening on http://127.0.0.1:{port}");
    let state = AppState {
        pool,
        root: root.to_path_buf(),
        token,
        pairing: std::sync::Arc::new(std::sync::Mutex::new(pairing_state)),
        metadata: std::sync::Arc::new(metadata_store),
        online: std::sync::Arc::new(online),
        keyless: std::sync::Arc::new(keyless),
        hash_locks: Default::default(),
        admin: std::sync::Arc::new(admin_auth::AdminAuthState {
            hosts: admin_hosts,
            ..Default::default()
        }),
        manual_covers_dir: metadata_dir.join("manual-covers"),
    };
    let main_surface = if admin_addr.is_some() {
        AdminSurface::NoAdmin
    } else {
        AdminSurface::All
    };
    if let Some(addr) = admin_addr {
        let admin_listener = tokio::net::TcpListener::bind(addr).await?;
        println!("web admin (this machine only): http://{addr}/admin");
        let admin_state = state.clone();
        tokio::spawn(async move {
            let serve = axum::serve(
                admin_listener,
                app_with_surface(admin_state, AdminSurface::AdminOnly)
                    .into_make_service_with_connect_info::<std::net::SocketAddr>(),
            );
            if let Err(e) = serve.await {
                eprintln!("admin listener failed: {e}");
            }
        });
    } else {
        println!("web admin (read-only): http://127.0.0.1:{port}/admin");
    }
    axum::serve(
        listener,
        app_with_surface(state, main_surface)
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    async fn seed_admin_session(pool: &SqlitePool) {
        // Admin is gated (issue #118): tests present this session.
        sqlx::query(
            "INSERT OR IGNORE INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES (?, ?, 0, 9999999999)",
        )
        .bind(crate::admin_auth::sha256_hex("test-session-token"))
        .bind(crate::admin_auth::sha256_hex("test-csrf"))
        .execute(pool)
        .await
        .expect("session row");
    }

    async fn test_app() -> Router {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        seed_admin_session(&pool).await;
        app(AppState {
            pool,
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        })
    }

    async fn test_app_surface(surface: AdminSurface) -> Router {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        seed_admin_session(&pool).await;
        app_with_surface(
            AppState {
                pool,
                root: PathBuf::from("."),
                token: None,
                pairing: pairing::shared_disabled(),
                metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
                online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
                keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
                hash_locks: Default::default(),
                admin: Default::default(),
                manual_covers_dir: std::path::PathBuf::from("manual-covers"),
            },
            surface,
        )
    }

    #[test]
    fn admin_addr_must_be_loopback_ip() {
        assert!(parse_admin_addr("127.0.0.1:3012").is_ok());
        assert!(parse_admin_addr("[::1]:3012").is_ok());
        assert!(
            parse_admin_addr("192.168.2.4:3012").is_err(),
            "LAN address refused"
        );
        assert!(
            parse_admin_addr("0.0.0.0:3012").is_err(),
            "wildcard refused"
        );
        assert!(
            parse_admin_addr("localhost:3012").is_err(),
            "name refused, IP only"
        );
        assert!(parse_admin_addr("junk").is_err());
    }

    /// Issue #130 (3): in split mode the main listener serves
    /// the client API only (admin paths plain 404, never a
    /// login redirect) and the admin listener serves only the
    /// admin surface (client API 404).
    #[tokio::test]
    async fn split_listeners_serve_disjoint_surfaces() {
        let main_app = test_app_surface(AdminSurface::NoAdmin).await;
        let (status, _, _) = get(main_app.clone(), "/api/systems").await;
        assert_eq!(
            status,
            StatusCode::OK,
            "client API stays on the main listener"
        );
        for uri in [
            "/admin",
            "/admin/login",
            "/admin/i18n.js",
            "/admin/api/providers",
        ] {
            let (status, headers, _) = get(main_app.clone(), uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "main listener refuses {uri}");
            assert!(
                headers.get(axum::http::header::LOCATION).is_none(),
                "no login redirect for {uri} on the main listener"
            );
        }
        let response = main_app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/admin/api/login")
                    .header("host", "127.0.0.1")
                    .body(Body::from(r#"{"password":"x"}"#))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "login POST refused on main"
        );

        let admin_app = test_app_surface(AdminSurface::AdminOnly).await;
        let (status, _, _) = get(admin_app.clone(), "/admin/login").await;
        assert_eq!(status, StatusCode::OK, "login page on the admin listener");
        let (status, _, _) = get(admin_app.clone(), "/admin").await;
        assert_eq!(
            status,
            StatusCode::OK,
            "admin index with session on admin listener"
        );
        let (status, _, _) = get(admin_app.clone(), "/api/systems").await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "client API absent on admin listener"
        );
        let (status, _, _) = get(admin_app.clone(), "/health").await;
        assert_eq!(
            status,
            StatusCode::NOT_FOUND,
            "health absent on admin listener"
        );
    }

    #[tokio::test]
    async fn health_endpoint_answers_ok() {
        let response = test_app()
            .await
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);

        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let health: Health = serde_json::from_slice(&bytes).expect("health json");
        assert_eq!(health.status, "ok");
        assert_eq!(health.service, "retro-hub-server");
    }

    /// Issues #72 item 4 / #75 item 2: the startup helper
    /// `main` calls must actually run `init_store`. Pinned
    /// behaviourally, not by source text: clearing leftover
    /// `*.tmp` cover writes is `init_store`'s signature
    /// effect, so emptying or bypassing the helper leaves the
    /// tmp file behind and fails here. (The cap pass and tmp
    /// cleanup inside `init_store` itself are pinned in
    /// keyless.rs; a rename of `init_store` breaks the helper
    /// at compile time.)
    #[tokio::test]
    async fn keyless_startup_housekeeping_runs_init_store() {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-startup-housekeeping-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let covers = dir.join("covers");
        std::fs::create_dir_all(&covers).expect("covers dir");
        std::fs::write(covers.join("keep.png"), b"png-bytes").expect("keep");
        std::fs::write(covers.join("leftover.png.tmp"), b"partial").expect("tmp");

        let matcher = keyless::KeylessMatcher::new(true, &dir.join("dats"), covers.clone());
        keyless_startup_housekeeping(&matcher, &pool).await;

        assert!(
            !covers.join("leftover.png.tmp").exists(),
            "startup housekeeping removed the leftover tmp cover write"
        );
        assert!(
            covers.join("keep.png").exists(),
            "real cover kept by startup housekeeping"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Issue #77 item 4: startup must call
    /// `saves::sweep_staging_at_startup` (the abandoned-upload
    /// sweep). The sweep behaviour itself is pinned in
    /// saves.rs; this pins the main.rs call site, so deleting
    /// the call fails here. Same guard shape as the keyless
    /// init_store pin above.
    #[test]
    fn main_calls_sweep_staging_at_startup() {
        let src = include_str!("main.rs");
        let needle = format!("saves::sweep_staging_at_{}({});", "startup", "root");
        assert_eq!(
            src.lines().filter(|line| line.trim() == needle).count(),
            1,
            "main() must call {needle} exactly once at startup"
        );
    }

    #[tokio::test]
    async fn systems_endpoint_lists_xbox360_first_system() {
        let response = test_app()
            .await
            .oneshot(
                Request::builder()
                    .uri("/api/systems")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        assert!(String::from_utf8_lossy(&bytes).contains("xbox360"));
    }

    #[tokio::test]
    async fn games_list_merges_metadata_and_image_endpoint_needs_token() {
        use axum::http::header;
        use std::fs;

        let dir = std::env::temp_dir().join(format!("retro-hub-meta-api-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("covers")).expect("covers dir");
        // Generated placeholder bytes only (no bundled artwork).
        fs::write(dir.join("covers/full.jpg"), b"fake-jpeg-bytes").expect("cover");
        fs::write(
            dir.join("metadata.json"),
            r#"{"xbox360/Full.iso": {"genre": "Shooter", "year": 2007,
                "developer": "Example Studio", "description": "One short sentence.",
                "cover": "covers/full.jpg", "last_played_unix": 1700000100}}"#,
        )
        .expect("sidecar");

        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        for (title, rel_path) in [("Full", "xbox360/Full.iso"), ("Bare", "xbox360/Bare.iso")] {
            sqlx::query(
                "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
                 VALUES ('xbox360', ?, ?, 'file', 10, 0, NULL, 'deferred')",
            )
            .bind(title)
            .bind(rel_path)
            .execute(&pool)
            .await
            .expect("insert game");
        }
        let store = metadata::MetadataStore::load(&dir.join("metadata.json"));
        seed_admin_session(&pool).await;
        let app = app(AppState {
            pool: pool.clone(),
            root: PathBuf::from("."),
            token: Some("secret".to_string()),
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(store),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });

        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/games?system=xbox360")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        assert_eq!(games.len(), 2);
        let full = games.iter().find(|g| g.title == "Full").expect("full");
        assert_eq!(full.genre.as_deref(), Some("Shooter"));
        assert_eq!(full.year, Some(2007));
        assert_eq!(full.developer.as_deref(), Some("Example Studio"));
        assert_eq!(full.description.as_deref(), Some("One short sentence."));
        assert_eq!(full.last_played_unix, Some(1_700_000_100));
        assert_eq!(
            full.cover.as_deref(),
            Some(format!("/api/games/{}/image/cover", full.id).as_str())
        );
        assert_eq!(full.art, None);
        // Server never reports the client-side `cached` field.
        assert!(!String::from_utf8_lossy(&bytes).contains("cached"));
        let bare = games.iter().find(|g| g.title == "Bare").expect("bare");
        assert_eq!(bare.genre, None);
        assert_eq!(bare.cover, None);
        assert_eq!(bare.year, None);

        let image_uri = format!("/api/games/{}/image/cover", full.id);
        for (token, expected) in [
            (None, StatusCode::UNAUTHORIZED),
            (Some("secret"), StatusCode::OK),
        ] {
            let mut builder = Request::builder().uri(&image_uri);
            if let Some(t) = token {
                builder = builder.header(header::AUTHORIZATION, format!("Bearer {t}"));
            }
            let response = app
                .clone()
                .oneshot(builder.body(Body::empty()).expect("request"))
                .await
                .expect("response");
            assert_eq!(response.status(), expected, "token: {token:?}");
            if expected == StatusCode::OK {
                assert_eq!(
                    response.headers().get(header::CONTENT_TYPE).unwrap(),
                    "image/jpeg"
                );
                let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .expect("body");
                assert_eq!(&bytes[..], b"fake-jpeg-bytes");
            }
        }
        // Unknown kind / missing art: 404, never a filesystem leak.
        for uri in [
            format!("/api/games/{}/image/banner", full.id),
            format!("/api/games/{}/image/art", full.id),
            "/api/games/9999/image/cover".to_string(),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(&uri)
                        .header(header::AUTHORIZATION, "Bearer secret")
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "uri {uri}");
        }
        let _ = fs::remove_dir_all(&dir);
        let _ = pool;
    }

    /// Regression (PR #22 review, Medium 2; strengthened in #23):
    /// with the online provider enabled and nothing cached, the
    /// list must answer from sidecar+cache (i.e. without the
    /// facts) instead of blocking on provider fetches; warming
    /// happens in the background for a later listing. The
    /// provider's warm gate never opens, so a listing that waited
    /// on warming (inline fetch) would hang and trip the timeout
    /// below, whatever the network does.
    #[tokio::test]
    async fn games_list_does_not_wait_on_online_provider() {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-online-list-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        sqlx::query(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('xbox360', 'Uncached Game', 'xbox360/Uncached.iso', 'file', 10, 0, NULL, 'deferred')",
        )
        .execute(&pool)
        .await
        .expect("insert game");
        seed_admin_session(&pool).await;
        let app = app(AppState {
            pool,
            root: PathBuf::from("."),
            token: Some("secret".to_string()),
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            // Enabled and empty cache, with warming blocked on a
            // gate that never opens: the list must not wait.
            online: std::sync::Arc::new(providers::OnlineProvider::with_warm_gate(
                true,
                dir.join("wikidata-cache.json"),
                std::sync::Arc::new(tokio::sync::Notify::new()),
            )),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            app.oneshot(
                Request::builder()
                    .uri("/api/games?system=xbox360")
                    .body(Body::empty())
                    .expect("request"),
            ),
        )
        .await
        .expect("list must not wait on the blocked provider warm")
        .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].genre, None, "list answered without provider facts");
        assert_eq!(games[0].year, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn games_endpoint_starts_empty() {
        let response = test_app()
            .await
            .oneshot(
                Request::builder()
                    .uri("/api/games?system=xbox360")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body");
        assert_eq!(String::from_utf8_lossy(&bytes).trim(), "[]");
    }

    async fn get(app: Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let response = app
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header("host", "127.0.0.1")
                    .header("cookie", "rh_admin=test-session-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .expect("body")
            .to_vec();
        (status, headers, bytes)
    }

    /// S1 (issue #36; #182): the embedded admin pages serve with a
    /// same-origin CSP, the seven shared system SVGs answer as
    /// image/svg+xml, and unknown assets are 404 (never a filesystem
    /// lookup).
    #[tokio::test]
    async fn admin_pages_serve_embedded_with_self_csp() {
        let app = test_app().await;
        for (uri, content_type, needle) in [
            ("/admin", "text/html", "id=\"app\""),
            ("/admin/", "text/html", "/admin/app.js"),
            ("/admin/style.css", "text/css", "--bg: #0e1315"),
            ("/admin/i18n.js", "text/javascript", "pt-BR"),
            ("/admin/logic.js", "text/javascript", "summarizeSystems"),
            ("/admin/app.js", "text/javascript", "/api/systems"),
        ] {
            let (status, headers, bytes) = get(app.clone(), uri).await;
            assert_eq!(status, StatusCode::OK, "uri {uri}");
            let ct = headers.get(axum::http::header::CONTENT_TYPE).unwrap();
            assert!(
                ct.to_str().unwrap().contains(content_type),
                "uri {uri}: {ct:?}"
            );
            let csp = headers
                .get(axum::http::header::CONTENT_SECURITY_POLICY)
                .expect("csp header")
                .to_str()
                .unwrap();
            assert!(csp.contains("default-src 'self'"), "uri {uri}: {csp}");
            assert!(csp.contains("script-src 'self'"), "uri {uri}: {csp}");
            assert!(
                String::from_utf8_lossy(&bytes).contains(needle),
                "uri {uri} missing {needle:?}"
            );
        }
        let (status, _, _) = get(app.clone(), "/favicon.ico").await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        // No inline script in the shell (CSP would block it anyway).
        let (_, _, bytes) = get(app.clone(), "/admin").await;
        assert!(!String::from_utf8_lossy(&bytes).contains("<script>"));
        // No inline style attributes either: style-src 'self' has
        // no 'unsafe-inline', so hues must come from style.css
        // classes (regression: cover slots rendered invisible).
        let (_, _, bytes) = get(app.clone(), "/admin/app.js").await;
        assert!(
            !String::from_utf8_lossy(&bytes).contains("style=\""),
            "app.js must not use inline style attributes"
        );

        for system in ["xbox360", "snes", "gba", "gb", "gbc", "nds", "psp"] {
            let uri = format!("/admin/assets/{system}.svg");
            let (status, headers, bytes) = get(app.clone(), &uri).await;
            assert_eq!(status, StatusCode::OK, "uri {uri}");
            assert_eq!(
                headers.get(axum::http::header::CONTENT_TYPE).unwrap(),
                "image/svg+xml"
            );
            let body = String::from_utf8_lossy(&bytes);
            assert!(body.contains("<svg"), "uri {uri} is an SVG");
            assert!(
                body.contains("viewBox=\"0 0 560 400\""),
                "uri {uri} shares the family viewBox"
            );
            assert!(
                !body.contains("<script"),
                "uri {uri} stays a static drawing"
            );
        }
        for uri in [
            "/admin/assets/nes.svg",
            // The old photo files and other formats stay gone (#182).
            "/admin/assets/xbox360.png",
            "/admin/assets/gb.png",
            "/admin/assets/../style.css",
            "/admin/nope.js",
        ] {
            let (status, _, _) = get(app.clone(), uri).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "uri {uri}");
        }
    }

    /// S2 (issue #37): the detail endpoint answers one game plus
    /// its real file list with no token and no side effects — a
    /// deferred hash stays deferred (unlike the manifest, it never
    /// hashes or writes), unknown ids are 404, and a traversal row
    /// lists no files.
    #[tokio::test]
    async fn game_detail_lists_files_without_token_or_hashing() {
        use std::fs;

        let dir = std::env::temp_dir().join(format!("retro-hub-detail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let root = dir.join("library");
        fs::create_dir_all(root.join("xbox360/GOD Game")).expect("god dir");
        fs::write(root.join("xbox360/Game.iso"), b"0123456789").expect("iso");
        fs::write(root.join("xbox360/GOD Game/data0000"), b"AAAA").expect("d0");
        fs::write(root.join("xbox360/GOD Game/data0001"), b"BB").expect("d1");
        fs::write(dir.join("outside.iso"), b"secret").expect("outside");

        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        let found = scan::discover(&root).expect("discover");
        db::apply_scan(&pool, &found).await.expect("apply");
        let games = db::list_games(&pool, Some("xbox360")).await.expect("list");
        let god = games.iter().find(|g| g.title == "GOD Game").expect("god");
        let single = games.iter().find(|g| g.title == "Game").expect("single");
        // Force the single-file game back to deferred: detail must
        // report it as not computed and must not fill it in.
        sqlx::query("UPDATE games SET sha256 = NULL, hash_state = 'deferred' WHERE id = ?")
            .bind(single.id)
            .execute(&pool)
            .await
            .expect("defer");
        sqlx::query(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('xbox360', 'Escape', '../outside.iso', 'file', 6, 0, NULL, 'deferred')",
        )
        .execute(&pool)
        .await
        .expect("insert escape row");
        let games = db::list_games(&pool, None).await.expect("list2");
        let escape = games.iter().find(|g| g.title == "Escape").expect("escape");

        let app = app(AppState {
            pool: pool.clone(),
            root,
            // A token is configured: detail must still answer
            // without it (read-only admin until S6), unlike the
            // manifest and download endpoints.
            token: Some("secret".to_string()),
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });

        let (status, _, bytes) = get(app.clone(), &format!("/api/games/{}/detail", god.id)).await;
        assert_eq!(status, StatusCode::OK);
        let detail: retro_hub_core::GameManifest =
            serde_json::from_slice(&bytes).expect("detail json");
        assert_eq!(detail.game.title, "GOD Game");
        let names: Vec<(&str, u64)> = detail
            .files
            .iter()
            .map(|f| (f.name.as_str(), f.size_bytes))
            .collect();
        assert_eq!(names, vec![("data0000", 4), ("data0001", 2)]);

        let (status, _, bytes) =
            get(app.clone(), &format!("/api/games/{}/detail", single.id)).await;
        assert_eq!(status, StatusCode::OK);
        let detail: retro_hub_core::GameManifest =
            serde_json::from_slice(&bytes).expect("detail json");
        assert_eq!(detail.files.len(), 1);
        assert_eq!(detail.files[0].name, "Game.iso");
        assert_eq!(detail.game.sha256, None);
        assert_eq!(detail.game.hash_state, retro_hub_core::HashState::Deferred);
        let stored = db::get_game(&pool, single.id)
            .await
            .expect("get")
            .expect("stored");
        assert_eq!(
            stored.sha256, None,
            "detail must not compute or store hashes"
        );
        assert_eq!(stored.hash_state, retro_hub_core::HashState::Deferred);

        let (status, _, _) = get(app.clone(), "/api/games/9999/detail").await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, _, bytes) =
            get(app.clone(), &format!("/api/games/{}/detail", escape.id)).await;
        assert_eq!(status, StatusCode::OK);
        let detail: retro_hub_core::GameManifest =
            serde_json::from_slice(&bytes).expect("detail json");
        assert!(detail.files.is_empty(), "traversal row must list no files");

        let response = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!("/api/games/{}/detail", god.id))
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);

        let _ = fs::remove_dir_all(&dir);
        let _ = pool;
    }

    /// Issue #7 first write slice: manual metadata overrides live
    /// only in their table, writes need session + CSRF, invalid
    /// bodies change nothing, and restore-original brings the
    /// scanned values back. ROM files are never involved.
    #[tokio::test]
    async fn metadata_override_write_flow_auth_csrf_and_validation() {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        seed_admin_session(&pool).await;
        let game_id: i64 = sqlx::query_scalar(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('snes', 'Wrong Name', 'metadata-write-test.sfc', 'file', 10, 0, NULL, 'deferred') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .expect("insert game");
        let app = app(AppState {
            pool: pool.clone(),
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });
        let uri = format!("/admin/api/games/{game_id}/metadata-override");
        let cookie = "rh_admin=test-session-token";
        async fn call(
            app: Router,
            method: &str,
            uri: String,
            headers: Vec<(&str, String)>,
            body: &str,
        ) -> (StatusCode, Vec<u8>) {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1");
            if !body.is_empty() {
                req = req.header("content-type", "application/json");
            }
            for (k, v) in &headers {
                req = req.header(*k, v.as_str());
            }
            let response = app
                .oneshot(req.body(Body::from(body.to_string())).expect("request"))
                .await
                .expect("response");
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body")
                .to_vec();
            (status, bytes)
        }
        let authed = || {
            vec![
                ("cookie", cookie.to_string()),
                ("x-admin-csrf", "test-csrf".to_string()),
            ]
        };

        // No session: the guard refuses before anything else.
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![],
            r#"{"title":"Fixed Name"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        // Session but no CSRF header: 403, and nothing is stored.
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![("cookie", cookie.to_string())],
            r#"{"title":"Fixed Name"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(db::load_override(&pool, game_id)
            .await
            .expect("load")
            .is_none());

        // Valid write: effective shows the correction, original
        // keeps the scanned title.
        let (status, bytes) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            authed(),
            r#"{"title":"Fixed Name","genre":"RPG","year":1999}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&bytes).expect("override json");
        assert_eq!(v["original"]["title"], "Wrong Name");
        assert_eq!(v["override"]["title"], "Fixed Name");
        assert_eq!(v["effective"]["title"], "Fixed Name");
        assert_eq!(v["effective"]["year"], 1999);

        // The client-facing list and detail show the correction,
        // and provenance reports the manual source for genre/year.
        let (status, _, bytes) = get(app.clone(), "/api/games").await;
        assert_eq!(status, StatusCode::OK);
        let games: serde_json::Value = serde_json::from_slice(&bytes).expect("list json");
        let listed = games
            .as_array()
            .expect("list")
            .iter()
            .find(|g| g["id"] == game_id)
            .expect("listed game");
        assert_eq!(listed["title"], "Fixed Name");
        let (status, _, bytes) = get(app.clone(), &format!("/api/games/{game_id}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        let detail: serde_json::Value = serde_json::from_slice(&bytes).expect("detail json");
        assert_eq!(detail["game"]["title"], "Fixed Name");
        assert_eq!(detail["provenance"]["genre"], "manual");
        assert_eq!(detail["provenance"]["year"], "manual");
        assert_eq!(detail["provenance"]["title"], "manual");
        // Hash state untouched by the override: still honestly deferred.
        assert_eq!(detail["verification"]["state"], "unverified");

        // Validation: bad year and unknown fields are refused and
        // change nothing.
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            authed(),
            r#"{"year":1200}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(app.clone(), "PUT", uri.clone(), authed(), r#"{"bogus":1}"#).await;
        assert!(status == StatusCode::BAD_REQUEST || status == StatusCode::UNPROCESSABLE_ENTITY);
        let (status, bytes) = call(app.clone(), "GET", uri.clone(), authed(), "").await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&bytes).expect("override json");
        assert_eq!(
            v["effective"]["title"], "Fixed Name",
            "refusals changed nothing"
        );

        // Unknown game: 404 behind the same auth.
        let (status, _) = call(
            app.clone(),
            "PUT",
            "/admin/api/games/999999/metadata-override".to_string(),
            authed(),
            r#"{"title":"Ghost"}"#,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // DELETE without CSRF refuses; with CSRF it restores the
        // original values.
        let (status, _) = call(
            app.clone(),
            "DELETE",
            uri.clone(),
            vec![("cookie", cookie.to_string())],
            "",
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, bytes) = call(app.clone(), "DELETE", uri.clone(), authed(), "").await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&bytes).expect("override json");
        assert!(v["override"].is_null(), "override cleared: {v}");
        assert_eq!(v["effective"]["title"], "Wrong Name");
        assert!(db::load_override(&pool, game_id)
            .await
            .expect("load")
            .is_none());
        // And the games row itself was never rewritten.
        let title: String = sqlx::query_scalar("SELECT title FROM games WHERE id = ?")
            .bind(game_id)
            .fetch_one(&pool)
            .await
            .expect("title row");
        assert_eq!(title, "Wrong Name");
    }

    /// Issue #7 cover slice: an applied manual cover needs
    /// session + CSRF, only sniffed PNG/JPEG/WebP within the cap
    /// is stored, it wins in list/detail/image serving, and
    /// removing it restores the original state (no cover here).
    /// ROM row data is never rewritten.
    #[tokio::test]
    async fn cover_override_write_flow_auth_csrf_and_validation() {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        seed_admin_session(&pool).await;
        let covers_dir = std::env::temp_dir().join(format!(
            "retro-hub-cover-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&covers_dir);
        let game_id: i64 = sqlx::query_scalar(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('snes', 'Cover Game', 'cover-write-test.sfc', 'file', 10, 0, NULL, 'deferred') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .expect("insert game");
        let app = app(AppState {
            pool: pool.clone(),
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: covers_dir.clone(),
        });
        let uri = format!("/admin/api/games/{game_id}/cover");
        let cookie = "rh_admin=test-session-token";
        async fn call_bytes(
            app: Router,
            method: &str,
            uri: String,
            headers: Vec<(&str, String)>,
            body: Vec<u8>,
        ) -> (StatusCode, Vec<u8>) {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1");
            for (k, v) in &headers {
                req = req.header(*k, v.as_str());
            }
            let response = app
                .oneshot(req.body(Body::from(body)).expect("request"))
                .await
                .expect("response");
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body")
                .to_vec();
            (status, bytes)
        }
        let authed = |ct: &str| {
            vec![
                ("cookie", cookie.to_string()),
                ("x-admin-csrf", "test-csrf".to_string()),
                ("content-type", ct.to_string()),
            ]
        };
        let png: Vec<u8> = {
            let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
            v.extend_from_slice(b"fake-png-payload");
            v
        };
        let jpeg: Vec<u8> = {
            let mut v = b"\xff\xd8\xff\xe0".to_vec();
            v.extend_from_slice(b"fake-jpeg-payload");
            v
        };

        // No session: refused; session without CSRF: refused.
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![("content-type", "image/png".to_string())],
            png.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![
                ("cookie", cookie.to_string()),
                ("content-type", "image/png".to_string()),
            ],
            png.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(db::load_cover_override(&pool, game_id)
            .await
            .expect("load")
            .is_none());

        // Not an image, and a lying Content-Type: both refused,
        // nothing stored.
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            authed("image/png"),
            b"<html>not an image</html>".to_vec(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            authed("image/jpeg"),
            png.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        // Oversize body: refused by the route cap before storage.
        let mut oversize = b"\x89PNG\r\n\x1a\n".to_vec();
        oversize.resize(metadata::MAX_IMAGE_BYTES as usize + 1, 0);
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            authed("image/png"),
            oversize,
        )
        .await;
        assert!(
            status == StatusCode::PAYLOAD_TOO_LARGE || status == StatusCode::BAD_REQUEST,
            "oversize refused, got {status}"
        );
        assert!(db::load_cover_override(&pool, game_id)
            .await
            .expect("load")
            .is_none());
        assert!(!covers_dir.join(format!("{game_id}.png")).exists());

        // Unknown game behind the same auth: 404.
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            "/admin/api/games/999999/cover".to_string(),
            authed("image/png"),
            png.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Valid apply: status reports the manual cover, the file
        // and pointer exist, and list/detail/image all serve it.
        let (status, bytes) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            authed("image/png"),
            png.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&bytes).expect("cover json");
        assert_eq!(v["manual"], true);
        assert_eq!(v["mime"], "image/png");
        assert_eq!(v["size_bytes"], png.len() as u64);
        let row = db::load_cover_override(&pool, game_id)
            .await
            .expect("load")
            .expect("row stored");
        assert_eq!(row.ext, "png");
        assert!(covers_dir.join(format!("{game_id}.png")).exists());

        let (status, _, bytes) = get(app.clone(), "/api/games").await;
        assert_eq!(status, StatusCode::OK);
        let games: serde_json::Value = serde_json::from_slice(&bytes).expect("list json");
        let listed = games
            .as_array()
            .expect("list")
            .iter()
            .find(|g| g["id"] == game_id)
            .expect("listed game");
        assert_eq!(listed["cover"], format!("/api/games/{game_id}/image/cover"));
        assert!(
            listed["cover_version"].is_string(),
            "version marker set: {listed}"
        );
        let (status, _, bytes) = get(app.clone(), &format!("/api/games/{game_id}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        let detail: serde_json::Value = serde_json::from_slice(&bytes).expect("detail json");
        assert_eq!(detail["provenance"]["cover"], "manual");
        assert_eq!(detail["media"][0]["kind"], "cover");
        assert_eq!(detail["media"][0]["present"], true);
        let (status, _, bytes) =
            get(app.clone(), &format!("/admin/games/{game_id}/image/cover")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(bytes, png, "admin image serves the applied bytes");

        // Replacing with a JPEG drops the PNG file.
        let (status, _) = call_bytes(
            app.clone(),
            "PUT",
            uri.clone(),
            authed("image/jpeg"),
            jpeg.clone(),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(covers_dir.join(format!("{game_id}.jpg")).exists());
        assert!(!covers_dir.join(format!("{game_id}.png")).exists());

        // DELETE without CSRF refuses; with CSRF it restores the
        // original state: no manual cover, file and row gone,
        // image endpoint back to 404 (no provider cover here).
        let no_csrf = vec![("cookie", cookie.to_string())];
        let (status, _) = call_bytes(app.clone(), "DELETE", uri.clone(), no_csrf, Vec::new()).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert!(db::load_cover_override(&pool, game_id)
            .await
            .expect("load")
            .is_some());
        let (status, bytes) =
            call_bytes(app.clone(), "DELETE", uri.clone(), authed(""), Vec::new()).await;
        assert_eq!(status, StatusCode::OK);
        let v: serde_json::Value = serde_json::from_slice(&bytes).expect("cover json");
        assert_eq!(v["manual"], false);
        assert!(db::load_cover_override(&pool, game_id)
            .await
            .expect("load")
            .is_none());
        assert!(!covers_dir.join(format!("{game_id}.jpg")).exists());
        let (status, _, _) = get(app.clone(), &format!("/admin/games/{game_id}/image/cover")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _, bytes) = get(app.clone(), &format!("/api/games/{game_id}/detail")).await;
        assert_eq!(status, StatusCode::OK);
        let detail: serde_json::Value = serde_json::from_slice(&bytes).expect("detail json");
        assert!(
            detail["provenance"].get("cover").is_none(),
            "no cover source: {detail}"
        );
        assert_eq!(detail["media"][0]["present"], false);

        // The games row itself was never rewritten.
        let title: String = sqlx::query_scalar("SELECT title FROM games WHERE id = ?")
            .bind(game_id)
            .fetch_one(&pool)
            .await
            .expect("title row");
        assert_eq!(title, "Cover Game");
        let _ = std::fs::remove_dir_all(&covers_dir);
    }

    /// Issue #7 slice 1: per-machine system visibility. No
    /// header / unknown machine / no selection = allow all
    /// (unchanged default); a stored selection hides other
    /// systems from that machine's listing only; an empty
    /// stored selection hides everything; clearing restores
    /// the default. Writes need session + CSRF and known
    /// systems. Pairing/token auth is untouched.
    #[tokio::test]
    async fn machine_systems_selection_filters_listing_default_allow_all() {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        seed_admin_session(&pool).await;
        for (system, rel) in [
            ("snes", "mach-a.sfc"),
            ("gba", "mach-b.gba"),
            ("xbox360", "mach-c.iso"),
        ] {
            sqlx::query(
                "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state) \
                 VALUES (?, 'Game', ?, 'file', 10, 0, NULL, 'deferred')",
            )
            .bind(system)
            .bind(rel)
            .execute(&pool)
            .await
            .expect("insert game");
        }
        let app = app(AppState {
            pool: pool.clone(),
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: PathBuf::from("manual-covers"),
        });
        async fn call(
            app: Router,
            method: &str,
            uri: String,
            headers: Vec<(&str, String)>,
            body: &str,
        ) -> (StatusCode, Vec<u8>) {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header("host", "127.0.0.1");
            if !body.is_empty() {
                req = req.header("content-type", "application/json");
            }
            for (k, v) in &headers {
                req = req.header(*k, v.as_str());
            }
            let response = app
                .oneshot(req.body(Body::from(body.to_string())).expect("request"))
                .await
                .expect("response");
            let status = response.status();
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .expect("body")
                .to_vec();
            (status, bytes)
        }
        async fn listed_systems(app: Router, machine: Option<&str>) -> Vec<String> {
            let headers = match machine {
                Some(id) => vec![("x-machine-id", id.to_string())],
                None => vec![],
            };
            let (status, bytes) = call(app, "GET", "/api/games".to_string(), headers, "").await;
            assert_eq!(status, StatusCode::OK);
            let games: serde_json::Value = serde_json::from_slice(&bytes).expect("list json");
            let mut systems: Vec<String> = games
                .as_array()
                .expect("list")
                .iter()
                .map(|g| g["system_id"].as_str().expect("system").to_string())
                .collect();
            systems.sort();
            systems
        }
        let cookie = "rh_admin=test-session-token";
        let authed = || {
            vec![
                ("cookie", cookie.to_string()),
                ("x-admin-csrf", "test-csrf".to_string()),
            ]
        };
        let all_three = vec!["gba".to_string(), "snes".to_string(), "xbox360".to_string()];

        // Default unchanged: no header lists everything.
        assert_eq!(listed_systems(app.clone(), None).await, all_three);
        // Unknown machine header: still everything, and the
        // machine is noted as seen with no selection stored.
        assert_eq!(
            listed_systems(app.clone(), Some("mach-new1")).await,
            all_three
        );
        let seen = db::load_machine(&pool, "mach-new1")
            .await
            .expect("load")
            .expect("seen row registered");
        assert_eq!(seen.selection, db::MachineSelection::None);
        // Malformed machine id is ignored, never a filter.
        assert_eq!(
            listed_systems(app.clone(), Some("bad id!")).await,
            all_three
        );

        let uri = "/admin/api/machines/mach-new1/systems".to_string();
        // Session guard and CSRF on the write.
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![],
            r#"{"systems":["snes"]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            vec![("cookie", cookie.to_string())],
            r#"{"systems":["snes"]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        // Unknown system and malformed machine id are refused
        // and change nothing.
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            authed(),
            r#"{"systems":["atari2600"]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, _) = call(
            app.clone(),
            "PUT",
            "/admin/api/machines/bad.id/systems".to_string(),
            authed(),
            r#"{"systems":["snes"]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            db::load_machine(&pool, "mach-new1")
                .await
                .expect("load")
                .expect("row")
                .selection,
            db::MachineSelection::None,
            "refusals stored nothing"
        );

        // Store a selection: only that machine's listing narrows.
        let (status, bytes) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            authed(),
            r#"{"systems":["snes","snes"]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let machines: serde_json::Value = serde_json::from_slice(&bytes).expect("machines json");
        let mine = machines
            .as_array()
            .expect("machines")
            .iter()
            .find(|m| m["id"] == "mach-new1")
            .expect("machine listed");
        assert_eq!(mine["selection"], serde_json::json!(["snes"]), "deduped");
        assert_eq!(mine["allowed"], serde_json::json!(["snes"]));
        assert_eq!(
            listed_systems(app.clone(), Some("mach-new1")).await,
            vec!["snes".to_string()]
        );
        assert_eq!(listed_systems(app.clone(), None).await, all_three);
        assert_eq!(
            listed_systems(app.clone(), Some("mach-other")).await,
            all_three,
            "other machines are unaffected"
        );

        // An empty stored selection hides everything from that
        // machine (distinct from no selection at all).
        let (status, _) = call(
            app.clone(),
            "PUT",
            uri.clone(),
            authed(),
            r#"{"systems":[]}"#,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(listed_systems(app.clone(), Some("mach-new1"))
            .await
            .is_empty());

        // Clearing returns to the allow-all default; the
        // machine stays known. Unknown machine clear is 404.
        let (status, _) = call(app.clone(), "DELETE", uri.clone(), authed(), "").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            listed_systems(app.clone(), Some("mach-new1")).await,
            all_three
        );
        assert_eq!(
            db::load_machine(&pool, "mach-new1")
                .await
                .expect("load")
                .expect("row")
                .selection,
            db::MachineSelection::None
        );
        let (status, _) = call(
            app.clone(),
            "DELETE",
            "/admin/api/machines/mach-ghost/systems".to_string(),
            authed(),
            "",
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        // The machines list itself is session-guarded.
        let (status, _) = call(
            app.clone(),
            "GET",
            "/admin/api/machines".to_string(),
            vec![],
            "",
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    /// Issue #7 slice 1: a stored machine selection lives in
    /// the SQLite store, so it survives a restart (new pool
    /// over the same file).
    #[tokio::test]
    async fn machine_selection_survives_reconnect() {
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-machpersist-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let url = format!("sqlite://{}?mode=rwc", dir.join("machines.db").display());
        {
            let pool = SqlitePool::connect(&url).await.expect("pool 1");
            db::init_schema(&pool).await.expect("schema");
            db::upsert_machine_selection(&pool, "mach-persist", &["gba".to_string()], 42)
                .await
                .expect("store");
            pool.close().await;
        }
        let pool = SqlitePool::connect(&url).await.expect("pool 2");
        let row = db::load_machine(&pool, "mach-persist")
            .await
            .expect("load")
            .expect("row after reconnect");
        assert_eq!(
            row.selection,
            db::MachineSelection::Selected(vec!["gba".to_string()])
        );
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// S4 (issue #38): a keyless cache row fills listing fields
    /// and its cover file serves through the capped image
    /// endpoints — token-gated for the paired client, open
    /// read-only for the admin UI (same posture as detail until
    /// S6). A cover path escaping the covers dir is refused.
    #[tokio::test]
    async fn keyless_cache_covers_merge_and_serve_capped() {
        use std::fs;

        let dir = std::env::temp_dir().join(format!("retro-hub-s4-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let covers = dir.join("covers");
        fs::create_dir_all(&covers).expect("covers dir");
        let png: &[u8] = b"\x89PNG\r\n\x1a\nfake-cover";
        fs::write(covers.join("cover.png"), png).expect("cover file");
        fs::write(dir.join("evil.png"), png).expect("outside file");

        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        sqlx::query(
            "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES ('snes', 'Chrono-ish', 'snes/Chrono.sfc', 'file', 10, 0, NULL, 'deferred')",
        )
        .execute(&pool)
        .await
        .expect("insert game");
        sqlx::query(
            "INSERT INTO metadata_cache
                 (rel_path, canonical_name, source, description, cover_file,
                  size_bytes, modified_unix, fetched_unix)
             VALUES ('snes/Chrono.sfc', 'Chrono Trigger (USA).sfc', 'Hasheous',
                     'A timeless epic.', 'cover.png', 10, 0, 1700000000)",
        )
        .execute(&pool)
        .await
        .expect("cache row");

        let matcher = keyless::KeylessMatcher::new(true, &dir.join("dats"), covers.clone());
        seed_admin_session(&pool).await;
        let app = app(AppState {
            pool: pool.clone(),
            root: dir.clone(),
            token: Some("secret".to_string()),
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(matcher),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });

        let (status, _, bytes) = get(app.clone(), "/api/games").await;
        assert_eq!(status, StatusCode::OK);
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        let g = &games[0];
        assert_eq!(
            g.cover.as_deref(),
            Some(format!("/api/games/{}/image/cover", g.id).as_str())
        );
        assert_eq!(g.metadata_source.as_deref(), Some("Hasheous"));
        assert_eq!(g.description.as_deref(), Some("A timeless epic."));
        // #68: the listing carries the cover file's version
        // marker, and replacing the file at the same path (no
        // DB or games-field change) moves it.
        let version_before = g.cover_version.clone().expect("cover version");
        fs::write(
            covers.join("cover.png"),
            b"\x89PNG\r\n\x1a\nreplaced-cover-bytes",
        )
        .expect("replace cover file");
        let (status, _, bytes) = get(app.clone(), "/api/games").await;
        assert_eq!(status, StatusCode::OK);
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        let g = &games[0];
        assert_eq!(
            g.cover.as_deref(),
            Some(format!("/api/games/{}/image/cover", g.id).as_str())
        );
        assert_ne!(
            g.cover_version.as_deref(),
            Some(version_before.as_str()),
            "replaced keyless cover file must change cover_version"
        );

        // Admin image: session-gated since S6 (#118); get() presents the test session.
        let (status, headers, bytes) =
            get(app.clone(), &format!("/admin/games/{}/image/cover", g.id)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers.get(axum::http::header::CONTENT_TYPE).unwrap(),
            "image/png"
        );
        assert_eq!(
            headers
                .get(axum::http::header::X_CONTENT_TYPE_OPTIONS)
                .unwrap(),
            "nosniff"
        );
        assert_eq!(&bytes[..], b"\x89PNG\r\n\x1a\nreplaced-cover-bytes");
        // Paired-client image: still token-gated.
        let (status, _, _) = get(app.clone(), &format!("/api/games/{}/image/cover", g.id)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(format!("/api/games/{}/image/cover", g.id))
                    .header(axum::http::header::AUTHORIZATION, "Bearer secret")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        // No art cached: 404, never a guess.
        let (status, _, _) = get(app.clone(), &format!("/admin/games/{}/image/art", g.id)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        // Tampered cover path escaping the covers dir: refused.
        sqlx::query("UPDATE metadata_cache SET cover_file = '../evil.png'")
            .execute(&pool)
            .await
            .expect("tamper");
        let (status, _, _) = get(app.clone(), &format!("/admin/games/{}/image/cover", g.id)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let _ = fs::remove_dir_all(&dir);
        let _ = pool;
    }

    /// S1 (issue #36): a seeded DB answers the endpoints the admin
    /// renders from, and the admin surface has no write routes.
    #[tokio::test]
    async fn admin_seeded_library_endpoints_and_no_writes() {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        for (system_id, title, rel_path, size) in [
            ("snes", "Chrono-ish", "snes/Chrono.sfc", 2048_i64),
            ("snes", "Aster Adventure", "snes/Aster.sfc", 4096),
            ("xbox360", "Halo-ish", "xbox360/Halo.iso", 8192),
        ] {
            sqlx::query(
                "INSERT INTO games (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
                 VALUES (?, ?, ?, 'file', ?, 0, NULL, 'deferred')",
            )
            .bind(system_id)
            .bind(title)
            .bind(rel_path)
            .bind(size)
            .execute(&pool)
            .await
            .expect("insert game");
        }
        seed_admin_session(&pool).await;
        let app = app(AppState {
            pool: pool.clone(),
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
            metadata: std::sync::Arc::new(metadata::MetadataStore::empty()),
            online: std::sync::Arc::new(providers::OnlineProvider::disabled()),
            keyless: std::sync::Arc::new(keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });

        let (status, _, bytes) = get(app.clone(), "/api/systems").await;
        assert_eq!(status, StatusCode::OK);
        let systems: Vec<SystemInfo> = serde_json::from_slice(&bytes).expect("systems json");
        assert!(systems.iter().any(|s| s.id == "snes"));
        assert!(systems.iter().any(|s| s.id == "xbox360"));

        let (status, _, bytes) = get(app.clone(), "/api/games?system=snes").await;
        assert_eq!(status, StatusCode::OK);
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        assert_eq!(games.len(), 2);
        assert!(games.iter().all(|g| g.system_id == "snes"));

        let (status, _, bytes) = get(app.clone(), "/api/games").await;
        assert_eq!(status, StatusCode::OK);
        let games: Vec<Game> = serde_json::from_slice(&bytes).expect("games json");
        assert_eq!(games.len(), 3);

        // Read-only surface: writes are refused everywhere in S1.
        for uri in ["/admin", "/admin/app.js", "/api/games", "/api/systems"] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri(uri)
                        .header("host", "127.0.0.1")
                        .header("cookie", "rh_admin=test-session-token")
                        .body(Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(
                response.status(),
                StatusCode::METHOD_NOT_ALLOWED,
                "POST {uri}"
            );
        }
        let _ = pool;
    }

    /// Issue #157 recovery: `clear-admin-account` clears the
    /// account row and every session in the existing database
    /// file, so `/admin/setup` can register again.
    #[tokio::test]
    async fn clear_admin_account_cli_helper_clears_file_database() {
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-clear-account-{}-{}",
            std::process::id(),
            admin_auth::sha256_hex("clear-account-test")
                .get(..8)
                .unwrap()
        ));
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let db = dir.join("retro-hub.db");
        let url = format!("sqlite://{}?mode=rwc", db.display());
        let pool = SqlitePool::connect(&url).await.expect("pool");
        db::init_schema(&pool).await.expect("schema");
        let hash = admin_auth::hash_password("long enough password").expect("hash");
        assert!(admin_auth::create_account(&pool, "caio", &hash)
            .await
            .expect("account"));
        sqlx::query(
            "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES ('t', 'c', 0, 9999999999)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool.close().await;
        let removed = clear_admin_account_at(&url).await.expect("clear");
        assert_eq!(removed, 1);
        let pool = SqlitePool::connect(&url).await.expect("pool");
        let accounts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_account")
            .fetch_one(&pool)
            .await
            .unwrap();
        let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(accounts, 0);
        assert_eq!(sessions, 0);
        assert_eq!(
            clear_admin_account_at(&url).await.expect("second clear"),
            0,
            "recovery command is idempotent"
        );
        pool.close().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
