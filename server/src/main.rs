mod db;
mod scan;
mod systems;

use std::path::Path;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use retro_hub_core::{Game, Health, SystemInfo};
use serde::Deserialize;
use sqlx::SqlitePool;

#[derive(Clone)]
struct AppState {
    pool: SqlitePool,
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

fn app(pool: SqlitePool) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/systems", get(list_systems))
        .route("/api/games", get(list_games))
        .with_state(AppState { pool })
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

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("retro-hub-server listening on http://127.0.0.1:{port}");
    axum::serve(listener, app(pool)).await?;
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
        app(pool)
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
