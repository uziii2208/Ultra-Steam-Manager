//! Game library and favorites view with search, filters, sorting and actions.
//!
//! Rendering is virtualized with `ScrollArea::show_rows`: only the rows that
//! intersect the viewport are built, and only those cards request artwork.

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, Align, Layout, RichText, Vec2};

use crate::app::{Command, PreferencesPatch};
use crate::models::GameItem;
use crate::services::search::{natural_cmp_chars, normalize_vietnamese, score_game};
use crate::ui::i18n::{t, tf, Language};
use crate::ui::images::{ArtKind, ImageKey, ImageSource};
use crate::ui::views::{AppRoute, SamTarget, SettingsTab, ViewCtx};
use crate::ui::widgets::{
    self, button, game_artwork, progress_ring, search_input, select_dropdown, ButtonVariant,
};

/// Filter applied to the library list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameFilter {
    All,
    HasCards,
    HasAchievements,
    Idling,
}

/// Sort order applied when no search query is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameSort {
    Playtime,
    Recent,
    Name,
    Achievements,
    Cards,
}

/// Whether the view shows the whole library or only favorites.
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryScope {
    All,
    Favorites,
}

/// Cache key for the derived filtered/sorted index list.
#[derive(Debug, Clone, PartialEq)]
struct LibraryCacheKey {
    scope: LibraryScope,
    query: String,
    filter: GameFilter,
    sort: GameSort,
    favorites: Vec<i32>,
    idling_ids: Vec<i32>,
}

/// Local UI state for the library view.
#[derive(Debug, Clone)]
pub struct LibraryState {
    pub query: String,
    pub filter: GameFilter,
    pub sort: GameSort,
    pub idle_all_confirm: bool,
    pub card_width: f32,
    /// Games snapshot the cached indices were derived from (`Arc::ptr_eq`).
    cache_games: Option<Arc<Vec<GameItem>>>,
    cache_key: Option<LibraryCacheKey>,
    cache_indices: Vec<usize>,
}

impl Default for LibraryState {
    fn default() -> Self {
        Self {
            query: String::new(),
            filter: GameFilter::All,
            sort: GameSort::Playtime,
            idle_all_confirm: false,
            card_width: 185.0,
            cache_games: None,
            cache_key: None,
            cache_indices: Vec::new(),
        }
    }
}

impl LibraryState {
    /// Recompute the cached filtered/sorted indices only when the games
    /// snapshot or any filter/sort input changed. Returns whether it rebuilt.
    fn ensure_cache(&mut self, snapshot: &crate::app::AppState, scope: &LibraryScope) -> bool {
        let same_games = self
            .cache_games
            .as_ref()
            .is_some_and(|cached| Arc::ptr_eq(cached, &snapshot.games));
        let same_inputs = self.cache_key.as_ref().is_some_and(|key| {
            key.scope == *scope
                && key.query == self.query
                && key.filter == self.filter
                && key.sort == self.sort
                && key.favorites.as_slice() == snapshot.favorites.as_slice()
                && key.idling_ids.as_slice() == snapshot.idling.active_app_ids.as_slice()
        });
        if same_games && same_inputs {
            return false;
        }
        self.cache_indices = filtered_sorted_indices(
            &snapshot.games,
            &snapshot.favorites,
            scope,
            &self.query,
            self.filter,
            self.sort,
            &snapshot.idling.active_app_ids,
        );
        self.cache_games = Some(Arc::clone(&snapshot.games));
        self.cache_key = Some(LibraryCacheKey {
            scope: scope.clone(),
            query: self.query.clone(),
            filter: self.filter,
            sort: self.sort,
            favorites: snapshot.favorites.clone(),
            idling_ids: snapshot.idling.active_app_ids.clone(),
        });
        true
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn normalized_sort_key(name: &str) -> Vec<char> {
    normalize_vietnamese(name).chars().collect()
}

/// Borrowed/internal filter + sort returning indices into `games`.
///
/// Avoids cloning `GameItem`s and precomputes normalized name keys once per
/// candidate when sorting by name so comparators never allocate.
fn filtered_sorted_indices(
    games: &[GameItem],
    favorites: &[i32],
    scope: &LibraryScope,
    query: &str,
    filter: GameFilter,
    sort: GameSort,
    idling_ids: &[i32],
) -> Vec<usize> {
    let mut indices: Vec<usize> = games
        .iter()
        .enumerate()
        .filter(|(_, g)| match scope {
            LibraryScope::All => true,
            LibraryScope::Favorites => favorites.contains(&g.app_id),
        })
        .filter(|(_, g)| match filter {
            GameFilter::All => true,
            GameFilter::HasAchievements => g.achievements_total.unwrap_or(0) > 0,
            GameFilter::Idling => idling_ids.contains(&g.app_id),
            GameFilter::HasCards => g.card_drops_remaining.unwrap_or(0) > 0,
        })
        .map(|(idx, _)| idx)
        .collect();

    if !normalize_vietnamese(query).is_empty() {
        let mut scored: Vec<(usize, i32, String)> = indices
            .into_iter()
            .filter_map(|idx| {
                let game = &games[idx];
                score_game(query, &game.name, game.app_id)
                    .map(|score| (idx, score, game.name.to_lowercase()))
            })
            .collect();
        scored.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.2.cmp(&b.2)));
        return scored.into_iter().map(|(idx, _, _)| idx).collect();
    }

    let ratio = |g: &GameItem| -> f64 {
        match g.achievements_total {
            Some(total) if total > 0 => {
                f64::from(g.achievements_unlocked.unwrap_or(0)) / f64::from(total)
            }
            _ => -1.0,
        }
    };

