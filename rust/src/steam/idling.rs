//! Pure idling pool controller: manual apps + unlocker/farmer overlays,
//! 32-slot rotation batches and timestamp tracking.

use std::collections::{HashMap, HashSet};

use crate::models::IdlingStatus;

pub const MAX_STEAM_CONCURRENT_SLOTS: usize = 32;
pub const BATCH_ROTATION_MS: u64 = 15 * 60 * 1000;
pub const IDLING_HEARTBEAT_SECS: u64 = 45;

#[derive(Debug, Default)]
pub struct IdlingController {
    unlocker_overlay: Vec<i32>,
    farmer_overlay: Vec<i32>,
    manual: Vec<i32>,
    started_at: HashMap<i32, i64>,
    batch_rotation_index: usize,
    next_rotation_at_unix_ms: u64,
}

impl IdlingController {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_manual(&mut self, app_id: i32, now_ms: u64) -> bool {
        if app_id <= 0 {
            return false;
        }
        let added = if let Some(position) = self.manual.iter().position(|&id| id == app_id) {
            self.manual.remove(position);
            false
        } else {
            self.manual.push(app_id);
            true
        };
        self.sync_timestamps(now_ms);
        added
    }

    pub fn set_manual(&mut self, app_ids: &[i32], now_ms: u64) {
        let clean = clean_distinct(app_ids, usize::MAX);
        let count = clean.len();
        self.manual = clean;
        self.batch_rotation_index = 0;
        self.next_rotation_at_unix_ms = if count > MAX_STEAM_CONCURRENT_SLOTS {
            now_ms + BATCH_ROTATION_MS
        } else {
            0
        };
        self.sync_timestamps(now_ms);
    }

    pub fn stop_manual(&mut self, now_ms: u64) {
        self.manual.clear();
        self.batch_rotation_index = 0;
        self.next_rotation_at_unix_ms = 0;
        self.sync_timestamps(now_ms);
    }

    pub fn clear_all(&mut self) {
        self.manual.clear();
        self.unlocker_overlay.clear();
        self.farmer_overlay.clear();
        self.started_at.clear();
        self.batch_rotation_index = 0;
        self.next_rotation_at_unix_ms = 0;
    }

    pub fn set_overlay(&mut self, source: &str, app_ids: &[i32], now_ms: u64) {
        let clean = clean_distinct(app_ids, MAX_STEAM_CONCURRENT_SLOTS);
        let target = if source == "unlocker" {
            &mut self.unlocker_overlay
        } else {
            &mut self.farmer_overlay
        };
        *target = clean;
        self.sync_timestamps(now_ms);
    }

    pub fn rotate_now(&mut self, now_ms: u64) {
        let (_, _, total) = self.current_batch();
        if total > 1 {
            self.batch_rotation_index = (self.batch_rotation_index + 1) % total;
            self.next_rotation_at_unix_ms = now_ms + BATCH_ROTATION_MS;
        }
        self.sync_timestamps(now_ms);
    }

    pub fn tick(&mut self, now_ms: u64) -> Vec<i32> {
        if self.effective_pool().is_empty() {
            return Vec::new();
        }
        let (_, _, total) = self.current_batch();
        if total > 1 {
            if self.next_rotation_at_unix_ms == 0 {
                self.next_rotation_at_unix_ms = now_ms + BATCH_ROTATION_MS;
            } else if now_ms >= self.next_rotation_at_unix_ms {
                self.batch_rotation_index = (self.batch_rotation_index + 1) % total;
                self.next_rotation_at_unix_ms = now_ms + BATCH_ROTATION_MS;
            }
        }
        self.current_batch().0
    }

    pub fn effective_pool(&self) -> Vec<i32> {
        let mut seen = HashSet::new();
        let mut pool = Vec::new();
        for &app_id in self
            .unlocker_overlay
            .iter()
            .chain(self.farmer_overlay.iter())
            .chain(self.manual.iter())
        {
            if seen.insert(app_id) {
                pool.push(app_id);
            }
        }
        pool
    }

