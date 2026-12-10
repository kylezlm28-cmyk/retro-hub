use axum::{routing::get, Json, Router};
use retro_hub_core::Health;
use sqlx::SqlitePool;

async fn health() -> Json<Health> {
    Json(Health::ok("retro-hub-server"))
}

fn app() -> Router {
    Router::new().route("/health", get(health))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let database_url = std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "sqlite://retro-hub.db?mode=rwc".to_string());
    let pool = SqlitePool::connect(&database_url).await?;
    pool.close().await;

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(3000);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    println!("retro-hub-server listening on http://127.0.0.1:{port}");
    axum::serve(listener, app()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn health_endpoint_answers_ok() {
        let response = app()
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
}