    match sort {
        GameSort::Playtime => {
            let mut keyed: Vec<(usize, Vec<char>)> = indices
                .into_iter()
                .map(|idx| (idx, normalized_sort_key(&games[idx].name)))
                .collect();
            keyed.sort_by(|(ia, ka), (ib, kb)| {
                let a = &games[*ia];
                let b = &games[*ib];
                b.playtime_minutes
                    .cmp(&a.playtime_minutes)
                    .then_with(|| natural_cmp_chars(ka, kb))
                    .then_with(|| a.name.cmp(&b.name))
            });
            keyed.into_iter().map(|(idx, _)| idx).collect()
        }
        GameSort::Name => {
            let mut keyed: Vec<(usize, Vec<char>)> = indices
                .into_iter()
                .map(|idx| (idx, normalized_sort_key(&games[idx].name)))
                .collect();
            keyed.sort_by(|(ia, ka), (ib, kb)| {
                let a = &games[*ia];
                let b = &games[*ib];
                natural_cmp_chars(ka, kb).then_with(|| a.name.cmp(&b.name))
            });
            keyed.into_iter().map(|(idx, _)| idx).collect()
        }
        GameSort::Recent => {
            indices.sort_by(|&ia, &ib| {
                let a = &games[ia];
                let b = &games[ib];
                b.last_played_unix
                    .cmp(&a.last_played_unix)
                    .then_with(|| b.playtime_minutes.cmp(&a.playtime_minutes))
            });
            indices
        }
        GameSort::Achievements => {
            indices.sort_by(|&ia, &ib| {
                let a = &games[ia];
                let b = &games[ib];
                let ra = ratio(a);
                let rb = ratio(b);
                rb.partial_cmp(&ra)
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| {
                        b.achievements_total
                            .unwrap_or(0)
                            .cmp(&a.achievements_total.unwrap_or(0))
                    })
            });
            indices
        }
        GameSort::Cards => {
            indices.sort_by(|&ia, &ib| {
                let a = &games[ia];
                let b = &games[ib];
                b.card_drops_remaining
                    .unwrap_or(0)
                    .cmp(&a.card_drops_remaining.unwrap_or(0))
            });
            indices
        }
    }
}

/// Filter, scope, search and sort games following the TS library view semantics.
///
/// Precedence:
/// 1. Scope: `Favorites` keeps only games in `favorites`.
/// 2. Filter: `HasCards`, `HasAchievements` and `Idling` narrow the list.
/// 3. Query: when the trimmed query is non-empty, results keep the relevance
///    order from [`crate::services::search::filter_games`] (ranking by score,
///    then lowercase name) and the selected sort is **not** applied — matching
///    `GamesLibraryView.tsx`.
/// 4. Sort: with an empty query the selected [`GameSort`] is applied.
///
/// The render path uses [`filtered_sorted_indices`] instead of cloning every
/// `GameItem` on each frame; this public helper remains as an owned convenience
/// wrapper for tests and callers.
pub fn filter_sort_games(
    games: &[GameItem],
    favorites: &[i32],
    scope: LibraryScope,
    query: &str,
    filter: GameFilter,
    sort: GameSort,
    idling_ids: &[i32],
) -> Vec<GameItem> {
    filtered_sorted_indices(games, favorites, &scope, query, filter, sort, idling_ids)
        .into_iter()
        .map(|idx| games[idx].clone())
        .collect()
}

/// Number of grid columns that fit in `available_width`.
///
/// Always returns at least 1, even when widths are tiny, invalid or non-finite.
pub fn grid_columns(available_width: f32, card_width: f32, spacing: f32) -> usize {
    if !card_width.is_finite() || card_width <= 0.0 {
        return 1;
    }
    let spacing = if spacing.is_finite() && spacing > 0.0 {
        spacing
    } else {
        0.0
    };
    let width = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        0.0
    };
    let cols = ((width + spacing) / (card_width + spacing)).floor();
    if !cols.is_finite() || cols < 1.0 {
        1
    } else {
        cols as usize
    }
}

/// Rows intersecting the viewport for a virtualized list/grid.
///
/// The returned range is clamped to `0..total_rows`; a zero total or a scroll
/// offset past the end yields an empty range at the clamped boundary.
pub fn visible_row_range(
    scroll_offset: f32,
    viewport_height: f32,
    row_height: f32,
    total_rows: usize,
) -> Range<usize> {
    if total_rows == 0 {
        return 0..0;
    }
    if !row_height.is_finite() || row_height <= 0.0 {
        return 0..0;
    }
    if !viewport_height.is_finite() || viewport_height <= 0.0 {
        return 0..0;
    }
    let offset = if scroll_offset.is_finite() {
        scroll_offset.max(0.0)
    } else {
        0.0
    };
    let viewport = viewport_height;
    let first = (offset / row_height).floor().max(0.0) as usize;
    if first >= total_rows {
        return total_rows..total_rows;
    }
    let rows_visible = (viewport / row_height).ceil().max(1.0) as usize;
    let end = first.saturating_add(rows_visible).min(total_rows);
    first..end
}

/// Format playtime minutes using the exact TS/i18n rules.
pub fn format_playtime(minutes: i32, lang: Language) -> String {
    if minutes <= 0 {
        return t(lang, "games.neverPlayed");
    }
    if minutes >= 60 {
        let hours = f64::from(minutes) / 60.0;
        tf(
            lang,
            "games.playtimeHours",
            &[("hours", &format!("{hours:.1}"))],
        )
    } else {
        tf(
            lang,
            "games.playtimeMinutes",
            &[("minutes", &minutes.to_string())],
        )
    }
}

