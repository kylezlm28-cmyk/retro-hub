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
use std::sync::Mutex;
use std::time::{Duration, Instant};

use retro_hub_core::Game;

use crate::metadata::MetadataEntry;

const API: &str = "https://www.wikidata.org/w/api.php";
const USER_AGENT: &str = "RetroHub/0.1 (self-hosted local server; wikidata metadata opt-in)";
const MIN_REQUEST_INTERVAL: Duration = Duration::from_millis(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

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
        }
    }

    #[cfg(test)]
    pub fn disabled() -> Self {
        OnlineProvider::new(false, PathBuf::new())
    }

    #[cfg(test)]
    pub fn enabled(&self) -> bool {
        self.enabled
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
        let mut changed = false;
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
                    eprintln!(
                        "metadata provider: transient failure, will retry on a later listing"
                    );
                }
            }
        }
        if changed {
            self.persist();
        }
    }

    /// Write the cache once, atomically (temp file + rename), so a
    /// crash mid-write cannot corrupt earlier results.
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

        // Second warm: only the transient game is retried; the
        // cached hit and cached miss are not refetched.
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