    pub fn current_batch(&self) -> (Vec<i32>, usize, usize) {
        let pool = self.effective_pool();
        if pool.len() <= MAX_STEAM_CONCURRENT_SLOTS {
            return (pool, 0, 1);
        }

        let mut pinned = Vec::new();
        let mut pinned_set = HashSet::new();
        for &app_id in self
            .unlocker_overlay
            .iter()
            .chain(self.farmer_overlay.iter())
        {
            if pinned_set.insert(app_id) {
                pinned.push(app_id);
                if pinned.len() == 16 {
                    break;
                }
            }
        }

        let rotatable: Vec<i32> = pool
            .into_iter()
            .filter(|app_id| !pinned_set.contains(app_id))
            .collect();
        let slots_per_batch = MAX_STEAM_CONCURRENT_SLOTS
            .saturating_sub(pinned.len())
            .max(1);
        let batch_total = if rotatable.is_empty() {
            1
        } else {
            rotatable.len().div_ceil(slots_per_batch).max(1)
        };
        let safe_idx = self.batch_rotation_index % batch_total;
        let start = safe_idx * slots_per_batch;
        let slice = rotatable.iter().skip(start).take(slots_per_batch).copied();
        let batch = pinned
            .into_iter()
            .chain(slice)
            .take(MAX_STEAM_CONCURRENT_SLOTS)
            .collect();
        (batch, safe_idx, batch_total)
    }

    pub fn started_at(&self) -> HashMap<i32, i64> {
        self.started_at.clone()
    }

    pub fn status(
        &self,
        is_cm_connected: bool,
        auto_idle_app_ids: Vec<i32>,
        auto_idle_enabled: bool,
    ) -> IdlingStatus {
        let active = self.effective_pool();
        let (current_batch_app_ids, batch_idx, batch_total) = self.current_batch();
        let started_at_unix_ms = active
            .iter()
            .filter_map(|app_id| self.started_at.get(app_id).map(|ts| (*app_id, *ts)))
            .collect();
        IdlingStatus {
            active_app_ids: active,
            current_batch_app_ids,
            batch_index: (batch_idx + 1) as i32,
            batch_count: batch_total as i32,
            next_rotation_at_unix_ms: if batch_total > 1 && self.next_rotation_at_unix_ms > 0 {
                Some(self.next_rotation_at_unix_ms as i64)
            } else {
                None
            },
            is_cm_connected,
            started_at_unix_ms,
            auto_idle_app_ids,
            auto_idle_enabled,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.effective_pool().is_empty()
    }

    fn sync_timestamps(&mut self, now_ms: u64) {
        let pool = self.effective_pool();
        let active: HashSet<i32> = pool.iter().copied().collect();
        self.started_at.retain(|app_id, _| active.contains(app_id));
        for app_id in &pool {
            self.started_at.entry(*app_id).or_insert(now_ms as i64);
        }
        if pool.len() > MAX_STEAM_CONCURRENT_SLOTS && self.next_rotation_at_unix_ms == 0 {
            self.next_rotation_at_unix_ms = now_ms + BATCH_ROTATION_MS;
        } else if pool.len() <= MAX_STEAM_CONCURRENT_SLOTS {
            self.batch_rotation_index = 0;
            self.next_rotation_at_unix_ms = 0;
        }
    }
}

fn clean_distinct(app_ids: &[i32], limit: usize) -> Vec<i32> {
    let mut seen = HashSet::new();
    let mut clean = Vec::new();
    for &app_id in app_ids {
        if app_id > 0 && seen.insert(app_id) {
            clean.push(app_id);
            if clean.len() >= limit {
                break;
            }
        }
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_ctrl(ctrl: &IdlingController) -> IdlingStatus {
        ctrl.status(false, Vec::new(), false)
    }

    #[test]
    fn pool_is_union_of_overlays_and_manual_preserving_order() {
        let mut ctrl = IdlingController::new();
        ctrl.set_overlay("unlocker", &[1, 2, 3], 100);
        ctrl.set_overlay("farmer", &[3, 4, 5], 200);
        ctrl.set_manual(&[5, 6, 1, 7, 0, -1, 7], 300);

        assert_eq!(ctrl.effective_pool(), vec![1, 2, 3, 4, 5, 6, 7]);
        assert!(!ctrl.is_empty());
    }

    #[test]
    fn pool_up_to_32_stays_single_batch() {
        let mut ctrl = IdlingController::new();
        ctrl.set_manual(&[10, 20, 30], 1_000);

        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(batch, vec![10, 20, 30]);
        assert_eq!(idx, 0);
        assert_eq!(total, 1);

        let status = status_ctrl(&ctrl);
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 1);
        assert_eq!(status.next_rotation_at_unix_ms, None);
    }

    #[test]
    fn forty_manual_apps_split_into_32_and_8_batches() {
        let mut ctrl = IdlingController::new();
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 10_000);

        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(batch, (1..=32).collect::<Vec<_>>());
        assert_eq!(idx, 0);
        assert_eq!(total, 2);

        let status = status_ctrl(&ctrl);
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 2);
        assert_eq!(
            status.next_rotation_at_unix_ms,
            Some(10_000 + BATCH_ROTATION_MS as i64)
        );