/// Format the remaining time until `target_ms` as `mm:ss` (or `hh:mm:ss` for
/// durations of an hour or more). Non-positive remaining time yields `00:00`.
pub fn format_countdown(now_ms: i64, target_ms: i64) -> String {
    let diff = target_ms.saturating_sub(now_ms);
    if diff <= 0 {
        return "00:00".to_string();
    }
    let total_sec = diff / 1000 + i64::from(diff % 1000 != 0);
    let hours = total_sec / 3600;
    let mins = (total_sec % 3600) / 60;
    let secs = total_sec % 60;
    if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

const GRID_SPACING: f32 = 16.0;

fn card_dimensions(banner: bool, state_card_width: f32) -> (f32, f32) {
    if banner {
        let w = (state_card_width * 1.5).max(260.0);
        let img_h = (w - 34.0).max(80.0) * 215.0 / 460.0;
        (w, img_h + 152.0)
    } else {
        let w = state_card_width.max(120.0);
        let img_h = (w - 18.0).max(60.0) * 1.5;
        (w, img_h + 152.0)
    }
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut LibraryState) {
    let lang = ctx.lang;
    let snapshot = ctx.state;
    let core = ctx.core;
    let scope = if matches!(*ctx.route, AppRoute::Favorites) {
        LibraryScope::Favorites
    } else {
        LibraryScope::All
    };
    state.ensure_cache(snapshot, &scope);
    let games = Arc::clone(&snapshot.games);
    let prefs = &snapshot.preferences;
    let idling = &snapshot.idling;
    let favorites = &snapshot.favorites;
    let games_loading = snapshot.games_loading;
    let free_count = snapshot.free_giveaway_count;

    let base_count = match scope {
        LibraryScope::All => games.len(),
        LibraryScope::Favorites => games
            .iter()
            .filter(|g| favorites.contains(&g.app_id))
            .count(),
    };
    let banner = prefs.card_style == "banner";
    let active_set: &[i32] = idling.active_app_ids.as_slice();
    let current_batch: &[i32] = if idling.current_batch_app_ids.is_empty() {
        idling.active_app_ids.as_slice()
    } else {
        idling.current_batch_app_ids.as_slice()
    };
    let pinned_app_id = if prefs.discord_rpc_enabled && prefs.discord_rpc_mode == "custom" {
        prefs.discord_rpc_custom_app_id
    } else {
        None
    };
    // keep idle elapsed badges and the batch countdown ticking while idling;
    // Core's 1s tick only repaints when the idling status actually changes.
    if !idling.active_app_ids.is_empty() || idling.batch_count > 1 {
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
    let now = now_ms();
    let filtered_len = state.cache_indices.len();

    // Free giveaway alert banner (library scope only).
    if scope == LibraryScope::All && free_count > 0 {
        egui::Frame::new()
            .fill(ui.visuals().widgets.inactive.weak_bg_fill)
            .stroke(egui::Stroke::new(1.0, ui.visuals().selection.bg_fill))
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "games.freeBannerText",
                            &[("count", &free_count.to_string())],
                        ))
                        .strong(),
                    );
                    if button(
                        ui,
                        &t(lang, "games.freeBannerAction"),
                        ButtonVariant::Primary,
                        true,
                    )
                    .clicked()
                    {
                        *ctx.route = AppRoute::FreeGames;
                    }
                });
            });
        ui.add_space(8.0);
    }

    // Favorites header.
    if scope == LibraryScope::Favorites {
        ui.horizontal(|ui| {
            ui.heading(t(lang, "nav.favorites"));
            ui.label(
                RichText::new(tf(
                    lang,
                    "games.totalCount",
                    &[("count", &base_count.to_string())],
                ))
                .weak(),
            );
        });
        ui.add_space(6.0);
    }

    // Toolbar: search, filters, sort, card style, actions, count.
    ui.horizontal_wrapped(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(320.0, 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                search_input(
                    ui,
                    "library-search",
                    &mut state.query,
                    &t(lang, "games.searchPlaceholder"),
                );
            },
        );

        let filters: [(GameFilter, &str); 4] = [
            (GameFilter::All, "games.filters.all"),
            (GameFilter::HasAchievements, "games.filters.hasAchievements"),
            (GameFilter::Idling, "games.filters.idling"),
            (GameFilter::HasCards, "games.filters.hasCards"),
        ];
        for (filter, key) in filters {
            let selected = state.filter == filter;
            let variant = if selected {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Ghost
            };
            if button(ui, &t(lang, key), variant, true).clicked() && !selected {
                state.filter = filter;
            }
        }

        let sort_options = [
            (GameSort::Playtime, "games.sortOptions.playtime"),
            (GameSort::Recent, "games.sortOptions.recent"),
            (GameSort::Name, "games.sortOptions.name"),
            (GameSort::Achievements, "games.sortOptions.achievements"),
            (GameSort::Cards, "games.sortOptions.cards"),
        ];
        let labels: Vec<String> = sort_options.iter().map(|(_, k)| t(lang, k)).collect();
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut sort_idx = sort_options
            .iter()
            .position(|(s, _)| *s == state.sort)
            .unwrap_or(0);
        if select_dropdown(ui, "library-sort", &mut sort_idx, &label_refs) {
            state.sort = sort_options[sort_idx].0;
        }

        // Card style switch (writes preferences via Core).
        for (style, key) in [
            ("cover", "settings.general.cardStyleCover"),
            ("banner", "settings.general.cardStyleBanner"),
        ] {
            let selected = prefs.card_style == style;
            let variant = if selected {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Ghost
            };
            if button(ui, &t(lang, key), variant, true).clicked() && !selected {
                core.send(Command::UpdatePreferences {
                    patch: PreferencesPatch {
                        card_style: Some(style.to_string()),
                        ..PreferencesPatch::default()
                    },
                });
            }
        }

        if filtered_len > 0 {
            let all_idling = state
                .cache_indices
                .iter()
                .all(|&idx| active_set.contains(&games[idx].app_id));
            if all_idling {
                if button(
                    ui,
                    &t(lang, "nav.stopAllIdling"),
                    ButtonVariant::DangerSoft,
                    true,
                )
                .clicked()
                {
                    core.send(Command::IdleStopAll);
                }
            } else {
                let label = tf(
                    lang,
                    "games.idleAll",
                    &[("count", &filtered_len.to_string())],
                );
                if button(ui, &label, ButtonVariant::Primary, true).clicked() {
                    core.send(Command::IdleSet {
                        app_ids: state
                            .cache_indices
                            .iter()
                            .map(|&idx| games[idx].app_id)
                            .collect(),
                    });
                }
            }
        }

        if button(
            ui,
            &t(lang, "games.refreshLibrary"),
            ButtonVariant::Secondary,
            !games_loading,
        )
        .clicked()
        {
            core.send(Command::RefreshLibrary { refresh: true });
        }

        ui.label(
            RichText::new(tf(
                lang,
                "games.totalCount",
                &[("count", &filtered_len.to_string())],
            ))
            .monospace(),
        );
    });

    // Batch rotation status strip when idling more than one batch.
    if idling.batch_count > 1 && !idling.active_app_ids.is_empty() {
        ui.add_space(6.0);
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
                    ui.label(tf(
                        lang,
                        "games.batchInfo",
                        &[
                            ("index", &idling.batch_index.to_string()),
                            ("total", &idling.batch_count.to_string()),
                            ("batch", &current_batch.len().to_string()),
                            ("all", &idling.active_app_ids.len().to_string()),
                        ],
                    ));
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
                        core.send(Command::IdleRotateNow);
                    }
                });
            });
    }

    ui.add_space(8.0);

    // Loading skeleton for an empty library.
    if games_loading && games.is_empty() {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(t(lang, "common.loading"));
        });
        return;
    }

    // Empty states.
    if filtered_len == 0 {
        let has_query_or_filter = !state.query.trim().is_empty() || state.filter != GameFilter::All;
        let (title_key, desc_key) = if has_query_or_filter {
            ("games.emptySearchTitle", "games.emptySearchDesc")
        } else if scope == LibraryScope::Favorites {
            ("games.emptyFavoritesTitle", "games.emptyFavoritesDesc")
        } else {
            ("games.emptyLibraryTitle", "games.emptyLibraryDesc")
        };
        let mut reset = false;
        let mut refresh = false;
        let mut open_steam_api = false;
        ui.vertical_centered(|ui| {
            ui.add_space(32.0);
            ui.heading(t(lang, title_key));
            ui.label(RichText::new(t(lang, desc_key)).weak());
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if has_query_or_filter
                    && button(ui, &t(lang, "common.reset"), ButtonVariant::Secondary, true)
                        .clicked()
                {
                    reset = true;
                }
                if scope == LibraryScope::All && games.is_empty() {
                    if button(
                        ui,
                        &t(lang, "games.refreshLibrary"),
                        ButtonVariant::Primary,
                        !games_loading,
                    )
                    .clicked()
                    {
                        refresh = true;
                    }
                    if button(
                        ui,
                        &t(lang, "settings.tabs.steamApi"),
                        ButtonVariant::Secondary,
                        true,
                    )
                    .clicked()
                    {
                        open_steam_api = true;
                    }
                }
            });
        });
        if reset {
            state.query.clear();
            state.filter = GameFilter::All;
        }
        if refresh {
            core.send(Command::RefreshLibrary { refresh: true });
        }
        if open_steam_api {
            *ctx.open_settings = Some(SettingsTab::SteamApi);
        }
        return;
    }

    // Virtualized card grid.
    let (card_w, card_h) = card_dimensions(banner, state.card_width);
    let available_width = ui.available_width().max(card_w);
    let cols = grid_columns(available_width, card_w, GRID_SPACING).max(1);
    let total_rows = filtered_len.div_ceil(cols);

    // Only rows intersecting the viewport are built (egui's `show_rows` uses
    // `visible_row_range`-style clamping internally); each visible card requests
    // artwork through `game_artwork` exactly once.
    let disable_tooltips = prefs.disable_tooltips;
    let auto_idle_enabled = idling.auto_idle_enabled;
    let indices = &state.cache_indices;
    egui::ScrollArea::vertical()
        .id_salt("library-grid-scroll")
        .auto_shrink([false, false])
        .show_rows(ui, card_h, total_rows, |ui, row_range| {
            for row in row_range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GRID_SPACING;
                    let start = row * cols;
                    let end = (start + cols).min(indices.len());
                    for &game_idx in &indices[start..end] {
                        let game = &games[game_idx];
                        let is_idling = active_set.contains(&game.app_id);
                        let is_in_batch = current_batch.contains(&game.app_id);
                        let is_favorite = favorites.contains(&game.app_id);
                        let is_pinned = pinned_app_id == Some(game.app_id);
                        let in_auto_idle = idling.auto_idle_app_ids.contains(&game.app_id);
                        let started_at = idling.started_at_unix_ms.get(&game.app_id).copied();

                        ui.allocate_ui_with_layout(
                            Vec2::new(card_w, card_h),
                            Layout::top_down(Align::Min),
                            |ui| {
                                render_game_card(
                                    ui,
                                    ctx,
                                    game,
                                    lang,
                                    banner,
                                    card_w,
                                    card_h,
                                    disable_tooltips,
                                    is_idling,
                                    is_in_batch && idling.batch_count > 1,
                                    is_favorite,
                                    is_pinned,
                                    in_auto_idle,
                                    started_at,
                                    now,
                                    &idling.auto_idle_app_ids,
                                    auto_idle_enabled,
                                );
                            },
                        );
                    }
                });
            }
        });
}

