//! Free Steam giveaways and trending free releases view.

use eframe::egui::{self, Layout, RichText, Vec2};

use crate::app::{Command, CoreHandle};
use crate::models::{FreeSteamDealItem, FreeSteamEventsCatalog};
use crate::ui::i18n::{lang_code, t, tf, Language};
use crate::ui::images::{url_hash, ImageKey, ImageSource};
use crate::ui::texture_cache::TextureCache;
use crate::ui::views::library::grid_columns;
use crate::ui::views::ViewCtx;
use crate::ui::widgets::{self, button, game_artwork, ButtonVariant};

/// Deals sections exposed by the free games catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DealsSection {
    Giveaways,
    Trending,
}

/// Local UI state for the free games view.
#[derive(Default)]
pub struct FreeGamesState {
    pub claiming_app_id: Option<i32>,
    pub last_catalog_key: Option<i64>,
    pub auto_requested: bool,
    pub last_claim_seq: u64,
    /// Failed claim awaiting catalog lookup before opening its store URL.
    pub pending_open_store_app_id: Option<i32>,
    /// Last language for which a catalog load was requested/initialized.
    pub last_requested_lang: Option<String>,
}

/// Resolve the store URL for a failed claim, falling back to the canonical
/// Steam store app page if the deal or its `store_url` is missing/empty.
pub fn claim_store_url(catalog: &FreeSteamEventsCatalog, app_id: i32) -> String {
    catalog
        .giveaways
        .iter()
        .chain(catalog.trending_free.iter())
        .find(|deal| deal.app_id == app_id)
        .map(|deal| deal.store_url.trim())
        .filter(|url| !url.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("https://store.steampowered.com/app/{app_id}"))
}

/// Take the pending store URL once when a catalog is available. Clears the
/// pending app id so the same frame/future frames do not re-open the URL.
fn take_pending_store_url(
    state: &mut FreeGamesState,
    catalog: &FreeSteamEventsCatalog,
) -> Option<String> {
    let app_id = state.pending_open_store_app_id?;
    state.pending_open_store_app_id = None;
    Some(claim_store_url(catalog, app_id))
}

/// Track the requested catalog language. Returns `true` only when the language
/// changed after initialization so the first frame does not double-request.
fn should_reload_for_language(last: &mut Option<String>, current: &str) -> bool {
    match last.as_deref() {
        None => {
            *last = Some(current.to_string());
            false
        }
        Some(previous) if previous == current => false,
        Some(_) => {
            *last = Some(current.to_string());
            true
        }
    }
}

/// Format a Unix timestamp (seconds) as a UTC calendar date.
///
/// Vietnamese uses `dd/mm/yyyy`; English uses ISO `yyyy-mm-dd`. Timestamps
/// before the epoch are handled with floor division (negative Unix seconds).
pub fn format_unix_date(unix_sec: i64, lang: Language) -> String {
    let days = unix_sec.div_euclid(86_400);
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    match lang {
        Language::Vi => format!("{d:02}/{m:02}/{y:04}"),
        Language::En => format!("{y:04}-{m:02}-{d:02}"),
    }
}

/// Pick the deal slice for one of the two catalog sections.
pub fn section_deals(
    catalog: &FreeSteamEventsCatalog,
    section: DealsSection,
) -> &[FreeSteamDealItem] {
    match section {
        DealsSection::Giveaways => &catalog.giveaways,
        DealsSection::Trending => &catalog.trending_free,
    }
}

