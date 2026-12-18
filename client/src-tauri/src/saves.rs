//! RetroArch save sync (issue #6, slice 1).
//!
//! Before a RetroArch launch the client compares the local save
//! files with the server's latest version: unchanged local saves
//! are replaced by the server copy, and when both sides changed,
//! both copies are kept and the newest by timestamp is used (the
//! other copy stays on the server and, locally, in a backup
//! folder). After the emulator exits, changed saves are uploaded
//! as a new version. Play is never blocked by the network: when
//! the server cannot be reached the local save is used and the
//! upload is retried on a later close.
//!
//! Save files are found where RetroArch writes them by default,
//! beside the executable (`saves/<game>.srm`, `states/<game>.state`
//! and `.state.auto`). Launch arguments are not touched in this
//! slice; Xenia saves wait for a real Windows run.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::Digest;
use tauri::{AppHandle, Emitter};

use retro_hub_core::{SaveCommitRequest, SaveCommitResponse, SaveFileInfo, SaveManifest};

use crate::config::ClientConfig;
use crate::launch;

const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Pre-launch sync must not stall Play (issue #77): a black-holed
/// server gets a short connect timeout, and the head fetch (the
/// gatekeeper request) gets a short total timeout. A timeout
/// falls back to the local save with the offline notice.
pub const SYNC_CONNECT_TIMEOUT_SECS: u64 = 3;
pub const SYNC_FETCH_TIMEOUT_SECS: u64 = 3;
/// Local conflict backups are capped per game (issue #77):
/// oldest first, by total size and by age.
pub const BACKUP_MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
pub const BACKUP_MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveNotice {
    pub message: String,
}

/// One save file at snapshot time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFileState {
    pub sha256: String,
    pub size_bytes: u64,
    pub mtime_unix: i64,
}

/// Save files by name (`game.srm`, `game.state`, ...).
pub type Snapshot = BTreeMap<String, SaveFileState>;

/// What the multiplayer of local and server saves says to do
/// before launching (issue #6, slice 1: no dialog yet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Play with the local files as they are.
    PlayLocal,
    /// Local is unchanged since the last sync: take the server copy.
    DownloadRemote,
    /// Both sides changed and the local save is newest.
    ConflictLocal,
    /// Both sides changed and the server save is newest.
    ConflictRemote,
}

/// Play was stopped at the save-conflict dialog by the player
/// cancelling: nothing was written or uploaded, and the game
/// was not launched. The frontend recognises this marker and
/// goes back to the shelf instead of showing a failure.
pub const CONFLICT_CANCELLED: &str = "save conflict cancelled: game not started";

/// The player's answer in the conflict dialog (issue #6, slice
/// 2). Parsed from the frontend's plain string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Local,
    Remote,
    Latest,
    Cancel,
}

pub fn parse_conflict_choice(text: &str) -> Result<ConflictChoice, String> {
    match text {
        "local" => Ok(ConflictChoice::Local),
        "remote" => Ok(ConflictChoice::Remote),
        "latest" => Ok(ConflictChoice::Latest),
        "cancel" => Ok(ConflictChoice::Cancel),
        other => Err(format!("unknown save conflict choice: {other}")),
    }
}

/// Which side a choice plays with. "Latest" is the one-press
/// shortcut: newest by timestamp, ties keep this PC's save (no
/// silent overwrite of the local copy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedSide {
    Local,
    Remote,
    Cancel,
}

pub fn resolve_choice(
    choice: ConflictChoice,
    local_newest_unix: i64,
    remote_played_unix: i64,
) -> ResolvedSide {
    match choice {
        ConflictChoice::Local => ResolvedSide::Local,
        ConflictChoice::Remote => ResolvedSide::Remote,
        ConflictChoice::Cancel => ResolvedSide::Cancel,
        ConflictChoice::Latest => {
            if local_newest_unix >= remote_played_unix {
                ResolvedSide::Local
            } else {
                ResolvedSide::Remote
            }
        }
    }
}

/// What the conflict dialog shows (issue #6, slice 2): both
/// sides with the machine that saved them and when. Machine ids
/// are random per install; the frontend shows this PC as such
/// and shortens the other PC's id for display.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConflictPrompt {
    pub game_id: i64,
    pub title: String,
    pub local_machine_id: String,
    pub local_played_unix: i64,
    pub local_latest: bool,
    pub remote_machine_id: String,
    pub remote_version: i64,
    pub remote_played_unix: i64,
    pub remote_latest: bool,
}

struct PendingConflict {
    tx: Option<tokio::sync::oneshot::Sender<ConflictChoice>>,
}

static PENDING_CONFLICT: std::sync::Mutex<Option<PendingConflict>> = std::sync::Mutex::new(None);

fn pending_lock() -> std::sync::MutexGuard<'static, Option<PendingConflict>> {
    PENDING_CONFLICT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Park the sender prepare() will await. A new prompt replaces
/// any unanswered one; the old receiver then resolves as Cancel
/// (its sender was dropped), so Play can never hang on a stale
/// dialog.
fn register_pending_conflict() -> tokio::sync::oneshot::Receiver<ConflictChoice> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    *pending_lock() = Some(PendingConflict { tx: Some(tx) });
    rx
}

/// Answer the waiting prompt (the `resolve_save_conflict`
/// command). Takes the sender out so a second answer fails
/// plainly instead of racing the first.
pub fn resolve_conflict(choice: ConflictChoice) -> Result<(), String> {
    let tx = {
        let mut pending = pending_lock();
        pending
            .as_mut()
            .and_then(|p| p.tx.take())
            .ok_or_else(|| "no save conflict is waiting".to_string())?
    };
    tx.send(choice)
        .map_err(|_| "save conflict already answered".to_string())
}

/// How long Play waits for a conflict pick before resolving as
/// Cancel. The dialog normally answers in seconds, but if the
/// frontend listener never registered (or the dialog is lost),
/// Play must not hang forever behind it: cancelling writes and
/// uploads nothing and launches nothing, so timing out is the
/// safe outcome.
const CONFLICT_ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

async fn await_conflict_choice(
    rx: tokio::sync::oneshot::Receiver<ConflictChoice>,
    timeout: Duration,
) -> ConflictChoice {
    match tokio::time::timeout(timeout, rx).await {
        Ok(Ok(choice)) => choice,
        // Sender dropped (dialog gone, app exiting) or timeout:
        // resolve as Cancel.
        _ => ConflictChoice::Cancel,
    }
}

async fn ask_conflict(app: &AppHandle, prompt: &SaveConflictPrompt) -> ConflictChoice {
    let rx = register_pending_conflict();
    let _ = app.emit("save-conflict", prompt.clone());
    await_conflict_choice(rx, CONFLICT_ANSWER_TIMEOUT).await
}

/// The last server version this install synced with, persisted
/// next to the other client state so the next launch can tell
/// what changed where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    pub machine_id: String,
    pub version: i64,
    pub played_unix: i64,
    pub hashes: BTreeMap<String, String>,
}

impl SyncState {
    pub fn from_manifest(manifest: &SaveManifest) -> Self {
        SyncState {
            machine_id: manifest.machine_id.clone(),
            version: manifest.version,
            played_unix: manifest.played_unix,
            hashes: manifest
                .files
                .iter()
                .map(|f| (f.name.clone(), f.sha256.clone()))
                .collect(),
        }
    }

    pub fn is_same_as(&self, manifest: &SaveManifest) -> bool {
        self.machine_id == manifest.machine_id && self.version == manifest.version
    }

