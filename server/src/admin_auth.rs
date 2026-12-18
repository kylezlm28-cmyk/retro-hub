//! Admin web login (issue #118, S6 slices 1-2; plan on #7;
//! username + password registration since #157).
//!
//! One admin account with a username and an Argon2id password,
//! fail-closed first-run registration while no account exists,
//! server-side sessions (only token hashes stored, 8h absolute
//! expiry), and the hardening from the approved plan: Host
//! allowlist, Origin/Sec-Fetch-Site checks, POST-only logout
//! with a CSRF token, global login and setup backoff (the LAN
//! proxy makes every client look like 127.0.0.1, so per-address
//! lockout is meaningless and `X-Forwarded-For` is never
//! trusted), capped Argon2 concurrency, and length caps checked
//! before any hashing. Account creation and failed logins are
//! logged with time, origin and username, never passwords.
//! Recovery is shell-only (`clear-admin-account`) until a
//! TLS-or-loopback decision lands; the owner then registers
//! again from an allowed admin host. No write features here.

use std::path::PathBuf;
use std::sync::Arc;

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::body::Body;
use axum::extract::{Extension, State};
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

pub const SESSION_TTL_SECS: i64 = 8 * 60 * 60;
pub const MIN_PASSWORD_LEN: usize = 5;
pub const MAX_PASSWORD_LEN: usize = 128;
pub const MAX_USERNAME_LEN: usize = 64;
pub const LOGIN_BODY_LIMIT: usize = 8192;
const COOKIE_NAME: &str = "rh_admin";

#[derive(Clone)]
pub struct SessionInfo {
    pub token_hash: String,
    pub csrf_hash: String,
}

/// Write gate shared by the admin write endpoints (issue #7):
/// same-origin browser POST (origin/host + fetch-site rules)
/// plus the double-submit CSRF header must match the session's
/// CSRF hash. Header-only on purpose — the cookie fallback in
/// `logout` stays logout's own, older behaviour.
pub(crate) fn require_write_csrf(
    headers: &HeaderMap,
    sess: &SessionInfo,
) -> Result<(), Response<Body>> {
    if !browser_post_ok(headers) {
        return Err(json_error(StatusCode::FORBIDDEN, "bad origin"));
    }
    let presented = headers
        .get("x-admin-csrf")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if presented.is_empty() || !ct_eq(&sha256_hex(presented), &sess.csrf_hash) {
        return Err(json_error(StatusCode::FORBIDDEN, "bad csrf token"));
    }
    Ok(())
}

#[derive(Default)]
pub struct Backoff {
    failures: u32,
    last_failure: i64,
    next_allowed: i64,
}

/// Delay after `failures` consecutive failures: 1, 2, 4, 8,
/// then capped at 10s. Never indefinite.
pub fn backoff_delay_secs(failures: u32) -> i64 {
    if failures == 0 {
        return 0;
    }
    let shift = (failures - 1).min(4);
    (1_i64 << shift).min(10)
}

impl Backoff {
    fn decay(&mut self, now: i64) {
        if self.failures > 0 && now.saturating_sub(self.last_failure) > 300 {
            self.failures = 0;
            self.next_allowed = 0;
        }
    }
    pub fn allowed(&mut self, now: i64) -> bool {
        self.decay(now);
        now >= self.next_allowed
    }
    pub fn record_failure(&mut self, now: i64) {
        self.decay(now);
        self.failures = self.failures.saturating_add(1);
        self.last_failure = now;
        self.next_allowed = now + backoff_delay_secs(self.failures);
    }
    pub fn record_success(&mut self) {
        self.failures = 0;
        self.next_allowed = 0;
    }
}

pub struct AdminAuthState {
    /// Lowercased allowlist entries: full `host` or `host:port`.
    pub hosts: Vec<String>,
    pub backoff: std::sync::Mutex<Backoff>,
    pub setup_backoff: std::sync::Mutex<Backoff>,
    pub argon_permits: Arc<tokio::sync::Semaphore>,
}

impl Default for AdminAuthState {
    fn default() -> Self {
        AdminAuthState {
            hosts: loopback_hosts(),
            backoff: std::sync::Mutex::new(Backoff::default()),
            setup_backoff: std::sync::Mutex::new(Backoff::default()),
            argon_permits: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
}

pub fn loopback_hosts() -> Vec<String> {
    vec![
        "localhost".to_string(),
        // Trailing-dot FQDN spelling of the same loopback name.
        "localhost.".to_string(),
        "127.0.0.1".to_string(),
        "[::1]".to_string(),
        "::1".to_string(),
    ]
}

/// Parse `RETRO_HUB_ADMIN_HOSTS` (comma-separated `host` or
/// `host:port` entries, e.g. the exact LAN address:proxy-port
/// the proxy forwards). Loopback names are always allowed.
pub fn hosts_from_env(raw: Option<&str>) -> Vec<String> {
    let mut hosts = loopback_hosts();
    if let Some(raw) = raw {
        for entry in raw.split(',') {
            let entry = entry.trim().to_ascii_lowercase();
            if !entry.is_empty() && !hosts.contains(&entry) {
                hosts.push(entry);
            }
        }
    }
    hosts
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("os randomness");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_password(password: &str) -> Result<String, String> {
    let mut salt_bytes = [0u8; 16];
    getrandom::fill(&mut salt_bytes).expect("os randomness");
    let salt = SaltString::encode_b64(&salt_bytes).map_err(|e| e.to_string())?;
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(hash: &str, password: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub struct AdminAccount {
    pub username: String,
    pub password_hash: String,
}

/// Trim a username and reject empty, control-character or
/// overlong input (never silently rewrite it beyond the trim).
pub fn normalize_username(raw: &str) -> Result<String, &'static str> {
    let username = raw.trim();
    if username.is_empty() {
        return Err("username required");
    }
    if username.chars().count() > MAX_USERNAME_LEN || username.chars().any(|c| c.is_control()) {
        return Err("invalid username");
    }
    Ok(username.to_string())
}

pub async fn account_exists(pool: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM admin_account")
        .fetch_one(pool)
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
}

async fn admin_account(pool: &SqlitePool) -> Option<AdminAccount> {
    sqlx::query_as::<_, (String, String)>(
        "SELECT username, password_hash FROM admin_account WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|(username, password_hash)| AdminAccount {
        username,
        password_hash,
    })
}

/// Create the single admin account atomically: the conditional
/// INSERT wins only while no account exists, so duplicate or
/// parallel registrations cannot overwrite it. Returns `false`
/// when another account already exists. On success it also
/// clears every old session.
pub async fn create_account(
    pool: &SqlitePool,
    username: &str,
    password_hash: &str,
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO admin_account (id, username, password_hash, created_unix)
         SELECT 1, ?, ?, ?
         WHERE NOT EXISTS (SELECT 1 FROM admin_account WHERE id = 1)",
    )
    .bind(username)
    .bind(password_hash)
    .bind(now_unix())
    .execute(pool)
    .await?
    .rows_affected();
    if inserted == 1 {
        sqlx::query("DELETE FROM admin_sessions")
            .execute(pool)
            .await?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Clear the admin account and every session (recovery CLI).
/// Returns the number of account rows removed (0 or 1).
pub async fn clear_admin_account(pool: &SqlitePool) -> Result<u64, sqlx::Error> {
    let removed = sqlx::query("DELETE FROM admin_account WHERE id = 1")
        .execute(pool)
        .await?
        .rows_affected();
    sqlx::query("DELETE FROM admin_sessions")
        .execute(pool)
        .await?;
    Ok(removed)
}

/// The SQLite file named by a `sqlite://...` DATABASE_URL, if
/// it names a real file (not `:memory:`).
pub fn sqlite_file_path(database_url: &str) -> Option<PathBuf> {
    let rest = database_url
        .strip_prefix("sqlite://")
        .unwrap_or(database_url);
    let file = rest.split('?').next().unwrap_or(rest);
    if file.is_empty() || file == ":memory:" {
        return None;
    }
    Some(PathBuf::from(file))
}

/// The database file a recovery reset may touch: it must
/// already exist. Refusing a missing file stops a reset run
/// with a lost `DATABASE_URL` (e.g. under `sudo`) from silently
/// creating a new empty database while the real admin account
/// stays unchanged.
pub fn require_existing_db_file(database_url: &str) -> Result<PathBuf, String> {
    match sqlite_file_path(database_url) {
        Some(file) if file.is_file() => Ok(file),
        Some(file) => Err(format!(
            "database file {} does not exist; refusing to create a new one. \
             Check DATABASE_URL points at the running server's database \
             (see docs/ADMIN-LOGIN.md). Nothing was changed.",
            file.display()
        )),
        None => Err(
            "DATABASE_URL does not name a database file; refusing to reset \
             a password in-memory. Nothing was changed."
                .to_string(),
        ),
    }
}

/// Constant-time equality for secret/credential comparisons
/// (CSRF hashes and usernames): folds length and every byte into
/// one accumulator, no early exit.
pub fn ct_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff: u8 = (a.len() ^ b.len()) as u8;
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= x ^ y;
    }
    diff == 0
}

/// Delete every expired session row (not just the one looked
/// up), so dead rows do not accumulate.
pub async fn prune_expired_sessions(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM admin_sessions WHERE expires_unix <= ?")
        .bind(now_unix())
        .execute(pool)
        .await?;
    Ok(())
}

/// Best-effort `0600` on the SQLite file named by DATABASE_URL.
pub fn harden_db_permissions(database_url: &str) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(file) = sqlite_file_path(database_url) {
            let _ = std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    let _ = database_url;
}

async fn create_session(pool: &SqlitePool) -> Result<(String, String), String> {
    let _ = prune_expired_sessions(pool).await;
    let token = random_hex(32);
    let csrf = random_hex(32);
    let now = now_unix();
    sqlx::query(
        "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
         VALUES (?, ?, ?, ?)",
    )
    .bind(sha256_hex(&token))
    .bind(sha256_hex(&csrf))
    .bind(now)
    .bind(now + SESSION_TTL_SECS)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok((token, csrf))
}

fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/admin; HttpOnly; SameSite=Strict; Max-Age={SESSION_TTL_SECS}{}",
        if secure { "; Secure" } else { "" }
    )
}

