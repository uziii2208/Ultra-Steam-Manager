//! SAM (Steam Achievement & Statistics Manager) overlay view.
//!
//! The view renders a full overlay panel over the shell, reads the latest
//! [`AppState`] snapshot and stages achievement/stat changes locally until the
//! user confirms a commit back to Core.

use std::cmp::Ordering;
use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

use eframe::egui::{self, Color32, RichText, Vec2};

use crate::app::{Command, CoreHandle};
use crate::models::{AchievementItem, GameSamData, StatItem};
use crate::services::search::{natural_cmp_chars, normalize_vietnamese, score_achievement};
use crate::ui::i18n::{t, tf, Language};
use crate::ui::images::{url_hash, ImageKey, ImageSource};
use crate::ui::texture_cache::TextureCache;
use crate::ui::views::free_games::format_unix_date;
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{
    self, button, confirm_modal, game_artwork, progress_ring, search_input, select_dropdown, tabs,
    ButtonVariant,
};

/// 5-tier global achievement rarity classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rarity {
    Common,
    Uncommon,
    Rare,
    Epic,
    Legendary,
}

/// Classify a Steam global unlock percentage using the same thresholds as the
/// TypeScript frontend (`src/lib/rarity.ts`).
///
/// `None`/NaN maps to [`Rarity::Common`]; otherwise `>= 50` Common,
/// `>= 15` Uncommon, `>= 5` Rare, `>= 1` Epic, anything lower Legendary.
pub fn rarity_for(percent: Option<f64>) -> Rarity {
    let Some(percent) = percent else {
        return Rarity::Common;
    };
    if percent.is_nan() {
        return Rarity::Common;
    }
    if percent >= 50.0 {
        Rarity::Common
    } else if percent >= 15.0 {
        Rarity::Uncommon
    } else if percent >= 5.0 {
        Rarity::Rare
    } else if percent >= 1.0 {
        Rarity::Epic
    } else {
        Rarity::Legendary
    }
}

/// i18n key for a rarity tier label.
pub fn rarity_label_key(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Common => "sam.rarity.common",
        Rarity::Uncommon => "sam.rarity.uncommon",
        Rarity::Rare => "sam.rarity.rare",
        Rarity::Epic => "sam.rarity.epic",
        Rarity::Legendary => "sam.rarity.legendary",
    }
}

fn rarity_color(rarity: Rarity) -> Color32 {
    match rarity {
        Rarity::Common => Color32::from_rgb(0x94, 0xa3, 0xb8),
        Rarity::Uncommon => Color32::from_rgb(0x34, 0xd3, 0x99),
        Rarity::Rare => Color32::from_rgb(0x38, 0xbd, 0xf8),
        Rarity::Epic => Color32::from_rgb(0xc0, 0x84, 0xfc),
        Rarity::Legendary => Color32::from_rgb(0xfb, 0xbf, 0x24),
    }
}

/// Format a global unlock percentage like the TS `formatGlobalPercent`.
fn format_global_percent(percent: Option<f64>) -> String {
    let Some(percent) = percent else {
        return "—".to_string();
    };
    if percent.is_nan() {
        return "—".to_string();
    }
    if percent > 0.0 && percent < 0.1 {
        return "<0.1%".to_string();
    }
    format!("{percent:.1}%")
}

/// Tabs of the SAM overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SamTab {
    #[default]
    Achievements,
    Stats,
}

/// Achievement filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SamFilter {
    #[default]
    All,
    Unlocked,
    Locked,
    Hidden,
}

/// Achievement sort order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SamSort {
    #[default]
    Default,
    RarityAsc,
    RarityDesc,
    UnlockedFirst,
    LockedFirst,
    Name,
}

/// Confirmation dialog currently open in the SAM overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamConfirm {
    UnlockAll,
    LockAll,
    Commit,
}

/// Cache key for the derived filtered/sorted achievement indices.
#[derive(PartialEq, Eq)]
struct AchievementCacheKey {
    data_hash: u64,
    query: String,
    filter: SamFilter,
    sort: SamSort,
    pending_hash: u64,
}

/// UI-local state for the SAM overlay.
#[derive(Default)]
pub struct SamState {
    pub loaded_app_id: Option<i32>,
    pub tab: SamTab,
    pub filter: SamFilter,
    pub sort: SamSort,
    pub query: String,
    pub selected: HashSet<String>,
    pub pending_unlock: HashSet<String>,
    pub pending_lock: HashSet<String>,
    pub stats_draft: HashMap<String, String>,
    pub revealed_hidden: HashSet<String>,
    pub confirm: Option<SamConfirm>,
    pub committing: bool,
    pub last_snapshot_source: Option<String>,
    /// `sam_commit_seq` observed when the current commit was sent.
    pub last_commit_seq: u64,
    cache_key: Option<AchievementCacheKey>,
    cache_indices: Vec<usize>,
}

/// Effective achieved state after applying local pending changes.
pub fn effective_achieved(
    before: bool,
    pending_unlock: &HashSet<String>,
    pending_lock: &HashSet<String>,
    id: &str,
) -> bool {
    if pending_unlock.contains(id) {
        true
    } else if pending_lock.contains(id) {
        false
    } else {
        before
    }
}

/// Whether an achievement differs from its original state.
pub fn is_pending_change(before: bool, after: bool) -> bool {
    before != after
}

/// Toggle a single achievement's staged achieved state. Protected items are
/// ignored; toggling back to the original state cancels the pending change.
pub fn toggle_pending(state: &mut SamState, ach: &AchievementItem) {
    if ach.protected_by_server {
        return;
    }
    let effective = effective_achieved(
        ach.achieved,
        &state.pending_unlock,
        &state.pending_lock,
        &ach.id,
    );
    let target = !effective;
    if target == ach.achieved {
        state.pending_unlock.remove(&ach.id);
        state.pending_lock.remove(&ach.id);
    } else if target {
        state.pending_lock.remove(&ach.id);
        state.pending_unlock.insert(ach.id.clone());
    } else {
        state.pending_unlock.remove(&ach.id);
        state.pending_lock.insert(ach.id.clone());
    }
}

/// Stage all non-protected achievements to `target_achieved`, replacing prior
/// achievement staging (matching the TS bulk action).
pub fn bulk_set_all(state: &mut SamState, data: &GameSamData, target_achieved: bool) {
    state.pending_unlock.clear();
    state.pending_lock.clear();
    for ach in &data.achievements {
        if ach.protected_by_server || ach.achieved == target_achieved {
            continue;
        }
        if target_achieved {
            state.pending_unlock.insert(ach.id.clone());
        } else {
            state.pending_lock.insert(ach.id.clone());
        }
    }
}

/// Stage the selected non-protected achievements to `target_achieved`.
pub fn bulk_set_selected(state: &mut SamState, data: &GameSamData, target_achieved: bool) {
    for ach in &data.achievements {
        if ach.protected_by_server || !state.selected.contains(&ach.id) {
            continue;
        }
        if ach.achieved == target_achieved {
            state.pending_unlock.remove(&ach.id);
            state.pending_lock.remove(&ach.id);
        } else if target_achieved {
            state.pending_lock.remove(&ach.id);
            state.pending_unlock.insert(ach.id.clone());
        } else {
            state.pending_unlock.remove(&ach.id);
            state.pending_lock.insert(ach.id.clone());
        }
    }
}

/// Discard all staged achievement and stat changes.
pub fn discard_pending(state: &mut SamState) {
    state.pending_unlock.clear();
    state.pending_lock.clear();
    state.stats_draft.clear();
}

/// `(unlock_ids, lock_ids)` in data order, excluding server-protected items.
pub fn pending_achievement_ids(data: &GameSamData, state: &SamState) -> (Vec<String>, Vec<String>) {
    let mut unlock_ids = Vec::new();
    let mut lock_ids = Vec::new();
    for ach in &data.achievements {
        if ach.protected_by_server {
            continue;
        }
        if state.pending_unlock.contains(&ach.id) {
            unlock_ids.push(ach.id.clone());
        } else if state.pending_lock.contains(&ach.id) {
            lock_ids.push(ach.id.clone());
        }
    }
    (unlock_ids, lock_ids)
}