    pub fn load(path: &Path) -> Option<SyncState> {
        let text = fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn store(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create save state folder: {e}"))?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| format!("cannot encode save state: {e}"))?;
        fs::write(path, text).map_err(|e| format!("cannot write save state: {e}"))
    }
}

/// What to upload (or not) when the emulator exits.
#[derive(Debug, Clone)]
pub struct PendingUpload {
    pub game_id: i64,
    pub title: String,
    pub machine_id: String,
    pub retroarch_dir: PathBuf,
    pub target: PathBuf,
    /// Snapshot taken just before launch, after any pre-launch
    /// download was applied.
    pub before: Snapshot,
    /// Upload even when the files did not change during the
    /// session (we deliberately kept a local save over the
    /// server's, or the server lost its copies).
    pub force_upload: bool,
    pub sync_enabled: bool,
    pub state_dir: PathBuf,
}

/// Random hex id from time, pid, hostname and a counter: good
/// enough for a per install machine id (issue #6). The shared
/// pairing token identifies the household, not this PC.
pub fn random_hex_id() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_default();
    let seed = format!(
        "{}-{}-{}-{}-{}",
        nanos,
        std::process::id(),
        n,
        host,
        n.wrapping_mul(0x9e37)
    );
    let digest = sha2::Sha256::digest(seed.as_bytes());
    digest.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// Fill an empty machine id in `cfg` without touching disk. Returns
/// true when a fresh id was minted, so callers that already save the
/// config (pairing) can persist it in the same write (issue #178).
pub fn fill_machine_id(cfg: &mut ClientConfig) -> bool {
    if cfg.machine_id.trim().is_empty() {
        cfg.machine_id = random_hex_id();
        true
    } else {
        false
    }
}

/// Mint and persist this install's machine id on first use.
pub fn ensure_machine_id(app: &AppHandle, cfg: &mut ClientConfig) -> String {
    if fill_machine_id(cfg) {
        if let Ok(path) = crate::config_path(app) {
            if let Err(e) = cfg.save(&path) {
                eprintln!("saves: cannot persist machine id: {e}");
            }
        }
    }
    cfg.machine_id.clone()
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn sha256_of_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|e| format!("cannot read save: {e}"))?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("cannot read save: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// The files RetroArch writes for this game, by save name:
/// `saves/<stem>.srm` (+ `.sav`, the battery-save name some
/// cores use — melonDS included per its standalone heritage;
/// issue #26) and `states/<stem>.state[.auto]`, where the stem
/// is the launched file's name without its extension. An
/// absent `.sav` is simply not found, so no system's saves can
/// be missed silently over an extension guess.
pub fn candidate_files(retroarch_dir: &Path, target: &Path) -> Vec<(String, PathBuf)> {
    let Some(stem) = target.file_stem().and_then(|s| s.to_str()) else {
        return Vec::new();
    };
    if stem.is_empty() {
        return Vec::new();
    }
    vec![
        (
            format!("{stem}.srm"),
            retroarch_dir.join("saves").join(format!("{stem}.srm")),
        ),
        (
            format!("{stem}.sav"),
            retroarch_dir.join("saves").join(format!("{stem}.sav")),
        ),
        (
            format!("{stem}.state"),
            retroarch_dir.join("states").join(format!("{stem}.state")),
        ),
        (
            format!("{stem}.state.auto"),
            retroarch_dir
                .join("states")
                .join(format!("{stem}.state.auto")),
        ),
    ]
}

pub fn snapshot(retroarch_dir: &Path, target: &Path) -> Snapshot {
    let mut out = Snapshot::new();
    for (name, path) in candidate_files(retroarch_dir, target) {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(sha256) = sha256_of_file(&path) else {
            continue;
        };
        let mtime_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        out.insert(
            name,
            SaveFileState {
                sha256,
                size_bytes: meta.len(),
                mtime_unix,
            },
        );
    }
    out
}

/// One local save file as the read-only options sheet shows it
/// (issue #105): name, size and date only. Metadata comes from
/// `fs::metadata`; save contents are never read here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSaveFile {
    pub name: String,
    pub size_bytes: u64,
    pub mtime_unix: i64,
}

/// The game's save files that exist on this PC right now, newest
/// first (ties by name, so the order is stable). Read-only: this
/// never creates, writes or deletes anything (issue #105), unlike
/// the sync paths above which snapshot file contents.
pub fn local_saves_for(retroarch_dir: &Path, target: &Path) -> Vec<LocalSaveFile> {
    let mut out = Vec::new();
    for (name, path) in candidate_files(retroarch_dir, target) {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        out.push(LocalSaveFile {
            name,
            size_bytes: meta.len(),
            mtime_unix: meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        });
    }
    out.sort_by(|a, b| {
        b.mtime_unix
            .cmp(&a.mtime_unix)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// The file Play would hand the emulator for a cached game,
/// found by looking inside its cache folder: the same priority
/// as `launch::pick_launch_target` (an extracted `default.xex`,
/// else the first disc image, else the first file), without
/// needing the manifest. The `.last_used` marker Play leaves in
/// the folder is not a game file. Read-only.
pub fn cached_launch_target(cache_root: &Path, game_id: i64) -> Option<PathBuf> {
    let dir = cache_root.join(game_id.to_string());
    let mut files = Vec::new();
    collect_game_files(&dir, 0, &mut files);
    let base = |p: &Path| {
        p.file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default()
    };
    files
        .iter()
        .find(|p| base(p) == "default.xex")
        .or_else(|| {
            files.iter().find(|p| {
                let b = base(p);
                b.ends_with(".iso") || b.ends_with(".xex")
            })
        })
        .or_else(|| files.first())
        .cloned()
}

fn collect_game_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    // Cache game folders are shallow (manifest paths); cap the
    // walk so a hostile or stray tree cannot loop forever.
    if depth > 8 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_game_files(&path, depth + 1, out);
        } else if path.is_file() && path.file_name().map(|n| n != ".last_used").unwrap_or(true) {
            out.push(path);
        }
    }
}

fn hashes(snapshot: &Snapshot) -> BTreeMap<String, String> {
    snapshot
        .iter()
        .map(|(name, f)| (name.clone(), f.sha256.clone()))
        .collect()
}

fn newest_unix(snapshot: &Snapshot) -> i64 {
    snapshot.values().map(|f| f.mtime_unix).max().unwrap_or(0)
}

/// The pre-launch decision (issue #6, slice 1). Pure so every
/// case is tested without a server or an emulator.
pub fn decide(
    local: &Snapshot,
    remote: Option<&SaveManifest>,
    base: Option<&SyncState>,
) -> Decision {
    let Some(remote) = remote else {
        return Decision::PlayLocal;
    };
    if let Some(base) = base {
        if base.is_same_as(remote) {
            return Decision::PlayLocal;
        }
    }
    let local_hashes = hashes(local);
    let remote_hashes: BTreeMap<String, String> = remote
        .files
        .iter()
        .map(|f| (f.name.clone(), f.sha256.clone()))
        .collect();
    if local_hashes == remote_hashes {
        return Decision::PlayLocal;
    }
    let base_hashes: BTreeMap<String, String> = base.map(|b| b.hashes.clone()).unwrap_or_default();
    let local_changed = local_hashes != base_hashes;
    if !local_changed {
        return Decision::DownloadRemote;
    }
    if newest_unix(local) >= remote.played_unix {
        Decision::ConflictLocal
    } else {
        Decision::ConflictRemote
    }
}

pub fn needs_upload(before: &Snapshot, after: &Snapshot, force: bool) -> bool {
    force || hashes(before) != hashes(after)
}

fn dest_dir(retroarch_dir: &Path, name: &str) -> PathBuf {
    if name.ends_with(".srm") || name.ends_with(".sav") {
        retroarch_dir.join("saves")
    } else {
        retroarch_dir.join("states")
    }
}

/// Write downloaded files into RetroArch's folders. Every hash is
/// verified before anything is written, and each file lands via a
/// `.part` rename, so a bad download never replaces a good save.
pub fn apply_remote_files(
    retroarch_dir: &Path,
    files: &[(SaveFileInfo, Vec<u8>)],
) -> Result<(), String> {
    for (info, bytes) in files {
        let digest = sha2::Sha256::digest(bytes);
        let actual: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        if actual != info.sha256.to_ascii_lowercase() || bytes.len() as u64 != info.size_bytes {
            return Err(format!(
                "downloaded save {} did not match the server copy",
                info.name
            ));
        }
        if name_is_unsafe(&info.name) {
            return Err(format!("unsafe save name from server: {}", info.name));
        }
    }
    for (info, bytes) in files {
        let dir = dest_dir(retroarch_dir, &info.name);
        fs::create_dir_all(&dir).map_err(|e| format!("cannot create saves folder: {e}"))?;
        let part = dir.join(format!("{}.part", info.name));
        let dest = dir.join(&info.name);
        fs::write(&part, bytes).map_err(|e| format!("cannot write save: {e}"))?;
        fs::rename(&part, &dest).map_err(|e| format!("cannot store save: {e}"))?;
    }
    Ok(())
}

fn name_is_unsafe(name: &str) -> bool {
    name.is_empty() || name.contains(['/', '\\', ':']) || name == "." || name == ".."
}

fn backup_local(
    backup_root: &Path,
    game_id: i64,
    machine_id: &str,
    retroarch_dir: &Path,
    target: &Path,
) -> usize {
    let stamp = format!("{}-{}", now_unix(), machine_id);
    let dir = backup_root.join(game_id.to_string()).join(stamp);
    let mut copied = 0;
    for (name, path) in candidate_files(retroarch_dir, target) {
        if path.is_file()
            && fs::create_dir_all(&dir).is_ok()
            && fs::copy(&path, dir.join(&name)).is_ok()
        {
            copied += 1;
        }
    }
    if copied > 0 {
        // Issue #77: backups accumulate on every both-sides-changed
        // conflict, so prune this game oldest-first to the size
        // and age caps. The backup just written is never pruned.
        prune_backups_with_limits(
            backup_root,
            game_id,
            BACKUP_MAX_TOTAL_BYTES,
            BACKUP_MAX_AGE_SECS,
            now_unix(),
            Some(&dir),
        );
    }
    copied
}

/// Back up this PC's save files and check the copy is complete:
/// every candidate file that exists locally must have been
/// copied. The remote save may only replace the local files
/// after this passes (issue #6 slice 2 review); a failed or
/// short backup stops the remote apply, because overwriting
/// would lose the only copy of this PC's progress. No local
/// files means nothing can be lost, so it passes.
fn backup_complete(
    backup_root: &Path,
    game_id: i64,
    machine_id: &str,
    retroarch_dir: &Path,
    target: &Path,
) -> bool {
    let expected = candidate_files(retroarch_dir, target)
        .iter()
        .filter(|(_, path)| path.is_file())
        .count();
    backup_local(backup_root, game_id, machine_id, retroarch_dir, target) >= expected
}

fn dir_total_bytes(dir: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                total += dir_total_bytes(&path);
            } else if let Ok(meta) = fs::metadata(&path) {
                total += meta.len();
            }
        }
    }
    total
}

