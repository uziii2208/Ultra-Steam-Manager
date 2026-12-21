//! Timed achievement unlocker view with queue builder and live unlock feed.

use std::collections::HashSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::app::{Command, CoreHandle};
use crate::models::{GameItem, QueuedGameRef};
use crate::services::search::filter_games;
use crate::services::timed_unlocker::clamp_intervals;
use crate::ui::i18n::t;
use crate::ui::images::{url_hash, ImageKey, ImageSource};
use crate::ui::texture_cache::TextureCache;
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{self, button, game_artwork, search_input, toggle_switch, ButtonVariant};

/// Local UI state for the timed unlocker view.
#[derive(Default)]
pub struct TimedUnlockerStateUi {
    pub queue_query: String,
    pub min_draft: Option<i32>,
    pub max_draft: Option<i32>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Clamp interval drafts using the unlocker service defaults/bounds.
pub fn clamp_drafts(min: i32, max: i32) -> (i32, i32) {
    clamp_intervals(min, max)
}

/// Append a game to the queue unless its app id is already present.
pub fn add_queue_game(queue: &[QueuedGameRef], app: &GameItem) -> Vec<QueuedGameRef> {
    if queue.iter().any(|item| item.app_id == app.app_id) {
        return queue.to_vec();
    }
    let mut next = queue.to_vec();
    next.push(QueuedGameRef {
        app_id: app.app_id,
        name: app.name.clone(),
    });
    next
}

/// Remove a game from the queue by app id.
pub fn remove_queue_game(queue: &[QueuedGameRef], app_id: i32) -> Vec<QueuedGameRef> {
    queue
        .iter()
        .filter(|item| item.app_id != app_id)
        .cloned()
        .collect()
}

/// Seconds remaining until `target_ms`, rounding up and clamping at zero.
pub fn remaining_secs(now_ms: i64, target_ms: Option<i64>) -> Option<u64> {
    let target = target_ms?;
    let diff = target.saturating_sub(now_ms);
    if diff <= 0 {
        return Some(0);
    }
    Some((diff as u64).div_ceil(1000))
}

/// Format a countdown in seconds matching the frontend (`45s`).
pub fn format_secs(secs: u64) -> String {
    format!("{secs}s")
}

fn format_clock_ms(ms: i64) -> String {
    let total = ms.div_euclid(1000);
    let hours = total.div_euclid(3600).rem_euclid(24);
    let mins = total.div_euclid(60).rem_euclid(60);
    let secs = total.rem_euclid(60);
    format!("{hours:02}:{mins:02}:{secs:02}")
}

fn send_config(
    core: &CoreHandle,
    queue: Vec<QueuedGameRef>,
    min_sec: i32,
    max_sec: i32,
    idle_while_unlocking: bool,
    skip_hidden: bool,
) {
    core.send(Command::UpdateUnlockerConfig {
        queue,
        min_sec,
        max_sec,
        idle_while_unlocking,
        skip_hidden,
    });
}

fn render_tile(ui: &mut egui::Ui, label: &str, value: &str, mono: bool) {
    let visuals = ui.visuals().clone();
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(
            1.0,
            visuals.widgets.inactive.bg_stroke.color,
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10));
    ui.allocate_ui_with_layout(Vec2::new(168.0, 58.0), Layout::top_down(Align::Min), |ui| {
        frame.show(ui, |ui| {
            ui.set_width(148.0);
            ui.label(
                RichText::new(label)
                    .small()
                    .color(visuals.weak_text_color()),
            );
            let mut text = RichText::new(value).strong();
            if mono {
                text = text.monospace();
            }
            ui.label(text);
        });
    });
}

