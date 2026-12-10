//! Types shared between the server and the Windows client.

use serde::{Deserialize, Serialize};

/// Liveness payload served by the server at `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: String,
    pub service: String,
}

impl Health {
    pub fn ok(service: &str) -> Self {
        Self {
            status: "ok".to_string(),
            service: service.to_string(),
        }
    }
}

/// A game system the library knows about (e.g. Xbox 360, SNES).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemInfo {
    pub id: String,
    pub name: String,
}

/// One indexed game: a single file, or a folder treated as one game
/// (extracted/GOD layout, multi-disc folder).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    pub system_id: String,
    pub title: String,
    /// Path relative to the library root, with `/` separators.
    pub rel_path: String,
    pub kind: GameKind,
    pub size_bytes: u64,
    pub modified_unix: i64,
    pub sha256: Option<String>,
    pub hash_state: HashState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameKind {
    File,
    Folder,
}

impl GameKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            GameKind::File => "file",
            GameKind::Folder => "folder",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "folder" => GameKind::Folder,
            _ => GameKind::File,
        }
    }
}

/// Whether the SHA-256 of the game is known.
///
/// `Deferred` means the game exceeded the scan-time hashing limit
/// (multi-GB disc images); its hash is computed on first download
/// instead of blocking a library scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashState {
    Done,
    Deferred,
}

/// What the client needs before downloading a game: the game record
/// (with its SHA-256 when known) and every file to fetch, in order.
/// The client downloads each file (resuming with HTTP Range), then
/// verifies the SHA-256 over the concatenated contents in this order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameManifest {
    pub game: Game,
    pub files: Vec<ManifestFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFile {
    /// Path within the game (for folder games), `/` separators.
    pub name: String,
    pub size_bytes: u64,
}

impl HashState {
    pub fn as_str(&self) -> &'static str {
        match self {
            HashState::Done => "done",
            HashState::Deferred => "deferred",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "deferred" => HashState::Deferred,
            _ => HashState::Done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_roundtrips_through_json() {
        let health = Health::ok("retro-hub-server");
        let json = serde_json::to_string(&health).expect("serialize");
        let back: Health = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, health);
        assert_eq!(back.status, "ok");
    }

    #[test]
    fn game_roundtrips_through_json() {
        let game = Game {
            id: 7,
            system_id: "xbox360".to_string(),
            title: "Example Game".to_string(),
            rel_path: "xbox360/example.iso".to_string(),
            kind: GameKind::File,
            size_bytes: 123,
            modified_unix: 1_700_000_000,
            sha256: None,
            hash_state: HashState::Deferred,
        };
        let json = serde_json::to_string(&game).expect("serialize");
        let back: Game = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, game);
        assert!(json.contains("\"deferred\""), "json: {json}");
    }
}
