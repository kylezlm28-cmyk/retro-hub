//! Download job tracking (issue #104): the state behind the
//! Downloads screen. One entry per game, in the order the
//! downloads first started. play_game registers and drives a job
//! through `begin`/`update_progress` while it downloads; the
//! Downloads screen commands (`list_downloads`, `pause_download`,
//! `resume_download`, `cancel_download`, `clear_download` in
//! main.rs) read and steer the same registry. The one
//! destructive path is "Remove from this device"
//! (`remove_game_from_device`): it runs under
//! `lock_game_changes`, the same lock Play/resume downloads
//! hold from job registration to verified bytes, so its
//! running/downloading check and delete are atomic against a
//! Play starting in between (and cache eviction on Play can
//! never half-delete a folder being removed).
//!
//! Pause and cancel stop the running download task by aborting
//! it. Nothing is ever deleted from disk here: aborting leaves
//! the partially downloaded file exactly as it is on disk, so a
//! later resume (or Play) continues from it through the existing
//! resume-by-size logic in `library::download_file` (untouched).
//! "Clear" only removes the list entry. Destructive paths stay
//! the save-guarded hash-mismatch cache throwaway in main.rs
//! and the guarded remove-from-device command above.

use serde::Serialize;
use std::sync::{Mutex, MutexGuard, OnceLock};
use tokio::task::AbortHandle;

/// Serializes "remove from this device" against Play/resume
/// downloads (#79 slice 6 review): the remover holds it across
/// its running/downloading check and the delete, and
/// Play/resume hold it from job registration until the bytes
/// are verified, so a copy can never be half-deleted by a Play
/// starting between the check and the delete. An async mutex
/// because Play holds it across awaits.
static GAME_CHANGE_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

pub async fn lock_game_changes() -> tokio::sync::MutexGuard<'static, ()> {
    GAME_CHANGE_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await
}

/// Non-blocking form of `lock_game_changes` (issue #128 QA Low):
/// `None` while a Play/resume download or a save upload holds
/// the lock. The update installer takes this before it may exit
/// the app, so it can never cut into that work halfway.
pub fn try_lock_game_changes() -> Option<tokio::sync::MutexGuard<'static, ()>> {
    GAME_CHANGE_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .try_lock()
        .ok()
}

/// Whether a job list holds a waiting or downloading entry.
/// Pure so the install gate's rule is testable without the
/// process-global registry.
fn active_download_in(jobs: &[DownloadJob]) -> bool {
    jobs.iter()
        .any(|j| j.state == JobState::Waiting.as_str() || j.state == JobState::Downloading.as_str())
}

/// Whether any registered download is waiting or downloading.
pub fn has_active_download() -> bool {
    active_download_in(&list())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Waiting,
    Downloading,
    Paused,
    Cancelled,
    Done,
    Failed,
}

impl JobState {
    pub fn as_str(self) -> &'static str {
        match self {
            JobState::Waiting => "waiting",
            JobState::Downloading => "downloading",
            JobState::Paused => "paused",
            JobState::Cancelled => "cancelled",
            JobState::Done => "done",
            JobState::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadJob {
    pub game_id: i64,
    pub title: String,
    pub state: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

struct Job {
    view: DownloadJob,
    state: JobState,
    abort: Option<AbortHandle>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());

fn lock() -> MutexGuard<'static, Vec<Job>> {
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn find_mut(jobs: &mut [Job], game_id: i64) -> Option<&mut Job> {
    jobs.iter_mut().find(|job| job.view.game_id == game_id)
}

fn snapshot(job: &Job) -> DownloadJob {
    let mut view = job.view.clone();
    view.state = job.state.as_str().to_string();
    view
}

/// Register (or re-register) the job for a Play as Waiting,
/// before the download loop starts it with `start_downloading`.
/// Refuses while the same game is already downloading (a resume
/// task or a second Play), so two tasks never write the same
/// cache files at once.
pub fn begin(game_id: i64, title: &str, total_bytes: u64) -> Result<(), String> {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        if job.state == JobState::Downloading {
            return Err("this download is already running".to_string());
        }
        job.view.title = title.to_string();
        job.view.downloaded_bytes = 0;
        job.view.total_bytes = total_bytes;
        job.view.error = None;
        job.abort = None;
        job.state = JobState::Waiting;
        return Ok(());
    }
    jobs.push(Job {
        view: DownloadJob {
            game_id,
            title: title.to_string(),
            state: JobState::Waiting.as_str().to_string(),
            downloaded_bytes: 0,
            total_bytes,
            error: None,
        },
        state: JobState::Waiting,
        abort: None,
    });
    Ok(())
}

/// Flip a Waiting job to Downloading when its download loop
/// starts. Already-Downloading (the resume path, which flipped
/// the state in `try_resume`) is a no-op.
pub fn start_downloading(game_id: i64) {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        if job.state == JobState::Waiting {
            job.state = JobState::Downloading;
        }
    }
}

/// Mark a begun job resumable again (Downloads screen resume on
/// a paused, cancelled or failed entry): flips it to Downloading
/// so the spawned continuation task is the one driving it.
pub fn try_resume(game_id: i64) -> Result<DownloadJob, String> {
    let mut jobs = lock();
    let job = find_mut(&mut jobs, game_id).ok_or_else(|| "download not found".to_string())?;
    match job.state {
        JobState::Paused | JobState::Cancelled | JobState::Failed => {
            job.state = JobState::Downloading;
            job.view.error = None;
            Ok(snapshot(job))
        }
        _ => Err("this download is not paused".to_string()),
    }
}

pub fn state_of(game_id: i64) -> Option<JobState> {
    lock()
        .iter()
        .find(|j| j.view.game_id == game_id)
        .map(|j| j.state)
}

pub fn get(game_id: i64) -> Option<DownloadJob> {
    lock()
        .iter()
        .find(|j| j.view.game_id == game_id)
        .map(snapshot)
}

pub fn list() -> Vec<DownloadJob> {
    lock().iter().map(snapshot).collect()
}

/// Progress from the download loop. Ignored unless the job is
/// Downloading, so a late callback never resurrects a job the
/// user just paused or cancelled.
pub fn update_progress(game_id: i64, downloaded_bytes: u64, total_bytes: u64) {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        if job.state == JobState::Downloading {
            job.view.downloaded_bytes = downloaded_bytes;
            job.view.total_bytes = total_bytes;
        }
    }
}

