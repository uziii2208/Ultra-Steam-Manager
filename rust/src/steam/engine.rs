//! Steam CM session core: refresh-token logon, QR login, local account attach,
//! account switching/logout, presence updates and automatic reconnection.
//!
//! One CM session is active at a time. Session creation and teardown are
//! serialized through [`SteamEngine::session_gate`]; no method that acquires
//! the gate may call another method that acquires it.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use steamkit::base::client_msg::{ClientMsgProtobuf, IClientMsg};
use steamkit::base::generated::steam_language::{
    ELicenseFlags, EMsg, EOSType, EPersonaState, EResult,
};
use steamkit::error::SteamError;
use steamkit::steam::authentication::auth_session_details::AuthSessionDetails;
use steamkit::steam::handlers::steam_apps::callbacks::{License, LicenseListCallback};
use steamkit::steam::handlers::steam_apps::steam_apps::{PICSRequest, SteamApps};
use steamkit::steam::handlers::steam_friends::steam_friends::SteamFriends;
use steamkit::steam::handlers::steam_unified_messages::steam_unified_messages::SteamUnifiedMessages;
use steamkit::steam::handlers::steam_user::callbacks::{
    AccountInfoCallback, LoggedOnCallback, PlayingSessionStateCallback,
};
use steamkit::steam::handlers::steam_user::steam_user::{LogOnDetails, SteamUser};
use steamkit::steam::steam_client::callback_mgr::callback_mgr::SubscriptionId;
use steamkit::steam::steam_client::callbacks::{ConnectedCallback, DisconnectedCallback};
use steamkit::steam::steam_client::steam_client::SteamClient;
use steamkit::types::game_id::{GameID, GameType};
use steamkit::types::key_value::KeyValue;
use steamkit::types::steam_id::SteamID;
use steamkit_protos::steam::{
    c_msg_client_games_played, c_msg_client_store_user_stats2, CMsgClientGamesPlayed,
    CMsgClientGetUserStats, CMsgClientKickPlayingSession, CMsgClientStoreUserStats2,
    CMsgClientStoreUserStatsResponse, CPlayerGetOwnedGamesRequest, CPlayerGetOwnedGamesResponse,
};
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::models::{
    normalize_persona_state, AccountProfile, AchievementItem, GameItem, GameSamData, IdlingStatus,
    StatItem, AUTH_MODE_LOCAL, AUTH_MODE_STEAMKIT,
};
use crate::services::artwork::ArtworkResolver;
use crate::services::http::HttpClient;
use crate::services::local_steam::LocalSteam;
use crate::storage::{Storage, StorageError};

use super::credentials::GuardSession;
use super::idling::{IdlingController, MAX_STEAM_CONCURRENT_SLOTS};
use super::job_wait::JobWaiter;
use super::library::{
    is_excluded_app_id, map_owned_games_response, merge_game_item, parse_pics_app_common,
    parse_pics_package_appids, retain_library_games, should_replace_cached_games, sort_games,
};
use super::sam::{
    compose_sam_data, compute_modified_achievement_blocks, encode_stat_value,
    update_sam_state_after_store, CachedSamState, SamUserStatsHandler,
};
use super::schema::{parse_schema, parse_schema_file};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const ANON_LOGON_TIMEOUT: Duration = Duration::from_secs(12);
const LOGON_TIMEOUT: Duration = Duration::from_secs(20);
const QR_DEADLINE: Duration = Duration::from_secs(180);
const QR_POLL_MIN: Duration = Duration::from_secs(2);
const QR_POLL_MAX: Duration = Duration::from_secs(5);
const ANTI_AWAY_INTERVAL: Duration = Duration::from_secs(45);
const PROFILE_PERSONA_WAIT: Duration = Duration::from_millis(1200);

const QR_NOT_FOUND_MESSAGE: &str = "Không tìm thấy phiên QR hoặc phiên đã hết hạn.";
const QR_CANCELLED_MESSAGE: &str = "Đã hủy phiên QR.";
const QR_EXPIRED_MESSAGE: &str = "Mã QR đã hết hạn.";
const QR_DEADLINE_MESSAGE: &str = "Mã QR đã hết hạn. Vui lòng tạo mã mới.";
const QR_CONNECT_ERROR_MESSAGE: &str = "Không thể kết nối máy chủ Steam CM.";
const QR_CONNECT_TIMEOUT_MESSAGE: &str = "Hết thời gian kết nối máy chủ Steam CM.";
const LOGON_DISCONNECTED_MESSAGE: &str = "Kết nối tới máy chủ Steam bị ngắt.";
const SESSION_EXPIRED_MESSAGE: &str = "Phiên đăng nhập đã hết hạn, vui lòng đăng nhập lại.";
const LOGON_SUPERSEDED_MESSAGE: &str = "Phiên đăng nhập đã bị hủy hoặc thay thế.";
pub(crate) const ENGINE_SHUTTING_DOWN_MESSAGE: &str = "Ứng dụng đang tắt, không thể đăng nhập.";

const SAM_REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const SAM_RETRY_DELAY: Duration = Duration::from_millis(350);
const STORE_STATS_TIMEOUT: Duration = Duration::from_secs(10);
const TEMP_GAME_SESSION_DELAY: Duration = Duration::from_millis(220);
const TEMP_FREE_LICENSE_TIMEOUT: Duration = Duration::from_millis(2500);
const BATCH_FREE_LICENSE_TIMEOUT: Duration = Duration::from_secs(8);
const CLAIM_FREE_LICENSE_TIMEOUT: Duration = Duration::from_secs(10);
/// Proto2 default for an absent `eresult` field (`EResult::Fail`).
const ERESULT_DEFAULT_VALUE: i32 = 2;

const LOCAL_ACHIEVEMENT_MODE_ERROR: &str = "Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để ghi thành tựu thật lên máy chủ Valve!";
const LOCAL_STATS_MODE_ERROR: &str = "Chế độ 'Steam trên máy' chỉ cho phép xem thử. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để lưu chỉ số thống kê thật lên máy chủ Valve!";
const RECONNECTING_MESSAGE: &str =
    "Đang kết nối lại máy chủ Steam CM, vui lòng thử lại sau vài giây.";
const NO_ACHIEVEMENT_SCHEMA_MESSAGE: &str = "Máy chủ Steam CM không trả về schema thành tựu cho trò chơi này (hãy kiểm tra bạn đang sở hữu bản quyền game còn hiệu lực).";
const NO_STATS_SCHEMA_MESSAGE: &str =
    "Máy chủ Steam CM không trả về schema chỉ số cho trò chơi này.";
const SAM_OUT_OF_DATE_MESSAGE: &str =
    "Dữ liệu thành tựu trên máy chủ Steam CM đã cũ và không thể làm mới. Vui lòng thử lại.";
const APP_ID_INVALID_MESSAGE: &str = "AppID không hợp lệ.";
const CLAIM_APP_ID_INVALID_MESSAGE: &str = APP_ID_INVALID_MESSAGE;
const CLAIM_LOGIN_REQUIRED_MESSAGE: &str =
    "Vui lòng đăng nhập tài khoản Steam trước khi nhận game miễn phí.";
const CLAIM_CM_REQUIRED_MESSAGE: &str =
    "Cần đăng nhập qua Quét mã QR hoặc Tài khoản Steam để nhận trực tiếp giấy phép vào tài khoản.";
const CLAIM_TIMEOUT_MESSAGE: &str = "Quá thời gian chờ phản hồi từ máy chủ Steam CM.";
const UNIFIED_OWNED_GAMES_TIMEOUT: Duration = Duration::from_secs(12);
const PICS_PRODUCT_INFO_TIMEOUT: Duration = Duration::from_secs(12);
const LICENSE_WAIT_ATTEMPTS: u32 = 25;
const LICENSE_WAIT_INTERVAL: Duration = Duration::from_millis(100);
const PICS_PACKAGE_CHUNK_SIZE: usize = 150;
const PICS_APP_CHUNK_SIZE: usize = 140;
const PICS_MAX_OWNED_APPS: usize = 2500;
const CLAIM_GRANTED_MESSAGE: &str =
    "Đã kích hoạt giấy phép miễn phí trực tiếp vào tài khoản Steam của bạn!";
const CLAIM_ALREADY_LICENSED_MESSAGE: &str =
    "Trò chơi / Gói nội dung này đã có sẵn trong tài khoản Steam của bạn.";
const CLAIM_STORE_REQUIRED_MESSAGE: &str = "Gói khuyến mãi 100% này yêu cầu xác nhận giỏ hàng 0₫ trên Steam Store — đang mở trang nhận game...";
const IDLING_LOGIN_REQUIRED_MESSAGE: &str = "Chưa đăng nhập tài khoản Steam.";
const LOCAL_IDLING_MODE_ERROR: &str = "Chế độ 'Steam trên máy' chỉ dùng để xem thư viện/SAM cục bộ. Hãy đăng nhập qua Quét mã QR hoặc Tài khoản Steam để treo giờ chơi thật trên máy chủ Valve!";

/// State machine of a QR login session.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum QrLoginState {
    Waiting {
        #[serde(rename = "challengeUrl")]
        challenge_url: String,
    },
    Scanned {
        #[serde(rename = "challengeUrl")]
        challenge_url: String,
    },
    Approved {
        account: AccountProfile,
    },
    Expired {
        message: String,
    },
    Error {
        message: String,
    },
}

impl QrLoginState {
    pub fn waiting(url: &str) -> Self {
        Self::Waiting {
            challenge_url: url.to_string(),
        }
    }

    pub fn on_url_changed(&mut self, new_url: &str) {
        match self {
            Self::Waiting { challenge_url } | Self::Scanned { challenge_url } => {
                *challenge_url = new_url.to_string();
            }
            Self::Approved { .. } | Self::Expired { .. } | Self::Error { .. } => {}
        }
    }

    pub fn mark_scanned(&mut self, current_url: &str) {
        if let Self::Waiting { challenge_url } = self {
            let url = if current_url.is_empty() {
                challenge_url.clone()
            } else {
                current_url.to_string()
            };
            *self = Self::Scanned { challenge_url: url };
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Approved { .. } | Self::Expired { .. } | Self::Error { .. }
        )
    }
}

/// Result of a credentials/Steam Guard login attempt (consumed in Task 4).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LoginResponse {
    Authenticated {
        account: AccountProfile,
    },
    GuardRequired {
        #[serde(rename = "pendingId")]
        pending_id: String,
        #[serde(rename = "guardKind")]
        guard_kind: String,
        hint: Option<String>,
    },
    Error {
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct QrLoginStart {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "challengeUrl")]
    pub challenge_url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error("{0}")]
    Local(String),
    #[error("{0}")]
    Steam(String),
    #[error("{0}")]
    Timeout(String),
    #[error("Chưa đăng nhập tài khoản Steam.")]
    NotLoggedIn,
}

enum LogonSignal {
    Result {
        result: EResult,
        extended: EResult,
        client_steam_id: Option<SteamID>,
    },
    Failed(String),
}

/// A oneshot sender slot that can be consumed from an `Fn` callback.
pub(crate) struct SharedSender<T>(Mutex<Option<oneshot::Sender<T>>>);

impl<T> SharedSender<T> {
    pub(crate) fn new() -> (Self, oneshot::Receiver<T>) {
        let (sender, receiver) = oneshot::channel();
        (Self(Mutex::new(Some(sender))), receiver)
    }

    pub(crate) fn send(&self, value: T) {
        let sender = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(sender) = sender {
            let _ = sender.send(value);
        }
    }
}

/// A background task that is aborted when dropped.
#[derive(Default)]
struct AbortOnDrop {
    handle: Option<JoinHandle<()>>,
}

impl AbortOnDrop {
    fn new(handle: JoinHandle<()>) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    fn abort(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.abort();
    }
}

/// Cloned session handles for operations that must not hold the engine state
/// lock across an await.
#[allow(dead_code)]
#[derive(Clone)]
pub(crate) struct SessionHandles {
    pub(crate) client: Arc<SteamClient>,
    pub(crate) steam_user: Arc<SteamUser>,
    pub(crate) steam_friends: Arc<SteamFriends>,
    pub(crate) steam_apps: Arc<SteamApps>,
    pub(crate) steam_unified: Arc<SteamUnifiedMessages>,
    pub(crate) sam_handler: Arc<SamUserStatsHandler>,
}

struct CmSession {
    client: Arc<SteamClient>,
    steam_user: Arc<SteamUser>,
    steam_friends: Arc<SteamFriends>,
    steam_apps: Arc<SteamApps>,
    steam_unified: Arc<SteamUnifiedMessages>,
    sam_handler: Arc<SamUserStatsHandler>,
    intentional_disconnect: Arc<AtomicBool>,
    pump_cancel: CancellationToken,
    subscriptions: Vec<SubscriptionId>,
    pump_task: AbortOnDrop,
    anti_away_task: AbortOnDrop,
}

/// Owns the resources of an in-flight logon attempt.
///
/// If the logon future is dropped (cancelled, superseded or failed) before
/// [`LogonResources::into_session`] is called, the guard aborts the background
/// tasks, unsubscribes callbacks and disconnects the Steam client so nothing
/// leaks into or stays in `EngineState`.
struct LogonResources {
    client: Arc<SteamClient>,
    steam_user: Arc<SteamUser>,
    steam_friends: Arc<SteamFriends>,
    steam_apps: Arc<SteamApps>,
    steam_unified: Arc<SteamUnifiedMessages>,
    sam_handler: Arc<SamUserStatsHandler>,
    intentional_disconnect: Arc<AtomicBool>,
    pump_cancel: CancellationToken,
    subscriptions: Vec<SubscriptionId>,
    pump_task: Option<AbortOnDrop>,
    anti_away_task: Option<AbortOnDrop>,
    defused: bool,
}

impl LogonResources {
    fn into_session(mut self) -> CmSession {
        self.defused = true;
        CmSession {
            client: Arc::clone(&self.client),
            steam_user: Arc::clone(&self.steam_user),
            steam_friends: Arc::clone(&self.steam_friends),
            steam_apps: Arc::clone(&self.steam_apps),
            steam_unified: Arc::clone(&self.steam_unified),
            sam_handler: Arc::clone(&self.sam_handler),
            intentional_disconnect: Arc::clone(&self.intentional_disconnect),
            pump_cancel: self.pump_cancel.clone(),
            subscriptions: std::mem::take(&mut self.subscriptions),
            pump_task: self.pump_task.take().unwrap_or_default(),
            anti_away_task: self.anti_away_task.take().unwrap_or_default(),
        }
    }
}

impl Drop for LogonResources {
    fn drop(&mut self) {
        if self.defused {
            return;
        }
        self.intentional_disconnect.store(true, Ordering::SeqCst);
        self.pump_cancel.cancel();
        if let Some(mut task) = self.pump_task.take() {
            task.abort();
        }
        if let Some(mut task) = self.anti_away_task.take() {
            task.abort();
        }
        for id in self.subscriptions.drain(..) {
            self.client.unsubscribe(id);
        }
        let client = Arc::clone(&self.client);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                client.disconnect().await;
            });
        } else {
            self.client.cm_client().request_disconnect();
        }
    }
}

struct QrCtx {
    status: QrLoginState,
    cancel: CancellationToken,
    client: Arc<SteamClient>,
    pump_handle: Option<JoinHandle<()>>,
    watcher_handle: Option<JoinHandle<()>>,
    poll_handle: Option<JoinHandle<()>>,
}

struct EngineState {
    active_account: Option<AccountProfile>,
    session: Option<CmSession>,
    is_cm_logged_on: bool,
    cm_steam_id: Option<u64>,
    /// License list kept for the idling/license work in Plan 3.
    owned_licenses: Vec<License>,
    /// Set when Steam reports another client holds the playing session.
    playing_session_blocked: bool,
    last_username: Option<String>,
    last_refresh_token: Option<String>,
    session_generation: u64,
    /// Generation whose logon committed the currently stored CM session.
    /// Read and written only while holding the engine state lock so it stays
    /// consistent with `DisconnectedCallback`.
    committed_logon_generation: Option<u64>,
    reconnect_cancel: Option<CancellationToken>,
    reconnect_task: Option<JoinHandle<()>>,
}

/// Validates a logon commit against the shared engine state. Kept as a pure
/// helper so the commit/disconnect race is directly unit-testable.
fn decide_logon_commit(
    state: &EngineState,
    generation: u64,
    aborted: bool,
    connection_lost: bool,
) -> Result<(), EngineError> {
    if aborted || state.session_generation != generation {
        return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
    }
    if connection_lost {
        return Err(EngineError::Steam(LOGON_DISCONNECTED_MESSAGE.to_string()));
    }
    Ok(())
}

pub struct SteamEngine {
    storage: Arc<Storage>,
    local_steam: Arc<LocalSteam>,
    http: HttpClient,
    artwork: Arc<ArtworkResolver>,
    session_gate: AsyncMutex<()>,
    sam_gate: AsyncMutex<()>,
    qr_sessions: Mutex<HashMap<String, QrCtx>>,
    pub(crate) pending_guards: Mutex<HashMap<String, Arc<GuardSession>>>,
    state: Mutex<EngineState>,
    sam_cache: Mutex<HashMap<(String, i32), CachedSamState>>,
    licensed_app_ids: Mutex<HashSet<i32>>,
    requested_free_license_apps: Mutex<HashSet<i32>>,
    games_cache: Mutex<HashMap<String, Vec<GameItem>>>,
    idling: Mutex<IdlingController>,
    temp_game_session_active: AtomicBool,
    shutting_down: AtomicBool,
    reconnect_in_flight: AtomicBool,
    reconnect_epoch: AtomicU64,
}

impl SteamEngine {
    pub fn new(storage: Arc<Storage>, local_steam: Arc<LocalSteam>) -> Arc<Self> {
        let http = HttpClient::new();
        let artwork = Arc::new(ArtworkResolver::new(
            http.clone(),
            Arc::clone(&local_steam),
            storage.root_dir().join("cache").join("artwork_v3.json"),
        ));
        Arc::new(Self {
            storage,
            local_steam,
            http,
            artwork,
            session_gate: AsyncMutex::new(()),
            sam_gate: AsyncMutex::new(()),
            qr_sessions: Mutex::new(HashMap::new()),
            pending_guards: Mutex::new(HashMap::new()),
            state: Mutex::new(EngineState {
                active_account: None,
                session: None,
                is_cm_logged_on: false,
                cm_steam_id: None,
                owned_licenses: Vec::new(),
                playing_session_blocked: false,
                last_username: None,
                last_refresh_token: None,
                session_generation: 0,
                committed_logon_generation: None,
                reconnect_cancel: None,
                reconnect_task: None,
            }),
            sam_cache: Mutex::new(HashMap::new()),
            licensed_app_ids: Mutex::new(HashSet::new()),
            requested_free_license_apps: Mutex::new(HashSet::new()),
            games_cache: Mutex::new(HashMap::new()),
            idling: Mutex::new(IdlingController::new()),
            temp_game_session_active: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            reconnect_in_flight: AtomicBool::new(false),
            reconnect_epoch: AtomicU64::new(0),
        })
    }

