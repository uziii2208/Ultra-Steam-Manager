//! Automated Steam trading card farmer dashboard view.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, RichText, Vec2};

use crate::app::{Command, CoreHandle};
use crate::models::FarmerActiveGame;
use crate::ui::i18n::{t, tf};
use crate::ui::views::{SettingsTab, ViewCtx};
use crate::ui::widgets::{button, progress_ring, ButtonVariant};

/// Local UI state for the card farmer view (all status lives in the snapshot).
#[derive(Default)]
pub struct CardFarmerStateUi;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Format the time until the next farmer check as `mm:ss`, or `None` when no
/// check is scheduled.
pub fn format_next_check(now_ms: i64, next_ms: Option<i64>) -> Option<String> {
    let next = next_ms?;
    let diff = next.saturating_sub(now_ms);
    if diff <= 0 {
        return Some("00:00".to_string());
    }
    let total_sec = (diff as u64).div_ceil(1000);
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    Some(format!("{mins:02}:{secs:02}"))
}

/// Remaining card-drop fraction for an active game in `[0, 1]`. A game with
/// no initial drops counts as complete (`1.0`).
pub fn drops_progress(active: &FarmerActiveGame) -> f32 {
    if active.initial_drops <= 0 {
        return 1.0;
    }
    (active.drops_remaining as f32 / active.initial_drops as f32).clamp(0.0, 1.0)
}

