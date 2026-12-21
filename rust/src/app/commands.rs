//! Commands, events and the shared UI snapshot state for the Core actor.

use std::sync::Arc;

use crate::models::{
    AccountProfile, AppPreferences, CardFarmerState, DiscordRpcStatus, FreeSteamEventsCatalog,
    GameItem, GameSamData, IdlingStatus, LocalSteamAccountCandidate, QueuedGameRef,
    TimedUnlockerState,
};
use crate::steam::credentials::GuardPrompt;
use crate::steam::engine::{LoginResponse, QrLoginState};
use crate::ui::images::{DecodedImage, ImageKey, ImageSource};

/// Shared state snapshot: UI threads read the latest `Arc<AppState>` under a
/// short read lock; Core writes a fresh `Arc` under a short write lock.
pub type SharedState = Arc<std::sync::RwLock<Arc<AppState>>>;

/// Immutable-ish snapshot of everything the UI renders.
#[derive(Debug, Clone)]
pub struct AppState {
    pub engine_ready: bool,
    pub last_error: Option<String>,
    pub last_error_seq: u64,
    pub is_bootstrapping: bool,
    pub is_steam_installed: bool,
    pub is_steam_running: bool,
    pub active_account: Option<AccountProfile>,
    pub saved_accounts: Vec<AccountProfile>,
    /// Preferences with secret fields stripped (`None`).
    pub preferences: AppPreferences,
    pub web_api_key_set: bool,
    pub community_cookies_set: bool,
    pub idling: IdlingStatus,
    pub favorites: Vec<i32>,
    pub timed_unlocker: TimedUnlockerState,
    pub card_farmer: CardFarmerState,
    pub discord_rpc: DiscordRpcStatus,
    pub games: Arc<Vec<GameItem>>,
    pub games_loading: bool,
    pub games_loaded_once: bool,
    pub free_catalog: Option<FreeSteamEventsCatalog>,
    pub free_games_loading: bool,
    pub free_giveaway_count: i32,
    pub claiming_app_id: Option<i32>,
    pub claim_result_seq: u64,
    pub sam: Option<GameSamData>,
    pub sam_loading: bool,
    pub sam_commit_seq: u64,
    pub sam_result_ok: Option<bool>,
    /// App id the latest SAM commit/reset result belongs to.
    pub sam_result_app_id: Option<i32>,
    pub local_accounts: Vec<LocalSteamAccountCandidate>,
    pub qr_session_id: Option<String>,
    pub qr_state: Option<QrLoginState>,
    pub guard_prompt: Option<GuardPrompt>,
    pub guard_pending_id: Option<String>,
    pub shutdown_complete: bool,
    pub farmer_scanning: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            engine_ready: false,
            last_error: None,
            last_error_seq: 0,
            is_bootstrapping: false,
            is_steam_installed: false,
            is_steam_running: false,
            active_account: None,
            saved_accounts: Vec::new(),
            preferences: AppPreferences::default(),
            web_api_key_set: false,
            community_cookies_set: false,
            idling: IdlingStatus::default(),
            favorites: Vec::new(),
            timed_unlocker: TimedUnlockerState::default(),
            card_farmer: CardFarmerState::default(),
            discord_rpc: DiscordRpcStatus::default(),
            games: Arc::new(Vec::new()),
            games_loading: false,
            games_loaded_once: false,
            free_catalog: None,
            free_games_loading: false,
            free_giveaway_count: 0,
            claiming_app_id: None,
            claim_result_seq: 0,
            sam: None,
            sam_loading: false,
            sam_commit_seq: 0,
            sam_result_ok: None,
            sam_result_app_id: None,
            local_accounts: Vec::new(),
            qr_session_id: None,
            qr_state: None,
            guard_prompt: None,
            guard_pending_id: None,
            shutdown_complete: false,
            farmer_scanning: false,
        }
    }
}

/// Return a copy of `p` with secret values removed (safe for UI snapshots).
pub fn sanitize_preferences(p: &AppPreferences) -> AppPreferences {
    let mut sanitized = p.clone();
    sanitized.steam_web_api_key = None;
    sanitized.steam_session_id_cookie = None;
    sanitized.steam_login_secure_cookie = None;
    sanitized
}

