//! Timed Achievement Unlocker background service.
//!
//! Ports the timed unlocker loop from `backend/Services/AutomationEngine.cs`:
//! take the head of the persisted queue, fetch SAM data, pick the rarest
//! unlockable achievement, wait a random delay (cancellable), unlock one
//! achievement, and record it in the recent-unlocks list.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::Mutex as AsyncMutex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::{AchievementItem, QueuedGameRef, RecentUnlockItem, TimedUnlockerState};
use crate::steam::engine::{EngineError, SteamEngine};
use crate::storage::{Storage, StoredTimedUnlockerSettings};

pub const NO_ACTIVE_ACCOUNT_MESSAGE: &str =
    "Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ.";
pub const EMPTY_QUEUE_MESSAGE: &str =
    "Hàng đợi trò chơi đang trống. Vui lòng thêm ít nhất 1 trò chơi.";
const START_RUNTIME_ERROR_MESSAGE: &str =
    "Không thể khởi động Mở khóa hẹn giờ vì thiếu tokio runtime.";
const OVERLAY_SOURCE: &str = "unlocker";
const MAX_RECENT_UNLOCKS: usize = 40;

/// A background task that is aborted when dropped.
#[derive(Default)]
struct AbortOnDrop {
    handle: Option<JoinHandle<()>>,
}

impl AbortOnDrop {
    fn new(handle: JoinHandle<()>) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    fn abort(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }

    async fn abort_and_wait(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
            let _ = handle.await;
        }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.abort();
    }
}

/// Background timed achievement unlocker.
pub struct TimedUnlocker {
    state: Mutex<TimedUnlockerState>,
    cts: Mutex<Option<CancellationToken>>,
    task: Mutex<Option<AbortOnDrop>>,
    /// Incremented whenever a new run is installed. `stop()` only performs
    /// its post-await cleanup when this still matches the run it stopped.
    generation: AtomicU64,
    /// Serializes overlay writes/clears between the loop and stop cleanup so
    /// an older stop cannot clear a newer run's overlay.
    overlay_gate: AsyncMutex<()>,
    engine: Arc<SteamEngine>,
    storage: Arc<Storage>,
}

impl TimedUnlocker {
    /// Create the service, loading persisted unlocker settings into state.
    pub fn new(engine: Arc<SteamEngine>, storage: Arc<Storage>) -> Arc<Self> {
        let saved = storage.timed_unlocker_settings();
        let state = TimedUnlockerState {
            interval_min_sec: saved.interval_min_sec,
            interval_max_sec: saved.interval_max_sec,
            idle_while_unlocking: saved.idle_while_unlocking,
            skip_hidden: saved.skip_hidden,
            queue: saved.queue,
            ..TimedUnlockerState::default()
        };
        Arc::new(Self {
            state: Mutex::new(state),
            cts: Mutex::new(None),
            task: Mutex::new(None),
            generation: AtomicU64::new(0),
            overlay_gate: AsyncMutex::new(()),
            engine,
            storage,
        })
    }

    pub fn get_state(&self) -> TimedUnlockerState {
        self.lock_state().clone()
    }

    /// Validate, clamp, clean and persist the queue/interval configuration.
    pub fn update_config(
        &self,
        queue: Vec<QueuedGameRef>,
        interval_min_sec: i32,
        interval_max_sec: i32,
        idle_while_unlocking: bool,
        skip_hidden: bool,
    ) -> Result<TimedUnlockerState, EngineError> {
        // Hold the state lock across the storage write so a concurrent loop
        // persisting its queue snapshot cannot overwrite this config after we
        // read state. This matches run_loop's state -> storage lock order.
        let mut state = self.lock_state();
        let (min_sec, max_sec) = clamp_intervals(interval_min_sec, interval_max_sec);
        let cleaned = clean_queue(&queue, |app_id| self.engine.get_known_game_name(app_id));
        let settings = StoredTimedUnlockerSettings {
            interval_min_sec: min_sec,
            interval_max_sec: max_sec,
            idle_while_unlocking,
            skip_hidden,
            queue: cleaned.clone(),
        };
        self.storage.save_timed_unlocker_settings(&settings)?;

        state.interval_min_sec = min_sec;
        state.interval_max_sec = max_sec;
        state.idle_while_unlocking = idle_while_unlocking;
        state.skip_hidden = skip_hidden;
        state.queue = cleaned;
        if !state.is_running {
            clear_transient_state(&mut state);
        }
        Ok(state.clone())
    }

    /// Start the unlocker loop. Requires an active Steam account and a
    /// non-empty queue.
    pub fn start(self: &Arc<Self>) -> Result<TimedUnlockerState, EngineError> {
        let has_active_account = self.engine.active_account().is_some();
        self.start_with_active(has_active_account)
    }

    fn start_with_active(
        self: &Arc<Self>,
        has_active_account: bool,
    ) -> Result<TimedUnlockerState, EngineError> {
        if !has_active_account {
            return Err(EngineError::Steam(NO_ACTIVE_ACCOUNT_MESSAGE.to_string()));
        }

        let mut state = self.lock_state();
        if state.is_running {
            return Ok(state.clone());
        }
        if state.queue.is_empty() {
            return Err(EngineError::Steam(EMPTY_QUEUE_MESSAGE.to_string()));
        }

        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| EngineError::Local(START_RUNTIME_ERROR_MESSAGE.to_string()))?;

