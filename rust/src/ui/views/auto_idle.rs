//! Startup auto-idle list manager view.

use eframe::egui::{self, RichText};

use crate::app::{Command, CoreHandle};
use crate::models::GameItem;
use crate::services::search::filter_games;
use crate::ui::i18n::{t, tf};
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{button, search_input, toggle_switch, ButtonVariant};

/// Local UI state for the auto-idle view.
#[derive(Default)]
pub struct AutoIdleState {
    pub query: String,
}

/// Toggle `app_id` in the auto-idle list, preserving order. Existing entries
/// are removed; missing ones are appended.
pub fn toggle_auto_idle(app_ids: &[i32], app_id: i32) -> Vec<i32> {
    if app_ids.contains(&app_id) {
        app_ids.iter().copied().filter(|id| *id != app_id).collect()
    } else {
        let mut next = app_ids.to_vec();
        next.push(app_id);
        next
    }
}

/// All library app ids in order, deduplicated.
pub fn select_all_ids(games: &[GameItem]) -> Vec<i32> {
    let mut ids = Vec::new();
    for game in games {
        if !ids.contains(&game.app_id) {
            ids.push(game.app_id);
        }
    }
    ids
}

/// Filter library games using the shared fuzzy search, preserving its order.
pub fn filtered_games(games: &[GameItem], query: &str) -> Vec<GameItem> {
    filtered_game_refs(games, query)
        .into_iter()
        .cloned()
        .collect()
}

