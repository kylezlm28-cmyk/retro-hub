//! First-run pairing (issue #5 part 3, R2 auth).
//!
//! So nobody invents or types a token on both machines: on first
//! start (with no `RETRO_HUB_TOKEN` override) the server generates
//! a 256-bit token with a CSPRNG, stores it in a restricted local
//! file, and prints a short single-use pairing code in the console.
//! The client exchanges that code once at `POST /api/pair` for the
//! token and stores it; the token is never shown in the UI. The
//! download endpoints keep bearer auth exactly as before.
//!
//! Code rules: 8 digits, single use, expires after 10 minutes,
//! 5 wrong attempts lock pairing for 5 minutes. Only the SHA-256
//! of the normalized code is kept in memory, compared in constant
//! time. Restarting the server mints a fresh code. When
//! `RETRO_HUB_TOKEN` is set, pairing is disabled (503) and the old
//! manual-token flow applies.
//!
//! Threat model (unchanged): trusted home LAN, plain HTTP, one
//! user. The code is the only secret in transit at pairing time;
//! rate limiting + lockout bound guessing (10^8 codes).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::AppState;

pub const CODE_TTL: Duration = Duration::from_secs(10 * 60);
pub const MAX_ATTEMPTS: u32 = 5;
pub const LOCKOUT: Duration = Duration::from_secs(5 * 60);
const CODE_SPACE: u32 = 100_000_000;

/// In-memory pairing state. The code itself is never stored, only
/// its SHA-256; the state is replaced on every server start.
pub struct PairingState {
    enabled: bool,
    code_hash: Option<[u8; 32]>,
    expires_at: Option<Instant>,
    attempts: u32,
    locked_until: Option<Instant>,
}

impl PairingState {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn disabled() -> Self {
        Self {
            enabled: false,
            code_hash: None,
            expires_at: None,
            attempts: 0,
            locked_until: None,
        }
    }

    /// Mint a fresh code (the printed `XXXX-XXXX` form is returned
    /// to the caller for display; only its hash is kept).
    pub fn new_code(&mut self) -> Result<String, String> {
        let digits = random_code_digits()?;
        self.code_hash = Some(hash_code(&digits));
        self.expires_at = Some(Instant::now() + CODE_TTL);
        self.attempts = 0;
        self.locked_until = None;
        self.enabled = true;
        Ok(format_code(&digits))
    }
}

pub type SharedPairing = Arc<Mutex<PairingState>>;

#[cfg(test)]
pub fn shared_disabled() -> SharedPairing {
    Arc::new(Mutex::new(PairingState::disabled()))
}

/// CSPRNG bytes via getrandom; fails closed on error.
fn random_bytes<const N: usize>() -> Result<[u8; N], String> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|e| format!("cannot generate random bytes: {e}"))?;
    Ok(buf)
}

/// 256 random bits as lowercase hex (the download bearer token).
pub fn generate_token() -> Result<String, String> {
    let bytes = random_bytes::<32>()?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn random_code_digits() -> Result<String, String> {
    // Rejection sampling avoids modulo bias; retry is vanishingly rare.
    loop {
        let b = random_bytes::<4>()?;
        let n = u32::from_le_bytes(b);
        let limit = u32::MAX - (u32::MAX % CODE_SPACE);
        if n < limit {
            return Ok(format!("{:08}", n % CODE_SPACE));
        }
    }
}

fn format_code(digits: &str) -> String {
    format!("{}-{}", &digits[..4], &digits[4..])
}

/// Digits only, no separators: accepts `4821-7730`, `48217730`,
/// or spaces between digit groups.
pub fn normalize_code(input: &str) -> Result<String, String> {
    let digits: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect();
    if digits.len() == 8 && digits.bytes().all(|b| b.is_ascii_digit()) {
        Ok(digits)
    } else {
        Err("pairing code must be 8 digits".to_string())
    }
}

fn hash_code(digits: &str) -> [u8; 32] {
    let digest = Sha256::digest(digits.as_bytes());
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Constant-time-ish equality (length still leaks, contents do not).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = (a.len() ^ b.len()) as u32;
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        diff |= (x ^ y) as u32;
    }
    diff == 0
}

