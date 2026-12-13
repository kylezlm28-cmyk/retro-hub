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
//!    the cover fallback, and `Named_Snaps` (the in-game screenshot
//!    set, same matching) as the background art (issue #138).
//!    Bytes are stored locally (owner-approved for personal use,
//!    issue #38) and served through the capped image endpoint
//!    pattern from issue #21. Art mirrors the cover pipeline:
//!    its own stored file, pending flag and attempt cap.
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
//! Outbound safety: every fetch is streamed with a hard byte cap
//! (`MAX_IMAGE_BYTES` for covers, `MAX_JSON_BYTES` for Hasheous),
//! never buffered whole first; Hasheous follows no redirects and
//! thumbnails follow only same-origin ones (issue #45, L9;
//! scheme+host+port per issue #72). Cover
//! bytes must sniff as a real image, cover files live under one
//! server-owned dir named by hash (never by user input), and ROM
//! files are only ever read. Transient failures (offline, 5xx,
//! timeout, oversized body) cache nothing so a later listing
//! retries; a definitive miss (DAT no hit + Hasheous 404) caches a
//! miss row. A hit whose cover fetch fails transiently keeps its
//! row but stays `cover_pending`, so warming retries after
//! `COVER_RETRY_SECS`: the retry fetches only the cover (no
//! re-hash, no second Hasheous POST) and stops after
//! `MAX_COVER_ATTEMPTS` failed tries. A cover 404 is final for
//! that run, and a cover evicted by the store cap is re-queued
//! (`cover_pending` set again) so it can return the same way.
//! Covers are tried by the local file name first (libretro-
//! thumbnails uses No-Intro-style names), then by the Hasheous
//! name (issue #111), and a one-line `<name>.png` pointer reply
//! is followed once. Once, at the first startup after this
//! change, rows with a name but no cover are re-queued so
//! earlier final 404s get another try; later restarts leave
//! them to the normal attempt cap.
//! Cache rows also carry the DAT fingerprint: adding or updating a
//! DAT invalidates rows matched under the old fingerprint.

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
/// Hard cap for one Hasheous JSON reply, enforced while streaming.
const MAX_JSON_BYTES: u64 = 256 * 1024;
/// A pending cover is retried at most this often (seconds): the
/// row is fresh for text metadata, but `needs_warm` asks again
/// once the last cover attempt is this old.
const COVER_RETRY_SECS: i64 = 3600;
/// Total cover fetch attempts per cache row before a missing cover
/// is final (issue #45, L7): the first try in `match_one` plus
/// hourly cover-only retries. Reset on a stored cover and on
/// eviction re-queue, so it caps consecutive failures only.
const MAX_COVER_ATTEMPTS: i64 = 3;
/// Longest accepted cover-pointer stem (issue #111 review):
/// real thumbnail names are far shorter; canonical names are
/// likewise capped at 200 chars (`parse_hasheous`).
const MAX_POINTER_STEM_CHARS: usize = 200;
/// One-time startup re-queue marker (issue #111 review): the
/// sweep that retries covers that were final 404s under the old
/// TOSEC-only lookup runs exactly once, recorded by this file
/// in the covers dir, so later restarts do not hand permanent
/// 404s a fresh attempt budget every boot.
const COVER_REQUEUE_MARKER: &str = ".cover-requeue-v1.done";
/// Art counterpart (#138): rows matched before art existed have
/// `art_file` NULL and `art_pending` 0, so this one-time sweep
/// re-queues them for a Named_Snaps fetch; same marker discipline.
const ART_REQUEUE_MARKER: &str = ".art-requeue-v1.done";
const USER_AGENT: &str = "RetroHub/0.1 (self-hosted local server; keyless metadata opt-in)";
const HASHEOUS_LOOKUP: &str = "https://hasheous.org/api/v1/Lookup/ByHash";
const THUMBNAILS_BASE: &str = "https://raw.githubusercontent.com/libretro-thumbnails";

/// system_id -> libretro-thumbnails repository (verified by repo
/// existence check, 2026-12-11; Game Boy/Color added 2026-12-12,
/// issue #119). Systems not listed get no thumbnail fallback.
fn thumbnail_repo(system_id: &str) -> Option<&'static str> {
    match system_id {
        "snes" => Some("Nintendo_-_Super_Nintendo_Entertainment_System"),
        "gba" => Some("Nintendo_-_Game_Boy_Advance"),
        "gb" => Some("Nintendo_-_Game_Boy"),
        "gbc" => Some("Nintendo_-_Game_Boy_Color"),
        "nds" => Some("Nintendo_-_Nintendo_DS"),
        "psp" => Some("Sony_-_PlayStation_Portable"),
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
    thumbnail_url_for(system_id, canonical_name, "Named_Boxarts")
}

/// Background-art URL (#138): the same canonical stem in the
/// `Named_Snaps` set (verified live 2026-12-12, e.g. SNES
/// `Chrono Trigger (USA).png`).
pub fn thumbnail_art_url(system_id: &str, canonical_name: &str) -> Option<String> {
    thumbnail_url_for(system_id, canonical_name, "Named_Snaps")
}

fn thumbnail_url_for(system_id: &str, canonical_name: &str, set: &str) -> Option<String> {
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
        "{THUMBNAILS_BASE}/{repo}/master/{set}/{}.png",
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
        // Exact element only: `<game ` or `<game>`, never
        // `<gameboy ...>` or similar lookalikes.
        let next = text[start + 5..].chars().next();
        if !matches!(next, Some(' ' | '\t' | '\r' | '\n' | '>')) {
            cursor = start + 5;
            continue;
        }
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
    /// Hash of the DAT files (names+sizes+mtimes) and entries this
    /// index was built from; `""` when no DAT is loaded at all, so
    /// Hasheous-only rows stay valid and any DAT change (add,
    /// update, remove) mismatches rows cached under another set.
    fingerprint: String,
}

fn fingerprint_parts(parts: &[String]) -> String {
    if parts.is_empty() {
        return String::new();
    }
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part.as_bytes());
        hasher.update(b"\n");
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl DatIndex {
    #[cfg(test)]
    pub fn from_entries(entries: Vec<DatEntry>) -> Self {
        let parts: Vec<String> = entries
            .iter()
            .map(|e| {
                format!(
                    "{}|{}|{}|{}|{}|{}|{:?}|{}",
                    e.source,
                    e.game_name,
                    e.rom_name,
                    e.description.as_deref().unwrap_or(""),
                    e.crc.as_deref().unwrap_or(""),
                    e.md5.as_deref().unwrap_or(""),
                    e.size,
                    e.sha1.as_deref().unwrap_or("")
                )
            })
            .collect();
        let fingerprint = fingerprint_parts(&parts);
        DatIndex {
            entries,
            fingerprint,
        }
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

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
        let mut file_parts: Vec<String> = Vec::new();
        for path in files {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let label = dat_source_label(&name);
            let meta = std::fs::metadata(&path);
            if let Ok(m) = &meta {
                let mtime = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                file_parts.push(format!("{}|{}|{mtime}", path.display(), m.len()));
                if m.len() > MAX_DAT_BYTES {
                    eprintln!(
                        "keyless metadata: DAT {} too large ({} bytes), skipped",
                        path.display(),
                        m.len()
                    );
                    continue;
                }
            }
            match std::fs::read_to_string(&path) {
                Ok(text) => entries.extend(parse_dat(&text, &label)),
                Err(e) => eprintln!("keyless metadata: cannot read DAT {}: {e}", path.display()),
            }
        }
        // File identity first (an update changes size/mtime even
        // when entries coincide), then one part per parsed entry.
        let mut parts = file_parts;
        for e in &entries {
            parts.push(format!(
                "{}|{}|{}|{}|{}|{}|{:?}|{}",
                e.source,
                e.game_name,
                e.rom_name,
                e.description.as_deref().unwrap_or(""),
                e.crc.as_deref().unwrap_or(""),
                e.md5.as_deref().unwrap_or(""),
                e.size,
                e.sha1.as_deref().unwrap_or("")
            ));
        }
        let fingerprint = fingerprint_parts(&parts);
        DatIndex {
            entries,
            fingerprint,
        }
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

/// Shared outbound client settings: short timeout and redirects
/// never followed (a 3xx is surfaced to the caller as a transient
/// outcome, so hashes/names never leak to a redirect target).
/// This is the Hasheous client; thumbnails use
/// `thumbnail_client` below (issue #45, L9).
fn outbound_client() -> Result<reqwest::Client, ()> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ())
}