pub fn show(ui: &mut egui::Ui, ctx: &mut ViewCtx<'_>, state: &mut FreeGamesState) {
    let lang = ctx.lang;
    let snapshot = ctx.state;
    let core = ctx.core;
    let loading = snapshot.free_games_loading;
    let snapshot_claiming = snapshot.claiming_app_id;
    let claim_seq = snapshot.claim_result_seq;

    // Clear local claiming state once Core reports a finished claim.
    if state.last_claim_seq != claim_seq {
        state.last_claim_seq = claim_seq;
        state.claiming_app_id = None;
    }
    let has_catalog = snapshot.free_catalog.is_some();
    if let Some(catalog) = snapshot.free_catalog.as_ref() {
        state.last_catalog_key = Some(catalog.fetched_at_unix_ms);
        // Failed claims open the matching deal's store URL once the catalog is
        // available (equivalent to the React `openExternalUrl(deal.storeUrl)`).
        if let Some(url) = take_pending_store_url(state, catalog) {
            core.send(Command::OpenUrl { url });
        }
    }

    let textures = &mut *ctx.textures;
    let disable_tooltips = snapshot.preferences.disable_tooltips;
    let giveaways_len = snapshot
        .free_catalog
        .as_ref()
        .map(|c| c.giveaways.len())
        .unwrap_or(0);

    // Reload the catalog when the UI language changes (React refetches on
    // `lang` change). First frame just records the initial language.
    let lang_key = lang_code(lang);
    if should_reload_for_language(&mut state.last_requested_lang, lang_key) {
        core.send(Command::LoadFreeGames {
            force_refresh: false,
        });
    }

    // Auto-load once when entering with no catalog and nothing in flight.
    if !has_catalog && !loading && !state.auto_requested {
        state.auto_requested = true;
        core.send(Command::LoadFreeGames {
            force_refresh: false,
        });
    }

    // A single vertical scroll area wraps the whole view so both the giveaways
    // and trending sections scroll together and the trending section is never
    // clipped below the viewport.
    egui::ScrollArea::vertical()
        .id_salt("free-games-scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Header banner.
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
                                ui.heading(t(lang, "freeGames.title"));
                                if giveaways_len > 0 {
                                    ui.label(
                                        RichText::new(format!("{giveaways_len} HOT"))
                                            .monospace()
                                            .strong(),
                                    );
                                }
                            });
                            ui.label(RichText::new(t(lang, "freeGames.subtitle")).weak());
                        });
                        if button(
                            ui,
                            &t(lang, "freeGames.refreshButton"),
                            ButtonVariant::Secondary,
                            !loading,
                        )
                        .clicked()
                        {
                            core.send(Command::LoadFreeGames {
                                force_refresh: true,
                            });
                        }
                    });
                    if loading {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(t(lang, "common.loading"));
                        });
                    }
                });

            ui.add_space(10.0);

            let catalog = snapshot.free_catalog.as_ref();

            // Section 1: giveaways.
            ui.heading(t(lang, "freeGames.giveawaysTitle"));
            ui.add_space(4.0);
            if loading && catalog.is_none() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t(lang, "common.loading"));
                });
            } else if giveaways_len == 0 {
                ui.label(RichText::new(t(lang, "freeGames.giveawaysEmpty")).weak());
            } else if let Some(catalog) = catalog {
                render_deals_grid(
                    ui,
                    core,
                    textures,
                    state,
                    &catalog.giveaways,
                    true,
                    lang,
                    snapshot_claiming,
                    disable_tooltips,
                );
            }

            // Section 2: trending (shown only when there are deals, matching TS).
            if let Some(catalog) = catalog {
                if !catalog.trending_free.is_empty() {
                    ui.add_space(12.0);
                    ui.heading(t(lang, "freeGames.trendingTitle"));
                    ui.add_space(4.0);
                    render_deals_grid(
                        ui,
                        core,
                        textures,
                        state,
                        &catalog.trending_free,
                        false,
                        lang,
                        snapshot_claiming,
                        disable_tooltips,
                    );
                }
            }
        });
}

const CARD_MIN_WIDTH: f32 = 340.0;
const CARD_SPACING: f32 = 16.0;

#[allow(clippy::too_many_arguments)]
fn render_deals_grid(
    ui: &mut egui::Ui,
    core: &CoreHandle,
    textures: &mut TextureCache,
    state: &mut FreeGamesState,
    deals: &[FreeSteamDealItem],
    is_giveaway: bool,
    lang: Language,
    snapshot_claiming: Option<i32>,
    disable_tooltips: bool,
) {
    let available = ui.available_width().max(CARD_MIN_WIDTH);
    let cols = grid_columns(available, CARD_MIN_WIDTH, CARD_SPACING).max(1);
    let col_w =
        ((available - CARD_SPACING * (cols.saturating_sub(1) as f32)) / cols as f32).max(240.0);

    for row in deals.chunks(cols) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = CARD_SPACING;
            for deal in row {
                ui.allocate_ui_with_layout(
                    Vec2::new(col_w, 10.0),
                    Layout::top_down(egui::Align::Min),
                    |ui| {
                        render_deal_card(
                            ui,
                            core,
                            textures,
                            state,
                            deal,
                            is_giveaway,
                            lang,
                            col_w,
                            snapshot_claiming,
                            disable_tooltips,
                        );
                    },
                );
            }
        });
        ui.add_space(CARD_SPACING * 0.5);
    }
}