/// `(web_api_key_set, community_cookies_set)` computed from the real prefs.
pub fn preferences_secret_flags(prefs: &AppPreferences) -> (bool, bool) {
    let has_text = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .is_some_and(|text| !text.is_empty())
    };
    (
        has_text(&prefs.steam_web_api_key),
        has_text(&prefs.steam_session_id_cookie) && has_text(&prefs.steam_login_secure_cookie),
    )
}

/// Partial preferences update. `Option<T>` fields preserve the existing value
/// when `None`; nullable fields use `Option<Option<T>>` where
/// `Some(None)` clears, `Some(Some(v))` sets and `None` preserves.
#[derive(Debug, Clone, Default)]
pub struct PreferencesPatch {
    pub language: Option<String>,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub card_style: Option<String>,
    pub custom_background_data_url: Option<Option<String>>,
    pub disable_tooltips: Option<bool>,
    pub close_to_tray: Option<bool>,
    pub start_minimized: Option<bool>,
    pub anti_away: Option<bool>,
    pub steam_web_api_key: Option<Option<String>>,
    pub steam_session_id_cookie: Option<Option<String>>,
    pub steam_login_secure_cookie: Option<Option<String>>,
    pub discord_rpc_enabled: Option<bool>,
    pub discord_rpc_mode: Option<String>,
    pub discord_rpc_custom_app_id: Option<Option<i32>>,
    pub discord_rpc_custom_state: Option<Option<String>>,
    pub discord_rpc_client_id: Option<Option<String>>,
    pub discord_rpc_show_button: Option<bool>,
    pub ambient_force_motion: Option<bool>,
    pub ambient_intensity: Option<f64>,
    pub ambient_fps: Option<i32>,
    pub ambient_interactive: Option<bool>,
}

fn apply_optional_string(target: &mut Option<String>, patch: Option<Option<String>>) {
    if let Some(value) = patch {
        *target = value
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty());
    }
}

/// Snap an arbitrary FPS value to the nearest allowed 24/30/60 setting.
/// Ties resolve to the lower setting.
fn snap_ambient_fps(fps: i32) -> i32 {
    const ALLOWED: [i32; 3] = [24, 30, 60];
    ALLOWED
        .into_iter()
        .min_by_key(|candidate| ((*candidate - fps).abs(), *candidate))
        .unwrap_or(30)
}

/// Apply a typed preferences patch with the same validation/clamping rules the
/// UI expects: language/card style/mode whitelists, intensity in `[0, 1]`,
/// FPS snapped to `24/30/60`, blank optional strings cleared to `None`.
pub fn apply_patch(prefs: &mut AppPreferences, patch: &PreferencesPatch) {
    if let Some(language) = patch.language.as_deref() {
        if matches!(language, "vi-VN" | "en-US") {
            prefs.language = language.to_string();
        }
    }
    if let Some(theme) = patch.theme.as_deref() {
        let trimmed = theme.trim();
        if !trimmed.is_empty() {
            prefs.theme = trimmed.to_string();
        }
    }
    if let Some(font) = patch.font.as_deref() {
        let trimmed = font.trim();
        if !trimmed.is_empty() {
            prefs.font = trimmed.to_string();
        }
    }
    if let Some(card_style) = patch.card_style.as_deref() {
        if matches!(card_style, "cover" | "banner") {
            prefs.card_style = card_style.to_string();
        }
    }
    apply_optional_string(
        &mut prefs.custom_background_data_url,
        patch.custom_background_data_url.clone(),
    );
    if let Some(value) = patch.disable_tooltips {
        prefs.disable_tooltips = value;
    }
    if let Some(value) = patch.close_to_tray {
        prefs.close_to_tray = value;
    }
    if let Some(value) = patch.start_minimized {
        prefs.start_minimized = value;
    }
    if let Some(value) = patch.anti_away {
        prefs.anti_away = value;
    }
    apply_optional_string(
        &mut prefs.steam_web_api_key,
        patch.steam_web_api_key.clone(),
    );
    apply_optional_string(
        &mut prefs.steam_session_id_cookie,
        patch.steam_session_id_cookie.clone(),
    );
    apply_optional_string(
        &mut prefs.steam_login_secure_cookie,
        patch.steam_login_secure_cookie.clone(),
    );
    if let Some(value) = patch.discord_rpc_enabled {
        prefs.discord_rpc_enabled = value;
    }
    if let Some(mode) = patch.discord_rpc_mode.as_deref() {
        if matches!(mode, "auto" | "custom") {
            prefs.discord_rpc_mode = mode.to_string();
        }
    }
    if let Some(app_id) = patch.discord_rpc_custom_app_id {
        prefs.discord_rpc_custom_app_id = app_id.filter(|id| *id > 0);
    }
    apply_optional_string(
        &mut prefs.discord_rpc_custom_state,
        patch.discord_rpc_custom_state.clone(),
    );
    apply_optional_string(
        &mut prefs.discord_rpc_client_id,
        patch.discord_rpc_client_id.clone(),
    );
    if let Some(value) = patch.discord_rpc_show_button {
        prefs.discord_rpc_show_button = value;
    }
    if let Some(value) = patch.ambient_force_motion {
        prefs.ambient_force_motion = value;
    }
    if let Some(intensity) = patch.ambient_intensity {
        if intensity.is_finite() {
            prefs.ambient_intensity = intensity.clamp(0.0, 1.0);
        }
    }
    if let Some(fps) = patch.ambient_fps {
        prefs.ambient_fps = snap_ambient_fps(fps);
    }
    if let Some(value) = patch.ambient_interactive {
        prefs.ambient_interactive = value;
    }
}

