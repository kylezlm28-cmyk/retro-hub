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
//!   (including misses) on disk, so repeat listings stay offline.
//!
//! Facts only (genre/developer/year/description): no images, since
//! image licences vary per file on Wikimedia Commons. Anything
//! failing — offline, timeout, no match, odd reply — quietly
//! leaves the game without data; downloads never depend on this.
//! The local sidecar always wins: online fills only empty fields.
//!
//! Deliberately NOT wired (listed in the PR as "needs Caio
//! decision"): libretro-thumbnails reports no licence at all
//! (repo metadata `license: null`, artwork sourced from
//! publishers/third parties), Wikipedia article text is
//! CC BY-SA (needs per-article attribution handling), and
//! ScreenScraper/IGDB need accounts.

use std::collections::HashMap;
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

#[derive(Debug)]
pub struct OnlineProvider {
    enabled: bool,
    cache_path: PathBuf,
    cache: Mutex<HashMap<String, Option<MetadataEntry>>>,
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

    /// Fill only the fields still empty on `game`. No-op when
    /// disabled or when everything is already present.
    pub async fn fill_missing(&self, game: &mut Game) {
        if !self.enabled {
            return;
        }
        if game.genre.is_some()
            && game.year.is_some()
            && game.developer.is_some()
            && game.description.is_some()
        {
            return;
        }
        let entry = match self.cached_entry(&game.rel_path) {
            CacheHit::Found(entry) => entry,
            CacheHit::Miss => match fetch_wikidata(&game.title, self).await {
                Some(entry) => {
                    self.store(&game.rel_path, Some(entry.clone()));
                    Some(entry)
                }
                None => {
                    self.store(&game.rel_path, None);
                    None
                }
            },
        };
        let Some(entry) = entry else { return };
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

    fn cached_entry(&self, rel_path: &str) -> CacheHit {
        match self.cache.lock().expect("cache lock").get(rel_path) {
            Some(entry) => CacheHit::Found(entry.clone()),
            None => CacheHit::Miss,
        }
    }

    fn store(&self, rel_path: &str, entry: Option<MetadataEntry>) {
        let snapshot = {
            let mut cache = self.cache.lock().expect("cache lock");
            cache.insert(rel_path.to_string(), entry);
            cache.clone()
        };
        if self.cache_path.as_os_str().is_empty() {
            return;
        }
        if let Some(parent) = self.cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string(&snapshot) {
            let _ = std::fs::write(&self.cache_path, text);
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

enum CacheHit {
    Found(Option<MetadataEntry>),
    Miss,
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .ok()
}

async fn get_json(provider: &OnlineProvider, params: &[(&str, &str)]) -> Option<serde_json::Value> {
    provider.throttle().await;
    let response = client()?.get(API).query(params).send().await.ok()?;
    if !response.status().is_success() {
        eprintln!("metadata provider: wikidata answered {}", response.status());
        return None;
    }
    response.json().await.ok()
}

/// Search by exact title, fetch the first plausible video-game
/// entity's claims, then resolve genre/developer labels. Any step
/// failing yields `None` (the game simply shows without data).
async fn fetch_wikidata(title: &str, provider: &OnlineProvider) -> Option<MetadataEntry> {
    let search = get_json(
        provider,
        &[
            ("action", "wbsearchentities"),
            ("format", "json"),
            ("language", "en"),
            ("type", "item"),
            ("limit", "3"),
            ("search", title),
        ],
    )
    .await?;
    let (qid, description) = pick_search_result(&search)?;
    let claims_json = get_json(
        provider,
        &[
            ("action", "wbgetentities"),
            ("format", "json"),
            ("props", "claims"),
            ("ids", &qid),
        ],
    )
    .await?;
    let mut entry = parse_claims(&claims_json, &qid, description);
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
        if let Some(labels_json) = get_json(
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
            let labels = parse_labels(&labels_json);
            if let Some(g) = entry.genre.as_deref() {
                entry.genre = labels.get(g).cloned();
            }
            if let Some(d) = entry.developer.as_deref() {
                entry.developer = labels.get(d).cloned();
            }
        } else {
            // Unresolved Q ids are worse than nothing.
            entry.genre = None;
            entry.developer = None;
        }
    }
    Some(entry)
}

/// First search hit whose English description reads like a video
/// game. Returns (Q id, description capped to one short text).
fn pick_search_result(search: &serde_json::Value) -> Option<(String, Option<String>)> {
    let results = search.get("search")?.as_array()?;
    for hit in results {
        let description = hit
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !description.to_ascii_lowercase().contains("video game") {
            continue;
        }
        let id = hit.get("id")?.as_str()?.to_string();
        let description = (!description.is_empty()).then(|| {
            description
                .chars()
                .take(MAX_DESCRIPTION_CHARS)
                .collect::<String>()
        });
        return Some((id, description));
    }
    None
}

/// Year/genre/developer from one entity's claims. Genre and
/// developer stay as Q ids here; the caller resolves labels.
/// Year is the earliest publication date (P577).
fn parse_claims(json: &serde_json::Value, qid: &str, description: Option<String>) -> MetadataEntry {
    let mut entry = MetadataEntry {
        description,
        ..Default::default()
    };
    let Some(claims) = json
        .pointer(&format!("/entities/{qid}/claims"))
        .and_then(|v| v.as_object())
    else {
        return entry;
    };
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
    entry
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
            out.insert(id.clone(), label.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (qid, description) = pick_search_result(&search).expect("pick");
        assert_eq!(qid, "Q137802");
        assert_eq!(description.as_deref(), Some("2007 video game for Xbox 360"));

        let none: serde_json::Value =
            serde_json::from_str(r#"{"search":[{"id":"Q1","description":"a novel"}]}"#)
                .expect("json");
        assert!(pick_search_result(&none).is_none());
        let empty: serde_json::Value = serde_json::from_str(r#"{"search":[]}"#).expect("json");
        assert!(pick_search_result(&empty).is_none());
    }

    #[test]
    fn claims_parse_earliest_year_and_ids_then_labels_resolve() {
        let claims: serde_json::Value = serde_json::from_str(CLAIMS).expect("json");
        let mut entry = parse_claims(&claims, "Q137802", Some("2007 video game".to_string()));
        assert_eq!(entry.year, Some(2006), "earliest P577 wins");
        assert_eq!(entry.genre.as_deref(), Some("Q185029"));
        assert_eq!(entry.developer.as_deref(), Some("Q735267"));
        assert_eq!(entry.cover, None);
        assert_eq!(entry.art, None);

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
        }
    }

    #[tokio::test]
    async fn disabled_provider_never_touches_the_network_or_fields() {
        let provider = OnlineProvider::disabled();
        assert!(!provider.enabled());
        let mut game = bare_game();
        provider.fill_missing(&mut game).await;
        assert_eq!(game.genre, None);
        assert_eq!(game.year, None);
    }

    #[tokio::test]
    async fn cached_entry_fills_only_missing_fields_sidecar_wins() {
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
        provider.fill_missing(&mut game).await;
        assert_eq!(game.genre.as_deref(), Some("Sidecar Genre"), "sidecar wins");
        assert_eq!(game.year, Some(2007));
        assert_eq!(game.developer.as_deref(), Some("Bungie"));
        assert_eq!(game.description.as_deref(), Some("from cache"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
