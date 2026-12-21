//! Persistent JSON storage for preferences and sessions.
//!
//! Writes are atomic (temp file in the same directory + rename), and secrets
//! are encrypted at rest via [`SecretVault`] with an `enc:v1:` prefix.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::models::{
    normalize_persona_state, AccountProfile, AppPreferences, GameItem, QueuedGameRef,
    AUTH_MODE_STEAMKIT,
};
use crate::secrets::{SecretVault, VaultError};

const ENC_PREFIX: &str = "enc:v1:";
const PREFERENCES_FILE: &str = "preferences.json";
const SESSIONS_FILE: &str = "sessions.json";
const USER_LISTS_FILE: &str = "user_lists.json";
const CACHE_DIR: &str = "cache";
const DATA_DIR_NAME: &str = "ultra-steam-manager";

/// Directory where the application stores preferences and session data.
///
/// Precedence: `USM_DATA_DIR` → `$XDG_DATA_HOME/ultra-steam-manager` →
/// `$HOME/.local/share/ultra-steam-manager` → `./.ultra-steam-manager`.
pub fn default_data_dir() -> PathBuf {
    default_data_dir_from(|key| std::env::var(key).ok())
}

fn default_data_dir_from(get: impl Fn(&str) -> Option<String>) -> PathBuf {
    let non_empty = |key: &str| -> Option<String> {
        get(key)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };

    if let Some(dir) = non_empty("USM_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(xdg) = non_empty("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join(DATA_DIR_NAME);
    }
    if let Some(home) = non_empty("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(DATA_DIR_NAME);
    }
    PathBuf::from(".").join(".ultra-steam-manager")
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("JSON error: {0}")]
    Json(String),
    #[error("vault error: {0}")]
    Vault(#[from] VaultError),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredAccountRecord {
    pub key: String,
    pub mode: String,
    pub steam_id: String,
    pub username: String,
    pub persona_name: String,
    pub avatar_url: Option<String>,
    pub persona_state: String,
    pub custom_status: Option<String>,
    pub encrypted_refresh_token_base64: Option<String>,
    pub last_used_unix_ms: i64,
}

impl Default for StoredAccountRecord {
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
            encrypted_refresh_token_base64: None,
            last_used_unix_ms: 0,
        }
    }
}

