//! Global search command palette (Ctrl+K): games and loaded SAM achievements.

use std::cell::Cell;

use eframe::egui::{self, Align, CornerRadius, Layout, RichText, Sense, Stroke, StrokeKind, Vec2};

use crate::app::Command;
use crate::models::{GameItem, GameSamData};
use crate::services::search::{filter_achievements, filter_games, normalize_vietnamese};
use crate::ui::i18n::t;
use crate::ui::images::{ArtKind, ImageKey, ImageSource};
use crate::ui::views::{SamTarget, ViewCtx};
use crate::ui::widgets::{self, button, game_artwork, search_input, ButtonVariant};

/// Maximum number of results rendered in the command palette.
pub const MAX_SEARCH_RESULTS: usize = 24;

/// Local UI state for the global search modal.
#[derive(Default)]
pub struct GlobalSearchState {
    pub query: String,
    pub focus_requested: bool,
}

/// One row of the global search result list.
#[derive(Debug, Clone, PartialEq)]
pub enum SearchResult {
    Game(GameItem),
    Achievement {
        app_id: i32,
        game_name: String,
        id: String,
        name: String,
        achieved: bool,
    },
}

/// Build the ordered result list for `query`.
///
/// Games are ranked by `filter_games` and come first; when the query is
/// non-empty and a SAM snapshot is loaded, matching achievements follow.
/// The combined result list is capped at `max`.
pub fn build_search_results(
    games: &[GameItem],
    sam: Option<&GameSamData>,
    query: &str,
    max: usize,
) -> Vec<SearchResult> {
    if max == 0 {
        return Vec::new();
    }

    let mut results = Vec::new();
    for game in filter_games(query, games) {
        if results.len() >= max {
            return results;
        }
        results.push(SearchResult::Game(game.clone()));
    }

    if normalize_vietnamese(query).is_empty() || results.len() >= max {
        return results;
    }

    if let Some(sam) = sam {
        for achievement in filter_achievements(query, &sam.achievements) {
            if results.len() >= max {
                break;
            }
            results.push(SearchResult::Achievement {
                app_id: sam.app_id,
                game_name: sam.game_name.clone(),
                id: achievement.id.clone(),
                name: achievement.name.clone(),
                achieved: achievement.achieved,
            });
        }
    }

    results
}

fn open_sam(view: &mut ViewCtx<'_>, app_id: i32, name: String, close_requested: &Cell<bool>) {
    view.core.send(Command::LoadSam { app_id });
    *view.open_sam = Some(SamTarget { app_id, name });
    close_requested.set(true);
}

fn render_game_row(
    ui: &mut egui::Ui,
    view: &mut ViewCtx<'_>,
    game: &GameItem,
    is_idling: bool,
    lang: crate::ui::i18n::Language,
    close_requested: &Cell<bool>,
) {
    let visuals = ui.visuals().clone();
    egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                game_artwork(
                    ui,
                    view.textures,
                    view.core,
                    ImageKey::Artwork {
                        app_id: game.app_id,
                        kind: ArtKind::Header,
                    },
                    ImageSource::Artwork {
                        app_id: game.app_id,
                        kind: ArtKind::Header,
                    },
                    Vec2::new(96.0, 45.0),
                    &game.name,
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(&game.name).strong());
                    ui.label(
                        RichText::new(format!(
                            "AppID {} • {:.1}h",
                            game.app_id,
                            f64::from(game.playtime_minutes) / 60.0
                        ))
                        .small()
                        .monospace()
                        .weak(),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if button(ui, "SAM", ButtonVariant::Primary, true).clicked() {
                        open_sam(view, game.app_id, game.name.clone(), close_requested);
                    }
                    let (idle_label, variant) = if is_idling {
                        (t(lang, "games.idleStop"), ButtonVariant::DangerSoft)
                    } else {
                        (t(lang, "games.idleStart"), ButtonVariant::Secondary)
                    };
                    if button(ui, &idle_label, variant, true).clicked() {
                        view.core.send(Command::IdleToggle {
                            app_id: game.app_id,
                        });
                    }
                });
            });
        });
    ui.add_space(4.0);
}