/// Borrowed search used by the render path; avoids cloning every `GameItem`.
fn filtered_game_refs<'a>(games: &'a [GameItem], query: &str) -> Vec<&'a GameItem> {
    filter_games(query, games)
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut AutoIdleState) {
    let lang = ctx.lang;
    let snapshot = ctx.state;
    let games = snapshot.games.as_slice();
    let idling = &snapshot.idling;
    let auto_ids = idling.auto_idle_app_ids.as_slice();
    let auto_enabled = idling.auto_idle_enabled;
    let core: &CoreHandle = ctx.core;

    egui::ScrollArea::vertical()
        .id_salt("auto-idle-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let visuals = ui.visuals().clone();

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
                        ui.horizontal_wrapped(|ui| {
                            ui.heading(t(lang, "runners.autoIdle.title"));
                            ui.label(
                                RichText::new(tf(
                                    lang,
                                    "runners.autoIdle.selectedCount",
                                    &[("count", &auto_ids.len().to_string())],
                                ))
                                .small()
                                .monospace()
                                .strong(),
                            );
                        });
                        ui.label(
                            RichText::new(t(lang, "runners.autoIdle.subtitle"))
                                .small()
                                .color(visuals.weak_text_color()),
                        );
                    });

                    if !games.is_empty() && auto_ids.len() < games.len() {
                        let label = tf(
                            lang,
                            "runners.autoIdle.selectAll",
                            &[("count", &games.len().to_string())],
                        );
                        if button(ui, &label, ButtonVariant::Secondary, true).clicked() {
                            core.send(Command::SetAutoIdle {
                                app_ids: select_all_ids(games),
                                enabled: true,
                            });
                        }
                    }
                    if !auto_ids.is_empty() {
                        if button(
                            ui,
                            &t(lang, "runners.autoIdle.idleAllNow"),
                            ButtonVariant::Primary,
                            true,
                        )
                        .clicked()
                        {
                            core.send(Command::IdleSet {
                                app_ids: auto_ids.to_vec(),
                            });
                        }
                        if button(
                            ui,
                            &t(lang, "runners.autoIdle.clearAll"),
                            ButtonVariant::DangerSoft,
                            true,
                        )
                        .clicked()
                        {
                            core.send(Command::SetAutoIdle {
                                app_ids: Vec::new(),
                                enabled: auto_enabled,
                            });
                        }
                    }
                });

                let toggle_frame = egui::Frame::new()
                    .fill(visuals.widgets.inactive.weak_bg_fill)
                    .stroke(egui::Stroke::new(
                        1.0,
                        visuals.widgets.inactive.bg_stroke.color,
                    ))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(10));
                toggle_frame.show(ui, |ui| {
                    if toggle_switch(
                        ui,
                        auto_enabled,
                        &t(lang, "runners.autoIdle.enableLabel"),
                        None,
                    ) {
                        core.send(Command::SetAutoIdle {
                            app_ids: auto_ids.to_vec(),
                            enabled: !auto_enabled,
                        });
                    }
                });
            });

            if auto_ids.is_empty() {
                let empty_frame = egui::Frame::new()
                    .fill(visuals.widgets.inactive.weak_bg_fill)
                    .stroke(egui::Stroke::new(
                        1.0,
                        visuals.widgets.inactive.bg_stroke.color,
                    ))
                    .corner_radius(egui::CornerRadius::same(10))
                    .inner_margin(egui::Margin::same(16));
                empty_frame.show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(t(lang, "runners.autoIdle.emptySelected"))
                                .small()
                                .color(visuals.weak_text_color()),
                        );
                    });
                });
            }

            let placeholder = t(lang, "games.searchPlaceholder");
            let _ = search_input(ui, "auto-idle-search", &mut state.query, &placeholder);

            let filtered = filtered_game_refs(games, &state.query);
            if filtered.is_empty() {
                ui.add_space(12.0);
                let key = if state.query.trim().is_empty() {
                    "games.emptyLibraryTitle"
                } else {
                    "games.emptySearchTitle"
                };
                ui.label(RichText::new(t(lang, key)).weak());
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("auto-idle-games-list")
                    .max_height(420.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, 34.0, filtered.len(), |ui, row_range| {
                        for index in row_range {
                            let game = filtered[index];
                            let mut checked = auto_ids.contains(&game.app_id);
                            egui::Frame::new()
                                .fill(visuals.widgets.inactive.weak_bg_fill)
                                .corner_radius(egui::CornerRadius::same(8))
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        if ui
                                            .add(egui::Checkbox::without_text(&mut checked))
                                            .changed()
                                        {
                                            let next = toggle_auto_idle(auto_ids, game.app_id);
                                            core.send(Command::SetAutoIdle {
                                                app_ids: next,
                                                enabled: auto_enabled,
                                            });
                                        }
                                        ui.label(RichText::new(&game.name).strong());
                                        ui.label(
                                            RichText::new(format!("#{}", game.app_id))
                                                .small()
                                                .monospace()
                                                .color(visuals.weak_text_color()),
                                        );
                                    });
                                });
                        }
                    });
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::models::IdlingStatus;
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::widgets::ToastStack;
    use std::sync::Arc;
    use std::time::Duration;

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: 0,
            last_played_unix: 0,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }
    }

    fn sample_games() -> Vec<GameItem> {
        vec![
            game(730, "Counter-Strike 2"),
            game(2358720, "Black Myth: Wukong"),
            game(30, "Đường Đua"),
        ]
    }

    #[test]
    fn toggle_auto_idle_adds_and_removes_preserving_order() {
        let ids = vec![5, 1];
        assert_eq!(toggle_auto_idle(&ids, 2), vec![5, 1, 2]);
        assert_eq!(toggle_auto_idle(&ids, 1), vec![5]);
        assert_eq!(toggle_auto_idle(&ids, 5), vec![1]);
        assert_eq!(toggle_auto_idle(&ids, 9), vec![5, 1, 9]);
        assert!(toggle_auto_idle(&[], 3) == vec![3]);
        assert!(toggle_auto_idle(&[3, 3, 2], 3) == vec![2]);
    }

    #[test]
    fn select_all_ids_dedupes_preserving_order() {
        let games = vec![
            game(3, "Three"),
            game(1, "One"),
            game(3, "Three Duplicate"),
            game(2, "Two"),
        ];
        assert_eq!(select_all_ids(&games), vec![3, 1, 2]);
        assert!(select_all_ids(&[]).is_empty());
    }

    #[test]
    fn filtered_game_refs_borrows_snapshot_and_matches_owned_helper() {
        let games = sample_games();
        for query in ["", "wukong", "duong dua", "730", "zzzzz"] {
            let refs = filtered_game_refs(&games, query);
            let owned = filtered_games(&games, query);
            let ref_ids: Vec<i32> = refs.iter().map(|g| g.app_id).collect();
            let owned_ids: Vec<i32> = owned.iter().map(|g| g.app_id).collect();
            assert_eq!(ref_ids, owned_ids, "query {query:?}");
            for (borrowed, cloned) in refs.iter().zip(owned.iter()) {
                let original = games
                    .iter()
                    .find(|g| g.app_id == borrowed.app_id)
                    .expect("borrowed game comes from snapshot");
                assert!(std::ptr::eq(*borrowed, original));
                assert_eq!(borrowed.app_id, cloned.app_id);
            }
        }
    }

    #[test]
    fn filtered_games_uses_search_ranking_and_preserves_order() {
        let games = sample_games();
        let all = filtered_games(&games, "");
        let ids: Vec<i32> = all.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![730, 2358720, 30]);

        let wukong = filtered_games(&games, "wukong");
        assert_eq!(wukong.len(), 1);
        assert_eq!(wukong[0].app_id, 2358720);

        let duong = filtered_games(&games, "duong dua");
        assert_eq!(duong.len(), 1);
        assert_eq!(duong[0].app_id, 30);

        let by_id = filtered_games(&games, "730");
        assert_eq!(by_id.len(), 1);
        assert_eq!(by_id[0].app_id, 730);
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
    fn show_renders_empty_and_populated_auto_idle_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::AutoIdle;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = AutoIdleState::default();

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
            games: Arc::new(sample_games()),
            idling: IdlingStatus {
                auto_idle_app_ids: vec![730],
                auto_idle_enabled: true,
                ..IdlingStatus::default()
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