/// Number of staged achievement changes, without cloning achievement ids.
fn pending_achievement_count(data: &GameSamData, state: &SamState) -> usize {
    data.achievements
        .iter()
        .filter(|ach| {
            !ach.protected_by_server
                && (state.pending_unlock.contains(&ach.id) || state.pending_lock.contains(&ach.id))
        })
        .count()
}

/// Build the full commit payload (achievements + stats) regardless of tab so
/// saving from the Stats tab never silently drops staged achievements.
fn commit_payload(
    data: &GameSamData,
    state: &SamState,
) -> (Vec<String>, Vec<String>, Vec<(String, f64)>) {
    let (unlock_ids, lock_ids) = pending_achievement_ids(data, state);
    let stat_updates = changed_stats(data, &state.stats_draft);
    (unlock_ids, lock_ids, stat_updates)
}

fn sam_data_fingerprint(data: &GameSamData) -> u64 {
    let mut hasher = DefaultHasher::new();
    data.app_id.hash(&mut hasher);
    data.game_name.hash(&mut hasher);
    data.source.hash(&mut hasher);
    data.achievements.len().hash(&mut hasher);
    for item in &data.achievements {
        item.id.hash(&mut hasher);
        item.name.hash(&mut hasher);
        item.description.hash(&mut hasher);
        item.achieved.hash(&mut hasher);
        item.global_percent.map(f64::to_bits).hash(&mut hasher);
        item.hidden.hash(&mut hasher);
        item.protected_by_server.hash(&mut hasher);
    }
    hasher.finish()
}

fn pending_state_hash(unlock: &HashSet<String>, lock: &HashSet<String>) -> u64 {
    let mut hasher = DefaultHasher::new();
    0u8.hash(&mut hasher);
    unlock.len().hash(&mut hasher);
    for id in unlock {
        id.hash(&mut hasher);
    }
    1u8.hash(&mut hasher);
    lock.len().hash(&mut hasher);
    for id in lock {
        id.hash(&mut hasher);
    }
    hasher.finish()
}

fn invalidate_achievement_cache(state: &mut SamState) {
    state.cache_key = None;
    state.cache_indices.clear();
}

fn filtered_sorted_achievement_indices(
    data: &GameSamData,
    query: &str,
    filter: SamFilter,
    sort: SamSort,
    pending_unlock: &HashSet<String>,
    pending_lock: &HashSet<String>,
) -> Vec<usize> {
    let query_active = !normalize_vietnamese(query).is_empty();
    let mut indices: Vec<usize> = if query_active {
        let mut scored: Vec<(usize, i32)> = data
            .achievements
            .iter()
            .enumerate()
            .filter_map(|(idx, item)| {
                score_achievement(query, &item.id, &item.name, &item.description)
                    .map(|score| (idx, score))
            })
            .collect();
        scored.sort_by_key(|(_, score)| *score);
        scored.into_iter().map(|(idx, _)| idx).collect()
    } else {
        (0..data.achievements.len()).collect()
    };

    indices.retain(|&idx| {
        let item = &data.achievements[idx];
        match filter {
            SamFilter::All => true,
            SamFilter::Unlocked => {
                effective_achieved(item.achieved, pending_unlock, pending_lock, &item.id)
            }
            SamFilter::Locked => {
                !effective_achieved(item.achieved, pending_unlock, pending_lock, &item.id)
            }
            SamFilter::Hidden => item.hidden,
        }
    });

    if query_active {
        return indices;
    }

    match sort {
        SamSort::Default => {}
        SamSort::RarityAsc => indices.sort_by(|&ia, &ib| {
            let av = data.achievements[ia].global_percent.unwrap_or(100.0);
            let bv = data.achievements[ib].global_percent.unwrap_or(100.0);
            av.partial_cmp(&bv).unwrap_or(Ordering::Equal)
        }),
        SamSort::RarityDesc => indices.sort_by(|&ia, &ib| {
            let av = data.achievements[ia].global_percent.unwrap_or(0.0);
            let bv = data.achievements[ib].global_percent.unwrap_or(0.0);
            bv.partial_cmp(&av).unwrap_or(Ordering::Equal)
        }),
        SamSort::UnlockedFirst => indices.sort_by(|&ia, &ib| {
            let a = &data.achievements[ia];
            let b = &data.achievements[ib];
            let ae = effective_achieved(a.achieved, pending_unlock, pending_lock, &a.id);
            let be = effective_achieved(b.achieved, pending_unlock, pending_lock, &b.id);
            be.cmp(&ae)
        }),
        SamSort::LockedFirst => indices.sort_by(|&ia, &ib| {
            let a = &data.achievements[ia];
            let b = &data.achievements[ib];
            let ae = effective_achieved(a.achieved, pending_unlock, pending_lock, &a.id);
            let be = effective_achieved(b.achieved, pending_unlock, pending_lock, &b.id);
            ae.cmp(&be)
        }),
        SamSort::Name => {
            let keys: Vec<Vec<char>> = data
                .achievements
                .iter()
                .map(|item| normalize_vietnamese(&item.name).chars().collect())
                .collect();
            indices.sort_by(|&ia, &ib| natural_cmp_chars(&keys[ia], &keys[ib]));
        }
    }
    indices
}

/// Compute (and cache) the filtered/sorted achievement indices for one frame.
fn ensure_achievement_cache(state: &mut SamState, data: &GameSamData) {
    let data_hash = sam_data_fingerprint(data);
    let pending_hash = pending_state_hash(&state.pending_unlock, &state.pending_lock);
    let cache_valid = state.cache_key.as_ref().is_some_and(|key| {
        key.data_hash == data_hash
            && key.filter == state.filter
            && key.sort == state.sort
            && key.query == state.query
            && key.pending_hash == pending_hash
    });
    if cache_valid {
        return;
    }
    let indices = filtered_sorted_achievement_indices(
        data,
        &state.query,
        state.filter,
        state.sort,
        &state.pending_unlock,
        &state.pending_lock,
    );
    let key = AchievementCacheKey {
        data_hash,
        query: state.query.clone(),
        filter: state.filter,
        sort: state.sort,
        pending_hash,
    };
    state.cache_indices = indices;
    state.cache_key = Some(key);
}

/// Filter, search and sort achievements following the TS overlay semantics.
pub fn filtered_sorted_achievements<'a>(
    data: &'a GameSamData,
    state: &SamState,
    _now_ms: i64,
) -> Vec<&'a AchievementItem> {
    filtered_sorted_achievement_indices(
        data,
        &state.query,
        state.filter,
        state.sort,
        &state.pending_unlock,
        &state.pending_lock,
    )
    .into_iter()
    .map(|idx| &data.achievements[idx])
    .collect()
}

fn validated_stat_change(stat: &StatItem, draft: &HashMap<String, String>) -> Option<f64> {
    if stat.protected_by_server {
        return None;
    }
    let raw = draft.get(&stat.id)?;
    let parsed = raw.trim().parse::<f64>().ok()?;
    if !parsed.is_finite() {
        return None;
    }
    if stat.increment_only && parsed < stat.value {
        return None;
    }
    if (parsed - stat.value).abs() < 1e-6 {
        return None;
    }
    Some(parsed)
}

/// Stat changes ready to commit. Skips protected stats, invalid or unchanged
/// drafts, and rejections of increment-only decreases.
pub fn changed_stats(data: &GameSamData, draft: &HashMap<String, String>) -> Vec<(String, f64)> {
    let mut out = Vec::new();
    for stat in &data.stats {
        if let Some(parsed) = validated_stat_change(stat, draft) {
            out.push((stat.id.clone(), parsed));
        }
    }
    out
}

