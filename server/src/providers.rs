//! Opt-in, no-account online metadata (issue #21 phase 2).
//!
//! Off by default (`RETRO_HUB_METADATA_ONLINE=1` to enable). The
//! only wired provider is Wikidata:
//! - Data licence: CC0 1.0 — no rights reserved, attribution not
//!   required (https://www.wikidata.org/wiki/Wikidata:Licensing).
//! - Anonymous API reads need no account or key; clients must send
//!   a descriptive User-Agent and respect rate limits
//!   (https://meta.wikimedia.org/wiki/User-Agent_policy). We send
//!   ours, throttle to one request per 300 ms, and cache results
//!   on disk, so repeat listings stay offline. Note: enabling this
//!   sends each game title that needs facts to wikidata.org.
//!
//! Facts only (genre/developer/year/description): no images, since
//! image licences vary per file on Wikimedia Commons. The list
//! endpoint never waits on the network: it serves the sidecar plus
//! whatever is already cached, and warming runs in a background
//! task. Only a confirmed "no such video game" search is cached as
//! a miss; offline/5xx/timeout/parse failures stay uncached so a
//! later listing retries. The local sidecar always wins: online
//! fills only empty fields. Downloads never depend on this.
//!
//! Deliberately NOT wired (each needs an owner decision on
//! licensing/accounts): libretro-thumbnails reports no licence at all
//! (repo metadata `license: null`, artwork sourced from
//! publishers/third parties), Wikipedia article text is
//! CC BY-SA (needs per-article attribution handling), and
//! ScreenScraper/IGDB need accounts.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use retro_hub_core::Game;

use crate::metadata::MetadataEntry;

const API: &str = "https://www.wikidata.org/w/api.php";
const USER_AGENT: &str = "RetroHub/0.1 (self-hosted local server; wikidata metadata opt-in)";
const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// After a batch hit a transient failure (offline, 429/5xx,
/// timeout), calm down this long before warming retries: while
/// offline every refresh would otherwise stack another warm task
/// and hammer the provider (issue #23).
const TRANSIENT_BACKOFF: Duration = Duration::from_secs(60);

/// One short description at most this many chars (char boundary safe).
const MAX_DESCRIPTION_CHARS: usize = 300;
/// Genre/developer labels are short by nature; cap defensively.
const MAX_LABEL_CHARS: usize = 80;

type CacheMap = HashMap<String, Option<MetadataEntry>>;

/// Outcome of one provider lookup. Only `NoHit` (a successful
/// search with no video-game result) may be cached as a miss;
/// `Transient` (offline, 5xx, timeout, rate limit, bad reply)
/// must never be persisted, or the game would never be retried.
enum FetchOutcome {
    Found(MetadataEntry),
    NoHit,
    Transient,
}

#[derive(Debug)]
pub struct OnlineProvider {
    enabled: bool,
    cache_path: PathBuf,
    cache: Mutex<CacheMap>,
    last_request: Mutex<Option<Instant>>,
    /// Single-flight guard (issue #23): at most one warm batch runs
    /// at a time, so refreshes cannot stack warmers (and two
    /// warmers can never write the cache `.tmp` file at once).
    warming: AtomicBool,
    /// Earliest instant a new warm batch may start after a batch
    /// hit a transient failure; `None` = no backoff.
    retry_after: Mutex<Option<Instant>>,
    retry_backoff: Duration,
    /// Test-only gate: when set, warming waits on it before
    /// fetching, so a test can prove the list endpoint never waits
    /// on the provider (issue #23). Always `None` in production.
    #[cfg(test)]
    warm_gate: Option<std::sync::Arc<tokio::sync::Notify>>,
}

/// Releases the single-flight guard on drop, including on an early
/// return or a panic inside the batch.
struct WarmingGuard<'a>(&'a AtomicBool);

