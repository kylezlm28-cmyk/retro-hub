mod db;
mod download;
mod pairing;
mod scan;
mod systems;

use std::path::{Path, PathBuf};

use axum::extract::{Query, State};
use axum::routing::{get, post};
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
}

impl AppState {
    fn pairing_enabled(&self) -> bool {
        self.pairing
            .lock()
            .expect("pairing lock poisoned")
            .enabled()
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

async fn list_games(
    State(state): State<AppState>,
    Query(query): Query<GamesQuery>,
) -> Result<Json<Vec<Game>>, (axum::http::StatusCode, String)> {
    db::list_games(&state.pool, query.system.as_deref())
        .await
        .map(Json)
        .map_err(|e| {
            eprintln!("games query failed: {e}");
            (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                "internal error".to_string(),
            )
        })
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/systems", get(list_systems))
        .route("/api/games", get(list_games))
        .route("/api/games/{id}/manifest", get(download::manifest))
        .route("/api/games/{id}/download", get(download::download))
        .route("/api/pair", post(pairing::pair))
        .with_state(state)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://retro-hub.db?mode=rwc".to_string());
    let pool = SqlitePool::connect(&database_url).await?;
    db::init_schema(&pool).await?;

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
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("retro-hub-server listening on http://127.0.0.1:{port}");
    axum::serve(
        listener,
        app(AppState {
            pool,
            root: root.to_path_buf(),
            token,
            pairing: std::sync::Arc::new(std::sync::Mutex::new(pairing_state)),
        }),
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

    async fn test_app() -> Router {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        db::init_schema(&pool).await.expect("schema");
        app(AppState {
            pool,
            root: PathBuf::from("."),
            token: None,
            pairing: pairing::shared_disabled(),
        })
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
}
