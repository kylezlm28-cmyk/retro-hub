//! SQLite storage for the library: schema, scan application, queries.

use std::collections::HashMap;

use retro_hub_core::{Game, GameKind, HashState, SystemInfo};
use sqlx::SqlitePool;

use crate::scan::{hash_sources, DiscoveredRom, HASH_LIMIT_BYTES};
use crate::systems::SYSTEMS;

pub async fn init_schema(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS systems (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS games (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             system_id TEXT NOT NULL,
             title TEXT NOT NULL,
             rel_path TEXT NOT NULL UNIQUE,
             kind TEXT NOT NULL,
             size_bytes INTEGER NOT NULL,
             modified_unix INTEGER NOT NULL,
             sha256 TEXT,
             hash_state TEXT NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    // Keyless matching cache (issue #38, S4): one row per game
    // rel_path, keyed to the file's size/mtime so a changed file
    // re-matches. `canonical_name NULL` = a cached miss (DAT and
    // Hasheous both said no); transient failures write no row.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS metadata_cache (
             rel_path TEXT PRIMARY KEY,
             canonical_name TEXT,
             source TEXT NOT NULL,
             genre TEXT,
             year INTEGER,
             developer TEXT,
             description TEXT,
             cover_file TEXT,
             crc TEXT,
             md5 TEXT,
             sha1 TEXT,
             size_bytes INTEGER NOT NULL,
             modified_unix INTEGER NOT NULL,
             fetched_unix INTEGER NOT NULL,
             dat_fingerprint TEXT NOT NULL DEFAULT '',
             cover_pending INTEGER NOT NULL DEFAULT 0,
             cover_attempts INTEGER NOT NULL DEFAULT 0,
             art_file TEXT,
             art_pending INTEGER NOT NULL DEFAULT 0,
             art_attempts INTEGER NOT NULL DEFAULT 0
         )",
    )
    .execute(pool)
    .await?;
    // Admin login (issue #118, S6): one shared password hash,
    // server-side sessions (token + CSRF hashes only), and the
    // single pending first-setup code (hash, expiry, attempts).
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS admin_password (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             hash TEXT NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS admin_sessions (
             token_hash TEXT PRIMARY KEY,
             csrf_hash TEXT NOT NULL,
             created_unix INTEGER NOT NULL,
             expires_unix INTEGER NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS admin_setup (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             code_hash TEXT NOT NULL,
             expires_unix INTEGER NOT NULL,
             attempts INTEGER NOT NULL DEFAULT 0
         )",
    )
    .execute(pool)
    .await?;
    // Save sync (issue #6): one immutable version per upload, per
    // game and machine. The file bytes live on disk under
    // <library>/.retro-hub/saves/; these tables only index them.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS save_versions (
             game_id INTEGER NOT NULL,
             machine_id TEXT NOT NULL,
             version INTEGER NOT NULL,
             played_unix INTEGER NOT NULL,
             stored_unix INTEGER NOT NULL,
             PRIMARY KEY (game_id, machine_id, version)
         )",
    )
    .execute(pool)
    .await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS save_files (
             game_id INTEGER NOT NULL,
             machine_id TEXT NOT NULL,
             version INTEGER NOT NULL,
             name TEXT NOT NULL,
             sha256 TEXT NOT NULL,
             size_bytes INTEGER NOT NULL,
             PRIMARY KEY (game_id, machine_id, version, name)
         )",
    )
    .execute(pool)
    .await?;
    // Manual metadata corrections (issue #7 first write slice):
    // display-field overrides stored separately from the scanned
    // games row, so a rescan never destroys them and deleting
    // the row restores the original values. ROM files and saves
    // are never touched by this table.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS game_metadata_overrides (
             game_id INTEGER PRIMARY KEY,
             title TEXT,
             genre TEXT,
             year INTEGER,
             developer TEXT,
             description TEXT,
             updated_unix INTEGER NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    // Manual cover override (issue #7 cover slice): which image
    // file (under the manual-covers dir) is this game's applied
    // cover. Only the pointer lives here; deleting the row (or
    // the game) makes the original provider cover show again.
    // ROM files and saves are never touched by this table.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS game_cover_overrides (
             game_id INTEGER PRIMARY KEY,
             ext TEXT NOT NULL,
             mime TEXT NOT NULL,
             size_bytes INTEGER NOT NULL,
             updated_unix INTEGER NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    // Per-machine system visibility (issue #7 slice 1): one row
    // per machine id the paired channel has presented. A NULL
    // system_ids means "seen, but no selection stored" (all
    // systems allowed, the historical default); a JSON array
    // (possibly empty) is the admin's stored selection.
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS machine_systems (
             machine_id TEXT PRIMARY KEY,
             system_ids TEXT,
             updated_unix INTEGER NOT NULL
         )",
    )
    .execute(pool)
    .await?;
    // Databases created before those columns existed: add them
    // in place (duplicate-column errors mean already migrated).
    for alter in [
        "ALTER TABLE metadata_cache ADD COLUMN dat_fingerprint TEXT NOT NULL DEFAULT ''",
        "ALTER TABLE metadata_cache ADD COLUMN cover_pending INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE metadata_cache ADD COLUMN cover_attempts INTEGER NOT NULL DEFAULT 0",
        // Background art (issue #138): the Named_Snaps screenshot
        // stored beside the cover, with its own pending/attempt
        // retry state exactly like the cover columns.
        "ALTER TABLE metadata_cache ADD COLUMN art_file TEXT",
        "ALTER TABLE metadata_cache ADD COLUMN art_pending INTEGER NOT NULL DEFAULT 0",
        "ALTER TABLE metadata_cache ADD COLUMN art_attempts INTEGER NOT NULL DEFAULT 0",
    ] {
        if let Err(e) = sqlx::query(alter).execute(pool).await {
            if !e.to_string().contains("duplicate column") {
                return Err(e);
            }
        }
    }
    for system in SYSTEMS {
        sqlx::query("INSERT OR IGNORE INTO systems (id, name) VALUES (?, ?)")
            .bind(system.id)
            .bind(system.name)
            .execute(pool)
            .await?;
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    pub found: usize,
    pub upserted: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub hashed: usize,
    pub hash_deferred: usize,
    /// Roms skipped because their files could not be read for hashing.
    pub skipped: usize,
}