impl Drop for WarmingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl OnlineProvider {
    /// Provider with its disk cache at `cache_path` (loaded if
    /// present; malformed cache = empty, never an error).
    pub fn new(enabled: bool, cache_path: PathBuf) -> Self {
        let cache = std::fs::read_to_string(&cache_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        OnlineProvider {
            enabled,
            cache_path,
            cache: Mutex::new(cache),
            last_request: Mutex::new(None),
            warming: AtomicBool::new(false),
            retry_after: Mutex::new(None),
            retry_backoff: TRANSIENT_BACKOFF,
            #[cfg(test)]
            warm_gate: None,
        }
    }

    /// Test-only provider whose warming blocks on `gate` before any
    /// fetch (issue #23): a listing that (incorrectly) waited on
    /// warming would hang, which the endpoint test detects.
    #[cfg(test)]
    pub fn with_warm_gate(
        enabled: bool,
        cache_path: PathBuf,
        gate: std::sync::Arc<tokio::sync::Notify>,
    ) -> Self {
        let mut provider = OnlineProvider::new(enabled, cache_path);
        provider.warm_gate = Some(gate);
        provider
    }

    /// True while a transient-failure backoff is still running.
    fn backing_off(&self) -> bool {
        self.retry_after
            .lock()
            .expect("retry lock")
            .is_some_and(|until| Instant::now() < until)
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        OnlineProvider::new(false, PathBuf::new())
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// This game's cached Wikidata entry, when enabled and the
    /// cache already holds a hit. Read-only provenance support
    /// (issue #85): mirrors the guard in `apply_cached` without
    /// touching the network or the game.
    pub fn cached_entry(&self, rel_path: &str) -> Option<MetadataEntry> {
        if !self.enabled {
            return None;
        }
        let cache = self.cache.lock().expect("cache lock");
        cache.get(rel_path).cloned().flatten()
    }

    /// Fill only the fields still empty on `game`, from the cache
    /// already in memory. Never touches the network; no-op when
    /// disabled or when the cache has nothing for this game.
    pub fn apply_cached(&self, game: &mut Game) {
        if !self.enabled {
            return;
        }
        let entry = {
            let cache = self.cache.lock().expect("cache lock");
            cache.get(&game.rel_path).cloned()
        };
        let Some(Some(entry)) = entry else { return };
        if game.genre.is_none() {
            game.genre = entry.genre.clone();
        }
        if game.year.is_none() {
            game.year = entry.year;
        }
        if game.developer.is_none() {
            game.developer = entry.developer.clone();
        }
        if game.description.is_none() {
            game.description = entry.description.clone();
        }
    }

    /// Whether warming should fetch this game in the background:
    /// enabled, some fact still missing, and no cache entry yet
    /// (a cached miss counts as decided and is not refetched).
    pub fn needs_warm(&self, game: &Game) -> bool {
        self.enabled
            && !self.backing_off()
            && !(game.genre.is_some()
                && game.year.is_some()
                && game.developer.is_some()
                && game.description.is_some())
            && !self
                .cache
                .lock()
                .expect("cache lock")
                .contains_key(&game.rel_path)
    }

    /// Warm the cache for `(rel_path, title)` pairs, one fetch at
    /// a time, persisting the whole cache once at the end.
    pub async fn warm(&self, items: Vec<(String, String)>) {
        self.warm_with(items, |title| fetch_wikidata(title, self))
            .await;
    }

    async fn warm_with<F, Fut>(&self, items: Vec<(String, String)>, fetch: F)
    where
        F: Fn(String) -> Fut,
        Fut: Future<Output = FetchOutcome>,
    {
        if !self.enabled {
            return;
        }
        // Single-flight (issue #23): a second batch while one is
        // running returns at once instead of stacking fetchers
        // that would also race on the cache `.tmp` write. The
        // guard is the chosen fix for the tmp race, so the tmp
        // name stays the fixed `<cache>.tmp`.
        if self.warming.swap(true, Ordering::AcqRel) {
            return;
        }
        let _guard = WarmingGuard(&self.warming);
        if self.backing_off() {
            return;
        }
        #[cfg(test)]
        if let Some(gate) = &self.warm_gate {
            gate.notified().await;
        }
        let mut changed = false;
        let mut transient = false;
        for (rel_path, title) in items {
            if self
                .cache
                .lock()
                .expect("cache lock")
                .contains_key(&rel_path)
            {
                continue;
            }
            match fetch(title).await {
                FetchOutcome::Found(entry) => {
                    self.cache
                        .lock()
                        .expect("cache lock")
                        .insert(rel_path, Some(entry));
                    changed = true;
                }
                FetchOutcome::NoHit => {
                    self.cache
                        .lock()
                        .expect("cache lock")
                        .insert(rel_path, None);
                    changed = true;
                }
                FetchOutcome::Transient => {
                    transient = true;
                    eprintln!(
                        "metadata provider: transient failure, will retry on a later listing"
                    );
                }
            }
        }
        // Back off after any transient failure in the batch; a
        // fully decided batch (hits/misses only) clears any older
        // backoff so the next listing warms right away.
        {
            let mut retry_after = self.retry_after.lock().expect("retry lock");
            *retry_after = transient.then(|| Instant::now() + self.retry_backoff);
        }
        if changed {
            self.persist();
        }
    }

    /// Write the cache once, atomically (temp file + rename), so a
    /// crash mid-write cannot corrupt earlier results. Only ever
    /// called from `warm_with`, whose single-flight guard keeps
    /// two writers off the fixed `.tmp` name (issue #23).
    fn persist(&self) {
        if self.cache_path.as_os_str().is_empty() {
            return;
        }
        let snapshot = self.cache.lock().expect("cache lock").clone();
        let Ok(text) = serde_json::to_string(&snapshot) else {
            return;
        };
        if let Some(parent) = self.cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = PathBuf::from(format!("{}.tmp", self.cache_path.display()));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &self.cache_path);
        }
    }

