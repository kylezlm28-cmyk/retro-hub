//! Admin web login (issue #118, S6 slices 1-2; plan on #7).
//!
//! One shared admin password (Argon2id), fail-closed first
//! setup, server-side sessions (only token hashes stored,
//! 8h absolute expiry), and the hardening from the approved
//! plan: Host allowlist, Origin/Sec-Fetch-Site checks,
//! POST-only logout with a CSRF token, global login backoff
//! (the LAN proxy makes every client look like 127.0.0.1, so
//! per-address lockout is meaningless and `X-Forwarded-For`
//! is never trusted), capped Argon2 concurrency, and length
//! caps checked before any hashing. Password change over the
//! web stays shell-only (`set-admin-password`) until a
//! TLS-or-loopback decision lands. No write features here.

use std::path::{Path, PathBuf};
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
pub const SETUP_TTL_SECS: i64 = 15 * 60;
pub const SETUP_MAX_ATTEMPTS: i64 = 5;
pub const MIN_PASSWORD_LEN: usize = 12;
pub const MAX_PASSWORD_LEN: usize = 128;
pub const LOGIN_BODY_LIMIT: usize = 8192;
const COOKIE_NAME: &str = "rh_admin";
const SETUP_ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";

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
    pub argon_permits: Arc<tokio::sync::Semaphore>,
    /// Writable directory next to the database file: home of the
    /// one-time setup code file. Deliberately NOT under the
    /// library, which may be read-only to the service user.
    pub data_dir: PathBuf,
}

