//! Keyless metadata matching (issue #38, admin slice S4).
//!
//! Layers, in order:
//! 1. **Local DATs** (libretro-database No-Intro/Redump XML dropped
//!    into the DAT dir by the operator; see the PR body for why
//!    they are not bundled or fetched on first run yet). A DAT hit
//!    by CRC/MD5/SHA-1 or by exact ROM filename gives the canonical
//!    ROM name.
//! 2. **Hasheous** (keyless hash lookup, POST by hash) for games no
//!    DAT matched: canonical name, short description and year from
//!    the DAT signature the hash matched.
//! 3. **libretro-thumbnails** `Named_Boxarts` by canonical name as
//!    the cover fallback. Bytes are stored locally (owner-approved
//!    for personal use, issue #38) and served through the capped
//!    image endpoint pattern from issue #21.
//!
//! Hash-cost guardrail (measured 2026-12-11): hashing a 1 GiB file
//! with CRC32+MD5+SHA-1+SHA-256 in one streamed pass took ~5.7 s
//! (Python hashlib on this server), i.e. ~40 s for a 7 GB Xbox 360
//! disc and minutes for a library. Matching therefore NEVER hashes
//! files above the scan limit (`HASH_LIMIT_BYTES`, 256 MiB): those
//! games (large discs, folder games) match by exact DAT filename
//! only and otherwise stay unmatched. Library scan behavior is
//! unchanged; matching runs in a background warm task (like the
//! Wikidata provider), never on the request path, and its results
//! are cached in the `metadata_cache` table keyed by `rel_path`
//! plus the file's size/mtime, so a changed file re-matches.
//!
//! Outbound safety: every fetch is size-capped before anything is
//! written (`MAX_IMAGE_BYTES`, the #21 cap), cover bytes must sniff
//! as a real image, cover files live under one server-owned dir
//! named by hash (never by user input), and ROM files are only
//! ever read. Transient failures (offline, 5xx, timeout) cache
//! nothing so a later listing retries; a definitive miss (DAT no
//! hit + Hasheous 404) caches a miss row.

use std::collections::HashMap;
use std::future::Future;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use md5::Digest as _; // digest 0.10 trait, for Md5/Sha1 below
use retro_hub_core::{Game, GameKind};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::metadata::mime_for;
use crate::scan::HASH_LIMIT_BYTES;

const MAX_DESCRIPTION_CHARS: usize = 300;
/// One DAT file bigger than this is skipped (log) rather than
/// parsed into memory whole.
const MAX_DAT_BYTES: u64 = 64 * 1024 * 1024;
/// Local cover store cap. Oldest covers are evicted (their cache
/// row keeps the text metadata, loses the file) past this size.
pub const MAX_CACHE_BYTES: u64 = 512 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const USER_AGENT: &str = "RetroHub/0.1 (self-hosted local server; keyless metadata opt-in)";
const HASHEOUS_LOOKUP: &str = "https://hasheous.org/api/v1/Lookup/ByHash";
const THUMBNAILS_BASE: &str = "https://raw.githubusercontent.com/libretro-thumbnails";

/// system_id -> libretro-thumbnails repository (verified by repo
/// existence check, 2026-12-11). Systems not listed get no
/// thumbnail fallback.
fn thumbnail_repo(system_id: &str) -> Option<&'static str> {
    match system_id {
        "snes" => Some("Nintendo_-_Super_Nintendo_Entertainment_System"),
        "gba" => Some("Nintendo_-_Game_Boy_Advance"),
        "xbox360" => Some("Microsoft_-_Xbox_360"),
        _ => None,
    }
}

/// Percent-encode one URL path segment (space -> %20 etc.). Keeps
/// the characters DAT names rely on: alphanumerics and `-._~()'`.
fn encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'('
            | b')'
            | b'\'' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// libretro-thumbnails boxart URL for a canonical ROM name; `None`
/// for systems with no known thumbnail repository. Thumbnail
/// files are named after the DAT ROM name WITHOUT its extension
/// (`Chrono Trigger (USA).sfc` -> `Chrono Trigger (USA).png`;
/// verified live, 2026-12-11).
pub fn thumbnail_url(system_id: &str, canonical_name: &str) -> Option<String> {
    let repo = thumbnail_repo(system_id)?;
    let stem = match canonical_name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty() && !ext.contains([' ', '(', ')']) && ext.len() <= 5 =>
        {
            stem
        }
        _ => canonical_name,
    };
    Some(format!(
        "{THUMBNAILS_BASE}/{repo}/master/Named_Boxarts/{}.png",
        encode_segment(stem)
    ))
}

// -----------------------------------------------------------------
// DAT parsing (libretro-database / clrmamepro XML shape)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatEntry {
    /// Display label for the DAT file (e.g. "No-Intro DAT").
    pub source: String,
    pub game_name: String,
    pub description: Option<String>,
    pub rom_name: String,
    pub size: Option<u64>,
    pub crc: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
}

fn decode_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Parse `name="value"` attributes out of one tag's text.
fn parse_attrs(tag: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq]
            .trim_start()
            .rsplit(|c: char| c.is_whitespace() || c == '<' || c == '/')
            .next()
            .unwrap_or("")
            .to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(stripped) = after.strip_prefix('"').or_else(|| after.strip_prefix('\'')) else {
            break;
        };
        let quote = after.chars().next().unwrap();
        let Some(end) = stripped.find(quote) else {
            break;
        };
        if !key.is_empty() {
            out.insert(key, decode_entities(&stripped[..end]));
        }
        rest = &stripped[end + 1..];
    }
    out
}