struct Existing {
    size_bytes: i64,
    modified_unix: i64,
}

#[derive(sqlx::FromRow)]
struct GameRow {
    id: i64,
    system_id: String,
    title: String,
    rel_path: String,
    kind: String,
    size_bytes: i64,
    modified_unix: i64,
    sha256: Option<String>,
    hash_state: String,
}

impl From<GameRow> for Game {
    fn from(row: GameRow) -> Self {
        Game {
            id: row.id,
            system_id: row.system_id,
            title: row.title,
            rel_path: row.rel_path,
            kind: GameKind::from_db(&row.kind),
            size_bytes: row.size_bytes.max(0) as u64,
            modified_unix: row.modified_unix,
            sha256: row.sha256,
            hash_state: HashState::from_db(&row.hash_state),
            // Display metadata is not stored in the games table; the
            // server merges it from the metadata store when listing.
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
        }
    }
}

/// Apply one full discovery pass: upsert new/changed roms (hashing the
/// small ones), keep unchanged rows untouched (incremental rescan),
/// delete rows whose files disappeared.
pub async fn apply_scan(
    pool: &SqlitePool,
    discovered: &[DiscoveredRom],
) -> Result<ScanReport, sqlx::Error> {
    let existing: HashMap<String, Existing> = sqlx::query_as::<_, (String, i64, i64)>(
        "SELECT rel_path, size_bytes, modified_unix FROM games",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(rel_path, size_bytes, modified_unix)| {
        (
            rel_path,
            Existing {
                size_bytes,
                modified_unix,
            },
        )
    })
    .collect();

    let mut report = ScanReport {
        found: discovered.len(),
        ..Default::default()
    };

    // Hash outside the transaction so a big read cannot hold the lock.
    let mut upserts: Vec<(&DiscoveredRom, Option<String>, HashState)> = Vec::new();
    for rom in discovered {
        let unchanged = existing.get(&rom.rel_path).is_some_and(|e| {
            e.size_bytes == rom.size_bytes as i64 && e.modified_unix == rom.modified_unix
        });
        if unchanged {
            report.unchanged += 1;
            continue;
        }
        if rom.size_bytes <= HASH_LIMIT_BYTES {
            // Hashing is blocking file I/O; run it off the async runtime.
            // A file that vanished or became unreadable between discovery
            // and hashing skips this rom instead of failing the scan.
            let sources = rom.sources.clone();
            let hashed = tokio::task::spawn_blocking(move || hash_sources(&sources)).await;
            match hashed {
                Ok(Ok(sha)) => {
                    report.hashed += 1;
                    upserts.push((rom, Some(sha), HashState::Done));
                }
                Ok(Err(e)) => {
                    eprintln!("scan: skipping {} (cannot hash): {e}", rom.rel_path);
                    report.skipped += 1;
                }
                Err(e) => {
                    eprintln!("scan: skipping {} (hash task failed): {e}", rom.rel_path);
                    report.skipped += 1;
                }
            }
        } else {
            report.hash_deferred += 1;
            upserts.push((rom, None, HashState::Deferred));
        }
    }

    let mut tx = pool.begin().await?;
    for (rom, sha256, hash_state) in &upserts {
        sqlx::query(
            "INSERT INTO games
                 (system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT(rel_path) DO UPDATE SET
                 system_id = excluded.system_id,
                 title = excluded.title,
                 kind = excluded.kind,
                 size_bytes = excluded.size_bytes,
                 modified_unix = excluded.modified_unix,
                 sha256 = excluded.sha256,
                 hash_state = excluded.hash_state",
        )
        .bind(&rom.system_id)
        .bind(&rom.title)
        .bind(&rom.rel_path)
        .bind(rom.kind.as_str())
        .bind(rom.size_bytes as i64)
        .bind(rom.modified_unix)
        .bind(sha256)
        .bind(hash_state.as_str())
        .execute(&mut *tx)
        .await?;
        report.upserted += 1;
    }

    let seen: std::collections::HashSet<&str> =
        discovered.iter().map(|r| r.rel_path.as_str()).collect();
    for rel_path in existing.keys() {
        if !seen.contains(rel_path.as_str()) {
            // Manual overrides belong to the games row (issue #7):
            // remove them with it so they cannot resurrect on a
            // later game that reuses the id.
            sqlx::query(
                "DELETE FROM game_metadata_overrides \
                 WHERE game_id = (SELECT id FROM games WHERE rel_path = ?)",
            )
            .bind(rel_path)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "DELETE FROM game_cover_overrides \
                 WHERE game_id = (SELECT id FROM games WHERE rel_path = ?)",
            )
            .bind(rel_path)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM games WHERE rel_path = ?")
                .bind(rel_path)
                .execute(&mut *tx)
                .await?;
            report.removed += 1;
        }
    }
    tx.commit().await?;
    Ok(report)
}

