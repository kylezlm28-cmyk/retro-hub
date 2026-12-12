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
    /// Optional display metadata (issue #21 phase 1). All of these
    /// are `None` for games without metadata and are then omitted
    /// from the JSON, so old payloads and old clients are unaffected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub developer: Option<String>,
    /// One short sentence about the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Portrait box art. On the server this is an internal image
    /// endpoint path (`/api/games/{id}/image/cover`); the client
    /// replaces it with a `data:` URL before the UI ever sees it.
    /// Never a server `http://` URL: the client CSP forbids those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Landscape background art; same rules as `cover`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art: Option<String>,
    /// When the game was last played, on the server's clock. Low
    /// priority: the client also tracks this locally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_played_unix: Option<i64>,
    /// Where this game's display metadata came from (issue #38,
    /// S4): e.g. `"sidecar"`, `"Hasheous"`, or a DAT label such as
    /// `"No-Intro DAT"`. `None` when nothing has matched yet (the
    /// game then "needs attention" in the admin UI).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_source: Option<String>,
    /// Server-side marker for the cover file backing this
    /// listing (issue #68): `mtime:size` of the file when the
    /// server stat'ed it. Lets the client key its image cache
    /// on the actual file, so a cover replaced on disk at the
    /// same path is refetched. `None` on old servers and when
    /// no file could be stat'ed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_version: Option<String>,
    /// Same marker for the art file; see `cover_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_version: Option<String>,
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

/// One file inside a save version (issue #6): a plain file name such
/// as `game.srm` or `game.state`, never a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFileInfo {
    pub name: String,
    pub size_bytes: u64,
    pub sha256: String,
}

/// The latest save version for a game (issue #6). `played_unix` is
/// when the save was played on the uploading PC (its newest save
/// file time); the newest by this timestamp is the one to use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveManifest {
    pub game_id: i64,
    pub machine_id: String,
    pub version: i64,
    pub played_unix: i64,
    pub files: Vec<SaveFileInfo>,
}

/// Commit request (issue #6): finish an upload session started with
/// per file uploads under `upload_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveCommitRequest {
    pub machine_id: String,
    pub upload_id: String,
    pub played_unix: i64,
    pub files: Vec<SaveFileInfo>,
}

/// Commit answer (issue #6): the version just stored, and whether it
/// is now the latest by timestamp. When it is not, both copies are
/// kept and the other (newer) one stays in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveCommitResponse {
    pub committed: SaveManifest,
    pub is_latest: bool,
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
            genre: None,
            year: None,
            developer: None,
            description: None,
            cover: None,
            art: None,
            last_played_unix: None,
            metadata_source: None,
            cover_version: None,
            art_version: None,
        };
        let json = serde_json::to_string(&game).expect("serialize");
        let back: Game = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, game);
        assert!(json.contains("\"deferred\""), "json: {json}");
        // No metadata: the new fields are omitted entirely, so the
        // payload is byte-compatible with the pre-#21 shape.
        for field in [
            "genre",
            "year",
            "developer",
            "description",
            "\"cover\"",
            "\"art\"",
            "last_played_unix",
            "metadata_source",
            "cover_version",
            "art_version",
            "cached",
        ] {
            assert!(
                !json.contains(field),
                "no-metadata json leaked {field}: {json}"
            );
        }
    }

    #[test]
    fn game_with_full_metadata_roundtrips_and_old_json_defaults_to_none() {
        let json = r#"{"id":7,"system_id":"xbox360","title":"Example Game","rel_path":"xbox360/example.iso","kind":"file","size_bytes":123,"modified_unix":1700000000,"sha256":null,"hash_state":"done"}"#;
        let old: Game = serde_json::from_str(json).expect("old payload");
        assert_eq!(old.genre, None);
        assert_eq!(old.cover, None);
        assert_eq!(old.last_played_unix, None);

        let mut full = old.clone();
        full.genre = Some("Shooter".to_string());
        full.year = Some(2007);
        full.developer = Some("Example Studio".to_string());
        full.description = Some("One short sentence.".to_string());
        full.cover = Some("/api/games/7/image/cover".to_string());
        full.art = Some("/api/games/7/image/art".to_string());
        full.last_played_unix = Some(1_700_000_100);
        let encoded = serde_json::to_string(&full).expect("serialize");
        for field in [
            "\"genre\":\"Shooter\"",
            "\"year\":2007",
            "\"developer\":\"Example Studio\"",
            "\"description\":\"One short sentence.\"",
            "\"cover\":\"/api/games/7/image/cover\"",
            "\"art\":\"/api/games/7/image/art\"",
            "\"last_played_unix\":1700000100",
        ] {
            assert!(encoded.contains(field), "missing {field}: {encoded}");
        }
        let back: Game = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(back, full);
    }
}