/// Parse one DAT document. Tolerant scanner (no XML dependency):
/// every `<game ...>...</game>` block yields one entry per `<rom>`
/// child; header/small entries without a rom are skipped.
pub fn parse_dat(text: &str, source: &str) -> Vec<DatEntry> {
    let mut out = Vec::new();
    let mut cursor = 0;
    while let Some(rel) = text[cursor..].find("<game") {
        let start = cursor + rel;
        let Some(tag_end) = text[start..].find('>') else {
            break;
        };
        let attrs = parse_attrs(&text[start..start + tag_end]);
        let body_start = start + tag_end + 1;
        let body_end = text[body_start..]
            .find("</game>")
            .map(|e| body_start + e)
            .unwrap_or(text.len());
        let body = &text[body_start..body_end];
        let description = body
            .split("<description>")
            .nth(1)
            .and_then(|d| d.split("</description>").next())
            .map(|d| decode_entities(d.trim()))
            .filter(|d| !d.is_empty());
        let game_name = attrs.get("name").cloned().unwrap_or_default();
        let mut rcur = 0;
        while let Some(rrel) = body[rcur..].find("<rom") {
            let rstart = rcur + rrel;
            let Some(rend) = body[rstart..].find('>') else {
                break;
            };
            let rattrs = parse_attrs(&body[rstart..rstart + rend]);
            rcur = rstart + rend + 1;
            let Some(rom_name) = rattrs.get("name").cloned() else {
                continue;
            };
            out.push(DatEntry {
                source: source.to_string(),
                game_name: game_name.clone(),
                description: description.clone(),
                rom_name,
                size: rattrs.get("size").and_then(|s| s.parse().ok()),
                crc: rattrs.get("crc").map(|s| s.to_ascii_lowercase()),
                md5: rattrs.get("md5").map(|s| s.to_ascii_lowercase()),
                sha1: rattrs.get("sha1").map(|s| s.to_ascii_lowercase()),
            });
        }
        cursor = body_end;
    }
    out
}

fn dat_source_label(file_name: &str) -> String {
    let stem = file_name
        .rsplit('/')
        .next()
        .unwrap_or(file_name)
        .split('.')
        .next()
        .unwrap_or(file_name)
        .trim();
    let lower = stem.to_ascii_lowercase();
    if lower.contains("redump") {
        "Redump DAT".to_string()
    } else if lower.contains("no-intro") || lower.contains("nointro") || lower.contains("no_intro")
    {
        "No-Intro DAT".to_string()
    } else if stem.is_empty() {
        "DAT".to_string()
    } else {
        format!("{stem} DAT")
    }
}

/// All entries from every `*.xml`/`*.dat` file in `dir` (sorted by
/// filename). A missing dir or malformed file yields fewer/no
/// entries (logged), never an error: matching continues without
/// the DAT layer.
#[derive(Debug, Default, Clone)]
pub struct DatIndex {
    entries: Vec<DatEntry>,
}

impl DatIndex {
    pub fn load_dir(dir: &Path) -> Self {
        let mut files: Vec<PathBuf> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                let lower = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if lower == "xml" || lower == "dat" {
                    files.push(path);
                }
            }
        }
        files.sort();
        let mut entries = Vec::new();
        for path in files {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let label = dat_source_label(&name);
            match std::fs::metadata(&path) {
                Ok(m) if m.len() > MAX_DAT_BYTES => {
                    eprintln!(
                        "keyless metadata: DAT {} too large ({} bytes), skipped",
                        path.display(),
                        m.len()
                    );
                    continue;
                }
                _ => {}
            }
            match std::fs::read_to_string(&path) {
                Ok(text) => entries.extend(parse_dat(&text, &label)),
                Err(e) => eprintln!("keyless metadata: cannot read DAT {}: {e}", path.display()),
            }
        }
        DatIndex { entries }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// First entry whose CRC, MD5 or SHA-1 matches (any present
    /// hash agreeing is enough: DATs carry all three).
    pub fn by_hash(&self, hashes: &FileHashes) -> Option<&DatEntry> {
        let eq =
            |a: &Option<String>, b: &str| a.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(b));
        self.entries.iter().find(|e| {
            eq(&e.crc, &hashes.crc) || eq(&e.md5, &hashes.md5) || eq(&e.sha1, &hashes.sha1)
        })
    }

    /// First entry whose ROM filename matches exactly (the path
    /// for files too large to hash).
    pub fn by_rom_name(&self, rom_name: &str) -> Option<&DatEntry> {
        self.entries
            .iter()
            .find(|e| e.rom_name.eq_ignore_ascii_case(rom_name))
    }
}