#[derive(Debug, PartialEq, Eq)]
pub enum PairOutcome {
    Ok,
    WrongCode,
    Expired,
    Locked,
    NoActiveCode,
}

/// Try one pairing attempt against the stored code at `now`.
/// Success consumes the code. Wrong attempts count toward lockout;
/// an elapsed lockout resets the attempt counter.
fn try_pair(state: &mut PairingState, digits: &str, now: Instant) -> PairOutcome {
    if !state.enabled {
        return PairOutcome::NoActiveCode;
    }
    if let Some(until) = state.locked_until {
        if now < until {
            return PairOutcome::Locked;
        }
        state.locked_until = None;
        state.attempts = 0;
    }
    let (Some(hash), Some(expires)) = (state.code_hash, state.expires_at) else {
        return PairOutcome::NoActiveCode;
    };
    if now >= expires {
        state.code_hash = None;
        state.expires_at = None;
        state.attempts = 0;
        return PairOutcome::Expired;
    }
    if ct_eq(&hash_code(digits), &hash) {
        state.code_hash = None;
        state.expires_at = None;
        state.attempts = 0;
        PairOutcome::Ok
    } else {
        state.attempts += 1;
        if state.attempts >= MAX_ATTEMPTS {
            state.locked_until = Some(now + LOCKOUT);
            state.attempts = 0;
            PairOutcome::Locked
        } else {
            PairOutcome::WrongCode
        }
    }
}

#[derive(Deserialize)]
pub struct PairRequest {
    pub code: String,
}

/// `POST /api/pair` — exchange a fresh pairing code for the token.
/// 200 `{token}` on success (code consumed); 401 wrong/expired/
/// consumed code; 429 locked out; 503 pairing disabled (env token).
pub async fn pair(State(state): State<AppState>, Json(req): Json<PairRequest>) -> Response {
    if !state.pairing_enabled() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "pairing is disabled on this server",
        )
            .into_response();
    }
    let Some(token) = state.token.clone() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            "downloads are not configured on this server",
        )
            .into_response();
    };
    let digits = match normalize_code(&req.code) {
        Ok(d) => d,
        Err(_) => return (StatusCode::UNAUTHORIZED, "invalid pairing code").into_response(),
    };
    let outcome = {
        let mut guard = state.pairing.lock().expect("pairing lock poisoned");
        try_pair(&mut guard, &digits, Instant::now())
    };
    match outcome {
        PairOutcome::Ok => Json(serde_json::json!({ "token": token })).into_response(),
        PairOutcome::Locked => (
            StatusCode::TOO_MANY_REQUESTS,
            "too many wrong codes; pairing is locked for a few minutes",
        )
            .into_response(),
        PairOutcome::Expired => (
            StatusCode::UNAUTHORIZED,
            "pairing code expired; restart the server for a new code",
        )
            .into_response(),
        PairOutcome::WrongCode => {
            (StatusCode::UNAUTHORIZED, "invalid pairing code").into_response()
        }
        PairOutcome::NoActiveCode => (
            StatusCode::UNAUTHORIZED,
            "no active pairing code (already used or expired); restart the server for a new code",
        )
            .into_response(),
    }
}

/// Tighten the token file to owner-only (0600). A file the server
/// user cannot chmod (pre-provisioned by root, or on a read-only
/// mount) fails closed, but the error names the fix instead of a
/// bare io error (#54; docs/FIRST-RUN.md says the same).
#[cfg(unix)]
fn tighten_token_file(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(|e| {
        format!(
            "cannot tighten token file {} to owner-only (0600): {e}; \
             the file must be owned by the user that runs the server — \
             chown it to that user, or run `chmod 600 {}` once as root \
             (on a read-only mount, point RETRO_HUB_TOKEN_FILE at a \
             writable place instead), then start the server again",
            path.display(),
            path.display()
        )
    })
}