/// Number of valid stat changes without cloning stat ids.
fn changed_stats_count(data: &GameSamData, draft: &HashMap<String, String>) -> usize {
    data.stats
        .iter()
        .filter(|stat| validated_stat_change(stat, draft).is_some())
        .count()
}

/// Reset staged state when the overlay switches to another game.
///
/// Selection, pending changes, stat drafts, revealed spoilers, confirmation
/// and query are cleared; tab/filter/sort preferences are kept.
pub fn reset_on_game_change(state: &mut SamState, app_id: i32) {
    state.loaded_app_id = Some(app_id);
    state.query.clear();
    state.selected.clear();
    state.pending_unlock.clear();
    state.pending_lock.clear();
    state.stats_draft.clear();
    state.revealed_hidden.clear();
    state.confirm = None;
    state.committing = false;
    state.last_commit_seq = 0;
    state.last_snapshot_source = None;
    invalidate_achievement_cache(state);
}

fn source_label(lang: Language, source: &str) -> String {
    let key = match source {
        "local_schema" => Some("sam.source.local_schema"),
        "steamkit_cm" => Some("sam.source.steamkit_cm"),
        "web_api" => Some("sam.source.web_api"),
        _ => None,
    };
    match key {
        Some(key) => t(lang, key),
        None => source.to_string(),
    }
}

fn sort_from_index(index: usize) -> SamSort {
    match index {
        1 => SamSort::RarityAsc,
        2 => SamSort::RarityDesc,
        3 => SamSort::UnlockedFirst,
        4 => SamSort::LockedFirst,
        5 => SamSort::Name,
        _ => SamSort::Default,
    }
}

fn sort_index(sort: SamSort) -> usize {
    match sort {
        SamSort::Default => 0,
        SamSort::RarityAsc => 1,
        SamSort::RarityDesc => 2,
        SamSort::UnlockedFirst => 3,
        SamSort::LockedFirst => 4,
        SamSort::Name => 5,
    }
}

fn format_stat_value(value: f64) -> String {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

fn sam_modal_frame(egui_ctx: &egui::Context) -> egui::Frame {
    let visuals = egui_ctx.global_style().visuals.clone();
    egui::Frame::new()
        .fill(visuals.window_fill)
        .stroke(visuals.window_stroke)
        .corner_radius(egui::CornerRadius::same(14))
        .inner_margin(egui::Margin::same(16))
        .shadow(visuals.window_shadow)
}

fn close_sam(ctx: &mut ViewCtx<'_>, state: &mut SamState) {
    state.loaded_app_id = None;
    state.selected.clear();
    state.pending_unlock.clear();
    state.pending_lock.clear();
    state.stats_draft.clear();
    state.revealed_hidden.clear();
    state.confirm = None;
    state.committing = false;
    state.last_snapshot_source = None;
    invalidate_achievement_cache(state);
    *ctx.open_sam = None;
}

#[derive(Default)]
struct RowAction {
    toggle: bool,
    reveal: bool,
    selected: Option<bool>,
}

#[allow(clippy::too_many_arguments)]
fn render_achievement_row(
    ui: &mut egui::Ui,
    core: &CoreHandle,
    textures: &mut TextureCache,
    lang: Language,
    item: &AchievementItem,
    effective: bool,
    is_selected: bool,
    revealed: bool,
    disable_tooltips: bool,
) -> RowAction {
    let mut action = RowAction::default();
    let visuals = ui.visuals().clone();
    let is_pending = is_pending_change(item.achieved, effective);
    let border = if is_pending {
        visuals.selection.bg_fill
    } else {
        visuals.widgets.inactive.bg_stroke.color
    };
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8));

    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let mut sel = is_selected;
            if ui.add(egui::Checkbox::without_text(&mut sel)).changed() {
                action.selected = Some(sel);
            }

            if !revealed {
                if button(
                    ui,
                    &t(lang, "sam.hiddenBadge"),
                    ButtonVariant::Secondary,
                    true,
                )
                .clicked()
                {
                    action.reveal = true;
                }
                ui.label(
                    RichText::new(format!("#{}", item.id))
                        .small()
                        .monospace()
                        .color(visuals.weak_text_color()),
                );
            } else {
                let icon_url = if effective {
                    if !item.icon_unlocked.trim().is_empty() {
                        item.icon_unlocked.as_str()
                    } else {
                        item.icon_locked.as_str()
                    }
                } else if !item.icon_locked.trim().is_empty() {
                    item.icon_locked.as_str()
                } else {
                    item.icon_unlocked.as_str()
                };
                if !icon_url.trim().is_empty() {
                    game_artwork(
                        ui,
                        textures,
                        core,
                        ImageKey::Remote {
                            url_hash: url_hash(icon_url),
                        },
                        ImageSource::Url(icon_url.to_string()),
                        Vec2::splat(34.0),
                        &item.name,
                    );
                } else {
                    let rarity = rarity_for(item.global_percent);
                    let (rect, _response) =
                        ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(rect.center(), 9.0, rarity_color(rarity));
                }

                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&item.name).strong());
                        ui.label(
                            RichText::new(format!("#{}", item.id))
                                .small()
                                .monospace()
                                .color(visuals.weak_text_color()),
                        );
                        if item.hidden {
                            ui.label(
                                RichText::new(t(lang, "sam.hiddenBadge"))
                                    .small()
                                    .color(visuals.warn_fg_color),
                            );
                        }
                        if item.protected_by_server {
                            let resp = ui.label(
                                RichText::new(t(lang, "sam.protectedBadge"))
                                    .small()
                                    .color(visuals.error_fg_color),
                            );
                            widgets::tooltip(
                                !disable_tooltips,
                                resp,
                                &t(lang, "sam.protectedTooltip"),
                            );
                        }
                    });
                    if !item.description.trim().is_empty() {
                        ui.label(
                            RichText::new(&item.description)
                                .small()
                                .color(visuals.weak_text_color()),
                        );
                    }
                });
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut eff = effective;
                if ui
                    .add_enabled(
                        !item.protected_by_server,
                        egui::Checkbox::without_text(&mut eff),
                    )
                    .changed()
                {
                    action.toggle = true;
                }
                let rarity = rarity_for(item.global_percent);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        t(lang, rarity_label_key(rarity)),
                        format_global_percent(item.global_percent)
                    ))
                    .small()
                    .color(rarity_color(rarity)),
                );
                let status = if is_pending {
                    if effective {
                        t(lang, "sam.actions.unlockSelected")
                    } else {
                        t(lang, "sam.actions.lockSelected")
                    }
                } else if item.achieved && item.unlock_time_unix > 0 {
                    tf(
                        lang,
                        "sam.unlockedAt",
                        &[("date", &format_unix_date(item.unlock_time_unix, lang))],
                    )
                } else {
                    t(lang, "sam.lockedState")
                };
                ui.label(
                    RichText::new(status)
                        .small()
                        .color(visuals.weak_text_color()),
                );
            });
        });
    });
    action
}