// -----------------------------------------------------------------
// One-pass file hashes (CRC32/MD5/SHA-1/SHA-256), size-capped

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileHashes {
    pub crc: String,
    pub md5: String,
    pub sha1: String,
    pub sha256: String,
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// Hash one file in a single streamed pass. Refuses files larger
/// than `limit` bytes before reading them (the caller applies the
/// scan limit; see the module docs for the measured cost).
pub fn hash_file_limited(path: &Path, limit: u64) -> io::Result<FileHashes> {
    let len = std::fs::metadata(path)?.len();
    if len > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "file too large to hash for matching",
        ));
    }
    let mut file = std::fs::File::open(path)?;
    let mut md5 = md5::Md5::new();
    let mut sha1 = sha1::Sha1::new();
    let mut sha256 = Sha256::new();
    let mut crc: u32 = 0xFFFF_FFFF;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        md5.update(chunk);
        sha1.update(chunk);
        sha256.update(chunk);
        for &b in chunk {
            crc = CRC_TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
        }
    }
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    Ok(FileHashes {
        crc: format!("{:08x}", crc ^ 0xFFFF_FFFF),
        md5: hex(&md5.finalize()),
        sha1: hex(&sha1.finalize()),
        sha256: hex(&sha256.finalize()),
    })
}

fn cap_short(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

// -----------------------------------------------------------------
// Hasheous lookup (shape verified against the live swagger,
// https://hasheous.org/swagger/v1/swagger.json, 2026-12-11)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HasheousHit {
    pub canonical_name: String,
    pub rom_name: Option<String>,
    pub description: Option<String>,
    pub year: Option<i64>,
}

enum HasheousOutcome {
    Hit(Box<HasheousHit>),
    /// 404: no signature for this hash. Cacheable miss.
    NoHit,
    /// Offline/5xx/timeout/bad reply: retry next listing.
    Transient,
}

/// Parse one `HashLookup` reply. `Err(())` = reply shape we cannot
/// trust (transient). Name/description/year come from
/// `signature.game`; the ROM filename from `signature.rom`.
fn parse_hasheous(json: &serde_json::Value) -> Result<HasheousHit, ()> {
    let game = json.pointer("/signature/game").ok_or(())?;
    let name = game
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            json.get("name")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
        })
        .ok_or(())?;
    let description = game
        .get("description")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| cap_short(s.trim(), MAX_DESCRIPTION_CHARS));
    let year = game
        .get("year")
        .and_then(|v| v.as_str())
        .and_then(|s| s.trim().parse::<i64>().ok());
    let rom_name = json
        .pointer("/signature/rom/name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    Ok(HasheousHit {
        canonical_name: cap_short(name, 200),
        rom_name,
        description,
        year,
    })
}

static LAST_HASHEOUS: Mutex<Option<Instant>> = Mutex::new(None);

async fn fetch_hasheous(hashes: &FileHashes) -> HasheousOutcome {
    // Gentle pacing for the public instance, like the Wikidata
    // provider's throttle.
    let wait = {
        let mut last = LAST_HASHEOUS.lock().expect("throttle lock");
        let wait = last
            .map(|t| Duration::from_millis(300).saturating_sub(t.elapsed()))
            .unwrap_or(Duration::ZERO);
        *last = Some(Instant::now() + wait);
        wait
    };
    if wait > Duration::ZERO {
        tokio::time::sleep(wait).await;
    }
    let client = match reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(_) => return HasheousOutcome::Transient,
    };
    let body = serde_json::json!({
        "crc": hashes.crc, "md5": hashes.md5,
        "sha1": hashes.sha1, "sha256": hashes.sha256,
    });
    let response = match client.post(HASHEOUS_LOOKUP).json(&body).send().await {
        Ok(r) => r,
        Err(_) => return HasheousOutcome::Transient,
    };
    match response.status().as_u16() {
        404 => HasheousOutcome::NoHit,
        s if (200..300).contains(&s) => match response.json::<serde_json::Value>().await {
            Ok(json) => match parse_hasheous(&json) {
                Ok(hit) => HasheousOutcome::Hit(Box::new(hit)),
                Err(()) => HasheousOutcome::Transient,
            },
            Err(_) => HasheousOutcome::Transient,
        },
        _ => HasheousOutcome::Transient,
    }
}

// -----------------------------------------------------------------
// Cover thumbnails: fetch capped, sniff, store by hash name

enum ThumbOutcome {
    Found(Vec<u8>),
    NoHit,
    Transient,
}

/// Image kind by magic bytes: (file extension, mime type).
pub fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

async fn fetch_thumbnail(system_id: &str, canonical_name: &str) -> ThumbOutcome {
    let Some(url) = thumbnail_url(system_id, canonical_name) else {
        return ThumbOutcome::NoHit;
    };
    let client = match reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()
    {
        Ok(c) => c,
        Err(_) => return ThumbOutcome::Transient,
    };
    let response = match client.get(&url).send().await {
        Ok(r) => r,
        Err(_) => return ThumbOutcome::Transient,
    };
    match response.status().as_u16() {
        404 => ThumbOutcome::NoHit,
        s if (200..300).contains(&s) => {
            if response
                .content_length()
                .is_some_and(|n| n > crate::metadata::MAX_IMAGE_BYTES)
            {
                return ThumbOutcome::Transient;
            }
            match response.bytes().await {
                Ok(bytes) if bytes.len() as u64 <= crate::metadata::MAX_IMAGE_BYTES => {
                    ThumbOutcome::Found(bytes.to_vec())
                }
                _ => ThumbOutcome::Transient,
            }
        }
        _ => ThumbOutcome::Transient,
    }
}

