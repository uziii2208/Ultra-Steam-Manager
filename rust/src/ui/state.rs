//! Shared UI state, navigation types and Core event ingestion.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::app::Event;
use crate::ui::global_search::GlobalSearchState;
use crate::ui::texture_cache::TextureCache;
use crate::ui::views;
use crate::ui::widgets::ToastStack;

pub use crate::ui::views::{AppRoute, SamTarget, SettingsTab};

/// How long a toast produced by a Core event stays visible.
pub const TOAST_DURATION: Duration = Duration::from_secs(5);

/// Side effects produced while ingesting one Core event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventEffects {
    /// Core finished shutting down; the shell should close the viewport.
    pub shutdown_complete: bool,
    /// A failed free-game claim asked the UI to open the store page for this app.
    pub claim_store_app_id: Option<i32>,
}

/// All UI-only state owned by the shell and the individual views.
#[derive(Default)]
pub struct UiState {
    pub route: AppRoute,
    pub sidebar_collapsed: bool,
    pub settings_tab: Option<SettingsTab>,
    pub sam_target: Option<SamTarget>,
    pub search_open: bool,
    pub sign_in: views::sign_in::SignInState,
    pub library: views::library::LibraryState,
    pub free_games: views::free_games::FreeGamesState,
    pub idling: views::idling::IdlingState,
    pub sam: views::sam::SamState,
    pub timed_unlocker: views::timed_unlocker::TimedUnlockerStateUi,
    pub card_farmer: views::card_farmer::CardFarmerStateUi,
    pub auto_idle: views::auto_idle::AutoIdleState,
    pub settings: views::settings::SettingsState,
    pub global_search: GlobalSearchState,
    pub show_settings: bool,
}

impl UiState {
    /// Navigate to a top-level route.
    pub fn set_route(&mut self, route: AppRoute) {
        self.route = route;
    }

    /// Open the settings overlay at `tab`.
    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.settings_tab = Some(tab);
        self.show_settings = true;
    }

    /// Close the settings overlay.
    pub fn close_settings(&mut self) {
        self.settings_tab = None;
        self.show_settings = false;
    }

    /// Whether the settings overlay is currently open.
    pub fn is_settings_open(&self) -> bool {
        self.show_settings || self.settings_tab.is_some()
    }
}