        // Publish a new generation before installing the run so an older
        // stop() awaiting task teardown knows it must not clean up this run.
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;

        // Cancel any previous token and abort the previous task before
        // starting a new loop.
        let previous_ct = self.lock_cts().take();
        let previous_task = self.lock_task().take();
        if let Some(ct) = previous_ct {
            ct.cancel();
        }
        drop(previous_task);

        let ct = CancellationToken::new();
        {
            *self.lock_cts() = Some(ct.clone());
        }
        state.is_running = true;
        state.started_at_ms = now_unix_millis();
        state.unlocked_this_session = 0;

        let this = Arc::clone(self);
        let loop_ct = ct.clone();
        let abort = AbortOnDrop::new(handle.spawn(async move {
            this.run_loop_for_generation(loop_ct, generation).await;
        }));
        {
            *self.lock_task() = Some(abort);
        }
        Ok(state.clone())
    }

    /// Stop the loop, cancel the pending sleep/task, clear transient state and
    /// clear the `unlocker` overlay idling source.
    pub async fn stop(&self) -> TimedUnlockerState {
        let (stopped_generation, ct, task) = {
            let mut state = self.lock_state();
            let stopped_generation = self.generation.load(Ordering::SeqCst);
            state.is_running = false;
            clear_transient_state(&mut state);
            (
                stopped_generation,
                self.lock_cts().take(),
                self.lock_task().take(),
            )
        };
        if let Some(ct) = ct {
            ct.cancel();
        }
        if let Some(mut task) = task {
            task.abort_and_wait().await;
        }

        // A loop that passed its cancellation check just before stop() could
        // have written transient fields while the task was being aborted, and
        // a new start() could have installed a newer run during the await.
        // Only clear state and overlay when this stop still owns the latest
        // generation, and serialize the overlay clear with loop overlay
        // writes so a newer run's overlay is never wiped.
        let _overlay_gate = self.overlay_gate.lock().await;
        let should_clear = {
            let mut state = self.lock_state();
            if self.is_current_generation(stopped_generation) {
                state.is_running = false;
                clear_transient_state(&mut state);
                true
            } else {
                false
            }
        };
        if should_clear {
            self.engine
                .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                .await;
        }
        drop(_overlay_gate);
        self.get_state()
    }

    /// Stop the service and clear its resources.
    pub async fn shutdown(&self) {
        let _ = self.stop().await;
    }

    /// Main timed unlocker loop. Runs until cancelled, queue exhausted, or an
    /// engine error occurs. The overlay idling source is always cleared on
    /// exit.
    pub async fn run_loop(self: Arc<Self>, ct: CancellationToken) {
        let generation = self.generation.load(Ordering::SeqCst);
        self.run_loop_for_generation(ct, generation).await;
    }

    async fn run_loop_for_generation(self: Arc<Self>, ct: CancellationToken, generation: u64) {
        loop {
            if ct.is_cancelled() || !self.is_current_generation(generation) {
                break;
            }

            let (head_game, skip_hidden, idle_while, min_sec, max_sec) = {
                let state = self.lock_state();
                if ct.is_cancelled() || !self.is_current_generation(generation) {
                    break;
                }
                let Some(head) = state.queue.first().cloned() else {
                    break;
                };
                (
                    head,
                    state.skip_hidden,
                    state.idle_while_unlocking,
                    state.interval_min_sec,
                    state.interval_max_sec,
                )
            };

            let sam = match self.engine.get_sam_data(head_game.app_id).await {
                Ok(sam) => sam,
                Err(_) => break,
            };
            if ct.is_cancelled() || !self.is_current_generation(generation) {
                break;
            }

            let candidates = select_achievement_candidates(&sam.achievements, skip_hidden);
            if candidates.is_empty() {
                // Finished game: drop it from the queue and persist.
                {
                    let mut state = self.lock_state();
                    if ct.is_cancelled() || !self.is_current_generation(generation) {
                        break;
                    }
                    state
                        .queue
                        .retain(|queued| queued.app_id != head_game.app_id);
                    let settings = StoredTimedUnlockerSettings {
                        interval_min_sec: state.interval_min_sec,
                        interval_max_sec: state.interval_max_sec,
                        idle_while_unlocking: state.idle_while_unlocking,
                        skip_hidden: state.skip_hidden,
                        queue: state.queue.clone(),
                    };
                    let _ = self.storage.save_timed_unlocker_settings(&settings);
                }
                // Do not keep advertising an exhausted game while the next
                // queue entry is fetched.
                self.clear_overlay_if_current(generation).await;
                continue;
            }

            let next_achievement = candidates[0].clone();
            let delay_sec = random_delay_secs(min_sec, max_sec);
            let target_ms = now_unix_millis() + i64::from(delay_sec) * 1000;
            let overlay = if idle_while {
                vec![head_game.app_id]
            } else {
                Vec::new()
            };
            if !self.set_overlay_if_current(generation, &overlay).await {
                break;
            }

            let game_name = if sam.game_name.trim().is_empty() {
                head_game.name.clone()
            } else {
                sam.game_name.clone()
            };
            {
                let mut state = self.lock_state();
                if ct.is_cancelled() || !self.is_current_generation(generation) {
                    break;
                }
                state.current_app_id = Some(head_game.app_id);
                state.current_app_name = Some(game_name.clone());
                state.next_achievement_name = Some(next_achievement.name.clone());
                state.next_unlock_at_ms = Some(target_ms);
                state.remaining_count = candidates.len() as i32;
            }

            if !cancellable_sleep(Duration::from_secs(u64::from(delay_sec)), &ct).await
                || ct.is_cancelled()
                || !self.is_current_generation(generation)
            {
                break;
            }

            if self
                .engine
                .update_sam_achievements(
                    head_game.app_id,
                    std::slice::from_ref(&next_achievement.id),
                    &[],
                )
                .await
                .is_err()
            {
                break;
            }
            if !self.is_current_generation(generation) {
                break;
            }

            let unlocked_at_ms = now_unix_millis();
            {
                let mut state = self.lock_state();
                if !self.is_current_generation(generation) {
                    break;
                }
                record_unlock(
                    &mut state,
                    head_game.app_id,
                    &game_name,
                    &next_achievement,
                    candidates.len(),
                    unlocked_at_ms,
                );
            }
        }

        // Finally-style cleanup on every exit path, including cancellation.
        // A superseded run must not clear a newer run's overlay or state.
        self.clear_overlay_if_current(generation).await;
        if !ct.is_cancelled() {
            let mut state = self.lock_state();
            if self.is_current_generation(generation) {
                state.is_running = false;
                clear_transient_state(&mut state);
            }
        }
    }

    fn is_current_generation(&self, generation: u64) -> bool {
        self.generation.load(Ordering::SeqCst) == generation
    }

    async fn set_overlay_if_current(&self, generation: u64, app_ids: &[i32]) -> bool {
        let _gate = self.overlay_gate.lock().await;
        if !self.is_current_generation(generation) {
            return false;
        }
        self.engine
            .set_overlay_idling_apps(OVERLAY_SOURCE, app_ids)
            .await;
        true
    }

    async fn clear_overlay_if_current(&self, generation: u64) {
        let _gate = self.overlay_gate.lock().await;
        if self.is_current_generation(generation) {
            self.engine
                .set_overlay_idling_apps(OVERLAY_SOURCE, &[])
                .await;
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, TimedUnlockerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_cts(&self) -> MutexGuard<'_, Option<CancellationToken>> {
        self.cts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_task(&self) -> MutexGuard<'_, Option<AbortOnDrop>> {
        self.task
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Filter out achieved/protected (and optionally hidden) achievements, then
/// sort by global unlock percentage descending (`None` counts as 50.0).
/// Ties preserve input order.
pub fn select_achievement_candidates(
    achievements: &[AchievementItem],
    skip_hidden: bool,
) -> Vec<AchievementItem> {
    let mut candidates: Vec<AchievementItem> = achievements
        .iter()
        .filter(|achievement| {
            !achievement.achieved
                && !achievement.protected_by_server
                && (!skip_hidden || !achievement.hidden)
        })
        .cloned()
        .collect();
    candidates.sort_by(|left, right| {
        let left_percent = left.global_percent.unwrap_or(50.0);
        let right_percent = right.global_percent.unwrap_or(50.0);
        right_percent
            .partial_cmp(&left_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    candidates
}

/// Filter invalid app ids, dedupe by first occurrence and fill blank names
/// through `known_name`.
pub fn clean_queue(
    queue: &[QueuedGameRef],
    known_name: impl Fn(i32) -> String,
) -> Vec<QueuedGameRef> {
    let mut cleaned = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for game in queue {
        if game.app_id <= 0 || !seen.insert(game.app_id) {
            continue;
        }
        let name = if game.name.trim().is_empty() {
            known_name(game.app_id)
        } else {
            game.name.clone()
        };
        cleaned.push(QueuedGameRef {
            app_id: game.app_id,
            name,
        });
    }
    cleaned
}

/// Clamp interval bounds matching the C# defaults: non-positive min -> 30,
/// non-positive max -> 90; min in 5..=3600, max in min..=7200.
pub fn clamp_intervals(min_sec: i32, max_sec: i32) -> (i32, i32) {
    let min = (if min_sec <= 0 { 30 } else { min_sec }).clamp(5, 3600);
    let max = (if max_sec <= 0 { 90 } else { max_sec }).clamp(min, 7200);
    (min, max)
}

/// Pick a random delay in `[min, max]` (inclusive) using 4 random bytes,
/// falling back to `min` if the RNG is unavailable.
pub fn random_delay_secs(min: i32, max: i32) -> u32 {
    let lower = min.max(0) as u32;
    let upper = (max as i64).max(i64::from(lower)) as u32;
    if upper <= lower {
        return lower;
    }
    let span = u64::from(upper - lower) + 1;
    let mut bytes = [0u8; 4];
    if getrandom::fill(&mut bytes).is_err() {
        return lower;
    }
    let roll = u64::from(u32::from_le_bytes(bytes));
    (u64::from(lower) + (roll % span)) as u32
}

fn clear_transient_state(state: &mut TimedUnlockerState) {
    state.current_app_id = None;
    state.current_app_name = None;
    state.next_achievement_name = None;
    state.next_unlock_at_ms = None;
}

fn record_unlock(
    state: &mut TimedUnlockerState,
    app_id: i32,
    game_name: &str,
    achievement: &AchievementItem,
    candidates_len: usize,
    unlocked_at_ms: i64,
) {
    state.unlocked_this_session += 1;
    state.remaining_count = candidates_len.saturating_sub(1) as i32;
    push_recent_unlock(
        state,
        RecentUnlockItem {
            app_id,
            game_name: game_name.to_string(),
            achievement_id: achievement.id.clone(),
            achievement_name: achievement.name.clone(),
            icon_url: achievement.icon_unlocked.clone(),
            unlocked_at_ms,
        },
    );
}

fn push_recent_unlock(state: &mut TimedUnlockerState, item: RecentUnlockItem) {
    state.recent_unlocks.insert(0, item);
    if state.recent_unlocks.len() > MAX_RECENT_UNLOCKS {
        state.recent_unlocks.truncate(MAX_RECENT_UNLOCKS);
    }
}

async fn cancellable_sleep(duration: Duration, ct: &CancellationToken) -> bool {
    tokio::select! {
        biased;
        _ = ct.cancelled() => false,
        _ = tokio::time::sleep(duration) => !ct.is_cancelled(),
    }
}

fn now_unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AchievementItem, QueuedGameRef, RecentUnlockItem, TimedUnlockerState};
    use crate::secrets::SecretVault;
    use crate::services::http::HttpClient;
    use crate::services::local_steam::LocalSteam;
    use crate::storage::{Storage, StoredTimedUnlockerSettings};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    fn test_parts() -> (tempfile::TempDir, Arc<Storage>, Arc<SteamEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([7u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(Arc::clone(&storage), local_steam);
        (dir, storage, engine)
    }

    fn test_service() -> (
        tempfile::TempDir,
        Arc<Storage>,
        Arc<SteamEngine>,
        Arc<TimedUnlocker>,
    ) {
        let (dir, storage, engine) = test_parts();
        let service = TimedUnlocker::new(Arc::clone(&engine), Arc::clone(&storage));
        (dir, storage, engine, service)
    }

    fn achievement(id: &str, global_percent: Option<f64>) -> AchievementItem {
        AchievementItem {
            id: id.to_string(),
            name: format!("Achievement {id}"),
            icon_unlocked: format!("https://cdn.example/{id}.png"),
            global_percent,
            ..AchievementItem::default()
        }
    }

    /// Guard dropped when the spawned task is aborted; it writes transient
    /// fields to simulate a loop that raced stop() before cancellation.
    struct WriteStaleOnDrop {
        service: Arc<TimedUnlocker>,
        dropped: Arc<AtomicBool>,
    }

    impl Drop for WriteStaleOnDrop {
        fn drop(&mut self) {
            let mut state = self.service.lock_state();
            state.is_running = false;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Stale Game".into());
            state.next_achievement_name = Some("Stale Achievement".into());
            state.next_unlock_at_ms = Some(1234);
            self.dropped.store(true, Ordering::SeqCst);
        }
    }

    async fn spawn_stale_writer(service: &Arc<TimedUnlocker>) -> (AbortOnDrop, Arc<AtomicBool>) {
        let dropped = Arc::new(AtomicBool::new(false));
        let owner = Arc::clone(service);
        let dropped_flag = Arc::clone(&dropped);
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let handle = tokio::spawn(async move {
            let _guard = WriteStaleOnDrop {
                service: owner,
                dropped: dropped_flag,
            };
            let _ = ready_tx.send(());
            std::future::pending::<()>().await;
        });
        ready_rx.await.unwrap();
        (AbortOnDrop::new(handle), dropped)
    }

    /// Guard dropped when the stopped run's task is aborted; installs a fresh
    /// generation/run state during stop()'s await to simulate a new start().
    struct StartNewRunOnDrop {
        service: Arc<TimedUnlocker>,
        fired: Arc<AtomicBool>,
        new_task: Option<AbortOnDrop>,
    }

    impl Drop for StartNewRunOnDrop {
        fn drop(&mut self) {
            let mut state = self.service.lock_state();
            let _ = self.service.generation.fetch_add(1, Ordering::SeqCst);
            *self.service.lock_cts() = Some(CancellationToken::new());
            if let Some(task) = self.new_task.take() {
                *self.service.lock_task() = Some(task);
            }
            state.is_running = true;
            state.started_at_ms = 4242;
            state.current_app_id = Some(888);
            state.current_app_name = Some("New Run Game".into());
            state.next_achievement_name = Some("New Run Achievement".into());
            state.next_unlock_at_ms = Some(4321);
            self.fired.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn select_achievement_candidates_filters_and_sorts_descending() {
        let mut achieved = achievement("achieved", Some(99.0));
        achieved.achieved = true;
        let mut protected = achievement("protected", Some(98.0));
        protected.protected_by_server = true;
        let mut hidden = achievement("hidden", Some(97.0));
        hidden.hidden = true;

        let items = vec![
            achievement("low", Some(10.0)),
            achievement("none", None),
            achievement("high", Some(80.0)),
            achieved,
            protected,
            hidden,
            achievement("mid", Some(50.0)),
        ];

        let selected = select_achievement_candidates(&items, false);
        let ids: Vec<&str> = selected.iter().map(|item| item.id.as_str()).collect();
        // `none` (None -> 50.0) appears before `mid` (50.0) due to input
        // order; `low` is last.
        assert_eq!(ids, vec!["hidden", "high", "none", "mid", "low"]);

        let skip_hidden = select_achievement_candidates(&items, true);
        let ids: Vec<&str> = skip_hidden.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["high", "none", "mid", "low"]);
    }

    #[test]
    fn select_achievement_candidates_ties_are_stable_and_none_equals_50() {
        let items = vec![
            achievement("first_low", Some(10.0)),
            achievement("none_a", None),
            achievement("top", Some(75.0)),
            achievement("explicit_50", Some(50.0)),
            achievement("second_low", Some(10.0)),
            achievement("none_b", None),
        ];
        let selected = select_achievement_candidates(&items, false);
        let ids: Vec<&str> = selected.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "top",
                "none_a",
                "explicit_50",
                "none_b",
                "first_low",
                "second_low"
            ]
        );
    }

    #[test]
    fn clamp_intervals_applies_defaults_and_bounds() {
        assert_eq!(clamp_intervals(0, 0), (30, 90));
        assert_eq!(clamp_intervals(-5, -1), (30, 90));
        assert_eq!(clamp_intervals(1, 50), (5, 50));
        assert_eq!(clamp_intervals(10, 5), (10, 10));
        assert_eq!(clamp_intervals(100, 0), (100, 100));
        assert_eq!(clamp_intervals(3600, 0), (3600, 3600));
        assert_eq!(clamp_intervals(10, 9999), (10, 7200));
        assert_eq!(clamp_intervals(9999, 9999), (3600, 7200));
        assert_eq!(clamp_intervals(-1, 7200), (30, 7200));
    }

    #[test]
    fn clean_queue_filters_dedupes_and_fills_blank_names() {
        let queue = vec![
            QueuedGameRef {
                app_id: 0,
                name: "Zero".into(),
            },
            QueuedGameRef {
                app_id: -3,
                name: "Negative".into(),
            },
            QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            },
            QueuedGameRef {
                app_id: 730,
                name: "Duplicate Name".into(),
            },
            QueuedGameRef {
                app_id: 440,
                name: "   ".into(),
            },
            QueuedGameRef {
                app_id: 10,
                name: "Team Fortress 2".into(),
            },
            QueuedGameRef {
                app_id: 440,
                name: "TF2 duplicate".into(),
            },
        ];
        let cleaned = clean_queue(&queue, |app_id| format!("Known {app_id}"));
        assert_eq!(
            cleaned,
            vec![
                QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                },
                QueuedGameRef {
                    app_id: 440,
                    name: "Known 440".into(),
                },
                QueuedGameRef {
                    app_id: 10,
                    name: "Team Fortress 2".into(),
                },
            ]
        );
    }

    #[test]
    fn clean_queue_keeps_first_name_even_if_later_duplicate_has_name() {
        let queue = vec![
            QueuedGameRef {
                app_id: 5,
                name: "".into(),
            },
            QueuedGameRef {
                app_id: 5,
                name: "Later Name".into(),
            },
        ];
        let calls = std::cell::Cell::new(0);
        let cleaned = clean_queue(&queue, |app_id| {
            calls.set(calls.get() + 1);
            format!("Known {app_id}")
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(
            cleaned,
            vec![QueuedGameRef {
                app_id: 5,
                name: "Known 5".into(),
            }]
        );
    }

    #[test]
    fn random_delay_secs_stays_within_inclusive_bounds() {
        for _ in 0..200 {
            let value = random_delay_secs(30, 90);
            assert!((30..=90).contains(&value), "value out of range: {value}");
        }
        for _ in 0..50 {
            assert_eq!(random_delay_secs(5, 5), 5);
            let value = random_delay_secs(5, 6);
            assert!((5..=6).contains(&value));
        }
        assert_eq!(random_delay_secs(0, 0), 0);
    }

    #[test]
    fn new_loads_persisted_settings_and_starts_stopped() {
        let (_dir, storage, engine) = test_parts();
        let fresh = TimedUnlocker::new(Arc::clone(&engine), Arc::clone(&storage));
        let state = fresh.get_state();
        assert!(!state.is_running);
        assert_eq!(state.started_at_ms, 0);
        assert_eq!(state.interval_min_sec, 30);
        assert_eq!(state.interval_max_sec, 90);
        assert!(state.idle_while_unlocking);
        assert!(!state.skip_hidden);
        assert!(state.queue.is_empty());
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert_eq!(state.unlocked_this_session, 0);
        assert_eq!(state.remaining_count, 0);
        assert!(state.recent_unlocks.is_empty());

        storage
            .save_timed_unlocker_settings(&StoredTimedUnlockerSettings {
                interval_min_sec: 12,
                interval_max_sec: 34,
                idle_while_unlocking: false,
                skip_hidden: true,
                queue: vec![QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                }],
            })
            .unwrap();

        let loaded = TimedUnlocker::new(Arc::clone(&engine), Arc::clone(&storage));
        let state = loaded.get_state();
        assert!(!state.is_running);
        assert_eq!(state.interval_min_sec, 12);
        assert_eq!(state.interval_max_sec, 34);
        assert!(!state.idle_while_unlocking);
        assert!(state.skip_hidden);
        assert_eq!(
            state.queue,
            vec![QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            }]
        );
    }

    #[test]
    fn update_config_clamps_cleans_persists_and_resets_transient_state() {
        let (_dir, storage, _engine, service) = test_service();
        {
            let mut state = service.lock_state();
            state.current_app_id = Some(999);
            state.current_app_name = Some("Old Game".into());
            state.next_achievement_name = Some("Old Achievement".into());
            state.next_unlock_at_ms = Some(1234);
        }

        let state = service
            .update_config(
                vec![
                    QueuedGameRef {
                        app_id: 0,
                        name: "Zero".into(),
                    },
                    QueuedGameRef {
                        app_id: -5,
                        name: "Negative".into(),
                    },
                    QueuedGameRef {
                        app_id: 730,
                        name: "Counter-Strike 2".into(),
                    },
                    QueuedGameRef {
                        app_id: 730,
                        name: "Duplicate".into(),
                    },
                    QueuedGameRef {
                        app_id: 440,
                        name: "   ".into(),
                    },
                ],
                0,
                0,
                false,
                true,
            )
            .unwrap();

        assert_eq!(state.interval_min_sec, 30);
        assert_eq!(state.interval_max_sec, 90);
        assert!(!state.idle_while_unlocking);
        assert!(state.skip_hidden);
        assert_eq!(
            state.queue,
            vec![
                QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                },
                QueuedGameRef {
                    app_id: 440,
                    name: "App 440".into(),
                },
            ]
        );
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());

        let stored = storage.timed_unlocker_settings();
        assert_eq!(stored.interval_min_sec, 30);
        assert_eq!(stored.interval_max_sec, 90);
        assert!(!stored.idle_while_unlocking);
        assert!(stored.skip_hidden);
        assert_eq!(stored.queue, state.queue);
    }

    #[test]
    fn update_config_preserves_transient_state_when_running() {
        let (_dir, _storage, _engine, service) = test_service();
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Counter-Strike 2".into());
            state.next_achievement_name = Some("Win".into());
            state.next_unlock_at_ms = Some(9999);
        }

        let state = service
            .update_config(
                vec![QueuedGameRef {
                    app_id: 440,
                    name: "Team Fortress 2".into(),
                }],
                9999,
                9999,
                true,
                false,
            )
            .unwrap();

        assert_eq!(state.interval_min_sec, 3600);
        assert_eq!(state.interval_max_sec, 7200);
        assert!(state.idle_while_unlocking);
        assert!(!state.skip_hidden);
        assert!(state.is_running);
        assert_eq!(state.current_app_id, Some(730));
        assert_eq!(state.current_app_name.as_deref(), Some("Counter-Strike 2"));
        assert_eq!(state.next_achievement_name.as_deref(), Some("Win"));
        assert_eq!(state.next_unlock_at_ms, Some(9999));
    }

    #[test]
    fn update_config_propagates_storage_error_and_keeps_state() {
        let (_dir, storage, _engine, service) = test_service();
        let before = service.get_state();
        let path = storage.root_dir().join("user_lists.json");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();

        let err = service
            .update_config(
                vec![QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                }],
                10,
                20,
                false,
                true,
            )
            .unwrap_err();
        assert!(matches!(err, EngineError::Storage(_)));
        assert_eq!(service.get_state(), before);
    }

    #[test]
    fn update_config_acquires_state_lock_before_persisting() {
        let (_dir, storage, _engine, service) = test_service();
        assert_eq!(storage.timed_unlocker_settings().interval_min_sec, 30);

        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handle = {
            let service = Arc::clone(&service);
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                service
                    .update_config(
                        vec![QueuedGameRef {
                            app_id: 730,
                            name: "Counter-Strike 2".into(),
                        }],
                        10,
                        20,
                        true,
                        false,
                    )
                    .unwrap();
            })
        };

        // Hold the state lock: the worker must block before writing storage.
        let guard = service.lock_state();
        barrier.wait();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let during = storage.timed_unlocker_settings();
        assert_eq!(during.interval_min_sec, 30);
        assert_eq!(during.interval_max_sec, 90);
        assert!(during.queue.is_empty());
        drop(guard);
        handle.join().unwrap();

        let stored = storage.timed_unlocker_settings();
        assert_eq!(stored.interval_min_sec, 10);
        assert_eq!(stored.interval_max_sec, 20);
        assert_eq!(stored.queue.len(), 1);
        let state = service.get_state();
        assert_eq!(state.interval_min_sec, 10);
        assert_eq!(state.interval_max_sec, 20);
        assert_eq!(state.queue.len(), 1);
    }

    #[test]
    fn start_requires_active_account_with_exact_message() {
        let (_dir, _storage, _engine, service) = test_service();
        // Empty queue still reports the missing active account first.
        let err = service.start().unwrap_err();
        assert_eq!(
            err.to_string(),
            "Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ."
        );

        service
            .update_config(
                vec![QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                }],
                10,
                20,
                true,
                false,
            )
            .unwrap();
        let err = service.start().unwrap_err();
        assert!(matches!(
            &err,
            EngineError::Steam(message) if message == NO_ACTIVE_ACCOUNT_MESSAGE
        ));
        assert_eq!(
            err.to_string(),
            "Vui lòng đăng nhập tài khoản Steam trước khi chạy Mở khóa hẹn giờ."
        );
        assert!(!service.get_state().is_running);
    }

    #[test]
    fn start_rejects_empty_queue_with_exact_message() {
        let (_dir, _storage, _engine, service) = test_service();
        let err = service.start_with_active(true).unwrap_err();
        assert!(matches!(
            &err,
            EngineError::Steam(message) if message == EMPTY_QUEUE_MESSAGE
        ));
        assert_eq!(
            err.to_string(),
            "Hàng đợi trò chơi đang trống. Vui lòng thêm ít nhất 1 trò chơi."
        );
        assert!(!service.get_state().is_running);
    }

    #[test]
    fn start_returns_running_state_when_already_running() {
        let (_dir, _storage, _engine, service) = test_service();
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.started_at_ms = 12345;
            state.queue = vec![QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            }];
        }

        let state = service.start_with_active(true).unwrap();
        assert!(state.is_running);
        assert_eq!(state.started_at_ms, 12345);
    }

    #[test]
    fn record_unlock_updates_counters_and_recent_unlocks() {
        let mut state = TimedUnlockerState::default();
        let unlocked = achievement("ach1", Some(10.0));
        record_unlock(&mut state, 730, "Counter-Strike 2", &unlocked, 3, 555);
        assert_eq!(state.unlocked_this_session, 1);
        assert_eq!(state.remaining_count, 2);
        assert_eq!(state.recent_unlocks.len(), 1);
        let recent = &state.recent_unlocks[0];
        assert_eq!(recent.app_id, 730);
        assert_eq!(recent.game_name, "Counter-Strike 2");
        assert_eq!(recent.achievement_id, "ach1");
        assert_eq!(recent.achievement_name, "Achievement ach1");
        assert_eq!(recent.icon_url, "https://cdn.example/ach1.png");
        assert_eq!(recent.unlocked_at_ms, 555);

        // One remaining candidate goes to zero, not negative.
        record_unlock(&mut state, 730, "Counter-Strike 2", &unlocked, 1, 556);
        assert_eq!(state.unlocked_this_session, 2);
        assert_eq!(state.remaining_count, 0);
        assert_eq!(state.recent_unlocks.len(), 2);
        assert_eq!(state.recent_unlocks[0].unlocked_at_ms, 556);
    }

    #[test]
    fn recent_unlocks_are_capped_at_40() {
        let mut state = TimedUnlockerState::default();
        for index in 0..45 {
            push_recent_unlock(
                &mut state,
                RecentUnlockItem {
                    app_id: index,
                    game_name: format!("Game {index}"),
                    achievement_id: format!("ach{index}"),
                    achievement_name: format!("Ach {index}"),
                    icon_url: String::new(),
                    unlocked_at_ms: i64::from(index),
                },
            );
        }
        assert_eq!(state.recent_unlocks.len(), 40);
        assert_eq!(state.recent_unlocks[0].app_id, 44);
        assert_eq!(state.recent_unlocks[39].app_id, 5);
    }

    #[tokio::test]
    async fn stop_cancels_task_clears_state_and_overlay() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[730]).await;
        assert_eq!(engine.get_idling_status().active_app_ids, vec![730]);

        let ct = CancellationToken::new();
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Counter-Strike 2".into());
            state.next_achievement_name = Some("Win".into());
            state.next_unlock_at_ms = Some(1234);
        }
        {
            *service.lock_cts() = Some(ct.clone());
        }

        let state = service.stop().await;
        assert!(ct.is_cancelled());
        assert!(service.lock_cts().is_none());
        assert!(service.lock_task().is_none());
        assert!(!state.is_running);
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn shutdown_stops_and_clears_overlay() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[100]).await;
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(100);
        }

        service.shutdown().await;
        let state = service.get_state();
        assert!(!state.is_running);
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn stop_reclears_transient_state_after_racing_task_write() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[730]).await;
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Counter-Strike 2".into());
        }
        let (abort, dropped) = spawn_stale_writer(&service).await;
        {
            *service.lock_task() = Some(abort);
        }

        let state = service.stop().await;
        assert!(dropped.load(Ordering::SeqCst));
        assert!(!state.is_running);
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert!(service.lock_task().is_none());
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn shutdown_reclears_transient_state_after_racing_task_write() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[100]).await;
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(100);
        }
        let (abort, dropped) = spawn_stale_writer(&service).await;
        {
            *service.lock_task() = Some(abort);
        }

        service.shutdown().await;
        let state = service.get_state();
        assert!(dropped.load(Ordering::SeqCst));
        assert!(!state.is_running);
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert!(service.lock_task().is_none());
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn start_increments_generation_and_installs_new_run() {
        let (_dir, _storage, _engine, service) = test_service();
        service
            .update_config(
                vec![QueuedGameRef {
                    app_id: 730,
                    name: "Counter-Strike 2".into(),
                }],
                10,
                20,
                true,
                false,
            )
            .unwrap();
        let generation_before = service.generation.load(Ordering::SeqCst);

        let state = service.start_with_active(true).unwrap();
        assert!(state.is_running);
        assert_eq!(
            service.generation.load(Ordering::SeqCst),
            generation_before + 1
        );
        assert!(service.lock_cts().is_some());
        assert!(service.lock_task().is_some());

        let stopped = service.stop().await;
        assert!(!stopped.is_running);
        assert!(service.lock_cts().is_none());
        assert!(service.lock_task().is_none());
        assert_eq!(
            service.generation.load(Ordering::SeqCst),
            generation_before + 1
        );
    }

    #[tokio::test]
    async fn stop_does_not_clobber_run_started_during_await() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[777]).await;
        let old_ct = CancellationToken::new();
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Old Game".into());
            state.next_achievement_name = Some("Old Achievement".into());
            state.next_unlock_at_ms = Some(111);
            state.queue = vec![QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            }];
        }
        {
            *service.lock_cts() = Some(old_ct.clone());
        }

        let fired = Arc::new(AtomicBool::new(false));
        let new_task = AbortOnDrop::new(tokio::spawn(std::future::pending::<()>()));
        let owner = Arc::clone(&service);
        let fired_flag = Arc::clone(&fired);
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let handle = tokio::spawn(async move {
            let _guard = StartNewRunOnDrop {
                service: owner,
                fired: fired_flag,
                new_task: Some(new_task),
            };
            let _ = ready_tx.send(());
            std::future::pending::<()>().await;
        });
        ready_rx.await.unwrap();
        {
            *service.lock_task() = Some(AbortOnDrop::new(handle));
        }
        let old_generation = service.generation.load(Ordering::SeqCst);

        let state = service.stop().await;

        assert!(fired.load(Ordering::SeqCst));
        assert!(old_ct.is_cancelled());
        assert_eq!(
            service.generation.load(Ordering::SeqCst),
            old_generation + 1
        );
        assert!(state.is_running);
        assert_eq!(state.started_at_ms, 4242);
        assert_eq!(state.current_app_id, Some(888));
        assert_eq!(state.current_app_name.as_deref(), Some("New Run Game"));
        assert_eq!(
            state.next_achievement_name.as_deref(),
            Some("New Run Achievement")
        );
        assert_eq!(state.next_unlock_at_ms, Some(4321));
        assert!(service.lock_cts().is_some());
        assert!(!service.lock_cts().as_ref().unwrap().is_cancelled());
        assert!(service.lock_task().is_some());
        assert_eq!(engine.get_idling_status().active_app_ids, vec![777]);

        let _ = service.lock_task().take();
    }

    #[tokio::test]
    async fn run_loop_breaks_cleanly_on_engine_error_and_clears_overlay() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[730]).await;
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.current_app_name = Some("Counter-Strike 2".into());
            state.next_achievement_name = Some("Win".into());
            state.next_unlock_at_ms = Some(1);
            state.queue = vec![QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            }];
        }

        Arc::clone(&service)
            .run_loop(CancellationToken::new())
            .await;

        let state = service.get_state();
        assert!(!state.is_running);
        assert!(state.current_app_id.is_none());
        assert!(state.current_app_name.is_none());
        assert!(state.next_achievement_name.is_none());
        assert!(state.next_unlock_at_ms.is_none());
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn run_loop_cancelled_token_clears_overlay_without_resetting_state() {
        let (_dir, _storage, engine, service) = test_service();
        engine.set_overlay_idling_apps("unlocker", &[730]).await;
        {
            let mut state = service.lock_state();
            state.is_running = true;
            state.current_app_id = Some(730);
            state.queue = vec![QueuedGameRef {
                app_id: 730,
                name: "Counter-Strike 2".into(),
            }];
        }
        let ct = CancellationToken::new();
        ct.cancel();

        Arc::clone(&service).run_loop(ct).await;

        let state = service.get_state();
        // stop() owns clearing state for cancelled loops; the loop only
        // guarantees the overlay is cleared.
        assert!(state.is_running);
        assert_eq!(state.current_app_id, Some(730));
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }
}