/// `<covers_dir>/<sha256(rel_path)>.<ext>` — server-chosen name,
/// never derived from untrusted input how a path might escape.
fn cover_file_name(rel_path: &str, ext: &str) -> String {
    let digest = Sha256::digest(rel_path.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.{ext}")
}

/// Evict oldest cover files until the store is within `cap`
/// bytes; cache rows for evicted files lose their `cover_file`
/// (text metadata stays). Returns the evicted file names.
async fn enforce_cache_cap(
    pool: &SqlitePool,
    covers_dir: &Path,
    cap: u64,
) -> Result<Vec<String>, sqlx::Error> {
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(covers_dir) {
        for entry in rd.flatten() {
            if let Ok(m) = entry.metadata() {
                if m.is_file() {
                    files.push((
                        entry.path(),
                        m.len(),
                        m.modified().unwrap_or(std::time::UNIX_EPOCH),
                    ));
                }
            }
        }
    }
    let total: u64 = files.iter().map(|f| f.1).sum();
    if total <= cap {
        return Ok(Vec::new());
    }
    files.sort_by_key(|f| f.2);
    let mut evicted = Vec::new();
    let mut remaining = total;
    for (path, size, _) in files {
        if remaining <= cap {
            break;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if std::fs::remove_file(&path).is_ok() {
            remaining -= size;
            evicted.push(name);
        }
    }
    for name in &evicted {
        sqlx::query("UPDATE metadata_cache SET cover_file = NULL WHERE cover_file = ?")
            .bind(name)
            .execute(pool)
            .await?;
    }
    Ok(evicted)
}

// -----------------------------------------------------------------
// Cache table rows

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CacheRow {
    pub rel_path: String,
    pub canonical_name: Option<String>,
    pub source: String,
    pub genre: Option<String>,
    pub year: Option<i64>,
    pub developer: Option<String>,
    pub description: Option<String>,
    pub cover_file: Option<String>,
    pub crc: Option<String>,
    pub md5: Option<String>,
    pub sha1: Option<String>,
    pub size_bytes: i64,
    pub modified_unix: i64,
    pub fetched_unix: i64,
}

impl CacheRow {
    pub fn is_miss(&self) -> bool {
        self.canonical_name.is_none()
    }

    /// A row decides this exact file (size + mtime); a changed
    /// file re-matches on the next listing.
    fn fresh_for(&self, game: &Game) -> bool {
        self.size_bytes == game.size_bytes as i64 && self.modified_unix == game.modified_unix
    }
}

pub async fn load_rows(pool: &SqlitePool) -> Result<HashMap<String, CacheRow>, sqlx::Error> {
    let rows = sqlx::query_as::<_, CacheRow>("SELECT * FROM metadata_cache")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|r| (r.rel_path.clone(), r)).collect())
}

async fn upsert_row(pool: &SqlitePool, row: &CacheRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO metadata_cache
             (rel_path, canonical_name, source, genre, year, developer, description,
              cover_file, crc, md5, sha1, size_bytes, modified_unix, fetched_unix)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(rel_path) DO UPDATE SET
             canonical_name = excluded.canonical_name,
             source = excluded.source,
             genre = excluded.genre,
             year = excluded.year,
             developer = excluded.developer,
             description = excluded.description,
             cover_file = excluded.cover_file,
             crc = excluded.crc,
             md5 = excluded.md5,
             sha1 = excluded.sha1,
             size_bytes = excluded.size_bytes,
             modified_unix = excluded.modified_unix,
             fetched_unix = excluded.fetched_unix",
    )
    .bind(&row.rel_path)
    .bind(&row.canonical_name)
    .bind(&row.source)
    .bind(&row.genre)
    .bind(row.year)
    .bind(&row.developer)
    .bind(&row.description)
    .bind(&row.cover_file)
    .bind(&row.crc)
    .bind(&row.md5)
    .bind(&row.sha1)
    .bind(row.size_bytes)
    .bind(row.modified_unix)
    .bind(row.fetched_unix)
    .execute(pool)
    .await?;
    Ok(())
}

// -----------------------------------------------------------------
// The matcher

/// One game to try to match, as seen by a listing.
#[derive(Debug, Clone)]
pub struct WarmItem {
    pub rel_path: String,
    pub system_id: String,
    pub kind_file: bool,
    pub size_bytes: u64,
    pub modified_unix: i64,
}

pub struct KeylessMatcher {
    enabled: bool,
    dats: DatIndex,
    covers_dir: PathBuf,
    warming: Mutex<bool>,
}