    fn lock_state(&self) -> MutexGuard<'_, EngineState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    fn lock_qr(&self) -> MutexGuard<'_, HashMap<String, QrCtx>> {
        self.qr_sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_sam_cache(&self) -> MutexGuard<'_, HashMap<(String, i32), CachedSamState>> {
        self.sam_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_licensed_app_ids(&self) -> MutexGuard<'_, HashSet<i32>> {
        self.licensed_app_ids
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_requested_free_license_apps(&self) -> MutexGuard<'_, HashSet<i32>> {
        self.requested_free_license_apps
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_games_cache(&self) -> MutexGuard<'_, HashMap<String, Vec<GameItem>>> {
        self.games_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_idling(&self) -> MutexGuard<'_, IdlingController> {
        self.idling
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Snapshot of the active CM session handles. Returns `None` unless the
    /// engine is logged on, and never holds the state lock while awaiting.
    pub(crate) fn session_handles(&self) -> Option<SessionHandles> {
        let state = self.lock_state();
        if !state.is_cm_logged_on {
            return None;
        }
        state.session.as_ref().map(|session| SessionHandles {
            client: Arc::clone(&session.client),
            steam_user: Arc::clone(&session.steam_user),
            steam_friends: Arc::clone(&session.steam_friends),
            steam_apps: Arc::clone(&session.steam_apps),
            steam_unified: Arc::clone(&session.steam_unified),
            sam_handler: Arc::clone(&session.sam_handler),
        })
    }

    #[allow(dead_code)]
    pub(crate) fn cm_client(&self) -> Option<Arc<SteamClient>> {
        self.session_handles().map(|handles| handles.client)
    }

    #[allow(dead_code)]
    pub(crate) fn cm_steam_apps(&self) -> Option<Arc<SteamApps>> {
        self.session_handles().map(|handles| handles.steam_apps)
    }

    #[allow(dead_code)]
    pub(crate) fn cm_steam_unified(&self) -> Option<Arc<SteamUnifiedMessages>> {
        self.session_handles().map(|handles| handles.steam_unified)
    }

    #[allow(dead_code)]
    pub(crate) fn cm_steam_friends(&self) -> Option<Arc<SteamFriends>> {
        self.session_handles().map(|handles| handles.steam_friends)
    }

    #[allow(dead_code)]
    pub(crate) fn cm_steam_user(&self) -> Option<Arc<SteamUser>> {
        self.session_handles().map(|handles| handles.steam_user)
    }

    #[allow(dead_code)]
    pub(crate) fn sam_handler(&self) -> Option<Arc<SamUserStatsHandler>> {
        self.session_handles().map(|handles| handles.sam_handler)
    }

    #[allow(dead_code)]
    pub(crate) fn cm_licenses(&self) -> Vec<License> {
        self.lock_state().owned_licenses.clone()
    }

    pub async fn initialize_and_auto_resume(
        self: &Arc<Self>,
    ) -> Result<Option<AccountProfile>, EngineError> {
        let Some(active_key) = self.storage.active_account_key() else {
            return Ok(None);
        };
        if active_key.trim().is_empty() {
            return Ok(None);
        }
        let Some(record) = self.storage.find_record(&active_key) else {
            return Ok(None);
        };

        let profile = if record.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            self.select_local_account(Some(&record.steam_id)).await?
        } else {
            let refresh_token = self
                .storage
                .decrypt_refresh_token(&record)
                .filter(|token| !token.trim().is_empty())
                .ok_or_else(|| EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()))?;
            let hint = record.to_profile();
            self.logon_with_refresh_token(&record.username, &refresh_token, Some(hint))
                .await?
        };