/// Delete this game's conflict backups oldest-first while they
/// exceed the total size cap or the age cap. Backup folders are
/// named `<unix>-<machine>`; anything unparseable falls back to
/// the folder's own mtime. `keep` (the backup just written) is
/// never deleted. Returns how many folders were removed.
fn prune_backups_with_limits(
    backup_root: &Path,
    game_id: i64,
    max_total_bytes: u64,
    max_age_secs: i64,
    now: i64,
    keep: Option<&Path>,
) -> usize {
    let game_dir = backup_root.join(game_id.to_string());
    let Ok(entries) = fs::read_dir(&game_dir) else {
        return 0;
    };
    let mut backups: Vec<(i64, PathBuf, u64)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let stamp = name
            .split('-')
            .next()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or_else(|| {
                fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            });
        let size = dir_total_bytes(&path);
        backups.push((stamp, path, size));
    }
    backups.sort_by_key(|(stamp, _, _)| *stamp);
    let mut total: u64 = backups.iter().map(|(_, _, size)| *size).sum();
    let mut removed = 0;
    for (stamp, path, size) in &backups {
        if keep.is_some_and(|k| k == path) {
            continue;
        }
        if (now - *stamp > max_age_secs || total > max_total_bytes)
            && fs::remove_dir_all(path).is_ok()
        {
            total = total.saturating_sub(*size);
            removed += 1;
        }
    }
    removed
}

fn emit_notice(app: &AppHandle, message: &str) {
    let _ = app.emit(
        "save-notice",
        SaveNotice {
            message: message.to_string(),
        },
    );
}

fn http_client() -> Result<reqwest::Client, String> {
    http_client_with(Duration::from_secs(10))
}

fn http_client_short() -> Result<reqwest::Client, String> {
    http_client_with(Duration::from_secs(SYNC_FETCH_TIMEOUT_SECS))
}

fn http_client_with(total: Duration) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(SYNC_CONNECT_TIMEOUT_SECS))
        .timeout(total)
        .build()
        .map_err(|e| format!("cannot create HTTP client: {e}"))
}

fn saves_url(cfg: &ClientConfig, game_id: i64) -> String {
    format!(
        "{}/api/games/{game_id}/saves",
        cfg.server_url.trim_end_matches('/')
    )
}

/// Latest server save: `Ok(None)` when the server has none (404).
async fn fetch_head(cfg: &ClientConfig, game_id: i64) -> Result<Option<SaveManifest>, String> {
    let response = http_client_short()?
        .get(saves_url(cfg, game_id))
        .bearer_auth(&cfg.token)
        .send()
        .await
        .map_err(|e| format!("server unreachable ({e})"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("server answered {}", response.status()));
    }
    response
        .json::<SaveManifest>()
        .await
        .map(Some)
        .map_err(|e| format!("bad save list from server ({e})"))
}

async fn download_all(
    cfg: &ClientConfig,
    manifest: &SaveManifest,
) -> Result<Vec<(SaveFileInfo, Vec<u8>)>, String> {
    let base = saves_url(cfg, manifest.game_id);
    download_with(cfg, manifest, |index| format!("{base}/latest/{index}")).await
}

/// Download the files of one exact kept version (history/restore,
/// issue #6): same caps and verification as `download_all`, with
/// the version addressed by machine + version instead of latest.
async fn download_version_files(
    cfg: &ClientConfig,
    manifest: &SaveManifest,
) -> Result<Vec<(SaveFileInfo, Vec<u8>)>, String> {
    let base = saves_url(cfg, manifest.game_id);
    let machine = &manifest.machine_id;
    let version = manifest.version;
    download_with(cfg, manifest, |index| {
        format!("{base}/versions/{machine}/{version}/{index}")
    })
    .await
}

async fn download_with<F: Fn(usize) -> String>(
    cfg: &ClientConfig,
    manifest: &SaveManifest,
    url_for: F,
) -> Result<Vec<(SaveFileInfo, Vec<u8>)>, String> {
    let client = http_client()?;
    let mut out = Vec::new();
    for (index, info) in manifest.files.iter().enumerate() {
        // Cap before and while downloading (issue #77), like the
        // ROM and image paths: a manifest claiming an oversize
        // file is refused without a request, and a body that grows
        // past the claimed size (or the hard cap) is aborted.
        if info.size_bytes > MAX_FILE_BYTES {
            return Err(format!("save {} is too large to download", info.name));
        }
        let url = url_for(index);
        let mut response = client
            .get(&url)
            .bearer_auth(&cfg.token)
            .send()
            .await
            .map_err(|e| format!("cannot download save ({e})"))?;
        if !response.status().is_success() {
            return Err(format!(
                "server refused save download ({})",
                response.status()
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("cannot read save download ({e})"))?
        {
            bytes.extend_from_slice(&chunk);
            if bytes.len() as u64 > MAX_FILE_BYTES || bytes.len() as u64 > info.size_bytes {
                return Err(format!(
                    "downloaded save {} is larger than the server claimed",
                    info.name
                ));
            }
        }
        out.push((info.clone(), bytes));
    }
    Ok(out)
}

async fn upload_version(
    cfg: &ClientConfig,
    machine_id: &str,
    game_id: i64,
    files: &[(String, PathBuf)],
    played_unix: i64,
) -> Result<SaveCommitResponse, String> {
    let client = http_client()?;
    let upload_id = random_hex_id();
    let mut infos = Vec::new();
    for (name, path) in files {
        let bytes = fs::read(path).map_err(|e| format!("cannot read save {name}: {e}"))?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(format!("save {name} is too large to upload"));
        }
        let digest = sha2::Sha256::digest(&bytes);
        let sha256: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let response = client
            .post(format!("{}/file", saves_url(cfg, game_id)))
            .bearer_auth(&cfg.token)
            .header("x-machine-id", machine_id)
            .header("x-upload-id", &upload_id)
            .header("x-save-name", name)
            .header("x-save-sha256", &sha256)
            .body(bytes.clone())
            .send()
            .await
            .map_err(|e| format!("cannot upload save ({e})"))?;
        if !response.status().is_success() {
            return Err(format!(
                "server refused save {name} ({})",
                response.status()
            ));
        }
        infos.push(SaveFileInfo {
            name: name.clone(),
            size_bytes: bytes.len() as u64,
            sha256,
        });
    }
    let request = SaveCommitRequest {
        machine_id: machine_id.to_string(),
        upload_id,
        played_unix,
        files: infos,
    };
    let response = client
        .post(format!("{}/commit", saves_url(cfg, game_id)))
        .bearer_auth(&cfg.token)
        .json(&request)
        .send()
        .await
        .map_err(|e| format!("cannot finish save upload ({e})"))?;
    if !response.status().is_success() {
        return Err(format!("server refused the save ({})", response.status()));
    }
    response
        .json::<SaveCommitResponse>()
        .await
        .map_err(|e| format!("bad answer from server ({e})"))
}

/// Every kept server version of a game (issue #6 history slice),
/// newest first. Errors plainly when the server cannot be
/// reached, so the UI can say so instead of showing an empty
/// history that looks like "no saves yet".
async fn fetch_versions(cfg: &ClientConfig, game_id: i64) -> Result<Vec<SaveManifest>, String> {
    let response = http_client_short()?
        .get(format!("{}/versions", saves_url(cfg, game_id)))
        .bearer_auth(&cfg.token)
        .send()
        .await
        .map_err(|e| format!("server unreachable ({e})"))?;
    if !response.status().is_success() {
        return Err(format!("server answered {}", response.status()));
    }
    response
        .json::<Vec<SaveManifest>>()
        .await
        .map_err(|e| format!("bad version list from server ({e})"))
}

/// One kept version as the options sheet shows it: when the save
/// was played, which PC made it (this PC when the machine id
/// matches ours), and its files.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveVersionView {
    pub machine_id: String,
    pub version: i64,
    pub played_unix: i64,
    pub is_this_pc: bool,
    pub files: Vec<SaveFileInfo>,
}

pub async fn fetch_version_views(
    cfg: &ClientConfig,
    machine_id: &str,
    game_id: i64,
) -> Result<Vec<SaveVersionView>, String> {
    let versions = fetch_versions(cfg, game_id).await?;
    Ok(versions
        .into_iter()
        .map(|m| SaveVersionView {
            is_this_pc: m.machine_id == machine_id,
            machine_id: m.machine_id,
            version: m.version,
            played_unix: m.played_unix,
            files: m.files,
        })
        .collect())
}