/// Render a dashed empty-state card.
fn empty_card(ui: &mut egui::Ui, text: &str) {
    let visuals = ui.visuals().clone();
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(
            1.0,
            visuals.widgets.inactive.bg_stroke.color,
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(text).small().color(visuals.weak_text_color()));
        });
    });
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut TimedUnlockerStateUi) {
    let lang = ctx.lang;
    let snap = ctx.state.timed_unlocker.clone();
    let games = ctx.state.games.clone();
    let core: &CoreHandle = ctx.core;
    let textures: &mut TextureCache = ctx.textures;
    let success_color = ctx.theme.tokens.success;
    let now = now_ms();
    let is_running = snap.is_running;
    let mut min_val = state.min_draft.unwrap_or(snap.interval_min_sec);
    let mut max_val = state.max_draft.unwrap_or(snap.interval_max_sec);

    if is_running {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }

    egui::ScrollArea::vertical()
        .id_salt("timed-unlocker-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let visuals = ui.visuals().clone();

            // Header & start/stop control.
            let header_frame = egui::Frame::new()
                .fill(visuals.widgets.inactive.weak_bg_fill)
                .stroke(egui::Stroke::new(
                    1.0,
                    visuals.widgets.inactive.bg_stroke.color,
                ))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(14));
            header_frame.show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.heading(t(lang, "runners.timedUnlocker.title"));
                        ui.label(
                            RichText::new(t(lang, "runners.timedUnlocker.subtitle"))
                                .small()
                                .color(visuals.weak_text_color()),
                        );
                        let status_key = if is_running {
                            "common.active"
                        } else {
                            "common.stopped"
                        };
                        ui.label(RichText::new(t(lang, status_key)).small().strong().color(
                            if is_running {
                                success_color
                            } else {
                                visuals.weak_text_color()
                            },
                        ));
                    });
                    let start_enabled = is_running || !snap.queue.is_empty();
                    let label = if is_running {
                        t(lang, "runners.timedUnlocker.stopButton")
                    } else {
                        t(lang, "runners.timedUnlocker.startButton")
                    };
                    let variant = if is_running {
                        ButtonVariant::DangerSoft
                    } else {
                        ButtonVariant::Primary
                    };
                    if button(ui, &label, variant, start_enabled).clicked() {
                        core.send(if is_running {
                            Command::StopUnlocker
                        } else {
                            Command::StartUnlocker
                        });
                    }
                });
            });

            // Live status telemetry tiles.
            let countdown = if is_running {
                remaining_secs(now, snap.next_unlock_at_ms)
                    .map(format_secs)
                    .unwrap_or_else(|| "—".to_string())
            } else {
                "—".to_string()
            };
            let current_game = snap
                .current_app_name
                .clone()
                .unwrap_or_else(|| "—".to_string());
            let next_achievement = snap
                .next_achievement_name
                .clone()
                .unwrap_or_else(|| "—".to_string());
            let tiles = [
                (
                    t(lang, "runners.timedUnlocker.status.currentGame"),
                    current_game,
                    false,
                ),
                (
                    t(lang, "runners.timedUnlocker.status.nextAchievement"),
                    next_achievement,
                    false,
                ),
                (
                    t(lang, "runners.timedUnlocker.status.nextUnlockIn"),
                    countdown,
                    true,
                ),
                (
                    t(lang, "runners.timedUnlocker.status.unlockedSession"),
                    snap.unlocked_this_session.to_string(),
                    true,
                ),
                (
                    t(lang, "runners.timedUnlocker.status.remainingTotal"),
                    snap.remaining_count.to_string(),
                    true,
                ),
            ];
            ui.horizontal_wrapped(|ui| {
                for (label, value, mono) in &tiles {
                    render_tile(ui, label, value, *mono);
                }
            });

            // Configuration + queue builder.
            let config_frame = egui::Frame::new()
                .fill(visuals.widgets.inactive.weak_bg_fill)
                .stroke(egui::Stroke::new(
                    1.0,
                    visuals.widgets.inactive.bg_stroke.color,
                ))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(14));
            config_frame.show(ui, |ui| {
                let mut config_changed = false;
                ui.horizontal_wrapped(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(t(lang, "runners.timedUnlocker.intervalMinLabel"))
                                .small()
                                .strong(),
                        );
                        if !is_running {
                            if widgets::number_stepper(
                                ui,
                                "unlocker-min-sec",
                                &mut min_val,
                                5,
                                3600,
                                5,
                            ) {
                                config_changed = true;
                            }
                        } else {
                            ui.label(RichText::new(format!("{min_val}s")).monospace());
                        }
                    });
                    if config_changed && min_val > max_val {
                        max_val = min_val;
                    }
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(t(lang, "runners.timedUnlocker.intervalMaxLabel"))
                                .small()
                                .strong(),
                        );
                        if !is_running {
                            if widgets::number_stepper(
                                ui,
                                "unlocker-max-sec",
                                &mut max_val,
                                min_val.min(7200),
                                7200,
                                5,
                            ) {
                                config_changed = true;
                            }
                        } else {
                            ui.label(RichText::new(format!("{max_val}s")).monospace());
                        }
                    });
                });
                if config_changed {
                    max_val = max_val.max(min_val);
                    let (clamped_min, clamped_max) = clamp_drafts(min_val, max_val);
                    state.min_draft = Some(clamped_min);
                    state.max_draft = Some(clamped_max);
                    min_val = clamped_min;
                    max_val = clamped_max;
                    send_config(
                        core,
                        snap.queue.clone(),
                        clamped_min,
                        clamped_max,
                        snap.idle_while_unlocking,
                        snap.skip_hidden,
                    );
                }
                let (current_min, current_max) = clamp_drafts(min_val, max_val);

                let idle_label = t(lang, "runners.timedUnlocker.idleWhileUnlocking");
                let skip_label = t(lang, "runners.timedUnlocker.skipHidden");
                if !is_running {
                    if toggle_switch(ui, snap.idle_while_unlocking, &idle_label, None) {
                        send_config(
                            core,
                            snap.queue.clone(),
                            current_min,
                            current_max,
                            !snap.idle_while_unlocking,
                            snap.skip_hidden,
                        );
                    }
                    if toggle_switch(ui, snap.skip_hidden, &skip_label, None) {
                        send_config(
                            core,
                            snap.queue.clone(),
                            current_min,
                            current_max,
                            snap.idle_while_unlocking,
                            !snap.skip_hidden,
                        );
                    }
                } else {
                    let state_text = |enabled: bool| {
                        if enabled {
                            t(lang, "common.enabled")
                        } else {
                            t(lang, "common.disabled")
                        }
                    };
                    ui.horizontal(|ui| {
                        ui.label(&idle_label);
                        ui.label(RichText::new(state_text(snap.idle_while_unlocking)).weak());
                    });
                    ui.horizontal(|ui| {
                        ui.label(&skip_label);
                        ui.label(RichText::new(state_text(snap.skip_hidden)).weak());
                    });
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} ({})",
                            t(lang, "runners.timedUnlocker.queueTitle"),
                            snap.queue.len()
                        ))
                        .strong(),
                    );
                    if !snap.queue.is_empty()
                        && !is_running
                        && button(
                            ui,
                            &t(lang, "runners.timedUnlocker.clearQueue"),
                            ButtonVariant::DangerSoft,
                            true,
                        )
                        .clicked()
                    {
                        send_config(
                            core,
                            Vec::new(),
                            current_min,
                            current_max,
                            snap.idle_while_unlocking,
                            snap.skip_hidden,
                        );
                    }
                });

                let _ = ui.add_enabled_ui(!is_running, |ui| {
                    let placeholder = t(lang, "runners.timedUnlocker.addGamePlaceholder");
                    let _ = search_input(
                        ui,
                        "unlocker-queue-search",
                        &mut state.queue_query,
                        &placeholder,
                    );
                });

                if !is_running {
                    let queued_ids: HashSet<i32> =
                        snap.queue.iter().map(|item| item.app_id).collect();
                    let eligible: Vec<GameItem> = games
                        .iter()
                        .filter(|game| {
                            !queued_ids.contains(&game.app_id)
                                && game.achievements_total.unwrap_or(1)
                                    > game.achievements_unlocked.unwrap_or(0)
                        })
                        .cloned()
                        .collect();
                    let candidates: Vec<GameItem> = if eligible.is_empty() {
                        Vec::new()
                    } else {
                        filter_games(&state.queue_query, &eligible)
                            .into_iter()
                            .take(12)
                            .cloned()
                            .collect()
                    };
                    if !candidates.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for game in &candidates {
                                let label = format!("+ {}", game.name);
                                if button(ui, &label, ButtonVariant::Secondary, true).clicked() {
                                    let next_queue = add_queue_game(&snap.queue, game);
                                    send_config(
                                        core,
                                        next_queue,
                                        current_min,
                                        current_max,
                                        snap.idle_while_unlocking,
                                        snap.skip_hidden,
                                    );
                                }
                            }
                        });
                    }
                }

                if snap.queue.is_empty() {
                    empty_card(ui, &t(lang, "runners.timedUnlocker.emptyQueue"));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("unlocker-queue-list")
                        .max_height(220.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (index, item) in snap.queue.iter().enumerate() {
                                egui::Frame::new()
                                    .fill(visuals.widgets.inactive.weak_bg_fill)
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        visuals.widgets.inactive.bg_stroke.color,
                                    ))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("{}", index + 1))
                                                    .monospace()
                                                    .strong(),
                                            );
                                            ui.label(RichText::new(&item.name).strong());
                                            ui.label(
                                                RichText::new(format!("#{}", item.app_id))
                                                    .small()
                                                    .monospace()
                                                    .color(visuals.weak_text_color()),
                                            );
                                            if !is_running {
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if button(
                                                            ui,
                                                            "×",
                                                            ButtonVariant::Ghost,
                                                            true,
                                                        )
                                                        .clicked()
                                                        {
                                                            let next_queue = remove_queue_game(
                                                                &snap.queue,
                                                                item.app_id,
                                                            );
                                                            send_config(
                                                                core,
                                                                next_queue,
                                                                current_min,
                                                                current_max,
                                                                snap.idle_while_unlocking,
                                                                snap.skip_hidden,
                                                            );
                                                        }
                                                    },
                                                );
                                            }
                                        });
                                    });
                            }
                        });
                }
            });

            // Recent session unlocks feed.
            let recent_frame = egui::Frame::new()
                .fill(visuals.widgets.inactive.weak_bg_fill)
                .stroke(egui::Stroke::new(
                    1.0,
                    visuals.widgets.inactive.bg_stroke.color,
                ))
                .corner_radius(egui::CornerRadius::same(12))
                .inner_margin(egui::Margin::same(14));
            recent_frame.show(ui, |ui| {
                ui.label(
                    RichText::new(t(lang, "runners.timedUnlocker.recentUnlocksTitle")).strong(),
                );
                if snap.recent_unlocks.is_empty() {
                    empty_card(ui, &t(lang, "runners.timedUnlocker.emptyRecent"));
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("unlocker-recent-list")
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (index, entry) in snap.recent_unlocks.iter().take(40).enumerate() {
                                egui::Frame::new()
                                    .fill(visuals.widgets.inactive.weak_bg_fill)
                                    .stroke(egui::Stroke::new(
                                        1.0,
                                        visuals.widgets.inactive.bg_stroke.color,
                                    ))
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if !entry.icon_url.trim().is_empty() {
                                                game_artwork(
                                                    ui,
                                                    textures,
                                                    core,
                                                    ImageKey::Remote {
                                                        url_hash: url_hash(&entry.icon_url),
                                                    },
                                                    ImageSource::Url(entry.icon_url.clone()),
                                                    Vec2::splat(32.0),
                                                    &entry.achievement_name,
                                                );
                                            } else {
                                                let (rect, _response) = ui.allocate_exact_size(
                                                    Vec2::splat(28.0),
                                                    egui::Sense::hover(),
                                                );
                                                ui.painter().circle_filled(
                                                    rect.center(),
                                                    6.0,
                                                    visuals.selection.bg_fill,
                                                );
                                            }
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    RichText::new(&entry.achievement_name)
                                                        .strong()
                                                        .small(),
                                                );
                                                ui.label(
                                                    RichText::new(&entry.game_name)
                                                        .small()
                                                        .color(visuals.weak_text_color()),
                                                );
                                            });
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format_clock_ms(
                                                            entry.unlocked_at_ms,
                                                        ))
                                                        .small()
                                                        .monospace()
                                                        .color(visuals.weak_text_color()),
                                                    );
                                                },
                                            );
                                        });
                                        let _ = index;
                                    });
                            }
                        });
                }
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig};
    use crate::models::{RecentUnlockItem, TimedUnlockerState};
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;
    use std::time::Duration;

    fn game(app_id: i32, name: &str, unlocked: Option<i32>, total: Option<i32>) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: 0,
            last_played_unix: 0,
            achievements_unlocked: unlocked,
            achievements_total: total,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }

    #[test]
    fn clamp_drafts_matches_service_bounds() {
        assert_eq!(clamp_drafts(0, 0), (30, 90));
        assert_eq!(clamp_drafts(-5, -1), (30, 90));
        assert_eq!(clamp_drafts(1, 50), (5, 50));
        assert_eq!(clamp_drafts(10, 5), (10, 10));
        assert_eq!(clamp_drafts(9999, 9999), (3600, 7200));
        assert_eq!(clamp_drafts(10, 99999), (10, 7200));
    }

    #[test]
    fn queue_add_remove_and_dedupe_preserve_order() {
        let queue = vec![QueuedGameRef {
            app_id: 10,
            name: "Ten".to_string(),
        }];
        let dup = game(10, "Ten Again", Some(0), Some(5));
        assert_eq!(add_queue_game(&queue, &dup), queue);

        let next = add_queue_game(&queue, &game(20, "Twenty", Some(0), Some(5)));
        let ids: Vec<i32> = next.iter().map(|item| item.app_id).collect();
        assert_eq!(ids, vec![10, 20]);
        assert_eq!(next[1].name, "Twenty");

        let removed = remove_queue_game(&next, 10);
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].app_id, 20);
        assert_eq!(remove_queue_game(&removed, 999), removed);
    }

    #[test]
    fn remaining_and_format_seconds() {
        assert_eq!(remaining_secs(10_000, None), None);
        assert_eq!(remaining_secs(10_000, Some(10_000)), Some(0));
        assert_eq!(remaining_secs(10_000, Some(9_999)), Some(0));
        assert_eq!(remaining_secs(10_000, Some(10_001)), Some(1));
        assert_eq!(remaining_secs(10_000, Some(11_000)), Some(1));
        assert_eq!(remaining_secs(10_000, Some(11_001)), Some(2));
        assert_eq!(format_secs(0), "0s");
        assert_eq!(format_secs(45), "45s");
        assert_eq!(format_secs(3600), "3600s");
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
    fn show_renders_empty_and_running_snapshot_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::TimedUnlocker;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = TimedUnlockerStateUi::default();

        let empty = AppState::default();
        {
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
                    show(ui, &mut view, &mut state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }

        let populated = AppState {
            games: Arc::new(vec![game(10, "Ten", Some(1), Some(5))]),
            timed_unlocker: TimedUnlockerState {
                is_running: true,
                interval_min_sec: 10,
                interval_max_sec: 20,
                queue: vec![QueuedGameRef {
                    app_id: 10,
                    name: "Ten".to_string(),
                }],
                current_app_name: Some("Ten".to_string()),
                next_achievement_name: Some("First".to_string()),
                next_unlock_at_ms: Some(now_ms() + 5_000),
                unlocked_this_session: 3,
                remaining_count: 7,
                recent_unlocks: vec![RecentUnlockItem {
                    app_id: 10,
                    game_name: "Ten".to_string(),
                    achievement_id: "a1".to_string(),
                    achievement_name: "First".to_string(),
                    icon_url: String::new(),
                    unlocked_at_ms: 1_700_000_000_000,
                }],
                ..TimedUnlockerState::default()
            },
            ..AppState::default()
        };
        for lang in [Language::En, Language::Vi] {
            let mut view = ViewCtx {
                core: &core,
                state: &populated,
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
                    show(ui, &mut view, &mut state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }

        let mut core = core;
        core.shutdown(Duration::from_secs(2));
    }
}