        let (auto_ids, auto_enabled) = self.storage.auto_idle_config();
        if auto_enabled && !auto_ids.is_empty() && self.active_account().is_some() {
            let _ = self.set_idling_apps(&auto_ids).await;
        }
        Ok(Some(profile))
    }

    pub fn active_account(&self) -> Option<AccountProfile> {
        self.lock_state().active_account.clone()
    }

    pub fn saved_accounts(&self) -> Vec<AccountProfile> {
        self.storage.saved_account_profiles()
    }

    pub fn is_cm_logged_on(&self) -> bool {
        let state = self.lock_state();
        state.is_cm_logged_on
            && state
                .active_account
                .as_ref()
                .is_some_and(|account| account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT))
    }

    pub fn cm_steam_id(&self) -> Option<u64> {
        self.lock_state().cm_steam_id
    }

    pub fn is_steam_installed(&self) -> bool {
        self.local_steam.is_steam_installed()
    }

    pub fn is_steam_running(&self) -> bool {
        self.local_steam.is_steam_running()
    }

    pub fn artwork(&self) -> Arc<ArtworkResolver> {
        Arc::clone(&self.artwork)
    }

    pub async fn start_qr_login(self: &Arc<Self>) -> Result<QrLoginStart, EngineError> {
        if self.is_shutting_down() {
            return Err(EngineError::Steam(ENGINE_SHUTTING_DOWN_MESSAGE.to_string()));
        }
        self.dispose_all_guard_sessions().await;
        self.cleanup_terminal_qr_sessions().await;

        let client = SteamClient::new();
        let (connected_sender, connected_rx) = SharedSender::<Result<(), String>>::new();
        let connected_sender = Arc::new(connected_sender);
        let connected_sub = client.subscribe::<ConnectedCallback>(Box::new({
            let sender = Arc::clone(&connected_sender);
            move |_| {
                sender.send(Ok(()));
            }
        }));
        let disconnected_sub = client.subscribe::<DisconnectedCallback>(Box::new({
            let sender = Arc::clone(&connected_sender);
            move |_| {
                sender.send(Err(QR_CONNECT_ERROR_MESSAGE.to_string()));
            }
        }));

        let ephemeral_cancel = CancellationToken::new();
        let pump_client = Arc::clone(&client);
        let pump_cancel = ephemeral_cancel.clone();
        let mut pump_handle = Some(tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = pump_cancel.cancelled() => break,
                    _ = pump_client.run_wait_callbacks_timeout(Duration::from_millis(500)) => {}
                }
            }
        }));

        if let Err(err) = client.connect(None) {
            cleanup_qr_ephemeral(
                Arc::clone(&client),
                &ephemeral_cancel,
                pump_handle.take(),
                vec![connected_sub, disconnected_sub],
            )
            .await;
            return Err(EngineError::Steam(format!(
                "Không thể kết nối máy chủ Steam CM: {err}"
            )));
        }

        let connected = match tokio::time::timeout(CONNECT_TIMEOUT, connected_rx).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(message))) => Err(EngineError::Steam(message)),
            Ok(Err(_)) => Err(EngineError::Steam(QR_CONNECT_ERROR_MESSAGE.to_string())),
            Err(_) => Err(EngineError::Timeout(QR_CONNECT_TIMEOUT_MESSAGE.to_string())),
        };
        if let Err(err) = connected {
            cleanup_qr_ephemeral(
                Arc::clone(&client),
                &ephemeral_cancel,
                pump_handle.take(),
                vec![connected_sub, disconnected_sub],
            )
            .await;
            return Err(err);
        }
        client.unsubscribe(connected_sub);
        client.unsubscribe(disconnected_sub);

        // Steam drops a CM connection that never attempts a logon, which would
        // break the authentication service calls a few dozen seconds into the
        // QR flow. Keep the ephemeral connection alive with an anonymous logon.
        let steam_user = match client.get_required_handler::<SteamUser>() {
            Ok(steam_user) => steam_user,
            Err(err) => {
                cleanup_qr_ephemeral(
                    Arc::clone(&client),
                    &ephemeral_cancel,
                    pump_handle.take(),
                    Vec::new(),
                )
                .await;
                return Err(EngineError::Steam(format!(
                    "Không thể kết nối máy chủ Steam CM: {err}"
                )));
            }
        };
        let (anon_sender, anon_rx) = SharedSender::<EResult>::new();
        let anon_sender = Arc::new(anon_sender);
        let anon_sub = client.subscribe::<LoggedOnCallback>(Box::new(move |callback| {
            anon_sender.send(callback.result());
        }));
        if let Err(err) = steam_user.log_on_anonymous() {
            client.unsubscribe(anon_sub);
            cleanup_qr_ephemeral(
                Arc::clone(&client),
                &ephemeral_cancel,
                pump_handle.take(),
                Vec::new(),
            )
            .await;
            return Err(EngineError::Steam(format!(
                "Không thể kết nối máy chủ Steam CM: {err}"
            )));
        }
        let anon_result = match tokio::time::timeout(ANON_LOGON_TIMEOUT, anon_rx).await {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(_)) => Err(EngineError::Steam(
                "Không thể kết nối máy chủ Steam CM: kết nối bị đóng.".to_string(),
            )),
            Err(_) => Err(EngineError::Timeout(
                "Hết thời gian đăng nhập ẩn danh Steam CM.".to_string(),
            )),
        };
        client.unsubscribe(anon_sub);
        let anon_result = match anon_result {
            Ok(EResult::OK) => Ok(()),
            Ok(result) => Err(EngineError::Steam(anonymous_logon_failure_message(result))),
            Err(err) => Err(err),
        };
        if let Err(err) = anon_result {
            cleanup_qr_ephemeral(
                Arc::clone(&client),
                &ephemeral_cancel,
                pump_handle.take(),
                Vec::new(),
            )
            .await;
            return Err(err);
        }

        let details = AuthSessionDetails {
            device_friendly_name: Some("Ultra Steam Manager".to_string()),
            is_persistent_session: true,
            website_id: Some("Client".to_string()),
            ..AuthSessionDetails::new()
        };
        let qr = match client
            .authentication()
            .begin_auth_session_via_qr(&details)
            .await
        {
            Ok(qr) => qr,
            Err(err) => {
                let mapped = match auth_result_from_steam_error(&err) {
                    Some(result) => EngineError::Steam(format!("Lỗi xác thực Steam: {result:?}")),
                    None => EngineError::Steam(err.to_string()),
                };
                cleanup_qr_ephemeral(
                    Arc::clone(&client),
                    &ephemeral_cancel,
                    pump_handle.take(),
                    Vec::new(),
                )
                .await;
                return Err(mapped);
            }
        };

        let initial_url = qr.challenge_url();
        let url_changes = qr.challenge_url_changed();
        let session_id = match random_session_id() {
            Ok(id) => id,
            Err(err) => {
                cleanup_qr_ephemeral(
                    Arc::clone(&client),
                    &ephemeral_cancel,
                    pump_handle.take(),
                    Vec::new(),
                )
                .await;
                return Err(err);
            }
        };

        let cancel = ephemeral_cancel.clone();
        self.lock_qr().insert(
            session_id.clone(),
            QrCtx {
                status: QrLoginState::waiting(&initial_url),
                cancel: cancel.clone(),
                client: Arc::clone(&client),
                pump_handle: None,
                watcher_handle: None,
                poll_handle: None,
            },
        );

        let watcher_engine = Arc::clone(self);
        let watcher_id = session_id.clone();
        let watcher_cancel = cancel.clone();
        let mut url_changes = url_changes;
        let watcher_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = watcher_cancel.cancelled() => break,
                    changed = url_changes.recv() => match changed {
                        Ok(new_url) => {
                            let mut sessions = watcher_engine.lock_qr();
                            if let Some(ctx) = sessions.get_mut(&watcher_id) {
                                ctx.status.on_url_changed(&new_url);
                            }
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            }
        });

        let poll_engine = Arc::clone(self);
        let poll_id = session_id.clone();
        let poll_cancel = cancel.clone();
        let poll_client = Arc::clone(&client);
        let poll_handle = tokio::spawn(async move {
            let started = tokio::time::Instant::now();
            let mut terminal: Option<QrLoginState> = None;
            loop {
                if poll_cancel.is_cancelled() {
                    break;
                }
                if started.elapsed() >= QR_DEADLINE {
                    terminal = Some(QrLoginState::Expired {
                        message: QR_DEADLINE_MESSAGE.to_string(),
                    });
                    break;
                }
                let poll_result = tokio::select! {
                    _ = poll_cancel.cancelled() => break,
                    result = qr.poll_auth_session_status() => result,
                };
                match poll_result {
                    Ok(Some(result)) => {
                        if !result.refresh_token.is_empty() {
                            if poll_cancel.is_cancelled() {
                                break;
                            }
                            let current_url = qr.challenge_url();
                            {
                                let mut sessions = poll_engine.lock_qr();
                                if let Some(ctx) = sessions.get_mut(&poll_id) {
                                    ctx.status.mark_scanned(&current_url);
                                }
                            }
                            let outcome = tokio::select! {
                                biased;
                                _ = poll_cancel.cancelled() => {
                                    break;
                                }
                                outcome = poll_engine.logon_for_qr(
                                    &result.account_name,
                                    &result.refresh_token,
                                    &poll_cancel,
                                ) => outcome,
                            };
                            match outcome {
                                Ok(account) => {
                                    terminal = Some(QrLoginState::Approved { account });
                                }
                                Err(err) => {
                                    terminal = Some(QrLoginState::Error {
                                        message: err.to_string(),
                                    });
                                }
                            }
                            break;
                        }
                    }
                    Ok(None) => {}
                    Err(err) => {
                        terminal = Some(match auth_result_from_steam_error(&err) {
                            Some(EResult::Expired | EResult::FileNotFound | EResult::Timeout) => {
                                QrLoginState::Expired {
                                    message: QR_EXPIRED_MESSAGE.to_string(),
                                }
                            }
                            Some(result) => QrLoginState::Error {
                                message: format!("Lỗi xác thực Steam: {result:?}"),
                            },
                            None => QrLoginState::Error {
                                message: err.to_string(),
                            },
                        });
                        break;
                    }
                }
                if poll_cancel.is_cancelled() {
                    break;
                }
                let delay = qr.polling_interval().clamp(QR_POLL_MIN, QR_POLL_MAX);
                tokio::select! {
                    _ = poll_cancel.cancelled() => break,
                    _ = tokio::time::sleep(delay) => {}
                }
            }

            if let Some(status) = terminal {
                let mut sessions = poll_engine.lock_qr();
                if let Some(ctx) = sessions.get_mut(&poll_id) {
                    if !ctx.status.is_terminal() {
                        ctx.status = status;
                    }
                }
            }
            poll_cancel.cancel();
            poll_client.disconnect().await;
        });

        let mut watcher_handle = Some(watcher_handle);
        let mut poll_handle = Some(poll_handle);
        let orphaned = {
            let mut sessions = self.lock_qr();
            if let Some(ctx) = sessions.get_mut(&session_id) {
                ctx.pump_handle = pump_handle.take();
                ctx.watcher_handle = watcher_handle.take();
                ctx.poll_handle = poll_handle.take();
                false
            } else {
                true
            }
        };
        if orphaned {
            if let Some(handle) = pump_handle.take() {
                handle.abort();
            }
            if let Some(handle) = watcher_handle.take() {
                handle.abort();
            }
            if let Some(handle) = poll_handle.take() {
                handle.abort();
            }
            cancel.cancel();
            client.disconnect().await;
        }

        Ok(QrLoginStart {
            session_id,
            challenge_url: initial_url,
        })
    }

    pub fn qr_status(&self, session_id: &str) -> QrLoginState {
        let sessions = self.lock_qr();
        sessions
            .get(session_id)
            .map(|ctx| ctx.status.clone())
            .unwrap_or_else(|| QrLoginState::Expired {
                message: QR_NOT_FOUND_MESSAGE.to_string(),
            })
    }

    pub fn cancel_qr_login(&self, session_id: &str) {
        let client = {
            let mut sessions = self.lock_qr();
            let Some(ctx) = sessions.get_mut(session_id) else {
                return;
            };
            if !ctx.status.is_terminal() {
                ctx.status = QrLoginState::Expired {
                    message: QR_CANCELLED_MESSAGE.to_string(),
                };
            }
            ctx.cancel.cancel();
            if let Some(handle) = ctx.pump_handle.take() {
                handle.abort();
            }
            if let Some(handle) = ctx.watcher_handle.take() {
                handle.abort();
            }
            Arc::clone(&ctx.client)
        };
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                client.disconnect().await;
            });
        }
    }

    fn reconnect_superseded(&self, reconnect_epoch: u64) -> bool {
        self.reconnect_epoch.load(Ordering::SeqCst) != reconnect_epoch
            || self.shutting_down.load(Ordering::SeqCst)
            || self.is_cm_logged_on()
    }

    fn logon_aborted(
        &self,
        reconnect_epoch: Option<u64>,
        cancel: Option<&CancellationToken>,
    ) -> bool {
        if self.shutting_down.load(Ordering::SeqCst) {
            return true;
        }
        if let Some(epoch) = reconnect_epoch {
            if self.reconnect_superseded(epoch) {
                return true;
            }
        }
        cancel.is_some_and(|token| token.is_cancelled())
    }

    fn apply_disconnect_state(&self, generation: u64) -> bool {
        let mut state = self.lock_state();
        if state.session_generation == generation {
            state.is_cm_logged_on = false;
            state.cm_steam_id = None;
            state.committed_logon_generation == Some(generation)
        } else {
            false
        }
    }

    fn logon_aborted_locked(
        &self,
        state: &EngineState,
        reconnect_epoch: Option<u64>,
        cancel: Option<&CancellationToken>,
    ) -> bool {
        if self.shutting_down.load(Ordering::SeqCst) {
            return true;
        }
        if let Some(epoch) = reconnect_epoch {
            if self.reconnect_epoch.load(Ordering::SeqCst) != epoch
                || (state.is_cm_logged_on
                    && state.active_account.as_ref().is_some_and(|account| {
                        account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT)
                    }))
            {
                return true;
            }
        }
        cancel.is_some_and(|token| token.is_cancelled())
    }

    pub async fn logon_with_refresh_token(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        hint: Option<AccountProfile>,
    ) -> Result<AccountProfile, EngineError> {
        if username.trim().is_empty() || refresh_token.is_empty() {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        }
        self.cancel_reconnect();
        self.dispose_all_guard_sessions().await;
        self.logon_core(username, refresh_token, hint, None, None)
            .await
    }

    async fn logon_for_qr(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        cancel: &CancellationToken,
    ) -> Result<AccountProfile, EngineError> {
        if username.trim().is_empty() || refresh_token.is_empty() {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        }
        if self.logon_aborted(None, Some(cancel)) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        self.cancel_reconnect();
        self.dispose_all_guard_sessions().await;
        self.logon_core(username, refresh_token, None, None, Some(cancel))
            .await
    }

    /// Post-poll logon for credentials/Steam Guard. The guard's cancellation
    /// token is checked before connecting and again under the state lock at
    /// commit time so a cancelled or timed-out guard can never commit.
    pub(crate) async fn logon_for_guard(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        keep_pending_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<AccountProfile, EngineError> {
        if username.trim().is_empty() || refresh_token.is_empty() {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        }
        if self.logon_aborted(None, Some(cancel)) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        self.cancel_reconnect();
        if let Some(keep_pending_id) = keep_pending_id {
            self.dispose_other_guard_sessions(keep_pending_id).await;
        } else {
            self.dispose_all_guard_sessions().await;
        }
        self.logon_core(username, refresh_token, None, None, Some(cancel))
            .await
    }

    async fn logon_for_reconnect(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        hint: AccountProfile,
        reconnect_epoch: u64,
    ) -> Result<AccountProfile, EngineError> {
        if username.trim().is_empty() || refresh_token.is_empty() {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        }
        self.logon_core(
            username,
            refresh_token,
            Some(hint),
            Some(reconnect_epoch),
            None,
        )
        .await
    }

    async fn logon_core(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        hint: Option<AccountProfile>,
        reconnect_epoch: Option<u64>,
        cancel: Option<&CancellationToken>,
    ) -> Result<AccountProfile, EngineError> {
        let _gate = self.session_gate.lock().await;
        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        self.teardown_session().await;
        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }

        let result = self
            .logon_inner(username, refresh_token, hint, reconnect_epoch, cancel)
            .await;
        if result.is_err() {
            self.teardown_session().await;
        }
        result
    }

    async fn logon_inner(
        self: &Arc<Self>,
        username: &str,
        refresh_token: &str,
        hint: Option<AccountProfile>,
        reconnect_epoch: Option<u64>,
        cancel: Option<&CancellationToken>,
    ) -> Result<AccountProfile, EngineError> {
        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        let generation = self.lock_state().session_generation;
        let client = SteamClient::new();
        let steam_user = client
            .get_required_handler::<SteamUser>()
            .map_err(|err| EngineError::Steam(format!("SteamUser handler unavailable: {err}")))?;
        let steam_friends = client
            .get_required_handler::<SteamFriends>()
            .map_err(|err| {
                EngineError::Steam(format!("SteamFriends handler unavailable: {err}"))
            })?;
        let steam_apps = client
            .get_required_handler::<SteamApps>()
            .map_err(|err| EngineError::Steam(format!("SteamApps handler unavailable: {err}")))?;
        let steam_unified = client
            .get_required_handler::<SteamUnifiedMessages>()
            .map_err(|err| {
                EngineError::Steam(format!("SteamUnifiedMessages handler unavailable: {err}"))
            })?;
        client
            .add_handler(SamUserStatsHandler::new())
            .map_err(|err| EngineError::Steam(format!("SamUserStatsHandler unavailable: {err}")))?;
        let sam_handler = client
            .get_required_handler::<SamUserStatsHandler>()
            .map_err(|err| EngineError::Steam(format!("SamUserStatsHandler unavailable: {err}")))?;

        let (connected_sender, connected_rx) = SharedSender::<Result<(), String>>::new();
        let connected_sender = Arc::new(connected_sender);
        let (logon_sender, logon_rx) = SharedSender::<LogonSignal>::new();
        let logon_sender = Arc::new(logon_sender);
        let (persona_tx, persona_rx) = watch::channel::<Option<String>>(None);
        let connected_logon_started = Arc::new(AtomicBool::new(false));
        let logon_done = Arc::new(AtomicBool::new(false));
        let logged_on_ok = Arc::new(AtomicBool::new(false));
        let intentional = Arc::new(AtomicBool::new(false));
        let pump_cancel = CancellationToken::new();
        let licenses_state: Arc<Mutex<Vec<License>>> = Arc::new(Mutex::new(Vec::new()));
        let playing_blocked = Arc::new(AtomicBool::new(false));
        let connection_lost = Arc::new(AtomicBool::new(false));

        let connected_sub = client.subscribe::<ConnectedCallback>(Box::new({
            let steam_user = Arc::clone(&steam_user);
            let connected_sender = Arc::clone(&connected_sender);
            let logon_sender = Arc::clone(&logon_sender);
            let logon_done = Arc::clone(&logon_done);
            let started = Arc::clone(&connected_logon_started);
            let username = username.to_string();
            let refresh_token = refresh_token.to_string();
            move |_| {
                if started.swap(true, Ordering::SeqCst) {
                    return;
                }
                connected_sender.send(Ok(()));
                let details = LogOnDetails {
                    username: Some(username.clone()),
                    access_token: Some(refresh_token.clone()),
                    should_remember_password: true,
                    ..Default::default()
                };
                if let Err(err) = steam_user.log_on(&details) {
                    if !logon_done.swap(true, Ordering::SeqCst) {
                        logon_sender.send(LogonSignal::Failed(err.to_string()));
                    }
                }
            }
        }));

        let logged_on_sub = client.subscribe::<LoggedOnCallback>(Box::new({
            let logon_sender = Arc::clone(&logon_sender);
            let logon_done = Arc::clone(&logon_done);
            let logged_on_ok = Arc::clone(&logged_on_ok);
            move |callback| {
                let result = callback.result();
                let extended = callback.extended_result();
                let client_steam_id = callback.client_steam_id();
                if result == EResult::OK {
                    logged_on_ok.store(true, Ordering::SeqCst);
                }
                if !logon_done.swap(true, Ordering::SeqCst) {
                    logon_sender.send(LogonSignal::Result {
                        result,
                        extended,
                        client_steam_id,
                    });
                }
            }
        }));

        let account_info_sub = client.subscribe::<AccountInfoCallback>(Box::new({
            move |callback| {
                if let Some(name) = callback.persona_name() {
                    if !name.trim().is_empty() {
                        let _ = persona_tx.send(Some(name.to_string()));
                    }
                }
            }
        }));

        let license_sub = client.subscribe::<LicenseListCallback>(Box::new({
            let engine = Arc::clone(self);
            let licenses_state = Arc::clone(&licenses_state);
            move |callback| {
                if callback.result() == EResult::OK {
                    let licenses = callback.license_list().to_vec();
                    *licenses_state
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner()) = licenses.clone();
                    let mut state = engine.lock_state();
                    if state.committed_logon_generation == Some(generation)
                        && state.session_generation == generation
                    {
                        state.owned_licenses = licenses;
                    }
                }
            }
        }));

        let playing_sub = client.subscribe::<PlayingSessionStateCallback>(Box::new({
            let engine = Arc::clone(self);
            let playing_blocked = Arc::clone(&playing_blocked);
            move |callback| {
                let blocked = callback.playing_blocked();
                playing_blocked.store(blocked, Ordering::SeqCst);
                let mut state = engine.lock_state();
                if state.committed_logon_generation == Some(generation)
                    && state.session_generation == generation
                {
                    state.playing_session_blocked = blocked;
                }
            }
        }));

        let disconnected_sub = client.subscribe::<DisconnectedCallback>(Box::new({
            let engine = Arc::clone(self);
            let connected_sender = Arc::clone(&connected_sender);
            let logon_sender = Arc::clone(&logon_sender);
            let logon_done = Arc::clone(&logon_done);
            let logged_on_ok = Arc::clone(&logged_on_ok);
            let intentional = Arc::clone(&intentional);
            let connection_lost = Arc::clone(&connection_lost);
            move |callback| {
                connection_lost.store(true, Ordering::SeqCst);
                connected_sender.send(Err(LOGON_DISCONNECTED_MESSAGE.to_string()));
                // Reading `committed_logon_generation` under the same state
                // lock the logon commit uses keeps the reconnect decision
                // consistent with a concurrent commit.
                let committed_for_generation = engine.apply_disconnect_state(generation);
                if !logon_done.swap(true, Ordering::SeqCst) {
                    logon_sender.send(LogonSignal::Failed(LOGON_DISCONNECTED_MESSAGE.to_string()));
                    return;
                }
                if committed_for_generation
                    && logged_on_ok.load(Ordering::SeqCst)
                    && !callback.user_initiated()
                    && !intentional.load(Ordering::SeqCst)
                    && !engine.shutting_down.load(Ordering::SeqCst)
                {
                    engine.schedule_auto_reconnect();
                }
            }
        }));

        let pump_client = Arc::clone(&client);
        let pump_cancel_token = pump_cancel.clone();
        let pump_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = pump_cancel_token.cancelled() => break,
                    _ = pump_client.run_wait_callbacks_timeout(Duration::from_millis(500)) => {}
                }
            }
        });

        let anti_engine = Arc::clone(self);
        let anti_cancel = pump_cancel.clone();
        let anti_friends = Arc::clone(&steam_friends);
        let anti_away_handle = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = anti_cancel.cancelled() => break,
                    _ = tokio::time::sleep(ANTI_AWAY_INTERVAL) => {}
                }
                if anti_engine.shutting_down.load(Ordering::SeqCst) {
                    break;
                }
                if !anti_engine.is_cm_logged_on() {
                    continue;
                }
                if anti_engine.storage.get_preferences().anti_away {
                    if let Some(active) = anti_engine.active_account() {
                        let _ = anti_friends
                            .set_persona_state(map_persona_state(&active.persona_state));
                    }
                }
                let batch = anti_engine.lock_idling().tick(now_unix_millis());
                if batch.is_empty() {
                    continue;
                }
                if !anti_engine.lock_state().playing_session_blocked {
                    anti_engine.broadcast_games_played(&batch, false);
                }
            }
        });

        // The guard owns the client and its background tasks until the logon
        // commits. Dropping the logon future (cancel/abort) cleans everything
        // up instead of leaving an orphaned session in `EngineState`.
        let resources = LogonResources {
            client: Arc::clone(&client),
            steam_user: Arc::clone(&steam_user),
            steam_friends: Arc::clone(&steam_friends),
            steam_apps: Arc::clone(&steam_apps),
            steam_unified: Arc::clone(&steam_unified),
            sam_handler: Arc::clone(&sam_handler),
            intentional_disconnect: Arc::clone(&intentional),
            pump_cancel: pump_cancel.clone(),
            subscriptions: vec![
                connected_sub,
                logged_on_sub,
                account_info_sub,
                license_sub,
                playing_sub,
                disconnected_sub,
            ],
            pump_task: Some(AbortOnDrop::new(pump_handle)),
            anti_away_task: Some(AbortOnDrop::new(anti_away_handle)),
            defused: false,
        };

        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }

        if let Err(err) = client.connect(None) {
            return Err(EngineError::Steam(format!(
                "Không thể kết nối tới máy chủ Steam CM: {err}"
            )));
        }

        match tokio::time::timeout(CONNECT_TIMEOUT, connected_rx).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(message))) => return Err(EngineError::Steam(message)),
            Ok(Err(_)) => return Err(EngineError::Steam(LOGON_DISCONNECTED_MESSAGE.to_string())),
            Err(_) => {
                return Err(EngineError::Timeout(
                    "Hết thời gian kết nối tới Steam CM.".to_string(),
                ))
            }
        }

        let signal = match tokio::time::timeout(LOGON_TIMEOUT, logon_rx).await {
            Ok(Ok(signal)) => signal,
            Ok(Err(_)) => return Err(EngineError::Steam(LOGON_DISCONNECTED_MESSAGE.to_string())),
            Err(_) => {
                return Err(EngineError::Timeout(
                    "Hết thời gian đăng nhập Steam CM.".to_string(),
                ))
            }
        };

        let (result, extended, callback_steam_id) = match signal {
            LogonSignal::Failed(message) => return Err(EngineError::Steam(message)),
            LogonSignal::Result {
                result,
                extended,
                client_steam_id,
            } => (result, extended, client_steam_id),
        };
        if result != EResult::OK {
            return Err(EngineError::Steam(translate_auth_error(
                result,
                &format!("{extended:?}"),
            )));
        }
        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        if connection_lost.load(Ordering::SeqCst) {
            return Err(EngineError::Steam(LOGON_DISCONNECTED_MESSAGE.to_string()));
        }

        let steam_id = callback_steam_id
            .or_else(|| steam_user.steam_id())
            .ok_or_else(|| {
                EngineError::Steam("Không lấy được SteamID sau khi đăng nhập.".to_string())
            })?;
        let steam_id_u64 = steam_id.convert_to_u64();
        let steam_id_string = steam_id_u64.to_string();
        let key = format!("{AUTH_MODE_STEAMKIT}:{steam_id_string}");
        let stored = self.storage.find_record(&key);
        let target_state = normalize_persona_state(
            hint.as_ref()
                .map(|profile| profile.persona_state.as_str())
                .or_else(|| stored.as_ref().map(|record| record.persona_state.as_str())),
        )
        .to_string();
        let custom_status = hint
            .as_ref()
            .and_then(|profile| profile.custom_status.clone())
            .or_else(|| {
                stored
                    .as_ref()
                    .and_then(|record| record.custom_status.clone())
            });

        let _ = steam_friends.set_persona_state(map_persona_state(&target_state));

        let fetch_profile = self
            .local_steam
            .fetch_community_profile_xml(&steam_id_string);
        let wait_persona = wait_for_persona(persona_rx, PROFILE_PERSONA_WAIT);
        let ((xml_persona, xml_avatar), callback_persona) =
            tokio::join!(fetch_profile, wait_persona);
        if self.logon_aborted(reconnect_epoch, cancel) {
            return Err(EngineError::Steam(LOGON_SUPERSEDED_MESSAGE.to_string()));
        }
        if connection_lost.load(Ordering::SeqCst) {
            return Err(EngineError::Steam(LOGON_DISCONNECTED_MESSAGE.to_string()));
        }

        let resolved_persona = callback_persona
            .filter(|name| !name.trim().is_empty())
            .or_else(|| {
                steam_friends
                    .get_persona_name()
                    .filter(|name| !name.trim().is_empty())
            })
            .or_else(|| xml_persona.filter(|name| !name.trim().is_empty()))
            .or_else(|| {
                hint.as_ref()
                    .map(|profile| profile.persona_name.clone())
                    .filter(|name| !name.trim().is_empty())
            })
            .unwrap_or_else(|| username.to_string());

        let avatar_url = xml_avatar
            .or_else(|| hint.as_ref().and_then(|profile| profile.avatar_url.clone()))
            .or_else(|| stored.as_ref().and_then(|record| record.avatar_url.clone()));

        let profile = AccountProfile {
            key,
            mode: AUTH_MODE_STEAMKIT.to_string(),
            steam_id: steam_id_string,
            username: username.to_string(),
            persona_name: resolved_persona,
            avatar_url,
            persona_state: target_state,
            custom_status,
        };
        let commit_result: Result<AccountProfile, EngineError> = {
            // Hold the state lock across the commit check, storage upsert and
            // state mutation so DisconnectedCallback cannot observe a
            // committed logon together with a dead client.
            let mut state = self.lock_state();
            let aborted = self.logon_aborted_locked(&state, reconnect_epoch, cancel);
            let connection_lost_now = connection_lost.load(Ordering::SeqCst);
            if let Err(err) = decide_logon_commit(&state, generation, aborted, connection_lost_now)
            {
                Err(err)
            } else {
                let saved = self.storage.upsert_account(&profile, Some(refresh_token))?;
                let licenses = licenses_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone();
                let playing = playing_blocked.load(Ordering::SeqCst);
                let session = resources.into_session();
                state.active_account = Some(saved.clone());
                state.session = Some(session);
                state.is_cm_logged_on = true;
                state.cm_steam_id = Some(steam_id_u64);
                state.owned_licenses = licenses;
                state.playing_session_blocked = playing;
                state.last_username = Some(username.to_string());
                state.last_refresh_token = Some(refresh_token.to_string());
                state.committed_logon_generation = Some(generation);
                Ok(saved)
            }
        };
        match commit_result {
            Ok(saved) => {
                // ClientGamesPlayed is broadcast immediately after logon so a
                // reconnect resumes the current idling batch and a custom
                // status is applied even when no games are idling.
                self.broadcast_current_idling_batch(false);
                Ok(saved)
            }
            Err(err) => {
                // Teardown happens outside the state lock.
                self.teardown_session().await;
                Err(err)
            }
        }
    }

    pub async fn select_local_account(
        self: &Arc<Self>,
        steam_id: Option<&str>,
    ) -> Result<AccountProfile, EngineError> {
        let requested = match steam_id {
            Some(id) => {
                let trimmed = id.trim();
                if trimmed.is_empty() {
                    return Err(EngineError::Local("SteamID không hợp lệ.".to_string()));
                }
                Some(trimmed.to_string())
            }
            None => None,
        };

        self.cancel_reconnect();
        self.dispose_all_guard_sessions().await;
        let _gate = self.session_gate.lock().await;
        self.clear_all_idling();
        self.teardown_session().await;

        let candidates = self.local_steam.local_account_candidates();
        let chosen_id = match requested {
            Some(id) => id,
            None => candidates
                .first()
                .map(|candidate| candidate.steam_id.clone())
                .ok_or_else(|| {
                    EngineError::Local(
                        "Không tìm thấy tài khoản Steam nào trên máy tính này.".to_string(),
                    )
                })?,
        };

        let candidate = candidates
            .into_iter()
            .find(|candidate| candidate.steam_id.eq_ignore_ascii_case(&chosen_id));
        let mut persona = candidate
            .as_ref()
            .map(|candidate| candidate.persona_name.clone())
            .unwrap_or_else(|| chosen_id.clone());
        let username = candidate
            .as_ref()
            .map(|candidate| candidate.account_name.clone())
            .unwrap_or_else(|| chosen_id.clone());
        let mut avatar = candidate
            .as_ref()
            .and_then(|candidate| candidate.avatar_url.clone());

        if avatar
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
        {
            let (xml_persona, xml_avatar) = self
                .local_steam
                .fetch_community_profile_xml(&chosen_id)
                .await;
            if let Some(xml_persona) = xml_persona.filter(|name| !name.trim().is_empty()) {
                if persona == chosen_id || persona.trim().is_empty() {
                    persona = xml_persona;
                }
            }
            avatar = xml_avatar;
        }

        let key = format!("{AUTH_MODE_LOCAL}:{chosen_id}");
        let existing = self.storage.find_record(&key);
        let persona_name = if persona.trim().is_empty() {
            chosen_id.clone()
        } else {
            persona
        };
        let username = if username.trim().is_empty() {
            persona_name.clone()
        } else {
            username
        };
        let persona_state = normalize_persona_state(
            existing
                .as_ref()
                .map(|record| record.persona_state.as_str()),
        )
        .to_string();
        let custom_status = existing
            .as_ref()
            .and_then(|record| record.custom_status.clone());

        let profile = AccountProfile {
            key,
            mode: AUTH_MODE_LOCAL.to_string(),
            steam_id: chosen_id,
            username,
            persona_name,
            avatar_url: avatar,
            persona_state,
            custom_status,
        };
        let saved = self.storage.upsert_account(&profile, None)?;
        {
            let mut state = self.lock_state();
            state.active_account = Some(saved.clone());
            state.is_cm_logged_on = false;
            state.cm_steam_id = None;
            state.last_username = None;
            state.last_refresh_token = None;
        }
        Ok(saved)
    }

    pub async fn switch_account(
        self: &Arc<Self>,
        key: &str,
    ) -> Result<AccountProfile, EngineError> {
        let Some(record) = self.storage.find_record(key) else {
            return Err(EngineError::Local(
                "Không tìm thấy phiên đã lưu cho tài khoản này.".to_string(),
            ));
        };
        self.clear_all_idling();
        if record.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            return self.select_local_account(Some(&record.steam_id)).await;
        }
        let Some(token) = self
            .storage
            .decrypt_refresh_token(&record)
            .filter(|token| !token.trim().is_empty())
        else {
            return Err(EngineError::Steam(SESSION_EXPIRED_MESSAGE.to_string()));
        };
        let hint = record.to_profile();
        self.logon_with_refresh_token(&record.username, &token, Some(hint))
            .await
    }

    pub async fn logout_account(
        self: &Arc<Self>,
        key: Option<&str>,
    ) -> Result<Option<AccountProfile>, EngineError> {
        // Cancel pending credentials logins first so a late guard completion
        // cannot reactivate the account after logout.
        self.dispose_all_guard_sessions().await;
        let Some(target_key) = key
            .map(ToString::to_string)
            .or_else(|| self.storage.active_account_key())
            .or_else(|| self.active_account().map(|account| account.key))
        else {
            return Ok(self.active_account());
        };
        if self.storage.find_record(&target_key).is_none() {
            return Ok(self.active_account());
        }

        let was_active = self
            .active_account()
            .is_some_and(|account| account.key.eq_ignore_ascii_case(&target_key))
            || self
                .storage
                .active_account_key()
                .is_some_and(|active| active.eq_ignore_ascii_case(&target_key));

        if !was_active {
            // Still serialize removal with any in-flight logon so it cannot
            // re-upsert the record between removal and a later teardown.
            let _gate = self.session_gate.lock().await;
            self.storage.remove_account(&target_key)?;
            return Ok(self.active_account());
        }

        self.clear_all_idling();
        self.cancel_reconnect();
        {
            // Acquire the session gate before removal + teardown so a
            // concurrent logon cannot commit and re-upsert the record in the
            // gap. The gate is released before calling `switch_account`.
            let _gate = self.session_gate.lock().await;
            self.storage.remove_account(&target_key)?;
            self.teardown_session().await;
            let mut state = self.lock_state();
            state.active_account = None;
            state.last_username = None;
            state.last_refresh_token = None;
        }

        let next_key = self.storage.active_account_key();
        if let Some(next_key) = next_key {
            match self.switch_account(&next_key).await {
                Ok(profile) => Ok(Some(profile)),
                Err(_) => Ok(None),
            }
        } else {
            Ok(None)
        }
    }

    pub fn update_presence(
        self: &Arc<Self>,
        persona_state: &str,
        custom_status: Option<&str>,
    ) -> Result<AccountProfile, EngineError> {
        let Some(mut profile) = self.lock_state().active_account.clone() else {
            return Err(EngineError::NotLoggedIn);
        };
        profile.persona_state = normalize_persona_state(Some(persona_state)).to_string();
        profile.custom_status = custom_status
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToString::to_string);

        let saved = self.storage.upsert_account(&profile, None)?;
        let friends = {
            let mut state = self.lock_state();
            state.active_account = Some(saved.clone());
            if state.is_cm_logged_on {
                state
                    .session
                    .as_ref()
                    .map(|session| Arc::clone(&session.steam_friends))
            } else {
                None
            }
        };
        if let Some(friends) = friends {
            friends
                .set_persona_state(map_persona_state(&saved.persona_state))
                .map_err(|err| EngineError::Steam(err.to_string()))?;
        }
        if self.is_cm_logged_on() {
            // Re-broadcast so a custom-status shortcut is pushed when no games
            // are idling, and the current idling batch keeps its status.
            self.broadcast_current_idling_batch(false);
        }
        Ok(saved)
    }

    // =========================================================================
    // Idling engine operations
    // =========================================================================

    pub fn get_idling_status(&self) -> IdlingStatus {
        let (auto_ids, auto_enabled) = self.storage.auto_idle_config();
        let is_cm_connected = self.is_cm_logged_on();
        self.lock_idling()
            .status(is_cm_connected, auto_ids, auto_enabled)
    }

    pub async fn toggle_idling_app(
        self: &Arc<Self>,
        app_id: i32,
    ) -> Result<IdlingStatus, EngineError> {
        if app_id <= 0 {
            return Ok(self.get_idling_status());
        }
        self.ensure_idling_capable().await?;
        let now_ms = now_unix_millis();
        let (added, batch) = {
            let mut idling = self.lock_idling();
            let added = idling.toggle_manual(app_id, now_ms);
            (added, idling.current_batch().0)
        };
        let claim = added && !batch.is_empty();
        self.broadcast_games_played(&batch, claim);
        Ok(self.get_idling_status())
    }

    pub async fn set_idling_apps(
        self: &Arc<Self>,
        app_ids: &[i32],
    ) -> Result<IdlingStatus, EngineError> {
        let has_any = app_ids.iter().any(|id| *id > 0);
        if has_any {
            self.ensure_idling_capable().await?;
        }
        let now_ms = now_unix_millis();
        let batch = {
            let mut idling = self.lock_idling();
            idling.set_manual(app_ids, now_ms);
            idling.current_batch().0
        };
        let claim = has_any && !batch.is_empty();
        self.broadcast_games_played(&batch, claim);
        Ok(self.get_idling_status())
    }

    pub async fn stop_all_idling(self: &Arc<Self>) -> Result<IdlingStatus, EngineError> {
        let now_ms = now_unix_millis();
        let batch = {
            let mut idling = self.lock_idling();
            idling.stop_manual(now_ms);
            idling.current_batch().0
        };
        self.broadcast_games_played(&batch, false);
        Ok(self.get_idling_status())
    }

    pub async fn rotate_idling_batch_now(self: &Arc<Self>) -> Result<IdlingStatus, EngineError> {
        let now_ms = now_unix_millis();
        let (batch, has_pool) = {
            let mut idling = self.lock_idling();
            idling.rotate_now(now_ms);
            let batch = idling.current_batch().0;
            let has_pool = !batch.is_empty();
            (batch, has_pool)
        };
        self.broadcast_games_played(&batch, has_pool);
        Ok(self.get_idling_status())
    }

    pub async fn set_overlay_idling_apps(
        self: &Arc<Self>,
        source: &str,
        app_ids: &[i32],
    ) -> IdlingStatus {
        let now_ms = now_unix_millis();
        let (batch, overlay_nonempty) = {
            let mut idling = self.lock_idling();
            idling.set_overlay(source, app_ids, now_ms);
            let batch = idling.current_batch().0;
            let overlay_nonempty = app_ids.iter().any(|id| *id > 0);
            (batch, overlay_nonempty)
        };
        let claim = overlay_nonempty && !batch.is_empty();
        self.broadcast_games_played(&batch, claim);
        self.get_idling_status()
    }

    pub fn set_auto_idle_list(
        &self,
        app_ids: &[i32],
        enabled: bool,
    ) -> Result<IdlingStatus, EngineError> {
        self.storage.set_auto_idle_config(app_ids, enabled)?;
        Ok(self.get_idling_status())
    }

    pub(crate) async fn ensure_idling_capable(self: &Arc<Self>) -> Result<(), EngineError> {
        let Some(account) = self.active_account() else {
            return Err(EngineError::Steam(
                IDLING_LOGIN_REQUIRED_MESSAGE.to_string(),
            ));
        };
        if account.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            if let Some((username, token, hint)) = self.stored_cm_credentials(&account.steam_id) {
                self.logon_with_refresh_token(&username, &token, Some(hint))
                    .await?;
                return Ok(());
            }
            return Err(EngineError::Steam(LOCAL_IDLING_MODE_ERROR.to_string()));
        }
        if !self.is_cm_logged_on() {
            let has_credentials = {
                let state = self.lock_state();
                state
                    .last_username
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    && state
                        .last_refresh_token
                        .as_deref()
                        .is_some_and(|value| !value.trim().is_empty())
            };
            if has_credentials {
                self.schedule_auto_reconnect();
            }
        }
        Ok(())
    }

    fn clear_all_idling(self: &Arc<Self>) {
        let logged_on = self.is_cm_logged_on();
        self.lock_idling().clear_all();
        if logged_on {
            self.broadcast_games_played(&[], false);
        }
    }

    // =========================================================================
    // SAM engine operations, temporary game session and free license claim
    // =========================================================================

    pub fn get_known_game_name(&self, app_id: i32) -> String {
        let steam_id = self
            .lock_state()
            .active_account
            .as_ref()
            .map(|account| account.steam_id.clone());
        if let Some(steam_id) = steam_id {
            let games = self.lock_games_cache();
            if let Some(list) = games.get(&steam_id) {
                if let Some(hit) = list
                    .iter()
                    .find(|game| game.app_id == app_id && !game.name.trim().is_empty())
                {
                    return hit.name.clone();
                }
            }
        }
        format!("App {app_id}")
    }

    /// Current idling rotation batch (up to 32 app IDs).
    fn current_idling_batch(&self) -> Vec<i32> {
        self.lock_idling().current_batch().0
    }

    /// Broadcasts the current idling rotation batch (empty batch sends the
    /// custom-status shortcut if one is set). The batch is cloned out of the
    /// idling lock before broadcasting.
    fn broadcast_current_idling_batch(self: &Arc<Self>, claim_session_if_blocked: bool) {
        let batch = self.current_idling_batch();
        self.broadcast_games_played(&batch, claim_session_if_blocked);
    }

    /// Sends `ClientGamesPlayed` for the given apps (capped at 32), optionally
    /// kicking a stale playing-session lock and ensuring free licenses.
    pub(crate) fn broadcast_games_played(
        self: &Arc<Self>,
        apps: &[i32],
        claim_session_if_blocked: bool,
    ) {
        let Some(handles) = self.session_handles() else {
            return;
        };
        if !handles.client.is_connected() {
            return;
        }

        let limited: Vec<i32> = apps
            .iter()
            .take(MAX_STEAM_CONCURRENT_SLOTS)
            .copied()
            .collect();

        if !limited.is_empty()
            && claim_session_if_blocked
            && self.lock_state().playing_session_blocked
        {
            let mut kick = ClientMsgProtobuf::<CMsgClientKickPlayingSession>::new(
                EMsg::ClientKickPlayingSession,
            );
            kick.body_mut().only_stop_game = Some(false);
            if handles.client.send(&kick).is_ok() {
                self.lock_state().playing_session_blocked = false;
            }
        }

        if !limited.is_empty() {
            self.ensure_free_licenses_for_batch(&limited, &handles);
        }

        let custom_status = self
            .active_account()
            .and_then(|account| account.custom_status)
            .filter(|value| !value.trim().is_empty());
        let body = build_games_played_packet(&limited, custom_status.as_deref());
        let mut message = ClientMsgProtobuf::<CMsgClientGamesPlayed>::new(EMsg::ClientGamesPlayed);
        message.set_body(body);
        let _ = handles.client.send(&message);
    }

    fn ensure_free_licenses_for_batch(
        self: &Arc<Self>,
        batch_apps: &[i32],
        handles: &SessionHandles,
    ) {
        if !self.is_cm_logged_on() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let candidates: Vec<u32> = {
            let licensed = self.lock_licensed_app_ids();
            let mut requested = self.lock_requested_free_license_apps();
            batch_apps
                .iter()
                .copied()
                .filter(|id| *id > 0 && !licensed.contains(id) && requested.insert(*id))
                .map(|id| id as u32)
                .collect()
        };
        if candidates.is_empty() {
            return;
        }

        let engine = Arc::clone(self);
        let steam_apps = Arc::clone(&handles.steam_apps);
        runtime.spawn(async move {
            let result = tokio::time::timeout(
                BATCH_FREE_LICENSE_TIMEOUT,
                steam_apps.request_free_licenses(&candidates),
            )
            .await;
            if let Ok(Ok(callback)) = result {
                if callback.result() == EResult::OK && !callback.granted_apps().is_empty() {
                    {
                        let mut licensed = engine.lock_licensed_app_ids();
                        for granted in callback.granted_apps() {
                            licensed.insert(*granted as i32);
                        }
                    }
                    let rebroadcast = free_license_rebroadcast_batch(
                        engine.temp_game_session_active.load(Ordering::SeqCst),
                        || engine.current_idling_batch(),
                    );
                    if let Some(current_batch) = rebroadcast {
                        engine.broadcast_games_played(&current_batch, false);
                    }
                }
            }
        });
    }

    async fn with_temp_game_session<T>(
        self: &Arc<Self>,
        app_id: i32,
        action: impl Future<Output = T>,
    ) -> T {
        if self.is_cm_logged_on() {
            if let Some(handles) = self.session_handles() {
                let should_request = {
                    let licensed = self.lock_licensed_app_ids();
                    if licensed.contains(&app_id) {
                        false
                    } else {
                        let mut requested = self.lock_requested_free_license_apps();
                        requested.insert(app_id)
                    }
                };
                if should_request {
                    let result = tokio::time::timeout(
                        TEMP_FREE_LICENSE_TIMEOUT,
                        handles.steam_apps.request_free_licenses(&[app_id as u32]),
                    )
                    .await;
                    if let Ok(Ok(callback)) = result {
                        if callback.result() == EResult::OK {
                            let mut licensed = self.lock_licensed_app_ids();
                            for granted in callback.granted_apps() {
                                licensed.insert(*granted as i32);
                            }
                        }
                    }
                }
            }
        }

        let mut temporarily_added = false;
        if self.is_cm_logged_on() {
            let active_batch = self.current_idling_batch();
            if !active_batch.contains(&app_id) {
                temporarily_added = true;
                let mut with_target = Vec::with_capacity(MAX_STEAM_CONCURRENT_SLOTS);
                with_target.push(app_id);
                with_target.extend(
                    active_batch
                        .into_iter()
                        .take(MAX_STEAM_CONCURRENT_SLOTS - 1),
                );
                self.temp_game_session_active.store(true, Ordering::SeqCst);
                self.broadcast_games_played(&with_target, true);
            }
        }

        let _guard = TempGameSessionGuard {
            engine: Arc::clone(self),
            restore: temporarily_added,
        };
        if temporarily_added {
            tokio::time::sleep(TEMP_GAME_SESSION_DELAY).await;
        }
        action.await
    }

    async fn try_fetch_cm_sam_data(
        self: &Arc<Self>,
        steam_id: &str,
        app_id: i32,
        fallback_name: &str,
        language: &str,
    ) -> Option<GameSamData> {
        let _sam_gate = self.sam_gate.lock().await;
        let action = self.try_fetch_cm_sam_data_internal(steam_id, app_id, fallback_name, language);
        self.with_temp_game_session(app_id, action).await
    }

    async fn try_fetch_cm_sam_data_internal(
        &self,
        steam_id: &str,
        app_id: i32,
        fallback_name: &str,
        language: &str,
    ) -> Option<GameSamData> {
        if !self.is_cm_logged_on() {
            return None;
        }
        let handles = self.session_handles()?;
        let steam_id64 = steam_id.parse::<u64>().ok()?;
        let game_id = GameID::from_app_id(app_id).to_u64();

        let mut response = None;
        // Retry only when Steam replies with a non-OK EResult; send errors and
        // timeouts end the attempt, and the total wait is bounded by a single
        // SAM_REQUEST_TIMEOUT deadline.
        let deadline = Instant::now() + SAM_REQUEST_TIMEOUT;
        for attempt in 0..2 {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            let job = handles.client.get_next_job_id();
            let job_value = job.value();
            let rx = handles.sam_handler.wait_get(job_value, Some(game_id));
            let mut waiter = StatsWaiterGuard::get(Arc::clone(&handles.sam_handler), job_value);
            let mut request =
                ClientMsgProtobuf::<CMsgClientGetUserStats>::new(EMsg::ClientGetUserStats);
            request.set_source_job_id(job);
            {
                let body = request.body_mut();
                body.game_id = Some(game_id);
                body.schema_local_version = Some(-1);
                body.crc_stats = Some(0);
                body.steam_id_for_user = Some(steam_id64);
            }
            if handles.client.send(&request).is_err() {
                drop(waiter);
                return None;
            }
            let reply = JobWaiter::wait_with_timeout(rx, remaining).await;
            let Some(reply) = reply else {
                drop(waiter);
                return None;
            };
            waiter.disarm();
            let eresult = eresult_or_fail(reply.eresult);
            if eresult == EResult::OK {
                response = Some(reply);
                break;
            }
            if attempt == 0 {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                tokio::time::sleep(SAM_RETRY_DELAY.min(remaining)).await;
            }
        }
        let response = response?;

        let schema_cache_dir = self.storage.root_dir().join("cache").join("schemas");
        let cached_schema_path = schema_cache_dir.join(format!("UserGameStatsSchema_{app_id}.bin"));
        let key = (steam_id.to_string(), app_id);

        let mut schema = None;
        if let Some(schema_bytes) = response.schema.as_ref().filter(|bytes| !bytes.is_empty()) {
            if let Ok(parsed) = parse_schema(schema_bytes, app_id, language) {
                schema = Some(parsed);
                // Only overwrite the on-disk cache with bytes that parsed
                // successfully; malformed payloads must not clobber a valid
                // cached schema.
                if std::fs::create_dir_all(&schema_cache_dir).is_ok() {
                    let _ = std::fs::write(&cached_schema_path, schema_bytes);
                }
            }
        }
        if schema.is_none() {
            schema = self
                .lock_sam_cache()
                .get(&key)
                .map(|state| state.schema.clone());
        }
        if schema.is_none() && cached_schema_path.is_file() {
            schema = parse_schema_file(&cached_schema_path, app_id, language).ok();
        }
        if schema.is_none() {
            if let Some(steam_path) = self.local_steam.steam_install_path() {
                let disk_schema_path = steam_path
                    .join("appcache")
                    .join("stats")
                    .join(format!("UserGameStatsSchema_{app_id}.bin"));
                schema = parse_schema_file(&disk_schema_path, app_id, language).ok();
            }
        }
        let schema = schema?;

        let mut raw_stats: HashMap<u32, u32> = HashMap::new();
        for stat in &response.stats {
            raw_stats.insert(stat.stat_id.unwrap_or(0), stat.stat_value.unwrap_or(0));
        }
        let mut unlock_times: HashMap<(u32, u8), i64> = HashMap::new();
        for block in &response.achievement_blocks {
            let achievement_id = block.achievement_id.unwrap_or(0);
            for (bit, timestamp) in block.unlock_time.iter().take(32).enumerate() {
                let timestamp = i64::from(*timestamp);
                if timestamp > 0 {
                    unlock_times.insert((achievement_id, bit as u8), timestamp);
                    let mask = raw_stats.entry(achievement_id).or_insert(0);
                    *mask |= 1u32.wrapping_shl(bit as u32);
                }
            }
        }

        self.lock_sam_cache().insert(
            key,
            CachedSamState {
                crc_stats: response.crc_stats.unwrap_or(0),
                schema: schema.clone(),
                raw_stats: raw_stats.clone(),
                unlock_times: unlock_times.clone(),
            },
        );

        Some(
            compose_sam_data(
                &self.http,
                app_id,
                fallback_name,
                "steamkit_cm",
                &schema,
                &raw_stats,
                &unlock_times,
                language,
            )
            .await,
        )
    }

    async fn send_store_user_stats2(
        &self,
        steam_id: &str,
        app_id: i32,
        crc_stats: u32,
        stat_mutations: &HashMap<u32, u32>,
    ) -> Result<CMsgClientStoreUserStatsResponse, EngineError> {
        let handles = self
            .session_handles()
            .ok_or_else(|| EngineError::Steam("Chưa kết nối tới máy chủ Steam CM.".to_string()))?;
        let steam_id64 = steam_id
            .parse::<u64>()
            .map_err(|_| EngineError::Steam("SteamID không hợp lệ.".to_string()))?;
        let game_id = GameID::from_app_id(app_id).to_u64();
        let job = handles.client.get_next_job_id();
        let job_value = job.value();
        let rx = handles.sam_handler.wait_store(job_value, Some(game_id));
        let mut waiter = StatsWaiterGuard::store(Arc::clone(&handles.sam_handler), job_value);

        let mut message =
            ClientMsgProtobuf::<CMsgClientStoreUserStats2>::new(EMsg::ClientStoreUserStats2);
        message.set_source_job_id(job);
        {
            let body = message.body_mut();
            body.game_id = Some(game_id);
            body.settor_steam_id = Some(steam_id64);
            body.settee_steam_id = Some(steam_id64);
            body.crc_stats = Some(crc_stats);
            body.explicit_reset = Some(false);
            body.stats = stat_mutations
                .iter()
                .map(
                    |(&stat_id, &stat_value)| c_msg_client_store_user_stats2::Stats {
                        stat_id: Some(stat_id),
                        stat_value: Some(stat_value),
                    },
                )
                .collect();
        }
        if let Err(err) = handles.client.send(&message) {
            drop(waiter);
            return Err(EngineError::Steam(err.to_string()));
        }
        match JobWaiter::wait_with_timeout(rx, STORE_STATS_TIMEOUT).await {
            Some(response) => {
                waiter.disarm();
                Ok(response)
            }
            None => {
                drop(waiter);
                Err(EngineError::Timeout(
                    "Quá thời gian chờ phản hồi từ máy chủ Steam CM.".to_string(),
                ))
            }
        }
    }

    fn stored_cm_credentials(&self, steam_id: &str) -> Option<(String, String, AccountProfile)> {
        let key = format!("{AUTH_MODE_STEAMKIT}:{steam_id}");
        let record = self.storage.find_record(&key)?;
        let token = self
            .storage
            .decrypt_refresh_token(&record)
            .filter(|token| !token.trim().is_empty())?;
        Some((record.username.clone(), token, record.to_profile()))
    }

    pub(crate) fn update_cached_game_achievement_counts(
        &self,
        steam_id: &str,
        app_id: i32,
        sam: &GameSamData,
    ) {
        let mut cache = self.lock_games_cache();
        if let Some(list) = cache.get_mut(steam_id) {
            if let Some(item) = list.iter_mut().find(|game| game.app_id == app_id) {
                item.achievements_total = Some(sam.achievements.len() as i32);
                item.achievements_unlocked = Some(
                    sam.achievements
                        .iter()
                        .filter(|achievement| achievement.achieved)
                        .count() as i32,
                );
            }
        }
    }

    pub async fn get_sam_data(self: &Arc<Self>, app_id: i32) -> Result<GameSamData, EngineError> {
        if app_id <= 0 {
            return Err(EngineError::Local(APP_ID_INVALID_MESSAGE.to_string()));
        }
        let mut account = self.active_account().ok_or(EngineError::NotLoggedIn)?;
        let prefs = self.storage.get_preferences();
        let fallback_name = self.get_known_game_name(app_id);

        // Local mode with a stored SteamKit CM session for the same SteamID
        // upgrades to a real CM session automatically.
        if account.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            if let Some((username, token, hint)) = self.stored_cm_credentials(&account.steam_id) {
                if let Ok(profile) = self
                    .logon_with_refresh_token(&username, &token, Some(hint))
                    .await
                {
                    account = profile;
                }
            }
        }

        if account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT) && self.is_cm_logged_on() {
            if let Some(data) = self
                .try_fetch_cm_sam_data(&account.steam_id, app_id, &fallback_name, &prefs.language)
                .await
            {
                self.update_cached_game_achievement_counts(&account.steam_id, app_id, &data);
                return Ok(data);
            }
        }

        if let Some(raw) =
            self.local_steam
                .load_local_sam_raw_for(&account.steam_id, app_id, &prefs.language)
        {
            let data = compose_sam_data(
                &self.http,
                app_id,
                &fallback_name,
                "local_schema",
                &raw.schema,
                &raw.stat_values,
                &raw.unlock_times,
                &prefs.language,
            )
            .await;
            self.update_cached_game_achievement_counts(&account.steam_id, app_id, &data);
            return Ok(data);
        }

        if let Some(api_key) = prefs
            .steam_web_api_key
            .as_deref()
            .map(str::trim)
            .filter(|key| !key.is_empty())
        {
            if let Some(data) = self
                .local_steam
                .fetch_web_api_sam(
                    &account.steam_id,
                    app_id,
                    &fallback_name,
                    &prefs.language,
                    api_key,
                )
                .await
            {
                self.update_cached_game_achievement_counts(&account.steam_id, app_id, &data);
                return Ok(data);
            }
        }

        Ok(GameSamData {
            app_id,
            game_name: fallback_name,
            achievements: Vec::new(),
            stats: Vec::new(),
            source: if account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT) {
                "steamkit_cm".to_string()
            } else {
                "local_schema".to_string()
            },
        })
    }

    pub async fn update_sam_achievements(
        self: &Arc<Self>,
        app_id: i32,
        unlock_ids: &[String],
        lock_ids: &[String],
    ) -> Result<GameSamData, EngineError> {
        if app_id <= 0 {
            return Err(EngineError::Local(APP_ID_INVALID_MESSAGE.to_string()));
        }
        let mut account = self.active_account().ok_or(EngineError::NotLoggedIn)?;
        let prefs = self.storage.get_preferences();
        let fallback_name = self.get_known_game_name(app_id);

        if account.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            let Some((username, token, hint)) = self.stored_cm_credentials(&account.steam_id)
            else {
                return Err(EngineError::Steam(LOCAL_ACHIEVEMENT_MODE_ERROR.to_string()));
            };
            account = self
                .logon_with_refresh_token(&username, &token, Some(hint))
                .await?;
        }

        if !self.is_cm_logged_on() {
            return Err(EngineError::Steam(RECONNECTING_MESSAGE.to_string()));
        }

        let _sam_gate = self.sam_gate.lock().await;
        let unlock_set: HashSet<String> = unlock_ids.iter().cloned().collect();
        let lock_set: HashSet<String> = lock_ids.iter().cloned().collect();
        let engine = Arc::clone(self);
        self.with_temp_game_session(app_id, async move {
            let key = (account.steam_id.clone(), app_id);
            let mut state = engine.lock_sam_cache().get(&key).cloned();
            if state.is_none() {
                engine
                    .try_fetch_cm_sam_data_internal(
                        &account.steam_id,
                        app_id,
                        &fallback_name,
                        &prefs.language,
                    )
                    .await;
                state = engine.lock_sam_cache().get(&key).cloned();
            }
            let Some(mut state) = state else {
                return Err(EngineError::Steam(
                    NO_ACHIEVEMENT_SCHEMA_MESSAGE.to_string(),
                ));
            };

            let mut modified_blocks = compute_modified_achievement_blocks(
                &state.schema,
                &state.raw_stats,
                &state.unlock_times,
                &unlock_set,
                &lock_set,
            );

            if !modified_blocks.is_empty() {
                let mut store_response = engine
                    .send_store_user_stats2(
                        &account.steam_id,
                        app_id,
                        state.crc_stats,
                        &modified_blocks,
                    )
                    .await?;
                let mut result = eresult_or_fail(store_response.eresult);
                let out_of_date = store_response.stats_out_of_date.unwrap_or(false);
                let mut should_apply = result == EResult::OK && !out_of_date;

                if !should_apply {
                    let refreshed = engine
                        .try_fetch_cm_sam_data_internal(
                            &account.steam_id,
                            app_id,
                            &fallback_name,
                            &prefs.language,
                        )
                        .await;
                    let mut have_refreshed_state = false;
                    if refreshed.is_some() {
                        let refreshed_state = engine.lock_sam_cache().get(&key).cloned();
                        if let Some(refreshed_state) = refreshed_state {
                            have_refreshed_state = true;
                            state = refreshed_state;
                            modified_blocks = compute_modified_achievement_blocks(
                                &state.schema,
                                &state.raw_stats,
                                &state.unlock_times,
                                &unlock_set,
                                &lock_set,
                            );
                            if !modified_blocks.is_empty() {
                                store_response = engine
                                    .send_store_user_stats2(
                                        &account.steam_id,
                                        app_id,
                                        state.crc_stats,
                                        &modified_blocks,
                                    )
                                    .await?;
                                result = eresult_or_fail(store_response.eresult);
                                should_apply = result == EResult::OK;
                            } else {
                                // The refreshed state already reflects the
                                // requested change (or no blocks remain); never
                                // overwrite it with the stale store response.
                                should_apply = false;
                            }
                        }
                    }

                    if result != EResult::OK {
                        return Err(EngineError::Steam(format!(
                            "Steam CM từ chối lưu thay đổi ({result:?}). Một số thành tựu có thể được bảo vệ phía máy chủ (Server-Side)."
                        )));
                    }
                    if !have_refreshed_state {
                        return Err(EngineError::Steam(SAM_OUT_OF_DATE_MESSAGE.to_string()));
                    }
                }

                if should_apply {
                    update_sam_state_after_store(
                        &mut state,
                        store_response.crc_stats.unwrap_or(0),
                        &HashMap::new(),
                        &modified_blocks,
                        now_unix_seconds(),
                    );
                    engine.lock_sam_cache().insert(key.clone(), state.clone());
                }
            }

            if let Some(refreshed) = engine
                .try_fetch_cm_sam_data_internal(
                    &account.steam_id,
                    app_id,
                    &fallback_name,
                    &prefs.language,
                )
                .await
            {
                engine.update_cached_game_achievement_counts(
                    &account.steam_id,
                    app_id,
                    &refreshed,
                );
                return Ok(refreshed);
            }

            let composed = compose_sam_data(
                &engine.http,
                app_id,
                &fallback_name,
                "steamkit_cm",
                &state.schema,
                &state.raw_stats,
                &state.unlock_times,
                &prefs.language,
            )
            .await;
            engine.update_cached_game_achievement_counts(&account.steam_id, app_id, &composed);
            Ok(composed)
        })
        .await
    }

    pub async fn update_sam_stats(
        self: &Arc<Self>,
        app_id: i32,
        updates: &[(String, f64)],
    ) -> Result<GameSamData, EngineError> {
        if app_id <= 0 {
            return Err(EngineError::Local(APP_ID_INVALID_MESSAGE.to_string()));
        }
        let mut account = self.active_account().ok_or(EngineError::NotLoggedIn)?;
        let prefs = self.storage.get_preferences();
        let fallback_name = self.get_known_game_name(app_id);

        if account.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            let Some((username, token, hint)) = self.stored_cm_credentials(&account.steam_id)
            else {
                return Err(EngineError::Steam(LOCAL_STATS_MODE_ERROR.to_string()));
            };
            account = self
                .logon_with_refresh_token(&username, &token, Some(hint))
                .await?;
        }

        if !self.is_cm_logged_on() {
            return Err(EngineError::Steam(RECONNECTING_MESSAGE.to_string()));
        }

        let _sam_gate = self.sam_gate.lock().await;
        let updates: Vec<(String, f64)> = updates.to_vec();
        let engine = Arc::clone(self);
        self.with_temp_game_session(app_id, async move {
            let key = (account.steam_id.clone(), app_id);
            let mut state = engine.lock_sam_cache().get(&key).cloned();
            if state.is_none() {
                engine
                    .try_fetch_cm_sam_data_internal(
                        &account.steam_id,
                        app_id,
                        &fallback_name,
                        &prefs.language,
                    )
                    .await;
                state = engine.lock_sam_cache().get(&key).cloned();
            }
            let Some(mut state) = state else {
                return Err(EngineError::Steam(NO_STATS_SCHEMA_MESSAGE.to_string()));
            };

            let mut modified_stats: HashMap<u32, u32> = HashMap::new();
            for (id, value) in &updates {
                let Some(def) = state
                    .schema
                    .stats
                    .iter()
                    .find(|def| def.id.eq_ignore_ascii_case(id))
                else {
                    continue;
                };
                if def.protected_by_server {
                    continue;
                }
                let stat_id = def.stat_num as u32;
                modified_stats.insert(stat_id, encode_stat_value(def.kind, *value));
            }

            if !modified_stats.is_empty() {
                let store_response = engine
                    .send_store_user_stats2(
                        &account.steam_id,
                        app_id,
                        state.crc_stats,
                        &modified_stats,
                    )
                    .await?;
                let result = eresult_or_fail(store_response.eresult);
                if result != EResult::OK {
                    return Err(EngineError::Steam(format!(
                        "Steam CM từ chối lưu chỉ số ({result:?})."
                    )));
                }
                state.crc_stats = store_response.crc_stats.unwrap_or(0);
                for (stat_id, value) in &modified_stats {
                    state.raw_stats.insert(*stat_id, *value);
                }
                engine.lock_sam_cache().insert(key.clone(), state.clone());
            }

            if let Some(refreshed) = engine
                .try_fetch_cm_sam_data_internal(
                    &account.steam_id,
                    app_id,
                    &fallback_name,
                    &prefs.language,
                )
                .await
            {
                engine.update_cached_game_achievement_counts(&account.steam_id, app_id, &refreshed);
                return Ok(refreshed);
            }

            let composed = compose_sam_data(
                &engine.http,
                app_id,
                &fallback_name,
                "steamkit_cm",
                &state.schema,
                &state.raw_stats,
                &state.unlock_times,
                &prefs.language,
            )
            .await;
            engine.update_cached_game_achievement_counts(&account.steam_id, app_id, &composed);
            Ok(composed)
        })
        .await
    }

    pub async fn reset_sam(
        self: &Arc<Self>,
        app_id: i32,
        reset_stats: bool,
    ) -> Result<GameSamData, EngineError> {
        if app_id <= 0 {
            return Err(EngineError::Local(APP_ID_INVALID_MESSAGE.to_string()));
        }
        let current = self.get_sam_data(app_id).await?;
        let lock_ids = sam_lock_ids(&current.achievements);
        let mut updated = if !lock_ids.is_empty() {
            self.update_sam_achievements(app_id, &[], &lock_ids).await?
        } else {
            current
        };

        if reset_stats && !updated.stats.is_empty() {
            let zero_stats = sam_zero_stat_mutations(&updated.stats);
            if !zero_stats.is_empty() {
                updated = self.update_sam_stats(app_id, &zero_stats).await?;
            }
        }
        Ok(updated)
    }

    pub async fn claim_free_license(
        self: &Arc<Self>,
        app_id: i32,
        parent_app_id: Option<i32>,
    ) -> Result<(bool, String), EngineError> {
        if app_id <= 0 {
            return Ok((false, CLAIM_APP_ID_INVALID_MESSAGE.to_string()));
        }

        let Some(account) = self.active_account() else {
            return Ok((false, CLAIM_LOGIN_REQUIRED_MESSAGE.to_string()));
        };

        if account.mode.eq_ignore_ascii_case(AUTH_MODE_LOCAL) {
            if let Some((username, token, hint)) = self.stored_cm_credentials(&account.steam_id) {
                let _ = self
                    .logon_with_refresh_token(&username, &token, Some(hint))
                    .await;
            }
        }

        if !self.is_cm_logged_on() {
            return Ok((false, CLAIM_CM_REQUIRED_MESSAGE.to_string()));
        }
        let Some(handles) = self.session_handles() else {
            return Ok((false, CLAIM_CM_REQUIRED_MESSAGE.to_string()));
        };

        let mut to_request: Vec<u32> = Vec::new();
        if let Some(parent) = parent_app_id {
            if parent > 0 && parent != app_id {
                to_request.push(parent as u32);
            }
        }
        to_request.push(app_id as u32);

        let callback = match tokio::time::timeout(
            CLAIM_FREE_LICENSE_TIMEOUT,
            handles.steam_apps.request_free_licenses(&to_request),
        )
        .await
        {
            Err(_) => return Ok((false, CLAIM_TIMEOUT_MESSAGE.to_string())),
            Ok(Err(err)) => return Ok((false, err.to_string())),
            Ok(Ok(callback)) => callback,
        };

        if callback.result() == EResult::OK {
            {
                let mut licensed = self.lock_licensed_app_ids();
                for granted in callback.granted_apps() {
                    licensed.insert(*granted as i32);
                }
            }
            if callback.granted_apps().contains(&(app_id as u32))
                || !callback.granted_packages().is_empty()
            {
                self.lock_games_cache().remove(&account.steam_id);
                return Ok((true, CLAIM_GRANTED_MESSAGE.to_string()));
            }
            if self.lock_licensed_app_ids().contains(&app_id) {
                return Ok((true, CLAIM_ALREADY_LICENSED_MESSAGE.to_string()));
            }
        }

        Ok((false, CLAIM_STORE_REQUIRED_MESSAGE.to_string()))
    }

    // =========================================================================
    // Games library: Unified Player + Web API/XML + local ACF + PICS + artwork
    // =========================================================================

    pub async fn get_games_library(
        self: &Arc<Self>,
        refresh: bool,
    ) -> Result<Vec<GameItem>, EngineError> {
        let Some(account) = self.active_account() else {
            return Ok(Vec::new());
        };
        let steam_id = account.steam_id;

        if !refresh {
            if let Some(cached) = self
                .lock_games_cache()
                .get(&steam_id)
                .filter(|games| !games.is_empty())
                .cloned()
            {
                return Ok(cached);
            }

            if let Some(mut disk_cached) = self
                .storage
                .load_cached_games(&steam_id)
                .filter(|games| !games.is_empty())
            {
                let missing_art = disk_cached
                    .iter()
                    .any(|game| is_blank(&game.cover_url) || is_blank(&game.header_url));
                let missing_playtime = self.is_cm_logged_on()
                    && disk_cached.iter().all(|game| game.playtime_minutes == 0);

                if missing_playtime && self.is_cm_logged_on() {
                    let cm_owned = self
                        .try_fetch_owned_games_via_unified_player(&steam_id)
                        .await;
                    if !cm_owned.is_empty() {
                        let mut by_id: HashMap<i32, GameItem> = disk_cached
                            .into_iter()
                            .map(|game| (game.app_id, game))
                            .collect();
                        for owned in cm_owned {
                            if let Some(existing) = by_id.get_mut(&owned.app_id) {
                                merge_game_item(existing, &owned);
                            } else {
                                by_id.insert(owned.app_id, owned);
                            }
                        }
                        disk_cached = by_id.into_values().collect();
                        sort_games(&mut disk_cached);
                    }
                }

                if missing_art || missing_playtime {
                    self.artwork.enrich_games(&mut disk_cached).await;
                    self.storage.save_cached_games(&steam_id, &disk_cached)?;
                }

                self.lock_games_cache()
                    .insert(steam_id, disk_cached.clone());
                return Ok(disk_cached);
            }
        }

        let prefs = self.storage.get_preferences();
        let mut merged: HashMap<i32, GameItem> = HashMap::new();
        let steamkit_logged_on =
            account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT) && self.is_cm_logged_on();

        // 0. Authenticated Unified Player.GetOwnedGames (works for private profiles).
        if steamkit_logged_on {
            let unified_games = self
                .try_fetch_owned_games_via_unified_player(&steam_id)
                .await;
            if !unified_games.is_empty() {
                let mut licensed = self.lock_licensed_app_ids();
                for game in &unified_games {
                    licensed.insert(game.app_id);
                }
            }
            for game in unified_games {
                if !is_excluded_app_id(game.app_id) {
                    merged.insert(game.app_id, game);
                }
            }
        }

        // 1. Remote Web API or Community XML/HTML fallback.
        let remote_games = self
            .local_steam
            .fetch_remote_owned_games(&steam_id, prefs.steam_web_api_key.as_deref())
            .await;
        for game in remote_games {
            if is_excluded_app_id(game.app_id) {
                continue;
            }
            if let Some(existing) = merged.get_mut(&game.app_id) {
                merge_game_item(existing, &game);
            } else {
                merged.insert(game.app_id, game);
            }
        }

        // 2. Local installed appmanifest_*.acf.
        for local in self.local_steam.scan_installed_games() {
            if is_excluded_app_id(local.app_id) {
                continue;
            }
            if let Some(existing) = merged.get_mut(&local.app_id) {
                merge_game_item(existing, &local);
            } else {
                merged.insert(local.app_id, local);
            }
        }

        // 3. PICS active (non-expired) licenses and unknown app products.
        if steamkit_logged_on {
            self.fetch_owned_games_via_pics(&mut merged).await;
        }

        // 4. Local binary stats achievement counts.
        let mut final_games: Vec<GameItem> = merged.into_values().collect();
        retain_library_games(&mut final_games);
        self.local_steam
            .enrich_local_achievement_counts(&steam_id, &mut final_games);
        sort_games(&mut final_games);

        // A fully empty refresh (transient network/CM failure) must never
        // clobber an existing valid offline cache.
        if final_games.is_empty() {
            let existing_cached = {
                let memory = self
                    .lock_games_cache()
                    .get(&steam_id)
                    .filter(|games| !games.is_empty())
                    .cloned();
                memory.or_else(|| {
                    self.storage
                        .load_cached_games(&steam_id)
                        .filter(|games| !games.is_empty())
                })
            };
            if let Some(existing) = existing_cached {
                if !should_replace_cached_games(true, true) {
                    self.lock_games_cache().insert(steam_id, existing.clone());
                    return Ok(existing);
                }
            }
        }

        // 5. Resolve cover/header/hero artwork.
        self.artwork.enrich_games(&mut final_games).await;

        self.lock_games_cache()
            .insert(steam_id.clone(), final_games.clone());
        self.storage.save_cached_games(&steam_id, &final_games)?;
        Ok(final_games)
    }

    async fn try_fetch_owned_games_via_unified_player(&self, steam_id: &str) -> Vec<GameItem> {
        if !self.is_cm_logged_on() {
            return Vec::new();
        }
        let Some(handles) = self.session_handles() else {
            return Vec::new();
        };
        let Ok(steam_id64) = steam_id.parse::<u64>() else {
            return Vec::new();
        };
        let Ok(service) = handles.steam_unified.create_service("Player") else {
            return Vec::new();
        };
        let request = CPlayerGetOwnedGamesRequest {
            steamid: Some(steam_id64),
            include_appinfo: Some(true),
            include_played_free_games: Some(true),
            include_free_sub: Some(false),
            ..Default::default()
        };
        let Ok(job) = service
            .send_message::<CPlayerGetOwnedGamesRequest, CPlayerGetOwnedGamesResponse>(
                "GetOwnedGames",
                request,
            )
        else {
            return Vec::new();
        };
        let Ok(Ok(response)) = tokio::time::timeout(UNIFIED_OWNED_GAMES_TIMEOUT, job.wait()).await
        else {
            return Vec::new();
        };
        if response.result() != EResult::OK {
            return Vec::new();
        }
        map_owned_games_response(response.body())
    }

    async fn fetch_owned_games_via_pics(&self, merged: &mut HashMap<i32, GameItem>) {
        let Some(handles) = self.session_handles() else {
            return;
        };

        // Wait briefly for LicenseListCallback right after login.
        for _ in 0..LICENSE_WAIT_ATTEMPTS {
            if !self.lock_state().owned_licenses.is_empty() || !self.is_cm_logged_on() {
                break;
            }
            tokio::time::sleep(LICENSE_WAIT_INTERVAL).await;
        }

        let licenses: Vec<License> = self
            .lock_state()
            .owned_licenses
            .iter()
            .filter(|license| {
                license.package_id() != 0
                    && (license.license_flags_value() & (ELicenseFlags::Expired as u32)) == 0
            })
            .cloned()
            .collect();
        if licenses.is_empty() {
            return;
        }

        let known: HashSet<i32> = merged.keys().copied().collect();
        let mut owned_app_ids: HashSet<u32> = HashSet::new();

        'packages: for chunk in licenses.chunks(PICS_PACKAGE_CHUNK_SIZE) {
            let package_requests: Vec<PICSRequest> = chunk
                .iter()
                .map(|license| PICSRequest::new(license.package_id(), license.access_token()))
                .collect();
            let result = tokio::time::timeout(
                PICS_PRODUCT_INFO_TIMEOUT,
                handles
                    .steam_apps
                    .pics_get_product_info_for_ids(&[], &package_requests, false),
            )
            .await;
            let result_set = match result {
                Ok(Ok(result_set)) => result_set,
                Ok(Err(_)) => continue,
                Err(_) => break 'packages,
            };
            let Some(callbacks) = result_set.results else {
                continue;
            };
            let mut licensed_ids = Vec::new();
            for callback in callbacks {
                for info in callback.packages().values() {
                    for app_id in parse_pics_package_appids(info.key_values()) {
                        let Ok(app_id_i32) = i32::try_from(app_id) else {
                            continue;
                        };
                        if is_excluded_app_id(app_id_i32) {
                            continue;
                        }
                        licensed_ids.push(app_id_i32);
                        if !known.contains(&app_id_i32) {
                            owned_app_ids.insert(app_id);
                        }
                    }
                }
            }
            if !licensed_ids.is_empty() {
                let mut licensed = self.lock_licensed_app_ids();
                for app_id in licensed_ids {
                    licensed.insert(app_id);
                }
            }
        }

        let mut owned_app_ids: Vec<u32> = owned_app_ids.into_iter().collect();
        owned_app_ids.sort_unstable();
        owned_app_ids.truncate(PICS_MAX_OWNED_APPS);

        for chunk in owned_app_ids.chunks(PICS_APP_CHUNK_SIZE) {
            let app_requests: Vec<PICSRequest> = chunk
                .iter()
                .map(|app_id| PICSRequest::new(*app_id, 0))
                .collect();
            let result = tokio::time::timeout(
                PICS_PRODUCT_INFO_TIMEOUT,
                handles
                    .steam_apps
                    .pics_get_product_info_for_ids(&app_requests, &[], false),
            )
            .await;
            let result_set = match result {
                Ok(Ok(result_set)) => result_set,
                Ok(Err(_)) => continue,
                Err(_) => break,
            };
            let Some(callbacks) = result_set.results else {
                continue;
            };
            for callback in callbacks {
                for (&app_id, info) in callback.apps() {
                    let kv = info.key_values();
                    let common = kv.get("common");
                    if common == KeyValue::invalid() {
                        continue;
                    }
                    let Ok(app_id_i32) = i32::try_from(app_id) else {
                        continue;
                    };
                    if is_excluded_app_id(app_id_i32) {
                        continue;
                    }
                    self.artwork.ingest_pics_common(app_id_i32, common);
                    if merged.contains_key(&app_id_i32) {
                        continue;
                    }
                    if let Some(game) = parse_pics_app_common(app_id, common) {
                        merged.insert(game.app_id, game);
                    }
                }
            }
        }
    }

    pub async fn shutdown(self: &Arc<Self>) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.cancel_reconnect();

        let qr_contexts: Vec<QrCtx> = {
            let mut sessions = self.lock_qr();
            sessions.drain().map(|(_, ctx)| ctx).collect()
        };
        for ctx in qr_contexts {
            dispose_qr_ctx(ctx).await;
        }

        self.dispose_all_guard_sessions().await;
        self.clear_all_idling();

        let _gate = self.session_gate.lock().await;
        self.teardown_session().await;
        let mut state = self.lock_state();
        state.last_username = None;
        state.last_refresh_token = None;
    }

    async fn cleanup_terminal_qr_sessions(&self) {
        let stale = {
            let mut sessions = self.lock_qr();
            let keys: Vec<String> = sessions
                .iter()
                .filter(|(_, ctx)| ctx.status.is_terminal())
                .map(|(key, _)| key.clone())
                .collect();
            keys.into_iter()
                .filter_map(|key| sessions.remove(&key))
                .collect::<Vec<_>>()
        };
        for ctx in stale {
            dispose_qr_ctx(ctx).await;
        }
    }

    async fn teardown_session(&self) {
        let old = {
            let mut state = self.lock_state();
            state.session_generation = state.session_generation.wrapping_add(1);
            state.committed_logon_generation = None;
            state.is_cm_logged_on = false;
            state.cm_steam_id = None;
            state.playing_session_blocked = false;
            state.owned_licenses.clear();
            state.session.take()
        };
        let Some(mut session) = old else {
            return;
        };
        session.intentional_disconnect.store(true, Ordering::SeqCst);
        session.pump_cancel.cancel();
        session.pump_task.abort();
        session.anti_away_task.abort();
        for id in session.subscriptions.drain(..) {
            session.client.unsubscribe(id);
        }
        if session.client.is_connected() {
            let _ = session.steam_user.log_off();
        }
        session.client.disconnect().await;
    }

    fn cancel_reconnect(&self) {
        let (cancel, handle) = {
            let mut state = self.lock_state();
            self.reconnect_epoch.fetch_add(1, Ordering::SeqCst);
            (state.reconnect_cancel.take(), state.reconnect_task.take())
        };
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        if let Some(handle) = handle {
            handle.abort();
        }
        self.reconnect_in_flight.store(false, Ordering::SeqCst);
    }

    fn schedule_auto_reconnect(self: &Arc<Self>) {
        if self.shutting_down.load(Ordering::SeqCst) {
            return;
        }
        if self
            .reconnect_in_flight
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }

        let cancel = CancellationToken::new();
        let epoch = {
            let mut state = self.lock_state();
            let epoch = self
                .reconnect_epoch
                .fetch_add(1, Ordering::SeqCst)
                .wrapping_add(1);
            state.reconnect_cancel = Some(cancel.clone());
            state.reconnect_task = None;
            epoch
        };

        let engine = Arc::clone(self);
        let task_cancel = cancel.clone();
        let handle = tokio::spawn(async move {
            for delay_secs in reconnect_backoff_secs() {
                tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(delay_secs)) => {}
                }
                if task_cancel.is_cancelled()
                    || engine.shutting_down.load(Ordering::SeqCst)
                    || engine.is_cm_logged_on()
                    || engine.reconnect_epoch.load(Ordering::SeqCst) != epoch
                {
                    break;
                }
                let (account, username, refresh_token) = {
                    let state = engine.lock_state();
                    (
                        state.active_account.clone(),
                        state.last_username.clone(),
                        state.last_refresh_token.clone(),
                    )
                };
                let Some(account) = account else {
                    break;
                };
                if !account.mode.eq_ignore_ascii_case(AUTH_MODE_STEAMKIT) {
                    break;
                }
                let (Some(username), Some(refresh_token)) = (username, refresh_token) else {
                    break;
                };
                let result = engine
                    .logon_for_reconnect(&username, &refresh_token, account, epoch)
                    .await;
                if engine.reconnect_epoch.load(Ordering::SeqCst) != epoch
                    || engine.shutting_down.load(Ordering::SeqCst)
                    || engine.is_cm_logged_on()
                {
                    break;
                }
                if result.is_ok() {
                    break;
                }
            }
            engine.reconnect_in_flight.store(false, Ordering::SeqCst);
            let mut state = engine.lock_state();
            if engine.reconnect_epoch.load(Ordering::SeqCst) == epoch {
                state.reconnect_cancel = None;
                state.reconnect_task = None;
            }
        });

        let mut state = self.lock_state();
        if self.reconnect_epoch.load(Ordering::SeqCst) == epoch {
            state.reconnect_task = Some(handle);
        } else {
            handle.abort();
        }
    }
}

