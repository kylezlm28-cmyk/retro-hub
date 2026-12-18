//! Client settings, stored as JSON in the app config dir.
//!
//! The token lives here (plain text, local to this PC: this is a
//! personal single-user client) and in memory while a request runs.
//! It is only ever sent as an `Authorization: Bearer` header: never
//! in a URL, never logged, and never sent back to the frontend
//! (`get_config` reports only whether one is set).

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientConfig {
    /// Server base URL, no trailing slash (e.g. http://192.168.1.10:3000).
    pub server_url: String,
    /// Bearer token for the download endpoints; empty = not set.
    pub token: String,
    /// This install's machine id (issues #6, #178): random, minted
    /// once at pairing or on the first library load, never shown in
    /// the UI. Empty on old configs until the next library load or
    /// save sync mints one. The shared token above identifies the
    /// household, this identifies the PC.
    #[serde(default)]
    pub machine_id: String,
    /// Path to the Xenia Canary executable. Empty (or a path whose
    /// file is gone) means "auto-install": the managed copy under
    /// the app-data `emulators` folder is downloaded on first Play
    /// and this field is filled in automatically (xenia.rs). A
    /// valid manual path here always wins.
    pub xenia_path: String,
    /// Cache override; empty = the app cache dir's `games` folder.
    pub cache_dir: String,
    /// Cache size limit in MiB; 0 = unlimited.
    pub cache_limit_mb: u64,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            server_url: "http://127.0.0.1:3000".to_string(),
            token: String::new(),
            machine_id: String::new(),
            xenia_path: String::new(),
            cache_dir: String::new(),
            // ~20 GiB: a few Xbox 360 games, oldest evicted first.
            cache_limit_mb: 20 * 1024,
        }
    }
}

impl ClientConfig {
    pub fn cache_limit_bytes(&self) -> u64 {
        self.cache_limit_mb.saturating_mul(1024 * 1024)
    }

    pub fn has_token(&self) -> bool {
        !self.token.is_empty()
    }

    pub fn load(path: &Path) -> Self {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                eprintln!("client config is unreadable ({e}); using defaults");
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("cannot create config folder: {e}"))?;
        }
        let text =
            serde_json::to_string_pretty(self).map_err(|e| format!("cannot encode config: {e}"))?;
        // Best-effort owner-only permissions on Unix; no-op elsewhere.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::write(path, text.as_bytes()).map_err(|e| format!("cannot write config: {e}"))?;
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
            Ok(())
        }
        #[cfg(not(unix))]
        fs::write(path, text).map_err(|e| format!("cannot write config: {e}"))
    }
}

/// Trim trailing slashes and require an http(s) URL.
pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let url = raw.trim().trim_end_matches('/');
    if url.is_empty()
        || !(url.starts_with("http://") || url.starts_with("https://"))
        || url.contains(char::is_whitespace)
    {
        return Err("server URL must look like http://192.168.1.10:3000".to_string());
    }
    Ok(url.to_string())
}

/// A blank/absent token update from the settings form keeps the
/// stored token (the form never shows it back).
pub fn apply_token_update(current: &str, update: Option<&str>) -> String {
    match update {
        Some(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => current.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_url_is_trimmed_and_checked() {
        assert_eq!(
            normalize_server_url(" http://192.168.1.10:3000/ ").expect("url"),
            "http://192.168.1.10:3000"
        );
        assert!(normalize_server_url("").is_err());
        assert!(normalize_server_url("192.168.1.10:3000").is_err());
        assert!(normalize_server_url("http://a b:3000").is_err());
    }

    #[test]
    fn blank_token_update_keeps_stored_token() {
        assert_eq!(apply_token_update("secret", None), "secret");
        assert_eq!(apply_token_update("secret", Some("")), "secret");
        assert_eq!(apply_token_update("secret", Some("  ")), "secret");
        assert_eq!(apply_token_update("secret", Some(" new ")), "new");
    }

    #[test]
    fn machine_id_round_trips_in_config() {
        let path = std::env::temp_dir().join(format!(
            "retro-hub-config-test-{}/config.json",
            std::process::id()
        ));
        let cfg = ClientConfig {
            machine_id: "0123456789abcdef0123456789abcdef".to_string(),
            ..ClientConfig::default()
        };
        cfg.save(&path).expect("save config");
        let loaded = ClientConfig::load(&path);
        assert_eq!(loaded.machine_id, cfg.machine_id);
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn default_cache_limit_is_about_20_gib() {
        assert_eq!(
            ClientConfig::default().cache_limit_bytes(),
            20 * 1024 * 1024 * 1024
        );
        let cfg = ClientConfig {
            cache_limit_mb: 0,
            ..ClientConfig::default()
        };
        assert_eq!(cfg.cache_limit_bytes(), 0, "0 means unlimited");
    }
}
