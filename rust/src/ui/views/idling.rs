//! Currently idling view with elapsed timers, batch rotation and stop controls.

use std::borrow::Cow;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::app::Command;
use crate::models::GameItem;
use crate::ui::i18n::{t, tf, Language};
use crate::ui::images::{ArtKind, ImageKey, ImageSource};
use crate::ui::views::library::{format_countdown, grid_columns};
use crate::ui::views::{AppRoute, ViewCtx};
use crate::ui::widgets::{self, button, confirm_modal, game_artwork, ButtonVariant};

/// Local UI state for the idling view.
#[derive(Default)]
pub struct IdlingState {
    pub confirm_stop_all: bool,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Format elapsed time as `hh:mm:ss`. Negative spans clamp to `00:00:00`.
pub fn elapsed_label(start_ms: i64, now_ms: i64) -> String {
    let diff_ms = now_ms.saturating_sub(start_ms).max(0);
    let total_sec = diff_ms / 1000;
    let hours = total_sec / 3600;
    let mins = (total_sec % 3600) / 60;
    let secs = total_sec % 60;
    format!("{hours:02}:{mins:02}:{secs:02}")
}

const CARD_WIDTH: f32 = 185.0;
const GRID_SPACING: f32 = 16.0;

fn card_dimensions(banner: bool) -> (f32, f32) {
    if banner {
        let w = (CARD_WIDTH * 1.5).max(260.0);
        let img_h = (w - 34.0).max(80.0) * 215.0 / 460.0;
        (w, img_h + 122.0)
    } else {
        let w = CARD_WIDTH;
        let img_h = (w - 18.0).max(60.0) * 1.5;
        (w, img_h + 122.0)
    }
}

/// Order active app ids with the current batch first when batch rotation is
/// active. Borrows the input slice when there is nothing to reorder.
fn ordered_active_ids<'a>(
    active_ids: &'a [i32],
    current_batch: &[i32],
    batch_count: i32,
) -> Cow<'a, [i32]> {
    if batch_count > 1 {
        let mut ids = active_ids.to_vec();
        ids.sort_by_key(|app_id| usize::from(!current_batch.contains(app_id)));
        Cow::Owned(ids)
    } else {
        Cow::Borrowed(active_ids)
    }
}