/// One game's manual display-metadata override (issue #7):
/// every field is optional; `None` means "no override, show the
/// scanned/provider value". Never carries hash or file facts.
#[derive(Debug, Clone, Default, PartialEq, Eq, sqlx::FromRow)]
pub struct MetadataOverride {
    pub game_id: i64,
    pub title: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub developer: Option<String>,
    pub description: Option<String>,
    #[allow(dead_code)]
    pub updated_unix: i64,
}

/// Overlay the override fields on a game (issue #7): only fields
/// the admin actually set replace the scanned/provider values.
pub fn apply_override(game: &mut Game, o: &MetadataOverride) {
    if let Some(title) = &o.title {
        game.title = title.clone();
    }
    if o.genre.is_some() {
        game.genre = o.genre.clone();
    }
    if o.year.is_some() {
        game.year = o.year;
    }
    if o.developer.is_some() {
        game.developer = o.developer.clone();
    }
    if o.description.is_some() {
        game.description = o.description.clone();
    }
}

pub async fn load_override(
    pool: &SqlitePool,
    game_id: i64,
) -> Result<Option<MetadataOverride>, sqlx::Error> {
    sqlx::query_as::<_, MetadataOverride>(
        "SELECT game_id, title, genre, year, developer, description, updated_unix \
         FROM game_metadata_overrides WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await
}

pub(crate) async fn load_all_overrides(
    pool: &SqlitePool,
) -> Result<HashMap<i64, MetadataOverride>, sqlx::Error> {
    let rows = sqlx::query_as::<_, MetadataOverride>(
        "SELECT game_id, title, genre, year, developer, description, updated_unix \
         FROM game_metadata_overrides",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|o| (o.game_id, o)).collect())
}