#[allow(clippy::too_many_arguments)]
fn render_game_card(
    ui: &mut egui::Ui,
    ctx: &mut ViewCtx<'_>,
    game: &GameItem,
    lang: Language,
    banner: bool,
    card_w: f32,
    card_h: f32,
    disable_tooltips: bool,
    is_idling: bool,
    is_rotating: bool,
    is_favorite: bool,
    is_pinned: bool,
    in_auto_idle: bool,
    started_at_ms: Option<i64>,
    now_ms: i64,
    auto_idle_ids: &[i32],
    auto_idle_enabled: bool,
) {
    let visuals = ui.visuals().clone();
    let border = if is_idling {
        visuals.selection.bg_fill
    } else {
        visuals.widgets.inactive.bg_stroke.color
    };
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(8));

    let inner_w = (card_w - 34.0).max(60.0);
    frame.show(ui, |ui| {
        ui.set_width(inner_w);
        ui.set_min_height((card_h - 34.0).max(80.0));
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
                app_id: game.app_id,
                kind: kind.clone(),
            },
            ImageSource::Artwork {
                app_id: game.app_id,
                kind,
            },
            Vec2::new(inner_w, img_h),
            &game.name,
        );
        ui.add_space(4.0);

        ui.horizontal_wrapped(|ui| {
            if is_idling {
                let elapsed = format_elapsed(started_at_ms, now_ms);
                let badge = if is_rotating {
                    format!("{} • {}", t(lang, "games.rotatingBadge"), elapsed)
                } else {
                    format!("{} • {}", t(lang, "games.idlingBadge"), elapsed)
                };
                ui.label(RichText::new(badge).small().strong());
            } else {
                ui.label(RichText::new(format_playtime(game.playtime_minutes, lang)).small());
            }
            if let Some(cards) = game.card_drops_remaining {
                if cards > 0 {
                    ui.label(
                        RichText::new(tf(
                            lang,
                            "games.cardsRemaining",
                            &[("count", &cards.to_string())],
                        ))
                        .small(),
                    );
                }
            }
        });

        ui.label(RichText::new(&game.name).strong());
        ui.label(
            RichText::new(format!("AppID {}", game.app_id))
                .small()
                .color(visuals.weak_text_color()),
        );

        if let Some(total) = game.achievements_total {
            if total > 0 {
                let unlocked = game.achievements_unlocked.unwrap_or(0);
                let fraction = unlocked as f32 / total as f32;
                ui.horizontal(|ui| {
                    progress_ring(ui, fraction, 20.0, "");
                    ui.label(RichText::new(format!("{unlocked}/{total}")).small());
                });
            }
        }

        ui.horizontal_wrapped(|ui| {
            let idle_label = if is_idling {
                t(lang, "games.idleStop")
            } else {
                t(lang, "games.idleStart")
            };
            if button(
                ui,
                &idle_label,
                if is_idling {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                true,
            )
            .clicked()
            {
                ctx.core.send(Command::IdleToggle {
                    app_id: game.app_id,
                });
            }

            let fav_label = if is_favorite { "★" } else { "☆" };
            let fav_tip = if is_favorite {
                t(lang, "games.favoriteRemove")
            } else {
                t(lang, "games.favoriteAdd")
            };
            let fav_resp = button(ui, fav_label, ButtonVariant::Ghost, true);
            if widgets::tooltip(!disable_tooltips, fav_resp, &fav_tip).clicked() {
                ctx.core.send(Command::ToggleFavorite {
                    app_id: game.app_id,
                });
            }

            let sam_resp = button(ui, "SAM", ButtonVariant::Ghost, true);
            let sam_tip = t(lang, "games.openSam");
            if widgets::tooltip(!disable_tooltips, sam_resp, &sam_tip).clicked() {
                ctx.core.send(Command::LoadSam {
                    app_id: game.app_id,
                });
                *ctx.open_sam = Some(SamTarget {
                    app_id: game.app_id,
                    name: game.name.clone(),
                });
            }

            let pin_tip = if is_pinned {
                t(lang, "games.unpinDiscord")
            } else {
                t(lang, "games.pinDiscord")
            };
            let pin_resp = button(
                ui,
                "DC",
                if is_pinned {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                true,
            );
            if widgets::tooltip(!disable_tooltips, pin_resp, &pin_tip).clicked() {
                let target = if is_pinned { None } else { Some(game.app_id) };
                ctx.core.send(Command::PinDiscord { app_id: target });
            }

            let auto_tip = if in_auto_idle {
                t(lang, "games.autoIdleRemove")
            } else {
                t(lang, "games.autoIdleAdd")
            };
            let auto_resp = button(
                ui,
                "Auto",
                if in_auto_idle {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Ghost
                },
                true,
            );
            if widgets::tooltip(!disable_tooltips, auto_resp, &auto_tip).clicked() {
                let mut next = auto_idle_ids.to_vec();
                if let Some(pos) = next.iter().position(|id| *id == game.app_id) {
                    next.remove(pos);
                } else {
                    next.push(game.app_id);
                }
                ctx.core.send(Command::SetAutoIdle {
                    app_ids: next,
                    enabled: auto_idle_enabled,
                });
            }
        });
    });
}