fn render_stats_tab(ui: &mut egui::Ui, state: &mut SamState, data: &GameSamData, lang: Language) {
    if data.stats.is_empty() {
        ui.add_space(24.0);
        ui.label(RichText::new(t(lang, "sam.stats.empty")).weak());
        return;
    }

    let visuals = ui.visuals().clone();
    ui.horizontal(|ui| {
        ui.add_sized(
            [110.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.idColumn"))
                    .strong()
                    .small(),
            ),
        );
        ui.add_sized(
            [190.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.nameColumn"))
                    .strong()
                    .small(),
            ),
        );
        ui.add_sized(
            [60.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.typeColumn"))
                    .strong()
                    .small(),
            ),
        );
        ui.add_sized(
            [130.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.valueColumn"))
                    .strong()
                    .small(),
            ),
        );
        ui.add_sized(
            [130.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.incrementOnly"))
                    .strong()
                    .small(),
            ),
        );
        ui.add_sized(
            [110.0, 20.0],
            egui::Label::new(
                RichText::new(t(lang, "sam.stats.protected"))
                    .strong()
                    .small(),
            ),
        );
    });
    ui.separator();

    let stats = &data.stats;
    let mut draft_action: Option<(String, String)> = None;
    {
        let draft = &state.stats_draft;
        egui::ScrollArea::vertical()
            .id_salt("sam-stats-scroll")
            .max_height(300.0)
            .auto_shrink([false, false])
            .show_rows(ui, 40.0, stats.len(), |ui, row_range| {
                for index in row_range {
                    let stat: &StatItem = &stats[index];
                    let is_staged = draft.contains_key(&stat.id);
                    let border = if is_staged {
                        visuals.selection.bg_fill
                    } else {
                        visuals.widgets.inactive.bg_stroke.color
                    };
                    egui::Frame::new()
                        .fill(visuals.widgets.inactive.weak_bg_fill)
                        .stroke(egui::Stroke::new(1.0, border))
                        .corner_radius(egui::CornerRadius::same(8))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [110.0, 24.0],
                                    egui::Label::new(RichText::new(&stat.id).small().monospace()),
                                );
                                let name = if stat.name.trim().is_empty() {
                                    stat.id.as_str()
                                } else {
                                    stat.name.as_str()
                                };
                                ui.add_sized(
                                    [190.0, 24.0],
                                    egui::Label::new(RichText::new(name).strong().small()),
                                );
                                ui.add_sized(
                                    [60.0, 24.0],
                                    egui::Label::new(RichText::new(&stat.kind).small()),
                                );
                                if stat.protected_by_server {
                                    ui.add_sized(
                                        [130.0, 24.0],
                                        egui::Label::new(
                                            RichText::new(format_stat_value(stat.value))
                                                .monospace()
                                                .small(),
                                        ),
                                    );
                                } else {
                                    let mut text = draft
                                        .get(&stat.id)
                                        .cloned()
                                        .unwrap_or_else(|| format_stat_value(stat.value));
                                    let parsed = text.trim().parse::<f64>().ok();
                                    let valid = parsed.is_some_and(|value| {
                                        value.is_finite()
                                            && !(stat.increment_only && value < stat.value)
                                    });
                                    let text_color = if valid {
                                        visuals.text_color()
                                    } else {
                                        visuals.error_fg_color
                                    };
                                    let response = ui.add_sized(
                                        [130.0, 26.0],
                                        egui::TextEdit::singleline(&mut text)
                                            .text_color(text_color),
                                    );
                                    if response.changed() {
                                        draft_action = Some((stat.id.clone(), text));
                                    }
                                }
                                ui.add_sized(
                                    [130.0, 24.0],
                                    egui::Label::new(
                                        RichText::new(if stat.increment_only {
                                            t(lang, "sam.stats.incrementOnly")
                                        } else {
                                            String::new()
                                        })
                                        .small()
                                        .color(visuals.warn_fg_color),
                                    ),
                                );
                                if stat.protected_by_server {
                                    ui.add_sized(
                                        [110.0, 24.0],
                                        egui::Label::new(
                                            RichText::new(t(lang, "sam.stats.protected"))
                                                .small()
                                                .color(visuals.error_fg_color),
                                        ),
                                    );
                                } else {
                                    ui.add_sized([110.0, 24.0], egui::Label::new(""));
                                }
                            });
                        });
                }
            });
    }

    if let Some((id, text)) = draft_action {
        state.stats_draft.insert(id, text);
    }

    let stats_changes_count = changed_stats_count(data, &state.stats_draft);
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        if stats_changes_count > 0 {
            ui.label(
                RichText::new(tf(
                    lang,
                    "sam.pendingSummary",
                    &[("count", &stats_changes_count.to_string())],
                ))
                .small()
                .strong(),
            );
        }
        if button(
            ui,
            &t(lang, "sam.actions.resetPending"),
            ButtonVariant::Ghost,
            !state.stats_draft.is_empty() && !state.committing,
        )
        .clicked()
        {
            discard_pending(state);
        }
        let save_label = if state.committing {
            t(lang, "common.processing")
        } else {
            t(lang, "sam.stats.saveStats")
        };
        if button(
            ui,
            &save_label,
            ButtonVariant::Primary,
            stats_changes_count > 0 && !state.committing,
        )
        .clicked()
        {
            state.confirm = Some(SamConfirm::Commit);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn draw_sam_body(
    ui: &mut egui::Ui,
    core: &CoreHandle,
    textures: &mut TextureCache,
    state: &mut SamState,
    data: Option<&GameSamData>,
    app_id: i32,
    target_name: &str,
    lang: Language,
    loading: bool,
    disable_tooltips: bool,
) -> bool {
    let mut close_clicked = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.heading(t(lang, "sam.title"));
            ui.label(
                RichText::new(t(lang, "sam.subtitle"))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if button(ui, &t(lang, "common.close"), ButtonVariant::Ghost, true).clicked() {
                close_clicked = true;
            }
            if button(ui, "SteamDB", ButtonVariant::Ghost, true).clicked() {
                core.send(Command::OpenUrl {
                    url: format!("https://steamdb.info/app/{app_id}/stats/"),
                });
            }
            if button(ui, &t(lang, "common.refresh"), ButtonVariant::Ghost, true).clicked() {
                core.send(Command::LoadSam { app_id });
            }
        });
    });

    let visuals = ui.visuals().clone();
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(target_name).strong());
        ui.label(
            RichText::new(format!("AppID {app_id}"))
                .small()
                .monospace()
                .color(visuals.weak_text_color()),
        );
        if let Some(data) = data {
            ui.label(
                RichText::new(source_label(lang, &data.source))
                    .small()
                    .color(visuals.selection.bg_fill),
            );
        }
    });

    if loading && data.is_none() {
        ui.add_space(24.0);
        ui.label(RichText::new(t(lang, "common.loading")).weak());
        return close_clicked;
    }
    let Some(data) = data else {
        ui.add_space(24.0);
        ui.label(RichText::new(t(lang, "sam.toasts.loadError")).color(visuals.error_fg_color));
        if button(ui, &t(lang, "common.retry"), ButtonVariant::Primary, true).clicked() {
            core.send(Command::LoadSam { app_id });
        }
        return close_clicked;
    };

    let ach_pending_count = pending_achievement_count(data, state);
    let stats_pending_count = changed_stats_count(data, &state.stats_draft);
    let total_pending = ach_pending_count + stats_pending_count;

    let mut unlocked = 0usize;
    let mut hidden = 0usize;
    for item in &data.achievements {
        if effective_achieved(
            item.achieved,
            &state.pending_unlock,
            &state.pending_lock,
            &item.id,
        ) {
            unlocked += 1;
        }
        if item.hidden {
            hidden += 1;
        }
    }
    let total = data.achievements.len();
    let locked = total.saturating_sub(unlocked);
    let percent = if total > 0 {
        ((unlocked as f64 / total as f64) * 100.0).round() as i64
    } else {
        0
    };

    ui.horizontal(|ui| {
        progress_ring(
            ui,
            if total > 0 {
                unlocked as f32 / total as f32
            } else {
                0.0
            },
            44.0,
            "",
        );
        ui.vertical(|ui| {
            ui.label(RichText::new(t(lang, "sam.title")).strong());
            ui.label(
                RichText::new(tf(
                    lang,
                    "sam.progressSummary",
                    &[
                        ("unlocked", &unlocked.to_string()),
                        ("total", &total.to_string()),
                        ("percent", &percent.to_string()),
                    ],
                ))
                .small()
                .color(visuals.weak_text_color()),
            );
        });
    });

    let mut tab_index = usize::from(state.tab == SamTab::Stats);
    let tab_labels = [t(lang, "sam.tabs.achievements"), t(lang, "sam.tabs.stats")];
    let tab_refs: Vec<&str> = tab_labels.iter().map(String::as_str).collect();
    if tabs(ui, &mut tab_index, &tab_refs) {
        state.tab = if tab_index == 0 {
            SamTab::Achievements
        } else {
            SamTab::Stats
        };
    }
    ui.separator();

    match state.tab {
        SamTab::Achievements => {
            ui.horizontal_wrapped(|ui| {
                let placeholder = t(lang, "sam.searchPlaceholder");
                let _ = search_input(ui, "sam-search", &mut state.query, &placeholder);
            });
            ui.horizontal_wrapped(|ui| {
                let filters = [
                    (
                        SamFilter::All,
                        tf(lang, "sam.filters.all", &[("count", &total.to_string())]),
                    ),
                    (
                        SamFilter::Unlocked,
                        tf(
                            lang,
                            "sam.filters.unlocked",
                            &[("count", &unlocked.to_string())],
                        ),
                    ),
                    (
                        SamFilter::Locked,
                        tf(
                            lang,
                            "sam.filters.locked",
                            &[("count", &locked.to_string())],
                        ),
                    ),
                    (
                        SamFilter::Hidden,
                        format!("{} ({})", t(lang, "sam.filters.hidden"), hidden),
                    ),
                ];
                for (filter, label) in filters {
                    let selected = state.filter == filter;
                    if button(
                        ui,
                        &label,
                        if selected {
                            ButtonVariant::Primary
                        } else {
                            ButtonVariant::Ghost
                        },
                        true,
                    )
                    .clicked()
                    {
                        state.filter = filter;
                    }
                }

                let sort_labels = [
                    t(lang, "sam.sortOptions.default"),
                    t(lang, "sam.sortOptions.rarityAsc"),
                    t(lang, "sam.sortOptions.rarityDesc"),
                    t(lang, "sam.sortOptions.unlockedFirst"),
                    t(lang, "sam.sortOptions.lockedFirst"),
                    t(lang, "sam.sortOptions.name"),
                ];
                let sort_refs: Vec<&str> = sort_labels.iter().map(String::as_str).collect();
                let mut sort_idx = sort_index(state.sort);
                if select_dropdown(ui, "sam-sort", &mut sort_idx, &sort_refs) {
                    state.sort = sort_from_index(sort_idx);
                }
            });

            ui.horizontal_wrapped(|ui| {
                let enabled = total > 0 && !state.committing;
                if button(
                    ui,
                    &t(lang, "sam.actions.unlockAll"),
                    ButtonVariant::Secondary,
                    enabled,
                )
                .clicked()
                {
                    state.confirm = Some(SamConfirm::UnlockAll);
                }
                if button(
                    ui,
                    &t(lang, "sam.actions.lockAll"),
                    ButtonVariant::DangerSoft,
                    enabled,
                )
                .clicked()
                {
                    state.confirm = Some(SamConfirm::LockAll);
                }
                let selected_enabled = !state.selected.is_empty() && !state.committing;
                if button(
                    ui,
                    &t(lang, "sam.actions.unlockSelected"),
                    ButtonVariant::Secondary,
                    selected_enabled,
                )
                .clicked()
                {
                    bulk_set_selected(state, data, true);
                }
                if button(
                    ui,
                    &t(lang, "sam.actions.lockSelected"),
                    ButtonVariant::DangerSoft,
                    selected_enabled,
                )
                .clicked()
                {
                    bulk_set_selected(state, data, false);
                }
            });

            if total_pending > 0 {
                let frame = egui::Frame::new()
                    .fill(visuals.widgets.inactive.weak_bg_fill)
                    .stroke(egui::Stroke::new(1.0, visuals.selection.bg_fill))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(8));
                frame.show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tf(
                                lang,
                                "sam.pendingSummary",
                                &[("count", &total_pending.to_string())],
                            ))
                            .small()
                            .strong(),
                        );
                        if button(
                            ui,
                            &t(lang, "sam.actions.resetPending"),
                            ButtonVariant::Ghost,
                            !state.committing,
                        )
                        .clicked()
                        {
                            discard_pending(state);
                        }
                        let commit_label = if state.committing {
                            t(lang, "common.processing")
                        } else {
                            tf(
                                lang,
                                "sam.actions.commitChanges",
                                &[("count", &total_pending.to_string())],
                            )
                        };
                        if button(ui, &commit_label, ButtonVariant::Primary, !state.committing)
                            .clicked()
                        {
                            state.confirm = Some(SamConfirm::Commit);
                        }
                    });
                });
            }

            ensure_achievement_cache(state, data);
            let ach_count = state.cache_indices.len();
            if ach_count == 0 {
                ui.add_space(24.0);
                ui.label(RichText::new(t(lang, "games.emptySearchTitle")).weak());
            } else {
                let mut toggle_idx: Option<usize> = None;
                let mut reveal_id: Option<String> = None;
                let mut select_action: Option<(String, bool)> = None;
                {
                    let indices = &state.cache_indices;
                    let selected = &state.selected;
                    let revealed = &state.revealed_hidden;
                    let pending_unlock = &state.pending_unlock;
                    let pending_lock = &state.pending_lock;
                    egui::ScrollArea::vertical()
                        .id_salt("sam-ach-scroll")
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show_rows(ui, 62.0, ach_count, |ui, row_range| {
                            for index in row_range {
                                let ach_idx = indices[index];
                                let item = &data.achievements[ach_idx];
                                let effective = effective_achieved(
                                    item.achieved,
                                    pending_unlock,
                                    pending_lock,
                                    &item.id,
                                );
                                let action = render_achievement_row(
                                    ui,
                                    core,
                                    textures,
                                    lang,
                                    item,
                                    effective,
                                    selected.contains(&item.id),
                                    !item.hidden || revealed.contains(&item.id),
                                    disable_tooltips,
                                );
                                if action.toggle && toggle_idx.is_none() {
                                    toggle_idx = Some(ach_idx);
                                }
                                if action.reveal && reveal_id.is_none() {
                                    reveal_id = Some(item.id.clone());
                                }
                                if let Some(sel) = action.selected {
                                    select_action = Some((item.id.clone(), sel));
                                }
                            }
                        });
                }
                if let Some(idx) = toggle_idx {
                    toggle_pending(state, &data.achievements[idx]);
                }
                if let Some(id) = reveal_id {
                    state.revealed_hidden.insert(id);
                }
                if let Some((id, sel)) = select_action {
                    if sel {
                        state.selected.insert(id);
                    } else {
                        state.selected.remove(&id);
                    }
                }
            }
        }
        SamTab::Stats => {
            render_stats_tab(ui, state, data, lang);
        }
    }

    close_clicked
}