/// Upsert one game's override (already validated by the caller).
/// A fully-empty override has no row to keep: the caller deletes
/// it instead, so this is only called with a set field present.
pub async fn upsert_override(pool: &SqlitePool, o: &MetadataOverride) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO game_metadata_overrides
             (game_id, title, genre, year, developer, description, updated_unix)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(game_id) DO UPDATE SET
             title = excluded.title,
             genre = excluded.genre,
             year = excluded.year,
             developer = excluded.developer,
             description = excluded.description,
             updated_unix = excluded.updated_unix",
    )
    .bind(o.game_id)
    .bind(&o.title)
    .bind(&o.genre)
    .bind(o.year)
    .bind(&o.developer)
    .bind(&o.description)
    .bind(o.updated_unix)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_override(pool: &SqlitePool, game_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM game_metadata_overrides WHERE game_id = ?")
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// One game's applied manual cover (issue #7 cover slice): the
/// image file name is `<game_id>.<ext>` under the manual-covers
/// dir, chosen by the server from the sniffed upload type.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CoverOverride {
    pub game_id: i64,
    pub ext: String,
    pub mime: String,
    pub size_bytes: i64,
    pub updated_unix: i64,
}

pub async fn load_cover_override(
    pool: &SqlitePool,
    game_id: i64,
) -> Result<Option<CoverOverride>, sqlx::Error> {
    sqlx::query_as::<_, CoverOverride>(
        "SELECT game_id, ext, mime, size_bytes, updated_unix \
         FROM game_cover_overrides WHERE game_id = ?",
    )
    .bind(game_id)
    .fetch_optional(pool)
    .await
}

pub(crate) async fn load_all_cover_overrides(
    pool: &SqlitePool,
) -> Result<HashMap<i64, CoverOverride>, sqlx::Error> {
    let rows = sqlx::query_as::<_, CoverOverride>(
        "SELECT game_id, ext, mime, size_bytes, updated_unix FROM game_cover_overrides",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|o| (o.game_id, o)).collect())
}

/// Upsert one game's cover pointer (already validated by the
/// caller: ext/mime come from sniffing the uploaded bytes).
pub async fn upsert_cover_override(
    pool: &SqlitePool,
    o: &CoverOverride,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO game_cover_overrides
             (game_id, ext, mime, size_bytes, updated_unix)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(game_id) DO UPDATE SET
             ext = excluded.ext,
             mime = excluded.mime,
             size_bytes = excluded.size_bytes,
             updated_unix = excluded.updated_unix",
    )
    .bind(o.game_id)
    .bind(&o.ext)
    .bind(&o.mime)
    .bind(o.size_bytes)
    .bind(o.updated_unix)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn delete_cover_override(pool: &SqlitePool, game_id: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM game_cover_overrides WHERE game_id = ?")
        .bind(game_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// One known machine's system visibility (issue #7 slice 1).
/// `selection: None` = seen by the server but no admin
/// selection stored (all systems allowed); `Selected(ids)` is
/// the stored selection, empty meaning the machine sees no
/// systems.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineRow {
    pub machine_id: String,
    pub selection: MachineSelection,
    #[allow(dead_code)]
    pub updated_unix: i64,
}

/// The stored selection column, decoded from its JSON text (or
/// NULL). A corrupt value decodes to no selection rather than
/// locking a machine out: visibility must fail open to the
/// historical default, never closed by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachineSelection {
    None,
    Selected(Vec<String>),
}

fn parse_selection(text: &Option<String>) -> MachineSelection {
    match text.as_deref() {
        None => MachineSelection::None,
        Some(raw) => match serde_json::from_str::<Vec<String>>(raw) {
            Ok(ids) => MachineSelection::Selected(ids),
            Err(_) => MachineSelection::None,
        },
    }
}