fn clear_cookie(secure: bool) -> String {
    format!(
        "{COOKIE_NAME}=; Path=/admin; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

/// True only when the request arrived over HTTPS as told by a
/// loopback proxy (Tailscale Serve terminates HTTPS and
/// forwards to 127.0.0.1 with X-Forwarded-Proto). The peer
/// must be loopback, so a direct (non-proxy) client cannot
/// trigger this. The LAN socket proxy is a loopback peer too:
/// a LAN client forging the header through it gets its own
/// cookie marked `Secure` — stricter for itself only, never
/// looser for anyone else (it cannot strip the flag a genuine
/// HTTPS request earns). Callers gate this behind the Host
/// allowlist and Origin checks, which run first.
pub fn forwarded_https(peer: Option<std::net::SocketAddr>, headers: &HeaderMap) -> bool {
    let Some(peer) = peer else { return false };
    if !peer.ip().is_loopback() {
        return false;
    }
    if let Some(v) = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
    {
        if v.split(',')
            .next()
            .unwrap_or("")
            .trim()
            .eq_ignore_ascii_case("https")
        {
            return true;
        }
    }
    if let Some(v) = headers.get("forwarded").and_then(|v| v.to_str().ok()) {
        for part in v.split(';') {
            let part = part.trim();
            if let Some(proto) = part
                .strip_prefix("proto=")
                .or_else(|| part.strip_prefix("Proto="))
            {
                if proto.trim().trim_matches('"').eq_ignore_ascii_case("https") {
                    return true;
                }
            }
        }
    }
    false
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        let part = part.trim();
        if let Some(v) = part.strip_prefix(&format!("{COOKIE_NAME}=")) {
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

async fn session_for_token(pool: &SqlitePool, token: &str) -> Option<SessionInfo> {
    let hash = sha256_hex(token);
    let row: (String, i64) = sqlx::query_as::<_, (String, i64)>(
        "SELECT csrf_hash, expires_unix FROM admin_sessions WHERE token_hash = ?",
    )
    .bind(&hash)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()?;
    if row.1 <= now_unix() {
        let _ = prune_expired_sessions(pool).await;
        return None;
    }
    Some(SessionInfo {
        token_hash: hash,
        csrf_hash: row.0,
    })
}

fn host_allowed(state: &crate::AppState, headers: &HeaderMap) -> bool {
    let host = match headers.get(header::HOST) {
        Some(h) => h.to_str().unwrap_or("").to_ascii_lowercase(),
        // HTTP/1.0-style requests without Host are not browser
        // traffic; the allowlist governs named hosts.
        None => return true,
    };
    let name = host_name(&host);
    state
        .admin
        .hosts
        .iter()
        .any(|allowed| allowed == &host || allowed == &name)
}

fn host_name(host: &str) -> String {
    if let Some(rest) = host.strip_prefix('[') {
        // [::1]:3000 -> [::1]
        if let Some(end) = rest.find(']') {
            return format!("[{}]", &rest[..end]);
        }
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.chars().all(|c| c.is_ascii_digit()) && !port.is_empty() => {
            name.to_string()
        }
        _ => host.to_string(),
    }
}

/// Compare an Origin authority with the Host header, treating
/// the scheme's default port as omitted: behind Tailscale
/// Serve the browser sends `https://name` (no port) while the
/// forwarded Host may spell `name:443`. Non-default ports
/// must still match exactly.
fn strip_default_port<'a>(scheme: &str, authority: &'a str) -> &'a str {
    if scheme == "https" {
        authority.strip_suffix(":443").unwrap_or(authority)
    } else if scheme == "http" {
        authority.strip_suffix(":80").unwrap_or(authority)
    } else {
        authority
    }
}

fn origin_authority_matches(scheme: &str, authority: &str, host: &str) -> bool {
    authority == host || strip_default_port(scheme, authority) == strip_default_port(scheme, host)
}

/// Peer address captured by `capture_peer` (always present
/// once that middleware wraps the app; `None` under bare test
/// routers). Handlers read it to decide cookie `Secure`.
#[derive(Clone, Copy)]
pub struct PeerAddr(pub Option<std::net::SocketAddr>);

/// Outermost middleware: copy the TCP peer (from axum's
/// ConnectInfo, present when serving via
/// `into_make_service_with_connect_info`) into an extension
/// every handler can extract.
pub async fn capture_peer(mut req: Request<Body>, next: Next) -> Response<Body> {
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0);
    req.extensions_mut().insert(PeerAddr(peer));
    next.run(req).await
}

/// Origin (when present) must name this Host, and
/// Sec-Fetch-Site (when present) must be same-origin/none.
fn browser_post_ok(headers: &HeaderMap) -> bool {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let origin = origin.to_str().unwrap_or("");
        let scheme = origin
            .split("://")
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let authority = origin
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let host = headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if authority.is_empty() || !origin_authority_matches(&scheme, &authority, &host) {
            return false;
        }
    }
    if let Some(sfs) = headers.get("sec-fetch-site") {
        let v = sfs.to_str().unwrap_or("");
        if v != "same-origin" && v != "none" {
            return false;
        }
    }
    true
}

