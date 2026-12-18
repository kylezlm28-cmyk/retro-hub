//! Embedded read-only web admin (issue #36, slice S1).
//!
//! The admin UI is served same-origin from this server at
//! `/admin` (hash routing, so one page serves every screen): HTML,
//! CSS and JS are embedded at compile time, and platform photos are
//! the same public-domain controller cutouts the client ships.
//! Read-only by design in S1; admin login landed in S6 (issue #118,
//! see admin_auth.rs): pages and /admin/api/* sit behind the
//! session guard, and the data comes from the existing
//! `/api/systems` + `/api/games` endpoints and /admin/api/*.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderValue, Response, StatusCode};
use axum::response::IntoResponse;

const INDEX_HTML: &str = include_str!("../admin/index.html");
const STYLE_CSS: &str = include_str!("../admin/style.css");
const I18N_JS: &str = include_str!("../admin/i18n.js");
const LOGIC_JS: &str = include_str!("../admin/logic.js");
const APP_JS: &str = include_str!("../admin/app.js");
const LOGIN_HTML: &str = include_str!("../admin/login.html");
const SETUP_HTML: &str = include_str!("../admin/setup.html");
const AUTH_JS: &str = include_str!("../admin/auth.js");

// The original system art family the Windows client ships
// (client/src/systems/*.svg; see ART-SOURCES.md at the repository
// root). Both the client stage and the admin cards use these same
// files; unknown systems render a neutral typeset tile.
const XBOX360_SVG: &str = include_str!("../../client/src/systems/xbox360.svg");
const SNES_SVG: &str = include_str!("../../client/src/systems/snes.svg");
const GBA_SVG: &str = include_str!("../../client/src/systems/gba.svg");
const GB_SVG: &str = include_str!("../../client/src/systems/gb.svg");
const GBC_SVG: &str = include_str!("../../client/src/systems/gbc.svg");
const NDS_SVG: &str = include_str!("../../client/src/systems/nds.svg");
const PSP_SVG: &str = include_str!("../../client/src/systems/psp.svg");

const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
img-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'; \
form-action 'none'";

fn asset_response(body: impl Into<Body>, content_type: &str, cache: &str) -> Response<Body> {
    let mut response = body.into().into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(content_type).expect("static content type"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_str(cache).expect("static cache value"),
    );
    response
}

pub async fn index() -> Response<Body> {
    asset_response(INDEX_HTML, "text/html; charset=utf-8", "no-store")
}

/// Admin login page. Once the single admin account exists, the
/// "No admin account yet? Create the admin account" hint is hidden
/// (#181): `/admin/setup` only ever redirects back here, so the link
/// would be a dead end. The register link stays visible only on a
/// fresh server where setup can still succeed.
pub async fn login_page(State(state): State<crate::AppState>) -> Response<Body> {
    if crate::admin_auth::account_exists(&state.pool).await {
        let html = LOGIN_HTML.replace("id=\"register-hint\"", "id=\"register-hint\" hidden");
        return asset_response(html, "text/html; charset=utf-8", "no-store");
    }
    asset_response(LOGIN_HTML, "text/html; charset=utf-8", "no-store")
}

/// `/admin/setup` is open only while no admin account exists;
/// once the account is registered the page closes and redirects
/// to the login form (#157).
pub async fn setup_page(State(state): State<crate::AppState>) -> Response<Body> {
    if crate::admin_auth::account_exists(&state.pool).await {
        let mut resp = Response::new(Body::empty());
        *resp.status_mut() = StatusCode::SEE_OTHER;
        // Explain the bounce on the login page (#181): the one admin
        // account already exists, so setup is closed.
        resp.headers_mut().insert(
            header::LOCATION,
            HeaderValue::from_static("/admin/login?notice=exists"),
        );
        resp.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        return resp;
    }
    asset_response(SETUP_HTML, "text/html; charset=utf-8", "no-store")
}

pub async fn auth_js() -> Response<Body> {
    asset_response(
        AUTH_JS,
        "text/javascript; charset=utf-8",
        "public, max-age=3600",
    )
}

/// Browsers ask for /favicon.ico automatically; answer 204
/// instead of a noisy 404 in the console.
pub async fn favicon() -> StatusCode {
    StatusCode::NO_CONTENT
}

pub async fn style() -> Response<Body> {
    asset_response(STYLE_CSS, "text/css; charset=utf-8", "public, max-age=3600")
}

pub async fn i18n_js() -> Response<Body> {
    asset_response(
        I18N_JS,
        "text/javascript; charset=utf-8",
        "public, max-age=3600",
    )
}

pub async fn logic_js() -> Response<Body> {
    asset_response(
        LOGIC_JS,
        "text/javascript; charset=utf-8",
        "public, max-age=3600",
    )
}

pub async fn app_js() -> Response<Body> {
    asset_response(
        APP_JS,
        "text/javascript; charset=utf-8",
        "public, max-age=3600",
    )
}

/// System art by system id (`/admin/assets/{system}.svg`).
/// Only ids with a shipped SVG answer; everything else is 404,
/// never a path lookup.
pub async fn asset(Path(system): Path<String>) -> Response<Body> {
    let id = system.strip_suffix(".svg").unwrap_or(system.as_str());
    let svg = match id {
        "xbox360" => XBOX360_SVG,
        "snes" => SNES_SVG,
        "gba" => GBA_SVG,
        "gb" => GB_SVG,
        "gbc" => GBC_SVG,
        "nds" => NDS_SVG,
        "psp" => PSP_SVG,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let mut response = Body::from(svg).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=3600"),
    );
    response
}