#[allow(clippy::too_many_arguments)]
fn render_achievement_row(
    ui: &mut egui::Ui,
    view: &mut ViewCtx<'_>,
    app_id: i32,
    game_name: &str,
    id: &str,
    name: &str,
    achieved: bool,
    lang: crate::ui::i18n::Language,
    close_requested: &Cell<bool>,
) {
    let visuals = ui.visuals().clone();
    let inner = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(Stroke::new(1.0, visuals.widgets.inactive.bg_stroke.color))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("★").color(visuals.warn_fg_color));
                ui.vertical(|ui| {
                    ui.label(RichText::new(name).strong());
                    ui.label(
                        RichText::new(format!("{game_name} • {id}"))
                            .small()
                            .monospace()
                            .weak(),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if achieved {
                        ui.label(RichText::new("✓").strong().color(visuals.selection.bg_fill));
                    } else {
                        ui.label(RichText::new(t(lang, "sam.lockedState")).small().weak());
                    }
                });
            });
        });
    let row_id = ui
        .scope_id()
        .with(("global-search-achievement", app_id, id));
    let response = ui
        .interact(inner.response.rect, row_id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_stroke(
            inner.response.rect,
            CornerRadius::same(10),
            Stroke::new(1.0, visuals.selection.bg_fill),
            StrokeKind::Inside,
        );
    }
    if response.clicked() {
        open_sam(view, app_id, game_name.to_string(), close_requested);
    }
    ui.add_space(4.0);
}