pub fn set_abort_handle(game_id: i64, abort: AbortHandle) {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        job.abort = Some(abort);
    }
}

pub fn mark_done(game_id: i64) {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        if job.state == JobState::Downloading {
            job.state = JobState::Done;
            job.view.downloaded_bytes = job.view.total_bytes;
            job.view.error = None;
            job.abort = None;
        }
    }
}

pub fn mark_failed(game_id: i64, error: &str) {
    let mut jobs = lock();
    if let Some(job) = find_mut(&mut jobs, game_id) {
        if job.state == JobState::Downloading {
            job.state = JobState::Failed;
            job.view.error = Some(error.to_string());
            job.abort = None;
        }
    }
}

/// Plain message for a download the loop stopped because the
/// user paused or cancelled it.
pub fn stopped_message(game_id: i64) -> String {
    match state_of(game_id) {
        Some(JobState::Paused) => "Download paused".to_string(),
        Some(JobState::Cancelled) => "Download cancelled".to_string(),
        _ => "Download stopped".to_string(),
    }
}

fn abort_and_snapshot(job: &mut Job, next: JobState) -> (DownloadJob, Option<AbortHandle>) {
    job.state = next;
    (snapshot(job), job.abort.take())
}

/// Pause a running download: abort its task and park the job.
/// The partial file stays on disk (see module docs).
pub fn pause(game_id: i64) -> Result<DownloadJob, String> {
    let (view, abort) = {
        let mut jobs = lock();
        let job = find_mut(&mut jobs, game_id).ok_or_else(|| "download not found".to_string())?;
        if job.state != JobState::Downloading {
            return Err("this download is not running".to_string());
        }
        abort_and_snapshot(job, JobState::Paused)
    };
    if let Some(abort) = abort {
        abort.abort();
    }
    Ok(view)
}

/// Cancel a waiting/downloading/paused download: abort its task
/// (if any) and mark it cancelled. The partial file is kept, so
/// resume or Play can continue from it. Finished entries cannot
/// be cancelled; clear them instead.
pub fn cancel(game_id: i64) -> Result<DownloadJob, String> {
    let (view, abort) = {
        let mut jobs = lock();
        let job = find_mut(&mut jobs, game_id).ok_or_else(|| "download not found".to_string())?;
        match job.state {
            JobState::Waiting | JobState::Downloading | JobState::Paused => {
                abort_and_snapshot(job, JobState::Cancelled)
            }
            _ => return Err("this download has already finished".to_string()),
        }
    };
    if let Some(abort) = abort {
        abort.abort();
    }
    Ok(view)
}