impl StoredAccountRecord {
    pub fn to_profile(&self) -> AccountProfile {
        let persona_name = if self.persona_name.trim().is_empty() {
            self.username.clone()
        } else {
            self.persona_name.clone()
        };
        AccountProfile {
            key: self.key.clone(),
            mode: self.mode.clone(),
            steam_id: self.steam_id.clone(),
            username: self.username.clone(),
            persona_name,
            avatar_url: self.avatar_url.clone(),
            persona_state: normalize_persona_state(Some(&self.persona_state)).to_string(),
            custom_status: self.custom_status.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredSessionsDocument {
    pub active_account_key: Option<String>,
    pub accounts: Vec<StoredAccountRecord>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredTimedUnlockerSettings {
    pub interval_min_sec: i32,
    pub interval_max_sec: i32,
    pub idle_while_unlocking: bool,
    pub skip_hidden: bool,
    pub queue: Vec<QueuedGameRef>,
}

impl Default for StoredTimedUnlockerSettings {
    fn default() -> Self {
        Self {
            interval_min_sec: 30,
            interval_max_sec: 90,
            idle_while_unlocking: true,
            skip_hidden: false,
            queue: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredUserListsDocument {
    pub favorites: Vec<i32>,
    pub auto_idle_app_ids: Vec<i32>,
    pub auto_idle_enabled: bool,
    pub timed_unlocker: StoredTimedUnlockerSettings,
}

/// On-disk representation of [`AppPreferences`] where secret fields hold
/// `enc:v1:<vault.encrypt(...)>` values instead of plaintext.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct StoredPreferences {
    language: String,
    theme: String,
    font: String,
    card_style: String,
    custom_background_data_url: Option<String>,
    disable_tooltips: bool,
    close_to_tray: bool,
    start_minimized: bool,
    anti_away: bool,
    steam_web_api_key: Option<String>,
    steam_session_id_cookie: Option<String>,
    steam_login_secure_cookie: Option<String>,
    discord_rpc_enabled: bool,
    discord_rpc_mode: String,
    discord_rpc_custom_app_id: Option<i32>,
    discord_rpc_custom_state: Option<String>,
    discord_rpc_client_id: Option<String>,
    discord_rpc_show_button: bool,
    ambient_force_motion: bool,
    ambient_intensity: f64,
    ambient_fps: i32,
    ambient_interactive: bool,
}

impl Default for StoredPreferences {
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

impl StoredPreferences {
    fn from_preferences(prefs: &AppPreferences, vault: &SecretVault) -> Result<Self, StorageError> {
        Ok(Self {
            language: prefs.language.clone(),
            theme: prefs.theme.clone(),
            font: prefs.font.clone(),
            card_style: prefs.card_style.clone(),
            custom_background_data_url: prefs.custom_background_data_url.clone(),
            disable_tooltips: prefs.disable_tooltips,
            close_to_tray: prefs.close_to_tray,
            start_minimized: prefs.start_minimized,
            anti_away: prefs.anti_away,
            steam_web_api_key: encrypt_optional(prefs.steam_web_api_key.as_deref(), vault)?,
            steam_session_id_cookie: encrypt_optional(
                prefs.steam_session_id_cookie.as_deref(),
                vault,
            )?,
            steam_login_secure_cookie: encrypt_optional(
                prefs.steam_login_secure_cookie.as_deref(),
                vault,
            )?,
            discord_rpc_enabled: prefs.discord_rpc_enabled,
            discord_rpc_mode: prefs.discord_rpc_mode.clone(),
            discord_rpc_custom_app_id: prefs.discord_rpc_custom_app_id,
            discord_rpc_custom_state: prefs.discord_rpc_custom_state.clone(),
            discord_rpc_client_id: prefs.discord_rpc_client_id.clone(),
            discord_rpc_show_button: prefs.discord_rpc_show_button,
            ambient_force_motion: prefs.ambient_force_motion,
            ambient_intensity: prefs.ambient_intensity,
            ambient_fps: prefs.ambient_fps,
            ambient_interactive: prefs.ambient_interactive,
        })
    }

    fn into_preferences(self, vault: &SecretVault) -> AppPreferences {
        AppPreferences {
            language: self.language,
            theme: self.theme,
            font: self.font,
            card_style: self.card_style,
            custom_background_data_url: self.custom_background_data_url,
            disable_tooltips: self.disable_tooltips,
            close_to_tray: self.close_to_tray,
            start_minimized: self.start_minimized,
            anti_away: self.anti_away,
            steam_web_api_key: decrypt_optional(self.steam_web_api_key, vault),
            steam_session_id_cookie: decrypt_optional(self.steam_session_id_cookie, vault),
            steam_login_secure_cookie: decrypt_optional(self.steam_login_secure_cookie, vault),
            discord_rpc_enabled: self.discord_rpc_enabled,
            discord_rpc_mode: self.discord_rpc_mode,
            discord_rpc_custom_app_id: self.discord_rpc_custom_app_id,
            discord_rpc_custom_state: self.discord_rpc_custom_state,
            discord_rpc_client_id: self.discord_rpc_client_id,
            discord_rpc_show_button: self.discord_rpc_show_button,
            ambient_force_motion: self.ambient_force_motion,
            ambient_intensity: self.ambient_intensity,
            ambient_fps: self.ambient_fps,
            ambient_interactive: self.ambient_interactive,
        }
    }
}

fn encrypt_optional(
    value: Option<&str>,
    vault: &SecretVault,
) -> Result<Option<String>, StorageError> {
    match value {
        Some(plain) => {
            let ciphertext = vault.encrypt(plain)?;
            Ok(Some(format!("{ENC_PREFIX}{ciphertext}")))
        }
        None => Ok(None),
    }
}

fn decrypt_optional(value: Option<String>, vault: &SecretVault) -> Option<String> {
    let raw = value?;
    match raw.strip_prefix(ENC_PREFIX) {
        Some(ciphertext) => vault.decrypt(ciphertext).ok(),
        None => Some(raw),
    }
}

struct StorageState {
    preferences: AppPreferences,
    sessions: StoredSessionsDocument,
    user_lists: StoredUserListsDocument,
}

pub struct Storage {
    root: PathBuf,
    vault: Arc<SecretVault>,
    state: Mutex<StorageState>,
}

impl Storage {
    pub fn new(root: PathBuf, vault: Arc<SecretVault>) -> Result<Self, StorageError> {
        fs::create_dir_all(&root).map_err(io_error)?;
        fs::create_dir_all(root.join(CACHE_DIR)).map_err(io_error)?;

        let preferences = load_preferences(&root.join(PREFERENCES_FILE), &vault)?;
        let sessions = load_sessions(&root.join(SESSIONS_FILE))?;
        let user_lists = load_user_lists(&root.join(USER_LISTS_FILE))?;

        Ok(Self {
            root,
            vault,
            state: Mutex::new(StorageState {
                preferences,
                sessions,
                user_lists,
            }),
        })
    }

    pub fn root_dir(&self) -> &Path {
        &self.root
    }

    fn lock_state(&self) -> MutexGuard<'_, StorageState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save_preferences_snapshot(&self, prefs: &AppPreferences) -> Result<(), StorageError> {
        let stored = StoredPreferences::from_preferences(prefs, &self.vault)?;
        write_json(&self.root.join(PREFERENCES_FILE), &stored, true)
    }

    fn save_sessions_snapshot(
        &self,
        sessions: &StoredSessionsDocument,
    ) -> Result<(), StorageError> {
        write_json(&self.root.join(SESSIONS_FILE), sessions, true)
    }

    fn save_user_lists_snapshot(
        &self,
        lists: &StoredUserListsDocument,
    ) -> Result<(), StorageError> {
        write_json(&self.root.join(USER_LISTS_FILE), lists, true)
    }

    pub fn get_preferences(&self) -> AppPreferences {
        self.lock_state().preferences.clone()
    }

    pub fn update_preferences(
        &self,
        f: impl FnOnce(&mut AppPreferences),
    ) -> Result<AppPreferences, StorageError> {
        let mut state = self.lock_state();
        let mut next = state.preferences.clone();
        f(&mut next);
        self.save_preferences_snapshot(&next)?;
        state.preferences = next.clone();
        Ok(next)
    }

    pub fn saved_account_profiles(&self) -> Vec<AccountProfile> {
        let state = self.lock_state();
        let mut records = state.sessions.accounts.clone();
        records.sort_by_key(|record| std::cmp::Reverse(record.last_used_unix_ms));
        records
            .iter()
            .map(StoredAccountRecord::to_profile)
            .collect()
    }

    pub fn active_account_key(&self) -> Option<String> {
        self.lock_state().sessions.active_account_key.clone()
    }

    pub fn find_record(&self, key: &str) -> Option<StoredAccountRecord> {
        self.lock_state()
            .sessions
            .accounts
            .iter()
            .find(|record| record.key.eq_ignore_ascii_case(key))
            .cloned()
    }

    pub fn upsert_account(
        &self,
        profile: &AccountProfile,
        plain_refresh_token: Option<&str>,
    ) -> Result<AccountProfile, StorageError> {
        let mut state = self.lock_state();
        let mut next = state.sessions.clone();
        let existing_idx = next
            .accounts
            .iter()
            .position(|record| record.key.eq_ignore_ascii_case(&profile.key));

        let (existing_avatar, existing_token) = match existing_idx {
            Some(idx) => (
                next.accounts[idx].avatar_url.clone(),
                next.accounts[idx].encrypted_refresh_token_base64.clone(),
            ),
            None => (None, None),
        };

        let avatar_url = profile.avatar_url.clone().or(existing_avatar);
        let encrypted_token = match plain_refresh_token {
            Some(token) => encrypt_optional(Some(token), &self.vault)?,
            None => existing_token,
        };

        let record = StoredAccountRecord {
            key: profile.key.clone(),
            mode: profile.mode.clone(),
            steam_id: profile.steam_id.clone(),
            username: profile.username.clone(),
            persona_name: profile.persona_name.clone(),
            avatar_url,
            persona_state: profile.persona_state.clone(),
            custom_status: profile.custom_status.clone(),
            encrypted_refresh_token_base64: encrypted_token,
            last_used_unix_ms: now_unix_ms(),
        };

        match existing_idx {
            Some(idx) => next.accounts[idx] = record.clone(),
            None => next.accounts.push(record.clone()),
        }
        next.active_account_key = Some(record.key.clone());

        self.save_sessions_snapshot(&next)?;
        state.sessions = next;
        Ok(record.to_profile())
    }

    pub fn set_active_account_key(&self, key: Option<&str>) -> Result<(), StorageError> {
        let mut state = self.lock_state();
        let mut next = state.sessions.clone();
        next.active_account_key = key.map(ToString::to_string);
        self.save_sessions_snapshot(&next)?;
        state.sessions = next;
        Ok(())
    }

    pub fn remove_account(&self, key: &str) -> Result<(), StorageError> {
        let mut state = self.lock_state();
        let mut next = state.sessions.clone();
        let before = next.accounts.len();
        next.accounts
            .retain(|record| !record.key.eq_ignore_ascii_case(key));
        if next.accounts.len() == before {
            return Ok(());
        }

        let removed_active = next
            .active_account_key
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(key));
        if removed_active {
            let replacement = next
                .accounts
                .iter()
                .max_by_key(|record| record.last_used_unix_ms)
                .map(|record| record.key.clone());
            next.active_account_key = replacement;
        }

        self.save_sessions_snapshot(&next)?;
        state.sessions = next;
        Ok(())
    }

    pub fn decrypt_refresh_token(&self, record: &StoredAccountRecord) -> Option<String> {
        let raw = record.encrypted_refresh_token_base64.as_deref()?;
        let ciphertext = raw.strip_prefix(ENC_PREFIX).unwrap_or(raw);
        self.vault.decrypt(ciphertext).ok()
    }

    pub fn favorites(&self) -> Vec<i32> {
        self.lock_state().user_lists.favorites.clone()
    }

    pub fn toggle_favorite(&self, app_id: i32) -> Result<Vec<i32>, StorageError> {
        let mut state = self.lock_state();
        let mut next = state.user_lists.clone();
        if let Some(pos) = next.favorites.iter().position(|&id| id == app_id) {
            next.favorites.remove(pos);
        } else {
            next.favorites.push(app_id);
        }
        let result = next.favorites.clone();
        self.save_user_lists_snapshot(&next)?;
        state.user_lists = next;
        Ok(result)
    }

    pub fn auto_idle_config(&self) -> (Vec<i32>, bool) {
        let state = self.lock_state();
        (
            state.user_lists.auto_idle_app_ids.clone(),
            state.user_lists.auto_idle_enabled,
        )
    }

    pub fn set_auto_idle_config(&self, app_ids: &[i32], enabled: bool) -> Result<(), StorageError> {
        let mut state = self.lock_state();
        let mut next = state.user_lists.clone();
        let mut filtered = Vec::new();
        for &app_id in app_ids {
            if app_id > 0 && !filtered.contains(&app_id) {
                filtered.push(app_id);
            }
        }
        next.auto_idle_app_ids = filtered;
        next.auto_idle_enabled = enabled;
        self.save_user_lists_snapshot(&next)?;
        state.user_lists = next;
        Ok(())
    }

    pub fn timed_unlocker_settings(&self) -> StoredTimedUnlockerSettings {
        self.lock_state().user_lists.timed_unlocker.clone()
    }

    pub fn save_timed_unlocker_settings(
        &self,
        settings: &StoredTimedUnlockerSettings,
    ) -> Result<(), StorageError> {
        let mut state = self.lock_state();
        let mut next = state.user_lists.clone();
        let mut clamped = settings.clone();
        clamped.interval_min_sec = clamped.interval_min_sec.max(5);
        clamped.interval_max_sec = clamped.interval_max_sec.max(clamped.interval_min_sec);
        next.timed_unlocker = clamped;
        self.save_user_lists_snapshot(&next)?;
        state.user_lists = next;
        Ok(())
    }

    fn cache_path(&self, steam_id: &str) -> PathBuf {
        let safe: String = steam_id
            .chars()
            .filter(|ch| ch.is_ascii_alphanumeric())
            .collect();
        self.root.join(CACHE_DIR).join(format!("games_{safe}.json"))
    }

    pub fn load_cached_games(&self, steam_id: &str) -> Option<Vec<GameItem>> {
        let bytes = fs::read(self.cache_path(steam_id)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn save_cached_games(
        &self,
        steam_id: &str,
        games: &[GameItem],
    ) -> Result<(), StorageError> {
        write_json(&self.cache_path(steam_id), &games, false)
    }
}

fn io_error(err: std::io::Error) -> StorageError {
    StorageError::Io(err.to_string())
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

fn serialize_json<T: Serialize>(value: &T, pretty: bool) -> Result<Vec<u8>, StorageError> {
    let result = if pretty {
        serde_json::to_vec_pretty(value)
    } else {
        serde_json::to_vec(value)
    };
    result.map_err(|err| StorageError::Json(err.to_string()))
}

fn write_json<T: Serialize>(path: &Path, value: &T, pretty: bool) -> Result<(), StorageError> {
    let bytes = serialize_json(value, pretty)?;
    save_atomic(path, &bytes)
}

/// Read a JSON file as a generic value.
///
/// Returns `Ok(None)` when the file is missing or contains syntactically
/// invalid JSON (so callers can rewrite fresh defaults). Valid JSON that has
/// the wrong shape is still returned and handled field-by-field by callers.
fn read_json_value(path: &Path) -> Result<Option<serde_json::Value>, StorageError> {
    match fs::read(path) {
        Ok(bytes) => match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(value) => Ok(Some(value)),
            Err(_) => Ok(None),
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_error(err)),
    }
}

fn write_fresh_default<T: Serialize>(path: &Path, default_value: &T) -> Result<(), StorageError> {
    write_json(path, default_value, true)
}

fn apply_json_field<T: DeserializeOwned>(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
    target: &mut T,
) {
    let Some(value) = obj.get(key) else {
        return;
    };
    if let Ok(parsed) = serde_json::from_value::<T>(value.clone()) {
        *target = parsed;
    }
}

fn load_preferences(path: &Path, vault: &SecretVault) -> Result<AppPreferences, StorageError> {
    let Some(value) = read_json_value(path)? else {
        write_fresh_default(path, &StoredPreferences::default())?;
        return Ok(AppPreferences::default());
    };
    let Some(obj) = value.as_object() else {
        return Ok(AppPreferences::default());
    };
    Ok(parse_stored_preferences(obj).into_preferences(vault))
}

fn parse_stored_preferences(obj: &serde_json::Map<String, serde_json::Value>) -> StoredPreferences {
    let mut stored = StoredPreferences::default();
    apply_json_field(obj, "language", &mut stored.language);
    apply_json_field(obj, "theme", &mut stored.theme);
    apply_json_field(obj, "font", &mut stored.font);
    apply_json_field(obj, "cardStyle", &mut stored.card_style);
    apply_json_field(
        obj,
        "customBackgroundDataUrl",
        &mut stored.custom_background_data_url,
    );
    apply_json_field(obj, "disableTooltips", &mut stored.disable_tooltips);
    apply_json_field(obj, "closeToTray", &mut stored.close_to_tray);
    apply_json_field(obj, "startMinimized", &mut stored.start_minimized);
    apply_json_field(obj, "antiAway", &mut stored.anti_away);
    apply_json_field(obj, "steamWebApiKey", &mut stored.steam_web_api_key);
    apply_json_field(
        obj,
        "steamSessionIdCookie",
        &mut stored.steam_session_id_cookie,
    );
    apply_json_field(
        obj,
        "steamLoginSecureCookie",
        &mut stored.steam_login_secure_cookie,
    );
    apply_json_field(obj, "discordRpcEnabled", &mut stored.discord_rpc_enabled);
    apply_json_field(obj, "discordRpcMode", &mut stored.discord_rpc_mode);
    apply_json_field(
        obj,
        "discordRpcCustomAppId",
        &mut stored.discord_rpc_custom_app_id,
    );
    apply_json_field(
        obj,
        "discordRpcCustomState",
        &mut stored.discord_rpc_custom_state,
    );
    apply_json_field(obj, "discordRpcClientId", &mut stored.discord_rpc_client_id);
    apply_json_field(
        obj,
        "discordRpcShowButton",
        &mut stored.discord_rpc_show_button,
    );
    apply_json_field(obj, "ambientForceMotion", &mut stored.ambient_force_motion);
    apply_json_field(obj, "ambientIntensity", &mut stored.ambient_intensity);
    apply_json_field(obj, "ambientFps", &mut stored.ambient_fps);
    apply_json_field(obj, "ambientInteractive", &mut stored.ambient_interactive);
    stored
}

fn load_sessions(path: &Path) -> Result<StoredSessionsDocument, StorageError> {
    let Some(value) = read_json_value(path)? else {
        write_fresh_default(path, &StoredSessionsDocument::default())?;
        return Ok(StoredSessionsDocument::default());
    };
    let mut document = StoredSessionsDocument::default();
    let Some(obj) = value.as_object() else {
        return Ok(document);
    };
    document.active_account_key = obj
        .get("activeAccountKey")
        .and_then(serde_json::Value::as_str)
        .map(ToString::to_string);
    if let Some(serde_json::Value::Array(entries)) = obj.get("accounts") {
        document.accounts = entries
            .iter()
            .filter_map(|entry| serde_json::from_value::<StoredAccountRecord>(entry.clone()).ok())
            .collect();
    }
    Ok(document)
}

fn parse_int_array(value: Option<&serde_json::Value>) -> Vec<i32> {
    let Some(serde_json::Value::Array(items)) = value else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| i32::try_from(item.as_i64()?).ok())
        .collect()
}

fn load_user_lists(path: &Path) -> Result<StoredUserListsDocument, StorageError> {
    let Some(value) = read_json_value(path)? else {
        write_fresh_default(path, &StoredUserListsDocument::default())?;
        return Ok(StoredUserListsDocument::default());
    };
    let mut document = StoredUserListsDocument::default();
    let Some(obj) = value.as_object() else {
        return Ok(document);
    };
    document.favorites = parse_int_array(obj.get("favorites"));
    document.auto_idle_app_ids = parse_int_array(obj.get("autoIdleAppIds"));
    apply_json_field(obj, "autoIdleEnabled", &mut document.auto_idle_enabled);
    if let Some(serde_json::Value::Object(tu)) = obj.get("timedUnlocker") {
        apply_json_field(
            tu,
            "intervalMinSec",
            &mut document.timed_unlocker.interval_min_sec,
        );
        apply_json_field(
            tu,
            "intervalMaxSec",
            &mut document.timed_unlocker.interval_max_sec,
        );
        apply_json_field(
            tu,
            "idleWhileUnlocking",
            &mut document.timed_unlocker.idle_while_unlocking,
        );
        apply_json_field(tu, "skipHidden", &mut document.timed_unlocker.skip_hidden);
        if let Some(serde_json::Value::Array(entries)) = tu.get("queue") {
            document.timed_unlocker.queue = entries
                .iter()
                .filter_map(|entry| serde_json::from_value::<QueuedGameRef>(entry.clone()).ok())
                .collect();
        }
    }
    Ok(document)
}

fn random_hex(byte_len: usize) -> Result<String, StorageError> {
    let mut bytes = vec![0u8; byte_len];
    getrandom::fill(&mut bytes)
        .map_err(|_| StorageError::Io("failed to generate random temp suffix".to_string()))?;
    let mut out = String::with_capacity(byte_len * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}

fn save_atomic(path: &Path, bytes: &[u8]) -> Result<(), StorageError> {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| StorageError::Io(format!("invalid target path: {}", path.display())))?;
    let suffix = random_hex(8)?;
    let temp_path = path.with_file_name(format!(".{file_name}.tmp-{suffix}"));

    let write_result: std::io::Result<()> = (|| {
        let mut file = fs::File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(io_error(err));
    }

    if let Err(err) = fs::rename(&temp_path, path) {
        let _ = fs::remove_file(&temp_path);
        return Err(io_error(err));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{AccountProfile, GameItem, QueuedGameRef};
    use crate::secrets::SecretVault;
    use std::sync::Arc;

    fn store() -> (tempfile::TempDir, Storage) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([9u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();
        (dir, s)
    }

    #[test]
    fn secrets_never_written_in_plaintext_and_roundtrip() {
        let (dir, s) = store();
        s.update_preferences(|p| {
            p.steam_web_api_key = Some("APIKEY-SECRET".into());
            p.steam_session_id_cookie = Some("SID-SECRET".into());
            p.steam_login_secure_cookie = Some("LOGIN-SECRET".into());
            p.language = "en-US".into();
        })
        .unwrap();
        let profile = AccountProfile {
            key: "steamkit:76561198000000000".into(),
            mode: "steamkit".into(),
            steam_id: "76561198000000000".into(),
            username: "u".into(),
            persona_name: "P".into(),
            avatar_url: None,
            persona_state: "Online".into(),
            custom_status: None,
        };
        s.upsert_account(&profile, Some("REFRESH-SECRET")).unwrap();

        for name in ["preferences.json", "sessions.json"] {
            let raw = std::fs::read_to_string(dir.path().join(name)).unwrap();
            assert!(
                !raw.contains("SECRET"),
                "plaintext secret leaked in {name}: {raw}"
            );
        }
        let prefs_raw = std::fs::read_to_string(dir.path().join("preferences.json")).unwrap();
        assert!(prefs_raw.contains("enc:v1:"));

        let vault = Arc::new(SecretVault::from_key([9u8; 32]));
        let reloaded = Storage::new(dir.path().to_path_buf(), vault).unwrap();
        let p = reloaded.get_preferences();
        assert_eq!(p.steam_web_api_key.as_deref(), Some("APIKEY-SECRET"));
        assert_eq!(p.steam_session_id_cookie.as_deref(), Some("SID-SECRET"));
        assert_eq!(p.language, "en-US");
        let rec = reloaded.find_record("STEAMKIT:76561198000000000").unwrap();
        assert_eq!(
            reloaded.decrypt_refresh_token(&rec).as_deref(),
            Some("REFRESH-SECRET")
        );
    }

    #[test]
    fn corrupt_files_fall_back_to_defaults_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("preferences.json"), "{broken").unwrap();
        std::fs::write(
            dir.path().join("user_lists.json"),
            r#"{"favorites":[1,2,2],"futureField":true}"#,
        )
        .unwrap();
        let vault = Arc::new(SecretVault::from_key([1u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();
        assert_eq!(s.get_preferences().language, "vi-VN");
        assert_eq!(s.favorites(), vec![1, 2, 2]);
        // no leftover temp files
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let n = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!n.contains(".tmp-"), "leftover temp file {n}");
        }
    }

    #[test]
    fn accounts_favorites_and_lists_behave_like_contract() {
        let (_dir, s) = store();
        let mk = |key: &str, name: &str| AccountProfile {
            key: key.into(),
            mode: "steamkit".into(),
            steam_id: key.into(),
            username: name.into(),
            persona_name: name.into(),
            avatar_url: None,
            persona_state: "Busy".into(),
            custom_status: None,
        };
        s.upsert_account(&mk("steamkit:1", "one"), None).unwrap();
        s.upsert_account(&mk("steamkit:2", "two"), None).unwrap();
        assert_eq!(s.active_account_key().as_deref(), Some("steamkit:2"));
        assert_eq!(s.saved_account_profiles().len(), 2);
        s.remove_account("steamkit:2").unwrap();
        assert_eq!(s.active_account_key().as_deref(), Some("steamkit:1"));
        assert_eq!(s.find_record("steamkit:2"), None);

        assert_eq!(s.toggle_favorite(730).unwrap(), vec![730]);
        assert_eq!(s.toggle_favorite(440).unwrap(), vec![730, 440]);
        assert_eq!(s.toggle_favorite(730).unwrap(), vec![440]);

        s.set_auto_idle_config(&[10, 0, -1, 10, 20], true).unwrap();
        assert_eq!(s.auto_idle_config(), (vec![10, 20], true));

        let mut settings = s.timed_unlocker_settings();
        settings.interval_min_sec = 2;
        settings.interval_max_sec = 1;
        settings.queue = vec![QueuedGameRef {
            app_id: 10,
            name: "Ten".into(),
        }];
        s.save_timed_unlocker_settings(&settings).unwrap();
        let got = s.timed_unlocker_settings();
        assert_eq!(got.interval_min_sec, 5);
        assert_eq!(got.interval_max_sec, 5);
        assert_eq!(got.queue.len(), 1);

        let games = vec![GameItem {
            app_id: 10,
            name: "Ten".into(),
            playtime_minutes: 1,
            last_played_unix: 0,
            achievements_unlocked: None,
            achievements_total: None,
            card_drops_remaining: None,
            cover_url: None,
            header_url: None,
            hero_url: None,
        }];
        s.save_cached_games("76561198000/../x", &games).unwrap();
        assert_eq!(s.load_cached_games("76561198000/../x").unwrap(), games);
        assert!(s.root_dir().join("cache/games_76561198000x.json").exists());
    }

    #[test]
    fn data_dir_precedence_uses_lookup_helper() {
        let lookup = |vars: &[(&str, &str)]| {
            let vars: Vec<(String, String)> = vars
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            default_data_dir_from(move |key| {
                vars.iter()
                    .find(|(name, _)| name == key)
                    .map(|(_, value)| value.clone())
            })
        };

        assert_eq!(
            lookup(&[("USM_DATA_DIR", "/custom"), ("XDG_DATA_HOME", "/xdg")]),
            PathBuf::from("/custom")
        );
        // Empty override falls through to XDG.
        assert_eq!(
            lookup(&[("USM_DATA_DIR", ""), ("XDG_DATA_HOME", "/xdg")]),
            PathBuf::from("/xdg/ultra-steam-manager")
        );
        assert_eq!(
            lookup(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/u")]),
            PathBuf::from("/xdg/ultra-steam-manager")
        );
        assert_eq!(
            lookup(&[("HOME", "/home/u")]),
            PathBuf::from("/home/u/.local/share/ultra-steam-manager")
        );
        assert_eq!(
            lookup(&[("HOME", "")]),
            PathBuf::from("./.ultra-steam-manager")
        );
    }

    #[test]
    fn tampered_secrets_decrypt_to_none() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("preferences.json"),
            r#"{"language":"en-US","steamWebApiKey":"enc:v1:AAAA","steamSessionIdCookie":"enc:v1:not-base64!!"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join("sessions.json"),
            r#"{"activeAccountKey":"k","accounts":[{"key":"k","steamId":"1","username":"u","personaName":"","personaState":"lookingtoplay","encryptedRefreshTokenBase64":"enc:v1:AAAA"}]}"#,
        )
        .unwrap();
        let vault = Arc::new(SecretVault::from_key([1u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();
        let p = s.get_preferences();
        assert_eq!(p.language, "en-US");
        assert_eq!(p.steam_web_api_key, None);
        assert_eq!(p.steam_session_id_cookie, None);
        let rec = s.find_record("K").unwrap();
        assert_eq!(s.decrypt_refresh_token(&rec), None);
        let profile = rec.to_profile();
        assert_eq!(profile.persona_name, "u");
        assert_eq!(profile.persona_state, "LookingToPlay");
    }

    #[test]
    fn failed_atomic_save_preserves_target_and_cleans_temp() {
        let (dir, s) = store();
        // Replace the target file with a directory so rename fails.
        let target = dir.path().join("preferences.json");
        std::fs::remove_file(&target).unwrap();
        std::fs::create_dir(&target).unwrap();

        let result = s.update_preferences(|p| p.language = "en-US".into());
        assert!(result.is_err());
        assert!(target.is_dir());
        // In-memory state must not diverge on failed save.
        assert_eq!(s.get_preferences().language, "vi-VN");
        for e in std::fs::read_dir(dir.path()).unwrap() {
            let n = e.unwrap().file_name().to_string_lossy().to_string();
            assert!(!n.contains(".tmp-"), "leftover temp file {n}");
        }
    }

    #[test]
    fn sessions_wrong_typed_record_does_not_discard_valid_accounts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("sessions.json"),
            r#"{
                "activeAccountKey": "steamkit:1",
                "accounts": [
                    {"key":"steamkit:1","mode":"steamkit","steamId":"1","username":"one","personaName":"One","personaState":"Online","lastUsedUnixMs":100},
                    {"key":"steamkit:bad","mode":"steamkit","steamId":"bad","username":"bad","personaName":"Bad","personaState":"Online","lastUsedUnixMs":"oops"},
                    {"key":"steamkit:2","mode":"steamkit","steamId":"2","username":"two","personaName":"Two","personaState":"Busy","lastUsedUnixMs":200}
                ]
            }"#,
        )
        .unwrap();
        let vault = Arc::new(SecretVault::from_key([1u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();

        assert_eq!(s.active_account_key().as_deref(), Some("steamkit:1"));
        assert!(s.find_record("steamkit:1").is_some());
        assert!(s.find_record("steamkit:2").is_some());
        assert!(s.find_record("steamkit:bad").is_none());
        let profiles = s.saved_account_profiles();
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].key, "steamkit:2");
        assert_eq!(profiles[1].key, "steamkit:1");
    }

    #[test]
    fn preferences_wrong_typed_fields_keep_valid_fields_and_default_bad_ones() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("preferences.json"),
            r#"{"language":"en-US","cardStyle":123,"ambientFps":"fast","theme":"aurora"}"#,
        )
        .unwrap();
        let vault = Arc::new(SecretVault::from_key([1u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();
        let p = s.get_preferences();
        assert_eq!(p.language, "en-US");
        assert_eq!(p.theme, "aurora");
        assert_eq!(p.card_style, "cover");
        assert_eq!(p.ambient_fps, 30);
    }

    #[test]
    fn user_lists_wrong_typed_fields_and_entries_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("user_lists.json"),
            r#"{
                "favorites": [730, "bad", 440, 1.5, 9999999999999],
                "autoIdleAppIds": [10, null, -1, "x", 20],
                "autoIdleEnabled": "yes",
                "timedUnlocker": {
                    "intervalMinSec": "bad",
                    "intervalMaxSec": 45,
                    "idleWhileUnlocking": false,
                    "skipHidden": "no",
                    "queue": [{"appId":1,"name":"A"},{"appId":"x"},{"appId":2,"name":"B"}]
                }
            }"#,
        )
        .unwrap();
        let vault = Arc::new(SecretVault::from_key([1u8; 32]));
        let s = Storage::new(dir.path().to_path_buf(), vault).unwrap();

        assert_eq!(s.favorites(), vec![730, 440]);
        assert_eq!(s.auto_idle_config(), (vec![10, -1, 20], false));
        let tu = s.timed_unlocker_settings();
        assert_eq!(tu.interval_min_sec, 30);
        assert_eq!(tu.interval_max_sec, 45);
        assert!(!tu.idle_while_unlocking);
        assert!(!tu.skip_hidden);
        assert_eq!(tu.queue.len(), 2);
        assert_eq!(tu.queue[0].app_id, 1);
        assert_eq!(tu.queue[1].app_id, 2);
    }
}