/// Commands accepted by the Core actor from the UI thread.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Command {
    RefreshBootstrap,
    RefreshLibrary {
        refresh: bool,
    },
    ToggleFavorite {
        app_id: i32,
    },
    UpdatePreferences {
        patch: PreferencesPatch,
    },
    UpdatePresence {
        persona_state: String,
        custom_status: Option<String>,
    },
    BeginQrLogin,
    CancelQrLogin {
        session_id: String,
    },
    LoginCredentials {
        username: String,
        password: String,
    },
    SubmitGuardCode {
        pending_id: String,
        code: Option<String>,
    },
    CancelGuard {
        pending_id: String,
    },
    RefreshLocalAccounts,
    SelectLocalAccount {
        steam_id: String,
    },
    SwitchAccount {
        key: String,
    },
    Logout {
        key: Option<String>,
    },
    RemoveSavedAccount {
        key: String,
    },
    IdleToggle {
        app_id: i32,
    },
    IdleSet {
        app_ids: Vec<i32>,
    },
    IdleStopAll,
    IdleRotateNow,
    SetAutoIdle {
        app_ids: Vec<i32>,
        enabled: bool,
    },
    PinDiscord {
        app_id: Option<i32>,
    },
    LoadSam {
        app_id: i32,
    },
    CommitSam {
        app_id: i32,
        unlock_ids: Vec<String>,
        lock_ids: Vec<String>,
        stat_updates: Vec<(String, f64)>,
    },
    ResetSam {
        app_id: i32,
        reset_stats: bool,
    },
    UpdateUnlockerConfig {
        queue: Vec<QueuedGameRef>,
        min_sec: i32,
        max_sec: i32,
        idle_while_unlocking: bool,
        skip_hidden: bool,
    },
    StartUnlocker,
    StopUnlocker,
    FarmerScan,
    StartFarmer,
    StopFarmer,
    LoadFreeGames {
        force_refresh: bool,
    },
    ClaimFreeGame {
        app_id: i32,
        parent_app_id: Option<i32>,
    },
    SyncDiscord,
    LoadImage {
        key: ImageKey,
        source: ImageSource,
        max_size: (u32, u32),
    },
    OpenUrl {
        url: String,
    },
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Events emitted by Core for the UI thread (drained each frame).
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    StateChanged,
    Toast {
        kind: ToastKind,
        title: Option<String>,
        message: String,
    },
    LoginResult(LoginResponse),
    LocalAccountsLoaded(Vec<LocalSteamAccountCandidate>),
    SamLoaded {
        app_id: i32,
        result: Result<GameSamData, String>,
    },
    SamCommitted {
        app_id: i32,
        result: Result<GameSamData, String>,
    },
    SamReset {
        app_id: i32,
        result: Result<GameSamData, String>,
    },
    ClaimResult {
        app_id: i32,
        success: bool,
        message: String,
        should_open_store: bool,
    },
    FreeGamesLoaded(Result<FreeSteamEventsCatalog, String>),
    ImageLoaded {
        key: ImageKey,
        result: Result<DecodedImage, String>,
    },
    ShutdownComplete,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_state_default_has_zero_last_error_seq() {
        let state = AppState::default();
        assert!(state.last_error.is_none());
        assert_eq!(state.last_error_seq, 0);
    }

    #[test]
    fn sanitize_preferences_strips_all_secrets() {
        let prefs = AppPreferences {
            theme: "blue".to_string(),
            custom_background_data_url: Some("data:image/png;base64,AAAA".to_string()),
            steam_web_api_key: Some("api-secret".to_string()),
            steam_session_id_cookie: Some("session-secret".to_string()),
            steam_login_secure_cookie: Some("login-secret".to_string()),
            ..AppPreferences::default()
        };

        let sanitized = sanitize_preferences(&prefs);
        assert!(sanitized.steam_web_api_key.is_none());
        assert!(sanitized.steam_session_id_cookie.is_none());
        assert!(sanitized.steam_login_secure_cookie.is_none());
        assert_eq!(sanitized.theme, "blue");
        assert_eq!(
            sanitized.custom_background_data_url,
            Some("data:image/png;base64,AAAA".to_string())
        );
        // Original untouched.
        assert_eq!(prefs.steam_web_api_key.as_deref(), Some("api-secret"));
    }

    #[test]
    fn preferences_secret_flags_require_non_blank_values() {
        assert_eq!(
            preferences_secret_flags(&AppPreferences::default()),
            (false, false)
        );

        let prefs = AppPreferences {
            steam_web_api_key: Some("   ".to_string()),
            steam_session_id_cookie: Some("sid".to_string()),
            ..AppPreferences::default()
        };
        assert_eq!(preferences_secret_flags(&prefs), (false, false));

        let prefs = AppPreferences {
            steam_web_api_key: Some(" key ".to_string()),
            steam_session_id_cookie: Some("sid".to_string()),
            ..AppPreferences::default()
        };
        assert_eq!(preferences_secret_flags(&prefs), (true, false));

        let prefs = AppPreferences {
            steam_web_api_key: Some(" key ".to_string()),
            steam_session_id_cookie: Some("sid".to_string()),
            steam_login_secure_cookie: Some("secure".to_string()),
            ..AppPreferences::default()
        };
        assert_eq!(preferences_secret_flags(&prefs), (true, true));
    }

    #[test]
    fn apply_patch_sets_clears_and_preserves_nullable_fields() {
        let mut prefs = AppPreferences {
            steam_web_api_key: Some("old-key".to_string()),
            steam_session_id_cookie: Some("old-session".to_string()),
            discord_rpc_custom_state: Some("old-state".to_string()),
            discord_rpc_custom_app_id: Some(42),
            ..AppPreferences::default()
        };

        // None = preserve everything.
        apply_patch(&mut prefs, &PreferencesPatch::default());
        assert_eq!(prefs.steam_web_api_key.as_deref(), Some("old-key"));
        assert_eq!(
            prefs.steam_session_id_cookie.as_deref(),
            Some("old-session")
        );
        assert_eq!(prefs.discord_rpc_custom_state.as_deref(), Some("old-state"));
        assert_eq!(prefs.discord_rpc_custom_app_id, Some(42));

        // Some(Some(v)) sets trimmed values and blanks become None.
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                steam_web_api_key: Some(Some("  new-key  ".to_string())),
                steam_session_id_cookie: Some(Some("   ".to_string())),
                steam_login_secure_cookie: Some(Some("secure".to_string())),
                discord_rpc_custom_state: Some(Some("  New status ".to_string())),
                discord_rpc_client_id: Some(Some(" client-1 ".to_string())),
                discord_rpc_custom_app_id: Some(Some(77)),
                custom_background_data_url: Some(Some("file:/tmp/bg.png".to_string())),
                ..PreferencesPatch::default()
            },
        );
        assert_eq!(prefs.steam_web_api_key.as_deref(), Some("new-key"));
        assert_eq!(prefs.steam_session_id_cookie, None);
        assert_eq!(prefs.steam_login_secure_cookie.as_deref(), Some("secure"));
        assert_eq!(
            prefs.discord_rpc_custom_state.as_deref(),
            Some("New status")
        );
        assert_eq!(prefs.discord_rpc_client_id.as_deref(), Some("client-1"));
        assert_eq!(prefs.discord_rpc_custom_app_id, Some(77));
        assert_eq!(
            prefs.custom_background_data_url.as_deref(),
            Some("file:/tmp/bg.png")
        );

        // Some(None) clears nullable fields; Some(Some(blank)) also clears.
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                steam_web_api_key: Some(None),
                steam_login_secure_cookie: Some(Some("".to_string())),
                discord_rpc_custom_state: Some(None),
                discord_rpc_client_id: Some(Some("  ".to_string())),
                discord_rpc_custom_app_id: Some(None),
                custom_background_data_url: Some(None),
                ..PreferencesPatch::default()
            },
        );
        assert!(prefs.steam_web_api_key.is_none());
        assert!(prefs.steam_login_secure_cookie.is_none());
        assert!(prefs.discord_rpc_custom_state.is_none());
        assert!(prefs.discord_rpc_client_id.is_none());
        assert!(prefs.discord_rpc_custom_app_id.is_none());
        assert!(prefs.custom_background_data_url.is_none());

        // Non-positive Discord app id is treated as clear.
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                discord_rpc_custom_app_id: Some(Some(-5)),
                ..PreferencesPatch::default()
            },
        );
        assert!(prefs.discord_rpc_custom_app_id.is_none());
    }

    #[test]
    fn apply_patch_clamps_and_validates_values() {
        let mut prefs = AppPreferences::default();
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                language: Some("en-US".to_string()),
                theme: Some("aurora".to_string()),
                font: Some("inter".to_string()),
                card_style: Some("banner".to_string()),
                disable_tooltips: Some(true),
                close_to_tray: Some(false),
                start_minimized: Some(true),
                anti_away: Some(false),
                discord_rpc_enabled: Some(true),
                discord_rpc_mode: Some("custom".to_string()),
                discord_rpc_show_button: Some(false),
                ambient_force_motion: Some(false),
                ambient_intensity: Some(9.0),
                ambient_fps: Some(999),
                ambient_interactive: Some(false),
                ..PreferencesPatch::default()
            },
        );
        assert_eq!(prefs.language, "en-US");
        assert_eq!(prefs.theme, "aurora");
        assert_eq!(prefs.font, "inter");
        assert_eq!(prefs.card_style, "banner");
        assert!(prefs.disable_tooltips);
        assert!(!prefs.close_to_tray);
        assert!(prefs.start_minimized);
        assert!(!prefs.anti_away);
        assert!(prefs.discord_rpc_enabled);
        assert_eq!(prefs.discord_rpc_mode, "custom");
        assert!(!prefs.discord_rpc_show_button);
        assert!(!prefs.ambient_force_motion);
        assert_eq!(prefs.ambient_intensity, 1.0);
        assert_eq!(prefs.ambient_fps, 60);
        assert!(!prefs.ambient_interactive);

        // Invalid enum-like values are ignored; negative intensity clamps to 0.
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                language: Some("fr-FR".to_string()),
                card_style: Some("weird".to_string()),
                discord_rpc_mode: Some("manual".to_string()),
                ambient_intensity: Some(-0.5),
                ambient_fps: Some(1),
                ..PreferencesPatch::default()
            },
        );
        assert_eq!(prefs.language, "en-US");
        assert_eq!(prefs.card_style, "banner");
        assert_eq!(prefs.discord_rpc_mode, "custom");
        assert_eq!(prefs.ambient_intensity, 0.0);
        assert_eq!(prefs.ambient_fps, 24);

        for (input, expected) in [
            (24, 24),
            (25, 24),
            (28, 30),
            (30, 30),
            (45, 30),
            (46, 60),
            (60, 60),
        ] {
            apply_patch(
                &mut prefs,
                &PreferencesPatch {
                    ambient_fps: Some(input),
                    ..PreferencesPatch::default()
                },
            );
            assert_eq!(prefs.ambient_fps, expected, "fps {input}");
        }

        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                ambient_intensity: Some(f64::NAN),
                ambient_fps: Some(30),
                ..PreferencesPatch::default()
            },
        );
        assert_eq!(prefs.ambient_intensity, 0.0);
        assert_eq!(prefs.ambient_fps, 30);

        // Non-blank valid language switches back, blank theme/font ignored.
        apply_patch(
            &mut prefs,
            &PreferencesPatch {
                language: Some("vi-VN".to_string()),
                theme: Some("   ".to_string()),
                font: Some("".to_string()),
                ..PreferencesPatch::default()
            },
        );
        assert_eq!(prefs.language, "vi-VN");
        assert_eq!(prefs.theme, "aurora");
        assert_eq!(prefs.font, "inter");
    }
}