    /// Keep at most one request per MIN_REQUEST_INTERVAL.
    async fn throttle(&self) {
        let wait = {
            let mut last = self.last_request.lock().expect("throttle lock");
            let now = Instant::now();
            let wait = last
                .map(|t| MIN_REQUEST_INTERVAL.saturating_sub(now.duration_since(t)))
                .unwrap_or(Duration::ZERO);
            *last = Some(now + wait);
            wait
        };
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
    }
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .ok()
}

/// Err(()) = transient failure (offline, non-2xx, timeout, bad
/// JSON): the caller must not cache anything for this attempt.
async fn get_json(
    provider: &OnlineProvider,
    params: &[(&str, &str)],
) -> Result<serde_json::Value, ()> {
    provider.throttle().await;
    let response = client()
        .ok_or(())?
        .get(API)
        .query(params)
        .send()
        .await
        .map_err(|_| ())?;
    if !response.status().is_success() {
        eprintln!("metadata provider: wikidata answered {}", response.status());
        return Err(());
    }
    response.json().await.map_err(|_| ())
}

/// Search by exact title, fetch the first plausible video-game
/// entity's claims, then resolve genre/developer labels.
async fn fetch_wikidata(title: String, provider: &OnlineProvider) -> FetchOutcome {
    let search = match get_json(
        provider,
        &[
            ("action", "wbsearchentities"),
            ("format", "json"),
            ("language", "en"),
            ("type", "item"),
            ("limit", "3"),
            ("search", &title),
        ],
    )
    .await
    {
        Ok(v) => v,
        Err(()) => return FetchOutcome::Transient,
    };
    let (qid, description) = match pick_search_result(&search) {
        Ok(Some(pick)) => pick,
        Ok(None) => return FetchOutcome::NoHit,
        Err(()) => return FetchOutcome::Transient,
    };
    let claims_json = match get_json(
        provider,
        &[
            ("action", "wbgetentities"),
            ("format", "json"),
            ("props", "claims"),
            ("ids", &qid),
        ],
    )
    .await
    {
        Ok(v) => v,
        Err(()) => return FetchOutcome::Transient,
    };
    let Some(mut entry) = parse_claims(&claims_json, &qid, description) else {
        return FetchOutcome::Transient;
    };
    // Resolve the genre/developer entity ids to English labels.
    let mut ids: Vec<String> = Vec::new();
    if let Some(g) = &entry.genre {
        ids.push(g.clone());
    }
    if let Some(d) = &entry.developer {
        ids.push(d.clone());
    }
    if !ids.is_empty() {
        let joined = ids.join("|");
        let labels_json = match get_json(
            provider,
            &[
                ("action", "wbgetentities"),
                ("format", "json"),
                ("props", "labels"),
                ("languages", "en"),
                ("ids", &joined),
            ],
        )
        .await
        {
            Ok(v) => v,
            // Partial data must not be cached as final.
            Err(()) => return FetchOutcome::Transient,
        };
        let labels = parse_labels(&labels_json);
        if let Some(g) = entry.genre.as_deref() {
            entry.genre = labels.get(g).cloned();
        }
        if let Some(d) = entry.developer.as_deref() {
            entry.developer = labels.get(d).cloned();
        }
    }
    FetchOutcome::Found(entry)
}