fn json_error(status: StatusCode, msg: &str) -> Response<Body> {
    let mut resp = Json(serde_json::json!({ "error": msg })).into_response();
    *resp.status_mut() = status;
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

/// Host-allowlist-only guard for the public GET login/setup
/// pages: same 403 as the POSTs, so a bad Host gets nothing.
pub async fn host_guard(
    State(state): State<crate::AppState>,
    req: Request<Body>,
    next: Next,
) -> Response<Body> {
    if !host_allowed(&state, req.headers()) {
        return json_error(StatusCode::FORBIDDEN, "host not allowed");
    }
    next.run(req).await
}

/// Guard for every protected `/admin/*` route: Host allowlist,
/// then a valid session. Unauthenticated API calls get a flat
/// 401; page loads redirect to login (or setup when fail-closed).
pub async fn guard(
    State(state): State<crate::AppState>,
    mut req: Request<Body>,
    next: Next,
) -> Response<Body> {
    if !host_allowed(&state, req.headers()) {
        return json_error(StatusCode::FORBIDDEN, "host not allowed");
    }
    let path = req.uri().path().to_string();
    let token = cookie_token(req.headers());
    let session = match token.as_deref() {
        Some(t) => session_for_token(&state.pool, t).await,
        None => None,
    };
    match session {
        Some(sess) => {
            req.extensions_mut().insert(sess);
            next.run(req).await
        }
        None => {
            if path.starts_with("/admin/api/") {
                json_error(StatusCode::UNAUTHORIZED, "unauthorized")
            } else {
                let target = if account_exists(&state.pool).await {
                    "/admin/login"
                } else {
                    "/admin/setup"
                };
                let mut resp = Response::new(Body::empty());
                *resp.status_mut() = StatusCode::SEE_OTHER;
                resp.headers_mut().insert(
                    header::LOCATION,
                    header::HeaderValue::from_static(if target == "/admin/login" {
                        "/admin/login"
                    } else {
                        "/admin/setup"
                    }),
                );
                resp
            }
        }
    }
}

#[derive(Deserialize)]
pub struct CredentialsBody {
    pub username: String,
    pub password: String,
}

#[derive(Serialize)]
struct LoginResponse {
    ok: bool,
    csrf: String,
}

/// Human-readable request origin for auth logs: the Origin header
/// when present, otherwise the Host, otherwise "unknown". Parsed
/// as data only and printed escaped with `{:?}`; a password is
/// never passed to this function.
fn request_origin(headers: &HeaderMap) -> String {
    headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| "unknown".to_string())
}

fn auth_event_line(event: &str, headers: &HeaderMap, username: &str, now: i64) -> String {
    let username: String = username.chars().take(MAX_USERNAME_LEN).collect();
    format!(
        "admin auth event={event} time_unix={now} origin={:?} username={:?}",
        request_origin(headers),
        username
    )
}

fn log_auth_event(event: &str, headers: &HeaderMap, username: &str) {
    eprintln!("{}", auth_event_line(event, headers, username, now_unix()));
}

async fn argon_permit(state: &crate::AppState) -> Option<tokio::sync::OwnedSemaphorePermit> {
    state.admin.argon_permits.clone().try_acquire_owned().ok()
}

fn auth_response(token: &str, csrf: &str, secure: bool) -> Response<Body> {
    let mut resp = Json(LoginResponse {
        ok: true,
        csrf: csrf.to_string(),
    })
    .into_response();
    resp.headers_mut().insert(
        header::SET_COOKIE,
        header::HeaderValue::from_str(&session_cookie(token, secure)).expect("cookie value"),
    );
    // Double-submit CSRF cookie (JS-readable): the web UI sends
    // it back as the x-admin-csrf header on POSTs such as logout.
    // The server still only stores its hash, tied to the session.
    resp.headers_mut().append(
        header::SET_COOKIE,
        header::HeaderValue::from_str(&format!(
            "rh_admin_csrf={csrf}; Path=/admin; SameSite=Strict{}",
            if secure { "; Secure" } else { "" }
        ))
        .expect("cookie value"),
    );
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

/// POST /admin/api/login — global backoff first, hashing last.
pub async fn login(
    State(state): State<crate::AppState>,
    Extension(peer): Extension<PeerAddr>,
    headers: HeaderMap,
    Json(body): Json<CredentialsBody>,
) -> Response<Body> {
    if !host_allowed(&state, &headers) {
        return json_error(StatusCode::FORBIDDEN, "host not allowed");
    }
    if !browser_post_ok(&headers) {
        return json_error(StatusCode::FORBIDDEN, "bad origin");
    }
    if body.password.len() > MAX_PASSWORD_LEN {
        return json_error(StatusCode::BAD_REQUEST, "invalid request");
    }
    {
        let mut backoff = state.admin.backoff.lock().expect("backoff lock");
        if !backoff.allowed(now_unix()) {
            let mut r = json_error(StatusCode::TOO_MANY_REQUESTS, "try again later");
            r.headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from_static("10"));
            return r;
        }
    }
    let username = match normalize_username(&body.username) {
        Ok(username) => username,
        Err(msg) => {
            state
                .admin
                .backoff
                .lock()
                .expect("backoff lock")
                .record_failure(now_unix());
            log_auth_event("login_failed", &headers, &body.username);
            return json_error(StatusCode::BAD_REQUEST, msg);
        }
    };
    let Some(account) = admin_account(&state.pool).await else {
        log_auth_event("login_failed", &headers, &username);
        return json_error(StatusCode::UNAUTHORIZED, "setup required");
    };
    let Some(_permit) = argon_permit(&state).await else {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "busy, try again");
    };
    let password = body.password.clone();
    let hash = account.password_hash.clone();
    let username_ok = ct_eq(&account.username, &username);
    // Run Argon2 even when the username is wrong, so both wrong
    // cases cost the same and the answer does not reveal which.
    let password_ok = tokio::task::spawn_blocking(move || verify_password(&hash, &password))
        .await
        .unwrap_or(false);
    if !(username_ok && password_ok) {
        state
            .admin
            .backoff
            .lock()
            .expect("backoff lock")
            .record_failure(now_unix());
        log_auth_event("login_failed", &headers, &username);
        return json_error(StatusCode::UNAUTHORIZED, "invalid username or password");
    }
    state
        .admin
        .backoff
        .lock()
        .expect("backoff lock")
        .record_success();
    let secure = forwarded_https(peer.0, &headers);
    match create_session(&state.pool).await {
        Ok((token, csrf)) => auth_response(&token, &csrf, secure),
        Err(e) => {
            eprintln!("session create failed: {e}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
        }
    }
}