/// What a restore did, for the options sheet to report plainly.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    /// The restored save was uploaded as a new server version.
    pub uploaded: bool,
    /// That new version is the server's latest by timestamp.
    pub is_latest: bool,
    /// Local files backed up before the restore replaced them.
    pub backed_up: usize,
}

/// Restore one kept server version (issue #6 history slice).
/// Order is the safety contract: refuse while this game runs,
/// fetch the version list and download+verify every file first
/// (any offline, partial or mismatch failure leaves the local
/// files untouched), back up the current local save completely,
/// only then apply, and finally upload the applied save as a new
/// version through the normal upload path. Server history is
/// never rewritten; the commit may prune this machine's oldest
/// version under the 10-cap, but by then the restored bytes are
/// already safely local and uploaded as the newest version.
#[allow(clippy::too_many_arguments)]
pub async fn restore_version(
    cfg: &ClientConfig,
    machine_id: &str,
    game_id: i64,
    source_machine: &str,
    source_version: i64,
    retroarch_dir: &Path,
    target: &Path,
    state_dir: &Path,
    backup_root: &Path,
) -> Result<RestoreOutcome, String> {
    if launch::running_game_ids().contains(&game_id) {
        return Err("close the game before restoring a save".to_string());
    }
    // Untouched on any failure up to the apply: an unreachable
    // server or a partial download stops here.
    let versions = fetch_versions(cfg, game_id).await?;
    let manifest = versions
        .into_iter()
        .find(|m| m.machine_id == source_machine && m.version == source_version)
        .ok_or_else(|| "that save version is no longer on the server".to_string())?;
    if manifest.files.is_empty() {
        return Err("that save version has no files".to_string());
    }
    let files = download_version_files(cfg, &manifest).await?;

    // Back up the current local save completely before replacing
    // anything (same rule as the conflict dialog's remote side).
    let expected = candidate_files(retroarch_dir, target)
        .iter()
        .filter(|(_, path)| path.is_file())
        .count();
    let backed_up = backup_local(backup_root, game_id, machine_id, retroarch_dir, target);
    if backed_up < expected {
        return Err("could not back up the current save; nothing was restored".to_string());
    }
    apply_remote_files(retroarch_dir, &files)?;

    // Become a new version through the normal upload. A failure
    // here leaves the restored save local (and the old one
    // backed up): the next Play's sync sees both sides changed
    // and asks, so nothing is silently lost either way.
    let after = snapshot(retroarch_dir, target);
    let by_name: BTreeMap<String, PathBuf> =
        candidate_files(retroarch_dir, target).into_iter().collect();
    let upload_files: Vec<(String, PathBuf)> = after
        .keys()
        .filter_map(|name| by_name.get(name).map(|p| (name.clone(), p.clone())))
        .collect();
    let mut outcome = RestoreOutcome {
        uploaded: false,
        is_latest: false,
        backed_up,
    };
    if !upload_files.is_empty() {
        let played = newest_unix(&after).max(now_unix());
        match upload_version(cfg, machine_id, game_id, &upload_files, played).await {
            Ok(response) => {
                // Only a latest commit becomes the sync base
                // (#136 QA Low): storing a kept-but-not-latest
                // copy would make the next Play see local == base
                // and silently download the head over the just-
                // restored save. Keeping the pre-restore base
                // makes both sides look changed, so Play asks
                // through the conflict dialog instead.
                if response.is_latest {
                    let state = SyncState::from_manifest(&response.committed);
                    if let Err(e) = state.store(&state_path(state_dir, game_id)) {
                        eprintln!("saves: {e}");
                    }
                }
                outcome.uploaded = true;
                outcome.is_latest = response.is_latest;
            }
            Err(e) => {
                eprintln!("saves: restored save could not be uploaded: {e}");
            }
        }
    }
    Ok(outcome)
}

fn state_path(state_dir: &Path, game_id: i64) -> PathBuf {
    state_dir.join(format!("{game_id}.json"))
}

/// Run before a RetroArch launch: download the latest server
/// save when the local one is unchanged, or, when both sides
/// changed, stop and ask the player which save to play with
/// (issue #6, slice 2: the dialog blocks Play; cancelling stops
/// the launch with `CONFLICT_CANCELLED`). Any network failure
/// falls back to playing the local save.
#[allow(clippy::too_many_arguments)]
pub async fn prepare(
    app: &AppHandle,
    cfg: &mut ClientConfig,
    game_id: i64,
    title: &str,
    retroarch_dir: &Path,
    target: &Path,
    state_dir: &Path,
    backup_root: &Path,
) -> Result<PendingUpload, String> {
    let machine_id = ensure_machine_id(app, cfg);
    let sync_enabled = cfg.has_token();
    let path = state_path(state_dir, game_id);
    let base = SyncState::load(&path);
    let local = snapshot(retroarch_dir, target);
    let mut pending = PendingUpload {
        game_id,
        title: title.to_string(),
        machine_id: machine_id.clone(),
        retroarch_dir: retroarch_dir.to_path_buf(),
        target: target.to_path_buf(),
        before: local.clone(),
        force_upload: false,
        sync_enabled,
        state_dir: state_dir.to_path_buf(),
    };
    if !sync_enabled {
        return Ok(pending);
    }
    let remote = match fetch_head(cfg, game_id).await {
        Ok(remote) => remote,
        Err(e) => {
            emit_notice(
                app,
                &format!("Save sync is offline ({e}). Playing with this PC's save for {title}."),
            );
            return Ok(pending);
        }
    };
    match decide(&local, remote.as_ref(), base.as_ref()) {
        Decision::PlayLocal => {
            if let Some(remote) = &remote {
                let same_base = base.as_ref().is_some_and(|b| b.is_same_as(remote));
                if !same_base {
                    let remote_hashes: BTreeMap<String, String> = remote
                        .files
                        .iter()
                        .map(|f| (f.name.clone(), f.sha256.clone()))
                        .collect();
                    if hashes(&local) == remote_hashes {
                        let state = SyncState::from_manifest(remote);
                        if let Err(e) = state.store(&path) {
                            eprintln!("saves: {e}");
                        }
                    }
                }
            } else if base.is_some() {
                // The server has no copy but we synced before: put
                // ours back on the next close.
                pending.force_upload = !local.is_empty();
            }
            Ok(pending)
        }
        Decision::DownloadRemote => {
            let remote = remote.expect("decision needs a remote");
            match download_all(cfg, &remote).await {
                Ok(files) => match apply_remote_files(retroarch_dir, &files) {
                    Ok(()) => {
                        let state = SyncState::from_manifest(&remote);
                        if let Err(e) = state.store(&path) {
                            eprintln!("saves: {e}");
                        }
                        pending.before = snapshot(retroarch_dir, target);
                    }
                    Err(e) => {
                        emit_notice(app, &format!("Could not store the latest save for {title} ({e}). Playing with this PC's save."));
                    }
                },
                Err(e) => {
                    emit_notice(app, &format!("Could not download the latest save for {title} ({e}). Playing with this PC's save."));
                }
            }
            Ok(pending)
        }
        Decision::ConflictLocal | Decision::ConflictRemote => {
            // Both sides changed (issue #6, slice 2): Play stops
            // here until the player picks in the dialog. Nothing
            // is written, backed up or uploaded until they do;
            // cancelling returns the marker error and launches
            // nothing. The copy not chosen stays kept either way:
            // the other PC's save on the server, and this PC's in
            // the capped local backups when the remote side wins.
            let remote = remote.expect("decision needs a remote");
            let local_newest = newest_unix(&local);
            let prompt = SaveConflictPrompt {
                game_id,
                title: title.to_string(),
                local_machine_id: machine_id.clone(),
                local_played_unix: local_newest,
                local_latest: local_newest >= remote.played_unix,
                remote_machine_id: remote.machine_id.clone(),
                remote_version: remote.version,
                remote_played_unix: remote.played_unix,
                remote_latest: remote.played_unix > local_newest,
            };
            let choice = ask_conflict(app, &prompt).await;
            match resolve_choice(choice, local_newest, remote.played_unix) {
                ResolvedSide::Cancel => Err(CONFLICT_CANCELLED.to_string()),
                ResolvedSide::Local => {
                    emit_notice(
                        app,
                        &format!("{title} was played on two PCs. Both saves are kept; using this PC's save."),
                    );
                    pending.force_upload = true;
                    Ok(pending)
                }
                ResolvedSide::Remote => {
                    // The local copy is the only preservation of
                    // this PC's progress once the remote files
                    // land, so a failed/short backup stops here:
                    // nothing is downloaded or applied, and the
                    // game plays with this PC's save (uploaded on
                    // close like the other failure fallbacks).
                    if !backup_complete(backup_root, game_id, &machine_id, retroarch_dir, target) {
                        emit_notice(
                            app,
                            &format!("Could not back up this PC's save for {title}. Playing with this PC's save."),
                        );
                        pending.force_upload = true;
                        return Ok(pending);
                    }
                    emit_notice(
                        app,
                        &format!("{title} was played on two PCs. Both saves are kept; using the other PC's save."),
                    );
                    match download_all(cfg, &remote).await {
                        Ok(files) => match apply_remote_files(retroarch_dir, &files) {
                            Ok(()) => {
                                let state = SyncState::from_manifest(&remote);
                                if let Err(e) = state.store(&path) {
                                    eprintln!("saves: {e}");
                                }
                                pending.before = snapshot(retroarch_dir, target);
                            }
                            Err(e) => {
                                emit_notice(app, &format!("Could not store the other PC's save for {title} ({e}). Playing with this PC's save."));
                                pending.force_upload = true;
                            }
                        },
                        Err(e) => {
                            emit_notice(app, &format!("Could not download the other PC's save for {title} ({e}). Playing with this PC's save."));
                            pending.force_upload = true;
                        }
                    }
                    Ok(pending)
                }
            }
        }
    }
}

