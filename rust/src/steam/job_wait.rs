//! Steam job correlation and wait helper.
//!
//! Raw Steam CM responses arrive asynchronously and may match a pending job
//! either by job id, by game id, or — as in the C# `SamUserStatsMsgHandler` —
//! by being the only outstanding request. Stale and duplicate responses are
//! ignored instead of corrupting a live waiter.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tokio::sync::oneshot;

/// Cap on remembered completed/cancelled job ids so duplicate responses are
/// rejected without letting the history grow without bound.
const STALE_HISTORY_LIMIT: usize = 1024;

struct Pending<T> {
    game_id: Option<u64>,
    sender: oneshot::Sender<T>,
}

struct State<T> {
    pending: HashMap<u64, Pending<T>>,
    /// Job ids that were already completed or cancelled. A late duplicate
    /// response carrying one of these must not match via the fallback.
    stale_ids: VecDeque<u64>,
}

impl<T> State<T> {
    fn is_stale(&self, job_id: u64) -> bool {
        self.stale_ids.contains(&job_id)
    }

    fn mark_stale(&mut self, job_id: u64) {
        if !self.is_stale(job_id) {
            if self.stale_ids.len() >= STALE_HISTORY_LIMIT {
                self.stale_ids.pop_front();
            }
            self.stale_ids.push_back(job_id);
        }
    }
}

pub struct JobWaiter<T> {
    state: Mutex<State<T>>,
}

impl<T> JobWaiter<T> {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                pending: HashMap::new(),
                stale_ids: VecDeque::new(),
            }),
        }
    }

    fn lock_state(&self) -> MutexGuard<'_, State<T>> {
        // A panicking waiter holder must not wedge the whole job correlator.
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Register a receiver for `job_id`, replacing any previous entry with the
    /// same job id (the old sender is dropped, cancelling the old receiver).
    pub fn register(&self, job_id: u64, game_id: Option<u64>) -> oneshot::Receiver<T> {
        let (sender, receiver) = oneshot::channel();
        let mut state = self.lock_state();
        // A fresh registration clears any stale marker from an earlier job
        // that happened to reuse this id.
        state.stale_ids.retain(|id| *id != job_id);
        state.pending.insert(job_id, Pending { game_id, sender });
        receiver
    }

    pub fn cancel(&self, job_id: u64) {
        let mut state = self.lock_state();
        if state.pending.remove(&job_id).is_some() {
            state.mark_stale(job_id);
        }
    }

    /// Complete the pending job matching `job_id`, else the first pending job
    /// with a matching `game_id`, else the sole pending job. Returns `false`
    /// when nothing matched (stale/duplicate response) or the receiver is gone.
    pub fn complete(&self, job_id: u64, game_id: Option<u64>, value: T) -> bool {
        let sender = {
            let mut state = self.lock_state();
            if state.is_stale(job_id) {
                return false;
            }
            let matched_key = if state.pending.contains_key(&job_id) {
                Some(job_id)
            } else {
                let by_game = game_id.and_then(|gid| {
                    state
                        .pending
                        .iter()
                        .find(|(_, entry)| entry.game_id == Some(gid))
                        .map(|(key, _)| *key)
                });
                by_game.or_else(|| {
                    if state.pending.len() == 1 {
                        state.pending.keys().next().copied()
                    } else {
                        None
                    }
                })
            };
            let Some(key) = matched_key else {
                return false;
            };
            let Some(entry) = state.pending.remove(&key) else {
                return false;
            };
            // Remember both the response's job id and the key we matched so
            // a replayed response cannot fall back onto another waiter.
            state.mark_stale(job_id);
            state.mark_stale(key);
            Some(entry.sender)
        };
        // Send after releasing the mutex so a slow/blocked receiver never
        // stalls registration or completion of other jobs.
        match sender {
            Some(sender) => sender.send(value).is_ok(),
            None => false,
        }
    }

    pub fn pending_len(&self) -> usize {
        self.lock_state().pending.len()
    }

    pub async fn wait_with_timeout(rx: oneshot::Receiver<T>, timeout: Duration) -> Option<T> {
        tokio::time::timeout(timeout, rx)
            .await
            .ok()
            .and_then(|result| result.ok())
    }
}

impl<T> Default for JobWaiter<T> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn resolves_by_job_id_and_supports_out_of_order() {
        let w = JobWaiter::<&'static str>::new();
        let rx1 = w.register(1, Some(100));
        let rx2 = w.register(2, Some(200));
        assert!(w.complete(2, Some(200), "two"));
        assert!(w.complete(1, Some(100), "one"));
        assert_eq!(
            JobWaiter::wait_with_timeout(rx1, Duration::from_millis(50)).await,
            Some("one")
        );
        assert_eq!(
            JobWaiter::wait_with_timeout(rx2, Duration::from_millis(50)).await,
            Some("two")
        );
        assert_eq!(w.pending_len(), 0);
    }

    #[tokio::test]
    async fn stale_and_duplicate_responses_are_ignored() {
        let w = JobWaiter::<u32>::new();
        let _a = w.register(7, Some(70));
        let _b = w.register(8, Some(80));
        assert!(!w.complete(999, Some(999), 1)); // >1 pending, no match -> ignored
        assert!(w.complete(8, Some(80), 42));
        assert!(!w.complete(8, Some(80), 43)); // duplicate rejected
        assert_eq!(w.pending_len(), 1);
    }

    #[tokio::test]
    async fn single_pending_fallback_matches_csharp_behaviour() {
        let w = JobWaiter::<u32>::new();
        let rx = w.register(5, Some(50));
        assert!(w.complete(999, Some(999), 77)); // exactly one pending -> fallback
        assert_eq!(
            JobWaiter::wait_with_timeout(rx, Duration::from_millis(50)).await,
            Some(77)
        );
    }

    #[tokio::test]
    async fn matches_by_game_id_when_job_id_mismatched() {
        let w = JobWaiter::<&'static str>::new();
        let _a = w.register(1, Some(100));
        let rx_b = w.register(2, Some(200));
        assert!(w.complete(777, Some(200), "by-game"));
        assert_eq!(
            JobWaiter::wait_with_timeout(rx_b, Duration::from_millis(50)).await,
            Some("by-game")
        );
        assert_eq!(w.pending_len(), 1);
    }

    #[tokio::test]
    async fn times_out_without_response_and_cancel_removes_pending() {
        let w = JobWaiter::<u32>::new();
        let rx = w.register(1, Some(10));
        assert_eq!(
            JobWaiter::wait_with_timeout(rx, Duration::from_millis(20)).await,
            None
        );
        let _rx2 = w.register(2, Some(20));
        w.cancel(2);
        assert_eq!(w.pending_len(), 1); // entry 1 still pending after timeout (caller must cancel; contract: timeout sender dropped only when rx dropped)
        w.cancel(1);
        assert_eq!(w.pending_len(), 0);
    }
}