/// POST /admin/api/setup — first-run registration, only while
/// no admin account exists. The conditional INSERT in
/// `create_account` makes the first valid request win.
pub async fn setup(
    State(state): State<crate::AppState>,
    Extension(peer): Extension<PeerAddr>,
    headers: HeaderMap,
    Json(body): Json<CredentialsBody>,
) -> Response<Body> {
    if !host_allowed(&state, &headers) {
        return json_error(StatusCode::FORBIDDEN, "host not allowed");
    }
    if !browser_post_ok(&headers) {
        return json_error(StatusCode::FORBIDDEN, "bad origin");
    }
    if account_exists(&state.pool).await {
        return json_error(StatusCode::CONFLICT, "account already exists");
    }
    {
        let mut backoff = state
            .admin
            .setup_backoff
            .lock()
            .expect("setup backoff lock");
        if !backoff.allowed(now_unix()) {
            let mut r = json_error(StatusCode::TOO_MANY_REQUESTS, "try again later");
            r.headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from_static("10"));
            return r;
        }
    }
    let username = match normalize_username(&body.username) {
        Ok(username) => username,
        Err(msg) => {
            state
                .admin
                .setup_backoff
                .lock()
                .expect("setup backoff lock")
                .record_failure(now_unix());
            return json_error(StatusCode::BAD_REQUEST, msg);
        }
    };
    if body.password.chars().count() < MIN_PASSWORD_LEN {
        state
            .admin
            .setup_backoff
            .lock()
            .expect("setup backoff lock")
            .record_failure(now_unix());
        return json_error(StatusCode::BAD_REQUEST, "password too short");
    }
    if body.password.len() > MAX_PASSWORD_LEN {
        state
            .admin
            .setup_backoff
            .lock()
            .expect("setup backoff lock")
            .record_failure(now_unix());
        return json_error(StatusCode::BAD_REQUEST, "invalid request");
    }
    let Some(_permit) = argon_permit(&state).await else {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "busy, try again");
    };
    let password = body.password.clone();
    let hash = match tokio::task::spawn_blocking(move || hash_password(&password)).await {
        Ok(Ok(h)) => h,
        _ => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
    };
    match create_account(&state.pool, &username, &hash).await {
        Ok(true) => {}
        Ok(false) => return json_error(StatusCode::CONFLICT, "account already exists"),
        Err(e) => {
            eprintln!("admin account store failed: {e}");
            return json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error");
        }
    }
    state
        .admin
        .setup_backoff
        .lock()
        .expect("setup backoff lock")
        .record_success();
    log_auth_event("account_created", &headers, &username);
    let secure = forwarded_https(peer.0, &headers);
    match create_session(&state.pool).await {
        Ok((token, csrf)) => auth_response(&token, &csrf, secure),
        Err(e) => {
            eprintln!("session create failed: {e}");
            json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error")
        }
    }
}