/// Upload the post-exit snapshot when it changed (or was forced).
/// A successful commit becomes the new sync base even when it is
/// not the latest version: the next launch then sees the other
/// PC's newer copy and resolves it by timestamp again.
pub async fn finish_upload(app: &AppHandle, pending: &PendingUpload, after: &Snapshot) {
    if !pending.sync_enabled || !needs_upload(&pending.before, after, pending.force_upload) {
        return;
    }
    if after.is_empty() {
        return;
    }
    let cfg = match crate::load_config(app) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("saves: cannot load config to upload: {e}");
            return;
        }
    };
    if !cfg.has_token() {
        return;
    }
    let by_name: BTreeMap<String, PathBuf> =
        candidate_files(&pending.retroarch_dir, &pending.target)
            .into_iter()
            .collect();
    let files: Vec<(String, PathBuf)> = after
        .keys()
        .filter_map(|name| by_name.get(name).map(|p| (name.clone(), p.clone())))
        .collect();
    let played = {
        let newest = newest_unix(after);
        if newest > 0 {
            newest
        } else {
            now_unix()
        }
    };
    match upload_version(&cfg, &pending.machine_id, pending.game_id, &files, played).await {
        Ok(response) => {
            let state = SyncState::from_manifest(&response.committed);
            if let Err(e) = state.store(&state_path(&pending.state_dir, pending.game_id)) {
                eprintln!("saves: {e}");
            }
            if !response.is_latest {
                emit_notice(
                    app,
                    &format!(
                        "{}: your save is kept, but the other PC's save is newer and stays in use.",
                        pending.title
                    ),
                );
            }
        }
        Err(e) => {
            emit_notice(
                app,
                &format!(
                    "Save for {} could not be uploaded ({e}). It is kept on this PC.",
                    pending.title
                ),
            );
        }
    }
}