/// First search hit whose English description reads like a video
/// game. Returns (Q id, description capped to one short text).
/// Err(()) = reply shape we cannot trust (transient);
/// Ok(None) = a well-formed search with no video-game hit.
fn pick_search_result(search: &serde_json::Value) -> Result<Option<(String, Option<String>)>, ()> {
    let results = search.get("search").and_then(|v| v.as_array()).ok_or(())?;
    for hit in results {
        let description = hit
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !description.to_ascii_lowercase().contains("video game") {
            continue;
        }
        let Some(id) = hit.get("id").and_then(|v| v.as_str()) else {
            return Err(());
        };
        let description = (!description.is_empty()).then(|| {
            description
                .chars()
                .take(MAX_DESCRIPTION_CHARS)
                .collect::<String>()
        });
        return Ok(Some((id.to_string(), description)));
    }
    Ok(None)
}

/// Year/genre/developer from one entity's claims. Genre and
/// developer stay as Q ids here; the caller resolves labels.
/// Year is the earliest publication date (P577). `None` when the
/// entity/claims are absent (treated as transient by the caller).
fn parse_claims(
    json: &serde_json::Value,
    qid: &str,
    description: Option<String>,
) -> Option<MetadataEntry> {
    let mut entry = MetadataEntry {
        description,
        ..Default::default()
    };
    let claims = json
        .pointer(&format!("/entities/{qid}/claims"))?
        .as_object()?;
    let values = |prop: &str| -> Vec<serde_json::Value> {
        claims
            .get(prop)
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|c| c.pointer("/mainsnak/datavalue/value").cloned())
                    .collect()
            })
            .unwrap_or_default()
    };
    entry.genre = values("P136")
        .first()
        .and_then(|v| v.as_str())
        .map(str::to_string);
    entry.developer = values("P178")
        .first()
        .and_then(|v| v.as_str())
        .map(str::to_string);
    entry.year = values("P577")
        .iter()
        .filter_map(|v| v.as_str())
        .filter_map(parse_year)
        .min();
    Some(entry)
}

fn parse_year(time: &str) -> Option<i64> {
    // Wikidata times look like "+2007-09-25T00:00:00Z".
    let digits = time.strip_prefix('+').unwrap_or(time);
    digits.split('-').next()?.parse().ok()
}

