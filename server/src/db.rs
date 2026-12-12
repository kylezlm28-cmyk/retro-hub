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

pub async fn get_game(pool: &SqlitePool, id: i64) -> Result<Option<Game>, sqlx::Error> {
    let row = sqlx::query_as::<_, GameRow>(
        "SELECT id, system_id, title, rel_path, kind, size_bytes, modified_unix, sha256, hash_state
         FROM games WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(Game::from))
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
    Ok(rows.into_iter().map(Game::from).collect())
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