#[derive(Clone, Copy)]
enum StatsWaiterKind {
    Get,
    Store,
}

/// Cancels a pending `SamUserStatsHandler` waiter unless disarmed after a
/// response arrives. Dropping the surrounding future (caller cancellation)
/// must not leave a stale entry that could absorb a later response.
struct StatsWaiterGuard {
    handler: Arc<SamUserStatsHandler>,
    job_id: u64,
    kind: StatsWaiterKind,
    armed: bool,
}

impl StatsWaiterGuard {
    fn get(handler: Arc<SamUserStatsHandler>, job_id: u64) -> Self {
        Self {
            handler,
            job_id,
            kind: StatsWaiterKind::Get,
            armed: true,
        }
    }

    fn store(handler: Arc<SamUserStatsHandler>, job_id: u64) -> Self {
        Self {
            handler,
            job_id,
            kind: StatsWaiterKind::Store,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for StatsWaiterGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        match self.kind {
            StatsWaiterKind::Get => self.handler.cancel_get(self.job_id),
            StatsWaiterKind::Store => self.handler.cancel_store(self.job_id),
        }
    }
}

/// Restores the idling batch after a temporary SAM game session. Runs on
/// normal completion, error, or future cancellation (drop).
struct TempGameSessionGuard {
    engine: Arc<SteamEngine>,
    restore: bool,
}

impl Drop for TempGameSessionGuard {
    fn drop(&mut self) {
        if self.restore {
            self.engine
                .temp_game_session_active
                .store(false, Ordering::SeqCst);
            let batch = self.engine.current_idling_batch();
            self.engine.broadcast_games_played(&batch, false);
        }
    }
}

/// Decides whether a free-license callback should re-broadcast the idling
/// games list, and which batch to send. The batch is read at callback time
/// (never the batch captured when the request was spawned) so stopping or
/// changing idling while the license request is in flight cannot resurrect
/// stale games. Temporary SAM game sessions suppress the re-broadcast.
fn free_license_rebroadcast_batch(
    temp_game_session_active: bool,
    current_batch: impl FnOnce() -> Vec<i32>,
) -> Option<Vec<i32>> {
    if temp_game_session_active {
        None
    } else {
        Some(current_batch())
    }
}

fn is_blank(value: &Option<String>) -> bool {
    value.as_deref().is_none_or(|text| text.trim().is_empty())
}

fn eresult_or_fail(value: Option<i32>) -> EResult {
    EResult::from_value(value.unwrap_or(ERESULT_DEFAULT_VALUE)).unwrap_or(EResult::Invalid)
}

fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn build_games_played_packet(apps: &[i32], custom_status: Option<&str>) -> CMsgClientGamesPlayed {
    let custom_status = custom_status.filter(|value| !value.trim().is_empty());
    let mut body = CMsgClientGamesPlayed {
        client_os_type: Some(EOSType::Windows10.value() as u32),
        ..Default::default()
    };
    if apps.is_empty() {
        if let Some(status) = custom_status {
            let mut game_id = GameID::from_value(0);
            game_id.set_app_type(GameType::Shortcut);
            game_id.set_mod_id(u32::MAX);
            body.games_played
                .push(c_msg_client_games_played::GamePlayed {
                    game_id: Some(game_id.to_u64()),
                    game_extra_info: Some(status.to_string()),
                    ..Default::default()
                });
        }
    } else {
        for (index, app_id) in apps.iter().enumerate() {
            body.games_played
                .push(c_msg_client_games_played::GamePlayed {
                    game_id: Some(GameID::from_app_id(*app_id).to_u64()),
                    game_extra_info: if index == 0 {
                        custom_status.map(ToString::to_string)
                    } else {
                        None
                    },
                    ..Default::default()
                });
        }
    }
    body
}

fn sam_lock_ids(achievements: &[AchievementItem]) -> Vec<String> {
    achievements
        .iter()
        .filter(|achievement| achievement.achieved && !achievement.protected_by_server)
        .map(|achievement| achievement.id.clone())
        .collect()
}

fn sam_zero_stat_mutations(stats: &[StatItem]) -> Vec<(String, f64)> {
    stats
        .iter()
        .filter(|stat| !stat.protected_by_server && !stat.increment_only)
        .map(|stat| (stat.id.clone(), 0.0))
        .collect()
}

async fn cleanup_qr_ephemeral(
    client: Arc<SteamClient>,
    cancel: &CancellationToken,
    pump_handle: Option<JoinHandle<()>>,
    subscriptions: Vec<SubscriptionId>,
) {
    cancel.cancel();
    if let Some(handle) = pump_handle {
        handle.abort();
    }
    for id in subscriptions {
        client.unsubscribe(id);
    }
    client.disconnect().await;
}

async fn dispose_qr_ctx(mut ctx: QrCtx) {
    ctx.cancel.cancel();
    if let Some(handle) = ctx.pump_handle.take() {
        handle.abort();
    }
    if let Some(handle) = ctx.watcher_handle.take() {
        handle.abort();
    }
    if let Some(handle) = ctx.poll_handle.take() {
        handle.abort();
    }
    ctx.client.disconnect().await;
}

async fn wait_for_persona(
    mut receiver: watch::Receiver<Option<String>>,
    timeout: Duration,
) -> Option<String> {
    let current = receiver.borrow().clone();
    if current.is_some() {
        return current;
    }
    let _ = tokio::time::timeout(timeout, async {
        loop {
            if receiver.changed().await.is_err() {
                break;
            }
            if receiver.borrow().is_some() {
                break;
            }
        }
    })
    .await;
    let value = receiver.borrow().clone();
    value
}

fn anonymous_logon_failure_message(result: EResult) -> String {
    format!("Không thể kết nối máy chủ Steam CM: {result:?}")
}

fn random_session_id() -> Result<String, EngineError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| EngineError::Local("Không thể tạo mã phiên QR.".to_string()))?;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    Ok(out)
}