/// POST /admin/api/logout — CSRF required, POST only (no GET route).
pub async fn logout(
    State(state): State<crate::AppState>,
    Extension(peer): Extension<PeerAddr>,
    headers: HeaderMap,
    Extension(sess): Extension<SessionInfo>,
) -> Response<Body> {
    if !browser_post_ok(&headers) {
        return json_error(StatusCode::FORBIDDEN, "bad origin");
    }
    let presented_owned = headers
        .get("x-admin-csrf")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| {
            headers.get(header::COOKIE).and_then(|c| {
                c.to_str().ok().and_then(|raw| {
                    raw.split(';').find_map(|part| {
                        part.trim()
                            .strip_prefix("rh_admin_csrf=")
                            .map(str::to_string)
                    })
                })
            })
        });
    let presented = presented_owned.as_deref().unwrap_or("");
    if presented.is_empty() || !ct_eq(&sha256_hex(presented), &sess.csrf_hash) {
        return json_error(StatusCode::FORBIDDEN, "bad csrf token");
    }
    let _ = sqlx::query("DELETE FROM admin_sessions WHERE token_hash = ?")
        .bind(&sess.token_hash)
        .execute(&state.pool)
        .await;
    let mut resp = Json(serde_json::json!({ "ok": true })).into_response();
    let secure = forwarded_https(peer.0, &headers);
    resp.headers_mut().insert(
        header::SET_COOKIE,
        header::HeaderValue::from_str(&clear_cookie(secure)).expect("cookie value"),
    );
    resp.headers_mut().append(
        header::SET_COOKIE,
        header::HeaderValue::from_str(&format!(
            "rh_admin_csrf=; Path=/admin; SameSite=Strict; Max-Age=0{}",
            if secure { "; Secure" } else { "" }
        ))
        .expect("cookie value"),
    );
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_caps_and_never_locks_forever() {
        assert_eq!(backoff_delay_secs(0), 0);
        assert_eq!(backoff_delay_secs(1), 1);
        assert_eq!(backoff_delay_secs(2), 2);
        assert_eq!(backoff_delay_secs(4), 8);
        assert_eq!(backoff_delay_secs(50), 10);
        let mut b = Backoff::default();
        assert!(b.allowed(1000));
        b.record_failure(1000);
        assert!(!b.allowed(1000));
        assert!(b.allowed(1001));
        b.record_failure(1001);
        assert!(b.allowed(1001 + 300 + 1), "quiet window decays the counter");
        let mut b = Backoff::default();
        for _ in 0..20 {
            b.record_failure(1000);
        }
        assert!(b.allowed(1010), "ceiling is 10s, never indefinite");
        b.record_success();
        assert!(b.allowed(1000));
    }

    #[test]
    fn host_matching_covers_proxy_host_port() {
        let hosts = hosts_from_env(Some("192.0.2.10:8080, Example.local"));
        let has = |h: &str| hosts.iter().any(|x| x == h);
        assert!(has("192.0.2.10:8080"));
        assert!(has("example.local"));
        assert!(has("127.0.0.1"));
        assert_eq!(host_name("192.0.2.10:8080"), "192.0.2.10");
        assert_eq!(host_name("[::1]:3000"), "[::1]");
    }

    #[test]
    fn password_hash_roundtrip_and_wrong_password() {
        let hash = hash_password("correct horse battery").expect("hash");
        assert!(verify_password(&hash, "correct horse battery"));
        assert!(!verify_password(&hash, "wrong password here"));
        assert!(!verify_password("not-a-hash", "correct horse battery"));
    }

    #[test]
    fn normalize_username_trims_and_rejects_bad_values() {
        assert_eq!(normalize_username("  caio  ").expect("trim"), "caio");
        let max = "a".repeat(MAX_USERNAME_LEN);
        assert_eq!(
            normalize_username(&max).expect("max length").len(),
            MAX_USERNAME_LEN
        );
        assert_eq!(normalize_username("   ").unwrap_err(), "username required");
        assert_eq!(
            normalize_username("caio\nbob").unwrap_err(),
            "invalid username"
        );
        assert_eq!(
            normalize_username(&"a".repeat(MAX_USERNAME_LEN + 1)).unwrap_err(),
            "invalid username"
        );
    }

    // --- integration: route matrix, registration, login, logout (#118, #157) ---
    use axum::body::Body;
    use axum::http::{Method, Request, StatusCode as SC};
    use tower::ServiceExt;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        crate::db::init_schema(&pool).await.expect("schema");
        pool
    }

    fn test_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-admin-auth-{tag}-{}-{}",
            std::process::id(),
            random_hex(4)
        ));
        std::fs::create_dir_all(dir.join(".retro-hub")).expect("tmp root");
        dir
    }

    fn test_app_admin(pool: SqlitePool, root: PathBuf) -> (axum::Router, Arc<AdminAuthState>) {
        let admin = Arc::new(AdminAuthState {
            hosts: hosts_from_env(Some("192.0.2.10:8080,homeserver.tail2d81db.ts.net")),
            ..Default::default()
        });
        let app = crate::app(crate::AppState {
            pool,
            root,
            token: Some("client-secret".to_string()),
            pairing: crate::pairing::shared_disabled(),
            metadata: Arc::new(crate::metadata::MetadataStore::empty()),
            online: Arc::new(crate::providers::OnlineProvider::disabled()),
            keyless: Arc::new(crate::keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: admin.clone(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });
        (app, admin)
    }

    fn test_app(pool: SqlitePool, root: PathBuf) -> axum::Router {
        test_app_admin(pool, root).0
    }

    async fn call(
        app: &axum::Router,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (SC, HeaderMap, String) {
        call_peer(app, method, uri, headers, body, None).await
    }

    async fn call_peer(
        app: &axum::Router,
        method: Method,
        uri: &str,
        headers: &[(&str, &str)],
        body: &str,
        peer: Option<std::net::SocketAddr>,
    ) -> (SC, HeaderMap, String) {
        let mut req = Request::builder().method(method).uri(uri);
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            req = req.header("host", "127.0.0.1");
        }
        if !body.is_empty() {
            req = req.header("content-type", "application/json");
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let mut req = req.body(Body::from(body.to_string())).expect("request");
        if let Some(peer) = peer {
            req.extensions_mut()
                .insert(axum::extract::ConnectInfo(peer));
        }
        let resp = app.clone().oneshot(req).await.expect("response");
        let status = resp.status();
        let hdrs = resp.headers().clone();
        let text = String::from_utf8(
            axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .expect("body")
                .to_vec(),
        )
        .expect("utf8");
        (status, hdrs, text)
    }

    fn cookie_pair(set_cookie: &HeaderMap) -> String {
        let v = set_cookie
            .get(header::SET_COOKIE)
            .expect("set-cookie")
            .to_str()
            .unwrap();
        v.split(';').next().unwrap().trim().to_string()
    }

    fn creds(username: &str, password: &str) -> String {
        serde_json::json!({ "username": username, "password": password }).to_string()
    }

    async fn register(
        app: &axum::Router,
        username: &str,
        password: &str,
    ) -> (SC, HeaderMap, String) {
        call(
            app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &creds(username, password),
        )
        .await
    }

    async fn login_req(
        app: &axum::Router,
        username: &str,
        password: &str,
    ) -> (SC, HeaderMap, String) {
        call(
            app,
            Method::POST,
            "/admin/api/login",
            &[],
            &creds(username, password),
        )
        .await
    }

    fn reset_backoff(state: &AdminAuthState) {
        state.backoff.lock().unwrap().record_success();
        state.setup_backoff.lock().unwrap().record_success();
    }

    #[tokio::test]
    async fn registration_is_fail_closed_then_login_and_cookie_work() {
        let pool = test_pool().await;
        let root = test_root("flow");
        let (app, admin) = test_app_admin(pool.clone(), root.clone());
        let (st, _, _) = call(&app, Method::GET, "/admin/api/providers", &[], "").await;
        assert_eq!(st, SC::UNAUTHORIZED, "api closed before registration");
        let (st, hdrs, _) = call(&app, Method::GET, "/admin", &[], "").await;
        assert_eq!(st, SC::SEE_OTHER, "page redirects before registration");
        assert_eq!(hdrs.get(header::LOCATION).unwrap(), "/admin/setup");
        let (st, _, body) = call(&app, Method::GET, "/admin/setup", &[], "").await;
        assert_eq!(st, SC::OK);
        // Before the account exists, the login page still offers the
        // register hint (setup is reachable).
        let (st, _, login_body) = call(&app, Method::GET, "/admin/login", &[], "").await;
        assert_eq!(st, SC::OK);
        assert!(
            login_body.contains("id=\"register-hint\"><span"),
            "register hint visible while no account exists"
        );
        assert!(body.contains("id=\"setup-username\""), "username field");
        assert!(body.contains("id=\"setup-password\""), "password field");
        assert!(
            body.contains("id=\"setup-password-rule\"") && body.contains("auth.passwordRule"),
            "12-character rule is shown next to the password field"
        );
        assert!(
            !body.to_ascii_lowercase().contains("setup code"),
            "setup code is gone"
        );
        // Short password (under 5) rejected, nothing created.
        let (st, _, body) = register(&app, "caio", "four").await;
        assert_eq!(st, SC::BAD_REQUEST);
        assert!(body.contains("password too short"), "{body}");
        assert!(!account_exists(&pool).await);
        reset_backoff(&admin);
        // Username required.
        let (st, _, body) = register(&app, "   ", "long enough password").await;
        assert_eq!(st, SC::BAD_REQUEST);
        assert!(body.contains("username required"), "{body}");
        assert!(!account_exists(&pool).await);
        reset_backoff(&admin);
        // First valid registration wins and signs in immediately.
        let (st, hdrs, body) = register(&app, " caio ", "long enough password").await;
        assert_eq!(st, SC::OK, "{body}");
        let raw_cookie = hdrs
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        assert!(raw_cookie.contains("Path=/admin"), "{raw_cookie}");
        assert!(raw_cookie.contains("HttpOnly"), "{raw_cookie}");
        assert!(raw_cookie.contains("SameSite=Strict"), "{raw_cookie}");
        let cookie = cookie_pair(&hdrs);
        assert!(account_exists(&pool).await);
        let stored: String = sqlx::query_scalar("SELECT username FROM admin_account WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, "caio", "username stored trimmed");
        // Setup page is closed after registration and bounces to the
        // login page with the explanatory notice (#181).
        let (st, hdrs, _) = call(&app, Method::GET, "/admin/setup", &[], "").await;
        assert_eq!(st, SC::SEE_OTHER);
        assert_eq!(
            hdrs.get(header::LOCATION).unwrap(),
            "/admin/login?notice=exists"
        );
        // The login page hides the dead-end register hint once the
        // single admin account exists (#181).
        let (st, _, login_body) = call(&app, Method::GET, "/admin/login", &[], "").await;
        assert_eq!(st, SC::OK);
        assert!(
            login_body.contains("id=\"register-hint\" hidden"),
            "register hint hidden after the account exists: {login_body}"
        );
        assert!(
            login_body.contains("id=\"auth-notice\""),
            "notice hook present"
        );
        // Setup route conflicts and cannot overwrite the account.
        let (st, _, body) = register(&app, "intruder", "another long password").await;
        assert_eq!(st, SC::CONFLICT, "{body}");
        let stored: String = sqlx::query_scalar("SELECT username FROM admin_account WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(stored, "caio", "second registration did not overwrite");
        // Session opens the admin API.
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/providers",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::OK);
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/api/admin/providers",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::NOT_FOUND, "old api path is gone");
        // Client-facing APIs unaffected by the admin session.
        let (st, _, _) = call(&app, Method::GET, "/api/systems", &[], "").await;
        assert_eq!(st, SC::OK);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn duplicate_and_concurrent_registration_have_a_single_winner() {
        let pool = test_pool().await;
        let root = test_root("race");
        let (app, admin) = test_app_admin(pool.clone(), root.clone());
        let first = creds("alice", "alice long password");
        let second = creds("bob", "bob long password ok");
        let (a, b) = tokio::join!(
            call(&app, Method::POST, "/admin/api/setup", &[], &first),
            call(&app, Method::POST, "/admin/api/setup", &[], &second),
        );
        let statuses = [a.0, b.0];
        assert!(
            statuses.contains(&SC::OK) && statuses.contains(&SC::CONFLICT),
            "exactly one request wins: {:?}",
            statuses
        );
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_account")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1, "single admin row");
        let winner: String = sqlx::query_scalar("SELECT username FROM admin_account WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        let (winner_name, winner_pass, loser_name, loser_pass) = if a.0 == SC::OK {
            (
                "alice",
                "alice long password",
                "bob",
                "bob long password ok",
            )
        } else {
            (
                "bob",
                "bob long password ok",
                "alice",
                "alice long password",
            )
        };
        assert_eq!(winner, winner_name);
        let (st, _, body) = login_req(&app, winner_name, winner_pass).await;
        assert_eq!(st, SC::OK, "{body}");
        reset_backoff(&admin);
        let (st, _, body) = login_req(&app, loser_name, loser_pass).await;
        assert_eq!(st, SC::UNAUTHORIZED, "{body}");
        let (st, _, body) = register(&app, "carol", "carol long password").await;
        assert_eq!(st, SC::CONFLICT, "{body}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn host_outside_allowlist_cannot_register() {
        let pool = test_pool().await;
        let root = test_root("host");
        let app = test_app(pool.clone(), root.clone());
        let body = creds("caio", "long enough password");
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[("host", "evil.example")],
            &body,
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        assert!(!account_exists(&pool).await, "evil host created nothing");
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[("origin", "https://evil.example")],
            &body,
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN, "cross-origin setup refused");
        assert!(!account_exists(&pool).await);
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/setup",
            &[("host", "evil.example")],
            "",
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        // The configured LAN host can still register.
        let (st, _, body) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[("host", "192.0.2.10:8080")],
            &creds("caio", "long enough password"),
        )
        .await;
        assert_eq!(st, SC::OK, "{body}");
        assert!(account_exists(&pool).await);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn password_under_5_rejected_and_5_accepted_with_login() {
        let pool = test_pool().await;
        let root = test_root("short");
        let (app, admin) = test_app_admin(pool.clone(), root.clone());
        let (st, _, body) = register(&app, "caio", "1234").await;
        assert_eq!(st, SC::BAD_REQUEST, "4 chars rejected");
        assert!(body.contains("password too short"), "{body}");
        assert!(!account_exists(&pool).await);
        // A rejected setup submit counts toward the setup backoff.
        let (st, hdrs, _) = register(&app, "caio", "12345").await;
        assert_eq!(st, SC::TOO_MANY_REQUESTS, "immediate retry blocked");
        assert!(hdrs.get(header::RETRY_AFTER).is_some());
        reset_backoff(&admin);
        let (st, _, body) = register(&app, "caio", "12345").await;
        assert_eq!(st, SC::OK, "5 chars accepted: {body}");
        assert!(account_exists(&pool).await);
        let (st, _, body) = login_req(&app, "caio", "12345").await;
        assert_eq!(st, SC::OK, "login works with the 5-char password: {body}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn wrong_username_or_password_rejected_and_login_after_registration() {
        let pool = test_pool().await;
        let root = test_root("wrong");
        let (app, admin) = test_app_admin(pool.clone(), root.clone());
        let (st, _, body) = register(&app, "caio", "long enough password").await;
        assert_eq!(st, SC::OK, "{body}");
        reset_backoff(&admin);
        let (st, _, body) = login_req(&app, "someone-else", "long enough password").await;
        assert_eq!(st, SC::UNAUTHORIZED);
        assert!(body.contains("invalid username or password"), "{body}");
        // Global login backoff still blocks an immediate retry.
        let (st, hdrs, _) = login_req(&app, "caio", "long enough password").await;
        assert_eq!(st, SC::TOO_MANY_REQUESTS);
        assert!(hdrs.get(header::RETRY_AFTER).is_some());
        reset_backoff(&admin);
        let (st, _, body) = login_req(&app, "caio", "definitely wrong password").await;
        assert_eq!(st, SC::UNAUTHORIZED);
        assert!(body.contains("invalid username or password"), "{body}");
        reset_backoff(&admin);
        let (st, hdrs, body) = login_req(&app, "caio", "long enough password").await;
        assert_eq!(st, SC::OK, "{body}");
        let cookie = cookie_pair(&hdrs);
        let csrf: String = serde_json::from_str::<serde_json::Value>(&body).unwrap()["csrf"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(csrf.len() >= 32);
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/providers",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::OK, "login after registration opens the admin");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn logout_needs_csrf_and_origin_and_host_are_checked() {
        let pool = test_pool().await;
        let root = test_root("logout");
        let app = test_app(pool.clone(), root.clone());
        let hash = hash_password("long enough password").expect("hash");
        assert!(create_account(&pool, "admin", &hash).await.expect("store"));
        // Bad Origin and bad Host are rejected before any hashing.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("origin", "https://evil.example")],
            &creds("admin", "long enough password"),
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("host", "evil.example")],
            &creds("admin", "long enough password"),
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        // The exact proxied host (configured) is allowed.
        let (st, _, body) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("host", "192.0.2.10:8080")],
            &creds("admin", "long enough password"),
        )
        .await;
        assert!(st == SC::OK, "proxied host allowed, got {st}: {body}");
        // Fresh login for cookie + csrf pair.
        let (st, hdrs, body) = login_req(&app, "admin", "long enough password").await;
        assert_eq!(st, SC::OK, "{body}");
        let cookie = cookie_pair(&hdrs);
        let csrf: String = serde_json::from_str::<serde_json::Value>(&body).unwrap()["csrf"]
            .as_str()
            .unwrap()
            .to_string();
        // GET logout does not exist.
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/logout",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::METHOD_NOT_ALLOWED);
        // POST without CSRF -> 403, session survives.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/logout",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/providers",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::OK);
        // POST with CSRF (cookie form, as the web UI sends) -> out.
        let both = format!("{cookie}; rh_admin_csrf={csrf}");
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/logout",
            &[("cookie", &both)],
            "",
        )
        .await;
        assert_eq!(st, SC::OK);
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/providers",
            &[("cookie", &cookie)],
            "",
        )
        .await;
        assert_eq!(st, SC::UNAUTHORIZED, "session deleted at logout");
        // Expired session is refused and pruned.
        sqlx::query(
            "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES (?, ?, 0, 10)",
        )
        .bind(sha256_hex("stale-token"))
        .bind(sha256_hex("x"))
        .execute(&pool)
        .await
        .unwrap();
        let (st, _, _) = call(
            &app,
            Method::GET,
            "/admin/api/providers",
            &[("cookie", "rh_admin=stale-token")],
            "",
        )
        .await;
        assert_eq!(st, SC::UNAUTHORIZED);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn creating_account_clears_sessions_and_clear_account_allows_registration_again() {
        let pool = test_pool().await;
        let root = test_root("recover");
        sqlx::query(
            "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES ('stale', 'c', 0, 9999999999)",
        )
        .execute(&pool)
        .await
        .unwrap();
        let hash = hash_password("long enough password").expect("hash");
        assert!(create_account(&pool, "caio", &hash).await.expect("create"));
        let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sessions, 0, "old sessions cleared on account creation");
        assert!(!create_account(&pool, "other", &hash)
            .await
            .expect("duplicate"));
        let (app, admin) = test_app_admin(pool.clone(), root.clone());
        let (st, hdrs, body) = login_req(&app, "caio", "long enough password").await;
        assert_eq!(st, SC::OK, "{body}");
        let cookie = cookie_pair(&hdrs);
        // The recovery step clears the account and sessions.
        let removed = clear_admin_account(&pool).await.expect("clear");
        assert_eq!(removed, 1);
        assert!(!account_exists(&pool).await);
        let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sessions, 0);
        let (st, hdrs, _) = call(&app, Method::GET, "/admin", &[("cookie", &cookie)], "").await;
        assert_eq!(st, SC::SEE_OTHER);
        assert_eq!(hdrs.get(header::LOCATION).unwrap(), "/admin/setup");
        let (st, _, _) = call(&app, Method::GET, "/admin/setup", &[], "").await;
        assert_eq!(st, SC::OK, "setup page reopens after recovery");
        let (st, _, _) = login_req(&app, "caio", "long enough password").await;
        assert_eq!(st, SC::UNAUTHORIZED, "old account cannot log in");
        let (st, _, body) = register(&app, "newowner", "new long password").await;
        assert_eq!(st, SC::OK, "{body}");
        reset_backoff(&admin);
        let (st, hdrs, body) = login_req(&app, "newowner", "new long password").await;
        assert_eq!(st, SC::OK, "{body}");
        assert!(!cookie_pair(&hdrs).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn old_password_and_setup_tables_open_and_are_ignored() {
        let pool = test_pool().await;
        // Old database shape from before #157.
        sqlx::query(
            "CREATE TABLE admin_password (id INTEGER PRIMARY KEY CHECK (id = 1), hash TEXT NOT NULL)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE admin_setup (id INTEGER PRIMARY KEY CHECK (id = 1), code_hash TEXT NOT NULL, \
             expires_unix INTEGER NOT NULL, attempts INTEGER NOT NULL DEFAULT 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO admin_password (id, hash) VALUES (1, 'legacy-hash')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO admin_setup (id, code_hash, expires_unix, attempts) VALUES (1, 'old', 9999999999, 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        crate::db::init_schema(&pool).await.expect("old db opens");
        assert!(
            !account_exists(&pool).await,
            "legacy password-only row is not an account"
        );
        let legacy_hash: String =
            sqlx::query_scalar("SELECT hash FROM admin_password WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(legacy_hash, "legacy-hash", "legacy table left intact");
        let hash = hash_password("long enough password").expect("hash");
        assert!(create_account(&pool, "caio", &hash)
            .await
            .expect("register"));
        let legacy_hash: String =
            sqlx::query_scalar("SELECT hash FROM admin_password WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(legacy_hash, "legacy-hash", "legacy data still intact");
    }

    #[test]
    fn request_origin_prefers_origin_then_host() {
        let origin = hdrs_with(&[
            ("origin", "https://homeserver.tail2d81db.ts.net"),
            ("host", "homeserver.tail2d81db.ts.net:443"),
        ]);
        assert_eq!(
            request_origin(&origin),
            "https://homeserver.tail2d81db.ts.net"
        );
        let host = hdrs_with(&[("host", "192.0.2.10:8080")]);
        assert_eq!(request_origin(&host), "192.0.2.10:8080");
        assert_eq!(request_origin(&HeaderMap::new()), "unknown");
        let line = auth_event_line("login_failed", &origin, "caio", 1234);
        assert!(line.contains("time_unix=1234"), "{line}");
        assert!(
            line.contains("origin=\"https://homeserver.tail2d81db.ts.net\""),
            "{line}"
        );
        assert!(line.contains("username=\"caio\""), "{line}");
    }

    #[test]
    fn localhost_dot_is_allowed() {
        let hosts = loopback_hosts();
        assert!(hosts.iter().any(|h| h == "localhost."));
        assert_eq!(host_name("localhost.:3000"), "localhost.");
        assert_eq!(host_name("localhost."), "localhost.");
    }

    #[test]
    fn reset_refuses_a_missing_database_file() {
        let missing =
            std::env::temp_dir().join(format!("retro-hub-no-such-db-{}.db", random_hex(6)));
        let url = format!("sqlite://{}?mode=rwc", missing.display());
        let err = require_existing_db_file(&url).expect_err("missing db refused");
        assert!(err.contains(&missing.display().to_string()), "{err}");
        assert!(!missing.exists(), "refusal must not create the file");
        std::fs::write(&missing, b"").expect("create db file");
        assert_eq!(require_existing_db_file(&url).expect("existing"), missing);
        let _ = std::fs::remove_file(&missing);
        assert!(require_existing_db_file("sqlite::memory:").is_err());
    }

    #[test]
    fn constant_time_eq_matches_only_identical_strings() {
        assert!(ct_eq("abc123", "abc123"));
        assert!(!ct_eq("abc123", "abc124"));
        assert!(!ct_eq("abc123", "abc12"));
        assert!(!ct_eq("abc12", "abc123"));
        assert!(ct_eq("", ""));
    }

    #[tokio::test]
    async fn prune_expired_sessions_removes_only_dead_rows() {
        let pool = test_pool().await;
        for (token, expires) in [("dead", 10_i64), ("alive", 9999999999_i64)] {
            sqlx::query(
                "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
                 VALUES (?, ?, 0, ?)",
            )
            .bind(token)
            .bind("c")
            .bind(expires)
            .execute(&pool)
            .await
            .unwrap();
        }
        prune_expired_sessions(&pool).await.expect("prune");
        let left: Vec<String> = sqlx::query_scalar("SELECT token_hash FROM admin_sessions")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(left, vec!["alive".to_string()]);
    }

    #[tokio::test]
    async fn unknown_paths_are_404_and_login_pages_check_host() {
        let pool = test_pool().await;
        let root = test_root("unknown");
        let app = test_app(pool.clone(), root.clone());
        for uri in ["/api/nope", "/nope", "/admin/nope.js"] {
            let (st, hdrs, _) = call(&app, Method::GET, uri, &[], "").await;
            assert_eq!(st, SC::NOT_FOUND, "uri {uri}");
            assert!(
                hdrs.get(header::LOCATION).is_none(),
                "uri {uri} must not redirect to login/setup"
            );
        }
        // i18n.js is public (strings only) so the pre-login
        // pages can render in pt-BR; same CSP as every asset.
        let (st, hdrs, body) = call(&app, Method::GET, "/admin/i18n.js", &[], "").await;
        assert_eq!(st, SC::OK, "i18n.js answers without a session");
        assert!(hdrs
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("default-src 'self'"));
        assert!(body.contains("auth.signIn"), "auth strings ship in i18n.js");
        assert!(body.contains("auth.username"), "username strings ship");
        for uri in ["/admin/login", "/admin/setup"] {
            let (st, _, _) = call(&app, Method::GET, uri, &[("host", "evil.example")], "").await;
            assert_eq!(st, SC::FORBIDDEN, "evil host on {uri}");
            let (st, hdrs, body) = call(&app, Method::GET, uri, &[], "").await;
            assert_eq!(st, SC::OK, "loopback on {uri}");
            assert!(hdrs
                .get(header::CONTENT_SECURITY_POLICY)
                .unwrap()
                .to_str()
                .unwrap()
                .contains("script-src 'self'"));
            assert!(
                body.contains("data-i18n"),
                "{uri} carries translatable strings"
            );
            assert!(body.contains("/admin/i18n.js"), "{uri} loads i18n.js");
            assert!(!body.contains("<script>"), "{uri} has no inline script");
            assert!(
                !body.to_ascii_lowercase().contains("setup code"),
                "{uri} has no setup code field"
            );
            let (st, _, _) = call(&app, Method::GET, uri, &[("host", "localhost.:3000")], "").await;
            assert_eq!(st, SC::OK, "trailing-dot localhost on {uri}");
        }
        let (_, _, setup_body) = call(&app, Method::GET, "/admin/setup", &[], "").await;
        assert!(setup_body.contains("setup-username"));
        assert!(setup_body.contains("setup-password-rule"));
        let (_, _, login_body) = call(&app, Method::GET, "/admin/login", &[], "").await;
        assert!(login_body.contains("login-username"));
        assert!(login_body.contains("login-password"));
        let _ = std::fs::remove_dir_all(&root);
    }

    fn hdrs_with(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(
                axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(),
                axum::http::HeaderValue::from_str(v).unwrap(),
            );
        }
        h
    }

    #[test]
    fn forwarded_https_trusts_loopback_peers_only() {
        let loopback: std::net::SocketAddr = "127.0.0.1:44321".parse().unwrap();
        let lan: std::net::SocketAddr = "192.168.2.50:44321".parse().unwrap();
        let https = hdrs_with(&[("x-forwarded-proto", "https")]);
        assert!(
            forwarded_https(Some(loopback), &https),
            "loopback proxy + https"
        );
        assert!(
            !forwarded_https(Some(lan), &https),
            "direct non-loopback peer cannot forge it"
        );
        assert!(!forwarded_https(None, &https), "unknown peer never trusted");
        assert!(
            !forwarded_https(Some(loopback), &hdrs_with(&[("x-forwarded-proto", "http")])),
            "loopback + http stays plain"
        );
        assert!(
            forwarded_https(
                Some(loopback),
                &hdrs_with(&[("x-forwarded-proto", "https, http")])
            ),
            "first forwarded value wins"
        );
        assert!(forwarded_https(
            Some(loopback),
            &hdrs_with(&[("forwarded", "for=127.0.0.1;proto=https")])
        ));
    }

    #[test]
    fn origin_matching_tolerates_only_the_default_port() {
        assert!(origin_authority_matches(
            "https",
            "homeserver.tail2d81db.ts.net",
            "homeserver.tail2d81db.ts.net:443"
        ));
        assert!(origin_authority_matches(
            "https",
            "homeserver.tail2d81db.ts.net:443",
            "homeserver.tail2d81db.ts.net"
        ));
        assert!(!origin_authority_matches(
            "https",
            "homeserver.tail2d81db.ts.net",
            "homeserver.tail2d81db.ts.net:8443"
        ));
        assert!(!origin_authority_matches(
            "https",
            "evil.example",
            "homeserver.tail2d81db.ts.net"
        ));
        assert!(origin_authority_matches(
            "http",
            "192.168.2.4",
            "192.168.2.4:80"
        ));
    }

    /// Issue #130 (1)+(2): behind Tailscale Serve (loopback
    /// peer, X-Forwarded-Proto: https, Host with :443, Origin
    /// without) registration, login and logout all pass the
    /// Origin check and the cookies carry Secure. A direct
    /// non-loopback peer forging the same header gets a plain
    /// (non-Secure) cookie (through the LAN socket proxy the
    /// peer is loopback, so a forged header there would only
    /// make the forger's own cookie stricter).
    #[tokio::test]
    async fn https_tailnet_flow_gets_secure_cookies_lan_forgery_does_not() {
        let pool = test_pool().await;
        let root = test_root("https");
        let app = test_app(pool.clone(), root.clone());
        let loopback: std::net::SocketAddr = "127.0.0.1:54321".parse().unwrap();
        let tailnet_hdrs: [(&str, &str); 3] = [
            ("host", "homeserver.tail2d81db.ts.net:443"),
            ("origin", "https://homeserver.tail2d81db.ts.net"),
            ("x-forwarded-proto", "https"),
        ];
        // Registration over the tailnet origin.
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/setup",
            &tailnet_hdrs,
            &creds("caio", "long enough password"),
            Some(loopback),
        )
        .await;
        assert_eq!(st, SC::OK, "registration via https tailnet origin: {body}");
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(raw.contains("; Secure"), "setup cookie Secure: {raw}");
        // Login over the same origin.
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/login",
            &tailnet_hdrs,
            &creds("caio", "long enough password"),
            Some(loopback),
        )
        .await;
        assert_eq!(st, SC::OK, "login via https tailnet origin: {body}");
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(raw.contains("; Secure"), "login cookie Secure: {raw}");
        let cookie = cookie_pair(&hdrs);
        let csrf: String = serde_json::from_str::<serde_json::Value>(&body).unwrap()["csrf"]
            .as_str()
            .unwrap()
            .to_string();
        // Logout over the same origin clears with Secure too.
        let mut logout_hdrs: Vec<(&str, &str)> = tailnet_hdrs.to_vec();
        let both = format!("{cookie}; rh_admin_csrf={csrf}");
        logout_hdrs.push(("cookie", &both));
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/logout",
            &logout_hdrs,
            "",
            Some(loopback),
        )
        .await;
        assert_eq!(st, SC::OK, "logout via https tailnet origin: {body}");
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(raw.contains("; Secure"), "clear cookie Secure: {raw}");
        // Forgery: a direct non-loopback peer with the same
        // forwarded header still signs in, but earns no Secure
        // flag (a forged header via the loopback socket proxy
        // would only tighten the forger's own cookie).
        let lan: std::net::SocketAddr = "192.168.2.50:12345".parse().unwrap();
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/login",
            &[
                ("host", "127.0.0.1"),
                ("origin", "http://127.0.0.1"),
                ("x-forwarded-proto", "https"),
            ],
            &creds("caio", "long enough password"),
            Some(lan),
        )
        .await;
        assert_eq!(st, SC::OK, "LAN login itself works: {body}");
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(
            !raw.contains("; Secure"),
            "non-loopback forged proto must not set Secure: {raw}"
        );
        // Loopback without the forwarded header stays plain.
        let (st, hdrs, _) = call_peer(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("host", "127.0.0.1")],
            &creds("caio", "long enough password"),
            Some(loopback),
        )
        .await;
        assert_eq!(st, SC::OK);
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(
            !raw.contains("; Secure"),
            "plain loopback stays plain: {raw}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