/// Load the stored token from `path`, generating and storing a new
/// 256-bit one when the file is missing or empty. On Unix the file
/// is owner-only (0600), and an existing loose file is tightened to
/// 0600 on load; on Windows it inherits the folder's ACLs (no 0600).
pub fn load_or_create_token(path: &Path) -> Result<String, String> {
    if let Ok(text) = fs::read_to_string(path) {
        let token = text.trim().to_string();
        if !token.is_empty() {
            #[cfg(unix)]
            tighten_token_file(path)?;
            return Ok(token);
        }
    }
    let token = generate_token()?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create token folder {}: {e}", parent.display()))?;
        }
    }
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("cannot write token file {}: {e}", path.display()))?;
        writeln!(file, "{token}")
            .map_err(|e| format!("cannot write token file {}: {e}", path.display()))?;
        // `.mode()` only applies on creation; an existing empty file
        // kept its old mode, so tighten it explicitly.
        tighten_token_file(path)?;
    }
    #[cfg(not(unix))]
    fs::write(path, format!("{token}\n"))
        .map_err(|e| format!("cannot write token file {}: {e}", path.display()))?;
    Ok(token)
}

pub fn token_file_path() -> PathBuf {
    std::env::var("RETRO_HUB_TOKEN_FILE")
        .ok()
        .filter(|p| !p.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("retro-hub-token.txt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(tag: &str) -> PathBuf {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("retro-hub-pair-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("tmp dir");
        dir
    }

    fn state_with_code(code_digits: &str) -> PairingState {
        let mut s = PairingState {
            enabled: true,
            code_hash: Some(hash_code(code_digits)),
            expires_at: Some(Instant::now() + CODE_TTL),
            attempts: 0,
            locked_until: None,
        };
        // Keep the expiry comfortably in the future for the test.
        s.expires_at = Some(Instant::now() + Duration::from_secs(600));
        s
    }

    #[test]
    fn generated_token_is_256_bit_hex_and_code_is_8_digits() {
        let t1 = generate_token().expect("token");
        let t2 = generate_token().expect("token");
        assert_eq!(t1.len(), 64);
        assert!(t1
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
        assert_ne!(t1, t2);
        let mut s = PairingState::disabled();
        let code = s.new_code().expect("code");
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
        assert!(normalize_code(&code).is_ok());
        assert!(s.code_hash.is_some());
    }

    #[test]
    fn code_is_single_use() {
        let mut s = state_with_code("48217730");
        let now = Instant::now();
        assert_eq!(try_pair(&mut s, "48217730", now), PairOutcome::Ok);
        assert_eq!(
            try_pair(&mut s, "48217730", now),
            PairOutcome::NoActiveCode,
            "second use of the same code must fail"
        );
    }

    #[test]
    fn wrong_code_counts_but_does_not_consume() {
        let mut s = state_with_code("48217730");
        let now = Instant::now();
        assert_eq!(try_pair(&mut s, "00000000", now), PairOutcome::WrongCode);
        assert_eq!(s.attempts, 1);
        assert_eq!(try_pair(&mut s, "48217730", now), PairOutcome::Ok);
    }

    #[test]
    fn expired_code_is_rejected_and_cleared() {
        let mut s = state_with_code("48217730");
        s.expires_at = Some(Instant::now() - Duration::from_secs(1));
        assert_eq!(
            try_pair(&mut s, "48217730", Instant::now()),
            PairOutcome::Expired
        );
        assert!(s.code_hash.is_none());
    }

    #[test]
    fn five_wrong_attempts_lock_out_even_the_right_code() {
        let mut s = state_with_code("48217730");
        let now = Instant::now();
        for i in 1..MAX_ATTEMPTS {
            assert_eq!(
                try_pair(&mut s, "11111111", now),
                PairOutcome::WrongCode,
                "attempt {i}"
            );
        }
        assert_eq!(try_pair(&mut s, "11111111", now), PairOutcome::Locked);
        // During lockout even the correct code is refused.
        assert_eq!(try_pair(&mut s, "48217730", now), PairOutcome::Locked);
        // After the lockout passes, the counter reset and the
        // (still unexpired) code works again.
        let later = now + LOCKOUT + Duration::from_secs(1);
        assert_eq!(try_pair(&mut s, "48217730", later), PairOutcome::Ok);
    }

    #[test]
    fn stored_token_is_reused_not_regenerated() {
        let dir = tmpdir("token");
        let path = dir.join("retro-hub-token.txt");
        let first = load_or_create_token(&path).expect("create");
        assert_eq!(first.len(), 64);
        let second = load_or_create_token(&path).expect("load");
        assert_eq!(first, second);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "token file must be owner-only");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn existing_loose_token_file_is_tightened_to_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmpdir("loose-token");
        let path = dir.join("retro-hub-token.txt");
        fs::write(&path, "existing-token-value\n").expect("seed token");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("loosen");
        let loaded = load_or_create_token(&path).expect("load");
        assert_eq!(loaded, "existing-token-value");
        let mode = fs::metadata(&path).expect("meta").permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "loose token file must be tightened");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn tighten_failure_names_the_owner_fix() {
        // A path that cannot be chmodded (here: missing) must fail
        // with the operator fix, not a bare io error (#54).
        let dir = tmpdir("tighten-missing");
        let path = dir.join("no-such-token.txt");
        let err = tighten_token_file(&path).expect_err("missing file must fail");
        assert!(
            err.contains("must be owned by the user that runs the server"),
            "{err}"
        );
        assert!(err.contains("chmod 600"), "{err}");
        assert!(err.contains(path.display().to_string().as_str()), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn endpoint_exchanges_code_once_for_token() {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt;

        let pool = sqlx::SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        crate::db::init_schema(&pool).await.expect("schema");
        let mut ps = state_with_code("48217730");
        ps.enabled = true;
        let app = crate::app(crate::AppState {
            pool,
            root: PathBuf::from("."),
            token: Some("download-token-abc".to_string()),
            pairing: Arc::new(Mutex::new(ps)),
            metadata: Arc::new(crate::metadata::MetadataStore::empty()),
            online: Arc::new(crate::providers::OnlineProvider::disabled()),
            keyless: Arc::new(crate::keyless::KeylessMatcher::disabled()),
            hash_locks: Default::default(),
            admin: Default::default(),
            manual_covers_dir: std::path::PathBuf::from("manual-covers"),
        });
        let pair = |code: &'static str| {
            Request::builder()
                .method("POST")
                .uri("/api/pair")
                .header("content-type", "application/json")
                .body(Body::from(format!(r#"{{"code":"{code}"}}"#)))
                .expect("request")
        };
        let wrong = app.clone().oneshot(pair("00000000")).await.expect("resp");
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
        let ok = app.clone().oneshot(pair("4821-7730")).await.expect("resp");
        assert_eq!(ok.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(ok.into_body(), usize::MAX)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(value["token"], "download-token-abc");
        let replay = app.oneshot(pair("48217730")).await.expect("resp");
        assert_eq!(replay.status(), StatusCode::UNAUTHORIZED, "single use");
    }

    #[test]
    fn normalize_accepts_dashes_and_spaces_only() {
        assert_eq!(normalize_code("4821-7730").expect("dash"), "48217730");
        assert_eq!(normalize_code("4821 7730").expect("space"), "48217730");
        assert_eq!(normalize_code("48217730").expect("plain"), "48217730");
        for bad in ["4821773", "482177300", "4821abcd", "", "4821-773X"] {
            assert!(normalize_code(bad).is_err(), "must reject {bad:?}");
        }
    }
}