/// Watch the emulator pid until it exits, let the save files
/// settle, then upload what changed. Tracked by pid like the
/// pad watcher (#27): the `Child` itself stays in the running
/// games registry (#13).
pub fn spawn_close_watcher(app: AppHandle, pid: u32, pending: PendingUpload) {
    std::thread::spawn(move || {
        while launch::is_process_running(pid) {
            std::thread::sleep(Duration::from_millis(500));
        }
        let mut last = snapshot(&pending.retroarch_dir, &pending.target);
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(400));
            let current = snapshot(&pending.retroarch_dir, &pending.target);
            if current == last {
                break;
            }
            last = current;
        }
        // Hold the game-change lock across the upload itself
        // (#128 QA Low): the update installer's non-blocking
        // try_lock then refuses instead of exiting mid-upload.
        // The settle loop above runs unlocked on purpose: until
        // the lock is taken, no save bytes have moved yet.
        tauri::async_runtime::block_on(async {
            let _guard = crate::downloads::lock_game_changes().await;
            finish_upload(&app, &pending, &last).await
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // The pending-conflict registry is process-global: the two
    // async registry tests must not interleave their answers.
    fn registry_serial() -> &'static tokio::sync::Mutex<()> {
        static SERIAL: std::sync::OnceLock<tokio::sync::Mutex<()>> = std::sync::OnceLock::new();
        SERIAL.get_or_init(|| tokio::sync::Mutex::new(()))
    }

    #[test]
    fn fill_machine_id_mints_once_and_keeps_existing() {
        let mut cfg = ClientConfig::default();
        assert!(cfg.machine_id.is_empty());
        assert!(fill_machine_id(&mut cfg), "empty config gets a fresh id");
        let id = cfg.machine_id.clone();
        assert_eq!(id.len(), 32, "16 random bytes as hex");
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()), "hex id: {id}");
        assert!(!fill_machine_id(&mut cfg), "existing id is kept");
        assert_eq!(cfg.machine_id, id);
        cfg.machine_id = "   ".to_string();
        assert!(
            fill_machine_id(&mut cfg),
            "whitespace-only id counts as empty"
        );
    }

    struct Tmp(PathBuf);

    impl Tmp {
        fn new(name: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let n = NEXT.fetch_add(1, Ordering::SeqCst);
            let p = std::env::temp_dir().join(format!(
                "retro-hub-saves-client-{name}-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).expect("tmp dir");
            Tmp(p)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn file(sha: &str, mtime: i64) -> SaveFileState {
        SaveFileState {
            sha256: sha.to_string(),
            size_bytes: 3,
            mtime_unix: mtime,
        }
    }

    fn manifest(machine: &str, version: i64, played: i64, files: &[(&str, &str)]) -> SaveManifest {
        SaveManifest {
            game_id: 7,
            machine_id: machine.to_string(),
            version,
            played_unix: played,
            files: files
                .iter()
                .map(|(name, sha)| SaveFileInfo {
                    name: name.to_string(),
                    size_bytes: 3,
                    sha256: sha.to_string(),
                })
                .collect(),
        }
    }

    fn snap(entries: &[(&str, &str, i64)]) -> Snapshot {
        entries
            .iter()
            .map(|(name, sha, mtime)| (name.to_string(), file(sha, *mtime)))
            .collect()
    }

    fn base(hashes: &[(&str, &str)]) -> SyncState {
        SyncState {
            machine_id: "mach-a".to_string(),
            version: 1,
            played_unix: 100,
            hashes: hashes
                .iter()
                .map(|(n, s)| (n.to_string(), s.to_string()))
                .collect(),
        }
    }

    #[test]
    fn snapshot_finds_only_this_games_retroarch_files() {
        let tmp = Tmp::new("snap");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/game.srm"), b"srm").expect("srm");
        fs::write(ra.join("saves/game.sav"), b"sav").expect("sav");
        fs::write(ra.join("states/game.state"), b"st").expect("state");
        fs::write(ra.join("states/game.state.auto"), b"auto").expect("auto");
        fs::write(ra.join("states/game.state.png"), b"png").expect("png");
        fs::write(ra.join("saves/other.srm"), b"other").expect("other");
        let found = snapshot(&ra, Path::new("game.sfc"));
        let names: Vec<&String> = found.keys().collect();
        assert_eq!(
            names,
            vec!["game.sav", "game.srm", "game.state", "game.state.auto"]
        );
        assert_eq!(found["game.srm"].size_bytes, 3);
        // A target without a usable stem finds nothing.
        assert!(snapshot(&ra, Path::new("..")).is_empty());
    }

    #[test]
    fn decide_covers_no_remote_equal_and_unchanged_local() {
        let local = snap(&[("game.srm", "aaa", 100)]);
        let remote = manifest("mach-b", 2, 200, &[("game.srm", "bbb")]);
        assert_eq!(decide(&local, None, None), Decision::PlayLocal);
        // Server is still at the synced base: play local.
        assert_eq!(
            decide(
                &local,
                Some(&manifest("mach-a", 1, 100, &[("game.srm", "aaa")])),
                Some(&base(&[("game.srm", "aaa")]))
            ),
            Decision::PlayLocal
        );
        // Identical files: nothing to resolve.
        assert_eq!(
            decide(&snap(&[("game.srm", "bbb", 300)]), Some(&remote), None),
            Decision::PlayLocal
        );
        // Local unchanged since base, server moved: download.
        assert_eq!(
            decide(&local, Some(&remote), Some(&base(&[("game.srm", "aaa")]))),
            Decision::DownloadRemote
        );
        // No base and no local files: download.
        assert_eq!(
            decide(&Snapshot::new(), Some(&remote), None),
            Decision::DownloadRemote
        );
    }

    #[test]
    fn decide_conflict_uses_newest_timestamp() {
        let b = base(&[("game.srm", "aaa")]);
        let remote = manifest("mach-b", 2, 200, &[("game.srm", "bbb")]);
        // Local changed at 300 (newer than the server's 200).
        assert_eq!(
            decide(&snap(&[("game.srm", "ccc", 300)]), Some(&remote), Some(&b)),
            Decision::ConflictLocal
        );
        // Local changed at 150 (older than the server's 200).
        assert_eq!(
            decide(&snap(&[("game.srm", "ccc", 150)]), Some(&remote), Some(&b)),
            Decision::ConflictRemote
        );
        // Equal timestamps keep local (no silent overwrite).
        assert_eq!(
            decide(&snap(&[("game.srm", "ccc", 200)]), Some(&remote), Some(&b)),
            Decision::ConflictLocal
        );
    }

    #[test]
    fn restore_not_latest_keeps_pre_restore_base_so_next_play_asks() {
        // #136 QA Low: a restore whose commit is kept but not
        // latest must not become the sync base. With the
        // pre-restore base kept, the restored local save counts
        // as changed on both sides and Play asks (a Conflict
        // decision) instead of silently downloading the head.
        let restored_local = snap(&[("game.srm", "ccc", 300)]);
        let remote = manifest("mach-b", 2, 200, &[("game.srm", "bbb")]);
        assert_eq!(
            decide(
                &restored_local,
                Some(&remote),
                Some(&base(&[("game.srm", "aaa")]))
            ),
            Decision::ConflictLocal,
            "pre-restore base kept: both sides changed, Play asks"
        );
        // The bug being fixed, for contrast: had the not-latest
        // commit been stored as base, local == base would choose
        // DownloadRemote and silently replace the restored save.
        assert_eq!(
            decide(
                &restored_local,
                Some(&remote),
                Some(&base(&[("game.srm", "ccc")]))
            ),
            Decision::DownloadRemote
        );
    }

    #[test]
    fn needs_upload_only_on_change_or_force() {
        let before = snap(&[("game.srm", "aaa", 100)]);
        let same = snap(&[("game.srm", "aaa", 999)]); // newer mtime, same bytes
        let changed = snap(&[("game.srm", "bbb", 200)]);
        assert!(!needs_upload(&before, &same, false));
        assert!(needs_upload(&before, &changed, false));
        assert!(needs_upload(&before, &same, true));
    }

    #[test]
    fn apply_remote_places_files_and_verifies_before_writing() {
        let tmp = Tmp::new("apply");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::write(ra.join("saves/game.srm"), b"old").expect("old srm");
        let good = vec![
            (
                SaveFileInfo {
                    name: "game.srm".to_string(),
                    size_bytes: 3,
                    sha256: "11507a0e2f5e69d5dfa40a62a1bd7b6ee57e6bcd85c67c9b8431b36fff21c437"
                        .to_string(),
                },
                b"new".to_vec(),
            ),
            (
                SaveFileInfo {
                    name: "game.state".to_string(),
                    size_bytes: 2,
                    sha256: "8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4"
                        .to_string(),
                },
                b"hi".to_vec(),
            ),
        ];
        apply_remote_files(&ra, &good).expect("apply");
        assert_eq!(fs::read(ra.join("saves/game.srm")).expect("srm"), b"new");
        assert_eq!(
            fs::read(ra.join("states/game.state")).expect("state"),
            b"hi"
        );

        // One bad hash refuses the whole batch, old save intact.
        let mut bad = good.clone();
        bad[1].1 = b"no".to_vec();
        assert!(apply_remote_files(&ra, &bad).is_err());
        assert_eq!(fs::read(ra.join("saves/game.srm")).expect("srm"), b"new");
    }

    #[test]
    fn sync_state_round_trips_and_machine_ids_are_unique() {
        let tmp = Tmp::new("state");
        let state = base(&[("game.srm", "aaa")]);
        let path = tmp.0.join("7.json");
        state.store(&path).expect("store");
        assert_eq!(SyncState::load(&path), Some(state));
        let a = random_hex_id();
        let b = random_hex_id();
        assert_ne!(a, b);
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn sync_timeouts_stay_short_so_play_is_not_stalled() {
        // Issue #77: pre-launch sync gets 3 s to connect and 3 s
        // for the head fetch; a black-holed server must not add
        // the old 10 s per request to Play.
        assert_eq!(SYNC_CONNECT_TIMEOUT_SECS, 3);
        assert_eq!(SYNC_FETCH_TIMEOUT_SECS, 3);
    }

    #[tokio::test]
    async fn download_all_refuses_oversize_manifest_without_a_request() {
        let cfg = ClientConfig {
            server_url: "http://127.0.0.1:9".to_string(),
            token: "secret".to_string(),
            ..ClientConfig::default()
        };
        let manifest = SaveManifest {
            game_id: 7,
            machine_id: "mach-a".to_string(),
            version: 1,
            played_unix: 1,
            files: vec![SaveFileInfo {
                name: "game.srm".to_string(),
                size_bytes: MAX_FILE_BYTES + 1,
                sha256: "0".repeat(64),
            }],
        };
        let err = download_all(&cfg, &manifest)
            .await
            .expect_err("oversize save must be refused before any request");
        assert!(err.contains("too large"), "{err}");
    }

    fn make_backup(root: &Path, stamp: i64, machine: &str, bytes: usize) -> PathBuf {
        let dir = root.join("7").join(format!("{stamp}-{machine}"));
        fs::create_dir_all(&dir).expect("backup dir");
        fs::write(dir.join("game.srm"), vec![b'x'; bytes]).expect("backup file");
        dir
    }

    #[test]
    fn backup_prune_enforces_age_and_size_oldest_first() {
        let tmp = Tmp::new("prune");
        let root = tmp.0.join("backups");
        let now = 10_000;
        // Age cap: the 100-stamp backup is older than 1000 s.
        let ancient = make_backup(&root, 100, "mach-old", 600);
        let mid = make_backup(&root, 9_500, "mach-mid", 600);
        let fresh = make_backup(&root, 9_600, "mach-new", 600);
        // Total cap 1000: after the ancient one goes by age, the
        // remaining 1200 still exceeds it, so the next oldest
        // (mid) goes too; fresh stays.
        let removed = prune_backups_with_limits(&root, 7, 1_000, 1_000, now, None);
        assert_eq!(removed, 2);
        assert!(!ancient.exists(), "aged backup pruned");
        assert!(!mid.exists(), "oldest over size cap pruned");
        assert!(fresh.join("game.srm").exists(), "newest backup kept");
    }

    fn set_mtime(path: &Path, secs: i64) {
        use std::fs::FileTimes;
        let t = UNIX_EPOCH + Duration::from_secs(secs as u64);
        let f = fs::File::options()
            .write(true)
            .open(path)
            .expect("open for set_times");
        f.set_times(FileTimes::new().set_modified(t))
            .expect("set mtime");
    }

    fn tree_state(root: &Path) -> Vec<(String, Vec<u8>, i64)> {
        fn walk(dir: &Path, out: &mut Vec<(String, Vec<u8>, i64)>) {
            let mut paths: Vec<PathBuf> = fs::read_dir(dir)
                .expect("read_dir")
                .flatten()
                .map(|e| e.path())
                .collect();
            paths.sort();
            for p in paths {
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    let mtime = fs::metadata(&p)
                        .expect("meta")
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    out.push((
                        p.to_string_lossy().into_owned(),
                        fs::read(&p).expect("read"),
                        mtime,
                    ));
                }
            }
        }
        let mut out = Vec::new();
        if root.exists() {
            walk(root, &mut out);
        }
        out
    }

    #[test]
    fn local_saves_lists_existing_files_newest_first_with_sizes() {
        let tmp = Tmp::new("local-list");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/game.srm"), b"12345").expect("srm");
        fs::write(ra.join("states/game.state"), b"12").expect("state");
        set_mtime(&ra.join("saves/game.srm"), 1_000);
        set_mtime(&ra.join("states/game.state"), 2_000);
        let target = tmp.0.join("cache/7/game.sfc");
        let saves = local_saves_for(&ra, &target);
        assert_eq!(
            saves,
            vec![
                LocalSaveFile {
                    name: "game.state".to_string(),
                    size_bytes: 2,
                    mtime_unix: 2_000,
                },
                LocalSaveFile {
                    name: "game.srm".to_string(),
                    size_bytes: 5,
                    mtime_unix: 1_000,
                },
            ]
        );
        assert_eq!(saves.len(), 2, "count is the list length");
    }

    #[test]
    fn local_saves_for_missing_folders_is_empty_and_creates_nothing() {
        let tmp = Tmp::new("local-missing");
        let ra = tmp.0.join("no-such-retroarch");
        let target = tmp.0.join("cache/7/game.sfc");
        assert!(local_saves_for(&ra, &target).is_empty());
        assert!(!ra.exists(), "listing must not create the saves folders");
        assert!(!tmp.0.join("cache").exists());
    }

    #[test]
    fn local_saves_listing_modifies_nothing() {
        // Issue #105: the list/count command is read-only. The
        // whole tree (paths, bytes, mtimes) must be identical
        // before and after listing, with no new files anywhere.
        let tmp = Tmp::new("local-readonly");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/game.srm"), b"save-bytes").expect("srm");
        fs::write(ra.join("states/game.state.auto"), b"state-bytes").expect("state");
        set_mtime(&ra.join("saves/game.srm"), 1_700_000_000);
        set_mtime(&ra.join("states/game.state.auto"), 1_700_000_100);
        let cache_root = tmp.0.join("cache");
        let game_dir = cache_root.join("7");
        fs::create_dir_all(&game_dir).expect("game dir");
        fs::write(game_dir.join("game.sfc"), b"rom").expect("rom");
        fs::write(game_dir.join(".last_used"), b"1700000000").expect("marker");
        let before = tree_state(&tmp.0);
        let target = cached_launch_target(&cache_root, 7).expect("target");
        let saves = local_saves_for(&ra, &target);
        assert_eq!(saves.len(), 2);
        assert_eq!(tree_state(&tmp.0), before, "nothing was modified");
    }

    #[test]
    fn cached_launch_target_uses_play_priority_and_skips_the_marker() {
        let tmp = Tmp::new("target-pick");
        let root = tmp.0.join("cache");
        let dir = root.join("9/sub");
        fs::create_dir_all(&dir).expect("game dir");
        fs::write(dir.join("notes.txt"), b"n").expect("notes");
        fs::write(dir.join("game.iso"), b"i").expect("iso");
        fs::write(root.join("9/.last_used"), b"1").expect("marker");
        assert_eq!(
            cached_launch_target(&root, 9).expect("iso target"),
            dir.join("game.iso")
        );
        fs::write(dir.join("default.xex"), b"x").expect("xex");
        assert_eq!(
            cached_launch_target(&root, 9).expect("xex target"),
            dir.join("default.xex")
        );
        // Only the marker: no game file, no target.
        fs::create_dir_all(root.join("10")).expect("empty dir");
        fs::write(root.join("10/.last_used"), b"1").expect("marker");
        assert_eq!(cached_launch_target(&root, 10), None);
        assert_eq!(cached_launch_target(&root, 404), None);
    }

    #[test]
    fn backup_prune_never_removes_the_just_written_backup() {
        let tmp = Tmp::new("prune-keep");
        let root = tmp.0.join("backups");
        let big_old = make_backup(&root, 100, "mach-old", 600);
        let just_written = make_backup(&root, 9_999, "mach-new", 600);
        // Size cap 100: both exceed it, but the just-written one
        // is exempt this pass.
        let removed =
            prune_backups_with_limits(&root, 7, 100, 1_000_000, 10_000, Some(&just_written));
        assert_eq!(removed, 1);
        assert!(!big_old.exists());
        assert!(just_written.join("game.srm").exists());
    }

    #[test]
    fn resolve_choice_maps_every_pick() {
        // Explicit picks win as-is.
        assert_eq!(
            resolve_choice(ConflictChoice::Local, 100, 900),
            ResolvedSide::Local
        );
        assert_eq!(
            resolve_choice(ConflictChoice::Remote, 900, 100),
            ResolvedSide::Remote
        );
        assert_eq!(
            resolve_choice(ConflictChoice::Cancel, 900, 100),
            ResolvedSide::Cancel
        );
        // Latest: newest timestamp wins, ties keep this PC.
        assert_eq!(
            resolve_choice(ConflictChoice::Latest, 300, 200),
            ResolvedSide::Local
        );
        assert_eq!(
            resolve_choice(ConflictChoice::Latest, 100, 200),
            ResolvedSide::Remote
        );
        assert_eq!(
            resolve_choice(ConflictChoice::Latest, 200, 200),
            ResolvedSide::Local
        );
    }

    #[test]
    fn parse_conflict_choice_accepts_only_the_four_picks() {
        assert_eq!(parse_conflict_choice("local"), Ok(ConflictChoice::Local));
        assert_eq!(parse_conflict_choice("remote"), Ok(ConflictChoice::Remote));
        assert_eq!(parse_conflict_choice("latest"), Ok(ConflictChoice::Latest));
        assert_eq!(parse_conflict_choice("cancel"), Ok(ConflictChoice::Cancel));
        assert!(parse_conflict_choice("newest").is_err());
        assert!(parse_conflict_choice("").is_err());
        assert!(parse_conflict_choice("LOCAL").is_err());
    }

    #[tokio::test]
    async fn pending_conflict_round_trips_each_choice() {
        let _serial = registry_serial().lock().await;
        for choice in [
            ConflictChoice::Local,
            ConflictChoice::Remote,
            ConflictChoice::Latest,
            ConflictChoice::Cancel,
        ] {
            let rx = register_pending_conflict();
            resolve_conflict(choice).expect("resolve reaches the waiter");
            assert_eq!(rx.await.expect("choice delivered"), choice);
            // A second answer with nothing waiting fails plainly.
            assert!(resolve_conflict(choice).is_err());
        }
    }

    #[tokio::test]
    async fn cancelling_a_conflict_leaves_everything_byte_identical() {
        let _serial = registry_serial().lock().await;
        // The cancel path of prepare() (issue #6, slice 2) at the
        // seams it is made of: decide() sees a conflict, the
        // player answers Cancel through the pending registry,
        // and nothing on disk may move: local saves, the sync
        // state file, and no backup folder appears (backups are
        // only written once the remote side is actually chosen).
        // The server copy is untouched by construction: no
        // download or upload runs on this path.
        let tmp = Tmp::new("conflict-cancel");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/game.srm"), b"local-progress").expect("srm");
        fs::write(ra.join("states/game.state"), b"local-state").expect("state");
        set_mtime(&ra.join("saves/game.srm"), 300);
        set_mtime(&ra.join("states/game.state"), 300);
        let state_dir = tmp.0.join("sync-state");
        fs::create_dir_all(&state_dir).expect("state dir");
        let state_path = state_dir.join("7.json");
        let base_state = base(&[("game.srm", "aaa")]);
        base_state.store(&state_path).expect("store base");
        let remote = manifest("mach-b", 2, 400, &[("game.srm", "bbb")]);
        let local = snapshot(&ra, Path::new("game.sfc"));
        assert_eq!(
            decide(&local, Some(&remote), Some(&base_state)),
            Decision::ConflictRemote,
            "setup really is a both-sides conflict"
        );
        let before = tree_state(&tmp.0);
        let state_bytes_before = fs::read(&state_path).expect("state bytes");

        let rx = register_pending_conflict();
        resolve_conflict(ConflictChoice::Cancel).expect("cancel reaches prepare");
        let choice = rx.await.expect("choice delivered");
        assert_eq!(
            resolve_choice(choice, newest_unix(&local), remote.played_unix),
            ResolvedSide::Cancel
        );

        assert_eq!(
            tree_state(&tmp.0),
            before,
            "local files and mtimes unchanged"
        );
        assert_eq!(
            fs::read(&state_path).expect("state bytes after"),
            state_bytes_before,
            "sync state was not rewritten"
        );
        assert!(
            !tmp.0.join("backups").exists(),
            "no backup is written before a choice is made"
        );
    }

    #[test]
    fn backup_local_copies_this_games_files_and_counts_them() {
        let tmp = Tmp::new("backup-copy");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::write(ra.join("saves/game.srm"), b"keep-me").expect("srm");
        let root = tmp.0.join("backups");
        assert_eq!(
            backup_local(&root, 7, "mach-x", &ra, Path::new("game.sfc")),
            1
        );
        let entries: Vec<_> = fs::read_dir(root.join("7"))
            .expect("backup dir")
            .flatten()
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            fs::read(entries[0].path().join("game.srm")).expect("copied"),
            b"keep-me"
        );
        // The original stays put.
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("orig"),
            b"keep-me"
        );
    }

    /// Issue #6 slice 2 review: the remote save may only replace
    /// the local files when the backup of this PC's save is
    /// complete. A backup root that cannot be written copies
    /// nothing, which must read as incomplete (the prepare path
    /// then stops instead of applying the remote save); a full
    /// copy of every local file reads as complete, and no local
    /// files at all is trivially complete.
    #[test]
    fn backup_complete_gates_the_remote_apply_on_a_full_copy() {
        let tmp = Tmp::new("backup-gate");
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::create_dir_all(ra.join("states")).expect("states dir");
        fs::write(ra.join("saves/game.srm"), b"local-srm").expect("srm");
        fs::write(ra.join("states/game.state"), b"local-state").expect("state");
        let target = Path::new("game.sfc");
        // Complete: both files copied.
        assert!(backup_complete(
            &tmp.0.join("backups"),
            7,
            "mach-x",
            &ra,
            target
        ));
        // Short/failed: the backup root is a regular file, so no
        // copy can land (0 of 2) and the gate must refuse.
        let root_file = tmp.0.join("backups-is-a-file");
        fs::write(&root_file, b"not a dir").expect("root file");
        assert!(
            !backup_complete(&root_file, 7, "mach-x", &ra, target),
            "a backup that copies fewer files than exist locally must not pass"
        );
        // The local files themselves are untouched either way.
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("srm after"),
            b"local-srm"
        );
        assert_eq!(
            fs::read(ra.join("states/game.state")).expect("state after"),
            b"local-state"
        );
        // Nothing local to lose: trivially complete.
        let empty_ra = tmp.0.join("retroarch-empty");
        fs::create_dir_all(&empty_ra).expect("empty ra");
        assert!(backup_complete(
            &tmp.0.join("backups2"),
            7,
            "mach-x",
            &empty_ra,
            target
        ));
    }

    /// Issue #6 slice 2 review: Play waits on the conflict
    /// answer with a timeout, so a dialog that never answers
    /// (listener never registered, dialog lost) resolves as
    /// Cancel instead of blocking Play forever; a real answer
    /// still arrives unchanged.
    #[tokio::test]
    async fn conflict_choice_times_out_to_cancel_and_delivers_answers() {
        let (tx, rx) = tokio::sync::oneshot::channel::<ConflictChoice>();
        tx.send(ConflictChoice::Remote).expect("answer");
        assert_eq!(
            await_conflict_choice(rx, Duration::from_secs(60)).await,
            ConflictChoice::Remote
        );
        let (_tx, rx) = tokio::sync::oneshot::channel::<ConflictChoice>();
        assert_eq!(
            await_conflict_choice(rx, Duration::from_millis(10)).await,
            ConflictChoice::Cancel,
            "an unanswered prompt times out to Cancel"
        );
        let (tx, rx) = tokio::sync::oneshot::channel::<ConflictChoice>();
        drop(tx);
        assert_eq!(
            await_conflict_choice(rx, Duration::from_secs(60)).await,
            ConflictChoice::Cancel,
            "a dropped sender resolves as Cancel"
        );
    }

    // --- Restore (issue #6 history slice) against a loopback fake ---

    const RESTORED: &[u8] = b"restored-save";

    fn hex_of(bytes: &[u8]) -> String {
        sha2::Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn restore_manifest(game_id: i64) -> SaveManifest {
        SaveManifest {
            game_id,
            machine_id: "mach-b".to_string(),
            version: 3,
            played_unix: 2_000,
            files: vec![SaveFileInfo {
                name: "game.srm".to_string(),
                size_bytes: RESTORED.len() as u64,
                sha256: hex_of(RESTORED),
            }],
        }
    }

    /// Minimal loopback saves server: versions list, one exact
    /// version file (optionally truncated), staged upload and
    /// commit (answered as mach-a v9, latest). Counts requests.
    struct FakeSaves {
        url: String,
        hits: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        commits: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    }

    fn start_fake_saves(game_id: i64, partial: bool) -> FakeSaves {
        use std::io::{Read as _, Write as _};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake saves");
        let addr = listener.local_addr().expect("addr").to_string();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let commits = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (hits2, commits2) = (hits.clone(), commits.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                hits2.fetch_add(1, Ordering::SeqCst);
                let mut buf = Vec::new();
                let mut chunk = [0u8; 4096];
                // Read headers, then the content-length body.
                let mut header_end = None;
                while header_end.is_none() {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&chunk[..n]);
                            header_end =
                                buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
                        }
                    }
                }
                let Some(he) = header_end else { continue };
                let headers = String::from_utf8_lossy(&buf[..he]).to_lowercase();
                let want: usize = headers
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while buf.len() < he + want {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => buf.extend_from_slice(&chunk[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&buf[..he]).to_string();
                let path = head
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_string();
                let (status, body): (&str, Vec<u8>) = if path.contains("/versions/mach-b/3/") {
                    if partial {
                        // Promise the full file, deliver a prefix, close.
                        let _ = stream.write_all(
                            format!(
                                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                RESTORED.len()
                            )
                            .as_bytes(),
                        );
                        let _ = stream.write_all(&RESTORED[..3]);
                        continue;
                    }
                    ("200 OK", RESTORED.to_vec())
                } else if path.ends_with("/saves/versions") {
                    let body =
                        serde_json::to_vec(&[restore_manifest(game_id)]).expect("manifest json");
                    ("200 OK", body)
                } else if path.ends_with("/saves/commit") {
                    commits2
                        .lock()
                        .expect("commits lock")
                        .push(String::from_utf8_lossy(&buf[he..]).to_string());
                    let committed = SaveManifest {
                        game_id,
                        machine_id: "mach-a".to_string(),
                        version: 9,
                        played_unix: 3_000,
                        files: restore_manifest(game_id).files,
                    };
                    let body = serde_json::to_vec(&SaveCommitResponse {
                        committed,
                        is_latest: true,
                    })
                    .expect("commit json");
                    ("200 OK", body)
                } else if path.ends_with("/saves/file") {
                    ("201 Created", b"staged".to_vec())
                } else {
                    ("404 Not Found", Vec::new())
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = stream.write_all(&body);
            }
        });
        FakeSaves {
            url: format!("http://{addr}"),
            hits,
            commits,
        }
    }

    fn restore_setup(game_id: i64) -> (Tmp, PathBuf, PathBuf, PathBuf, PathBuf) {
        let tmp = Tmp::new(&format!("restore-{game_id}"));
        let ra = tmp.0.join("retroarch");
        fs::create_dir_all(ra.join("saves")).expect("saves dir");
        fs::write(ra.join("saves/game.srm"), b"current-local").expect("local srm");
        let target = tmp.0.join("cache/game.sfc");
        let state_dir = tmp.0.join("state");
        let backup_root = tmp.0.join("backups");
        (tmp, ra, target, state_dir, backup_root)
    }

    fn restore_cfg(url: &str) -> ClientConfig {
        ClientConfig {
            server_url: url.to_string(),
            token: "secret".to_string(),
            ..ClientConfig::default()
        }
    }

    #[tokio::test]
    async fn restore_applies_backs_up_and_uploads_as_new_version() {
        let fake = start_fake_saves(71, false);
        let cfg = restore_cfg(&fake.url);
        let (_tmp, ra, target, state_dir, backup_root) = restore_setup(71);
        let outcome = restore_version(
            &cfg,
            "mach-a",
            71,
            "mach-b",
            3,
            &ra,
            &target,
            &state_dir,
            &backup_root,
        )
        .await
        .expect("restore");
        assert!(outcome.uploaded && outcome.is_latest, "{outcome:?}");
        assert_eq!(outcome.backed_up, 1);
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("restored srm"),
            RESTORED,
            "local save replaced by the restored version"
        );
        // The pre-restore save is in the local backup.
        let backup_file = backup_root
            .join("71")
            .read_dir()
            .expect("backup dir")
            .flatten()
            .next()
            .expect("one backup folder")
            .path()
            .join("game.srm");
        assert_eq!(
            fs::read(&backup_file).expect("backup srm"),
            b"current-local"
        );
        // New version committed on the server, and stored as base.
        assert_eq!(fake.commits.lock().expect("commits").len(), 1);
        let base = SyncState::load(&state_path(&state_dir, 71)).expect("sync base stored");
        assert_eq!(base.machine_id, "mach-a");
        assert_eq!(base.version, 9);
    }

    #[tokio::test]
    async fn restore_offline_leaves_local_untouched() {
        let cfg = restore_cfg("http://127.0.0.1:9");
        let (_tmp, ra, target, state_dir, backup_root) = restore_setup(73);
        let err = restore_version(
            &cfg,
            "mach-a",
            73,
            "mach-b",
            3,
            &ra,
            &target,
            &state_dir,
            &backup_root,
        )
        .await
        .expect_err("offline must refuse");
        assert!(err.contains("unreachable"), "{err}");
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("srm"),
            b"current-local"
        );
        assert!(
            !backup_root.join("73").exists(),
            "no backup taken, nothing touched"
        );
    }

    #[tokio::test]
    async fn restore_partial_download_leaves_local_untouched() {
        let fake = start_fake_saves(72, true);
        let cfg = restore_cfg(&fake.url);
        let (_tmp, ra, target, state_dir, backup_root) = restore_setup(72);
        let _ = restore_version(
            &cfg,
            "mach-a",
            72,
            "mach-b",
            3,
            &ra,
            &target,
            &state_dir,
            &backup_root,
        )
        .await
        .expect_err("partial download must refuse");
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("srm"),
            b"current-local"
        );
        assert!(
            !backup_root.join("72").exists(),
            "backup only happens after a full download"
        );
        assert!(
            fake.commits.lock().expect("commits").is_empty(),
            "nothing uploaded"
        );
    }

    #[tokio::test]
    async fn restore_refuses_while_the_game_is_running() {
        let fake = start_fake_saves(74, false);
        let cfg = restore_cfg(&fake.url);
        let (_tmp, ra, target, state_dir, backup_root) = restore_setup(74);
        let child = {
            #[cfg(windows)]
            {
                std::process::Command::new("ping")
                    .args(["-n", "31", "127.0.0.1"])
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .expect("sleeper")
            }
            #[cfg(not(windows))]
            {
                std::process::Command::new("sleep")
                    .arg("30")
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .expect("sleeper")
            }
        };
        launch::register_running(74, child);
        let err = restore_version(
            &cfg,
            "mach-a",
            74,
            "mach-b",
            3,
            &ra,
            &target,
            &state_dir,
            &backup_root,
        )
        .await
        .expect_err("running game must refuse");
        assert!(err.contains("close the game"), "{err}");
        assert_eq!(
            fake.hits.load(Ordering::SeqCst),
            0,
            "server never contacted"
        );
        assert_eq!(
            fs::read(ra.join("saves/game.srm")).expect("srm"),
            b"current-local"
        );
        // Cleanup: kill the sleeper (re-registering consumed the handle;
        // kill via the registered pid is covered by prune on drop/test end).
        let _ = launch::running_game_ids();
    }
}