/// Global search modal entry point.
pub fn show(ctx: &egui::Context, view: &mut ViewCtx<'_>, state: &mut GlobalSearchState) {
    let lang = view.lang;
    let request_focus = !state.focus_requested;
    state.focus_requested = true;

    let close_requested = Cell::new(false);
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        close_requested.set(true);
    }

    let title = t(lang, "nav.quickSearch");
    widgets::modal(
        ctx,
        "global-search",
        &title,
        || close_requested.set(true),
        |ui| {
            ui.set_min_width(460.0);
            let placeholder = t(lang, "games.searchPlaceholder");
            let response = search_input(ui, "global-search-input", &mut state.query, &placeholder);
            if request_focus {
                response.request_focus();
            }
            ui.add_space(8.0);

            let results = build_search_results(
                &view.state.games,
                view.state.sam.as_ref(),
                &state.query,
                MAX_SEARCH_RESULTS,
            );
            if results.is_empty() {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(t(lang, "games.emptySearchTitle")).strong());
                    ui.label(
                        RichText::new(t(lang, "games.emptySearchDesc"))
                            .small()
                            .weak(),
                    );
                });
            } else {
                let active_ids = view.state.idling.active_app_ids.clone();
                egui::ScrollArea::vertical()
                    .id_salt("global-search-results")
                    .max_height(420.0)
                    .show(ui, |ui| {
                        for result in &results {
                            match result {
                                SearchResult::Game(game) => {
                                    let is_idling = active_ids.contains(&game.app_id);
                                    render_game_row(
                                        ui,
                                        view,
                                        game,
                                        is_idling,
                                        lang,
                                        &close_requested,
                                    );
                                }
                                SearchResult::Achievement {
                                    app_id,
                                    game_name,
                                    id,
                                    name,
                                    achieved,
                                } => {
                                    render_achievement_row(
                                        ui,
                                        view,
                                        *app_id,
                                        game_name,
                                        id,
                                        name,
                                        *achieved,
                                        lang,
                                        &close_requested,
                                    );
                                }
                            }
                        }
                    });
            }
        },
    );

    if close_requested.get() {
        *view.search_open = false;
        state.query.clear();
        state.focus_requested = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::models::{AchievementItem, GameSamData};
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::views::AppRoute;
    use crate::ui::widgets::ToastStack;
    use egui::{Context, Event, Key, Modifiers, Pos2, RawInput, Rect};
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    fn game(app_id: i32, name: &str) -> GameItem {
        GameItem {
            app_id,
            name: name.to_string(),
            playtime_minutes: 90,
            ..GameItem::default()
        }
    }

    fn achievement(id: &str, name: &str, description: &str, achieved: bool) -> AchievementItem {
        AchievementItem {
            id: id.to_string(),
            name: name.to_string(),
            description: description.to_string(),
            achieved,
            ..AchievementItem::default()
        }
    }

    fn sam(app_id: i32, game_name: &str, achievements: Vec<AchievementItem>) -> GameSamData {
        GameSamData {
            app_id,
            game_name: game_name.to_string(),
            achievements,
            ..GameSamData::default()
        }
    }

    #[test]
    fn empty_query_returns_games_in_order_and_caps_max() {
        let games: Vec<GameItem> = (0..30)
            .map(|index| game(index + 1, &format!("Game {index:02}")))
            .collect();
        let sam = sam(
            1,
            "Game 01",
            vec![achievement(
                "ACH_1",
                "Tutorial",
                "Finish the tutorial",
                true,
            )],
        );

        let results = build_search_results(&games, Some(&sam), "", 24);
        assert_eq!(results.len(), 24);
        for (index, result) in results.iter().enumerate() {
            match result {
                SearchResult::Game(item) => assert_eq!(item.app_id, index as i32 + 1),
                other => panic!("expected game result, got {other:?}"),
            }
        }

        let whitespace = build_search_results(&games, Some(&sam), "   ", 30);
        assert_eq!(whitespace.len(), 30);
        assert!(whitespace
            .iter()
            .all(|result| matches!(result, SearchResult::Game(_))));

        assert!(build_search_results(&games, Some(&sam), "", 0).is_empty());
    }

    #[test]
    fn games_precede_achievements_and_total_is_capped() {
        let games = vec![game(10, "Cyberpunk 2077"), game(20, "Cyber Chase")];
        let sam = sam(
            10,
            "Cyberpunk 2077",
            vec![
                achievement("ACH_CYBER_1", "Cyber Runner", "Run in cyberspace", true),
                achievement(
                    "ACH_CYBER_2",
                    "Cyber Legend",
                    "Reach maximum cyber level",
                    false,
                ),
            ],
        );

        let capped = build_search_results(&games, Some(&sam), "cyber", 3);
        assert_eq!(capped.len(), 3);
        assert!(matches!(&capped[0], SearchResult::Game(item) if item.app_id == 20));
        assert!(matches!(&capped[1], SearchResult::Game(item) if item.app_id == 10));
        match &capped[2] {
            SearchResult::Achievement {
                app_id,
                game_name,
                id,
                name,
                achieved,
            } => {
                assert_eq!(*app_id, 10);
                assert_eq!(game_name, "Cyberpunk 2077");
                assert_eq!(id, "ACH_CYBER_1");
                assert_eq!(name, "Cyber Runner");
                assert!(*achieved);
            }
            other => panic!("expected achievement, got {other:?}"),
        }

        let games_only = build_search_results(&games, Some(&sam), "cyber", 2);
        assert_eq!(games_only.len(), 2);
        assert!(games_only
            .iter()
            .all(|result| matches!(result, SearchResult::Game(_))));

        let one = build_search_results(&games, Some(&sam), "cyber", 1);
        assert_eq!(one.len(), 1);
        assert!(matches!(&one[0], SearchResult::Game(item) if item.app_id == 20));
    }

    #[test]
    fn matches_vietnamese_acronym_typo_and_app_id() {
        let games = vec![
            game(730, "Counter-Strike 2"),
            game(10, "Cyberpunk 2077"),
            game(20, "Grand Theft Auto V"),
            game(30, "Đường Đua"),
            game(40, "Sơn Mài"),
        ];

        let without_diacritics = build_search_results(&games, None, "duong", 24);
        assert!(matches!(
            without_diacritics.first(),
            Some(SearchResult::Game(item)) if item.app_id == 30
        ));

        let acronym = build_search_results(&games, None, "gta", 24);
        assert!(matches!(
            acronym.first(),
            Some(SearchResult::Game(item)) if item.app_id == 20
        ));

        let typo = build_search_results(&games, None, "cybeprunk", 24);
        assert!(matches!(
            typo.first(),
            Some(SearchResult::Game(item)) if item.app_id == 10
        ));

        let app_id = build_search_results(&games, None, "730", 24);
        assert!(matches!(
            app_id.first(),
            Some(SearchResult::Game(item)) if item.app_id == 730
        ));
    }

    #[test]
    fn achievements_require_nonempty_query_and_sam() {
        let games = vec![game(10, "Cyberpunk 2077")];
        let sam = sam(
            10,
            "Cyberpunk 2077",
            vec![
                achievement("ACH_TUT", "First Steps", "Finish the tutorial", true),
                achievement("ACH_LOCKED", "Locked Goal", "Other description", false),
            ],
        );

        assert!(build_search_results(&games, None, "tutorial", 24).is_empty());

        let matches = build_search_results(&games, Some(&sam), "tutorial", 24);
        assert_eq!(matches.len(), 1);
        match &matches[0] {
            SearchResult::Achievement {
                app_id,
                game_name,
                id,
                name,
                achieved,
            } => {
                assert_eq!(*app_id, 10);
                assert_eq!(game_name, "Cyberpunk 2077");
                assert_eq!(id, "ACH_TUT");
                assert_eq!(name, "First Steps");
                assert!(*achieved);
            }
            other => panic!("expected achievement, got {other:?}"),
        }

        let empty = build_search_results(&games, Some(&sam), "", 24);
        assert_eq!(empty.len(), 1);
        assert!(matches!(&empty[0], SearchResult::Game(item) if item.app_id == 10));

        let whitespace = build_search_results(&games, Some(&sam), "   ", 24);
        assert_eq!(whitespace.len(), 1);
        assert!(matches!(&whitespace[0], SearchResult::Game(_)));

        assert!(build_search_results(&games, Some(&sam), "nomatchzzzz", 24).is_empty());
    }

    fn raw_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            ..RawInput::default()
        }
    }

    fn escape_input() -> RawInput {
        RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1024.0, 768.0))),
            events: vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
            ..RawInput::default()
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

    fn render_search(
        egui_ctx: &Context,
        core: &CoreHandle,
        data_dir: &Path,
        snapshot: &AppState,
        state: &mut GlobalSearchState,
        input: RawInput,
    ) -> bool {
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = AppRoute::Games;
        let mut search_open = true;
        let mut quit_requested = false;
        let mut view = ViewCtx {
            core,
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
            data_dir,
        };
        let output = egui_ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |_ui| {
                show(egui_ctx, &mut view, state);
            });
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
        search_open
    }

    #[test]
    fn show_renders_results_and_empty_state_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let snapshot = AppState {
            games: Arc::new(vec![game(10, "Cyberpunk 2077"), game(20, "Cyber Chase")]),
            idling: crate::models::IdlingStatus {
                active_app_ids: vec![10],
                ..crate::models::IdlingStatus::default()
            },
            sam: Some(sam(
                10,
                "Cyberpunk 2077",
                vec![achievement(
                    "ACH_TUT",
                    "First Steps",
                    "Finish the tutorial",
                    true,
                )],
            )),
            ..AppState::default()
        };
        let mut state = GlobalSearchState::default();
        assert!(state.query.is_empty());
        assert!(!state.focus_requested);

        state.query = "cyber".to_string();
        let open = render_search(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            raw_input(),
        );
        assert!(open);
        assert_eq!(state.query, "cyber");
        assert!(state.focus_requested);

        state.query = "tutorial".to_string();
        let open = render_search(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            raw_input(),
        );
        assert!(open);

        state.query = "zzzz-no-match".to_string();
        let open = render_search(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            raw_input(),
        );
        assert!(open);
        shutdown_core(core);
    }

    #[test]
    fn show_closes_on_escape_and_clears_query() {
        let (dir, core) = spawn_core();
        let egui_ctx = Context::default();
        let snapshot = AppState {
            games: Arc::new(vec![game(10, "Cyberpunk 2077")]),
            ..AppState::default()
        };
        let mut state = GlobalSearchState {
            query: "cyber".to_string(),
            focus_requested: false,
        };
        let open = render_search(
            &egui_ctx,
            &core,
            dir.path(),
            &snapshot,
            &mut state,
            escape_input(),
        );
        assert!(!open);
        assert!(state.query.is_empty());
        assert!(!state.focus_requested);
        shutdown_core(core);
    }
}