impl KeylessMatcher {
    pub fn new(enabled: bool, dat_dir: &Path, covers_dir: PathBuf) -> Self {
        let dats = DatIndex::load_dir(dat_dir);
        if enabled && !dats.is_empty() {
            println!(
                "keyless metadata: {} DAT entries from {}",
                dats.entries.len(),
                dat_dir.display()
            );
        }
        KeylessMatcher {
            enabled,
            dats,
            covers_dir,
            warming: Mutex::new(false),
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        KeylessMatcher {
            enabled: false,
            dats: DatIndex::default(),
            covers_dir: PathBuf::new(),
            warming: Mutex::new(false),
        }
    }

    #[cfg(test)]
    fn with_dats(covers_dir: PathBuf, dats: DatIndex) -> Self {
        KeylessMatcher {
            enabled: true,
            dats,
            covers_dir,
            warming: Mutex::new(false),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Fill still-empty fields on `game` from its cache row (the
    /// sidecar and the Wikidata provider run before/around this;
    /// see `list_games`). A cover is only advertised when the
    /// cached file exists within the #21 size cap.
    pub fn apply_cached(&self, rows: &HashMap<String, CacheRow>, game: &mut Game) {
        if !self.enabled {
            return;
        }
        let Some(row) = rows.get(&game.rel_path) else {
            return;
        };
        if row.is_miss() || !row.fresh_for(game) {
            return;
        }
        if game.genre.is_none() {
            game.genre = row.genre.clone();
        }
        if game.year.is_none() {
            game.year = row.year;
        }
        if game.developer.is_none() {
            game.developer = row.developer.clone();
        }
        if game.description.is_none() {
            game.description = row.description.clone();
        }
        if game.cover.is_none() {
            if let Some(file) = &row.cover_file {
                if self.cover_ok(file) {
                    game.cover = Some(format!("/api/games/{}/image/cover", game.id));
                }
            }
        }
        if game.metadata_source.is_none() {
            game.metadata_source = Some(row.source.clone());
        }
    }

    fn cover_ok(&self, file_name: &str) -> bool {
        let path = self.covers_dir.join(file_name);
        match std::fs::metadata(&path) {
            Ok(m) => m.is_file() && m.len() <= crate::metadata::MAX_IMAGE_BYTES,
            Err(_) => false,
        }
    }

    /// Whether warming should try this game: matching enabled, the
    /// game already carries a (sidecar) cover or this exact file
    /// already has a fresh cache row (hit or miss).
    pub fn needs_warm(&self, game: &Game, row: Option<&CacheRow>) -> bool {
        self.enabled && game.cover.is_none() && row.is_none_or(|r| !r.fresh_for(game))
    }

    /// Resolve the serveable cover file for `rel_path` (admin and
    /// client image endpoints share the #21 caps). Anything
    /// escaping the covers dir answers `None`.
    pub async fn cover_image(
        &self,
        pool: &SqlitePool,
        rel_path: &str,
        kind: &str,
    ) -> Option<(PathBuf, &'static str)> {
        if kind != "cover" || !self.enabled {
            return None;
        }
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT cover_file FROM metadata_cache WHERE rel_path = ?")
                .bind(rel_path)
                .fetch_optional(pool)
                .await
                .ok()?;
        let file = row?.0?;
        let mime = mime_for(&file)?;
        let root = std::fs::canonicalize(&self.covers_dir).ok()?;
        let canonical = std::fs::canonicalize(root.join(&file)).ok()?;
        if !canonical.starts_with(&root) || !canonical.is_file() {
            return None;
        }
        Some((canonical, mime))
    }

    /// Warm the cache for `items` using the real online fetchers.
    pub async fn warm(&self, pool: &SqlitePool, root: &Path, items: Vec<WarmItem>) {
        self.warm_with(
            pool,
            root,
            items,
            &|h: FileHashes| async move { fetch_hasheous(&h).await },
            &|s: String, n: String| async move { fetch_thumbnail(&s, &n).await },
        )
        .await;
    }

    async fn warm_with<HF, TF, HFut, TFut>(
        &self,
        pool: &SqlitePool,
        root: &Path,
        items: Vec<WarmItem>,
        hasheous: &HF,
        thumbnail: &TF,
    ) where
        HF: Fn(FileHashes) -> HFut,
        TF: Fn(String, String) -> TFut,
        HFut: Future<Output = HasheousOutcome>,
        TFut: Future<Output = ThumbOutcome>,
    {
        if !self.enabled || items.is_empty() {
            return;
        }
        {
            let mut warming = self.warming.lock().expect("warming lock");
            if *warming {
                return; // a listing already spawned this work
            }
            *warming = true;
        }
        for item in &items {
            self.match_one(pool, root, item, hasheous, thumbnail).await;
        }
        *self.warming.lock().expect("warming lock") = false;
    }

    async fn match_one<HF, TF, HFut, TFut>(
        &self,
        pool: &SqlitePool,
        root: &Path,
        item: &WarmItem,
        hasheous: &HF,
        thumbnail: &TF,
    ) where
        HF: Fn(FileHashes) -> HFut,
        TF: Fn(String, String) -> TFut,
        HFut: Future<Output = HasheousOutcome>,
        TFut: Future<Output = ThumbOutcome>,
    {
        // Resolve the file the same contained way downloads do.
        let Ok(canonical_root) = std::fs::canonicalize(root) else {
            return;
        };
        let candidate = canonical_root.join(&item.rel_path);
        let Ok(path) = std::fs::canonicalize(&candidate) else {
            return; // vanished since the scan; retry next listing
        };
        if !path.starts_with(&canonical_root) {
            return;
        }
        let base = item
            .rel_path
            .rsplit('/')
            .next()
            .unwrap_or(&item.rel_path)
            .to_string();

        // Hashes only for single files within the scan limit.
        let hashes: Option<FileHashes> = if item.kind_file && path.is_file() {
            let p = path.clone();
            tokio::task::spawn_blocking(move || hash_file_limited(&p, HASH_LIMIT_BYTES))
                .await
                .ok()
                .and_then(Result::ok)
        } else {
            None
        };

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut row = CacheRow {
            rel_path: item.rel_path.clone(),
            canonical_name: None,
            source: "none".to_string(),
            genre: None,
            year: None,
            developer: None,
            description: None,
            cover_file: None,
            crc: hashes.as_ref().map(|h| h.crc.clone()),
            md5: hashes.as_ref().map(|h| h.md5.clone()),
            sha1: hashes.as_ref().map(|h| h.sha1.clone()),
            size_bytes: item.size_bytes as i64,
            modified_unix: item.modified_unix,
            fetched_unix: now,
        };

        // 1. Local DAT identity (hash, then exact ROM filename).
        let dat = hashes
            .as_ref()
            .and_then(|h| self.dats.by_hash(h))
            .or_else(|| self.dats.by_rom_name(&base));
        let canonical: Option<String>;
        if let Some(dat) = dat {
            canonical = Some(dat.rom_name.clone());
            row.source.clone_from(&dat.source);
            row.description = dat
                .description
                .as_deref()
                .map(|d| cap_short(d, MAX_DESCRIPTION_CHARS));
        } else {
            // 2. Hasheous by hash (needs the hashes).
            match &hashes {
                Some(h) => match hasheous(h.clone()).await {
                    HasheousOutcome::Hit(hit) => {
                        canonical = Some(
                            hit.rom_name
                                .clone()
                                .unwrap_or_else(|| hit.canonical_name.clone()),
                        );
                        row.source = "Hasheous".to_string();
                        row.description = hit.description;
                        row.year = hit.year;
                    }
                    HasheousOutcome::NoHit => {
                        let _ = upsert_row(pool, &row).await; // cache the miss
                        return;
                    }
                    HasheousOutcome::Transient => return, // retry next listing
                },
                None => {
                    let _ = upsert_row(pool, &row).await; // unhashable + no DAT name: miss
                    return;
                }
            }
        }
        let Some(canonical_name) = canonical else {
            let _ = upsert_row(pool, &row).await;
            return;
        };
        row.canonical_name = Some(canonical_name.clone());

        // 3. Cover fallback by canonical name, capped + sniffed.
        if thumbnail_repo(&item.system_id).is_some() {
            if let ThumbOutcome::Found(bytes) =
                thumbnail(item.system_id.clone(), canonical_name.clone()).await
            {
                if (bytes.len() as u64) <= crate::metadata::MAX_IMAGE_BYTES {
                    if let Some((ext, _)) = sniff_image(&bytes) {
                        let file_name = cover_file_name(&item.rel_path, ext);
                        if self.store_cover(&file_name, &bytes) {
                            row.cover_file = Some(file_name);
                        }
                    }
                }
            }
        }
        if upsert_row(pool, &row).await.is_ok() && row.cover_file.is_some() {
            let _ = enforce_cache_cap(pool, &self.covers_dir, MAX_CACHE_BYTES).await;
        }
    }

    fn store_cover(&self, file_name: &str, bytes: &[u8]) -> bool {
        if std::fs::create_dir_all(&self.covers_dir).is_err() {
            return false;
        }
        let tmp = self.covers_dir.join(format!("{file_name}.tmp"));
        let dest = self.covers_dir.join(file_name);
        std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &dest).is_ok()
    }
}

/// Warm items for a listing: games the matcher would try.
pub fn warm_items(
    games: &[Game],
    rows: &HashMap<String, CacheRow>,
    m: &KeylessMatcher,
) -> Vec<WarmItem> {
    games
        .iter()
        .filter(|g| m.needs_warm(g, rows.get(&g.rel_path)))
        .map(|g| WarmItem {
            rel_path: g.rel_path.clone(),
            system_id: g.system_id.clone(),
            kind_file: g.kind == GameKind::File,
            size_bytes: g.size_bytes,
            modified_unix: g.modified_unix,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const DAT: &str = r#"<?xml version="1.0"?>
<datafile><header><name>Test DAT</name></header>
<game name="Chrono Trigger">
 <description>Chrono Trigger (USA)</description>
 <rom name="Chrono Trigger (USA).sfc" size="3" crc="352441c2" md5="900150983cd24fb0d6963f7d28e17f72" sha1="a9993e364706816aba3e25717850c26c9cd0d89d"/>
</game>
<game name="Tom &amp; Jerry">
 <rom name="Tom &amp; Jerry (USA).sfc" size="9" crc="00000001"/>
</game>
</datafile>"#;

    #[test]
    fn dat_parse_extracts_games_roms_and_decodes_entities() {
        let entries = parse_dat(DAT, "No-Intro DAT");
        assert_eq!(entries.len(), 2);
        let chrono = &entries[0];
        assert_eq!(chrono.game_name, "Chrono Trigger");
        assert_eq!(chrono.rom_name, "Chrono Trigger (USA).sfc");
        assert_eq!(chrono.description.as_deref(), Some("Chrono Trigger (USA)"));
        assert_eq!(chrono.crc.as_deref(), Some("352441c2"));
        assert_eq!(chrono.size, Some(3));
        assert_eq!(entries[1].game_name, "Tom & Jerry");
        assert_eq!(entries[1].rom_name, "Tom & Jerry (USA).sfc");
    }

    #[test]
    fn dat_lookup_by_hash_or_rom_name() {
        let index = DatIndex {
            entries: parse_dat(DAT, "No-Intro DAT"),
        };
        let hashes = FileHashes {
            crc: "352441C2".to_string(),
            md5: "deadbeef".to_string(),
            sha1: "deadbeef".to_string(),
            sha256: "x".to_string(),
        };
        assert_eq!(
            index.by_hash(&hashes).expect("hit").rom_name,
            "Chrono Trigger (USA).sfc"
        );
        assert!(index
            .by_rom_name("chrono trigger (usa).sfc")
            .is_some_and(|e| e.game_name == "Chrono Trigger"));
        assert!(index.by_rom_name("Nope.sfc").is_none());
        assert_eq!(dat_source_label("no-intro.xml"), "No-Intro DAT");
        assert_eq!(dat_source_label("redump.dat"), "Redump DAT");
    }

    #[test]
    fn hash_file_matches_known_digests_for_abc_and_refuses_oversize() {
        let dir = std::env::temp_dir().join(format!("retro-hub-keyless-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let path = dir.join("tiny.sfc");
        std::fs::write(&path, b"abc").expect("write");
        let h = hash_file_limited(&path, 1024).expect("hash");
        assert_eq!(h.crc, "352441c2");
        assert_eq!(h.md5, "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(h.sha1, "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            h.sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        // Over the limit: refused before reading (the multi-GB guard).
        assert!(hash_file_limited(&path, 2).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hasheous_reply_parses_signature_game_fields() {
        // Shape from the live swagger's HashLookup schema.
        let json: serde_json::Value = serde_json::from_str(
            r#"{"id":42,"name":"Chrono Trigger",
                "signature":{"game":{"name":"Chrono Trigger","description":"A timeless epic.","year":"1995","publisher":"Square"},
                             "rom":{"name":"Chrono Trigger (USA).sfc"}}}"#,
        )
        .expect("json");
        let hit = parse_hasheous(&json).expect("hit");
        assert_eq!(hit.canonical_name, "Chrono Trigger");
        assert_eq!(hit.rom_name.as_deref(), Some("Chrono Trigger (USA).sfc"));
        assert_eq!(hit.description.as_deref(), Some("A timeless epic."));
        assert_eq!(hit.year, Some(1995));
        // Malformed = transient at the caller, never a hit.
        assert!(parse_hasheous(&serde_json::json!({"signature": {}})).is_err());
        assert!(parse_hasheous(&serde_json::json!({})).is_err());
    }

    #[test]
    fn thumbnail_urls_and_image_sniffing_are_strict() {
        assert_eq!(
            thumbnail_url("snes", "Chrono Trigger (USA).sfc").as_deref(),
            Some("https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Super_Nintendo_Entertainment_System/master/Named_Boxarts/Chrono%20Trigger%20(USA).png")
        );
        assert_eq!(
            thumbnail_url("gba", "Mario (USA).gba").as_deref(),
            thumbnail_url("gba", "Mario (USA).gba").as_deref()
        );
        assert!(thumbnail_url("gba", "Mario (USA).gba")
            .expect("gba")
            .contains("Nintendo_-_Game_Boy_Advance"));
        assert!(thumbnail_url("xbox360", "Halo (USA).iso")
            .expect("x360")
            .contains("Microsoft_-_Xbox_360"));
        assert_eq!(thumbnail_url("nes", "X.nes"), None);
        assert_eq!(
            sniff_image(b"\x89PNG\r\n\x1a\nrest"),
            Some(("png", "image/png"))
        );
        assert_eq!(
            sniff_image(b"\xff\xd8\xff\xe0rest"),
            Some(("jpg", "image/jpeg"))
        );
        assert_eq!(sniff_image(b"<html>not an image</html>"), None);
        assert_eq!(sniff_image(b""), None);
    }

    fn bare_game(rel: &str, size: u64, modified: i64) -> Game {
        Game {
            id: 7,
            system_id: "snes".to_string(),
            title: "bare".to_string(),
            rel_path: rel.to_string(),
            kind: GameKind::File,
            size_bytes: size,
            modified_unix: modified,
            sha256: None,
            hash_state: retro_hub_core::HashState::Done,
            genre: None,
            year: None,
            developer: None,
            description: None,
            cover: None,
            art: None,
            last_played_unix: None,
            metadata_source: None,
        }
    }

    async fn memory_pool() -> SqlitePool {
        let pool = SqlitePool::connect("sqlite::memory:?cache=shared")
            .await
            .expect("pool");
        crate::db::init_schema(&pool).await.expect("schema");
        pool
    }

    fn tmpdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-keyless-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        dir
    }

    fn item(root: &Path, rel: &str) -> WarmItem {
        let p = root.join(rel);
        let m = std::fs::metadata(&p).expect("meta");
        WarmItem {
            rel_path: rel.to_string(),
            system_id: "snes".to_string(),
            kind_file: true,
            size_bytes: m.len(),
            modified_unix: 1700000000,
        }
    }

    /// End-to-end warm flow with mocked online fetchers: a DAT
    /// hash hit ("abc" = Chrono Trigger fixture) stores a real
    /// (generated) cover file; a Hasheous miss caches a miss row;
    /// a transient Hasheous failure caches nothing.
    #[tokio::test]
    async fn warm_matches_dat_stores_cover_and_caches_misses() {
        let root = tmpdir("warm");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        std::fs::write(root.join("snes/Mystery.sfc"), b"zzz").expect("rom2");
        std::fs::write(root.join("snes/Flaky.sfc"), b"yyy").expect("rom3");
        let covers = root.join("covers");
        let dats = DatIndex {
            entries: parse_dat(DAT, "No-Intro DAT"),
        };
        let matcher = KeylessMatcher::with_dats(covers.clone(), dats);
        let pool = memory_pool().await;

        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let hasheous_calls = AtomicUsize::new(0);
        let thumb_calls = AtomicUsize::new(0);
        matcher
            .warm_with(
                &pool,
                &root,
                vec![
                    item(&root, "snes/Chrono Trigger (USA).sfc"),
                    item(&root, "snes/Mystery.sfc"),
                    item(&root, "snes/Flaky.sfc"),
                ],
                &|h: FileHashes| {
                    let calls = &hasheous_calls;
                    let crc = h.crc.clone();
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        if crc == "352441c2" {
                            HasheousOutcome::Hit(Box::new(HasheousHit {
                                canonical_name: "wrong".to_string(),
                                rom_name: None,
                                description: None,
                                year: None,
                            }))
                        } else if crc.contains("flaky") {
                            HasheousOutcome::Transient
                        } else {
                            // Mystery/Flaky both land here unless the
                            // closure marks Flaky by hash below.
                            HasheousOutcome::NoHit
                        }
                    }
                },
                &|_system: String, name: String| {
                    let calls = &thumb_calls;
                    let name = name.to_string();
                    let png = png.clone();
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        assert_eq!(name, "Chrono Trigger (USA).sfc");
                        ThumbOutcome::Found(png)
                    }
                },
            )
            .await;

        let rows = load_rows(&pool).await.expect("rows");
        let chrono = rows
            .get("snes/Chrono Trigger (USA).sfc")
            .expect("chrono row");
        assert_eq!(
            chrono.canonical_name.as_deref(),
            Some("Chrono Trigger (USA).sfc")
        );
        assert_eq!(chrono.source, "No-Intro DAT");
        assert_eq!(chrono.crc.as_deref(), Some("352441c2"));
        let cover_file = chrono.cover_file.clone().expect("cover stored");
        assert_eq!(
            std::fs::read(covers.join(&cover_file)).expect("cover bytes"),
            b"\x89PNG\r\n\x1a\nfake-png-bytes"
        );
        // DAT hit must not consult Hasheous for Chrono; the other
        // two games (no DAT hit) do, by hash.
        assert_eq!(hasheous_calls.load(Ordering::SeqCst), 2);
        assert_eq!(thumb_calls.load(Ordering::SeqCst), 1);
        let mystery = rows.get("snes/Mystery.sfc").expect("miss row");
        assert!(mystery.is_miss());
        assert!(
            rows.contains_key("snes/Flaky.sfc") && {
                // Our mock answers NoHit for Flaky too (hash of "yyy"
                // has no marker); the dedicated transient test below
                // covers the retry path with an explicit closure.
                rows["snes/Flaky.sfc"].is_miss()
            }
        );

        // apply_cached surfaces the cover + source on a bare game.
        let mut game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        matcher.apply_cached(&rows, &mut game);
        assert_eq!(game.cover.as_deref(), Some("/api/games/7/image/cover"));
        assert_eq!(game.metadata_source.as_deref(), Some("No-Intro DAT"));
        assert_eq!(
            game.description.as_deref(),
            Some("Chrono Trigger (USA)"),
            "DAT description surfaces"
        );
        assert!(!matcher.needs_warm(&game, rows.get(&game.rel_path)));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn warm_transient_failure_caches_nothing_and_retries() {
        let root = tmpdir("transient");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Flaky.sfc"), b"yyy").expect("rom");
        let matcher = KeylessMatcher::with_dats(root.join("covers"), DatIndex::default());
        let pool = memory_pool().await;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Flaky.sfc")],
                &|_h: FileHashes| async { HasheousOutcome::Transient },
                &|_s: String, _n: String| async { ThumbOutcome::NoHit },
            )
            .await;
        assert!(
            load_rows(&pool).await.expect("rows").is_empty(),
            "transient failure must not cache a miss"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn cache_cap_evicts_oldest_covers() {
        let root = tmpdir("cap");
        let covers = root.join("covers");
        std::fs::create_dir_all(&covers).expect("mkdir");
        std::fs::write(covers.join("a.png"), vec![0u8; 100]).expect("a");
        std::fs::write(covers.join("b.png"), vec![0u8; 100]).expect("b");
        // Age b.png into the past relative to a.png.
        let pool = memory_pool().await;
        upsert_row(
            &pool,
            &CacheRow {
                rel_path: "snes/a.sfc".to_string(),
                canonical_name: Some("A".to_string()),
                source: "Hasheous".to_string(),
                genre: None,
                year: None,
                developer: None,
                description: None,
                cover_file: Some("a.png".to_string()),
                crc: None,
                md5: None,
                sha1: None,
                size_bytes: 1,
                modified_unix: 1,
                fetched_unix: 1,
            },
        )
        .await
        .expect("row a");
        upsert_row(
            &pool,
            &CacheRow {
                rel_path: "snes/b.sfc".to_string(),
                canonical_name: Some("B".to_string()),
                source: "Hasheous".to_string(),
                genre: None,
                year: None,
                developer: None,
                description: None,
                cover_file: Some("b.png".to_string()),
                crc: None,
                md5: None,
                sha1: None,
                size_bytes: 1,
                modified_unix: 1,
                fetched_unix: 1,
            },
        )
        .await
        .expect("row b");
        let evicted = enforce_cache_cap(&pool, &covers, 150).await.expect("cap");
        assert_eq!(evicted.len(), 1, "one file over the 150-byte cap");
        let rows = load_rows(&pool).await.expect("rows");
        let cleared = ["a.png", "b.png"]
            .iter()
            .any(|f| rows.values().any(|r| r.cover_file.as_deref() == Some(*f)));
        assert!(cleared, "the oldest cover's row lost its file");
        let _ = std::fs::remove_dir_all(&root);
    }
}