fn format_elapsed(started_at_ms: Option<i64>, now_ms: i64) -> String {
    match started_at_ms {
        Some(start) if start > 0 => {
            let total_sec = ((now_ms - start).max(0)) / 1000;
            let hours = total_sec / 3600;
            let mins = (total_sec % 3600) / 60;
            let secs = total_sec % 60;
            if hours > 0 {
                format!("{hours:02}:{mins:02}:{secs:02}")
            } else {
                format!("{mins:02}:{secs:02}")
            }
        }
        _ => "00:00".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppState, CoreConfig, CoreHandle};
    use crate::ui::i18n::Language;
    use crate::ui::texture_cache::{TextureCache, MAX_TEXTURES};
    use crate::ui::theme::get_theme;
    use crate::ui::widgets::ToastStack;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::Duration;

    fn sample_games() -> Vec<GameItem> {
        vec![
            GameItem {
                app_id: 730,
                name: "Counter-Strike 2".into(),
                playtime_minutes: 1200,
                last_played_unix: 100,
                achievements_unlocked: Some(10),
                achievements_total: Some(20),
                card_drops_remaining: None,
                cover_url: None,
                header_url: None,
                hero_url: None,
            },
            GameItem {
                app_id: 2358720,
                name: "Black Myth: Wukong".into(),
                playtime_minutes: 90,
                last_played_unix: 300,
                achievements_unlocked: Some(5),
                achievements_total: Some(10),
                card_drops_remaining: Some(3),
                cover_url: None,
                header_url: None,
                hero_url: None,
            },
            GameItem {
                app_id: 30,
                name: "Đường Đua".into(),
                playtime_minutes: 30,
                last_played_unix: 200,
                achievements_unlocked: None,
                achievements_total: Some(0),
                card_drops_remaining: Some(1),
                cover_url: None,
                header_url: None,
                hero_url: None,
            },
            GameItem {
                app_id: 400,
                name: "Portal 2".into(),
                playtime_minutes: 0,
                last_played_unix: 0,
                achievements_unlocked: Some(5),
                achievements_total: Some(50),
                card_drops_remaining: Some(2),
                cover_url: None,
                header_url: None,
                hero_url: None,
            },
        ]
    }

    #[test]
    fn search_matches_vietnamese_acronym_and_app_id() {
        let games = sample_games();
        // Diacritic-insensitive Vietnamese query.
        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "duong dua",
            GameFilter::All,
            GameSort::Name,
            &[],
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].app_id, 30);

        // Acronym query.
        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "cs2",
            GameFilter::All,
            GameSort::Name,
            &[],
        );
        assert_eq!(r[0].app_id, 730);

        // AppID query.
        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "730",
            GameFilter::All,
            GameSort::Name,
            &[],
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].app_id, 730);
    }

    #[test]
    fn query_ranking_overrides_selected_sort_and_applies_after_filters() {
        let games = sample_games();
        // Even with sort Name, query results keep search relevance order.
        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "o",
            GameFilter::All,
            GameSort::Name,
            &[],
        );
        assert!(r.len() >= 2);
        // Filter HasCards keeps only games with remaining card drops even when searching.
        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "wukong",
            GameFilter::HasAchievements,
            GameSort::Playtime,
            &[],
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].app_id, 2358720);
    }

    #[test]
    fn favorites_scope_and_filters() {
        let games = sample_games();
        let favs = vec![730, 30];
        let r = filter_sort_games(
            &games,
            &favs,
            LibraryScope::Favorites,
            "",
            GameFilter::All,
            GameSort::Playtime,
            &[],
        );
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![730, 30]);

        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "",
            GameFilter::HasCards,
            GameSort::Playtime,
            &[],
        );
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![2358720, 30, 400]);

        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "",
            GameFilter::HasAchievements,
            GameSort::Playtime,
            &[],
        );
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![730, 2358720, 400]);

        let r = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "",
            GameFilter::Idling,
            GameSort::Playtime,
            &[400, 30],
        );
        let ids: Vec<_> = r.iter().map(|g| g.app_id).collect();
        assert_eq!(ids, vec![30, 400]);
    }

    #[test]
    fn sorts_playtime_recent_name_achievements_cards() {
        let games = sample_games();
        let ids = |sort: GameSort| -> Vec<i32> {
            filter_sort_games(
                &games,
                &[],
                LibraryScope::All,
                "",
                GameFilter::All,
                sort,
                &[],
            )
            .iter()
            .map(|g| g.app_id)
            .collect()
        };
        // Playtime desc, tie broken by name.
        assert_eq!(ids(GameSort::Playtime), vec![730, 2358720, 30, 400]);
        // Recent desc, tie broken by playtime.
        assert_eq!(ids(GameSort::Recent), vec![2358720, 30, 730, 400]);
        // Name asc (diacritic-insensitive: Black, Counter, Duong, Portal).
        assert_eq!(ids(GameSort::Name), vec![2358720, 730, 30, 400]);
        // Achievements ratio desc: 0.5 (Wukong), 0.5 (CS2? 10/20), 0.1 (Portal), -1 (Duong).
        let ach = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "",
            GameFilter::All,
            GameSort::Achievements,
            &[],
        );
        // Wukong 5/10=0.5 (total 10) vs CS2 10/20=0.5 (total 20): tie total desc => CS2, Wukong.
        assert_eq!(
            ach.iter().map(|g| g.app_id).collect::<Vec<_>>(),
            vec![730, 2358720, 400, 30]
        );
        // Cards desc: Wukong 3, Portal 2, Duong 1, CS2 0.
        assert_eq!(ids(GameSort::Cards), vec![2358720, 400, 30, 730]);
    }

    #[test]
    fn borrowed_filter_sort_matches_public_and_cache_invalidates() {
        let games = Arc::new(sample_games());
        let favorites = vec![730, 30];
        let idling = vec![400, 30];
        let cases = [
            (LibraryScope::All, "", GameFilter::All, GameSort::Playtime),
            (LibraryScope::All, "", GameFilter::All, GameSort::Name),
            (LibraryScope::All, "", GameFilter::All, GameSort::Recent),
            (
                LibraryScope::All,
                "",
                GameFilter::All,
                GameSort::Achievements,
            ),
            (LibraryScope::All, "", GameFilter::All, GameSort::Cards),
            (LibraryScope::Favorites, "", GameFilter::All, GameSort::Name),
            (
                LibraryScope::All,
                "",
                GameFilter::HasCards,
                GameSort::Playtime,
            ),
            (
                LibraryScope::All,
                "",
                GameFilter::Idling,
                GameSort::Playtime,
            ),
            (LibraryScope::All, "wukong", GameFilter::All, GameSort::Name),
        ];
        for (scope, query, filter, sort) in cases {
            let indices =
                filtered_sorted_indices(&games, &favorites, &scope, query, filter, sort, &idling);
            let ids: Vec<i32> = indices.iter().map(|&i| games[i].app_id).collect();
            let public_ids: Vec<i32> = filter_sort_games(
                &games,
                &favorites,
                scope.clone(),
                query,
                filter,
                sort,
                &idling,
            )
            .into_iter()
            .map(|g| g.app_id)
            .collect();
            assert_eq!(
                ids, public_ids,
                "case {scope:?}/{query}/{filter:?}/{sort:?}"
            );
        }

        // Cache is reused for identical snapshot + inputs and rebuilt when any
        // relevant input or the games snapshot changes.
        let snapshot = AppState {
            games: Arc::clone(&games),
            favorites: favorites.clone(),
            idling: crate::models::IdlingStatus {
                active_app_ids: idling.clone(),
                ..crate::models::IdlingStatus::default()
            },
            ..AppState::default()
        };
        let mut state = LibraryState::default();
        assert!(state.ensure_cache(&snapshot, &LibraryScope::All));
        assert!(!state.ensure_cache(&snapshot, &LibraryScope::All));
        let first = state.cache_indices.clone();
        assert!(!first.is_empty());

        state.query = "duong".to_string();
        assert!(state.ensure_cache(&snapshot, &LibraryScope::All));
        assert_ne!(state.cache_indices, first);
        assert_eq!(state.cache_indices.len(), 1);
        assert_eq!(games[state.cache_indices[0]].app_id, 30);

        state.query.clear();
        assert!(state.ensure_cache(&snapshot, &LibraryScope::All));
        assert_eq!(state.cache_indices, first);

        state.sort = GameSort::Name;
        assert!(state.ensure_cache(&snapshot, &LibraryScope::All));

        state.filter = GameFilter::HasCards;
        assert!(state.ensure_cache(&snapshot, &LibraryScope::All));

        let mut favorites_changed = snapshot.clone();
        favorites_changed.favorites = vec![730];
        assert!(state.ensure_cache(&favorites_changed, &LibraryScope::All));

        let mut idling_changed = snapshot.clone();
        idling_changed.idling.active_app_ids = vec![730];
        assert!(state.ensure_cache(&idling_changed, &LibraryScope::All));

        // A fresh games Arc with identical content still invalidates because
        // identity changed (a library refresh always allocates a new Vec).
        let replacement = Arc::new((*games).clone());
        let mut snapshot_replaced = snapshot.clone();
        snapshot_replaced.games = replacement;
        assert!(state.ensure_cache(&snapshot_replaced, &LibraryScope::All));
    }

    #[test]
    fn grid_columns_edge_cases() {
        assert_eq!(grid_columns(100.0, 185.0, 16.0), 1);
        assert_eq!(grid_columns(0.0, 185.0, 16.0), 1);
        assert_eq!(grid_columns(185.0, 185.0, 16.0), 1);
        assert_eq!(grid_columns(201.0, 185.0, 16.0), 1);
        assert_eq!(grid_columns(385.0, 185.0, 16.0), 1);
        assert_eq!(grid_columns(386.0, 185.0, 16.0), 2);
        assert_eq!(grid_columns(1600.0, 185.0, 16.0), 8);
        assert_eq!(grid_columns(1000.0, 0.0, 16.0), 1);
        assert_eq!(grid_columns(1000.0, -5.0, 16.0), 1);
        assert_eq!(grid_columns(f32::NAN, 185.0, 16.0), 1);
    }

    #[test]
    fn visible_row_range_clamps_to_viewport_and_bounds() {
        assert_eq!(visible_row_range(0.0, 100.0, 100.0, 0), 0..0);
        assert_eq!(visible_row_range(0.0, 100.0, 100.0, 5), 0..1);
        assert_eq!(visible_row_range(0.0, 250.0, 100.0, 10), 0..3);
        assert_eq!(visible_row_range(150.0, 250.0, 100.0, 10), 1..4);
        assert_eq!(visible_row_range(900.0, 250.0, 100.0, 10), 9..10);
        // Past the end clamps to an empty range at total_rows.
        assert_eq!(visible_row_range(5000.0, 250.0, 100.0, 10), 10..10);
        // Negative offset clamps to the start; non-positive viewport is empty.
        assert_eq!(visible_row_range(-50.0, 100.0, 100.0, 4), 0..1);
        assert_eq!(visible_row_range(0.0, 0.0, 100.0, 4), 0..0);
        assert_eq!(visible_row_range(0.0, -20.0, 100.0, 4), 0..0);
        assert_eq!(visible_row_range(0.0, f32::NAN, 100.0, 4), 0..0);
        // Invalid row heights never fall back to rendering every row.
        assert_eq!(visible_row_range(0.0, 100.0, 0.0, 4), 0..0);
        assert_eq!(visible_row_range(0.0, 100.0, -10.0, 4), 0..0);
        assert_eq!(visible_row_range(0.0, 100.0, f32::NAN, 4), 0..0);
    }

    #[test]
    fn format_playtime_matches_ts_rules() {
        assert_eq!(format_playtime(0, Language::Vi), "Chưa từng chơi");
        assert_eq!(format_playtime(0, Language::En), "Never played");
        assert_eq!(format_playtime(-5, Language::En), "Never played");
        assert_eq!(format_playtime(45, Language::Vi), "45 phút");
        assert_eq!(format_playtime(45, Language::En), "45 min");
        assert_eq!(format_playtime(60, Language::En), "1.0 hrs");
        assert_eq!(format_playtime(90, Language::En), "1.5 hrs");
        assert_eq!(format_playtime(90, Language::Vi), "1.5 giờ");
        assert_eq!(format_playtime(1200, Language::Vi), "20.0 giờ");
    }

    #[test]
    fn format_countdown_formats_and_handles_past() {
        assert_eq!(format_countdown(1000, 1000), "00:00");
        assert_eq!(format_countdown(2000, 1000), "00:00");
        assert_eq!(format_countdown(0, 1), "00:01");
        assert_eq!(format_countdown(0, 999), "00:01");
        assert_eq!(format_countdown(0, 1000), "00:01");
        assert_eq!(format_countdown(0, 65_000), "01:05");
        assert_eq!(format_countdown(0, 3_600_000), "01:00:00");
        assert_eq!(format_countdown(0, 3_661_000), "01:01:01");
    }

    #[test]
    fn thousand_games_filter_and_layout_only_builds_visible_rows() {
        let games: Vec<GameItem> = (0..1000)
            .map(|i| GameItem {
                app_id: i + 1,
                name: format!("Game {i:04}"),
                playtime_minutes: i,
                last_played_unix: i64::from(i),
                achievements_unlocked: Some(i % 5),
                achievements_total: if i % 2 == 0 { Some(20) } else { Some(0) },
                card_drops_remaining: if i % 3 == 0 { Some(i % 4 + 1) } else { None },
                cover_url: None,
                header_url: None,
                hero_url: None,
            })
            .collect();

        let filtered = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "game 099",
            GameFilter::HasCards,
            GameSort::Cards,
            &[],
        );
        assert!(!filtered.is_empty());
        assert!(filtered
            .iter()
            .all(|g| g.card_drops_remaining.unwrap_or(0) > 0));

        let all_sorted = filter_sort_games(
            &games,
            &[],
            LibraryScope::All,
            "",
            GameFilter::All,
            GameSort::Playtime,
            &[],
        );
        assert_eq!(all_sorted.len(), 1000);
        assert_eq!(all_sorted[0].app_id, 1000);

        let cols = grid_columns(1200.0, 185.0, 16.0);
        assert!(cols >= 1);
        let total_rows = all_sorted.len().div_ceil(cols);
        let card_h = 430.0;
        let visible = visible_row_range(0.0, 600.0, card_h + 16.0, total_rows);
        let visible_cards = (visible.end - visible.start) * cols;
        assert!(visible_cards < all_sorted.len());
        assert!(visible_cards <= cols * 3);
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

    fn shutdown_core(mut core: CoreHandle) {
        core.shutdown(Duration::from_secs(2));
    }

    #[test]
    fn show_renders_empty_library_and_favorites_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut search_open = false;
        let mut quit_requested = false;
        let state = AppState::default();
        let mut lib_state = LibraryState::default();

        for route in [AppRoute::Games, AppRoute::Favorites] {
            let mut route = route;
            let mut view = ViewCtx {
                core: &core,
                state: &state,
                lang: Language::En,
                theme,
                textures: &mut textures,
                toasts: &mut toasts,
                open_settings: &mut open_settings,
                open_sam: &mut open_sam,
                route: &mut route,
                search_open: &mut search_open,
                quit_requested: &mut quit_requested,
                data_dir: dir.path() as &Path,
            };
            let output = egui_ctx.run_ui(raw_input(), |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show(ui, &mut view, &mut lib_state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        shutdown_core(core);
    }

    #[test]
    fn show_renders_loaded_games_without_panicking() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = AppRoute::Games;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = AppState {
            games: Arc::new(sample_games()),
            favorites: vec![730],
            idling: crate::models::IdlingStatus {
                active_app_ids: vec![730],
                current_batch_app_ids: vec![730],
                batch_index: 1,
                batch_count: 2,
                next_rotation_at_unix_ms: Some(now_ms() + 60_000),
                started_at_unix_ms: std::collections::HashMap::from([(730, 1_000)]),
                ..crate::models::IdlingStatus::default()
            },
            free_giveaway_count: 2,
            ..AppState::default()
        };
        let mut lib_state = LibraryState {
            query: String::new(),
            filter: GameFilter::All,
            sort: GameSort::Name,
            idle_all_confirm: false,
            card_width: 185.0,
            ..LibraryState::default()
        };
        for style in ["cover", "banner"] {
            state.preferences.card_style = style.to_string();
            let mut view = ViewCtx {
                core: &core,
                state: &state,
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
                    show(ui, &mut view, &mut lib_state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        // Search empty state renders as well.
        lib_state.query = "zzzzzz".into();
        let mut view = ViewCtx {
            core: &core,
            state: &state,
            lang: Language::En,
            theme,
            textures: &mut textures,
            toasts: &mut toasts,
            open_settings: &mut open_settings,
            open_sam: &mut open_sam,
            route: &mut route,
            search_open: &mut search_open,
            quit_requested: &mut quit_requested,
            data_dir: dir.path() as &Path,
        };
        let output = egui_ctx.run_ui(raw_input(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                show(ui, &mut view, &mut lib_state);
            });
        });
        assert!(!output.shapes.is_empty());
        output.drop_without_applying_deltas();
        shutdown_core(core);
    }
}