struct MachineRowRaw {
    machine_id: String,
    system_ids: Option<String>,
    #[allow(dead_code)]
    updated_unix: i64,
}

fn machine_row(raw: MachineRowRaw) -> MachineRow {
    MachineRow {
        machine_id: raw.machine_id,
        selection: parse_selection(&raw.system_ids),
        updated_unix: raw.updated_unix,
    }
}

impl<'r> sqlx::FromRow<'r, sqlx::sqlite::SqliteRow> for MachineRowRaw {
    fn from_row(row: &'r sqlx::sqlite::SqliteRow) -> Result<Self, sqlx::Error> {
        use sqlx::Row as _;
        Ok(MachineRowRaw {
            machine_id: row.try_get("machine_id")?,
            system_ids: row.try_get("system_ids")?,
            updated_unix: row.try_get("updated_unix")?,
        })
    }
}

pub async fn load_machine(
    pool: &SqlitePool,
    machine_id: &str,
) -> Result<Option<MachineRow>, sqlx::Error> {
    let row = sqlx::query_as::<_, MachineRowRaw>(
        "SELECT machine_id, system_ids, updated_unix FROM machine_systems WHERE machine_id = ?",
    )
    .bind(machine_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(machine_row))
}

pub async fn load_all_machines(pool: &SqlitePool) -> Result<Vec<MachineRow>, sqlx::Error> {
    let rows = sqlx::query_as::<_, MachineRowRaw>(
        "SELECT machine_id, system_ids, updated_unix FROM machine_systems ORDER BY machine_id",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(machine_row).collect())
}

/// Note a machine the paired channel presented, without giving
/// it a selection: first sight only, later listings do not
/// rewrite the row.
pub async fn register_machine_seen(
    pool: &SqlitePool,
    machine_id: &str,
    now: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT OR IGNORE INTO machine_systems (machine_id, system_ids, updated_unix) \
         VALUES (?, NULL, ?)",
    )
    .bind(machine_id)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Store a machine's selection (validated by the caller against
/// the registered systems). An empty list is a real selection:
/// the machine sees no systems.
pub async fn upsert_machine_selection(
    pool: &SqlitePool,
    machine_id: &str,
    system_ids: &[String],
    now: i64,
) -> Result<(), sqlx::Error> {
    let encoded = serde_json::to_string(system_ids).unwrap_or_else(|_| "[]".to_string());
    sqlx::query(
        "INSERT INTO machine_systems (machine_id, system_ids, updated_unix) \
         VALUES (?, ?, ?) \
         ON CONFLICT(machine_id) DO UPDATE SET \
             system_ids = excluded.system_ids, updated_unix = excluded.updated_unix",
    )
    .bind(machine_id)
    .bind(encoded)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Clear a machine's selection back to the allow-all default.
/// The row stays (the machine remains known); a machine with
/// no row at all is likewise allow-all.
pub async fn clear_machine_selection(
    pool: &SqlitePool,
    machine_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE machine_systems SET system_ids = NULL, updated_unix = ? WHERE machine_id = ?",
    )
    .bind(now_unix_fallback())
    .bind(machine_id)
    .execute(pool)
    .await?;
    Ok(())
}

fn now_unix_fallback() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// The games row with metadata-provider merges NOT applied and
/// the manual override NOT applied: the pre-override original.
/// The admin override endpoint merges providers onto this to
/// show what the corrected fields would fall back to.
pub async fn get_game_raw(pool: &SqlitePool, id: i64) -> Result<Option<Game>, sqlx::Error> {
    let row = sqlx::query_as::<_, GameRow>(
        "SELECT id, system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state
         FROM games WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Game::from))
}

pub async fn get_game(pool: &SqlitePool, id: i64) -> Result<Option<Game>, sqlx::Error> {
    let mut game = get_game_raw(pool, id).await?;
    if let Some(game) = game.as_mut() {
        if let Some(o) = load_override(pool, id).await? {
            apply_override(game, &o);
        }
    }
    Ok(game)
}