fn render_metric(ui: &mut egui::Ui, label: &str, value: &str) {
    let visuals = ui.visuals().clone();
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(
            1.0,
            visuals.widgets.inactive.bg_stroke.color,
        ))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10));
    ui.allocate_ui_with_layout(
        Vec2::new(168.0, 58.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            frame.show(ui, |ui| {
                ui.set_width(148.0);
                ui.label(
                    RichText::new(label)
                        .small()
                        .color(visuals.weak_text_color()),
                );
                ui.label(RichText::new(value).monospace().strong());
            });
        },
    );
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, _state: &mut CardFarmerStateUi) {
    let lang = ctx.lang;
    let farmer = ctx.state.card_farmer.clone();
    let scanning = ctx.state.farmer_scanning;
    let has_cookies = ctx.state.community_cookies_set && farmer.has_community_cookies;
    let core: &CoreHandle = ctx.core;
    let is_running = farmer.is_running;

    if is_running {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }

    egui::ScrollArea::vertical()
        .id_salt("card-farmer-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let visuals = ui.visuals().clone();

            // Header & controls.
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
                        ui.heading(t(lang, "runners.cardFarmer.title"));
                        ui.label(
                            RichText::new(t(lang, "runners.cardFarmer.subtitle"))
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
                                visuals.selection.bg_fill
                            } else {
                                visuals.weak_text_color()
                            },
                        ));
                    });

                    if is_running {
                        if button(
                            ui,
                            &t(lang, "runners.cardFarmer.stopButton"),
                            ButtonVariant::DangerSoft,
                            !scanning,
                        )
                        .clicked()
                        {
                            core.send(Command::StopFarmer);
                        }
                    } else if button(
                        ui,
                        &t(lang, "runners.cardFarmer.startButton"),
                        ButtonVariant::Primary,
                        has_cookies && !scanning,
                    )
                    .clicked()
                    {
                        core.send(Command::StartFarmer);
                    }

                    let scan_label = if scanning {
                        t(lang, "common.processing")
                    } else {
                        t(lang, "common.refresh")
                    };
                    if button(ui, &scan_label, ButtonVariant::Secondary, !scanning).clicked() {
                        core.send(Command::FarmerScan);
                    }
                });
            });

            // Cookie warning card.
            if !has_cookies {
                let warn = visuals.warn_fg_color;
                let warn_frame = egui::Frame::new()
                    .fill(egui::Color32::from_rgba_unmultiplied(
                        warn.r(),
                        warn.g(),
                        warn.b(),
                        22,
                    ))
                    .stroke(egui::Stroke::new(1.0, warn))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(14));
                warn_frame.show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(t(lang, "runners.cardFarmer.cookieWarningTitle"))
                                    .strong()
                                    .color(warn),
                            );
                            ui.label(
                                RichText::new(t(lang, "runners.cardFarmer.cookieWarningDesc"))
                                    .small()
                                    .color(visuals.weak_text_color()),
                            );
                        });
                        if button(
                            ui,
                            &t(lang, "runners.cardFarmer.configureCookies"),
                            ButtonVariant::Primary,
                            true,
                        )
                        .clicked()
                        {
                            *ctx.open_settings = Some(SettingsTab::SteamApi);
                        }
                    });
                });
            }

            // Telemetry metric tiles.
            let next_check = if is_running {
                format_next_check(now_ms(), farmer.next_check_at_ms)
                    .unwrap_or_else(|| "—".to_string())
            } else {
                "—".to_string()
            };
            let metrics = [
                (
                    t(lang, "runners.cardFarmer.metrics.activeGames"),
                    farmer.active_games.len().to_string(),
                ),
                (
                    t(lang, "runners.cardFarmer.metrics.queuedGames"),
                    farmer.queued_games.len().to_string(),
                ),
                (
                    t(lang, "runners.cardFarmer.metrics.completedGames"),
                    farmer.completed_games.len().to_string(),
                ),
                (
                    t(lang, "runners.cardFarmer.metrics.droppedSession"),
                    farmer.cards_dropped_this_session.to_string(),
                ),
                (t(lang, "runners.cardFarmer.metrics.nextCheck"), next_check),
            ];
            ui.horizontal_wrapped(|ui| {
                for (label, value) in &metrics {
                    render_metric(ui, label, value);
                }
            });

            // Active / queued / completed lists.
            if farmer.active_games.is_empty()
                && farmer.queued_games.is_empty()
                && farmer.completed_games.is_empty()
            {
                let empty_frame = egui::Frame::new()
                    .fill(visuals.widgets.inactive.weak_bg_fill)
                    .stroke(egui::Stroke::new(
                        1.0,
                        visuals.widgets.inactive.bg_stroke.color,
                    ))
                    .corner_radius(egui::CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(18));
                empty_frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(t(lang, "runners.cardFarmer.emptyQueue"))
                                .small()
                                .color(visuals.weak_text_color()),
                        );
                    });
                });
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("card-farmer-lists")
                    .max_height(420.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for active in &farmer.active_games {
                            let frame = egui::Frame::new()
                                .fill(visuals.widgets.inactive.weak_bg_fill)
                                .stroke(egui::Stroke::new(1.0, visuals.selection.bg_fill))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(10));
                            frame.show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&active.name).strong());
                                        ui.label(
                                            RichText::new(tf(
                                                lang,
                                                "runners.cardFarmer.dropsLeft",
                                                &[
                                                    (
                                                        "remaining",
                                                        &active.drops_remaining.to_string(),
                                                    ),
                                                    ("initial", &active.initial_drops.to_string()),
                                                ],
                                            ))
                                            .small()
                                            .monospace()
                                            .color(visuals.selection.bg_fill),
                                        );
                                    });
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            progress_ring(ui, drops_progress(active), 38.0, "");
                                        },
                                    );
                                });
                            });
                        }

                        for queued in &farmer.queued_games {
                            let frame = egui::Frame::new()
                                .fill(visuals.widgets.inactive.weak_bg_fill)
                                .stroke(egui::Stroke::new(
                                    1.0,
                                    visuals.widgets.inactive.bg_stroke.color,
                                ))
                                .corner_radius(egui::CornerRadius::same(10))
                                .inner_margin(egui::Margin::same(10));
                            frame.show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&queued.name).strong());
                                        ui.label(
                                            RichText::new(format!(
                                                "{} • {:.1}h",
                                                tf(
                                                    lang,
                                                    "games.cardsRemaining",
                                                    &[(
                                                        "count",
                                                        &queued.drops_remaining.to_string(),
                                                    )],
                                                ),
                                                queued.playtime_hours
                                            ))
                                            .small()
                                            .monospace()
                                            .color(visuals.weak_text_color()),
                                        );
                                    });
                                });
                            });
                        }

                        if !farmer.completed_games.is_empty() {
                            ui.label(
                                RichText::new(t(lang, "runners.cardFarmer.metrics.completedGames"))
                                    .strong(),
                            );
                            for completed in &farmer.completed_games {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&completed.name).small());
                                    ui.label(
                                        RichText::new(format!("#{}", completed.app_id))
                                            .small()
                                            .monospace()
                                            .color(visuals.weak_text_color()),
                                    );
                                });
                            }
                        }
                    });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::models::{CardFarmerState, FarmerQueuedGame, QueuedGameRef};
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;
    use std::time::Duration;

    fn active(remaining: i32, initial: i32) -> FarmerActiveGame {
        FarmerActiveGame {
            app_id: 10,
            name: "Active Game".to_string(),
            drops_remaining: remaining,
            initial_drops: initial,
            playtime_hours: 12.5,
        }
    }

    #[test]
    fn format_next_check_formats_mm_ss() {
        assert_eq!(format_next_check(0, None), None);
        assert_eq!(
            format_next_check(10_000, Some(10_000)),
            Some("00:00".into())
        );
        assert_eq!(format_next_check(10_000, Some(9_000)), Some("00:00".into()));
        assert_eq!(
            format_next_check(10_000, Some(10_001)),
            Some("00:01".into())
        );
        assert_eq!(
            format_next_check(10_000, Some(75_000)),
            Some("01:05".into())
        );
        assert_eq!(format_next_check(0, Some(3_661_000)), Some("61:01".into()));
    }

    #[test]
    fn drops_progress_clamps_and_handles_zero_initial() {
        assert!((drops_progress(&active(3, 5)) - 0.6).abs() < 1e-6);
        assert_eq!(drops_progress(&active(0, 5)), 0.0);
        assert_eq!(drops_progress(&active(-1, 5)), 0.0);
        assert_eq!(drops_progress(&active(10, 5)), 1.0);
        assert_eq!(drops_progress(&active(0, 0)), 1.0);
        assert_eq!(drops_progress(&active(5, -2)), 1.0);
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
    fn show_renders_empty_and_populated_farmer_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::CardFarming;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = CardFarmerStateUi;

        // Default empty snapshot (cookie warning + empty queue).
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

        // Populated running farmer with cookies configured.
        let populated = AppState {
            community_cookies_set: true,
            card_farmer: CardFarmerState {
                is_running: true,
                has_community_cookies: true,
                active_games: vec![active(2, 4)],
                queued_games: vec![FarmerQueuedGame {
                    app_id: 20,
                    name: "Queued Game".to_string(),
                    drops_remaining: 1,
                    playtime_hours: 3.5,
                }],
                completed_games: vec![QueuedGameRef {
                    app_id: 30,
                    name: "Done Game".to_string(),
                }],
                cards_dropped_this_session: 3,
                next_check_at_ms: Some(now_ms() + 65_000),
                ..CardFarmerState::default()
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
