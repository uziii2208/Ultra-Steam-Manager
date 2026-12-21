//! Domain data models (accounts, games, preferences).
//!
//! Mirrors `backend/Models/ApiContracts.cs` and `src/types/api.ts`.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const AUTH_MODE_STEAMKIT: &str = "steamkit";
pub const AUTH_MODE_LOCAL: &str = "local";

/// Normalize a Steam persona state string to one of the canonical values.
pub fn normalize_persona_state(input: Option<&str>) -> &'static str {
    const STATES: [&str; 7] = [
        "Online",
        "Busy",
        "Away",
        "Snooze",
        "LookingToTrade",
        "LookingToPlay",
        "Invisible",
    ];

    let Some(raw) = input else {
        return "Online";
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Online";
    }
    for state in STATES {
        if state.eq_ignore_ascii_case(trimmed) {
            return state;
        }
    }
    "Online"
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountProfile {
    pub key: String,
    pub mode: String,
    pub steam_id: String,
    pub username: String,
    pub persona_name: String,
    pub avatar_url: Option<String>,
    pub persona_state: String,
    pub custom_status: Option<String>,
}

impl Default for AccountProfile {
    fn default() -> Self {
        Self {
            key: String::new(),
            mode: AUTH_MODE_STEAMKIT.to_string(),
            steam_id: String::new(),
            username: String::new(),
            persona_name: String::new(),
            avatar_url: None,
            persona_state: "Online".to_string(),
            custom_status: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSteamAccountCandidate {
    pub steam_id: String,
    pub account_name: String,
    pub persona_name: String,
    pub avatar_url: Option<String>,
    pub most_recent: bool,
    pub timestamp: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct QrSessionStartResponse {
    pub session_id: String,
    pub challenge_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QrSessionStatusDto {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub challenge_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Default for QrSessionStatusDto {
    fn default() -> Self {
        Self {
            state: "waiting".to_string(),
            challenge_url: None,
            account: None,
            message: None,
        }
    }
}

impl QrSessionStatusDto {
    pub fn waiting(challenge_url: impl Into<String>) -> Self {
        Self {
            state: "waiting".to_string(),
            challenge_url: Some(challenge_url.into()),
            account: None,
            message: None,
        }
    }

    pub fn scanned(challenge_url: impl Into<String>) -> Self {
        Self {
            state: "scanned".to_string(),
            challenge_url: Some(challenge_url.into()),
            account: None,
            message: None,
        }
    }

    pub fn approved(account: AccountProfile) -> Self {
        Self {
            state: "approved".to_string(),
            challenge_url: None,
            account: Some(account),
            message: None,
        }
    }

    pub fn expired(message: impl Into<String>) -> Self {
        Self {
            state: "expired".to_string(),
            challenge_url: None,
            account: None,
            message: Some(message.into()),
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            state: "error".to_string(),
            challenge_url: None,
            account: None,
            message: Some(message.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AuthenticatedLoginResponse {
    pub status: String,
    pub account: AccountProfile,
}

impl AuthenticatedLoginResponse {
    pub fn from_account(account: AccountProfile) -> Self {
        Self {
            status: "authenticated".to_string(),
            account,
        }
    }
}

impl From<AccountProfile> for AuthenticatedLoginResponse {
    fn from(account: AccountProfile) -> Self {
        Self::from_account(account)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GuardRequiredLoginResponse {
    pub status: String,
    pub pending_id: String,
    pub guard_kind: String,
    pub hint: Option<String>,
}

impl GuardRequiredLoginResponse {
    pub fn create(
        pending_id: impl Into<String>,
        guard_kind: impl Into<String>,
        hint: Option<String>,
    ) -> Self {
        Self {
            status: "guard_required".to_string(),
            pending_id: pending_id.into(),
            guard_kind: guard_kind.into(),
            hint,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ErrorLoginResponse {
    pub status: String,
    pub message: String,
}

impl ErrorLoginResponse {
    pub fn create(message: impl Into<String>) -> Self {
        Self {
            status: "error".to_string(),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GameItem {
    pub app_id: i32,
    pub name: String,
    pub playtime_minutes: i32,
    pub last_played_unix: i64,
    pub achievements_unlocked: Option<i32>,
    pub achievements_total: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card_drops_remaining: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hero_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AchievementItem {
    pub id: String,
    pub bit_index: i32,
    pub stat_id: i32,
    pub name: String,
    pub description: String,
    pub icon_unlocked: String,
    pub icon_locked: String,
    pub achieved: bool,
    pub unlock_time_unix: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub global_percent: Option<f64>,
    pub hidden: bool,
    pub protected_by_server: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StatItem {
    pub id: String,
    pub stat_num: i32,
    pub name: String,
    pub kind: String,
    pub value: f64,
    pub increment_only: bool,
    pub protected_by_server: bool,
}

impl Default for StatItem {
    fn default() -> Self {
        Self {
            id: String::new(),
            stat_num: 0,
            name: String::new(),
            kind: "int".to_string(),
            value: 0.0,
            increment_only: false,
            protected_by_server: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GameSamData {
    pub app_id: i32,
    pub game_name: String,
    pub achievements: Vec<AchievementItem>,
    pub stats: Vec<StatItem>,
    pub source: String,
}

impl Default for GameSamData {
    fn default() -> Self {
        Self {
            app_id: 0,
            game_name: String::new(),
            achievements: Vec::new(),
            stats: Vec::new(),
            source: "steamkit_cm".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IdlingStatus {
    pub active_app_ids: Vec<i32>,
    pub current_batch_app_ids: Vec<i32>,
    pub batch_index: i32,
    pub batch_count: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_rotation_at_unix_ms: Option<i64>,
    pub is_cm_connected: bool,
    pub started_at_unix_ms: HashMap<i32, i64>,
    pub auto_idle_app_ids: Vec<i32>,
    pub auto_idle_enabled: bool,
}

impl Default for IdlingStatus {
    fn default() -> Self {
        Self {
            active_app_ids: Vec::new(),
            current_batch_app_ids: Vec::new(),
            batch_index: 1,
            batch_count: 1,
            next_rotation_at_unix_ms: None,
            is_cm_connected: false,
            started_at_unix_ms: HashMap::new(),
            auto_idle_app_ids: Vec::new(),
            auto_idle_enabled: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct QueuedGameRef {
    pub app_id: i32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct RecentUnlockItem {
    pub app_id: i32,
    pub game_name: String,
    pub achievement_id: String,
    pub achievement_name: String,
    pub icon_url: String,
    pub unlocked_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TimedUnlockerState {
    pub is_running: bool,
    pub started_at_ms: i64,
    pub interval_min_sec: i32,
    pub interval_max_sec: i32,
    pub idle_while_unlocking: bool,
    pub skip_hidden: bool,
    pub queue: Vec<QueuedGameRef>,
    pub current_app_id: Option<i32>,
    pub current_app_name: Option<String>,
    pub next_achievement_name: Option<String>,
    pub next_unlock_at_ms: Option<i64>,
    pub unlocked_this_session: i32,
    pub remaining_count: i32,
    pub recent_unlocks: Vec<RecentUnlockItem>,
}

impl Default for TimedUnlockerState {
    fn default() -> Self {
        Self {
            is_running: false,
            started_at_ms: 0,
            interval_min_sec: 30,
            interval_max_sec: 90,
            idle_while_unlocking: true,
            skip_hidden: false,
            queue: Vec::new(),
            current_app_id: None,
            current_app_name: None,
            next_achievement_name: None,
            next_unlock_at_ms: None,
            unlocked_this_session: 0,
            remaining_count: 0,
            recent_unlocks: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FarmerActiveGame {
    pub app_id: i32,
    pub name: String,
    pub drops_remaining: i32,
    pub initial_drops: i32,
    pub playtime_hours: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FarmerQueuedGame {
    pub app_id: i32,
    pub name: String,
    pub drops_remaining: i32,
    pub playtime_hours: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CardFarmerState {
    pub is_running: bool,
    pub started_at_ms: i64,
    pub has_community_cookies: bool,
    pub active_games: Vec<FarmerActiveGame>,
    pub queued_games: Vec<FarmerQueuedGame>,
    pub completed_games: Vec<QueuedGameRef>,
    pub cards_dropped_this_session: i32,
    pub next_check_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FreeSteamDealItem {
    pub app_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_app_id: Option<i32>,
    pub name: String,
    pub kind: String,
    pub item_type_label: String,
    pub short_description: String,
    pub publisher: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_price_formatted: Option<String>,
    pub final_price_formatted: String,
    pub discount_pct: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_to_keep_ends_unix: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub header_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover_url: Option<String>,
    pub store_url: String,
}

impl Default for FreeSteamDealItem {
    fn default() -> Self {
        Self {
            app_id: 0,
            package_id: None,
            parent_app_id: None,
            name: String::new(),
            kind: "giveaway".to_string(),
            item_type_label: "Game".to_string(),
            short_description: String::new(),
            publisher: String::new(),
            original_price_formatted: None,
            final_price_formatted: "0₫".to_string(),
            discount_pct: 0,
            free_to_keep_ends_unix: None,
            header_url: None,
            cover_url: None,
            store_url: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FreeSteamEventsCatalog {
    pub fetched_at_unix_ms: i64,
    pub giveaways: Vec<FreeSteamDealItem>,
    pub trending_free: Vec<FreeSteamDealItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DiscordRpcStatus {
    pub enabled: bool,
    pub connected: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_game_app_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_game_name: Option<String>,
    pub status_message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppPreferences {
    pub language: String,
    pub theme: String,
    pub font: String,
    pub card_style: String,
    pub custom_background_data_url: Option<String>,
    pub disable_tooltips: bool,
    pub close_to_tray: bool,
    pub start_minimized: bool,
    pub anti_away: bool,
    pub steam_web_api_key: Option<String>,
    pub steam_session_id_cookie: Option<String>,
    pub steam_login_secure_cookie: Option<String>,
    pub discord_rpc_enabled: bool,
    pub discord_rpc_mode: String,
    pub discord_rpc_custom_app_id: Option<i32>,
    pub discord_rpc_custom_state: Option<String>,
    pub discord_rpc_client_id: Option<String>,
    pub discord_rpc_show_button: bool,
    pub ambient_force_motion: bool,
    pub ambient_intensity: f64,
    pub ambient_fps: i32,
    pub ambient_interactive: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            language: "vi-VN".to_string(),
            theme: "default".to_string(),
            font: "beVietnamPro".to_string(),
            card_style: "cover".to_string(),
            custom_background_data_url: None,
            disable_tooltips: false,
            close_to_tray: true,
            start_minimized: false,
            anti_away: true,
            steam_web_api_key: None,
            steam_session_id_cookie: None,
            steam_login_secure_cookie: None,
            discord_rpc_enabled: false,
            discord_rpc_mode: "auto".to_string(),
            discord_rpc_custom_app_id: None,
            discord_rpc_custom_state: Some("Đang chơi trên Steam".to_string()),
            discord_rpc_client_id: None,
            discord_rpc_show_button: true,
            ambient_force_motion: true,
            ambient_intensity: 0.9,
            ambient_fps: 30,
            ambient_interactive: true,
        }
    }
}

fn trimmed_optional(value: Option<&Value>) -> Option<String> {
    let Some(Value::String(s)) = value else {
        return None;
    };
    let trimmed = s.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl AppPreferences {
    /// Apply a partial JSON patch using the same validation rules as the C# backend.
    pub fn apply_patch(&mut self, patch: &Value) {
        let Some(obj) = patch.as_object() else {
            return;
        };

        if let Some(Value::String(val)) = obj.get("language") {
            if val == "vi-VN" || val == "en-US" {
                self.language = val.clone();
            }
        }

        if let Some(Value::String(val)) = obj.get("theme") {
            self.theme = val.clone();
        }

        if let Some(Value::String(val)) = obj.get("font") {
            self.font = val.clone();
        }

        if let Some(Value::String(val)) = obj.get("cardStyle") {
            if val == "cover" || val == "banner" {
                self.card_style = val.clone();
            }
        }

        if let Some(bg) = obj.get("customBackgroundDataUrl") {
            self.custom_background_data_url = bg.as_str().map(ToString::to_string);
        }

        if let Some(Value::Bool(val)) = obj.get("disableTooltips") {
            self.disable_tooltips = *val;
        }

        if let Some(Value::Bool(val)) = obj.get("closeToTray") {
            self.close_to_tray = *val;
        }

        if let Some(Value::Bool(val)) = obj.get("startMinimized") {
            self.start_minimized = *val;
        }

        if let Some(Value::Bool(val)) = obj.get("antiAway") {
            self.anti_away = *val;
        }

        if let Some(value) = obj.get("steamWebApiKey") {
            self.steam_web_api_key = trimmed_optional(Some(value));
        }

        if let Some(value) = obj.get("steamSessionIdCookie") {
            self.steam_session_id_cookie = trimmed_optional(Some(value));
        }

        if let Some(value) = obj.get("steamLoginSecureCookie") {
            self.steam_login_secure_cookie = trimmed_optional(Some(value));
        }

        if let Some(Value::Bool(val)) = obj.get("discordRpcEnabled") {
            self.discord_rpc_enabled = *val;
        }

        if let Some(Value::String(val)) = obj.get("discordRpcMode") {
            if val == "auto" || val == "custom" {
                self.discord_rpc_mode = val.clone();
            }
        }

        if let Some(value) = obj.get("discordRpcCustomAppId") {
            self.discord_rpc_custom_app_id = value
                .as_i64()
                .and_then(|aid| i32::try_from(aid).ok())
                .filter(|aid| *aid > 0);
        }

        if let Some(value) = obj.get("discordRpcCustomState") {
            self.discord_rpc_custom_state = trimmed_optional(Some(value));
        }

        if let Some(value) = obj.get("discordRpcClientId") {
            self.discord_rpc_client_id = trimmed_optional(Some(value));
        }

        if let Some(Value::Bool(val)) = obj.get("discordRpcShowButton") {
            self.discord_rpc_show_button = *val;
        }

        if let Some(Value::Bool(val)) = obj.get("ambientForceMotion") {
            self.ambient_force_motion = *val;
        }

        if let Some(value) = obj.get("ambientIntensity") {
            if let Some(val) = value.as_f64() {
                if val.is_finite() {
                    self.ambient_intensity = val.clamp(0.15, 1.5);
                }
            }
        }

        if let Some(value) = obj.get("ambientFps") {
            if let Some(fps) = value.as_i64().and_then(|fps| i32::try_from(fps).ok()) {
                self.ambient_fps = fps.clamp(12, 60);
            } else if let Some(fps) = value.as_f64() {
                if fps.is_finite() {
                    self.ambient_fps = fps.round_ties_even().clamp(12.0, 60.0) as i32;
                }
            }
        }

        if let Some(Value::Bool(val)) = obj.get("ambientInteractive") {
            self.ambient_interactive = *val;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineBootstrapState {
    pub engine_version: String,
    pub is_desktop_web_view: bool,
    pub is_steam_installed: bool,
    pub is_steam_running: bool,
    pub active_account: Option<AccountProfile>,
    pub saved_accounts: Vec<AccountProfile>,
    pub preferences: AppPreferences,
    pub idling: IdlingStatus,
    pub favorites: Vec<i32>,
    pub timed_unlocker: TimedUnlockerState,
    pub card_farmer: CardFarmerState,
    pub discord_rpc: DiscordRpcStatus,
    pub free_giveaway_count: i32,
}

impl Default for EngineBootstrapState {
    fn default() -> Self {
        Self {
            engine_version: "Open Beta Version".to_string(),
            is_desktop_web_view: false,
            is_steam_installed: false,
            is_steam_running: false,
            active_account: None,
            saved_accounts: Vec::new(),
            preferences: AppPreferences::default(),
            idling: IdlingStatus::default(),
            favorites: Vec::new(),
            timed_unlocker: TimedUnlockerState::default(),
            card_farmer: CardFarmerState::default(),
            discord_rpc: DiscordRpcStatus::default(),
            free_giveaway_count: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FreeClaimRequest {
    pub app_id: i32,
    pub parent_app_id: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LocalSelectRequest {
    pub steam_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CredentialsLoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GuardCodeRequest {
    pub pending_id: String,
    pub code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountKeyRequest {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PresenceUpdateRequest {
    pub persona_state: String,
    pub custom_status: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppIdRequest {
    pub app_id: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AppIdListRequest {
    pub app_ids: Option<Vec<i32>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AutoIdleListRequest {
    pub app_ids: Option<Vec<i32>>,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SamAchievementsUpdateRequest {
    pub unlock_ids: Option<Vec<String>>,
    pub lock_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SamStatMutation {
    pub id: String,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SamStatsUpdateRequest {
    pub updates: Option<Vec<SamStatMutation>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TimedUnlockerConfigRequest {
    pub queue: Option<Vec<QueuedGameRef>>,
    pub interval_min_sec: i32,
    pub interval_max_sec: i32,
    pub idle_while_unlocking: bool,
    pub skip_hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowStateResponse {
    pub is_desktop: bool,
    pub is_maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WindowMaximizeResponse {
    pub is_maximized: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preferences_defaults_match_contract() {
        let p = AppPreferences::default();
        assert_eq!(p.language, "vi-VN");
        assert_eq!(p.theme, "default");
        assert_eq!(p.font, "beVietnamPro");
        assert_eq!(p.card_style, "cover");
        assert!(p.close_to_tray && p.anti_away && p.ambient_force_motion && p.ambient_interactive);
        assert!(!p.start_minimized && !p.discord_rpc_enabled && !p.disable_tooltips);
        assert_eq!(p.discord_rpc_mode, "auto");
        assert_eq!(
            p.discord_rpc_custom_state.as_deref(),
            Some("Đang chơi trên Steam")
        );
        assert!(p.discord_rpc_show_button);
        assert_eq!(p.ambient_intensity, 0.9);
        assert_eq!(p.ambient_fps, 30);
        assert!(p.steam_web_api_key.is_none());
    }

    #[test]
    fn preferences_patch_validates_and_clamps() {
        let mut p = AppPreferences::default();
        p.apply_patch(&json!({
            "language": "en-US", "theme": "aurora", "font": "inter",
            "cardStyle": "banner", "closeToTray": false, "antiAway": "yes",
            "steamWebApiKey": "  abc  ", "steamSessionIdCookie": "   ",
            "discordRpcEnabled": true, "discordRpcMode": "custom",
            "discordRpcCustomAppId": -5, "discordRpcCustomState": "  hi  ",
            "ambientIntensity": 9.0, "ambientFps": 100.4, "ambientInteractive": false,
            "unknownField": 123
        }));
        assert_eq!(p.language, "en-US");
        assert_eq!(p.theme, "aurora");
        assert_eq!(p.font, "inter");
        assert_eq!(p.card_style, "banner");
        assert!(!p.close_to_tray);
        assert!(p.anti_away); // wrong type ignored
        assert_eq!(p.steam_web_api_key.as_deref(), Some("abc"));
        assert_eq!(p.steam_session_id_cookie, None);
        assert!(p.discord_rpc_enabled);
        assert_eq!(p.discord_rpc_mode, "custom");
        assert_eq!(p.discord_rpc_custom_app_id, None);
        assert_eq!(p.discord_rpc_custom_state.as_deref(), Some("hi"));
        assert_eq!(p.ambient_intensity, 1.5);
        assert_eq!(p.ambient_fps, 60);
        assert!(!p.ambient_interactive);

        p.apply_patch(&json!({"language": "fr-FR", "cardStyle": "weird", "ambientIntensity": 0.01, "ambientFps": 3}));
        assert_eq!(p.language, "en-US");
        assert_eq!(p.card_style, "banner");
        assert_eq!(p.ambient_intensity, 0.15);
        assert_eq!(p.ambient_fps, 12);
    }

    #[test]
    fn dto_field_names_are_camel_case() {
        let item = GameItem {
            app_id: 730,
            name: "CS2".into(),
            playtime_minutes: 10,
            last_played_unix: 99,
            achievements_unlocked: Some(1),
            achievements_total: Some(2),
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        };
        let v = serde_json::to_value(&item).unwrap();
        assert_eq!(v["appId"], 730);
        assert_eq!(v["playtimeMinutes"], 10);
        assert!(v.get("achievementsUnlocked").is_some());
        let ach: AchievementItem = serde_json::from_value(json!({
            "id": "A1", "bitIndex": 3, "statId": 12, "name": "N", "description": "D",
            "iconUnlocked": "u", "iconLocked": "l", "achieved": true, "unlockTimeUnix": 5,
            "hidden": false, "protectedByServer": true
        }))
        .unwrap();
        assert_eq!(ach.bit_index, 3);
        assert!(ach.global_percent.is_none());
        assert!(ach.protected_by_server);
    }

    #[test]
    fn persona_normalization() {
        assert_eq!(normalize_persona_state(None), "Online");
        assert_eq!(normalize_persona_state(Some(" busy ")), "Busy");
        assert_eq!(
            normalize_persona_state(Some("lookingtoplay")),
            "LookingToPlay"
        );
        assert_eq!(normalize_persona_state(Some("nope")), "Online");
    }
}