/// Remove a finished entry from the list. Never touches disk.
/// A running download must be cancelled first.
pub fn clear(game_id: i64) -> Result<(), String> {
    let mut jobs = lock();
    let position = jobs
        .iter()
        .position(|job| job.view.game_id == game_id)
        .ok_or_else(|| "download not found".to_string())?;
    match jobs[position].state {
        JobState::Waiting | JobState::Downloading => {
            Err("cancel the download before clearing it".to_string())
        }
        _ => {
            jobs.remove(position);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    // The registry is process-global and tests run in parallel,
    // so each test owns a distinct game id range and never
    // clears the whole registry.
    fn job(game_id: i64) -> DownloadJob {
        get(game_id).expect("job exists")
    }

    fn begin_downloading(game_id: i64, title: &str, total: u64) {
        begin(game_id, title, total).unwrap();
        start_downloading(game_id);
    }

    #[test]
    fn state_machine_happy_path() {
        begin(9101, "Game", 100).unwrap();
        assert_eq!(
            job(9101).state,
            "waiting",
            "registered jobs wait until their loop starts"
        );
        start_downloading(9101);
        assert_eq!(job(9101).state, "downloading");
        update_progress(9101, 40, 100);
        assert_eq!(job(9101).downloaded_bytes, 40);
        mark_done(9101);
        let done = job(9101);
        assert_eq!(done.state, "done");
        assert_eq!(done.downloaded_bytes, 100, "done reports the full total");
        // A finished job cannot be paused or cancelled.
        assert!(pause(9101).is_err());
        assert!(cancel(9101).is_err());
        clear(9101).unwrap();
        assert!(get(9101).is_none(), "clear removes the entry");
    }

    #[test]
    fn pause_then_resume_then_fail() {
        begin_downloading(9102, "Game", 10);
        let paused = pause(9102).unwrap();
        assert_eq!(paused.state, "paused");
        // Pausing a paused job is a plain error, not a state change.
        assert!(pause(9102).is_err());
        assert_eq!(job(9102).state, "paused");
        let resumed = try_resume(9102).unwrap();
        assert_eq!(resumed.state, "downloading");
        mark_failed(9102, "boom");
        let failed = job(9102);
        assert_eq!(failed.state, "failed");
        assert_eq!(failed.error.as_deref(), Some("boom"));
        // A failed download can be resumed again (retry).
        assert_eq!(try_resume(9102).unwrap().state, "downloading");
    }

    #[test]
    fn cancel_from_downloading_and_paused_and_clear_rules() {
        begin_downloading(9103, "Game", 10);
        // Cannot clear a running download.
        assert!(clear(9103).is_err());
        let cancelled = cancel(9103).unwrap();
        assert_eq!(cancelled.state, "cancelled");
        // Cancelled entries clear, and resume works before clearing.
        begin_downloading(9104, "Other", 10);
        pause(9104).unwrap();
        assert_eq!(cancel(9104).unwrap().state, "cancelled");
        clear(9104).unwrap();
        assert!(get(9104).is_none());
        // Unknown games fail plainly.
        assert!(pause(9999).is_err());
        assert!(cancel(9999).is_err());
        assert!(clear(9999).is_err());
        assert!(try_resume(9999).is_err());
    }

    #[test]
    fn double_begin_is_refused_while_downloading() {
        begin(9105, "Game", 10).unwrap();
        start_downloading(9105);
        assert!(begin(9105, "Game", 10).is_err());
        pause(9105).unwrap();
        // After a pause, Play may begin the same game again.
        begin(9105, "Game", 10).unwrap();
        start_downloading(9105);
        assert_eq!(job(9105).state, "downloading");
    }

    #[test]
    fn cancel_keeps_the_partial_file_on_disk() {
        let dir: PathBuf = std::env::temp_dir().join(format!(
            "retro-hub-downloads-test-{}-9106",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let part = dir.join("disc.iso");
        std::fs::write(&part, b"partial-bytes").unwrap();

        // A running job whose task is parked forever, like a
        // download_file call awaiting the next chunk. Needs a
        // runtime for the task; the registry itself is sync.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            begin_downloading(9106, "Game", 100);
            let handle = tokio::task::spawn(async {
                std::future::pending::<()>().await;
            });
            set_abort_handle(9106, handle.abort_handle());
            let cancelled = cancel(9106).unwrap();
            assert_eq!(cancelled.state, "cancelled");
            for _ in 0..100 {
                if handle.is_finished() {
                    break;
                }
                tokio::task::yield_now().await;
            }
            assert!(handle.is_finished(), "cancel aborts the download task");
        });
        // The whole point of cancel: the partial data survives.
        assert_eq!(std::fs::read(&part).unwrap(), b"partial-bytes");
        // And clearing the entry still deletes nothing.
        clear(9106).unwrap();
        assert_eq!(std::fs::read(&part).unwrap(), b"partial-bytes");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn list_keeps_start_order_and_states() {
        begin_downloading(9107, "First", 10);
        begin_downloading(9108, "Second", 20);
        mark_done(9107);
        let jobs = list();
        let mine: Vec<&DownloadJob> = jobs
            .iter()
            .filter(|j| j.game_id == 9107 || j.game_id == 9108)
            .collect();
        assert_eq!(mine.len(), 2, "both jobs listed");
        assert_eq!(mine[0].game_id, 9107, "start order kept");
        assert_eq!(mine[0].state, "done");
        assert_eq!(mine[1].state, "downloading");
        assert_eq!(mine[1].title, "Second");
    }

    #[test]
    fn active_download_in_only_counts_waiting_and_downloading() {
        let job = |state: &str| DownloadJob {
            game_id: 1,
            title: "Game".to_string(),
            state: state.to_string(),
            downloaded_bytes: 0,
            total_bytes: 1,
            error: None,
        };
        assert!(!active_download_in(&[]), "empty list is inactive");
        for state in ["paused", "cancelled", "done", "failed"] {
            assert!(!active_download_in(&[job(state)]), "{state} is not active");
        }
        for state in ["waiting", "downloading"] {
            assert!(active_download_in(&[job(state)]), "{state} is active");
        }
        assert!(active_download_in(&[job("done"), job("downloading")]));
    }
}