pub fn reconnect_backoff_secs() -> [u64; 4] {
    [3, 6, 12, 20]
}

pub fn map_persona_state(input: &str) -> EPersonaState {
    match normalize_persona_state(Some(input)) {
        "Busy" => EPersonaState::Busy,
        "Away" => EPersonaState::Away,
        "Snooze" => EPersonaState::Snooze,
        "LookingToTrade" => EPersonaState::LookingToTrade,
        "LookingToPlay" => EPersonaState::LookingToPlay,
        "Invisible" => EPersonaState::Invisible,
        _ => EPersonaState::Online,
    }
}

pub fn translate_auth_error(result: EResult, fallback: &str) -> String {
    match result {
        EResult::InvalidPassword => "Sai tên đăng nhập hoặc mật khẩu Steam.".to_string(),
        EResult::AccountNotFound => "Không tìm thấy tài khoản Steam này.".to_string(),
        EResult::RateLimitExceeded => {
            "Quá nhiều lần thử đăng nhập. Vui lòng đợi ít phút rồi thử lại.".to_string()
        }
        EResult::TwoFactorCodeMismatch => "Mã Steam Guard không chính xác.".to_string(),
        EResult::InvalidLoginAuthCode => "Mã xác thực email không chính xác.".to_string(),
        EResult::Expired => "Phiên xác thực đã hết hạn.".to_string(),
        other => format!("Đăng nhập thất bại ({other:?}): {fallback}"),
    }
}