#[allow(clippy::too_many_arguments)]
fn render_deal_card(
    ui: &mut egui::Ui,
    core: &CoreHandle,
    textures: &mut TextureCache,
    state: &mut FreeGamesState,
    deal: &FreeSteamDealItem,
    is_giveaway: bool,
    lang: Language,
    card_w: f32,
    snapshot_claiming: Option<i32>,
    disable_tooltips: bool,
) {
    let visuals = ui.visuals().clone();
    let border = if is_giveaway {
        visuals.selection.bg_fill
    } else {
        visuals.widgets.inactive.bg_stroke.color
    };
    let frame = egui::Frame::new()
        .fill(visuals.widgets.inactive.weak_bg_fill)
        .stroke(egui::Stroke::new(1.0, border))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(10));

    frame.show(ui, |ui| {
        let inner_w = (card_w - 24.0).max(160.0);
        ui.set_width(inner_w);
        let img_h = inner_w * 215.0 / 460.0;
        let image_url = deal
            .header_url
            .as_deref()
            .filter(|u| !u.trim().is_empty())
            .or_else(|| deal.cover_url.as_deref().filter(|u| !u.trim().is_empty()))
            .map(str::to_string);

        if let Some(url) = image_url {
            game_artwork(
                ui,
                textures,
                core,
                ImageKey::Remote {
                    url_hash: url_hash(&url),
                },
                ImageSource::Url(url),
                Vec2::new(inner_w, img_h),
                &deal.name,
            );
        } else {
            ui.allocate_ui_with_layout(
                Vec2::new(inner_w, img_h),
                Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    ui.label(RichText::new(&deal.name).strong());
                },
            );
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let badge = if is_giveaway {
                format!("-100% • {}", t(lang, "freeGames.freeBadge"))
            } else {
                t(lang, "common.free")
            };
            ui.label(RichText::new(badge).small().strong());
            if !deal.item_type_label.is_empty() {
                ui.label(RichText::new(&deal.item_type_label).small());
            }
        });

        ui.horizontal_wrapped(|ui| {
            let publisher = if deal.publisher.trim().is_empty() {
                format!("AppID {}", deal.app_id)
            } else {
                deal.publisher.clone()
            };
            ui.label(
                RichText::new(publisher)
                    .small()
                    .color(visuals.weak_text_color()),
            );
            if let Some(ends) = deal.free_to_keep_ends_unix {
                if ends > 0 {
                    let date = format_unix_date(ends, lang);
                    ui.label(
                        RichText::new(tf(lang, "freeGames.endsAtLabel", &[("date", &date)]))
                            .small(),
                    );
                }
            }
        });

        ui.label(RichText::new(&deal.name).strong());

        if !deal.short_description.trim().is_empty() {
            ui.label(RichText::new(&deal.short_description).small().weak());
        }

        if is_giveaway {
            ui.horizontal_wrapped(|ui| {
                if let Some(original) = &deal.original_price_formatted {
                    ui.label(RichText::new(original).small().weak().strikethrough());
                }
                ui.label(
                    RichText::new(&deal.final_price_formatted)
                        .strong()
                        .color(visuals.selection.bg_fill),
                );
            });
        } else if !deal.final_price_formatted.is_empty() {
            ui.label(RichText::new(&deal.final_price_formatted).small());
        }

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let claiming = snapshot_claiming == Some(deal.app_id)
                || state.claiming_app_id == Some(deal.app_id);
            let claim_label = if claiming {
                t(lang, "freeGames.claimingButton")
            } else {
                t(lang, "freeGames.claimButton")
            };
            if button(ui, &claim_label, ButtonVariant::Primary, !claiming).clicked() {
                state.claiming_app_id = Some(deal.app_id);
                state.pending_open_store_app_id = None;
                core.send(Command::ClaimFreeGame {
                    app_id: deal.app_id,
                    parent_app_id: deal.parent_app_id,
                });
            }

            let store_resp = button(ui, "Store", ButtonVariant::Secondary, true);
            let store_tip = t(lang, "freeGames.openStoreButton");
            if widgets::tooltip(disable_tooltips, store_resp, &store_tip).clicked()
                && !deal.store_url.trim().is_empty()
            {
                core.send(Command::OpenUrl {
                    url: deal.store_url.clone(),
                });
            }
        });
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
    use std::time::Duration;

    fn deal(app_id: i32, name: &str) -> FreeSteamDealItem {
        FreeSteamDealItem {
            app_id,
            name: name.to_string(),
            store_url: format!("https://store.steampowered.com/app/{app_id}/"),
            ..FreeSteamDealItem::default()
        }
    }

    #[test]
    fn format_unix_date_epoch_leap_and_known_dates() {
        assert_eq!(format_unix_date(0, Language::En), "1970-01-01");
        assert_eq!(format_unix_date(0, Language::Vi), "01/01/1970");
        // 2000-02-29 00:00:00 UTC (leap year divisible by 400).
        assert_eq!(format_unix_date(951_782_400, Language::En), "2000-02-29");
        assert_eq!(format_unix_date(951_782_400, Language::Vi), "29/02/2000");
        // 2024-02-29 00:00:00 UTC.
        assert_eq!(format_unix_date(1_709_164_800, Language::En), "2024-02-29");
        assert_eq!(format_unix_date(1_709_164_800, Language::Vi), "29/02/2024");
        // 2020-01-01 00:00:00 UTC.
        assert_eq!(format_unix_date(1_577_836_800, Language::En), "2020-01-01");
        assert_eq!(format_unix_date(1_577_836_800, Language::Vi), "01/01/2020");
        // Day before epoch.
        assert_eq!(format_unix_date(-86_400, Language::En), "1969-12-31");
        assert_eq!(format_unix_date(-1, Language::Vi), "31/12/1969");
        // Time-of-day is ignored (UTC date only).
        assert_eq!(
            format_unix_date(1_577_836_800 + 86_399, Language::En),
            "2020-01-01"
        );
    }

    #[test]
    fn section_deals_picks_giveaways_or_trending() {
        let catalog = FreeSteamEventsCatalog {
            fetched_at_unix_ms: 1,
            giveaways: vec![deal(1, "Giveaway")],
            trending_free: vec![deal(2, "Trending A"), deal(3, "Trending B")],
        };
        let g = section_deals(&catalog, DealsSection::Giveaways);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].app_id, 1);
        let t = section_deals(&catalog, DealsSection::Trending);
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].app_id, 2);
        assert_eq!(t[1].app_id, 3);

        let empty = FreeSteamEventsCatalog::default();
        assert!(section_deals(&empty, DealsSection::Giveaways).is_empty());
        assert!(section_deals(&empty, DealsSection::Trending).is_empty());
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
    fn show_renders_empty_loading_and_populated_catalog_headless() {
        let (dir, core) = spawn_core();
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::FreeGames;
        let mut search_open = false;
        let mut quit_requested = false;
        let mut state = FreeGamesState::default();

        // Loading with no catalog: guards the auto request so no network task is
        // spawned during the headless test.
        let mut snapshot = AppState {
            free_games_loading: true,
            ..AppState::default()
        };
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
                    show(ui, &mut view, &mut state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }

        // Populated catalog with one giveaway and one trending item.
        snapshot.free_games_loading = false;
        let mut giveaway = deal(10, "Free Giveaway");
        giveaway.free_to_keep_ends_unix = Some(1_709_164_800);
        giveaway.original_price_formatted = Some("100.000₫".into());
        giveaway.final_price_formatted = "0₫".into();
        giveaway.discount_pct = 100;
        giveaway.item_type_label = "Game".into();
        giveaway.publisher = "Publisher".into();
        giveaway.short_description = "Short description".into();
        let mut trending = deal(20, "Trending Free");
        trending.kind = "trending".into();
        snapshot.free_catalog = Some(FreeSteamEventsCatalog {
            fetched_at_unix_ms: 42,
            giveaways: vec![giveaway],
            trending_free: vec![trending],
        });
        snapshot.claiming_app_id = Some(10);
        // Pretend the language was already requested so this render does not
        // send a LoadFreeGames command (network) in the headless test.
        state.last_requested_lang = Some("vi-VN".to_string());
        {
            let mut view = ViewCtx {
                core: &core,
                state: &snapshot,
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
        assert_eq!(state.last_catalog_key, Some(42));
        shutdown_core(core);
    }

    #[test]
    fn language_reload_helper_initializes_then_detects_changes() {
        let mut last = None;
        assert!(!should_reload_for_language(&mut last, "vi-VN"));
        assert_eq!(last.as_deref(), Some("vi-VN"));
        assert!(!should_reload_for_language(&mut last, "vi-VN"));
        assert!(should_reload_for_language(&mut last, "en-US"));
        assert_eq!(last.as_deref(), Some("en-US"));
        assert!(!should_reload_for_language(&mut last, "en-US"));
        assert!(should_reload_for_language(&mut last, "vi-VN"));
    }

    #[test]
    fn claim_store_url_prefers_deal_url_and_falls_back_when_missing() {
        let mut catalog = FreeSteamEventsCatalog {
            fetched_at_unix_ms: 1,
            giveaways: vec![deal(10, "Giveaway")],
            trending_free: vec![deal(20, "Trending")],
        };
        assert_eq!(
            claim_store_url(&catalog, 10),
            "https://store.steampowered.com/app/10/"
        );
        assert_eq!(
            claim_store_url(&catalog, 20),
            "https://store.steampowered.com/app/20/"
        );
        // Missing deal falls back to the canonical store URL.
        assert_eq!(
            claim_store_url(&catalog, 999),
            "https://store.steampowered.com/app/999"
        );
        // Empty/whitespace store_url also falls back.
        catalog.giveaways[0].store_url = "   ".to_string();
        assert_eq!(
            claim_store_url(&catalog, 10),
            "https://store.steampowered.com/app/10"
        );
    }

    #[test]
    fn failed_claim_ingest_and_render_open_store_url_once_without_repeat() {
        let catalog = FreeSteamEventsCatalog {
            fetched_at_unix_ms: 7,
            giveaways: vec![deal(10, "Giveaway")],
            trending_free: vec![deal(20, "Trending")],
        };
        let ctx = egui::Context::default();
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(2);
        let now = std::time::Instant::now();

        // Failed claim event carries the app id that should open the store.
        let failed = crate::ui::state::ingest_event(
            crate::app::Event::ClaimResult {
                app_id: 20,
                success: false,
                message: "not granted".to_string(),
                should_open_store: true,
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert_eq!(failed.claim_store_app_id, Some(20));

        // Success claim does not open the store.
        let success = crate::ui::state::ingest_event(
            crate::app::Event::ClaimResult {
                app_id: 10,
                success: true,
                message: "granted".to_string(),
                should_open_store: false,
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert_eq!(success.claim_store_app_id, None);

        let mut state = FreeGamesState {
            pending_open_store_app_id: failed.claim_store_app_id,
            ..FreeGamesState::default()
        };
        // Pending lookup returns the deal URL exactly once and clears the id.
        assert_eq!(
            take_pending_store_url(&mut state, &catalog).as_deref(),
            Some("https://store.steampowered.com/app/20/")
        );
        assert!(state.pending_open_store_app_id.is_none());
        assert_eq!(take_pending_store_url(&mut state, &catalog), None);

        // Rendering fixture with a pending store open clears it (sent to a dead
        // Core handle so no browser process is spawned in the test).
        let (dir, mut core) = spawn_core();
        core.shutdown(Duration::from_secs(2));
        let egui_ctx = egui::Context::default();
        let theme = get_theme("default");
        let mut textures = TextureCache::new(MAX_TEXTURES);
        let mut toasts = ToastStack::new(3);
        let mut open_settings = None;
        let mut open_sam = None;
        let mut route = crate::ui::views::AppRoute::FreeGames;
        let mut search_open = false;
        let mut quit_requested = false;
        let snapshot = AppState {
            free_catalog: Some(catalog),
            ..AppState::default()
        };
        let mut render_state = FreeGamesState {
            pending_open_store_app_id: Some(20),
            ..FreeGamesState::default()
        };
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
                    show(ui, &mut view, &mut render_state);
                });
            });
            assert!(!output.shapes.is_empty());
            output.drop_without_applying_deltas();
        }
        assert!(render_state.pending_open_store_app_id.is_none());

        // A second frame keeps it cleared (no repeated OpenUrl trigger).
        render_state.pending_open_store_app_id = None;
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
                    show(ui, &mut view, &mut render_state);
                });
            });
            output.drop_without_applying_deltas();
        }
        assert!(render_state.pending_open_store_app_id.is_none());
    }
}