/// Ingest one Core [`Event`] into the per-frame UI plumbing.
///
/// Core publishes every result into the snapshot and emits toasts itself, so
/// specialized events (`LoginResult`, `SamLoaded`, `FreeGamesLoaded`, …) are
/// ignored here, except `ClaimResult` whose store-open intent is surfaced as a
/// side effect; views otherwise read the snapshot. `StateChanged` is likewise
/// a no-op because the shell reads a fresh snapshot every frame.
pub fn ingest_event(
    event: Event,
    ctx: &egui::Context,
    textures: &mut TextureCache,
    toasts: &mut ToastStack,
    now: Instant,
) -> EventEffects {
    let mut effects = EventEffects::default();
    match event {
        Event::Toast {
            kind,
            title,
            message,
        } => toasts.push(kind, title, message, now, TOAST_DURATION),
        Event::ImageLoaded { key, result } => textures.ingest(ctx, key, result),
        Event::ShutdownComplete => effects.shutdown_complete = true,
        Event::ClaimResult {
            app_id,
            success,
            should_open_store,
            ..
        } => {
            if should_open_store && !success {
                effects.claim_store_app_id = Some(app_id);
            }
        }
        Event::StateChanged
        | Event::LoginResult(_)
        | Event::LocalAccountsLoaded(_)
        | Event::SamLoaded { .. }
        | Event::SamCommitted { .. }
        | Event::SamReset { .. }
        | Event::FreeGamesLoaded(_) => {}
    }
    effects
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Event, ToastKind};
    use crate::ui::images::DecodedImage;
    use eframe::egui::Context;

    #[test]
    fn default_ui_state_matches_shell_defaults() {
        let state = UiState::default();
        assert_eq!(state.route, AppRoute::Games);
        assert!(!state.sidebar_collapsed);
        assert!(state.settings_tab.is_none());
        assert!(state.sam_target.is_none());
        assert!(!state.search_open);
        assert!(!state.show_settings);
        assert!(!state.is_settings_open());
    }

    #[test]
    fn ui_state_route_and_settings_toggles() {
        let mut state = UiState::default();
        state.set_route(AppRoute::Favorites);
        assert_eq!(state.route, AppRoute::Favorites);
        state.set_route(AppRoute::CardFarming);
        assert_eq!(state.route, AppRoute::CardFarming);

        state.open_settings(SettingsTab::Discord);
        assert_eq!(state.settings_tab, Some(SettingsTab::Discord));
        assert!(state.show_settings);
        assert!(state.is_settings_open());

        state.close_settings();
        assert!(state.settings_tab.is_none());
        assert!(!state.show_settings);
        assert!(!state.is_settings_open());

        // Manually setting settings_tab keeps the overlay detected even before
        // show_settings is synced.
        state.settings_tab = Some(SettingsTab::About);
        assert!(state.is_settings_open());
    }

    #[test]
    fn ingest_event_routes_toasts_images_and_shutdown() {
        let ctx = Context::default();
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(2);
        let now = Instant::now();

        let effects = ingest_event(
            Event::Toast {
                kind: ToastKind::Info,
                title: Some("Title".to_string()),
                message: "one".to_string(),
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert!(!effects.shutdown_complete);
        assert_eq!(toasts.items().len(), 1);

        // Cap enforced through ToastStack.
        for message in ["two", "three"] {
            ingest_event(
                Event::Toast {
                    kind: ToastKind::Warning,
                    title: None,
                    message: message.to_string(),
                },
                &ctx,
                &mut textures,
                &mut toasts,
                now,
            );
        }
        assert_eq!(toasts.items().len(), 2);
        assert_eq!(toasts.items()[0].message, "two");
        assert_eq!(toasts.items()[1].message, "three");

        // Ignored events do not change anything.
        let effects = ingest_event(Event::StateChanged, &ctx, &mut textures, &mut toasts, now);
        assert!(!effects.shutdown_complete);
        assert_eq!(toasts.items().len(), 2);

        // ImageLoaded is ingested into the texture cache.
        let key = crate::ui::images::ImageKey::CustomBackground;
        ingest_event(
            Event::ImageLoaded {
                key: key.clone(),
                result: Ok(DecodedImage {
                    width: 1,
                    height: 1,
                    rgba: vec![10, 20, 30, 255],
                }),
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert!(textures.contains(&key));
        assert_eq!(textures.ready_size(&key), Some((1, 1)));

        let effects = ingest_event(
            Event::ShutdownComplete,
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert!(effects.shutdown_complete);
        assert_eq!(effects.claim_store_app_id, None);
    }

    #[test]
    fn ingest_claim_result_sets_store_open_only_for_failed_claim() {
        let ctx = Context::default();
        let mut textures = TextureCache::new(4);
        let mut toasts = ToastStack::new(2);
        let now = Instant::now();

        let failed = ingest_event(
            Event::ClaimResult {
                app_id: 10,
                success: false,
                message: "already owned".to_string(),
                should_open_store: true,
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert_eq!(failed.claim_store_app_id, Some(10));
        assert!(!failed.shutdown_complete);

        let err_failed = ingest_event(
            Event::ClaimResult {
                app_id: 11,
                success: false,
                message: "network error".to_string(),
                should_open_store: true,
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert_eq!(err_failed.claim_store_app_id, Some(11));

        let success = ingest_event(
            Event::ClaimResult {
                app_id: 12,
                success: true,
                message: "claimed".to_string(),
                should_open_store: false,
            },
            &ctx,
            &mut textures,
            &mut toasts,
            now,
        );
        assert_eq!(success.claim_store_app_id, None);
    }
}