fn active_game(games: &[GameItem], app_id: i32) -> Option<&GameItem> {
    games.iter().find(|game| game.app_id == app_id)
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut IdlingState) {
    let lang = ctx.lang;
    let snapshot = ctx.state;
    let idling = &snapshot.idling;
    let games = snapshot.games.as_slice();
    let banner = snapshot.preferences.card_style == "banner";
    let disable_tooltips = snapshot.preferences.disable_tooltips;
    let now = now_ms();

    let active_ids = idling.active_app_ids.as_slice();
    let current_batch: &[i32] = if idling.current_batch_app_ids.is_empty() {
        active_ids
    } else {
        idling.current_batch_app_ids.as_slice()
    };

    let active_order = ordered_active_ids(active_ids, current_batch, idling.batch_count);

    let earliest_start = active_ids
        .iter()
        .filter_map(|id| idling.started_at_unix_ms.get(id).copied())
        .filter(|v| *v > 0)
        .min();

    if !active_ids.is_empty() {
        // Keep timers and the batch countdown ticking each second.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }

    // Header / telemetry banner.
    egui::Frame::new()
        .fill(ui.visuals().widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(
            1.0,
            ui.visuals().widgets.inactive.bg_stroke.color,
        ))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.heading(t(lang, "nav.idling"));
                        ui.label(
                            RichText::new(active_ids.len().to_string())
                                .monospace()
                                .strong(),
                        );
                        if let Some(start) = earliest_start {
                            ui.label(RichText::new(elapsed_label(start, now)).monospace());
                        }
                    });
                    let desc = if active_ids.is_empty() {
                        t(lang, "games.emptyIdlingDesc")
                    } else {
                        tf(
                            lang,
                            "nav.activeIdlingCount",
                            &[("count", &active_ids.len().to_string())],
                        )
                    };
                    ui.label(RichText::new(desc).weak());
                });

                if !active_ids.is_empty()
                    && button(
                        ui,
                        &t(lang, "nav.stopAllIdling"),
                        ButtonVariant::DangerSoft,
                        true,
                    )
                    .clicked()
                {
                    state.confirm_stop_all = true;
                }
            });
        });

    // Batch rotation strip.
    if idling.batch_count > 1 && !active_ids.is_empty() {
        ui.add_space(8.0);
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .stroke(egui::Stroke::new(
                1.0,
                ui.visuals().widgets.inactive.bg_stroke.color,
            ))
            .corner_radius(egui::CornerRadius::same(8))
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        if idling.batch_index >= 1 && idling.batch_index <= idling.batch_count {
                            tf(
                                lang,
                                "games.batchInfo",
                                &[
                                    ("index", &idling.batch_index.to_string()),
                                    ("total", &idling.batch_count.to_string()),
                                    ("batch", &current_batch.len().to_string()),
                                    ("all", &active_ids.len().to_string()),
                                ],
                            )
                        } else {
                            String::new()
                        },
                    );
                    if let Some(target) = idling.next_rotation_at_unix_ms {
                        let countdown = format_countdown(now, target);
                        ui.label(tf(lang, "games.nextBatchIn", &[("time", &countdown)]));
                    }
                    if button(
                        ui,
                        &t(lang, "games.rotateNow"),
                        ButtonVariant::Secondary,
                        true,
                    )
                    .clicked()
                    {
                        ctx.core.send(Command::IdleRotateNow);
                    }
                });
            });
    }

    ui.add_space(10.0);

    // Empty state or virtualized grid.
    if active_ids.is_empty() {
        let mut idle_all = false;
        let mut go_library = false;
        ui.vertical_centered(|ui| {
            ui.add_space(32.0);
            ui.heading(t(lang, "games.emptyIdlingTitle"));
            ui.label(RichText::new(t(lang, "games.emptyIdlingDesc")).weak());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if !games.is_empty() {
                    let label = tf(
                        lang,
                        "games.idleAll",
                        &[("count", &games.len().to_string())],
                    );
                    if button(ui, &label, ButtonVariant::Primary, true).clicked() {
                        idle_all = true;
                    }
                }
                if button(ui, &t(lang, "nav.games"), ButtonVariant::Secondary, true).clicked() {
                    go_library = true;
                }
            });
        });
        if idle_all {
            ctx.core.send(Command::IdleSet {
                app_ids: games.iter().map(|g| g.app_id).collect(),
            });
        }
        if go_library {
            *ctx.route = AppRoute::Games;
        }
    } else {
        let (card_w, card_h) = card_dimensions(banner);
        let available = ui.available_width().max(card_w);
        let cols = grid_columns(available, card_w, GRID_SPACING).max(1);
        let total_rows = active_order.len().div_ceil(cols);

        egui::ScrollArea::vertical()
            .id_salt("idling-grid-scroll")
            .auto_shrink([false, false])
            .show_rows(ui, card_h, total_rows, |ui, row_range| {
                for row in row_range {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = GRID_SPACING;
                        let start = row * cols;
                        let end = (start + cols).min(active_order.len());
                        for &app_id in &active_order[start..end] {
                            let started_at = idling.started_at_unix_ms.get(&app_id).copied();
                            let in_batch = current_batch.contains(&app_id);
                            let game = active_game(games, app_id);
                            let name = game
                                .map(|g| Cow::Borrowed(g.name.as_str()))
                                .unwrap_or_else(|| Cow::Owned(format!("App {app_id}")));
                            ui.allocate_ui_with_layout(
                                Vec2::new(card_w, card_h),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    render_idle_card(
                                        ui,
                                        ctx,
                                        app_id,
                                        &name,
                                        lang,
                                        banner,
                                        card_w,
                                        card_h,
                                        disable_tooltips,
                                        started_at,
                                        now,
                                        in_batch && idling.batch_count > 1,
                                    );
                                },
                            );
                        }
                    });
                }
            });
    }

    // Stop-all confirmation modal.
    if state.confirm_stop_all {
        let title = t(lang, "nav.stopAllIdling");
        let count_text = tf(
            lang,
            "nav.activeIdlingCount",
            &[("count", &active_ids.len().to_string())],
        );
        let proceed = t(lang, "common.confirm");
        let cancel = t(lang, "common.cancel");
        let egui_ctx = ui.ctx().clone();
        let outcome = confirm_modal(
            &egui_ctx,
            "idling-stop-all-confirm",
            &title,
            |ui| {
                ui.label(count_text);
            },
            &proceed,
            &cancel,
        );
        if let Some(confirmed) = outcome {
            if confirmed {
                ctx.core.send(Command::IdleStopAll);
            }
            state.confirm_stop_all = false;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_idle_card(
    ui: &mut egui::Ui,
    ctx: &mut ViewCtx<'_>,
    app_id: i32,
    name: &str,
    lang: Language,
    banner: bool,
    card_w: f32,
    card_h: f32,
    disable_tooltips: bool,
    started_at_ms: Option<i64>,
    now_ms: i64,
    rotating: bool,
) {
    let visuals = ui.visuals().clone();
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(1.0, visuals.selection.bg_fill))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8));

    frame.show(ui, |ui| {
        let inner_w = (card_w - 34.0).max(60.0);
        ui.set_width(inner_w);
        ui.set_min_height((card_h - 34.0).max(60.0));
        let kind = if banner {
            ArtKind::Header
        } else {
            ArtKind::Cover
        };
        let img_h = if banner {
            inner_w * 215.0 / 460.0
        } else {
            inner_w * 1.5
        };
        game_artwork(
            ui,
            ctx.textures,
            ctx.core,
            ImageKey::Artwork {
                app_id,
                kind: kind.clone(),
            },
            ImageSource::Artwork { app_id, kind },
            Vec2::new(inner_w, img_h),
            name,
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let elapsed = match started_at_ms {
                Some(start) if start > 0 => elapsed_label(start, now_ms),
                _ => "00:00:00".to_string(),
            };
            ui.label(RichText::new(elapsed).monospace().strong());
            if rotating {
                ui.label(RichText::new(t(lang, "games.rotatingBadge")).small());
            }
        });
        ui.label(RichText::new(name).strong());
        ui.label(
            RichText::new(format!("AppID {app_id}"))
                .small()
                .color(visuals.weak_text_color()),
        );
        let stop_label = t(lang, "games.idleStop");
        let stop_conf = button(ui, &stop_label, ButtonVariant::DangerSoft, true);
        let stop_tip = t(lang, "games.idleStop");
        if widgets::tooltip(!disable_tooltips, stop_conf, &stop_tip).clicked() {
            ctx.core.send(Command::IdleToggle { app_id });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;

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

    fn shutdown_core(mut core: CoreHandle) {
        core.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn elapsed_label_formats_hours_and_clamps_negative() {
        assert_eq!(elapsed_label(0, 0), "00:00:00");
        assert_eq!(elapsed_label(1_000, 0), "00:00:00");
        assert_eq!(elapsed_label(0, 3_661_000), "01:01:01");
        assert_eq!(elapsed_label(1_000, 1_000 + 59_999), "00:00:59");
        assert_eq!(elapsed_label(0, 36_000_000), "10:00:00");
        assert_eq!(elapsed_label(0, 360_000_000), "100:00:00");
    }

    #[test]
    fn ordered_active_ids_puts_current_batch_first_and_borrows_when_no_rotation() {
        let active = [730, 999, 570];
        let borrowed = ordered_active_ids(&active, &[570], 1);
        assert!(matches!(borrowed, Cow::Borrowed(_)));
        assert_eq!(&*borrowed, &active[..]);
        let ordered = ordered_active_ids(&active, &[570, 999], 2);
        match ordered {
            Cow::Owned(ids) => assert_eq!(ids, vec![999, 570, 730]),
            Cow::Borrowed(_) => panic!("rotation should reorder into owned ids"),
        }
    }

    #[test]
    fn show_renders_empty_and_active_idling_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = AppRoute::Idling;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = IdlingState::default();

        // Empty state.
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

        // Active idling with rotation batch, including a game missing from the
        // library list (fallback name "App {id}").
        let started_at =
            std::collections::HashMap::from([(730, now_ms() - 65_000), (999, now_ms() - 5_000)]);
        let mut active = AppState {
            games: Arc::new(vec![GameItem {
                app_id: 730,
                name: "Counter-Strike 2".into(),
                playtime_minutes: 10,
                last_played_unix: 1,
                achievements_unlocked: None,
                achievements_total: None,
                card_drops_remaining: None,
                cover_url: None,
                header_url: None,
                hero_url: None,
            }]),
            idling: crate::models::IdlingStatus {
                active_app_ids: vec![730, 999],
                current_batch_app_ids: vec![730],
                batch_index: 1,
                batch_count: 2,
                next_rotation_at_unix_ms: Some(now_ms() + 30_000),
                started_at_unix_ms: started_at,
                ..crate::models::IdlingStatus::default()
            },
            ..AppState::default()
        };
        for style in ["cover", "banner"] {
            active.preferences.card_style = style.to_string();
            let mut view = ViewCtx {
                core: &core,
                state: &active,
                lang: Language::Vi,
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

        // Confirm modal open renders without panicking; dismiss via Escape.
        state.confirm_stop_all = true;
        {
            let mut view = ViewCtx {
                core: &core,
                state: &active,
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
            output.drop_without_applying_deltas();
        }
        shutdown_core(core);
    }
}