pub async fn set_game_hash(pool: &SqlitePool, id: i64, sha256: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE games SET sha256 = ?, hash_state = 'done' WHERE id = ?")
        .bind(sha256)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn list_systems(pool: &SqlitePool) -> Result<Vec<SystemInfo>, sqlx::Error> {
    sqlx::query_as::<_, (String, String)>("SELECT id, name FROM systems ORDER BY id")
        .fetch_all(pool)
        .await
        .map(|rows| {
            rows.into_iter()
                .map(|(id, name)| SystemInfo { id, name })
                .collect()
        })
}

pub async fn list_games(
    pool: &SqlitePool,
    system_id: Option<&str>,
) -> Result<Vec<Game>, sqlx::Error> {
    let rows = match system_id {
        Some(system) => {
            sqlx::query_as::<_, GameRow>(
                "SELECT id, system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state
                 FROM games WHERE system_id = ? ORDER BY title, rel_path",
            )
            .bind(system)
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as::<_, GameRow>(
                "SELECT id, system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state
                 FROM games ORDER BY system_id, title, rel_path",
            )
            .fetch_all(pool)
            .await?
        }
    };
    let mut games: Vec<Game> = rows.into_iter().map(Game::from).collect();
    if !games.is_empty() {
        let overrides = load_all_overrides(pool).await?;
        for game in &mut games {
            if let Some(o) = overrides.get(&game.id) {
                apply_override(game, o);
            }
        }
    }
    Ok(games)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::discover;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir()
                .join(format!("retro-hub-db-{name}-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).expect("tmp dir");
            Tmp(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    async fn memory_pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        init_schema(&pool).await.expect("schema");
        pool
    }

    #[tokio::test]
    async fn scan_indexes_games_and_rescan_is_incremental() {
        let tmp = Tmp::new("index");
        fs::write(tmp.path().join("Halo-ish.iso"), b"abc").expect("write");
        fs::write(tmp.path().join("Chrono.sfc"), b"rom").expect("write");
        let pool = memory_pool().await;

        let found = discover(tmp.path()).expect("discover");
        let report = apply_scan(&pool, &found).await.expect("apply");
        assert_eq!(report.found, 2);
        assert_eq!(report.upserted, 2);
        assert_eq!(report.hashed, 2);

        let games = list_games(&pool, None).await.expect("list");
        assert_eq!(games.len(), 2);
        let xbox = list_games(&pool, Some("xbox360")).await.expect("xbox");
        assert_eq!(xbox.len(), 1);
        assert_eq!(xbox[0].title, "Halo-ish");
        assert_eq!(xbox[0].hash_state, HashState::Done);
        assert_eq!(
            xbox[0].sha256.as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );

        let systems = list_systems(&pool).await.expect("systems");
        assert!(systems.iter().any(|s| s.id == "xbox360"));

        // Unchanged rescan: nothing re-hashed or rewritten.
        let again = apply_scan(&pool, &found).await.expect("reapply");
        assert_eq!(again.unchanged, 2);
        assert_eq!(again.upserted, 0);
        assert_eq!(again.hashed, 0);

        // A removed file disappears from the library on the next scan.
        fs::remove_file(tmp.path().join("Chrono.sfc")).expect("remove");
        let found = discover(tmp.path()).expect("rediscover");
        let report = apply_scan(&pool, &found).await.expect("apply2");
        assert_eq!(report.removed, 1);
        assert_eq!(list_games(&pool, None).await.expect("list2").len(), 1);
    }

    #[tokio::test]
    async fn oversized_image_is_indexed_with_deferred_hash() {
        let tmp = Tmp::new("deferred");
        let big = tmp.path().join("Big Game.iso");
        let file = fs::File::create(&big).expect("create");
        file.set_len(HASH_LIMIT_BYTES + 1).expect("sparse");
        drop(file);
        let pool = memory_pool().await;

        let found = discover(tmp.path()).expect("discover");
        let report = apply_scan(&pool, &found).await.expect("apply");
        assert_eq!(report.hash_deferred, 1);
        assert_eq!(report.hashed, 0);

        let games = list_games(&pool, Some("xbox360")).await.expect("list");
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].hash_state, HashState::Deferred);
        assert!(games[0].sha256.is_none());
        assert_eq!(games[0].size_bytes, HASH_LIMIT_BYTES + 1);
    }
}