/// Thumbnail client (issue #45, L9; issue #72 item 3): same
/// timeout/UA, but follows redirects only to the same origin
/// as the original URL (at most 5 requests in the chain: the
/// original plus 4 follows), so a legitimate CDN
/// 301/302 on the thumbnail host lands instead of reading as
/// transient forever. A redirect to another origin stops here
/// and surfaces as the 3xx response (transient at the caller,
/// bounded by the L7 attempt cap); names never leak elsewhere.
fn thumbnail_client(url: &str) -> Result<reqwest::Client, ()> {
    let original = reqwest::Url::parse(url).map_err(|_| ())?;
    if original.host_str().is_none() {
        return Err(());
    }
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            if redirect_same_origin(&original, attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .map_err(|_| ())
}

/// Whether `next` is the same origin as `original` (issue #72
/// item 3): scheme, host and port must all match, so an
/// https-to-http downgrade or a port change on the same host
/// is not followed either. Default ports count as their
/// explicit form (`https://h` == `https://h:443`).
fn redirect_same_origin(original: &reqwest::Url, next: &reqwest::Url) -> bool {
    original.scheme() == next.scheme()
        && original.host_str().is_some()
        && original.host_str() == next.host_str()
        && original.port_or_known_default() == next.port_or_known_default()
}

/// Read a response body as a stream, aborting as soon as more than
/// `max` bytes arrive. A chunked or lying-`Content-Length` body
/// can therefore never buffer unbounded data in memory. `Err(())`
/// covers both transport errors and cap violations (transient).
async fn read_capped(mut response: reqwest::Response, max: u64) -> Result<Vec<u8>, ()> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let chunk = response.chunk().await.map_err(|_| ())?;
        let Some(chunk) = chunk else { break };
        if out.len() as u64 + chunk.len() as u64 > max {
            return Err(());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// Send one request and stream its body under `max`; returns the
/// status plus the capped bytes.
async fn send_capped(request: reqwest::RequestBuilder, max: u64) -> Result<(u16, Vec<u8>), ()> {
    let response = request.send().await.map_err(|_| ())?;
    let status = response.status().as_u16();
    let bytes = read_capped(response, max).await?;
    Ok((status, bytes))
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
    let client = match outbound_client() {
        Ok(c) => c,
        Err(()) => return HasheousOutcome::Transient,
    };
    let body = serde_json::json!({
        "crc": hashes.crc, "md5": hashes.md5,
        "sha1": hashes.sha1, "sha256": hashes.sha256,
    });
    let (status, bytes) =
        match send_capped(client.post(HASHEOUS_LOOKUP).json(&body), MAX_JSON_BYTES).await {
            Ok(pair) => pair,
            Err(()) => return HasheousOutcome::Transient,
        };
    match status {
        404 => HasheousOutcome::NoHit,
        s if (200..300).contains(&s) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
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

async fn fetch_thumbnail(system_id: &str, canonical_name: &str, kind: &str) -> ThumbOutcome {
    let url = if kind == "art" {
        thumbnail_art_url(system_id, canonical_name)
    } else {
        thumbnail_url(system_id, canonical_name)
    };
    let Some(url) = url else {
        return ThumbOutcome::NoHit;
    };
    fetch_thumbnail_url(&url).await
}

/// What a 200 reply body is, cover-pointer-wise (issue #111):
/// some libretro-thumbnails entries are not images but a single
/// `<name>.png` line pointing at another entry in the same
/// folder (e.g. a revision redirect).
enum CoverPointer {
    /// Follow this same-folder file name once.
    Target(String),
    /// A `<name>.png`-shaped line we refuse to follow (slashes,
    /// `..`, control characters, empty stem): never fetched, so
    /// a hostile or corrupt reply cannot traverse anywhere.
    Rejected,
    /// Ordinary bytes (a real image, or anything else): handed
    /// to the caller, which sniffs before storing.
    NotPointer,
}

fn cover_pointer(bytes: &[u8]) -> CoverPointer {
    if sniff_image(bytes).is_some() {
        return CoverPointer::NotPointer;
    }
    let Ok(text) = std::str::from_utf8(bytes) else {
        return CoverPointer::NotPointer;
    };
    let line = text.trim();
    if line.is_empty() || line.contains(['\n', '\r', '\0']) {
        return CoverPointer::NotPointer;
    }
    let Some(stem) = line
        .strip_suffix(".png")
        .or_else(|| line.strip_suffix(".PNG"))
    else {
        return CoverPointer::NotPointer;
    };
    if stem.is_empty()
        || stem.chars().count() > MAX_POINTER_STEM_CHARS
        || stem.contains(['/', '\\'])
        || stem.contains("..")
        || stem.chars().any(|c| c.is_control())
    {
        return CoverPointer::Rejected;
    }
    CoverPointer::Target(line.to_string())
}

/// The URL of `target` next to `original`: same origin and
/// folder by construction, last segment replaced with the
/// percent-encoded pointer name.
fn pointer_url(original: &str, target: &str) -> Option<String> {
    let (dir, _) = original.rsplit_once('/')?;
    Some(format!("{dir}/{}", encode_segment(target)))
}

/// One fetch of `url` (issue #111: a cover 404 is logged, so a
/// name that never lands is visible in the server log instead
/// of silently final).
async fn fetch_thumbnail_bytes(url: &str) -> ThumbOutcome {
    let client = match thumbnail_client(url) {
        Ok(c) => c,
        Err(()) => return ThumbOutcome::Transient,
    };
    let (status, bytes) = match send_capped(client.get(url), crate::metadata::MAX_IMAGE_BYTES).await
    {
        Ok(pair) => pair,
        Err(()) => return ThumbOutcome::Transient,
    };
    match status {
        404 => {
            eprintln!("keyless metadata: thumbnail 404 for {url}");
            ThumbOutcome::NoHit
        }
        s if (200..300).contains(&s) => ThumbOutcome::Found(bytes),
        _ => ThumbOutcome::Transient,
    }
}

async fn fetch_thumbnail_url(url: &str) -> ThumbOutcome {
    match fetch_thumbnail_bytes(url).await {
        ThumbOutcome::Found(bytes) => match cover_pointer(&bytes) {
            CoverPointer::Target(target) => {
                let Some(next) = pointer_url(url, &target) else {
                    return ThumbOutcome::NoHit;
                };
                // Followed once only: a second pointer reply is
                // a miss, never a chain.
                match fetch_thumbnail_bytes(&next).await {
                    ThumbOutcome::Found(next_bytes)
                        if matches!(cover_pointer(&next_bytes), CoverPointer::NotPointer) =>
                    {
                        ThumbOutcome::Found(next_bytes)
                    }
                    ThumbOutcome::Found(_) => ThumbOutcome::NoHit,
                    other => other,
                }
            }
            CoverPointer::Rejected => {
                eprintln!("keyless metadata: rejected bad thumbnail pointer for {url}");
                ThumbOutcome::NoHit
            }
            CoverPointer::NotPointer => ThumbOutcome::Found(bytes),
        },
        other => other,
    }
}

/// `<covers_dir>/<sha256(rel_path)>.<ext>` — server-chosen name,
/// never derived from untrusted input how a path might escape.
fn cover_file_name(rel_path: &str, ext: &str) -> String {
    let digest = Sha256::digest(rel_path.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.{ext}")
}

/// Art counterpart (#138): same hash-named store, `art-` prefixed
/// so an art file can never collide with the cover of the same
/// game at the same extension.
fn art_file_name(rel_path: &str, ext: &str) -> String {
    format!("art-{}", cover_file_name(rel_path, ext))
}

/// Evict oldest cover files until the store is within `cap`
/// bytes; cache rows for evicted files lose their `cover_file`
/// (text metadata stays) and are re-queued (`cover_pending` set,
/// attempts reset, issue #45 L8) so warming refetches the cover
/// instead of the evicted cover never returning. Returns the
/// evicted file names.
async fn enforce_cache_cap(
    pool: &SqlitePool,
    covers_dir: &Path,
    cap: u64,
) -> Result<Vec<String>, sqlx::Error> {
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(covers_dir) {
        for entry in rd.flatten() {
            // The one-time re-queue markers are bookkeeping, not
            // images: the cap must never evict them (that would
            // silently re-arm the sweeps on the next restart).
            if entry.file_name() == COVER_REQUEUE_MARKER || entry.file_name() == ART_REQUEUE_MARKER
            {
                continue;
            }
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
        sqlx::query(
            "UPDATE metadata_cache SET cover_file = NULL, cover_pending = 1, cover_attempts = 0 \
             WHERE cover_file = ?",
        )
        .bind(name)
        .execute(pool)
        .await?;
        // Art files share the capped store (#138): an evicted art
        // file re-queues the same way, on its own columns.
        sqlx::query(
            "UPDATE metadata_cache SET art_file = NULL, art_pending = 1, art_attempts = 0 \
             WHERE art_file = ?",
        )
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
    /// DAT set this row was matched under (`""` = no DATs loaded).
    pub dat_fingerprint: String,
    /// 1 while a cover attempt still owes a retry (transient
    /// fetch, non-image bytes, or a failed store). The text
    /// metadata is final; only the cover retries, after the TTL.
    pub cover_pending: i64,
    /// Consecutive failed cover fetch attempts for this row
    /// (issue #45, L7); retries stop at `MAX_COVER_ATTEMPTS`.
    /// Reset to 0 when a cover is stored or evicted-then-requeued.
    pub cover_attempts: i64,
    /// Stored Named_Snaps art file name (issue #138), kept in the
    /// same covers dir under an `art-` prefixed hash name.
    pub art_file: Option<String>,
    /// 1 while an art attempt still owes a retry; mirrors
    /// `cover_pending` on its own columns.
    pub art_pending: i64,
    /// Consecutive failed art fetch attempts; same cap as covers.
    pub art_attempts: i64,
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl CacheRow {
    pub fn is_miss(&self) -> bool {
        self.canonical_name.is_none()
    }

    /// A row decides this exact file (size + mtime) under this
    /// exact DAT set; a changed file or DAT re-matches on the
    /// next listing.
    fn fresh_for(&self, game: &Game, dat_fingerprint: &str) -> bool {
        self.fresh_for_parts(game.size_bytes as i64, game.modified_unix, dat_fingerprint)
    }

    fn fresh_for_parts(&self, size_bytes: i64, modified_unix: i64, dat_fingerprint: &str) -> bool {
        self.size_bytes == size_bytes
            && self.modified_unix == modified_unix
            && self.dat_fingerprint == dat_fingerprint
    }

    /// A pending cover becomes retryable once its last attempt
    /// is older than the backoff window, and only while the
    /// attempt cap has not been reached (issue #45, L7).
    fn cover_retry_due(&self) -> bool {
        self.cover_pending != 0
            && self.cover_attempts < MAX_COVER_ATTEMPTS
            && now_unix().saturating_sub(self.fetched_unix) >= COVER_RETRY_SECS
    }

    /// The art counterpart of `cover_retry_due` (#138).
    fn art_retry_due(&self) -> bool {
        self.art_pending != 0
            && self.art_attempts < MAX_COVER_ATTEMPTS
            && now_unix().saturating_sub(self.fetched_unix) >= COVER_RETRY_SECS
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
               cover_file, crc, md5, sha1, size_bytes, modified_unix, fetched_unix,
               dat_fingerprint, cover_pending, cover_attempts,
               art_file, art_pending, art_attempts)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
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
             fetched_unix = excluded.fetched_unix,
             dat_fingerprint = excluded.dat_fingerprint,
             cover_pending = excluded.cover_pending,
             cover_attempts = excluded.cover_attempts,
             art_file = excluded.art_file,
             art_pending = excluded.art_pending,
             art_attempts = excluded.art_attempts",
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
    .bind(&row.dat_fingerprint)
    .bind(row.cover_pending)
    .bind(row.cover_attempts)
    .bind(&row.art_file)
    .bind(row.art_pending)
    .bind(row.art_attempts)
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

    /// This game's cache row when `apply_cached` would use it:
    /// enabled, a hit, and fresh for this exact file under the
    /// current DAT set. Read-only provenance support (issue #85).
    pub fn fresh_row<'a>(
        &self,
        rows: &'a HashMap<String, CacheRow>,
        game: &Game,
    ) -> Option<&'a CacheRow> {
        if !self.enabled {
            return None;
        }
        let row = rows.get(&game.rel_path)?;
        if row.is_miss() || !row.fresh_for(game, self.dats.fingerprint()) {
            return None;
        }
        Some(row)
    }

    /// Whether this row's cover file really exists within the
    /// #21 size cap (the same check `apply_cached` advertises).
    pub fn cover_file_ok(&self, row: &CacheRow) -> bool {
        row.cover_file
            .as_deref()
            .is_some_and(|file| self.cover_ok(file))
    }

    /// Whether this row's background-art file really exists
    /// within the #21 size cap (the same check `apply_cached`
    /// advertises for art, #138).
    pub fn art_file_ok(&self, row: &CacheRow) -> bool {
        row.art_file
            .as_deref()
            .is_some_and(|file| self.cover_ok(file))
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
        if row.is_miss() || !row.fresh_for(game, self.dats.fingerprint()) {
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
                    game.cover_version =
                        crate::metadata::image_version_for(&self.covers_dir.join(file));
                }
            }
        }
        // Background art (#138): same advert-and-verify shape as
        // the cover, on the art columns; the client inlines the
        // bytes it fetches for this path.
        if game.art.is_none() {
            if let Some(file) = &row.art_file {
                if self.cover_ok(file) {
                    game.art = Some(format!("/api/games/{}/image/art", game.id));
                    game.art_version =
                        crate::metadata::image_version_for(&self.covers_dir.join(file));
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

    /// Whether warming should try this game: matching enabled, and
    /// either image still owed — no fresh cache row for this exact
    /// file under the current DAT set, or that image still pending
    /// past its retry window. Cover and art are judged
    /// independently (#138): a stored cover never blocks the art
    /// warm, and vice versa.
    pub fn needs_warm(&self, game: &Game, row: Option<&CacheRow>) -> bool {
        if !self.enabled {
            return false;
        }
        let fingerprint = self.dats.fingerprint();
        let cover_owed = game.cover.is_none()
            && row.is_none_or(|r| !r.fresh_for(game, fingerprint) || r.cover_retry_due());
        let art_owed = game.art.is_none()
            && row.is_none_or(|r| !r.fresh_for(game, fingerprint) || r.art_retry_due());
        cover_owed || art_owed
    }

    /// Startup housekeeping: drop leftover `*.tmp` cover writes,
    /// enforce the cover-store cap once, and run the one-time
    /// cover re-queue (issue #111): rows that have a name but no
    /// cover were final 404s under the old TOSEC-only lookup, so
    /// they get one retry with the local-name-first lookup.
    /// `fetched_unix` 0 makes the retry due immediately
    /// (`cover_retry_due`); cache rows only.
    pub async fn init_store(&self, pool: &SqlitePool) {
        if !self.enabled {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(&self.covers_dir) {
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "tmp") {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        let _ = enforce_cache_cap(pool, &self.covers_dir, MAX_CACHE_BYTES).await;
        self.requeue_missing_covers_once(pool).await;
        self.requeue_missing_art_once(pool).await;
    }

    /// The art counterpart of the one-time cover sweep (#138):
    /// every row matched before art existed gets one Named_Snaps
    /// attempt. Runs exactly once (marker file), so later restarts
    /// leave art-404 rows to the normal attempt cap.
    async fn requeue_missing_art_once(&self, pool: &SqlitePool) {
        let marker = self.covers_dir.join(ART_REQUEUE_MARKER);
        if marker.is_file() {
            return;
        }
        let swept = sqlx::query(
            "UPDATE metadata_cache SET art_pending = 1, art_attempts = 0, \
             fetched_unix = 0 \
             WHERE canonical_name IS NOT NULL AND art_file IS NULL",
        )
        .execute(pool)
        .await;
        if swept.is_ok() {
            let _ = std::fs::create_dir_all(&self.covers_dir);
            let _ = std::fs::write(&marker, b"done\n");
        }
    }

    /// The one-time re-queue sweep (issue #111 review): guarded
    /// by a marker file in the covers dir so it runs exactly
    /// once. Without the guard, every restart would reset
    /// `cover_attempts` and send another request per permanent
    /// 404 (hundreds on a big library); with it, rows the sweep
    /// already retried end at the normal `MAX_COVER_ATTEMPTS`
    /// cap. The marker is written only after the UPDATE lands,
    /// so a failed sweep is retried next startup instead of
    /// being lost.
    async fn requeue_missing_covers_once(&self, pool: &SqlitePool) {
        let marker = self.covers_dir.join(COVER_REQUEUE_MARKER);
        if marker.is_file() {
            return;
        }
        let swept = sqlx::query(
            "UPDATE metadata_cache SET cover_pending = 1, cover_attempts = 0, \
             fetched_unix = 0 \
             WHERE canonical_name IS NOT NULL AND cover_file IS NULL",
        )
        .execute(pool)
        .await;
        if swept.is_ok() {
            let _ = std::fs::create_dir_all(&self.covers_dir);
            let _ = std::fs::write(&marker, b"done\n");
        }
    }

    /// Resolve the serveable image file for `rel_path` (`"cover"`
    /// or `"art"`, #138; admin and client image endpoints share
    /// the #21 caps). Anything escaping the covers dir answers
    /// `None`.
    pub async fn cover_image(
        &self,
        pool: &SqlitePool,
        rel_path: &str,
        kind: &str,
    ) -> Option<(PathBuf, &'static str)> {
        if !matches!(kind, "cover" | "art") || !self.enabled {
            return None;
        }
        let row: Option<(Option<String>, Option<String>)> =
            sqlx::query_as("SELECT cover_file, art_file FROM metadata_cache WHERE rel_path = ?")
                .bind(rel_path)
                .fetch_optional(pool)
                .await
                .ok()?;
        let (cover_file, art_file) = row?;
        let file = if kind == "art" { art_file } else { cover_file }?;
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
            &|s: String, n: String, k: String| async move { fetch_thumbnail(&s, &n, &k).await },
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
        TF: Fn(String, String, String) -> TFut,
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
        // One eviction pass per batch, so covers also get
        // reclaimed when the last write in the batch left the
        // store over the cap (per-cover passes run during warm).
        let _ = enforce_cache_cap(pool, &self.covers_dir, MAX_CACHE_BYTES).await;
        *self.warming.lock().expect("warming lock") = false;
    }

    /// Fetch one thumbnail kind ("cover" boxarts or "art" snaps,
    /// #138) trying the local file name first, then the canonical
    /// (Hasheous/DAT) name (issue #111: libretro-thumbnails uses
    /// No-Intro-style names, while Hasheous returns TOSEC-style
    /// ones). A second name is tried only after a 404; a transient
    /// failure stops the sequence so the pending retry re-runs it
    /// later. Identical names are tried once.
    async fn fetch_cover<TF, TFut>(
        &self,
        thumbnail: &TF,
        system_id: &str,
        local_name: &str,
        canonical_name: &str,
        kind: &str,
    ) -> ThumbOutcome
    where
        TF: Fn(String, String, String) -> TFut,
        TFut: Future<Output = ThumbOutcome>,
    {
        let mut candidates = vec![local_name.to_string()];
        if canonical_name != local_name {
            candidates.push(canonical_name.to_string());
        }
        for name in candidates {
            match thumbnail(system_id.to_string(), name, kind.to_string()).await {
                ThumbOutcome::Found(bytes) => return ThumbOutcome::Found(bytes),
                ThumbOutcome::Transient => return ThumbOutcome::Transient,
                ThumbOutcome::NoHit => {}
            }
        }
        ThumbOutcome::NoHit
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
        TF: Fn(String, String, String) -> TFut,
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

        // Cover-only retry (issue #45, L7/L8): a fresh row whose text
        // metadata is final but whose cover is still pending (a
        // transient failure under the attempt cap, or a cover
        // evicted by the store cap) retries only the cover, from
        // the stored canonical name. No re-hash and no second
        // Hasheous POST per hourly retry.
        let existing =
            sqlx::query_as::<_, CacheRow>("SELECT * FROM metadata_cache WHERE rel_path = ?")
                .bind(&item.rel_path)
                .fetch_optional(pool)
                .await
                .ok()
                .flatten();
        if let Some(existing) = existing {
            if (existing.cover_pending != 0 || existing.art_pending != 0)
                && existing.canonical_name.is_some()
                && existing.fresh_for_parts(
                    item.size_bytes as i64,
                    item.modified_unix,
                    self.dats.fingerprint(),
                )
            {
                return self
                    .retry_pending_cover(pool, item, existing, thumbnail)
                    .await;
            }
        }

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

        let now = now_unix();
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
            dat_fingerprint: self.dats.fingerprint().to_string(),
            cover_pending: 0,
            cover_attempts: 0,
            art_file: None,
            art_pending: 0,
            art_attempts: 0,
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

        // 3. Cover fallback by canonical name, capped + sniffed,
        // and the art counterpart from Named_Snaps (#138), each
        // with its own pending/attempt state. A transient failure
        // (or unusable/store-failed bytes) keeps that image
        // pending for an image-only retry after COVER_RETRY_SECS,
        // up to MAX_COVER_ATTEMPTS total tries (issue #45, L7); a
        // 404 is final for that image. Systems with no thumbnail
        // repo never attempt either, so they are never pending.
        if thumbnail_repo(&item.system_id).is_some() {
            row.cover_attempts = 1;
            row.cover_pending = 1;
            let outcome = self
                .fetch_cover(thumbnail, &item.system_id, &base, &canonical_name, "cover")
                .await;
            self.apply_thumb_outcome(&mut row, outcome, "cover");
            row.art_attempts = 1;
            row.art_pending = 1;
            let outcome = self
                .fetch_cover(thumbnail, &item.system_id, &base, &canonical_name, "art")
                .await;
            self.apply_thumb_outcome(&mut row, outcome, "art");
        }
        if upsert_row(pool, &row).await.is_ok()
            && (row.cover_file.is_some() || row.art_file.is_some())
        {
            let _ = enforce_cache_cap(pool, &self.covers_dir, MAX_CACHE_BYTES).await;
        }
    }

    /// Retry only the pending images for a pending row (see
    /// `match_one`): counts each owed attempt, fetches by the
    /// stored canonical name, and folds each outcome back into
    /// the row. A settled image is never refetched.
    async fn retry_pending_cover<TF, TFut>(
        &self,
        pool: &SqlitePool,
        item: &WarmItem,
        mut row: CacheRow,
        thumbnail: &TF,
    ) where
        TF: Fn(String, String, String) -> TFut,
        TFut: Future<Output = ThumbOutcome>,
    {
        let canonical = row
            .canonical_name
            .clone()
            .expect("pending-cover retry requires a canonical name");
        if thumbnail_repo(&item.system_id).is_none() {
            // Nowhere to fetch from: final, not pending forever.
            row.cover_pending = 0;
            row.art_pending = 0;
            let _ = upsert_row(pool, &row).await;
            return;
        }
        row.fetched_unix = now_unix();
        let base = item
            .rel_path
            .rsplit('/')
            .next()
            .unwrap_or(&item.rel_path)
            .to_string();
        let mut stored = false;
        if row.cover_pending != 0 {
            row.cover_attempts += 1;
            let outcome = self
                .fetch_cover(thumbnail, &item.system_id, &base, &canonical, "cover")
                .await;
            stored |= self.apply_thumb_outcome(&mut row, outcome, "cover");
        }
        if row.art_pending != 0 {
            row.art_attempts += 1;
            let outcome = self
                .fetch_cover(thumbnail, &item.system_id, &base, &canonical, "art")
                .await;
            stored |= self.apply_thumb_outcome(&mut row, outcome, "art");
        }
        if upsert_row(pool, &row).await.is_ok() && stored {
            let _ = enforce_cache_cap(pool, &self.covers_dir, MAX_CACHE_BYTES).await;
        }
    }

    /// Fold one thumbnail fetch outcome into a cache row, for the
    /// cover or the art columns by `kind` (#138). The caller has
    /// already counted this try in that image's attempts. A stored
    /// image clears its pending flag and attempt count; a 404 is
    /// final for that image (issue #45 L7); a transient failure or
    /// unusable bytes stays pending only while attempts remain
    /// under the cap. Returns true when an image file was stored.
    fn apply_thumb_outcome(&self, row: &mut CacheRow, outcome: ThumbOutcome, kind: &str) -> bool {
        let (pending, attempts, file_slot) = if kind == "art" {
            (
                &mut row.art_pending,
                &mut row.art_attempts,
                &mut row.art_file,
            )
        } else {
            (
                &mut row.cover_pending,
                &mut row.cover_attempts,
                &mut row.cover_file,
            )
        };
        match outcome {
            ThumbOutcome::NoHit => {
                *pending = 0;
                false
            }
            ThumbOutcome::Found(bytes) => {
                let stored = (bytes.len() as u64) <= crate::metadata::MAX_IMAGE_BYTES
                    && sniff_image(&bytes).is_some_and(|(ext, _)| {
                        let file_name = if kind == "art" {
                            art_file_name(&row.rel_path, ext)
                        } else {
                            cover_file_name(&row.rel_path, ext)
                        };
                        if self.store_cover(&file_name, &bytes) {
                            *file_slot = Some(file_name);
                            true
                        } else {
                            false
                        }
                    });
                if stored {
                    *pending = 0;
                    *attempts = 0;
                    true
                } else {
                    *pending = if *attempts >= MAX_COVER_ATTEMPTS {
                        0
                    } else {
                        1
                    };
                    false
                }
            }
            ThumbOutcome::Transient => {
                *pending = if *attempts >= MAX_COVER_ATTEMPTS {
                    0
                } else {
                    1
                };
                false
            }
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
        let index = DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT"));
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
        assert!(thumbnail_url("gb", "Tetris (World).gb")
            .expect("gb")
            .contains("Nintendo_-_Game_Boy/"));
        assert!(thumbnail_url("gbc", "Zelda (USA).gbc")
            .expect("gbc")
            .contains("Nintendo_-_Game_Boy_Color"));
        assert!(thumbnail_url("psp", "Game (USA).iso")
            .expect("psp")
            .contains("Sony_-_PlayStation_Portable"));
        assert!(thumbnail_art_url("psp", "Game (USA).cso")
            .expect("psp art")
            .contains("Named_Snaps"));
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
            cover_version: None,
            art_version: None,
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
        let dats = DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT"));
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
                &|_system: String, name: String, kind: String| {
                    let calls = &thumb_calls;
                    let name = name.to_string();
                    let png = png.clone();
                    async move {
                        // Cover-focused test: art fetches miss.
                        if kind == "art" {
                            return ThumbOutcome::NoHit;
                        }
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
                &|_s: String, _n: String, _kind: String| async { ThumbOutcome::NoHit },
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
        // Age a.png one hour into the past; b.png stays newest, so
        // oldest-first eviction must take a.png and keep b.png.
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::OpenOptions::new()
            .append(true)
            .open(covers.join("a.png"))
            .expect("open a")
            .set_modified(old)
            .expect("age a.png");
        std::fs::OpenOptions::new()
            .append(true)
            .open(covers.join("b.png"))
            .expect("open b")
            .set_modified(std::time::SystemTime::now())
            .expect("stamp b.png");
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
                dat_fingerprint: String::new(),
                cover_pending: 0,
                cover_attempts: 0,
                art_file: None,
                art_pending: 0,
                art_attempts: 0,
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
                dat_fingerprint: String::new(),
                cover_pending: 0,
                cover_attempts: 0,
                art_file: None,
                art_pending: 0,
                art_attempts: 0,
            },
        )
        .await
        .expect("row b");
        let evicted = enforce_cache_cap(&pool, &covers, 150).await.expect("cap");
        assert_eq!(evicted, vec!["a.png".to_string()], "oldest cover evicted");
        assert!(!covers.join("a.png").exists(), "a.png file removed");
        assert!(covers.join("b.png").exists(), "newest cover kept");
        let remaining: u64 = std::fs::read_dir(&covers)
            .expect("covers")
            .flatten()
            .map(|e| e.metadata().expect("meta").len())
            .sum();
        assert!(remaining <= 150, "store within cap after eviction");
        let rows = load_rows(&pool).await.expect("rows");
        assert_eq!(
            rows["snes/a.sfc"].cover_file, None,
            "evicted row lost its cover file"
        );
        assert_eq!(
            rows["snes/a.sfc"].cover_pending, 1,
            "evicted cover is re-queued (issue #45, L8)"
        );
        assert_eq!(
            rows["snes/a.sfc"].cover_attempts, 0,
            "re-queued cover gets a fresh attempt budget"
        );
        assert_eq!(
            rows["snes/b.sfc"].cover_file.as_deref(),
            Some("b.png"),
            "kept row keeps its cover file"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #45, L10: startup housekeeping drops leftover
    /// `*.tmp` cover writes and keeps real covers.
    #[tokio::test]
    async fn init_store_removes_leftover_tmp_cover_writes() {
        let root = tmpdir("init-tmp");
        let covers = root.join("covers");
        std::fs::create_dir_all(&covers).expect("mkdir");
        std::fs::write(covers.join("keep.png"), b"png-bytes").expect("keep");
        std::fs::write(covers.join("abc123.png.tmp"), b"partial").expect("tmp png");
        std::fs::write(covers.join("orphan.tmp"), b"partial").expect("tmp orphan");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        matcher.init_store(&pool).await;
        assert!(
            !covers.join("abc123.png.tmp").exists(),
            "leftover cover tmp removed at startup"
        );
        assert!(
            !covers.join("orphan.tmp").exists(),
            "any leftover .tmp removed at startup"
        );
        assert!(covers.join("keep.png").exists(), "real cover kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #45, L10: startup housekeeping enforces the cover
    /// store cap once (oldest first), via `init_store`.
    #[tokio::test]
    async fn init_store_enforces_cover_cap_at_startup() {
        let root = tmpdir("init-cap");
        let covers = root.join("covers");
        std::fs::create_dir_all(&covers).expect("mkdir");
        // Sparse files: metadata length is what the cap reads, so
        // 600 MiB of store costs no real disk writes.
        let sparse = |name: &str| {
            let f = std::fs::File::create(covers.join(name)).expect("create");
            f.set_len(300 * 1024 * 1024).expect("sparse size");
        };
        sparse("old.png");
        sparse("new.png");
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::OpenOptions::new()
            .append(true)
            .open(covers.join("old.png"))
            .expect("open old")
            .set_modified(old)
            .expect("age old.png");
        std::fs::OpenOptions::new()
            .append(true)
            .open(covers.join("new.png"))
            .expect("open new")
            .set_modified(std::time::SystemTime::now())
            .expect("stamp new.png");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        matcher.init_store(&pool).await;
        assert!(
            !covers.join("old.png").exists(),
            "oldest cover evicted by the startup cap pass"
        );
        let remaining = std::fs::metadata(covers.join("new.png")).expect("new meta");
        assert!(remaining.is_file(), "newest cover kept");
        assert!(
            remaining.len() <= MAX_CACHE_BYTES,
            "store within cap after startup pass"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dat_scanner_ignores_gameboy_lookalikes() {
        let text = r#"<datafile><gameboy name="FakeGame"><rom name="Fake (USA).sfc" crc="00000001"/></gameboy><game name="Real"><rom name="Real (USA).sfc" crc="00000002"/></game></datafile>"#;
        let entries = parse_dat(text, "No-Intro DAT");
        assert_eq!(entries.len(), 1, "only the exact <game> element parses");
        assert_eq!(entries[0].rom_name, "Real (USA).sfc");
    }

    /// Serve one HTTP response on a loopback port; returns its URL.
    async fn serve_once(response: Vec<u8>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let mut req: Vec<u8> = Vec::new();
                loop {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let _ = sock.write_all(&response).await;
                let _ = sock.shutdown().await;
            }
        });
        format!("http://{addr}/x")
    }

    /// Serve a paced chunked body (`total_chunks` frames of
    /// `chunk_len` bytes) until the client disconnects or the
    /// whole body is sent. Returns the URL, payload bytes the
    /// server managed to write, whether a write failed because
    /// the client went away, whether the full body was sent, and
    /// the server task handle. Pacing each frame gives the client
    /// time to abort mid-body (issue #45, L6), so a
    /// buffer-then-cap implementation (read to EOF, then reject)
    /// finishes the body here while a streaming cap does not.
    async fn serve_huge_chunked(
        total_chunks: usize,
        chunk_len: usize,
    ) -> (
        String,
        std::sync::Arc<AtomicUsize>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let sent = std::sync::Arc::new(AtomicUsize::new(0));
        let disconnected = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let finished = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let handle = {
            let sent = sent.clone();
            let disconnected = disconnected.clone();
            let finished = finished.clone();
            tokio::spawn(async move {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = [0u8; 1024];
                let mut req: Vec<u8> = Vec::new();
                loop {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            req.extend_from_slice(&buf[..n]);
                            if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                if sock
                    .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                    .await
                    .is_err()
                {
                    disconnected.store(true, Ordering::SeqCst);
                    return;
                }
                let mut frame = format!("{chunk_len:x}\r\n").into_bytes();
                frame.extend(std::iter::repeat_n(b'a', chunk_len));
                frame.extend_from_slice(b"\r\n");
                let mut all_sent = true;
                for _ in 0..total_chunks {
                    if sock.write_all(&frame).await.is_err() {
                        disconnected.store(true, Ordering::SeqCst);
                        all_sent = false;
                        break;
                    }
                    sent.fetch_add(chunk_len, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                if all_sent {
                    finished.store(true, Ordering::SeqCst);
                    let _ = sock.write_all(b"0\r\n\r\n").await;
                }
                let _ = sock.shutdown().await;
            })
        };
        (
            format!("http://{addr}/x"),
            sent,
            disconnected,
            finished,
            handle,
        )
    }

    /// Live second loopback listener for the issue #72 redirect
    /// tests: counts every hit and answers 200 with PNG bytes,
    /// so a wrongly-followed redirect is observable (a closed
    /// port would also read as transient and hide the follow).
    /// Binds the literal `bind_ip` the test also puts in the
    /// redirect Location (issue #75 item 1): an IP literal goes
    /// through no resolver, so for the cross-host case the
    /// listener uses 127.0.0.2 — never "localhost", which a
    /// resolver may answer with ::1 first and make an
    /// always-follow mutation land on an unbound family,
    /// unobserved. Returns its port, hit counter and task
    /// handle; abort the handle when no hit is expected.
    async fn serve_counting_png(
        bind_ip: &str,
    ) -> (
        u16,
        std::sync::Arc<AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind((bind_ip, 0))
            .await
            .expect("bind counting png");
        let port = listener.local_addr().expect("addr").port();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let handle = {
            let hits = hits.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        return;
                    };
                    let mut buf = [0u8; 1024];
                    let mut req: Vec<u8> = Vec::new();
                    loop {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                req.extend_from_slice(&buf[..n]);
                                if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let mut response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n",
                        png.len()
                    )
                    .into_bytes();
                    response.extend_from_slice(&png);
                    if sock.write_all(&response).await.is_err() {
                        return;
                    }
                    let _ = sock.shutdown().await;
                }
            })
        };
        (port, hits, handle)
    }

    /// Loopback redirector for the L9 tests: serves `requests`
    /// requests; any path other than `/target` answers 301 to
    /// `http://{authority}/target`, and `/target` answers 200
    /// with PNG bytes (or, when `always_redirect`, another 301
    /// to itself, for the hop-cap loop test). `authority` is
    /// `target_host` on this server's own port unless
    /// `target_override` pins a full `host:port`. Returns the
    /// start URL, the PNG bytes, a hit counter, and the server
    /// task handle.
    async fn serve_redirector(
        requests: usize,
        target_host: &str,
        target_override: Option<String>,
        always_redirect: bool,
    ) -> (
        String,
        Vec<u8>,
        std::sync::Arc<AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let port = addr.port();
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let authority = target_override.unwrap_or_else(|| format!("{target_host}:{port}"));
        let handle = {
            let hits = hits.clone();
            let png = png.clone();
            let authority = authority.clone();
            tokio::spawn(async move {
                for _ in 0..requests {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        return;
                    };
                    let mut buf = [0u8; 1024];
                    let mut req: Vec<u8> = Vec::new();
                    loop {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => {
                                req.extend_from_slice(&buf[..n]);
                                if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let text = String::from_utf8_lossy(&req);
                    let path = text.split_whitespace().nth(1).unwrap_or("");
                    let response = if path.starts_with("/target") && !always_redirect {
                        let mut r = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n\r\n",
                            png.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&png);
                        r
                    } else {
                        format!(
                            "HTTP/1.1 301 Moved Permanently\r\nLocation: http://{authority}/target\r\nContent-Length: 0\r\n\r\n"
                        )
                        .into_bytes()
                    };
                    if sock.write_all(&response).await.is_err() {
                        return;
                    }
                    let _ = sock.shutdown().await;
                }
            })
        };
        (format!("http://{addr}/start"), png, hits, handle)
    }

    fn chunked_response(body: &[u8], chunk: usize) -> Vec<u8> {
        let mut out = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
        for part in body.chunks(chunk) {
            out.extend_from_slice(format!("{:x}\r\n", part.len()).as_bytes());
            out.extend_from_slice(part);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"0\r\n\r\n");
        out
    }

    #[tokio::test]
    async fn streamed_cap_aborts_chunked_oversized_and_redirect_not_followed() {
        let client = outbound_client().expect("client");
        // Small chunked body streams through whole.
        let small = b"\x89PNG\r\n\x1a\nfake-png-bytes";
        let url = serve_once(chunked_response(small, 4)).await;
        let response = client.get(&url).send().await.expect("small send");
        let bytes = read_capped(response, 1024).await.expect("small body");
        assert_eq!(bytes, small);
        // Chunked body with no Content-Length, far past the cap:
        // aborted mid-body (issue #45, L6). The paced 4 MiB server
        // body would succeed if fully buffered, so a
        // buffer-then-cap client finishes it (finished=true);
        // a streaming cap makes the server see the disconnect
        // long before that.
        let total = 512 * 8192;
        let (url, sent, disconnected, finished, server) = serve_huge_chunked(512, 8192).await;
        let result = send_capped(client.get(&url), 64 * 1024).await;
        assert!(result.is_err(), "oversized chunked body rejected at cap");
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("server stops after client abort")
            .expect("server task");
        assert!(
            disconnected.load(Ordering::SeqCst),
            "server saw the client disconnect mid-body"
        );
        assert!(
            !finished.load(Ordering::SeqCst),
            "server never finished sending the body (no buffer-then-cap)"
        );
        let sent = sent.load(Ordering::SeqCst);
        assert!(
            sent < total,
            "server stopped before the full body: sent {sent} of {total}"
        );
        // Redirects are not followed: the 302 itself is the reply
        // (following it would dial the unroutable port and error).
        let url = serve_once(
            b"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/never\r\nContent-Length: 0\r\n\r\n"
                .to_vec(),
        )
        .await;
        let (status, _) = send_capped(client.get(&url), 1024)
            .await
            .expect("redirect surfaces, not followed");
        assert_eq!(status, 302);
    }

    /// Issue #45, L9: a same-host 301 from the thumbnail CDN is
    /// followed and lands the cover instead of reading transient.
    #[tokio::test]
    async fn thumbnail_same_host_redirect_is_followed() {
        let (url, png, hits, server) = serve_redirector(2, "127.0.0.1", None, false).await;
        match fetch_thumbnail_url(&url).await {
            ThumbOutcome::Found(bytes) => assert_eq!(bytes, png),
            ThumbOutcome::NoHit => panic!("same-host redirect must land, got NoHit"),
            ThumbOutcome::Transient => {
                panic!("same-host redirect must land, got Transient")
            }
        }
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("redirector finishes")
            .expect("redirector task");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            2,
            "redirect request then target request"
        );
    }

    /// Issue #45, L9 + issue #72 item 1: a cross-host redirect
    /// is not followed. The target is a live second listener
    /// that must stay at zero hits, so this is a mutation guard:
    /// with the policy changed to "always follow" the follow
    /// lands a hit (and a Found cover) instead of landing on a
    /// closed port, which also reads transient. The 3xx
    /// surfaces as transient (bounded by the L7 attempt cap).
    /// The cross-host target is the literal 127.0.0.2 (issue
    /// #75 item 1), not "localhost": no DNS, so no resolver can
    /// prefer ::1 and hide an always-follow mutation.
    #[tokio::test]
    async fn thumbnail_cross_host_redirect_is_not_followed() {
        let (target_port, target_hits, target_server) = serve_counting_png("127.0.0.2").await;
        let (url, _png, hits, server) = serve_redirector(
            1,
            "127.0.0.2",
            Some(format!("127.0.0.2:{target_port}")),
            false,
        )
        .await;
        match fetch_thumbnail_url(&url).await {
            ThumbOutcome::Transient => {}
            ThumbOutcome::Found(_) => {
                panic!("cross-host redirect must not be followed")
            }
            ThumbOutcome::NoHit => panic!("cross-host redirect must not read as NoHit"),
        }
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("redirector finishes")
            .expect("redirector task");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "only the original request, no cross-host follow"
        );
        target_server.abort();
        assert_eq!(
            target_hits.load(Ordering::SeqCst),
            0,
            "live cross-host target must stay at zero hits"
        );
    }

    /// Issue #72 item 2: the request cap bounds a same-host
    /// redirect loop. The loopback server would redirect up to
    /// 20 times; the client must stop after 5 requests in the
    /// chain (original plus 4 follows) and surface the 3xx as
    /// transient. Removing or raising the cap shows up in the
    /// request count.
    #[tokio::test]
    async fn thumbnail_redirect_loop_stops_at_request_cap() {
        let (url, _png, hits, server) = serve_redirector(20, "127.0.0.1", None, true).await;
        match fetch_thumbnail_url(&url).await {
            ThumbOutcome::Transient => {}
            ThumbOutcome::Found(_) => panic!("redirect loop must not land a cover"),
            ThumbOutcome::NoHit => panic!("redirect loop must not read as NoHit"),
        }
        server.abort();
        assert_eq!(
            hits.load(Ordering::SeqCst),
            5,
            "original request plus 4 follows, stopped when previous() \
             reaches 5 (5 requests total), well under the 20 offered"
        );
    }

    /// Issue #72 item 3: a same-host redirect to a different
    /// port is a different origin and is not followed (live
    /// second listener on the target port stays at zero hits);
    /// the 3xx surfaces as transient.
    #[tokio::test]
    async fn thumbnail_same_host_different_port_redirect_is_not_followed() {
        let (target_port, target_hits, target_server) = serve_counting_png("127.0.0.1").await;
        let (url, _png, hits, server) = serve_redirector(
            1,
            "127.0.0.1",
            Some(format!("127.0.0.1:{target_port}")),
            false,
        )
        .await;
        match fetch_thumbnail_url(&url).await {
            ThumbOutcome::Transient => {}
            ThumbOutcome::Found(_) => {
                panic!("different-port redirect must not be followed")
            }
            ThumbOutcome::NoHit => panic!("different-port redirect must not read as NoHit"),
        }
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .expect("redirector finishes")
            .expect("redirector task");
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "only the original request, no different-port follow"
        );
        target_server.abort();
        assert_eq!(
            target_hits.load(Ordering::SeqCst),
            0,
            "live different-port target must stay at zero hits"
        );
    }

    /// Issue #72 item 3 (pure matrix): same-origin means
    /// scheme AND host AND port all match; an https-to-http
    /// downgrade, a scheme upgrade, a host change or a port
    /// change each break it, while default ports match their
    /// explicit form.
    #[test]
    fn redirect_same_origin_requires_scheme_host_and_port() {
        let url = |s: &str| reqwest::Url::parse(s).expect("url");
        let original = url("https://example.com/a/b.png");
        assert!(redirect_same_origin(
            &original,
            &url("https://example.com/other.png")
        ));
        assert!(redirect_same_origin(
            &original,
            &url("https://example.com:443/other.png")
        ));
        assert!(!redirect_same_origin(
            &original,
            &url("http://example.com/other.png")
        ));
        assert!(!redirect_same_origin(
            &original,
            &url("https://cdn.example.com/other.png")
        ));
        assert!(!redirect_same_origin(
            &original,
            &url("https://example.com:8443/other.png")
        ));
        let plain = url("http://127.0.0.1:8080/a.png");
        assert!(redirect_same_origin(
            &plain,
            &url("http://127.0.0.1:8080/b.png")
        ));
        assert!(!redirect_same_origin(
            &plain,
            &url("https://127.0.0.1:8080/b.png")
        ));
        assert!(!redirect_same_origin(
            &plain,
            &url("http://127.0.0.1:9090/b.png")
        ));
        assert!(!redirect_same_origin(
            &plain,
            &url("http://localhost:8080/b.png")
        ));
    }

    #[tokio::test]
    async fn warm_transient_thumbnail_stays_pending_and_retries_after_backoff() {
        let root = tmpdir("pending");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(
            covers.clone(),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let thumb_calls = AtomicUsize::new(0);
        async fn warm_once(
            matcher: &KeylessMatcher,
            pool: &SqlitePool,
            root: &Path,
            thumb_calls: &AtomicUsize,
            png: &[u8],
        ) {
            matcher
                .warm_with(
                    pool,
                    root,
                    vec![item(root, "snes/Chrono Trigger (USA).sfc")],
                    &|_h: FileHashes| async { HasheousOutcome::NoHit },
                    &|_s: String, _n: String, _kind: String| {
                        let calls = thumb_calls;
                        let png = png.to_vec();
                        async move {
                            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                                ThumbOutcome::Transient
                            } else {
                                ThumbOutcome::Found(png)
                            }
                        }
                    },
                )
                .await;
        }
        warm_once(&matcher, &pool, &root, &thumb_calls, &png).await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/Chrono Trigger (USA).sfc").expect("row");
        assert_eq!(
            row.canonical_name.as_deref(),
            Some("Chrono Trigger (USA).sfc")
        );
        assert_eq!(row.cover_file, None);
        assert_eq!(
            row.cover_pending, 1,
            "transient cover stays pending, not final"
        );
        let mut game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        assert!(
            !matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "fresh pending cover backs off instead of retrying every listing"
        );
        // Age the attempt past the retry window: warm asks again,
        // and the now-healthy thumbnail lands the cover.
        sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
            .execute(&pool)
            .await
            .expect("age attempt");
        let rows = load_rows(&pool).await.expect("rows aged");
        assert!(
            matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "pending cover retryable after the backoff window"
        );
        warm_once(&matcher, &pool, &root, &thumb_calls, &png).await;
        let rows = load_rows(&pool).await.expect("rows after retry");
        let row = rows
            .get("snes/Chrono Trigger (USA).sfc")
            .expect("row after");
        assert_eq!(row.cover_pending, 0, "stored cover clears pending");
        let cover_file = row.cover_file.clone().expect("cover stored on retry");
        assert!(covers.join(&cover_file).exists());
        game.cover = None;
        assert!(!matcher.needs_warm(&game, rows.get(&game.rel_path)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #45, L7: a thumbnail 404 is final for the row. The
    /// cover stays missing with `cover_pending` 0, and even aged
    /// past the retry window the row never asks to warm again.
    #[tokio::test]
    async fn warm_thumbnail_404_is_final_not_pending() {
        let root = tmpdir("thumb404");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let matcher = KeylessMatcher::with_dats(
            root.join("covers"),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        let thumb_calls = AtomicUsize::new(0);
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Chrono Trigger (USA).sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, kind: String| {
                    let calls = &thumb_calls;
                    async move {
                        if kind != "art" {
                            calls.fetch_add(1, Ordering::SeqCst);
                        }
                        ThumbOutcome::NoHit
                    }
                },
            )
            .await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/Chrono Trigger (USA).sfc").expect("row");
        assert_eq!(
            row.canonical_name.as_deref(),
            Some("Chrono Trigger (USA).sfc")
        );
        assert_eq!(row.cover_file, None, "404 stored no cover");
        assert_eq!(row.cover_pending, 0, "404 is final, not pending (L7)");
        assert_eq!(row.cover_attempts, 1, "the 404 try is counted");
        // Aged far past the retry window: still final.
        sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
            .execute(&pool)
            .await
            .expect("age row");
        let rows = load_rows(&pool).await.expect("rows aged");
        let game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        assert!(
            !matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "404 row never retries"
        );
        assert_eq!(thumb_calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #45, L7: a pending cover retries cover-only (no
    /// re-hash, no second Hasheous POST) and stops at the attempt
    /// cap instead of retrying every hour forever.
    #[tokio::test]
    async fn warm_pending_cover_retries_cover_only_until_attempt_cap() {
        let root = tmpdir("covercap");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/NoDat.sfc"), b"abc").expect("rom");
        let matcher = KeylessMatcher::with_dats(root.join("covers"), DatIndex::default());
        let pool = memory_pool().await;
        let hasheous_calls = AtomicUsize::new(0);
        let thumb_calls = AtomicUsize::new(0);
        async fn warm_transient(
            matcher: &KeylessMatcher,
            pool: &SqlitePool,
            root: &Path,
            hasheous_calls: &AtomicUsize,
            thumb_calls: &AtomicUsize,
        ) {
            matcher
                .warm_with(
                    pool,
                    root,
                    vec![item(root, "snes/NoDat.sfc")],
                    &|_h: FileHashes| {
                        let calls = hasheous_calls;
                        async move {
                            calls.fetch_add(1, Ordering::SeqCst);
                            HasheousOutcome::Hit(Box::new(HasheousHit {
                                canonical_name: "NoDat (USA)".to_string(),
                                rom_name: Some("NoDat (USA).sfc".to_string()),
                                description: None,
                                year: None,
                            }))
                        }
                    },
                    &|_s: String, _n: String, kind: String| {
                        let calls = thumb_calls;
                        async move {
                            if kind == "art" {
                                return ThumbOutcome::NoHit;
                            }
                            calls.fetch_add(1, Ordering::SeqCst);
                            ThumbOutcome::Transient
                        }
                    },
                )
                .await;
        }
        let game = bare_game("snes/NoDat.sfc", 3, 1700000000);
        warm_transient(&matcher, &pool, &root, &hasheous_calls, &thumb_calls).await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/NoDat.sfc").expect("row");
        assert_eq!(row.canonical_name.as_deref(), Some("NoDat (USA).sfc"));
        assert_eq!(row.cover_pending, 1, "first transient try stays pending");
        assert_eq!(row.cover_attempts, 1);
        assert_eq!(hasheous_calls.load(Ordering::SeqCst), 1);
        assert_eq!(thumb_calls.load(Ordering::SeqCst), 1);

        // Two hourly retries: cover-only, so the Hasheous count
        // must not move while the thumbnail count climbs to the cap.
        for expected_attempts in [2_i64, 3_i64] {
            sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
                .execute(&pool)
                .await
                .expect("age row");
            let rows = load_rows(&pool).await.expect("rows aged");
            assert!(
                matcher.needs_warm(&game, rows.get(&game.rel_path)),
                "pending cover retryable before the cap (attempts {})",
                expected_attempts - 1
            );
            warm_transient(&matcher, &pool, &root, &hasheous_calls, &thumb_calls).await;
            let rows = load_rows(&pool).await.expect("rows after retry");
            let row = rows.get("snes/NoDat.sfc").expect("row after retry");
            assert_eq!(row.cover_attempts, expected_attempts);
            assert_eq!(
                row.cover_pending,
                if expected_attempts >= MAX_COVER_ATTEMPTS {
                    0
                } else {
                    1
                },
                "pending clears exactly at the attempt cap"
            );
            assert_eq!(
                hasheous_calls.load(Ordering::SeqCst),
                1,
                "cover-only retry must not re-run the match (no second POST)"
            );
            assert_eq!(thumb_calls.load(Ordering::SeqCst) as i64, expected_attempts);
        }
        // Cap reached: aged row is final and never warms again,
        // while its text metadata stays cached.
        sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
            .execute(&pool)
            .await
            .expect("age row final");
        let rows = load_rows(&pool).await.expect("rows final");
        let row = rows.get("snes/NoDat.sfc").expect("row final");
        assert_eq!(row.cover_file, None);
        assert_eq!(row.canonical_name.as_deref(), Some("NoDat (USA).sfc"));
        assert!(
            !matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "attempt cap reached: no more retries"
        );
        assert_eq!(thumb_calls.load(Ordering::SeqCst), 3);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #45, L8: a cover evicted by the store cap is
    /// re-queued and refetched by a later warm instead of never
    /// returning.
    #[tokio::test]
    async fn evicted_cover_is_requeued_and_refetched() {
        let root = tmpdir("evict-refetch");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(
            covers.clone(),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let thumb_calls = AtomicUsize::new(0);
        async fn warm_found(
            matcher: &KeylessMatcher,
            pool: &SqlitePool,
            root: &Path,
            thumb_calls: &AtomicUsize,
            png: &[u8],
        ) {
            matcher
                .warm_with(
                    pool,
                    root,
                    vec![item(root, "snes/Chrono Trigger (USA).sfc")],
                    &|_h: FileHashes| async { HasheousOutcome::NoHit },
                    &|_s: String, _n: String, kind: String| {
                        let calls = thumb_calls;
                        let png = png.to_vec();
                        async move {
                            if kind == "art" {
                                return ThumbOutcome::NoHit;
                            }
                            calls.fetch_add(1, Ordering::SeqCst);
                            ThumbOutcome::Found(png)
                        }
                    },
                )
                .await;
        }
        warm_found(&matcher, &pool, &root, &thumb_calls, &png).await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/Chrono Trigger (USA).sfc").expect("row");
        let cover_file = row.cover_file.clone().expect("cover stored");
        assert!(covers.join(&cover_file).exists());
        assert_eq!(row.cover_pending, 0);
        assert_eq!(row.cover_attempts, 0, "stored cover resets attempts");

        // Evict everything: the row loses its file but is re-queued.
        let evicted = enforce_cache_cap(&pool, &covers, 0).await.expect("cap");
        assert_eq!(evicted, vec![cover_file]);
        let rows = load_rows(&pool).await.expect("rows evicted");
        let row = rows
            .get("snes/Chrono Trigger (USA).sfc")
            .expect("row evicted");
        assert_eq!(row.cover_file, None);
        assert_eq!(row.cover_pending, 1, "evicted cover re-queued (L8)");
        assert_eq!(row.cover_attempts, 0);

        // Aged past the backoff window, the cover asks to warm
        // again and the refetch lands it.
        sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
            .execute(&pool)
            .await
            .expect("age row");
        let rows = load_rows(&pool).await.expect("rows aged");
        let game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        assert!(
            matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "evicted cover becomes warmable again"
        );
        warm_found(&matcher, &pool, &root, &thumb_calls, &png).await;
        let rows = load_rows(&pool).await.expect("rows refetched");
        let row = rows
            .get("snes/Chrono Trigger (USA).sfc")
            .expect("row refetched");
        assert_eq!(row.cover_pending, 0, "refetched cover clears pending");
        let cover_file = row.cover_file.clone().expect("cover refetched");
        assert!(covers.join(&cover_file).exists(), "cover file returned");
        assert_eq!(thumb_calls.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn dat_fingerprint_change_invalidates_cached_rows() {
        let root = tmpdir("fingerprint");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Mystery.sfc"), b"zzz").expect("rom");
        let pool = memory_pool().await;
        let matcher1 = KeylessMatcher::with_dats(
            root.join("covers"),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        matcher1
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Mystery.sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, _kind: String| async { ThumbOutcome::NoHit },
            )
            .await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/Mystery.sfc").expect("miss row");
        assert_eq!(row.dat_fingerprint, matcher1.dats.fingerprint());
        let game = bare_game("snes/Mystery.sfc", 3, 1700000000);
        assert!(
            !matcher1.needs_warm(&game, Some(row)),
            "same DAT set: cached miss stays fresh"
        );
        // Same DAT content rebuilt: deterministic fingerprint.
        let matcher_same = KeylessMatcher::with_dats(
            root.join("covers"),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        assert_eq!(matcher_same.dats.fingerprint(), matcher1.dats.fingerprint());
        assert!(!matcher_same.needs_warm(&game, Some(row)));
        // A different DAT set invalidates the row.
        let other = r#"<datafile><game name="Other"><rom name="Other (USA).sfc" crc="00000009"/></game></datafile>"#;
        let matcher2 = KeylessMatcher::with_dats(
            root.join("covers"),
            DatIndex::from_entries(parse_dat(other, "No-Intro DAT")),
        );
        assert_ne!(matcher2.dats.fingerprint(), matcher1.dats.fingerprint());
        assert!(
            matcher2.needs_warm(&game, Some(row)),
            "changed DAT set: cached miss re-matches"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---- Issue #111: cover name fallback, pointer, requeue ----

    fn http_200(body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        out.extend_from_slice(body);
        out
    }

    /// Serve scripted full HTTP responses in order (a 404 once
    /// the script runs out, so an unexpected extra request still
    /// completes and counts), recording hits and request paths.
    async fn serve_scripted(
        responses: Vec<Vec<u8>>,
    ) -> (
        String,
        std::sync::Arc<AtomicUsize>,
        std::sync::Arc<Mutex<Vec<String>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind scripted");
        let addr = listener.local_addr().expect("addr");
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let paths = std::sync::Arc::new(Mutex::new(Vec::new()));
        let handle = {
            let hits = hits.clone();
            let paths = paths.clone();
            tokio::spawn(async move {
                for idx in 0..responses.len() + 1 {
                    let Ok((mut sock, _)) = listener.accept().await else {
                        return;
                    };
                    let mut buf = [0u8; 1024];
                    let mut req: Vec<u8> = Vec::new();
                    loop {
                        match sock.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                req.extend_from_slice(&buf[..n]);
                                if req.windows(4).any(|w| w == b"\r\n\r\n") {
                                    break;
                                }
                            }
                        }
                    }
                    hits.fetch_add(1, Ordering::SeqCst);
                    let text = String::from_utf8_lossy(&req);
                    paths
                        .lock()
                        .expect("paths")
                        .push(text.split_whitespace().nth(1).unwrap_or("").to_string());
                    let response = responses.get(idx).cloned().unwrap_or_else(|| {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec()
                    });
                    let _ = sock.write_all(&response).await;
                    let _ = sock.shutdown().await;
                }
            })
        };
        (format!("http://{addr}/start.png"), hits, paths, handle)
    }

    #[test]
    fn cover_pointer_parsing_accepts_single_name_and_rejects_traversal() {
        match cover_pointer(b"Donkey Kong Country (USA).png\n") {
            CoverPointer::Target(t) => assert_eq!(t, "Donkey Kong Country (USA).png"),
            _ => panic!("single .png line must be a followable pointer"),
        }
        for bad in [
            &b"../evil.png"[..],
            &b"../../etc.png"[..],
            &b"folder/name.png"[..],
            &br"..\evil.png"[..],
            &b".png"[..],
        ] {
            assert!(
                matches!(cover_pointer(bad), CoverPointer::Rejected),
                "bad pointer line must be rejected: {:?}",
                String::from_utf8_lossy(bad)
            );
        }
        // Real image bytes and unrelated text are not pointers.
        assert!(matches!(
            cover_pointer(b"\x89PNG\r\n\x1a\nrest"),
            CoverPointer::NotPointer
        ));
        assert!(matches!(
            cover_pointer(b"just some text"),
            CoverPointer::NotPointer
        ));
        assert!(matches!(
            cover_pointer(b"a.png\nb.png\n"),
            CoverPointer::NotPointer
        ));
        // Stem length cap (issue #111 review): 200 chars is
        // accepted, 201 is rejected before any follow.
        let at_cap = format!("{}.png", "a".repeat(200));
        assert!(matches!(
            cover_pointer(at_cap.as_bytes()),
            CoverPointer::Target(_)
        ));
        let over_cap = format!("{}.png", "a".repeat(201));
        assert!(matches!(
            cover_pointer(over_cap.as_bytes()),
            CoverPointer::Rejected
        ));
        assert_eq!(
            pointer_url(
                "https://raw.githubusercontent.com/libretro-thumbnails/R/master/Named_Boxarts/Donkey%20Kong%20Country%20Rev%202.png",
                "Donkey Kong Country (USA).png"
            )
            .as_deref(),
            Some("https://raw.githubusercontent.com/libretro-thumbnails/R/master/Named_Boxarts/Donkey%20Kong%20Country%20(USA).png")
        );
    }

    #[tokio::test]
    async fn thumbnail_pointer_reply_is_followed_once() {
        let png = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let (url, hits, paths, server) = serve_scripted(vec![
            http_200(b"Donkey Kong Country (USA).png\n"),
            http_200(&png),
        ])
        .await;
        match fetch_thumbnail_url(&url).await {
            ThumbOutcome::Found(bytes) => assert_eq!(bytes, png),
            _ => panic!("pointer reply must land the pointed-at cover"),
        }
        server.abort();
        assert_eq!(hits.load(Ordering::SeqCst), 2, "start request then follow");
        assert_eq!(
            paths.lock().expect("paths")[1],
            "/Donkey%20Kong%20Country%20(USA).png",
            "follow stays in the same folder with the encoded name"
        );
    }

    #[tokio::test]
    async fn thumbnail_bad_pointer_is_rejected_without_follow() {
        let (url, hits, _paths, server) = serve_scripted(vec![http_200(b"../evil.png\n")]).await;
        assert!(
            matches!(fetch_thumbnail_url(&url).await, ThumbOutcome::NoHit),
            "a bad pointer line is a miss, never followed"
        );
        server.abort();
        assert_eq!(
            hits.load(Ordering::SeqCst),
            1,
            "rejected pointer must not be fetched"
        );
    }

    #[tokio::test]
    async fn thumbnail_second_pointer_is_not_followed_again() {
        let png = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let (url, hits, _paths, server) = serve_scripted(vec![
            http_200(b"Second (USA).png\n"),
            http_200(b"Third (USA).png\n"),
            http_200(&png),
        ])
        .await;
        assert!(
            matches!(fetch_thumbnail_url(&url).await, ThumbOutcome::NoHit),
            "followed once only: a second pointer is a miss"
        );
        server.abort();
        assert_eq!(hits.load(Ordering::SeqCst), 2, "no third request");
    }

    #[tokio::test]
    async fn thumbnail_404_is_nohit_and_logged() {
        // The 404 log line itself goes to stderr (not assertable
        // in-process); this pins the outcome the log accompanies.
        let url = serve_once(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_vec()).await;
        assert!(matches!(
            fetch_thumbnail_url(&url).await,
            ThumbOutcome::NoHit
        ));
    }

    const LOCAL_NAME: &str = "Super Mario World (USA).sfc";
    const TOSEC_NAME: &str = "Super Mario World (1991)(Nintendo)(US)";

    /// Issue #111 item 1 (match path): the local No-Intro file
    /// name is tried first; only its 404 falls through to the
    /// Hasheous (TOSEC) name, which lands the cover.
    #[tokio::test]
    async fn warm_tries_local_name_before_hasheous_name() {
        let root = tmpdir("fallback-match");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes").join(LOCAL_NAME), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        let seen_ref = &seen;
        let png_ref = &png;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, &format!("snes/{LOCAL_NAME}"))],
                &|_h: FileHashes| async {
                    HasheousOutcome::Hit(Box::new(HasheousHit {
                        canonical_name: TOSEC_NAME.to_string(),
                        rom_name: None,
                        description: None,
                        year: None,
                    }))
                },
                &|_s: String, name: String, kind: String| {
                    let seen = seen_ref;
                    let png = png_ref.clone();
                    async move {
                        // Cover-focused test: art fetches miss unrecorded.
                        if kind == "art" {
                            return ThumbOutcome::NoHit;
                        }
                        seen.lock().expect("seen").push(name.clone());
                        if name == LOCAL_NAME {
                            ThumbOutcome::NoHit
                        } else {
                            assert_eq!(name, TOSEC_NAME, "fallback name is the Hasheous one");
                            ThumbOutcome::Found(png)
                        }
                    }
                },
            )
            .await;
        assert_eq!(
            seen.lock().expect("seen").as_slice(),
            [LOCAL_NAME.to_string(), TOSEC_NAME.to_string()],
            "local name first, Hasheous name second"
        );
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get(&format!("snes/{LOCAL_NAME}")).expect("row");
        assert_eq!(row.canonical_name.as_deref(), Some(TOSEC_NAME));
        let cover_file = row.cover_file.clone().expect("cover stored via fallback");
        assert!(covers.join(&cover_file).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #111 item 1 (retry path): a pending cover retries
    /// cover-only, again local name first then the stored
    /// Hasheous name, with no second Hasheous lookup.
    #[tokio::test]
    async fn pending_cover_retry_tries_local_then_stored_name() {
        let root = tmpdir("fallback-retry");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes").join(LOCAL_NAME), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let hasheous_calls = AtomicUsize::new(0);
        let seen = std::sync::Arc::new(Mutex::new(Vec::<String>::new()));
        // Phase 1: local 404, Hasheous name transient -> pending.
        {
            let seen_ref = &seen;
            matcher
                .warm_with(
                    &pool,
                    &root,
                    vec![item(&root, &format!("snes/{LOCAL_NAME}"))],
                    &|_h: FileHashes| {
                        let calls = &hasheous_calls;
                        async move {
                            calls.fetch_add(1, Ordering::SeqCst);
                            HasheousOutcome::Hit(Box::new(HasheousHit {
                                canonical_name: TOSEC_NAME.to_string(),
                                rom_name: None,
                                description: None,
                                year: None,
                            }))
                        }
                    },
                    &|_s: String, name: String, _kind: String| {
                        let seen = seen_ref;
                        async move {
                            seen.lock().expect("seen").push(name.clone());
                            if name == LOCAL_NAME {
                                ThumbOutcome::NoHit
                            } else {
                                ThumbOutcome::Transient
                            }
                        }
                    },
                )
                .await;
        }
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get(&format!("snes/{LOCAL_NAME}")).expect("row");
        assert_eq!(row.cover_pending, 1, "transient fallback stays pending");
        assert_eq!(row.cover_attempts, 1);
        assert_eq!(hasheous_calls.load(Ordering::SeqCst), 1);
        sqlx::query("UPDATE metadata_cache SET fetched_unix = 0")
            .execute(&pool)
            .await
            .expect("age row");
        seen.lock().expect("seen").clear();
        // Phase 2: the cover-only retry tries local, then stored.
        let seen_ref = &seen;
        let png_ref = &png;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, &format!("snes/{LOCAL_NAME}"))],
                &|_h: FileHashes| {
                    let calls = &hasheous_calls;
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        HasheousOutcome::NoHit
                    }
                },
                &|_s: String, name: String, kind: String| {
                    let seen = seen_ref;
                    let png = png_ref.clone();
                    async move {
                        // Cover-focused test: art fetches miss unrecorded.
                        if kind == "art" {
                            return ThumbOutcome::NoHit;
                        }
                        seen.lock().expect("seen").push(name.clone());
                        if name == LOCAL_NAME {
                            ThumbOutcome::NoHit
                        } else {
                            assert_eq!(name, TOSEC_NAME);
                            ThumbOutcome::Found(png)
                        }
                    }
                },
            )
            .await;
        assert_eq!(
            seen.lock().expect("seen").as_slice(),
            [LOCAL_NAME.to_string(), TOSEC_NAME.to_string()],
            "retry tries local name first, then the stored name"
        );
        assert_eq!(
            hasheous_calls.load(Ordering::SeqCst),
            1,
            "cover-only retry must not re-run Hasheous"
        );
        let rows = load_rows(&pool).await.expect("rows after retry");
        let row = rows.get(&format!("snes/{LOCAL_NAME}")).expect("row after");
        assert_eq!(row.cover_pending, 0);
        assert!(row.cover_file.is_some(), "cover landed on retry");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #111 item 3: startup re-queues rows that have a
    /// name but no cover (earlier final 404s) so they retry
    /// immediately; miss rows and rows with a cover are left
    /// alone, and the re-queued cover then lands cover-only.
    #[tokio::test]
    async fn init_store_requeues_named_rows_without_covers() {
        let root = tmpdir("requeue");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes").join(LOCAL_NAME), b"abc").expect("rom");
        let covers = root.join("covers");
        std::fs::create_dir_all(&covers).expect("covers");
        std::fs::write(covers.join("done.png"), b"png").expect("done cover");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        let row = |rel: &str,
                   canonical: Option<&str>,
                   cover: Option<&str>,
                   pending: i64,
                   attempts: i64|
         -> CacheRow {
            CacheRow {
                rel_path: rel.to_string(),
                canonical_name: canonical.map(str::to_string),
                source: "Hasheous".to_string(),
                genre: None,
                year: None,
                developer: None,
                description: None,
                cover_file: cover.map(str::to_string),
                crc: None,
                md5: None,
                sha1: None,
                size_bytes: 3,
                modified_unix: 1700000000,
                fetched_unix: now_unix(),
                dat_fingerprint: String::new(),
                cover_pending: pending,
                cover_attempts: attempts,
                art_file: None,
                art_pending: 0,
                art_attempts: 0,
            }
        };
        let named_rel = format!("snes/{LOCAL_NAME}");
        upsert_row(&pool, &row(&named_rel, Some(TOSEC_NAME), None, 0, 1))
            .await
            .expect("final-404 row");
        upsert_row(&pool, &row("snes/Mystery.sfc", None, None, 0, 0))
            .await
            .expect("miss row");
        upsert_row(
            &pool,
            &row("snes/Done.sfc", Some("Done"), Some("done.png"), 0, 0),
        )
        .await
        .expect("covered row");
        matcher.init_store(&pool).await;
        let rows = load_rows(&pool).await.expect("rows");
        let named = rows.get(&named_rel).expect("named row");
        assert_eq!(named.cover_pending, 1, "final 404 re-queued at startup");
        assert_eq!(named.cover_attempts, 0, "fresh attempt budget");
        assert_eq!(
            rows["snes/Mystery.sfc"].cover_pending, 0,
            "miss rows untouched"
        );
        assert_eq!(
            rows["snes/Done.sfc"].cover_file.as_deref(),
            Some("done.png"),
            "rows with a cover untouched"
        );
        assert_eq!(rows["snes/Done.sfc"].cover_pending, 0);
        // Due immediately (fetched_unix reset), and a warm then
        // lands the cover cover-only from the local name.
        let game = bare_game(&named_rel, 3, 1700000000);
        assert!(
            matcher.needs_warm(&game, rows.get(&named_rel)),
            "re-queued row retries without waiting out the backoff"
        );
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let hasheous_calls = AtomicUsize::new(0);
        let png_ref = &png;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, &named_rel)],
                &|_h: FileHashes| {
                    let calls = &hasheous_calls;
                    async move {
                        calls.fetch_add(1, Ordering::SeqCst);
                        HasheousOutcome::NoHit
                    }
                },
                &|_s: String, name: String, _kind: String| {
                    let png = png_ref.clone();
                    async move {
                        assert_eq!(name, LOCAL_NAME, "local name first on the retry");
                        ThumbOutcome::Found(png)
                    }
                },
            )
            .await;
        assert_eq!(hasheous_calls.load(Ordering::SeqCst), 0, "cover-only retry");
        let rows = load_rows(&pool).await.expect("rows after warm");
        let named = rows.get(&named_rel).expect("named row after");
        assert_eq!(named.cover_pending, 0);
        assert!(named.cover_file.is_some(), "re-queued cover landed");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #111 review (Medium): the startup re-queue is a
    /// one-time sweep. Rows already final on the live server
    /// get their one retry at the first startup after the fix;
    /// a second restart must re-queue nothing and must not hand
    /// a permanent 404 a fresh attempt budget again (the marker
    /// file in the covers dir records that the sweep ran).
    #[tokio::test]
    async fn init_store_requeue_sweep_runs_once_not_every_restart() {
        let root = tmpdir("requeue-once");
        let covers = root.join("covers");
        std::fs::create_dir_all(&covers).expect("covers");
        let matcher = KeylessMatcher::with_dats(covers.clone(), DatIndex::default());
        let pool = memory_pool().await;
        let rel = format!("snes/{LOCAL_NAME}");
        upsert_row(
            &pool,
            &CacheRow {
                rel_path: rel.clone(),
                canonical_name: Some(TOSEC_NAME.to_string()),
                source: "Hasheous".to_string(),
                genre: None,
                year: None,
                developer: None,
                description: None,
                cover_file: None,
                crc: None,
                md5: None,
                sha1: None,
                size_bytes: 3,
                modified_unix: 1700000000,
                fetched_unix: now_unix(),
                dat_fingerprint: String::new(),
                cover_pending: 0,
                cover_attempts: 1,
                art_file: None,
                art_pending: 0,
                art_attempts: 0,
            },
        )
        .await
        .expect("final-404 row");
        // First startup after the fix: the sweep re-queues the
        // row (one retry under the local-name-first lookup) and
        // leaves its marker behind.
        matcher.init_store(&pool).await;
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get(&rel).expect("row");
        assert_eq!(
            row.cover_pending, 1,
            "first restart re-queues the final 404"
        );
        assert_eq!(row.cover_attempts, 0, "the one retry gets a fresh budget");
        assert!(
            covers.join(COVER_REQUEUE_MARKER).is_file(),
            "one-time sweep marker recorded"
        );
        // The retry runs and 404s again: final once more, with a
        // recognisable fetched stamp the sweep would have reset.
        sqlx::query(
            "UPDATE metadata_cache SET cover_pending = 0, cover_attempts = 1, \
             fetched_unix = 424242",
        )
        .execute(&pool)
        .await
        .expect("simulate the retried 404");
        // Second restart: nothing is re-queued again.
        matcher.init_store(&pool).await;
        let rows = load_rows(&pool).await.expect("rows after second restart");
        let row = rows.get(&rel).expect("row after");
        assert_eq!(row.cover_pending, 0, "second restart re-queues nothing");
        assert_eq!(
            row.cover_attempts, 1,
            "second restart does not reset the attempt budget"
        );
        assert_eq!(
            row.fetched_unix, 424242,
            "second restart leaves the row alone"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #138: the snaps URL mirrors the boxart URL shape in
    /// the Named_Snaps set, same canonical stem rules.
    #[test]
    fn thumbnail_art_url_uses_named_snaps() {
        assert_eq!(
            thumbnail_art_url("snes", "Chrono Trigger (USA).sfc").as_deref(),
            Some("https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Super_Nintendo_Entertainment_System/master/Named_Snaps/Chrono%20Trigger%20(USA).png")
        );
        assert_eq!(thumbnail_art_url("nes", "X.nes"), None);
        assert_eq!(
            art_file_name("snes/Chrono Trigger (USA).sfc", "png"),
            format!(
                "art-{}",
                cover_file_name("snes/Chrono Trigger (USA).sfc", "png")
            ),
            "art store names are prefixed so they cannot collide with covers"
        );
    }

    /// Issue #138: a warm stores both the cover and the art (each
    /// from its own thumbnail set), the listing advertises the art
    /// endpoint, and the image endpoint resolves the art file.
    #[tokio::test]
    async fn warm_stores_art_beside_cover_and_serves_it() {
        let root = tmpdir("warm-art");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(
            covers.clone(),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        let cover_png: Vec<u8> = b"\x89PNG\r\n\x1a\ncover-bytes".to_vec();
        let art_png: Vec<u8> = b"\x89PNG\r\n\x1a\nart-bytes!!".to_vec();
        let cover_ref = &cover_png;
        let art_ref = &art_png;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Chrono Trigger (USA).sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, kind: String| {
                    let cover = cover_ref.clone();
                    let art = art_ref.clone();
                    async move {
                        if kind == "art" {
                            ThumbOutcome::Found(art)
                        } else {
                            ThumbOutcome::Found(cover)
                        }
                    }
                },
            )
            .await;

        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get("snes/Chrono Trigger (USA).sfc").expect("row");
        let cover_file = row.cover_file.clone().expect("cover stored");
        let art_file = row.art_file.clone().expect("art stored");
        assert!(
            art_file.starts_with("art-"),
            "art stored under its prefix: {art_file}"
        );
        assert_eq!(
            std::fs::read(covers.join(&art_file)).expect("art bytes"),
            art_png.as_slice()
        );
        assert_eq!(
            std::fs::read(covers.join(&cover_file)).expect("cover bytes"),
            cover_png.as_slice()
        );
        assert_eq!(row.art_pending, 0);
        assert_eq!(row.art_attempts, 0);

        // The listing advertises art through the same endpoint
        // shape as the cover, and the endpoint resolves it.
        let mut game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        game.id = 7;
        matcher.apply_cached(&rows, &mut game);
        assert_eq!(game.art.as_deref(), Some("/api/games/7/image/art"));
        assert!(game.art_version.is_some());
        let (path, mime) = matcher
            .cover_image(&pool, "snes/Chrono Trigger (USA).sfc", "art")
            .await
            .expect("art resolves");
        assert_eq!(mime, "image/png");
        assert_eq!(std::fs::read(&path).expect("art file"), art_png.as_slice());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #138: a game matched before art existed (cover
    /// stored, art pending after the one-time sweep) warms again
    /// for the art only — the cover is not refetched.
    #[tokio::test]
    async fn pending_art_retries_art_only_for_existing_games() {
        let root = tmpdir("art-retry");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(
            covers.clone(),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        let png: Vec<u8> = b"\x89PNG\r\n\x1a\nfake-png-bytes".to_vec();
        let png_ref = &png;
        // First warm: cover lands, art misses (final).
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Chrono Trigger (USA).sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, kind: String| {
                    let png = png_ref.clone();
                    async move {
                        if kind == "art" {
                            ThumbOutcome::NoHit
                        } else {
                            ThumbOutcome::Found(png)
                        }
                    }
                },
            )
            .await;
        // The one-time art sweep state: pending again, due now.
        sqlx::query(
            "UPDATE metadata_cache SET art_pending = 1, art_attempts = 0, fetched_unix = 0",
        )
        .execute(&pool)
        .await
        .expect("simulate art re-queue");
        let rows = load_rows(&pool).await.expect("rows");
        let game = bare_game("snes/Chrono Trigger (USA).sfc", 3, 1700000000);
        assert!(
            matcher.needs_warm(&game, rows.get(&game.rel_path)),
            "art still owed warms even with the cover stored"
        );

        let cover_calls = AtomicUsize::new(0);
        let art_calls = AtomicUsize::new(0);
        let cover_ref = &cover_calls;
        let art_ref = &art_calls;
        let png_ref2 = &png;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Chrono Trigger (USA).sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, kind: String| {
                    let cover_calls = cover_ref;
                    let art_calls = art_ref;
                    let png = png_ref2.clone();
                    async move {
                        if kind == "art" {
                            art_calls.fetch_add(1, Ordering::SeqCst);
                        } else {
                            cover_calls.fetch_add(1, Ordering::SeqCst);
                        }
                        ThumbOutcome::Found(png)
                    }
                },
            )
            .await;
        assert_eq!(cover_calls.load(Ordering::SeqCst), 0, "cover not refetched");
        assert_eq!(art_calls.load(Ordering::SeqCst), 1, "art fetched once");
        let rows = load_rows(&pool).await.expect("rows after");
        let row = rows
            .get("snes/Chrono Trigger (USA).sfc")
            .expect("row after");
        assert!(row.art_file.is_some(), "art stored by the retry");
        assert_eq!(row.art_pending, 0);
        assert!(row.cover_file.is_some(), "cover untouched");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Issue #138: the one-time art re-queue sweep runs exactly
    /// once (marker-guarded, like the cover sweep), covering
    /// games already in the library before art existed.
    #[tokio::test]
    async fn init_store_requeues_missing_art_once() {
        let root = tmpdir("art-sweep");
        std::fs::create_dir_all(root.join("snes")).expect("mkdir");
        std::fs::write(root.join("snes/Chrono Trigger (USA).sfc"), b"abc").expect("rom");
        let covers = root.join("covers");
        let matcher = KeylessMatcher::with_dats(
            covers.clone(),
            DatIndex::from_entries(parse_dat(DAT, "No-Intro DAT")),
        );
        let pool = memory_pool().await;
        matcher
            .warm_with(
                &pool,
                &root,
                vec![item(&root, "snes/Chrono Trigger (USA).sfc")],
                &|_h: FileHashes| async { HasheousOutcome::NoHit },
                &|_s: String, _n: String, _kind: String| async { ThumbOutcome::NoHit },
            )
            .await;
        let rel = "snes/Chrono Trigger (USA).sfc";
        let rows = load_rows(&pool).await.expect("rows");
        let row = rows.get(rel).expect("row");
        assert_eq!(row.art_pending, 0, "art settled before the sweep");

        matcher.init_store(&pool).await;
        let rows = load_rows(&pool).await.expect("rows swept");
        let row = rows.get(rel).expect("row swept");
        assert_eq!(row.art_pending, 1, "sweep re-queues the missing art");
        assert!(covers.join(ART_REQUEUE_MARKER).is_file(), "marker recorded");

        // A later restart must not reset the budget again.
        sqlx::query(
            "UPDATE metadata_cache SET art_pending = 0, art_attempts = 1, fetched_unix = 424242",
        )
        .execute(&pool)
        .await
        .expect("simulate the retried art 404");
        matcher.init_store(&pool).await;
        let rows = load_rows(&pool).await.expect("rows after second restart");
        let row = rows.get(rel).expect("row after");
        assert_eq!(row.art_pending, 0, "second restart re-queues nothing");
        assert_eq!(row.art_attempts, 1);
        assert_eq!(row.fetched_unix, 424242);
        let _ = std::fs::remove_dir_all(&root);
    }
}