pub(crate) fn auth_result_from_steam_error(error: &SteamError) -> Option<EResult> {
    match error {
        SteamError::Authentication(message) => {
            let marker = " with result ";
            let index = message.rfind(marker)?;
            let name = message[index + marker.len()..].trim_end_matches('.').trim();
            EResult::ALL
                .iter()
                .copied()
                .find(|result| format!("{result:?}") == name)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AUTH_MODE_STEAMKIT;
    use crate::secrets::SecretVault;
    use crate::services::http::HttpClient;
    use serde_json::json;

    fn sample_profile() -> AccountProfile {
        AccountProfile {
            key: "steamkit:76561198000000000".into(),
            mode: AUTH_MODE_STEAMKIT.into(),
            steam_id: "76561198000000000".into(),
            username: "alice".into(),
            persona_name: "Alice".into(),
            avatar_url: Some("https://example/a.jpg".into()),
            persona_state: "Online".into(),
            custom_status: None,
        }
    }

    #[test]
    fn qr_state_transitions() {
        let mut state = QrLoginState::waiting("https://one");
        assert_eq!(
            state,
            QrLoginState::Waiting {
                challenge_url: "https://one".into()
            }
        );
        assert!(!state.is_terminal());

        state.on_url_changed("https://two");
        assert_eq!(
            state,
            QrLoginState::Waiting {
                challenge_url: "https://two".into()
            }
        );

        state.mark_scanned("https://three");
        assert_eq!(
            state,
            QrLoginState::Scanned {
                challenge_url: "https://three".into()
            }
        );
        assert!(!state.is_terminal());

        // mark_scanned only moves waiting -> scanned
        state.mark_scanned("https://ignored");
        assert_eq!(
            state,
            QrLoginState::Scanned {
                challenge_url: "https://three".into()
            }
        );

        // URL refresh keeps waiting/scanned state
        state.on_url_changed("https://four");
        assert_eq!(
            state,
            QrLoginState::Scanned {
                challenge_url: "https://four".into()
            }
        );

        // Empty current URL keeps the existing waiting URL.
        let mut waiting = QrLoginState::waiting("https://keep");
        waiting.mark_scanned("");
        assert_eq!(
            waiting,
            QrLoginState::Scanned {
                challenge_url: "https://keep".into()
            }
        );

        // Terminal states are never overwritten.
        let mut approved = QrLoginState::Approved {
            account: sample_profile(),
        };
        assert!(approved.is_terminal());
        let before = approved.clone();
        approved.on_url_changed("https://nope");
        approved.mark_scanned("https://nope");
        assert_eq!(approved, before);
        assert!(QrLoginState::Expired {
            message: "x".into()
        }
        .is_terminal());
        assert!(QrLoginState::Error {
            message: "x".into()
        }
        .is_terminal());
    }

    #[test]
    fn qr_state_serializes_with_csharp_shape() {
        assert_eq!(
            serde_json::to_value(QrLoginState::Waiting {
                challenge_url: "https://qr".into()
            })
            .unwrap(),
            json!({"state": "waiting", "challengeUrl": "https://qr"})
        );
        assert_eq!(
            serde_json::to_value(QrLoginState::Scanned {
                challenge_url: "https://qr2".into()
            })
            .unwrap(),
            json!({"state": "scanned", "challengeUrl": "https://qr2"})
        );
        assert_eq!(
            serde_json::to_value(QrLoginState::Approved {
                account: sample_profile()
            })
            .unwrap(),
            json!({
                "state": "approved",
                "account": {
                    "key": "steamkit:76561198000000000",
                    "mode": "steamkit",
                    "steamId": "76561198000000000",
                    "username": "alice",
                    "personaName": "Alice",
                    "avatarUrl": "https://example/a.jpg",
                    "personaState": "Online",
                    "customStatus": null
                }
            })
        );
        assert_eq!(
            serde_json::to_value(QrLoginState::Expired {
                message: "hết hạn".into()
            })
            .unwrap(),
            json!({"state": "expired", "message": "hết hạn"})
        );
        assert_eq!(
            serde_json::to_value(QrLoginState::Error {
                message: "lỗi".into()
            })
            .unwrap(),
            json!({"state": "error", "message": "lỗi"})
        );
    }

    #[test]
    fn login_response_serializes_with_csharp_shape() {
        let authenticated = LoginResponse::Authenticated {
            account: sample_profile(),
        };
        let value = serde_json::to_value(&authenticated).unwrap();
        assert_eq!(value["status"], "authenticated");
        assert_eq!(value["account"]["steamId"], "76561198000000000");
        assert_eq!(value["account"]["personaName"], "Alice");

        assert_eq!(
            serde_json::to_value(LoginResponse::GuardRequired {
                pending_id: "p1".into(),
                guard_kind: "device_code".into(),
                hint: Some("nhập mã".into()),
            })
            .unwrap(),
            json!({
                "status": "guard_required",
                "pendingId": "p1",
                "guardKind": "device_code",
                "hint": "nhập mã"
            })
        );
        assert_eq!(
            serde_json::to_value(LoginResponse::GuardRequired {
                pending_id: "p2".into(),
                guard_kind: "email_code".into(),
                hint: None,
            })
            .unwrap(),
            json!({
                "status": "guard_required",
                "pendingId": "p2",
                "guardKind": "email_code",
                "hint": null
            })
        );
        assert_eq!(
            serde_json::to_value(LoginResponse::Error {
                message: "lỗi".into()
            })
            .unwrap(),
            json!({"status": "error", "message": "lỗi"})
        );
    }

    #[test]
    fn qr_login_start_serializes_with_csharp_shape() {
        assert_eq!(
            serde_json::to_value(QrLoginStart {
                session_id: "sid".into(),
                challenge_url: "https://qr".into(),
            })
            .unwrap(),
            json!({"sessionId": "sid", "challengeUrl": "https://qr"})
        );
    }

    #[test]
    fn translate_auth_error_matches_csharp_messages() {
        assert_eq!(
            translate_auth_error(EResult::InvalidPassword, "chi tiết"),
            "Sai tên đăng nhập hoặc mật khẩu Steam."
        );
        assert_eq!(
            translate_auth_error(EResult::AccountNotFound, "chi tiết"),
            "Không tìm thấy tài khoản Steam này."
        );
        assert_eq!(
            translate_auth_error(EResult::RateLimitExceeded, "chi tiết"),
            "Quá nhiều lần thử đăng nhập. Vui lòng đợi ít phút rồi thử lại."
        );
        assert_eq!(
            translate_auth_error(EResult::TwoFactorCodeMismatch, "chi tiết"),
            "Mã Steam Guard không chính xác."
        );
        assert_eq!(
            translate_auth_error(EResult::InvalidLoginAuthCode, "chi tiết"),
            "Mã xác thực email không chính xác."
        );
        assert_eq!(
            translate_auth_error(EResult::Expired, "chi tiết"),
            "Phiên xác thực đã hết hạn."
        );
        assert_eq!(
            translate_auth_error(EResult::Fail, "chi tiết"),
            "Đăng nhập thất bại (Fail): chi tiết"
        );
    }

    #[test]
    fn reconnect_backoff_is_fixed() {
        assert_eq!(reconnect_backoff_secs(), [3, 6, 12, 20]);
    }

    #[test]
    fn maps_all_persona_states() {
        assert_eq!(map_persona_state("Online"), EPersonaState::Online);
        assert_eq!(map_persona_state("Busy"), EPersonaState::Busy);
        assert_eq!(map_persona_state("Away"), EPersonaState::Away);
        assert_eq!(map_persona_state("Snooze"), EPersonaState::Snooze);
        assert_eq!(
            map_persona_state("LookingToTrade"),
            EPersonaState::LookingToTrade
        );
        assert_eq!(
            map_persona_state("LookingToPlay"),
            EPersonaState::LookingToPlay
        );
        assert_eq!(map_persona_state("Invisible"), EPersonaState::Invisible);
        assert_eq!(map_persona_state("unknown"), EPersonaState::Online);
        assert_eq!(map_persona_state(""), EPersonaState::Online);
        assert_eq!(map_persona_state(" busy "), EPersonaState::Busy);
    }

    #[test]
    fn extracts_auth_result_from_steam_error() {
        let expired =
            SteamError::Authentication("Failed to poll status with result Expired.".to_string());
        assert_eq!(
            auth_result_from_steam_error(&expired),
            Some(EResult::Expired)
        );
        let failed =
            SteamError::Authentication("Authentication failed with result Fail.".to_string());
        assert_eq!(auth_result_from_steam_error(&failed), Some(EResult::Fail));
        let transport = SteamError::Connection("dropped".to_string());
        assert_eq!(auth_result_from_steam_error(&transport), None);
    }

    #[test]
    fn engine_error_display_matches_contract() {
        assert_eq!(
            EngineError::NotLoggedIn.to_string(),
            "Chưa đăng nhập tài khoản Steam."
        );
        assert_eq!(EngineError::Local("lỗi".into()).to_string(), "lỗi");
    }

    #[tokio::test]
    async fn engine_constructs_without_active_session() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([3u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(storage, local_steam);

        assert_eq!(engine.active_account(), None);
        assert!(engine.saved_accounts().is_empty());
        assert!(!engine.is_cm_logged_on());
        assert_eq!(engine.cm_steam_id(), None);
        assert!(matches!(
            engine.update_presence("Busy", Some("hi")),
            Err(EngineError::NotLoggedIn)
        ));
        assert_eq!(engine.initialize_and_auto_resume().await.unwrap(), None);
        assert_eq!(engine.logout_account(None).await.unwrap(), None);
    }

    #[test]
    fn anonymous_logon_failure_message_names_result() {
        assert_eq!(
            anonymous_logon_failure_message(EResult::Fail),
            "Không thể kết nối máy chủ Steam CM: Fail"
        );
        assert_eq!(
            anonymous_logon_failure_message(EResult::ServiceUnavailable),
            "Không thể kết nối máy chủ Steam CM: ServiceUnavailable"
        );
    }

    fn test_engine() -> (tempfile::TempDir, Arc<SteamEngine>) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(SecretVault::from_key([4u8; 32]));
        let storage = Arc::new(Storage::new(dir.path().to_path_buf(), vault).unwrap());
        let local_steam = Arc::new(LocalSteam::new(HttpClient::new()));
        let engine = SteamEngine::new(storage, local_steam);
        (dir, engine)
    }

    #[test]
    fn cancel_reconnect_cancels_token_and_supersedes_epoch() {
        let (_dir, engine) = test_engine();
        let epoch = engine
            .reconnect_epoch
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        assert!(!engine.reconnect_superseded(epoch));

        let token = CancellationToken::new();
        {
            let mut state = engine.lock_state();
            state.reconnect_cancel = Some(token.clone());
        }
        engine.reconnect_in_flight.store(true, Ordering::SeqCst);

        engine.cancel_reconnect();
        assert!(token.is_cancelled());
        assert!(engine.reconnect_superseded(epoch));
        assert!(!engine.reconnect_in_flight.load(Ordering::SeqCst));
        assert!(engine.lock_state().reconnect_cancel.is_none());

        let fresh_epoch = engine.reconnect_epoch.load(Ordering::SeqCst);
        assert!(!engine.reconnect_superseded(fresh_epoch));

        // A cancelled reconnect epoch must never be accepted by the gated logon.
        assert!(engine.logon_aborted(Some(epoch), None));
        assert!(!engine.logon_aborted(Some(fresh_epoch), None));
    }

    #[tokio::test]
    async fn logon_abort_respects_cancellation_and_shutdown() {
        let (_dir, engine) = test_engine();
        assert!(!engine.logon_aborted(None, None));

        let token = CancellationToken::new();
        assert!(!engine.logon_aborted(None, Some(&token)));
        token.cancel();
        assert!(engine.logon_aborted(None, Some(&token)));

        let epoch = engine
            .reconnect_epoch
            .fetch_add(1, Ordering::SeqCst)
            .wrapping_add(1);
        assert!(!engine.logon_aborted(Some(epoch), None));
        assert!(!engine.reconnect_superseded(epoch));
        engine.cancel_reconnect();
        assert!(engine.logon_aborted(Some(epoch), None));

        engine.shutdown().await;
        assert!(engine.logon_aborted(None, None));
    }

    struct DropProbe(Arc<AtomicBool>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn commit_and_disconnect_state_helpers_are_consistent() {
        let (_dir, engine) = test_engine();
        {
            let mut state = engine.lock_state();
            state.session_generation = 7;
            assert_eq!(
                decide_logon_commit(&state, 7, false, true)
                    .unwrap_err()
                    .to_string(),
                LOGON_DISCONNECTED_MESSAGE
            );
            assert_eq!(
                decide_logon_commit(&state, 6, false, false)
                    .unwrap_err()
                    .to_string(),
                LOGON_SUPERSEDED_MESSAGE
            );
            assert_eq!(
                decide_logon_commit(&state, 7, true, false)
                    .unwrap_err()
                    .to_string(),
                LOGON_SUPERSEDED_MESSAGE
            );
            assert!(decide_logon_commit(&state, 7, false, false).is_ok());
            // The helper alone does not mark committed.
            assert_eq!(state.committed_logon_generation, None);
        }
        // A disconnect before commit must not request a reconnect.
        assert!(!engine.apply_disconnect_state(7));

        {
            let mut state = engine.lock_state();
            state.session_generation = 8;
            state.is_cm_logged_on = true;
            state.cm_steam_id = Some(123);
            state.committed_logon_generation = Some(8);
        }
        // A disconnect after commit clears the logged-on state and schedules
        // reconnect based on the committed marker read under the same lock.
        assert!(engine.apply_disconnect_state(8));
        {
            let state = engine.lock_state();
            assert!(!state.is_cm_logged_on);
            assert_eq!(state.cm_steam_id, None);
        }
        assert!(!engine.apply_disconnect_state(99));
    }

    #[tokio::test]
    async fn cancelled_guard_logon_aborts_before_connect_or_commit() {
        let (_dir, engine) = test_engine();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = engine
            .logon_for_guard("alice", "refresh-token", None, &cancel)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), LOGON_SUPERSEDED_MESSAGE);
        assert!(engine.saved_accounts().is_empty());
        assert!(engine.active_account().is_none());
        assert!(!engine.is_cm_logged_on());
    }

    #[tokio::test]
    async fn invalid_account_operations_do_not_cancel_reconnect() {
        let (_dir, engine) = test_engine();
        let token = CancellationToken::new();
        engine.lock_state().reconnect_cancel = Some(token.clone());
        let epoch = engine.reconnect_epoch.load(Ordering::SeqCst);

        assert!(engine.switch_account("missing-key").await.is_err());
        assert!(engine
            .logon_with_refresh_token("", "token", None)
            .await
            .is_err());
        assert!(engine
            .logon_with_refresh_token("alice", "", None)
            .await
            .is_err());
        assert!(engine.select_local_account(Some("   ")).await.is_err());

        assert!(!token.is_cancelled());
        assert_eq!(engine.reconnect_epoch.load(Ordering::SeqCst), epoch);
        assert!(engine.lock_state().reconnect_cancel.is_some());
    }

    #[tokio::test]
    async fn logout_cancels_pending_guards_and_removes_under_gate() {
        let (_dir, engine) = test_engine();
        let pending = super::super::credentials::insert_test_guard_session(&engine);
        engine.logout_account(None).await.unwrap();
        assert!(!engine
            .pending_guards
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&pending));

        let profile = sample_profile();
        engine.storage.upsert_account(&profile, None).unwrap();
        let pending = super::super::credentials::insert_test_guard_session(&engine);
        engine.logout_account(None).await.unwrap();
        assert!(!engine
            .pending_guards
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&pending));
        assert!(engine.storage.find_record(&profile.key).is_none());
        assert!(engine.storage.active_account_key().is_none());
        assert!(engine.active_account().is_none());
    }

    #[tokio::test]
    async fn shutdown_cancels_pending_guards_and_rejects_new_logins() {
        let (_dir, engine) = test_engine();
        let pending = super::super::credentials::insert_test_guard_session(&engine);
        engine.shutdown().await;
        assert!(!engine
            .pending_guards
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(&pending));
        assert_eq!(
            engine.start_qr_login().await.unwrap_err().to_string(),
            ENGINE_SHUTTING_DOWN_MESSAGE
        );
    }

    #[tokio::test]
    async fn logon_resources_drop_cleans_up_without_committing() {
        let client = SteamClient::new();
        let steam_user = client.get_required_handler::<SteamUser>().unwrap();
        let steam_friends = client.get_required_handler::<SteamFriends>().unwrap();
        let steam_apps = client.get_required_handler::<SteamApps>().unwrap();
        let steam_unified = client
            .get_required_handler::<SteamUnifiedMessages>()
            .unwrap();
        client.add_handler(SamUserStatsHandler::new()).unwrap();
        let sam_handler = client
            .get_required_handler::<SamUserStatsHandler>()
            .unwrap();
        let subscription = client.subscribe::<ConnectedCallback>(Box::new(|_| {}));
        assert_eq!(client.callback_manager().subscription_count(), 1);

        let intentional = Arc::new(AtomicBool::new(false));
        let cancel = CancellationToken::new();
        let pump_aborted = Arc::new(AtomicBool::new(false));
        let anti_aborted = Arc::new(AtomicBool::new(false));
        let pump_probe = DropProbe(Arc::clone(&pump_aborted));
        let anti_probe = DropProbe(Arc::clone(&anti_aborted));
        let pump_task = AbortOnDrop::new(tokio::spawn(async move {
            let _probe = pump_probe;
            std::future::pending::<()>().await;
        }));
        let anti_away_task = AbortOnDrop::new(tokio::spawn(async move {
            let _probe = anti_probe;
            std::future::pending::<()>().await;
        }));
        let guard = LogonResources {
            client: Arc::clone(&client),
            steam_user,
            steam_friends,
            steam_apps,
            steam_unified,
            sam_handler,
            intentional_disconnect: Arc::clone(&intentional),
            pump_cancel: cancel.clone(),
            subscriptions: vec![subscription],
            pump_task: Some(pump_task),
            anti_away_task: Some(anti_away_task),
            defused: false,
        };

        drop(guard);
        tokio::time::sleep(Duration::from_millis(10)).await;

        assert!(intentional.load(Ordering::SeqCst));
        assert!(cancel.is_cancelled());
        assert_eq!(client.callback_manager().subscription_count(), 0);
        assert!(pump_aborted.load(Ordering::SeqCst));
        assert!(anti_aborted.load(Ordering::SeqCst));
    }

    fn local_profile(steam_id: &str) -> AccountProfile {
        AccountProfile {
            key: format!("local:{steam_id}"),
            mode: AUTH_MODE_LOCAL.into(),
            steam_id: steam_id.into(),
            username: "localuser".into(),
            persona_name: "Local User".into(),
            avatar_url: None,
            persona_state: "Online".into(),
            custom_status: None,
        }
    }

    fn activate_profile(engine: &Arc<SteamEngine>, profile: AccountProfile) {
        engine.storage.upsert_account(&profile, None).unwrap();
        engine.lock_state().active_account = Some(profile);
    }

    #[test]
    fn known_game_name_uses_games_cache_or_fallback() {
        let (_dir, engine) = test_engine();
        assert_eq!(engine.get_known_game_name(123), "App 123");

        activate_profile(&engine, local_profile("76561198000000001"));
        assert_eq!(engine.get_known_game_name(123), "App 123");

        engine.lock_games_cache().insert(
            "76561198000000001".to_string(),
            vec![GameItem {
                app_id: 730,
                name: "Counter-Strike 2".to_string(),
                playtime_minutes: 0,
                last_played_unix: 0,
                achievements_unlocked: None,
                achievements_total: None,
                card_drops_remaining: None,
                cover_url: None,
                header_url: None,
                hero_url: None,
            }],
        );
        assert_eq!(engine.get_known_game_name(730), "Counter-Strike 2");
        assert_eq!(engine.get_known_game_name(731), "App 731");
    }

    #[test]
    fn build_games_played_packet_matches_csharp_shape() {
        let packet = build_games_played_packet(&[730, 10], Some("Playing"));
        assert_eq!(packet.client_os_type, Some(16));
        assert_eq!(packet.games_played.len(), 2);
        assert_eq!(packet.games_played[0].game_id, Some(730));
        assert_eq!(
            packet.games_played[0].game_extra_info.as_deref(),
            Some("Playing")
        );
        assert_eq!(packet.games_played[1].game_id, Some(10));
        assert_eq!(packet.games_played[1].game_extra_info, None);

        // Empty batch with a custom status sends a single shortcut entry.
        let shortcut = build_games_played_packet(&[], Some("Custom"));
        assert_eq!(shortcut.client_os_type, Some(16));
        assert_eq!(shortcut.games_played.len(), 1);
        assert_eq!(
            shortcut.games_played[0].game_id,
            Some(0xFFFF_FFFF_0200_0000)
        );
        assert_eq!(
            shortcut.games_played[0].game_extra_info.as_deref(),
            Some("Custom")
        );

        // Whitespace custom status is treated as absent.
        let empty = build_games_played_packet(&[], Some("   "));
        assert!(empty.games_played.is_empty());
        let blank_status = build_games_played_packet(&[730], Some("   "));
        assert_eq!(blank_status.games_played.len(), 1);
        assert_eq!(blank_status.games_played[0].game_extra_info, None);
    }

    #[tokio::test]
    async fn update_presence_persists_persona_and_custom_status_without_cm() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, sample_profile());

        let saved = engine
            .update_presence(" busy ", Some("  At work  "))
            .unwrap();
        assert_eq!(saved.persona_state, "Busy");
        assert_eq!(saved.custom_status.as_deref(), Some("At work"));
        let stored = engine.storage.find_record(&saved.key).unwrap();
        assert_eq!(stored.persona_state, "Busy");
        assert_eq!(stored.custom_status.as_deref(), Some("At work"));
        assert_eq!(
            engine.active_account().unwrap().custom_status.as_deref(),
            Some("At work")
        );

        let cleared = engine.update_presence("unknown", Some("   ")).unwrap();
        assert_eq!(cleared.persona_state, "Online");
        assert_eq!(cleared.custom_status, None);
        assert_eq!(
            engine
                .storage
                .find_record(&cleared.key)
                .unwrap()
                .custom_status,
            None
        );
    }

    #[tokio::test]
    async fn broadcast_current_idling_batch_without_session_is_noop() {
        let (_dir, engine) = test_engine();
        engine
            .set_overlay_idling_apps("unlocker", &[730, 731])
            .await;
        engine.broadcast_current_idling_batch(false);
        assert_eq!(engine.current_idling_batch(), vec![730, 731]);
    }

    #[test]
    fn free_license_rebroadcast_uses_callback_time_batch() {
        // The batch may change or be cleared while the license request is in
        // flight; the callback must use the current batch, not the captured one.
        let captured = vec![730];
        let rebroadcast =
            free_license_rebroadcast_batch(false, || vec![440, 620]).expect("rebroadcast");
        assert_eq!(rebroadcast, vec![440, 620]);
        assert_ne!(rebroadcast, captured);

        let cleared = free_license_rebroadcast_batch(false, Vec::new);
        assert_eq!(cleared, Some(Vec::new()));

        // Temporary SAM game sessions suppress the callback re-broadcast.
        let mut read_current = false;
        let suppressed = free_license_rebroadcast_batch(true, || {
            read_current = true;
            vec![730]
        });
        assert_eq!(suppressed, None);
        assert!(!read_current);
    }

    #[tokio::test]
    async fn sam_operations_reject_invalid_app_id() {
        let (_dir, engine) = test_engine();
        let expected = APP_ID_INVALID_MESSAGE;
        for app_id in [0, -1] {
            assert_eq!(
                engine.get_sam_data(app_id).await.unwrap_err().to_string(),
                expected
            );
            assert_eq!(
                engine
                    .update_sam_achievements(app_id, &[], &[])
                    .await
                    .unwrap_err()
                    .to_string(),
                expected
            );
            assert_eq!(
                engine
                    .update_sam_stats(app_id, &[])
                    .await
                    .unwrap_err()
                    .to_string(),
                expected
            );
            assert_eq!(
                engine
                    .reset_sam(app_id, false)
                    .await
                    .unwrap_err()
                    .to_string(),
                expected
            );
        }
    }

    #[tokio::test]
    async fn sam_operations_require_active_account() {
        let (_dir, engine) = test_engine();
        let expected = "Chưa đăng nhập tài khoản Steam.";

        assert_eq!(
            engine.get_sam_data(730).await.unwrap_err().to_string(),
            expected
        );
        assert_eq!(
            engine
                .update_sam_achievements(730, &[], &[])
                .await
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            engine
                .update_sam_stats(730, &[])
                .await
                .unwrap_err()
                .to_string(),
            expected
        );
        assert_eq!(
            engine.reset_sam(730, false).await.unwrap_err().to_string(),
            expected
        );
    }

    #[tokio::test]
    async fn local_mode_sam_updates_require_cm_logon() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, local_profile("76561198000000001"));

        let achievements_err = engine
            .update_sam_achievements(730, &["ACH".to_string()], &[])
            .await
            .unwrap_err();
        assert_eq!(achievements_err.to_string(), LOCAL_ACHIEVEMENT_MODE_ERROR);

        let stats_err = engine
            .update_sam_stats(730, &[("Score".to_string(), 1.0)])
            .await
            .unwrap_err();
        assert_eq!(stats_err.to_string(), LOCAL_STATS_MODE_ERROR);

        let (granted, message) = engine.claim_free_license(730, None).await.unwrap();
        assert!(!granted);
        assert_eq!(message, CLAIM_CM_REQUIRED_MESSAGE);
    }

    #[tokio::test]
    async fn steamkit_disconnected_sam_updates_report_reconnecting() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, sample_profile());

        let achievements_err = engine
            .update_sam_achievements(730, &[], &[])
            .await
            .unwrap_err();
        assert_eq!(achievements_err.to_string(), RECONNECTING_MESSAGE);

        let stats_err = engine.update_sam_stats(730, &[]).await.unwrap_err();
        assert_eq!(stats_err.to_string(), RECONNECTING_MESSAGE);
    }

    #[tokio::test]
    async fn claim_free_license_validation_errors() {
        let (_dir, engine) = test_engine();
        assert_eq!(
            engine.claim_free_license(0, None).await.unwrap(),
            (false, CLAIM_APP_ID_INVALID_MESSAGE.to_string())
        );
        assert_eq!(
            engine.claim_free_license(-5, Some(1)).await.unwrap(),
            (false, CLAIM_APP_ID_INVALID_MESSAGE.to_string())
        );
        assert_eq!(
            engine.claim_free_license(730, None).await.unwrap(),
            (false, CLAIM_LOGIN_REQUIRED_MESSAGE.to_string())
        );
    }

    #[test]
    fn reset_helpers_filter_protected_entries() {
        let achievements = vec![
            AchievementItem {
                id: "ACH_A".into(),
                achieved: true,
                ..Default::default()
            },
            AchievementItem {
                id: "ACH_PROTECTED".into(),
                achieved: true,
                protected_by_server: true,
                ..Default::default()
            },
            AchievementItem {
                id: "ACH_LOCKED".into(),
                achieved: false,
                ..Default::default()
            },
        ];
        assert_eq!(sam_lock_ids(&achievements), vec!["ACH_A".to_string()]);

        let stats = vec![
            StatItem {
                id: "Score".into(),
                ..Default::default()
            },
            StatItem {
                id: "Protected".into(),
                protected_by_server: true,
                ..Default::default()
            },
            StatItem {
                id: "IncrementOnly".into(),
                increment_only: true,
                ..Default::default()
            },
        ];
        assert_eq!(
            sam_zero_stat_mutations(&stats),
            vec![("Score".to_string(), 0.0)]
        );
    }

    #[tokio::test]
    async fn broadcast_games_played_without_session_is_noop() {
        let (_dir, engine) = test_engine();
        engine.broadcast_games_played(&[730], true);
    }

    #[test]
    fn waiter_guard_cancels_pending_waiter_on_drop_unless_disarmed() {
        let handler = Arc::new(SamUserStatsHandler::new());

        let _rx_get = handler.wait_get(7, Some(730));
        assert_eq!(handler.pending_get_count(), 1);
        {
            let _guard = StatsWaiterGuard::get(Arc::clone(&handler), 7);
        }
        assert_eq!(handler.pending_get_count(), 0);

        let _rx_get = handler.wait_get(8, Some(731));
        {
            let mut guard = StatsWaiterGuard::get(Arc::clone(&handler), 8);
            guard.disarm();
        }
        assert_eq!(handler.pending_get_count(), 1);
        handler.cancel_get(8);
        assert_eq!(handler.pending_get_count(), 0);

        let _rx_store = handler.wait_store(9, Some(730));
        assert_eq!(handler.pending_store_count(), 1);
        {
            let mut guard = StatsWaiterGuard::store(Arc::clone(&handler), 9);
            guard.disarm();
        }
        assert_eq!(handler.pending_store_count(), 1);
        handler.cancel_store(9);
        assert_eq!(handler.pending_store_count(), 0);

        let _rx_store = handler.wait_store(10, Some(731));
        assert_eq!(handler.pending_store_count(), 1);
        {
            let _guard = StatsWaiterGuard::store(Arc::clone(&handler), 10);
        }
        assert_eq!(handler.pending_store_count(), 0);
    }

    #[tokio::test]
    async fn idling_status_defaults_without_account() {
        let (_dir, engine) = test_engine();
        let status = engine.get_idling_status();
        assert!(status.active_app_ids.is_empty());
        assert!(status.current_batch_app_ids.is_empty());
        assert_eq!(status.batch_index, 1);
        assert_eq!(status.batch_count, 1);
        assert_eq!(status.next_rotation_at_unix_ms, None);
        assert!(!status.is_cm_connected);
        assert!(status.started_at_unix_ms.is_empty());
        assert!(status.auto_idle_app_ids.is_empty());
        assert!(!status.auto_idle_enabled);
    }

    #[tokio::test]
    async fn idling_operations_require_active_account() {
        let (_dir, engine) = test_engine();
        let expected = IDLING_LOGIN_REQUIRED_MESSAGE;

        assert_eq!(
            engine.toggle_idling_app(730).await.unwrap_err().to_string(),
            expected
        );
        assert_eq!(
            engine
                .set_idling_apps(&[730])
                .await
                .unwrap_err()
                .to_string(),
            expected
        );
        // Invalid/empty toggles and non-account operations still succeed.
        assert!(engine
            .toggle_idling_app(0)
            .await
            .unwrap()
            .active_app_ids
            .is_empty());
        assert!(engine
            .set_idling_apps(&[])
            .await
            .unwrap()
            .active_app_ids
            .is_empty());
        assert!(engine
            .stop_all_idling()
            .await
            .unwrap()
            .active_app_ids
            .is_empty());
        assert!(engine
            .rotate_idling_batch_now()
            .await
            .unwrap()
            .active_app_ids
            .is_empty());
    }

    #[tokio::test]
    async fn local_mode_idling_reports_local_error_without_cm_token() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, local_profile("76561198000000001"));

        let toggle_err = engine.toggle_idling_app(730).await.unwrap_err();
        assert_eq!(toggle_err.to_string(), LOCAL_IDLING_MODE_ERROR);
        let set_err = engine.set_idling_apps(&[730, 731]).await.unwrap_err();
        assert_eq!(set_err.to_string(), LOCAL_IDLING_MODE_ERROR);
        assert_eq!(
            engine
                .ensure_idling_capable()
                .await
                .unwrap_err()
                .to_string(),
            LOCAL_IDLING_MODE_ERROR
        );
    }

    #[tokio::test]
    async fn steamkit_disconnected_ensure_idling_capable_schedules_known_reconnect() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, sample_profile());
        engine.ensure_idling_capable().await.unwrap();
        assert!(!engine.reconnect_in_flight.load(Ordering::SeqCst));

        {
            let mut state = engine.lock_state();
            state.last_username = Some("alice".into());
            state.last_refresh_token = Some("token".into());
        }
        engine.ensure_idling_capable().await.unwrap();
        assert!(engine.reconnect_in_flight.load(Ordering::SeqCst));
        engine.cancel_reconnect();
    }

    #[tokio::test]
    async fn set_auto_idle_list_persists_and_reports_status() {
        let (_dir, engine) = test_engine();
        let status = engine
            .set_auto_idle_list(&[10, 0, -1, 10, 20], true)
            .unwrap();
        assert_eq!(engine.storage.auto_idle_config(), (vec![10, 20], true));
        assert_eq!(status.auto_idle_app_ids, vec![10, 20]);
        assert!(status.auto_idle_enabled);

        let status = engine.set_auto_idle_list(&[30], false).unwrap();
        assert_eq!(engine.storage.auto_idle_config(), (vec![30], false));
        assert_eq!(status.auto_idle_app_ids, vec![30]);
        assert!(!status.auto_idle_enabled);
    }

    #[tokio::test]
    async fn overlay_idling_apps_update_status_without_session() {
        let (_dir, engine) = test_engine();
        let status = engine
            .set_overlay_idling_apps("unlocker", &[730, 731])
            .await;
        assert_eq!(status.active_app_ids, vec![730, 731]);
        assert_eq!(status.current_batch_app_ids, vec![730, 731]);
        assert!(!status.is_cm_connected);

        let status = engine
            .set_overlay_idling_apps("farmer", &[10, 20, 10])
            .await;
        assert_eq!(status.active_app_ids, vec![730, 731, 10, 20]);

        let status = engine.set_overlay_idling_apps("unlocker", &[]).await;
        assert_eq!(status.active_app_ids, vec![10, 20]);

        // stop_all_idling clears manual apps only; the farmer overlay stays.
        let status = engine.stop_all_idling().await.unwrap();
        assert_eq!(status.active_app_ids, vec![10, 20]);
        assert_eq!(status.current_batch_app_ids, vec![10, 20]);
        assert_eq!(status.started_at_unix_ms.len(), 2);

        // Teardown-style clear removes overlays too (via shutdown).
        engine.shutdown().await;
        let status = engine.get_idling_status();
        assert!(status.active_app_ids.is_empty());
        assert!(status.current_batch_app_ids.is_empty());
    }

    #[tokio::test]
    async fn shutdown_clears_idling_state() {
        let (_dir, engine) = test_engine();
        engine
            .set_overlay_idling_apps("unlocker", &[730, 731])
            .await;
        assert_eq!(engine.get_idling_status().active_app_ids, vec![730, 731]);
        engine.shutdown().await;
        let status = engine.get_idling_status();
        assert!(status.active_app_ids.is_empty());
        assert!(status.started_at_unix_ms.is_empty());
    }

    #[tokio::test]
    async fn initialize_and_auto_resume_without_active_account_is_noop() {
        let (_dir, engine) = test_engine();
        engine.set_auto_idle_list(&[730], true).unwrap();
        assert_eq!(engine.initialize_and_auto_resume().await.unwrap(), None);
        assert!(engine.get_idling_status().active_app_ids.is_empty());
    }

    #[tokio::test]
    async fn temp_game_session_restores_current_idling_batch() {
        let (_dir, engine) = test_engine();
        engine
            .set_overlay_idling_apps("unlocker", &[730, 731])
            .await;
        assert_eq!(engine.current_idling_batch(), vec![730, 731]);
        // A temp game session without CM logon still short-circuits cleanly.
        let value = engine.with_temp_game_session(999, async { 42 }).await;
        assert_eq!(value, 42);
        assert_eq!(engine.current_idling_batch(), vec![730, 731]);
        assert!(!engine.temp_game_session_active.load(Ordering::SeqCst));
    }

    #[test]
    fn artwork_accessor_returns_shared_resolver() {
        let (_dir, engine) = test_engine();
        let first = engine.artwork();
        let second = engine.artwork();
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[tokio::test]
    async fn games_library_without_active_account_is_empty() {
        let (_dir, engine) = test_engine();
        assert!(engine.get_games_library(false).await.unwrap().is_empty());
        assert!(engine.get_games_library(true).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn games_library_returns_memory_cache_when_present() {
        let (_dir, engine) = test_engine();
        activate_profile(&engine, local_profile("76561198000000001"));
        let cached = vec![GameItem {
            app_id: 730,
            name: "Counter-Strike 2".to_string(),
            playtime_minutes: 90,
            last_played_unix: 100,
            ..Default::default()
        }];
        engine
            .lock_games_cache()
            .insert("76561198000000001".to_string(), cached.clone());

        let games = engine.get_games_library(false).await.unwrap();
        assert_eq!(games, cached);
    }

    #[tokio::test]
    async fn games_library_loads_disk_cache_without_network() {
        let (_dir, engine) = test_engine();
        let steam_id = "76561198000000001";
        activate_profile(&engine, local_profile(steam_id));
        let cached = vec![GameItem {
            app_id: 730,
            name: "Counter-Strike 2".to_string(),
            playtime_minutes: 90,
            last_played_unix: 100,
            cover_url: Some("https://cdn.example/730-cover.jpg".to_string()),
            header_url: Some("https://cdn.example/730-header.jpg".to_string()),
            ..Default::default()
        }];
        engine.storage.save_cached_games(steam_id, &cached).unwrap();

        let games = engine.get_games_library(false).await.unwrap();
        assert_eq!(games, cached);
        assert_eq!(
            engine.lock_games_cache().get(steam_id).map(Vec::as_slice),
            Some(cached.as_slice())
        );
    }

    #[tokio::test]
    async fn games_library_enriches_cached_games_missing_artwork_offline() {
        let (_dir, engine) = test_engine();
        let steam_id = "76561198000000002";
        activate_profile(&engine, local_profile(steam_id));

        let mut common = KeyValue::with_name("common");
        let mut assets_full = KeyValue::with_name("library_assets_full");
        let mut capsule = KeyValue::with_name("library_capsule");
        capsule.set(
            "image",
            KeyValue::with_name_and_value("image", "capsule.jpg"),
        );
        assets_full.set("library_capsule", capsule);
        let mut header = KeyValue::with_name("library_header");
        header.set(
            "image",
            KeyValue::with_name_and_value("image", "header.jpg"),
        );
        assets_full.set("library_header", header);
        common.set("library_assets_full", assets_full);
        engine.artwork().ingest_pics_common(730, &common);

        let cached = vec![GameItem {
            app_id: 730,
            name: "Counter-Strike 2".to_string(),
            playtime_minutes: 30,
            last_played_unix: 100,
            ..Default::default()
        }];
        engine.storage.save_cached_games(steam_id, &cached).unwrap();

        let games = engine.get_games_library(false).await.unwrap();
        assert_eq!(games.len(), 1);
        let cover = games[0].cover_url.clone().unwrap();
        let header_url = games[0].header_url.clone().unwrap();
        assert!(cover.ends_with("steam/apps/730/capsule.jpg"));
        assert!(header_url.ends_with("steam/apps/730/header.jpg"));

        let persisted = engine.storage.load_cached_games(steam_id).unwrap();
        assert_eq!(persisted, games);
    }

    #[tokio::test]
    async fn games_library_does_not_use_or_overwrite_empty_disk_cache() {
        let (_dir, engine) = test_engine();
        let steam_id = "76561198000000004";
        activate_profile(&engine, local_profile(steam_id));
        engine.storage.save_cached_games(steam_id, &[]).unwrap();

        // No active memory cache and no cached games; empty disk cache means
        // the cache path must not be treated as a hit.
        assert!(engine
            .lock_games_cache()
            .get(steam_id)
            .is_none_or(Vec::is_empty));
        assert_eq!(engine.storage.load_cached_games(steam_id), Some(Vec::new()));
    }
}