        ctrl.rotate_now(20_000);
        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(batch, (33..=40).collect::<Vec<_>>());
        assert_eq!(idx, 1);
        assert_eq!(total, 2);
    }

    #[test]
    fn overlay_pinned_plus_manual_rotates_across_three_batches() {
        let mut ctrl = IdlingController::new();
        let overlay: Vec<i32> = (1..=20).collect();
        let manual: Vec<i32> = (101..=140).collect();
        ctrl.set_overlay("unlocker", &overlay, 1_000);
        ctrl.set_manual(&manual, 2_000);

        let (batch0, idx0, total) = ctrl.current_batch();
        assert_eq!(total, 3);
        assert_eq!(idx0, 0);
        assert_eq!(batch0.len(), 32);
        assert_eq!(batch0[..16], overlay[..16]);
        // Rotatable pool = remaining 4 overlay apps + 40 manual apps = 44.
        let mut expected_rotatable = overlay[16..].to_vec();
        expected_rotatable.extend(manual.iter().copied());
        assert_eq!(batch0[16..], expected_rotatable[..16]);

        ctrl.rotate_now(3_000);
        let (batch1, idx1, total) = ctrl.current_batch();
        assert_eq!(idx1, 1);
        assert_eq!(total, 3);
        assert_eq!(batch1.len(), 32);
        assert_eq!(batch1[..16], overlay[..16]);
        assert_eq!(batch1[16..], expected_rotatable[16..32]);

        ctrl.rotate_now(4_000);
        let (batch2, idx2, total) = ctrl.current_batch();
        assert_eq!(idx2, 2);
        assert_eq!(total, 3);
        assert_eq!(batch2.len(), 16 + 12);
        assert_eq!(batch2[..16], overlay[..16]);
        assert_eq!(batch2[16..], expected_rotatable[32..]);
    }

    #[test]
    fn rotation_wraps_back_to_first_batch() {
        let mut ctrl = IdlingController::new();
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 1_000);

        ctrl.rotate_now(2_000);
        assert_eq!(ctrl.current_batch().1, 1);
        ctrl.rotate_now(3_000);
        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(idx, 0);
        assert_eq!(total, 2);
        assert_eq!(batch, (1..=32).collect::<Vec<_>>());
    }

    #[test]
    fn tick_rotates_after_rotation_interval() {
        let mut ctrl = IdlingController::new();
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 10_000);
        let due = 10_000 + BATCH_ROTATION_MS;

        let before = ctrl.tick(due - 1);
        assert_eq!(before, (1..=32).collect::<Vec<_>>());
        assert_eq!(ctrl.current_batch().1, 0);
        assert_eq!(
            status_ctrl(&ctrl).next_rotation_at_unix_ms,
            Some(due as i64)
        );

        let rotated = ctrl.tick(due);
        assert_eq!(rotated, (33..=40).collect::<Vec<_>>());
        assert_eq!(ctrl.current_batch().1, 1);
        assert_eq!(
            status_ctrl(&ctrl).next_rotation_at_unix_ms,
            Some((due + BATCH_ROTATION_MS) as i64)
        );

        // Single-batch pools tick without rotation timers.
        let mut single = IdlingController::new();
        single.set_manual(&[5, 6], 100);
        assert_eq!(single.tick(999_999), vec![5, 6]);
        assert_eq!(status_ctrl(&single).next_rotation_at_unix_ms, None);
        assert!(IdlingController::new().tick(123).is_empty());
    }

    #[test]
    fn timestamps_add_on_join_remove_on_leave_and_preserve_existing() {
        let mut ctrl = IdlingController::new();
        ctrl.set_manual(&[10, 20], 1_000);
        assert_eq!(ctrl.started_at().get(&10), Some(&1_000));
        assert_eq!(ctrl.started_at().get(&20), Some(&1_000));

        ctrl.set_overlay("unlocker", &[30], 2_000);
        let started = ctrl.started_at();
        assert_eq!(started.get(&10), Some(&1_000));
        assert_eq!(started.get(&20), Some(&1_000));
        assert_eq!(started.get(&30), Some(&2_000));

        ctrl.set_manual(&[10], 3_000);
        let started = ctrl.started_at();
        assert_eq!(started.len(), 2);
        assert_eq!(started.get(&10), Some(&1_000));
        assert_eq!(started.get(&30), Some(&2_000));
        assert!(!started.contains_key(&20));
    }

    #[test]
    fn toggle_manual_adds_and_removes_without_resetting_other_timestamps() {
        let mut ctrl = IdlingController::new();
        assert!(ctrl.toggle_manual(730, 100));
        assert!(ctrl.toggle_manual(731, 200));
        assert_eq!(ctrl.effective_pool(), vec![730, 731]);
        assert_eq!(ctrl.started_at().get(&730), Some(&100));

        assert!(!ctrl.toggle_manual(730, 300));
        assert_eq!(ctrl.effective_pool(), vec![731]);
        assert_eq!(ctrl.started_at().get(&731), Some(&200));
        assert!(!ctrl.started_at().contains_key(&730));

        assert!(!ctrl.toggle_manual(0, 400));
        assert!(!ctrl.toggle_manual(-5, 400));
        assert_eq!(ctrl.effective_pool(), vec![731]);
    }

    #[test]
    fn set_manual_resets_rotation_index_and_filters_invalid() {
        let mut ctrl = IdlingController::new();
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 1_000);
        ctrl.rotate_now(2_000);
        assert_eq!(ctrl.current_batch().1, 1);

        ctrl.set_manual(&[5, 0, -2, 5, 6], 3_000);
        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(batch, vec![5, 6]);
        assert_eq!(idx, 0);
        assert_eq!(total, 1);
        assert_eq!(status_ctrl(&ctrl).next_rotation_at_unix_ms, None);
    }

    #[test]
    fn overlays_are_isolated_and_clamped_to_32() {
        let mut ctrl = IdlingController::new();
        let many: Vec<i32> = (1..=50).collect();
        ctrl.set_overlay("unlocker", &many, 100);
        assert_eq!(ctrl.effective_pool().len(), 32);

        ctrl.set_overlay("farmer", &[100, 101, 100, 0, -1], 200);
        let pool = ctrl.effective_pool();
        assert_eq!(pool.len(), 34);
        assert_eq!(pool[0], 1);
        assert_eq!(pool[31], 32);
        assert_eq!(&pool[32..], &[100, 101]);

        // Replacing farmer leaves unlocker untouched.
        ctrl.set_overlay("farmer", &[200], 300);
        let pool = ctrl.effective_pool();
        assert_eq!(pool.len(), 33);
        assert_eq!(pool[32], 200);
        assert!(!pool.contains(&100));
    }

    #[test]
    fn stop_manual_clears_only_manual_and_keeps_overlay_batch() {
        let mut ctrl = IdlingController::new();
        ctrl.set_overlay("unlocker", &[1, 2], 100);
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 200);
        ctrl.rotate_now(300);
        assert!(!ctrl.is_empty());

        ctrl.stop_manual(400);

        let pool = ctrl.effective_pool();
        assert_eq!(pool, vec![1, 2]);
        let status = status_ctrl(&ctrl);
        assert_eq!(status.active_app_ids, vec![1, 2]);
        assert_eq!(status.current_batch_app_ids, vec![1, 2]);
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 1);
        assert_eq!(status.next_rotation_at_unix_ms, None);
        assert_eq!(status.started_at_unix_ms.len(), 2);
        assert_eq!(status.started_at_unix_ms.get(&1), Some(&100));
        assert_eq!(status.started_at_unix_ms.get(&2), Some(&100));
        assert_eq!(ctrl.started_at().len(), 2);
    }

    #[test]
    fn clear_all_clears_pool_timestamps_and_rotation() {
        let mut ctrl = IdlingController::new();
        ctrl.set_overlay("unlocker", &[1, 2], 100);
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 200);
        ctrl.rotate_now(300);
        assert!(!ctrl.is_empty());

        ctrl.clear_all();

        assert!(ctrl.is_empty());
        let status = status_ctrl(&ctrl);
        assert!(status.active_app_ids.is_empty());
        assert!(status.current_batch_app_ids.is_empty());
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 1);
        assert_eq!(status.next_rotation_at_unix_ms, None);
        assert!(status.started_at_unix_ms.is_empty());
        assert!(ctrl.started_at().is_empty());
    }

    #[test]
    fn rotate_now_on_single_batch_is_noop() {
        let mut ctrl = IdlingController::new();
        ctrl.set_manual(&[10, 20], 1_000);
        ctrl.rotate_now(2_000);
        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(batch, vec![10, 20]);
        assert_eq!(idx, 0);
        assert_eq!(total, 1);
        assert_eq!(status_ctrl(&ctrl).next_rotation_at_unix_ms, None);
    }

    #[test]
    fn overlay_change_while_rotated_preserves_and_clamps_index() {
        let mut ctrl = IdlingController::new();
        let manual: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&manual, 1_000);
        let overlay: Vec<i32> = (101..=120).collect();
        ctrl.set_overlay("unlocker", &overlay, 2_000);
        assert_eq!(ctrl.current_batch().2, 3);

        ctrl.rotate_now(3_000);
        ctrl.rotate_now(4_000);
        assert_eq!(ctrl.current_batch().1, 2);
        assert_eq!(status_ctrl(&ctrl).batch_index, 3);

        // Removing the overlay reduces total from 3 to 2; index 2 wraps to 0.
        ctrl.set_overlay("unlocker", &[], 5_000);
        let (batch, idx, total) = ctrl.current_batch();
        assert_eq!(total, 2);
        assert_eq!(idx, 0);
        assert_eq!(batch, (1..=32).collect::<Vec<_>>());
        assert_eq!(status_ctrl(&ctrl).batch_index, 1);

        // Rotation index is preserved when the pool still exceeds 32.
        ctrl.rotate_now(6_000);
        assert_eq!(ctrl.current_batch().1, 1);
    }

    #[test]
    fn status_reports_active_batch_and_auto_fields() {
        let mut ctrl = IdlingController::new();
        let apps: Vec<i32> = (1..=40).collect();
        ctrl.set_manual(&apps, 5_000);

        let status = ctrl.status(true, vec![730, 731], true);
        assert_eq!(status.active_app_ids, apps);
        assert_eq!(status.current_batch_app_ids, (1..=32).collect::<Vec<_>>());
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 2);
        assert_eq!(
            status.next_rotation_at_unix_ms,
            Some(5_000 + BATCH_ROTATION_MS as i64)
        );
        assert!(status.is_cm_connected);
        assert_eq!(status.started_at_unix_ms.len(), 40);
        assert_eq!(status.auto_idle_app_ids, vec![730, 731]);
        assert!(status.auto_idle_enabled);
    }

    #[test]
    fn constants_match_plan() {
        assert_eq!(MAX_STEAM_CONCURRENT_SLOTS, 32);
        assert_eq!(BATCH_ROTATION_MS, 900_000);
        assert_eq!(IDLING_HEARTBEAT_SECS, 45);
    }
}