fn parse_labels(json: &serde_json::Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let Some(entities) = json.get("entities").and_then(|v| v.as_object()) else {
        return out;
    };
    for (id, entity) in entities {
        if let Some(label) = entity.pointer("/labels/en/value").and_then(|v| v.as_str()) {
            out.insert(
                id.clone(),
                label.chars().take(MAX_LABEL_CHARS).collect::<String>(),
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // Trimmed shapes of the live replies for Halo 3 (Q137802):
    // search hit description, P136/P178/P577 claims, labels call.
    const SEARCH: &str = r#"{"search":[
        {"id":"Q137802","description":"2007 video game for Xbox 360"},
        {"id":"Q999","description":"2007 film"}]}"#;
    const CLAIMS: &str = r#"{"entities":{"Q137802":{"claims":{
        "P136":[{"mainsnak":{"datavalue":{"value":"Q185029"}}}],
        "P178":[{"mainsnak":{"datavalue":{"value":"Q735267"}}}],
        "P577":[
            {"mainsnak":{"datavalue":{"value":"+2007-09-25T00:00:00Z"}}},
            {"mainsnak":{"datavalue":{"value":"+2007-09-26T00:00:00Z"}}},
            {"mainsnak":{"datavalue":{"value":"+2006-01-01T00:00:00Z"}}}]
    }}}}"#;
    const LABELS: &str = r#"{"entities":{
        "Q185029":{"labels":{"en":{"value":"first-person shooter"}}},
        "Q735267":{"labels":{"en":{"value":"Bungie"}}}}}"#;

    #[test]
    fn search_picks_the_video_game_hit_not_the_film() {
        let search: serde_json::Value = serde_json::from_str(SEARCH).expect("json");
        let (qid, description) = pick_search_result(&search)
            .expect("well-formed")
            .expect("pick");
        assert_eq!(qid, "Q137802");
        assert_eq!(description.as_deref(), Some("2007 video game for Xbox 360"));

        let none: serde_json::Value =
            serde_json::from_str(r#"{"search":[{"id":"Q1","description":"a novel"}]}"#)
                .expect("json");
        assert_eq!(pick_search_result(&none).expect("well-formed"), None);
        let empty: serde_json::Value = serde_json::from_str(r#"{"search":[]}"#).expect("json");
        assert_eq!(pick_search_result(&empty).expect("well-formed"), None);
        // A malformed reply is transient, not a cacheable miss.
        let broken: serde_json::Value = serde_json::from_str(r#"{"error":"bad"}"#).expect("json");
        assert!(pick_search_result(&broken).is_err());
    }

    #[test]
    fn claims_parse_earliest_year_and_ids_then_labels_resolve() {
        let claims: serde_json::Value = serde_json::from_str(CLAIMS).expect("json");
        let mut entry =
            parse_claims(&claims, "Q137802", Some("2007 video game".to_string())).expect("entry");
        assert_eq!(entry.year, Some(2006), "earliest P577 wins");
        assert_eq!(entry.genre.as_deref(), Some("Q185029"));
        assert_eq!(entry.developer.as_deref(), Some("Q735267"));
        assert_eq!(entry.cover, None);
        assert_eq!(entry.art, None);
        assert!(parse_claims(&claims, "Qmissing", None).is_none());

        let labels_json: serde_json::Value = serde_json::from_str(LABELS).expect("json");
        let labels = parse_labels(&labels_json);
        if let Some(g) = entry.genre.clone() {
            entry.genre = labels.get(&g).cloned();
        }
        if let Some(d) = entry.developer.clone() {
            entry.developer = labels.get(&d).cloned();
        }
        assert_eq!(entry.genre.as_deref(), Some("first-person shooter"));
        assert_eq!(entry.developer.as_deref(), Some("Bungie"));
    }

    #[test]
    fn labels_are_capped_to_a_short_length() {
        let long = "x".repeat(200);
        let json = serde_json::json!({"entities": {"Q1": {"labels": {"en": {"value": long}}}}});
        let labels = parse_labels(&json);
        assert_eq!(labels["Q1"].chars().count(), MAX_LABEL_CHARS);
    }

    #[test]
    fn year_parses_wikidata_times() {
        assert_eq!(parse_year("+2007-09-25T00:00:00Z"), Some(2007));
        assert_eq!(parse_year("1998-05-01T00:00:00Z"), Some(1998));
        assert_eq!(parse_year("not-a-date"), None);
    }

    fn bare_game() -> Game {
        Game {
            id: 7,
            system_id: "xbox360".to_string(),
            title: "Full".to_string(),
            rel_path: "xbox360/Full.iso".to_string(),
            kind: retro_hub_core::GameKind::File,
            size_bytes: 1,
            modified_unix: 0,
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

    #[test]
    fn disabled_provider_never_fills_fields() {
        let provider = OnlineProvider::disabled();
        assert!(!provider.enabled());
        let mut game = bare_game();
        provider.apply_cached(&mut game);
        assert_eq!(game.genre, None);
        assert_eq!(game.year, None);
        assert!(!provider.needs_warm(&game));
    }

    #[test]
    fn cached_entry_fills_only_missing_fields_sidecar_wins() {
        let dir = std::env::temp_dir().join(format!("retro-hub-provider-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cache_path = dir.join("wikidata-cache.json");
        std::fs::write(
            &cache_path,
            r#"{"xbox360/Full.iso": {"genre": "Shooter", "year": 2007,
                "developer": "Bungie", "description": "from cache"}}"#,
        )
        .expect("cache");
        let provider = OnlineProvider::new(true, cache_path);
        let mut game = bare_game();
        game.genre = Some("Sidecar Genre".to_string());
        provider.apply_cached(&mut game);
        assert_eq!(game.genre.as_deref(), Some("Sidecar Genre"), "sidecar wins");
        assert_eq!(game.year, Some(2007));
        assert_eq!(game.developer.as_deref(), Some("Bungie"));
        assert_eq!(game.description.as_deref(), Some("from cache"));
        assert!(!provider.needs_warm(&game), "cached entry needs no warming");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression (PR #22 review, Medium 1): a transient failure
    /// (offline/5xx/timeout) must NOT be persisted as a miss, or
    /// the game would never be retried. A confirmed no-hit SHOULD
    /// be cached, and warming writes the cache once per batch.
    #[tokio::test]
    async fn transient_failures_are_not_cached_but_confirmed_misses_are() {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-provider-warm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cache_path = dir.join("wikidata-cache.json");
        let provider = OnlineProvider::new(true, cache_path.clone());
        let calls = AtomicUsize::new(0);
        let items = vec![
            ("xbox360/Flaky.iso".to_string(), "Flaky".to_string()),
            ("xbox360/Found.iso".to_string(), "Found".to_string()),
            ("xbox360/Nope.iso".to_string(), "Nope".to_string()),
        ];
        provider
            .warm_with(items.clone(), |title| {
                let calls = &calls;
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    match title.as_str() {
                        "Found" => FetchOutcome::Found(MetadataEntry {
                            genre: Some("Puzzle".to_string()),
                            ..Default::default()
                        }),
                        "Nope" => FetchOutcome::NoHit,
                        _ => FetchOutcome::Transient,
                    }
                }
            })
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // On disk (written once, atomically): Found and the
        // confirmed miss are there; the transient one is not.
        let on_disk: CacheMap =
            serde_json::from_str(&std::fs::read_to_string(&cache_path).expect("cache file"))
                .expect("cache json");
        assert!(on_disk.contains_key("xbox360/Found.iso"));
        assert_eq!(on_disk.get("xbox360/Nope.iso"), Some(&None));
        assert!(
            !on_disk.contains_key("xbox360/Flaky.iso"),
            "transient failure must not be cached as a miss"
        );
        assert!(!cache_path.with_extension("json.tmp").exists());

        // Issue #23 backoff: the transient failure arms the retry
        // backoff, and an immediate second batch is turned away
        // without fetching anything.
        assert!(provider.backing_off(), "transient failure must arm backoff");
        provider
            .warm_with(items.clone(), |title| {
                let calls = &calls;
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    let _ = title;
                    FetchOutcome::Found(MetadataEntry::default())
                }
            })
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), 3, "backoff blocks the retry");

        // Backoff expired (simulated by clearing the deadline):
        // second warm retries only the transient game; the cached
        // hit and cached miss are not refetched.
        *provider.retry_after.lock().expect("retry lock") = None;
        provider
            .warm_with(items, |title| {
                let calls = &calls;
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(title, "Flaky", "only the uncached game is retried");
                    FetchOutcome::Found(MetadataEntry {
                        genre: Some("Action".to_string()),
                        ..Default::default()
                    })
                }
            })
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        let on_disk: CacheMap =
            serde_json::from_str(&std::fs::read_to_string(&cache_path).expect("cache file"))
                .expect("cache json");
        assert!(on_disk.contains_key("xbox360/Flaky.iso"));
        assert!(!provider.backing_off(), "a decided batch clears backoff");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Issue #23 regression: two concurrent warm batches must not
    /// both fetch. The fetch blocks on a barrier until the test
    /// arrives as the second party, so without the single-flight
    /// guard the second batch fetches too (calls == 2) and this
    /// test fails; with the guard it returns at once (calls == 1).
    #[tokio::test]
    async fn concurrent_warm_batches_are_single_flight() {
        let dir = std::env::temp_dir().join(format!(
            "retro-hub-provider-singleflight-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let provider =
            std::sync::Arc::new(OnlineProvider::new(true, dir.join("wikidata-cache.json")));
        let calls = std::sync::Arc::new(AtomicUsize::new(0));
        let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
        let items = vec![("xbox360/Blocked.iso".to_string(), "Blocked".to_string())];

        let make_fetch = {
            let calls = calls.clone();
            let barrier = barrier.clone();
            move |_title: String| {
                let calls = calls.clone();
                let barrier = barrier.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    barrier.wait().await;
                    FetchOutcome::Transient
                }
            }
        };
        let first = {
            let provider = provider.clone();
            let fetch = make_fetch.clone();
            let first_items = items.clone();
            tokio::spawn(async move { provider.warm_with(first_items, fetch).await })
        };
        // Wait until the first batch is inside its (blocked) fetch.
        for _ in 0..1000 {
            if calls.load(Ordering::SeqCst) >= 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "first batch must be fetching"
        );

        let second = {
            let provider = provider.clone();
            tokio::spawn(async move {
                provider.warm_with(items, make_fetch).await;
            })
        };
        // With the guard the second batch returns without fetching
        // (and without reaching the barrier). Without it, its
        // fetch trips the barrier and calls becomes 2.
        let _ = tokio::time::timeout(Duration::from_secs(5), second)
            .await
            .expect("second batch finishes promptly");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "single-flight guard must turn the second batch away"
        );
        // Release the first fetch and let its batch finish.
        barrier.wait().await;
        first.await.expect("first batch");
        assert!(!provider.warming.load(Ordering::SeqCst), "guard released");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Issue #23 regression: the cache write must stay atomic
    /// (temp file + rename). Blocking the `.tmp` path makes the
    /// persist fail, and the previous cache file must survive
    /// byte-for-byte; a direct write to the cache path would
    /// overwrite it and fail this test.
    #[tokio::test]
    async fn blocked_tmp_write_leaves_previous_cache_intact() {
        let dir =
            std::env::temp_dir().join(format!("retro-hub-provider-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let cache_path = dir.join("wikidata-cache.json");
        let seeded = r#"{"xbox360/Old.iso":null}"#;
        std::fs::write(&cache_path, seeded).expect("seed cache");
        // Occupy the temp path persist() writes to.
        let tmp = PathBuf::from(format!("{}.tmp", cache_path.display()));
        std::fs::create_dir_all(&tmp).expect("tmp blocker dir");

        let provider = OnlineProvider::new(true, cache_path.clone());
        provider
            .warm_with(
                vec![("xbox360/New.iso".to_string(), "New".to_string())],
                |_title| async {
                    FetchOutcome::Found(MetadataEntry {
                        genre: Some("Puzzle".to_string()),
                        ..Default::default()
                    })
                },
            )
            .await;

        assert_eq!(
            std::fs::read_to_string(&cache_path).expect("cache file"),
            seeded,
            "atomic persist must not clobber the cache when the tmp write fails"
        );
        assert!(tmp.is_dir(), "blocker dir untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