fn commit_result_matches_app(
    result_app_id: Option<i32>,
    snapshot_sam_app_id: Option<i32>,
    loaded_app_id: i32,
) -> bool {
    match result_app_id.or(snapshot_sam_app_id) {
        Some(app_id) => app_id == loaded_app_id,
        None => false,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut SamState) {
    let lang = ctx.lang;
    let snapshot = ctx.state;
    let target = if let Some(target) = ctx.open_sam.as_ref() {
        (target.app_id, target.name.clone())
    } else if let Some(data) = snapshot.sam.as_ref() {
        (data.app_id, data.game_name.clone())
    } else {
        return;
    };
    let app_id = target.0;
    let commit_seq = snapshot.sam_commit_seq;
    let result_ok = snapshot.sam_result_ok;
    let result_app_id = snapshot.sam_result_app_id;
    if state.committing && commit_seq != state.last_commit_seq {
        state.last_commit_seq = commit_seq;
        let matches_app = commit_result_matches_app(
            result_app_id,
            snapshot.sam.as_ref().map(|data| data.app_id),
            app_id,
        );
        if matches_app {
            state.committing = false;
            if result_ok == Some(true) {
                state.pending_unlock.clear();
                state.pending_lock.clear();
                state.stats_draft.clear();
                state.selected.clear();
                state.confirm = None;
                invalidate_achievement_cache(state);
            }
        }
    }

    if state.loaded_app_id != Some(app_id) {
        reset_on_game_change(state, app_id);
        ctx.core.send(Command::LoadSam { app_id });
    }

    let sam_data = snapshot.sam.as_ref().filter(|data| data.app_id == app_id);
    if let Some(data) = sam_data {
        if state.last_snapshot_source.as_deref() != Some(data.source.as_str()) {
            state.last_snapshot_source = Some(data.source.clone());
        }
    }
    let target_name = sam_data
        .map(|data| {
            if data.game_name.trim().is_empty() {
                target.1.clone()
            } else {
                data.game_name.clone()
            }
        })
        .unwrap_or_else(|| target.1.clone());
    let loading = snapshot.sam_loading;
    let disable_tooltips = snapshot.preferences.disable_tooltips;
    let core: &CoreHandle = ctx.core;
    let egui_ctx = ui.ctx().clone();

    let modal = {
        let textures: &mut TextureCache = ctx.textures;
        egui::Modal::new(egui::Id::unique("usm-sam-overlay"))
            .backdrop_color(Color32::from_black_alpha(150))
            .frame(sam_modal_frame(&egui_ctx))
            .show(&egui_ctx, |ui| {
                ui.set_width(940.0);
                ui.set_max_height(620.0);
                draw_sam_body(
                    ui,
                    core,
                    textures,
                    state,
                    sam_data,
                    app_id,
                    &target_name,
                    lang,
                    loading,
                    disable_tooltips,
                )
            })
    };

    if modal.inner || modal.should_close() {
        close_sam(ctx, state);
        return;
    }

    if let Some(confirm) = state.confirm {
        let game_name = sam_data
            .map(|data| {
                if data.game_name.trim().is_empty() {
                    target_name.clone()
                } else {
                    data.game_name.clone()
                }
            })
            .unwrap_or_else(|| target_name.clone());
        let stats_update_count = sam_data
            .map(|data| changed_stats_count(data, &state.stats_draft))
            .unwrap_or(0);
        let ach_pending_count = sam_data
            .map(|data| pending_achievement_count(data, state))
            .unwrap_or(0);
        let commit_count = ach_pending_count + stats_update_count;
        let (confirm_id, title_key, body_text) = match confirm {
            SamConfirm::UnlockAll => (
                "sam-confirm-unlock-all",
                "sam.confirm.unlockAllTitle",
                tf(lang, "sam.confirm.unlockAllBody", &[("game", &game_name)]),
            ),
            SamConfirm::LockAll => (
                "sam-confirm-lock-all",
                "sam.confirm.lockAllTitle",
                tf(lang, "sam.confirm.lockAllBody", &[("game", &game_name)]),
            ),
            SamConfirm::Commit => (
                "sam-confirm-commit",
                "sam.confirm.commitTitle",
                tf(
                    lang,
                    "sam.confirm.commitBody",
                    &[("count", &commit_count.to_string()), ("game", &game_name)],
                ),
            ),
        };
        let title = t(lang, title_key);
        let proceed = t(lang, "sam.confirm.proceed");
        let cancel = t(lang, "sam.confirm.cancel");
        let outcome = confirm_modal(
            &egui_ctx,
            confirm_id,
            &title,
            |ui| {
                ui.label(body_text);
            },
            &proceed,
            &cancel,
        );
        match outcome {
            Some(true) => {
                match confirm {
                    SamConfirm::UnlockAll => {
                        if let Some(data) = sam_data {
                            bulk_set_all(state, data, true);
                        }
                    }
                    SamConfirm::LockAll => {
                        if let Some(data) = sam_data {
                            bulk_set_all(state, data, false);
                        }
                    }
                    SamConfirm::Commit => {
                        if let Some(data) = sam_data {
                            let (unlock_ids, lock_ids, stat_updates) = commit_payload(data, state);
                            if !(unlock_ids.is_empty()
                                && lock_ids.is_empty()
                                && stat_updates.is_empty())
                            {
                                state.committing = true;
                                state.last_commit_seq = commit_seq;
                                core.send(Command::CommitSam {
                                    app_id,
                                    unlock_ids,
                                    lock_ids,
                                    stat_updates,
                                });
                            }
                        }
                    }
                }
                state.confirm = None;
            }
            Some(false) => state.confirm = None,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig};
    use crate::ui::texture_cache::MAX_TEXTURES;
    use crate::ui::theme::get_theme;
    use crate::ui::views::SamTarget;
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;
    use std::time::Duration;

    fn ach(
        id: &str,
        name: &str,
        achieved: bool,
        global_percent: Option<f64>,
        hidden: bool,
        protected_by_server: bool,
    ) -> AchievementItem {
        AchievementItem {
            id: id.to_string(),
            bit_index: 0,
            stat_id: 0,
            name: name.to_string(),
            description: format!("Description for {name}"),
            icon_unlocked: String::new(),
            icon_locked: String::new(),
            achieved,
            unlock_time_unix: 0,
            global_percent,
            hidden,
            protected_by_server,
        }
    }

    fn stat(
        id: &str,
        value: f64,
        kind: &str,
        increment_only: bool,
        protected_by_server: bool,
    ) -> StatItem {
        StatItem {
            id: id.to_string(),
            stat_num: 0,
            name: format!("Stat {id}"),
            kind: kind.to_string(),
            value,
            increment_only,
            protected_by_server,
        }
    }

    fn sample_data() -> GameSamData {
        GameSamData {
            app_id: 730,
            game_name: "Test Game".to_string(),
            achievements: vec![
                ach("alpha", "Alpha Quest", true, Some(60.0), false, false),
                ach("beta", "Beta Boss", false, Some(10.0), false, false),
                ach("gamma", "Hidden Gamma", false, Some(0.5), true, false),
                ach("delta", "Delta Locked", false, None, false, true),
            ],
            stats: vec![
                stat("s_int", 10.0, "int", false, false),
                stat("s_inc", 10.0, "int", true, false),
                stat("s_float", 1.5, "float", false, false),
                stat("s_prot", 5.0, "int", false, true),
            ],
            source: "steamkit_cm".to_string(),
        }
    }

    #[test]
    fn rarity_thresholds_none_and_labels() {
        assert_eq!(rarity_for(None), Rarity::Common);
        assert_eq!(rarity_for(Some(f64::NAN)), Rarity::Common);
        assert_eq!(rarity_for(Some(f64::INFINITY)), Rarity::Common);

        assert_eq!(rarity_for(Some(-5.0)), Rarity::Legendary);
        assert_eq!(rarity_for(Some(0.0)), Rarity::Legendary);
        assert_eq!(rarity_for(Some(0.99)), Rarity::Legendary);
        assert_eq!(rarity_for(Some(1.0)), Rarity::Epic);
        assert_eq!(rarity_for(Some(4.99)), Rarity::Epic);
        assert_eq!(rarity_for(Some(5.0)), Rarity::Rare);
        assert_eq!(rarity_for(Some(14.99)), Rarity::Rare);
        assert_eq!(rarity_for(Some(15.0)), Rarity::Uncommon);
        assert_eq!(rarity_for(Some(49.99)), Rarity::Uncommon);
        assert_eq!(rarity_for(Some(50.0)), Rarity::Common);
        assert_eq!(rarity_for(Some(100.0)), Rarity::Common);

        assert_eq!(rarity_label_key(Rarity::Common), "sam.rarity.common");
        assert_eq!(rarity_label_key(Rarity::Uncommon), "sam.rarity.uncommon");
        assert_eq!(rarity_label_key(Rarity::Rare), "sam.rarity.rare");
        assert_eq!(rarity_label_key(Rarity::Epic), "sam.rarity.epic");
        assert_eq!(rarity_label_key(Rarity::Legendary), "sam.rarity.legendary");
    }

    #[test]
    fn effective_achieved_and_pending_toggle_rules() {
        let mut unlock = HashSet::new();
        let mut lock = HashSet::new();
        assert!(effective_achieved(true, &unlock, &lock, "a"));
        assert!(!effective_achieved(false, &unlock, &lock, "a"));
        lock.insert("a".to_string());
        assert!(!effective_achieved(true, &unlock, &lock, "a"));
        unlock.insert("a".to_string());
        assert!(effective_achieved(false, &unlock, &lock, "a"));
        assert!(is_pending_change(true, false));
        assert!(!is_pending_change(true, true));

        let data = sample_data();
        let mut state = SamState::default();

        // Protected achievement is blocked.
        let delta = &data.achievements[3];
        toggle_pending(&mut state, delta);
        assert!(state.pending_unlock.is_empty());
        assert!(state.pending_lock.is_empty());

        // Unlock a locked achievement, then cancel by toggling again.
        let beta = &data.achievements[1];
        toggle_pending(&mut state, beta);
        assert!(state.pending_unlock.contains("beta"));
        assert!(state.pending_lock.is_empty());
        toggle_pending(&mut state, beta);
        assert!(state.pending_unlock.is_empty());

        // Lock an achieved achievement, then cancel.
        let alpha = &data.achievements[0];
        toggle_pending(&mut state, alpha);
        assert!(state.pending_lock.contains("alpha"));
        assert!(state.pending_unlock.is_empty());
        toggle_pending(&mut state, alpha);
        assert!(state.pending_lock.is_empty());
    }

    #[test]
    fn bulk_set_all_and_selected_exclude_protected() {
        let data = sample_data();
        let mut state = SamState::default();

        bulk_set_all(&mut state, &data, true);
        let mut unlock: Vec<_> = state.pending_unlock.iter().cloned().collect();
        unlock.sort();
        assert_eq!(unlock, vec!["beta".to_string(), "gamma".to_string()]);
        assert!(state.pending_lock.is_empty());
        assert!(!state.pending_unlock.contains("delta"));

        bulk_set_all(&mut state, &data, false);
        assert!(state.pending_unlock.is_empty());
        let lock: Vec<_> = state.pending_lock.iter().cloned().collect();
        assert_eq!(lock, vec!["alpha".to_string()]);
        assert!(!state.pending_lock.contains("delta"));

        state.selected.insert("alpha".to_string());
        state.selected.insert("beta".to_string());
        state.selected.insert("delta".to_string());
        bulk_set_selected(&mut state, &data, true);
        assert!(state.pending_unlock.contains("beta"));
        assert!(!state.pending_unlock.contains("delta"));
        assert!(state.pending_lock.is_empty());
        bulk_set_selected(&mut state, &data, false);
        assert!(state.pending_unlock.is_empty());
        assert!(state.pending_lock.contains("alpha"));
        assert!(!state.pending_lock.contains("beta"));
        assert!(!state.pending_lock.contains("delta"));

        state
            .stats_draft
            .insert("s_int".to_string(), "25".to_string());
        discard_pending(&mut state);
        assert!(state.pending_unlock.is_empty());
        assert!(state.pending_lock.is_empty());
        assert!(state.stats_draft.is_empty());
        assert_eq!(state.selected.len(), 3);
    }

    #[test]
    fn pending_achievement_ids_are_ordered_and_skip_protected() {
        let data = sample_data();
        let mut state = SamState::default();
        state.pending_unlock.insert("gamma".to_string());
        state.pending_unlock.insert("beta".to_string());
        state.pending_unlock.insert("delta".to_string());
        state.pending_lock.insert("alpha".to_string());
        let (unlock_ids, lock_ids) = pending_achievement_ids(&data, &state);
        assert_eq!(unlock_ids, vec!["beta".to_string(), "gamma".to_string()]);
        assert_eq!(lock_ids, vec!["alpha".to_string()]);
    }

    #[test]
    fn filter_sort_search_and_hidden_semantics() {
        let data = sample_data();
        let mut state = SamState::default();
        let ids = |items: Vec<&AchievementItem>| -> Vec<String> {
            items.into_iter().map(|a| a.id.clone()).collect()
        };

        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta", "gamma", "delta"]
        );

        state.filter = SamFilter::Unlocked;
        state.pending_unlock.insert("beta".to_string());
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta"]
        );

        state.pending_unlock.clear();
        state.pending_lock.insert("alpha".to_string());
        state.filter = SamFilter::Locked;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta", "gamma", "delta"]
        );
        state.pending_lock.clear();
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["beta", "gamma", "delta"]
        );

        state.filter = SamFilter::Hidden;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["gamma"]
        );

        state.filter = SamFilter::All;
        state.query = "gamma".to_string();
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["gamma"]
        );
        state.query = "Alpha".to_string();
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha"]
        );
        state.query.clear();

        state.sort = SamSort::RarityAsc;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["gamma", "beta", "alpha", "delta"]
        );
        state.sort = SamSort::RarityDesc;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta", "gamma", "delta"]
        );
        state.sort = SamSort::UnlockedFirst;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta", "gamma", "delta"]
        );
        state.sort = SamSort::LockedFirst;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["beta", "gamma", "delta", "alpha"]
        );
        state.sort = SamSort::Name;
        assert_eq!(
            ids(filtered_sorted_achievements(&data, &state, 0)),
            vec!["alpha", "beta", "delta", "gamma"]
        );
    }

    #[test]
    fn changed_stats_applies_validation_rules() {
        let data = sample_data();
        let mut draft = HashMap::new();
        draft.insert("s_int".to_string(), "25".to_string());
        draft.insert("s_inc".to_string(), "5".to_string());
        draft.insert("s_float".to_string(), "2.25".to_string());
        draft.insert("s_prot".to_string(), "99".to_string());
        assert_eq!(
            changed_stats(&data, &draft),
            vec![("s_int".to_string(), 25.0), ("s_float".to_string(), 2.25)]
        );

        let mut valid = HashMap::new();
        valid.insert("s_inc".to_string(), "15".to_string());
        valid.insert("s_int".to_string(), "10".to_string());
        valid.insert("s_float".to_string(), "not-a-number".to_string());
        valid.insert("s_prot".to_string(), "1".to_string());
        assert_eq!(
            changed_stats(&data, &valid),
            vec![("s_inc".to_string(), 15.0)]
        );

        let mut invalid = HashMap::new();
        invalid.insert("s_float".to_string(), "NaN".to_string());
        invalid.insert("s_int".to_string(), "inf".to_string());
        assert!(changed_stats(&data, &invalid).is_empty());
    }

    #[test]
    fn reset_on_game_change_clears_staging_and_keeps_view_prefs() {
        let mut state = SamState {
            loaded_app_id: Some(1),
            tab: SamTab::Stats,
            filter: SamFilter::Hidden,
            sort: SamSort::Name,
            ..SamState::default()
        };
        state.query = "x".to_string();
        state.selected.insert("a".to_string());
        state.pending_unlock.insert("b".to_string());
        state.pending_lock.insert("c".to_string());
        state.stats_draft.insert("s".to_string(), "1".to_string());
        state.revealed_hidden.insert("h".to_string());
        state.confirm = Some(SamConfirm::Commit);
        state.committing = true;
        reset_on_game_change(&mut state, 42);
        assert_eq!(state.loaded_app_id, Some(42));
        assert_eq!(state.tab, SamTab::Stats);
        assert_eq!(state.filter, SamFilter::Hidden);
        assert_eq!(state.sort, SamSort::Name);
        assert!(state.query.is_empty());
        assert!(state.selected.is_empty());
        assert!(state.pending_unlock.is_empty());
        assert!(state.pending_lock.is_empty());
        assert!(state.stats_draft.is_empty());
        assert!(state.revealed_hidden.is_empty());
        assert!(state.confirm.is_none());
        assert!(!state.committing);
    }

    fn raw_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 768.0),
            )),
            ..egui::RawInput::default()
        }
    }

    fn spawn_core() -> (tempfile::TempDir, CoreHandle) {
        let dir = tempfile::tempdir().expect("tempdir");
        let core = CoreHandle::spawn(CoreConfig {
            data_dir: dir.path().to_path_buf(),
            repaint: Arc::new(|| {}),
            auto_resume: false,
            force_file_vault: true,
        });
        (dir, core)
    }

    #[test]
    fn show_renders_none_and_some_sam_fixture_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut route = crate::ui::views::AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut sam_state = SamState::default();

        // Default empty snapshot with no target renders nothing and does not panic.
        {
            let empty = AppState::default();
            let mut open_sam = None;
            let mut view = ViewCtx {
                core: &core,
                state: &empty,
                lang: Language::En,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path(),
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, &mut sam_state);
                });
            });
            output.drop_without_applying_deltas();
            assert!(sam_state.loaded_app_id.is_none());
        }

        // Open target with no snapshot data: loading and error states render.
        sam_state.loaded_app_id = Some(730);
        for loading in [true, false] {
            let no_data = AppState {
                sam_loading: loading,
                ..AppState::default()
            };
            let mut open_sam = Some(SamTarget {
                app_id: 730,
                name: "Test Game".to_string(),
            });
            let mut view = ViewCtx {
                core: &core,
                state: &no_data,
                lang: Language::En,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path(),
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, &mut sam_state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }

        // Some fixture: render achievements tab, stats tab and confirm modal.
        let mut snapshot = AppState {
            sam: Some(sample_data()),
            ..AppState::default()
        };
        sam_state.loaded_app_id = Some(730);
        for (lang, tab, confirm) in [
            (Language::En, SamTab::Achievements, None),
            (
                Language::Vi,
                SamTab::Achievements,
                Some(SamConfirm::UnlockAll),
            ),
            (Language::En, SamTab::Stats, None),
            (Language::En, SamTab::Stats, Some(SamConfirm::Commit)),
        ] {
            sam_state.tab = tab;
            sam_state.confirm = confirm;
            if tab == SamTab::Stats {
                sam_state
                    .stats_draft
                    .insert("s_int".to_string(), "22".to_string());
            }
            let mut open_sam = Some(SamTarget {
                app_id: 730,
                name: "Test Game".to_string(),
            });
            let mut view = ViewCtx {
                core: &core,
                state: &snapshot,
                lang,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path(),
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, &mut sam_state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }

        // Commit sequence transition clears staging on success.
        sam_state.tab = SamTab::Achievements;
        sam_state.confirm = None;
        sam_state.pending_unlock.insert("beta".to_string());
        sam_state.selected.insert("beta".to_string());
        sam_state
            .stats_draft
            .insert("s_int".to_string(), "99".to_string());
        sam_state.committing = true;
        sam_state.last_commit_seq = 0;
        snapshot.sam_commit_seq = 1;
        snapshot.sam_result_ok = Some(true);
        snapshot.sam_result_app_id = Some(730);
        let mut open_sam = Some(SamTarget {
            app_id: 730,
            name: "Test Game".to_string(),
        });
        {
            let mut view = ViewCtx {
                core: &core,
                state: &snapshot,
                lang: Language::En,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path(),
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, &mut sam_state);
                });
            });
            output.drop_without_applying_deltas();
        }
        assert!(!sam_state.committing);
        assert!(sam_state.pending_unlock.is_empty());
        assert!(sam_state.selected.is_empty());
        assert!(sam_state.stats_draft.is_empty());

        let mut core = core;
        core.shutdown(Duration::from_secs(2));
    }

    fn cached_ids(state: &SamState, data: &GameSamData) -> Vec<String> {
        state
            .cache_indices
            .iter()
            .map(|&idx| data.achievements[idx].id.clone())
            .collect()
    }

    #[test]
    fn achievement_cache_tracks_pending_filter_sort_query_and_data_changes() {
        let data = sample_data();
        let mut state = SamState::default();

        ensure_achievement_cache(&mut state, &data);
        assert_eq!(
            cached_ids(&state, &data),
            vec!["alpha", "beta", "gamma", "delta"]
        );
        let first_pending_hash = state.cache_key.as_ref().map(|key| key.pending_hash);

        // Unchanged inputs keep the same cache key/indices.
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(
            state.cache_key.as_ref().map(|key| key.pending_hash),
            first_pending_hash
        );

        // Pending toggles alter Unlocked/Locked filter results.
        state.filter = SamFilter::Unlocked;
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["alpha"]);
        state.pending_unlock.insert("beta".to_string());
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["alpha", "beta"]);
        state.pending_lock.insert("alpha".to_string());
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["beta"]);

        state.filter = SamFilter::Locked;
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["alpha", "gamma", "delta"]);

        // Sort changes reorder cached indices.
        state.filter = SamFilter::All;
        state.sort = SamSort::Name;
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(
            cached_ids(&state, &data),
            vec!["alpha", "beta", "delta", "gamma"]
        );

        // Query changes override sort and search id/name/description.
        state.query = "gamma".to_string();
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["gamma"]);
        state.query.clear();

        // Data changes (same app, different hidden flag) invalidate cache.
        state.filter = SamFilter::Hidden;
        ensure_achievement_cache(&mut state, &data);
        assert_eq!(cached_ids(&state, &data), vec!["gamma"]);
        let mut changed = data.clone();
        changed.achievements[2].hidden = false;
        ensure_achievement_cache(&mut state, &changed);
        assert!(state.cache_indices.is_empty());

        // Game/commit reset invalidates explicitly.
        reset_on_game_change(&mut state, 42);
        assert!(state.cache_indices.is_empty());
        assert!(state.cache_key.is_none());
    }

    #[test]
    fn commit_result_guard_and_stats_tab_payload_include_staged_achievements() {
        assert!(commit_result_matches_app(Some(730), None, 730));
        assert!(commit_result_matches_app(None, Some(730), 730));
        assert!(!commit_result_matches_app(Some(730), None, 999));
        assert!(!commit_result_matches_app(Some(730), Some(730), 999));
        assert!(!commit_result_matches_app(None, None, 730));

        let data = sample_data();
        let mut state = SamState {
            tab: SamTab::Stats,
            ..SamState::default()
        };
        state.pending_unlock.insert("beta".to_string());
        state.pending_lock.insert("alpha".to_string());
        state
            .stats_draft
            .insert("s_int".to_string(), "99".to_string());
        let (unlock_ids, lock_ids, stat_updates) = commit_payload(&data, &state);
        assert_eq!(unlock_ids, vec!["beta".to_string()]);
        assert_eq!(lock_ids, vec!["alpha".to_string()]);
        assert_eq!(stat_updates, vec![("s_int".to_string(), 99.0)]);
    }

    #[test]
    fn stale_commit_result_from_other_app_does_not_clear_current_staging() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut route = crate::ui::views::AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;

        let mut snapshot = AppState {
            sam: Some(sample_data()),
            sam_commit_seq: 1,
            sam_result_ok: Some(true),
            sam_result_app_id: Some(999),
            ..AppState::default()
        };
        let mut state = SamState {
            loaded_app_id: Some(730),
            pending_unlock: HashSet::from(["beta".to_string()]),
            committing: true,
            last_commit_seq: 0,
            ..SamState::default()
        };

        let mut render_frame = |snapshot: &AppState, state: &mut SamState| {
            let mut open_sam = Some(SamTarget {
                app_id: 730,
                name: "Test Game".to_string(),
            });
            let mut view = ViewCtx {
                core: &core,
                state: snapshot,
                lang: Language::En,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path(),
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, state);
                });
            });
            output.drop_without_applying_deltas();
        };

        // Late result for app 999 must not clear app 730's staged changes.
        render_frame(&snapshot, &mut state);
        assert!(state.pending_unlock.contains("beta"));
        assert!(state.committing);
        assert_eq!(state.last_commit_seq, 1);

        // Matching result for app 730 clears the staged state.
        snapshot.sam_commit_seq = 2;
        snapshot.sam_result_app_id = Some(730);
        render_frame(&snapshot, &mut state);
        assert!(!state.committing);
        assert!(state.pending_unlock.is_empty());

        let mut core = core;
        core.shutdown(Duration::from_secs(2));
    }
}