impl Default for AdminAuthState {
    fn default() -> Self {
        AdminAuthState {
            hosts: loopback_hosts(),
            backoff: std::sync::Mutex::new(Backoff::default()),
            argon_permits: Arc::new(tokio::sync::Semaphore::new(2)),
            data_dir: PathBuf::from("."),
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

fn random_setup_code() -> String {
    let mut buf = [0u8; 12];
    getrandom::fill(&mut buf).expect("os randomness");
    buf.iter()
        .map(|b| SETUP_ALPHABET[(*b as usize) % SETUP_ALPHABET.len()] as char)
        .collect()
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

pub async fn password_exists(pool: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM admin_password")
        .fetch_one(pool)
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
}

async fn password_hash(pool: &SqlitePool) -> Option<String> {
    sqlx::query_scalar::<_, String>("SELECT hash FROM admin_password WHERE id = 1")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
}

/// Store a new password hash and clear every session and any
/// pending setup code (used by first setup and shell reset).
pub async fn store_password_hash(pool: &SqlitePool, hash: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO admin_password (id, hash) VALUES (1, ?)
         ON CONFLICT(id) DO UPDATE SET hash = excluded.hash",
    )
    .bind(hash)
    .execute(pool)
    .await?;
    sqlx::query("DELETE FROM admin_sessions")
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM admin_setup").execute(pool).await?;
    Ok(())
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

/// Writable data directory next to the database file: the
/// database's parent dir, or `.` when the URL names no file
/// (relative `retro-hub.db`, in-memory). The service user owns
/// this dir even when the library dir is read-only.
pub fn data_dir_from_database_url(database_url: &str) -> PathBuf {
    match sqlite_file_path(database_url) {
        Some(file) => file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
        None => PathBuf::from("."),
    }
}

/// The database file a password reset may touch: it must
/// already exist. Refusing a missing file stops a reset run
/// with a lost `DATABASE_URL` (e.g. under `sudo`) from silently
/// creating a new empty database while the real password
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

pub fn setup_code_path(data_dir: &Path) -> PathBuf {
    data_dir.join("admin-setup-code")
}

/// Constant-time equality for secret comparisons (setup-code
/// and CSRF hashes): folds length and every byte into one
/// accumulator, no early exit.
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

/// Ensure a usable setup code exists when no password is set:
/// regenerate when missing/expired/exhausted or when the
/// `0600` code file vanished. `data_dir` is the writable dir
/// next to the database (never the library root). Returns the
/// code file path. The code itself is never logged.
pub async fn ensure_setup_code(pool: &SqlitePool, data_dir: &Path) -> Result<PathBuf, String> {
    let path = setup_code_path(data_dir);
    if password_exists(pool).await {
        let _ = std::fs::remove_file(&path);
        sqlx::query("DELETE FROM admin_setup")
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        return Ok(path);
    }
    let now = now_unix();
    let row: Option<(String, i64, i64)> =
        sqlx::query_as("SELECT code_hash, expires_unix, attempts FROM admin_setup WHERE id = 1")
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    if let Some((_, expires, attempts)) = row {
        if expires > now && attempts < SETUP_MAX_ATTEMPTS && path.is_file() {
            return Ok(path);
        }
    }
    let code = random_setup_code();
    sqlx::query(
        "INSERT INTO admin_setup (id, code_hash, expires_unix, attempts) VALUES (1, ?, ?, 0)
         ON CONFLICT(id) DO UPDATE SET code_hash = excluded.code_hash,
             expires_unix = excluded.expires_unix, attempts = 0",
    )
    .bind(sha256_hex(&code))
    .bind(now + SETUP_TTL_SECS)
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    write_setup_code_file(&path, &code)?;
    Ok(path)
}

fn write_setup_code_file(path: &Path, code: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| e.to_string())?;
        writeln!(f, "{code}").map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, format!("{code}\n")).map_err(|e| e.to_string())
    }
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

struct SetupRow {
    code_hash: String,
    expires: i64,
    attempts: i64,
}

async fn setup_row(pool: &SqlitePool) -> Option<SetupRow> {
    sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT code_hash, expires_unix, attempts FROM admin_setup WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|(code_hash, expires, attempts)| SetupRow {
        code_hash,
        expires,
        attempts,
    })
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
                let target = if password_exists(&state.pool).await {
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
pub struct PasswordBody {
    pub password: String,
    #[serde(default)]
    pub code: Option<String>,
}

#[derive(Serialize)]
struct LoginResponse {
    ok: bool,
    csrf: String,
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
    Json(body): Json<PasswordBody>,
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
    let Some(hash) = password_hash(&state.pool).await else {
        return json_error(StatusCode::UNAUTHORIZED, "setup required");
    };
    let Some(_permit) = argon_permit(&state).await else {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "busy, try again");
    };
    let password = body.password.clone();
    let ok = tokio::task::spawn_blocking(move || verify_password(&hash, &password))
        .await
        .unwrap_or(false);
    if !ok {
        state
            .admin
            .backoff
            .lock()
            .expect("backoff lock")
            .record_failure(now_unix());
        return json_error(StatusCode::UNAUTHORIZED, "wrong password");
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

/// POST /admin/api/setup — only while no password exists.
pub async fn setup(
    State(state): State<crate::AppState>,
    Extension(peer): Extension<PeerAddr>,
    headers: HeaderMap,
    Json(body): Json<PasswordBody>,
) -> Response<Body> {
    if !host_allowed(&state, &headers) {
        return json_error(StatusCode::FORBIDDEN, "host not allowed");
    }
    if !browser_post_ok(&headers) {
        return json_error(StatusCode::FORBIDDEN, "bad origin");
    }
    if password_exists(&state.pool).await {
        return json_error(StatusCode::CONFLICT, "password already set");
    }
    let code = match body.code.as_deref() {
        Some(c) if !c.trim().is_empty() => c.trim().to_string(),
        _ => return json_error(StatusCode::BAD_REQUEST, "setup code required"),
    };
    if body.password.len() < MIN_PASSWORD_LEN {
        return json_error(StatusCode::BAD_REQUEST, "password too short");
    }
    if body.password.len() > MAX_PASSWORD_LEN {
        return json_error(StatusCode::BAD_REQUEST, "invalid request");
    }
    // Attempt-capped, expiring code check (hash compared hashed).
    let Some(row) = setup_row(&state.pool).await else {
        return json_error(StatusCode::FORBIDDEN, "setup code required");
    };
    if row.expires <= now_unix() || row.attempts >= SETUP_MAX_ATTEMPTS {
        return json_error(StatusCode::FORBIDDEN, "setup code expired or used up");
    }
    if !ct_eq(&sha256_hex(&code), &row.code_hash) {
        let _ = sqlx::query("UPDATE admin_setup SET attempts = attempts + 1 WHERE id = 1")
            .execute(&state.pool)
            .await;
        return json_error(StatusCode::UNAUTHORIZED, "wrong setup code");
    }
    let Some(_permit) = argon_permit(&state).await else {
        return json_error(StatusCode::TOO_MANY_REQUESTS, "busy, try again");
    };
    let password = body.password.clone();
    let hash = match tokio::task::spawn_blocking(move || hash_password(&password)).await {
        Ok(Ok(h)) => h,
        _ => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error"),
    };
    if let Err(e) = store_password_hash(&state.pool, &hash).await {
        eprintln!("password store failed: {e}");
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "internal error");
    }
    let _ = std::fs::remove_file(setup_code_path(&state.admin.data_dir));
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

    // --- integration: route matrix, setup, login, logout (#118) ---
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

    fn test_app(pool: SqlitePool, root: PathBuf) -> axum::Router {
        let data_dir = root.clone();
        crate::app(crate::AppState {
            pool,
            root,
            token: Some("client-secret".to_string()),
            pairing: crate::pairing::shared_disabled(),
            metadata: Arc::new(crate::metadata::MetadataStore::empty()),
            online: Arc::new(crate::providers::OnlineProvider::disabled()),
            keyless: Arc::new(crate::keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Arc::new(AdminAuthState {
                hosts: hosts_from_env(Some("192.0.2.10:8080,homeserver.tail2d81db.ts.net")),
                // Tests pass one temp dir as both library root
                // (unused by auth) and writable data dir.
                data_dir,
                ..Default::default()
            }),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        })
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

    #[tokio::test]
    async fn setup_is_fail_closed_then_login_and_cookie_work() {
        let pool = test_pool().await;
        let root = test_root("flow");
        let app = test_app(pool.clone(), root.clone());
        // No password yet: setup code file exists, admin closed.
        let code_path = ensure_setup_code(&pool, &root).await.expect("setup code");
        let code = std::fs::read_to_string(&code_path).expect("read code");
        let code = code.trim().to_string();
        assert_eq!(code.len(), 12);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&code_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "setup code file is owner-only");
        }
        let (st, _, _) = call(&app, Method::GET, "/admin/api/providers", &[], "").await;
        assert_eq!(st, SC::UNAUTHORIZED, "api closed before setup");
        let (st, hdrs, _) = call(&app, Method::GET, "/admin", &[], "").await;
        assert_eq!(st, SC::SEE_OTHER, "page redirects before setup");
        assert_eq!(hdrs.get(header::LOCATION).unwrap(), "/admin/setup");
        // Wrong code counts an attempt; short password rejected.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            r#"{"code":"WRONGWRONG12","password":"long enough password"}"#,
        )
        .await;
        assert_eq!(st, SC::UNAUTHORIZED);
        let attempts: i64 = sqlx::query_scalar("SELECT attempts FROM admin_setup WHERE id = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(attempts, 1);
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &format!(r#"{{"code":"{code}","password":"short"}}"#),
        )
        .await;
        assert_eq!(st, SC::BAD_REQUEST);
        // Right code + password: session cookie, file gone.
        let (st, hdrs, body) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &format!(r#"{{"code":"{code}","password":"long enough password"}}"#),
        )
        .await;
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
        assert!(!code_path.exists(), "setup file deleted after use");
        assert!(password_exists(&pool).await);
        // Setup route now conflicts; cookie opens the moved API.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &format!(r#"{{"code":"{code}","password":"long enough password"}}"#),
        )
        .await;
        assert_eq!(st, SC::CONFLICT);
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
        // Wrong password -> global backoff -> immediate retry 429.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[],
            r#"{"password":"definitely wrong password"}"#,
        )
        .await;
        assert_eq!(st, SC::UNAUTHORIZED);
        let (st, hdrs2, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[],
            r#"{"password":"long enough password"}"#,
        )
        .await;
        assert_eq!(st, SC::TOO_MANY_REQUESTS, "backoff blocks instant retry");
        assert!(hdrs2.get(header::RETRY_AFTER).is_some());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn logout_needs_csrf_and_origin_and_host_are_checked() {
        let pool = test_pool().await;
        let root = test_root("logout");
        let app = test_app(pool.clone(), root.clone());
        let hash = hash_password("long enough password").expect("hash");
        store_password_hash(&pool, &hash).await.expect("store");
        // Bad Origin and bad Host are rejected before any hashing.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("origin", "https://evil.example")],
            r#"{"password":"long enough password"}"#,
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("host", "evil.example")],
            r#"{"password":"long enough password"}"#,
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN);
        // The exact proxied host (configured) is allowed.
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[("host", "192.0.2.10:8080")],
            r#"{"password":"long enough password"}"#,
        )
        .await;
        assert!(st == SC::OK, "proxied host allowed, got {st}");
        // Fresh login for cookie + csrf pair.
        let (st, hdrs, body) = call(
            &app,
            Method::POST,
            "/admin/api/login",
            &[],
            r#"{"password":"long enough password"}"#,
        )
        .await;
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
    async fn setup_code_expires_and_attempt_cap_bites() {
        let pool = test_pool().await;
        let root = test_root("expire");
        let app = test_app(pool.clone(), root.clone());
        let code_path = ensure_setup_code(&pool, &root).await.expect("code");
        let code = std::fs::read_to_string(&code_path)
            .unwrap()
            .trim()
            .to_string();
        sqlx::query("UPDATE admin_setup SET expires_unix = 10 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &format!(r#"{{"code":"{code}","password":"long enough password"}}"#),
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN, "expired code refused");
        sqlx::query("UPDATE admin_setup SET expires_unix = 9999999999, attempts = 5 WHERE id = 1")
            .execute(&pool)
            .await
            .unwrap();
        let (st, _, _) = call(
            &app,
            Method::POST,
            "/admin/api/setup",
            &[],
            &format!(r#"{{"code":"{code}","password":"long enough password"}}"#),
        )
        .await;
        assert_eq!(st, SC::FORBIDDEN, "attempt-capped code refused");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn storing_a_password_clears_sessions_and_setup() {
        let pool = test_pool().await;
        sqlx::query(
            "INSERT INTO admin_setup (id, code_hash, expires_unix, attempts) VALUES (1, 'h', 9999999999, 0)",
        ).execute(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO admin_sessions (token_hash, csrf_hash, created_unix, expires_unix) \
             VALUES ('t', 'c', 0, 9999999999)",
        )
        .execute(&pool)
        .await
        .unwrap();
        store_password_hash(&pool, "argon2id$placeholder")
            .await
            .expect("store");
        let sessions: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_sessions")
            .fetch_one(&pool)
            .await
            .unwrap();
        let setups: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_setup")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sessions, 0);
        assert_eq!(setups, 0);
    }

    #[test]
    fn data_dir_comes_from_database_url_and_localhost_dot_is_allowed() {
        assert_eq!(
            data_dir_from_database_url("sqlite:///var/lib/retro-hub/retro-hub.db?mode=rwc"),
            PathBuf::from("/var/lib/retro-hub")
        );
        assert_eq!(
            data_dir_from_database_url("sqlite://retro-hub.db?mode=rwc"),
            PathBuf::from(".")
        );
        assert_eq!(
            data_dir_from_database_url("sqlite::memory:"),
            PathBuf::from(".")
        );
        assert_eq!(
            setup_code_path(Path::new("/data")),
            PathBuf::from("/data/admin-setup-code")
        );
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
            let (st, _, _) = call(&app, Method::GET, uri, &[("host", "localhost.:3000")], "").await;
            assert_eq!(st, SC::OK, "trailing-dot localhost on {uri}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// QA blocker on #122: the library dir is read-only to the
    /// service on the live host, so the setup code must land in
    /// the writable data dir next to the DB, never under it.
    #[cfg(unix)]
    #[tokio::test]
    async fn setup_code_writes_to_data_dir_when_library_is_read_only() {
        use std::os::unix::fs::PermissionsExt;
        let pool = test_pool().await;
        let base = test_root("readonly-lib");
        let library = base.join("library");
        let data_dir = base.join("data");
        std::fs::create_dir_all(&library).expect("library");
        std::fs::create_dir_all(&data_dir).expect("data dir");
        std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o555))
            .expect("chmod library read-only");
        let path = ensure_setup_code(&pool, &data_dir)
            .await
            .expect("setup code must succeed with a read-only library");
        std::fs::set_permissions(&library, std::fs::Permissions::from_mode(0o755))
            .expect("restore library perms");
        assert_eq!(path, data_dir.join("admin-setup-code"));
        assert!(path.is_file(), "code file written under the data dir");
        assert!(
            !library.join("admin-setup-code").exists()
                && !library.join(".retro-hub/admin-setup-code").exists(),
            "nothing written under the read-only library"
        );
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "setup code file is owner-only");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap().trim().len(),
            12,
            "generate a real code in the data dir"
        );
        let _ = std::fs::remove_dir_all(&base);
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
    /// without) setup, login and logout all pass the Origin
    /// check and the cookies carry Secure. A direct
    /// non-loopback peer forging the same header gets a plain
    /// (non-Secure) cookie (through the LAN socket proxy the
    /// peer is loopback, so a forged header there would only
    /// make the forger's own cookie stricter).
    #[tokio::test]
    async fn https_tailnet_flow_gets_secure_cookies_lan_forgery_does_not() {
        let pool = test_pool().await;
        let root = test_root("https");
        let app = test_app(pool.clone(), root.clone());
        let code_path = ensure_setup_code(&pool, &root).await.expect("setup code");
        let code = std::fs::read_to_string(&code_path)
            .unwrap()
            .trim()
            .to_string();
        let loopback: std::net::SocketAddr = "127.0.0.1:54321".parse().unwrap();
        let tailnet_hdrs: [(&str, &str); 3] = [
            ("host", "homeserver.tail2d81db.ts.net:443"),
            ("origin", "https://homeserver.tail2d81db.ts.net"),
            ("x-forwarded-proto", "https"),
        ];
        // Setup over the tailnet origin.
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/setup",
            &tailnet_hdrs,
            &format!(r#"{{"code":"{code}","password":"long enough password"}}"#),
            Some(loopback),
        )
        .await;
        assert_eq!(st, SC::OK, "setup via https tailnet origin: {body}");
        let raw = hdrs.get(header::SET_COOKIE).unwrap().to_str().unwrap();
        assert!(raw.contains("; Secure"), "setup cookie Secure: {raw}");
        // Login over the same origin.
        let (st, hdrs, body) = call_peer(
            &app,
            Method::POST,
            "/admin/api/login",
            &tailnet_hdrs,
            r#"{"password":"long enough password"}"#,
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
            r#"{"password":"long enough password"}"#,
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
            r#"{"password":"long enough password"}"#,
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
