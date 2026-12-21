//! View modules rendered inside the application shell.
//!
//! Each view module exposes a `Default` state struct and a `show` function
//! taking [`ViewCtx`]. Tasks 6–9 replace the individual view stubs without
//! changing these shared types or module declarations.

use std::path::Path;

use crate::app::{AppState, CoreHandle};
use crate::ui::i18n::Language;
use crate::ui::texture_cache::TextureCache;
use crate::ui::theme::ThemePreset;
use crate::ui::widgets::ToastStack;

pub mod auto_idle;
pub mod card_farmer;
pub mod free_games;
pub mod idling;
pub mod library;
pub mod sam;
pub mod settings;
pub mod sign_in;
pub mod timed_unlocker;

/// Target game for the SAM overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamTarget {
    pub app_id: i32,
    pub name: String,
}

/// Top-level navigation route shown in the main content area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppRoute {
    #[default]
    Games,
    FreeGames,
    Idling,
    Favorites,
    CardFarming,
    TimedUnlocker,
    AutoIdle,
}

/// Tabs of the settings modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Appearance,
    Discord,
    SteamApi,
    Faq,
    About,
}

/// Shared mutable context passed to every shell view.
///
/// Fields are borrowed from the application shell so views can read the latest
/// snapshot and send Core commands without owning any state except their own
/// `*State` struct.
pub struct ViewCtx<'a> {
    pub core: &'a CoreHandle,
    pub state: &'a AppState,
    pub lang: Language,
    pub theme: &'a ThemePreset,
    pub textures: &'a mut TextureCache,
    pub toasts: &'a mut ToastStack,
    pub open_settings: &'a mut Option<SettingsTab>,
    pub open_sam: &'a mut Option<SamTarget>,
    pub route: &'a mut AppRoute,
    pub search_open: &'a mut bool,
    pub quit_requested: &'a mut bool,
    pub data_dir: &'a Path,
}
